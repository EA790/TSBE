//! Byte helpers shared by the app features, ported from `apps/core/bytes.ts`.
//!
//! Implemented here rather than taken from a platform global: the core compiles
//! with no ambient host types, so a feature never depends on what the runtime
//! happens to ship.

const HEX: &[u8; 16] = b"0123456789abcdef";
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// UTF-8 decode. Malformed sequences become U+FFFD rather than panicking.
pub fn utf8_decode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 < 0x80 {
            out.push(b0 as char);
            i += 1;
            continue;
        }
        let (need, mut code, min) = if (0xc2..=0xdf).contains(&b0) {
            (1, (b0 & 0x1f) as u32, 0x80u32)
        } else if (0xe0..=0xef).contains(&b0) {
            (2, (b0 & 0x0f) as u32, 0x800)
        } else if (0xf0..=0xf4).contains(&b0) {
            (3, (b0 & 0x07) as u32, 0x10000)
        } else {
            out.push('\u{fffd}');
            i += 1;
            continue;
        };
        if i + need >= bytes.len() + 1 {
            out.push('\u{fffd}');
            break;
        }
        let mut valid = true;
        for k in 1..=need {
            let b = bytes[i + k];
            if (b & 0xc0) != 0x80 {
                valid = false;
                break;
            }
            code = (code << 6) | (b & 63) as u32;
        }
        if !valid || code < min || code > 0x10ffff {
            out.push('\u{fffd}');
            i += 1;
            continue;
        }
        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
        i += need + 1;
    }
    out
}

pub fn utf8_encode(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// Lowercase hex.
pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
    out
}

pub fn from_hex(text: &str) -> Vec<u8> {
    let digits: Vec<char> = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    digits
        .chunks(2)
        .filter(|pair| pair.len() == 2)
        .map(|pair| {
            u8::from_str_radix(&pair.iter().collect::<String>(), 16).unwrap_or(0)
        })
        .collect()
}

pub fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let a = bytes[i] as i32;
        let b = if i + 1 < bytes.len() { bytes[i + 1] as i32 } else { -1 };
        let c = if i + 2 < bytes.len() { bytes[i + 2] as i32 } else { -1 };
        out.push(B64[(a >> 2) as usize] as char);
        out.push(B64[(((a & 3) << 4) | if b < 0 { 0 } else { b >> 4 }) as usize] as char);
        out.push(if b < 0 {
            '='
        } else {
            B64[(((b & 15) << 2) | if c < 0 { 0 } else { c >> 6 }) as usize] as char
        });
        out.push(if c < 0 { '=' } else { B64[(c & 63) as usize] as char });
        i += 3;
    }
    out
}

pub fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut i = 0;
    while i < clean.len() {
        let at = |index: usize| -> i32 {
            clean
                .get(index)
                .and_then(|b| B64.iter().position(|v| v == b))
                .map(|p| p as i32)
                .unwrap_or(-1)
        };
        let a = at(i);
        let b = at(i + 1);
        let c = at(i + 2);
        let d = at(i + 3);
        if a < 0 || b < 0 {
            return Err("invalid base64 payload".to_string());
        }
        out.push(((a << 2) | (b >> 4)) as u8);
        if c >= 0 {
            out.push((((b & 15) << 4) | (c >> 2)) as u8);
        }
        if d >= 0 {
            out.push((((c & 3) << 6) | d) as u8);
        }
        i += 4;
    }
    Ok(out)
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for i in 0..256 {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        table[i] = c;
    }
    table
}

/// CRC-32 (IEEE 802.3), the checksum ZIP and PNG use.
pub fn crc32(bytes: &[u8], seed: u32) -> u32 {
    let table = crc_table();
    let mut crc = seed ^ 0xffff_ffff;
    for b in bytes {
        crc = (crc >> 8) ^ table[((crc ^ *b as u32) & 0xff) as usize];
    }
    crc ^ 0xffff_ffff
}

pub fn bytes_equal(a: &[u8], b: &[u8]) -> bool {
    a == b
}
