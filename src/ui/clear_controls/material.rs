//! Repaint a small, explicit material layer into memory. Never read a window.
use egui::{Color32, ColorImage, Rect, Shape, epaint::ClippedShape};
use std::ops::Range;

#[derive(Clone, PartialEq)]
pub(super) struct Material {
    base: Color32,
    layers: Vec<ClippedShape>,
    size: [usize; 2],
    valid: [Range<usize>; 2],
    scale: f32,
}

impl Material {
    pub(super) fn collect<'a>(
        shapes: impl Iterator<Item = &'a ClippedShape>,
        bounds: Rect,
        coverage: Rect,
        scale: f32,
        thumbs: bool,
    ) -> Option<Self> {
        let size = [bounds.width(), bounds.height()].map(|v| (v * scale).round() as usize);
        let local = coverage.translate(-bounds.min.to_vec2());
        // Match the rasterizer's pixel scissor, but test base coverage in points.
        let valid = [local.x_range(), local.y_range()]
            .map(|r| (r.min * scale).round() as usize..(r.max * scale).round() as usize);
        if valid.iter().any(Range::is_empty) {
            return None;
        }
        let mut base = Color32::TRANSPARENT;
        let mut layers = Vec::new();
        for ClippedShape { clip_rect, shape } in shapes {
            // Only app-drawn vector materials. No glyphs, image brushes, textures,
            // callbacks, nested groups or even a font atlas in the rasterizer.
            match shape {
                Shape::Rect(r) if r.brush.is_none() && r.angle == 0.0 => {
                    let radius = r.corner_radius;
                    let safe_inset = f32::from(radius.nw.max(radius.ne).max(radius.sw).max(radius.se))
                        + r.stroke.width
                        + r.blur_width;
                    // Resolve uniform layers once. A card's interior is normally
                    // the entire scene under a button, including on translucent Classic.
                    if (layers.is_empty() || r.fill.is_opaque())
                        && clip_rect.contains_rect(coverage)
                        && r.rect.shrink(safe_inset).contains_rect(coverage)
                    {
                        base = base.blend(r.fill);
                        layers.clear();
                        continue;
                    }
                }
                Shape::LineSegment { .. } => {}
                Shape::Circle(_) if thumbs => {}
                _ => continue,
            }
            let clip = clip_rect.intersect(coverage);
            if !clip.is_positive() || !shape.visual_bounding_rect().expand(1.0 / scale).intersects(clip) {
                continue;
            }
            if layers.len() >= 256 {
                return None;
            }
            let mut shape = shape.clone();
            shape.translate(-bounds.min.to_vec2());
            layers.push(ClippedShape { clip_rect: clip.translate(-bounds.min.to_vec2()), shape });
        }
        (base.a() > 0).then_some(Self { base, layers, size, valid, scale })
    }

    pub(super) fn raster(&self) -> ColorImage {
        let mut tile = ColorImage::filled(self.size, self.base);
        if self.layers.is_empty() {
            return tile;
        }
        paint(&mut tile, self.layers.clone(), egui::Pos2::ZERO, self.scale);
        // Extend the fully composited edge before blur. Copy columns first so
        // corners inherit the nearest valid sample on both axes.
        let [x, y] = &self.valid;
        let [w, h] = self.size;
        if x.start != 0 || x.end != w {
            for row in tile.pixels.chunks_exact_mut(w) {
                let (left, right) = (row[x.start], row[x.end - 1]);
                row[..x.start].fill(left);
                row[x.end..].fill(right);
            }
        }
        for row in (0..y.start).chain(y.end..h) {
            let start = row.clamp(y.start, y.end - 1) * w;
            tile.pixels.copy_within(start..start + w, row * w);
        }
        tile
    }
}

/// Tessellate stock meter rectangles at their original location. Translating
/// before snapping can pick the wrong column at a fractional-DPI pixel tie.
pub(super) fn rail(rails: &[ClippedShape], origin: egui::Pos2, scale: f32, size: [usize; 2]) -> ColorImage {
    let mut tile = ColorImage::filled(size, Color32::TRANSPARENT);
    paint(&mut tile, rails.to_vec(), origin, scale);
    tile
}

fn paint(tile: &mut ColorImage, layers: Vec<ClippedShape>, origin: egui::Pos2, scale: f32) {
    use egui::epaint::{Primitive, Tessellator};
    let mut painter = Tessellator::new(scale, Default::default(), [1, 1], vec![]);
    for batch in painter.tessellate_shapes(layers) {
        let Primitive::Mesh(mesh) = batch.primitive else {
            continue;
        };
        let clip = Rect::from_min_max((batch.clip_rect.min * scale).round(), (batch.clip_rect.max * scale).round())
            .translate(-(origin.to_vec2() * scale).round());
        for tri in mesh.indices.as_chunks::<3>().0 {
            let vertices = tri.map(|i| {
                let mut vertex = mesh.vertices[i as usize];
                vertex.pos -= origin.to_vec2();
                vertex
            });
            triangle(tile, vertices, clip, scale);
        }
    }
}

// Rasterize egui's clipped triangles in gamma space. Snap to 1/256 pixel and
// give each shared edge exactly one owner so translucent layers never double.
fn triangle(tile: &mut ColorImage, vertices: [egui::epaint::Vertex; 3], clip: Rect, scale: f32) {
    let mut points = vertices.map(|v| (v.pos * (scale * 256.0)).round() / 256.0);
    let bounds = Rect::from_points(&points).intersect(clip);
    if !bounds.is_positive() {
        return;
    }
    let mut colors = vertices.map(|v| v.color.to_array().map(f32::from));
    let cross = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| {
        let (u, v) = (b - a, c - a);
        f64::from(u.x) * f64::from(v.y) - f64::from(u.y) * f64::from(v.x)
    };
    let area = cross(points[0], points[1], points[2]);
    if area == 0.0 {
        return;
    }
    if area < 0.0 {
        points.swap(1, 2);
        colors.swap(1, 2);
    }
    let [a, b, c] = points;
    let edges = [(b, c), (c, a), (a, b)];
    let owns = edges.map(|(p, q)| q.y < p.y || (q.y == p.y && q.x > p.x));
    for y in bounds.min.y.floor() as usize..(bounds.max.y.ceil() as usize).min(tile.height()) {
        // Only visit the span between the edges. A whole pixel of slack keeps the exact test below in charge.
        let (mut from, mut to) = (f64::from(bounds.min.x), f64::from(bounds.max.x));
        for (u, v) in edges {
            let slope = f64::from(v.y) - f64::from(u.y);
            if slope != 0.0 {
                let along = (f64::from(y as f32 + 0.5) - f64::from(u.y)) / slope;
                let x = f64::from(u.x) + along * (f64::from(v.x) - f64::from(u.x));
                if slope > 0.0 { to = to.min(x + 1.0) } else { from = from.max(x - 1.0) }
            }
        }
        if from >= to {
            continue;
        }
        for x in from.floor() as usize..(to.ceil() as usize).min(tile.width()) {
            let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
            let d = edges.map(|(u, v)| cross(u, v, p));
            if (0..3).any(|i| d[i] < 0.0 || (d[i] == 0.0 && !owns[i])) {
                continue;
            }
            let w = d.map(|v| (v / area.abs()) as f32);
            let [r, g, b, a] =
                std::array::from_fn(|i| (w[0] * colors[0][i] + w[1] * colors[1][i] + w[2] * colors[2][i] + 0.5) as u8);
            tile[(x, y)] = tile[(x, y)].blend(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Stroke, TextureId, pos2, vec2};

    fn cell() -> Rect {
        Rect::from_min_size(pos2(56.0, 32.0), vec2(80.0, 40.0))
    }

    #[test]
    fn material_composites_earlier_clipped_primitives_once_at_each_scale() {
        let rect = cell();
        let whole = rect.expand(10.0);
        let clipped = Rect::from_min_max(rect.min, rect.center());
        let base = Color32::from_rgba_premultiplied(6, 6, 8, 96);
        let card = Color32::from_white_alpha(14);
        let paint = Color32::from_white_alpha(60);
        let shapes = [
            ClippedShape { clip_rect: whole, shape: Shape::rect_filled(whole, 0, base) },
            ClippedShape { clip_rect: whole, shape: Shape::rect_filled(whole, 4, card) },
            ClippedShape { clip_rect: clipped, shape: Shape::rect_filled(whole, 0, paint) },
            ClippedShape { clip_rect: whole, shape: Shape::circle_filled(rect.center(), 5.0, Color32::RED) },
            ClippedShape {
                clip_rect: whole,
                shape: Shape::line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(2.0, Color32::BLUE)),
            },
        ];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let src = Material::collect(shapes.iter(), rect, rect, scale, true).unwrap().raster();
            let [w, h] = src.size;
            assert_eq!([w, h], [(80.0 * scale) as usize, (40.0 * scale) as usize]);
            for y in 0..h {
                for x in 0..w {
                    if x < w / 3 && y < h / 2 {
                        assert_eq!(src[(x, y)], base.blend(card).blend(paint), "scale {scale} ({x},{y})");
                    } else if x > w * 2 / 3 && y > h / 2 {
                        assert_eq!(src[(x, y)], base.blend(card));
                    }
                }
            }
            assert!(src.pixels.contains(&Color32::RED));
            assert!(src.pixels.contains(&Color32::BLUE));
        }
    }

    #[test]
    fn never_admit_images_callbacks_or_a_missing_underlay() {
        let rect = cell();
        let bad = [
            Shape::image(TextureId::User(77), rect, Rect::EVERYTHING, Color32::WHITE),
            Shape::Callback(egui::PaintCallback { rect, callback: std::sync::Arc::new(()) }),
            Shape::Noop,
        ]
        .map(|shape| ClippedShape { clip_rect: rect, shape });
        assert!(Material::collect(bad.iter(), rect, rect, 1.0, true).is_none());
        let base = ClippedShape { clip_rect: rect, shape: Shape::rect_filled(rect.expand(1.0), 0, Color32::GREEN) };
        let image = Material::collect(std::iter::once(&base).chain(&bad), rect, rect, 1.0, true).unwrap().raster();
        assert!(image.pixels.iter().all(|p| *p == Color32::GREEN));
    }
}
