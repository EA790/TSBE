//! Deterministic multiplayer lockstep, ported from `games/net/lockstep.ts`.
//!
//! Lockstep: every peer submits one command per tick, the tick commits only
//! when all peers have submitted, and commands are ordered by player id so every
//! peer applies the same sequence. A per-tick checksum catches desync at the
//! tick it happens instead of three turns later.
//!
//! No sockets here. The host plugs a transport under `send`/`receive`; loopback
//! is the same contract.

use std::collections::{BTreeMap, HashMap};

use crate::json::{self, Value};
use crate::rng::hash_string;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub tick: u32,
    pub player: String,
    pub seq: u32,
    pub action: String,
    pub payload: Option<Value>,
}

impl Command {
    fn to_value(&self) -> Value {
        let mut entries = vec![
            ("tick".to_string(), Value::Num(self.tick as f64)),
            ("player".to_string(), Value::Str(self.player.clone())),
            ("seq".to_string(), Value::Num(self.seq as f64)),
            ("action".to_string(), Value::Str(self.action.clone())),
        ];
        if let Some(payload) = &self.payload {
            entries.push(("payload".to_string(), payload.clone()));
        }
        Value::Obj(entries)
    }
}

pub fn encode_command(command: &Command) -> String {
    json::write(&command.to_value())
}

pub fn decode_command(text: &str) -> Result<Command, String> {
    let value = json::parse(text).map_err(|_| "malformed command".to_string())?;
    let tick = value
        .get("tick")
        .and_then(Value::as_f64)
        .ok_or("malformed command")?;
    let player = value
        .get("player")
        .and_then(Value::as_str)
        .ok_or("malformed command")?
        .to_string();
    let action = value
        .get("action")
        .and_then(Value::as_str)
        .ok_or("malformed command")?
        .to_string();
    let seq = value.get("seq").and_then(Value::as_f64).unwrap_or(0.0) as u32;
    Ok(Command {
        tick: tick as u32,
        player,
        seq,
        action,
        payload: value.get("payload").cloned(),
    })
}

pub struct LockstepSession {
    pub seed: u32,
    players: Vec<String>,
    inbox: BTreeMap<u32, Vec<(String, Command)>>,
    log: Vec<Command>,
    seq: HashMap<String, u32>,
    checksum: u32,
}

impl LockstepSession {
    pub fn new(players: &[&str], seed: u32) -> Result<Self, String> {
        if players.is_empty() {
            return Err("need at least one player".into());
        }
        let mut sorted: Vec<String> = players.iter().map(|player| (*player).to_string()).collect();
        sorted.sort();
        sorted.dedup();
        if sorted.len() != players.len() {
            return Err("duplicate player id".into());
        }
        Ok(LockstepSession {
            seed,
            players: sorted,
            inbox: BTreeMap::new(),
            log: Vec::new(),
            seq: HashMap::new(),
            checksum: 0,
        })
    }

    pub fn ticks_committed(&self) -> u32 {
        self.log.last().map(|command| command.tick + 1).unwrap_or(0)
    }

    /// Queues this peer's command for a tick.
    pub fn submit(
        &mut self,
        player: &str,
        tick: u32,
        action: &str,
        payload: Option<Value>,
    ) -> Result<Command, String> {
        if !self.players.iter().any(|known| known == player) {
            return Err(format!("unknown player {player}"));
        }
        let next = self.seq.get(player).copied().unwrap_or(0) + 1;
        self.seq.insert(player.to_string(), next);
        let command = Command {
            tick,
            player: player.to_string(),
            seq: next,
            action: action.to_string(),
            payload,
        };
        let slot = self.inbox.entry(tick).or_default();
        if slot.iter().any(|(name, _)| name == player) {
            return Err(format!("duplicate command for {player} on tick {tick}"));
        }
        slot.push((player.to_string(), command.clone()));
        Ok(command)
    }

    /// Accepts a command from the wire, rejecting duplicates and old ticks.
    pub fn receive(&mut self, text: &str) -> Result<Command, String> {
        let command = decode_command(text)?;
        if command.tick < self.ticks_committed() {
            return Err(format!("command for committed tick {}", command.tick));
        }
        let slot = self.inbox.entry(command.tick).or_default();
        if slot.iter().any(|(name, _)| name == &command.player) {
            return Err(format!("duplicate command from {}", command.player));
        }
        slot.push((command.player.clone(), command.clone()));
        Ok(command)
    }

    /// True when every peer has submitted for the tick.
    pub fn ready(&self, tick: u32) -> bool {
        self.inbox
            .get(&tick)
            .map(|slot| slot.len() == self.players.len())
            .unwrap_or(false)
    }

    /// Commits a tick in player order; returns the applied commands.
    pub fn commit(&mut self, tick: u32) -> Result<Vec<Command>, String> {
        if !self.ready(tick) {
            return Err(format!("tick {tick} is not ready"));
        }
        let slot = self.inbox.remove(&tick).unwrap_or_default();
        let mut ordered = Vec::with_capacity(self.players.len());
        for player in &self.players {
            if let Some((_, command)) = slot.iter().find(|(name, _)| name == player) {
                ordered.push(command.clone());
            }
        }
        for command in &ordered {
            self.log.push(command.clone());
            let stamp = format!("{}:{}:{}", command.player, command.seq, command.action);
            self.checksum = self
                .checksum
                .wrapping_mul(16_777_619)
                ^ hash_string(&stamp);
        }
        Ok(ordered)
    }

    /// Rolling checksum of committed commands; compare between peers.
    pub fn desync_hash(&self) -> String {
        format!("{:08x}", self.checksum)
    }

    pub fn seed_hash(&self) -> String {
        format!("{:08x}", hash_string(&format!("seed:{}", self.seed)))
    }

    pub fn log_for(&self, tick: u32) -> Vec<Command> {
        self.log
            .iter()
            .filter(|command| command.tick == tick)
            .cloned()
            .collect()
    }
}

pub struct NetworkingFeature;

impl Feature for NetworkingFeature {
    fn key(&self) -> &'static str {
        "networking"
    }

    fn name(&self) -> &'static str {
        "Networking (multiplayer lockstep)"
    }

    fn id(&self) -> u32 {
        13
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "LockstepSession.submit",
            "receive",
            "ready",
            "commit",
            "desyncHash",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut session = LockstepSession::new(&["zoe", "ada"], 42).unwrap();
        c.eq_str(
            "seed hash is stable",
            &session.seed_hash(),
            &format!("{:08x}", hash_string("seed:42")),
        );
        c.ok("tick is not ready with no commands", !session.ready(0));

        let mine = session
            .submit("zoe", 0, "move", Some(Value::obj(vec![("x", Value::Num(3.0))])))
            .unwrap();
        c.eq_usize("sequence numbers start at one", mine.seq as usize, 1);
        c.ok("waits for the other peer", !session.ready(0));

        let wire = encode_command(
            &session
                .submit("ada", 0, "build", Some(Value::obj(vec![("id", Value::str("farm"))])))
                .unwrap(),
        );
        let mut peer = LockstepSession::new(&["zoe", "ada"], 42).unwrap();
        peer.receive(&wire).unwrap();
        peer.receive(&encode_command(&mine)).unwrap();
        c.ok("received tick is ready", peer.ready(0));

        let applied = peer.commit(0).unwrap();
        let order: Vec<String> = applied.iter().map(|command| command.player.clone()).collect();
        c.eq_str("commands commit in player order", &order.join(","), "ada,zoe");
        c.eq_usize("peer advances one tick", peer.ticks_committed() as usize, 1);

        let local = session.commit(0).unwrap();
        let actions: Vec<String> = local.iter().map(|command| command.action.clone()).collect();
        c.eq_str("local commit matches the wire order", &actions.join(","), "build,move");
        c.eq_str(
            "peers agree after the same tick",
            &session.desync_hash(),
            &peer.desync_hash(),
        );

        let duplicate = Command {
            tick: 1,
            player: "ada".to_string(),
            seq: 9,
            action: "move".to_string(),
            payload: None,
        };
        let duplicate_text = encode_command(&duplicate);
        let duplicate_result = session
            .receive(&duplicate_text)
            .and_then(|_| session.receive(&duplicate_text));
        c.ok("duplicate commands are rejected", duplicate_result.is_err());

        let late = Command {
            tick: 0,
            player: "ada".to_string(),
            seq: 4,
            action: "late".to_string(),
            payload: None,
        };
        c.ok(
            "commands for a committed tick are rejected",
            session.receive(&encode_command(&late)).is_err(),
        );

        c.ok("log keeps the applied commands", session.log_for(0).len() == 2);

        let mut solo = LockstepSession::new(&["solo"], 1).unwrap();
        solo.submit("solo", 0, "end", None).unwrap();
        c.eq_usize("single-player still works", solo.commit(0).unwrap().len(), 1);
    }
}
