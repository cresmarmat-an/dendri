/*!
    Draws what egui painted into a picture without a graphics card, for tests
    that check how Settings looks. It fills each triangle of egui's meshes with
    their colors and textures, blended the way egui's own renderers blend:
    premultiplied colors in gamma space.
*/

use std::collections::HashMap;

use egui::epaint::{ImageDelta, Primitive, Vertex};
use egui::{ClippedPrimitive, ImageData, Rect, TextureId, TexturesDelta};
use image::RgbaImage;

/// A texture egui uploaded, kept as premultiplied gamma-space pixels.
struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Texture {
    /// The texture at `(u, v)` from 0 to 1, blended between its four nearest pixels.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u * self.width as f32 - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (left, top) = (x.floor() as usize, y.floor() as usize);
        let (right, bottom) = (
            (left + 1).min(self.width - 1),
            (top + 1).min(self.height - 1),
        );
        let (across, down) = (x - left as f32, y - top as f32);
        let at = |px: usize, py: usize| self.pixels[py * self.width + px];
        let mut out = [0.0; 4];
        for (channel, value) in out.iter_mut().enumerate() {
            let upper = at(left, top)[channel] * (1.0 - across) + at(right, top)[channel] * across;
            let lower =
                at(left, bottom)[channel] * (1.0 - across) + at(right, bottom)[channel] * across;
            *value = upper * (1.0 - down) + lower * down;
        }
        out
    }
}

/// Keeps egui's textures between frames and draws its meshes into pictures.
#[derive(Default)]
pub struct SoftwareRenderer {
    textures: HashMap<TextureId, Texture>,
}

impl SoftwareRenderer {
    /// Applies new and changed textures, and drops freed ones.
    pub fn update(&mut self, delta: &TexturesDelta) {
        for (id, changes) in &delta.set {
            for change in changes {
                self.set(*id, change);
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    fn set(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(image) = &delta.image;
        let [width, height] = image.resolution();
        let pixels: Vec<[f32; 4]> = image
            .pixels()
            .iter()
            .map(|pixel| pixel.to_array().map(f32::from))
            .collect();
        match delta.pos {
            None => {
                self.textures.insert(
                    id,
                    Texture {
                        width,
                        height,
                        pixels,
                    },
                );
            }
            Some([x, y]) => {
                let Some(texture) = self.textures.get_mut(&id) else {
                    return;
                };
                for row in 0..height {
                    for column in 0..width {
                        let at = (y + row) * texture.width + x + column;
                        if let Some(target) = texture.pixels.get_mut(at) {
                            *target = pixels[row * width + column];
                        }
                    }
                }
            }
        }
    }

    /** Draws `primitives` (in points) onto a `width` by `height` pixel picture
    filled with `background`, at `pixels_per_point`. */
    pub fn render(
        &self,
        primitives: &[ClippedPrimitive],
        pixels_per_point: f32,
        width: u32,
        height: u32,
        background: [u8; 4],
    ) -> RgbaImage {
        let mut canvas: Vec<[f32; 4]> = vec![background.map(f32::from); (width * height) as usize];
        for primitive in primitives {
            let Primitive::Mesh(mesh) = &primitive.primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let clip = scaled(primitive.clip_rect, pixels_per_point).intersect(Rect::from_min_max(
                egui::Pos2::ZERO,
                egui::pos2(width as f32, height as f32),
            ));
            let (triangles, _) = mesh.indices.as_chunks::<3>();
            for triangle in triangles {
                let corners = triangle.map(|index| {
                    let mut vertex = mesh.vertices[index as usize];
                    vertex.pos = (vertex.pos.to_vec2() * pixels_per_point).to_pos2();
                    vertex
                });
                fill(&mut canvas, width, clip, &corners, texture);
            }
        }
        let bytes: Vec<u8> = canvas
            .iter()
            .flat_map(|pixel| pixel.map(|channel| channel.round().clamp(0.0, 255.0) as u8))
            .collect();
        RgbaImage::from_raw(width, height, bytes).unwrap_or_default()
    }
}

fn scaled(rect: Rect, pixels_per_point: f32) -> Rect {
    Rect::from_min_max(
        (rect.min.to_vec2() * pixels_per_point).to_pos2(),
        (rect.max.to_vec2() * pixels_per_point).to_pos2(),
    )
}

/// Fills one triangle, sampling each pixel at its centre, blended over what is there.
fn fill(canvas: &mut [[f32; 4]], width: u32, clip: Rect, corners: &[Vertex; 3], texture: &Texture) {
    let [a, b, c] = corners.map(|vertex| vertex.pos);
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < f32::EPSILON || clip.width() <= 0.0 || clip.height() <= 0.0 {
        return;
    }
    let left = a.x.min(b.x).min(c.x).max(clip.left()).floor() as i64;
    let right = a.x.max(b.x).max(c.x).min(clip.right()).ceil() as i64;
    let top = a.y.min(b.y).min(c.y).max(clip.top()).floor() as i64;
    let bottom = a.y.max(b.y).max(c.y).min(clip.bottom()).ceil() as i64;
    for y in top..bottom {
        for x in left..right {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let weight_a = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
            let weight_b = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
            let weight_c = 1.0 - weight_a - weight_b;
            if weight_a < 0.0 || weight_b < 0.0 || weight_c < 0.0 {
                continue;
            }
            let weights = [weight_a, weight_b, weight_c];
            let mix = |pick: fn(&Vertex) -> f32| {
                corners
                    .iter()
                    .zip(weights)
                    .map(|(vertex, weight)| pick(vertex) * weight)
                    .sum::<f32>()
            };
            let texel = texture.sample(mix(|vertex| vertex.uv.x), mix(|vertex| vertex.uv.y));
            let mut source = [0.0; 4];
            for (channel, value) in source.iter_mut().enumerate() {
                let tint = corners
                    .iter()
                    .zip(weights)
                    .map(|(vertex, weight)| f32::from(vertex.color[channel]) * weight)
                    .sum::<f32>();
                *value = tint * texel[channel] / 255.0;
            }
            let Some(target) = canvas.get_mut((y as u64 * u64::from(width) + x as u64) as usize)
            else {
                continue;
            };
            let keep = 1.0 - source[3] / 255.0;
            for channel in 0..4 {
                target[channel] = source[channel] + target[channel] * keep;
            }
        }
    }
}
