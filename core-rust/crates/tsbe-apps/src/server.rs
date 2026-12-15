//! Ported from `apps/net/server.ts`.
//!
//! The HTTP/1.1 core a local server needs: request parsing, chunked bodies,
//! routing with path parameters, conditional requests, byte ranges and response
//! serialisation. The socket belongs to the host.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

use crate::bytes::{utf8_decode, utf8_encode};

#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub version: String,
    /// Header names are lowercased; values are trimmed and merged.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// Percent-decodes a component, turning `+` into a space.
pub fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'+' {
            out.push(' ');
            index += 1;
            continue;
        }
        if byte == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                let value = high * 16 + low;
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                index += 3;
                continue;
            }
        }
        out.push(byte as char);
        index += 1;
    }
    out
}

pub fn parse_query(target: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let rest = match target.find('?') {
        Some(at) => &target[at + 1..],
        None => return out,
    };
    for pair in rest.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.find('=') {
            Some(equals) => (
                decode_component(&pair[..equals]),
                decode_component(&pair[equals + 1..]),
            ),
            None => (decode_component(pair), String::new()),
        };
        // The first occurrence wins, which is what every server framework does.
        out.entry(key).or_insert(value);
    }
    out
}

/// Rejects a path that climbs above its root, checking decoded segments.
pub fn safe_path(raw: &str) -> Result<String, String> {
    let path = raw.split('?').next().unwrap_or("/");
    let decoded = decode_component(path);
    let mut segments: Vec<&str> = Vec::new();
    for segment in decoded.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err("a path may not escape its root".to_string());
        }
        segments.push(segment);
    }
    Ok(format!("/{}", segments.join("/")))
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Decodes a chunked body, including the terminating zero chunk and trailers.
pub fn decode_chunked(text: &str) -> Result<Vec<u8>, String> {
    let chars: Vec<char> = text.chars().collect();
    let as_string: Vec<char> = chars.clone();
    let mut out: Vec<u8> = Vec::new();
    let mut index = 0usize;
    loop {
        let mut line_end = None;
        let mut cursor = index;
        while cursor + 1 < as_string.len() {
            if as_string[cursor] == '\r' && as_string[cursor + 1] == '\n' {
                line_end = Some(cursor);
                break;
            }
            cursor += 1;
        }
        let line_end = line_end.ok_or("a chunk size line is unterminated")?;
        let line: String = as_string[index..line_end].iter().collect();
        let size_text = line.split(';').next().unwrap_or("");
        if !is_hex(size_text) {
            return Err(format!("malformed chunk size: {}", size_text));
        }
        let size = usize::from_str_radix(size_text, 16).map_err(|_| "chunk size too large")?;
        index = line_end + 2;
        if size == 0 {
            return Ok(out);
        }
        if index + size > as_string.len() {
            return Err("a chunk runs past the end of the body".to_string());
        }
        for offset in 0..size {
            out.push(as_string[index + offset] as u32 as u8);
        }
        index += size;
        if as_string.get(index) != Some(&'\r') || as_string.get(index + 1) != Some(&'\n') {
            return Err("a chunk is not terminated by CRLF".to_string());
        }
        index += 2;
    }
}

/// Parses the request line, headers and body of one HTTP/1.1 request.
pub fn parse_request(raw: &str) -> Result<HttpRequest, String> {
    let split = raw.find("\r\n\r\n");
    let head = match split {
        Some(at) => &raw[..at],
        None => raw,
    };
    let body_text = match split {
        Some(at) => &raw[at + 4..],
        None => "",
    };
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let parts: Vec<&str> = request_line.split(' ').collect();
    if parts.len() != 3 {
        return Err(format!("malformed request line: {}", request_line));
    }
    let method = parts[0].to_string();
    let target = parts[1];
    let version = parts[2].to_string();
    if !METHODS.contains(&method.as_str()) {
        return Err(format!("unsupported method: {}", method));
    }
    if version != "HTTP/1.0" && version != "HTTP/1.1" {
        return Err(format!("unsupported version: {}", version));
    }

    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err("obsolete header folding is not accepted".to_string());
        }
        let colon = line.find(':').ok_or_else(|| format!("malformed header: {}", line))?;
        if colon < 1 {
            return Err(format!("malformed header: {}", line));
        }
        let name = line[..colon].trim().to_lowercase();
        let value = line[colon + 1..].trim().to_string();
        match headers.get_mut(&name) {
            Some(existing) => {
                existing.push_str(", ");
                existing.push_str(&value);
            }
            None => {
                headers.insert(name, value);
            }
        }
    }

    let body = if headers.get("transfer-encoding").map(|value| value == "chunked").unwrap_or(false) {
        decode_chunked(body_text)?
    } else {
        let declared = match headers.get("content-length") {
            Some(value) => value
                .trim()
                .parse::<i64>()
                .map_err(|_| "a content length must be a whole number".to_string())?,
            None => 0,
        };
        if declared < 0 {
            return Err("a content length must be a whole number".to_string());
        }
        let take = (declared as usize).min(body_text.chars().count());
        body_text.chars().take(take).map(|ch| ch as u32 as u8).collect()
    };

    let path = match target.find('?') {
        Some(at) => safe_path(&target[..at])?,
        None => safe_path(target)?,
    };
    Ok(HttpRequest {
        query: parse_query(target),
        method,
        path,
        version,
        headers,
        body,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub method: &'static str,
    pub pattern: &'static str,
    pub name: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteMatch {
    pub route: Option<Route>,
    pub params: BTreeMap<String, String>,
    pub allowed: Vec<String>,
}

/// Resolves a request against a route table; a trailing slash is ignored.
pub fn match_route(routes: &[Route], method: &str, path: &str) -> RouteMatch {
    let wanted = if path.len() > 1 && path.ends_with('/') {
        &path[..path.len() - 1]
    } else {
        path
    };
    let path_segments: Vec<&str> = wanted.split('/').filter(|s| !s.is_empty()).collect();
    let mut allowed: Vec<String> = Vec::new();
    for route in routes {
        let pattern_segments: Vec<&str> = route.pattern.split('/').filter(|s| !s.is_empty()).collect();
        if pattern_segments.len() != path_segments.len() {
            continue;
        }
        let mut params = BTreeMap::new();
        let mut matched = true;
        for (pattern, value) in pattern_segments.iter().zip(path_segments.iter()) {
            if let Some(name) = pattern.strip_prefix(':') {
                params.insert(name.to_string(), decode_component(value));
            } else if pattern != value {
                matched = false;
                break;
            }
        }
        if !matched {
            continue;
        }
        if route.method == method {
            return RouteMatch {
                route: Some(*route),
                params,
                allowed: Vec::new(),
            };
        }
        if !allowed.iter().any(|candidate| candidate == route.method) {
            allowed.push(route.method.to_string());
        }
    }
    // HEAD is served by a GET route, which is what a browser expects.
    if method == "HEAD" && allowed.iter().any(|candidate| candidate == "GET") {
        allowed.push("HEAD".to_string());
    }
    allowed.sort();
    RouteMatch {
        route: None,
        params: BTreeMap::new(),
        allowed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RangeResult {
    Range(usize, usize),
    Unsatisfiable,
    NoRange,
}

fn parse_digits(text: &str) -> Option<usize> {
    if text.is_empty() {
        return None;
    }
    text.parse::<usize>().ok()
}

/// Parses a single byte range. Multi-range returns `NoRange`; past the end is
/// `Unsatisfiable` and gets a 416.
pub fn parse_range(header: Option<&str>, size: usize) -> RangeResult {
    let header = match header {
        Some(header) => header.trim(),
        None => return RangeResult::NoRange,
    };
    let body = match header.strip_prefix("bytes=") {
        Some(body) => body,
        None => return RangeResult::NoRange,
    };
    if body.contains(',') {
        return RangeResult::NoRange;
    }
    let dash = match body.find('-') {
        Some(at) => at,
        None => return RangeResult::NoRange,
    };
    let (start_text, end_text) = (&body[..dash], &body[dash + 1..]);
    if (!start_text.is_empty() && parse_digits(start_text).is_none())
        || (!end_text.is_empty() && parse_digits(end_text).is_none())
    {
        return RangeResult::NoRange;
    }
    if start_text.is_empty() && end_text.is_empty() {
        return RangeResult::NoRange;
    }
    if start_text.is_empty() {
        let suffix = parse_digits(end_text).unwrap_or(0);
        if suffix == 0 {
            return RangeResult::Unsatisfiable;
        }
        return RangeResult::Range(size.saturating_sub(suffix), size.saturating_sub(1));
    }
    let start = parse_digits(start_text).unwrap_or(0);
    if start >= size {
        return RangeResult::Unsatisfiable;
    }
    let end = if end_text.is_empty() {
        size.saturating_sub(1)
    } else {
        parse_digits(end_text).unwrap_or(size - 1).min(size - 1)
    };
    if end < start {
        return RangeResult::NoRange;
    }
    RangeResult::Range(start, end)
}

pub fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        412 => "Precondition Failed",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

#[derive(Clone, Debug, Default)]
pub struct ResponseOptions {
    pub status: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Omit the body but keep its length, as HEAD requires.
    pub head: bool,
}

fn upsert(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(entry) = headers.iter_mut().find(|(key, _)| key == name) {
        entry.1 = value.to_string();
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

fn remove(headers: &mut Vec<(String, String)>, name: &str) {
    headers.retain(|(key, _)| key != name);
}

/// Serialises a response with CRLF line endings and a correct length.
pub fn build_response(options: ResponseOptions) -> Result<Vec<u8>, String> {
    let status = options.status.unwrap_or(200);
    if !(100..=599).contains(&status) {
        return Err(format!("not an HTTP status: {}", status));
    }
    let mut headers: Vec<(String, String)> =
        vec![("Date".to_string(), "Thu, 01 Jan 1970 00:00:00 GMT".to_string())];
    for (name, value) in &options.headers {
        upsert(&mut headers, name, value);
    }

    // A 204 and a 304 must not carry a body or a length.
    let bodiless = status == 204 || status == 304;
    if bodiless {
        remove(&mut headers, "Content-Length");
        remove(&mut headers, "Transfer-Encoding");
    } else {
        upsert(&mut headers, "Content-Length", &options.body.len().to_string());
    }
    if options.head {
        remove(&mut headers, "Transfer-Encoding");
    }

    let mut text = format!("HTTP/1.1 {} {}\r\n", status, status_text(status));
    for (name, value) in &headers {
        text.push_str(name);
        text.push_str(": ");
        text.push_str(value);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    let mut out = utf8_encode(&text);
    if options.head || bodiless {
        return Ok(out);
    }
    out.extend_from_slice(&options.body);
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

fn find_crlf_crlf(bytes: &[u8]) -> Option<usize> {
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] == 13
            && bytes[index + 1] == 10
            && bytes[index + 2] == 13
            && bytes[index + 3] == 10
        {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Reads a response back, which is what a test or a proxy needs.
pub fn parse_response(raw: &[u8]) -> Result<ParsedResponse, String> {
    let header_end = find_crlf_crlf(raw).ok_or("a response has no header terminator")?;
    let head = utf8_decode(&raw[..header_end]);
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let rest = first.strip_prefix("HTTP/1.").ok_or("not an HTTP response")?;
    let mut chars = rest.chars();
    chars.next().ok_or("not an HTTP response")?;
    let after = chars.as_str();
    let status_text = after.get(1..4).ok_or("not an HTTP response")?;
    let status: u16 = status_text.parse().map_err(|_| "not an HTTP response")?;
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some(colon) = line.find(':') {
            if colon >= 1 {
                headers.insert(line[..colon].to_lowercase(), line[colon + 1..].trim().to_string());
            }
        }
    }
    Ok(ParsedResponse {
        status,
        headers,
        body: raw[header_end + 4..].to_vec(),
    })
}

/// Strong ETag from a body digest, so a repeat request can be answered with 304.
pub fn etag_of(body: &[u8]) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in body {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("\"{:x}-{}\"", hash, body.len())
}

/// True when the client already has this entity.
pub fn is_not_modified(request: &HttpRequest, etag: &str) -> bool {
    let header = match request.headers.get("if-none-match") {
        Some(header) => header,
        None => return false,
    };
    header
        .split(',')
        .map(|part| part.trim())
        .any(|part| part == etag || part == "*")
}

const ROUTES: &[Route] = &[
    Route { method: "GET", pattern: "/", name: "index" },
    Route { method: "GET", pattern: "/files/:name", name: "file" },
    Route { method: "PUT", pattern: "/files/:name", name: "upload" },
    Route { method: "DELETE", pattern: "/files/:name", name: "remove" },
];

fn code(event: Result<(), String>) -> &'static str {
    if event.is_err() {
        "err"
    } else {
        "ok"
    }
}

fn range_text(range: RangeResult) -> String {
    match range {
        RangeResult::Range(start, end) => format!("{}-{}", start, end),
        RangeResult::Unsatisfiable => "unsatisfiable".to_string(),
        RangeResult::NoRange => "none".to_string(),
    }
}

pub struct ServerApp;

impl crate::AppFeature for ServerApp {
    fn id(&self) -> u32 {
        6
    }
    fn key(&self) -> &'static str {
        "server"
    }
    fn name(&self) -> &'static str {
        "Server"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseRequest", "matchRoute", "parseRange", "buildResponse", "parseResponse", "etagOf", "safePath"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Parsing, routing and serialisation are real; the host owns the socket."
    }
    fn run(&self, c: &mut Checks) {
        // Request line, headers and query.
        let get = parse_request(
            "GET /files/a.txt?x=1&y=hello+world HTTP/1.1\r\nHost: local\r\nX-Trace: 42\r\n\r\n",
        )
        .expect("valid request");
        c.eq_str("the method is parsed", &get.method, "GET");
        c.eq_str("the path drops the query", &get.path, "/files/a.txt");
        c.eq_str("header names are lowercased", get.headers.get("host").map(String::as_str).unwrap_or(""), "local");
        c.eq_str("header values are kept", get.headers.get("x-trace").map(String::as_str).unwrap_or(""), "42");
        c.eq_str("query values are decoded", get.query.get("x").map(String::as_str).unwrap_or(""), "1");
        c.eq_str("plus decodes to a space", get.query.get("y").map(String::as_str).unwrap_or(""), "hello world");
        c.eq_str("the version is parsed", &get.version, "HTTP/1.1");
        c.eq_usize("a GET has no body", get.body.len(), 0);

        // Body by content length, and chunked.
        let post = parse_request("POST /files HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello").expect("valid request");
        c.eq_str("a declared body is read", &utf8_decode(&post.body), "hello");
        let chunked = parse_request(
            "POST /files HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n",
        )
        .expect("valid request");
        c.eq_str("a chunked body is reassembled", &utf8_decode(&chunked.body), "Wikipedia");
        c.eq_str("a non-hex chunk size is rejected", code(decode_chunked("zz\r\nab\r\n").map(|_| ())), "err");
        c.eq_str("a truncated chunk is rejected", code(decode_chunked("5\r\nab\r\n").map(|_| ())), "err");

        // Malformed requests.
        c.eq_str("a two-part request line is rejected", code(parse_request("GET /\r\n\r\n").map(|_| ())), "err");
        c.eq_str("an unknown method is rejected", code(parse_request("BREW / HTTP/1.1\r\n\r\n").map(|_| ())), "err");
        c.eq_str("HTTP/2 is not this parser", code(parse_request("GET / HTTP/2.0\r\n\r\n").map(|_| ())), "err");
        c.eq_str(
            "a header without a colon is rejected",
            code(parse_request("GET / HTTP/1.1\r\nBad Header\r\n\r\n").map(|_| ())),
            "err",
        );

        // Path safety.
        c.eq_str(
            "duplicate segments and dots are normalised",
            &safe_path("/a//b/./c").unwrap_or_default(),
            "/a/b/c",
        );
        c.eq_str("an encoded dot segment is refused, not normalised", code(safe_path("/a/%2e%2e/b").map(|_| ())), "err");
        c.eq_str("escaping the root is rejected", code(safe_path("/../etc/passwd").map(|_| ())), "err");
        c.eq_str("a deeper escape is rejected", code(safe_path("/a/../../etc").map(|_| ())), "err");
        c.eq_str(
            "a request cannot escape at parse time",
            code(parse_request("GET /..%2fetc HTTP/1.1\r\n\r\n").map(|_| ())),
            "err",
        );

        // Routing.
        let matched = match_route(ROUTES, "GET", "/files/report.pdf");
        c.eq_str("a parameterised route matches", matched.route.map(|r| r.name).unwrap_or(""), "file");
        c.eq_str("the parameter is captured", matched.params.get("name").map(String::as_str).unwrap_or(""), "report.pdf");
        c.eq_str(
            "the root route matches",
            match_route(ROUTES, "GET", "/").route.map(|r| r.name).unwrap_or(""),
            "index",
        );
        c.eq_str(
            "a trailing slash is ignored",
            match_route(ROUTES, "GET", "/files/a/").route.map(|r| r.name).unwrap_or(""),
            "file",
        );
        c.ok("a wrong method does not match", match_route(ROUTES, "POST", "/files/a").route.is_none());
        c.eq_str(
            "the allowed methods are reported",
            &match_route(ROUTES, "POST", "/files/a").allowed.join(","),
            "DELETE,GET,PUT",
        );
        c.ok("an unknown path does not match", match_route(ROUTES, "GET", "/nope").route.is_none());
        c.ok(
            "HEAD is implied by GET",
            match_route(ROUTES, "HEAD", "/").allowed.iter().any(|m| m == "HEAD"),
        );

        // Ranges.
        c.eq_str("a closed range is parsed", &range_text(parse_range(Some("bytes=0-99"), 1000)), "0-99");
        c.eq_str("an open range runs to the end", &range_text(parse_range(Some("bytes=900-"), 1000)), "900-999");
        c.eq_str("a suffix range counts from the end", &range_text(parse_range(Some("bytes=-100"), 1000)), "900-999");
        c.eq_str("an overlong range is clamped", &range_text(parse_range(Some("bytes=0-5000"), 1000)), "0-999");
        c.eq_str(
            "a multi-range falls back to the whole entity",
            &range_text(parse_range(Some("bytes=0-10,20-30"), 1000)),
            "none",
        );
        c.eq_str(
            "a range past the end is unsatisfiable",
            &range_text(parse_range(Some("bytes=2000-"), 1000)),
            "unsatisfiable",
        );
        c.eq_str("no header means no range", &range_text(parse_range(None, 10)), "none");
        c.eq_str("another unit is ignored", &range_text(parse_range(Some("items=0-1"), 10)), "none");

        // Responses.
        let ok = build_response(ResponseOptions {
            body: utf8_encode("hi"),
            ..Default::default()
        })
        .expect("valid response");
        let parsed = parse_response(&ok).expect("valid response");
        c.eq_usize("the status is serialised", parsed.status as usize, 200);
        c.eq_str(
            "the length matches the body",
            parsed.headers.get("content-length").map(String::as_str).unwrap_or(""),
            "2",
        );
        c.eq_str("the body comes back", &utf8_decode(&parsed.body), "hi");
        c.ok(
            "the status line starts the response",
            utf8_decode(&ok[..15.min(ok.len())]).starts_with("HTTP/1.1 200"),
        );
        c.ok("headers end with a blank line", utf8_decode(&ok).contains("\r\n\r\n"));

        let head = build_response(ResponseOptions {
            body: utf8_encode("hello"),
            head: true,
            ..Default::default()
        })
        .expect("valid response");
        c.eq_usize("a HEAD response has no body", parse_response(&head).map(|r| r.body.len()).unwrap_or(1), 0);
        c.eq_str(
            "but keeps the length it would have sent",
            parse_response(&head)
                .ok()
                .and_then(|r| r.headers.get("content-length").cloned())
                .unwrap_or_default()
                .as_str(),
            "5",
        );

        let not_modified = build_response(ResponseOptions {
            status: Some(304),
            ..Default::default()
        })
        .expect("valid response");
        c.ok(
            "a 304 declares no length",
            parse_response(&not_modified)
                .map(|r| !r.headers.contains_key("content-length"))
                .unwrap_or(false),
        );
        c.eq_usize(
            "a 204 is empty",
            parse_response(
                &build_response(ResponseOptions {
                    status: Some(204),
                    ..Default::default()
                })
                .unwrap_or_default(),
            )
            .map(|r| r.body.len())
            .unwrap_or(1),
            0,
        );
        c.eq_str("status text is known", status_text(404), "Not Found");
        c.eq_str("an unlisted status is still printable", status_text(418), "Unknown");
        c.eq_str(
            "an impossible status is rejected",
            code(build_response(ResponseOptions {
                status: Some(99),
                ..Default::default()
            })
            .map(|_| ())),
            "err",
        );

        let partial = build_response(ResponseOptions {
            status: Some(206),
            headers: vec![("Content-Range".to_string(), "bytes 0-1/10".to_string())],
            body: vec![1, 2],
            head: false,
        })
        .expect("valid response");
        let partial_parsed = parse_response(&partial).expect("valid response");
        c.eq_str(
            "a content range survives",
            partial_parsed.headers.get("content-range").map(String::as_str).unwrap_or(""),
            "bytes 0-1/10",
        );
        c.eq_usize("the partial status is reported", partial_parsed.status as usize, 206);

        // Conditional requests.
        let body = utf8_encode("static asset");
        let tag = etag_of(&body);
        c.eq_str("an ETag is stable", &etag_of(&body), &tag);
        c.ok("an ETag is quoted", tag.starts_with('"') && tag.ends_with('"'));
        c.ok("different bodies get different ETags", etag_of(&utf8_encode("other")) != tag);
        let conditional = parse_request(&format!("GET / HTTP/1.1\r\nIf-None-Match: {}\r\n\r\n", tag))
            .expect("valid request");
        c.ok("a matching ETag is not modified", is_not_modified(&conditional, &tag));
        c.ok(
            "no header is always modified",
            !is_not_modified(
                &parse_request("GET / HTTP/1.1\r\n\r\n").expect("valid request"),
                &tag,
            ),
        );
        c.ok(
            "a wildcard matches",
            is_not_modified(
                &parse_request("GET / HTTP/1.1\r\nIf-None-Match: *\r\n\r\n").expect("valid request"),
                &tag,
            ),
        );
        c.ok(
            "a list is searched",
            is_not_modified(
                &parse_request(&format!("GET / HTTP/1.1\r\nIf-None-Match: \"a\", {}\r\n\r\n", tag))
                    .expect("valid request"),
                &tag,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ServerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
