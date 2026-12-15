//! Ported from `apps/files/archive.ts`.
//!
//! Port in progress: the metadata below is generated from the TypeScript feature
//! so it cannot drift, and `run` must reproduce that feature's assertions.

use crate::bytes::{crc32, utf8_decode, utf8_encode};
use tsbe_core::feature::Checks;

pub struct ArchiveApp;

impl crate::AppFeature for ArchiveApp {
    fn id(&self) -> u32 {
        48
    }
    fn key(&self) -> &'static str {
        "archive"
    }
    fn name(&self) -> &'static str {
        "Archive (ZIP)"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["writeZip", "readZip", "dosDateTime", "fromDosDateTime", "crc32"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure ZIP container; the host moves the bytes to and from storage."
    }
    fn run(&self, c: &mut Checks) {
        let a = utf8_encode("the quick brown fox jumps over the lazy dog");
        let b = utf8_encode("stories of empires — chapter one");

        let zip = write_zip(
            &[
                ZipEntryInput { name: "notes.txt", data: &a, modified: 1_700_000_000 },
                ZipEntryInput { name: "chapter.md", data: &b, modified: 1_700_086_400 },
            ],
            "",
        )
        .expect("write");
        c.ok(
            "the archive carries its headers too",
            zip.len() > a.len() + b.len(),
        );

        let archive = read_zip(&zip).expect("read");
        c.eq_usize("both entries come back", archive.entries.len(), 2);
        let names: Vec<&str> = archive.entries.iter().map(|e| e.name.as_str()).collect();
        c.eq_str(
            "names and order are preserved",
            &names.join(","),
            "notes.txt,chapter.md",
        );
        c.eq_str(
            "contents round-trip",
            &utf8_decode(&archive.entries[0].data),
            "the quick brown fox jumps over the lazy dog",
        );
        c.eq_str(
            "non-ASCII names and text survive",
            &utf8_decode(&archive.entries[1].data),
            "stories of empires — chapter one",
        );
        c.eq_usize(
            "the stored CRC is the real CRC",
            archive.entries[0].crc as usize,
            crc32(&a, 0) as usize,
        );
        c.eq_usize(
            "CRC-32 matches the known value for \"abc\"",
            crc32(&[0x61, 0x62, 0x63], 0) as usize,
            0x3524_41c2,
        );
        c.eq_usize("an empty payload has CRC zero", crc32(&[], 0) as usize, 0);

        // Timestamps survive the two-second DOS resolution.
        let (date, time) = dos_date_time(1_700_000_000);
        let stamp = from_dos_date_time(date, time);
        c.ok(
            "DOS timestamps round-trip to within two seconds",
            (stamp - 1_700_000_000).abs() <= 2,
        );
        let (epoch_date, _) = dos_date_time(0);
        c.eq_usize("the DOS epoch starts in 1980", (epoch_date >> 9) as usize, 0);

        // An empty archive is valid.
        let empty = read_zip(&write_zip(&[], "hello").expect("write")).expect("read");
        c.eq_usize("an empty archive reads back empty", empty.entries.len(), 0);
        c.eq_str("the archive comment round-trips", &empty.comment, "hello");

        // A corrupted payload is caught rather than silently returned. Target the
        // payload itself, not a name or header byte: flip the first byte of a marker.
        let marker = utf8_encode("PAYLOAD-MARKER-0123456789");
        let mut tampered = write_zip(
            &[ZipEntryInput { name: "m.bin", data: &marker, modified: 0 }],
            "",
        )
        .expect("write");
        let at = index_of_sequence(&tampered, &marker).unwrap_or(0);
        c.ok("the payload is located inside the archive", at > 0);
        tampered[at] ^= 0xff;
        c.ok("a flipped payload byte fails the CRC check", read_zip(&tampered).is_err());

        c.ok(
            "duplicate names are rejected",
            write_zip(
                &[
                    ZipEntryInput { name: "a", data: &a, modified: 0 },
                    ZipEntryInput { name: "a", data: &b, modified: 0 },
                ],
                "",
            )
            .is_err(),
        );
        c.ok("short input is rejected", read_zip(&[0u8; 4]).is_err());
        c.ok("input without an EOCD is rejected", read_zip(&[0u8; 30]).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ArchiveApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}

pub struct ZipEntryInput<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    /// Seconds since the Unix epoch; clamped to the DOS date range.
    pub modified: i64,
}

pub struct ZipEntry {
    pub name: String,
    pub size: usize,
    pub crc: u32,
    pub data: Vec<u8>,
    pub modified: i64,
}

pub struct ZipArchive {
    pub entries: Vec<ZipEntry>,
    pub comment: String,
    pub bytes: usize,
}

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;

/// Days since 1970-01-01 for a proleptic Gregorian civil date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date for a count of days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// ZIP stores a DOS date/time, which has no timezone and a 1980 epoch.
pub fn dos_date_time(seconds: i64) -> (u16, u16) {
    let seconds = seconds.clamp(0, 0x7fff_ffff);
    let days = seconds / 86_400;
    let of_day = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let year = year.max(1980);
    let date = (((year - 1980) as u16) << 9) | ((month as u16) << 5) | day as u16;
    let time = (((of_day / 3600) as u16) << 11)
        | (((of_day % 3600 / 60) as u16) << 5)
        | ((of_day % 60) / 2) as u16;
    (date, time)
}

/// Inverse of `dos_date_time`, for display.
pub fn from_dos_date_time(date: u16, time: u16) -> i64 {
    let year = 1980 + ((date >> 9) & 0x7f) as i64;
    let month0 = ((date >> 5) & 0x0f) as i64 - 1;
    let day = (date & 0x1f) as i64;
    let hour = ((time >> 11) & 0x1f) as i64;
    let minute = ((time >> 5) & 0x3f) as i64;
    let second = ((time & 0x1f) * 2) as i64;

    let year = year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) + 1;
    (days_from_civil(year, month, 1) + (day - 1)) * 86_400 + hour * 3600 + minute * 60 + second
}

fn u16le(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32le(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Builds a ZIP from entries. Names are UTF-8; duplicates are rejected.
pub fn write_zip(entries: &[ZipEntryInput], comment: &str) -> Result<Vec<u8>, String> {
    let mut writer: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut offset: usize = 0;

    for entry in entries {
        if entry.name.is_empty() {
            return Err("a ZIP entry needs a name".to_string());
        }
        if seen.iter().any(|name| name == entry.name) {
            return Err(format!("duplicate ZIP entry {}", entry.name));
        }
        seen.push(entry.name.to_string());

        let name = utf8_encode(entry.name);
        let checksum = crc32(entry.data, 0);
        let (date, time) = dos_date_time(entry.modified);
        let size = entry.data.len() as u32;

        put_u32(&mut writer, LOCAL_SIG);
        put_u16(&mut writer, 20);
        put_u16(&mut writer, 0x0800); // bit 11: names are UTF-8
        put_u16(&mut writer, 0); // stored
        put_u16(&mut writer, time);
        put_u16(&mut writer, date);
        put_u32(&mut writer, checksum);
        put_u32(&mut writer, size);
        put_u32(&mut writer, size);
        put_u16(&mut writer, name.len() as u16);
        put_u16(&mut writer, 0);
        writer.extend_from_slice(&name);
        writer.extend_from_slice(entry.data);

        put_u32(&mut central, CENTRAL_SIG);
        put_u16(&mut central, 20);
        put_u16(&mut central, 20);
        put_u16(&mut central, 0x0800);
        put_u16(&mut central, 0);
        put_u16(&mut central, time);
        put_u16(&mut central, date);
        put_u32(&mut central, checksum);
        put_u32(&mut central, size);
        put_u32(&mut central, size);
        put_u16(&mut central, name.len() as u16);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u32(&mut central, 0);
        put_u32(&mut central, offset as u32);
        central.extend_from_slice(&name);

        offset = writer.len();
    }

    let directory_offset = writer.len();
    let comment_bytes = utf8_encode(comment);
    writer.extend_from_slice(&central);

    put_u32(&mut writer, EOCD_SIG);
    put_u16(&mut writer, 0);
    put_u16(&mut writer, 0);
    put_u16(&mut writer, entries.len() as u16);
    put_u16(&mut writer, entries.len() as u16);
    put_u32(&mut writer, central.len() as u32);
    put_u32(&mut writer, directory_offset as u32);
    put_u16(&mut writer, comment_bytes.len() as u16);
    writer.extend_from_slice(&comment_bytes);

    Ok(writer)
}

/// Reads a ZIP. Only stored entries are extracted; a deflated entry is reported
/// with `size` but no data, so a caller can tell "unsupported" from "corrupt".
pub fn read_zip(bytes: &[u8]) -> Result<ZipArchive, String> {
    if bytes.len() < 22 {
        return Err("too short to be a ZIP".to_string());
    }

    // Find the EOCD by scanning backwards: it can be followed by up to 64 KiB of comment.
    let floor = (bytes.len() - 22).saturating_sub(65_535);
    let mut eocd: Option<usize> = None;
    let mut i = bytes.len() - 22;
    loop {
        if bytes[i..].starts_with(&[0x50, 0x4b, 5, 6]) {
            eocd = Some(i);
            break;
        }
        if i == floor {
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or_else(|| "no end-of-central-directory record".to_string())?;
    if u32le(bytes, eocd) != Some(EOCD_SIG) {
        return Err("bad EOCD signature".to_string());
    }
    let count = u16le(bytes, eocd + 10).ok_or("truncated EOCD")? as usize;
    let directory_size = u32le(bytes, eocd + 12).ok_or("truncated EOCD")? as usize;
    let directory_offset = u32le(bytes, eocd + 16).ok_or("truncated EOCD")? as usize;
    let comment_length = u16le(bytes, eocd + 20).ok_or("truncated EOCD")? as usize;
    let comment_end = (eocd + 22 + comment_length).min(bytes.len());
    let comment = utf8_decode(&bytes[eocd + 22..comment_end]);

    if directory_offset
        .checked_add(directory_size)
        .map(|end| end > bytes.len())
        .unwrap_or(true)
    {
        return Err("central directory runs past the file".to_string());
    }

    let mut entries: Vec<ZipEntry> = Vec::new();
    let mut cursor = directory_offset;
    for index in 0..count {
        if u32le(bytes, cursor) != Some(CENTRAL_SIG) {
            return Err(format!("entry {} has a bad central signature", index));
        }
        let method = u16le(bytes, cursor + 10).unwrap_or(0);
        let time = u16le(bytes, cursor + 12).unwrap_or(0);
        let date = u16le(bytes, cursor + 14).unwrap_or(0);
        let checksum = u32le(bytes, cursor + 16).unwrap_or(0);
        let size = u32le(bytes, cursor + 24).unwrap_or(0) as usize;
        let name_length = u16le(bytes, cursor + 28).unwrap_or(0) as usize;
        let extra_length = u16le(bytes, cursor + 30).unwrap_or(0) as usize;
        let entry_comment_length = u16le(bytes, cursor + 32).unwrap_or(0) as usize;
        let local_offset = u32le(bytes, cursor + 42).unwrap_or(0) as usize;
        let name = utf8_decode(
            bytes
                .get(cursor + 46..cursor + 46 + name_length)
                .ok_or("truncated central directory entry")?,
        );

        let mut data: Vec<u8> = Vec::new();
        if method == 0 {
            if u32le(bytes, local_offset) != Some(LOCAL_SIG) {
                return Err(format!("entry {} has a bad local signature", name));
            }
            let local_name = u16le(bytes, local_offset + 26).ok_or("truncated local header")? as usize;
            let local_extra = u16le(bytes, local_offset + 28).ok_or("truncated local header")? as usize;
            let start = local_offset + 30 + local_name + local_extra;
            data = bytes
                .get(start..start + size)
                .ok_or("local entry data runs past the file")?
                .to_vec();
            if crc32(&data, 0) != checksum {
                return Err(format!("entry {} failed its CRC check", name));
            }
        }

        entries.push(ZipEntry {
            name,
            size,
            crc: checksum,
            data,
            modified: from_dos_date_time(date, time),
        });
        cursor += 46 + name_length + extra_length + entry_comment_length;
    }

    Ok(ZipArchive { entries, comment, bytes: bytes.len() })
}

fn index_of_sequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}
