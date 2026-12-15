//! Ported from `apps/media/transcoder.ts`.
//!
//! Probing and job planning, which is what a transcoder does before any work:
//! read the container to find tracks and duration, then choose bitrates and
//! segment boundaries. The box parser (`ftyp`, `moov`, `mvhd`, `trak`, `tkhd`,
//! `mdhd`, `hdlr`, `stsd`) is real; encoding needs a codec, so it is the host's.

use tsbe_core::feature::Checks;

use crate::bytes::utf8_decode;

#[derive(Clone, Debug, PartialEq)]
pub struct Box_ {
    pub type_: String,
    pub size: usize,
    pub offset: usize,
    pub body_start: usize,
}

fn u32be(bytes: &[u8], at: usize) -> u32 {
    let mut value = 0u32;
    for k in 0..4 {
        value = (value << 8) | bytes.get(at + k).copied().unwrap_or(0) as u32;
    }
    value
}

fn u16be(bytes: &[u8], at: usize) -> u16 {
    let mut value = 0u16;
    for k in 0..2 {
        value = (value << 8) | bytes.get(at + k).copied().unwrap_or(0) as u16;
    }
    value
}

/// Reads the child boxes of a range, skipping malformed ones rather than looping.
pub fn read_boxes(bytes: &[u8], start: usize, end: usize) -> Vec<Box_> {
    let mut boxes = Vec::new();
    let mut offset = start;
    while offset + 8 <= end {
        let mut size = u32be(bytes, offset) as usize;
        let type_ = utf8_decode(&bytes[offset + 4..offset + 8]);
        let mut body_start = offset + 8;
        if size == 1 {
            if offset + 16 > end {
                break;
            }
            let high = u32be(bytes, offset + 8) as u64;
            let low = u32be(bytes, offset + 12) as u64;
            size = (high * 0x1_0000_0000 + low) as usize;
            body_start = offset + 16;
        } else if size == 0 {
            size = end - offset;
        }
        if size < 8 || offset + size > end {
            break;
        }
        boxes.push(Box_ {
            type_,
            size,
            offset,
            body_start,
        });
        offset += size;
    }
    boxes
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub kind: &'static str,
    pub codec: String,
    pub timescale: u32,
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub sample_rate: u32,
    pub channels: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub brand: String,
    pub duration_seconds: f64,
    pub tracks: Vec<Track>,
}

fn type_of_handler(handler: &str) -> &'static str {
    match handler {
        "vide" => "video",
        "soun" => "audio",
        "text" | "sbtl" => "text",
        _ => "other",
    }
}

fn codec_of(entry: &[u8]) -> String {
    read_boxes(entry, 0, entry.len())
        .first()
        .map(|first| first.type_.clone())
        .unwrap_or_default()
}

/// Parses an `esds`-bearing audio sample entry for rate and channel count.
fn audio_shape(entry: &[u8]) -> (u32, u32) {
    if entry.len() < 28 {
        return (0, 0);
    }
    (u16be(entry, 16) as u32, u32be(entry, 24) >> 16)
}

/// Parses the boxes of an MP4 and reports duration and tracks.
pub fn probe_mp4(bytes: &[u8]) -> Result<Probe, String> {
    let top = read_boxes(bytes, 0, bytes.len());
    if top.is_empty() {
        return Err("no MP4 boxes found".to_string());
    }
    let ftyp = top.iter().find(|b| b.type_ == "ftyp").ok_or("not an MP4: no ftyp box")?;
    let brand = utf8_decode(&bytes[ftyp.body_start..ftyp.body_start + 4]);
    let moov = top.iter().find(|b| b.type_ == "moov").ok_or("not a playable MP4: no moov box")?;

    let moov_body = &bytes[moov.body_start..moov.offset + moov.size];
    let children = read_boxes(moov_body, 0, moov_body.len());
    let mvhd = children.iter().find(|b| b.type_ == "mvhd");

    let mut duration_seconds = 0.0;
    if let Some(mvhd) = mvhd {
        let version = moov_body[mvhd.body_start];
        if version == 1 {
            let timescale = u32be(moov_body, mvhd.body_start + 20);
            let high = u32be(moov_body, mvhd.body_start + 24) as f64;
            let low = u32be(moov_body, mvhd.body_start + 28) as f64;
            duration_seconds = if timescale > 0 {
                (high * 4_294_967_296.0 + low) / timescale as f64
            } else {
                0.0
            };
        } else {
            let timescale = u32be(moov_body, mvhd.body_start + 12);
            let duration = u32be(moov_body, mvhd.body_start + 16);
            duration_seconds = if timescale > 0 {
                duration as f64 / timescale as f64
            } else {
                0.0
            };
        }
    }

    let mut tracks = Vec::new();
    for trak in children.iter().filter(|b| b.type_ == "trak") {
        let trak_body = &moov_body[trak.body_start..trak.offset + trak.size];
        let trak_children = read_boxes(trak_body, 0, trak_body.len());
        let tkhd = match trak_children.iter().find(|c| c.type_ == "tkhd") {
            Some(tkhd) => tkhd,
            None => continue,
        };
        let mdia = match trak_children.iter().find(|c| c.type_ == "mdia") {
            Some(mdia) => mdia,
            None => continue,
        };

        let tkhd_version = trak_body[tkhd.body_start];
        let (width, height) = if tkhd_version == 1 {
            (
                u32be(trak_body, tkhd.body_start + 88) >> 16,
                u32be(trak_body, tkhd.body_start + 92) >> 16,
            )
        } else {
            (
                u32be(trak_body, tkhd.body_start + 76) >> 16,
                u32be(trak_body, tkhd.body_start + 80) >> 16,
            )
        };

        let mdia_body = &trak_body[mdia.body_start..mdia.offset + mdia.size];
        let mdia_children = read_boxes(mdia_body, 0, mdia_body.len());
        let hdlr = mdia_children.iter().find(|c| c.type_ == "hdlr");
        let mdhd = mdia_children.iter().find(|c| c.type_ == "mdhd");
        let minf = mdia_children.iter().find(|c| c.type_ == "minf");

        let handler = hdlr
            .map(|h| utf8_decode(&mdia_body[h.body_start + 8..h.body_start + 12]))
            .unwrap_or_default();
        let kind = type_of_handler(&handler);

        let (mut timescale, mut duration) = (0u32, 0f64);
        if let Some(mdhd) = mdhd {
            if mdia_body[mdhd.body_start] == 1 {
                timescale = u32be(mdia_body, mdhd.body_start + 20);
                duration = u32be(mdia_body, mdhd.body_start + 24) as f64 * 4_294_967_296.0
                    + u32be(mdia_body, mdhd.body_start + 28) as f64;
            } else {
                timescale = u32be(mdia_body, mdhd.body_start + 12);
                duration = u32be(mdia_body, mdhd.body_start + 16) as f64;
            }
        }

        let mut codec = String::new();
        let (mut sample_rate, mut channels) = (0u32, 0u32);
        if let Some(minf) = minf {
            let minf_body = &mdia_body[minf.body_start..minf.offset + minf.size];
            if let Some(stbl) = read_boxes(minf_body, 0, minf_body.len())
                .into_iter()
                .find(|c| c.type_ == "stbl")
            {
                let stbl_body = &minf_body[stbl.body_start..stbl.offset + stbl.size];
                if let Some(stsd) = read_boxes(stbl_body, 0, stbl_body.len())
                    .into_iter()
                    .find(|c| c.type_ == "stsd")
                {
                    // stsd: fullbox (4) + entry count (4), then sample entries.
                    let entries = read_boxes(stbl_body, stsd.body_start + 8, stsd.offset + stsd.size);
                    if let Some(entry) = entries.first() {
                        let entry_bytes = &stbl_body[entry.offset..entry.offset + entry.size];
                        codec = codec_of(entry_bytes);
                        if kind == "audio" && entry_bytes.len() > 8 {
                            let shape = audio_shape(&entry_bytes[8..]);
                            sample_rate = shape.0;
                            channels = shape.1;
                        }
                    }
                }
            }
        }

        tracks.push(Track {
            kind,
            codec,
            timescale,
            duration_seconds: if timescale > 0 {
                duration / timescale as f64
            } else {
                0.0
            },
            width,
            height,
            sample_rate,
            channels,
        });
    }

    Ok(Probe {
        brand,
        duration_seconds,
        tracks,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rationale {
    pub height: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
}

/// An ABR ladder scaled to the source. The short side drives the rungs, because a
/// portrait recording must not be encoded as a landscape one; the top rung is
/// capped so a 4K source does not produce a 4K phone stream.
pub fn plan_ladder(width: u32, height: u32, max_height: u32) -> Result<Vec<Rationale>, String> {
    if width == 0 || height == 0 {
        return Err("source dimensions must be positive".to_string());
    }
    let short = width.min(height);
    let limit = short.min(max_height);
    let mut rungs: Vec<u32> = [240, 360, 480, 720, 1080]
        .into_iter()
        .filter(|rung| *rung <= limit)
        .collect();
    if rungs.is_empty() {
        rungs.push(144.max(short / 2));
    }
    Ok(rungs
        .into_iter()
        .map(|rung| Rationale {
            height: rung,
            bitrate_kbps: ((rung as f64 * (rung as f64 * 16.0 / 9.0) * 30.0 * 0.07) / 1000.0)
                .round() as u32,
            fps: 30,
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub index: usize,
    pub start_seconds: f64,
    pub duration_seconds: f64,
}

/// Splits a duration into fixed segments, with a short final one merged.
pub fn segment_plan(duration_seconds: f64, target_seconds: f64) -> Result<Vec<Segment>, String> {
    if !duration_seconds.is_finite() || duration_seconds < 0.0 {
        return Err("duration must be positive".to_string());
    }
    if target_seconds <= 0.0 {
        return Err("segment target must be positive".to_string());
    }
    if duration_seconds == 0.0 {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    let mut start = 0.0f64;
    let mut index = 0usize;
    while start < duration_seconds {
        let mut length = target_seconds.min(duration_seconds - start);
        // A final segment shorter than a third of the target is merged into the
        // one before it; players handle that better than a 0.4s fragment.
        let remaining = duration_seconds - (start + length);
        if remaining < target_seconds / 3.0 && length + remaining <= target_seconds * 1.5 {
            length = duration_seconds - start;
        }
        segments.push(Segment {
            index,
            start_seconds: start,
            duration_seconds: length,
        });
        start += length;
        index += 1;
    }
    Ok(segments)
}

/* ---------------------------------------------------------------- fixture */

fn mp4_box(type_: &str, body: &[u8]) -> Vec<u8> {
    let size = 8 + body.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&(size as u32).to_be_bytes());
    out.extend_from_slice(type_.as_bytes());
    out.extend_from_slice(body);
    out
}

fn be32(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

fn be16(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn build_mp4() -> Vec<u8> {
    let mut ftyp_body = Vec::new();
    ftyp_body.extend_from_slice(b"isom");
    ftyp_body.extend_from_slice(&be32(0x200));
    ftyp_body.extend_from_slice(b"isom");
    let ftyp = mp4_box("ftyp", &ftyp_body);

    let mut mvhd_body = vec![0u8; 100];
    put(&mut mvhd_body, 12, &be32(1000));
    put(&mut mvhd_body, 16, &be32(10_000));
    put(&mut mvhd_body, 20, &be16(0x100));

    let mut tkhd = vec![0u8; 84];
    put(&mut tkhd, 76, &be32(1920 << 16));
    put(&mut tkhd, 80, &be32(1080 << 16));

    let mut hdlr_video = vec![0u8; 24];
    put(&mut hdlr_video, 8, b"vide");

    let mut mdhd = vec![0u8; 24];
    put(&mut mdhd, 12, &be32(1000));
    put(&mut mdhd, 16, &be32(10_000));

    let mut stsd_body = Vec::new();
    stsd_body.extend_from_slice(&be32(0));
    stsd_body.extend_from_slice(&be32(1));
    stsd_body.extend_from_slice(&mp4_box("avc1", &vec![0u8; 86]));
    let stbl = mp4_box("stbl", &mp4_box("stsd", &stsd_body));
    let minf = mp4_box("minf", &stbl);
    let mut mdia_body = Vec::new();
    mdia_body.extend_from_slice(&mp4_box("hdlr", &hdlr_video));
    mdia_body.extend_from_slice(&mp4_box("mdhd", &mdhd));
    mdia_body.extend_from_slice(&minf);
    let mdia = mp4_box("mdia", &mdia_body);
    let mut trak_body = Vec::new();
    trak_body.extend_from_slice(&mp4_box("tkhd", &tkhd));
    trak_body.extend_from_slice(&mdia);
    let trak = mp4_box("trak", &trak_body);
    let mut moov_body = Vec::new();
    moov_body.extend_from_slice(&mp4_box("mvhd", &mvhd_body));
    moov_body.extend_from_slice(&trak);
    let moov = mp4_box("moov", &moov_body);

    let mut out = ftyp;
    out.extend_from_slice(&moov);
    out
}

fn join(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

pub struct TranscoderApp;

impl crate::AppFeature for TranscoderApp {
    fn id(&self) -> u32 {
        2
    }
    fn key(&self) -> &'static str {
        "media-transcoder"
    }
    fn name(&self) -> &'static str {
        "Media Transcoder"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["readBoxes", "probeMp4", "planLadder", "segmentPlan"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Box parsing and the encode plan are real; the host runs the codec."
    }
    fn run(&self, c: &mut Checks) {
        let sample = build_mp4();
        let boxes = read_boxes(&sample, 0, sample.len());
        c.eq_str(
            "top-level boxes are read in order",
            &boxes
                .iter()
                .map(|b| b.type_.as_str())
                .collect::<Vec<_>>()
                .join(","),
            "ftyp,moov",
        );
        c.eq_usize("the ftyp size includes its header", boxes[0].size, 20);

        let info = probe_mp4(&sample).unwrap_or(Probe {
            brand: String::new(),
            duration_seconds: 0.0,
            tracks: Vec::new(),
        });
        c.eq_str("the brand is read from ftyp", &info.brand, "isom");
        c.close("the movie duration is derived from mvhd", info.duration_seconds, 10.0, 1e-9);
        c.eq_usize("one track is found", info.tracks.len(), 1);
        let track = info.tracks.first().cloned().unwrap_or(Track {
            kind: "other",
            codec: String::new(),
            timescale: 0,
            duration_seconds: 0.0,
            width: 0,
            height: 0,
            sample_rate: 0,
            channels: 0,
        });
        c.eq_str("the handler is a video track", track.kind, "video");
        c.eq_str("the sample entry names the codec", &track.codec, "avc1");
        c.eq_usize("the track width is fixed-point decoded", track.width as usize, 1920);
        c.eq_usize("the track height is fixed-point decoded", track.height as usize, 1080);
        c.close("the track duration agrees with the movie", track.duration_seconds, 10.0, 1e-9);

        // A truncated file is refused rather than read past its end.
        c.ok(
            "a file too short for a box is rejected",
            probe_mp4(&[0u8; 4]).is_err(),
        );
        c.ok(
            "an MP4 without ftyp is rejected",
            probe_mp4(&mp4_box("mdat", &[0u8; 8])).is_err(),
        );
        c.ok(
            "an MP4 without moov is rejected",
            probe_mp4(&mp4_box("ftyp", &be32(0x200))).is_err(),
        );

        // Ladder scales with the source and is capped.
        let ladder = plan_ladder(3840, 2160, 1080).unwrap_or_default();
        c.eq_usize(
            "a 4K source is capped at 1080p",
            ladder.last().map(|rung| rung.height).unwrap_or(0) as usize,
            1080,
        );
        c.ok("several rungs are produced", ladder.len() >= 3);
        c.ok(
            "bitrate rises with resolution",
            ladder.first().map(|r| r.bitrate_kbps).unwrap_or(0)
                < ladder.last().map(|r| r.bitrate_kbps).unwrap_or(0),
        );
        let small = plan_ladder(320, 240, 1080).unwrap_or_default();
        c.eq_usize("a small source gets only rungs it can hold", small.len(), 1);
        c.eq_usize(
            "the source height is its own top rung",
            small.first().map(|r| r.height).unwrap_or(0) as usize,
            240,
        );
        // Portrait is treated by its short side, not its width.
        c.eq_usize(
            "portrait sources start from the short side",
            plan_ladder(1080, 1920, 1080)
                .unwrap_or_default()
                .first()
                .map(|r| r.height)
                .unwrap_or(0) as usize,
            240,
        );
        c.ok("zero width is rejected", plan_ladder(0, 100, 1080).is_err());

        // Segmentation tiles the duration exactly.
        let segments = segment_plan(10.0, 6.0).unwrap_or_default();
        c.eq_str(
            "two six-second windows cover ten seconds",
            &segments
                .iter()
                .map(|s| s.index.to_string())
                .collect::<Vec<_>>()
                .join(","),
            "0,1",
        );
        let total: f64 = segments.iter().map(|s| s.duration_seconds).sum();
        c.close("the segments sum to the duration", total, 10.0, 1e-9);
        if segments.len() == 2 {
            c.close(
                "the second starts where the first ends",
                segments[1].start_seconds,
                segments[0].duration_seconds,
                1e-9,
            );
        }
        c.eq_usize("a zero duration has no segments", segment_plan(0.0, 6.0).unwrap_or_default().len(), 0);
        // A stubby tail is merged rather than left as a fragment.
        let merged = segment_plan(6.5, 6.0).unwrap_or_default();
        c.eq_usize("a short tail is merged into its predecessor", merged.len(), 1);
        c.close(
            "the merged segment keeps the full length",
            merged.first().map(|s| s.duration_seconds).unwrap_or(0.0),
            6.5,
            1e-9,
        );
        c.ok("a zero target is rejected", segment_plan(5.0, 0.0).is_err());
        let _ = join(&[vec![0u8]]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::TranscoderApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
