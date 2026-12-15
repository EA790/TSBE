//! Battle replay, ported from `games/battle/replay.ts`.
//!
//! Records one command list per tick and replays it deterministically. Playback
//! speed is ticks per update, seek clamps to the recording, and the checksum is
//! a stable hash of the whole tape, so two clients can prove they watched the
//! same battle.

use crate::json::{self, Value};
use crate::rng::hash_string;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayFrame {
    pub tick: i64,
    pub commands: Vec<String>,
}

pub struct BattleReplay {
    frames: Vec<ReplayFrame>,
    cursor: i64,
    carry: f64,
    pub speed: f64,
    pub loop_playback: bool,
}

impl Default for BattleReplay {
    fn default() -> Self {
        Self::new()
    }
}

impl BattleReplay {
    pub fn new() -> Self {
        BattleReplay {
            frames: Vec::new(),
            cursor: 0,
            carry: 0.0,
            speed: 1.0,
            loop_playback: false,
        }
    }

    /// Appends a tick. Ticks must increase and never repeat.
    pub fn record(&mut self, tick: i64, commands: Vec<String>) -> Result<ReplayFrame, String> {
        if let Some(last) = self.frames.last() {
            if tick <= last.tick {
                return Err(format!("tick {tick} is not after {}", last.tick));
            }
        }
        let frame = ReplayFrame { tick, commands };
        self.frames.push(frame.clone());
        Ok(frame)
    }

    pub fn length(&self) -> usize {
        self.frames.len()
    }

    pub fn tick(&self) -> i64 {
        self.cursor
    }

    pub fn done(&self) -> bool {
        self.cursor >= self.frames.len() as i64
    }

    /// Last tick number recorded, or -1 for an empty tape.
    pub fn last_tick(&self) -> i64 {
        self.frames.last().map(|frame| frame.tick).unwrap_or(-1)
    }

    pub fn seek(&mut self, tick: f64) -> i64 {
        if self.frames.is_empty() {
            self.cursor = 0;
            return 0;
        }
        self.cursor = tick.round().max(0.0).min(self.frames.len() as f64) as i64;
        self.cursor
    }

    /// The frame at the cursor, without advancing.
    pub fn peek(&self) -> Option<&ReplayFrame> {
        self.frames.get(self.cursor.max(0) as usize)
    }

    /// Advances by speed × dt × ticks. Returns the frames that played, so the
    /// caller can apply their commands in order.
    pub fn update(&mut self, dt: f64, ticks_per_second: f64) -> Vec<ReplayFrame> {
        if self.done() && !self.loop_playback {
            return Vec::new();
        }
        self.carry += dt.max(0.0) * ticks_per_second * self.speed;
        let steps = self.carry.floor();
        self.carry -= steps;
        let mut played = Vec::new();
        for _ in 0..(steps as i64).max(0) {
            if self.cursor >= self.frames.len() as i64 {
                if !self.loop_playback {
                    break;
                }
                self.cursor = 0;
            }
            let frame = self.frames[self.cursor as usize].clone();
            played.push(frame);
            self.cursor += 1;
        }
        if self.loop_playback
            && !self.frames.is_empty()
            && self.cursor >= self.frames.len() as i64
        {
            self.cursor = 0;
        }
        played
    }

    /// Stable hash over the full tape, for desync checks.
    pub fn checksum(&self) -> String {
        let mut h: u32 = 0x811c_9dc5;
        for frame in &self.frames {
            let stamp = format!("{}|{}", frame.tick, frame.commands.join(","));
            h ^= hash_string(&stamp);
            h = h.wrapping_mul(0x0100_0193);
        }
        format!("{h:08x}")
    }

    /// Exports the tape for storage or a share link.
    pub fn export(&self) -> String {
        let value = Value::obj(vec![
            ("version", Value::Num(1.0)),
            (
                "frames",
                Value::Arr(
                    self.frames
                        .iter()
                        .map(|frame| {
                            Value::obj(vec![
                                ("tick", Value::Num(frame.tick as f64)),
                                (
                                    "commands",
                                    Value::Arr(
                                        frame
                                            .commands
                                            .iter()
                                            .map(|command| Value::str(command))
                                            .collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        json::write(&value)
    }

    pub fn import(text: &str) -> Result<BattleReplay, String> {
        let raw = json::parse(text)?;
        let version = raw.get("version").and_then(Value::as_f64).unwrap_or(0.0);
        if version != 1.0 {
            return Err("unsupported replay format".to_string());
        }
        let frames = match raw.get("frames") {
            Some(Value::Arr(frames)) => frames,
            _ => return Err("unsupported replay format".to_string()),
        };
        let mut replay = BattleReplay::new();
        for frame in frames {
            let tick = frame
                .get("tick")
                .and_then(Value::as_f64)
                .ok_or_else(|| "frame without a tick".to_string())?;
            let commands = match frame.get("commands") {
                Some(Value::Arr(commands)) => commands
                    .iter()
                    .filter_map(|command| command.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            replay.record(tick as i64, commands)?;
        }
        Ok(replay)
    }
}

fn ticks(frames: &[ReplayFrame]) -> Vec<String> {
    frames.iter().map(|frame| frame.tick.to_string()).collect()
}

pub struct ReplayFeature;

impl Feature for ReplayFeature {
    fn key(&self) -> &'static str {
        "battle-replay"
    }

    fn name(&self) -> &'static str {
        "Battle replay"
    }

    fn id(&self) -> u32 {
        48
    }

    fn group(&self) -> &'static str {
        "battle"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "BattleReplay.record",
            "update",
            "seek",
            "peek",
            "checksum",
            "export",
            "import",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut replay = BattleReplay::new();
        replay
            .record(0, vec!["move:1,2".to_string(), "attack:3".to_string()])
            .unwrap();
        replay.record(1, vec!["move:4,5".to_string()]).unwrap();
        replay.record(2, Vec::new()).unwrap();
        c.eq_usize("frames are recorded", replay.length(), 3);
        c.eq_usize("last tick is exposed", replay.last_tick() as usize, 2);

        c.eq_str(
            "peek returns the current frame",
            &replay
                .peek()
                .map(|frame| frame.commands.join(","))
                .unwrap_or_default(),
            "move:1,2,attack:3",
        );
        c.eq_str(
            "one tick plays at 1x",
            &ticks(&replay.update(1.0 / 30.0, 30.0)).join(","),
            "0",
        );

        replay.seek(0.0);
        let played = replay.update(2.0 / 30.0, 30.0);
        c.eq_str("two ticks play at 1x", &ticks(&played).join(","), "0,1");

        replay.seek(0.0);
        replay.speed = 2.0;
        let fast = replay.update(2.0 / 30.0, 30.0);
        c.eq_str(
            "double speed plays double ticks",
            &ticks(&fast).join(","),
            "0,1,2",
        );
        c.ok("replay reaches the end", replay.done());

        replay.speed = 1.0;
        c.ok(
            "finished replay plays nothing",
            replay.update(1.0, 30.0).is_empty(),
        );
        replay.seek(2.0);
        replay.loop_playback = true;
        let looped = replay.update(1.0 / 30.0, 30.0);
        c.eq_str(
            "looping replays the last frame",
            &ticks(&looped).join(","),
            "2",
        );

        replay.loop_playback = false;
        c.eq_usize("seek clamps to the end", replay.seek(99.0) as usize, 3);
        c.eq_usize("seek clamps to the start", replay.seek(-5.0) as usize, 0);

        let hash = replay.checksum();
        c.eq_str("checksum is stable", &replay.checksum(), &hash);
        let copy = BattleReplay::import(&replay.export()).unwrap();
        c.eq_str("export and import preserve the tape", &copy.checksum(), &hash);
        c.eq_usize("imported tape has the frames", copy.length(), 3);

        c.ok(
            "out-of-order ticks are rejected",
            replay.record(2, vec!["late".to_string()]).is_err(),
        );
        c.ok(
            "unsupported format is rejected",
            BattleReplay::import("{\"version\":9}").is_err(),
        );

        let mut empty = BattleReplay::new();
        c.ok("empty replay plays nothing", empty.update(1.0, 30.0).is_empty());
        c.close("empty last tick", empty.last_tick() as f64, -1.0, 1e-12);
        c.eq_usize(
            "seek on an empty tape stays at zero",
            BattleReplay::new().seek(4.0) as usize,
            0,
        );
    }
}
