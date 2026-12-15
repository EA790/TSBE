//! Ported from `apps/net/rss.ts`.
//!
//! A small XML reader, an RSS/Atom feed model, a writer, a merge that dedupes by
//! guid and date parsing for both RFC 822 and ISO 8601.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

fn local(name: &str) -> &str {
    match name.rfind(':') {
        Some(at) => &name[at + 1..],
        None => name,
    }
}

pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = match rest.find(';') {
            Some(end) if end <= 10 => end,
            _ => {
                out.push('&');
                rest = &rest[1..];
                continue;
            }
        };
        let decoded = match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            entity => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn skip_ws(src: &str, pos: &mut usize) {
    let bytes = src.as_bytes();
    while *pos < bytes.len() && (bytes[*pos] as char).is_whitespace() {
        *pos += 1;
    }
}

fn parse_element(src: &str, pos: &mut usize) -> Result<Node, String> {
    let bytes = src.as_bytes();
    skip_ws(src, pos);
    while *pos + 1 < bytes.len() && bytes[*pos] == b'<' && matches!(bytes[*pos + 1], b'?' | b'!') {
        while *pos < bytes.len() && bytes[*pos] != b'>' {
            *pos += 1;
        }
        *pos += 1;
        skip_ws(src, pos);
    }
    if *pos >= bytes.len() || bytes[*pos] != b'<' {
        return Err("expected an element".to_string());
    }
    *pos += 1;
    let start = *pos;
    while *pos < bytes.len() && !matches!(bytes[*pos], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
        *pos += 1;
    }
    if *pos == start {
        return Err("an element needs a name".to_string());
    }
    let mut node = Node { name: src[start..*pos].to_string(), ..Node::default() };
    while *pos < bytes.len() && bytes[*pos] != b'>' {
        if bytes[*pos] == b'/' && *pos + 1 < bytes.len() && bytes[*pos + 1] == b'>' {
            *pos += 2;
            return Ok(node);
        }
        *pos += 1;
    }
    if *pos >= bytes.len() {
        return Err("unterminated start tag".to_string());
    }
    *pos += 1;
    loop {
        if *pos >= bytes.len() {
            return Err("unterminated element".to_string());
        }
        if bytes[*pos] != b'<' {
            let text_start = *pos;
            while *pos < bytes.len() && bytes[*pos] != b'<' {
                *pos += 1;
            }
            node.text.push_str(&decode_entities(&src[text_start..*pos]));
            continue;
        }
        if *pos + 1 < bytes.len() && bytes[*pos + 1] == b'/' {
            *pos += 2;
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                *pos += 1;
            }
            if *pos >= bytes.len() {
                return Err("unterminated end tag".to_string());
            }
            *pos += 1;
            node.text = node.text.trim().to_string();
            return Ok(node);
        }
        node.children.push(parse_element(src, pos)?);
    }
}

pub fn parse_xml(source: &str) -> Result<Node, String> {
    let mut pos = 0usize;
    let node = parse_element(source, &mut pos)?;
    skip_ws(source, &mut pos);
    if pos != source.len() {
        return Err("trailing content".to_string());
    }
    Ok(node)
}

pub fn find_first<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if local(&node.name) == name {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_first(child, name))
}

pub fn find_all<'a>(node: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
    if local(&node.name) == name {
        out.push(node);
    }
    for child in &node.children {
        find_all(child, name, out);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedItem {
    pub title: String,
    pub link: String,
    pub description: String,
    pub pub_date: String,
    pub guid: String,
    /// Milliseconds since the epoch, 0 when the date cannot be read.
    pub timestamp: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub title: String,
    pub link: String,
    pub description: String,
    pub items: Vec<FeedItem>,
}

fn child_text(node: &Node, name: &str) -> String {
    find_first(node, name).map(|child| child.text.clone()).unwrap_or_default()
}

pub fn parse_feed(source: &str) -> Result<Feed, String> {
    let root = parse_xml(source)?;
    let local_root = local(&root.name);
    if local_root != "rss" && local_root != "feed" && local_root != "RDF" {
        return Err("not an RSS or Atom document".to_string());
    }
    let container = find_first(&root, "channel").unwrap_or(&root);
    let mut feed = Feed {
        title: child_text(container, "title"),
        link: child_text(container, "link"),
        description: child_text(container, "description").max(child_text(container, "subtitle")),
        items: Vec::new(),
    };
    if feed.title.is_empty() {
        feed.title = child_text(&root, "title");
    }
    let mut entries = Vec::new();
    find_all(&root, "item", &mut entries);
    find_all(&root, "entry", &mut entries);
    for entry in entries {
        let mut guid = child_text(entry, "guid");
        if guid.is_empty() {
            guid = child_text(entry, "id");
        }
        let pub_date = {
            let date = child_text(entry, "pubDate");
            if date.is_empty() {
                child_text(entry, "published")
            } else {
                date
            }
        };
        let pub_date = if pub_date.is_empty() { child_text(entry, "updated") } else { pub_date };
        let mut description = child_text(entry, "description");
        if description.is_empty() {
            description = child_text(entry, "summary");
        }
        feed.items.push(FeedItem {
            title: child_text(entry, "title"),
            link: child_text(entry, "link"),
            description,
            timestamp: parse_date(&pub_date).unwrap_or(0),
            pub_date,
            guid,
        });
    }
    Ok(feed)
}

pub fn write_rss(feed: &Feed) -> String {
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>".to_string(),
        "<rss version=\"2.0\">".to_string(),
        "  <channel>".to_string(),
        format!("    <title>{}</title>", escape_xml(&feed.title)),
        format!("    <link>{}</link>", escape_xml(&feed.link)),
        format!("    <description>{}</description>", escape_xml(&feed.description)),
    ];
    for item in &feed.items {
        lines.push("    <item>".to_string());
        lines.push(format!("      <title>{}</title>", escape_xml(&item.title)));
        lines.push(format!("      <link>{}</link>", escape_xml(&item.link)));
        lines.push(format!("      <description>{}</description>", escape_xml(&item.description)));
        lines.push(format!("      <pubDate>{}</pubDate>", escape_xml(&item.pub_date)));
        if !item.guid.is_empty() {
            lines.push(format!("      <guid>{}</guid>", escape_xml(&item.guid)));
        }
        lines.push("    </item>".to_string());
    }
    lines.push("  </channel>".to_string());
    lines.push("</rss>".to_string());
    lines.join("\n")
}

/// Merges two feeds, dropping duplicate guids and newest-first.
pub fn merge_feed(a: &Feed, b: &Feed) -> Feed {
    let mut items: Vec<FeedItem> = Vec::new();
    for item in a.items.iter().chain(b.items.iter()) {
        let key = if item.guid.is_empty() { item.link.clone() } else { item.guid.clone() };
        if items.iter().any(|existing| {
            let existing_key = if existing.guid.is_empty() { existing.link.clone() } else { existing.guid.clone() };
            existing_key == key
        }) {
            continue;
        }
        items.push(item.clone());
    }
    items.sort_by(|left, right| right.timestamp.cmp(&left.timestamp));
    Feed {
        title: a.title.clone(),
        link: a.link.clone(),
        description: a.description.clone(),
        items,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_clock(text: &str) -> Option<(i64, i64, i64)> {
    let mut parts = text.split(':');
    let h = parts.next()?.parse::<i64>().ok()?;
    let m = parts.next()?.parse::<i64>().ok()?;
    let s = parts.next().unwrap_or("0").split('.').next()?.parse::<i64>().ok()?;
    Some((h, m, s))
}

/// Parses RFC 822 (`Sun, 01 Jun 2025 12:00:00 GMT`) and ISO 8601 dates.
pub fn parse_date(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.len() >= 10 && text.as_bytes()[4] == b'-' && text.as_bytes()[7] == b'-' {
        let date = &text[..10];
        let mut parts = date.split('-');
        let year = parts.next()?.parse::<i64>().ok()?;
        let month = parts.next()?.parse::<i64>().ok()?;
        let day = parts.next()?.parse::<i64>().ok()?;
        let clock = text.get(11..).unwrap_or("00:00:00").trim_end_matches('Z');
        let (h, m, s) = parse_clock(clock)?;
        return Some((days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s) * 1000);
    }
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() < 5 {
        return None;
    }
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day: i64 = tokens[1].parse().ok()?;
    let month = months.iter().position(|m| *m == tokens[2])? as i64 + 1;
    let year: i64 = tokens[3].parse().ok()?;
    let (h, m, s) = parse_clock(tokens[4])?;
    Some((days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s) * 1000)
}

fn utc_string(ms: i64) -> String {
    const DAY_MS: i64 = 86_400_000;
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let (h, m, s) = (rem / 3_600_000, (rem / 60_000) % 60, (rem / 1_000) % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        weekdays[(days + 4).rem_euclid(7) as usize],
        d,
        months[(month - 1) as usize],
        year,
        h,
        m,
        s
    )
}

pub fn format_rfc822(ms: i64) -> String {
    utc_string(ms)
}

pub const SAMPLE: &str = "<rss version=\"2.0\"><channel><title>Engine &amp; Co</title><link>https://example.com</link><description>notes</description><item><title>First</title><link>https://example.com/1</link><description>a &lt;b&gt;</description><pubDate>Sun, 01 Jun 2025 12:00:00 GMT</pubDate><guid>one</guid></item><item><title>Second</title><link>https://example.com/2</link><description>two</description><pubDate>Sun, 01 Jun 2025 13:00:00 GMT</pubDate><guid>two</guid></item></channel></rss>";

pub struct RssApp;

impl crate::AppFeature for RssApp {
    fn id(&self) -> u32 {
        36
    }
    fn key(&self) -> &'static str {
        "rss"
    }
    fn name(&self) -> &'static str {
        "RSS"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseXml", "parseFeed", "writeRss", "mergeFeed", "parseDate", "formatRfc822"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Real XML and date handling; the host fetches the feed."
    }
    fn run(&self, c: &mut Checks) {
        let feed = parse_feed(SAMPLE);
        let feed = feed.clone().unwrap_or_default();
        c.eq_str("the channel title is decoded", &feed.title, "Engine & Co");
        c.eq_usize("both items are read", feed.items.len(), 2);
        c.eq_str("the first item's title", feed.items.first().map(|i| i.title.as_str()).unwrap_or(""), "First");
        c.eq_str("the first item's link", feed.items.first().map(|i| i.link.as_str()).unwrap_or(""), "https://example.com/1");
        c.eq_str(
            "escaped text is decoded",
            feed.items.first().map(|i| i.description.as_str()).unwrap_or(""),
            "a <b>",
        );
        c.eq_usize(
            "the RFC 822 date is parsed",
            feed.items.first().map(|i| i.timestamp as usize).unwrap_or(0),
            1_748_779_200_000,
        );
        c.ok("a malformed document is rejected", parse_feed("<rss><channel>").is_err());
        c.ok("a foreign document is rejected", parse_feed("<html><body/></html>").is_err());

        let written = write_rss(&feed);
        c.ok("the writer declares RSS 2.0", written.contains("<rss version=\"2.0\">"));
        c.ok("and escapes ampersands", written.contains("Engine &amp; Co"));
        let round = parse_feed(&written).unwrap_or_default();
        c.eq_usize("a written feed reads back", round.items.len(), 2);

        let a = Feed {
            title: "A".into(),
            link: String::new(),
            description: String::new(),
            items: vec![
                FeedItem { title: "old".into(), link: "a".into(), timestamp: 1000, ..FeedItem::default() },
                FeedItem { title: "shared".into(), link: "s".into(), guid: "g".into(), timestamp: 5000, ..FeedItem::default() },
            ],
        };
        let b = Feed {
            title: "B".into(),
            link: String::new(),
            description: String::new(),
            items: vec![
                FeedItem { title: "new".into(), link: "b".into(), timestamp: 9000, ..FeedItem::default() },
                FeedItem { title: "duplicate".into(), link: "s2".into(), guid: "g".into(), timestamp: 5000, ..FeedItem::default() },
            ],
        };
        let merged = merge_feed(&a, &b);
        c.eq_usize("a duplicate guid is dropped", merged.items.len(), 3);
        c.eq_str("the merge is newest first", merged.items.first().map(|i| i.title.as_str()).unwrap_or(""), "new");

        c.eq_usize(
            "an ISO date is parsed",
            parse_date("2025-06-01T12:00:00Z").unwrap_or(0) as usize,
            1_748_779_200_000,
        );
        c.eq_str(
            "a date formats back to RFC 822",
            &format_rfc822(1_748_779_200_000),
            "Sun, 01 Jun 2025 12:00:00 GMT",
        );
        c.ok("a nonsense date is refused", parse_date("yesterday").is_none());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::RssApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
