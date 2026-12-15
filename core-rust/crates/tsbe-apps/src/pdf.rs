//! Ported from `apps/files/pdf.ts`.
//!
//! Port in progress: the metadata below is generated from the TypeScript feature
//! so it cannot drift, and `run` must reproduce that feature's assertions.

use crate::bytes::{utf8_decode, utf8_encode};
use tsbe_core::feature::Checks;

pub struct PdfApp;

impl crate::AppFeature for PdfApp {
    fn id(&self) -> u32 {
        21
    }
    fn key(&self) -> &'static str {
        "pdf"
    }
    fn name(&self) -> &'static str {
        "PDF Reader/Writer"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["PdfBuilder.addPage", "build", "readPdf", "escapePdfText", "unescapePdfText"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Reads and writes PDF bytes in memory; the host stores the file."
    }
    fn run(&self, c: &mut Checks) {
        c.eq_str(
            "reserved characters are escaped",
            &escape_pdf_text("a(b)c\\d"),
            "a\\(b\\)c\\\\d",
        );
        c.eq_str(
            "escaping is reversible",
            &unescape_pdf_text("a\\(b\\)c\\\\d"),
            "a(b)c\\d",
        );
        c.eq_str("octal escapes decode", &unescape_pdf_text("caf\\351"), "café");

        let mut doc = PdfBuilder::new("Field Notes");
        doc.add_page(&["River crossing at dawn.", "The ford is shallow."]);
        doc.add_page(&["Supply: 3 wagons, 12 horses."]);
        c.eq_usize("pages are counted", doc.page_count(), 2);

        let bytes = doc.build();
        let parsed = read_pdf(&bytes).expect("read back");
        c.eq_str("the version is declared", &parsed.version, "1.4");
        c.eq_usize("both pages are found", parsed.page_count, 2);
        c.eq_str("first line round-trips", &parsed.pages[0].text[0], "River crossing at dawn.");
        c.eq_str("second line round-trips", &parsed.pages[0].text[1], "The ford is shallow.");
        c.eq_str(
            "the second page has its own text",
            &parsed.pages[1].text[0],
            "Supply: 3 wagons, 12 horses.",
        );
        c.eq_str(
            "the document title is readable",
            &parsed.title.clone().unwrap_or_default(),
            "Field Notes",
        );
        c.ok("the xref offset points at an xref table", parsed.xref_valid);
        c.close("the default page width is A4", parsed.pages[0].width, 595.0, 1e-9);
        c.close("the default page height is A4", parsed.pages[0].height, 842.0, 1e-9);

        // A custom page size survives.
        let mut wide = PdfBuilder::new("Wide");
        wide.add_page_sized(&["landscape"], 842.0, 595.0);
        let wide_parsed = read_pdf(&wide.build()).expect("read back");
        c.close("a custom width is kept", wide_parsed.pages[0].width, 842.0, 1e-9);
        c.close("a custom height is kept", wide_parsed.pages[0].height, 595.0, 1e-9);

        // Parentheses in content must not break the operator scan.
        let mut tricky = PdfBuilder::new("Tricky");
        tricky.add_page(&["(parenthesised) and \\ backslash"]);
        c.eq_str(
            "nested escapes survive a round-trip",
            &read_pdf(&tricky.build()).expect("read back").pages[0].text[0],
            "(parenthesised) and \\ backslash",
        );

        // An empty document still produces a valid single page.
        let mut blank = PdfBuilder::new("Document");
        c.eq_usize(
            "an empty builder emits one blank page",
            read_pdf(&blank.build()).expect("read back").page_count,
            1,
        );

        c.ok("a non-PDF is rejected", read_pdf(&utf8_encode("not a pdf")).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::PdfApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}

pub struct PdfPage {
    pub width: f64,
    pub height: f64,
    pub lines: Vec<String>,
}

/// Escapes the characters PDF string literals reserve.
pub fn escape_pdf_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let code = ch as u32;
        if ch == '\\' || ch == '(' || ch == ')' {
            out.push('\\');
            out.push(ch);
        } else if code < 32 {
            out.push_str(&format!("\\{:03o}", code));
        } else if code > 126 {
            out.push_str(&format!("\\{:03o}", code & 0xff));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Reads an escaped PDF literal back to text.
pub fn unescape_pdf_text(literal: &str) -> String {
    let chars: Vec<char> = literal.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch != '\\' {
            out.push(ch);
            i += 1;
            continue;
        }
        let next = match chars.get(i + 1) {
            Some(next) => *next,
            None => break,
        };
        match next {
            'n' => {
                out.push('\n');
                i += 2;
            }
            'r' => {
                out.push('\r');
                i += 2;
            }
            't' => {
                out.push('\t');
                i += 2;
            }
            '(' | ')' | '\\' => {
                out.push(next);
                i += 2;
            }
            '0'..='7' => {
                let mut octal = String::new();
                let mut k = i + 1;
                while k < chars.len() && octal.len() < 3 && ('0'..='7').contains(&chars[k]) {
                    octal.push(chars[k]);
                    k += 1;
                }
                let value = u32::from_str_radix(&octal, 8).unwrap_or(0);
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                i = k;
            }
            _ => {
                out.push(next);
                i += 2;
            }
        }
    }
    out
}

fn num(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{}", value)
    }
}

pub struct PdfBuilder {
    pages: Vec<PdfPage>,
    pub title: String,
}

impl PdfBuilder {
    pub fn new(title: &str) -> PdfBuilder {
        PdfBuilder { pages: Vec::new(), title: title.to_string() }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn add_page(&mut self, lines: &[&str]) {
        self.add_page_sized(lines, 595.0, 842.0);
    }

    pub fn add_page_sized(&mut self, lines: &[&str], width: f64, height: f64) {
        self.pages.push(PdfPage {
            width,
            height,
            lines: lines.iter().map(|line| line.to_string()).collect(),
        });
    }

    /// Serialises to bytes with a correct xref table.
    pub fn build(&mut self) -> Vec<u8> {
        if self.pages.is_empty() {
            self.add_page(&[]);
        }
        let mut objects: Vec<String> = Vec::new();

        // Reserve 1 = catalog, 2 = page tree, 3 = font. Pages and streams follow.
        let catalog = 1;
        let tree = 2;
        let font = 3;
        objects.push(String::new());
        objects.push(String::new());
        objects.push(String::new());

        let mut page_refs: Vec<String> = Vec::new();
        for page in &self.pages {
            let content = self.content_stream(page);
            objects.push(format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                utf8_encode(&content).len(),
                content
            ));
            let stream_number = objects.len();
            objects.push(format!(
                "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 {} {}] \
/Resources << /Font << /F1 {} 0 R >> >> /Contents {} 0 R >>",
                tree,
                num(page.width),
                num(page.height),
                font,
                stream_number
            ));
            let page_number = objects.len();
            page_refs.push(format!("{} 0 R", page_number));
        }

        objects[catalog - 1] = format!("<< /Type /Catalog /Pages {} 0 R >>", tree);
        objects[tree - 1] = format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            page_refs.join(" "),
            self.pages.len()
        );
        objects[font - 1] =
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
                .to_string();

        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets: Vec<usize> = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            let chunk = format!("{} 0 obj\n{}\nendobj\n", i + 1, body);
            out.extend_from_slice(&chunk.as_bytes());
        }

        let xref_offset = out.len();
        let mut tail = format!("xref\n0 {}\n", objects.len() + 1);
        tail.push_str("0000000000 65535 f \n");
        for offset in &offsets {
            tail.push_str(&format!("{:010} 00000 n \n", offset));
        }
        tail.push_str(&format!(
            "trailer\n<< /Size {} /Root {} 0 R ",
            objects.len() + 1,
            catalog
        ));
        tail.push_str(&format!(
            "/Info << /Title ({}) >> >>\n",
            escape_pdf_text(&self.title)
        ));
        tail.push_str(&format!("startxref\n{}\n%%EOF\n", xref_offset));
        out.extend_from_slice(tail.as_bytes());
        out
    }

    fn content_stream(&self, page: &PdfPage) -> String {
        let margin = 56;
        let leading = 18;
        let mut y = page.height - margin as f64;
        let mut parts: Vec<String> = vec!["BT".to_string(), "/F1 12 Tf".to_string()];
        for line in &page.lines {
            parts.push(format!("1 0 0 1 {} {} Tm", margin, y.round() as i64));
            parts.push(format!("({}) Tj", escape_pdf_text(line)));
            y -= leading as f64;
        }
        parts.push("ET".to_string());
        parts.join("\n")
    }
}

pub struct ParsedPage {
    pub width: f64,
    pub height: f64,
    pub text: Vec<String>,
}

pub struct ParsedPdf {
    pub version: String,
    pub page_count: usize,
    pub pages: Vec<ParsedPage>,
    pub title: Option<String>,
    /// True when the xref offsets point at real object headers.
    pub xref_valid: bool,
}

fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let mut i = from;
    while i + needle.len() <= haystack.len() {
        if &haystack[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    find_from(haystack, needle, 0)
}

/// Reads `( ... )` starting at `open`; returns the inner literal and the index
/// just past the closing parenthesis.
fn parse_literal(bytes: &[u8], open: usize) -> Option<(&[u8], usize)> {
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b')' => return Some((&bytes[open + 1..i], i + 1)),
            _ => i += 1,
        }
    }
    None
}

fn is_space(b: u8) -> bool {
    b == b' ' || b == b'\n' || b == b'\r' || b == b'\t' || b == 0x0c
}

fn skip_space(bytes: &[u8], at: usize) -> usize {
    let mut i = at;
    while i < bytes.len() && is_space(bytes[i]) {
        i += 1;
    }
    i
}

/// Extracts text operators from a page's content, in reading order.
fn text_of(content: &str) -> Vec<String> {
    let bytes = content.as_bytes();
    let mut lines = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some((inner, end)) = parse_literal(bytes, i) {
                let after = skip_space(bytes, end);
                if bytes[after..].starts_with(b"Tj") {
                    lines.push(unescape_pdf_text(&String::from_utf8_lossy(inner)));
                    i = after + 2;
                    continue;
                }
                i = end;
                continue;
            }
        } else if bytes[i] == b'[' {
            if let Some(close) = bytes[i + 1..].iter().position(|b| *b == b']').map(|p| p + i + 1) {
                let inner = &content[i + 1..close];
                let after = skip_space(bytes, close + 1);
                if bytes[after..].starts_with(b"TJ") {
                    // An array may hold several strings and kerning numbers.
                    let mut joined = String::new();
                    let inner_bytes = inner.as_bytes();
                    let mut k = 0;
                    while k < inner_bytes.len() {
                        if inner_bytes[k] == b'(' {
                            if let Some((piece, end)) = parse_literal(inner_bytes, k) {
                                joined.push_str(&unescape_pdf_text(&String::from_utf8_lossy(piece)));
                                k = end;
                                continue;
                            }
                        }
                        k += 1;
                    }
                    if !joined.is_empty() {
                        lines.push(joined);
                    }
                    i = after + 2;
                    continue;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    lines
}

fn parse_number(bytes: &[u8], at: usize) -> Option<(f64, usize)> {
    let mut i = at;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        i += 1;
    }
    if i == at {
        return None;
    }
    let text = std::str::from_utf8(&bytes[at..i]).ok()?;
    Some((text.parse::<f64>().ok()?, i))
}

fn parse_digits(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let mut i = at;
    let mut value: usize = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        value = value * 10 + (bytes[i] - b'0') as usize;
        i += 1;
    }
    if i == at {
        None
    } else {
        Some((value, i))
    }
}

/// Finds `/Key` followed by optional whitespace and returns the index after it.
fn after_key(bytes: &[u8], key: &[u8], from: usize) -> Option<usize> {
    let at = find_from(bytes, key, from)?;
    Some(skip_space(bytes, at + key.len()))
}

pub fn read_pdf(bytes: &[u8]) -> Result<ParsedPdf, String> {
    let text = utf8_decode(bytes);
    let raw = text.as_bytes();

    let header = find(raw, b"%PDF-").ok_or_else(|| "not a PDF: missing %PDF header".to_string())?;
    let mut i = header + 5;
    let major_start = i;
    while i < raw.len() && raw[i].is_ascii_digit() {
        i += 1;
    }
    if i == major_start || i >= raw.len() || raw[i] != b'.' {
        return Err("not a PDF: missing %PDF header".to_string());
    }
    i += 1;
    let minor_start = i;
    while i < raw.len() && raw[i].is_ascii_digit() {
        i += 1;
    }
    if i == minor_start {
        return Err("not a PDF: missing %PDF header".to_string());
    }
    let version = text[major_start..i].to_string();

    // Page objects, not the /Pages tree node.
    let mut page_starts: Vec<usize> = Vec::new();
    let mut cursor = 0;
    while let Some(at) = after_key(raw, b"/Type", cursor) {
        if raw[at..].starts_with(b"/Page") {
            let next = raw.get(at + 5).copied();
            let excluded = matches!(next, Some(b) if b == b's' || b.is_ascii_alphabetic());
            if !excluded {
                page_starts.push(at);
            }
        }
        cursor = at + 1;
    }
    if page_starts.is_empty() {
        return Err("PDF has no page objects".to_string());
    }

    let mut pages: Vec<ParsedPage> = Vec::new();
    for start in page_starts {
        let object_end = find_from(raw, b"endobj", start).unwrap_or(raw.len());
        let body = &text[start..object_end];

        let mut width = 595.0;
        let mut height = 842.0;
        if let Some(mut at) = after_key(body.as_bytes(), b"/MediaBox", 0) {
            if body.as_bytes().get(at) == Some(&b'[') {
                at += 1;
                let mut nums: Vec<f64> = Vec::new();
                for _ in 0..4 {
                    at = skip_space(body.as_bytes(), at);
                    match parse_number(body.as_bytes(), at) {
                        Some((value, next)) => {
                            nums.push(value);
                            at = next;
                        }
                        None => break,
                    }
                }
                if nums.len() == 4 {
                    width = nums[2] - nums[0];
                    height = nums[3] - nums[1];
                }
            }
        }

        // The content stream is referenced by number; find that object.
        let mut lines: Vec<String> = Vec::new();
        if let Some(mut at) = after_key(body.as_bytes(), b"/Contents", 0) {
            if let Some((number, next)) = parse_digits(body.as_bytes(), at) {
                at = skip_space(body.as_bytes(), next);
                if body.as_bytes()[at..].starts_with(b"0") {
                    at = skip_space(body.as_bytes(), at + 1);
                    if body.as_bytes()[at..].starts_with(b"R") {
                        let needle = format!("{} 0 obj", number);
                        if let Some(stream_start) = find(raw, needle.as_bytes()) {
                            if let Some(s) = find_from(raw, b"stream", stream_start) {
                                if let Some(e) = find_from(raw, b"endstream", s) {
                                    if e > s {
                                        lines = text_of(&text[s + 6..e]);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        pages.push(ParsedPage { width, height, text: lines });
    }

    let mut title = None;
    if let Some(at) = after_key(raw, b"/Title", 0) {
        if raw.get(at) == Some(&b'(') {
            if let Some((inner, _)) = parse_literal(raw, at) {
                title = Some(unescape_pdf_text(&String::from_utf8_lossy(inner)));
            }
        }
    }

    let mut xref_valid = false;
    if let Some(at) = after_key(raw, b"startxref", 0) {
        if let Some((offset, _)) = parse_digits(raw, at) {
            xref_valid = raw.get(offset..offset + 4) == Some(b"xref");
        }
    }

    Ok(ParsedPdf {
        version,
        page_count: pages.len(),
        pages,
        title,
        xref_valid,
    })
}
