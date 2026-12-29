//! Custom widgets, SF-Symbol-proportioned vector icons, slider, toggle
//! switch, segmented control and app tiles. All interactive controls are
//! keyboard-focusable, draw a visible focus ring, and report their role/value
//! to screen readers via AccessKit.

use super::theme::{self, Material, Palette};
use super::{Look, clear_controls};
use crate::platform::fonts::{ICONS, SEMIBOLD};
use egui::{
    Align2, Color32, CornerRadius, EventFilter, FontFamily, FontId, Key, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, epaint::PathShape, epaint::PathStroke, pos2, vec2,
};

/// Procedural SF-Symbol-proportioned vector icons drawn directly via `Painter`
/// so optical anchors, stroke weights, and caps stay consistent across DPIs
/// and never shift or depend on system icon fonts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Symbol {
    SpeakerWave(u8),
    SpeakerSlash,
    Mic,
    MicSlash,
    Headphones { filled: bool },
    SlidersHorizontal,
    SliderVertical3,
    Gear,
    ArrowClockwise,
    MagnifyingGlass,
    XMark,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Checkmark,
    ExclamationTriangleFill,
    Display,
    HifiSpeaker,
    SystemSounds,
}

impl Symbol {
    pub fn volume(volume: f32, muted: bool) -> Self {
        if muted {
            Self::SpeakerSlash
        } else if volume <= 0.001 {
            Self::SpeakerWave(0)
        } else if volume < 0.34 {
            Self::SpeakerWave(1)
        } else if volume < 0.67 {
            Self::SpeakerWave(2)
        } else {
            Self::SpeakerWave(3)
        }
    }
}

pub fn device_symbol(flow: crate::audio::Flow, name: &str) -> Symbol {
    if flow == crate::audio::Flow::Input {
        return Symbol::Mic;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("headphone") || lower.contains("headset") || lower.contains("earbud") || lower.contains("airpods")
    {
        Symbol::Headphones { filled: true }
    } else if lower.contains("hdmi") || lower.contains("display") || lower.contains("monitor") || lower.contains("tv") {
        Symbol::Display
    } else {
        Symbol::HifiSpeaker
    }
}

fn round_seg(painter: &egui::Painter, a: Pos2, b: Pos2, w: f32, color: Color32) {
    painter.line_segment([a, b], Stroke::new(w, color));
    painter.circle_filled(a, w * 0.5, color);
    painter.circle_filled(b, w * 0.5, color);
}

fn paint_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle: std::ops::RangeInclusive<f32>,
    steps: usize,
    stroke: Stroke,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = egui::lerp(angle.clone(), t);
        pts.push(pos2(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        painter.line(pts, PathStroke::new(stroke.width, stroke.color));
        painter.circle_filled(first, stroke.width * 0.5, stroke.color);
        painter.circle_filled(last, stroke.width * 0.5, stroke.color);
    }
}

fn paint_speaker_body(painter: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    // Fixed optical x-anchor so the cone never jumps horizontally between states.
    let x0 = c.x - s * 0.14;
    let body = Rect::from_min_max(pos2(x0 - s * 0.22, c.y - s * 0.14), pos2(x0 - s * 0.05, c.y + s * 0.14));
    painter.rect_filled(body, CornerRadius::same(1), color);
    let cone = vec![
        pos2(x0 - s * 0.08, c.y - s * 0.14),
        pos2(x0 + s * 0.10, c.y - s * 0.30),
        pos2(x0 + s * 0.10, c.y + s * 0.30),
        pos2(x0 - s * 0.08, c.y + s * 0.14),
    ];
    painter.add(PathShape::convex_polygon(cone, color, PathStroke::NONE));
}

pub fn paint_symbol(painter: &egui::Painter, rect: Rect, sym: Symbol, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let w = (s * 0.11).clamp(1.3, 2.2);
    match sym {
        Symbol::SpeakerWave(n) => {
            paint_speaker_body(painter, c, s, color);
            let origin = pos2(c.x - s * 0.02, c.y);
            let radii = [s * 0.15, s * 0.27, s * 0.39];
            for r in radii.into_iter().take(n.min(3) as usize) {
                paint_arc(painter, origin, r, -0.66..=0.66, 8, Stroke::new(w * 0.92, color));
            }
        }
        Symbol::SpeakerSlash => {
            paint_speaker_body(painter, c, s, color.gamma_multiply(0.75));
            round_seg(
                painter,
                pos2(c.x - s * 0.32, c.y - s * 0.32),
                pos2(c.x + s * 0.32, c.y + s * 0.32),
                w * 1.05,
                color,
            );
        }
        Symbol::Mic | Symbol::MicSlash => {
            let cap_color = if matches!(sym, Symbol::MicSlash) { color.gamma_multiply(0.75) } else { color };
            let cap = Rect::from_center_size(pos2(c.x, c.y - s * 0.10), vec2(s * 0.26, s * 0.44));
            painter.rect_filled(cap, CornerRadius::same(((s * 0.13).round() as u8).max(2)), cap_color);
            paint_arc(
                painter,
                pos2(c.x, c.y - s * 0.04),
                s * 0.23,
                0.0..=std::f32::consts::PI,
                10,
                Stroke::new(w * 0.92, cap_color),
            );
            round_seg(painter, pos2(c.x, c.y + s * 0.19), pos2(c.x, c.y + s * 0.34), w * 0.92, cap_color);
            round_seg(
                painter,
                pos2(c.x - s * 0.14, c.y + s * 0.34),
                pos2(c.x + s * 0.14, c.y + s * 0.34),
                w * 0.92,
                cap_color,
            );
            if matches!(sym, Symbol::MicSlash) {
                round_seg(
                    painter,
                    pos2(c.x - s * 0.32, c.y - s * 0.32),
                    pos2(c.x + s * 0.32, c.y + s * 0.32),
                    w * 1.05,
                    color,
                );
            }
        }
        Symbol::Headphones { filled } => {
            paint_arc(
                painter,
                pos2(c.x, c.y + s * 0.04),
                s * 0.29,
                std::f32::consts::PI..=std::f32::consts::TAU,
                14,
                Stroke::new(w * 0.95, color),
            );
            for dir in [-1.0_f32, 1.0_f32] {
                let cup = Rect::from_center_size(pos2(c.x + dir * s * 0.26, c.y + s * 0.13), vec2(s * 0.14, s * 0.28));
                let r = CornerRadius::same(((s * 0.06).round() as u8).max(2));
                if filled {
                    painter.rect_filled(cup, r, color);
                } else {
                    painter.rect_stroke(cup, r, Stroke::new(w * 0.9, color), StrokeKind::Middle);
                }
            }
        }
        Symbol::SlidersHorizontal => {
            for (dy, kx) in [(-0.24_f32, -0.10_f32), (0.0, 0.14), (0.24, -0.16)] {
                let y = c.y + dy * s;
                round_seg(painter, pos2(c.x - s * 0.34, y), pos2(c.x + s * 0.34, y), w * 0.85, color);
                painter.circle_filled(pos2(c.x + kx * s, y), (s * 0.095).max(2.0), color);
            }
        }
        Symbol::ArrowClockwise => {
            let r = s * 0.28;
            paint_arc(painter, c, r, -0.30..=(std::f32::consts::TAU - 1.15), 16, Stroke::new(w * 0.95, color));
            let tip = pos2(c.x + r * (-0.30_f32).cos(), c.y + r * (-0.30_f32).sin());
            let head =
                [tip + vec2(s * 0.03, s * 0.03), tip + vec2(-s * 0.15, s * 0.01), tip + vec2(-s * 0.02, -s * 0.14)];
            painter.add(PathShape::convex_polygon(head.into(), color, PathStroke::NONE));
        }
        Symbol::MagnifyingGlass => {
            let center = pos2(c.x - s * 0.06, c.y - s * 0.06);
            painter.circle_stroke(center, s * 0.22, Stroke::new(w * 0.95, color));
            round_seg(
                painter,
                pos2(center.x + s * 0.16, center.y + s * 0.16),
                pos2(c.x + s * 0.30, c.y + s * 0.30),
                w,
                color,
            );
        }
        Symbol::XMark => {
            let d = s * 0.24;
            round_seg(painter, pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d), w, color);
            round_seg(painter, pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d), w, color);
        }
        Symbol::ChevronLeft => {
            round_seg(painter, pos2(c.x + s * 0.12, c.y - s * 0.24), pos2(c.x - s * 0.14, c.y), w, color);
            round_seg(painter, pos2(c.x - s * 0.14, c.y), pos2(c.x + s * 0.12, c.y + s * 0.24), w, color);
        }
        Symbol::ChevronRight => {
            round_seg(painter, pos2(c.x - s * 0.12, c.y - s * 0.24), pos2(c.x + s * 0.14, c.y), w, color);
            round_seg(painter, pos2(c.x + s * 0.14, c.y), pos2(c.x - s * 0.12, c.y + s * 0.24), w, color);
        }
        Symbol::ChevronUp => {
            round_seg(painter, pos2(c.x - s * 0.24, c.y + s * 0.12), pos2(c.x, c.y - s * 0.14), w, color);
            round_seg(painter, pos2(c.x, c.y - s * 0.14), pos2(c.x + s * 0.24, c.y + s * 0.12), w, color);
        }
        Symbol::ChevronDown => {
            round_seg(painter, pos2(c.x - s * 0.24, c.y - s * 0.12), pos2(c.x, c.y + s * 0.14), w, color);
            round_seg(painter, pos2(c.x, c.y + s * 0.14), pos2(c.x + s * 0.24, c.y - s * 0.12), w, color);
        }
        Symbol::Checkmark => {
            let p0 = pos2(c.x - s * 0.24, c.y + s * 0.01);
            let p1 = pos2(c.x - s * 0.05, c.y + s * 0.20);
            let p2 = pos2(c.x + s * 0.26, c.y - s * 0.17);
            round_seg(painter, p0, p1, w * 1.05, color);
            round_seg(painter, p1, p2, w * 1.05, color);
        }
        Symbol::SliderVertical3 => {
            for (dx, ky) in [(-0.24_f32, -0.10_f32), (0.0, 0.14), (0.24, -0.16)] {
                let x = c.x + dx * s;
                round_seg(painter, pos2(x, c.y - s * 0.32), pos2(x, c.y + s * 0.32), w * 0.85, color);
                painter.circle_filled(pos2(x, c.y + ky * s), (s * 0.095).max(2.0), color);
            }
        }
        Symbol::Gear => {
            let r1 = s * 0.20;
            let r2 = s * 0.33;
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sin_a, cos_a) = a.sin_cos();
                round_seg(
                    painter,
                    pos2(c.x + r1 * cos_a, c.y + r1 * sin_a),
                    pos2(c.x + r2 * cos_a, c.y + r2 * sin_a),
                    w * 1.15,
                    color,
                );
            }
            painter.circle_stroke(c, s * 0.21, Stroke::new(w * 1.1, color));
            painter.circle_stroke(c, s * 0.08, Stroke::new(w * 0.85, color));
        }
        Symbol::ExclamationTriangleFill => {
            let tri = vec![
                pos2(c.x, c.y - s * 0.34),
                pos2(c.x + s * 0.36, c.y + s * 0.28),
                pos2(c.x - s * 0.36, c.y + s * 0.28),
            ];
            painter.add(PathShape::convex_polygon(tri, color.gamma_multiply(0.24), PathStroke::new(w, color)));
            round_seg(painter, pos2(c.x, c.y - s * 0.12), pos2(c.x, c.y + s * 0.06), w, color);
            painter.circle_filled(pos2(c.x, c.y + s * 0.18), w * 0.65, color);
        }
        Symbol::Display => {
            let screen = Rect::from_center_size(pos2(c.x, c.y - s * 0.06), vec2(s * 0.68, s * 0.46));
            painter.rect_stroke(screen, CornerRadius::same(2), Stroke::new(w * 0.9, color), StrokeKind::Middle);
            round_seg(painter, pos2(c.x, c.y + s * 0.17), pos2(c.x, c.y + s * 0.31), w * 0.9, color);
            round_seg(
                painter,
                pos2(c.x - s * 0.18, c.y + s * 0.31),
                pos2(c.x + s * 0.18, c.y + s * 0.31),
                w * 0.9,
                color,
            );
        }
        Symbol::HifiSpeaker => {
            let box_rect = Rect::from_center_size(c, vec2(s * 0.48, s * 0.68));
            painter.rect_stroke(box_rect, CornerRadius::same(3), Stroke::new(w * 0.9, color), StrokeKind::Middle);
            painter.circle_filled(pos2(c.x, c.y - s * 0.16), (s * 0.065).max(1.5), color);
            painter.circle_stroke(pos2(c.x, c.y + s * 0.10), s * 0.12, Stroke::new(w * 0.85, color));
        }
        Symbol::SystemSounds => {
            let bars = [(-0.28_f32, 0.28_f32), (-0.14, 0.54), (0.0, 0.78), (0.14, 0.46), (0.28, 0.28)];
            let bw = (s * 0.085).max(1.5);
            for (dx, h) in bars {
                let r = Rect::from_center_size(pos2(c.x + dx * s, c.y), vec2(bw, h * s));
                painter.rect_filled(r, CornerRadius::same((bw * 0.5).ceil() as u8), color);
            }
        }
    }
}

pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn count_label(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 { format!("{n} {singular}") } else { format!("{n} {plural}") }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        egui::lerp(f32::from(a.r())..=f32::from(b.r()), t).round() as u8,
        egui::lerp(f32::from(a.g())..=f32::from(b.g()), t).round() as u8,
        egui::lerp(f32::from(a.b())..=f32::from(b.b()), t).round() as u8,
        egui::lerp(f32::from(a.a())..=f32::from(b.a()), t).round() as u8,
    )
}

fn reveal_focused_control(response: &Response) {
    if response.gained_focus() {
        // Only keyboard traversal glides; explicit focus and pointer-driven reveals stay immediate.
        if response.ctx.input(|i| i.key_pressed(egui::Key::Tab)) {
            response.scroll_to_me(None);
        } else {
            response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        }
    }
}

pub fn scroll_on_focus(response: Response) -> Response {
    reveal_focused_control(&response);
    response
}

pub fn focus_ring(ui: &Ui, rect: Rect, response: &Response, p: &Palette, radius: u8) {
    paint_focus_ring(ui, rect, response, p, radius);
}

fn paint_focus_ring(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    p: &Palette,
    radius: u8,
) -> Option<egui::layers::ShapeIdx> {
    reveal_focused_control(response);
    response.has_focus().then(|| {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius),
            Stroke::new(2.0, p.focus),
            StrokeKind::Outside,
        )
    })
}

/// A rounded backing behind text or controls that sit on the window background.
pub struct Scrim(Option<egui::layers::ShapeIdx>);

impl Scrim {
    /// How far the backing reaches past its content.
    const OUTSET: Vec2 = vec2(8.0, 4.0);

    pub fn begin(ui: &Ui, p: &Palette) -> Self {
        if p.scrim == Color32::TRANSPARENT { Self(None) } else { Self(Some(ui.painter().add(egui::Shape::Noop))) }
    }

    pub fn end(self, ui: &Ui, look: &Look, rect: Rect) {
        if let Some(idx) = self.0 {
            // Panels and scroll areas clip exactly at their content, which would cut off the rounded ends.
            let mut painter = ui.painter().clone();
            painter.set_clip_rect(ui.clip_rect().expand2(Self::OUTSET));
            let backing = rect.expand2(Self::OUTSET);
            painter.set(idx, egui::Shape::rect_filled(backing, CornerRadius::same(look.m.radius_inner), look.p.scrim));
        }
    }
}

/// An admitted drag is tied to the visible control and to consecutive egui passes.
#[derive(Clone, Copy)]
struct SliderPress {
    id: egui::Id,
    offset: f32,
    last_x: f32,
    pass: u64,
    since: f64,
    track: Rect,
    scale: f32,
}

#[derive(Clone, Copy)]
struct SliderClick {
    id: egui::Id,
    at: f64,
    pass: u64,
}

fn slider_gesture_id() -> egui::Id {
    egui::Id::new("native-volume-slider-gesture")
}

pub(crate) fn cancel_slider_gesture(ctx: &egui::Context) {
    clear_controls::volume::cancel(ctx);
    let id = slider_gesture_id();
    let owner = ctx.data_mut(|d| {
        let owner = d.get_temp::<SliderPress>(id).map(|press| press.id);
        d.remove::<SliderPress>(id);
        d.remove::<SliderClick>(id);
        owner
    });
    if owner.is_some() && ctx.dragged_id() == owner {
        ctx.stop_dragging();
    }
}

pub struct SliderResponse {
    pub response: Response,
    pub holding: bool,
    pub reset: bool,
}

impl std::ops::Deref for SliderResponse {
    type Target = Response;

    fn deref(&self) -> &Response {
        &self.response
    }
}

fn finish_slider_press(ui: &Ui, response: &Response, at: Pos2, pass: u64, now: f64) -> bool {
    use egui::PointerButton;
    let key = slider_gesture_id();
    // A long hold is an adjustment, never the first half of a double-click reset.
    let held = ui.ctx().data(|d| d.get_temp::<SliderPress>(key)).map_or(0.0, |press| now - press.since);
    let clicked = held <= 0.8 && response.interact_rect.contains(at) && response.clicked_by(PointerButton::Primary);
    let double_clicked = response.double_clicked_by(PointerButton::Primary);
    ui.ctx().data_mut(|d| {
        d.remove::<SliderPress>(key);
        if clicked {
            let reset = double_clicked
                && d.get_temp::<SliderClick>(key)
                    .is_some_and(|previous| previous.id == response.id && (0.0..=0.3).contains(&(now - previous.at)));
            d.insert_temp(key, SliderClick { id: response.id, at: now, pass });
            reset
        } else {
            d.remove::<SliderClick>(key);
            false
        }
    })
}

fn slider_pointer(ui: &Ui, response: &Response, track: Rect, thumb_x: f32, enabled: bool) -> (Option<f32>, bool, bool) {
    use egui::{Event, PointerButton};
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    let scale = ctx.pixels_per_point();
    let key = slider_gesture_id();
    let (pressed, released_at, old_release, handoff, interrupted, pos, down, now) = ui.input(|i| {
        let mut pressed = None;
        let mut released_at = None;
        let mut old_release = None;
        let mut handoff = false;
        let mut interrupted = !i.focused
            || [PointerButton::Secondary, PointerButton::Middle, PointerButton::Extra1, PointerButton::Extra2]
                .into_iter()
                .any(|button| i.pointer.button_down(button));
        for event in &i.events {
            match event {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                    handoff |= released_at.take().is_some();
                    pressed = Some(*pos);
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => {
                    // Only an up before the first fresh down can end the old drag.
                    if pressed.is_none() && old_release.is_none() {
                        old_release = Some(*pos);
                    }
                    released_at = Some(*pos);
                }
                Event::PointerButton { pressed: true, .. }
                | Event::WindowFocused(false)
                | Event::Key { key: Key::Escape | Key::Tab, pressed: true, .. } => interrupted = true,
                _ => {}
            }
        }
        (
            pressed,
            released_at,
            old_release,
            handoff,
            interrupted,
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
            i.time,
        )
    });
    let id = response.id;
    let mut active = ctx.data(|d| d.get_temp::<SliderPress>(key)).filter(|p| p.id == id);
    let admitted = enabled && !interrupted;
    let focused = response.has_focus();
    // Captured mouse motion can follow CursorLeft in the same pass; touch also
    // emits PointerGone after release. An absent position without a release
    // really does end the gesture. Vertical scroll cannot change the value rail.
    if active.is_some_and(|p| {
        !admitted
            || (!focused && !(handoff && old_release.is_some()))
            || (pos.is_none() && released_at.is_none() && old_release.is_none())
            || pass > p.pass + 1
            || (!down && released_at.is_none() && old_release.is_none())
            || track.x_range() != p.track.x_range()
            || scale != p.scale
    }) {
        cancel_slider_gesture(ctx);
        active = None;
    }
    ctx.data_mut(|d| {
        if let Some(mut click) = d.get_temp::<SliderClick>(key).filter(|click| click.id == id) {
            if !admitted
                || (!focused && !(handoff && active.is_some() && old_release.is_some()))
                || pass > click.pass + 1
            {
                d.remove::<SliderClick>(key);
            } else {
                click.pass = pass;
                d.insert_temp(key, click);
            }
        }
    });

    let mut changed_x = None;
    let mut reset = false;
    if let (Some(old), Some(at)) = (active, old_release.filter(|_| pressed.is_some())) {
        // Finish the existing gesture at its own up-event, never the next
        // control's press or hover position.
        if at.x != old.last_x {
            changed_x = Some(at.x - old.offset);
        }
        reset = finish_slider_press(ui, response, at, pass, now);
        active = None;
    } else if pressed.is_some() && active.is_some() {
        // A fresh down with no observed release (e.g. lost OS capture) cannot
        // continue the old drag.
        cancel_slider_gesture(ctx);
        active = None;
    }

    if let Some(press) = pressed
        && admitted
        && response.interact_rect.contains(press)
        && (response.is_pointer_button_down_on()
            || (released_at.is_some_and(|at| response.interact_rect.contains(at))
                && response.clicked_by(PointerButton::Primary))
            || (handoff
                && response.contains_pointer()
                && (down || released_at.is_some_and(|at| pos == Some(at) && response.interact_rect.contains(at)))))
    {
        let on_thumb = ((press.x - thumb_x).powi(2) + (press.y - track.center().y).powi(2)) <= 9.0_f32.powi(2);
        if !on_thumb {
            changed_x = Some(press.x);
        }
        reset = false;
        active = Some(SliderPress {
            id,
            offset: if on_thumb { press.x - thumb_x } else { 0.0 },
            last_x: press.x,
            pass,
            since: now,
            track,
            scale,
        });
        response.request_focus();
    }

    if let Some(mut drag) = active {
        if let Some(pos) = released_at.or(pos)
            && pos.x != drag.last_x
        {
            changed_x = Some(pos.x - drag.offset);
            drag.last_x = pos.x;
        }
        drag.pass = pass;
        if let Some(at) = released_at {
            reset = finish_slider_press(ui, response, at, pass, now);
            active = None;
        } else {
            ctx.data_mut(|d| d.insert_temp(key, drag));
        }
    }
    (changed_x, active.is_some(), reset)
}

/// A slider over `min..=max`, filled from `origin` (0 for volume, centre for balance).
pub struct Slider<'a> {
    pub value: &'a mut f32,
    pub min: f32,
    pub max: f32,
    pub origin: f32,
    /// Accessible name, e.g. "Spotify volume".
    pub label: &'a str,
    /// Accessible value scale (100 for percent).
    pub a11y_scale: f64,
    pub muted: bool,
    pub meter: Option<f32>,
    pub width: f32,
    /// Value change per mouse-wheel notch.
    pub wheel_step: f32,
    pub(crate) target: Option<egui::Id>,
}

impl<'a> Slider<'a> {
    pub fn volume(value: &'a mut f32, label: &'a str, width: f32) -> Self {
        Self {
            value,
            min: 0.0,
            max: 1.0,
            origin: 0.0,
            label,
            a11y_scale: 100.0,
            muted: false,
            meter: None,
            width,
            wheel_step: 0.02,
            target: None,
        }
    }

    pub fn balance(value: &'a mut f32, label: &'a str, width: f32) -> Self {
        Self {
            value,
            min: -1.0,
            max: 1.0,
            origin: 0.0,
            label,
            a11y_scale: 100.0,
            muted: false,
            meter: None,
            width,
            wheel_step: 0.04,
            target: None,
        }
    }

    /// Sets the wheel step from a percentage (the "Mouse wheel step" setting).
    pub fn wheel_percent(self, percent: u8) -> Self {
        Self { wheel_step: f32::from(percent.clamp(1, 20)) / 100.0, ..self }
    }

    /// Adds stable identity for controls moving through a reused Mixer row.
    pub fn for_target(mut self, target: impl egui::AsId) -> Self {
        self.target = Some(egui::Id::new(target));
        self
    }

    pub fn show(self, ui: &mut Ui, p: &Palette) -> SliderResponse {
        let height = 26.0;
        let (auto_id, rect) = ui.allocate_space(vec2(self.width.max(60.0), height));
        let id = self.target.map_or(auto_id, |target| ui.make_persistent_id(("slider", target)));
        let mut response = ui.interact(rect, id, Sense::click_and_drag());
        let enabled = ui.is_enabled();
        let span = self.max - self.min;
        let small = span / 100.0;
        let large = span / 10.0;
        let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 16.0, 6.0));
        let to_x = |v: f32| track.left() + ((v - self.min) / span).clamp(0.0, 1.0) * track.width();

        let old = *self.value;
        let mut new = old;
        let (pointer_x, holding, reset) = slider_pointer(ui, &response, track, to_x(old), enabled);
        if enabled {
            if let Some(x) = pointer_x {
                new = self.min + ((x - track.left()) / track.width()).clamp(0.0, 1.0) * span;
                if self.min < 0.0 && new.abs() < 0.03 {
                    new = 0.0;
                }
            }
            if reset {
                new = if self.min == 0.0 { self.max } else { self.origin };
            }
            if response.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        response.id,
                        EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() },
                    )
                });
                ui.input(|i| {
                    let step = if i.modifiers.shift { large / 2.0 } else { small };
                    if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown) {
                        new = snap(new - step, small);
                    }
                    if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp) {
                        new = snap(new + step, small);
                    }
                    if i.key_pressed(Key::PageDown) {
                        new = snap(new - large, small);
                    }
                    if i.key_pressed(Key::PageUp) {
                        new = snap(new + large, small);
                    }
                    if i.key_pressed(Key::Home) {
                        new = self.min;
                    }
                    if i.key_pressed(Key::End) {
                        new = self.max;
                    }
                });
            }
            // Screen-reader actions (UI Automation RangeValue), in the reported scale.
            ui.input(|i| {
                use egui::accesskit::{Action, ActionData};
                let inc = i.num_accesskit_action_requests(response.id, Action::Increment) as f32;
                let dec = i.num_accesskit_action_requests(response.id, Action::Decrement) as f32;
                if inc != dec {
                    new = snap(new + (inc - dec) * small, small);
                }
                for req in i.accesskit_action_requests(response.id, Action::SetValue) {
                    if let Some(ActionData::NumericValue(v)) = req.data {
                        new = (v / self.a11y_scale) as f32;
                    }
                }
            });
            if response.hovered() {
                // The list must not scroll while adjusting.
                let notches: f32 = ui.input(|i| {
                    i.raw
                        .events
                        .iter()
                        .map(|e| match e {
                            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                                egui::MouseWheelUnit::Line => delta.y,
                                egui::MouseWheelUnit::Point => delta.y / 50.0,
                                egui::MouseWheelUnit::Page => delta.y * 5.0,
                            },
                            _ => 0.0,
                        })
                        .sum()
                });
                if notches != 0.0 {
                    new = snap(new + notches * self.wheel_step, small);
                }
                ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
        }
        new = new.clamp(self.min, self.max);
        if (new - old).abs() > f32::EPSILON {
            *self.value = new;
            response.mark_changed();
        }

        let painter = ui.painter();
        let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
        let fill = if self.muted { p.text_muted.gamma_multiply(0.6) } else { p.accent };
        let first = painter.rect_filled(track, CornerRadius::same(3), fade(p.track));
        let (a, b) = {
            let (x0, x1) = (to_x(self.origin), to_x(*self.value));
            (x0.min(x1), x0.max(x1))
        };
        painter.rect(
            Rect::from_min_max(pos2(a, track.top()), pos2(b, track.bottom())),
            CornerRadius::same(3),
            fade(fill),
            accent_stroke(if self.muted { Color32::TRANSPARENT } else { fade(p.accent_edge) }),
            StrokeKind::Inside,
        );
        if self.min < 0.0 {
            let cx = to_x(0.0);
            painter.vline(cx, (track.top() - 2.0)..=(track.bottom() + 2.0), Stroke::new(1.0, fade(p.text_muted)));
        }
        if let Some(level) = self.meter.filter(|l| *l > 0.003 && !self.muted) {
            let end = (track.left() + level.clamp(0.0, 1.0) * track.width()).min(to_x(*self.value));
            if p.high_contrast {
                let meter =
                    Rect::from_min_max(pos2(track.left(), track.bottom() + 2.0), pos2(end, track.bottom() + 4.0));
                painter.rect_filled(meter, CornerRadius::same(1), fade(p.accent));
            } else if end > track.left() {
                let meter = Rect::from_min_max(pos2(track.left(), track.top()), pos2(end, track.bottom()));
                painter.rect_filled(meter, CornerRadius::same(3), fade(theme::meter_tint(p)));
            }
        }
        let hot = ui.ctx().animate_bool_with_time_and_easing(
            response.id.with("hot"),
            response.hovered() || holding || response.has_focus(),
            ui.style().animation_time,
            theme::ease,
        );
        let center = pos2(to_x(*self.value), track.center().y);
        let radius = 8.0 + hot;
        let thumb = if p.dark { Color32::from_rgb(0xf4, 0xf4, 0xf8) } else { Color32::WHITE };
        if !p.high_contrast {
            painter.circle_filled(
                center + vec2(0.0, 1.0),
                radius + 0.5,
                Color32::from_black_alpha(if p.dark { 70 } else { 28 }),
            );
        }
        painter.circle_filled(center, radius, fade(thumb));
        if !p.dark || p.high_contrast {
            painter.circle_stroke(center, radius, Stroke::new(1.0, fade(p.border)));
        }
        let standard_rail = self.min == 0.0 || (self.min == -1.0 && self.meter.is_none());
        if standard_rail && self.max == 1.0 && self.origin == 0.0 {
            clear_controls::volume::record(ui, p, &response, rect, &clear_controls::volume::SLIDER, first, holding);
        }
        focus_ring(ui, rect, &response, p, 8);

        let value = *self.value as f64 * self.a11y_scale;
        let label = self.label.to_string();
        response.widget_info(|| WidgetInfo::slider(enabled, value.round(), &label));
        // Use the exposed range so UI Automation receives exact percentage steps.
        let (min, max) = (f64::from(self.min) * self.a11y_scale, f64::from(self.max) * self.a11y_scale);
        ui.ctx().accesskit_node_builder(response.id, |b| {
            use egui::accesskit::Action;
            b.set_min_numeric_value(min);
            b.set_max_numeric_value(max);
            b.set_numeric_value_step((max - min) / 100.0);
            b.set_numeric_value_jump((max - min) / 10.0);
            if enabled {
                b.add_action(Action::SetValue);
                b.add_action(Action::Increment);
                b.add_action(Action::Decrement);
            }
        });
        SliderResponse { response, holding, reset }
    }
}

/// The hairline of an accent fill. Most accents have none.
pub(super) fn accent_stroke(edge: Color32) -> Stroke {
    if edge.a() == 0 { Stroke::NONE } else { Stroke::new(1.0, edge) }
}

fn snap(v: f32, step: f32) -> f32 {
    (v / step).round() * step
}

/// Sets the accessible name of a widget that AccessKit would otherwise leave unnamed
/// (combo boxes, text fields), or renames one whose visible text is too short to be
/// meaningful to a screen reader.
pub fn set_name(ui: &Ui, response: &Response, name: &str) {
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
}

/// An unavailable slider has no numeric value, thumb or live meter.
pub fn unavailable_slider(ui: &mut Ui, look: &Look, label: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().max(60.0), 26.0), Sense::hover());
    let track = Rect::from_center_size(rect.center(), vec2((rect.width() - 16.0).max(10.0), 6.0));
    ui.painter().rect_filled(track, CornerRadius::same(3), look.p.text_muted.gamma_multiply(0.35));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, false, label));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_disabled();
    });
    response.on_disabled_hover_text("Not running. Volume and level meter unavailable.");
}

/// A square icon-only button with a tooltip and an accessible name.
pub fn icon_button(ui: &mut Ui, look: &Look, symbol: Symbol, label: &str, emphasized: Option<Color32>) -> Response {
    let p = &look.p;
    let size = look.m.button;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    let bg = if response.is_pointer_button_down_on() {
        p.surface_hover.gamma_multiply(1.4)
    } else if response.hovered() || response.has_focus() {
        p.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    let plate = painter.rect_filled(rect, CornerRadius::same(look.m.radius_inner), bg);
    let color = emphasized.unwrap_or(p.text);
    let color = if enabled { color } else { color.gamma_multiply(0.4) };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.56));
    paint_symbol(painter, icon_rect, symbol, color);
    let ring = paint_focus_ring(ui, rect, &response, p, look.m.radius_inner);
    clear_controls::icon(ui, plate, &response, bg, ring);
    let label_owned = label.to_string();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &label_owned));
    response.on_hover_text(label)
}

pub struct PickerItem<T> {
    /// Stable identity (a device ID), never a list position.
    pub value: T,
    pub label: String,
    pub selected: bool,
}

/// A combo box whose list is driven from the trigger: the trigger keeps keyboard focus, the
/// highlight is a stable item ID, and only Enter, Space or a click returns a choice.
pub fn picker<T: Clone + std::fmt::Debug + std::hash::Hash>(
    ui: &mut Ui,
    look: &Look,
    salt: egui::Id,
    name: &str,
    width: f32,
    text: egui::RichText,
    items: &[PickerItem<T>],
) -> (Response, Option<T>) {
    use egui::{Event, Popup, accesskit};
    let ctx = ui.ctx().clone();
    let button = ui.make_persistent_id(egui::IdSalt::new(salt));
    let popup = button.with("popup");
    let cursor_key = button.with("highlight");
    // The strong outline belongs to the keyboard. A pointer has the row fill and the check mark.
    let outline_key = button.with("outline");
    let item_id = |item: &PickerItem<T>| button.with(("option", &item.value));
    let selected = || items.iter().find(|i| i.selected).map(item_id);
    let was_open = egui::ComboBox::is_open(&ctx, button);
    let mut open = was_open;
    if open && (!ui.is_enabled() || items.is_empty()) {
        Popup::close_id(&ctx, popup);
        open = false;
    }
    // While the list is open the trigger owns the keyboard, however it was opened.
    if open && !ctx.memory(|m| m.has_focus(button)) {
        ctx.memory_mut(|m| m.request_focus(button));
    }
    let before = ctx.data(|d| d.get_temp::<egui::Id>(cursor_key));
    // Only a fresh list starts at the current device. If a highlighted device
    // disappears, leave that ID unmatched until an explicit navigation or click.
    let mut cursor = before.or_else(selected);
    let mut outline = ctx.data(|d| d.get_temp::<bool>(outline_key)).unwrap_or(false);
    let mut picked = None;
    if ctx.memory(|m| m.has_focus(button)) {
        ui.input_mut(|input| {
            input.events.retain(|event| {
                let Event::Key { key, pressed: true, repeat, .. } = event else { return true };
                let at = cursor.and_then(|c| items.iter().position(|i| item_id(i) == c));
                let last = items.len().saturating_sub(1);
                match key {
                    // A held key must neither pick nor reopen.
                    Key::Enter | Key::Space if *repeat => return false,
                    _ if !open => return true,
                    Key::Enter | Key::Space => {
                        picked = at.map(|i| items[i].value.clone());
                        open = false;
                    }
                    Key::ArrowDown => cursor = items.get(at.map_or(0, |i| (i + 1).min(last))).map(item_id),
                    Key::ArrowUp => cursor = items.get(at.map_or(last, |i| i.saturating_sub(1))).map(item_id),
                    Key::Home => cursor = items.first().map(item_id),
                    Key::End => cursor = items.last().map(item_id),
                    Key::Escape | Key::Tab => {
                        open = false;
                        return true;
                    }
                    _ => return true,
                }
                outline = true;
                false
            });
        });
        if was_open && !open {
            Popup::close_id(&ctx, popup);
        }
    }
    let moved = cursor != before;
    let mut active = None;
    let plate = clear_controls::mark(ui);
    let mut rows = clear_controls::MenuRows::default();
    let combo = egui::ComboBox::from_id_salt(salt)
        .width(width)
        .truncate()
        .icon(|ui, rect, visuals, _open| paint_symbol(ui.painter(), rect, Symbol::ChevronDown, visuals.fg_stroke.color))
        .selected_text(text)
        .show_ui(ui, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| n.set_role(accesskit::Role::ListBox));
            // egui takes the border off the padding of an idle row but draws none, so a row would
            // grow under the pointer, push the others down and bring up the scroll bar.
            ui.visuals_mut().widgets.inactive.bg_stroke.width = 0.0;
            for item in items {
                let id = item_id(item);
                // Not focusable: the trigger keeps focus and points at the active option.
                let r = ui
                    .push_id(id, |ui| {
                        ui.add(egui::Button::selectable(item.selected, item.label.as_str()).sense(Sense::CLICK))
                    })
                    .inner;
                if item.selected {
                    rows.selected = Some(r.rect);
                }
                if r.hovered() || r.is_pointer_button_down_on() {
                    rows.hovered = Some((r.rect, r.is_pointer_button_down_on()));
                }
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_role(accesskit::Role::ListBoxOption);
                    n.clear_toggled();
                    n.set_selected(item.selected);
                });
                if r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    cursor = Some(id);
                    outline = false;
                }
                if cursor == Some(id) {
                    active = Some(r.id);
                    if outline || look.p.high_contrast {
                        ui.painter().rect_stroke(
                            r.rect,
                            CornerRadius::same(look.m.radius_inner),
                            Stroke::new(2.0, look.p.focus),
                            StrokeKind::Inside,
                        );
                    }
                    if moved {
                        r.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                    }
                }
                if r.clicked() {
                    picked = Some(item.value.clone());
                }
            }
        });
    let response = combo.response;
    if picked.is_some() {
        Popup::close_id(&ctx, popup);
    }
    let open = egui::ComboBox::is_open(&ctx, button);
    if let Some(index) = plate {
        // A click can close the list after egui has painted it for this frame.
        clear_controls::picker(ui, index, &response, combo.inner.is_some(), rows);
    }
    if open {
        if !was_open {
            // Opened with a key, or by automation, which has no pointer either.
            outline = !ctx.input(|i| i.pointer.any_released());
        }
        ctx.data_mut(|d| {
            d.insert_temp(outline_key, outline);
            if let Some(c) = cursor {
                d.insert_temp(cursor_key, c);
            }
        });
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                button,
                EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() },
            );
        });
        // A newly created Area is non-interactive for its sizing pass. Settle it
        // before showing the open list so the next input cannot reach a slider.
        if !was_open {
            ctx.request_discard("device picker opened");
        }
        // Swallows the pointer and wheel everywhere outside the list until it closes.
        let shield = egui::Area::new(button.with("shield"))
            .order(egui::Order::Middle)
            .fixed_pos(ctx.content_rect().min)
            .fade_in(false)
            .show(&ctx, |ui| ui.allocate_rect(ctx.content_rect(), Sense::CLICK | Sense::DRAG))
            .inner;
        // egui closes a list on a click only, so a drag that starts outside needs its own exit.
        if shield.drag_stopped() {
            Popup::close_id(&ctx, popup);
            ctx.request_repaint();
        }
    } else {
        ctx.data_mut(|d| {
            d.remove::<egui::Id>(cursor_key);
            d.remove::<bool>(outline_key);
        });
    }
    ctx.accesskit_node_builder(response.id, |n| {
        n.set_label(name);
        n.set_has_popup(accesskit::HasPopup::Listbox);
        n.set_expanded(open);
        if let Some(active) = active.filter(|_| open) {
            n.set_active_descendant(active.accesskit_id());
        }
    });
    (response, picked)
}

/// A full-width settings row with a label (and optional description) and a switch.
pub fn toggle_row(ui: &mut Ui, look: &Look, on: &mut bool, label: &str, description: Option<&str>) -> Response {
    let p = &look.p;
    let width = ui.available_width();
    // Text column leaves room for the switch; descriptions wrap instead of running under it.
    let text_w = (width - 64.0).max(80.0);
    let desc_galley = description.map(|d| {
        let mut job = egui::text::LayoutJob::simple(d.to_string(), FontId::proportional(12.0), p.text_muted, text_w);
        job.halign = egui::Align::LEFT;
        ui.painter().layout_job(job)
    });
    let height = match &desc_galley {
        Some(g) => 24.0 + g.size().y + 8.0,
        None => 32.0,
    };
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let enabled = ui.is_enabled();
    if response.clicked() && enabled {
        *on = !*on;
        response.mark_changed();
    }
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect.expand2(vec2(4.0, 0.0)), CornerRadius::same(look.m.radius_inner), p.surface_hover);
    }
    let text = if enabled { p.text } else { p.text_disabled };
    let left = rect.left() + 2.0;
    if let Some(galley) = desc_galley {
        painter.text(pos2(left, rect.top() + 4.0), Align2::LEFT_TOP, label, FontId::proportional(14.0), text);
        painter.galley(pos2(left, rect.top() + 24.0), galley, p.text_muted);
    } else {
        painter.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), text);
    }
    let t = ui.ctx().animate_bool_with_time_and_easing(response.id, *on, ui.style().animation_time, theme::ease);
    let track = Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(44.0, 24.0));
    let track_r = CornerRadius::same(12);
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    let center = pos2(egui::lerp(track.left() + 12.0..=track.right() - 12.0, t), track.center().y);
    if p.high_contrast {
        painter.rect_filled(track, track_r, lerp_color(Color32::BLACK, fade(p.accent), t));
        if !*on {
            painter.rect_stroke(track, track_r, Stroke::new(1.5, p.border), StrokeKind::Inside);
        }
        painter.circle_filled(center, 10.0, if *on { p.on_accent } else { Color32::WHITE });
    } else {
        // Flat fills only: a track, a thumb and its soft shadow, like the volume rail.
        let off_edge = if p.dark { Color32::TRANSPARENT } else { Color32::from_black_alpha(38) };
        let edge = accent_stroke(fade(lerp_color(off_edge, p.accent_edge, t)));
        let fill = fade(lerp_color(p.switch_off, p.accent, t));
        let first = painter.rect(track, track_r, fill, edge, StrokeKind::Inside);
        let thumb = if p.dark { Color32::from_rgb(0xf4, 0xf4, 0xf8) } else { Color32::WHITE };
        let on_thumb = if theme::is_pale(p.accent) { Color32::from_rgb(0x16, 0x16, 0x1d) } else { thumb };
        let shadow = Color32::from_black_alpha(if p.dark { 70 } else { 28 });
        painter.circle_filled(center + vec2(0.0, 1.0), 10.5, shadow);
        painter.circle_filled(center, 10.0, fade(lerp_color(thumb, on_thumb, t)));
        if !p.dark {
            painter.circle_stroke(center, 10.0, Stroke::new(1.0, fade(p.border)));
        }
        // The volume thumb's lens, sized for this track. Keys and automation never lift it.
        let holding = response.is_pointer_button_down_on() && response.contains_pointer();
        clear_controls::volume::record(ui, p, &response, track, &clear_controls::volume::SWITCH, first, holding);
    }
    focus_ring(ui, rect, &response, p, look.m.radius_inner);
    let (label_owned, selected) = (label.to_string(), *on);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, selected, &label_owned));
    // The description is painted, so give assistive technology the same text.
    if let Some(description) = description {
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_description(description));
    }
    response
}

/// Resolve all inputs first. Otherwise the previous option can still be marked
/// selected in the AccessKit tree for the frame that commits a click.
fn segment_responses<'a, T: PartialEq + Copy>(
    ui: &Ui,
    rect: Rect,
    value: &mut T,
    options: impl ExactSizeIterator<Item = (T, &'a str)> + Clone,
    id: impl Fn(usize) -> egui::Id,
) -> (Vec<Response>, usize) {
    let mut responses = Vec::with_capacity(options.len());
    let width = rect.width() / options.len().max(1) as f32;
    for (i, (opt, _)) in options.clone().enumerate() {
        let min = pos2(rect.left() + width * i as f32, rect.top());
        let seg = Rect::from_min_size(min, vec2(width, rect.height())).shrink(2.0);
        let response = ui.interact(seg, id(i), Sense::click());
        if response.clicked() && response.enabled() {
            *value = opt;
        }
        responses.push(response);
    }
    let mut index = 0;
    for (i, ((opt, label), response)) in options.zip(&responses).enumerate() {
        let selected = opt == *value;
        if selected {
            index = i;
        }
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, response.enabled(), selected, label));
    }
    (responses, index)
}

fn pill_rect(rect: Rect, width: f32, position: f32) -> Rect {
    let x = (rect.left() + width * position + 2.0).round();
    Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2((width - 4.0).round().max(8.0), rect.height() - 4.0))
}

/// Dark glass sinks the group a little instead of lighting it, with or without the optics. That
/// leaves the light to the pill.
pub(super) fn group_fill(p: &Palette, fill: Color32, clear: bool) -> Color32 {
    if p.glass && p.dark {
        Color32::from_black_alpha(5)
    } else if clear {
        fill.gamma_multiply(0.3)
    } else {
        fill
    }
}

/// The backing of a group of segments. Under refractive controls it is only a breath of tint:
/// the pill and the labels carry the control, and the segments keep their full targets.
fn group_backing(painter: &egui::Painter, p: &Palette, rect: Rect, radius: CornerRadius, fill: Color32, clear: bool) {
    let fill = group_fill(p, fill, clear);
    let outline = if clear { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    painter.rect(rect, radius, fill, outline, StrokeKind::Inside);
}

/// The fills of the selected pill and of a segment under the pointer. Light glass keeps a solid
/// white pill without the optics; with them it is as translucent as the controls around it.
pub(super) fn segment_fills(p: &Palette, clear: bool) -> (Color32, Color32) {
    if !clear || p.dark {
        return (p.selection, p.surface_hover);
    }
    // White on a pale card saturates soon, so a hovered segment needs more distance there.
    let selected = p.selection.gamma_multiply(0.6);
    (selected, selected.gamma_multiply(0.35))
}

/// Ink of a segment's label. The pill's own ink covers every label the pill can still touch while
/// it slides. Dark glass also brightens the label of a held segment, whose lens catches the light;
/// light glass has contrast to spare.
pub(super) fn segment_ink(p: &Palette, index: usize, selected: usize, position: f32, lift: f32) -> Color32 {
    if index == selected || (position - index as f32).abs() < 0.999 {
        p.selection_text
    } else if p.dark {
        lerp_color(p.text_muted, p.text, lift)
    } else {
        p.text_muted
    }
}

/// High contrast keeps its yellow pill in a disabled group, where the disabled grey would vanish.
fn disabled_segment_ink(p: &Palette, selected: bool) -> Color32 {
    if p.high_contrast && selected {
        p.selection_text.gamma_multiply(0.75)
    } else {
        p.text_disabled.gamma_multiply(0.6)
    }
}

/// The plates under a group of segments: one pill that slides to the selected option, and the
/// plate of any other segment while the pointer is on it. A held segment lifts into a lens, and
/// the pill takes that lens over as it arrives.
fn segment_plates(
    ui: &Ui,
    look: &Look,
    group: (egui::Id, Rect),
    responses: &[Response],
    selected: usize,
    position: f32,
    alpha: f32,
) {
    use clear_controls::{Finish, lift, plate};
    let p = &look.p;
    let radius = CornerRadius::same(look.m.radius_inner.saturating_sub(2).max(4));
    let painter = ui.painter();
    let (selected_fill, hover_fill) = segment_fills(p, clear_controls::collecting(ui));
    let mut carried = 0.0;
    for (i, r) in responses.iter().enumerate() {
        let near = (1.0 - (position - i as f32).abs()).clamp(0.0, 1.0);
        let lift = lift(ui, r);
        carried += lift * near;
        if lift > 0.0 && near < 1.0 {
            let finish = Finish { fill: hover_fill, edge: p.border };
            plate(ui, r.id, painter, r.rect, radius, finish, lift, alpha * (1.0 - near));
        } else if i != selected && near == 0.0 && r.hovered() {
            // Under the leaving pill the two fills would add up and wash out its label.
            painter.rect_filled(r.rect, radius, hover_fill.gamma_multiply(alpha));
        }
    }
    let (id, rect) = group;
    let pill = pill_rect(rect, rect.width() / responses.len().max(1) as f32, position);
    let edge = if p.high_contrast { p.accent } else { p.border };
    let finish = Finish { fill: selected_fill, edge };
    plate(ui, id.with("pill"), painter, pill, radius, finish, carried.min(1.0), alpha);
}

/// A segmented control with a neutral sliding pill; returns `true` when the value changed.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    look: &Look,
    value: &mut T,
    options: &[(T, &str)],
    width: f32,
) -> bool {
    let p = &look.p;
    let height = 30.0;
    let (rect, container) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let enabled = ui.is_enabled();
    let outer_r = CornerRadius::same(look.m.radius_inner);
    let inner_px = look.m.radius_inner.saturating_sub(2).max(4);
    group_backing(ui.painter(), p, rect, outer_r, p.surface, clear_controls::collecting(ui));
    let old = *value;
    let (responses, selected_idx) =
        segment_responses(ui, rect, value, options.iter().copied(), |i| container.id.with(("segment", i)));
    // High contrast has black ink on a yellow pill. A sliding pill would leave black on black.
    let duration = if p.high_contrast { 0.0 } else { ui.style().animation_time };
    let anim_idx = ui.ctx().animate_value_with_time(container.id.with("seg_pill"), selected_idx as f32, duration);
    segment_plates(ui, look, (container.id, rect), &responses, selected_idx, anim_idx, 1.0);

    for (i, ((_, label), response)) in options.iter().zip(responses).enumerate() {
        let seg = response.rect;
        let painter = ui.painter();
        let color = if enabled {
            segment_ink(p, i, selected_idx, anim_idx, clear_controls::lift(ui, &response))
        } else {
            disabled_segment_ink(p, i == selected_idx)
        };
        painter.text(seg.center(), Align2::CENTER_CENTER, *label, semibold(13.0), color);
        focus_ring(ui, seg, &response, p, inner_px);
    }
    *value != old
}

/// What the user asked of the window controls this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    None,
    Close,
    Minimize,
    Zoom,
}

/// State of the window that the controls reflect.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowControlsState {
    pub focused: bool,
    pub maximized: bool,
    /// Pointer over or pressing the zoom control (its input arrives as non-client messages).
    pub zoom_hovered: bool,
    pub zoom_pressed: bool,
}

const LIGHT_DIAMETER: f32 = 12.0;
const LIGHT_GAP: f32 = 8.0;
pub const LIGHT_PITCH: f32 = LIGHT_DIAMETER + LIGHT_GAP;
pub const LIGHT_TARGET_HEIGHT: f32 = 28.0;
pub const LIGHTS_WIDTH: f32 = LIGHT_PITCH * 3.0;

pub fn window_control_rects(left_center: Pos2) -> [Rect; 3] {
    std::array::from_fn(|i| {
        let center = left_center + vec2(i as f32 * LIGHT_PITCH, 0.0);
        Rect::from_center_size(center, vec2(LIGHT_PITCH, LIGHT_TARGET_HEIGHT))
    })
}

pub fn window_controls(ui: &Ui, left_center: Pos2, maximized: bool) -> [Response; 3] {
    let names = ["Close", "Minimize", if maximized { "Restore" } else { "Maximize" }];
    let rects = window_control_rects(left_center);
    std::array::from_fn(|i| {
        let response = ui.interact(rects[i], ui.id().with(("window_control", i)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, names[i]));
        response
    })
}

/// Paints the two glass reflection arcs on a window control light.
fn paint_window_arcs(painter: &egui::Painter, center: Pos2, inactive: bool) {
    let divisor = if inactive { 2 } else { 1 };
    for (side, alpha, width) in [(-1.0_f32, 88_u8, 1.0_f32), (1.0, 32, 1.4)] {
        let points = (-5..=5)
            .map(|j| {
                let a = j as f32 * 0.14;
                center + vec2(a.sin(), side * a.cos()) * 4.1
            })
            .collect();
        painter.add(Shape::line(points, Stroke::new(width, Color32::from_white_alpha(alpha / divisor))));
    }
}

pub fn paint_window_controls(
    ui: &Ui,
    look: &Look,
    responses: &[Response; 3],
    state: WindowControlsState,
) -> WindowAction {
    let p = &look.p;
    let colors =
        [Color32::from_rgb(0xff, 0x5f, 0x57), Color32::from_rgb(0xfe, 0xbc, 0x2e), Color32::from_rgb(0x28, 0xc8, 0x40)];
    let rims =
        [Color32::from_rgb(0xe0, 0x44, 0x3e), Color32::from_rgb(0xde, 0xa1, 0x23), Color32::from_rgb(0x1a, 0xab, 0x29)];
    let glyphs =
        [Color32::from_rgb(0x4d, 0x00, 0x00), Color32::from_rgb(0x99, 0x57, 0x00), Color32::from_rgb(0x00, 0x65, 0x00)];
    let live = p.glass && !p.high_contrast && clear_controls::collecting(ui);
    let reflective = p.glass && !p.high_contrast && (live || p.material == Material::LiquidGlass);
    let group_hover =
        state.zoom_hovered || state.zoom_pressed || responses.iter().any(|r| r.hovered() || r.has_focus());
    let painter = ui.painter();
    for (i, response) in responses.iter().enumerate() {
        let center = response.rect.center();
        let hovered = if i == 2 { state.zoom_hovered } else { response.hovered() };
        let pressed = if i == 2 { state.zoom_pressed } else { response.is_pointer_button_down_on() };
        // A native pointer message may be the first paint in several seconds.
        // Time from the target change, not from the previous paint.
        let motion = live && ui.style().animation_time > 0.0;
        let t = ui.ctx().animate_value_with_time(
            response.id.with("light-hover"),
            if motion && hovered && !pressed { 1.0 } else { 0.0 },
            if motion { 0.12 } else { 0.0 },
        );
        let hover = t * t * (3.0 - 2.0 * t);
        let radius = LIGHT_DIAMETER / 2.0 + 0.25 * hover;
        let glyph_color = if p.high_contrast {
            let (fill, glyph) = if pressed { (p.text, p.surface) } else { (p.surface, p.text) };
            let ring_width = if hovered && !pressed { 2.0 } else { 1.0 };
            painter.circle(center, radius - ring_width / 2.0, fill, Stroke::new(ring_width, p.border));
            glyph
        } else {
            let (fill, rim) = if state.focused || group_hover {
                (colors[i], rims[i])
            } else if p.dark {
                (Color32::from_rgb(0x4d, 0x4d, 0x4f), Color32::from_rgb(0x3a, 0x3a, 0x3c))
            } else {
                (Color32::from_gray(0xdc), Color32::from_gray(0xc4))
            };
            let fill = if pressed { fill.lerp_to_gamma(Color32::BLACK, 0.18) } else { fill };
            let ring_width = 0.75;
            painter.circle(center, radius - ring_width / 2.0, fill, Stroke::new(ring_width, rim));
            if reflective && !pressed {
                paint_window_arcs(painter, center + vec2(0.18, -0.15) * hover, !state.focused && !group_hover);
            }
            glyphs[i]
        };
        if group_hover || p.high_contrast {
            paint_window_glyph(painter, center, i, state.maximized, glyph_color);
        }
        if response.gained_focus() {
            response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        }
        if response.has_focus() {
            let focus_radius = LIGHT_DIAMETER / 2.0 + 2.0;
            if reflective {
                painter.circle_stroke(center, focus_radius, Stroke::new(3.0, p.surface_strong));
            }
            painter.circle_stroke(center, focus_radius, Stroke::new(1.0, p.focus));
        }
    }
    match responses.iter().position(Response::clicked) {
        Some(0) => WindowAction::Close,
        Some(1) => WindowAction::Minimize,
        Some(_) => WindowAction::Zoom,
        None => WindowAction::None,
    }
}

fn paint_window_glyph(painter: &egui::Painter, c: Pos2, which: usize, maximized: bool, color: Color32) {
    let stroke = Stroke::new(1.2, color);
    let d = 2.6;
    match which {
        0 => {
            painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], stroke);
            painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], stroke);
        }
        1 => {
            painter.line_segment([c + vec2(-3.2, 0.0), c + vec2(3.2, 0.0)], stroke);
        }
        _ => {
            // Two corner triangles: pointing outward to maximize, inward to restore.
            let tl = if maximized {
                vec![c + vec2(-0.8, -0.8), c + vec2(-3.8, -0.8), c + vec2(-0.8, -3.8)]
            } else {
                vec![c + vec2(-3.0, -3.0), c + vec2(0.5, -3.0), c + vec2(-3.0, 0.5)]
            };
            let br: Vec<Pos2> = tl.iter().map(|pt| c - (*pt - c)).collect();
            painter.add(PathShape::convex_polygon(tl, color, Stroke::NONE));
            painter.add(PathShape::convex_polygon(br, color, Stroke::NONE));
        }
    }
}

pub const DOCK_HEIGHT: f32 = 36.0;

/// Draws the dock and returns the bounds of its visible controls for native hit testing.
pub fn top_dock_menu<T: PartialEq + Copy>(
    ui: &mut Ui,
    look: &Look,
    value: &mut T,
    options: &[(T, Symbol, &str)],
    width: f32,
) -> Option<Rect> {
    let p = &look.p;
    let height = DOCK_HEIGHT;
    let (rect, bar_resp) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let segment_id = |i| bar_resp.id.with(("dock_seg", i));
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let pointer_in_zone = pointer_pos.is_some_and(|pt| rect.expand2(vec2(20.0, 10.0)).contains(pt));
    let focused = ui.input(|i| i.focused) && ui.memory(|mem| (0..options.len()).any(|i| mem.has_focus(segment_id(i))));
    let duration = if p.high_contrast { 0.0 } else { ui.style().animation_time };
    let reveal_t = theme::ease(ui.ctx().animate_value_with_time(
        bar_resp.id.with("reveal"),
        if pointer_in_zone || focused { 1.0 } else { 0.0 },
        duration,
    ));
    let collapsed_width = 116.0_f32.min(rect.width());
    let expanded = (reveal_t > 0.01).then(|| {
        let w = egui::lerp(collapsed_width..=rect.width(), reveal_t);
        let h = egui::lerp(28.0..=height, reveal_t);
        Rect::from_center_size(rect.center(), vec2(w, h))
    });

    let enabled = ui.is_enabled();
    let n = options.len().max(1) as f32;
    let seg_w = rect.width() / n;
    let outer_px = look.m.radius_inner;
    let outer_r = CornerRadius::same(outer_px);
    let inner_px = look.m.radius_inner.saturating_sub(2).max(4);

    let painter = ui.painter().clone();
    let clip = ui.clip_rect();
    let clear = clear_controls::collecting(ui);
    // Keep all segments reachable by keyboard and UIA, and clip pointer input to the painted dock.
    ui.set_clip_rect(clip.intersect(expanded.unwrap_or(Rect::NOTHING)));
    let (responses, selected_idx) =
        segment_responses(ui, rect, value, options.iter().map(|&(opt, _, label)| (opt, label)), segment_id);

    if focused != responses.iter().any(Response::has_focus) {
        ui.ctx().request_repaint();
    }

    let mut visible = expanded.unwrap_or(Rect::NOTHING);
    if reveal_t < 0.99
        && let Some(&(_, active_sym, active_label)) = options.get(selected_idx).or_else(|| options.first())
    {
        let collapsed_alpha = (1.0 - reveal_t).clamp(0.0, 1.0);
        let text_color = (if enabled { p.text } else { p.text_disabled }).gamma_multiply(collapsed_alpha);
        let galley = painter.layout_no_wrap(active_label.to_string(), semibold(12.5), text_color);
        let pill_w = (116.0_f32).max(galley.size().x + 42.0).min(rect.width());
        let trigger = Rect::from_center_size(rect.center(), vec2(pill_w, 28.0));
        visible = visible.union(trigger);
        let trigger_r = CornerRadius::same(14);

        let finish = clear_controls::Finish { fill: p.dock, edge: p.border };
        clear_controls::plate(ui, bar_resp.id, &painter, trigger, trigger_r, finish, 0.0, collapsed_alpha);

        let content_w = 14.0 + 6.0 + galley.size().x;
        let left_x = (trigger.center().x - content_w * 0.5).round();
        let sym_rect = Rect::from_center_size(pos2(left_x + 7.0, trigger.center().y), Vec2::splat(14.0));
        paint_symbol(&painter, sym_rect, active_sym, text_color);
        painter.galley(pos2(left_x + 20.0, (trigger.center().y - galley.size().y * 0.5).round()), galley, text_color);
    }

    if let Some(dock_rect) = expanded {
        let alpha = reveal_t.clamp(0.0, 1.0);

        let mut backing = painter.clone();
        backing.multiply_opacity(alpha);
        group_backing(&backing, p, dock_rect, outer_r, p.dock, clear);

        let dock_painter = ui.painter();
        let anim_idx = ui.ctx().animate_value_with_time(bar_resp.id.with("dock_pill"), selected_idx as f32, duration);
        segment_plates(ui, look, (bar_resp.id.with("dock"), rect), &responses, selected_idx, anim_idx, alpha);

        for (i, (_, sym, label)) in options.iter().enumerate() {
            let seg = responses[i].rect;
            let resp = &responses[i];
            let target_mag = if resp.has_focus() {
                1.0
            } else if pointer_in_zone && let Some(pt) = pointer_pos {
                let dist = ((pt.x - seg.center().x).abs() / (seg_w * 1.25)).clamp(0.0, 1.0);
                0.5 * (1.0 + (dist * std::f32::consts::PI).cos())
            } else {
                0.0
            };
            let mag = ui.ctx().animate_value_with_time(bar_resp.id.with(("mag", i)), target_mag, duration);

            let base_color = if !enabled {
                disabled_segment_ink(p, i == selected_idx)
            } else {
                let ink = segment_ink(p, i, selected_idx, anim_idx, clear_controls::lift(ui, resp));
                if ink == p.selection_text { ink } else { lerp_color(ink, p.text, (mag - 0.2) / 0.8) }
            };
            let color = base_color.gamma_multiply(alpha);
            let galley = dock_painter.layout_no_wrap((*label).to_string(), semibold(13.0), color);
            let mag = mag * 0.45;
            let icon_size = 13.0 + 6.0 * mag;
            let gap = 5.0;
            let group_w = 13.0 + gap + galley.size().x;
            let base_left = (seg.center().x - group_w * 0.5).round();
            let icon_center = pos2((base_left + 6.5 - 1.5 * mag).round(), (seg.center().y - 4.5 * mag).round());
            let text_pos = pos2(
                (base_left + 13.0 + gap + 1.5 * mag).round(),
                (seg.center().y - galley.size().y * 0.5 - 1.5 * mag).round(),
            );

            // A single physical pixel of travel stays legible even with a completely flat source.
            let travel = if resp.is_pointer_button_down_on() {
                vec2(0.0, ui.ctx().pixels_per_point().recip())
            } else {
                Vec2::ZERO
            };
            paint_symbol(
                dock_painter,
                Rect::from_center_size(icon_center + travel, Vec2::splat(icon_size)),
                *sym,
                color,
            );
            dock_painter.galley(text_pos + travel, galley, color);
            focus_ring(ui, seg.shrink(2.0), resp, p, inner_px);
        }
    }

    ui.set_clip_rect(clip);
    let visible = visible.intersect(clip);
    visible.is_positive().then_some(visible)
}

/// Generic app tile used when no icon could be retrieved: a rounded square with
/// a calm tonal fill and the app's initial or vector symbol.
pub fn fallback_tile(ui: &Ui, rect: Rect, name: &str, look: &Look, symbol: Option<Symbol>) {
    let painter = ui.painter();
    let r = CornerRadius::same((rect.width() * 0.24) as u8);
    if let Some(sym) = symbol {
        painter.rect_filled(rect, r, look.p.accent_soft);
        painter.rect_stroke(rect, r, Stroke::new(1.0, look.p.border), StrokeKind::Inside);
        paint_symbol(painter, rect.shrink(rect.width() * 0.22), sym, look.p.accent_ink);
        return;
    }
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let base = egui::ecolor::Hsva::new(
        hue as f32 / 360.0,
        if look.p.dark { 0.38 } else { 0.45 },
        if look.p.dark { 0.56 } else { 0.54 },
        1.0,
    );
    painter.rect_filled(rect, r, Color32::from(base));
    painter.rect_stroke(rect, r, Stroke::new(1.0, Color32::from_white_alpha(24)), StrokeKind::Inside);
    let initial: String =
        name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    painter.text(rect.center(), Align2::CENTER_CENTER, initial, semibold(rect.width() * 0.5), Color32::WHITE);
}

/// A rounded surface used to group related controls.
pub fn card(look: &Look) -> egui::Frame {
    let pad = if look.m.row_height > 46.0 { 12 } else { 8 };
    egui::Frame::NONE
        .fill(look.p.card)
        .stroke(Stroke::new(1.0, look.p.border))
        .corner_radius(CornerRadius::same(look.m.radius))
        .inner_margin(egui::Margin::same(pad))
}

/// Draws a subtle 1 px top-edge inner specular highlight on a card when not in high-contrast mode.
pub fn card_highlight(ui: &Ui, look: &Look, rect: Rect) {
    if look.p.high_contrast {
        return;
    }
    let inset = f32::from(look.m.radius);
    if rect.width() > inset * 2.0 + 4.0 {
        ui.painter().hline(
            (rect.left() + inset)..=(rect.right() - inset),
            rect.top() + 1.0,
            Stroke::new(1.0, look.p.highlight),
        );
    }
}

/// Hairline separator between rows inside a card.
pub fn row_divider(ui: &mut Ui, look: &Look) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    ui.painter().hline(rect.left()..=rect.right(), rect.center().y, Stroke::new(1.0, look.p.border));
}

pub fn percent_label(ui: &mut Ui, look: &Look, text: &str, dim: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(42.0, look.m.button), Sense::hover());
    let color = if dim { look.p.text_muted } else { look.p.text };
    ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, text, semibold(13.0), color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Accent, Density, MIN_WIDTH, Style};
    use crate::ui::test_support::{Harness, past_right_edge, unnamed};

    fn collect_shapes(shape: &egui::epaint::Shape, fills: &mut Vec<(Rect, Color32)>, texts: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Vec(list) => {
                for s in list {
                    collect_shapes(s, fills, texts);
                }
            }
            egui::epaint::Shape::Rect(r) => fills.push((r.rect, r.fill)),
            egui::epaint::Shape::Text(t) => texts.push(t.galley.text().to_owned()),
            _ => {}
        }
    }

    #[test]
    fn scrim_paints_nothing_for_classic_and_high_contrast() {
        let harness = Harness::new(Density::Comfortable);
        let cases = [
            ("classic dark", theme::palette(true, false, Accent::Violet, false)),
            ("classic light", theme::palette(false, false, Accent::Violet, false)),
            ("melted dark glass", theme::styled_palette(Style::LiquidGlass, true, true, Accent::Violet, false)),
            ("melted light glass", theme::styled_palette(Style::LiquidGlass, false, true, Accent::Violet, false)),
            ("high contrast", theme::palette(true, false, Accent::Violet, true)),
        ];
        for (name, p) in cases {
            assert_eq!(p.scrim, Color32::TRANSPARENT, "{name}");
            let look = Look { p, ..harness.look };
            let output = harness.ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 200.0))),
                    ..Default::default()
                },
                |ui| {
                    let scrim = Scrim::begin(ui, &look.p);
                    scrim.end(ui, &look, Rect::from_min_size(Pos2::ZERO, vec2(40.0, 20.0)));
                },
            );
            assert!(output.shapes.is_empty(), "{name}: Scrim painted {} shapes", output.shapes.len());
            output.drop_without_applying_deltas();
        }

        let p = theme::styled_palette(Style::LiquidGlass, true, false, Accent::Violet, false);
        let look = Look { p, ..harness.look };
        assert_ne!(look.p.scrim, Color32::TRANSPARENT);
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 30.0));
        let output = harness.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                let scrim = Scrim::begin(ui, &look.p);
                scrim.end(ui, &look, rect);
            },
        );
        assert_eq!(output.shapes.len(), 1, "Melted must reserve exactly one backing shape");
        match &output.shapes[0].shape {
            egui::epaint::Shape::Rect(r) => {
                assert_eq!(r.rect, rect.expand2(vec2(8.0, 4.0)));
                assert_eq!(r.corner_radius, CornerRadius::same(look.m.radius_inner));
                assert_eq!(r.fill, look.p.scrim);
                assert_eq!(r.stroke, Stroke::NONE);
            }
            other => panic!("expected a rounded rect, got {other:?}"),
        }
        output.drop_without_applying_deltas();
    }

    #[test]
    fn scrim_keeps_its_rounded_top_inside_a_scroll_area() {
        let harness = Harness::new(Density::Compact);
        let look =
            Look { p: theme::styled_palette(Style::LiquidGlass, true, false, Accent::Violet, false), ..harness.look };
        assert_ne!(look.p.scrim, Color32::TRANSPARENT, "only a solid window has a backing");
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 200.0))),
            ..Default::default()
        };
        let output = harness.ctx.run_ui(input, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin::same(look.m.pad as i8)).show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let scrim = Scrim::begin(ui, &look.p);
                    let label = ui.label("Outputs");
                    scrim.end(ui, &look, label.rect);
                });
            });
        });
        let backing = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == look.p.scrim => Some((r.rect, s.clip_rect)),
            _ => None,
        });
        output.drop_without_applying_deltas();
        let (rect, clip) = backing.expect("one backing");
        assert!(clip.contains_rect(rect), "{rect:?} is cut by {clip:?}");
        assert!(rect.min.x >= 0.0, "the backing must stay inside the window: {rect:?}");
    }

    #[test]
    fn selected_segments_stay_translucent_and_stronger_than_a_hovered_one() {
        for style in [Style::Classic, Style::LiquidGlass] {
            for dark in [false, true] {
                let p = theme::styled_palette(style, dark, true, Accent::Violet, false);
                assert_eq!(segment_fills(&p, false), (p.selection, p.surface_hover), "stock is unchanged");
                let (selected, hovered) = segment_fills(&p, true);
                assert!(selected.a() <= 160, "dark={dark}: the pill hides the material, {selected:?}");
                // Grey of Acrylic over windows from black to white, as measured on Windows 11.
                for gray in if dark { 0..=146 } else { 137..=255 } {
                    let row = Color32::from_gray(gray).blend(p.base);
                    // The groups of the settings page lie on a card, the dock on the bare window.
                    let places = [(row.blend(p.card), p.surface), (row, p.dock)];
                    // The same options without the optics, inside an outline.
                    for (ground, tint) in places {
                        let group = ground.blend(group_fill(&p, tint, false));
                        for (ink, fill) in [(p.selection_text, p.selection), (p.text_muted, p.surface_hover)] {
                            let ratio = contrast_ratio(ink, group.blend(fill));
                            assert!(ratio >= 4.5, "{style:?} dark={dark}, Acrylic {gray}, no optics: {ratio:.2}");
                        }
                    }
                    for (ground, tint) in places {
                        let group = ground.blend(group_fill(&p, tint, true));
                        let label = format!("{style:?} dark={dark}, Acrylic {gray}");
                        assert!(group.r().abs_diff(ground.r()) <= 24, "{label}: the bar shows, {ground:?} {group:?}");
                        for (name, ink, fill) in [
                            ("selected", p.selection_text, selected),
                            ("hovered", p.text_muted, hovered),
                            ("resting", p.text_muted, Color32::TRANSPARENT),
                        ] {
                            let ratio = contrast_ratio(ink, group.blend(fill));
                            assert!(ratio >= 4.5, "{label}: {name} label {ratio:.2} on {:?}", group.blend(fill));
                        }
                        let step = |fill: Color32| group.blend(fill).r().abs_diff(group.r());
                        assert!(step(hovered) < step(selected) || !dark && gray > 200, "{label}: hover looks selected");
                    }
                }
            }
        }
    }

    /// The pill needs a moment to reach the option that was clicked. Until it has gone, the label
    /// it leaves behind still lies on it.
    #[test]
    fn labels_stay_readable_while_the_pill_slides_past_them() {
        let options = [(0usize, Symbol::Gear, "Alpha"), (1, Symbol::Gear, "Beta"), (2, Symbol::Gear, "Gamma")];
        let segments = options.map(|(value, _, label)| (value, label));
        for (style, dark, is_dock, keyboard) in [Style::Classic, Style::LiquidGlass]
            .into_iter()
            .flat_map(|s| [(s, true, false), (s, true, true), (s, false, false), (s, false, true)])
            .flat_map(|(s, dark, dock)| [(s, dark, dock, false), (s, dark, dock, true)])
        {
            let mut harness = Harness::new(Density::Comfortable);
            harness.look.p = theme::styled_palette(style, dark, true, Accent::Violet, false);
            let look = harness.look;
            let p = look.p;
            theme::apply(&harness.ctx, &p, &look.m, true);
            let ground = Color32::from_gray(if dark { 146 } else { 137 }).blend(p.base);
            let ground = if is_dock { ground } else { ground.blend(p.card) };
            let mut value = 0;
            // With the keyboard, the pointer stays on the option that the pill leaves.
            let at = pos2(if keyboard { 55.0 } else { 280.0 }, 16.0);
            let key = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let (mut worst, mut covered) = (f32::MAX, 0);
            for step in 0..60 {
                let event = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(330.0, 200.0))),
                    time: Some(step as f64 / 60.0),
                    events: match step {
                        1 => vec![egui::Event::PointerMoved(at)],
                        2..=4 if keyboard => vec![key(egui::Key::Tab)],
                        31 if keyboard => vec![key(egui::Key::Space)],
                        30 if !keyboard => vec![event(true)],
                        31 if !keyboard => vec![event(false)],
                        _ => vec![],
                    },
                    ..Default::default()
                };
                let mut output = harness.ctx.run_ui(input, |ui| {
                    if is_dock {
                        top_dock_menu(ui, &look, &mut value, &options, 330.0);
                    } else {
                        segmented(ui, &look, &mut value, &segments, 330.0);
                    }
                });
                output.textures_delta.clear();
                assert_eq!(value, if step < 31 { 0 } else { 2 });
                let shapes: Vec<_> = output.shapes.into_iter().map(|s| s.shape).collect();
                let pill = shapes.iter().find_map(|s| match s {
                    egui::epaint::Shape::Rect(r) if r.fill == p.selection => Some(r.rect),
                    _ => None,
                });
                for (i, shape) in shapes.iter().enumerate() {
                    let egui::epaint::Shape::Text(text) = shape else { continue };
                    let under = pill.map(|r| r.intersect(text.visual_bounding_rect())).filter(|r| r.is_positive());
                    if let Some(under) = under.filter(|_| step >= 30) {
                        // Everything painted there before the label, from the group to the pill.
                        let layers = shapes[..i].iter().fold(ground, |below, s| match s {
                            egui::epaint::Shape::Rect(r) if r.rect.contains(under.center()) => below.blend(r.fill),
                            _ => below,
                        });
                        let ink = text.galley.job.sections[0].format.color;
                        covered += 1;
                        worst = worst.min(contrast_ratio(ink, layers));
                    }
                }
            }
            let label = format!("{style:?} dark={dark} dock={is_dock} keyboard={keyboard}");
            assert!(covered > 30, "{label}: the pill met {covered} labels");
            assert!(worst >= 4.5, "{label}: a label on the moving pill has {worst:.2}");
        }
    }

    /// High contrast keeps the yellow pill of a disabled group. The colors are read before egui fades it.
    #[test]
    fn the_selected_label_of_a_disabled_group_stays_readable_in_high_contrast() {
        let mut harness = Harness::new(Density::Comfortable);
        harness.look.p = theme::styled_palette(Style::Classic, true, false, Accent::Violet, true);
        let look = harness.look;
        theme::apply(&harness.ctx, &look.p, &look.m, true);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(330.0, 200.0))),
            ..Default::default()
        };
        let mut output = harness.ctx.run_ui(input, |ui| {
            ui.disable();
            segmented(ui, &look, &mut 0usize, &[(0, "Alpha"), (1, "Beta")], 330.0);
        });
        output.textures_delta.clear();
        let ink = output.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == "Alpha" => Some(t.galley.job.sections[0].format.color),
            _ => None,
        });
        let ratio = contrast_ratio(look.p.selection.blend(ink.expect("the selected label")), look.p.selection);
        assert!(ratio >= 4.5, "{ratio:.2}");
    }

    #[test]
    fn segmented_controls_in_same_scope_keep_distinct_pill_ids() {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        theme::apply(&harness.ctx, &look.p, &look.m, true);

        let mut a = 0usize;
        let mut b = 2usize;
        let opts_a = [(0usize, "A0"), (1, "A1"), (2, "A2")];
        let opts_b = [(0usize, "B0"), (1, "B1"), (2, "B2")];
        let mut fills = Vec::new();
        for step in 0..25 {
            fills.clear();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 200.0))),
                time: Some(step as f64 * 0.02),
                ..Default::default()
            };
            let output = harness.ctx.run_ui(input, |ui| {
                segmented(ui, &look, &mut a, &opts_a, 210.0);
                segmented(ui, &look, &mut b, &opts_b, 210.0);
            });
            let mut texts = Vec::new();
            for clipped in &output.shapes {
                collect_shapes(&clipped.shape, &mut fills, &mut texts);
            }
            output.drop_without_applying_deltas();
        }
        let pills: Vec<Rect> = fills.into_iter().filter(|(_, c)| *c == look.p.selection).map(|(r, _)| r).collect();
        assert_eq!(pills.len(), 2, "expected one active selection pill per control: {pills:?}");
        assert!(
            pills[0].center().x < 80.0 && pills[1].center().x > 130.0,
            "pills must stay on segment 0 and segment 2 cleanly without colliding: {pills:?}"
        );
    }

    #[test]
    fn top_dock_menu_exposes_selectors_fits_and_expands_on_hover() {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Tab {
            Mixer,
            Devices,
            Profiles,
            Settings,
        }

        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let options = [
            (Tab::Mixer, Symbol::SlidersHorizontal, "Mixer"),
            (Tab::Devices, Symbol::HifiSpeaker, "Devices"),
            (Tab::Profiles, Symbol::SliderVertical3, "Profiles"),
            (Tab::Settings, Symbol::Gear, "Settings"),
        ];

        let mut active = Tab::Mixer;
        let idle = harness.run(width, 120.0, |ui| {
            top_dock_menu(ui, &look, &mut active, &options, width.min(348.0));
        });
        assert!(unnamed(&idle.widgets).is_empty(), "{:?}", unnamed(&idle.widgets));
        assert!(past_right_edge(&idle.widgets, width).is_empty(), "{:?}", past_right_edge(&idle.widgets, width));
        let names: Vec<_> = idle
            .widgets
            .iter()
            .filter(|w| w.role == egui::accesskit::Role::RadioButton)
            .map(|w| w.name.as_str())
            .collect();
        assert_eq!(names, ["Mixer", "Devices", "Profiles", "Settings"]);

        // Idle frame should only paint the active view's label in the collapsed trigger pill.
        let idle_out = harness.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 120.0))),
                ..Default::default()
            },
            |ui| {
                top_dock_menu(ui, &look, &mut active, &options, width.min(348.0));
            },
        );
        let (mut fills, mut idle_texts) = (Vec::new(), Vec::new());
        for c in &idle_out.shapes {
            collect_shapes(&c.shape, &mut fills, &mut idle_texts);
        }
        idle_out.drop_without_applying_deltas();
        assert!(idle_texts.iter().any(|t| t == "Mixer"), "{idle_texts:?}");
        assert!(!idle_texts.iter().any(|t| t == "Devices"), "idle bar must stay collapsed: {idle_texts:?}");

        // Hover over Devices expands the dock and renders every label; clicking Profiles switches view.
        let devices_center =
            idle.widgets.iter().find(|w| w.name == "Devices").and_then(|w| w.bounds).expect("Devices").center();
        let hover_out = harness.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 120.0))),
                events: vec![egui::Event::PointerMoved(devices_center)],
                ..Default::default()
            },
            |ui| {
                top_dock_menu(ui, &look, &mut active, &options, width.min(348.0));
            },
        );
        let (mut hover_fills, mut hover_texts) = (Vec::new(), Vec::new());
        for c in &hover_out.shapes {
            collect_shapes(&c.shape, &mut hover_fills, &mut hover_texts);
        }
        hover_out.drop_without_applying_deltas();
        for expected in ["Mixer", "Devices", "Profiles", "Settings"] {
            assert!(hover_texts.iter().any(|t| t == expected), "expanded dock missing {expected}: {hover_texts:?}");
        }

        let profiles_center =
            idle.widgets.iter().find(|w| w.name == "Profiles").and_then(|w| w.bounds).expect("Profiles").center();
        for pressed in [true, false] {
            harness.run_with_events(
                width,
                120.0,
                vec![
                    egui::Event::PointerMoved(profiles_center),
                    egui::Event::PointerButton {
                        pos: profiles_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                |ui| {
                    top_dock_menu(ui, &look, &mut active, &options, width.min(348.0));
                },
            );
        }
        assert_eq!(active, Tab::Profiles);
    }

    const CONTROLS_CENTER: Pos2 = pos2(40.0, 40.0);

    struct ControlsPass {
        shapes: Vec<egui::epaint::Shape>,
        action: WindowAction,
        repaint_delay: std::time::Duration,
        rects: [Rect; 3],
        focused: [bool; 3],
        pressed: [bool; 3],
        hovered: [bool; 3],
    }

    fn controls_pass(
        ctx: &egui::Context,
        look: &Look,
        state: WindowControlsState,
        events: Vec<egui::Event>,
        time: f64,
    ) -> ControlsPass {
        let mut rects = [Rect::NOTHING; 3];
        let mut focused = [false; 3];
        let mut pressed = [false; 3];
        let mut hovered = [false; 3];
        let mut action = WindowAction::None;
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(240.0, 120.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                let responses = window_controls(ui, CONTROLS_CENTER, state.maximized);
                for (i, response) in responses.iter().enumerate() {
                    rects[i] = response.rect;
                    focused[i] = response.has_focus();
                    pressed[i] = response.is_pointer_button_down_on();
                    hovered[i] = response.hovered();
                }
                action = paint_window_controls(ui, look, &responses, state);
            },
        );
        let shapes: Vec<_> = output.shapes.iter().map(|clipped| clipped.shape.clone()).collect();
        let repaint_delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(std::time::Duration::MAX, |viewport| viewport.repaint_delay);
        output.drop_without_applying_deltas();
        ControlsPass { shapes, action, repaint_delay, rects, focused, pressed, hovered }
    }

    fn controls_look(harness: &Harness, style: Style, dark: bool, glass: bool, high_contrast: bool) -> Look {
        Look { p: theme::styled_palette(style, dark, glass, Accent::Violet, high_contrast), ..harness.look }
    }

    fn pointer_moved(pos: Pos2) -> Vec<egui::Event> {
        vec![egui::Event::PointerMoved(pos)]
    }

    fn pointer_button(pos: Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]
    }

    fn tab_key() -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    }

    fn arc_stroke(shape: &egui::epaint::Shape) -> Option<(f32, Color32)> {
        let egui::epaint::Shape::Path(path) = shape else { return None };
        if path.closed || path.points.len() != 11 {
            return None;
        }
        let egui::epaint::color::ColorMode::Solid(color) = path.stroke.color else {
            return None;
        };
        Some((path.stroke.width, color))
    }

    fn arc_indices(shapes: &[egui::epaint::Shape], center: Pos2) -> Vec<usize> {
        shapes
            .iter()
            .enumerate()
            .filter_map(|(index, shape)| {
                let egui::epaint::Shape::Path(path) = shape else { return None };
                arc_stroke(shape)?;
                path.points.iter().all(|point| (*point - center).length() <= LIGHT_DIAMETER / 2.0).then_some(index)
            })
            .collect()
    }

    fn is_focus_backing(shape: &egui::epaint::Shape) -> bool {
        matches!(shape, egui::epaint::Shape::Circle(circle) if (circle.stroke.width - 3.0).abs() < f32::EPSILON)
    }

    fn relative_luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let s = f32::from(value) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let (a, b) = (relative_luminance(a), relative_luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn melted_window_controls_paint_reflective_arcs_inside_each_light() {
        let harness = Harness::new(Density::Comfortable);
        for dark in [true, false] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let look = controls_look(&harness, Style::LiquidGlass, dark, true, false);
            let state =
                WindowControlsState { focused: true, maximized: false, zoom_hovered: true, zoom_pressed: false };
            let pass = controls_pass(&ctx, &look, state, Vec::new(), 0.02);
            let rects = window_control_rects(CONTROLS_CENTER);
            assert_eq!(pass.rects, rects, "dark={dark}");
            let circles: Vec<usize> = rects
                .iter()
                .map(|rect| {
                    pass.shapes
                        .iter()
                        .position(|shape| {
                            matches!(
                                shape,
                                egui::epaint::Shape::Circle(circle)
                                    if circle.center == rect.center()
                                        && (circle.stroke.width - 0.75).abs() < 1e-6
                                        && circle.fill != Color32::TRANSPARENT
                            )
                        })
                        .unwrap_or(usize::MAX)
                })
                .collect();
            let glyph_counts = [2, 1, 2];
            for (i, rect) in rects.iter().enumerate() {
                let center = rect.center();
                let circle = circles[i];
                assert!(circle < pass.shapes.len(), "dark={dark} i={i}: missing light circle");
                let next_circle = circles.get(i + 1).copied().unwrap_or(usize::MAX);
                let end = next_circle.min(pass.shapes.len());
                let arcs = arc_indices(&pass.shapes, center);
                assert_eq!(arcs.len(), 2, "dark={dark} i={i}: expected two arcs, got {}", arcs.len());
                assert!(circle < arcs[0] && arcs[0] < arcs[1], "dark={dark} i={i}: arcs must follow the circle");
                let mut widths = Vec::new();
                for (arc_index, (side, alpha, width)) in arcs.iter().zip([(-1.0_f32, 88u8, 1.0_f32), (1.0, 32, 1.4)]) {
                    let egui::epaint::Shape::Path(path) = &pass.shapes[*arc_index] else {
                        panic!("dark={dark} i={i}: arc must be a path");
                    };
                    assert_eq!(path.points.len(), 11, "dark={dark} i={i}");
                    assert_eq!(path.stroke.width, width, "dark={dark} i={i}");
                    assert_eq!(
                        path.stroke.color,
                        egui::epaint::color::ColorMode::Solid(Color32::from_white_alpha(alpha)),
                        "dark={dark} i={i}"
                    );
                    assert_eq!(path.fill, Color32::TRANSPARENT, "dark={dark} i={i}");
                    assert!(!path.closed, "dark={dark} i={i}");
                    for (j, point) in (-5..=5).zip(path.points.iter()) {
                        let a = j as f32 * 0.14;
                        let want = center + vec2(a.sin(), side * a.cos()) * 4.1;
                        assert!((*point - want).length() < 1e-4, "dark={dark} i={i} j={j}: {point:?} != {want:?}");
                        assert!(
                            (*point - center).length() + path.stroke.width * 0.5 <= 6.0 + 1e-4,
                            "dark={dark} i={i} j={j}: ink outside the 12 pt circle"
                        );
                    }
                    widths.push((width, alpha));
                }
                assert_eq!(widths, [(1.0, 88), (1.4, 32)], "dark={dark} i={i}");
                let last_arc = *arcs.iter().max().unwrap_or(&circle);
                let glyph = (last_arc + 1..end).find(|index| match (&pass.shapes[*index], i) {
                    (egui::epaint::Shape::LineSegment { .. }, 0 | 1) => true,
                    (egui::epaint::Shape::Path(path), 2) => path.closed,
                    _ => false,
                });
                let glyph = glyph.unwrap_or_else(|| panic!("dark={dark} i={i}: glyph must follow arcs"));
                let after_arcs = &pass.shapes[last_arc + 1..end];
                assert_eq!(
                    after_arcs.len(),
                    glyph_counts[i],
                    "dark={dark} i={i}: expected only the glyph after the two arcs"
                );
                assert!(arcs[1] < glyph, "dark={dark} i={i}: glyph must follow arcs");
            }
        }
    }

    #[test]
    fn pressing_a_window_control_removes_only_its_arcs() {
        let harness = Harness::new(Density::Comfortable);
        let look = controls_look(&harness, Style::LiquidGlass, true, true, false);
        let rects = window_control_rects(CONTROLS_CENTER);
        for target in 0..3 {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let pass = if target == 2 {
                let state =
                    WindowControlsState { focused: true, maximized: false, zoom_hovered: false, zoom_pressed: true };
                controls_pass(&ctx, &look, state, Vec::new(), 0.02)
            } else {
                let state =
                    WindowControlsState { focused: true, maximized: false, zoom_hovered: false, zoom_pressed: false };
                let pos = rects[target].center();
                let _ = controls_pass(&ctx, &look, state, pointer_moved(pos), 0.01);
                controls_pass(&ctx, &look, state, pointer_button(pos, true), 0.02)
            };
            if target < 2 {
                assert!(pass.pressed[target], "target={target} was not pressed by the pointer: {:?}", pass.pressed);
            }
            for (i, rect) in rects.iter().enumerate() {
                let count = arc_indices(&pass.shapes, rect.center()).len();
                if i == target {
                    assert_eq!(count, 0, "target={target}: pressed light still has arcs");
                } else {
                    assert_eq!(count, 2, "target={target}: unpressed light {i} lost its arcs");
                }
            }
        }
    }

    #[test]
    fn inactive_window_controls_halve_arc_alpha_and_group_hover_restores_it() {
        let harness = Harness::new(Density::Comfortable);
        let rects = window_control_rects(CONTROLS_CENTER);
        for dark in [true, false] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let look = controls_look(&harness, Style::LiquidGlass, dark, true, false);
            let state =
                WindowControlsState { focused: false, maximized: false, zoom_hovered: false, zoom_pressed: false };
            let inactive = controls_pass(&ctx, &look, state, Vec::new(), 0.02);
            assert!(inactive.focused.iter().all(|focused| !*focused), "dark={dark}: unexpected focus");
            assert!(inactive.hovered.iter().all(|hovered| !*hovered), "dark={dark}: unexpected hover");
            assert!(inactive.pressed.iter().all(|pressed| !*pressed), "dark={dark}: unexpected press");
            for rect in rects {
                let arcs = arc_indices(&inactive.shapes, rect.center());
                assert_eq!(arcs.len(), 2, "dark={dark}: inactive arcs missing");
                let strokes: Vec<_> = arcs.iter().filter_map(|index| arc_stroke(&inactive.shapes[*index])).collect();
                assert_eq!(strokes, [(1.0, Color32::from_white_alpha(44)), (1.4, Color32::from_white_alpha(16))]);
            }
            let _ = controls_pass(&ctx, &look, state, pointer_moved(rects[0].center()), 0.03);
            let hovered = controls_pass(&ctx, &look, state, Vec::new(), 0.04);
            assert!(hovered.hovered.iter().any(|hovered| *hovered), "dark={dark}: pointer hover did not reach a light");
            for rect in rects {
                let arcs = arc_indices(&hovered.shapes, rect.center());
                assert_eq!(arcs.len(), 2, "dark={dark}: hovered arcs missing");
                let strokes: Vec<_> = arcs.iter().filter_map(|index| arc_stroke(&hovered.shapes[*index])).collect();
                assert_eq!(strokes, [(1.0, Color32::from_white_alpha(88)), (1.4, Color32::from_white_alpha(32))]);
            }
        }
    }

    #[test]
    fn non_melted_controls_keep_baseline_and_melted_adds_only_arcs_and_focus_backing() {
        let harness = Harness::new(Density::Comfortable);
        let states = [
            ("unfocused", WindowControlsState::default(), false),
            ("focused", WindowControlsState { focused: true, ..Default::default() }, false),
            ("maximized", WindowControlsState { focused: true, maximized: true, ..Default::default() }, false),
            ("hovered", WindowControlsState { zoom_hovered: true, ..Default::default() }, false),
            ("pressed", WindowControlsState { focused: true, zoom_pressed: true, ..Default::default() }, false),
            ("keyboard focus", WindowControlsState { focused: true, ..Default::default() }, true),
        ];
        for dark in [true, false] {
            for (name, state, keyboard_focus) in states {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                let classic = controls_look(&harness, Style::Classic, dark, true, false);
                if keyboard_focus {
                    let _ = controls_pass(&ctx, &classic, state, tab_key(), 0.01);
                }
                let baseline = controls_pass(&ctx, &classic, state, Vec::new(), 0.02);
                if keyboard_focus {
                    assert!(
                        baseline.focused.iter().any(|focused| *focused),
                        "dark={dark} {name}: keyboard focus was not delivered"
                    );
                }
                assert!(
                    !baseline.shapes.iter().any(|shape| arc_stroke(shape).is_some()),
                    "dark={dark} {name}: Classic glass must not paint arcs"
                );
                assert!(
                    !baseline.shapes.iter().any(is_focus_backing),
                    "dark={dark} {name}: Classic glass must not paint focus backing"
                );
                for (material, look) in [
                    ("LiquidSolid", controls_look(&harness, Style::LiquidGlass, dark, false, false)),
                    ("Classic opaque", controls_look(&harness, Style::Classic, dark, false, false)),
                ] {
                    let pass = controls_pass(&ctx, &look, state, Vec::new(), 0.03);
                    assert!(
                        !pass.shapes.iter().any(|shape| arc_stroke(shape).is_some()),
                        "dark={dark} {name} {material}: arcs must be LiquidGlass only"
                    );
                    assert!(
                        !pass.shapes.iter().any(is_focus_backing),
                        "dark={dark} {name} {material}: focus backing must be LiquidGlass only"
                    );
                    assert_eq!(pass.shapes, baseline.shapes, "dark={dark} {name} {material}: baseline changed");
                }
                let melted = controls_look(&harness, Style::LiquidGlass, dark, true, false);
                let melted_pass = controls_pass(&ctx, &melted, state, Vec::new(), 0.04);
                let rects = window_control_rects(CONTROLS_CENTER);
                let expected_arcs = if name == "pressed" { [2, 2, 0] } else { [2, 2, 2] };
                for (rect, expected_arcs) in rects.iter().zip(expected_arcs) {
                    assert_eq!(
                        arc_indices(&melted_pass.shapes, rect.center()).len(),
                        expected_arcs,
                        "dark={dark} {name}: Melted arc count changed"
                    );
                }
                let stripped: Vec<_> = melted_pass
                    .shapes
                    .iter()
                    .filter(|shape| arc_stroke(shape).is_none() && !is_focus_backing(shape))
                    .cloned()
                    .collect();
                assert_eq!(
                    stripped, baseline.shapes,
                    "dark={dark} {name}: Melted minus arcs and focus backing must equal Classic glass"
                );
                let backings = melted_pass.shapes.iter().filter(|shape| is_focus_backing(shape)).count();
                if keyboard_focus {
                    assert_eq!(backings, 1, "dark={dark} {name}: focused Melted light needs one backing");
                } else {
                    assert_eq!(backings, 0, "dark={dark} {name}: unfocused Melted lights must not paint backing");
                }
            }
        }
        for (name, state, keyboard_focus) in states {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let classic = controls_look(&harness, Style::Classic, true, true, true);
            if keyboard_focus {
                let _ = controls_pass(&ctx, &classic, state, tab_key(), 0.01);
            }
            let baseline = controls_pass(&ctx, &classic, state, Vec::new(), 0.02);
            for look in [
                controls_look(&harness, Style::LiquidGlass, true, true, true),
                controls_look(&harness, Style::LiquidGlass, true, false, true),
                controls_look(&harness, Style::Classic, true, false, true),
            ] {
                let pass = controls_pass(&ctx, &look, state, Vec::new(), 0.03);
                assert!(
                    !pass.shapes.iter().any(|shape| arc_stroke(shape).is_some()),
                    "high contrast {name}: arcs must not be painted"
                );
                assert!(
                    !pass.shapes.iter().any(is_focus_backing),
                    "high contrast {name}: focus backing must not be painted"
                );
                assert_eq!(pass.shapes, baseline.shapes, "high contrast {name}: shape list changed");
            }
        }
    }

    #[test]
    fn window_control_responses_keep_rects_actions_and_names_across_materials() {
        let harness = Harness::new(Density::Comfortable);
        let looks = [
            ("classic", controls_look(&harness, Style::Classic, true, true, false)),
            ("melted", controls_look(&harness, Style::LiquidGlass, true, true, false)),
        ];
        let rects = window_control_rects(CONTROLS_CENTER);
        let actions = [WindowAction::Close, WindowAction::Minimize, WindowAction::Zoom];
        for &(look_name, look) in &looks {
            for maximized in [false, true] {
                for (target, expected_action) in actions.iter().enumerate() {
                    let ctx = egui::Context::default();
                    ctx.enable_accesskit();
                    let state = WindowControlsState { focused: true, maximized, ..Default::default() };
                    let pos = rects[target].center();
                    let moved = controls_pass(&ctx, &look, state, pointer_moved(pos), 0.01);
                    assert_eq!(moved.rects, rects, "{look_name} maximized={maximized} target={target}");
                    let down = controls_pass(&ctx, &look, state, pointer_button(pos, true), 0.02);
                    assert_eq!(down.rects, rects, "{look_name} maximized={maximized} target={target}");
                    assert_eq!(down.action, WindowAction::None, "{look_name} target={target}: action on press");
                    let up = controls_pass(&ctx, &look, state, pointer_button(pos, false), 0.03);
                    assert_eq!(up.rects, rects, "{look_name} maximized={maximized} target={target}");
                    assert_eq!(
                        up.action, *expected_action,
                        "{look_name} maximized={maximized} target={target}: wrong click action"
                    );
                }
            }
        }
        for &(look_name, look) in &looks {
            for maximized in [false, true] {
                let expected = ["Close", "Minimize", if maximized { "Restore" } else { "Maximize" }];
                let frame = harness.run(240.0, 120.0, |ui| {
                    let responses = window_controls(ui, CONTROLS_CENTER, maximized);
                    let state = WindowControlsState { focused: true, maximized, ..Default::default() };
                    let _ = paint_window_controls(ui, &look, &responses, state);
                });
                let names: Vec<_> = frame
                    .widgets
                    .iter()
                    .filter(|widget| widget.role == egui::accesskit::Role::Button)
                    .map(|widget| widget.name.as_str())
                    .collect();
                assert_eq!(names, expected, "{look_name} maximized={maximized}");
            }
        }
    }

    #[test]
    fn window_control_focus_backing_is_keyboard_only_liquid_glass_and_visible() {
        let harness = Harness::new(Density::Comfortable);
        let rects = window_control_rects(CONTROLS_CENTER);
        let state = WindowControlsState { focused: true, ..Default::default() };
        for (theme_name, dark) in [("dark", true), ("light", false)] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let melted = controls_look(&harness, Style::LiquidGlass, dark, true, false);
            let _ = controls_pass(&ctx, &melted, state, pointer_moved(rects[0].center()), 0.01);
            let hover = controls_pass(&ctx, &melted, state, Vec::new(), 0.015);
            assert!(hover.hovered.iter().any(|hovered| *hovered), "{theme_name}: pointer hover did not reach a light");
            assert_eq!(
                hover.shapes.iter().filter(|shape| is_focus_backing(shape)).count(),
                0,
                "{theme_name}: hover must not paint the focus backing"
            );
            let _ = controls_pass(&ctx, &melted, state, pointer_moved(pos2(220.0, 100.0)), 0.02);
            let mut time = 0.03;
            let mut seen = Vec::new();
            for _ in 0..3 {
                let _ = controls_pass(&ctx, &melted, state, tab_key(), time);
                time += 0.01;
                let pass = controls_pass(&ctx, &melted, state, Vec::new(), time);
                time += 0.01;
                let focused: Vec<usize> =
                    pass.focused.iter().enumerate().filter_map(|(i, focused)| focused.then_some(i)).collect();
                assert_eq!(focused.len(), 1, "{theme_name}: expected one keyboard-focused light: {focused:?}");
                let index = focused[0];
                seen.push(index);
                let center = rects[index].center();
                let backings: Vec<usize> = pass
                    .shapes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, shape)| is_focus_backing(shape).then_some(i))
                    .collect();
                assert_eq!(backings.len(), 1, "{theme_name} index={index}: expected one focus backing");
                let backing_index = backings[0];
                let egui::epaint::Shape::Circle(backing) = &pass.shapes[backing_index] else {
                    panic!("{theme_name} index={index}: backing must be a circle");
                };
                assert_eq!(backing.center, center, "{theme_name} index={index}");
                assert_eq!(backing.radius, 8.0, "{theme_name} index={index}");
                assert_eq!(backing.fill, Color32::TRANSPARENT, "{theme_name} index={index}");
                assert_eq!(backing.stroke.width, 3.0, "{theme_name} index={index}");
                assert_eq!(
                    backing.stroke.color, melted.p.surface_strong,
                    "{theme_name} index={index}: keyboard backing must contrast with the focus ring"
                );
                assert!(backing.stroke.color.is_opaque(), "{theme_name} index={index}");
                let focus = pass.shapes.iter().enumerate().find_map(|(i, shape)| match shape {
                    egui::epaint::Shape::Circle(circle)
                        if circle.center == center
                            && (circle.stroke.width - 1.0).abs() < f32::EPSILON
                            && circle.stroke.color == melted.p.focus =>
                    {
                        Some((i, *circle))
                    }
                    _ => None,
                });
                let (focus_index, focus) =
                    focus.unwrap_or_else(|| panic!("{theme_name} index={index}: focus circle missing"));
                assert_eq!(focus.radius, 8.0, "{theme_name} index={index}");
                assert!(
                    backing_index < focus_index,
                    "{theme_name} index={index}: backing must paint before the existing focus circle"
                );
                let ratio = contrast_ratio(backing.stroke.color, focus.stroke.color);
                assert!(ratio >= 3.0, "{theme_name} index={index}: focus on backing contrast is only {ratio:.2}:1");
            }
            assert_eq!(seen, [0, 1, 2], "{theme_name}: Tab must reach all three controls");
            for (material, look) in [
                ("LiquidSolid", controls_look(&harness, Style::LiquidGlass, dark, false, false)),
                ("Classic glass", controls_look(&harness, Style::Classic, dark, true, false)),
                ("Classic opaque", controls_look(&harness, Style::Classic, dark, false, false)),
                ("high contrast", controls_look(&harness, Style::LiquidGlass, true, true, true)),
            ] {
                let pass = controls_pass(&ctx, &look, state, Vec::new(), time);
                time += 0.01;
                assert!(
                    pass.focused.iter().any(|focused| *focused),
                    "{theme_name} {material}: the control should still have keyboard focus"
                );
                assert_eq!(
                    pass.shapes.iter().filter(|shape| is_focus_backing(shape)).count(),
                    0,
                    "{theme_name} {material}: focus backing must be LiquidGlass only"
                );
                assert!(
                    !pass.shapes.iter().any(|shape| arc_stroke(shape).is_some()),
                    "{theme_name} {material}: arcs must be LiquidGlass only"
                );
            }
        }
    }

    #[test]
    fn settled_window_controls_do_not_request_a_repaint() {
        let harness = Harness::new(Density::Comfortable);
        for dark in [true, false] {
            let look = controls_look(&harness, Style::LiquidGlass, dark, true, false);
            for (name, state, keyboard_focus) in [
                ("normal", WindowControlsState { focused: true, zoom_hovered: true, ..Default::default() }, false),
                ("keyboard focus", WindowControlsState { focused: true, ..Default::default() }, true),
            ] {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                let mut time = 0.01;
                if keyboard_focus {
                    let _ = controls_pass(&ctx, &look, state, tab_key(), time);
                    time += 0.01;
                }
                let mut last = None;
                for _ in 0..4 {
                    last = Some(controls_pass(&ctx, &look, state, Vec::new(), time));
                    time += 0.01;
                }
                let pass = last.unwrap_or_else(|| panic!("dark={dark} {name}: no settled pass ran"));
                assert_eq!(
                    pass.repaint_delay,
                    std::time::Duration::MAX,
                    "dark={dark} {name}: settled frame requested a repaint"
                );
            }
        }
    }
}
