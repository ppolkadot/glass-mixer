//! Refraction in the app's own controls, for both styles while Windows glass is active.
//!
//! Controls record their stock frame during layout. At the end of the frame a bounded CPU pass
//! replaces those frames with tiles that bend what the app itself drew below them. Wherever the
//! pass cannot run, the stock frame stays.

mod material;
pub mod optics;
pub(super) mod volume;

use super::{
    GlassStatus,
    theme::{Material, Palette},
};
use crate::settings::{Settings, Style};
use egui::{
    Button, Color32, Context, CornerRadius, Id, LayerId, Order, Rect, Response, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, layers::ShapeIdx, pos2,
};
pub(super) use optics::Finish;
use optics::{Lens, Panel};
use std::{collections::HashMap, sync::Arc};

pub fn eligible(settings: &Settings, p: &Palette, glass: GlassStatus, glow: bool) -> bool {
    settings.beta_refraction
        && matches!(
            (settings.style, p.material),
            (Style::Classic, Material::Classic) | (Style::LiquidGlass, Material::LiquidGlass)
        )
        && settings.glass
        && p.glass
        && glass == GlassStatus::Active
        && glow
        && !p.high_contrast
}

const MAX_TILES: usize = 64;
const MAX_PIXELS: usize = 1024 * 1024;

#[derive(Clone, Default)]
struct Requests {
    surfaces: Vec<Surface>,
    popup: Option<Popup>,
    volume: Option<volume::Request>,
    /// The pointer holds one of these controls.
    held: bool,
}

#[derive(Clone, Copy)]
enum Focus {
    None,
    Ring,
    Icon { ring: ShapeIdx, bare: bool },
}

/// A stock control frame that a tile may replace.
#[derive(Clone, Copy)]
struct Surface {
    id: Id,
    layer: LayerId,
    index: ShapeIdx,
    rect: Rect,
    finish: Finish,
    lift: f32,
    opacity: f32,
    focus: Focus,
}

/// An open list, resolved after every control below it.
#[derive(Clone, Copy)]
struct Popup {
    id: Id,
    layer: LayerId,
    index: ShapeIdx,
    rect: Rect,
    opacity: f32,
    rows: MenuRows,
}

#[derive(Clone, Copy, PartialEq)]
enum Optics {
    Plate(Lens, Finish),
    Panel(Panel),
}

#[derive(Clone)]
struct Cached {
    optics: Optics,
    source: material::Material,
    texture: TextureHandle,
    /// The popup's material, plain and blurred. A fade reuses both.
    soft: Option<Arc<[egui::ColorImage; 2]>>,
}

fn update_texture(ctx: &Context, name: &str, old: Option<TextureHandle>, image: egui::ColorImage) -> TextureHandle {
    if let Some(mut texture) = old {
        if texture.size() == image.size {
            // Update existing storage. In egui_glow this emits texSubImage2D.
            texture.set_partial([0, 0], image, TextureOptions::LINEAR);
        } else {
            texture.set(image, TextureOptions::LINEAR);
        }
        texture
    } else {
        ctx.load_texture(name, image, TextureOptions::LINEAR)
    }
}

impl Cached {
    fn prepare(
        ctx: &Context,
        old: Option<Self>,
        optics: Optics,
        source: material::Material,
        render: impl FnOnce(&material::Material) -> egui::ColorImage,
    ) -> Self {
        let previous = match old {
            Some(entry) if entry.optics == optics && entry.source == source => return entry,
            old => old.map(|e| e.texture),
        };
        let texture = update_texture(ctx, "Clear controls", previous, render(&source));
        Self { optics, source, texture, soft: None }
    }
}

type Cache = HashMap<Id, Cached>;
fn key() -> Id {
    Id::new("classic-clear-control-pass")
}

#[must_use]
pub struct Pass(Option<Palette>);

impl Pass {
    pub fn begin(ui: &Ui, p: &Palette, enabled: bool) -> Self {
        let ctx = ui.ctx();
        let active = enabled
            && (p.material == Material::Classic || (p.glass && p.material == Material::LiquidGlass))
            && !p.high_contrast
            && ui.layer_id() == LayerId::background()
            && (0.5..=4.0).contains(&ctx.pixels_per_point());
        ctx.data_mut(|d| {
            if active {
                d.insert_temp(key(), Requests::default());
            } else {
                d.remove::<Requests>(key());
                d.remove::<Cache>(key());
            }
        });
        if !active {
            volume::reset(ctx);
            keep_click(ctx, false);
        }
        Self(active.then_some(*p))
    }

    pub fn finish(self, ui: &Ui) {
        let Some(p) = self.0 else { return };
        let ctx = ui.ctx();
        let requests = ctx.data_mut(|d| d.remove_temp::<Requests>(key()));
        let Some(Requests { surfaces, popup, volume, held }) = requests else { return };
        keep_click(ctx, held);
        if ctx.will_discard() {
            return;
        }
        let mut old = ctx.data_mut(|d| d.remove_temp::<Cache>(key())).unwrap_or_default();
        let mut current = Cache::new();
        // An active drag must not lose its only texture to an earlier idle button.
        let reserved = volume.map_or(0, |v| v.tile_pixels(ctx.pixels_per_point()).into_iter().product());
        // Neither may an open list: it is the only control that is unreadable without its tile's hole.
        let list = popup.map_or(0, |v| v.tile_pixels(ctx.pixels_per_point()).into_iter().product());
        let mut remaining = MAX_PIXELS.saturating_sub(reserved + list);
        let slots = MAX_TILES - usize::from(volume.is_some()) - usize::from(popup.is_some());
        for surface in surfaces {
            if current.len() >= slots || current.contains_key(&surface.id) {
                continue;
            }
            if let Some(entry) = surface.render(ctx, &p, old.remove(&surface.id), &mut remaining) {
                current.insert(surface.id, entry);
            }
        }
        volume::finish(ctx, &p, volume, reserved);
        // The popup comes last, because it takes the finished layer apart. Control textures,
        // glyphs and popup contents are never inputs to its material.
        if let Some(popup) = popup
            && let Some(entry) = popup.render(ctx, &p, old.remove(&popup.id), MAX_PIXELS - reserved)
        {
            current.insert(popup.id, entry);
        }
        // Dropping unused handles queues their deletion on the existing egui frame.
        ctx.data_mut(|d| d.insert_temp(key(), current));
    }
}

/// egui no longer counts a press as a click after 0.8 s. Holding a control to watch it rise must not
/// cost the click, so that limit pauses for exactly this press. Everything else keeps it.
fn keep_click(ctx: &Context, held: bool) {
    let limit = if held { f64::INFINITY } else { egui::InputOptions::default().max_click_duration };
    if ctx.options(|o| o.input_options.max_click_duration) != limit {
        ctx.options_mut(|o| o.input_options.max_click_duration = limit);
    }
}

fn note_press(ui: &Ui, r: &Response) {
    if r.enabled() && r.is_pointer_button_down_on() && collecting(ui) {
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Requests>(key()).held = true);
    }
}

pub(super) fn collecting(ui: &Ui) -> bool {
    use egui::util::id_type_map::RawKey;
    ui.is_visible()
        && ui.layer_id() == LayerId::background()
        && ui.ctx().data(|d| d.get_temp_raw(RawKey::new::<Requests>(key())).is_some())
}

pub(super) fn mark(ui: &Ui) -> Option<ShapeIdx> {
    collecting(ui).then(|| ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx()))
}

fn record(ui: &Ui, surface: Surface) {
    ui.ctx().data_mut(|d| {
        let list = &mut d.get_temp_mut_or_default::<Requests>(key()).surfaces;
        if list.len() < MAX_TILES {
            list.push(surface);
        }
    });
}

/// 0 to 1 while the pointer holds a control, on the time law of the volume thumb.
/// Leaving the control lets go of it, like the click itself. Keys and automation never lift it.
pub(super) fn lift(ui: &Ui, r: &Response) -> f32 {
    note_press(ui, r);
    let motion = ui.style().animation_time > 0.0 && collecting(ui);
    let held = motion && r.enabled() && r.is_pointer_button_down_on() && r.contains_pointer();
    let seconds = if motion { 0.18 } else { 0.0 };
    let t = ui.ctx().animate_value_with_time(r.id.with("lift"), if held { 1.0 } else { 0.0 }, seconds);
    optics::volume_lift(0.0, 1.0, 0.18 * t)
}

/// Paints a flat rounded plate and lets the optics pass replace it with the same plate
/// over the refracted material. The vector plate stays whenever the pass cannot run.
#[allow(clippy::too_many_arguments)]
pub(super) fn plate(
    ui: &Ui,
    id: Id,
    painter: &egui::Painter,
    rect: Rect,
    radius: CornerRadius,
    finish: Finish,
    lift: f32,
    alpha: f32,
) {
    if !painter.clip_rect().intersects(rect) || alpha <= 0.0 {
        return;
    }
    let stroke = Stroke::new(1.0, finish.edge.gamma_multiply(alpha));
    let index = painter.rect(rect, radius, finish.fill.gamma_multiply(alpha), stroke, StrokeKind::Inside);
    if collecting(ui) {
        let (layer, opacity) = (painter.layer_id(), ui.opacity() * alpha);
        record(ui, Surface { id, layer, index, rect, finish, lift, opacity, focus: Focus::None });
    }
}

/// The hover, press and open strokes of egui's frame use the accent. The lens stays neutral.
fn stock_finish(ui: &Ui, visuals: &egui::style::WidgetVisuals) -> Finish {
    Finish { fill: visuals.weak_bg_fill, edge: ui.visuals().widgets.inactive.bg_stroke.color }
}

fn body(ui: &Ui, index: ShapeIdx, r: &Response, finish: Finish, focus: Focus) {
    let lift = lift(ui, r);
    if !ui.is_rect_visible(r.rect) {
        return;
    }
    let focus = if r.has_focus() { focus } else { Focus::None };
    let (layer, opacity) = (ui.layer_id(), ui.opacity());
    record(ui, Surface { id: r.id, layer, index, rect: r.rect, finish, lift, opacity, focus });
}

pub fn button(ui: &mut Ui, text: &str) -> Response {
    add_button(ui, true, Button::new(text))
}

pub fn small_button(ui: &mut Ui, text: &str) -> Response {
    add_button(ui, true, Button::new(text).small())
}

pub fn add_button(ui: &mut Ui, enabled: bool, button: Button<'_>) -> Response {
    let Some(index) = mark(ui) else { return ui.add_enabled(enabled, button) };
    ui.add_enabled(enabled, |ui: &mut Ui| {
        let r = ui.add(button);
        body(ui, index, &r, stock_finish(ui, ui.style().interact(&r)), Focus::Ring);
        r
    })
}

/// `fill` is the resting, hovered or pressed plate behind an icon-only button.
pub(super) fn icon(ui: &Ui, index: ShapeIdx, r: &Response, fill: Color32, ring: Option<ShapeIdx>) {
    if !r.enabled() || !collecting(ui) {
        return;
    }
    let bare = !r.hovered() && lift(ui, r) == 0.0;
    if bare && ring.is_none() {
        return;
    }
    // Focus alone keeps the idle icon bare. The original widget draws its ring.
    let focus = ring.map_or(Focus::None, |ring| Focus::Icon { ring, bare });
    body(ui, index, r, Finish { fill, edge: Color32::TRANSPARENT }, focus);
}

#[derive(Clone, Copy, Default)]
pub(super) struct MenuRows {
    pub selected: Option<Rect>,
    pub hovered: Option<(Rect, bool)>,
}

impl MenuRows {
    /// Tints of a row in 255ths of the text colour. The last one is the strongest.
    const HOVERED: f32 = 15.0;
    const PRESSED: f32 = 22.0;
    const SELECTED: f32 = 30.0;
    const HELD: f32 = 38.0;

    fn paint(self, layer: &mut egui::layers::PaintList, ink: Color32) -> Option<(Rect, Rect)> {
        let mut tint = |row: Rect, amount: f32| {
            // Only the selectable background. The separate focus stroke stays sharp.
            let i = layer
                .all_entries()
                .position(|s| matches!(&s.shape, Shape::Rect(r) if r.rect == row && r.fill.a() != 0))?;
            let mut clip = Rect::NOTHING;
            layer.mutate_shape(ShapeIdx(i), |s| {
                clip = s.clip_rect;
                if let Shape::Rect(r) = &mut s.shape {
                    r.fill = ink.gamma_multiply(amount / 255.0);
                    r.stroke = Stroke::NONE;
                }
            });
            Some(clip)
        };
        if let Some((row, pressed)) = self.hovered
            && Some(row) != self.selected
        {
            tint(row, if pressed { Self::PRESSED } else { Self::HOVERED });
        }
        let row = self.selected?;
        let clip = tint(row, if self.hovered == Some((row, true)) { Self::HELD } else { Self::SELECTED })?;
        // Keep the original layout. Never cover a long device name.
        let at = row.right_center() - egui::vec2(15.0, 0.0);
        let slot = Rect::from_center_size(at, egui::Vec2::splat(13.0));
        let occupied = layer
            .all_entries()
            .any(|s| matches!(&s.shape, Shape::Text(_)) && s.shape.visual_bounding_rect().intersects(slot.expand(2.0)));
        (!occupied).then_some((clip, slot))
    }
}

pub(super) fn picker(ui: &Ui, index: ShapeIdx, r: &Response, open: bool, rows: MenuRows) {
    let visuals = if open { &ui.visuals().widgets.open } else { ui.style().interact(r) };
    let focus = if open { Focus::None } else { Focus::Ring };
    body(ui, index, r, stock_finish(ui, visuals), focus);
    if !open {
        return;
    }
    let id = r.id.with("popup");
    let layer = LayerId::new(Order::Foreground, id);
    // egui 0.36 Frame::popup reserves a single shadow + background group
    // before the ScrollArea. Read opacity from the actual opaque Classic fill.
    let panel = ui.ctx().graphics(|g| {
        g.get(layer)?.all_entries().enumerate().find_map(|(i, entry)| {
            let Shape::Vec(group) = &entry.shape else {
                return None;
            };
            let [Shape::Rect(shadow), Shape::Rect(panel)] = group.as_slice() else {
                return None;
            };
            if shadow.blur_width <= 0.0 || panel.fill.a() == 0 {
                return None;
            }
            let opacity = f32::from(panel.fill.a()) / 255.0;
            Some(Popup { id, layer, index: ShapeIdx(i), rect: panel.rect, opacity, rows })
        })
    });
    if collecting(ui) {
        ui.ctx().data_mut(|d| {
            let requests = d.get_temp_mut_or_default::<Requests>(key());
            requests.popup = panel;
            // A held row shows it as well.
            requests.held |= rows.hovered.is_some_and(|(_, pressed)| pressed);
        });
    }
}

impl Surface {
    fn focus_outline(self, clip: Rect) -> (Rect, StrokeKind) {
        // The outside stroke needs room for both the 2 pt gap and its 2 pt width.
        if clip.contains_rect(self.rect.expand(4.0)) {
            (self.rect.expand(2.0), StrokeKind::Outside)
        } else {
            (self.rect, StrokeKind::Inside)
        }
    }

    fn render(self, ctx: &Context, p: &Palette, old: Option<Cached>, remaining: &mut usize) -> Option<Cached> {
        let scale = ctx.pixels_per_point();
        let rect = self.rect;
        if !rect.is_finite()
            || rect.size().min_elem() < 8.0
            || !rect.is_positive()
            || self.opacity <= 0.0
            || ctx.layer_transform_to_global(self.layer).is_some()
        {
            return None;
        }
        let viewport = ctx.viewport_rect();
        let (screen, max_side) = ctx.input(|i| (i.viewport_rect(), i.max_texture_side));
        if !viewport.contains_rect(rect) {
            return None;
        }
        let clip = ctx.graphics(|g| g.get(self.layer)?.all_entries().nth(self.index.0).map(|e| e.clip_rect))?;
        // A held plate rises a little past its frame, as far as its surroundings leave room.
        // The tile keeps one size for the whole gesture.
        let room = clip.intersect(viewport).union(rect);
        let grown = rect.expand(RISE * self.lift).intersect(room);
        let area = if self.lift > 0.0 { rect.expand(RISE + 0.5).intersect(room) } else { rect };
        let bounds = Rect::from_min_max((area.min * scale).floor() / scale, (area.max * scale).ceil() / scale);
        // egui rounds the root to UI points. Only extend the alignment fringe
        // outside the shared extent of that root and the actual input viewport.
        let coverage = bounds.intersect(viewport).intersect(screen);
        let [w, h] = [bounds.width(), bounds.height()].map(|v| (v * scale).round() as usize);
        if w == 0 || h == 0 || w.max(h) > max_side || w.checked_mul(h)? > *remaining {
            return None;
        }
        let (radius, source) = ctx.graphics(|g| {
            let entry = g.get(self.layer)?.all_entries().nth(self.index.0)?;
            let Shape::Rect(frame) = &entry.shape else { return None };
            if frame.rect != rect || frame.brush.is_some() || frame.angle != 0.0 || !entry.clip_rect.intersects(rect) {
                return None;
            }
            // A control sees only earlier root shapes.
            let earlier = g.get(LayerId::background())?.all_entries().take(self.index.0);
            Some((frame.corner_radius, material::Material::collect(earlier, bounds, coverage, scale, true)?))
        })?;
        if let Focus::Icon { ring, bare } = self.focus {
            // Keep both stock shapes until the frame, budget and material checks succeed.
            ctx.graphics_mut(|g| {
                let layer = g.entry(self.layer);
                layer.mutate_shape(ring, |s| {
                    if let Shape::Rect(r) = &mut s.shape {
                        (r.rect, r.stroke_kind) = self.focus_outline(s.clip_rect);
                    }
                });
                if bare {
                    layer.set(self.index, clip, Shape::Noop);
                }
            });
            if bare {
                return None;
            }
        }
        let lens = Lens {
            rect: grown.translate(-bounds.min.to_vec2()),
            radius: f32::from(radius.nw) + RISE * self.lift,
            lift: self.lift,
            panel: false,
            dark: p.dark,
        };
        let entry = Cached::prepare(ctx, old, Optics::Plate(lens, self.finish), source, |source| {
            lens.render(&source.raster(), scale, Some(self.finish))
        });
        *remaining -= w * h;
        let image = tile_shape(&entry.texture, bounds, self.opacity);
        ctx.graphics_mut(|g| {
            let layer = g.entry(self.layer);
            if matches!(self.focus, Focus::Ring) {
                let stroke = Stroke::new(2.0, p.focus.gamma_multiply(self.opacity));
                let (outline, kind) = self.focus_outline(clip);
                let ring = Shape::rect_stroke(outline, radius, stroke, kind);
                layer.set(self.index, clip, Shape::Vec(vec![image, ring]));
            } else {
                layer.set(self.index, clip, image);
            }
        });
        Some(entry)
    }
}

/// How far a held plate rises past its frame, in points. The volume thumb overhangs its rail end as much.
const RISE: f32 = 1.5;

fn tile_shape(texture: &TextureHandle, rect: Rect, opacity: f32) -> Shape {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    Shape::image(texture.id(), rect, uv, Color32::WHITE.gamma_multiply(opacity))
}

/// The four areas around `hole`. Together with it they cover everything exactly once.
fn around(hole: Rect) -> [Rect; 4] {
    let all = Rect::EVERYTHING;
    [
        Rect::from_min_max(all.min, pos2(all.max.x, hole.min.y)),
        Rect::from_min_max(pos2(all.min.x, hole.max.y), all.max),
        Rect::from_min_max(pos2(all.min.x, hole.min.y), pos2(hole.min.x, hole.max.y)),
        Rect::from_min_max(pos2(hole.max.x, hole.min.y), pos2(all.max.x, hole.max.y)),
    ]
}

/// Leaves a hole in a finished layer. Source-over blending cannot remove what is already drawn,
/// so this is the only way for a popup to be translucent without showing sharp text through it.
/// Each area keeps the full paint order. The first one stays in the original slots.
fn cut_out(layer: &mut egui::layers::PaintList, hole: Rect) {
    let entries: Vec<_> = layer.all_entries().cloned().collect();
    for (part, area) in around(hole).into_iter().enumerate() {
        for (i, entry) in entries.iter().enumerate() {
            let clip = entry.clip_rect.intersect(area);
            // Zero-width slivers of an area would still cost a scissor change.
            let seen = clip.is_positive() && entry.shape.visual_bounding_rect().expand(1.0).intersects(clip);
            match (part, seen) {
                (0, true) => layer.set(ShapeIdx(i), clip, entry.shape.clone()),
                (0, false) => layer.set(ShapeIdx(i), Rect::NOTHING, Shape::Noop),
                (_, true) => _ = layer.add(clip, entry.shape.clone()),
                (_, false) => {}
            }
        }
    }
}

impl Popup {
    /// Source pixels per point. The panel is blurred far wider than one of them.
    const SOURCE_SCALE: f32 = 0.5;

    /// The hole and the tile share the same physical pixels, or a seam would open between them.
    fn hole(self, ppp: f32) -> Rect {
        Rect::from_min_max((self.rect.min * ppp).round() / ppp, (self.rect.max * ppp).round() / ppp)
    }

    /// A soft interior needs no more than one texel per point. Text and the hairline stay native.
    fn tile_pixels(self, ppp: f32) -> [usize; 2] {
        let size = self.hole(ppp).size() * ppp.min(1.0);
        // An unusable frame saturates or becomes zero here, and `render` turns it down.
        [size.x, size.y].map(|v| (v.ceil() as usize).min(MAX_PIXELS))
    }

    fn render(self, ctx: &Context, p: &Palette, old: Option<Cached>, remaining: usize) -> Option<Cached> {
        let ppp = ctx.pixels_per_point();
        if !self.rect.is_finite()
            || self.rect.size().min_elem() < 8.0
            || self.opacity <= 0.0
            || ctx.layer_transform_to_global(self.layer).is_some()
        {
            return None;
        }
        let viewport = ctx.viewport_rect();
        let (screen, max_side) = ctx.input(|i| (i.viewport_rect(), i.max_texture_side));
        let cut = self.hole(ppp);
        let clip = ctx.graphics(|g| g.get(self.layer)?.all_entries().nth(self.index.0).map(|e| e.clip_rect))?;
        if !viewport.intersect(clip).expand(1.0 / ppp).contains_rect(cut) {
            return None;
        }
        let [w, h] = self.tile_pixels(ppp);
        if w == 0 || h == 0 || w.max(h) > max_side || w.checked_mul(h)? > remaining {
            return None;
        }
        let pad = 3.0 * Panel::SOFTEN;
        let area = cut.expand(pad).intersect(viewport);
        let scale = Self::SOURCE_SCALE;
        let bounds = Rect::from_min_max((area.min * scale).floor() / scale, (area.max * scale).ceil() / scale);
        let (radius, source) = ctx.graphics(|g| {
            let entry = g.get(self.layer)?.all_entries().nth(self.index.0)?;
            let Shape::Vec(group) = &entry.shape else { return None };
            let [Shape::Rect(_), Shape::Rect(frame)] = group.as_slice() else { return None };
            if frame.rect != self.rect {
                return None;
            }
            // The completed root without thumbs: a white blob under a label would cost its contrast.
            let root = g.get(LayerId::background())?;
            let coverage = bounds.intersect(viewport).intersect(screen);
            let source = material::Material::collect(root.all_entries(), bounds, coverage, scale, false)?;
            Some((frame.corner_radius, source))
        })?;
        let panel = Panel { rect: cut, radius: f32::from(radius.nw), dark: p.dark, opacity: self.opacity };
        let soft = old.as_ref().filter(|e| e.source == source).and_then(|e| e.soft.clone());
        let soft = soft.unwrap_or_else(|| Arc::new(Panel::soften(source.raster(), scale)));
        // The panel and its source are measured in points, so only the size tells a new pixel scale.
        let old = old.filter(|e| e.texture.size() == [w, h]);
        let mut entry =
            Cached::prepare(ctx, old, Optics::Panel(panel), source, |_| panel.render([w, h], &soft, bounds, scale));
        entry.soft = Some(soft);
        let shadow = egui::Shadow {
            offset: [0, Panel::SHADOW_DROP as i8],
            blur: Panel::SHADOW_BLUR as u8,
            spread: 0,
            color: Color32::from_black_alpha(Panel::shade(p.dark)).gamma_multiply(self.opacity),
        };
        let shadow = shadow.as_shape(self.rect, radius);
        let hairline = Shape::rect_stroke(
            cut,
            radius,
            Stroke::new(1.0, p.border.gamma_multiply(self.opacity)),
            StrokeKind::Inside,
        );
        // Popups and messages that this one covers. An opaque panel hid them by itself.
        // One that was not there last frame opens above this one, though the order is not updated yet.
        let same = |l: &LayerId| l.order == self.layer.order;
        let covered: Vec<_> = ctx.memory(|m| {
            m.layer_ids()
                .filter(|l| same(l) && m.areas().visible_last_frame(l))
                .take_while(|l| *l != self.layer)
                .collect()
        });
        let mut check = None;
        ctx.graphics_mut(|g| {
            cut_out(g.entry(LayerId::background()), cut);
            for layer in covered {
                if let Some(layer) = g.get_mut(layer) {
                    cut_out(layer, cut);
                }
            }
            let layer = g.entry(self.layer);
            // The hole is filled to its last pixel, even where the popup's own clip ends within it.
            let panel = Shape::Vec(vec![tile_shape(&entry.texture, cut, 1.0), hairline]);
            layer.set(self.index, clip.union(cut), panel);
            // Only outside: a translucent panel would show the shadow through itself.
            for area in around(cut) {
                layer.add(clip.intersect(area), shadow.clone().into());
            }
            check = self.rows.paint(layer, p.text.gamma_multiply(self.opacity));
        });
        if let Some((clip, slot)) = check {
            let painter = egui::Painter::new(ctx.clone(), self.layer, clip);
            super::widgets::paint_symbol(
                &painter,
                slot,
                super::widgets::Symbol::Checkmark,
                p.text.gamma_multiply(self.opacity),
            );
        }
        Some(entry)
    }
}

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
