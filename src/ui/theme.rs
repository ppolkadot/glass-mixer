//! Design tokens and egui style setup.
//!
//! Dark and light palettes are designed separately (light is not an inverted
//! dark). Glass variants use translucent surfaces over the DWM backdrop;
//! opaque variants are used when glass is off or unsupported.

use crate::settings::{Accent, Density, Style};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2, Visuals};

/// Which material renders the window and its surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Classic,
    LiquidSolid,
    LiquidGlass,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub glass: bool,
    pub high_contrast: bool,
    pub material: Material,
    /// Window background: a translucent tint over the backdrop, or opaque.
    pub base: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    /// Opaque-enough fill for popups, inputs and toasts.
    pub surface_strong: Color32,
    /// Card fill.
    pub card: Color32,
    /// Dock fill.
    pub dock: Color32,
    /// Top-edge highlight on the dock.
    pub dock_highlight: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    /// Label of a disabled control. Stays dim where glass brightens `text_muted`.
    pub text_disabled: Color32,
    pub track: Color32,
    /// Fill of slider rails, switches and swatches.
    pub accent: Color32,
    /// Hairline around an `accent` fill too close to the material to be seen; usually transparent.
    pub accent_edge: Color32,
    /// Accent-coloured symbols and strokes. Neutral where the accent itself would vanish.
    pub accent_ink: Color32,
    pub accent_soft: Color32,
    /// Accent-coloured text.
    pub accent_text: Color32,
    /// Scrim behind text or controls.
    pub scrim: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    /// "Muted" status text. The speaker symbol keeps the full `danger` colour.
    pub danger_text: Color32,
    pub warning: Color32,
    pub playing: Color32,
    /// "Playing" status text. The dot keeps the full `playing` colour.
    pub playing_text: Color32,
    pub focus: Color32,
    /// Neutral fill for the active segment/tab pill.
    pub selection: Color32,
    pub selection_text: Color32,
    /// 1 px top-edge specular highlight on cards.
    pub highlight: Color32,
    /// Soft neutral shadow for floating surfaces, active pills and thumbs.
    pub shadow: Color32,
    /// Off-state switch track fill.
    pub switch_off: Color32,
}

/// (dark-theme value, light-theme value). Light values are darker so they keep
/// at least 4.5:1 contrast against light surfaces.
pub fn accent_color(accent: Accent, dark: bool) -> Color32 {
    let (d, l) = match accent {
        Accent::Violet => (0x9b7bff, 0x6d28d9),
        Accent::Blue => (0x5b9dff, 0x1d4ed8),
        Accent::Teal => (0x2dd4bf, 0x0f766e),
        Accent::Green => (0x4ade80, 0x15803d),
        Accent::Amber => (0xfbbf24, 0xb45309),
        Accent::Coral => (0xfb7185, 0xbe123c),
        Accent::Pink => (0xf472b6, 0xbe185d),
        Accent::Black => (0x0c0c10, 0x16161d),
        Accent::White => (0xf4f4f8, 0xffffff),
        Accent::Graphite => (0xa1a1b0, 0x52525e),
        Accent::Sand => (0xe0b394, 0x8a5a3c),
        Accent::Sky => (0x38bdf8, 0x0369a1),
        Accent::Lime => (0xa3e635, 0x3f6b0c),
        Accent::Orange => (0xfb923c, 0xc8380a),
    };
    hex(if dark { d } else { l })
}

/// Black on dark and White on light are real fills that the material would swallow.
fn accent_blends_in(accent: Accent, dark: bool) -> bool {
    accent == if dark { Accent::Black } else { Accent::White }
}

/// Hairline for an accent fill, or transparent. Strong enough to take over wherever a mid-grey
/// backdrop comes too close to the fill itself.
pub fn accent_edge(accent: Accent, dark: bool) -> Color32 {
    match (accent_blends_in(accent, dark), dark) {
        (true, true) => white(184),
        (true, false) => black(168),
        _ => Color32::TRANSPARENT,
    }
}

/// Symbol drawn on top of an accent fill.
pub fn on_accent(accent: Accent, dark: bool) -> Color32 {
    hex(match (accent_blends_in(accent, dark), dark) {
        (true, true) => 0xf4f4f8,
        (true, false) => 0x16161d,
        (false, true) => 0x101014,
        (false, false) => 0xffffff,
    })
}

/// Accent-coloured symbols and strokes on the material.
fn accent_ink(accent: Accent, dark: bool) -> Color32 {
    match (accent_blends_in(accent, dark), dark) {
        (true, true) => hex(0xf4f4f8),
        (true, false) => hex(0x16161d),
        _ => accent_color(accent, dark),
    }
}

/// Accent-coloured text on glass keeps only a hint of its hue, like the status text:
/// a bright or dark window behind Acrylic leaves too little contrast for more.
fn accent_text_on_glass(ink: Color32, dark: bool) -> Color32 {
    if dark { mix(ink, Color32::WHITE, 0.86) } else { mix(ink, Color32::BLACK, 0.40) }
}

/// A fill so light that white on top of it disappears.
pub fn is_pale(c: Color32) -> bool {
    luminance(c) > 0.75
}

fn luminance(c: Color32) -> f32 {
    let channel = |v: u8| egui::ecolor::linear_f32_from_gamma_u8(v);
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// Overlay for the part of an accent rail that the level meter has reached. White on dark and
/// Black on light get a weaker one, because the rail itself must stay visible under it.
pub fn meter_tint(p: &Palette) -> Color32 {
    let inky = luminance(p.accent) < 0.02;
    match (is_pale(p.accent), p.dark) {
        (true, true) => black(44),
        (true, false) => black(70),
        (false, true) => white(70),
        (false, false) => white(if inky { 64 } else { 110 }),
    }
}

fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}

fn black(a: u8) -> Color32 {
    Color32::from_black_alpha(a)
}

/// Blends two opaque sRGB colours per channel.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

/// The only place that decides which material renders the window.
pub fn material(style: Style, glass_applied: bool, high_contrast: bool) -> Material {
    if style == Style::Classic || high_contrast {
        Material::Classic
    } else if glass_applied {
        Material::LiquidGlass
    } else {
        Material::LiquidSolid
    }
}

pub fn palette(dark: bool, glass: bool, accent: Accent, high_contrast: bool) -> Palette {
    if high_contrast {
        // Opaque, maximum-contrast palette; colour is never the only signal.
        let accent = hex(0xffd60a);
        return Palette {
            dark: true,
            glass: false,
            high_contrast: true,
            material: Material::Classic,
            base: Color32::BLACK,
            surface: Color32::BLACK,
            surface_hover: hex(0x1a1a1a),
            surface_strong: hex(0x101010),
            card: Color32::BLACK,
            dock: Color32::BLACK,
            dock_highlight: Color32::WHITE,
            border: Color32::WHITE,
            text: Color32::WHITE,
            text_muted: hex(0xe0e0e0),
            text_disabled: hex(0xe0e0e0),
            track: hex(0x808080),
            accent,
            accent_edge: Color32::TRANSPARENT,
            accent_ink: accent,
            accent_soft: alpha(accent, 60),
            accent_text: accent,
            scrim: Color32::TRANSPARENT,
            on_accent: Color32::BLACK,
            danger: hex(0xff6b6b),
            danger_text: hex(0xff6b6b),
            warning: hex(0xffd60a),
            playing: hex(0x3ff23f),
            playing_text: hex(0x3ff23f),
            focus: Color32::WHITE,
            selection: accent,
            selection_text: Color32::BLACK,
            highlight: Color32::WHITE,
            shadow: Color32::TRANSPARENT,
            switch_off: hex(0x808080),
        };
    }
    let accent_c = accent_color(accent, dark);
    let accent_edge = accent_edge(accent, dark);
    let accent_ink = accent_ink(accent, dark);
    let on_accent = on_accent(accent, dark);
    if dark {
        Palette {
            dark,
            glass,
            high_contrast: false,
            material: Material::Classic,
            base: if glass { Color32::from_rgba_unmultiplied(16, 16, 22, 96) } else { hex(0x1b1b22) },
            surface: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 14) } else { hex(0x24242d) },
            // Greys, not white: the same step over an ordinary window, and hardly any over a bright one,
            // where white would take the contrast from the labels.
            surface_hover: if glass { Color32::from_rgba_unmultiplied(134, 134, 134, 42) } else { hex(0x2d2d38) },
            surface_strong: hex(0x2b2b35),
            card: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 14) } else { hex(0x24242d) },
            dock: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 14) } else { hex(0x24242d) },
            dock_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, if glass { 24 } else { 16 }),
            border: Color32::from_rgba_unmultiplied(255, 255, 255, if glass { 22 } else { 18 }),
            // Glass keeps its transparency. The ink alone carries contrast over bright windows.
            text: hex(if glass { 0xffffff } else { 0xf4f4f8 }),
            text_muted: hex(if glass { 0xf2f3f8 } else { 0xb4b4c3 }),
            text_disabled: hex(0xb4b4c3),
            track: Color32::from_rgba_unmultiplied(255, 255, 255, 40),
            accent: accent_c,
            accent_edge,
            accent_ink,
            accent_soft: alpha(accent_ink, 48),
            accent_text: if glass { accent_text_on_glass(accent_ink, dark) } else { accent_ink },
            scrim: Color32::TRANSPARENT,
            on_accent,
            danger: hex(0xff8a8a),
            danger_text: hex(if glass { 0xfff2f2 } else { 0xff8a8a }),
            warning: hex(0xf59e0b),
            playing: hex(0x4ade80),
            playing_text: hex(if glass { 0xdcfce7 } else { 0x4ade80 }),
            focus: hex(0xffffff),
            selection: if glass { Color32::from_rgba_unmultiplied(156, 156, 156, 64) } else { hex(0x383844) },
            selection_text: hex(if glass { 0xffffff } else { 0xf4f4f8 }),
            highlight: Color32::from_rgba_unmultiplied(255, 255, 255, if glass { 24 } else { 16 }),
            shadow: Color32::from_black_alpha(72),
            switch_off: Color32::from_rgba_unmultiplied(255, 255, 255, 38),
        }
    } else {
        Palette {
            dark,
            glass,
            high_contrast: false,
            material: Material::Classic,
            base: if glass { Color32::from_rgba_unmultiplied(250, 250, 253, 110) } else { hex(0xf2f2f6) },
            surface: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 150) } else { hex(0xffffff) },
            surface_hover: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 200) } else { hex(0xf7f7fb) },
            surface_strong: hex(0xffffff),
            card: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 150) } else { hex(0xffffff) },
            dock: if glass { Color32::from_rgba_unmultiplied(255, 255, 255, 150) } else { hex(0xffffff) },
            dock_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, if glass { 160 } else { 120 }),
            border: Color32::from_rgba_unmultiplied(0, 0, 0, if glass { 20 } else { 24 }),
            text: hex(0x16161d),
            text_muted: hex(if glass { 0x3d3f4c } else { 0x52525e }),
            text_disabled: hex(0x52525e),
            track: Color32::from_rgba_unmultiplied(0, 0, 0, 34),
            accent: accent_c,
            accent_edge,
            accent_ink,
            accent_soft: alpha(accent_ink, 36),
            accent_text: if glass { accent_text_on_glass(accent_ink, dark) } else { accent_ink },
            scrim: Color32::TRANSPARENT,
            on_accent,
            danger: hex(0xc81e1e),
            danger_text: hex(if glass { 0x8f1010 } else { 0xc81e1e }),
            warning: hex(0x995400),
            playing: hex(0x15803d),
            playing_text: hex(if glass { 0x0b4f25 } else { 0x15803d }),
            focus: hex(0x16161d),
            selection: hex(0xffffff),
            selection_text: hex(0x16161d),
            highlight: Color32::from_rgba_unmultiplied(255, 255, 255, if glass { 160 } else { 120 }),
            shadow: Color32::from_black_alpha(20),
            switch_off: Color32::from_rgba_unmultiplied(120, 120, 136, 48),
        }
    }
}

/// The palette for the selected style; Classic and high contrast keep `palette`.
pub fn styled_palette(style: Style, dark: bool, glass: bool, accent: Accent, high_contrast: bool) -> Palette {
    let material = material(style, glass, high_contrast);
    if material == Material::Classic {
        return palette(dark, glass, accent, high_contrast);
    }
    let accent_c = accent_color(accent, dark);
    let accent_edge = accent_edge(accent, dark);
    let accent_ink = accent_ink(accent, dark);
    let accent_text = if dark { mix(accent_ink, Color32::WHITE, 0.40) } else { mix(accent_ink, Color32::BLACK, 0.30) };
    let accent_soft = alpha(accent_ink, if dark { 48 } else { 36 });
    let on_accent = on_accent(accent, dark);
    let focus = if dark { hex(0xffffff) } else { hex(0x16161d) };
    if glass {
        // Match the entire Classic stack, including the open gaps and unbacked app rows.
        // Keep Melted typography and status colours without tinting the material beneath them.
        // Muted and status text come from the Classic glass ink.
        let classic = palette(dark, true, accent, false);
        let text = if dark { classic.text } else { hex(0x12131b) };
        return Palette {
            material,
            text,
            selection_text: text,
            danger: if dark { hex(0xffa3a3) } else { hex(0xa81313) },
            warning: if dark { hex(0xfbbf24) } else { hex(0x784200) },
            playing: if dark { hex(0x4ade80) } else { hex(0x10632f) },
            ..classic
        };
    }
    match dark {
        true => {
            let card = hex(0x1c1e2a);
            Palette {
                dark,
                glass,
                high_contrast: false,
                material,
                base: hex(0x14161f),
                surface: white(10),
                surface_hover: white(16),
                surface_strong: hex(0x2a2d3c),
                card,
                dock: hex(0x282c3c),
                dock_highlight: white(44),
                border: white(22),
                text: hex(0xf4f6fc),
                text_muted: hex(0xbfc3d4),
                text_disabled: hex(0xbfc3d4),
                track: white(46),
                accent: accent_c,
                accent_edge,
                accent_ink,
                accent_soft,
                accent_text,
                scrim: card,
                on_accent,
                danger: hex(0xffa3a3),
                danger_text: hex(0xffa3a3),
                warning: hex(0xfbbf24),
                playing: hex(0x4ade80),
                playing_text: hex(0x4ade80),
                focus,
                selection: white(34),
                selection_text: hex(0xf4f6fc),
                highlight: white(8),
                shadow: black(84),
                switch_off: white(42),
            }
        }
        false => {
            let card = hex(0xfdfdff);
            Palette {
                dark,
                glass,
                high_contrast: false,
                material,
                base: hex(0xe8ebf4),
                surface: black(5),
                surface_hover: black(9),
                surface_strong: hex(0xffffff),
                card,
                dock: hex(0xffffff),
                dock_highlight: white(255),
                border: black(30),
                text: hex(0x12131b),
                text_muted: hex(0x4a4c5a),
                text_disabled: hex(0x4a4c5a),
                track: black(40),
                accent: accent_c,
                accent_edge,
                accent_ink,
                accent_soft,
                accent_text,
                scrim: card,
                on_accent,
                danger: hex(0xa81313),
                danger_text: hex(0xa81313),
                warning: hex(0x784200),
                playing: hex(0x10632f),
                playing_text: hex(0x10632f),
                focus,
                selection: hex(0xffffff),
                selection_text: hex(0x12131b),
                highlight: white(120),
                shadow: black(24),
                switch_off: Color32::from_rgba_unmultiplied(120, 120, 136, 64),
            }
        }
    }
}

/// Size tokens derived from the density setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub pad: f32,
    pub gap: f32,
    pub row_height: f32,
    pub icon: f32,
    pub button: f32,
    pub radius: u8,
    pub radius_inner: u8,
}

pub fn metrics(density: Density) -> Metrics {
    match density {
        Density::Comfortable => {
            Metrics { pad: 16.0, gap: 12.0, row_height: 52.0, icon: 28.0, button: 32.0, radius: 12, radius_inner: 8 }
        }
        Density::Compact => {
            Metrics { pad: 12.0, gap: 8.0, row_height: 40.0, icon: 22.0, button: 28.0, radius: 10, radius_inner: 6 }
        }
    }
}

pub fn ease(t: f32) -> f32 {
    egui::emath::easing::cubic_out(t)
}

pub mod motion {
    pub const VIEW: f32 = 0.16;
    pub fn ease(t: f32) -> f32 {
        super::ease(t)
    }
}

pub fn duration(ui: &egui::Ui, seconds: f32) -> f32 {
    ui.style().animation_time * (seconds / 0.16)
}

pub fn apply(ctx: &egui::Context, p: &Palette, m: &Metrics, animations: bool) {
    let mut style = egui::Style {
        text_styles: [
            (TextStyle::Heading, FontId::new(17.0, FontFamily::Name(crate::platform::fonts::SEMIBOLD.into()))),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into(),
        ..Default::default()
    };
    style.animation_time = if animations { 0.16 } else { 0.0 };
    style.scroll_animation = if animations && !p.high_contrast {
        egui::style::ScrollAnimation::duration(0.12)
    } else {
        egui::style::ScrollAnimation::none()
    };
    style.spacing.item_spacing = Vec2::new(8.0, if m.row_height > 46.0 { 8.0 } else { 4.0 });
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, m.button - 4.0);
    style.spacing.combo_height = 300.0;
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.selectable_labels = false;

    let r = CornerRadius::same(m.radius);
    let small = CornerRadius::same(m.radius_inner);
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.text_muted);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = p.surface_strong;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    v.window_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: p.shadow };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: p.shadow };
    v.extreme_bg_color = p.surface_strong;
    v.text_edit_bg_color = Some(p.surface);
    v.faint_bg_color = p.surface;
    v.hyperlink_color = p.accent_text;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.5, p.accent_ink);
    v.text_cursor.stroke = Stroke::new(2.0, p.accent_ink);
    v.error_fg_color = p.danger;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = small;
    for (wv, fill, stroke) in [
        (&mut w.inactive, p.surface, p.border),
        (&mut w.hovered, p.surface_hover, p.accent_soft),
        (&mut w.active, p.surface_hover, p.accent_ink),
        (&mut w.open, p.surface_hover, p.accent_ink),
    ] {
        wv.bg_fill = fill;
        wv.weak_bg_fill = fill;
        wv.bg_stroke = Stroke::new(1.0, stroke);
        wv.fg_stroke = Stroke::new(1.5, p.text);
        wv.corner_radius = small;
        wv.expansion = 0.0;
    }
    style.visuals = v;
    // Same style for egui's dark and light slots: the theme is chosen by us, and the
    // native title bar is themed through DWM in `platform::backdrop`.
    ctx.options_mut(|o| {
        o.sync_window_theme = false;
        // A notch travels roughly one mixer row. Pixel-based trackpad input is untouched.
        o.input_options.line_scroll_speed = 48.0;
    });
    ctx.all_styles_mut(|s| *s = style.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let channel = |v: u8| {
                let s = f32::from(v) / 255.0;
                if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn opaque_text_contrast_meets_wcag() {
        for dark in [false, true] {
            for accent in Accent::ALL {
                let p = palette(dark, false, accent, false);
                assert!(contrast(p.text, p.base) >= 4.5);
                assert!(contrast(p.text_muted, p.surface) >= 4.5);
            }
        }
    }

    #[test]
    fn the_first_seven_accents_keep_their_colors_and_need_no_help() {
        let old = [
            (0x9b7bff, 0x6d28d9),
            (0x5b9dff, 0x1d4ed8),
            (0x2dd4bf, 0x0f766e),
            (0x4ade80, 0x15803d),
            (0xfbbf24, 0xb45309),
            (0xfb7185, 0xbe123c),
            (0xf472b6, 0xbe185d),
        ];
        for (accent, (d, l)) in Accent::ALL.into_iter().zip(old) {
            for (dark, color) in [(true, hex(d)), (false, hex(l))] {
                let p = palette(dark, true, accent, false);
                assert_eq!((p.accent, p.accent_ink), (color, color), "{accent:?}");
                assert_eq!(palette(dark, false, accent, false).accent_text, color, "{accent:?}");
                assert_eq!(p.accent_edge, Color32::TRANSPARENT);
                assert_eq!(p.on_accent, if dark { hex(0x101014) } else { Color32::WHITE });
                assert!(!is_pale(p.accent), "{accent:?} keeps its white thumb and meter");
            }
        }
    }

    #[test]
    fn every_accent_fill_is_visible_and_carries_a_readable_mark() {
        for dark in [false, true] {
            for accent in Accent::ALL {
                for style in [Style::Classic, Style::LiquidGlass] {
                    let p = styled_palette(style, dark, false, accent, false);
                    let label = format!("{style:?} dark={dark} {accent:?}");
                    assert!(contrast(p.on_accent, p.accent) >= 4.5, "{label}: check mark");
                    // The knob of a switch that is on.
                    let knob = if is_pale(p.accent) { hex(0x16161d) } else { Color32::WHITE };
                    let need = if is_pale(p.accent) { 4.5 } else { 1.25 };
                    assert!(contrast(knob, p.accent) >= need, "{label}: knob {}", contrast(knob, p.accent));
                    let edge = p.accent.blend(p.accent_edge);
                    let seen = |under: Color32| contrast(p.accent, under).max(contrast(edge, under));
                    let solid = p.base.blend(p.card);
                    assert!(seen(solid) >= 3.0, "{label}: fill is {:.2} on solid material", seen(solid));
                    if p.accent_edge.a() == 0 {
                        // Saturated rails stay as approved on Acrylic; the white thumb carries the value there.
                        continue;
                    }
                    // A mid grey is the hard case: neither the fill nor a weak hairline stands out from it.
                    let glass = styled_palette(style, dark, true, accent, false);
                    for gray in acrylic_range(dark) {
                        let row = Color32::from_gray(gray).blend(glass.base);
                        for ground in [row, row.blend(glass.card)] {
                            for under in [ground, ground.blend(glass.surface_hover)] {
                                assert!(seen(under) >= 3.0, "{label}: {:.2} on {under:?}, Acrylic {gray}", seen(under));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Black and White have no hue to fall back on, so their rails must stay visible under a
    /// moving meter as well, and the meter visible on the rail.
    #[test]
    fn neutral_rails_stay_visible_under_the_level_meter() {
        for dark in [false, true] {
            for accent in [Accent::Black, Accent::White] {
                let p = palette(dark, true, accent, false);
                let rail = p.accent.blend(meter_tint(&p));
                let edge = p.accent.blend(p.accent_edge).blend(meter_tint(&p));
                let label = format!("dark={dark} {accent:?}");
                assert!(contrast(rail, p.accent) >= 1.4, "{label}: the meter is lost on its rail");
                for gray in acrylic_range(dark) {
                    let row = Color32::from_gray(gray).blend(p.base);
                    for ground in [row, row.blend(p.card)] {
                        for under in [ground, ground.blend(p.surface_hover)] {
                            let seen = contrast(rail, under).max(contrast(edge, under));
                            assert!(seen >= 3.0, "{label}: {seen:.2} on {under:?}, Acrylic {gray}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn saturated_accents_keep_their_approved_meter() {
        for (dark, tint) in [(true, white(70)), (false, white(110))] {
            for accent in Accent::ALL.into_iter().filter(|a| !matches!(a, Accent::Black | Accent::White)) {
                assert_eq!(meter_tint(&palette(dark, true, accent, false)), tint, "{accent:?}");
            }
        }
    }

    #[test]
    fn accents_are_told_apart_by_more_than_a_shade() {
        for dark in [false, true] {
            for (i, a) in Accent::ALL.into_iter().enumerate() {
                // Coral and Pink are the closest pair of the first seven, and stay as they were.
                for b in Accent::ALL.into_iter().skip(7.max(i + 1)) {
                    let [x, y] = [a, b].map(|c| accent_color(c, dark).to_array().map(i32::from));
                    let far: i32 = (0..3).map(|c| (x[c] - y[c]).abs()).sum();
                    assert!(far >= 40, "dark={dark}: {a:?} and {b:?} differ by {far}");
                }
            }
        }
    }

    #[test]
    fn material_resolver_table_and_high_contrast_equals_classic() {
        for (style, glass, high_contrast, expected) in [
            (Style::Classic, false, false, Material::Classic),
            (Style::Classic, true, false, Material::Classic),
            (Style::LiquidGlass, false, false, Material::LiquidSolid),
            (Style::LiquidGlass, true, false, Material::LiquidGlass),
            (Style::Classic, false, true, Material::Classic),
            (Style::Classic, true, true, Material::Classic),
            (Style::LiquidGlass, false, true, Material::Classic),
            (Style::LiquidGlass, true, true, Material::Classic),
        ] {
            assert_eq!(material(style, glass, high_contrast), expected);
        }
        for style in [Style::Classic, Style::LiquidGlass] {
            for dark in [false, true] {
                for glass in [false, true] {
                    for accent in Accent::ALL {
                        let p = styled_palette(style, dark, glass, accent, true);
                        assert_eq!(p, palette(dark, glass, accent, true));
                        assert_eq!(p.material, Material::Classic);
                    }
                }
            }
        }
    }

    #[test]
    fn classic_styled_palette_matches_palette_and_new_tokens() {
        for dark in [false, true] {
            for glass in [false, true] {
                for accent in Accent::ALL {
                    for high_contrast in [false, true] {
                        let p = styled_palette(Style::Classic, dark, glass, accent, high_contrast);
                        let old = palette(dark, glass, accent, high_contrast);
                        assert_eq!(p, old);
                        assert_eq!(p.material, Material::Classic);
                        assert_eq!(p.card, old.surface);
                        assert_eq!(p.dock, old.surface);
                        assert_eq!(p.dock_highlight, old.highlight);
                        assert_eq!(p.scrim, Color32::TRANSPARENT);
                        if !glass || high_contrast {
                            assert_eq!(p.accent_text, old.accent_ink);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn melted_palette_differs_from_classic_and_solid_is_opaque() {
        for dark in [false, true] {
            for glass in [false, true] {
                let p = styled_palette(Style::LiquidGlass, dark, glass, Accent::Violet, false);
                let classic = palette(dark, glass, Accent::Violet, false);
                assert_ne!(p, classic, "dark={dark}, glass={glass}");
                if glass {
                    assert_eq!(p.material, Material::LiquidGlass);
                    assert!(p.glass);
                } else {
                    assert_eq!(p.material, Material::LiquidSolid);
                    assert!(!p.glass);
                    assert_eq!(p.base.a(), 255);
                    assert_eq!(p.card.a(), 255);
                    assert_eq!(p.dock.a(), 255);
                }
                assert_eq!(p.scrim, if glass { Color32::TRANSPARENT } else { p.card });
            }
        }
    }

    #[test]
    fn beta_refraction_both_styles_share_native_surface_compositing() {
        for dark in [false, true] {
            for accent in Accent::ALL {
                let a = styled_palette(Style::Classic, dark, true, accent, false);
                let b = styled_palette(Style::LiquidGlass, dark, true, accent, false);
                for (name, left, right) in [
                    ("base", a.base, b.base),
                    ("card", a.card, b.card),
                    ("dock", a.dock, b.dock),
                    ("surface", a.surface, b.surface),
                    ("hover", a.surface_hover, b.surface_hover),
                    ("rows", a.scrim, b.scrim),
                    ("shadow", a.shadow, b.shadow),
                ] {
                    assert_eq!(left, right, "{name}, dark={dark}");
                }
                for stack in ["card", "card+hover", "card+surface", "dock", "dock+hover"] {
                    assert_eq!(layers(&a, stack), layers(&b, stack), "{stack}");
                }
            }
        }
    }

    #[test]
    fn melted_glass_base_stays_as_translucent_as_classic() {
        for dark in [false, true] {
            let melted = styled_palette(Style::LiquidGlass, dark, true, Accent::Violet, false);
            let classic = palette(dark, true, Accent::Violet, false);
            // The open window stays as see-through as Classic.
            assert_eq!(melted.base.a(), classic.base.a());
        }
    }

    fn relative_luminance(rgb: [f32; 3]) -> f32 {
        let channel = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
    }

    fn color_luminance(c: Color32) -> f32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        relative_luminance([f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0])
    }

    fn composite(desktop: [f32; 3], layers: &[Color32]) -> f32 {
        let mut out = desktop;
        for c in layers {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            let a = f32::from(a) / 255.0;
            let src = [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0];
            for i in 0..3 {
                out[i] = src[i] * a + out[i] * (1.0 - a);
            }
        }
        relative_luminance(out)
    }

    fn contrast_over_desktops(text: Color32, layers: &[Color32]) -> f32 {
        let black = composite([0.0; 3], layers);
        let white = composite([1.0; 3], layers);
        let (lo, hi) = (black.min(white), black.max(white));
        let t = color_luminance(text);
        if (lo..=hi).contains(&t) {
            return 1.0;
        }
        let end = if t < lo { lo } else { hi };
        (t.max(end) + 0.05) / (t.min(end) + 0.05)
    }

    /// Everything painted between the desktop and the text. The window tint always comes first.
    fn layers(p: &Palette, name: &str) -> Vec<Color32> {
        let mut layers = vec![p.base];
        layers.extend(match name {
            "card" => vec![p.card],
            "card+hover" => vec![p.card, p.surface_hover],
            "card+surface" => vec![p.card, p.surface],
            "card+hover+surface" => vec![p.card, p.surface_hover, p.surface],
            "dock" => vec![p.dock],
            "dock+hover" => vec![p.dock, p.surface_hover],
            "surface_strong" => vec![p.surface_strong],
            "dock+selection" => vec![p.dock, p.selection],
            "card+surface+selection" => vec![p.card, p.surface, p.selection],
            "card+accent_soft" => vec![p.card, p.accent_soft],
            other => panic!("unknown surface stack {other}"),
        });
        layers
    }

    #[test]
    fn melted_contrast_on_solid_and_neutral_glass_and_classic_floor_over_extreme_backings() {
        let text_surfaces =
            ["card", "card+hover", "card+surface", "card+hover+surface", "dock", "dock+hover", "surface_strong"];
        let accent_surfaces = ["card", "card+hover", "card+surface", "surface_strong"];
        let accent_mark_surfaces = ["card", "card+hover", "card+surface", "card+hover+surface", "card+accent_soft"];
        for dark in [false, true] {
            for glass in [false, true] {
                for accent in Accent::ALL {
                    let p = styled_palette(Style::LiquidGlass, dark, glass, accent, false);
                    let label = format!("dark={dark} glass={glass} accent={accent:?}");
                    let check = |token: &str, need: f32, surfaces: &[&str]| {
                        for surface in surfaces {
                            let mut stack = layers(&p, surface);
                            let ink = p_token(&p, token);
                            if glass {
                                // A transparent card cannot guarantee contrast against unknown desktop pixels.
                                // Keep Classic's worst-case floor, and gate nominal glass at full contrast.
                                let classic = palette(dark, true, accent, false);
                                let baseline =
                                    contrast_over_desktops(p_token(&classic, token), &layers(&classic, surface));
                                let extreme = contrast_over_desktops(ink, &stack);
                                assert!(
                                    extreme + 0.001 >= baseline.min(need),
                                    "{label}: {token} on {surface} fell from Classic {baseline:.3} to {extreme:.3}"
                                );
                                stack.insert(0, palette(dark, false, accent, false).base);
                            }
                            let ratio = contrast_over_desktops(ink, &stack);
                            assert!(ratio >= need, "{label}: {token} on {surface} is {ratio:.3}, needs {need}");
                        }
                    };
                    check("text", 4.5, &text_surfaces);
                    check("text_muted", 4.5, &text_surfaces);
                    check("selection_text", 4.5, &["dock+selection", "card+surface+selection"]);
                    for token in ["danger", "danger_text", "warning", "playing", "playing_text", "accent_text"] {
                        check(token, 4.5, &accent_surfaces);
                    }
                    check("accent_ink", 3.0, &accent_mark_surfaces);
                    check("focus", 3.0, &["card", "dock"]);
                }
            }
        }
    }

    /// Grey that Windows 11 Acrylic shows the app over a pure white (dark theme) or
    /// pure black (light theme) window, solved from the native preview captures.
    fn worst_acrylic(dark: bool) -> [f32; 3] {
        [if dark { 146.0 } else { 137.0 } / 255.0; 3]
    }

    /// Every grey of the native backdrop, from the matching to the opposite extreme of the window behind.
    fn acrylic_range(dark: bool) -> std::ops::RangeInclusive<u8> {
        let worst = (worst_acrylic(dark)[0] * 255.0).round() as u8;
        if dark { 0..=worst } else { worst..=255 }
    }

    #[test]
    fn labels_keep_their_contrast_on_every_plate_over_the_whole_acrylic_range() {
        for style in [Style::Classic, Style::LiquidGlass] {
            for dark in [false, true] {
                let p = styled_palette(style, dark, true, Accent::Violet, false);
                // An expanded mixer row keeps three quarters of the hover plate under its details.
                let expanded = p.surface_hover.gamma_multiply(0.75);
                for (name, ink, stack) in [
                    ("app row", p.text_muted, vec![]),
                    ("hovered app row", p.text_muted, vec![p.surface_hover]),
                    ("details of an app", p.text_muted, vec![expanded, p.surface]),
                    ("card", p.text_muted, vec![p.card]),
                    ("hovered settings row", p.text_muted, vec![p.card, p.surface_hover]),
                    ("button", p.text, vec![p.card, p.surface]),
                    ("hovered or open button", p.text, vec![p.card, p.surface_hover]),
                    ("button in the details of an app", p.text, vec![expanded, p.surface, p.surface]),
                ] {
                    let on = |gray: u8| {
                        let ground = Color32::from_gray(gray).blend(p.base);
                        contrast(ink, stack.iter().fold(ground, |c, l| c.blend(*l)))
                    };
                    let (gray, ratio) =
                        acrylic_range(dark).map(|g| (g, on(g))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                    println!("{style:?} dark={dark}: {name} at least {ratio:.2}, over Acrylic {gray}");
                    assert!(ratio >= 4.5, "{style:?} dark={dark}: {name} {ratio:.2} over Acrylic {gray}");
                }
            }
        }
    }

    #[test]
    fn dark_plates_look_as_before_over_ordinary_windows() {
        for style in [Style::Classic, Style::LiquidGlass] {
            let p = styled_palette(style, true, true, Accent::Violet, false);
            for (name, fill, was) in [("selected", p.selection, 34), ("hovered", p.surface_hover, 24)] {
                let [r, g, b, a] = fill.to_array();
                assert!(r == g && g == b && a <= 72, "{name}: neutral and translucent, {fill:?}");
                for gray in 0..=40 {
                    let card = Color32::from_gray(gray).blend(p.base).blend(p.card);
                    let (now, then) = (card.blend(fill).r(), card.blend(white(was)).r());
                    assert!(now.abs_diff(then) <= 6, "{name} over {gray}: {now}, was {then}");
                }
            }
        }
    }

    #[test]
    fn glass_status_and_muted_ink_stay_legible_over_measured_acrylic() {
        for style in [Style::Classic, Style::LiquidGlass] {
            for dark in [false, true] {
                for accent in Accent::ALL {
                    let p = styled_palette(style, dark, true, accent, false);
                    let under = composite(worst_acrylic(dark), &layers(&p, "card"));
                    let ink = color_luminance(p.accent_text);
                    let ratio = (ink.max(under) + 0.05) / (ink.min(under) + 0.05);
                    assert!(ratio >= 4.5, "{style:?} dark={dark} {accent:?}: accent text on a card is {ratio:.2}");
                }
                let p = styled_palette(style, dark, true, Accent::Violet, false);
                let row = vec![p.base, p.scrim];
                let hovered = vec![p.base, p.scrim, p.surface_hover];
                let mut checks = vec![("playing_text", "hovered row", hovered.clone())];
                checks.push(("danger_text", "hovered row", hovered));
                for token in ["playing_text", "danger_text", "text_muted"] {
                    checks.push((token, "row", row.clone()));
                    checks.push((token, "card", layers(&p, "card")));
                    checks.push((token, "dock", layers(&p, "dock")));
                }
                for (token, name, stack) in checks {
                    let ink = color_luminance(p_token(&p, token));
                    let under = composite(worst_acrylic(dark), &stack);
                    let ratio = (ink.max(under) + 0.05) / (ink.min(under) + 0.05);
                    assert!(ratio >= 4.5, "{style:?} dark={dark}: {token} on {name} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn glass_ink_leaves_solid_and_high_contrast_status_colors_alone() {
        for style in [Style::Classic, Style::LiquidGlass] {
            for dark in [false, true] {
                for (glass, high_contrast) in [(false, false), (false, true), (true, true)] {
                    let p = styled_palette(style, dark, glass, Accent::Violet, high_contrast);
                    assert_eq!((p.playing_text, p.danger_text), (p.playing, p.danger));
                    assert_eq!(p.text_disabled, p.text_muted);
                }
                // Brighter glass ink must not make a disabled label look enabled.
                let p = styled_palette(style, dark, true, Accent::Violet, false);
                let [text, muted, disabled] = [p.text, p.text_muted, p.text_disabled].map(color_luminance);
                let step = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(step(text, disabled) >= 1.8 && step(muted, disabled) >= 1.2, "{style:?} dark={dark}");
            }
        }
        assert_eq!(palette(true, false, Accent::Violet, false).text_muted, hex(0xb4b4c3));
        assert_eq!(palette(false, false, Accent::Violet, false).text_muted, hex(0x52525e));
    }

    fn p_token(p: &Palette, token: &str) -> Color32 {
        match token {
            "text" => p.text,
            "text_muted" => p.text_muted,
            "selection_text" => p.selection_text,
            "danger" => p.danger,
            "warning" => p.warning,
            "playing" => p.playing,
            "playing_text" => p.playing_text,
            "danger_text" => p.danger_text,
            "accent_text" => p.accent_text,
            "accent_ink" => p.accent_ink,
            "focus" => p.focus,
            other => panic!("unknown token {other}"),
        }
    }

    #[test]
    fn settled_melted_frame_requests_no_repaint() {
        for (style, glass) in [(Style::Classic, false), (Style::LiquidGlass, true), (Style::LiquidGlass, false)] {
            let mut h = crate::ui::test_support::Harness::new(Density::Comfortable);
            h.look.p = styled_palette(style, true, glass, Accent::Violet, false);
            apply(&h.ctx, &h.look.p, &h.look.m, false);
            let look = h.look;
            let mut active = 0usize;
            let mut on = true;
            let mut volume = 0.5;
            let options = [
                (0usize, crate::ui::widgets::Symbol::SlidersHorizontal, "Mixer"),
                (1, crate::ui::widgets::Symbol::Gear, "Devices"),
            ];
            h.run(360.0, 320.0, |ui| {
                crate::ui::widgets::top_dock_menu(ui, &look, &mut active, &options, 300.0);
                crate::ui::widgets::card(&look).show(ui, |ui| {
                    ui.label("Card");
                });
                crate::ui::widgets::toggle_row(ui, &look, &mut on, "Toggle", None);
                crate::ui::widgets::Slider::volume(&mut volume, "Volume", 180.0).show(ui, &look.p);
            });
            assert!(!h.ctx.has_requested_repaint(), "{style:?} glass={glass} asked for a repaint after settling");
        }
    }

    #[test]
    fn wheel_glides_one_row_without_overshoot() {
        use egui::{Event, Modifiers, MouseWheelUnit, TouchPhase, pos2, vec2};
        let h = crate::ui::test_support::Harness::new(Density::Comfortable);
        apply(&h.ctx, &h.look.p, &h.look.m, true);
        let frame = |events, frames| {
            let mut offset = 0.0;
            h.run_with_events_frames(360.0, 140.0, events, frames, |ui| {
                offset = egui::ScrollArea::vertical()
                    .max_height(100.0)
                    .show(ui, |ui| ui.allocate_space(vec2(200.0, 500.0)))
                    .state
                    .offset
                    .y;
            });
            offset
        };
        assert_eq!(frame(vec![Event::PointerMoved(pos2(50.0, 50.0))], 2), 0.0);
        let first = frame(
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, -1.0),
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            }],
            1,
        );
        let middle = frame(vec![], 3);
        let settled = frame(vec![], 32);
        assert!(0.0 < first && first < middle && middle < settled, "{first}, {middle}, {settled}");
        assert!((47.0..=49.0).contains(&settled), "one wheel notch traveled {settled} points");
        assert_eq!(frame(vec![], 4), settled);
    }

    #[test]
    fn tab_to_offscreen_control_animates_only_with_motion_enabled() {
        use egui::{Event, Key, Modifiers};
        for (animations, high_contrast) in [(true, false), (false, false), (true, true)] {
            let h = crate::ui::test_support::Harness::new(Density::Comfortable);
            let p = palette(true, false, Accent::Violet, high_contrast);
            apply(&h.ctx, &p, &h.look.m, animations);
            let frame = |events, frames, focus_first| {
                let mut offset = 0.0;
                let mut focused = false;
                h.run_with_events_frames(360.0, 140.0, events, frames, |ui| {
                    offset = egui::ScrollArea::vertical()
                        .max_height(100.0)
                        .show(ui, |ui| {
                            let first = ui.button("First");
                            if focus_first {
                                first.request_focus();
                            }
                            ui.add_space(200.0);
                            let last = crate::ui::widgets::scroll_on_focus(ui.button("Last"));
                            focused = last.has_focus();
                            ui.add_space(160.0);
                        })
                        .state
                        .offset
                        .y;
                });
                (offset, focused)
            };
            frame(vec![], 3, true);
            let tab = |pressed| Event::Key {
                key: Key::Tab,
                physical_key: Some(Key::Tab),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let (early, focused) = frame(vec![tab(true), tab(false)], 3, false);
            let (settled, still_focused) = frame(vec![], 20, false);
            assert!(focused && still_focused && settled > 100.0, "{focused}, {still_focused}, {settled}");
            if animations && !high_contrast {
                assert!(early > 0.0 && early < settled, "{early}, {settled}");
            } else {
                assert_eq!(early, settled, "focus should reveal immediately without animation");
            }
        }
    }

    #[test]
    fn duration_returns_zero_when_animations_are_disabled() {
        let h = crate::ui::test_support::Harness::new(Density::Comfortable);
        apply(&h.ctx, &h.look.p, &h.look.m, false);
        h.run(360.0, 120.0, |ui| assert_eq!(duration(ui, motion::VIEW), 0.0));
    }
}
