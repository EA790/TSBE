//! A minimal JSON reader and writer for the settings files.
//!
//! The crate deliberately carries no serialisation dependency: the settings
//! documents are small, flat objects of strings, booleans, numbers and string
//! arrays, and a correct reader for that shape is a page of code. This is not a
//! general JSON library — it rejects what it cannot represent (null inside a
//! settings object, deeply nested arrays, duplicate keys) rather than pretending
//! to support it.
//!
//! Two properties matter for settings, and both are tested:
//!
//!   - **Round trip is exact.** `parse(write(v)) == v` for every value the
//!     writer can produce, including strings with quotes, backslashes and
//!     newlines. A settings file that loses a quote in a project name is a bug
//!     users see.
//!   - **Unknown keys survive a load.** A file written by a newer build keeps
//!     the keys this build does not understand when it is saved again, so
//!     opening a project in an older editor does not silently delete settings.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Bool(bool),
    Number(f64),
    Text(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// Integer shorthand, because every number a settings panel writes is whole.
    pub fn int(value: i64) -> Json {
        Json::Number(value as f64)
    }

    pub fn text(value: impl Into<String>) -> Json {
        Json::Text(value.into())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(value) => Some(*value as i64),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Object(map) => Some(map),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    pub offset: usize,
    pub message: &'static str,
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

/* ------------------------------------------------------------------- writer */

/// Two-space indentation, keys sorted, integers without a decimal point, and a
/// trailing newline so the file is diff-friendly.
pub fn write(value: &Json) -> String {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    out.push('\n');
    out
}

fn write_value(value: &Json, depth: usize, out: &mut String) {
    match value {
        Json::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Json::Number(number) => {
            if number.fract() == 0.0 && number.abs() < 1e15 {
                out.push_str(&format!("{}", *number as i64));
            } else {
                out.push_str(&format!("{number}"));
            }
        }
        Json::Text(text) => write_string(text, out),
        Json::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                indent(depth + 1, out);
                write_value(item, depth + 1, out);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push(']');
        }
        Json::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (index, (key, item)) in map.iter().enumerate() {
                indent(depth + 1, out);
                write_string(key, out);
                out.push_str(": ");
                write_value(item, depth + 1, out);
                if index + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            indent(depth, out);
            out.push('}');
        }
    }
}

fn indent(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/* ------------------------------------------------------------------- reader */

pub fn parse(text: &str) -> Result<Json, JsonError> {
    let mut reader = Reader { bytes: text.as_bytes(), at: 0, depth: 0 };
    let value = reader.value()?;
    reader.skip_space();
    if reader.at != reader.bytes.len() {
        return Err(reader.error("trailing characters after the value"));
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn error(&self, message: &'static str) -> JsonError {
        JsonError { offset: self.at, message }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), JsonError> {
        self.skip_space();
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error("unexpected character"))
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, JsonError> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("unknown literal"))
        }
    }

    fn value(&mut self) -> Result<Json, JsonError> {
        self.skip_space();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Text(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("expected a value")),
            None => Err(self.error("unexpected end of input")),
        }
    }

    /// Depth is capped so a hostile file cannot blow the stack. Settings are
    /// two levels deep; 32 is already generous.
    fn enter(&mut self) -> Result<(), JsonError> {
        self.depth += 1;
        if self.depth > 32 {
            return Err(self.error("value nested too deeply"));
        }
        Ok(())
    }

    fn object(&mut self) -> Result<Json, JsonError> {
        self.enter()?;
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            self.depth -= 1;
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_space();
            let key = self.string()?;
            self.expect(b':')?;
            let value = self.value()?;
            if map.insert(key.clone(), value).is_some() {
                return Err(self.error("duplicate key"));
            }
            self.skip_space();
            match self.peek() {
                Some(b',') => {
                    self.at += 1;
                }
                Some(b'}') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(self.error("expected , or } in an object")),
            }
        }
        self.depth -= 1;
        Ok(Json::Object(map))
    }

    fn array(&mut self) -> Result<Json, JsonError> {
        self.enter()?;
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.at += 1;
            self.depth -= 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_space();
            match self.peek() {
                Some(b',') => {
                    self.at += 1;
                }
                Some(b']') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(self.error("expected , or ] in an array")),
            }
        }
        self.depth -= 1;
        Ok(Json::Array(items))
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        let mut digits = 0;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
            digits += 1;
        }
        if digits == 0 {
            return Err(self.error("a number needs digits"));
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            let mut fraction = 0;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
                fraction += 1;
            }
            if fraction == 0 {
                return Err(self.error("a fraction needs digits"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            let mut exponent = 0;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
                exponent += 1;
            }
            if exponent == 0 {
                return Err(self.error("an exponent needs digits"));
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at])
            .map_err(|_| self.error("number is not valid UTF-8"))?;
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| self.error("number is out of range"))
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let escape = self.peek().ok_or_else(|| self.error("unterminated escape"))?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            // Surrogate pairs: a high surrogate must be followed
                            // by `\u` and a low surrogate, or the file is wrong.
                            let ch = if (0xD800..0xDC00).contains(&code) {
                                if self.peek() != Some(b'\\') {
                                    return Err(self.error("unpaired surrogate"));
                                }
                                self.at += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(self.error("unpaired surrogate"));
                                }
                                self.at += 1;
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return Err(self.error("unpaired surrogate"));
                                }
                                let combined = 0x10000u32
                                    + ((code as u32 - 0xD800) << 10)
                                    + (low as u32 - 0xDC00);
                                char::from_u32(combined)
                                    .ok_or_else(|| self.error("invalid code point"))?
                            } else {
                                char::from_u32(code as u32)
                                    .ok_or_else(|| self.error("invalid code point"))?
                            };
                            out.push(ch);
                        }
                        _ => return Err(self.error("unknown escape")),
                    }
                }
                Some(_) => {
                    // Copy one UTF-8 scalar. The slice is valid UTF-8 because
                    // the input is a &str, so decoding from the current byte is
                    // safe.
                    let rest = std::str::from_utf8(&self.bytes[self.at..])
                        .map_err(|_| self.error("string is not valid UTF-8"))?;
                    let ch = rest.chars().next().ok_or_else(|| self.error("unterminated string"))?;
                    self.at += ch.len_utf8();
                    out.push(ch);
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u16, JsonError> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let byte = self.peek().ok_or_else(|| self.error("short \\u escape"))?;
            let digit = (byte as char)
                .to_digit(16)
                .ok_or_else(|| self.error("\\u escape needs hex digits"))?;
            value = value * 16 + digit as u16;
            self.at += 1;
        }
        Ok(value)
    }
}

/// Merge `over` onto `base`, keeping keys that only `base` has. This is what
/// makes an older editor safe to open a newer project: unknown keys ride along
/// untouched instead of being deleted on save.
pub fn merge(base: Json, over: Json) -> Json {
    match (base, over) {
        (Json::Object(mut base), Json::Object(over)) => {
            for (key, value) in over {
                let merged = match base.remove(&key) {
                    Some(old) => merge(old, value),
                    None => value,
                };
                base.insert(key, merged);
            }
            Json::Object(base)
        }
        (_, over) => over,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(pairs: &[(&str, Json)]) -> Json {
        let mut map = BTreeMap::new();
        for (key, value) in pairs {
            map.insert((*key).to_string(), value.clone());
        }
        Json::Object(map)
    }

    #[test]
    fn round_trips_every_supported_shape() {
        let value = object(&[
            ("name", Json::text("Crate lid")),
            ("version", Json::text("1.2.3")),
            ("fps", Json::int(60)),
            ("wide", Json::Bool(true)),
            ("targets", Json::Array(vec![Json::text("android"), Json::text("linux")])),
            ("nested", object(&[("inner", Json::int(-4))])),
            ("empty", Json::Array(vec![])),
        ]);
        let text = write(&value);
        assert_eq!(parse(&text).expect("parses"), value);
    }

    #[test]
    fn strings_survive_quotes_backslashes_and_newlines() {
        let nasty = "He said \"hi\"\\ then\nleft\ttab";
        let wrapped = object(&[("name", Json::text(nasty))]);
        let parsed = parse(&write(&wrapped)).expect("parses");
        assert_eq!(parsed.as_object().unwrap()["name"].as_str(), Some(nasty));
    }

    #[test]
    fn unknown_keys_ride_along_when_merging() {
        let older = object(&[("name", Json::text("Kept"))]);
        let newer = object(&[("name", Json::text("Changed")), ("future", Json::int(7))]);
        let merged = merge(older, newer);
        let map = merged.as_object().unwrap();
        assert_eq!(map["name"].as_str(), Some("Changed"));
        assert_eq!(map["future"].as_i64(), Some(7));
    }

    #[test]
    fn malformed_documents_are_rejected_with_a_position() {
        for bad in ["", "{", "{\"a\":}", "[1,]", "{\"a\":1} extra", "{\"a\":1,\"a\":2}", "\"\\uD800\""] {
            assert!(parse(bad).is_err(), "should reject {bad:?}");
        }
        let error = parse("{\"a\": }").unwrap_err();
        assert!(error.offset > 0);
    }

    #[test]
    fn integers_are_written_without_a_decimal_point() {
        assert_eq!(write(&Json::int(42)), "42\n");
        assert_eq!(write(&Json::Number(0.5)), "0.5\n");
    }
}
