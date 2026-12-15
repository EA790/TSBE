//! Ported from `apps/net/torrent.ts`.
//!
//! Bencoding, a metainfo reader, magnet links, block request planning and the
//! peer wire message frame — the parts a client does before any payload moves.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub enum BValue {
    Int(i64),
    Str(Vec<u8>),
    List(Vec<BValue>),
    Dict(BTreeMap<String, BValue>),
}

pub fn bencode(value: &BValue) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

fn encode_into(value: &BValue, out: &mut Vec<u8>) {
    match value {
        BValue::Int(number) => {
            out.push(b'i');
            out.extend_from_slice(number.to_string().as_bytes());
            out.push(b'e');
        }
        BValue::Str(bytes) => {
            out.extend_from_slice(bytes.len().to_string().as_bytes());
            out.push(b':');
            out.extend_from_slice(bytes);
        }
        BValue::List(items) => {
            out.push(b'l');
            for item in items {
                encode_into(item, out);
            }
            out.push(b'e');
        }
        BValue::Dict(map) => {
            out.push(b'd');
            for (key, item) in map {
                out.extend_from_slice(key.len().to_string().as_bytes());
                out.push(b':');
                out.extend_from_slice(key.as_bytes());
                encode_into(item, out);
            }
            out.push(b'e');
        }
    }
}

pub fn bdecode(bytes: &[u8]) -> Result<(BValue, usize), String> {
    let mut pos = 0usize;
    let value = decode_at(bytes, &mut pos)?;
    Ok((value, pos))
}

fn decode_at(bytes: &[u8], pos: &mut usize) -> Result<BValue, String> {
    let tag = *bytes.get(*pos).ok_or("unexpected end of bencoding")?;
    match tag {
        b'i' => {
            *pos += 1;
            let end = bytes[*pos..].iter().position(|b| *b == b'e').ok_or("unterminated integer")? + *pos;
            let text = std::str::from_utf8(&bytes[*pos..end]).map_err(|_| "integer is not utf8")?;
            if text.is_empty() || (text.starts_with('0') && text.len() > 1) || text.starts_with("-0") {
                return Err("an integer may not have leading zeros".to_string());
            }
            let value: i64 = text.parse().map_err(|_| "not an integer")?;
            *pos = end + 1;
            Ok(BValue::Int(value))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < bytes.len() && bytes[*pos] != b'e' {
                items.push(decode_at(bytes, pos)?);
            }
            if *pos >= bytes.len() {
                return Err("unterminated list".to_string());
            }
            *pos += 1;
            Ok(BValue::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut map = BTreeMap::new();
            let mut last: Option<String> = None;
            while *pos < bytes.len() && bytes[*pos] != b'e' {
                let key = match decode_at(bytes, pos)? {
                    BValue::Str(raw) => String::from_utf8(raw).map_err(|_| "a dict key is not utf8")?,
                    _ => return Err("dict keys must be strings".to_string()),
                };
                if let Some(previous) = &last {
                    if key <= *previous {
                        return Err("dict keys must be sorted and unique".to_string());
                    }
                }
                last = Some(key.clone());
                map.insert(key, decode_at(bytes, pos)?);
            }
            if *pos >= bytes.len() {
                return Err("unterminated dict".to_string());
            }
            *pos += 1;
            Ok(BValue::Dict(map))
        }
        b'0'..=b'9' => {
            let colon = bytes[*pos..].iter().position(|b| *b == b':').ok_or("unterminated string")? + *pos;
            let length: usize = std::str::from_utf8(&bytes[*pos..colon])
                .map_err(|_| "string length is not utf8")?
                .parse()
                .map_err(|_| "not a string length")?;
            *pos = colon + 1;
            if *pos + length > bytes.len() {
                return Err("a string runs past the buffer".to_string());
            }
            let value = bytes[*pos..*pos + length].to_vec();
            *pos += length;
            Ok(BValue::Str(value))
        }
        _ => Err(format!("unexpected bencode tag {}", tag as char)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TorrentFile {
    pub path: String,
    pub length: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Torrent {
    pub name: String,
    pub piece_length: i64,
    pub piece_count: usize,
    pub total_length: i64,
    pub files: Vec<TorrentFile>,
    pub announce: String,
}

fn text_of(value: Option<&BValue>) -> String {
    match value {
        Some(BValue::Str(bytes)) => String::from_utf8_lossy(bytes).to_string(),
        _ => String::new(),
    }
}

pub fn parse_torrent(bytes: &[u8]) -> Result<Torrent, String> {
    let (root, used) = bdecode(bytes)?;
    if used != bytes.len() {
        return Err("trailing bytes after the metainfo".to_string());
    }
    let dict = match root {
        BValue::Dict(dict) => dict,
        _ => return Err("metainfo must be a dictionary".to_string()),
    };
    let info = match dict.get("info") {
        Some(BValue::Dict(info)) => info,
        _ => return Err("metainfo has no info dictionary".to_string()),
    };
    let name = text_of(info.get("name"));
    if name.is_empty() {
        return Err("the info dictionary has no name".to_string());
    }
    let piece_length = match info.get("piece length") {
        Some(BValue::Int(length)) if *length > 0 => *length,
        _ => return Err("the piece length must be positive".to_string()),
    };
    let piece_count = match info.get("pieces") {
        Some(BValue::Str(pieces)) if pieces.len() % 20 == 0 => pieces.len() / 20,
        _ => return Err("pieces must be a multiple of twenty bytes".to_string()),
    };
    let mut files = Vec::new();
    if let Some(BValue::List(entries)) = info.get("files") {
        for entry in entries {
            if let BValue::Dict(file) = entry {
                let length = match file.get("length") {
                    Some(BValue::Int(length)) => *length,
                    _ => 0,
                };
                let path = match file.get("path") {
                    Some(BValue::List(parts)) => parts
                        .iter()
                        .map(|part| text_of(Some(part)))
                        .collect::<Vec<_>>()
                        .join("/"),
                    _ => String::new(),
                };
                files.push(TorrentFile { path, length });
            }
        }
    } else if let Some(BValue::Int(length)) = info.get("length") {
        files.push(TorrentFile { path: name.clone(), length: *length });
    }
    if files.is_empty() {
        return Err("the torrent declares no files".to_string());
    }
    let total_length = files.iter().map(|file| file.length).sum();
    Ok(Torrent {
        name,
        piece_length,
        piece_count,
        total_length,
        files,
        announce: text_of(dict.get("announce")),
    })
}

pub fn magnet_link(name: &str, info_hash_hex: &str) -> String {
    let mut link = format!("magnet:?xt=urn:btih:{}&dn={}", info_hash_hex, percent_encode(name));
    link.push_str("&tr=udp%3A%2F%2Ftracker.example%3A80");
    link
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

/// Splits a piece into block requests, the last one shorter.
pub fn block_requests(piece_length: i64, block: i64) -> Result<Vec<(i64, i64)>, String> {
    if piece_length <= 0 {
        return Err("a piece must have a positive length".to_string());
    }
    if block <= 0 {
        return Err("a block must have a positive length".to_string());
    }
    let mut out = Vec::new();
    let mut offset = 0i64;
    while offset < piece_length {
        let length = block.min(piece_length - offset);
        out.push((offset, length));
        offset += length;
    }
    Ok(out)
}

/// Orders pieces by how few peers have them, then by index.
pub fn rarest_first(availability: &[u32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..availability.len()).collect();
    order.sort_by_key(|index| (availability[*index], *index));
    order
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeerMessage {
    pub id: u8,
    pub payload: Vec<u8>,
}

/// Reads length-prefixed peer messages, keeping a partial tail.
pub fn read_messages(buffer: &[u8]) -> Result<(Vec<PeerMessage>, Vec<u8>), String> {
    let mut messages = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= buffer.len() {
        let length = u32::from_be_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]) as usize;
        if length > 1 << 20 {
            return Err("a message claims an absurd length".to_string());
        }
        if offset + 4 + length > buffer.len() {
            break;
        }
        if length > 0 {
            messages.push(PeerMessage {
                id: buffer[offset + 4],
                payload: buffer[offset + 5..offset + 4 + length].to_vec(),
            });
        }
        offset += 4 + length;
    }
    Ok((messages, buffer[offset..].to_vec()))
}

pub fn fixture_torrent() -> Vec<u8> {
    let mut info = BTreeMap::new();
    info.insert("name".to_string(), BValue::Str(b"sample".to_vec()));
    info.insert("piece length".to_string(), BValue::Int(16_384));
    info.insert("pieces".to_string(), BValue::Str(vec![0u8; 40]));
    info.insert("length".to_string(), BValue::Int(100_000));
    let mut root = BTreeMap::new();
    root.insert("announce".to_string(), BValue::Str(b"udp://tracker.example:80".to_vec()));
    root.insert("info".to_string(), BValue::Dict(info));
    bencode(&BValue::Dict(root))
}

pub struct TorrentApp;

impl crate::AppFeature for TorrentApp {
    fn id(&self) -> u32 {
        34
    }
    fn key(&self) -> &'static str {
        "torrent"
    }
    fn name(&self) -> &'static str {
        "Torrent"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["bencode", "bdecode", "parseTorrent", "magnetLink", "blockRequests", "rarestFirst", "readMessages"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Metainfo and wire framing are real; the host owns sockets and disk."
    }
    fn run(&self, c: &mut Checks) {
        c.eq_str("an integer encodes", &String::from_utf8_lossy(&bencode(&BValue::Int(42))), "i42e");
        c.eq_str(
            "a string encodes with its length",
            &String::from_utf8_lossy(&bencode(&BValue::Str(b"spam".to_vec()))),
            "4:spam",
        );
        let list = BValue::List(vec![BValue::Str(b"spam".to_vec()), BValue::Int(42)]);
        c.eq_str("a list keeps its order", &String::from_utf8_lossy(&bencode(&list)), "l4:spami42ee");
        let mut map = BTreeMap::new();
        map.insert("cow".to_string(), BValue::Str(b"moo".to_vec()));
        c.eq_str("a dict is sorted by key", &String::from_utf8_lossy(&bencode(&BValue::Dict(map))), "d3:cow3:mooe");

        let (decoded, used) = bdecode(b"d4:name4:test4:sizei5ee").unwrap_or((BValue::Int(0), 0));
        c.eq_usize("a dict decodes in full", used, 23);
        c.ok(
            "and its values are readable",
            matches!(&decoded, BValue::Dict(map) if map.get("name") == Some(&BValue::Str(b"test".to_vec()))),
        );
        c.ok("bad leading zeros are rejected", bdecode(b"i03e").is_err());
        c.ok("a short string is rejected", bdecode(b"5:abc").is_err());
        c.ok("an unsorted dict is rejected", bdecode(b"d1:b0:1:a0:e").is_err());

        let torrent = parse_torrent(&fixture_torrent());
        let info = torrent.clone().unwrap_or(Torrent {
            name: String::new(),
            piece_length: 0,
            piece_count: 0,
            total_length: 0,
            files: Vec::new(),
            announce: String::new(),
        });
        c.eq_str("the torrent name is read", &info.name, "sample");
        c.eq_usize("the piece length is read", info.piece_length as usize, 16_384);
        c.eq_usize("pieces are counted by twenty-byte hash", info.piece_count, 2);
        c.eq_usize("a single-file torrent reports its length", info.total_length as usize, 100_000);
        c.eq_usize("and one file entry", info.files.len(), 1);
        c.ok("a truncated metainfo is refused", parse_torrent(&fixture_torrent()[..20]).is_err());

        c.ok(
            "a magnet link names the info hash",
            magnet_link("sample", "0123456789abcdef0123456789abcdef01234567").contains("xt=urn:btih:0123456789abcdef"),
        );
        c.ok("and the display name is escaped", magnet_link("my file", "ab").contains("dn=my%20file"));

        let blocks = block_requests(40_000, 16_384).unwrap_or_default();
        c.eq_usize("a piece splits into blocks", blocks.len(), 3);
        c.eq_usize("the last block is shorter", blocks.last().map(|b| b.1).unwrap_or(0) as usize, 7_232);
        c.eq_usize("blocks are contiguous", blocks.get(1).map(|b| b.0).unwrap_or(0) as usize, 16_384);
        c.ok("a zero piece is rejected", block_requests(0, 16_384).is_err());

        c.eq_str(
            "rarest-first puts the least available piece first",
            &rarest_first(&[5, 1, 9, 1]).iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","),
            "1,3,0,2",
        );

        let mut wire = Vec::new();
        for (id, payload) in [(0u8, vec![5u8, 1, 2, 3, 4][..].to_vec()), (7u8, b"piece".to_vec())] {
            wire.extend_from_slice(&((1 + payload.len()) as u32).to_be_bytes());
            wire.push(id);
            wire.extend_from_slice(&payload);
        }
        let (messages, rest) = read_messages(&wire).unwrap_or_default();
        c.eq_usize("both peer messages are read", messages.len(), 2);
        c.eq_usize("their ids are preserved", messages.get(1).map(|m| m.id).unwrap_or(0) as usize, 7);
        c.eq_usize("the payload is preserved", messages.get(1).map(|m| m.payload.len()).unwrap_or(0), 5);
        c.eq_usize("nothing is left over", rest.len(), 0);
        c.eq_usize("a partial message waits", read_messages(&wire[..3]).unwrap_or_default().1.len(), 3);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::TorrentApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
