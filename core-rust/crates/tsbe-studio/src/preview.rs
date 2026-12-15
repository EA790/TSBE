//! preview — the built-in localhost preview server, modelled as request/response.
//!
//! The editor serves the running project over HTTP so a phone on the same Wi-Fi
//! can look at the build. That server has to get the boring things right: an
//! index for `/`, the correct content type, an ETag so a reload is cheap, byte
//! ranges so a large `.glb` can start loading before it finishes downloading,
//! and a refusal for `..` paths.
//!
//! The transport is not here. This module is the routing and header logic, and
//! the socket loop calls `handle`. That split is deliberate: the interesting
//! failures (wrong MIME, stale cache, a half-served range) are all in this code,
//! and they are testable without opening a port.
//!
//! Simplified: no compression, no TLS, no directory listing, no live-reload
//! websocket (that lives in the dev shell). Only GET, HEAD and POST are
//! distinguished; POST exists to be refused, which is what a static preview
//! should do.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
}

impl Method {
    pub fn parse(text: &str) -> Option<Method> {
        match text.to_ascii_uppercase().as_str() {
            "GET" => Some(Method::Get),
            "HEAD" => Some(Method::Head),
            "POST" => Some(Method::Post),
            _ => None,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    /// Header names are lowercased on insert, so lookup is case-insensitive
    /// without allocating on every read.
    pub headers: BTreeMap<String, String>,
}

impl Request {
    pub fn get(path: &str) -> Request {
        Request { method: Method::Get, path: path.to_string(), headers: BTreeMap::new() }
    }

    pub fn head(path: &str) -> Request {
        Request { method: Method::Head, path: path.to_string(), headers: BTreeMap::new() }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Request {
        self.headers.insert(name.to_ascii_lowercase(), value.to_string());
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16) -> Response {
        Response { status, headers: BTreeMap::new(), body: Vec::new() }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    fn with(mut self, name: &str, value: &str) -> Response {
        self.headers.insert(name.to_ascii_lowercase(), value.to_string());
        self
    }

    pub fn text(status: u16, body: &str) -> Response {
        Response::new(status)
            .with("content-type", "text/html; charset=utf-8")
            .with_body(body.as_bytes())
    }

    pub fn with_body(mut self, body: &[u8]) -> Response {
        self.body = body.to_vec();
        self.headers.insert("content-length".into(), body.len().to_string());
        self
    }
}

/// Content type for a path, by extension. A missing or unknown extension is
/// `application/octet-stream`, which makes the browser download rather than
/// guess.
pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// FNV-1a over the bytes, rendered as hex. Not a cryptographic hash: an ETag
/// only needs to change when the content changes, and FNV does that in one pass
/// with no dependency.
pub fn etag(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("\"{hash:016x}\"")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub bytes: Vec<u8>,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct PreviewServer {
    routes: BTreeMap<String, Asset>,
}

/// A byte range from a `Range: bytes=a-b` header. `None` end means "to the end".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ByteRange {
    pub start: usize,
    pub end: usize,
}

impl ByteRange {
    /// Parse `bytes=start-end`. Returns `Ok(None)` when the header is absent,
    /// `Err` when it is present but not a single satisfiable range.
    pub fn parse(header: Option<&str>, len: usize) -> Result<Option<ByteRange>, ()> {
        let Some(text) = header else {
            return Ok(None);
        };
        let spec = text.strip_prefix("bytes=").ok_or(())?;
        // Multiple ranges are legal HTTP but a preview does not need them.
        if spec.contains(',') {
            return Err(());
        }
        let (start, end) = spec.split_once('-').ok_or(())?;
        if start.is_empty() {
            // Suffix range: last N bytes.
            let n: usize = end.parse().map_err(|_| ())?;
            if n == 0 || len == 0 {
                return Err(());
            }
            return Ok(Some(ByteRange { start: len.saturating_sub(n), end: len - 1 }));
        }
        let start: usize = start.parse().map_err(|_| ())?;
        if start >= len {
            return Err(());
        }
        let end = if end.is_empty() {
            len - 1
        } else {
            end.parse::<usize>().map_err(|_| ())?.min(len - 1)
        };
        if end < start {
            return Err(());
        }
        Ok(Some(ByteRange { start, end }))
    }

    pub fn len(&self) -> usize {
        self.end - self.start + 1
    }
}

impl PreviewServer {
    pub fn new() -> PreviewServer {
        PreviewServer { routes: BTreeMap::new() }
    }

    /// Serve a project directory. Paths are absolute from the project root.
    pub fn with_project(index_html: &[u8], bundle_js: &[u8]) -> PreviewServer {
        let mut server = PreviewServer::new();
        server.insert("/index.html", index_html);
        server.insert("/bundle.js", bundle_js);
        server
    }

    pub fn insert(&mut self, path: &str, bytes: &[u8]) {
        let path = normalise(path);
        let mime = mime_for(&path).to_string();
        self.routes.insert(path, Asset { bytes: bytes.to_vec(), mime });
    }

    pub fn len(&self) -> usize {
        self.routes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    pub fn handle(&self, req: &Request) -> Response {
        if req.method == Method::Post {
            return Response::new(405)
                .with("allow", "GET, HEAD")
                .with_body(b"preview is read-only");
        }
        let raw = req.path.split('?').next().unwrap_or("/");
        if raw.split('/').any(|seg| seg == "..") {
            return Response::text(400, "bad path");
        }
        let path = normalise(raw);
        let Some(asset) = self.routes.get(&path) else {
            return Response::text(404, "not found");
        };
        let tag = etag(&asset.bytes);
        let etag_matches = req
            .header("if-none-match")
            .map(|v| v.split(',').any(|candidate| candidate.trim() == tag))
            .unwrap_or(false);
        if etag_matches {
            return Response::new(304)
                .with("etag", &tag)
                .with("cache-control", "no-cache");
        }

        let range = match ByteRange::parse(req.header("range"), asset.bytes.len()) {
            Ok(range) => range,
            Err(()) => {
                return Response::new(416)
                    .with("content-range", &format!("bytes */{}", asset.bytes.len()))
                    .with_body(b"range not satisfiable");
            }
        };

        match range {
            Some(range) => {
                let slice = &asset.bytes[range.start..=range.end];
                let mut response = Response::new(206)
                    .with("content-type", &asset.mime)
                    .with("accept-ranges", "bytes")
                    .with("etag", &tag)
                    .with(
                        "content-range",
                        &format!("bytes {}-{}/{}", range.start, range.end, asset.bytes.len()),
                    );
                if req.method == Method::Head {
                    // HEAD keeps the length but sends no body.
                    response
                        .headers
                        .insert("content-length".into(), range.len().to_string());
                    response
                } else {
                    response.with_body(slice)
                }
            }
            None => {
                let mut response = Response::new(200)
                    .with("content-type", &asset.mime)
                    .with("accept-ranges", "bytes")
                    .with("etag", &tag)
                    .with("cache-control", "no-cache");
                if req.method == Method::Head {
                    response
                        .headers
                        .insert("content-length".into(), asset.bytes.len().to_string());
                    response
                } else {
                    response.with_body(&asset.bytes)
                }
            }
        }
    }
}

/// `/` becomes `/index.html`; everything else keeps a leading slash and drops a
/// trailing one.
fn normalise(path: &str) -> String {
    if path.is_empty() || path == "/" {
        return "/index.html".to_string();
    }
    let mut out = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

pub struct PreviewFeature;

impl Feature for PreviewFeature {
    fn key(&self) -> &'static str {
        "studio.p4.preview"
    }
    fn name(&self) -> &'static str {
        "Localhost preview"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["PreviewServer::handle", "mime_for", "etag", "ByteRange::parse"]
    }
    fn run(&self, c: &mut Checks) {
        let server = PreviewServer::with_project(b"<html>game</html>", b"console.log(1)");
        c.eq_usize("two routes", server.len(), 2);
        c.ok("not empty", !server.is_empty());
        c.eq_str("html mime", mime_for("/index.html"), "text/html; charset=utf-8");
        c.eq_str("js mime", mime_for("/bundle.js"), "text/javascript; charset=utf-8");
        c.eq_str("wasm mime", mime_for("/engine.wasm"), "application/wasm");
        c.eq_str("glb mime", mime_for("/model.glb"), "model/gltf-binary");
        c.eq_str("unknown mime is binary", mime_for("/thing.xyz"), "application/octet-stream");

        // `/` serves the index.
        let index = server.handle(&Request::get("/"));
        c.eq_usize("index status", index.status as usize, 200);
        c.eq_str("index type", index.header("content-type").unwrap(), "text/html; charset=utf-8");
        c.eq_usize("index body length", index.body.len(), 17);
        c.eq_str("content-length matches", index.header("content-length").unwrap(), "17");
        c.ok("etag present", index.header("etag").is_some());
        c.eq_str("accepts ranges", index.header("accept-ranges").unwrap(), "bytes");

        // A missing path is a 404 and a traversal attempt is a 400.
        c.eq_usize("missing is 404", server.handle(&Request::get("/nope.js")).status as usize, 404);
        c.eq_usize("traversal is 400", server.handle(&Request::get("/../secret")).status as usize, 400);

        // HEAD sends headers but no body.
        let head = server.handle(&Request::head("/index.html"));
        c.eq_usize("head is 200", head.status as usize, 200);
        c.ok("head has no body", head.body.is_empty());
        c.eq_str("head keeps length", head.header("content-length").unwrap(), "17");

        // POST is refused with the allowed methods.
        let mut post = Request::get("/index.html");
        post.method = Method::Post;
        let refused = server.handle(&post);
        c.eq_usize("post is 405", refused.status as usize, 405);
        c.eq_str("allow header", refused.header("allow").unwrap(), "GET, HEAD");

        // A matching ETag is a 304 with no body.
        let tag = index.header("etag").unwrap().to_string();
        let cached = server.handle(&Request::get("/index.html").with_header("if-none-match", &tag));
        c.eq_usize("etag hits 304", cached.status as usize, 304);
        c.ok("304 has no body", cached.body.is_empty());
        let stale = server.handle(&Request::get("/index.html").with_header("if-none-match", "\"0000000000000000\""));
        c.eq_usize("stale etag is 200", stale.status as usize, 200);

        // Range requests return 206 with the right slice and headers.
        let mut ranged = Request::get("/bundle.js").with_header("range", "bytes=0-6");
        let partial = server.handle(&ranged);
        c.eq_usize("range is 206", partial.status as usize, 206);
        c.eq_str("range body", std::str::from_utf8(&partial.body).unwrap(), "console");
        c.eq_str("content-range", partial.header("content-range").unwrap(), "bytes 0-6/14");
        c.eq_str("range length", partial.header("content-length").unwrap(), "7");
        ranged = Request::get("/bundle.js").with_header("range", "bytes=-6");
        let tail = server.handle(&ranged);
        c.eq_str("suffix range", std::str::from_utf8(&tail.body).unwrap(), "log(1)"); // last 6 of "console.log(1)"
        let bad = server.handle(&Request::get("/bundle.js").with_header("range", "bytes=99-200"));
        c.eq_usize("unsatisfiable range is 416", bad.status as usize, 416);
        c.eq_str("416 content-range", bad.header("content-range").unwrap(), "bytes */14");

        // ETags change with content and are quoted hex.
        let a = etag(b"hello");
        let b = etag(b"hello!");
        c.ok("etag differs with content", a != b);
        c.eq_usize("etag is quoted hex", a.len(), 18);
        c.ok("etag starts with a quote", a.starts_with('"') && a.ends_with('"'));

        // Range parsing edge cases.
        c.ok("no header is no range", ByteRange::parse(None, 10).unwrap().is_none());
        c.ok("bad unit rejected", ByteRange::parse(Some("items=0-1"), 10).is_err());
        c.ok("open end runs to the end", ByteRange::parse(Some("bytes=5-"), 10).unwrap().unwrap().end == 9);
        c.ok("start past end rejected", ByteRange::parse(Some("bytes=10-10"), 10).is_err());
        c.eq_usize("range length", ByteRange::parse(Some("bytes=2-4"), 10).unwrap().unwrap().len(), 3);

        // Method parsing is case-insensitive; unknown methods are not guessed.
        c.ok("get parses", Method::parse("get") == Some(Method::Get));
        c.ok("unknown method rejected", Method::parse("PATCH").is_none());
        c.eq_str("method tag", Method::Head.tag(), "HEAD");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        PreviewFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn etag_is_stable_and_content_dependent() {
        assert_eq!(etag(b"abc"), etag(b"abc"));
        assert_ne!(etag(b"abc"), etag(b"abd"));
    }

    #[test]
    fn full_body_matches_a_full_range() {
        let mut server = PreviewServer::new();
        server.insert("/a.txt", b"0123456789");
        let full = server.handle(&Request::get("/a.txt"));
        let ranged = server.handle(&Request::get("/a.txt").with_header("range", "bytes=0-9"));
        assert_eq!(full.body, ranged.body);
        assert_eq!(ranged.status, 206);
    }

    #[test]
    fn sub_paths_and_query_strings_resolve() {
        let mut server = PreviewServer::new();
        server.insert("/assets/a.js", b"x");
        assert_eq!(server.handle(&Request::get("/assets/a.js?v=2")).status, 200);
        assert_eq!(server.handle(&Request::get("assets/a.js")).status, 200);
    }

    #[test]
    fn head_range_has_length_but_no_body() {
        let mut server = PreviewServer::new();
        server.insert("/a.txt", b"0123456789");
        let r = server.handle(&Request::head("/a.txt").with_header("range", "bytes=2-5"));
        assert_eq!(r.status, 206);
        assert!(r.body.is_empty());
        assert_eq!(r.header("content-length"), Some("4"));
    }
}
