//! Sound manager, ported from `games/audio/sound.ts`.
//!
//! A mixing graph independent of Web Audio: buses, per-voice gain and priority,
//! voice stealing, and music ducking. The host maps the resulting gains onto its
//! audio backend; checks read them directly.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Master,
    Music,
    Sfx,
    Voice,
}

impl Bus {
    fn index(self) -> usize {
        match self {
            Bus::Master => 0,
            Bus::Music => 1,
            Bus::Sfx => 2,
            Bus::Voice => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BusState {
    pub gain: f64,
    pub mute: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PlayOptions {
    pub gain: f64,
    pub priority: i32,
    pub looped: bool,
    pub bus: Bus,
}

impl Default for PlayOptions {
    fn default() -> Self {
        PlayOptions {
            gain: 1.0,
            priority: 0,
            looped: false,
            bus: Bus::Sfx,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub id: String,
    pub bus: Bus,
    pub gain: f64,
    pub priority: i32,
    pub looped: bool,
    pub started_at: u64,
}

pub struct SoundManager {
    pub buses: [BusState; 4],
    pub max_voices: usize,
    voices: Vec<Voice>,
    clock: u64,
    duck: f64,
    duck_left: f64,
}

impl Default for SoundManager {
    fn default() -> Self {
        SoundManager::new(16)
    }
}

impl SoundManager {
    pub fn new(max_voices: usize) -> Self {
        SoundManager {
            buses: [
                BusState { gain: 1.0, mute: false },
                BusState { gain: 0.7, mute: false },
                BusState { gain: 0.9, mute: false },
                BusState { gain: 1.0, mute: false },
            ],
            max_voices,
            voices: Vec::new(),
            clock: 0,
            duck: 0.0,
            duck_left: 0.0,
        }
    }

    pub fn set_bus(&mut self, bus: Bus, gain: f64) {
        self.buses[bus.index()].gain = clamp01(gain);
    }

    pub fn set_mute(&mut self, bus: Bus, mute: bool) {
        self.buses[bus.index()].mute = mute;
    }

    /// Final linear gain for a bus, including master and ducking.
    pub fn bus_gain(&self, bus: Bus) -> f64 {
        let master = if self.buses[Bus::Master.index()].mute {
            0.0
        } else {
            self.buses[Bus::Master.index()].gain
        };
        let own = if self.buses[bus.index()].mute {
            0.0
        } else {
            self.buses[bus.index()].gain
        };
        if bus == Bus::Music && !self.buses[Bus::Music.index()].mute {
            return master * own * (1.0 - self.duck);
        }
        master * own
    }

    pub fn play(&mut self, id: &str, opts: PlayOptions) -> Option<Voice> {
        if let Some(voice) = self.voices.iter().find(|voice| voice.id == id) {
            return Some(voice.clone());
        }
        if self.voices.len() >= self.max_voices {
            self.steal();
        }
        let voice = Voice {
            id: id.to_string(),
            bus: opts.bus,
            gain: clamp01(opts.gain),
            priority: opts.priority,
            looped: opts.looped,
            started_at: self.clock,
        };
        self.clock += 1;
        self.voices.push(voice.clone());
        Some(voice)
    }

    /// Removes the lowest-priority, oldest voice to make room.
    fn steal(&mut self) {
        let mut victim: Option<usize> = None;
        for (index, voice) in self.voices.iter().enumerate() {
            let better = match victim {
                None => true,
                Some(current) => {
                    let held = &self.voices[current];
                    voice.priority < held.priority
                        || (voice.priority == held.priority && voice.started_at < held.started_at)
                }
            };
            if better {
                victim = Some(index);
            }
        }
        if let Some(index) = victim {
            self.voices.remove(index);
        }
    }

    pub fn stop(&mut self, id: &str) -> bool {
        let before = self.voices.len();
        self.voices.retain(|voice| voice.id != id);
        self.voices.len() != before
    }

    pub fn stop_bus(&mut self, bus: Bus) -> usize {
        let before = self.voices.len();
        self.voices.retain(|voice| voice.bus != bus);
        before - self.voices.len()
    }

    /// Lowers music while a sting or voice line plays.
    pub fn duck_music(&mut self, amount: f64, seconds: f64) {
        self.duck = clamp01(self.duck.max(amount));
        self.duck_left = self.duck_left.max(seconds);
    }

    pub fn update(&mut self, dt: f64) {
        if self.duck_left <= 0.0 {
            return;
        }
        self.duck_left = (self.duck_left - dt).max(0.0);
        if self.duck_left == 0.0 {
            self.duck = 0.0;
        }
    }

    /// Gain a voice is actually heard at.
    pub fn voice_gain(&self, id: &str) -> f64 {
        self.voices
            .iter()
            .find(|voice| voice.id == id)
            .map(|voice| self.bus_gain(voice.bus) * voice.gain)
            .unwrap_or(0.0)
    }

    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// True when the master bus is silent, so the host can suspend audio.
    pub fn silent(&self) -> bool {
        self.bus_gain(Bus::Sfx) == 0.0 && self.bus_gain(Bus::Music) == 0.0
    }
}

pub struct SoundFeature;

impl Feature for SoundFeature {
    fn key(&self) -> &'static str {
        "sound"
    }

    fn name(&self) -> &'static str {
        "Sound manager"
    }

    fn id(&self) -> u32 {
        10
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "SoundManager.play",
            "stop",
            "setBus",
            "setMute",
            "duckMusic",
            "voiceGain",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut bus = SoundManager::new(4);
        bus.set_bus(Bus::Master, 0.5);
        bus.set_bus(Bus::Sfx, 0.8);
        c.close("bus gains multiply", bus.bus_gain(Bus::Sfx), 0.4, 1e-9);

        bus.play(
            "sword",
            PlayOptions {
                gain: 0.5,
                ..PlayOptions::default()
            },
        );
        c.close("voice gain chains through the bus", bus.voice_gain("sword"), 0.2, 1e-9);

        bus.set_mute(Bus::Master, true);
        c.close("muted master is exact zero", bus.bus_gain(Bus::Sfx), 0.0, 1e-12);
        c.ok("silent reports true", bus.silent());
        bus.set_mute(Bus::Master, false);

        let mut music = SoundManager::new(16);
        music.set_bus(Bus::Music, 1.0);
        music.set_bus(Bus::Master, 1.0);
        music.play(
            "theme",
            PlayOptions {
                bus: Bus::Music,
                ..PlayOptions::default()
            },
        );
        music.duck_music(0.5, 0.2);
        c.close("duck lowers music", music.bus_gain(Bus::Music), 0.5, 1e-9);
        c.close("duck leaves sfx alone", music.bus_gain(Bus::Sfx), 0.9, 1e-9);
        music.update(0.3);
        c.close("duck recovers", music.bus_gain(Bus::Music), 1.0, 1e-9);

        let mut limited = SoundManager::new(2);
        limited.play("low", PlayOptions::default());
        limited.play(
            "high",
            PlayOptions {
                priority: 9,
                ..PlayOptions::default()
            },
        );
        limited.play(
            "new",
            PlayOptions {
                priority: 5,
                ..PlayOptions::default()
            },
        );
        c.eq_usize("voice cap holds", limited.voice_count(), 2);
        c.ok("high priority survives stealing", limited.voice_gain("high") > 0.0);
        c.ok("stop removes a voice", limited.stop("high"));
        c.eq_usize("count drops", limited.voice_count(), 1);
        c.eq_usize("stopBus clears a bus", limited.stop_bus(Bus::Sfx), 1);

        c.eq_str(
            "play returns the voice",
            SoundManager::new(16)
                .play("a", PlayOptions::default())
                .map(|voice| voice.id)
                .as_deref()
                .unwrap_or(""),
            "a",
        );
    }
}
