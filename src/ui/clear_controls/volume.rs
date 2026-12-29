//! The approved Z geometry on the real volume rail. Only the active pointer
//! gesture can own a tile. Raw keyboard, accessibility and wheel handling stay
//! with Slider, including the unshifted 8 pt inset at both ends.
use super::{Requests, collecting, key, material, optics, update_texture};
use crate::ui::theme::{self, Palette};
use egui::{
    Color32, ColorImage, Context, Id, LayerId, Pos2, Rect, Response, Shape, TextureHandle, Ui, Vec2,
    epaint::ClippedShape, layers::ShapeIdx, pos2, vec2,
};

#[derive(Clone, Copy)]
struct Lift {
    owner: Id,
    scale: f32,
    pass: u64,
    changed: f64,
    from: f32,
    target: f32,
}

pub(crate) fn cancel(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Lift>(key()));
}

/// One lens law at two sizes. Bend and clamp scale with the capsule, so neither can fold.
#[derive(PartialEq)]
pub(crate) struct Geometry {
    /// Half size of the held capsule in points.
    half: Vec2,
    bend: f32,
    /// Closest approach of its centre to either end of the row.
    inset: f32,
    /// Space around the row that the capsule may use.
    overhang: Vec2,
    tile: Vec2,
    thumb: std::ops::RangeInclusive<f32>,
    min_width: f32,
    /// Rail shapes painted before the thumb.
    rails: std::ops::RangeInclusive<usize>,
}

/// Full size is 26 x 22 pt, overhang 1.5 pt.
pub(crate) static SLIDER: Geometry = Geometry {
    half: vec2(13.0, 11.0),
    bend: 3.3,
    inset: 11.5,
    overhang: vec2(2.0, 0.0),
    tile: vec2(32.0, 26.0),
    thumb: 8.0..=9.0,
    min_width: 60.0,
    rails: 2..=3,
};

/// The same capsule for the 20 pt thumb of a 44 x 24 pt switch.
pub(crate) static SWITCH: Geometry = Geometry {
    half: vec2(16.0, 13.5),
    bend: 4.05,
    inset: 14.5,
    overhang: vec2(2.0, 3.0),
    tile: vec2(38.0, 32.0),
    thumb: 10.0..=10.0,
    min_width: 44.0,
    rails: 1..=1,
};

#[derive(Clone, Copy)]
pub(super) struct Request {
    first: ShapeIdx,
    end: ShapeIdx,
    row: Rect,
    geometry: &'static Geometry,
    lift: f32,
}

/// `row` is the part of the control that the capsule travels on.
pub(crate) fn record(
    ui: &Ui,
    p: &Palette,
    response: &Response,
    row: Rect,
    geometry: &'static Geometry,
    first: ShapeIdx,
    holding: bool,
) {
    let ctx = ui.ctx();
    if *geometry == SWITCH {
        super::note_press(ui, response);
    }
    let mut active = ctx.data(|d| d.get_temp::<Lift>(key())).filter(|s| s.owner == response.id);
    if !holding && active.is_none() {
        return;
    }
    let scale = ctx.pixels_per_point();
    let pass = ctx.cumulative_pass_nr();
    let (now, pressed, mut released, down, focused) = ui.input(|i| {
        (i.time, i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.primary_down(), i.focused)
    });
    // A switch lets go when the pointer slides off it. The click is lost then too, and
    // coming back does not start another lift. A slider keeps its drag instead.
    released |= down && *geometry == SWITCH;
    // Reserve the full sweep, not just today's thumb position. Losing the
    // guard leaves the same ordinary drag intact until a fresh pointer down.
    let sweep = row.expand2(vec2(1.5 + 0.5 / scale, geometry.overhang.y));
    if !p.glass
        || p.high_contrast
        || !response.enabled()
        || !focused
        || !now.is_finite()
        || ui.style().animation_time <= 0.0
        || ui.opacity() != 1.0
        || !collecting(ui)
        || scale < 1.0
        || !row.is_finite()
        || row.width() < geometry.min_width
        || !ui.clip_rect().contains_rect(sweep)
        || !ctx.viewport_rect().contains_rect(sweep)
        || ctx.layer_transform_to_global(ui.layer_id()).is_some()
        || active.is_some_and(|s| s.scale != scale || pass > s.pass + 1 || (s.target == 1.0 && !holding && !released))
    {
        if active.is_some() {
            cancel(ctx);
        }
        return;
    }
    if holding && pressed && active.is_none() {
        active = Some(Lift { owner: response.id, scale, pass, changed: now, from: 0.0, target: 1.0 });
    }
    let Some(mut s) = active else { return };
    let mut lift = optics::volume_lift(s.from, s.target, (now - s.changed).max(0.0) as f32);
    // Only a new press raises a switch lens that has begun to settle.
    let settling = *geometry == SWITCH && s.target == 0.0 && !pressed;
    let target = if holding && !settling { 1.0 } else { 0.0 };
    if s.target != target {
        s.changed = now;
        s.from = lift;
        s.target = target;
    }
    if (lift - target).abs() <= 0.00001 {
        lift = target;
    } else {
        ctx.request_repaint();
    }
    if lift == 0.0 && target == 0.0 {
        cancel(ctx);
        return;
    }
    s.pass = pass;
    ctx.data_mut(|d| d.insert_temp(key(), s));
    if lift > 0.0 {
        // The rail uses track/fill plus a meter or balance tick. Keep their original
        // slots and reserve right-hand clips before focus and foreground ink.
        let end = ctx.graphics_mut(|g| g.entry(ui.layer_id()).next_idx());
        for _ in 0..3 {
            ui.painter().add(Shape::Noop);
        }
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Requests>(key()).volume = Some(Request { first, end, row, geometry, lift })
        });
    }
}

#[derive(Clone, PartialEq)]
struct Scene {
    source: material::Material,
    rails: Vec<ClippedShape>,
    bounds: Rect,
    center: Pos2,
    radius: f32,
    dark: bool,
    thumb: Color32,
    shadow: Color32,
    border: Color32,
    scale: f32,
    lift: f32,
    geometry: &'static Geometry,
}

#[derive(Clone)]
struct Cached {
    scene: Scene,
    texture: TextureHandle,
}

type Cache = Option<Cached>;

pub(super) fn reset(ctx: &Context) {
    ctx.data_mut(|d| {
        d.remove::<Lift>(key());
        d.remove::<Cache>(key());
    });
}

pub(super) fn finish(ctx: &Context, p: &Palette, request: Option<Request>, remaining: usize) {
    let Some(request) = request else {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.remove::<Cache>(key());
            if d.get_temp::<Lift>(key()).is_some_and(|s| s.pass != pass) {
                d.remove::<Lift>(key());
            }
        });
        return;
    };
    let Some(scene) = request.scene(ctx, p, remaining) else {
        reset(ctx);
        return;
    };
    let old = ctx.data_mut(|d| d.remove_temp::<Cache>(key())).flatten();
    let texture = match old {
        Some(entry) if entry.scene == scene => entry.texture,
        old => update_texture(ctx, "Z volume lens", old.map(|e| e.texture), scene.render()),
    };
    request.paint(ctx, &scene, texture.id());
    ctx.data_mut(|d| d.insert_temp(key(), Some(Cached { scene, texture })));
}

impl Request {
    pub(super) fn tile_pixels(self, scale: f32) -> [usize; 2] {
        tile_pixels(self.geometry.tile, scale)
    }

    fn scene(self, ctx: &Context, p: &Palette, remaining: usize) -> Option<Scene> {
        let scale = ctx.pixels_per_point();
        let max_side = ctx.input(|i| i.max_texture_side);
        let n = self.end.0.checked_sub(self.first.0)?;
        let rails = &self.geometry.rails;
        if !(rails.start() + 2..=rails.end() + 3).contains(&n) {
            return None;
        }
        ctx.graphics(|g| {
            let layer = g.get(LayerId::background())?;
            let mut slots = layer.all_entries().skip(self.first.0);
            let shapes: Vec<_> = slots.by_ref().take(n).cloned().collect();
            if slots.take(3).filter(|s| matches!(s.shape, Shape::Noop)).count() != 3 {
                return None;
            }
            let count = shapes
                .iter()
                .enumerate()
                .take_while(|(i, s)| match &s.shape {
                    Shape::Rect(r) => r.brush.is_none() && r.angle == 0.0,
                    Shape::LineSegment { points, .. } => *i == 2 && points[0].x == points[1].x,
                    _ => false,
                })
                .count();
            if !rails.contains(&count) {
                return None;
            }
            let (rails, circles) = shapes.split_at(count);
            let [shadow, thumb, ..] = circles else { return None };
            let (Shape::Circle(shadow), Shape::Circle(thumb)) = (&shadow.shape, &thumb.shape) else { return None };
            if !thumb.center.is_finite()
                || !self.row.contains(thumb.center)
                || !self.geometry.thumb.contains(&thumb.radius)
                || !thumb.fill.is_opaque()
                || circles.len() != if p.dark { 2 } else { 3 }
                || circles.iter().any(|c| !matches!(c.shape, Shape::Circle(_)))
            {
                return None;
            }
            // Clamp only the outline.
            let inset = self.geometry.inset;
            let x = thumb.center.x.clamp(self.row.left() + inset, self.row.right() - inset);
            let center = thumb.center + vec2((x - thumb.center.x) * self.lift, 0.0);
            let origin = ((center - self.geometry.tile * 0.5) * scale).floor() / scale;
            let [w, h] = self.tile_pixels(scale);
            let bounds = Rect::from_min_size(origin, vec2(w as f32, h as f32) / scale);
            if w == 0 || h == 0 || w.max(h) > max_side || w.checked_mul(h)? > remaining {
                return None;
            }
            let clip = bounds.intersect(rails[0].clip_rect);
            let source =
                material::Material::collect(layer.all_entries().take(self.first.0), bounds, clip, scale, true)?;
            Some(Scene {
                source,
                rails: rails.to_vec(),
                bounds,
                center,
                radius: thumb.radius,
                dark: p.dark,
                thumb: thumb.fill,
                shadow: shadow.fill,
                border: p.border,
                scale,
                lift: self.lift,
                geometry: self.geometry,
            })
        })
    }

    fn paint(self, ctx: &Context, scene: &Scene, texture: egui::TextureId) {
        let bounds = scene.bounds;
        ctx.graphics_mut(|g| {
            let layer = g.entry(LayerId::background());
            // Pixel-aligned scissor. Exactly one copy of the meter contributes
            // inside the tile, with the unmodified egui vectors on either side.
            for (i, s) in scene.rails.iter().enumerate() {
                let mut left = s.clip_rect;
                left.max.x = left.max.x.min(bounds.left());
                let mut right = s.clip_rect;
                right.min.x = right.min.x.max(bounds.right());
                layer.set(ShapeIdx(self.first.0 + i), left, s.shape.clone());
                layer.set(ShapeIdx(self.end.0 + i), right, s.shape.clone());
            }
            let index = self.first.0 + scene.rails.len();
            let clip = scene.rails[0].clip_rect.intersect(self.row.expand2(self.geometry.overhang));
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            layer.set(ShapeIdx(index), clip, Shape::image(texture, bounds, uv, Color32::WHITE));
            for i in index + 1..self.end.0 {
                layer.set(ShapeIdx(i), clip, Shape::Noop);
            }
        });
    }
}

/// Always include the alignment fringe. Crossing a pixel boundary should
/// update the same GL storage, even on the very first fractional drag.
pub(super) fn tile_pixels(tile: Vec2, scale: f32) -> [usize; 2] {
    [tile.x, tile.y].map(|v| (v * scale).ceil() as usize + 1)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let (a, b) = (a.to_array().map(f32::from), b.to_array().map(f32::from));
    let [r, g, b, alpha] = std::array::from_fn(|i| (a[i] + t * (b[i] - a[i])).round() as u8);
    Color32::from_rgba_premultiplied(r, g, b, alpha)
}

impl Scene {
    fn render(&self) -> ColorImage {
        let source = self.source.raster();
        let scale = self.scale;
        let t = self.lift;
        let rail = material::rail(&self.rails, self.bounds.min, scale, source.size);
        let mut result = rail.clone();
        let matte = theme::palette(self.dark, false, Default::default(), false).base;
        let stock = Vec2::splat(self.radius);
        let half = stock + (self.geometry.half - stock) * t;
        let radius = half.y;
        let h = half.x - radius;
        let capsule = |p: Vec2| p - vec2(p.x.clamp(-h, h), 0.0);
        let outline = |v: Vec2, radius: f32| {
            let len = v.length();
            if t >= 1.0 || len < 0.000001 {
                return len - radius;
            }
            // Start on egui's polygon, ending on the analytic cap.
            let angle = v.y.atan2(v.x).rem_euclid(std::f32::consts::TAU / 32.0) - std::f32::consts::PI / 32.0;
            egui::lerp((len * angle.cos() - radius * 0.995_184_7)..=(len - radius), t)
        };
        let cover = |d: f32| (0.5 - d * scale).clamp(0.0, 1.0);
        let tint = mix(self.thumb, Color32::from_white_alpha(if self.dark { 31 } else { 56 }), t);
        let border = mix(self.border, Color32::from_black_alpha(56), t);
        let inset = (t / 0.08).min(1.0);
        let inset = inset * inset * (3.0 - 2.0 * inset);
        for (i, px) in result.pixels.iter_mut().enumerate() {
            let xy = vec2((i % rail.width()) as f32, (i / rail.width()) as f32);
            let local = self.bounds.min + (xy + Vec2::splat(0.5)) / scale - self.center;
            let v = capsule(local);
            let dist = outline(v, radius);
            if dist > 3.0 {
                continue;
            }
            let shadow = outline(capsule(local - vec2(0.0, 1.0)), radius + (0.5 - t).max(0.0));
            let base = px.blend(self.shadow.gamma_multiply((1.0 - 0.28 * t) * cover(shadow)));
            *px = base;
            if cover(dist) > 0.0 {
                // Inverse Z map. Bend peaks at 3.3 pt on a slider. Minimum normal stretch
                // 1 - 2.25 * bend / radius = 0.325 at both sizes. No folds or centre division.
                let r = (v.length() / radius).clamp(0.0, 1.0);
                let uv = xy - v * ((6.75 * self.geometry.bend * t / radius) * r * (1.0 - r) * scale);
                let under = optics::overlay(source.pixels[i], optics::sample(&source, uv), matte);
                let [red, green, blue, a] = optics::sample(&rail, uv).map(|v| v.round() as u8);
                let bent = Color32::from_rgba_premultiplied(red, green, blue, a);
                let mut face = under.blend(bent).blend(tint);
                // Soft neutral depth, lit from the upper left like the buttons.
                // It fades in from the centre, with no bright edge line or gloss band.
                let depth = -(0.6 * v.x + 0.8 * v.y) / radius * r * t;
                face = face.blend(if depth > 0.0 {
                    Color32::from_white_alpha((14.0 * depth).round() as u8)
                } else {
                    Color32::from_black_alpha((-30.0 * depth).round() as u8)
                });
                if !self.dark {
                    let edge = 1.0 - cover(dist + 1.0);
                    face = face.blend(border.gamma_multiply(inset * edge));
                }
                *px = mix(base, face, cover(dist));
            }
            if !self.dark && inset < 1.0 {
                let outer = cover((dist - 0.5).abs() - 0.5);
                *px = px.blend(self.border.gamma_multiply((1.0 - inset) * outer));
            }
        }
        result
    }
}
