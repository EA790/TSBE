//! Sprite batch renderer, ported from `games/render/spriteBatch.ts`.
//!
//! Collects sprites and emits draw batches: one per texture, split when a batch
//! would exceed a vertex budget. Sorting is stable by z then insertion order, so
//! equal-z sprites do not flicker between frames. The host turns each batch into
//! one gl.drawArrays / drawElements call.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Sprite {
    pub texture: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
}

impl Sprite {
    pub fn new(texture: &str, x: f64, y: f64, w: f64, h: f64) -> Self {
        Sprite {
            texture: texture.to_string(),
            x,
            y,
            w,
            h,
            z: 0.0,
        }
    }

    pub fn z(mut self, z: f64) -> Self {
        self.z = z;
        self
    }
}

#[derive(Clone, Debug)]
pub struct DrawBatch {
    pub texture: String,
    pub sprites: Vec<Sprite>,
    /// 6 vertices per quad.
    pub vertices: usize,
}

pub struct SpriteBatch {
    sprites: Vec<Sprite>,
    max_quads: usize,
    /// Total quads submitted since construction, for profiling.
    pub submitted: usize,
}

impl Default for SpriteBatch {
    fn default() -> Self {
        Self::new(1000)
    }
}

impl SpriteBatch {
    pub fn new(max_quads: usize) -> Self {
        SpriteBatch {
            sprites: Vec::new(),
            max_quads: max_quads.max(1),
            submitted: 0,
        }
    }

    pub fn begin(&mut self) {
        self.sprites.clear();
    }

    pub fn add(&mut self, sprite: Sprite) -> Result<(), String> {
        if sprite.w <= 0.0 || sprite.h <= 0.0 {
            return Err("sprite needs a positive size".to_string());
        }
        self.sprites.push(sprite);
        self.submitted += 1;
        Ok(())
    }

    pub fn add_all(&mut self, sprites: Vec<Sprite>) -> Result<(), String> {
        for sprite in sprites {
            self.add(sprite)?;
        }
        Ok(())
    }

    /// Stable z sort, then group into texture batches.
    pub fn flush(&self) -> Vec<DrawBatch> {
        let mut ordered: Vec<(usize, &Sprite)> = self.sprites.iter().enumerate().collect();
        ordered.sort_by(|a, b| {
            a.1.z
                .partial_cmp(&b.1.z)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut by_texture: Vec<(String, Vec<Sprite>)> = Vec::new();
        for (_, sprite) in ordered {
            if let Some(slot) = by_texture
                .iter_mut()
                .find(|(texture, _)| texture == &sprite.texture)
            {
                slot.1.push(sprite.clone());
            } else {
                by_texture.push((sprite.texture.clone(), vec![sprite.clone()]));
            }
        }

        let mut batches = Vec::new();
        for (texture, list) in by_texture {
            for chunk in list.chunks(self.max_quads) {
                batches.push(DrawBatch {
                    texture: texture.clone(),
                    sprites: chunk.to_vec(),
                    vertices: chunk.len() * 6,
                });
            }
        }
        batches
    }

    /// Batches emitted vs. sprites submitted: the whole point of batching.
    pub fn stats(&self) -> (usize, usize, usize) {
        let batches = self.flush();
        let textures = {
            let mut seen: Vec<&str> = Vec::new();
            for sprite in &self.sprites {
                if !seen.iter().any(|texture| *texture == sprite.texture) {
                    seen.push(&sprite.texture);
                }
            }
            seen.len()
        };
        (self.sprites.len(), batches.len(), textures)
    }

    pub fn count(&self) -> usize {
        self.sprites.len()
    }

    pub fn clear(&mut self) {
        self.sprites.clear();
    }
}

pub struct SpriteBatchFeature;

impl Feature for SpriteBatchFeature {
    fn key(&self) -> &'static str {
        "sprite-batch"
    }

    fn name(&self) -> &'static str {
        "Sprite batch renderer"
    }

    fn id(&self) -> u32 {
        27
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["SpriteBatch.begin", "add", "addAll", "flush", "stats"]
    }

    fn run(&self, c: &mut Checks) {
        let mut batch = SpriteBatch::new(100);
        batch.begin();
        batch.add(Sprite::new("atlas", 0.0, 0.0, 10.0, 10.0).z(2.0)).unwrap();
        batch.add(Sprite::new("atlas", 10.0, 0.0, 10.0, 10.0).z(1.0)).unwrap();
        batch.add(Sprite::new("font", 0.0, 20.0, 8.0, 8.0).z(3.0)).unwrap();
        c.eq_usize("sprites are collected", batch.count(), 3);

        let batches = batch.flush();
        c.eq_usize("one batch per texture", batches.len(), 2);
        let textures: Vec<&str> = batches.iter().map(|b| b.texture.as_str()).collect();
        c.eq_str("texture order is first seen", &textures.join(","), "atlas,font");
        let atlas = &batches[0];
        let zs: Vec<String> = atlas.sprites.iter().map(|s| s.z.to_string()).collect();
        c.eq_str("z-order sorts inside the batch", &zs.join(","), "1,2");
        c.eq_usize("two quads are twelve vertices", atlas.vertices, 12);

        // Vertex budget splits a batch.
        let mut small = SpriteBatch::new(2);
        for i in 0..5 {
            small.add(Sprite::new("t", i as f64 * 10.0, 0.0, 10.0, 10.0)).unwrap();
        }
        let split = small.flush();
        let sizes: Vec<String> = split.iter().map(|b| b.sprites.len().to_string()).collect();
        c.eq_str("batches respect the quad budget", &sizes.join(","), "2,2,1");
        c.ok("no batch exceeds the budget", split.iter().all(|b| b.vertices <= 12));

        let (quads, batch_count, textures) = batch.stats();
        c.eq_usize("stats count quads", quads, 3);
        c.eq_usize("stats count batches", batch_count, 2);
        c.eq_usize("stats count textures", textures, 2);
        c.close("submitted total is tracked", batch.submitted as f64, 3.0, 1e-12);

        batch.clear();
        c.eq_usize("clear empties the batch", batch.count(), 0);
        c.eq_usize("empty batch emits nothing", batch.flush().len(), 0);
        c.ok(
            "zero-size sprite is rejected",
            batch.add(Sprite::new("t", 0.0, 0.0, 0.0, 10.0)).is_err(),
        );

        // Same z keeps insertion order.
        let mut stable = SpriteBatch::new(1000);
        stable.add(Sprite::new("t", 0.0, 0.0, 1.0, 1.0)).unwrap();
        stable.add(Sprite::new("t", 1.0, 0.0, 1.0, 1.0)).unwrap();
        let xs: Vec<String> = stable.flush()[0]
            .sprites
            .iter()
            .map(|s| s.x.to_string())
            .collect();
        c.eq_str("equal z is stable", &xs.join(","), "0,1");
    }
}
