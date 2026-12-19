//! The animation document: timeline player, armature, IK solvers, mocap
//! solving, tilemap, pixel sprite and the visual-script VM.
//!
//! The timeline owns the playhead (`timeline::Player`); the rig owns a small
//! humanoid armature whose pose is a map of bone index to Euler degrees. IK and
//! mocap are stateless solves over the crate's `ik` / `mocap` modules.

use super::{arg, arg_b, arg_f, arg_fs, arg_i, arg_s, err, esc, hex_rgb, num, ok};
use crate::ik::{self, Chain};
use crate::json::Json;
use crate::mocap::{self, Camera, Landmark, MocapSolver};
use crate::rig::{self, Armature, Bone, Quat, Transform, Vec3 as RVec};
use crate::texture::Image;
use crate::timeline::{Clip, Event, Interp, Key, Player, Track};
use crate::vscript::{Graph, NodeKind, Value, Vm};
use std::collections::BTreeMap;

/* ----------------------------------------------------------------- helpers */

fn num_of(v: &Json) -> Option<f64> {
    match v {
        Json::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

fn vec3s(args: &Json, key: &str) -> Vec<[f64; 3]> {
    arg(args, key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|it| {
                    let a = it.as_array()?;
                    if a.len() < 3 {
                        return None;
                    }
                    Some([num_of(&a[0])?, num_of(&a[1])?, num_of(&a[2])?])
                })
                .collect()
        })
        .unwrap_or_default()
}

fn floats(args: &Json, key: &str) -> Vec<f64> {
    arg(args, key)
        .and_then(|v| v.as_array())
        .map(|items| items.iter().filter_map(num_of).collect())
        .unwrap_or_default()
}

fn triple(values: &[f64], default: [f64; 3]) -> [f64; 3] {
    if values.len() >= 3 {
        [values[0], values[1], values[2]]
    } else {
        default
    }
}

fn v3_json(v: &[f64; 3]) -> String {
    format!("[{},{},{}]", num(v[0] as f32), num(v[1] as f32), num(v[2] as f32))
}

fn interp_name(i: Interp) -> &'static str {
    match i {
        Interp::Step => "step",
        Interp::Linear => "linear",
        Interp::Cubic => "cubic",
    }
}

fn interp_of(name: &str) -> Option<Interp> {
    match name {
        "step" => Some(Interp::Step),
        "linear" => Some(Interp::Linear),
        "cubic" => Some(Interp::Cubic),
        _ => None,
    }
}

/* ------------------------------------------------------------------- state */

const TILE_KINDS: [&str; 5] = ["Empty", "Grass", "Stone", "Water", "Sand"];
const PIXEL_SIZE: usize = 32;

pub struct TilesState {
    pub cols: usize,
    pub rows: usize,
    pub tile: usize,
    pub tiles: Vec<u8>,
}

impl TilesState {
    fn new() -> TilesState {
        let mut state = TilesState { cols: 24, rows: 14, tile: 16, tiles: vec![0; 24 * 14] };
        state.generate(7);
        state
    }

    fn generate(&mut self, seed: u32) {
        let (cols, rows) = (self.cols, self.rows);
        self.tiles = vec![0; cols * rows];
        for y in 0..rows {
            for x in 0..cols {
                let fx = x as f32;
                let fy = y as f32;
                let coarse = value_noise(fx * 0.16, fy * 0.16, seed);
                let fine = value_noise(fx * 0.45 + 17.0, fy * 0.45 + 5.0, seed.wrapping_add(31));
                let v = coarse * 0.65 + fine * 0.35;
                let kind: u8 = if v < 0.34 {
                    3 // water
                } else if v < 0.42 {
                    4 // sand
                } else if v < 0.72 {
                    1 // grass
                } else {
                    2 // stone
                };
                self.tiles[y * cols + x] = kind;
            }
        }
    }
}

fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (tx, ty) = (x - x.floor(), y - y.floor());
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let a = hash2(x0, y0, seed);
    let b = hash2(x0 + 1, y0, seed);
    let c = hash2(x0, y0 + 1, seed);
    let d = hash2(x0 + 1, y0 + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

pub struct AnimState {
    pub player: Player,
    pub rig: Armature,
    pub pose: BTreeMap<usize, [f32; 3]>,
    pub mocap: Option<MocapSolver>,
    pub tiles: TilesState,
    pub pixel: Image,
    pub pixel_rev: u32,
}

impl Default for AnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimState {
    pub fn new() -> AnimState {
        let mut clip = Clip::new("Turntable");
        clip.tracks.push(Track::new(
            "Spin",
            Interp::Linear,
            vec![Key::new(0.0, 0.0), Key::new(2.0, 360.0)],
        ));
        clip.tracks.push(Track::new(
            "Lift",
            Interp::Cubic,
            vec![Key::new(0.0, 0.0), Key::with_tangent(Key::new(1.0, 0.6), 0.0), Key::new(2.0, 0.0)],
        ));
        clip.tracks.push(Track::new(
            "Pulse",
            Interp::Step,
            vec![Key::new(0.0, 1.0), Key::new(1.0, 1.25), Key::new(1.5, 1.25), Key::new(2.0, 1.0)],
        ));
        clip.events.push(Event { time: 1.0, name: "footstep".into() });
        clip.events.push(Event { time: 2.0, name: "loop".into() });
        let mut pixel = Image::filled(PIXEL_SIZE, PIXEL_SIZE, [20, 20, 22, 255]);
        // A small real sprite so the canvas is never an empty grid: an 8-bit
        // "runner" silhouette in the two palette greys and the accent blue.
        let sprite = [
            "................",
            "......dddd......",
            ".....dwwwwd.....",
            ".....dwbbwd.....",
            ".....dwwwwd.....",
            "......dwwd......",
            "....bbwwwwbb....",
            "...b.bbbbbb.b...",
            ".....wwwwww.....",
            ".....ww..ww.....",
            ".....dd..dd.....",
            "....dd....dd....",
            "...dd......dd...",
            "................",
            "................",
            "................",
        ];
        for (row, line) in sprite.iter().enumerate() {
            for (col, ch) in line.bytes().enumerate() {
                let colour = match ch {
                    b'd' => [58, 58, 66, 255],
                    b'w' => [154, 154, 165, 255],
                    b'b' => [74, 158, 255, 255],
                    _ => continue,
                };
                let x = 8 + col;
                let y = 8 + row;
                if x < PIXEL_SIZE && y < PIXEL_SIZE {
                    pixel.pixels[y * PIXEL_SIZE + x] = colour;
                }
            }
        }
        AnimState {
            player: Player::new(clip),
            rig: default_armature(),
            pose: BTreeMap::new(),
            mocap: None,
            tiles: TilesState::new(),
            pixel,
            pixel_rev: 1,
        }
    }

    pub fn pixel_pixels(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixel.pixels.len() * 4);
        for p in &self.pixel.pixels {
            out.extend_from_slice(p);
        }
        out
    }

    pub fn exec(&mut self, ns: &str, op: &str, args: &Json) -> String {
        match ns {
            "timeline" => self.exec_timeline(op, args),
            "rig" => self.exec_rig(op, args),
            "ik" => self.exec_ik(op, args),
            "mocap" => self.exec_mocap(op, args),
            "tiles" => self.exec_tiles(op, args),
            "pixel" => self.exec_pixel(op, args),
            "vscript" => exec_vscript(op, args),
            _ => err(format!("unknown animation namespace {ns:?}")),
        }
    }

    /* ------------------------------------------------------------ timeline */

    fn clip_fields(clip: &Clip) -> String {
        let tracks: Vec<String> = clip
            .tracks
            .iter()
            .map(|t| {
                let keys: Vec<String> = t
                    .keys
                    .iter()
                    .map(|k| {
                        format!(
                            "{{\"time\":{},\"value\":{},\"tangent\":{}}}",
                            num(k.time),
                            num(k.value),
                            num(k.tangent)
                        )
                    })
                    .collect();
                format!(
                    "{{\"name\":\"{}\",\"interp\":\"{}\",\"keys\":[{}]}}",
                    esc(&t.name),
                    interp_name(t.interp),
                    keys.join(",")
                )
            })
            .collect();
        let events: Vec<String> = clip
            .events
            .iter()
            .map(|e| format!("{{\"time\":{},\"name\":\"{}\"}}", num(e.time), esc(&e.name)))
            .collect();
        format!(
            "\"clip\":{{\"name\":\"{}\",\"looping\":{},\"ping_pong\":{},\"duration\":{},\"tracks\":[{}],\"events\":[{}]}}",
            esc(&clip.name),
            clip.looping,
            clip.ping_pong,
            num(clip.duration()),
            tracks.join(","),
            events.join(",")
        )
    }

    fn values(&self, t: f32) -> String {
        let parts: Vec<String> = self
            .player
            .clip
            .tracks
            .iter()
            .map(|track| num(track.eval(t)))
            .collect();
        format!("[{}]", parts.join(","))
    }

    fn timeline_state(&self, extra: &str) -> String {
        let t = self.player.time;
        ok(&format!(
            "{extra}{},\"time\":{},\"values\":{}",
            Self::clip_fields(&self.player.clip),
            num(t),
            self.values(t)
        ))
    }

    fn exec_timeline(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => self.timeline_state(""),
            "play" | "pause" => self.timeline_state(""),
            "advance" => {
                let dt = arg_f(args, "dt", 0.016).clamp(0.0, 0.1);
                let fired = self.player.advance(dt);
                let t = self.player.time;
                let names: Vec<String> = fired.iter().map(|n| format!("\"{}\"", esc(n))).collect();
                ok(&format!(
                    "\"time\":{},\"duration\":{},\"values\":{},\"fired\":[{}]",
                    num(t),
                    num(self.player.clip.duration()),
                    self.values(t),
                    names.join(",")
                ))
            }
            "scrub" => {
                let duration = self.player.clip.duration();
                let t = arg_f(args, "time", 0.0).clamp(0.0, duration.max(0.0));
                self.player.time = t;
                ok(&format!("\"time\":{},\"values\":{}", num(t), self.values(t)))
            }
            "set_mode" => {
                self.player.clip.looping = arg_b(args, "looping", self.player.clip.looping);
                self.player.clip.ping_pong = arg_b(args, "ping_pong", self.player.clip.ping_pong);
                self.timeline_state("")
            }
            "rename" => {
                let name = arg_s(args, "name", "").trim().to_string();
                if name.is_empty() {
                    return err("a clip needs a name");
                }
                self.player.clip.name = name;
                self.timeline_state("")
            }
            "add_track" => {
                let count = self.player.clip.tracks.len() + 1;
                let name = {
                    let raw = arg_s(args, "name", "");
                    let raw = raw.trim();
                    if raw.is_empty() {
                        format!("Track {count}")
                    } else {
                        raw.to_string()
                    }
                };
                if self.player.clip.tracks.iter().any(|t| t.name == name) {
                    return err(format!("a track called {name:?} already exists"));
                }
                let end = self.player.clip.duration().max(1.0);
                self.player.clip.tracks.push(Track::new(
                    &name,
                    Interp::Linear,
                    vec![Key::new(0.0, 0.0), Key::new(end, 1.0)],
                ));
                self.timeline_state("")
            }
            "remove_track" => {
                let index = arg_i(args, "track", -1);
                if index < 0 || index as usize >= self.player.clip.tracks.len() {
                    return err("no track with that index");
                }
                self.player.clip.tracks.remove(index as usize);
                self.timeline_state("")
            }
            "add_key" => {
                let index = arg_i(args, "track", -1);
                let time = arg_f(args, "time", 0.0).max(0.0);
                let value = arg_f(args, "value", 0.0);
                let Some(track) = self.player.clip.tracks.get_mut(index.max(0) as usize) else {
                    return err("no track with that index");
                };
                if index < 0 {
                    return err("no track with that index");
                }
                track.keys.push(Key::new(time, value));
                track.keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
                self.timeline_state("")
            }
            "move_key" => {
                let ti = arg_i(args, "track", -1);
                let ki = arg_i(args, "key", -1);
                if ti < 0 || ki < 0 {
                    return err("move_key needs a track and a key index");
                }
                let Some(track) = self.player.clip.tracks.get_mut(ti as usize) else {
                    return err("no track with that index");
                };
                let Some(key) = track.keys.get_mut(ki as usize) else {
                    return err("no key with that index");
                };
                if arg(args, "time").is_some() {
                    key.time = arg_f(args, "time", key.time).max(0.0);
                }
                if arg(args, "value").is_some() {
                    key.value = arg_f(args, "value", key.value);
                }
                if arg(args, "tangent").is_some() {
                    key.tangent = arg_f(args, "tangent", key.tangent);
                }
                track.keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
                self.timeline_state("")
            }
            "remove_key" => {
                let ti = arg_i(args, "track", -1);
                let ki = arg_i(args, "key", -1);
                if ti < 0 || ki < 0 {
                    return err("remove_key needs a track and a key index");
                }
                let Some(track) = self.player.clip.tracks.get_mut(ti as usize) else {
                    return err("no track with that index");
                };
                if track.keys.len() <= 1 {
                    return err("a track needs at least one key");
                }
                if ki as usize >= track.keys.len() {
                    return err("no key with that index");
                }
                track.keys.remove(ki as usize);
                self.timeline_state("")
            }
            "set_interp" => {
                let ti = arg_i(args, "track", -1);
                let Some(interp) = interp_of(&arg_s(args, "interp", "linear")) else {
                    return err("interp must be step, linear or cubic");
                };
                if ti < 0 {
                    return err("no track with that index");
                }
                let Some(track) = self.player.clip.tracks.get_mut(ti as usize) else {
                    return err("no track with that index");
                };
                track.interp = interp;
                self.timeline_state("")
            }
            "add_event" => {
                let name = arg_s(args, "name", "").trim().to_string();
                if name.is_empty() {
                    return err("an event needs a name");
                }
                let time = arg_f(args, "time", 0.0).max(0.0);
                self.player.clip.events.push(Event { time, name });
                self.player.clip.events.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
                self.player.fired = vec![false; self.player.clip.events.len()];
                self.timeline_state("")
            }
            "remove_event" => {
                let index = arg_i(args, "event", -1);
                if index < 0 || index as usize >= self.player.clip.events.len() {
                    return err("no event with that index");
                }
                self.player.clip.events.remove(index as usize);
                self.player.fired = vec![false; self.player.clip.events.len()];
                self.timeline_state("")
            }
            "curve" => {
                let ti = arg_i(args, "track", 0).max(0) as usize;
                let count = arg_i(args, "samples", 64).clamp(8, 256) as usize;
                let Some(track) = self.player.clip.tracks.get(ti) else {
                    return err("no track with that index");
                };
                let duration = self.player.clip.duration().max(1e-3);
                let values: Vec<String> = (0..=count)
                    .map(|i| num(track.eval(duration * i as f32 / count as f32)))
                    .collect();
                ok(&format!(
                    "\"track\":{ti},\"duration\":{},\"values\":[{}],\"interp\":\"{}\"",
                    num(duration),
                    values.join(","),
                    interp_name(track.interp)
                ))
            }
            _ => err(format!("timeline has no operation {op:?}")),
        }
    }

    /* ----------------------------------------------------------------- rig */

    fn posed_positions(&self) -> Vec<[f32; 3]> {
        let mut armature = self.rig.clone();
        for (&index, deg) in &self.pose {
            if let Some(bone) = armature.bones.get_mut(index) {
                let (rx, ry, rz) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
                let qx = Quat::from_axis_angle(RVec::new(1.0, 0.0, 0.0), rx);
                let qy = Quat::from_axis_angle(RVec::new(0.0, 1.0, 0.0), ry);
                let qz = Quat::from_axis_angle(RVec::new(0.0, 0.0, 1.0), rz);
                bone.local.rotation = qz.mul(qy).mul(qx);
            }
        }
        armature.world_positions().iter().map(|p| [p.x, p.y, p.z]).collect()
    }

    fn rig_fields(&self) -> String {
        let positions = self.posed_positions();
        let bones: Vec<String> = self
            .rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let p = positions.get(i).copied().unwrap_or([0.0; 3]);
                let parent = match b.parent {
                    Some(p) => p.to_string(),
                    None => "null".into(),
                };
                format!(
                    "{{\"name\":\"{}\",\"parent\":{parent},\"x\":{},\"y\":{},\"z\":{}}}",
                    esc(&b.name),
                    num(p[0]),
                    num(p[1]),
                    num(p[2])
                )
            })
            .collect();
        let poses: Vec<String> = self
            .pose
            .iter()
            .map(|(index, deg)| {
                format!(
                    "\"{index}\":[{},{},{}]",
                    num(deg[0]),
                    num(deg[1]),
                    num(deg[2])
                )
            })
            .collect();
        format!("\"bones\":[{}],\"pose\":{{{}}}", bones.join(","), poses.join(","))
    }

    fn rig_state(&self, extra: &str) -> String {
        ok(&format!("{extra}{}", self.rig_fields()))
    }

    fn exec_rig(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => self.rig_state(""),
            "pose" => {
                let bone = arg_i(args, "bone", -1);
                if bone < 0 || bone as usize >= self.rig.bones.len() {
                    return err("no bone with that index");
                }
                let rx = arg_f(args, "rx", 0.0).clamp(-180.0, 180.0);
                let ry = arg_f(args, "ry", 0.0).clamp(-180.0, 180.0);
                let rz = arg_f(args, "rz", 0.0).clamp(-180.0, 180.0);
                self.pose.insert(bone as usize, [rx, ry, rz]);
                self.rig_state("")
            }
            "reset" => {
                self.pose.clear();
                self.rig_state("")
            }
            "skin" => {
                let p = arg_fs(args, "point");
                if p.len() < 3 {
                    return err("skin needs a point [x, y, z]");
                }
                let point = RVec::new(p[0], p[1], p[2]);
                let rest = self.rig.world_transforms();
                let posed = self.posed_transforms();
                // Delta transforms: pose * inverse(bind). Bind bones only carry
                // a translation, so the inverse bind is a translation by -t.
                let deltas: Vec<Transform> = posed
                    .iter()
                    .enumerate()
                    .map(|(i, pose)| {
                        let bind_t = rest[i].translation;
                        Transform {
                            translation: pose.translation - pose.rotation.rotate(bind_t),
                            rotation: pose.rotation,
                            scale: pose.scale,
                        }
                    })
                    .collect();
                let mut weights = [rig::Influence::new(0, 0.0); 4];
                let mut count = 0usize;
                for inf in arg(args, "weights").and_then(|w| w.as_array()).into_iter().flatten() {
                    let Some(arr) = inf.as_array() else { continue };
                    if arr.len() < 2 || count >= weights.len() {
                        continue;
                    }
                    let (Some(bone), Some(weight)) = (num_of(&arr[0]), num_of(&arr[1])) else {
                        continue;
                    };
                    let bone = bone as usize;
                    if bone >= self.rig.bones.len() || weight <= 0.0 {
                        continue;
                    }
                    weights[count] = rig::Influence::new(bone, weight as f32);
                    count += 1;
                }
                if count == 0 {
                    return ok(&format!("\"point\":{}", v3_json(&[p[0] as f64, p[1] as f64, p[2] as f64])));
                }
                let out = rig::skin_point(point, &weights, &deltas);
                ok(&format!("\"point\":{}", v3_json(&[out.x as f64, out.y as f64, out.z as f64])))
            }
            _ => err(format!("rig has no operation {op:?}")),
        }
    }

    fn posed_transforms(&self) -> Vec<Transform> {
        let mut armature = self.rig.clone();
        for &index in self.pose.keys() {
            if let Some(bone) = armature.bones.get_mut(index) {
                bone.local.rotation = self.pose_rotation(index);
            }
        }
        armature.world_transforms()
    }

    fn pose_rotation(&self, index: usize) -> Quat {
        let Some(deg) = self.pose.get(&index) else {
            return Quat::IDENTITY;
        };
        let (rx, ry, rz) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
        let qx = Quat::from_axis_angle(RVec::new(1.0, 0.0, 0.0), rx);
        let qy = Quat::from_axis_angle(RVec::new(0.0, 1.0, 0.0), ry);
        let qz = Quat::from_axis_angle(RVec::new(0.0, 0.0, 1.0), rz);
        qz.mul(qy).mul(qx)
    }

    /* ------------------------------------------------------------------ ik */

    fn exec_ik(&mut self, op: &str, args: &Json) -> String {
        match op {
            "two_bone" => {
                let root = triple(&floats(args, "root"), [0.0, 0.0, 0.0]);
                let target = triple(&floats(args, "target"), [0.5, 0.2, 0.0]);
                let pole = triple(&floats(args, "pole"), [0.0, 0.0, 1.0]);
                let l1 = arg_f(args, "l1", 0.5).clamp(0.01, 100.0);
                let l2 = arg_f(args, "l2", 0.5).clamp(0.01, 100.0);
                let sol = rig::two_bone_ik(
                    RVec::new(root[0] as f32, root[1] as f32, root[2] as f32),
                    RVec::new(target[0] as f32, target[1] as f32, target[2] as f32),
                    RVec::new(pole[0] as f32, pole[1] as f32, pole[2] as f32),
                    l1,
                    l2,
                );
                let err = sol.end.distance(RVec::new(target[0] as f32, target[1] as f32, target[2] as f32));
                ok(&format!(
                    "\"mid\":{},\"end\":{},\"reached\":{},\"error\":{}",
                    v3_json(&[sol.mid.x as f64, sol.mid.y as f64, sol.mid.z as f64]),
                    v3_json(&[sol.end.x as f64, sol.end.y as f64, sol.end.z as f64]),
                    sol.reached,
                    num(err)
                ))
            }
            "fabrik" => {
                let joints = vec3s(args, "joints");
                if joints.len() < 2 {
                    return err("fabrik needs at least two joints");
                }
                let target = triple(&floats(args, "target"), [0.6, 0.4, 0.0]);
                let iterations = arg_i(args, "iterations", 16).clamp(1, 64) as usize;
                let mut chain = match Chain::new(
                    joints
                        .iter()
                        .map(|p| tsbe_core::Vec3::new(p[0], p[1], p[2]))
                        .collect(),
                ) {
                    Ok(chain) => chain,
                    Err(message) => return err(message),
                };
                let goal = tsbe_core::Vec3::new(target[0], target[1], target[2]);
                let base = chain.root();
                let before = chain.end().sub(goal).length();
                ik::fabrik(&mut chain, base, goal, iterations);
                let pole = floats(args, "pole");
                if pole.len() >= 3 {
                    ik::apply_pole(&mut chain, tsbe_core::Vec3::new(pole[0], pole[1], pole[2]));
                }
                let after = chain.end().sub(goal).length();
                let parts: Vec<String> = chain
                    .joints
                    .iter()
                    .map(|j| v3_json(&[j.x, j.y, j.z]))
                    .collect();
                ok(&format!(
                    "\"joints\":[{}],\"error_before\":{},\"error_after\":{},\"iterations\":{}",
                    parts.join(","),
                    num(before as f32),
                    num(after as f32),
                    iterations
                ))
            }
            _ => err(format!("ik has no operation {op:?}")),
        }
    }

    /* --------------------------------------------------------------- mocap */

    fn exec_mocap(&mut self, op: &str, args: &Json) -> String {
        match op {
            "reset" => {
                self.mocap = None;
                ok("")
            }
            "demo" => {
                let frames = demo_frames();
                let camera = Camera::new(620.0, 320.0, 240.0);
                self.solve_frames(&frames, camera, 1.75, &[0.29, 0.26])
            }
            "solve" => {
                let Some(list) = arg(args, "frames").and_then(|f| f.as_array()) else {
                    return err("solve needs a frames array");
                };
                let cam = arg(args, "camera");
                let camera = match cam {
                    Some(c) => Camera::new(
                        super::arg_f(c, "focal", 620.0).clamp(50.0, 4000.0) as f64,
                        super::arg_f(c, "cx", 320.0) as f64,
                        super::arg_f(c, "cy", 240.0) as f64,
                    ),
                    None => Camera::new(620.0, 320.0, 240.0),
                };
                let mut frames: Vec<FrameInput> = Vec::new();
                for item in list {
                    let Some(lms) = arg(item, "landmarks").and_then(|l| l.as_array()) else {
                        continue;
                    };
                    let mut landmarks = Vec::new();
                    for lm in lms {
                        let Some(arr) = lm.as_array() else { continue };
                        if arr.len() < 2 {
                            continue;
                        }
                        let (Some(x), Some(y)) = (num_of(&arr[0]), num_of(&arr[1])) else { continue };
                        let vis = arr.get(2).and_then(num_of).unwrap_or(1.0);
                        landmarks.push(Landmark::new(x, y, vis));
                    }
                    if landmarks.is_empty() {
                        continue;
                    }
                    let height = arg_f(item, "height", 0.0);
                    frames.push(FrameInput {
                        landmarks,
                        dt: arg_f(item, "dt", 1.0 / 30.0).clamp(1.0 / 240.0, 0.5) as f64,
                        pixel_height: if height > 1.0 { Some(height as f64) } else { None },
                    });
                }
                if frames.is_empty() {
                    return err("no frame carried any landmarks");
                }
                let real = arg_f(args, "real_height", 1.75).clamp(0.5, 2.5) as f64;
                let lengths = floats(args, "target_lengths");
                self.solve_frames(&frames, camera, real, &lengths)
            }
            _ => err(format!("mocap has no operation {op:?}")),
        }
    }

    fn solve_frames(
        &mut self,
        frames: &[FrameInput],
        camera: Camera,
        real_height: f64,
        target_lengths: &[f64],
    ) -> String {
        let joints = frames[0].landmarks.len();
        let recreate = match &self.mocap {
            Some(s) => s.filters.len() < joints * 3 || s.carried.len() < joints,
            None => true,
        };
        if recreate {
            self.mocap = Some(MocapSolver::new(joints, 0.5));
        }
        let Some(solver) = self.mocap.as_mut() else {
            return err("mocap solver did not start");
        };
        let mut out_frames: Vec<String> = Vec::with_capacity(frames.len());
        let mut any_carried = false;
        let mut worst_length_error: f64 = 0.0;
        for frame in frames {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for lm in &frame.landmarks {
                lo = lo.min(lm.y);
                hi = hi.max(lm.y);
            }
            let height = frame.pixel_height.unwrap_or((hi - lo).max(1.0));
            let solved = solver.solve_frame(&camera, &frame.landmarks, real_height, height, frame.dt);
            let carried: Vec<String> = solver
                .carried
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    if *c {
                        any_carried = true;
                        format!("\"{i}\"")
                    } else {
                        String::new()
                    }
                })
                .filter(|s| !s.is_empty())
                .collect();
            let joints_json: Vec<String> = solved
                .iter()
                .map(|p| v3_json(&[p.x, p.y, p.z]))
                .collect();
            let mut arms = String::from("\"arms\":{\"left\":[],\"right\":[]}");
            if target_lengths.len() >= 2 {
                let chain = |indices: [usize; 3]| -> Vec<tsbe_core::Vec3> {
                    indices
                        .iter()
                        .map(|&i| {
                            solved.get(i).copied().unwrap_or(tsbe_core::Vec3::new(0.0, 0.0, 0.0))
                        })
                        .collect()
                };
                let left = mocap::retarget(&chain([1, 3, 5]), target_lengths);
                let right = mocap::retarget(&chain([2, 4, 6]), target_lengths);
                let err_l = mocap::length_error(&left, target_lengths);
                let err_r = mocap::length_error(&right, target_lengths);
                worst_length_error = worst_length_error.max(err_l).max(err_r);
                let to_json = |chain: &[tsbe_core::Vec3]| -> String {
                    chain
                        .iter()
                        .map(|p| v3_json(&[p.x, p.y, p.z]))
                        .collect::<Vec<_>>()
                        .join(",")
                };
                arms = format!(
                    "\"arms\":{{\"left\":[{}],\"right\":[{}]}}",
                    to_json(&left),
                    to_json(&right)
                );
            }
            out_frames.push(format!(
                "{{\"joints\":[{}],\"carried\":[{}],{arms},\"height\":{}}}",
                joints_json.join(","),
                carried.join(","),
                num(height as f32)
            ));
        }
        ok(&format!(
            "\"frames\":[{}],\"count\":{},\"carried_any\":{},\"length_error\":{},\"joints\":{}",
            out_frames.join(","),
            out_frames.len(),
            any_carried,
            num(worst_length_error as f32),
            joints
        ))
    }

    /* --------------------------------------------------------------- tiles */

    fn tiles_fields(&self) -> String {
        let kinds: Vec<String> = TILE_KINDS.iter().map(|k| format!("\"{k}\"")).collect();
        format!(
            "\"cols\":{},\"rows\":{},\"tile\":{},\"kinds\":[{}],\"tiles\":[{}]",
            self.tiles.cols,
            self.tiles.rows,
            self.tiles.tile,
            kinds.join(","),
            self.tiles.tiles.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(",")
        )
    }

    fn exec_tiles(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => ok(&self.tiles_fields()),
            "resize" => {
                let cols = arg_i(args, "cols", self.tiles.cols as i64).clamp(4, 64) as usize;
                let rows = arg_i(args, "rows", self.tiles.rows as i64).clamp(4, 64) as usize;
                let mut next = vec![0u8; cols * rows];
                for y in 0..rows.min(self.tiles.rows) {
                    for x in 0..cols.min(self.tiles.cols) {
                        next[y * cols + x] = self.tiles.tiles[y * self.tiles.cols + x];
                    }
                }
                self.tiles.cols = cols;
                self.tiles.rows = rows;
                self.tiles.tiles = next;
                ok(&self.tiles_fields())
            }
            "gen" => {
                self.tiles.generate(arg_i(args, "seed", 7).max(0) as u32);
                ok(&self.tiles_fields())
            }
            "clear" => {
                self.tiles.tiles.iter_mut().for_each(|t| *t = 0);
                ok(&self.tiles_fields())
            }
            "paint" => {
                let x = arg_i(args, "x", -1);
                let y = arg_i(args, "y", -1);
                let kind = arg_i(args, "kind", 0).clamp(0, TILE_KINDS.len() as i64 - 1) as u8;
                let radius = arg_i(args, "size", 1).clamp(1, 5);
                if x < 0 || y < 0 || x as usize >= self.tiles.cols || y as usize >= self.tiles.rows {
                    return err("paint position is outside the tilemap");
                }
                let half = radius / 2;
                let (cx, cy) = (x as usize, y as usize);
                for dy in -(half)..=half {
                    for dx in -(half)..=half {
                        let nx = cx as i64 + dx;
                        let ny = cy as i64 + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < self.tiles.cols && (ny as usize) < self.tiles.rows {
                            self.tiles.tiles[ny as usize * self.tiles.cols + nx as usize] = kind;
                        }
                    }
                }
                ok(&self.tiles_fields())
            }
            _ => err(format!("tiles has no operation {op:?}")),
        }
    }

    /* --------------------------------------------------------------- pixel */

    fn pixel_fields(&self, extra: &str) -> String {
        format!("{extra}\"size\":{},\"width\":{},\"height\":{},\"revision\":{}", PIXEL_SIZE, self.pixel.width, self.pixel.height, self.pixel_rev)
    }

    fn exec_pixel(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => ok(&self.pixel_fields("")),
            "stroke" => {
                let Some(color) = hex_rgb(&arg_s(args, "color", "#ffffff")) else {
                    return err("pixel colour must be #rrggbb");
                };
                let from = arg_fs(args, "from");
                let to = arg_fs(args, "to");
                if from.len() < 2 || to.len() < 2 {
                    return err("a pixel stroke needs from and to [x, y] cells");
                }
                let erase = arg_b(args, "erase", false);
                let mut changed = 0;
                let mut x0 = from[0].round() as i64;
                let mut y0 = from[1].round() as i64;
                let x1 = to[0].round() as i64;
                let y1 = to[1].round() as i64;
                let dx = (x1 - x0).abs();
                let sx = if x0 < x1 { 1 } else { -1 };
                let dy = -(y1 - y0).abs();
                let sy = if y0 < y1 { 1 } else { -1 };
                let mut err_acc = dx + dy;
                loop {
                    if x0 >= 0 && y0 >= 0 && (x0 as usize) < PIXEL_SIZE && (y0 as usize) < PIXEL_SIZE {
                        let idx = y0 as usize * PIXEL_SIZE + x0 as usize;
                        let next = if erase { [0, 0, 0, 0] } else { [color[0], color[1], color[2], 255] };
                        if self.pixel.pixels[idx] != next {
                            self.pixel.pixels[idx] = next;
                            changed += 1;
                        }
                    }
                    if x0 == x1 && y0 == y1 {
                        break;
                    }
                    let e2 = 2 * err_acc;
                    if e2 >= dy {
                        err_acc += dy;
                        x0 += sx;
                    }
                    if e2 <= dx {
                        err_acc += dx;
                        y0 += sy;
                    }
                }
                if changed > 0 {
                    self.pixel_rev += 1;
                }
                ok(&self.pixel_fields(&format!("\"painted\":{changed},")))
            }
            "fill" => {
                let Some(color) = hex_rgb(&arg_s(args, "color", "#4a9eff")) else {
                    return err("fill colour must be #rrggbb");
                };
                let at = arg_fs(args, "at");
                if at.len() < 2 {
                    return err("fill needs an at [x, y] cell");
                }
                let (cx, cy) = (at[0].round() as i64, at[1].round() as i64);
                if cx < 0 || cy < 0 || cx as usize >= PIXEL_SIZE || cy as usize >= PIXEL_SIZE {
                    return err("fill position is outside the sprite");
                }
                let target = self.pixel.pixels[cy as usize * PIXEL_SIZE + cx as usize];
                let next = [color[0], color[1], color[2], 255];
                let mut painted = 0;
                if target != next {
                    let mut stack = vec![(cx as usize, cy as usize)];
                    while let Some((x, y)) = stack.pop() {
                        let idx = y * PIXEL_SIZE + x;
                        if self.pixel.pixels[idx] != target {
                            continue;
                        }
                        self.pixel.pixels[idx] = next;
                        painted += 1;
                        if x > 0 {
                            stack.push((x - 1, y));
                        }
                        if x + 1 < PIXEL_SIZE {
                            stack.push((x + 1, y));
                        }
                        if y > 0 {
                            stack.push((x, y - 1));
                        }
                        if y + 1 < PIXEL_SIZE {
                            stack.push((x, y + 1));
                        }
                    }
                }
                if painted > 0 {
                    self.pixel_rev += 1;
                }
                ok(&self.pixel_fields(&format!("\"painted\":{painted},")))
            }
            "clear" => {
                let Some(color) = hex_rgb(&arg_s(args, "color", "#141416")) else {
                    return err("clear colour must be #rrggbb");
                };
                self.pixel = Image::filled(PIXEL_SIZE, PIXEL_SIZE, [color[0], color[1], color[2], 255]);
                self.pixel_rev += 1;
                ok(&self.pixel_fields(""))
            }
            _ => err(format!("pixel has no operation {op:?}")),
        }
    }
}

fn default_armature() -> Armature {
    let t = |x: f32, y: f32, z: f32| Transform::from_translation(RVec::new(x, y, z));
    Armature::new(vec![
        Bone::new("root", None, Transform::identity()),
        Bone::new("pelvis", Some(0), t(0.0, 1.0, 0.0)),
        Bone::new("spine", Some(1), t(0.0, 0.55, 0.0)),
        Bone::new("shoulder", Some(2), t(0.32, 0.05, 0.0)),
        Bone::new("elbow", Some(3), t(0.42, 0.0, 0.0)),
        Bone::new("wrist", Some(4), t(0.36, 0.0, 0.0)),
        Bone::new("hip", Some(1), t(0.18, -0.1, 0.0)),
        Bone::new("knee", Some(6), t(0.04, -0.62, 0.0)),
        Bone::new("ankle", Some(7), t(0.0, -0.58, 0.0)),
    ])
}

/* ------------------------------------------------------------------- mocap */

struct FrameInput {
    landmarks: Vec<Landmark>,
    dt: f64,
    pixel_height: Option<f64>,
}

/// A 48-frame sample capture: a squat with a one-arm raise, two knees and a
/// wrist briefly below the visibility floor so the carry-over path runs.
fn demo_frames() -> Vec<FrameInput> {
    let mut frames = Vec::with_capacity(48);
    let tau = std::f64::consts::TAU;
    for f in 0..48usize {
        let t = tau * f as f64 / 48.0;
        let squat = (t * 2.0).sin().abs();
        let bob = 12.0 * squat;
        let raise = (t * 1.0).sin();
        let cx = 320.0;
        let joints: [(f64, f64, f64); 13] = [
            (cx + 5.0 * (t * 2.0).sin(), 116.0 + bob + 6.0 * squat, 1.0),          // nose
            (cx - 46.0, 158.0 + bob, 1.0),                                         // left shoulder
            (cx + 46.0, 158.0 + bob, 1.0),                                         // right shoulder
            (cx - 78.0 - 6.0 * raise, 236.0 + bob, 1.0),                           // left elbow
            (cx + 78.0 + 4.0 * raise, 236.0 + bob, 1.0),                           // right elbow
            (cx - 84.0 - 10.0 * raise, 312.0 + bob - 62.0 * raise.max(0.0), if (30..=32).contains(&f) { 0.2 } else { 1.0 }), // left wrist
            (cx + 86.0 + 10.0 * raise, 312.0 + bob - 48.0 * raise.max(0.0), 1.0),  // right wrist
            (cx - 26.0, 272.0 + bob, 1.0),                                         // left hip
            (cx + 26.0, 272.0 + bob, 1.0),                                         // right hip
            (cx - 30.0, 366.0 + bob - 22.0 * squat, if (18..=22).contains(&f) { 0.15 } else { 1.0 }), // left knee
            (cx + 30.0, 366.0 + bob - 22.0 * squat, 1.0),                          // right knee
            (cx - 34.0, 440.0, 1.0),                                               // left ankle
            (cx + 34.0, 440.0, 1.0),                                               // right ankle
        ];
        let landmarks = joints.iter().map(|(x, y, v)| Landmark::new(*x, *y, *v)).collect();
        frames.push(FrameInput { landmarks, dt: 1.0 / 30.0, pixel_height: None });
    }
    frames
}

/* ----------------------------------------------------------------- vscript */

fn value_json(value: &Value) -> String {
    match value {
        Value::Num(n) => format!("{{\"kind\":\"num\",\"text\":\"{}\"}}", esc(&num(*n as f32))),
        Value::Bool(b) => format!("{{\"kind\":\"bool\",\"text\":\"{b}\"}}"),
        Value::Text(t) => format!("{{\"kind\":\"text\",\"text\":\"{}\"}}", esc(t)),
    }
}

const DEFAULT_GRAPH: &str = r#"{
  "entry": 9,
  "nodes": [
    { "id": 0, "kind": "literal", "value": 2 },
    { "id": 1, "kind": "literal", "value": 3 },
    { "id": 2, "kind": "add", "a": 0, "b": 1 },
    { "id": 3, "kind": "literal", "value": 5 },
    { "id": 4, "kind": "compare", "a": 2, "b": 3 },
    { "id": 5, "kind": "literal", "text": "2 + 3 = 5: the graph is live" },
    { "id": 6, "kind": "literal", "text": "the sum did not match 5" },
    { "id": 7, "kind": "branch", "cond": 4, "then": 5, "else": 6 },
    { "id": 8, "kind": "event", "name": "start" },
    { "id": 9, "kind": "return", "value": 7 }
  ]
}"#;

fn index_arg(node: &Json, key: &str) -> Result<usize, String> {
    match super::arg(node, key) {
        Some(Json::Number(n)) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        _ => Err(format!("node is missing index {key:?}")),
    }
}

fn graph_from_json(root: &Json) -> Result<Graph, String> {
    let obj = root.as_object().ok_or("the graph must be a JSON object")?;
    let entry = obj
        .get("entry")
        .and_then(num_of)
        .ok_or("the graph needs a numeric entry")? as usize;
    let nodes = obj
        .get("nodes")
        .and_then(|n| n.as_array())
        .ok_or("the graph needs a nodes array")?;
    let mut graph = Graph::new(entry);
    for (position, node) in nodes.iter().enumerate() {
        let id = super::arg(node, "id").and_then(num_of).unwrap_or(position as f64) as usize;
        if id != position {
            return Err(format!("node {position} carries id {id}; ids must match array order"));
        }
        let kind = super::arg_s(node, "kind", "");
        let built = match kind.as_str() {
            "literal" => {
                if let Some(text) = super::arg(node, "text").and_then(|t| t.as_str()) {
                    NodeKind::Literal(Value::Text(text.to_string()))
                } else if let Some(Json::Bool(b)) = super::arg(node, "bool") {
                    NodeKind::Literal(Value::Bool(*b))
                } else {
                    NodeKind::Literal(Value::Num(super::arg(node, "value").and_then(num_of).unwrap_or(0.0)))
                }
            }
            "get_var" => NodeKind::GetVar(super::arg_s(node, "name", "x")),
            "add" => NodeKind::Add(index_arg(node, "a")?, index_arg(node, "b")?),
            "compare" => NodeKind::Compare(index_arg(node, "a")?, index_arg(node, "b")?),
            "branch" => NodeKind::Branch(
                index_arg(node, "cond")?,
                index_arg(node, "then")?,
                index_arg(node, "else")?,
            ),
            "sequence" => NodeKind::Sequence(index_arg(node, "first")?, index_arg(node, "second")?),
            "set_var" => NodeKind::SetVar(super::arg_s(node, "name", "x"), index_arg(node, "value")?),
            "event" => NodeKind::Event(super::arg_s(node, "name", "start")),
            "return" => NodeKind::Return(index_arg(node, "value")?),
            other => return Err(format!("node {position} has unknown kind {other:?}")),
        };
        let added = graph.add(built);
        if added != position {
            return Err("graph nodes could not be indexed in order".into());
        }
    }
    Ok(graph)
}

fn run_graph(root: &Json, budget: u64) -> String {
    let graph = match graph_from_json(root) {
        Ok(g) => g,
        Err(message) => return err(message),
    };
    let program = match graph.compile() {
        Ok(p) => p,
        Err(e) => return err(format!("compile failed: {e}")),
    };
    let instructions = program.len();
    let mut vm = Vm::new(budget.clamp(16, 1_000_000));
    match vm.run(&program) {
        Ok(value) => ok(&format!(
            "\"value\":{},\"instructions\":{instructions},\"steps\":{}",
            value_json(&value),
            vm.steps
        )),
        Err(e) => err(format!("runtime error: {e}")),
    }
}

fn exec_vscript(op: &str, args: &Json) -> String {
    match op {
        "default" => ok(&format!("\"graph\":\"{}\"", esc(DEFAULT_GRAPH))),
        "run" => {
            let budget = arg_i(args, "budget", 100_000).max(16) as u64;
            match arg(args, "graph") {
                Some(Json::Text(text)) => match crate::json::parse(text) {
                    Ok(parsed) => run_graph(&parsed, budget),
                    Err(e) => err(format!("graph JSON: {} at byte {}", e.message, e.offset)),
                },
                Some(other) => run_graph(other, budget),
                None => err("vscript run needs a graph"),
            }
        }
        _ => err(format!("vscript has no operation {op:?}")),
    }
}

/* ------------------------------------------------------------------- tests */

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Json {
        super::super::parse_args(text)
    }

    #[test]
    fn timeline_keys_interpolate_and_events_fire() {
        let mut a = AnimState::new();
        let state = a.exec("timeline", "state", &args("{}"));
        assert!(state.contains("\"name\":\"Turntable\"") && state.contains("\"Spin\""));
        assert!(state.contains("\"duration\":2"));
        // Scrub to t = 1: Spin is 180, Lift is 0.6, Pulse is 1.25.
        let scrub = a.exec("timeline", "scrub", &args("{\"time\":1}"));
        assert!(scrub.contains("\"values\":[180,0.6,1.25]"), "{scrub}");
        // Add a track and key, change interpolation, add and remove an event.
        let added = a.exec("timeline", "add_track", &args("{\"name\":\"Bob\"}"));
        assert!(added.contains("\"Bob\""), "{added}");
        assert!(a.exec("timeline", "add_track", &args("{\"name\":\"Bob\"}")).contains("already exists"));
        a.exec("timeline", "scrub", &args("{\"time\":0}"));
        let keyed = a.exec("timeline", "add_key", &args("{\"track\":0,\"time\":1,\"value\":100}"));
        assert!(keyed.contains("\"time\":1,\"value\":100"));
        let again = a.exec("timeline", "scrub", &args("{\"time\":1}"));
        assert!(again.contains("\"values\":[100,0.6,1.25"), "linear track passes through the new key: {again}");
        assert!(a.exec("timeline", "set_interp", &args("{\"track\":0,\"interp\":\"cubic\"}")).contains("\"interp\":\"cubic\""));
        assert!(a.exec("timeline", "set_interp", &args("{\"track\":0,\"interp\":\"bezier\"}")).contains("must be step"));
        assert!(a.exec("timeline", "remove_track", &args("{\"track\":3}")).contains("\"tracks\""));
        assert!(a.exec("timeline", "remove_track", &args("{\"track\":9}")).contains("no track"));
        assert!(a.exec("timeline", "remove_event", &args("{\"event\":0}")).contains("\"events\":[{\"time\":2"));
        assert!(a.exec("timeline", "remove_event", &args("{\"event\":5}")).contains("no event"));

        // Playback: advance by 0.5s crosses the footstep at t=1.0 and wraps at 2.0.
        let mut a = AnimState::new();
        let mut fired = Vec::new();
        for _ in 0..130 {
            let reply = a.exec("timeline", "advance", &args("{\"dt\":0.016}"));
            if reply.contains("footstep") {
                fired.push("footstep");
            }
        }
        assert!(fired.contains(&"footstep"), "footstep fires while playing");
        // Step interpolation holds the previous key value.
        let mut a = AnimState::new();
        a.exec("timeline", "scrub", &args("{\"time\":1.2}"));
        let curve = a.exec("timeline", "curve", &args("{\"track\":2,\"samples\":16}"));
        assert!(curve.contains("\"interp\":\"step\""));
        let sample = a.exec("timeline", "scrub", &args("{\"time\":0.5}"));
        assert!(sample.contains("\"values\":[90,0.3,1]"), "Lift cubic midpoint is 0.3: {sample}");
        assert!(a.exec("timeline", "scrub", &args("{\"time\":999}")).contains("\"time\":2"));
    }

    #[test]
    fn rig_pose_moves_children_and_resets() {
        let mut a = AnimState::new();
        let state = a.exec("rig", "state", &args("{}"));
        assert!(state.contains("\"name\":\"shoulder\"") && state.contains("\"name\":\"elbow\""));
        // Rest pose: the elbow sits 0.42 m to the right of the shoulder.
        let rest: Vec<f32> = a.posed_positions().iter().map(|p| p[0]).collect();
        let shoulder_rest = rest[3];
        let elbow_rest = rest[4];
        assert!((elbow_rest - shoulder_rest - 0.42).abs() < 1e-4, "{rest:?}");
        // Rotate the shoulder 90 degrees about Z: the elbow swings up (+y).
        let posed = a.exec("rig", "pose", &args("{\"bone\":3,\"rx\":0,\"ry\":0,\"rz\":90}"));
        assert!(posed.contains("\"3\":[0,0,90]"), "{posed}");
        let after = a.posed_positions();
        assert!((after[4][0] - after[3][0]).abs() < 1e-3, "elbow x stays above shoulder: {:?}", after[4]);
        assert!((after[4][1] - after[3][1] - 0.42).abs() < 1e-3, "elbow rises 0.42: {:?}", after[4]);
        assert_eq!(after[3], a.posed_positions()[3], "the posed bone's own joint does not move");
        assert!(a.exec("rig", "pose", &args("{\"bone\":99,\"rz\":10}")).contains("no bone"));
        let reset = a.exec("rig", "reset", &args("{}"));
        assert!(reset.contains("\"pose\":{}"));
        assert_eq!(a.posed_positions(), a.posed_positions_from_rest());
    }

    impl AnimState {
        fn posed_positions_from_rest(&self) -> Vec<[f32; 3]> {
            self.rig.world_positions().iter().map(|p| [p.x, p.y, p.z]).collect()
        }
    }

    #[test]
    fn ik_solvers_reach_and_report_error() {
        let mut a = AnimState::new();
        let two = a.exec("ik", "two_bone", &args("{\"root\":[0,0,0],\"target\":[0.6,0.3,0],\"pole\":[0,0,1],\"l1\":0.5,\"l2\":0.5}"));
        assert!(two.contains("\"reached\":true"), "{two}");
        // Mid sits on the pole side of the root-target line, one bone length
        // from each end: |mid - root| = l1 and |target - mid| = l2.
        let nums: Vec<f32> = two
            .split("\"mid\":[")
            .nth(1)
            .and_then(|s| s.split(']').next())
            .map(|s| s.split(',').filter_map(|n| n.parse().ok()).collect())
            .unwrap_or_default();
        assert_eq!(nums.len(), 3, "mid is a 3-vector: {two}");
        let to_root = (nums[0].powi(2) + nums[1].powi(2) + nums[2].powi(2)).sqrt();
        let to_target = ((0.6 - nums[0]).powi(2) + (0.3 - nums[1]).powi(2) + nums[2].powi(2)).sqrt();
        assert!((to_root - 0.5).abs() < 1e-3 && (to_target - 0.5).abs() < 1e-3, "law of cosines midpoint: {two}");
        assert!(nums[2] > 0.3, "the elbow bends toward the pole (+z): {two}");
        let far = a.exec("ik", "two_bone", &args("{\"root\":[0,0,0],\"target\":[3,0,0],\"pole\":[0,0,1],\"l1\":0.5,\"l2\":0.5}"));
        assert!(far.contains("\"reached\":false") && far.contains("\"end\":[1,0,0]"), "{far}");
        let fab = a.exec(
            "ik",
            "fabrik",
            &args("{\"joints\":[[0,0,0],[0.5,0,0],[1,0,0]],\"target\":[0.6,0.5,0],\"iterations\":24}"),
        );
        assert!(fab.contains("\"ok\":true") && fab.contains("\"joints\""), "{fab}");
        let after: f32 = fab
            .split("\"error_after\":")
            .nth(1)
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(9.0);
        assert!(after < 0.05, "fabrik converges: {after} in {fab}");
        assert!(a.exec("ik", "fabrik", &args("{\"joints\":[[0,0,0]]}")).contains("at least two"));
    }

    #[test]
    fn mocap_demo_is_solved_smoothed_and_retargeted() {
        let mut a = AnimState::new();
        let reply = a.exec("mocap", "demo", &args("{}"));
        assert!(reply.starts_with("{\"ok\":true"), "{}", &reply[..reply.len().min(200)]);
        assert!(reply.contains("\"count\":48"), "48 frames");
        assert!(reply.contains("\"carried_any\":true"), "occluded knees carry over");
        assert!(reply.contains("\"arms\":{\"left\":["), "retarget populates arms");
        let lerr: f32 = reply
            .split("\"length_error\":")
            .nth(1)
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(9.0);
        assert!(lerr < 1e-3, "retargeted bone lengths match the target: {lerr}");
        let solved = a.exec(
            "mocap",
            "solve",
            &args("{\"camera\":{\"focal\":600,\"cx\":320,\"cy\":240},\"frames\":[{\"landmarks\":[[320,120,1],[270,160,1],[370,160,1]]}]}"),
        );
        assert!(solved.contains("\"ok\":true") && solved.contains("\"count\":1"), "{solved}");
        assert!(a.exec("mocap", "solve", &args("{\"frames\":[]}")).contains("no frame"));
    }

    #[test]
    fn tilemap_and_pixel_sprite_edit_for_real() {
        let mut a = AnimState::new();
        let state = a.exec("tiles", "state", &args("{}"));
        assert!(state.contains("\"cols\":24") && state.contains("\"kinds\":[\"Empty\",\"Grass\",\"Stone\",\"Water\",\"Sand\"]"));
        let kinds: Vec<u8> = a.tiles.tiles.clone();
        assert!(kinds.contains(&1) && kinds.contains(&3), "generated map has grass and water");
        let painted = a.exec("tiles", "paint", &args("{\"x\":2,\"y\":3,\"kind\":2,\"size\":3}"));
        assert!(painted.contains("\"ok\":true"));
        let idx = |x: usize, y: usize| y * a.tiles.cols + x;
        assert_eq!(a.tiles.tiles[idx(2, 3)], 2);
        assert_eq!(a.tiles.tiles[idx(1, 2)], 2, "brush size 3 paints a 3x3 block");
        assert_ne!(a.tiles.tiles[idx(0, 0)], 2);
        assert!(a.exec("tiles", "paint", &args("{\"x\":99,\"y\":0,\"kind\":1}")).contains("outside"));
        let gen = a.exec("tiles", "gen", &args("{\"seed\":7}"));
        assert!(gen.starts_with("{\"ok\":true"));
        let resized = a.exec("tiles", "resize", &args("{\"cols\":10,\"rows\":8}"));
        assert!(resized.contains("\"cols\":10") && resized.contains("\"rows\":8"));

        let px = a.pixel_pixels();
        assert_eq!(px.len(), 32 * 32 * 4);
        let stroke = a.exec("pixel", "stroke", &args("{\"from\":[2,2],\"to\":[6,2],\"color\":\"#4a9eff\"}"));
        assert!(stroke.contains("\"painted\":5"), "{stroke}");
        assert_eq!(&a.pixel_pixels()[(2 * 32 + 4) * 4..][..3], &[0x4a, 0x9e, 0xff]);
        let erase = a.exec("pixel", "stroke", &args("{\"from\":[4,2],\"to\":[4,2],\"erase\":true}"));
        assert!(erase.contains("\"painted\":1"));
        assert_eq!(a.pixel_pixels()[(2 * 32 + 4) * 4 + 3], 0, "eraser clears the pixel");
        let fill = a.exec("pixel", "fill", &args("{\"at\":[0,0],\"color\":\"#ffffff\"}"));
        assert!(fill.contains("\"painted\":") && !fill.contains("\"painted\":0"), "{fill}");
        assert_eq!(&a.pixel_pixels()[0..4], &[255, 255, 255, 255]);
        assert!(a.exec("pixel", "fill", &args("{\"at\":[99,0],\"color\":\"#fff\"}")).contains("outside"));
        assert!(a.exec("pixel", "clear", &args("{}")).contains("\"ok\":true"));
    }

    #[test]
    fn vscript_runs_the_default_graph_and_rejects_bad_ones() {
        let default = exec_vscript("default", &args("{}"));
        assert!(default.contains("\\\"entry\\\": 9"), "graph text is escaped JSON");
        let graph_text = match arg(&super::super::parse_args(&default), "graph") {
            Some(Json::Text(t)) => t.clone(),
            other => panic!("expected graph text, got {other:?}"),
        };
        let run = exec_vscript("run", &args(&format!("{{\"graph\":{}}}", super::super::json::write(&Json::text(graph_text.clone())))));
        assert!(run.contains("\"ok\":true"), "{run}");
        assert!(run.contains("2 + 3 = 5: the graph is live"), "{run}");
        assert!(run.contains("\"instructions\":13"), "{run}");
        let bad = exec_vscript("run", &args("{\"graph\":{\"entry\":0,\"nodes\":[{\"id\":0,\"kind\":\"teleport\"}]}}"));
        assert!(bad.contains("unknown kind"), "an unknown node kind is refused: {bad}");
        let missing = exec_vscript("run", &args("{}"));
        assert!(missing.contains("needs a graph"), "{missing}");
        let cycle = exec_vscript("run", &args("{\"graph\":{\"entry\":0,\"nodes\":[{\"id\":0,\"kind\":\"event\",\"name\":\"go\"},{\"id\":1,\"kind\":\"return\",\"value\":2},{\"id\":2,\"kind\":\"add\",\"a\":1,\"b\":1}]}}"));
        assert!(cycle.contains("compile failed") && cycle.contains("cycle"), "{cycle}");
        // A set_var graph persists nothing between calls in this stateless runner
        // except through get_var, which starts at zero.
        // set_var only runs when a sequence feeds it into the returned value.
        let vars = exec_vscript("run", &args("{\"graph\":{\"entry\":0,\"nodes\":[{\"id\":0,\"kind\":\"event\",\"name\":\"go\"},{\"id\":1,\"kind\":\"literal\",\"value\":4},{\"id\":2,\"kind\":\"set_var\",\"name\":\"n\",\"value\":1},{\"id\":3,\"kind\":\"get_var\",\"name\":\"n\"},{\"id\":4,\"kind\":\"sequence\",\"first\":2,\"second\":3},{\"id\":5,\"kind\":\"return\",\"value\":4}]}}"));
        assert!(vars.contains("\"text\":\"4\""), "{vars}");
    }
}
