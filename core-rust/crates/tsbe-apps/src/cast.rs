//! Ported from `apps/system/cast.ts`.
//!
//! SSDP discovery and device descriptions, plus the session state machine a
//! remote playback target exposes.

use std::collections::BTreeMap;

use tsbe_core::feature::Checks;

pub const SSDP_ADDRESS: &str = "239.255.255.250:1900";

pub fn build_msearch(search_target: &str) -> String {
    [
        "M-SEARCH * HTTP/1.1".to_string(),
        format!("HOST: {}", SSDP_ADDRESS),
        "MAN: \"ssdp:discover\"".to_string(),
        "MX: 3".to_string(),
        format!("ST: {}", search_target),
        String::new(),
        String::new(),
    ]
    .join("\r\n")
}

/// Parses an SSDP reply into lowercased headers, keeping the status line.
pub fn parse_ssdp_reply(text: &str) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if index == 0 {
            headers.insert("status".to_string(), line.trim().to_string());
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            if !key.trim().is_empty() {
                headers.insert(key.trim().to_lowercase(), value.trim().to_string());
            }
        }
    }
    headers
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub friendly_name: String,
    pub model_name: String,
    pub control_url: String,
}

fn tag_text(xml: &str, tag: &str) -> String {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let start = match xml.find(&open) {
        Some(start) => start + open.len(),
        None => return String::new(),
    };
    match xml[start..].find(&close) {
        Some(end) => unescape(xml[start..start + end].trim()),
        None => String::new(),
    }
}

fn unescape(text: &str) -> String {
    text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
}

pub fn parse_device_description(xml: &str) -> Device {
    Device {
        friendly_name: tag_text(xml, "friendlyName"),
        model_name: tag_text(xml, "modelName"),
        control_url: tag_text(xml, "controlURL"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CastState {
    Idle,
    Loading,
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct CastSession {
    pub state: CastState,
    pub media: Option<String>,
    pub position_ms: i64,
    pub volume: f64,
}

impl Default for CastSession {
    fn default() -> Self {
        Self {
            state: CastState::Idle,
            media: None,
            position_ms: 0,
            volume: 1.0,
        }
    }
}

impl CastSession {
    pub fn load(&mut self, url: &str) -> Result<(), String> {
        if url.is_empty() {
            return Err("a cast needs a media URL".to_string());
        }
        self.media = Some(url.to_string());
        self.position_ms = 0;
        self.state = CastState::Loading;
        Ok(())
    }

    pub fn play(&mut self) -> Result<(), String> {
        if self.media.is_none() {
            return Err("nothing is loaded".to_string());
        }
        self.state = CastState::Playing;
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.state == CastState::Playing {
            self.state = CastState::Paused;
        }
    }

    pub fn stop(&mut self) {
        self.state = CastState::Stopped;
        self.position_ms = 0;
    }

    pub fn set_volume(&mut self, volume: f64) -> u8 {
        self.volume = volume.clamp(0.0, 1.0);
        (self.volume * 100.0).round() as u8
    }

    /// Advances only while playing.
    pub fn tick(&mut self, ms: i64) -> i64 {
        if self.state != CastState::Playing {
            return self.position_ms;
        }
        self.position_ms = (self.position_ms + ms.max(0)).max(0);
        self.position_ms
    }
}

pub const DEVICE_XML: &str = "<root><device><friendlyName>Living Room &amp; TV</friendlyName><modelName>Cast 2</modelName><serviceList><service><controlURL>/control</controlURL></service></serviceList></device></root>";

pub struct CastApp;

impl crate::AppFeature for CastApp {
    fn id(&self) -> u32 {
        28
    }
    fn key(&self) -> &'static str {
        "cast"
    }
    fn name(&self) -> &'static str {
        "Cast"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["buildMSearch", "parseSsdpReply", "parseDeviceDescription", "CastSession"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "media"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Discovery and session state are real; the host sends the traffic."
    }
    fn run(&self, c: &mut Checks) {
        let search = build_msearch("urn:dial-multiscreen-org:service:dial:1");
        c.ok("the search is a HTTP request", search.starts_with("M-SEARCH * HTTP/1.1\r\n"));
        c.ok("it names the multicast address", search.contains("239.255.255.250:1900"));
        c.ok("and quotes the discovery method", search.contains("MAN: \"ssdp:discover\""));
        c.ok("and carries the target", search.contains("ST: urn:dial-multiscreen-org"));

        let reply = parse_ssdp_reply("HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.9/desc.xml\r\nST: urn:dial\r\n");
        c.eq_str("the status line is kept", reply.get("status").map(|s| s.as_str()).unwrap_or(""), "HTTP/1.1 200 OK");
        c.eq_str("a header is read case-insensitively", reply.get("location").map(|s| s.as_str()).unwrap_or(""), "http://192.168.1.9/desc.xml");
        c.eq_str("and its name is lowercased", reply.get("st").map(|s| s.as_str()).unwrap_or(""), "urn:dial");

        let device = parse_device_description(DEVICE_XML);
        c.eq_str("the friendly name is read", &device.friendly_name, "Living Room & TV");
        c.eq_str("the model is read", &device.model_name, "Cast 2");
        c.eq_str("the control URL is read", &device.control_url, "/control");
        c.eq_str("a missing field is empty", &parse_device_description("<root/>").friendly_name, "");

        let mut session = CastSession::default();
        c.ok("nothing is loaded at first", session.state == CastState::Idle);
        c.ok("playing without media is refused", session.play().is_err());
        session.load("http://example.com/v.mp4").expect("a URL");
        c.ok("loading moves to loading", session.state == CastState::Loading);
        session.play().expect("media");
        c.eq_usize("the clock advances while playing", session.tick(1500) as usize, 1500);
        session.pause();
        c.eq_usize("a paused session does not advance", session.tick(1000) as usize, 1500);
        c.eq_usize("volume reports a percentage", session.set_volume(0.4) as usize, 40);
        c.eq_usize("and is clamped", session.set_volume(9.0) as usize, 100);
        session.stop();
        c.eq_usize("stopping rewinds", session.position_ms as usize, 0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CastApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
