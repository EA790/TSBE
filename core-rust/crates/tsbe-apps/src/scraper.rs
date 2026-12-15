//! Ported from `apps/net/scraper.ts`.
//!
//! The HTML half of scraping without a DOM: entity decoding, tag stripping,
//! attribute reading, relative URL resolution, link/meta extraction and paging.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

pub fn decode_entities(text: &str) -> String {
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
        let decoded = match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            entity => entity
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

/// Removes tags and collapses whitespace, as a reader view would.
pub fn strip_tags(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            i += 1;
            out.push(' ');
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    decode_entities(&collapsed)
}

/// Reads `name=value` attributes from a start tag, lowercasing their names.
pub fn parse_attributes(tag: &str) -> BTreeMap<String, String> {
    let bytes = tag.as_bytes();
    let mut map = BTreeMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && ((bytes[i] as char).is_whitespace() || matches!(bytes[i], b'/' | b'>')) {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b':')) {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = tag[start..i].to_lowercase();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && (bytes[i] as char).is_whitespace() {
                i += 1;
            }
            let value = if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                let quote = bytes[i];
                i += 1;
                let value_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let value = tag[value_start..i].to_string();
                i += 1;
                value
            } else {
                let value_start = i;
                while i < bytes.len() && !(bytes[i] as char).is_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                tag[value_start..i].to_string()
            };
            map.insert(name, decode_entities(&value));
        } else {
            map.insert(name, String::new());
        }
    }
    map
}

fn origin(url: &str) -> String {
    if let Some(scheme_end) = url.find("://") {
        let rest = &url[scheme_end + 3..];
        let host_end = rest.find('/').map(|at| scheme_end + 3 + at).unwrap_or(url.len());
        return url[..host_end].to_string();
    }
    String::new()
}

/// Resolves a possibly relative href against a base URL.
pub fn resolve_url(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return base.to_string();
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.split("://").next().unwrap_or("https");
        return format!("{}://{}", scheme, rest);
    }
    if href.starts_with('/') {
        return format!("{}{}", origin(base), href);
    }
    match base.rfind('/') {
        Some(at) if at > base.find("://").map(|s| s + 2).unwrap_or(0) => {
            format!("{}{}", &base[..at + 1], href)
        }
        _ => format!("{}/{}", base.trim_end_matches('/'), href),
    }
}

fn start_tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let bytes = html.as_bytes();
    let needle = name.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + needle.len() + 1 < bytes.len() {
        if bytes[i] == b'<' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                j += 1;
            }
            let matches = bytes.len() >= j + needle.len()
                && bytes[j..j + needle.len()].eq_ignore_ascii_case(needle)
                && bytes
                    .get(j + needle.len())
                    .map(|b| (*b as char).is_whitespace() || *b == b'>' || *b == b'/')
                    .unwrap_or(false);
            if matches {
                if let Some(close) = html[j..].find('>') {
                    out.push(&html[i..j + close + 1]);
                    i = j + close + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

pub fn extract_links(html: &str, base: &str) -> Vec<String> {
    let mut links = Vec::new();
    for tag in start_tags(html, "a") {
        let attrs = parse_attributes(tag);
        if let Some(href) = attrs.get("href") {
            if !href.is_empty() && !href.starts_with('#') && !href.starts_with("mailto:") {
                links.push(resolve_url(base, href));
            }
        }
    }
    links
}

/// Collects `<meta name|property="..." content="...">` into a map.
pub fn extract_meta(html: &str) -> BTreeMap<String, String> {
    let mut meta = BTreeMap::new();
    for tag in start_tags(html, "meta") {
        let attrs = parse_attributes(tag);
        let key = attrs.get("name").or_else(|| attrs.get("property")).cloned().unwrap_or_default();
        if let (false, Some(content)) = (key.is_empty(), attrs.get("content")) {
            meta.insert(key.to_lowercase(), content.clone());
        }
    }
    meta
}

/// Finds the next-page link from `<link rel="next">` or `<a rel="next">`.
pub fn next_page(html: &str, base: &str) -> Option<String> {
    for name in ["link", "a"] {
        for tag in start_tags(html, name) {
            let attrs = parse_attributes(tag);
            let rel = attrs.get("rel").map(|value| value.to_lowercase()).unwrap_or_default();
            if rel.split_whitespace().any(|token| token == "next") {
                if let Some(href) = attrs.get("href") {
                    return Some(resolve_url(base, href));
                }
            }
        }
    }
    None
}

pub fn dedupe_urls(urls: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in urls {
        if !out.contains(url) {
            out.push(url.clone());
        }
    }
    out
}

pub const PAGE: &str = "<html><head><title>T &amp; T</title><meta name=\"description\" content=\"a &lt;b&gt;\"><link rel=\"next\" href=\"/page/2\"></head><body><p>Hello <b>world</b></p><a href=\"/one\">One</a><a href='two.html'>Two</a><a href=\"#top\">Top</a></body></html>";

pub struct ScraperApp;

impl crate::AppFeature for ScraperApp {
    fn id(&self) -> u32 {
        35
    }
    fn key(&self) -> &'static str {
        "scraper"
    }
    fn name(&self) -> &'static str {
        "Scraper"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["decodeEntities", "stripTags", "parseAttributes", "resolveUrl", "extractLinks", "extractMeta", "nextPage", "dedupeUrls"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Parsing is real; the host fetches the pages."
    }
    fn run(&self, c: &mut Checks) {
        c.eq_str("entities are decoded", &decode_entities("a &amp; b &#65;"), "a & b A");
        c.eq_str("an unknown entity is left alone", &decode_entities("a &bogus; b"), "a &bogus; b");
        c.eq_str("tags are stripped", &strip_tags("<p>Hello <b>world</b></p>"), "Hello world");
        c.eq_str("whitespace is collapsed", &strip_tags("a\n\n   b"), "a b");

        let attrs = parse_attributes("<a href=\"/x\" class='y' disabled data-id=7>");
        c.eq_str("a quoted attribute is read", attrs.get("href").map(|s| s.as_str()).unwrap_or(""), "/x");
        c.eq_str("a single-quoted attribute is read", attrs.get("class").map(|s| s.as_str()).unwrap_or(""), "y");
        c.ok("a bare attribute is present", attrs.contains_key("disabled"));
        c.eq_str("an unquoted attribute is read", attrs.get("data-id").map(|s| s.as_str()).unwrap_or(""), "7");

        c.eq_str("an absolute URL is untouched", &resolve_url("https://e.com/a/b", "https://x.com/y"), "https://x.com/y");
        c.eq_str("a root-relative URL keeps the origin", &resolve_url("https://e.com/a/b", "/c"), "https://e.com/c");
        c.eq_str("a relative URL resolves against the directory", &resolve_url("https://e.com/a/b", "c.html"), "https://e.com/a/c.html");
        c.eq_str("a protocol-relative URL keeps the scheme", &resolve_url("https://e.com/a", "//cdn.e.com/x"), "https://cdn.e.com/x");

        let links = extract_links(PAGE, "https://e.com/index.html");
        c.eq_usize("links are extracted and resolved", links.len(), 2);
        c.eq_str("a root-relative link resolves", links.first().map(|s| s.as_str()).unwrap_or(""), "https://e.com/one");
        c.eq_str("a relative link resolves", links.get(1).map(|s| s.as_str()).unwrap_or(""), "https://e.com/two.html");

        let meta = extract_meta(PAGE);
        c.eq_str("meta description is read", meta.get("description").map(|s| s.as_str()).unwrap_or(""), "a <b>");
        c.eq_str(
            "the next page is found",
            &next_page(PAGE, "https://e.com/index.html").unwrap_or_default(),
            "https://e.com/page/2",
        );
        c.ok("a page without a next link has none", next_page("<a href=\"/x\">x</a>", "https://e.com/").is_none());

        let urls = vec!["a".to_string(), "b".to_string(), "a".to_string()];
        c.eq_usize("duplicates are removed", dedupe_urls(&urls).len(), 2);
        c.eq_str("stripping keeps the title text", &strip_tags("<title>T &amp; T</title>"), "T & T");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ScraperApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
