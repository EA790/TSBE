//! A dependency-free painter for egui's tessellated output.
//!
//! egui hands back triangles with a texture id and per-vertex colour. A windowed
//! backend uploads those to a GPU; the native Studio needs them on a device
//! where the GPU path may have failed, and the test suite needs them with no
//! display at all. This painter does both: triangles, barycentric interpolation,
//! bilinear texture sampling (the font atlas is a texture like any other) and
//! rectangular clipping.
//!
//! Colour is composited in straight alpha onto an opaque surface. egui already
//! orders its primitives back to front, so no depth buffer is required.

use std::collections::HashMap;

use egui::{Color32, ClippedPrimitive, Rect, TextureId};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PaintStats {
    pub triangles: u32,
    pub fragments: u64,
    pub skipped: u32,
    pub textures: u32,
}

/// An RGBA texture uploaded by egui (in practice the font atlas).
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Color32>,
}

impl Texture {
    pub fn new(width: usize, height: usize) -> Texture {
        Texture { width, height, pixels: vec![Color32::TRANSPARENT; width * height] }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.pixels.len() < self.width * self.height
    }

    /// Writes a partial region, as an atlas update does.
    pub fn patch(&mut self, x: usize, y: usize, patch: &Texture) -> Result<(), String> {
        if x + patch.width > self.width || y + patch.height > self.height {
            return Err(format!(
                "texture patch {}x{} at {x},{y} does not fit {}x{}",
                patch.width, patch.height, self.width, self.height
            ));
        }
        for row in 0..patch.height {
            let dst = (y + row) * self.width + x;
            let src = row * patch.width;
            self.pixels[dst..dst + patch.width]
                .copy_from_slice(&patch.pixels[src..src + patch.width]);
        }
        Ok(())
    }

    /// Bilinear sample. UVs outside [0, 1] clamp, which is what egui expects for
    /// text quads that sit exactly on an atlas edge.
    pub fn sample(&self, u: f32, v: f32) -> Color32 {
        if self.is_empty() {
            return Color32::TRANSPARENT;
        }
        let x = (u.clamp(0.0, 1.0) * (self.width as f32 - 1.0)).max(0.0);
        let y = (v.clamp(0.0, 1.0) * (self.height as f32 - 1.0)).max(0.0);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;

        let fetch = |px: usize, py: usize| self.pixels[py * self.width + px];
        let a = fetch(x0, y0);
        let b = fetch(x1, y0);
        let c = fetch(x0, y1);
        let d = fetch(x1, y1);
        let mix = |p: u8, q: u8, r: u8, s: u8| -> u8 {
            let top = p as f32 * (1.0 - fx) + q as f32 * fx;
            let bottom = r as f32 * (1.0 - fx) + s as f32 * fx;
            (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8
        };
        Color32::from_rgba_unmultiplied(
            mix(a.r(), b.r(), c.r(), d.r()),
            mix(a.g(), b.g(), c.g(), d.g()),
            mix(a.b(), b.b(), c.b(), d.b()),
            mix(a.a(), b.a(), c.a(), d.a()),
        )
    }
}

/// Converts egui's texture uploads into something the painter can sample.
#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, Texture>,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    stats: PaintStats,
}

impl Painter {
    pub fn new() -> Painter {
        Painter::default()
    }

    pub fn textures(&self) -> usize {
        self.textures.len()
    }

    /// Applies free/set instructions. Returns the number of uploads applied;
    /// a malformed upload is reported rather than half-applied.
    pub fn apply_textures(&mut self, delta: &egui::TexturesDelta) -> Result<usize, String> {
        let mut applied = 0;
        for id in &delta.free {
            self.textures.remove(id);
        }
        for (id, image) in &delta.set {
            let (width, height, pixels) = match &image.image {
                egui::ImageData::Color(colour) => {
                    (colour.width(), colour.height(), colour.pixels.clone())
                }
                egui::ImageData::Font(font) => {
                    let mut pixels = Vec::with_capacity(font.pixels.len());
                    for value in &font.pixels {
                        let alpha = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                        pixels.push(Color32::from_white_alpha(alpha));
                    }
                    (font.size[0], font.size[1], pixels)
                }
            };
            let upload = Texture { width, height, pixels };
            match image.pos {
                None => {
                    self.textures.insert(*id, upload);
                }
                Some([x, y]) => {
                    let atlas = self.textures.entry(*id).or_insert_with(|| Texture::new(
                        x + upload.width,
                        y + upload.height,
                    ));
                    // An atlas that arrived before its first full upload can be
                    // smaller than the patch; grow it rather than dropping text.
                    if x + upload.width > atlas.width || y + upload.height > atlas.height {
                        let width = atlas.width.max(x + upload.width);
                        let height = atlas.height.max(y + upload.height);
                        let mut grown = Texture::new(width, height);
                        let _ = grown.patch(0, 0, atlas);
                        *atlas = grown;
                    }
                    atlas.patch(x, y, &upload)?;
                }
            }
            applied += 1;
        }
        Ok(applied)
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn stats(&self) -> PaintStats {
        self.stats
    }

    /// Paints every primitive into a fresh buffer of `width` × `height`.
    pub fn paint(
        &mut self,
        primitives: &[ClippedPrimitive],
        width: usize,
        height: usize,
        clear: Color32,
    ) -> PaintStats {
        self.width = width.max(1);
        self.height = height.max(1);
        self.pixels = vec![0u8; self.width * self.height * 4];
        self.stats = PaintStats { textures: self.textures.len() as u32, ..PaintStats::default() };

        let (w, h) = (self.width as f32, self.height as f32);
        for y in 0..self.height {
            for x in 0..self.width {
                let at = (y * self.width + x) * 4;
                self.pixels[at] = clear.r();
                self.pixels[at + 1] = clear.g();
                self.pixels[at + 2] = clear.b();
                self.pixels[at + 3] = 255;
            }
        }

        for primitive in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive else {
                // Callbacks are for host-native drawing, which this painter does
                // not provide; skipping them is honest and counted.
                self.stats.skipped += 1;
                continue;
            };
            let clip = intersect(primitive.clip_rect, Rect::from_min_max(
                egui::pos2(0.0, 0.0),
                egui::pos2(w, h),
            ));
            if clip.width() <= 0.0 || clip.height() <= 0.0 || mesh.indices.len() < 3 {
                self.stats.skipped += 1;
                continue;
            }
            let texture = self.textures.get(&mesh.texture_id).cloned().unwrap_or_else(|| {
                // A white texture keeps untextured shapes visible instead of
                // painting them transparent.
                let mut white = Texture::new(1, 1);
                white.pixels[0] = Color32::WHITE;
                white
            });

            for triangle in mesh.indices.chunks_exact(3) {
                let vertices = [
                    mesh.vertices.get(triangle[0] as usize),
                    mesh.vertices.get(triangle[1] as usize),
                    mesh.vertices.get(triangle[2] as usize),
                ];
                let [Some(a), Some(b), Some(c)] = vertices else {
                    self.stats.skipped += 1;
                    continue;
                };
                self.rasterise(a, b, c, &texture, clip);
            }
        }

        self.stats
    }

    fn rasterise(
        &mut self,
        a: &egui::epaint::Vertex,
        b: &egui::epaint::Vertex,
        c: &egui::epaint::Vertex,
        texture: &Texture,
        clip: Rect,
    ) {
        let (ax, ay) = (a.pos.x, a.pos.y);
        let (bx, by) = (b.pos.x, b.pos.y);
        let (cx, cy) = (c.pos.x, c.pos.y);
        let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
        if area.abs() < 1e-6 {
            return;
        }
        let inv_area = 1.0 / area;

        let min_x = ax.min(bx).min(cx).max(clip.min.x).floor().max(0.0) as usize;
        let max_x = ax.max(bx).max(cx).min(clip.max.x).ceil().min(self.width as f32) as usize;
        let min_y = ay.min(by).min(cy).max(clip.min.y).floor().max(0.0) as usize;
        let max_y = ay.max(by).max(cy).min(clip.max.y).ceil().min(self.height as f32) as usize;
        if min_x >= max_x || min_y >= max_y {
            return;
        }
        self.stats.triangles += 1;

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let w0 = ((bx - px) * (cy - py) - (by - py) * (cx - px)) * inv_area;
                let w1 = ((cx - px) * (ay - py) - (cy - py) * (ax - px)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                // egui packs a solid fill into the vertex colour, so the vertex
                // interpolation reproduces its gradients exactly.
                let colour = interpolate_colour(a.color, b.color, c.color, w0, w1, w2);
                let u = a.uv.x * w0 + b.uv.x * w1 + c.uv.x * w2;
                let v = a.uv.y * w0 + b.uv.y * w1 + c.uv.y * w2;
                let sampled = texture.sample(u, v);
                let alpha = (colour.a() as u32 * sampled.a() as u32) / 255;
                if alpha == 0 {
                    continue;
                }
                let src = Color32::from_rgba_unmultiplied(
                    (colour.r() as u32 * sampled.r() as u32 / 255) as u8,
                    (colour.g() as u32 * sampled.g() as u32 / 255) as u8,
                    (colour.b() as u32 * sampled.b() as u32 / 255) as u8,
                    alpha as u8,
                );
                self.blend(x, y, src);
                self.stats.fragments += 1;
            }
        }
    }

    fn blend(&mut self, x: usize, y: usize, src: Color32) {
        let at = (y * self.width + x) * 4;
        if src.a() == 255 {
            self.pixels[at] = src.r();
            self.pixels[at + 1] = src.g();
            self.pixels[at + 2] = src.b();
            return;
        }
        let alpha = src.a() as u32;
        let inverse = 255 - alpha;
        self.pixels[at] = ((src.r() as u32 * alpha + self.pixels[at] as u32 * inverse) / 255) as u8;
        self.pixels[at + 1] =
            ((src.g() as u32 * alpha + self.pixels[at + 1] as u32 * inverse) / 255) as u8;
        self.pixels[at + 2] =
            ((src.b() as u32 * alpha + self.pixels[at + 2] as u32 * inverse) / 255) as u8;
        self.pixels[at + 3] = 255;
    }
}

fn interpolate_colour(a: Color32, b: Color32, c: Color32, w0: f32, w1: f32, w2: f32) -> Color32 {
    let mix = |p: u8, q: u8, r: u8| -> u8 {
        (p as f32 * w0 + q as f32 * w1 + r as f32 * w2).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r(), c.r()),
        mix(a.g(), b.g(), c.g()),
        mix(a.b(), b.b(), c.b()),
        mix(a.a(), b.a(), c.a()),
    )
}

fn intersect(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(a.min.x.max(b.min.x), a.min.y.max(b.min.y)),
        egui::pos2(a.max.x.min(b.max.x), a.max.y.min(b.max.y)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_texture(w: usize, h: usize, colour: Color32) -> Texture {
        Texture { width: w, height: h, pixels: vec![colour; w * h] }
    }

    #[test]
    fn texture_sampling_clamps_and_interpolates() {
        let mut texture = solid_texture(2, 2, Color32::BLACK);
        texture.pixels[0] = Color32::WHITE;
        let near_corner = texture.sample(0.0, 0.0);
        assert!(near_corner.r() > 250, "the white texel is readable");
        let far = texture.sample(1.0, 1.0);
        assert_eq!(far, Color32::BLACK);
        assert_eq!(texture.sample(-3.0, 9.0), texture.sample(0.0, 1.0), "UVs clamp");
        assert_eq!(Texture::new(0, 0).sample(0.5, 0.5), Color32::TRANSPARENT);
    }

    #[test]
    fn patch_rejects_a_write_outside_the_atlas() {
        let mut atlas = Texture::new(8, 8);
        let patch = solid_texture(4, 4, Color32::RED);
        assert!(atlas.patch(0, 0, &patch).is_ok());
        assert_eq!(atlas.pixels[0], Color32::RED);
        let error = atlas.patch(6, 6, &patch).expect_err("must not fit");
        assert!(error.contains("does not fit"), "{error}");
    }

    #[test]
    fn painting_clears_and_reports_clipped_geometry() {
        let mut painter = Painter::new();
        let stats = painter.paint(&[], 4, 3, Color32::from_rgb(10, 10, 11));
        assert_eq!(stats.triangles, 0);
        assert_eq!(painter.pixels().len(), 4 * 3 * 4);
        assert_eq!(&painter.pixels()[0..3], &[10, 10, 11]);
        assert_eq!(painter.pixels()[3], 255);
    }

    #[test]
    fn a_mesh_triangle_paints_and_is_clipped() {
        use egui::epaint::{Mesh, Vertex};
        let mut painter = Painter::new();
        let mut mesh = Mesh::default();
        mesh.texture_id = TextureId::Managed(9);
        let white = Color32::WHITE;
        mesh.vertices.extend([
            Vertex { pos: egui::pos2(0.0, 0.0), uv: egui::pos2(0.0, 0.0), color: white },
            Vertex { pos: egui::pos2(64.0, 0.0), uv: egui::pos2(1.0, 0.0), color: white },
            Vertex { pos: egui::pos2(0.0, 64.0), uv: egui::pos2(0.0, 1.0), color: white },
        ]);
        mesh.indices = vec![0, 1, 2];
        let primitives = vec![ClippedPrimitive {
            clip_rect: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(16.0, 16.0)),
            primitive: egui::epaint::Primitive::Mesh(mesh),
        }];
        let stats = painter.paint(&primitives, 32, 32, Color32::BLACK);
        assert_eq!(stats.triangles, 1);
        assert!(stats.fragments > 0);
        assert!(stats.fragments < 32 * 32, "clipping limited the fill");
        let inside = painter.pixels()[(2 * 32 + 2) * 4];
        assert_eq!(inside, 255, "the triangle is visible inside the clip");
        let outside = painter.pixels()[(24 * 32 + 24) * 4];
        assert_eq!(outside, 0, "nothing painted outside the clip");
    }

    #[test]
    fn a_degenerate_triangle_is_skipped() {
        use egui::epaint::{Mesh, Vertex};
        let mut painter = Painter::new();
        let mut mesh = Mesh::default();
        let p = egui::pos2(4.0, 4.0);
        mesh.vertices.extend([
            Vertex { pos: p, uv: egui::pos2(0.0, 0.0), color: Color32::WHITE },
            Vertex { pos: p, uv: egui::pos2(0.0, 0.0), color: Color32::WHITE },
            Vertex { pos: p, uv: egui::pos2(0.0, 0.0), color: Color32::WHITE },
        ]);
        mesh.indices = vec![0, 1, 2];
        let primitives = vec![ClippedPrimitive {
            clip_rect: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(8.0, 8.0)),
            primitive: egui::epaint::Primitive::Mesh(mesh),
        }];
        let stats = painter.paint(&primitives, 8, 8, Color32::BLACK);
        assert_eq!(stats.triangles, 0);
        assert_eq!(stats.fragments, 0);
    }
}
