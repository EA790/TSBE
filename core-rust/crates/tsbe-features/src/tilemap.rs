//! Tilemap renderer, ported from `games/render/tilemap.ts`.
//!
//! Layer storage plus the two things a renderer needs: an autotile bitmask for
//! edge blending and a visible-range query so only on-screen tiles reach the
//! draw list. Tiles outside the camera never touch the canvas.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug)]
pub struct TileLayer {
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub data: Vec<u16>,
    pub visible: bool,
    /// Screen size of one tile; the renderer owns exact art.
    pub tile_size: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileDraw {
    pub layer: String,
    pub tx: i32,
    pub ty: i32,
    pub tile: u16,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub struct TilemapRenderer {
    layers: Vec<TileLayer>,
    legend: Vec<(char, u16)>,
}

impl Default for TilemapRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TilemapRenderer {
    pub fn new() -> Self {
        TilemapRenderer {
            layers: Vec::new(),
            legend: vec![('.', 0), ('#', 1), ('~', 2), ('^', 3)],
        }
    }

    pub fn define_tile(&mut self, ch: char, id: u16) {
        if let Some(slot) = self.legend.iter_mut().find(|(seen, _)| *seen == ch) {
            slot.1 = id;
        } else {
            self.legend.push((ch, id));
        }
    }

    fn tile_id(&self, ch: char) -> u16 {
        self.legend
            .iter()
            .find(|(seen, _)| *seen == ch)
            .map(|(_, id)| *id)
            .unwrap_or(0)
    }

    pub fn add_layer(&mut self, name: &str, rows: &[&str], tile_size: f64) -> Result<(), String> {
        if self.layers.iter().any(|layer| layer.name == name) {
            return Err(format!("duplicate layer {name}"));
        }
        let width = rows.iter().map(|row| row.chars().count()).max().unwrap_or(0) as i32;
        let mut data = vec![0u16; (width * rows.len() as i32) as usize];
        for (y, row) in rows.iter().enumerate() {
            for x in 0..width {
                let ch = row.chars().nth(x as usize).unwrap_or('.');
                data[y * width as usize + x as usize] = self.tile_id(ch);
            }
        }
        self.layers.push(TileLayer {
            name: name.to_string(),
            width,
            height: rows.len() as i32,
            data,
            visible: true,
            tile_size,
        });
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&TileLayer> {
        self.layers.iter().find(|layer| layer.name == name)
    }

    pub fn tile_at(&self, layer_name: &str, x: i32, y: i32) -> u16 {
        let Some(layer) = self.get(layer_name) else {
            return 0;
        };
        if x < 0 || y < 0 || x >= layer.width || y >= layer.height {
            return 0;
        }
        layer.data[(y * layer.width + x) as usize]
    }

    /// Four-bit mask of orthogonal neighbours with the same tile id:
    /// 1 = north, 2 = east, 4 = south, 8 = west.
    pub fn autotile_mask(&self, layer_name: &str, x: i32, y: i32) -> u8 {
        let id = self.tile_at(layer_name, x, y);
        if id == 0 {
            return 0;
        }
        let mut mask = 0;
        if self.tile_at(layer_name, x, y - 1) == id {
            mask |= 1;
        }
        if self.tile_at(layer_name, x + 1, y) == id {
            mask |= 2;
        }
        if self.tile_at(layer_name, x, y + 1) == id {
            mask |= 4;
        }
        if self.tile_at(layer_name, x - 1, y) == id {
            mask |= 8;
        }
        mask
    }

    /// Every non-empty tile intersecting the camera rect, layer by layer.
    pub fn visible(&self, camera: Rect) -> Vec<TileDraw> {
        let mut out = Vec::new();
        for layer in &self.layers {
            if !layer.visible {
                continue;
            }
            let size = layer.tile_size;
            let x0 = (camera.x / size).floor().max(0.0) as i32;
            let y0 = (camera.y / size).floor().max(0.0) as i32;
            let x1 = (((camera.x + camera.w) / size).ceil() as i32 - 1).min(layer.width - 1);
            let y1 = (((camera.y + camera.h) / size).ceil() as i32 - 1).min(layer.height - 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let tile = layer.data[(y * layer.width + x) as usize];
                    if tile == 0 {
                        continue;
                    }
                    out.push(TileDraw {
                        layer: layer.name.clone(),
                        tx: x,
                        ty: y,
                        tile,
                        x: x as f64 * size,
                        y: y as f64 * size,
                        w: size,
                        h: size,
                    });
                }
            }
        }
        out
    }

    /// Animated water frames, chosen from a shared clock.
    pub fn frame_for(&self, tile: u16, time_ms: f64, frames: u32, fps: f64) -> u32 {
        if tile != 2 {
            return 0;
        }
        (((time_ms / 1000.0) * fps).floor() as i64).rem_euclid(frames as i64) as u32
    }

    pub fn set_visible(&mut self, name: &str, visible: bool) {
        if let Some(layer) = self.layers.iter_mut().find(|layer| layer.name == name) {
            layer.visible = visible;
        }
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

pub struct TilemapFeature;

impl Feature for TilemapFeature {
    fn key(&self) -> &'static str {
        "tilemap"
    }

    fn name(&self) -> &'static str {
        "Tilemap renderer"
    }

    fn id(&self) -> u32 {
        26
    }

    fn group(&self) -> &'static str {
        "world"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "TilemapRenderer.addLayer",
            "tileAt",
            "autotileMask",
            "visible",
            "frameFor",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut map = TilemapRenderer::new();
        map.add_layer("ground", &["....", ".##.", ".##.", "...."], 32.0)
            .unwrap();
        c.eq_usize("layer is registered", map.layer_count(), 1);
        c.eq_usize("wall tile is stored", map.tile_at("ground", 1, 1) as usize, 1);
        c.eq_usize("empty tile is zero", map.tile_at("ground", 0, 0) as usize, 0);
        c.eq_usize("out of range reads empty", map.tile_at("ground", 99, 99) as usize, 0);

        // A 3x3 block: centre sees four neighbours, an edge sees three.
        let mut solid = TilemapRenderer::new();
        solid.add_layer("walls", &["###", "###", "###"], 32.0).unwrap();
        c.eq_usize(
            "interior wall sees all neighbours",
            solid.autotile_mask("walls", 1, 1) as usize,
            1 | 2 | 4 | 8,
        );
        c.eq_usize(
            "top edge wall sees three neighbours",
            solid.autotile_mask("walls", 1, 0) as usize,
            2 | 4 | 8,
        );
        c.eq_usize(
            "empty cell has no neighbours",
            map.autotile_mask("ground", 0, 0) as usize,
            0,
        );

        let all = map.visible(rect(0.0, 0.0, 128.0, 128.0));
        c.eq_usize("only non-empty tiles are drawn", all.len(), 4);
        let keys: Vec<String> = all.iter().map(|t| format!("[{},{}]", t.tx, t.ty)).collect();
        c.eq_str(
            "visible tiles are ordered row-first",
            &keys.join(","),
            "[1,1],[2,1],[1,2],[2,2]",
        );

        let corner = map.visible(rect(0.0, 0.0, 64.0, 64.0));
        c.eq_usize("camera clips tiles", corner.len(), 1);
        c.close("draw position follows tile size", corner[0].x, 32.0, 1e-9);

        map.add_layer("water", &["~~~~"], 32.0).unwrap();
        c.eq_usize(
            "water layer is drawn",
            map.visible(rect(0.0, 0.0, 128.0, 32.0)).len(),
            4,
        );
        map.set_visible("water", false);
        c.eq_usize(
            "hidden layer is skipped",
            map.visible(rect(0.0, 0.0, 128.0, 32.0)).len(),
            0,
        );

        c.eq_usize("water frame starts at zero", map.frame_for(2, 1000.0, 4, 4.0) as usize, 0);
        c.eq_usize("water animation advances", map.frame_for(2, 1250.0, 4, 4.0) as usize, 1);
        c.eq_usize("non-water tiles do not animate", map.frame_for(1, 1250.0, 4, 4.0) as usize, 0);
        c.ok(
            "duplicate layer names are rejected",
            map.add_layer("ground", &[".."], 32.0).is_err(),
        );
    }
}
