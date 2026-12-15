//! Ported from `apps/files/compressor.ts`.
//!
//! A real LZSS codec: a 4 KiB sliding window, greedy matches of 3..18 bytes and a
//! flag byte that packs eight tokens. Output is bit-identical for identical input,
//! which is what makes it testable. The container is deliberately not gzip; what
//! this feature does provide is gzip *detection* and header decoding, so a caller
//! can tell what it has been handed before choosing a code path.

use std::collections::HashMap;
use tsbe_core::feature::Checks;

const MAGIC: u8 = 0x54; // 'T'
const WINDOW: usize = 4096;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 18;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressionStats {
    pub input: usize,
    pub output: usize,
    pub ratio: f64,
    /// Bytes removed by matches, before token overhead.
    pub matched: usize,
}

struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn new() -> Writer {
        Writer { bytes: Vec::new() }
    }
    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn u16be(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn u32be(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }
    fn patch(&mut self, index: usize, value: u8) {
        self.bytes[index] = value;
    }
}

/// LZSS-compresses a buffer into the engine's container.
pub fn compress(input: &[u8]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.u8(MAGIC);
    writer.u8(1);
    writer.u32be(input.len() as u32);

    // Hash of the next three bytes to the most recent position that had them.
    let mut heads: HashMap<u32, usize> = HashMap::new();
    let hash_at = |i: usize| -> u32 {
        ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | input[i + 2] as u32
    };

    let mut i = 0usize;
    let mut flag_index: Option<usize> = None;
    let mut flags = 0u8;
    let mut bit = 0usize;

    while i < input.len() {
        if bit == 0 {
            flag_index = Some(writer.bytes.len());
            writer.u8(0);
            flags = 0;
        }

        let mut best_length = 0usize;
        let mut best_distance = 0usize;
        if i + MIN_MATCH <= input.len() {
            let key = hash_at(i);
            if let Some(&candidate) = heads.get(&key) {
                if i - candidate <= WINDOW {
                    let limit = MAX_MATCH.min(input.len() - i);
                    let mut length = 0usize;
                    while length < limit && input[candidate + length] == input[i + length] {
                        length += 1;
                    }
                    if length >= MIN_MATCH {
                        best_length = length;
                        best_distance = i - candidate;
                    }
                }
            }
            heads.insert(key, i);
        }

        if best_length >= MIN_MATCH {
            let packed = (((best_distance - 1) << 4) | (best_length - MIN_MATCH)) as u16;
            writer.u16be(packed);
            // Index every position inside the match so later matches can find them.
            for k in 1..best_length.saturating_sub(2) {
                if i + k + MIN_MATCH <= input.len() {
                    let key = hash_at(i + k);
                    heads.insert(key, i + k);
                }
            }
            i += best_length;
            // A match token sets its flag bit.
            flags |= 1 << (7 - bit);
        } else {
            writer.u8(input[i]);
            i += 1;
        }

        bit = (bit + 1) % 8;
        if let Some(index) = flag_index {
            writer.patch(index, flags);
        }
    }

    writer.bytes
}

pub fn decompress(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.len() < 6 {
        return Err("too short to be a compressed block".to_string());
    }
    if input[0] != MAGIC {
        return Err("bad compression magic".to_string());
    }
    let version = input[1];
    if version != 1 {
        return Err(format!("unsupported compression version {version}"));
    }
    let size = u32::from_be_bytes([input[2], input[3], input[4], input[5]]) as usize;

    let mut out = vec![0u8; size];
    let mut o = 0usize;
    let mut at = 6usize;
    while o < size {
        let flags = *input.get(at).ok_or("truncated flags")?;
        at += 1;
        for b in 0..8 {
            if o >= size {
                break;
            }
            if flags & (1 << (7 - b)) != 0 {
                let hi = *input.get(at).ok_or("truncated match")? as usize;
                let lo = *input.get(at + 1).ok_or("truncated match")? as usize;
                at += 2;
                let packed = (hi << 8) | lo;
                let distance = (packed >> 4) + 1;
                let length = (packed & 15) + MIN_MATCH;
                if distance > o {
                    return Err("match points before the start of the output".to_string());
                }
                for _ in 0..length {
                    if o >= size {
                        break;
                    }
                    out[o] = out[o - distance];
                    o += 1;
                }
            } else {
                out[o] = *input.get(at).ok_or("truncated literal")?;
                at += 1;
                o += 1;
            }
        }
    }
    Ok(out)
}

pub fn compression_stats(input: &[u8], output: &[u8]) -> CompressionStats {
    let matched = if input.is_empty() {
        0
    } else {
        input.len().saturating_sub(output.len().saturating_sub(6))
    };
    CompressionStats {
        input: input.len(),
        output: output.len(),
        ratio: if input.is_empty() {
            1.0
        } else {
            output.len() as f64 / input.len() as f64
        },
        matched,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GzipHeader {
    pub method: u8,
    pub flags: u8,
    pub modified: u32,
    pub name: Option<String>,
}

/// Recognises a gzip stream and reads its header, for code-path selection.
pub fn read_gzip_header(bytes: &[u8]) -> Option<GzipHeader> {
    if bytes.len() < 10 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        return None;
    }
    let method = bytes[2];
    let flags = bytes[3];
    let modified = (bytes[4] as u32)
        | ((bytes[5] as u32) << 8)
        | ((bytes[6] as u32) << 16)
        | ((bytes[7] as u32) << 24);
    let mut name = None;
    if flags & 8 != 0 {
        let mut start = 10usize;
        if flags & 4 != 0 {
            let extra = *bytes.get(10)? as usize | ((*bytes.get(11)? as usize) << 8);
            start += 2 + extra;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end] != 0 {
            end += 1;
        }
        let mut text = String::new();
        for value in bytes.iter().take(end).skip(start) {
            text.push(*value as char);
        }
        name = Some(text);
    }
    Some(GzipHeader {
        method,
        flags,
        modified,
        name,
    })
}

fn pseudo_random(count: usize, seed: u32) -> Vec<u8> {
    let mut out = vec![0u8; count];
    let mut state = seed;
    for value in out.iter_mut() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *value = ((state >> 24) & 0xff) as u8;
    }
    out
}

pub struct CompressorApp;

impl crate::AppFeature for CompressorApp {
    fn id(&self) -> u32 {
        26
    }
    fn key(&self) -> &'static str {
        "compressor"
    }
    fn name(&self) -> &'static str {
        "Compressor"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["compress", "decompress", "compressionStats", "readGzipHeader"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure LZSS codec; file IO belongs to the host."
    }
    fn run(&self, c: &mut Checks) {
        let sample: Vec<u8> = "the quick brown fox jumps over the lazy dog. the quick brown fox jumps over the lazy dog. "
            .repeat(20)
            .into_bytes();

        c.eq_usize(
            "an empty buffer round-trips",
            decompress(&compress(&[])).map(|out| out.len()).unwrap_or(0),
            0,
        );
        c.eq_usize(
            "a single byte round-trips",
            decompress(&compress(&[7])).map(|out| out[0] as usize).unwrap_or(0),
            7,
        );

        let compressed = compress(&sample);
        let restored = decompress(&compressed).unwrap_or_default();
        c.eq_usize("the decompressed length matches", restored.len(), sample.len());
        c.ok(
            "the text round-trips byte for byte",
            restored == sample,
        );
        c.ok(
            "repetitive text compresses to under half",
            compressed.len() < sample.len() / 2,
        );

        let stats = compression_stats(&sample, &compressed);
        c.close(
            "the ratio matches the buffer sizes",
            stats.ratio,
            compressed.len() as f64 / sample.len() as f64,
            1e-9,
        );
        c.ok("matches were found", stats.matched > 0);

        // Incompressible data must still round-trip; growing slightly is acceptable.
        let noise = pseudo_random(512, 12345);
        let noise_out = decompress(&compress(&noise)).unwrap_or_default();
        c.ok("random bytes round-trip exactly", noise_out == noise);
        c.ok(
            "incompressible data grows",
            compression_stats(&noise, &compress(&noise)).ratio > 1.0,
        );

        // Runs compress very well.
        let run = vec![0x41u8; 1000];
        let run_out = compress(&run);
        // 1000 bytes at an 18-byte maximum match is ~56 tokens plus flag bytes.
        c.ok("a long run compresses to a handful of tokens", run_out.len() < 140);
        c.ok(
            "a run shrinks by more than 85 percent",
            compression_stats(&run, &run_out).ratio < 0.15,
        );
        c.eq_usize(
            "the run decompresses to full length",
            decompress(&compress(&run)).map(|out| out.len()).unwrap_or(0),
            1000,
        );

        // Determinism: same input, same bytes.
        c.ok("compression is deterministic", compress(&sample) == compress(&sample));

        // Gzip detection.
        let gzip = [0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3, 0x61, 0x2e, 0x74, 0x78, 0x74, 0];
        let header = read_gzip_header(&gzip);
        c.eq_usize(
            "gzip method is deflate",
            header.as_ref().map(|h| h.method as usize).unwrap_or(0),
            8,
        );
        c.eq_str(
            "the embedded filename is read",
            &header
                .as_ref()
                .and_then(|h| h.name.clone())
                .unwrap_or_default(),
            "a.txt",
        );
        c.ok("a non-gzip buffer is not claimed as gzip", read_gzip_header(&sample).is_none());

        c.ok("short input is rejected", decompress(&[1, 2, 3]).is_err());
        c.ok(
            "an unknown version is rejected",
            decompress(&[MAGIC, 9, 0, 0, 0, 1]).is_err(),
        );
        c.ok(
            "a match before the start is rejected",
            decompress(&[MAGIC, 1, 0, 0, 0, 4, 0x80, 0, 5]).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CompressorApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
