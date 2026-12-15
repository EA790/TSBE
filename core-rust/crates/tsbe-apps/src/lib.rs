//! Ported app features.
//!
//! Each module is a direct port of one `apps/` feature: same id, key, group,
//! public surface and host requirements, and the same self-checks. The TypeScript
//! file is deleted once its Rust port is registered here, so the catalog can only
//! report a feature as present when it actually runs.
//!
//! App features add two fields the game catalog does not need: `requires` (the
//! host capabilities the feature depends on) and `simulated` (true when the
//! engine half is real but the device half belongs to the app shell).

pub mod bytes;
pub mod rng;
pub mod file_parser;
pub mod transcoder;
pub mod ocr;
pub mod cloud_sync;
pub mod encryption;
pub mod server;
pub mod backup;
pub mod scheduler;
pub mod system_monitor;
pub mod video_editor;
pub mod image_editor;
pub mod screen_recorder;
pub mod audio_mixer;
pub mod player;
pub mod webdav;
pub mod aes256;
pub mod scanner;
pub mod clipboard;
pub mod notifications;
pub mod qr;
pub mod pdf;
pub mod tts;
pub mod stt;
pub mod camera;
pub mod cropper;
pub mod compressor;
pub mod audio_recorder;
pub mod cast;
pub mod ftp;
pub mod ssh;
pub mod sqlite;
pub mod cache;
pub mod download_manager;
pub mod torrent;
pub mod scraper;
pub mod rss;
pub mod calendar;
pub mod contacts;
pub mod sms;
pub mod file_hider;
pub mod app_manager;
pub mod battery_saver;
pub mod memory_cleaner;
pub mod cpu_throttler;
pub mod speed_test;
pub mod dns;
pub mod vpn;
pub mod archive;
pub mod macro_tool;
pub mod file_index;

use tsbe_core::feature::Checks;

/// One app feature: same shape as the game catalog plus host metadata.
pub trait AppFeature {
    fn id(&self) -> u32;
    fn key(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn group(&self) -> &'static str;
    fn api(&self) -> &'static [&'static str];
    /// Platform services the host must inject, empty for pure features.
    fn requires(&self) -> &'static [&'static str];
    /// True when the engine half is real and the device half belongs to the host.
    fn simulated(&self) -> bool {
        false
    }
    /// One sentence on what the host must supply.
    fn note(&self) -> &'static str {
        ""
    }
    fn run(&self, c: &mut Checks);
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppReport {
    pub id: u32,
    pub key: String,
    pub name: String,
    pub group: String,
    pub api: Vec<String>,
    pub requires: Vec<String>,
    pub simulated: bool,
    pub note: String,
    pub checks: usize,
    pub failures: Vec<String>,
}

impl AppReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

pub fn run_feature<F: AppFeature + ?Sized>(feature: &F) -> AppReport {
    let mut checks = Checks::new();
    feature.run(&mut checks);
    AppReport {
        id: feature.id(),
        key: feature.key().to_string(),
        name: feature.name().to_string(),
        group: feature.group().to_string(),
        api: feature.api().iter().map(|name| (*name).to_string()).collect(),
        requires: feature.requires().iter().map(|name| (*name).to_string()).collect(),
        simulated: feature.simulated(),
        note: feature.note().to_string(),
        checks: checks.total,
        failures: checks.failures,
    }
}

pub const FEATURE_COUNT: usize = 50;

/// Every ported app feature, ordered by catalog id.
pub fn features() -> Vec<Box<dyn AppFeature>> {
    vec![
        Box::new(file_parser::FileParserApp),
        Box::new(transcoder::TranscoderApp),
        Box::new(ocr::OcrApp),
        Box::new(cloud_sync::CloudSyncApp),
        Box::new(encryption::EncryptionApp),
        Box::new(server::ServerApp),
        Box::new(backup::BackupApp),
        Box::new(scheduler::SchedulerApp),
        Box::new(system_monitor::SystemMonitorApp),
        Box::new(video_editor::VideoEditorApp),
        Box::new(image_editor::ImageEditorApp),
        Box::new(screen_recorder::ScreenRecorderApp),
        Box::new(audio_mixer::AudioMixerApp),
        Box::new(player::PlayerApp),
        Box::new(webdav::WebdavApp),
        Box::new(aes256::Aes256App),
        Box::new(scanner::ScannerApp),
        Box::new(clipboard::ClipboardApp),
        Box::new(notifications::NotificationsApp),
        Box::new(qr::QrApp),
        Box::new(pdf::PdfApp),
        Box::new(tts::TtsApp),
        Box::new(stt::SttApp),
        Box::new(camera::CameraApp),
        Box::new(cropper::CropperApp),
        Box::new(compressor::CompressorApp),
        Box::new(audio_recorder::AudioRecorderApp),
        Box::new(cast::CastApp),
        Box::new(ftp::FtpApp),
        Box::new(ssh::SshApp),
        Box::new(sqlite::SqliteApp),
        Box::new(cache::CacheApp),
        Box::new(download_manager::DownloadManagerApp),
        Box::new(torrent::TorrentApp),
        Box::new(scraper::ScraperApp),
        Box::new(rss::RssApp),
        Box::new(calendar::CalendarApp),
        Box::new(contacts::ContactsApp),
        Box::new(sms::SmsApp),
        Box::new(file_hider::FileHiderApp),
        Box::new(app_manager::AppManagerApp),
        Box::new(battery_saver::BatterySaverApp),
        Box::new(memory_cleaner::MemoryCleanerApp),
        Box::new(cpu_throttler::CpuThrottlerApp),
        Box::new(speed_test::SpeedTestApp),
        Box::new(dns::DnsApp),
        Box::new(vpn::VpnApp),
        Box::new(archive::ArchiveApp),
        Box::new(macro_tool::MacroApp),
        Box::new(file_index::FileIndexApp),
    ]
}

pub fn keys() -> Vec<&'static str> {
    features().iter().map(|feature| feature.key()).collect()
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn reports_json(reports: &[AppReport]) -> String {
    let mut out = String::from("[");
    for (index, report) in reports.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"id\":{},\"key\":\"{}\",\"name\":\"{}\",\"group\":\"{}\",\"api\":[",
            report.id,
            json_escape(&report.key),
            json_escape(&report.name),
            json_escape(&report.group)
        ));
        for (i, name) in report.api.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("\"{}\"", json_escape(name)));
        }
        out.push_str("],\"requires\":[");
        for (i, name) in report.requires.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("\"{}\"", json_escape(name)));
        }
        out.push_str(&format!(
            "],\"simulated\":{},\"note\":\"{}\",\"checks\":{},\"ok\":{},\"failures\":[",
            report.simulated,
            json_escape(&report.note),
            report.checks,
            report.ok()
        ));
        for (i, failure) in report.failures.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("\"{}\"", json_escape(failure)));
        }
        out.push_str("]}");
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_ascending() {
        let ids: Vec<u32> = features().iter().map(|feature| feature.id()).collect();
        assert_eq!(ids.len(), FEATURE_COUNT);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(ids, sorted, "features must be ordered and unique by id");
        assert_eq!(ids.first(), Some(&1));
        assert_eq!(ids.last(), Some(&50));
    }
}
