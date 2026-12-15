//! Ported from `apps/net/dns.ts`.
//!
//! DNS wire format: name encoding with compression, query and response builders,
//! a message parser and a TTL cache.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

pub fn encode_name(name: &str) -> Result<Vec<u8>, String> {
    let trimmed = name.trim_end_matches('.');
    if trimmed.is_empty() {
        return Ok(vec![0]);
    }
    let mut out = Vec::new();
    for label in trimmed.split('.') {
        if label.is_empty() {
            return Err("a name may not contain an empty label".to_string());
        }
        if label.len() > 63 {
            return Err("a label may not exceed 63 bytes".to_string());
        }
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    if out.len() > 255 {
        return Err("a name may not exceed 255 bytes".to_string());
    }
    Ok(out)
}

fn read_name(bytes: &[u8], start: usize) -> Result<(String, usize), String> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut end: Option<usize> = None;
    let mut jumps = 0;
    loop {
        let length = *bytes.get(pos).ok_or("a name runs past the message")? as usize;
        if length == 0 {
            pos += 1;
            break;
        }
        if length & 0xc0 == 0xc0 {
            let low = *bytes.get(pos + 1).ok_or("a compression pointer is truncated")? as usize;
            let target = ((length & 0x3f) << 8) | low;
            if end.is_none() {
                end = Some(pos + 2);
            }
            jumps += 1;
            if jumps > 16 {
                return Err("a name has too many compression pointers".to_string());
            }
            pos = target;
            continue;
        }
        if length > 63 {
            return Err("a label is longer than 63 bytes".to_string());
        }
        let label = bytes
            .get(pos + 1..pos + 1 + length)
            .ok_or("a label runs past the message")?;
        labels.push(String::from_utf8_lossy(label).to_string());
        pos += 1 + length;
    }
    Ok((labels.join("."), end.unwrap_or(pos)))
}

pub fn decode_name(bytes: &[u8], pos: &mut usize) -> Result<String, String> {
    let (name, next) = read_name(bytes, *pos)?;
    *pos = next;
    Ok(name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub name: String,
    pub qtype: u16,
    pub qclass: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub name: String,
    pub rtype: u16,
    pub ttl: u32,
    pub data: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub id: u16,
    pub response: bool,
    pub questions: Vec<Question>,
    pub answers: Vec<Record>,
}

pub fn build_query(name: &str, qtype: u16, id: u16) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&0x0100u16.to_be_bytes()); // recursion desired
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&encode_name(name)?);
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    Ok(out)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

pub fn parse_message(bytes: &[u8]) -> Result<Message, String> {
    if bytes.len() < 12 {
        return Err("a message needs a twelve-byte header".to_string());
    }
    let id = u16_at(bytes, 0);
    let flags = u16_at(bytes, 2);
    let qd = u16_at(bytes, 4) as usize;
    let an = u16_at(bytes, 6) as usize;
    let mut pos = 12usize;
    let mut questions = Vec::new();
    for _ in 0..qd {
        let name = decode_name(bytes, &mut pos)?;
        if pos + 4 > bytes.len() {
            return Err("a question is truncated".to_string());
        }
        questions.push(Question {
            name,
            qtype: u16_at(bytes, pos),
            qclass: u16_at(bytes, pos + 2),
        });
        pos += 4;
    }
    let mut answers = Vec::new();
    for _ in 0..an {
        let name = decode_name(bytes, &mut pos)?;
        if pos + 10 > bytes.len() {
            return Err("an answer is truncated".to_string());
        }
        let rtype = u16_at(bytes, pos);
        let ttl = u32_at(bytes, pos + 4);
        let length = u16_at(bytes, pos + 8) as usize;
        pos += 10;
        let end = pos + length;
        if end > bytes.len() {
            return Err("answer data is truncated".to_string());
        }
        let data = match rtype {
            1 => format!("{}.{}.{}.{}", bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]),
            28 => (0..8)
                .map(|group| {
                    let at = pos + group * 2;
                    format!("{:x}", u16_at(bytes, at))
                })
                .collect::<Vec<_>>()
                .join(":"),
            16 => String::from_utf8_lossy(&bytes[pos + 1..end]).to_string(),
            2 | 5 | 12 => {
                let mut name_pos = pos;
                decode_name(bytes, &mut name_pos)?
            }
            _ => String::from_utf8_lossy(&bytes[pos..end]).to_string(),
        };
        answers.push(Record { name, rtype, ttl, data });
        pos = end;
    }
    Ok(Message {
        id,
        response: flags & 0x8000 != 0,
        questions,
        answers,
    })
}

/// Echoes a query as a response with the supplied answers, using name compression.
pub fn build_response(query: &[u8], answers: &[(u16, u32, String)]) -> Result<Vec<u8>, String> {
    let message = parse_message(query)?;
    let mut out = Vec::new();
    out.extend_from_slice(&message.id.to_be_bytes());
    out.extend_from_slice(&0x8180u16.to_be_bytes()); // QR=1, RD=1, RA=1
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    let question = message.questions.first().ok_or("a query needs a question")?;
    out.extend_from_slice(&encode_name(&question.name)?);
    out.extend_from_slice(&question.qtype.to_be_bytes());
    out.extend_from_slice(&question.qclass.to_be_bytes());
    for (rtype, ttl, data) in answers {
        out.extend_from_slice(&[0xc0, 0x0c]);
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&ttl.to_be_bytes());
        let rdata = match rtype {
            1 => data
                .split('.')
                .filter_map(|part| part.parse::<u8>().ok())
                .collect::<Vec<_>>(),
            2 | 5 | 12 => encode_name(data)?,
            _ => data.as_bytes().to_vec(),
        };
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(&rdata);
    }
    Ok(out)
}

#[derive(Clone, Debug, Default)]
pub struct DnsCache {
    entries: BTreeMap<(String, u16), (String, i64)>,
}

impl DnsCache {
    pub fn put(&mut self, name: &str, rtype: u16, data: &str, ttl_seconds: u32, now_ms: i64) {
        self.entries.insert(
            (name.to_lowercase(), rtype),
            (data.to_string(), now_ms + ttl_seconds as i64 * 1000),
        );
    }

    pub fn get(&self, name: &str, rtype: u16, now_ms: i64) -> Option<String> {
        self.entries
            .get(&(name.to_lowercase(), rtype))
            .filter(|(_, expires)| now_ms < *expires)
            .map(|(data, _)| data.clone())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn purge(&mut self, now_ms: i64) {
        self.entries.retain(|_, (_, expires)| now_ms < *expires);
    }
}

pub fn reverse_name(address: &str) -> Result<String, String> {
    let octets: Vec<&str> = address.split('.').collect();
    if octets.len() != 4 || octets.iter().any(|octet| octet.parse::<u8>().is_err()) {
        return Err("an IPv4 address needs four octets".to_string());
    }
    Ok(format!("{}.in-addr.arpa", octets.iter().rev().copied().collect::<Vec<_>>().join(".")))
}

pub struct DnsApp;

impl crate::AppFeature for DnsApp {
    fn id(&self) -> u32 {
        46
    }
    fn key(&self) -> &'static str {
        "dns"
    }
    fn name(&self) -> &'static str {
        "DNS"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["buildQuery", "parseMessage", "buildResponse", "encodeName", "decodeName", "DnsCache", "reverseName"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Wire format and caching are real; the host sends the datagrams."
    }
    fn run(&self, c: &mut Checks) {
        let encoded = encode_name("example.com").unwrap_or_default();
        c.eq_usize("a name encodes to length-prefixed labels", encoded.len(), 13);
        c.eq_usize("it starts with the first label's length", encoded[0] as usize, 7);
        c.eq_usize("and ends with the root label", encoded[encoded.len() - 1] as usize, 0);
        c.ok("an empty label is rejected", encode_name("a..b").is_err());
        let mut pos = 0usize;
        c.eq_str("a name decodes back", &decode_name(&encoded, &mut pos).unwrap_or_default(), "example.com");
        c.eq_usize("the cursor advances past it", pos, encoded.len());

        let buffer = [3u8, b'c', b'o', b'm', 0, 0xc0, 0x00];
        let mut pos = 5usize;
        c.eq_str("a compression pointer resolves a name", &decode_name(&buffer, &mut pos).unwrap_or_default(), "com");
        c.eq_usize("and consumes only its own two bytes", pos, 7);

        let query = build_query("example.com", 1, 0x1234).unwrap_or_default();
        c.eq_str("the query id is big-endian", &format!("{:02x}{:02x}", query[0], query[1]), "1234");
        let parsed = parse_message(&query).unwrap_or(Message {
            id: 0,
            response: false,
            questions: Vec::new(),
            answers: Vec::new(),
        });
        c.eq_usize("the query parses", parsed.id as usize, 0x1234);
        c.eq_str("its question is preserved", parsed.questions.first().map(|q| q.name.as_str()).unwrap_or(""), "example.com");
        c.eq_usize("and its type", parsed.questions.first().map(|q| q.qtype).unwrap_or(0) as usize, 1);
        c.ok("a query is not a response", !parsed.response);

        let response = build_response(&query, &[(1, 300, "93.184.216.34".to_string())]).unwrap_or_default();
        let parsed = parse_message(&response).unwrap_or_default();
        c.ok("the response flag is set", parsed.response);
        c.eq_str("the answer address is decoded", parsed.answers.first().map(|r| r.data.as_str()).unwrap_or(""), "93.184.216.34");
        c.eq_usize("the TTL is preserved", parsed.answers.first().map(|r| r.ttl).unwrap_or(0) as usize, 300);
        c.ok("a truncated message is rejected", parse_message(&response[..8]).is_err());

        let mut cache = DnsCache::default();
        cache.put("Example.com", 1, "1.2.3.4", 60, 1_000);
        c.eq_str("a cache entry is found case-insensitively", &cache.get("example.COM", 1, 30_000).unwrap_or_default(), "1.2.3.4");
        c.ok("and expires after its TTL", cache.get("example.com", 1, 61_000).is_none());
        c.eq_usize("the cache counts entries", cache.len(), 1);
        cache.purge(70_000);
        c.eq_usize("purge drops expired entries", cache.len(), 0);

        c.eq_str("an IPv4 reverse name is built", &reverse_name("1.2.3.4").unwrap_or_default(), "4.3.2.1.in-addr.arpa");
        c.ok("a malformed address is rejected", reverse_name("1.2.3").is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::DnsApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
