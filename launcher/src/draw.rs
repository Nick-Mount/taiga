//! Draws what egui wants to have drawn without a graphics card, so that the launcher works on any computer, also where the
//! game doesn't, and is the same in tests.

use egui::epaint::{ClippedPrimitive, ImageData, Mesh, Primitive, Vertex};
use egui::{Color32, TextureId, TexturesDelta};
use std::collections::HashMap;

/// The longest side that a texture may have. There's no graphics card with a limit, so it's as long as any window is.
pub const LONGEST: usize = 8192;

/// What's drawn on: a number like 0xRRGGBB for each pixel.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
    /// Nothing shines through it.
    is_opaque: bool,
}

#[derive(Default)]
pub struct Textures(HashMap<TextureId, Texture>);

/// From left to right and top to bottom, without the ends.
#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Textures {
    pub fn set(&mut self, delta: &TexturesDelta) {
        for (id, part) in delta.set.iter().flat_map(|(id, parts)| parts.iter().map(move |part| (id, part))) {
            let ImageData::Color(image) = &part.image;
            let [width, height] = image.resolution();
            match (part.pos, self.0.get_mut(id)) {
                (Some([x, y]), Some(texture)) => {
                    for (row, pixels) in image.pixels().chunks_exact(width).enumerate() {
                        let start = (y + row) * texture.width + x;
                        texture.pixels[start..start + width].copy_from_slice(pixels);
                    }
                    texture.is_opaque = false;
                }
                _ => {
                    let pixels = image.pixels().to_vec();
                    let is_opaque = pixels.iter().all(|color| color.a() == 255);
                    self.0.insert(*id, Texture { width, height, pixels, is_opaque });
                }
            }
        }
    }

    /// Those that are gone, once everything is drawn.
    pub fn free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.0.remove(id);
        }
    }
}

impl Texture {
    fn at(&self, x: i32, y: i32) -> Color32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.pixels[y * self.width + x]
    }

    /// Between the four that are closest. `u` and `v` go from 0 to 1.
    fn sample(&self, u: f32, v: f32) -> Color32 {
        let (x, y) = (u * self.width as f32 - 0.5, v * self.height as f32 - 0.5);
        let (left, top) = ((x + 0.001).floor(), (y + 0.001).floor());
        let (across, down) = (x - left, y - top);
        let (left, top) = (left as i32, top as i32);
        if across < 0.01 && down < 0.01 {
            return self.at(left, top);
        }
        let above = mix(self.at(left, top), self.at(left + 1, top), across);
        mix(above, mix(self.at(left, top + 1), self.at(left + 1, top + 1), across), down)
    }
}

fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let (a, b) = (a.to_array(), b.to_array());
    let [r, g, b, a] =
        std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * part + 0.5) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

/// One color through another, both from 0 to 255.
fn times(a: Color32, b: Color32) -> Color32 {
    if b == Color32::WHITE {
        return a;
    }
    let (a, b) = (a.to_array(), b.to_array());
    let [r, g, b, a] = std::array::from_fn(|i| ((u32::from(a[i]) * u32::from(b[i]) + 127) / 255) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

fn packed(color: Color32) -> u32 {
    let [r, g, b, _] = color.to_array().map(u32::from);
    r << 16 | g << 8 | b
}

fn put(on: &mut u32, color: Color32) {
    let [r, g, b, a] = color.to_array().map(u32::from);
    if a == 255 {
        *on = packed(color);
    } else if color != Color32::TRANSPARENT {
        let under = |shift: u32, over: u32| (over + ((*on >> shift & 255) * (255 - a) + 127) / 255).min(255) << shift;
        *on = under(16, r) | under(8, g) | under(0, b);
    }
}

/// The pixels whose middle is between these.
fn span(from: f32, to: f32, least: usize, most: usize) -> (usize, usize) {
    let edge = |at: f32| ((at - 0.5).ceil().max(0.0) as usize).clamp(least, most.max(least));
    (edge(from), edge(to))
}

impl Canvas<'_> {
    pub fn draw(&mut self, all: &[ClippedPrimitive], scale: f32, textures: &Textures) {
        for ClippedPrimitive { clip_rect, primitive } in all {
            let Primitive::Mesh(mesh) = primitive else { continue };
            let Some(texture) = textures.0.get(&mesh.texture_id) else { continue };
            let edge = |at: f32, most: usize| ((at * scale).round().max(0.0) as usize).min(most);
            let clip = Area {
                left: edge(clip_rect.min.x, self.width),
                top: edge(clip_rect.min.y, self.height),
                right: edge(clip_rect.max.x, self.width),
                bottom: edge(clip_rect.max.y, self.height),
            };
            if clip.left < clip.right && clip.top < clip.bottom {
                self.mesh(mesh, scale, texture, clip);
            }
        }
    }

    fn mesh(&mut self, mesh: &Mesh, scale: f32, texture: &Texture, clip: Area) {
        let vertex = |i: u32| {
            let mut vertex = mesh.vertices[i as usize];
            vertex.pos = (vertex.pos.to_vec2() * scale).to_pos2();
            vertex
        };
        let mut left = &mesh.indices[..];
        while let [a, b, c, rest @ ..] = left {
            // Most of it is rectangles, like letters and pictures, and those are quicker to draw.
            if let [d, e, f, after @ ..] = rest
                && (d, e) == (c, b)
                && let corners = [a, b, c, f].map(|i| vertex(*i))
                && is_rectangle(&corners)
            {
                self.rectangle(&corners, texture, clip);
                left = after;
                continue;
            }
            self.triangle([a, b, c].map(|i| vertex(*i)), texture, clip);
            left = rest;
        }
    }

    fn rectangle(&mut self, [a, b, c, _]: &[Vertex; 4], texture: &Texture, clip: Area) {
        let (left, right) = span(a.pos.x, b.pos.x, clip.left, clip.right);
        let (top, bottom) = span(a.pos.y, c.pos.y, clip.top, clip.bottom);
        let is_plain = a.uv == b.uv && a.uv == c.uv;
        let plain = times(texture.sample(a.uv.x, a.uv.y), a.color);
        let whole = copies(&[*a, *b, *c], texture, left, top, right, bottom);
        for y in top..bottom {
            let row = &mut self.pixels[y * self.width + left..y * self.width + right];
            if let Some([from_x, from_y]) = whole {
                let start = (from_y + y - top) * texture.width + from_x;
                let from = &texture.pixels[start..start + right - left];
                if texture.is_opaque && a.color == Color32::WHITE {
                    // Most of the window is this, so it has to be quick.
                    row.iter_mut().zip(from).for_each(|(on, color)| *on = packed(*color));
                } else {
                    row.iter_mut().zip(from).for_each(|(on, color)| put(on, times(*color, a.color)));
                }
                continue;
            }
            if is_plain {
                row.iter_mut().for_each(|on| put(on, plain));
                continue;
            }
            let v = a.uv.y + (c.uv.y - a.uv.y) * (y as f32 + 0.5 - a.pos.y) / (c.pos.y - a.pos.y);
            for (x, on) in row.iter_mut().enumerate() {
                let along = ((left + x) as f32 + 0.5 - a.pos.x) / (b.pos.x - a.pos.x);
                put(on, times(texture.sample(a.uv.x + (b.uv.x - a.uv.x) * along, v), a.color));
            }
        }
    }

    fn triangle(&mut self, [a, mut b, mut c]: [Vertex; 3], texture: &Texture, clip: Area) {
        let cross = |a: egui::Pos2, b: egui::Pos2, p: egui::Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        let mut size = cross(a.pos, b.pos, c.pos);
        if size < 0.0 {
            std::mem::swap(&mut b, &mut c);
            size = -size;
        }
        if size.is_nan() || size < 1e-6 {
            return;
        }
        let all = [a, b, c];
        let least = |of: fn(&Vertex) -> f32| all.iter().map(of).fold(f32::INFINITY, f32::min);
        let most = |of: fn(&Vertex) -> f32| all.iter().map(of).fold(f32::NEG_INFINITY, f32::max);
        // One more at the end, as an edge can be right in the middle of a pixel.
        let (left, right) = span(least(|v| v.pos.x), most(|v| v.pos.x) + 1.0, clip.left, clip.right);
        let (top, bottom) = span(least(|v| v.pos.y), most(|v| v.pos.y) + 1.0, clip.top, clip.bottom);
        // What's right on an edge belongs to only one of the two triangles there.
        let is_in = |part: f32, from: egui::Pos2, to: egui::Pos2| {
            part > 0.0 || part == 0.0 && (to.y < from.y || to.y == from.y && to.x > from.x)
        };
        let is_plain = a.uv == b.uv && a.uv == c.uv;
        let plain = texture.sample(a.uv.x, a.uv.y);
        let colors = all.map(|v| v.color.to_array().map(f32::from));
        for y in top..bottom {
            for x in left..right {
                let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                let parts = [cross(b.pos, c.pos, p), cross(c.pos, a.pos, p), cross(a.pos, b.pos, p)];
                if !(is_in(parts[0], b.pos, c.pos) && is_in(parts[1], c.pos, a.pos) && is_in(parts[2], a.pos, b.pos)) {
                    continue;
                }
                let parts = parts.map(|part| part / size);
                let sum = |of: &dyn Fn(usize) -> f32| (0..3).map(|i| parts[i] * of(i)).sum::<f32>();
                let [r, g, blue, alpha] = std::array::from_fn(|i| (sum(&|corner| colors[corner][i]) + 0.5) as u8);
                let color = Color32::from_rgba_premultiplied(r, g, blue, alpha);
                let texel = if is_plain { plain } else { texture.sample(sum(&|i| all[i].uv.x), sum(&|i| all[i].uv.y)) };
                put(&mut self.pixels[y * self.width + x], times(texel, color));
            }
        }
    }
}

/// Where in the texture the left top pixel comes from, if each pixel is just the next one of the texture, as with pictures and
/// letters. That's much quicker than looking between them.
fn copies(
    [a, b, c]: &[Vertex; 3],
    texture: &Texture,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> Option<[usize; 2]> {
    let start = |from: f32, to: f32, u: f32, v: f32, side: usize, first: usize, count: usize| {
        let scale = side as f32;
        // Something as big as the window can be off by a part of a pixel, where one more or less doesn't show.
        let slack = if count > 64 { 0.6 } else { 0.02 };
        let at = u * scale + first as f32 - from;
        let is_as_big = ((v - u) * scale - (to - from)).abs() < slack;
        let start = at.round().max(0.0) as usize;
        (is_as_big && (at - at.round()).abs() < slack && start + count <= side).then_some(start)
    };
    let across = start(a.pos.x, b.pos.x, a.uv.x, b.uv.x, texture.width, left, right.saturating_sub(left))?;
    let down = start(a.pos.y, c.pos.y, a.uv.y, c.uv.y, texture.height, top, bottom.saturating_sub(top))?;
    Some([across, down])
}

/// Whether these are the left top, right top, left bottom and right bottom of one, all in one color.
fn is_rectangle([a, b, c, d]: &[Vertex; 4]) -> bool {
    let is_straight = a.pos.y == b.pos.y && c.pos.y == d.pos.y && a.pos.x == c.pos.x && b.pos.x == d.pos.x;
    let is_flat = a.uv.y == b.uv.y && c.uv.y == d.uv.y && a.uv.x == c.uv.x && b.uv.x == d.uv.x;
    let is_one_color = a.color == b.color && a.color == c.color && a.color == d.color;
    is_straight && is_flat && is_one_color && a.pos.x < b.pos.x && a.pos.y < c.pos.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, pos2};

    const HALF: Color32 = Color32::from_rgba_premultiplied(100, 0, 0, 128);

    fn corner(pos: Pos2, color: Color32) -> Vertex {
        Vertex { pos, uv: Pos2::ZERO, color }
    }

    /// 8 by 8, with these triangles on it.
    fn drawn(vertices: Vec<Vertex>, indices: Vec<u32>) -> Vec<u32> {
        let mut pixels = vec![0; 64];
        let texture = Texture { width: 1, height: 1, pixels: vec![Color32::WHITE], is_opaque: true };
        let clip = Area { left: 0, top: 0, right: 8, bottom: 8 };
        let mesh = Mesh { indices, vertices, texture_id: TextureId::default() };
        Canvas { pixels: &mut pixels, width: 8, height: 8 }.mesh(&mesh, 1.0, &texture, clip);
        pixels
    }

    #[test]
    fn triangles_next_to_each_other_have_no_seam() {
        let corners = [pos2(1.0, 1.0), pos2(7.0, 1.0), pos2(1.0, 7.0), pos2(7.0, 7.0)].map(|p| corner(p, HALF));
        let whole = drawn(corners.to_vec(), vec![0, 1, 2, 2, 1, 3]);
        assert_eq!(whole.iter().filter(|&&on| on == 100 << 16).count(), 36);
        // The other way around isn't taken for a rectangle, but looks the same.
        assert_eq!(drawn(corners.to_vec(), vec![0, 1, 2, 1, 2, 3]), whole);
    }

    #[test]
    fn a_part_of_a_picture_is_copied_as_it_is() {
        let pixels: Vec<_> = (0..64).map(|i| Color32::from_rgb(i, 2 * i, 0)).collect();
        let texture = Texture { width: 8, height: 8, pixels, is_opaque: true };
        let corner =
            |x: f32, y: f32| Vertex { pos: pos2(x + 1.0, y + 2.0), uv: pos2(x / 8.0, y / 8.0), color: Color32::WHITE };
        let vertices = vec![corner(2.0, 1.0), corner(5.0, 1.0), corner(2.0, 4.0), corner(5.0, 4.0)];
        assert_eq!(copies(&[vertices[0], vertices[1], vertices[2]], &texture, 4, 3, 6, 6), Some([3, 1]));
        let mut drawn = vec![0; 64];
        let mesh = Mesh { indices: vec![0, 1, 2, 2, 1, 3], vertices, texture_id: TextureId::default() };
        let clip = Area { left: 4, top: 0, right: 8, bottom: 8 };
        Canvas { pixels: &mut drawn, width: 8, height: 8 }.mesh(&mesh, 1.0, &texture, clip);
        // The pixel at 4, 3 is the one at 3, 1 of the picture.
        assert_eq!(drawn[3 * 8 + 4], 11 << 16 | 22 << 8);
        assert_eq!(drawn.iter().filter(|&&on| on != 0).count(), 2 * 3);
    }

    #[test]
    fn colors_go_over_into_each_other() {
        let (black, white) = (Color32::BLACK, Color32::WHITE);
        let corners = [(0.0, 0.0, black), (8.0, 0.0, black), (0.0, 8.0, white), (8.0, 8.0, white)];
        let pixels = drawn(corners.map(|(x, y, color)| corner(pos2(x, y), color)).to_vec(), vec![0, 1, 2, 2, 1, 3]);
        let column: Vec<_> = pixels.iter().step_by(8).map(|on| on & 255).collect();
        assert!(column.is_sorted() && column[0] < 20 && column[7] > 235, "{column:?}");
        assert!(pixels[..8].iter().all(|on| *on == pixels[0]));
    }
}
