//! Custom widgets, SF-Symbol-proportioned vector icons, slider, toggle
//! switch, segmented control and app tiles. All interactive controls are
//! keyboard-focusable, draw a visible focus ring, and report their role/value
//! to screen readers via AccessKit.

use super::Look;
use super::theme::{self, Palette};
use crate::platform::fonts::{ICONS, SEMIBOLD};
use egui::{
    Align2, Color32, CornerRadius, EventFilter, FontFamily, FontId, Key, Pos2, Rect, Response, Sense, Stroke,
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
    Color32::from_rgba_unmultiplied(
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
    reveal_focused_control(response);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius),
            Stroke::new(2.0, p.focus),
            StrokeKind::Outside,
        );
    }
}

/// An admitted drag is tied to the visible control and to consecutive egui passes.
#[derive(Clone, Copy)]
struct SliderPress {
    id: egui::Id,
    offset: f32,
    last_x: f32,
    pass: u64,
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
    let clicked = response.interact_rect.contains(at) && response.clicked_by(PointerButton::Primary);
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
        painter.rect_filled(track, CornerRadius::same(3), fade(p.track));
        let (a, b) = {
            let (x0, x1) = (to_x(self.origin), to_x(*self.value));
            (x0.min(x1), x0.max(x1))
        };
        painter.rect_filled(
            Rect::from_min_max(pos2(a, track.top()), pos2(b, track.bottom())),
            CornerRadius::same(3),
            fade(fill),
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
                let glow = Color32::from_white_alpha(if p.dark { 70 } else { 110 });
                painter.rect_filled(meter, CornerRadius::same(3), fade(glow));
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
        focus_ring(ui, rect, &response, p, 8);

        let value = *self.value as f64 * self.a11y_scale;
        let label = self.label.to_string();
        response.widget_info(|| WidgetInfo::slider(enabled, value.round(), &label));
        let (min, max, step) =
            (self.min as f64 * self.a11y_scale, self.max as f64 * self.a11y_scale, small as f64 * self.a11y_scale);
        ui.ctx().accesskit_node_builder(response.id, |b| {
            use egui::accesskit::Action;
            b.set_min_numeric_value(min);
            b.set_max_numeric_value(max);
            b.set_numeric_value_step(step);
            if enabled {
                b.add_action(Action::SetValue);
                b.add_action(Action::Increment);
                b.add_action(Action::Decrement);
            }
        });
        SliderResponse { response, holding, reset }
    }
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
    painter.rect_filled(rect, CornerRadius::same(look.m.radius_inner), bg);
    let color = emphasized.unwrap_or(p.text);
    let color = if enabled { color } else { color.gamma_multiply(0.4) };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.56));
    paint_symbol(painter, icon_rect, symbol, color);
    focus_ring(ui, rect, &response, p, look.m.radius_inner);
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
                false
            });
        });
        if was_open && !open {
            Popup::close_id(&ctx, popup);
        }
    }
    let moved = cursor != before;
    let mut active = None;
    let response = egui::ComboBox::from_id_salt(salt)
        .width(width)
        .truncate()
        .icon(|ui, rect, visuals, _open| paint_symbol(ui.painter(), rect, Symbol::ChevronDown, visuals.fg_stroke.color))
        .selected_text(text)
        .show_ui(ui, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| n.set_role(accesskit::Role::ListBox));
            for item in items {
                let id = item_id(item);
                // Not focusable: the trigger keeps focus and points at the active option.
                let r = ui
                    .push_id(id, |ui| {
                        ui.add(egui::Button::selectable(item.selected, item.label.as_str()).sense(Sense::CLICK))
                    })
                    .inner;
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_role(accesskit::Role::ListBoxOption);
                    n.clear_toggled();
                    n.set_selected(item.selected);
                });
                if r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    cursor = Some(id);
                }
                if cursor == Some(id) {
                    active = Some(r.id);
                    ui.painter().rect_stroke(
                        r.rect,
                        CornerRadius::same(look.m.radius_inner),
                        Stroke::new(2.0, look.p.focus),
                        StrokeKind::Inside,
                    );
                    if moved {
                        r.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                    }
                }
                if r.clicked() {
                    picked = Some(item.value.clone());
                }
            }
        })
        .response;
    if picked.is_some() {
        Popup::close_id(&ctx, popup);
    }
    let open = egui::ComboBox::is_open(&ctx, button);
    if open {
        if let Some(c) = cursor {
            ctx.data_mut(|d| d.insert_temp(cursor_key, c));
        }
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
        ctx.data_mut(|d| d.remove::<egui::Id>(cursor_key));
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
    let text = if enabled { p.text } else { p.text_muted };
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
    let on_fill = if enabled { p.accent } else { p.accent.gamma_multiply(0.4) };
    let off_fill = if p.high_contrast {
        Color32::BLACK
    } else if enabled {
        p.switch_off
    } else {
        p.switch_off.gamma_multiply(0.5)
    };
    if p.high_contrast {
        painter.rect_filled(track, track_r, lerp_color(off_fill, on_fill, t));
        if !*on {
            painter.rect_stroke(track, track_r, Stroke::new(1.5, p.border), StrokeKind::Inside);
        }
    } else {
        if t > 0.05 {
            let glow_alpha = ((if p.dark { 72.0 } else { 44.0 }) * t).round() as u8;
            let track_shadow = egui::Shadow {
                offset: [0, 2],
                blur: 6,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), glow_alpha),
            };
            painter.add(track_shadow.as_shape(track, track_r));
        }
        if p.dark {
            painter.rect_filled(track, track_r, Color32::from_black_alpha(((1.0 - t) * 56.0).round() as u8));
        }
        painter.rect_filled(track, track_r, lerp_color(off_fill, on_fill, t));
        let sheen = Rect::from_min_max(
            pos2(track.left() + 2.0, track.top() + 1.5),
            pos2(track.right() - 2.0, track.center().y),
        );
        let sheen_alpha = egui::lerp(if p.dark { 18.0..=48.0 } else { 32.0..=64.0 }, t).round() as u8;
        painter.rect_filled(sheen, CornerRadius::same(10), Color32::from_white_alpha(sheen_alpha));
        let off_rim = if p.dark { Color32::from_white_alpha(64) } else { Color32::from_black_alpha(38) };
        let on_rim = lerp_color(p.accent, Color32::WHITE, if p.dark { 0.34 } else { 0.24 });
        painter.rect_stroke(track, track_r, Stroke::new(1.0, lerp_color(off_rim, on_rim, t)), StrokeKind::Inside);
    }

    let press_t = ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("press"),
        enabled && (response.is_pointer_button_down_on() || response.hovered()),
        ui.style().animation_time,
        theme::ease,
    );
    let in_flight = 4.0 * t * (1.0 - t);
    let stretch = in_flight.max(if response.is_pointer_button_down_on() { 0.75 * press_t } else { 0.22 * press_t });
    let thumb_w = (20.0 + 4.5 * stretch).round();
    let thumb_h = 20.0;
    let min_x = track.left() + 2.0;
    let max_x = track.right() - 2.0 - thumb_w;
    let thumb_x = egui::lerp(min_x..=max_x, t).round();
    let thumb_rect = Rect::from_min_size(pos2(thumb_x, track.center().y - thumb_h * 0.5), vec2(thumb_w, thumb_h));
    let thumb_r = CornerRadius::same(10);
    if p.high_contrast {
        let knob = if *on { p.on_accent } else { Color32::WHITE };
        painter.rect_filled(thumb_rect, thumb_r, knob);
    } else {
        let shadow = egui::Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: Color32::from_black_alpha(if p.dark { 96 } else { 44 }),
        };
        painter.add(shadow.as_shape(thumb_rect, thumb_r));
        let body = if p.dark { Color32::from_rgb(0xfb, 0xfb, 0xff) } else { Color32::WHITE };
        let body = if enabled { body } else { body.gamma_multiply(0.75) };
        painter.rect_filled(thumb_rect, thumb_r, body);
        painter.hline(
            (thumb_rect.left() + 5.0)..=(thumb_rect.right() - 5.0),
            thumb_rect.top() + 1.5,
            Stroke::new(1.0, Color32::from_white_alpha(240)),
        );
        let rim = if p.dark { Color32::from_white_alpha(220) } else { Color32::from_black_alpha(22) };
        painter.rect_stroke(thumb_rect, thumb_r, Stroke::new(1.0, rim), StrokeKind::Inside);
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
    let inner_r = CornerRadius::same(inner_px);
    ui.painter().rect_filled(rect, outer_r, p.surface);
    ui.painter().rect_stroke(rect, outer_r, Stroke::new(1.0, p.border), StrokeKind::Inside);

    let n = options.len().max(1) as f32;
    let seg_w = rect.width() / n;
    let selected_idx = options.iter().position(|(opt, _)| opt == value).unwrap_or(0);
    let anim_idx =
        ui.ctx().animate_value_with_time(container.id.with("seg_pill"), selected_idx as f32, ui.style().animation_time);
    let pill_x = (rect.left() + seg_w * anim_idx + 2.0).round();
    let pill_w = (seg_w - 4.0).round().max(8.0);
    let pill = Rect::from_min_size(pos2(pill_x, rect.top() + 2.0), vec2(pill_w, height - 4.0));
    if !p.high_contrast {
        let shadow = egui::Shadow { offset: [0, 1], blur: 3, spread: 0, color: p.shadow };
        ui.painter().add(shadow.as_shape(pill, inner_r));
    }
    ui.painter().rect_filled(pill, inner_r, p.selection);
    if p.high_contrast {
        ui.painter().rect_stroke(pill, inner_r, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    } else {
        ui.painter().rect_stroke(pill, inner_r, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let inset = f32::from(inner_px);
        if pill.width() > inset * 2.0 + 2.0 {
            ui.painter().hline(
                (pill.left() + inset)..=(pill.right() - inset),
                pill.top() + 0.5,
                Stroke::new(1.0, p.highlight),
            );
        }
    }

    let mut changed = false;
    for (i, (opt, label)) in options.iter().enumerate() {
        let seg =
            Rect::from_min_size(pos2(rect.left() + seg_w * i as f32, rect.top()), vec2(seg_w, height)).shrink(2.0);
        let id = container.id.with(("segment", i));
        let response = ui.interact(seg, id, Sense::click());
        let selected = *value == *opt;
        if response.clicked() && enabled && !selected {
            *value = *opt;
            changed = true;
        }
        let painter = ui.painter();
        if !selected && response.hovered() {
            painter.rect_filled(seg, inner_r, p.surface_hover);
        }
        let color = if !enabled {
            p.text_muted.gamma_multiply(0.6)
        } else if selected {
            p.selection_text
        } else {
            p.text_muted
        };
        painter.text(seg.center(), Align2::CENTER_CENTER, *label, semibold(13.0), color);
        focus_ring(ui, seg, &response, p, inner_px);
        let label_owned = label.to_string();
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, selected, &label_owned));
    }
    changed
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
    let group_hover =
        state.zoom_hovered || state.zoom_pressed || responses.iter().any(|r| r.hovered() || r.has_focus());
    let painter = ui.painter();
    for (i, response) in responses.iter().enumerate() {
        let center = response.rect.center();
        let radius = LIGHT_DIAMETER / 2.0;
        let hovered = if i == 2 { state.zoom_hovered } else { response.hovered() };
        let pressed = if i == 2 { state.zoom_pressed } else { response.is_pointer_button_down_on() };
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
            glyphs[i]
        };
        if group_hover || p.high_contrast {
            paint_window_glyph(painter, center, i, state.maximized, glyph_color);
        }
        if response.gained_focus() {
            response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        }
        if response.has_focus() {
            painter.circle_stroke(center, radius + 2.0, Stroke::new(1.0, p.focus));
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
    let reveal_t = ui.ctx().animate_bool_with_time_and_easing(
        bar_resp.id.with("reveal"),
        pointer_in_zone || focused,
        ui.style().animation_time,
        theme::ease,
    );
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
    let inner_r = CornerRadius::same(inner_px);

    let painter = ui.painter().clone();
    let clip = ui.clip_rect();
    // Keep all segments reachable by keyboard and UIA, and clip pointer input to the painted dock.
    ui.set_clip_rect(clip.intersect(expanded.unwrap_or(Rect::NOTHING)));
    let mut selected_idx = 0;
    let mut responses = Vec::with_capacity(options.len());
    for (i, (opt, _, label)) in options.iter().enumerate() {
        let seg =
            Rect::from_min_size(pos2(rect.left() + seg_w * i as f32, rect.top()), vec2(seg_w, height)).shrink(2.0);
        let response = ui.interact(seg, segment_id(i), Sense::click());
        let selected = *value == *opt;
        if selected {
            selected_idx = i;
        }
        if response.clicked() && enabled && !selected {
            *value = *opt;
            selected_idx = i;
        }
        let label_owned = (*label).to_string();
        response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, selected, &label_owned));
        responses.push(response);
    }

    if focused != responses.iter().any(Response::has_focus) {
        ui.ctx().request_repaint();
    }

    let mut visible = expanded.unwrap_or(Rect::NOTHING);
    if reveal_t < 0.99
        && let Some(&(_, active_sym, active_label)) = options.get(selected_idx).or_else(|| options.first())
    {
        let collapsed_alpha = (1.0 - reveal_t).clamp(0.0, 1.0);
        let text_color = (if enabled { p.text } else { p.text_muted }).gamma_multiply(collapsed_alpha);
        let galley = painter.layout_no_wrap(active_label.to_string(), semibold(12.5), text_color);
        let pill_w = (116.0_f32).max(galley.size().x + 42.0).min(rect.width());
        let trigger = Rect::from_center_size(rect.center(), vec2(pill_w, 28.0));
        visible = visible.union(trigger);
        let trigger_r = CornerRadius::same(14);
        if !p.high_contrast {
            let shadow =
                egui::Shadow { offset: [0, 1], blur: 4, spread: 0, color: p.shadow.gamma_multiply(collapsed_alpha) };
            painter.add(shadow.as_shape(trigger, trigger_r));
        }
        painter.rect_filled(trigger, trigger_r, p.surface.gamma_multiply(collapsed_alpha));
        painter.rect_stroke(
            trigger,
            trigger_r,
            Stroke::new(1.0, p.border.gamma_multiply(collapsed_alpha)),
            StrokeKind::Inside,
        );
        if !p.high_contrast {
            painter.hline(
                (trigger.left() + 14.0)..=(trigger.right() - 14.0),
                trigger.top() + 1.0,
                Stroke::new(1.0, p.highlight.gamma_multiply(collapsed_alpha)),
            );
        }
        let content_w = 14.0 + 6.0 + galley.size().x;
        let left_x = (trigger.center().x - content_w * 0.5).round();
        let sym_rect = Rect::from_center_size(pos2(left_x + 7.0, trigger.center().y), Vec2::splat(14.0));
        paint_symbol(&painter, sym_rect, active_sym, text_color);
        painter.galley(pos2(left_x + 20.0, (trigger.center().y - galley.size().y * 0.5).round()), galley, text_color);
    }

    if let Some(dock_rect) = expanded {
        let alpha = reveal_t.clamp(0.0, 1.0);

        if !p.high_contrast {
            let shadow = egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: p.shadow.gamma_multiply(alpha) };
            painter.add(shadow.as_shape(dock_rect, outer_r));
        }
        painter.rect_filled(dock_rect, outer_r, p.surface.gamma_multiply(alpha));
        painter.rect_stroke(dock_rect, outer_r, Stroke::new(1.0, p.border.gamma_multiply(alpha)), StrokeKind::Inside);
        if !p.high_contrast && dock_rect.width() > f32::from(outer_px) * 2.0 + 4.0 {
            painter.hline(
                (dock_rect.left() + f32::from(outer_px))..=(dock_rect.right() - f32::from(outer_px)),
                dock_rect.top() + 1.0,
                Stroke::new(1.0, p.highlight.gamma_multiply(alpha)),
            );
        }

        let dock_painter = ui.painter();
        let anim_idx = ui.ctx().animate_value_with_time(
            bar_resp.id.with("dock_pill"),
            selected_idx as f32,
            ui.style().animation_time,
        );
        let pill_x = (rect.left() + seg_w * anim_idx + 2.0).round();
        let pill_w = (seg_w - 4.0).round().max(8.0);
        let pill = Rect::from_min_size(pos2(pill_x, rect.top() + 2.0), vec2(pill_w, height - 4.0));
        if !p.high_contrast {
            let shadow = egui::Shadow { offset: [0, 1], blur: 3, spread: 0, color: p.shadow.gamma_multiply(alpha) };
            dock_painter.add(shadow.as_shape(pill, inner_r));
        }
        dock_painter.rect_filled(pill, inner_r, p.selection.gamma_multiply(alpha));
        if p.high_contrast {
            dock_painter.rect_stroke(
                pill,
                inner_r,
                Stroke::new(1.0, p.accent.gamma_multiply(alpha)),
                StrokeKind::Inside,
            );
        } else {
            dock_painter.rect_stroke(
                pill,
                inner_r,
                Stroke::new(1.0, p.border.gamma_multiply(alpha)),
                StrokeKind::Inside,
            );
            let inset = f32::from(inner_px);
            if pill.width() > inset * 2.0 + 2.0 {
                dock_painter.hline(
                    (pill.left() + inset)..=(pill.right() - inset),
                    pill.top() + 0.5,
                    Stroke::new(1.0, p.highlight.gamma_multiply(alpha)),
                );
            }
        }

        for (i, (opt, sym, label)) in options.iter().enumerate() {
            let seg =
                Rect::from_min_size(pos2(rect.left() + seg_w * i as f32, rect.top()), vec2(seg_w, height)).shrink(2.0);
            let selected = *value == *opt;
            let resp = &responses[i];
            let target_mag = if resp.has_focus() {
                1.0
            } else if pointer_in_zone && let Some(pt) = pointer_pos {
                let dist = ((pt.x - seg.center().x).abs() / (seg_w * 1.25)).clamp(0.0, 1.0);
                0.5 * (1.0 + (dist * std::f32::consts::PI).cos())
            } else {
                0.0
            };
            let mag =
                ui.ctx().animate_value_with_time(bar_resp.id.with(("mag", i)), target_mag, ui.style().animation_time);

            if !selected && resp.hovered() {
                dock_painter.rect_filled(seg, inner_r, p.surface_hover.gamma_multiply(alpha));
            }
            let base_color = if !enabled {
                p.text_muted.gamma_multiply(0.6)
            } else if selected {
                p.selection_text
            } else if mag > 0.2 {
                lerp_color(p.text_muted, p.text, (mag - 0.2) / 0.8)
            } else {
                p.text_muted
            };
            let color = base_color.gamma_multiply(alpha);
            let galley = dock_painter.layout_no_wrap((*label).to_string(), semibold(13.0), color);
            let icon_size = 13.0 + 6.0 * mag;
            let gap = 5.0;
            let group_w = 13.0 + gap + galley.size().x;
            let base_left = (seg.center().x - group_w * 0.5).round();
            let icon_center = pos2((base_left + 6.5 - 1.5 * mag).round(), (seg.center().y - 4.5 * mag).round());
            let text_pos = pos2(
                (base_left + 13.0 + gap + 1.5 * mag).round(),
                (seg.center().y - galley.size().y * 0.5 - 1.5 * mag).round(),
            );

            if mag > 0.05 {
                let badge = Rect::from_center_size(icon_center, Vec2::splat(icon_size + 7.0));
                let badge_r = CornerRadius::same(((badge.width() * 0.28).round() as u8).max(4));
                dock_painter.rect_filled(badge, badge_r, p.selection.gamma_multiply(mag * alpha));
                dock_painter.rect_stroke(
                    badge,
                    badge_r,
                    Stroke::new(1.0, p.highlight.gamma_multiply(mag * alpha)),
                    StrokeKind::Inside,
                );
            }
            paint_symbol(dock_painter, Rect::from_center_size(icon_center, Vec2::splat(icon_size)), *sym, color);
            dock_painter.galley(text_pos, galley, color);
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
        paint_symbol(painter, rect.shrink(rect.width() * 0.22), sym, look.p.accent);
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
        .fill(look.p.surface)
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
    use crate::settings::{Density, MIN_WIDTH};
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
}
