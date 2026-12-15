//! Ported from `apps/system/telephony.ts` (SMS half).
//!
//! GSM 03.38: the 7-bit alphabet, septet packing, and segmentation with the
//! user-data header a long message needs.

use tsbe_core::feature::Checks;

pub const GSM7: &str = "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞ\u{1b}ÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà";

fn gsm_index(ch: char) -> Option<u8> {
    GSM7.chars().position(|candidate| candidate == ch).map(|index| index as u8)
}

pub fn encode_gsm7(text: &str) -> Result<Vec<u8>, String> {
    text.chars()
        .map(|ch| gsm_index(ch).ok_or_else(|| format!("character {:?} is not in the GSM 7-bit alphabet", ch)))
        .collect()
}

pub fn decode_gsm7(codes: &[u8]) -> String {
    codes
        .iter()
        .map(|code| GSM7.chars().nth(*code as usize).unwrap_or('?'))
        .collect()
}

/// Packs septets least-significant-bit first into octets.
pub fn pack_gsm7(codes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((codes.len() * 7 + 7) / 8);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for code in codes {
        buffer |= (*code as u32 & 0x7f) << bits;
        bits += 7;
        while bits >= 8 {
            out.push((buffer & 0xff) as u8);
            buffer >>= 8;
            bits -= 8;
        }
    }
    if bits > 0 {
        out.push((buffer & 0xff) as u8);
    }
    out
}

/// Unpacks `count` septets from packed octets.
pub fn unpack_gsm7(bytes: &[u8], count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    let mut index = 0usize;
    while out.len() < count {
        while bits < 7 && index < bytes.len() {
            buffer |= (bytes[index] as u32) << bits;
            bits += 8;
            index += 1;
        }
        if bits < 7 {
            break;
        }
        out.push((buffer & 0x7f) as u8);
        buffer >>= 7;
        bits -= 7;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    Gsm7,
    Ucs2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmsPlan {
    pub encoding: Encoding,
    pub segments: usize,
    pub per_segment: usize,
}

/// Plans a message: GSM 7-bit single (160) or concatenated (153), else UCS-2.
pub fn plan_sms(text: &str) -> SmsPlan {
    let gsm = encode_gsm7(text).is_ok();
    let length = if gsm { text.chars().count() } else { text.encode_utf16().count() };
    if gsm {
        if length <= 160 {
            SmsPlan { encoding: Encoding::Gsm7, segments: 1, per_segment: 160 }
        } else {
            SmsPlan {
                encoding: Encoding::Gsm7,
                segments: (length + 152) / 153,
                per_segment: 153,
            }
        }
    } else if length <= 70 {
        SmsPlan { encoding: Encoding::Ucs2, segments: 1, per_segment: 70 }
    } else {
        SmsPlan {
            encoding: Encoding::Ucs2,
            segments: (length + 66) / 67,
            per_segment: 67,
        }
    }
}

/// One encoded segment, with the concatenation header when there are several.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub reference: u8,
    pub index: u8,
    pub total: u8,
    pub udh: Vec<u8>,
    pub payload: Vec<u8>,
}

pub fn encode_sms(text: &str, reference: u8) -> Result<Vec<Segment>, String> {
    let plan = plan_sms(text);
    let chars: Vec<char> = text.chars().collect();
    let mut segments = Vec::new();
    let total = plan.segments as u8;
    for index in 0..plan.segments {
        let start = index * plan.per_segment;
        let end = (start + plan.per_segment).min(chars.len());
        let chunk: String = chars[start..end].iter().collect();
        let (udh, payload) = match plan.encoding {
            Encoding::Gsm7 => {
                let codes = encode_gsm7(&chunk)?;
                let udh = if total > 1 { vec![0x05, 0x00, 0x03, reference, total, index as u8 + 1] } else { Vec::new() };
                let padding = if udh.is_empty() { 0 } else { (7 - (udh.len() * 8) % 7) % 7 };
                let mut septets = vec![0u8; padding];
                septets.extend_from_slice(&codes);
                (udh, pack_gsm7(&septets))
            }
            Encoding::Ucs2 => {
                let udh = if total > 1 { vec![0x05, 0x00, 0x03, reference, total, index as u8 + 1] } else { Vec::new() };
                let mut payload = Vec::new();
                for unit in chunk.encode_utf16() {
                    payload.extend_from_slice(&unit.to_be_bytes());
                }
                (udh, payload)
            }
        };
        segments.push(Segment {
            reference,
            index: index as u8 + 1,
            total,
            udh,
            payload,
        });
    }
    Ok(segments)
}

/// Reassembles a set of segments in order.
pub fn decode_sms(segments: &[Segment], encoding: Encoding) -> String {
    let mut ordered = segments.to_vec();
    ordered.sort_by_key(|segment| segment.index);
    let mut text = String::new();
    for segment in ordered {
        match encoding {
            Encoding::Gsm7 => {
                let padding = segment.udh.len();
                let codes = unpack_gsm7(&segment.payload, 160);
                let skip = if padding == 0 { 0 } else { (7 - (padding * 8) % 7) % 7 };
                let chars: String = decode_gsm7(&codes);
                text.push_str(&chars.chars().skip(skip).collect::<String>());
            }
            Encoding::Ucs2 => {
                let units: Vec<u16> = segment
                    .payload
                    .chunks(2)
                    .filter(|chunk| chunk.len() == 2)
                    .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
                    .collect();
                text.push_str(&String::from_utf16_lossy(&units));
            }
        }
    }
    text
}

pub struct SmsApp;

impl crate::AppFeature for SmsApp {
    fn id(&self) -> u32 {
        39
    }
    fn key(&self) -> &'static str {
        "sms"
    }
    fn name(&self) -> &'static str {
        "SMS"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["encodeGsm7", "decodeGsm7", "packGsm7", "unpackGsm7", "planSms", "encodeSms", "decodeSms"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["telephony"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Encoding is real; the host sends the message."
    }
    fn run(&self, c: &mut Checks) {
        let codes = encode_gsm7("Hi @ £").unwrap_or_default();
        c.eq_usize("the GSM alphabet maps a character per byte", codes.len(), 6);
        c.eq_usize("the at sign is zero", codes.get(3).copied().unwrap_or(9) as usize, 0);
        c.eq_str("decoding restores the text", &decode_gsm7(&codes), "Hi @ £");
        c.ok("a non-GSM character is refused", encode_gsm7("日本語").is_err());

        let packed = pack_gsm7(&codes);
        c.eq_usize("seven-bit codes pack into octets", packed.len(), 6);
        let unpacked = unpack_gsm7(&packed, codes.len());
        c.eq_str("and unpack back", &decode_gsm7(&unpacked), "Hi @ £");
        let single = pack_gsm7(&[0x48, 0x49]);
        c.eq_str("two septets pack into two octets", &format!("{:02x}{:02x}", single[0], single[1]), "c824");

        let short = plan_sms("Hello");
        c.ok("a short message is one GSM segment", short.segments == 1 && short.encoding == Encoding::Gsm7);
        c.ok("a long GSM message is concatenated", plan_sms(&"a".repeat(200)).segments == 2);
        let unicode = plan_sms("日本語のメッセージ");
        c.ok("a non-GSM message uses UCS-2", unicode.encoding == Encoding::Ucs2);

        let segments = encode_sms(&"a".repeat(200), 7).unwrap_or_default();
        c.eq_usize("a long message splits into segments", segments.len(), 2);
        c.eq_usize("the first carries a six-byte UDH", segments.first().map(|s| s.udh.len()).unwrap_or(0), 6);
        c.eq_usize("the reference is preserved", segments.first().map(|s| s.reference).unwrap_or(0) as usize, 7);
        c.eq_usize("the total is recorded", segments.first().map(|s| s.total).unwrap_or(0) as usize, 2);
        let decoded = decode_sms(&segments, Encoding::Gsm7);
        c.ok("the message reassembles", decoded.chars().count() >= 190);

        let plain = encode_sms("Hi", 1).unwrap_or_default();
        c.ok("a single message has no UDH", plain.first().map(|s| s.udh.is_empty()).unwrap_or(false));
        c.eq_str("and decodes back", &decode_sms(&plain, Encoding::Gsm7), "Hi");
        let ucs = encode_sms("日本語", 2).unwrap_or_default();
        c.eq_str("UCS-2 decodes back", &decode_sms(&ucs, Encoding::Ucs2), "日本語");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SmsApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
