//! Save/load serializer, ported from `games/core/save.ts`.
//!
//! Versioned envelopes with a content hash. Saves are plain JSON so a support
//! report can be read by eye; the hash catches truncation and hand edits. Older
//! versions migrate forward through explicit steps; newer versions are refused
//! rather than loaded optimistically.

use crate::json::{self, obj_set, Value};
use crate::rng::hash_string;
use tsbe_core::feature::{Checks, Feature};

type Migration = Box<dyn Fn(Value) -> Value>;

pub struct Decoded {
    pub state: Value,
    pub migrated: bool,
    pub version: u32,
}

pub fn hash_payload(payload: &Value) -> String {
    format!("{:08x}", hash_string(&json::write(payload)))
}

pub struct SaveCodec {
    version: u32,
    migrations: Vec<(u32, Migration)>,
}

impl SaveCodec {
    pub fn new(version: u32) -> Self {
        SaveCodec {
            version,
            migrations: Vec::new(),
        }
    }

    pub fn with_migration<F: Fn(Value) -> Value + 'static>(mut self, from: u32, step: F) -> Self {
        self.migrations.push((from, Box::new(step)));
        self
    }

    /// `version` is only for fixtures and downgrade tests.
    pub fn encode(&self, state: &Value, version: u32) -> String {
        let envelope = Value::obj(vec![
            ("format", Value::str("tsbe-save")),
            ("version", Value::Num(version as f64)),
            ("hash", Value::Str(hash_payload(state))),
            ("payload", state.clone()),
        ]);
        json::write(&envelope)
    }

    pub fn decode(&self, text: &str) -> Result<Decoded, String> {
        let parsed = json::parse(text).map_err(|_| "save is not valid JSON".to_string())?;
        if parsed.get("format").and_then(Value::as_str) != Some("tsbe-save") {
            return Err("not a TSBE save".into());
        }
        let version = parsed
            .get("version")
            .and_then(Value::as_f64)
            .filter(|version| version.fract() == 0.0 && *version >= 1.0)
            .ok_or("save has an invalid version")? as u32;
        if version > self.version {
            return Err(format!("save is from a newer build (v{version})"));
        }
        let payload = parsed.get("payload").cloned().unwrap_or(Value::Null);
        if parsed.get("hash").and_then(Value::as_str) != Some(hash_payload(&payload).as_str()) {
            return Err("save checksum mismatch".into());
        }
        let mut state = payload;
        let mut current = version;
        let mut migrated = false;
        while current < self.version {
            let step = self
                .migrations
                .iter()
                .find(|(from, _)| *from == current)
                .ok_or_else(|| format!("no migration from v{current}"))?;
            state = (step.1)(state);
            current += 1;
            migrated = true;
        }
        Ok(Decoded {
            state,
            migrated,
            version: current,
        })
    }
}

pub struct SaveFeature;

fn with_fields(base: Value, fields: &[(&str, Value)]) -> Value {
    let mut entries = match base {
        Value::Obj(entries) => entries,
        _ => Vec::new(),
    };
    for (key, value) in fields {
        obj_set(&mut entries, key, value.clone());
    }
    Value::Obj(entries)
}

impl Feature for SaveFeature {
    fn key(&self) -> &'static str {
        "save"
    }

    fn name(&self) -> &'static str {
        "Save/load (serializer)"
    }

    fn id(&self) -> u32 {
        11
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["SaveCodec.encode", "decode"]
    }

    fn run(&self, c: &mut Checks) {
        let codec = SaveCodec::new(3)
            .with_migration(1, |payload| {
                with_fields(
                    payload,
                    &[("treasury", Value::Num(100.0)), ("schema", Value::Num(2.0))],
                )
            })
            .with_migration(2, |payload| {
                let was_three = payload.get("schema").and_then(Value::as_f64) == Some(3.0);
                with_fields(
                    payload,
                    &[
                        ("schema", Value::Num(3.0)),
                        ("founded", Value::Num(if was_three { 0.0 } else { 1.0 })),
                    ],
                )
            });

        let text = codec.encode(
            &Value::obj(vec![("schema", Value::Num(1.0)), ("ruler", Value::str("Artaxerxes"))]),
            1,
        );
        let back = codec.decode(&text).unwrap();
        c.eq_str(
            "payload round-trips",
            back.state.get("ruler").and_then(Value::as_str).unwrap_or(""),
            "Artaxerxes",
        );
        c.close(
            "migrations run to the current version",
            back.state.get("schema").and_then(Value::as_f64).unwrap_or(-1.0),
            3.0,
            1e-9,
        );
        c.ok("migration is reported", back.migrated);

        let direct = SaveCodec::new(3).encode(&Value::obj(vec![("schema", Value::Num(3.0))]), 3);
        c.ok(
            "current save needs no migration",
            !SaveCodec::new(3).decode(&direct).unwrap().migrated,
        );

        // Tampering is caught by the checksum.
        let mut tampered = json::parse(&text).unwrap();
        if let Some(payload) = tampered.get("payload").cloned() {
            let mut entries = payload.as_obj().cloned().unwrap_or_default();
            obj_set(&mut entries, "ruler", Value::str("Someone Else"));
            if let Some(root) = tampered.as_obj_mut() {
                obj_set(root, "payload", Value::Obj(entries));
            }
        }
        let result = codec.decode(&json::write(&tampered));
        c.ok(
            "edited payload is rejected",
            result
                .err()
                .map(|message| message.contains("checksum"))
                .unwrap_or(false),
        );

        let newer = SaveCodec::new(2).decode(&SaveCodec::new(3).encode(&Value::Obj(Vec::new()), 3));
        c.ok(
            "newer save is refused",
            newer
                .err()
                .map(|message| message.contains("newer"))
                .unwrap_or(false),
        );

        c.ok("garbage is rejected", codec.decode("not json").is_err());
        c.ok("encoded save has content", text.len() > 10);

        let hashed = hash_payload(&Value::obj(vec![("a", Value::Num(1.0))]));
        c.eq_usize("hash is fixed width", hashed.len(), 8);
    }
}
