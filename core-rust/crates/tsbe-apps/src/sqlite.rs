//! Ported from `apps/files/sqlite.ts`.
//!
//! Reads a SQLite file's own structures: the 100-byte header, varints, table
//! leaf cells and records, enough to list the schema without a library.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub page_size: usize,
    pub write_version: u8,
    pub read_version: u8,
    pub page_count: u32,
    pub freelist: u32,
    pub schema_cookie: u32,
    pub encoding: u32,
}

pub fn parse_header(bytes: &[u8]) -> Result<Header, String> {
    if bytes.len() < 100 {
        return Err("the file is shorter than a header".to_string());
    }
    if &bytes[0..16] != b"SQLite format 3\0" {
        return Err("not a SQLite database".to_string());
    }
    let mut page_size = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
    if page_size == 1 {
        page_size = 65_536;
    }
    if !page_size.is_power_of_two() || !(512..=65_536).contains(&page_size) {
        return Err("the page size is not a power of two in range".to_string());
    }
    Ok(Header {
        page_size,
        write_version: bytes[18],
        read_version: bytes[19],
        page_count: u32::from_be_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        freelist: u32::from_be_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]),
        schema_cookie: u32::from_be_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]),
        encoding: u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]),
    })
}

impl Header {
    pub fn encoding_name(&self) -> &'static str {
        match self.encoding {
            1 => "UTF-8",
            2 => "UTF-16le",
            3 => "UTF-16be",
            _ => "unknown",
        }
    }
}

/// SQLite varint: up to nine bytes, seven bits each with the last byte wider.
pub fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    for index in 0..9 {
        let byte = *bytes.get(*pos).ok_or("a varint runs past the buffer")?;
        *pos += 1;
        if index == 8 {
            value = (value << 8) | byte as u64;
            return Ok(value);
        }
        value = (value << 7) | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("a varint is too long".to_string())
}

fn read_signed(bytes: &[u8]) -> i64 {
    let mut value: i64 = if bytes.first().map(|b| b & 0x80 != 0).unwrap_or(false) {
        -1
    } else {
        0
    };
    for byte in bytes {
        value = (value << 8) | *byte as i64;
    }
    value
}

fn serial_size(serial: u64) -> usize {
    match serial {
        0 | 8 | 9 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 6,
        6 | 7 => 8,
        10 | 11 => 0,
        n if n >= 12 => ((n - 12) / 2) as usize,
        _ => 0,
    }
}

fn decode_value(serial: u64, bytes: &[u8]) -> Value {
    match serial {
        0 => Value::Null,
        1..=6 => Value::Int(read_signed(bytes)),
        7 => {
            let mut raw = [0u8; 8];
            for (index, byte) in bytes.iter().take(8).enumerate() {
                raw[index] = *byte;
            }
            Value::Real(f64::from_bits(u64::from_be_bytes(raw)))
        }
        8 => Value::Int(0),
        9 => Value::Int(1),
        n if n >= 12 && n % 2 == 0 => Value::Blob(bytes.to_vec()),
        n if n >= 12 => Value::Text(String::from_utf8_lossy(bytes).to_string()),
        _ => Value::Null,
    }
}

/// Reads a record (header of serial types, then the values).
pub fn read_record(bytes: &[u8]) -> Result<Vec<Value>, String> {
    let mut pos = 0usize;
    let header_size = read_varint(bytes, &mut pos)? as usize;
    if header_size > bytes.len() {
        return Err("a record header is longer than its payload".to_string());
    }
    let mut serials = Vec::new();
    while pos < header_size {
        serials.push(read_varint(bytes, &mut pos)?);
    }
    let mut body = header_size;
    let mut values = Vec::new();
    for serial in serials {
        let size = serial_size(serial);
        let end = body + size;
        if end > bytes.len() {
            return Err("a record value runs past its payload".to_string());
        }
        values.push(decode_value(serial, &bytes[body..end]));
        body = end;
    }
    Ok(values)
}

/// Reads a table-leaf page: type 0x0D, a cell count and a pointer array.
pub fn read_leaf_table_page(page: &[u8], page_offset: usize) -> Result<Vec<(i64, Vec<Value>)>, String> {
    if page.len() < page_offset + 8 {
        return Err("a page is shorter than its header".to_string());
    }
    if page[page_offset] != 0x0d {
        return Err("not a table leaf page".to_string());
    }
    let count = u16::from_be_bytes([page[page_offset + 3], page[page_offset + 4]]) as usize;
    let mut rows = Vec::new();
    for index in 0..count {
        let at = page_offset + 8 + index * 2;
        if at + 2 > page.len() {
            return Err("the cell pointer array is truncated".to_string());
        }
        let pointer = u16::from_be_bytes([page[at], page[at + 1]]) as usize;
        let mut pos = pointer;
        let payload_len = read_varint(page, &mut pos)? as usize;
        let rowid = read_varint(page, &mut pos)? as i64;
        let end = pos + payload_len;
        if end > page.len() {
            return Err("a cell runs past the page".to_string());
        }
        rows.push((rowid, read_record(&page[pos..end])?));
    }
    Ok(rows)
}

/// Lists the table names in `sqlite_schema`.
pub fn list_tables(db: &[u8]) -> Result<Vec<String>, String> {
    let header = parse_header(db)?;
    let end = header.page_size.min(db.len());
    let rows = read_leaf_table_page(&db[..end], 100)?;
    let mut names = Vec::new();
    for (_, values) in rows {
        if let (Some(Value::Text(kind)), Some(Value::Text(name))) = (values.first(), values.get(1)) {
            if kind == "table" {
                names.push(name.clone());
            }
        }
    }
    Ok(names)
}

/* ---------------------------------------------------------------- fixture */

fn varint(value: u64) -> Vec<u8> {
    if value <= 0x7f {
        return vec![value as u8];
    }
    let mut out = vec![(value & 0xff) as u8 | 0x80];
    let mut rest = value >> 8;
    while rest > 0 {
        out.insert(0, (rest & 0x7f) as u8 | if rest > 0x7f { 0x80 } else { 0 });
        rest >>= 7;
    }
    out
}

fn record_text(values: &[&str], extra: Option<u8>) -> Vec<u8> {
    let mut serials = Vec::new();
    let mut body = Vec::new();
    for value in values {
        serials.push(13 + 2 * value.len() as u64);
        body.extend_from_slice(value.as_bytes());
    }
    if let Some(small) = extra {
        serials.push(1);
        body.push(small);
    }
    let mut header = varint(1 + serials.len() as u64);
    for serial in serials {
        header.extend_from_slice(&varint(serial));
    }
    [header, body].concat()
}

pub fn fixture_db() -> Vec<u8> {
    let page_size = 4096usize;
    let mut db = vec![0u8; page_size];
    db[0..16].copy_from_slice(b"SQLite format 3\0");
    db[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
    db[18] = 1;
    db[19] = 1;
    db[28..32].copy_from_slice(&1u32.to_be_bytes());
    db[40..44].copy_from_slice(&7u32.to_be_bytes());
    db[56..60].copy_from_slice(&1u32.to_be_bytes());

    let mut payload = record_text(&["table", "users", "users"], Some(2));
    payload.extend_from_slice(b"CREATE TABLE users(id)" as &[u8]);
    // Rebuild the record with the SQL text appended as a fifth column.
    let mut serials = vec![
        13 + 2 * 5u64,
        13 + 2 * 5u64,
        13 + 2 * 5u64,
        1,
        13 + 2 * 22u64,
    ];
    let mut header = varint(1 + serials.len() as u64);
    for serial in serials.drain(..) {
        header.extend_from_slice(&varint(serial));
    }
    let mut body = Vec::new();
    body.extend_from_slice(b"table");
    body.extend_from_slice(b"users");
    body.extend_from_slice(b"users");
    body.push(2);
    body.extend_from_slice(b"CREATE TABLE users(id)");
    let record = [header, body].concat();

    let mut cell = varint(record.len() as u64);
    cell.extend_from_slice(&varint(1));
    cell.extend_from_slice(&record);

    db[100] = 0x0d;
    db[103..105].copy_from_slice(&1u16.to_be_bytes());
    let pointer = 120usize;
    db[108..110].copy_from_slice(&(pointer as u16).to_be_bytes());
    db[pointer..pointer + cell.len()].copy_from_slice(&cell);
    db
}

pub struct SqliteApp;

impl crate::AppFeature for SqliteApp {
    fn id(&self) -> u32 {
        31
    }
    fn key(&self) -> &'static str {
        "sqlite"
    }
    fn name(&self) -> &'static str {
        "SQLite"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseHeader", "readLeafTablePage", "listTables"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Real page and record parsing; the host opens the file."
    }
    fn run(&self, c: &mut Checks) {
        let db = fixture_db();
        let header = parse_header(&db).unwrap_or(Header {
            page_size: 0,
            write_version: 0,
            read_version: 0,
            page_count: 0,
            freelist: 0,
            schema_cookie: 0,
            encoding: 0,
        });
        c.eq_usize("the page size is read", header.page_size, 4096);
        c.eq_usize("the file format version is read", header.write_version as usize, 1);
        c.eq_usize("the page count is read", header.page_count as usize, 1);
        c.eq_usize("the schema cookie is read", header.schema_cookie as usize, 7);
        c.eq_str("the text encoding is named", header.encoding_name(), "UTF-8");
        c.ok("a foreign magic is rejected", parse_header(&[0u8; 100]).is_err());
        c.ok("a short file is rejected", parse_header(&[0u8; 40]).is_err());

        let mut pos = 0usize;
        let decoded = read_varint(&[0x81, 0x00], &mut pos).unwrap_or(0);
        c.eq_usize("a two-byte varint is read", decoded as usize, 128);
        c.eq_usize("and the cursor advances", pos, 2);
        let mut pos = 0usize;
        c.ok("a truncated varint is an error", read_varint(&[0x80], &mut pos).is_err());

        let rows = read_leaf_table_page(&db[..4096], 100).unwrap_or_default();
        c.eq_usize("the schema page holds one row", rows.len(), 1);
        c.eq_str(
            "the row's first column is the object type",
            match rows.first().and_then(|row| row.1.first()) {
                Some(Value::Text(text)) => text.as_str(),
                _ => "",
            },
            "table",
        );
        c.eq_usize(
            "the rowid is read before the record",
            rows.first().map(|row| row.0).unwrap_or(0) as usize,
            1,
        );
        c.eq_str(
            "the table name is listed",
            &list_tables(&db).unwrap_or_default().join(","),
            "users",
        );
        let mut broken = db.clone();
        broken[100] = 0x0a;
        c.ok("a non-leaf page is refused", read_leaf_table_page(&broken[..4096], 100).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SqliteApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
