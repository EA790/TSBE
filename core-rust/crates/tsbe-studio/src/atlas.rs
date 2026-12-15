//! atlas — texture packing, sprite sheets and the asset index.
//!
//! Packing is a shelf (skyline row) packer: sort rectangles by descending
//! height, place each on the first shelf with room, else open a new shelf.
//! That is the algorithm every runtime atlas tool starts with. It is not
//! optimal, but it is deterministic and it never overlaps, which are the two
//! properties a renderer depends on. Padding is applied on all four sides so
//! bilinear sampling cannot bleed between neighbours.
//!
//! The asset index assigns stable GUIDs from a path hash, records dependency
//! edges, and validates that every dependency resolves. A missing dependency is
//! reported with the referencing assets, not silently dropped.
//!
//! Simplified: no rotation, no MaxRects search, no mip-aware padding, and no
//! filesystem watching. Those are Designed rows.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

/* ---------------------------------------------------------------- packing */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(&self) -> u32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> u32 {
        self.y + self.height
    }

    /// Axis-aligned overlap, ignoring the 1px gutter the packer ensures.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    /// A single image cannot fit even in an empty atlas.
    TooLarge { id: u32, width: u32, height: u32 },
    /// The atlas filled up.
    NoRoom { id: u32 },
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackError::TooLarge { id, width, height } => {
                write!(f, "image {id} is {width}x{height}, larger than the atlas")
            }
            PackError::NoRoom { id } => write!(f, "no room left for image {id}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub rects: Vec<Rect>,
    /// Fraction of the atlas covered by images, in [0,1].
    pub occupancy: f32,
}

/// Pack `(id, width, height)` into `atlas_width x atlas_height`.
pub fn pack(
    sizes: &[(u32, u32, u32)],
    atlas_width: u32,
    atlas_height: u32,
    padding: u32,
) -> Result<Atlas, PackError> {
    let gutter = padding.saturating_mul(2);
    for &(id, w, h) in sizes {
        if w + gutter > atlas_width || h + gutter > atlas_height {
            return Err(PackError::TooLarge { id, width: w, height: h });
        }
    }

    // Tallest first, then widest, then id: total order, so the result never
    // depends on input order.
    let mut order: Vec<(u32, u32, u32)> = sizes.to_vec();
    order.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));

    let mut rects = Vec::with_capacity(order.len());
    let mut shelf_y = padding;
    let mut shelf_height = 0u32;
    let mut cursor_x = padding;

    for (id, w, h) in order {
        // New shelf when this one is full.
        if cursor_x + w + padding > atlas_width {
            shelf_y += shelf_height + gutter;
            shelf_height = 0;
            cursor_x = padding;
        }
        if shelf_y + h + padding > atlas_height {
            return Err(PackError::NoRoom { id });
        }
        rects.push(Rect {
            id,
            x: cursor_x,
            y: shelf_y,
            width: w,
            height: h,
        });
        cursor_x += w + gutter;
        shelf_height = shelf_height.max(h);
    }

    // Report in input order so callers can index by id.
    rects.sort_by_key(|r| r.id);
    let used: u64 = rects.iter().map(|r| r.width as u64 * r.height as u64).sum();

    Ok(Atlas {
        width: atlas_width,
        height: atlas_height,
        rects,
        occupancy: (used as f64 / (atlas_width as f64 * atlas_height as f64)) as f32,
    })
}

impl Atlas {
    pub fn find(&self, id: u32) -> Option<&Rect> {
        self.rects.iter().find(|r| r.id == id)
    }

    /// Normalised `[u0, v0, u1, v1]`, top-left origin as a renderer expects.
    pub fn uv(&self, id: u32) -> Option<[f32; 4]> {
        let r = self.find(id)?;
        Some([
            r.x as f32 / self.width as f32,
            r.y as f32 / self.height as f32,
            r.right() as f32 / self.width as f32,
            r.bottom() as f32 / self.height as f32,
        ])
    }

    pub fn overlaps_any(&self) -> bool {
        for i in 0..self.rects.len() {
            for j in (i + 1)..self.rects.len() {
                if self.rects[i].overlaps(&self.rects[j]) {
                    return true;
                }
            }
        }
        false
    }
}

/// Smallest power-of-two atlas that fits `sizes` at `padding`, tried in
/// ascending area order so a 512 atlas is not chosen when 256 works.
pub fn smallest_atlas(sizes: &[(u32, u32, u32)], padding: u32) -> Option<Atlas> {
    for size in [128u32, 256, 512, 1024, 2048, 4096] {
        if let Ok(atlas) = pack(sizes, size, size, padding) {
            return Some(atlas);
        }
    }
    None
}

/* ------------------------------------------------------------ sprite sheet */

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub rect: Rect,
    /// Display time in seconds.
    pub duration: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpriteSheet {
    pub atlas: Atlas,
    /// In playback order; ids need not be contiguous.
    pub frames: Vec<Frame>,
    pub looping: bool,
}

impl SpriteSheet {
    pub fn total_duration(&self) -> f32 {
        self.frames.iter().map(|f| f.duration).sum()
    }

    /// Frame index at `time`, wrapping when looping and clamping otherwise.
    pub fn frame_at(&self, time: f32) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        let total = self.total_duration();
        if total <= 0.0 {
            return Some(0);
        }
        let t = if self.looping {
            time.rem_euclid(total)
        } else {
            time.clamp(0.0, total)
        };
        let mut acc = 0.0;
        for (i, frame) in self.frames.iter().enumerate() {
            acc += frame.duration;
            if t < acc {
                return Some(i);
            }
        }
        Some(self.frames.len() - 1)
    }
}

/* --------------------------------------------------------------- asset index */

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AssetEntry {
    pub guid: u64,
    pub path: String,
    pub kind: String,
    /// GUIDs this asset needs at load time.
    pub depends_on: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AssetIndex {
    /// Keyed by GUID so lookups are O(log n) and iteration is sorted.
    pub assets: BTreeMap<u64, AssetEntry>,
}

impl AssetIndex {
    /// FNV-1a over the normalised path. Stable across runs and platforms, which
    /// is what a GUID database needs; a hash collision is reported rather than
    /// overwriting.
    pub fn guid_for(path: &str) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in path.replace('\\', "/").to_lowercase().bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    pub fn insert(&mut self, path: &str, kind: &str, depends_on: Vec<u64>) -> Result<u64, String> {
        let guid = Self::guid_for(path);
        if let Some(existing) = self.assets.get(&guid) {
            if existing.path != path {
                return Err(format!(
                    "GUID collision: {:?} and {:?} hash to {guid:016x}",
                    existing.path, path
                ));
            }
        }
        self.assets.insert(
            guid,
            AssetEntry {
                guid,
                path: path.to_string(),
                kind: kind.to_string(),
                depends_on,
            },
        );
        Ok(guid)
    }

    /// `(missing_guid, referencing_path)` for every dependency that does not
    /// resolve. Empty means the index is loadable.
    pub fn missing_dependencies(&self) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        for asset in self.assets.values() {
            for dep in &asset.depends_on {
                if !self.assets.contains_key(dep) {
                    out.push((*dep, asset.path.clone()));
                }
            }
        }
        out
    }

    /// Assets that would break if `guid` were deleted.
    pub fn dependents_of(&self, guid: u64) -> Vec<&str> {
        self.assets
            .values()
            .filter(|a| a.depends_on.contains(&guid))
            .map(|a| a.path.as_str())
            .collect()
    }
}

/* ----------------------------------------------------------------- feature */

pub struct AtlasFeature;

impl Feature for AtlasFeature {
    fn key(&self) -> &'static str {
        "studio.p6.atlas"
    }
    fn name(&self) -> &'static str {
        "Texture atlas and asset index"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["pack", "smallest_atlas", "SpriteSheet::frame_at", "AssetIndex::insert"]
    }
    fn run(&self, c: &mut Checks) {
        let sizes = [(0, 64, 64), (1, 32, 32), (2, 128, 32), (3, 16, 16)];
        let atlas = pack(&sizes, 256, 256, 1).expect("packs");
        c.eq_usize("rect count", atlas.rects.len(), 4);
        c.ok("no overlaps", !atlas.overlaps_any());
        c.ok("inside atlas", atlas
            .rects
            .iter()
            .all(|r| r.right() <= atlas.width && r.bottom() <= atlas.height));
        c.ok("occupancy positive", atlas.occupancy > 0.0 && atlas.occupancy < 1.0);

        // UVs are normalised and ordered.
        let uv = atlas.uv(2).expect("uv");
        c.ok("uv ordered", uv[0] < uv[2] && uv[1] < uv[3]);
        c.close("uv within", uv[2] as f64, (atlas.find(2).unwrap().right() as f64 / 256.0), 1e-6);

        // Determinism: input order must not change placement.
        let mut shuffled = sizes;
        shuffled.reverse();
        let again = pack(&shuffled, 256, 256, 1).expect("packs");
        c.ok("order independent", again.rects == atlas.rects);

        // Too large is rejected with the offending id.
        c.ok("oversized rejected", matches!(
            pack(&[(7, 300, 300)], 256, 256, 0),
            Err(PackError::TooLarge { id: 7, .. })
        ));
        c.ok("no room rejected", matches!(
            pack(&[(0, 200, 200), (1, 200, 200), (2, 200, 200)], 256, 256, 0),
            Err(PackError::NoRoom { .. })
        ));

        // Smallest atlas picks power-of-two and fits everything.
        let small = smallest_atlas(&sizes, 1).expect("smallest");
        c.ok("smallest is a power of two", small.width.is_power_of_two());
        c.eq_usize("smallest fits all", small.rects.len(), 4);

        // Sprite sheet playback wraps.
        let sheet = SpriteSheet {
            atlas: atlas.clone(),
            frames: vec![
                Frame { rect: atlas.rects[0], duration: 0.1 },
                Frame { rect: atlas.rects[1], duration: 0.2 },
                Frame { rect: atlas.rects[2], duration: 0.3 },
            ],
            looping: true,
        };
        c.close("sheet duration", sheet.total_duration() as f64, 0.6, 1e-5);
        c.eq_usize("frame at start", sheet.frame_at(0.0).unwrap(), 0);
        c.eq_usize("frame inside second", sheet.frame_at(0.15).unwrap(), 1);
        c.eq_usize("frame wraps", sheet.frame_at(0.7).unwrap(), 0);

        // Asset index: stable GUIDs, dependencies resolve or are reported.
        let texture = AssetIndex::guid_for("assets/rock.png");
        c.eq_usize("guid stable", texture as usize, AssetIndex::guid_for("assets\\rock.png") as usize);
        c.ok("guid path sensitive", AssetIndex::guid_for("a.png") != AssetIndex::guid_for("b.png"));
        let mut index = AssetIndex::default();
        index.insert("assets/rock.png", "texture", vec![]).unwrap();
        index
            .insert("assets/rock.mat", "material", vec![texture])
            .unwrap();
        c.eq_usize("index size", index.assets.len(), 2);
        c.ok("dependencies resolve", index.missing_dependencies().is_empty());

        let mut broken = index.clone();
        broken.insert("assets/wall.mat", "material", vec![9999]).unwrap();
        c.eq_usize("missing reported", broken.missing_dependencies().len(), 1);
        c.eq_str("dependent named", broken.dependents_of(texture)[0], "assets/rock.mat");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        AtlasFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn padding_keeps_one_pixel_gutter() {
        let atlas = pack(&[(0, 10, 10), (1, 10, 10)], 64, 64, 1).expect("packs");
        let a = atlas.find(0).unwrap();
        let b = atlas.find(1).unwrap();
        // Rects on different shelves may overlap in x, so the gutter only has
        // to hold on the axis that separates them.
        let gap_x = if a.x < b.x { b.x as i64 - a.right() as i64 } else { a.x as i64 - b.right() as i64 };
        let gap_y = if a.y < b.y { b.y as i64 - a.bottom() as i64 } else { a.y as i64 - b.bottom() as i64 };
        assert!(gap_x >= 2 || gap_y >= 2, "gutter missing: x {gap_x}, y {gap_y}");
        assert!(!a.overlaps(b));
    }

    #[test]
    fn frame_at_clamps_when_not_looping() {
        let sizes = [(0, 8, 8)];
        let atlas = pack(&sizes, 32, 32, 0).unwrap();
        let sheet = SpriteSheet {
            atlas,
            frames: vec![Frame { rect: Rect { id: 0, x: 0, y: 0, width: 8, height: 8 }, duration: 1.0 }],
            looping: false,
        };
        assert_eq!(sheet.frame_at(9.0), Some(0));
    }

    #[test]
    fn collision_is_reported_not_overwritten() {
        let mut index = AssetIndex::default();
        index.insert("a.png", "texture", vec![]).unwrap();
        // Force the same GUID under a different path.
        let guid = AssetIndex::guid_for("b.png");
        index.assets.insert(guid, AssetEntry { guid, path: "c.png".into(), kind: "x".into(), depends_on: vec![] });
        assert!(index.insert("b.png", "texture", vec![]).is_err());
    }
}
