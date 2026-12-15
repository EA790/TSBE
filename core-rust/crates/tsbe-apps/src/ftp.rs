//! Ported from `apps/net/ftp.ts`.
//!
//! The text half of FTP: reply codes, passive-mode addresses, MLSD facts and the
//! SFTP packet framing that replaces the second connection.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

/// Parses a (possibly multi-line) reply into its code and message.
pub fn parse_reply(input: &str) -> Result<(u16, String), String> {
    let first = input.lines().next().ok_or("empty reply")?;
    if first.len() < 3 {
        return Err("short reply".to_string());
    }
    let code: u16 = first[0..3].parse().map_err(|_| "not a numeric reply".to_string())?;
    let multiline = first.as_bytes().get(3) == Some(&b'-');
    if !multiline {
        return Ok((code, first[4.min(first.len())..].trim_start().trim().to_string()));
    }
    let mut text = first[4.min(first.len())..].to_string();
    for (index, line) in input.lines().enumerate().skip(1) {
        let last = line.starts_with(&format!("{} ", code));
        let body = if line.len() > 4 { &line[4..] } else { "" };
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(body);
        if last {
            break;
        }
        let _ = index;
    }
    Ok((code, text.trim().to_string()))
}

/// Passive address from a 227 reply: `(h1,h2,h3,h4,p1,p2)`.
pub fn parse_passive(reply: &str) -> Option<(String, u16)> {
    let open = reply.find('(')?;
    let close = reply[open..].find(')')? + open;
    let parts: Vec<u16> = reply[open + 1..close]
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    if parts.len() != 6 {
        return None;
    }
    let host = format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3]);
    Some((host, parts[4] * 256 + parts[5]))
}

/// Port from an extended passive 229 reply: `(|||port|)`.
pub fn parse_extended_passive(reply: &str) -> Option<(String, u16)> {
    let open = reply.find("(|||")? + 4;
    let close = reply[open..].find('|')? + open;
    let port: u16 = reply[open..close].trim().parse().ok()?;
    let host = reply
        .split_whitespace()
        .find(|token| token.starts_with("229"))
        .map(|_| "control-host".to_string())?;
    Some((host, port))
}

/// Byte accounting for a transfer: restart from an offset, request chunks, report progress.
#[derive(Clone, Debug)]
pub struct TransferSession {
    pub total: usize,
    pub offset: usize,
}

impl TransferSession {
    pub fn new(total: usize) -> Self {
        Self { total, offset: 0 }
    }

    pub fn resume(total: usize, offset: usize) -> Self {
        Self { total, offset: offset.min(total) }
    }

    pub fn remaining(&self) -> usize {
        self.total.saturating_sub(self.offset)
    }

    pub fn next_chunk(&self, max: usize) -> usize {
        self.remaining().min(max)
    }

    pub fn advance(&mut self, bytes: usize) -> usize {
        self.offset = (self.offset + bytes).min(self.total);
        self.offset
    }

    pub fn progress(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.offset as f64 / self.total as f64
        }
    }

    pub fn complete(&self) -> bool {
        self.offset >= self.total
    }
}

/// Parses one MLSD fact line: `type=file;size=12; name.txt`.
pub fn parse_mlsx(line: &str) -> (BTreeMap<String, String>, String) {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let mut facts = BTreeMap::new();
    let mut name = String::new();
    for (index, part) in trimmed.split(';').enumerate() {
        if index == 0 && !part.contains('=') {
            // The first token may already be the name when no facts precede it.
            continue;
        }
        if let Some((key, value)) = part.split_once('=') {
            facts.insert(key.trim().to_lowercase(), value.to_string());
        } else if part.starts_with(' ') {
            name = part.trim().to_string();
        }
    }
    if name.is_empty() {
        if let Some(rest) = trimmed.rsplit_once(' ') {
            name = rest.1.trim().to_string();
        }
    }
    (facts, name)
}

/// Frames an SFTP packet: big-endian length, type, request id, payload.
pub fn encode_sftp(id: u32, packet_type: u8, payload: &[u8]) -> Vec<u8> {
    let length = (1 + 4 + payload.len()) as u32;
    let mut out = Vec::with_capacity(4 + length as usize);
    out.extend_from_slice(&length.to_be_bytes());
    out.push(packet_type);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Reads complete SFTP packets, returning any trailing partial bytes.
pub fn read_sftp(buffer: &[u8]) -> Result<(Vec<(u8, u32, Vec<u8>)>, Vec<u8>), String> {
    let mut packets = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= buffer.len() {
        let length = u32::from_be_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]) as usize;
        if length > 1 << 20 {
            return Err("a packet claims an absurd length".to_string());
        }
        if offset + 4 + length > buffer.len() {
            break;
        }
        let body = &buffer[offset + 4..offset + 4 + length];
        if body.len() < 5 {
            return Err("a packet is too short for its type and id".to_string());
        }
        let packet_type = body[0];
        let id = u32::from_be_bytes([body[1], body[2], body[3], body[4]]);
        packets.push((packet_type, id, body[5..].to_vec()));
        offset += 4 + length;
    }
    Ok((packets, buffer[offset..].to_vec()))
}

pub struct FtpApp;

impl crate::AppFeature for FtpApp {
    fn id(&self) -> u32 {
        29
    }
    fn key(&self) -> &'static str {
        "ftp"
    }
    fn name(&self) -> &'static str {
        "FTP / SFTP"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseReply", "parsePassive", "parseExtendedPassive", "TransferSession", "parseMlsx", "encodeSftp", "readSftp"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "The protocol text and framing are real; the host owns the sockets."
    }
    fn run(&self, c: &mut Checks) {
        let (code, text) = parse_reply("220 Welcome to the server").unwrap_or((0, String::new()));
        c.eq_usize("a reply code is read", code as usize, 220);
        c.eq_str("and its message", &text, "Welcome to the server");
        let (multi, message) = parse_reply("220-first\n220-second\n220 done").unwrap_or((0, String::new()));
        c.eq_usize("a multi-line reply is accepted", multi as usize, 220);
        c.ok("multi-line text is joined", message.contains("first") && message.contains("done"));
        c.ok("a non-numeric reply is refused", parse_reply("hello").is_err());

        let passive = parse_passive("227 Entering Passive Mode (127,0,0,1,10,20).");
        c.eq_str("a passive host is decoded", &passive.clone().map(|p| p.0).unwrap_or_default(), "127.0.0.1");
        c.eq_usize("and its port is p1*256+p2", passive.map(|p| p.1).unwrap_or(0) as usize, 2580);
        c.eq_usize(
            "an extended passive port is read",
            parse_extended_passive("229 Entering Extended Passive Mode (|||6446|)").map(|p| p.1).unwrap_or(0) as usize,
            6446,
        );
        c.ok("a reply without an address has none", parse_passive("200 okay").is_none());

        let mut session = TransferSession::resume(1000, 400);
        c.eq_usize("a resumed transfer knows its remainder", session.remaining(), 600);
        c.eq_usize("chunks are capped", session.next_chunk(256), 256);
        session.advance(256);
        c.close("progress is the transferred fraction", session.progress(), 0.656, 1e-9);
        session.advance(10_000);
        c.ok("advancing past the end completes", session.complete());

        let (facts, name) = parse_mlsx("type=file;size=123;modify=20250601120000; report.txt");
        c.eq_str("an MLSD name is read", &name, "report.txt");
        c.eq_str("and its facts", facts.get("size").map(|s| s.as_str()).unwrap_or(""), "123");
        c.eq_str("the type fact too", facts.get("type").map(|s| s.as_str()).unwrap_or(""), "file");

        let packet = encode_sftp(7, 5, b"/data");
        c.eq_usize("an SFTP packet declares a big-endian length", packet.len(), 4 + 10);
        c.eq_usize(
            "the length covers type, id and payload",
            u32::from_be_bytes([packet[0], packet[1], packet[2], packet[3]]) as usize,
            10,
        );
        let joined = [packet.clone(), encode_sftp(8, 3, b"ok")].concat();
        let (packets, rest) = read_sftp(&joined).unwrap_or_default();
        c.eq_usize("both packets are read", packets.len(), 2);
        c.eq_usize("the first id is preserved", packets.first().map(|p| p.1).unwrap_or(0) as usize, 7);
        c.eq_str(
            "and its payload",
            &packets.first().map(|p| String::from_utf8_lossy(&p.2).to_string()).unwrap_or_default(),
            "/data",
        );
        c.eq_usize("nothing is left over", rest.len(), 0);
        let (_, partial) = read_sftp(&packet[..6]).unwrap_or_default();
        c.eq_usize("a partial packet is kept for the next read", partial.len(), 6);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::FtpApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
