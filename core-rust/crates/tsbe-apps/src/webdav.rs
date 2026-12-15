//! Ported from `apps/net/webdav.ts`.
//!
//! WebDAV's interesting half is XML and locking: PROPFIND property requests, a
//! correctly shaped 207 Multi-Status answer, Depth selection and lock tokens.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct DavResource {
    pub path: String,
    pub is_collection: bool,
    pub length_bytes: usize,
    pub modified: i64,
    pub content_type: String,
    pub etag: String,
    /// Dead properties stored by clients.
    pub properties: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyRequest {
    pub names: Vec<String>,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DavLock {
    pub token: String,
    pub path: String,
    pub timeout: Option<i64>,
    pub depth: Depth,
    pub owner: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Depth {
    Zero,
    One,
    Infinity,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

fn local(name: &str) -> &str {
    match name.rfind(':') {
        Some(at) => &name[at + 1..],
        None => name,
    }
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = match rest.find(';') {
            Some(end) if end <= 10 => end,
            _ => {
                out.push('&');
                rest = &rest[1..];
                continue;
            }
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn skip_ws(src: &str, pos: &mut usize) {
    let bytes = src.as_bytes();
    while *pos < bytes.len() && (bytes[*pos] as char).is_whitespace() {
        *pos += 1;
    }
}

fn parse_element(src: &str, pos: &mut usize) -> Result<Node, String> {
    let bytes = src.as_bytes();
    skip_ws(src, pos);
    while *pos + 1 < bytes.len() && bytes[*pos] == b'<' && (bytes[*pos + 1] == b'?' || bytes[*pos + 1] == b'!') {
        while *pos < bytes.len() && bytes[*pos] != b'>' {
            *pos += 1;
        }
        *pos += 1;
        skip_ws(src, pos);
    }
    if *pos >= bytes.len() || bytes[*pos] != b'<' {
        return Err("expected an element".to_string());
    }
    *pos += 1;
    let name_start = *pos;
    while *pos < bytes.len() && !matches!(bytes[*pos], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
        *pos += 1;
    }
    if *pos == name_start {
        return Err("an element needs a name".to_string());
    }
    let name = src[name_start..*pos].to_string();
    let mut node = Node { name, ..Node::default() };
    // Skip attributes.
    while *pos < bytes.len() && bytes[*pos] != b'>' {
        if bytes[*pos] == b'/' && *pos + 1 < bytes.len() && bytes[*pos + 1] == b'>' {
            *pos += 2;
            return Ok(node);
        }
        *pos += 1;
    }
    if *pos >= bytes.len() {
        return Err("unterminated start tag".to_string());
    }
    *pos += 1;
    loop {
        if *pos >= bytes.len() {
            return Err("unterminated element".to_string());
        }
        if bytes[*pos] != b'<' {
            let start = *pos;
            while *pos < bytes.len() && bytes[*pos] != b'<' {
                *pos += 1;
            }
            node.text.push_str(&decode_entities(&src[start..*pos]));
            continue;
        }
        if *pos + 1 < bytes.len() && bytes[*pos + 1] == b'/' {
            *pos += 2;
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                *pos += 1;
            }
            if *pos >= bytes.len() {
                return Err("unterminated end tag".to_string());
            }
            *pos += 1;
            node.text = node.text.trim().to_string();
            return Ok(node);
        }
        let child = parse_element(src, pos)?;
        node.children.push(child);
    }
}

pub fn parse_xml(source: &str) -> Result<Node, String> {
    let mut pos = 0usize;
    let node = parse_element(source, &mut pos)?;
    skip_ws(source, &mut pos);
    if pos != source.len() {
        return Err("trailing content after the root element".to_string());
    }
    Ok(node)
}

pub fn find_first<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if local(&node.name) == name {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_first(child, name))
}

pub fn find_all<'a>(node: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
    if local(&node.name) == name {
        out.push(node);
    }
    for child in &node.children {
        find_all(child, name, out);
    }
}

pub fn parse_propfind(source: &str) -> Result<PropertyRequest, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Ok(PropertyRequest {
            names: vec!["*".to_string()],
            raw: String::new(),
        });
    }
    let root = parse_xml(trimmed)?;
    if local(&root.name) != "propfind" {
        return Err("a PROPFIND body must be a propfind element".to_string());
    }
    if find_first(&root, "allprop").is_some() {
        return Ok(PropertyRequest {
            names: vec!["*".to_string()],
            raw: trimmed.to_string(),
        });
    }
    let prop = find_first(&root, "prop").ok_or("a PROPFIND body needs prop or allprop")?;
    Ok(PropertyRequest {
        names: prop.children.iter().map(|child| local(&child.name).to_string()).collect(),
        raw: trimmed.to_string(),
    })
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &raw[i + 1..i + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Normalises a collection path, preserving the trailing slash that marks one.
pub fn dav_path(raw: &str) -> Result<String, String> {
    let decoded = percent_decode(raw);
    let mut segments = Vec::new();
    for segment in decoded.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err("a DAV path may not escape the root".to_string());
        }
        segments.push(segment);
    }
    let joined = format!("/{}", segments.join("/"));
    if decoded.ends_with('/') && joined != "/" {
        Ok(format!("{}/", joined))
    } else {
        Ok(joined)
    }
}

pub fn parse_depth(header: Option<&str>) -> Result<Depth, String> {
    let header = match header {
        None => return Ok(Depth::Infinity),
        Some(header) if header.trim().is_empty() => return Ok(Depth::Infinity),
        Some(header) => header.trim().to_lowercase(),
    };
    match header.as_str() {
        "0" => Ok(Depth::Zero),
        "1" => Ok(Depth::One),
        "infinity" => Ok(Depth::Infinity),
        _ => Err(format!("invalid Depth header: {}", header)),
    }
}

/// Which resources a PROPFIND covers.
pub fn select_resources(resources: &[DavResource], path: &str, depth: Depth) -> Vec<DavResource> {
    let target = match resources.iter().find(|resource| resource.path == path) {
        Some(target) => target,
        None => return Vec::new(),
    };
    if depth == Depth::Zero || !target.is_collection {
        return vec![target.clone()];
    }
    let prefix = if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{}/", path)
    };
    let mut out = vec![target.clone()];
    for resource in resources {
        if resource.path == path || !resource.path.starts_with(&prefix) {
            continue;
        }
        let rest = &resource.path[prefix.len()..];
        let trimmed = &rest[..rest.len().saturating_sub(1)];
        if depth == Depth::Infinity || !trimmed.contains('/') {
            out.push(resource.clone());
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IfHeader {
    pub tokens: Vec<String>,
    pub tagged: BTreeMap<String, Vec<String>>,
}

fn bracketed(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(open) = text[pos..].find('<') {
        let start = pos + open + 1;
        match text[start..].find('>') {
            Some(close) => {
                out.push(text[start..start + close].to_string());
                pos = start + close + 1;
            }
            None => break,
        }
    }
    out
}

pub fn parse_if_header(header: Option<&str>) -> IfHeader {
    let header = match header {
        Some(header) if !header.is_empty() => header,
        _ => return IfHeader::default(),
    };
    let bytes = header.as_bytes();
    let mut result = IfHeader::default();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let close = match header[i + 1..].find('>') {
            Some(close) => i + 1 + close,
            None => break,
        };
        let candidate = header[i + 1..close].to_string();
        let mut j = close + 1;
        while j < bytes.len() && (bytes[j] as char).is_whitespace() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'(' {
            let end = header[j + 1..].find(')').map(|at| j + 1 + at).unwrap_or(bytes.len());
            let found = bracketed(&header[j + 1..end]);
            for token in &found {
                if !result.tokens.contains(token) {
                    result.tokens.push(token.clone());
                }
            }
            result.tagged.insert(candidate, found);
            i = end + 1;
        } else {
            if !result.tokens.contains(&candidate) {
                result.tokens.push(candidate);
            }
            i = close + 1;
        }
    }
    result
}

pub fn is_lock_token(value: &str) -> bool {
    value.len() > 2
        && value.starts_with('<')
        && value.ends_with('>')
        && !value[1..value.len() - 1].contains('>')
}

/// Whether a write is permitted: a locked resource needs the matching token, and
/// a depth-infinity ancestor lock covers its descendants.
pub fn can_write(locks: &[DavLock], path: &str, tokens: &[String]) -> (bool, String) {
    let covering: Vec<&DavLock> = locks
        .iter()
        .filter(|lock| {
            if lock.path == path {
                return true;
            }
            if lock.depth != Depth::Infinity {
                return false;
            }
            let prefix = if lock.path.ends_with('/') {
                lock.path.clone()
            } else {
                format!("{}/", lock.path)
            };
            path.starts_with(&prefix)
        })
        .collect();
    if covering.is_empty() {
        return (true, "not locked".to_string());
    }
    let accepted = covering.iter().any(|lock| tokens.contains(&lock.token));
    if accepted {
        (true, "token presented".to_string())
    } else {
        (false, format!("locked by {}", covering[0].token))
    }
}

fn utc_string(ms: i64) -> String {
    const DAY_MS: i64 = 86_400_000;
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let (h, m, s) = (rem / 3_600_000, (rem / 60_000) % 60, (rem / 1_000) % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let weekday = weekdays[(days + 4).rem_euclid(7) as usize];
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        weekday,
        d,
        months[(month - 1) as usize],
        year,
        h,
        m,
        s
    )
}

/// Builds a 207 Multi-Status document. Dead properties only on `allprop`.
pub fn build_multi_status(resources: &[DavResource], names: &[&str]) -> String {
    let want_all = names.contains(&"*") || names.is_empty();
    let requested = |name: &str| want_all || names.contains(&name);
    let mut responses = Vec::new();
    for resource in resources {
        let mut props: Vec<String> = Vec::new();
        if resource.is_collection {
            props.push("      <D:resourcetype><D:collection/></D:resourcetype>".to_string());
        }
        if requested("getcontentlength") {
            props.push(if resource.is_collection {
                "      <D:getcontentlength/>".to_string()
            } else {
                format!("      <D:getcontentlength>{}</D:getcontentlength>", resource.length_bytes)
            });
        }
        if requested("getcontenttype") {
            let value = if resource.is_collection {
                "httpd/unix-directory"
            } else {
                &resource.content_type
            };
            props.push(format!("      <D:getcontenttype>{}</D:getcontenttype>", escape_xml(value)));
        }
        if requested("getlastmodified") {
            props.push(format!(
                "      <D:getlastmodified>{}</D:getlastmodified>",
                utc_string(resource.modified)
            ));
        }
        if requested("getetag") {
            props.push(format!("      <D:getetag>{}</D:getetag>", escape_xml(&resource.etag)));
        }
        if want_all {
            for (name, value) in &resource.properties {
                props.push(format!("      <X:{}>{}</X:{}>", name, escape_xml(value), name));
            }
        }
        let mut lines = vec![
            "  <D:response>".to_string(),
            format!("    <D:href>{}</D:href>", escape_xml(&resource.path)),
            "    <D:propstat>".to_string(),
            "      <D:prop>".to_string(),
        ];
        lines.extend(props);
        lines.push("      </D:prop>".to_string());
        lines.push("      <D:status>HTTP/1.1 200 OK</D:status>".to_string());
        lines.push("    </D:propstat>".to_string());
        lines.push("  </D:response>".to_string());
        responses.push(lines.join("\n"));
    }
    [
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>".to_string(),
        "<D:multistatus xmlns:D=\"DAV:\" xmlns:X=\"urn:example:props\">".to_string(),
        responses.join("\n"),
        "</D:multistatus>".to_string(),
        String::new(),
    ]
    .join("\n")
}

pub const DAV_HEADER: &str = "1, 2";

pub fn allow_header() -> &'static str {
    "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, MKCOL, MOVE, COPY, LOCK, UNLOCK"
}

/// Parses the answer back for verification.
pub fn parse_multi_status(xml: &str) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let mut hrefs = Vec::new();
    let mut props: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let root = match parse_xml(xml) {
        Ok(root) => root,
        Err(_) => return (hrefs, props),
    };
    let mut responses = Vec::new();
    find_all(&root, "response", &mut responses);
    for response in responses {
        if let Some(href) = find_first(response, "href") {
            hrefs.push(href.text.trim().to_string());
        }
        let mut propstats = Vec::new();
        find_all(response, "propstat", &mut propstats);
        for propstat in propstats {
            let prop = match find_first(propstat, "prop") {
                Some(prop) => prop,
                None => continue,
            };
            for child in &prop.children {
                props
                    .entry(local(&child.name).to_string())
                    .or_default()
                    .push(child.text.trim().to_string());
            }
        }
    }
    (hrefs, props)
}

pub fn tree(now: i64) -> Vec<DavResource> {
    let dir = |path: &str, etag: &str| DavResource {
        path: path.to_string(),
        is_collection: true,
        length_bytes: 0,
        modified: now,
        content_type: "httpd/unix-directory".to_string(),
        etag: etag.to_string(),
        properties: Vec::new(),
    };
    let file = |path: &str, length: usize, content_type: &str, etag: &str, props: Vec<(String, String)>| DavResource {
        path: path.to_string(),
        is_collection: false,
        length_bytes: length,
        modified: now,
        content_type: content_type.to_string(),
        etag: etag.to_string(),
        properties: props,
    };
    vec![
        dir("/", "\"root\""),
        dir("/docs/", "\"docs\""),
        file("/docs/a.txt", 12, "text/plain", "\"a\"", vec![("color".to_string(), "blue".to_string())]),
        dir("/docs/sub/", "\"sub\""),
        file("/docs/sub/b.txt", 20, "text/plain", "\"b\"", Vec::new()),
        file("/readme.md", 40, "text/markdown", "\"r\"", Vec::new()),
    ]
}

pub struct WebdavApp;

impl crate::AppFeature for WebdavApp {
    fn id(&self) -> u32 {
        15
    }
    fn key(&self) -> &'static str {
        "webdav"
    }
    fn name(&self) -> &'static str {
        "WebDAV"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parsePropfind", "davPath", "parseDepth", "selectResources", "parseIfHeader", "canWrite", "buildMultiStatus"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "The XML and lock model are real; the host serves them over HTTP."
    }
    fn run(&self, c: &mut Checks) {
        c.eq_str(
            "an empty body is allprop",
            &parse_propfind("").map(|r| r.names.join(",")).unwrap_or_default(),
            "*",
        );
        c.eq_str(
            "allprop is recognised",
            &parse_propfind("<D:propfind xmlns:D=\"DAV:\"><D:allprop/></D:propfind>")
                .map(|r| r.names.join(","))
                .unwrap_or_default(),
            "*",
        );
        let asked = parse_propfind(
            "<D:propfind xmlns:D=\"DAV:\"><D:prop><D:getcontentlength/><D:getetag/></D:prop></D:propfind>",
        );
        c.eq_str(
            "requested properties are listed",
            &asked.map(|r| r.names.join(",")).unwrap_or_default(),
            "getcontentlength,getetag",
        );
        c.ok(
            "a body without prop or allprop is rejected",
            parse_propfind("<D:propfind xmlns:D=\"DAV:\"/>").is_err(),
        );
        c.ok(
            "a foreign root element is rejected",
            parse_propfind("<D:other xmlns:D=\"DAV:\"/>").is_err(),
        );
        c.ok("malformed XML is rejected", parse_propfind("<D:propfind").is_err());

        c.eq_str("a collection keeps its trailing slash", &dav_path("/docs/").unwrap_or_default(), "/docs/");
        c.eq_str("a resource does not gain one", &dav_path("/docs").unwrap_or_default(), "/docs");
        c.eq_str("duplicate slashes collapse", &dav_path("//docs///a.txt").unwrap_or_default(), "/docs/a.txt");
        c.eq_str("the root is the root", &dav_path("/").unwrap_or_default(), "/");
        c.eq_str("percent-encoding is decoded", &dav_path("/a%20b.txt").unwrap_or_default(), "/a b.txt");
        c.ok("climbing above the root is rejected", dav_path("/../secret").is_err());

        c.ok("a missing Depth is infinity", parse_depth(None) == Ok(Depth::Infinity));
        c.ok("depth zero is parsed", parse_depth(Some("0")) == Ok(Depth::Zero));
        c.ok("depth one is parsed", parse_depth(Some("1")) == Ok(Depth::One));
        c.ok("infinity is parsed case-insensitively", parse_depth(Some("Infinity")) == Ok(Depth::Infinity));
        c.ok("an invalid depth is rejected", parse_depth(Some("2")).is_err());

        let resources = tree(1_748_779_200_000);
        let nothing = select_resources(&resources, "/docs/", Depth::Zero);
        c.eq_usize("depth zero returns the collection alone", nothing.len(), 1);
        let one: Vec<String> = select_resources(&resources, "/docs/", Depth::One)
            .into_iter()
            .map(|r| r.path)
            .collect();
        c.eq_str(
            "depth one returns the collection and its children",
            &one.join(","),
            "/docs/,/docs/a.txt,/docs/sub/",
        );
        let infinite = select_resources(&resources, "/", Depth::Infinity);
        c.ok(
            "infinity reaches grandchildren",
            infinite.iter().any(|r| r.path == "/docs/sub/b.txt"),
        );
        c.eq_usize("infinity from the root returns everything", infinite.len(), resources.len());
        c.eq_usize(
            "a file has no children",
            select_resources(&resources, "/docs/a.txt", Depth::One).len(),
            1,
        );
        c.eq_usize(
            "an unknown path selects nothing",
            select_resources(&resources, "/missing", Depth::One).len(),
            0,
        );

        c.eq_usize("no If header means no tokens", parse_if_header(None).tokens.len(), 0);
        c.eq_str(
            "an untagged token is read",
            &parse_if_header(Some("(<opaquelocktoken:abc>)")).tokens.join(","),
            "opaquelocktoken:abc",
        );
        let tagged = parse_if_header(Some("</docs/a.txt> (<urn:x:1>) </docs/b.txt> (<urn:x:2>)"));
        let mut tokens = tagged.tokens.clone();
        tokens.sort();
        c.eq_str("tagged lists yield every token", &tokens.join(","), "urn:x:1,urn:x:2");
        c.eq_str(
            "tokens stay attached to their resource",
            &tagged.tagged.get("/docs/a.txt").cloned().unwrap_or_default().join(","),
            "urn:x:1",
        );
        c.ok("a bracketed token is a lock token", is_lock_token("<urn:x>"));
        c.ok("a bare string is not", !is_lock_token("urn:x"));

        let locks = vec![
            DavLock {
                token: "urn:lock:a".into(),
                path: "/docs/a.txt".into(),
                timeout: Some(300),
                depth: Depth::Zero,
                owner: None,
            },
            DavLock {
                token: "urn:lock:docs".into(),
                path: "/docs/".into(),
                timeout: None,
                depth: Depth::Infinity,
                owner: None,
            },
        ];
        c.ok(
            "nothing locked means writes are allowed",
            can_write(&[], "/docs/a.txt", &[]).0,
        );
        c.ok(
            "the matching token unlocks",
            can_write(&locks, "/docs/a.txt", &["urn:lock:a".to_string()]).0,
        );
        c.ok(
            "a wrong token is refused",
            !can_write(&locks, "/docs/a.txt", &["urn:wrong".to_string()]).0,
        );
        c.ok(
            "a depth-infinity ancestor lock covers descendants",
            can_write(&locks, "/docs/sub/b.txt", &["urn:lock:docs".to_string()]).0,
        );
        c.ok(
            "and refuses without its token",
            !can_write(&locks, "/docs/sub/b.txt", &[]).0,
        );
        c.ok(
            "a depth-zero lock does not cover other files",
            can_write(
                &[DavLock {
                    token: "urn:x".into(),
                    path: "/docs/a.txt".into(),
                    timeout: Some(60),
                    depth: Depth::Zero,
                    owner: None,
                }],
                "/docs/sub/b.txt",
                &[],
            )
            .0,
        );
        c.ok(
            "a refusal names the blocking lock",
            can_write(&locks, "/docs/a.txt", &[]).1.contains("urn:lock"),
        );

        let selected = select_resources(&resources, "/docs/", Depth::One);
        let xml = build_multi_status(&selected, &["*"]);
        let (hrefs, props) = parse_multi_status(&xml);
        c.eq_usize("each selected resource gets a response", hrefs.len(), 3);
        c.eq_str("the collection is first", hrefs.first().cloned().unwrap_or_default().as_str(), "/docs/");
        c.ok(
            "the document has a declaration",
            xml.contains("<?xml version=\"1.0\" encoding=\"utf-8\"?>"),
        );
        c.ok("the DAV namespace is declared", xml.contains("xmlns:D=\"DAV:\""));
        c.ok(
            "the file length is reported",
            props.get("getcontentlength").map(|list| list.iter().any(|v| v == "12")).unwrap_or(false),
        );
        c.ok("a collection is marked as one", xml.contains("<D:collection/>"));
        c.ok("a propstat carries its status", xml.contains("HTTP/1.1 200 OK"));

        let subset = build_multi_status(&resources, &["getetag"]);
        c.ok("the asked-for property is present", subset.contains("getetag"));
        c.ok("an unasked-for property is omitted", !subset.contains("getcontentlength"));
        c.ok(
            "allprop includes dead properties",
            build_multi_status(&resources, &["*"]).contains("color"),
        );
        let mut special = resources[2].clone();
        special.properties = vec![("note".to_string(), "a & b <c>".to_string())];
        let escaped = build_multi_status(&[special], &["*"]);
        c.ok("dead property values are escaped", escaped.contains("a &amp; b &lt;c&gt;"));
        c.eq_str(
            "and decode back",
            parse_multi_status(&escaped)
                .1
                .get("note")
                .and_then(|list| list.first())
                .cloned()
                .unwrap_or_default()
                .as_str(),
            "a & b <c>",
        );

        c.ok("class 2 locking is advertised", DAV_HEADER.contains('2'));
        c.ok("PROPFIND is advertised", allow_header().contains("PROPFIND"));
        c.ok("LOCK is advertised", allow_header().contains("LOCK"));
        c.eq_usize(
            "an empty selection is a valid document",
            parse_multi_status(&build_multi_status(&[], &["*"])).0.len(),
            0,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::WebdavApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
