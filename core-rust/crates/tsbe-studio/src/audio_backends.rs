//! audio_backends — the platform audio APIs TSBE can target, and how one is
//! chosen.
//!
//! Nothing here loads a platform library: this workspace has no Android device,
//! no PulseAudio server and no WASAPI mixer, and pretending a driver ran would
//! be a lie in the catalogue. What is real is the registry and the selection
//! policy: 100 named APIs, their latency class, channel capacity, whether they
//! resample, whether they see hotplug, and a deterministic preference order per
//! platform that the tests exercise.
//!
//! Status means exactly what it means in the feature catalogue, with one
//! clarification for this table:
//!
//! * `Impl` — the signal path exists and is tested in `audio_dsp.rs` or
//!   `midi.rs`. The platform *binding* is still designed; the processing is not
//!   a stub.
//! * `Scaffold` — the row is described here and the router can select it, but
//!   opening it needs a binding this build does not contain.
//! * `Design` — named for planning, with no code behind it at all.
//!
//! A reader should never see `Impl` and conclude that, say, Android's
//! `AudioEffect` was called. The `dsp` column names the Rust function that
//! produced the sound instead.

use std::fmt;

/// The three platforms the project targets. iOS is deliberately absent: the
/// project does not ship for it, and a row here would be an invented target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    Android,
    Linux,
    Windows,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Android, Platform::Linux, Platform::Windows];

    pub fn label(self) -> &'static str {
        match self {
            Platform::Android => "Android",
            Platform::Linux => "Linux",
            Platform::Windows => "Windows",
        }
    }

    /// Short tag used by the catalogue and the CLI.
    pub fn tag(self) -> &'static str {
        match self {
            Platform::Android => "android",
            Platform::Linux => "linux",
            Platform::Windows => "windows",
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Impl,
    Scaffold,
    Design,
}

impl Status {
    pub fn letter(self) -> char {
        match self {
            Status::Impl => 'I',
            Status::Scaffold => 'S',
            Status::Design => 'D',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Impl => "implemented",
            Status::Scaffold => "scaffolded",
            Status::Design => "designed",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// What the API is for. Kept coarse on purpose: one row should answer "where in
/// the chain does this sit", not carry a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Microphone or line input.
    Capture,
    /// Speaker, headphone or stream output.
    Playback,
    /// A processor in the graph.
    Effect,
    /// Encode or decode.
    Codec,
    /// Enumerate, route, or take exclusive control of a device.
    Device,
    /// Notes, clock and transport.
    Sequencing,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Capture => "capture",
            Kind::Playback => "playback",
            Kind::Effect => "effect",
            Kind::Codec => "codec",
            Kind::Device => "device",
            Kind::Sequencing => "sequencing",
        }
    }
}

/// How fast a path can be. `Low` is the class a rhythm game needs (one buffer,
/// under ~20 ms); `Normal` is a media stream; `High` is file or offline work
/// where latency does not matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latency {
    Low,
    Normal,
    High,
}

impl Latency {
    pub fn label(self) -> &'static str {
        match self {
            Latency::Low => "low",
            Latency::Normal => "normal",
            Latency::High => "offline",
        }
    }

    /// Rough one-way figure for the budget table, in milliseconds. A range, not
    /// a measurement: the number depends on buffer size and the device.
    pub fn typical_ms(self) -> &'static str {
        match self {
            Latency::Low => "5–20",
            Latency::Normal => "20–60",
            Latency::High => "not bounded",
        }
    }
}

/// One row of the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backend {
    pub id: &'static str,
    pub platform: Platform,
    pub name: &'static str,
    pub kind: Kind,
    pub status: Status,
    pub latency: Latency,
    /// Largest channel count the path can carry. 2 is stereo, 6 is 5.1, 8 is 7.1.
    pub channels: u8,
    /// The API converts sample rates itself rather than forcing the device rate.
    pub resamples: bool,
    /// The API reports devices appearing and disappearing while running.
    pub hotplug: bool,
    /// For `Impl` effect rows, the Rust function that does the work. `None`
    /// everywhere else, so a reader can tell code from a name.
    pub dsp: Option<&'static str>,
}

impl Backend {
    pub fn line(&self) -> String {
        format!(
            "{} · {} · {} · {} · {} ch{}",
            self.platform.tag(),
            self.id,
            self.name,
            self.kind.label(),
            self.channels,
            if self.dsp.is_some() { " · rust dsp" } else { "" }
        )
    }
}

const A: Platform = Platform::Android;
const L: Platform = Platform::Linux;
const W: Platform = Platform::Windows;

const IMPL: Status = Status::Impl;
const SCAF: Status = Status::Scaffold;
const DES: Status = Status::Design;

const LOW: Latency = Latency::Low;
const NORM: Latency = Latency::Normal;
const HIGH: Latency = Latency::High;

/// The whole table: 40 Android, 30 Linux, 30 Windows.
///
/// Order inside a platform is the order the project would try them, except
/// where a specialist row sits next to the general one it extends (shared and
/// exclusive WASAPI, for instance). `preference()` is the authority on routing.
#[rustfmt::skip]
pub const BACKENDS: [Backend; 100] = [
    /* ---------------------------------------------------- Android (40) */
    Backend { id: "aaudio", platform: A, name: "AAudio", kind: Kind::Playback, status: SCAF, latency: LOW, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "opensl", platform: A, name: "OpenSL ES", kind: Kind::Playback, status: SCAF, latency: LOW, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "oboe", platform: A, name: "Oboe", kind: Kind::Playback, status: SCAF, latency: LOW, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "audiotrack", platform: A, name: "AudioTrack", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "audiorecord", platform: A, name: "AudioRecord", kind: Kind::Capture, status: SCAF, latency: LOW, channels: 1, resamples: false, hotplug: false, dsp: None },
    Backend { id: "mediaplayer", platform: A, name: "MediaPlayer", kind: Kind::Playback, status: DES, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "exoplayer", platform: A, name: "ExoPlayer (Media3)", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "media3-transformer", platform: A, name: "Media3 Transformer", kind: Kind::Codec, status: DES, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "soundpool", platform: A, name: "SoundPool", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "audiomanager", platform: A, name: "AudioManager", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: true, dsp: None },
    Backend { id: "audiofocus", platform: A, name: "Audio Focus", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "stream-types", platform: A, name: "Stream Types", kind: Kind::Device, status: DES, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "audioeffect", platform: A, name: "AudioEffect", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "equalizer", platform: A, name: "Equalizer", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Equaliser") },
    Backend { id: "bassboost", platform: A, name: "BassBoost", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("BassBoost") },
    Backend { id: "virtualizer", platform: A, name: "Virtualizer", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Virtualiser") },
    Backend { id: "preset-reverb", platform: A, name: "PresetReverb", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "reverb", platform: A, name: "Reverb", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: Some("Reverb") },
    Backend { id: "echo", platform: A, name: "Echo", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: Some("Echo") },
    Backend { id: "distortion", platform: A, name: "Distortion", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Distortion") },
    Backend { id: "compressor", platform: A, name: "Compressor", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Compressor") },
    Backend { id: "limiter", platform: A, name: "Limiter", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Limiter") },
    Backend { id: "dynamics-processing", platform: A, name: "DynamicsProcessing", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "loudness-enhancer", platform: A, name: "LoudnessEnhancer", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "noise-suppressor", platform: A, name: "Noise Suppressor", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 1, resamples: false, hotplug: false, dsp: Some("NoiseSuppressor") },
    Backend { id: "aec", platform: A, name: "Acoustic Echo Canceller", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 1, resamples: false, hotplug: false, dsp: Some("EchoCanceller") },
    Backend { id: "agc", platform: A, name: "Automatic Gain Control", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 1, resamples: false, hotplug: false, dsp: Some("AutomaticGain") },
    Backend { id: "volume-boost", platform: A, name: "Volume Boost", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "spatial-audio", platform: A, name: "Spatial Audio", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "3d-audio", platform: A, name: "3D Audio", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("spatialise") },
    Backend { id: "hrtf", platform: A, name: "HRTF", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Hrtf") },
    Backend { id: "ambisonics", platform: A, name: "Ambisonics", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("encode_ambisonic") },
    Backend { id: "low-latency", platform: A, name: "Low Latency Path", kind: Kind::Device, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "high-res", platform: A, name: "High Resolution Output", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: true, dsp: None },
    Backend { id: "bluetooth", platform: A, name: "Bluetooth Audio", kind: Kind::Device, status: SCAF, latency: HIGH, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "usb-audio", platform: A, name: "USB Audio", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "midi", platform: A, name: "MIDI", kind: Kind::Sequencing, status: IMPL, latency: LOW, channels: 16, resamples: false, hotplug: true, dsp: Some("midi::parse") },
    Backend { id: "tts", platform: A, name: "Text to Speech", kind: Kind::Codec, status: DES, latency: NORM, channels: 1, resamples: true, hotplug: false, dsp: None },
    Backend { id: "stt", platform: A, name: "Speech to Text", kind: Kind::Codec, status: DES, latency: NORM, channels: 1, resamples: true, hotplug: false, dsp: None },
    Backend { id: "mediarecorder", platform: A, name: "MediaRecorder", kind: Kind::Capture, status: SCAF, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },

    /* ------------------------------------------------------ Linux (30) */
    Backend { id: "pipewire", platform: L, name: "PipeWire", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "pulseaudio", platform: L, name: "PulseAudio", kind: Kind::Device, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "alsa", platform: L, name: "ALSA", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: false, dsp: None },
    Backend { id: "jack", platform: L, name: "JACK", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: true, dsp: None },
    Backend { id: "pipewire-jack", platform: L, name: "PipeWire JACK", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "gstreamer", platform: L, name: "GStreamer", kind: Kind::Codec, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "ffmpeg", platform: L, name: "FFmpeg", kind: Kind::Codec, status: SCAF, latency: HIGH, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "sdl2", platform: L, name: "SDL2 Audio", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "openal", platform: L, name: "OpenAL", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "portaudio", platform: L, name: "PortAudio", kind: Kind::Device, status: SCAF, latency: LOW, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "sox", platform: L, name: "SoX", kind: Kind::Codec, status: SCAF, latency: HIGH, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "ladspa", platform: L, name: "LADSPA", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "lv2", platform: L, name: "LV2", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "vst3", platform: L, name: "VST3", kind: Kind::Effect, status: DES, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "clap", platform: L, name: "CLAP", kind: Kind::Effect, status: DES, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "alsa-midi", platform: L, name: "ALSA Sequencer", kind: Kind::Sequencing, status: SCAF, latency: LOW, channels: 16, resamples: false, hotplug: true, dsp: None },
    Backend { id: "realtime", platform: L, name: "Realtime Scheduling", kind: Kind::Device, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "surround-51", platform: L, name: "5.1 Surround", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 6, resamples: false, hotplug: false, dsp: Some("downmix_51") },
    Backend { id: "surround-71", platform: L, name: "7.1 Surround", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 8, resamples: false, hotplug: false, dsp: Some("downmix_71") },
    Backend { id: "wav", platform: L, name: "WAV codec", kind: Kind::Codec, status: IMPL, latency: HIGH, channels: 8, resamples: false, hotplug: false, dsp: Some("audio::wav_encode") },
    Backend { id: "sndfile", platform: L, name: "libsndfile", kind: Kind::Codec, status: SCAF, latency: HIGH, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "opus", platform: L, name: "Opus", kind: Kind::Codec, status: DES, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "flac", platform: L, name: "FLAC", kind: Kind::Codec, status: DES, latency: HIGH, channels: 8, resamples: false, hotplug: false, dsp: None },
    Backend { id: "vorbis", platform: L, name: "Vorbis", kind: Kind::Codec, status: DES, latency: HIGH, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "gst-pipeline", platform: L, name: "GStreamer Pipeline", kind: Kind::Device, status: DES, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "ffmpeg-encode", platform: L, name: "FFmpeg Encode", kind: Kind::Codec, status: DES, latency: HIGH, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "pipewire-filter", platform: L, name: "PipeWire Filter Chain", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "pulse-eq", platform: L, name: "PulseAudio Equalizer", kind: Kind::Effect, status: DES, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "alsa-rawmidi", platform: L, name: "ALSA Raw MIDI", kind: Kind::Sequencing, status: DES, latency: LOW, channels: 16, resamples: false, hotplug: false, dsp: None },
    Backend { id: "jack-transport", platform: L, name: "JACK Transport", kind: Kind::Sequencing, status: DES, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },

    /* ---------------------------------------------------- Windows (30) */
    Backend { id: "wasapi", platform: W, name: "WASAPI", kind: Kind::Device, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "wasapi-shared", platform: W, name: "WASAPI Shared Mode", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "wasapi-exclusive", platform: W, name: "WASAPI Exclusive Mode", kind: Kind::Playback, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: true, dsp: None },
    Backend { id: "wasapi-loopback", platform: W, name: "WASAPI Loopback", kind: Kind::Capture, status: SCAF, latency: NORM, channels: 2, resamples: true, hotplug: true, dsp: None },
    Backend { id: "audio-session", platform: W, name: "Audio Session API", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: true, dsp: None },
    Backend { id: "mmdevice", platform: W, name: "MMDevice Enumerator", kind: Kind::Device, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: true, dsp: None },
    Backend { id: "avrt", platform: W, name: "AVRT Realtime Priority", kind: Kind::Device, status: SCAF, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "directsound", platform: W, name: "DirectSound", kind: Kind::Playback, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "xaudio2", platform: W, name: "XAudio2", kind: Kind::Playback, status: SCAF, latency: LOW, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "x3daudio", platform: W, name: "X3DAudio", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: false, dsp: None },
    Backend { id: "xapofx", platform: W, name: "XAPOFX", kind: Kind::Effect, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: false, dsp: None },
    Backend { id: "asio", platform: W, name: "ASIO", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: true, dsp: None },
    Backend { id: "winmm", platform: W, name: "WinMM (waveOut)", kind: Kind::Playback, status: SCAF, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "mci", platform: W, name: "MCI", kind: Kind::Playback, status: SCAF, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "kernel-streaming", platform: W, name: "Kernel Streaming", kind: Kind::Device, status: SCAF, latency: LOW, channels: 8, resamples: false, hotplug: true, dsp: None },
    Backend { id: "wdm", platform: W, name: "WDM Driver Model", kind: Kind::Device, status: DES, latency: NORM, channels: 8, resamples: false, hotplug: true, dsp: None },
    Backend { id: "acm", platform: W, name: "ACM Codecs", kind: Kind::Codec, status: SCAF, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "dmo", platform: W, name: "DMO Effects", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "media-foundation", platform: W, name: "Media Foundation", kind: Kind::Codec, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "mft", platform: W, name: "Media Foundation Transform", kind: Kind::Effect, status: DES, latency: NORM, channels: 8, resamples: false, hotplug: false, dsp: None },
    Backend { id: "spatial-audio", platform: W, name: "Windows Spatial Audio", kind: Kind::Effect, status: SCAF, latency: NORM, channels: 8, resamples: true, hotplug: true, dsp: None },
    Backend { id: "windows-sonic", platform: W, name: "Windows Sonic", kind: Kind::Effect, status: DES, latency: NORM, channels: 2, resamples: true, hotplug: false, dsp: None },
    Backend { id: "dolby-atmos", platform: W, name: "Dolby Atmos", kind: Kind::Effect, status: DES, latency: NORM, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "dts-x", platform: W, name: "DTS:X", kind: Kind::Effect, status: DES, latency: NORM, channels: 8, resamples: true, hotplug: false, dsp: None },
    Backend { id: "winmm-midi", platform: W, name: "WinMM MIDI", kind: Kind::Sequencing, status: SCAF, latency: LOW, channels: 16, resamples: false, hotplug: true, dsp: None },
    Backend { id: "hrtf", platform: W, name: "HRTF", kind: Kind::Effect, status: IMPL, latency: LOW, channels: 2, resamples: false, hotplug: false, dsp: Some("Hrtf") },
    Backend { id: "surround-51", platform: W, name: "5.1 Surround", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 6, resamples: false, hotplug: false, dsp: Some("downmix_51") },
    Backend { id: "surround-71", platform: W, name: "7.1 Surround", kind: Kind::Effect, status: IMPL, latency: NORM, channels: 8, resamples: false, hotplug: false, dsp: Some("downmix_71") },
    Backend { id: "wma", platform: W, name: "WMA", kind: Kind::Codec, status: DES, latency: HIGH, channels: 2, resamples: false, hotplug: false, dsp: None },
    Backend { id: "aac", platform: W, name: "AAC (Media Foundation)", kind: Kind::Codec, status: DES, latency: HIGH, channels: 2, resamples: true, hotplug: false, dsp: None },
];

/// Why a route request could not be satisfied. The message is written for a
/// person: the Studio shows it verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteError {
    /// No backend in the request was available on that platform.
    NothingAvailable { platform: Platform, asked: Vec<&'static str> },
    /// The best available backend cannot carry this many channels.
    TooManyChannels { backend: &'static str, asked: u8, supported: u8 },
}

impl fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RouteError::NothingAvailable { platform, asked } => {
                write!(
                    formatter,
                    "no {} audio backend is available; asked for {}",
                    platform,
                    if asked.is_empty() { "nothing".to_string() } else { asked.join(", ") }
                )
            }
            RouteError::TooManyChannels { backend, asked, supported } => write!(
                formatter,
                "{backend} carries {supported} channels, {asked} were requested"
            ),
        }
    }
}

/// Preference order per platform. General device APIs come before the narrow
/// ones, and the low-latency path comes before the generic path.
///
/// * Android: AAudio → Oboe → OpenSL ES → AudioTrack. AAudio is the modern
///   low-latency API; Oboe wraps it and falls back to OpenSL ES on old devices;
///   AudioTrack is the compatibility floor.
/// * Linux: PipeWire → PulseAudio → JACK → ALSA. PipeWire serves both Pulse and
///   JACK clients, so it wins where it exists; ALSA is the always-present floor.
/// * Windows: WASAPI → XAudio2 → DirectSound → WinMM. WASAPI is the current
///   endpoint API; XAudio2 is the game mixer on top of it; the rest are legacy.
pub fn preference(platform: Platform) -> &'static [&'static str] {
    match platform {
        Platform::Android => &["aaudio", "oboe", "opensl", "audiotrack"],
        Platform::Linux => &["pipewire", "pulseaudio", "jack", "alsa"],
        Platform::Windows => &["wasapi", "xaudio2", "directsound", "winmm"],
    }
}

pub fn all() -> &'static [Backend] {
    &BACKENDS
}

/// Look a row up by platform and id. Ids are only unique within a platform, so
/// both are required: Linux and Windows each have `surround-51`.
pub fn find(platform: Platform, id: &str) -> Option<&'static Backend> {
    BACKENDS
        .iter()
        .find(|backend| backend.platform == platform && backend.id == id)
}

/// Every row for one platform, in table order.
pub fn for_platform(platform: Platform) -> Vec<&'static Backend> {
    BACKENDS.iter().filter(|backend| backend.platform == platform).collect()
}

/// Rows whose status is at least `Impl` (the honest count the catalogue quotes).
pub fn implemented() -> Vec<&'static Backend> {
    BACKENDS.iter().filter(|backend| backend.status == Status::Impl).collect()
}

/// Pick the first preferred backend present in `available`.
///
/// `available` is what the probe found, by id. Unknown ids are ignored, so a
/// caller can pass a raw device list without filtering it first.
pub fn select(platform: Platform, available: &[&str]) -> Option<&'static Backend> {
    preference(platform)
        .iter()
        .find(|id| available.iter().any(|candidate| candidate == *id))
        .and_then(|id| {
            BACKENDS
                .iter()
                .find(|backend| backend.platform == platform && backend.id == *id)
        })
}

/// Select and check the channel count in one step.
pub fn open(platform: Platform, available: &[&str], channels: u8) -> Result<&'static Backend, RouteError> {
    let backend = select(platform, available).ok_or_else(|| RouteError::NothingAvailable {
        platform,
        asked: preference(platform).to_vec(),
    })?;
    if channels > backend.channels {
        return Err(RouteError::TooManyChannels {
            backend: backend.name,
            asked: channels,
            supported: backend.channels,
        });
    }
    Ok(backend)
}

/// Counts per platform, in `Platform::ALL` order. Used by `tsbe audio` and the
/// catalogue section header so the numbers cannot drift from the table.
pub fn counts() -> [(Platform, usize); 3] {
    Platform::ALL.map(|platform| (platform, for_platform(platform).len()))
}

/// One line per platform with its preference chain, for the CLI.
pub fn summary() -> String {
    let mut lines = Vec::new();
    for platform in Platform::ALL {
        let chain = preference(platform)
            .iter()
            .map(|id| find(platform, id).map(|backend| backend.name).unwrap_or(*id))
            .collect::<Vec<_>>()
            .join(" > ");
        lines.push(format!(
            "{}: {} backends, {} implemented; prefer {chain}",
            platform.label(),
            for_platform(platform).len(),
            for_platform(platform)
                .iter()
                .filter(|backend| backend.status == Status::Impl)
                .count()
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_is_forty_thirty_thirty() {
        let counts = counts();
        assert_eq!(counts[0], (Platform::Android, 40));
        assert_eq!(counts[1], (Platform::Linux, 30));
        assert_eq!(counts[2], (Platform::Windows, 30));
        assert_eq!(BACKENDS.len(), 100);
        // The catalogue's claim is 100 rows; this is the test behind it.
        assert_eq!(counts.iter().map(|(_, n)| n).sum::<usize>(), 100);
    }

    #[test]
    fn ids_are_unique_within_a_platform() {
        for platform in Platform::ALL {
            let mut seen = HashSet::new();
            for backend in for_platform(platform) {
                assert!(
                    seen.insert(backend.id),
                    "{} repeats id {}",
                    platform.label(),
                    backend.id
                );
            }
        }
    }

    #[test]
    fn names_are_unique_within_a_platform() {
        for platform in Platform::ALL {
            let mut seen = HashSet::new();
            for backend in for_platform(platform) {
                assert!(
                    seen.insert(backend.name),
                    "{} repeats name {}",
                    platform.label(),
                    backend.name
                );
            }
        }
    }

    #[test]
    fn every_preferred_id_exists_on_its_platform() {
        for platform in Platform::ALL {
            for id in preference(platform) {
                let found = BACKENDS
                    .iter()
                    .find(|backend| backend.platform == platform && backend.id == *id);
                assert!(found.is_some(), "{} prefers missing {id}", platform.label());
            }
        }
    }

    #[test]
    fn routing_prefers_the_modern_api_then_falls_back() {
        let all_linux = ["pipewire", "pulseaudio", "jack", "alsa"];
        assert_eq!(select(Platform::Linux, &all_linux).unwrap().id, "pipewire");
        assert_eq!(
            select(Platform::Linux, &["pulseaudio", "alsa"]).unwrap().id,
            "pulseaudio"
        );
        assert_eq!(select(Platform::Linux, &["alsa"]).unwrap().id, "alsa");

        let all_android = ["aaudio", "oboe", "opensl", "audiotrack"];
        assert_eq!(select(Platform::Android, &all_android).unwrap().id, "aaudio");
        assert_eq!(
            select(Platform::Android, &["opensl", "audiotrack"]).unwrap().id,
            "opensl"
        );

        let all_windows = ["wasapi", "xaudio2", "directsound", "winmm"];
        assert_eq!(select(Platform::Windows, &all_windows).unwrap().id, "wasapi");
        assert_eq!(
            select(Platform::Windows, &["directsound", "winmm"]).unwrap().id,
            "directsound"
        );
    }

    #[test]
    fn unknown_and_foreign_ids_are_ignored() {
        // AAudio is not a Linux backend; passing it must not select it.
        assert!(select(Platform::Linux, &["aaudio"]).is_none());
        assert!(select(Platform::Linux, &["nonsense", "alsa"]).is_some());
        assert_eq!(select(Platform::Linux, &["nonsense", "alsa"]).unwrap().id, "alsa");
    }

    #[test]
    fn open_reports_missing_backend_and_channel_overflow() {
        let error = open(Platform::Windows, &[], 2).unwrap_err();
        assert!(matches!(error, RouteError::NothingAvailable { .. }));
        assert!(error.to_string().contains("no Windows audio backend"));

        let error = open(Platform::Linux, &["alsa"], 32).unwrap_err();
        assert_eq!(
            error,
            RouteError::TooManyChannels { backend: "ALSA", asked: 32, supported: 8 }
        );
        assert!(error.to_string().contains("8 channels"));

        // 5.1 fits on ALSA's eight channels.
        let backend = open(Platform::Linux, &["alsa"], 6).unwrap();
        assert_eq!(backend.channels, 8);
    }

    #[test]
    fn low_latency_rows_are_the_ones_a_rhythm_game_needs() {
        let find = |platform, id| {
            BACKENDS
                .iter()
                .find(|backend| backend.platform == platform && backend.id == id)
                .unwrap_or_else(|| panic!("missing {id}"))
        };
        assert_eq!(find(Platform::Android, "aaudio").latency, Latency::Low);
        assert_eq!(find(Platform::Linux, "pipewire").latency, Latency::Low);
        assert_eq!(find(Platform::Windows, "wasapi-exclusive").latency, Latency::Low);
        // Streaming is not the low-latency path, and must not claim to be.
        assert_eq!(find(Platform::Android, "exoplayer").latency, Latency::Normal);
        assert_eq!(find(Platform::Windows, "winmm").latency, Latency::High);
    }

    /// Resolves a `dsp` label to its real symbol.
    ///
    /// Every arm names the type or function that the label claims, so a renamed
    /// processor fails to compile here instead of leaving a row pointing at
    /// nothing. `size_of` only needs the type to exist; the function arms use a
    /// typed fn pointer for the same reason.
    fn resolve_processor(name: &str) -> bool {
        use crate::audio;
        use crate::audio_dsp as dsp;

        match name {
            "Equaliser" => std::mem::size_of::<dsp::Equaliser>() > 0,
            "BassBoost" => std::mem::size_of::<dsp::BassBoost>() > 0,
            "Virtualiser" => std::mem::size_of::<dsp::Virtualiser>() > 0,
            "Reverb" => std::mem::size_of::<dsp::Reverb>() > 0,
            "Echo" => std::mem::size_of::<dsp::Echo>() > 0,
            "Distortion" => std::mem::size_of::<dsp::Distortion>() > 0,
            "Hrtf" => std::mem::size_of::<dsp::Hrtf>() > 0,
            "Compressor" => std::mem::size_of::<dsp::Compressor>() > 0,
            "Limiter" => std::mem::size_of::<dsp::Limiter>() > 0,
            "NoiseSuppressor" => std::mem::size_of::<dsp::NoiseSuppressor>() > 0,
            "EchoCanceller" => std::mem::size_of::<dsp::EchoCanceller>() > 0,
            "AutomaticGain" => std::mem::size_of::<dsp::AutomaticGain>() > 0,
            "downmix_51" => {
                let f: fn(&[f32]) -> (f32, f32) = dsp::downmix_51;
                f(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]) == (0.0, 0.0)
            }
            "downmix_71" => {
                let f: fn(&[f32]) -> (f32, f32) = dsp::downmix_71;
                f(&[0.0; 8]) == (0.0, 0.0)
            }
            "spatialise" => {
                let f: fn(dsp::Source, f32) -> dsp::SpatialGain = dsp::spatialise;
                std::mem::size_of_val(&f) > 0
            }
            "encode_ambisonic" => {
                let f: fn(f32, f32, f32) -> dsp::Ambisonic = dsp::encode_ambisonic;
                std::mem::size_of_val(&f) > 0
            }
            "midi::parse" => {
                let f: fn(&[u8]) -> Result<crate::midi::MidiFile, crate::midi::MidiError> =
                    crate::midi::parse;
                std::mem::size_of_val(&f) > 0
            }
            "audio::wav_encode" => {
                let f: fn(&audio::AudioBuffer) -> Vec<u8> = audio::wav_encode;
                std::mem::size_of_val(&f) > 0
            }
            other => panic!("{other} is not a processor this test knows"),
        }
    }

    #[test]
    fn implemented_rows_name_their_rust_processor() {
        // The honesty rule for this table: an Impl row must point at the
        // function that makes it real, and a row that is not Impl must not name
        // one. Otherwise "implemented" is a label with nothing behind it.
        for backend in BACKENDS.iter() {
            match (backend.status, backend.dsp) {
                (Status::Impl, Some(name)) => {
                    assert!(!name.is_empty(), "{} names an empty processor", backend.id);
                    assert!(
                        resolve_processor(name),
                        "{} names {name}, which does not resolve",
                        backend.id
                    );
                }
                (Status::Impl, None) => {
                    panic!("{} is Impl with no processor", backend.id)
                }
                (_, Some(name)) => {
                    panic!("{} is {} but names {name}", backend.id, backend.status.label())
                }
                _ => {}
            }
        }
    }

    #[test]
    fn every_implemented_row_can_be_named_in_a_report() {
        let implemented = implemented();
        assert!(implemented.len() >= 15, "only {} rows implemented", implemented.len());
        for backend in implemented {
            let line = backend.line();
            assert!(line.contains(backend.name));
            assert!(line.contains("rust dsp"), "{line} does not show its processor");
        }
    }

    #[test]
    fn summary_mentions_each_platform_and_its_chain() {
        let text = summary();
        for platform in Platform::ALL {
            assert!(text.contains(platform.label()));
        }
        assert!(text.contains("PipeWire > PulseAudio"), "{text}");
        assert!(text.contains("AAudio > Oboe"), "{text}");
    }
}
