//! Ported from `apps/files/fileParser.ts`.
//!
//! Identifies a file from its bytes rather than its name. A table of
//! `(offset, magic)` signatures covers the formats a phone meets, and where the
//! header carries cheap metadata (PNG/GIF/BMP dimensions, PDF version) it is
//! decoded too. Anything without a signature is sniffed as text and finally
//! reported as unknown rather than guessed.

use std::collections::BTreeMap;
use tsbe_core::feature::Checks;

use crate::bytes::utf8_decode;

#[derive(Clone, Debug, PartialEq)]
pub struct FileType {
    pub mime: &'static str,
    pub ext: &'static str,
    pub category: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    Num(f64),
    Text(String),
}

pub type Details = BTreeMap<&'static str, Detail>;

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedFile {
    pub mime: &'static str,
    pub ext: &'static str,
    pub category: &'static str,
    pub confidence: f64,
    pub details: Details,
    pub size: usize,
}

const fn t(mime: &'static str, ext: &'static str, category: &'static str) -> FileType {
    FileType {
        mime,
        ext,
        category,
    }
}

struct Signature {
    offset: usize,
    magic: &'static [u8],
    also: Option<(usize, &'static [u8])>,
    type_: FileType,
}

/// Order matters: the first match wins, so container subtypes (`ftyp`, RIFF)
/// come after the formats they would otherwise shadow.
const SIGNATURES: &[Signature] = &[
    Signature { offset: 0, magic: &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], also: None, type_: t("image/png", "png", "image") },
    Signature { offset: 0, magic: &[0xff, 0xd8, 0xff], also: None, type_: t("image/jpeg", "jpg", "image") },
    Signature { offset: 0, magic: &[0x47, 0x49, 0x46, 0x38], also: None, type_: t("image/gif", "gif", "image") },
    Signature { offset: 0, magic: &[0x42, 0x4d], also: None, type_: t("image/bmp", "bmp", "image") },
    Signature { offset: 0, magic: &[0x49, 0x49, 0x2a, 0x00], also: None, type_: t("image/tiff", "tiff", "image") },
    Signature { offset: 0, magic: b"RIFF", also: Some((8, b"WEBP")), type_: t("image/webp", "webp", "image") },
    Signature { offset: 0, magic: b"RIFF", also: Some((8, b"WAVE")), type_: t("audio/wav", "wav", "audio") },
    Signature { offset: 0, magic: b"%PDF-", also: None, type_: t("application/pdf", "pdf", "document") },
    Signature { offset: 0, magic: &[0x50, 0x4b, 0x03, 0x04], also: None, type_: t("application/zip", "zip", "archive") },
    Signature { offset: 0, magic: &[0x1f, 0x8b], also: None, type_: t("application/gzip", "gz", "archive") },
    Signature { offset: 0, magic: b"SQLite f", also: None, type_: t("application/vnd.sqlite3", "sqlite", "data") },
    Signature { offset: 0, magic: b"\x7fELF", also: None, type_: t("application/x-elf", "elf", "executable") },
    Signature { offset: 0, magic: b"glTF", also: None, type_: t("model/gltf-binary", "glb", "data") },
    Signature { offset: 4, magic: b"ftyp", also: None, type_: t("video/mp4", "mp4", "video") },
    Signature { offset: 0, magic: b"OggS", also: None, type_: t("audio/ogg", "ogg", "audio") },
    Signature { offset: 0, magic: b"fLaC", also: None, type_: t("audio/flac", "flac", "audio") },
    Signature { offset: 0, magic: b"ID3", also: None, type_: t("audio/mpeg", "mp3", "audio") },
];

const TEXTUAL: FileType = t("text/plain", "txt", "text");
const JSONISH: FileType = t("application/json", "json", "data");
const UNKNOWN: FileType = t("application/octet-stream", "bin", "unknown");

fn matches(bytes: &[u8], offset: usize, magic: &[u8]) -> bool {
    if bytes.len() < offset + magic.len() {
        return false;
    }
    bytes[offset..offset + magic.len()] == *magic
}

fn detect(bytes: &[u8]) -> Option<FileType> {
    SIGNATURES.iter().find_map(|signature| {
        if !matches(bytes, signature.offset, signature.magic) {
            return None;
        }
        if let Some((offset, magic)) = signature.also {
            if !matches(bytes, offset, magic) {
                return None;
            }
        }
        Some(signature.type_.clone())
    })
}

fn printable_ratio(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let mut good = 0usize;
    for ch in text.chars() {
        let code = ch as u32;
        if code == 0xfffd {
            continue;
        }
        if code == 9 || code == 10 || code == 13 {
            good += 1;
        } else if code >= 32 && code != 0x7f {
            good += 1;
        }
    }
    let total = text.chars().count();
    good as f64 / total as f64
}

fn u32be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u16be(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

/// Header facts for the formats that expose them cheaply. A truncated header is
/// not an error: whatever could be read is reported.
fn details_for(bytes: &[u8], type_: &FileType) -> Details {
    let mut details = Details::new();
    match type_.mime {
        "image/png" if bytes.len() >= 24 => {
            if let (Some(width), Some(height)) = (u32be(bytes, 16), u32be(bytes, 20)) {
                details.insert("width", Detail::Num(width as f64));
                details.insert("height", Detail::Num(height as f64));
            }
        }
        "image/gif" if bytes.len() >= 10 => {
            if let (Some(width), Some(height)) = (u16be(bytes, 6), u16be(bytes, 8)) {
                details.insert("width", Detail::Num(width as f64));
                details.insert("height", Detail::Num(height as f64));
            }
        }
        "image/bmp" if bytes.len() >= 26 => {
            if let (Some(width), Some(height)) = (u32be(bytes, 18), u32be(bytes, 22)) {
                details.insert("width", Detail::Num(width as f64));
                details.insert("height", Detail::Num(height as f64));
            }
        }
        "application/pdf" => {
            let text = utf8_decode(&bytes[..bytes.len().min(1024)]);
            if let Some(rest) = text.strip_prefix("%PDF-") {
                let version: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if version.contains('.') {
                    details.insert("version", Detail::Text(version));
                }
            }
        }
        "audio/wav" => {
            details.insert("chunks", Detail::Num(1.0));
        }
        "application/zip" => {
            // Count local file headers: enough to report "how many entries".
            let mut entries = 0usize;
            for window in bytes.windows(4) {
                if window == [0x50, 0x4b, 0x03, 0x04] {
                    entries += 1;
                }
            }
            details.insert("entries", Detail::Num(entries as f64));
        }
        _ => {}
    }
    details
}

fn num(details: &Details, key: &str) -> f64 {
    match details.get(key) {
        Some(Detail::Num(value)) => *value,
        _ => 0.0,
    }
}

/// Lenient JSON check: enough to separate a JSON document from prose, without a
/// parser dependency. Strings must be quoted and containers must be balanced.
fn looks_like_json(text: &str) -> bool {
    let trimmed = text.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return false;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for ch in trimmed.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !in_string
}

/// Classifies a buffer. Never panics for short input; an empty buffer is simply
/// unknown, which is the honest answer.
pub fn parse_file(bytes: &[u8]) -> ParsedFile {
    if bytes.is_empty() {
        return ParsedFile {
            mime: UNKNOWN.mime,
            ext: UNKNOWN.ext,
            category: UNKNOWN.category,
            confidence: 0.0,
            details: Details::new(),
            size: 0,
        };
    }
    if let Some(type_) = detect(bytes) {
        let details = details_for(bytes, &type_);
        return ParsedFile {
            mime: type_.mime,
            ext: type_.ext,
            category: type_.category,
            confidence: 1.0,
            details,
            size: bytes.len(),
        };
    }

    let sample = utf8_decode(&bytes[..bytes.len().min(4096)]);
    let ratio = printable_ratio(&sample);
    if ratio >= 0.95 {
        if looks_like_json(&utf8_decode(bytes)) {
            let mut details = Details::new();
            details.insert("text", Detail::Text("json".to_string()));
            return ParsedFile {
                mime: JSONISH.mime,
                ext: JSONISH.ext,
                category: JSONISH.category,
                confidence: 0.9,
                details,
                size: bytes.len(),
            };
        }
        let mut details = Details::new();
        details.insert("lines", Detail::Num(sample.split('\n').count() as f64));
        return ParsedFile {
            mime: TEXTUAL.mime,
            ext: TEXTUAL.ext,
            category: TEXTUAL.category,
            confidence: 0.8,
            details,
            size: bytes.len(),
        };
    }

    let mut details = Details::new();
    details.insert("printable", Detail::Num((ratio * 100.0).round() / 100.0));
    ParsedFile {
        mime: UNKNOWN.mime,
        ext: UNKNOWN.ext,
        category: UNKNOWN.category,
        confidence: 0.0,
        details,
        size: bytes.len(),
    }
}

pub struct FileParserApp;

impl crate::AppFeature for FileParserApp {
    fn id(&self) -> u32 {
        1
    }
    fn key(&self) -> &'static str {
        "file-parser"
    }
    fn name(&self) -> &'static str {
        "File Parser"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseFile", "detect"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure byte parsing; callers pass the file contents."
    }
    fn run(&self, c: &mut Checks) {
        let png = parse_file(&[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0,
            0, 3, 0x20, 0, 0, 1, 0xc4,
        ]);
        c.eq_str("a PNG header is recognised", png.mime, "image/png");
        c.eq_str("the category follows the type", png.category, "image");
        c.close("PNG width is read from IHDR", num(&png.details, "width"), 800.0, 1e-9);
        c.close("PNG height is read from IHDR", num(&png.details, "height"), 452.0, 1e-9);
        c.close("a magic match is certain", png.confidence, 1.0, 1e-9);

        c.eq_str(
            "PDF is recognised",
            parse_file(&[0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x37]).ext,
            "pdf",
        );
        c.eq_str(
            "ZIP is an archive",
            parse_file(&[0x50, 0x4b, 3, 4, 0, 0]).category,
            "archive",
        );
        c.eq_str(
            "the audio feature can feed WAV through the same parser",
            parse_file(b"RIFF\0\0\0\0WAVE").mime,
            "audio/wav",
        );
        c.eq_str(
            "MP4 is found at offset four",
            parse_file(&[0, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70]).ext,
            "mp4",
        );

        let text = parse_file(b"hello\nworld\n");
        c.eq_str("printable bytes are text", text.mime, "text/plain");
        c.close("line count is reported", num(&text.details, "lines"), 3.0, 1e-9);
        c.ok("a sniffed type is less certain than a magic one", text.confidence < 1.0);

        let json = parse_file(b"{\"a\":1}");
        c.eq_str("valid JSON is detected as data", json.ext, "json");

        let binary = parse_file(&[0, 1, 2, 3, 0xff, 0xfe, 0, 0x10, 0x80, 0x81]);
        c.eq_str("high-entropy bytes are not guessed", binary.category, "unknown");
        c.close("an unknown file has no confidence", binary.confidence, 0.0, 1e-9);

        c.eq_str("an empty file is unknown, not an error", parse_file(&[]).ext, "bin");
        c.eq_str(
            "a truncated header is not trusted",
            parse_file(&[0x89, 0x50]).category,
            "unknown",
        );

        c.eq_str(
            "RIFF+WEBP is told apart from RIFF+WAVE",
            parse_file(b"RIFF\0\0\0\0WEBP").ext,
            "webp",
        );
        c.eq_str(
            "RIFF+WAVE stays WAV",
            parse_file(b"RIFF\0\0\0\0WAVE").ext,
            "wav",
        );
        c.close("size is reported", parse_file(b"abc").size as f64, 3.0, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::FileParserApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
