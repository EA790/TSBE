//! Ported from `apps/files/fileHider.ts`.
//!
//! Stores a payload inside a carrier file without changing how the carrier opens:
//! appended after the carrier's logical end (`IEND` for PNG, last marker for
//! JPEG, simply the end otherwise) and closed with a fixed trailer so it can be
//! found again. This is *concealment*, not confidentiality — the optional key
//! only scrambles bytes. For real secrecy hide the output of AES-256-GCM.

use tsbe_core::feature::Checks;

use crate::bytes::{crc32, utf8_decode};

const MAGIC: &[u8] = b"TSBH1";
/// magic(5) + length(4) + crc(4).
const TRAILER: usize = 13;

/// FNV-1a based keystream. Obfuscation only — see the note above.
fn scramble(bytes: &[u8], key: &str) -> Vec<u8> {
    let mut state: u32 = 0x811c_9dc5;
    for ch in key.chars() {
        state = (state ^ ch as u32).wrapping_mul(0x0100_0193);
    }
    let mut out = vec![0u8; bytes.len()];
    for (i, value) in bytes.iter().enumerate() {
        state = (state ^ (i as u32 + 1)).wrapping_mul(0x0100_0193);
        out[i] = value ^ ((state >> 24) & 0xff) as u8;
    }
    out
}

/// Where a carrier's own data ends, so appended bytes are ignored by viewers.
pub fn carrier_end(bytes: &[u8]) -> usize {
    // PNG: keep everything up to and including IEND's CRC.
    if bytes.len() > 8 && bytes[0] == 0x89 && bytes[1] == 0x50 && bytes[2] == 0x4e && bytes[3] == 0x47 {
        let mut i = bytes.len() as isize - 12;
        while i >= 8 {
            let at = i as usize;
            if at + 4 <= bytes.len() && &bytes[at..at + 4] == b"IEND" {
                return at + 8; // chunk type + CRC
            }
            i -= 1;
        }
    }
    // JPEG: ends with FFD9.
    if bytes.len() > 2 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let mut i = bytes.len() as isize - 2;
        while i > 1 {
            let at = i as usize;
            if at + 2 <= bytes.len() && bytes[at] == 0xff && bytes[at + 1] == 0xd9 {
                return at + 2;
            }
            i -= 1;
        }
    }
    bytes.len()
}

#[derive(Clone, Debug, PartialEq)]
pub struct HiddenPayload {
    pub ok: bool,
    pub payload: Vec<u8>,
    /// Bytes the carrier occupied before hiding.
    pub carrier_size: usize,
    pub reason: Option<String>,
}

/// Appends `payload` to `carrier`. With a key the payload is scrambled; the
/// trailer's CRC is computed over the stored bytes so corruption is detectable.
pub fn hide(carrier: &[u8], payload: &[u8], key: &str) -> Vec<u8> {
    let end = carrier_end(carrier);
    let stored = if key.is_empty() {
        payload.to_vec()
    } else {
        scramble(payload, key)
    };
    let mut out = Vec::with_capacity(end + stored.len() + TRAILER);
    out.extend_from_slice(&carrier[..end]);
    out.extend_from_slice(&stored);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32(&stored, 0).to_le_bytes());
    out
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    let mut value = 0u32;
    for k in 0..4 {
        value |= (bytes[at + k] as u32) << (8 * k);
    }
    value
}

/// Looks for a trailer at the end of `carrier` and extracts the payload.
pub fn reveal(carrier: &[u8], key: &str) -> HiddenPayload {
    let fail = |size: usize, reason: &str| HiddenPayload {
        ok: false,
        payload: Vec::new(),
        carrier_size: size,
        reason: Some(reason.to_string()),
    };
    if carrier.len() < TRAILER {
        return fail(carrier.len(), "file is too small");
    }
    let at = carrier.len() - TRAILER;
    if &carrier[at..at + MAGIC.len()] != MAGIC {
        return fail(carrier.len(), "no hidden payload");
    }
    let length = read_u32(carrier, at + 5) as usize;
    let expected = read_u32(carrier, at + 9);
    if let Some(start) = at.checked_sub(length) {
        let stored = &carrier[start..at];
        if crc32(stored, 0) != expected {
            return fail(start, "payload is corrupt");
        }
        return HiddenPayload {
            ok: true,
            payload: if key.is_empty() {
                stored.to_vec()
            } else {
                scramble(stored, key)
            },
            carrier_size: start,
            reason: None,
        };
    }
    fail(carrier.len(), "payload length is inconsistent")
}

const PNG_FIXTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1,
    0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

pub struct FileHiderApp;

impl crate::AppFeature for FileHiderApp {
    fn id(&self) -> u32 {
        40
    }
    fn key(&self) -> &'static str {
        "file-hider"
    }
    fn name(&self) -> &'static str {
        "File Hider"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["hide", "reveal", "carrierEnd"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Transforms bytes; the host reads and writes the carrier file."
    }
    fn run(&self, c: &mut Checks) {
        let secret = b"meet at the north gate";
        let hidden = hide(PNG_FIXTURE, secret, "");

        c.ok(
            "the payload makes the file larger",
            hidden.len() > PNG_FIXTURE.len(),
        );
        c.eq_usize(
            "a PNG ends at IEND",
            carrier_end(PNG_FIXTURE),
            PNG_FIXTURE.len(),
        );
        c.ok(
            "the original image bytes are untouched, so viewers still open it",
            hidden[..PNG_FIXTURE.len()] == *PNG_FIXTURE,
        );

        let found = reveal(&hidden, "");
        c.ok("the payload is found", found.ok);
        c.eq_str("the payload round-trips", &utf8_decode(&found.payload), "meet at the north gate");
        c.eq_usize(
            "the carrier size is reported",
            found.carrier_size,
            PNG_FIXTURE.len(),
        );

        // Keyed concealment is reversible and hides the plaintext.
        let keyed = hide(PNG_FIXTURE, secret, "north");
        let keyed_bytes = &keyed[PNG_FIXTURE.len()..keyed.len() - TRAILER];
        let contains_plain = keyed_bytes
            .windows(secret.len())
            .any(|window| window == secret);
        c.ok("scrambled bytes do not contain the plaintext", !contains_plain);
        c.eq_str(
            "the key restores the payload",
            &utf8_decode(&reveal(&keyed, "north").payload),
            "meet at the north gate",
        );

        // A plain file has nothing hidden.
        let plain = reveal(PNG_FIXTURE, "");
        c.ok("a plain file reports nothing hidden", !plain.ok);
        c.eq_str(
            "the reason is explicit",
            plain.reason.as_deref().unwrap_or(""),
            "no hidden payload",
        );
        c.ok("a tiny file reports nothing hidden", !reveal(&[0; 4], "").ok);

        // Corruption is detected instead of returning garbage.
        let mut damaged = hidden.clone();
        let index = damaged.len() - 20;
        damaged[index] ^= 0xff;
        let broken = reveal(&damaged, "");
        c.ok("a corrupted payload is refused", !broken.ok);
        c.eq_str(
            "corruption is named",
            broken.reason.as_deref().unwrap_or(""),
            "payload is corrupt",
        );

        // An empty payload is legal and still detectable.
        let empty = hide(PNG_FIXTURE, &[], "");
        let empty_found = reveal(&empty, "");
        c.ok(
            "an empty payload still leaves a marker",
            empty_found.ok && empty_found.payload.is_empty(),
        );

        // Trailing bytes after IEND are dropped before hiding, so hiding twice
        // does not stack payloads.
        let twice = hide(&hidden, secret, "");
        c.eq_usize(
            "re-hiding replaces rather than stacks",
            reveal(&twice, "").payload.len(),
            secret.len(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::FileHiderApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
