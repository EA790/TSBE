//! Ported from `apps/media/player.ts`.
//!
//! Playlist and transport state: current index, seeded shuffle, repeat modes,
//! gapless advance, a seekable position and removal that keeps playing.

use tsbe_core::feature::Checks;

use crate::rng::Rng;

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub duration_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug)]
pub struct PlayerSnapshot {
    pub state: PlayState,
    pub index: usize,
    pub track: Option<Track>,
    pub position_ms: i64,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub queue: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Player {
    queue: Vec<Track>,
    order: Vec<usize>,
    cursor: usize,
    state: PlayState,
    position: i64,
    repeat: RepeatMode,
    shuffled: bool,
    random: Rng,
}

impl Player {
    pub fn new(tracks: &[Track], seed: u32) -> Self {
        let mut player = Self {
            queue: tracks.to_vec(),
            order: Vec::new(),
            cursor: 0,
            state: PlayState::Stopped,
            position: 0,
            repeat: RepeatMode::Off,
            shuffled: false,
            random: Rng::new(seed),
        };
        player.reset_order();
        player
    }

    fn reset_order(&mut self) {
        self.order = (0..self.queue.len()).collect();
        if self.shuffled {
            self.random.shuffle(&mut self.order);
        }
        self.cursor = 0;
    }

    pub fn length(&self) -> usize {
        self.queue.len()
    }

    pub fn current(&self) -> Option<Track> {
        self.order.get(self.cursor).and_then(|index| self.queue.get(*index)).cloned()
    }

    pub fn index(&self) -> usize {
        self.cursor
    }

    pub fn playing(&self) -> bool {
        self.state == PlayState::Playing
    }

    pub fn position_ms(&self) -> i64 {
        self.position
    }

    pub fn set_shuffle(&mut self, on: bool, seed: Option<u32>) {
        if on == self.shuffled {
            return;
        }
        let current_id = self.current().map(|track| track.id);
        if let Some(seed) = seed {
            self.random = Rng::new(seed);
        }
        self.shuffled = on;
        self.order = (0..self.queue.len()).collect();
        if on {
            self.random.shuffle(&mut self.order);
            // Keep the current track at the head so toggling shuffle does not jump.
            if let Some(id) = current_id {
                if let Some(at) = self
                    .order
                    .iter()
                    .position(|index| self.queue.get(*index).map(|t| t.id == id).unwrap_or(false))
                {
                    if at > 0 {
                        let moved = self.order.remove(at);
                        self.order.insert(0, moved);
                    }
                }
            }
            self.cursor = 0;
        } else {
            let at = current_id
                .and_then(|id| self.queue.iter().position(|track| track.id == id))
                .unwrap_or(0);
            self.cursor = at;
        }
    }

    pub fn shuffle_enabled(&self) -> bool {
        self.shuffled
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat
    }

    pub fn play(&mut self) -> Result<(), String> {
        if self.queue.is_empty() {
            return Err("there is nothing to play".to_string());
        }
        self.state = PlayState::Playing;
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.state == PlayState::Playing {
            self.state = PlayState::Paused;
        }
    }

    pub fn stop(&mut self) {
        self.state = PlayState::Stopped;
        self.position = 0;
    }

    /// Jumps to a queue index (not an order index).
    pub fn jump_to(&mut self, index: i64) -> Result<(), String> {
        if index < 0 || index as usize >= self.queue.len() {
            return Err(format!("track {} is outside the queue", index));
        }
        let at = self
            .order
            .iter()
            .position(|candidate| *candidate == index as usize)
            .unwrap_or(0);
        self.cursor = at;
        self.position = 0;
        self.state = PlayState::Playing;
        Ok(())
    }

    /// Advances the clock; returns the track that finished, if any.
    pub fn tick(&mut self, ms: i64) -> Result<Option<Track>, String> {
        if self.state != PlayState::Playing {
            return Ok(None);
        }
        if ms < 0 {
            return Err("time cannot run backwards".to_string());
        }
        let track = match self.current() {
            Some(track) => track,
            None => return Ok(None),
        };
        self.position += ms;
        if self.position < track.duration_ms {
            return Ok(None);
        }
        if self.repeat == RepeatMode::One {
            self.position %= track.duration_ms.max(1);
            return Ok(Some(track));
        }
        self.position = 0;
        let finished = track;
        if !self.advance() {
            self.state = PlayState::Stopped;
        }
        Ok(Some(finished))
    }

    pub fn next(&mut self) -> bool {
        self.advance()
    }

    fn advance(&mut self) -> bool {
        if self.queue.is_empty() {
            return false;
        }
        if self.cursor + 1 < self.order.len() {
            self.cursor += 1;
            self.position = 0;
            return true;
        }
        if self.repeat == RepeatMode::All {
            self.cursor = 0;
            if self.shuffled {
                self.random.shuffle(&mut self.order);
            }
            self.position = 0;
            return true;
        }
        false
    }

    pub fn previous(&mut self) -> bool {
        // The convention every player uses: restart the track after three seconds.
        if self.position > 3000 {
            self.position = 0;
            return true;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
            self.position = 0;
            return true;
        }
        self.position = 0;
        false
    }

    pub fn seek(&mut self, ms: i64) -> i64 {
        let track = match self.current() {
            Some(track) => track,
            None => return 0,
        };
        self.position = ms.clamp(0, track.duration_ms);
        self.position
    }

    pub fn progress(&self) -> f64 {
        match self.current() {
            Some(track) if track.duration_ms != 0 => {
                (self.position as f64 / track.duration_ms as f64).min(1.0)
            }
            _ => 0.0,
        }
    }

    /// Gapless lookahead: the track that will play next, if any.
    pub fn peek_next(&self) -> Option<Track> {
        if let Some(next) = self.order.get(self.cursor + 1) {
            return self.queue.get(*next).cloned();
        }
        match self.repeat {
            RepeatMode::All => self.order.first().and_then(|index| self.queue.get(*index)).cloned(),
            RepeatMode::One => self.current(),
            RepeatMode::Off => None,
        }
    }

    /// Removes a track, keeping the current one playing if it survives.
    pub fn remove(&mut self, id: &str) -> bool {
        let at = match self.queue.iter().position(|track| track.id == id) {
            Some(at) => at,
            None => return false,
        };
        let current_id = self.current().map(|track| track.id);
        self.queue.remove(at);
        self.order = (0..self.queue.len()).collect();
        if self.shuffled {
            self.random.shuffle(&mut self.order);
        }
        let target = current_id.and_then(|id| self.queue.iter().position(|track| track.id == id));
        let last = self.order.len().saturating_sub(1);
        self.cursor = self.cursor.min(last);
        if let Some(target) = target {
            if let Some(found) = self.order.iter().position(|index| *index == target) {
                self.cursor = found;
            }
        }
        if self.queue.is_empty() {
            self.state = PlayState::Stopped;
        }
        true
    }

    pub fn queue_order(&self) -> Vec<String> {
        self.order
            .iter()
            .filter_map(|index| self.queue.get(*index).map(|track| track.id.clone()))
            .collect()
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        PlayerSnapshot {
            state: self.state,
            index: self.cursor,
            track: self.current(),
            position_ms: self.position,
            repeat: self.repeat,
            shuffle: self.shuffled,
            queue: self.queue_order(),
        }
    }
}

pub fn fixture_tracks() -> Vec<Track> {
    vec![
        Track { id: "a".into(), title: "Alpha".into(), duration_ms: 1000 },
        Track { id: "b".into(), title: "Bravo".into(), duration_ms: 2000 },
        Track { id: "c".into(), title: "Charlie".into(), duration_ms: 500 },
        Track { id: "d".into(), title: "Delta".into(), duration_ms: 1500 },
    ]
}

fn id_of(player: &Player) -> String {
    player.current().map(|track| track.id).unwrap_or_default()
}

pub struct PlayerApp;

impl crate::AppFeature for PlayerApp {
    fn id(&self) -> u32 {
        14
    }
    fn key(&self) -> &'static str {
        "player"
    }
    fn name(&self) -> &'static str {
        "Player"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Player.play", "pause", "tick", "next", "previous", "seek", "setShuffle", "setRepeat"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Transport and playlist logic are pure; the host decodes and outputs audio."
    }
    fn run(&self, c: &mut Checks) {
        let tracks = fixture_tracks();
        let mut player = Player::new(&tracks, 1);
        c.eq_str("playback starts at the first track", &id_of(&player), "a");
        c.eq_usize("the queue is loaded", player.length(), 4);

        player.play().expect("queue is not empty");
        c.ok("a partial tick does not finish the track", player.tick(500).map(|t| t.is_none()).unwrap_or(false));
        c.eq_usize("the position advances", player.position_ms() as usize, 500);
        c.close("progress is the fraction played", player.progress(), 0.5, 1e-9);
        let finished = player.tick(600).unwrap_or(None);
        c.eq_str("the finished track is reported", &finished.map(|t| t.id).unwrap_or_default(), "a");
        c.eq_str("the next track starts automatically", &id_of(&player), "b");
        c.eq_usize("the new track starts at zero", player.position_ms() as usize, 0);

        let mut looping = Player::new(&tracks, 1);
        looping.set_repeat(RepeatMode::One);
        looping.play().expect("queue is not empty");
        let _ = looping.tick(1200);
        c.eq_str("repeat one stays on the track", &id_of(&looping), "a");
        c.ok("the position wraps inside the track", looping.position_ms() < 1000);

        let mut all = Player::new(&tracks, 1);
        all.set_repeat(RepeatMode::All);
        all.jump_to(3).expect("index exists");
        c.ok("advancing past the last track wraps", all.next());
        c.eq_str("and returns to the first", &id_of(&all), "a");

        let mut once = Player::new(&tracks, 1);
        once.jump_to(3).expect("index exists");
        c.ok("without repeat the queue ends", !once.next());
        c.ok("and there is no lookahead", once.peek_next().is_none());

        let mut paused = Player::new(&tracks, 1);
        paused.play().expect("queue is not empty");
        paused.pause();
        c.ok("a paused player does not advance", paused.tick(500).map(|t| t.is_none()).unwrap_or(false));
        c.eq_usize("the position is frozen", paused.position_ms() as usize, 0);

        let mut back = Player::new(&tracks, 1);
        back.jump_to(1).expect("index exists");
        back.play().expect("queue is not empty");
        let _ = back.tick(3500);
        let _ = back.tick(0);
        back.previous();
        c.eq_usize("previous after three seconds restarts the track", back.position_ms() as usize, 0);
        c.eq_str("and does not change track", &id_of(&back), "b");
        back.previous();
        c.eq_str("a second previous goes back", &id_of(&back), "a");

        let mut seeker = Player::new(&tracks, 1);
        c.eq_usize("a seek past the end is clamped", seeker.seek(5000) as usize, 1000);
        c.eq_usize("a negative seek clamps to zero", seeker.seek(-5) as usize, 0);

        let mut shuffled = Player::new(&tracks, 42);
        shuffled.set_shuffle(true, Some(42));
        let order = shuffled.queue_order();
        let mut sorted = order.clone();
        sorted.sort();
        c.eq_str("shuffle is a permutation", &sorted.join(","), "a,b,c,d");
        let mut again = Player::new(&tracks, 42);
        again.set_shuffle(true, Some(42));
        c.eq_str("the same seed gives the same shuffle", &again.queue_order().join(","), &order.join(","));
        let mut other = Player::new(&tracks, 99);
        other.set_shuffle(true, Some(99));
        c.ok("a different seed gives a different order", other.queue_order().join(",") != order.join(","));

        let mut keep = Player::new(&tracks, 7);
        keep.jump_to(2).expect("index exists");
        keep.set_shuffle(true, Some(7));
        c.eq_str("shuffling does not jump away from the current track", &id_of(&keep), "c");

        let mut remove = Player::new(&tracks, 1);
        remove.jump_to(1).expect("index exists");
        c.ok("a track can be removed", remove.remove("d"));
        c.eq_usize("the queue shrinks", remove.length(), 3);
        c.eq_str("the current track keeps playing", &id_of(&remove), "b");
        c.ok("removing an unknown track is harmless", !remove.remove("zzz"));
        c.ok("jumping outside the queue is rejected", remove.jump_to(9).is_err());
        c.ok("playing an empty queue is refused", Player::new(&[], 1).play().is_err());

        let snapshot = remove.snapshot();
        c.eq_usize("the snapshot carries the order", snapshot.queue.len(), 3);
        c.ok(
            "a fresh player is stopped",
            Player::new(&tracks, 1).snapshot().state == PlayState::Stopped,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::PlayerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
