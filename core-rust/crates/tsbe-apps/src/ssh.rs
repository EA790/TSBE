//! Ported from `apps/net/ssh.ts`.
//!
//! Version exchange, algorithm negotiation and binary packet framing — the
//! transport layer's own logic, with the host owning encryption.

use tsbe_core::feature::Checks;

/// Splits `SSH-2.0-OpenSSH_9.6` into protocol and software version.
pub fn parse_version(line: &str) -> Result<(String, String), String> {
    let line = line.trim();
    let rest = line.strip_prefix("SSH-").unwrap_or(line);
    let (protocol, software) = rest.split_once('-').ok_or("a version line needs a protocol and software")?;
    if protocol.is_empty() || software.is_empty() {
        return Err("a version line needs a protocol and software".to_string());
    }
    Ok((protocol.to_string(), software.to_string()))
}

/// Chooses the first client-preferred algorithm the server also offers.
pub fn negotiate(client: &[&str], server: &[&str]) -> Option<String> {
    client
        .iter()
        .find(|candidate| server.contains(candidate))
        .map(|chosen| (*chosen).to_string())
}

/// Negotiates every algorithm class in one pass.
pub fn negotiate_all(client: &[&[&str]], server: &[&[&str]]) -> Result<Vec<String>, String> {
    client
        .iter()
        .zip(server.iter())
        .map(|(client_list, server_list)| {
            negotiate(client_list, server_list).ok_or_else(|| "no common algorithm".to_string())
        })
        .collect()
}

/// Frames a binary packet: 4-byte length, padding length, payload, padding.
/// The whole packet is a multiple of eight bytes, with at least four padding bytes.
pub fn frame_packet(payload: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 8;
    let mut padding = BLOCK - ((payload.len() + 5) % BLOCK);
    if padding < 4 {
        padding += BLOCK;
    }
    let length = 1 + payload.len() + padding;
    let mut out = Vec::with_capacity(4 + length);
    out.extend_from_slice(&(length as u32).to_be_bytes());
    out.push(padding as u8);
    out.extend_from_slice(payload);
    out.extend(std::iter::repeat(0u8).take(padding));
    out
}

/// Reads framed packets, returning any trailing partial bytes.
pub fn read_packets(buffer: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut packets = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= buffer.len() {
        let length = u32::from_be_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]) as usize;
        if length == 0 || length > 1 << 20 || offset + 4 + length > buffer.len() {
            break;
        }
        let body = &buffer[offset + 4..offset + 4 + length];
        let padding = body[0] as usize;
        if padding + 1 > body.len() {
            break;
        }
        packets.push(body[1..body.len() - padding].to_vec());
        offset += 4 + length;
    }
    (packets, buffer[offset..].to_vec())
}

/// Builds channel-data packets for a payload, each with its own frame.
pub fn channel_data_packets(data: &[u8], chunk: usize) -> Vec<Vec<u8>> {
    let chunk = chunk.max(1);
    data.chunks(chunk)
        .map(|slice| {
            let mut payload = Vec::with_capacity(5 + slice.len());
            payload.push(94); // SSH_MSG_CHANNEL_DATA
            payload.extend_from_slice(&0u32.to_be_bytes());
            payload.extend_from_slice(slice);
            frame_packet(&payload)
        })
        .collect()
}

/// Applies consumed bytes to a flow-control window without underflowing.
pub fn adjust_window(window: u32, consumed: u32) -> u32 {
    window.saturating_sub(consumed)
}

pub struct SshApp;

impl crate::AppFeature for SshApp {
    fn id(&self) -> u32 {
        30
    }
    fn key(&self) -> &'static str {
        "ssh"
    }
    fn name(&self) -> &'static str {
        "SSH"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseVersion", "negotiate", "negotiateAll", "framePacket", "readPackets", "channelDataPackets", "adjustWindow"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Protocol framing and negotiation are real; the host terminates the encrypted stream."
    }
    fn run(&self, c: &mut Checks) {
        let (protocol, software) = parse_version("SSH-2.0-OpenSSH_9.6").unwrap_or_default();
        c.eq_str("the protocol version is read", &protocol, "2.0");
        c.eq_str("and the software version", &software, "OpenSSH_9.6");
        c.ok("a version with no protocol part is refused", parse_version("SSH-2.0").is_err());

        c.eq_str(
            "the client's first preference wins",
            &negotiate(&["curve25519-sha256", "ecdh-sha2-nistp256"], &["ecdh-sha2-nistp256", "curve25519-sha256"])
                .unwrap_or_default(),
            "curve25519-sha256",
        );
        c.ok(
            "with no common algorithm there is none",
            negotiate(&["a"], &["b"]).is_none(),
        );
        let all = negotiate_all(
            &[&["a", "b"], &["x"], &["p", "q"]],
            &[&["b", "a"], &["x"], &["q"]],
        )
        .unwrap_or_default();
        c.eq_str("every class is negotiated", &all.join(","), "a,x,q");
        c.ok(
            "a class with no overlap fails",
            negotiate_all(&[&["a"]], &[&["b"]]).is_err(),
        );

        let framed = frame_packet(b"hello");
        c.eq_usize("a frame declares its length", u32::from_be_bytes([
            framed[0], framed[1], framed[2], framed[3],
        ]) as usize, framed.len() - 4);
        c.eq_usize("the whole frame is a multiple of eight", framed.len() % 8, 0);
        c.ok("at least four padding bytes are added", framed[4] >= 4);
        let (packets, rest) = read_packets(&framed);
        c.eq_usize("a frame reads back once", packets.len(), 1);
        c.eq_str(
            "with its payload intact",
            &packets.first().map(|p| String::from_utf8_lossy(p).to_string()).unwrap_or_default(),
            "hello",
        );
        c.eq_usize("and no remainder", rest.len(), 0);

        let joined = [frame_packet(b"one"), frame_packet(b"two")].concat();
        c.eq_usize("concatenated frames both read", read_packets(&joined).0.len(), 2);
        let (_, partial) = read_packets(&joined[..6]);
        c.eq_usize("a partial frame waits for more bytes", partial.len(), 6);

        let data_packets = channel_data_packets(b"abcdef", 2);
        c.eq_usize("a payload chunks into packets", data_packets.len(), 3);
        c.eq_usize(
            "each chunk is a channel-data message",
            read_packets(&data_packets[0]).0.first().map(|p| p[0]).unwrap_or(0) as usize,
            94,
        );
        c.eq_usize("window adjustment never underflows", adjust_window(10, 25) as usize, 0);
        c.eq_usize("and subtracts when possible", adjust_window(30, 25) as usize, 5);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SshApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
