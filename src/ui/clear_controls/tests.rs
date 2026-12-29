use super::*;
use crate::settings::{Accent, Density};
use crate::ui::{
    Look,
    test_support::Harness,
    theme,
    widgets::{self, PickerItem, Symbol},
};
use egui::{Color32, Context, Event, Id, Key, Modifiers, Pos2, Rect, Shape, TextureId, pos2, vec2};
use std::time::Duration;

#[test]
fn refraction_is_on_for_existing_and_fresh_settings_until_it_is_turned_off() {
    for style in [Style::Classic, Style::LiquidGlass] {
        let p = theme::styled_palette(style, true, true, Accent::Blue, false);
        for (settings, expected) in [
            (serde_json::json!({"style": style}), true),
            (serde_json::json!({"style": style, "beta_refraction": true}), true),
            (serde_json::json!({"style": style, "beta_refraction": false}), false),
        ] {
            let settings: Settings = serde_json::from_value(settings).unwrap();
            assert_eq!(eligible(&settings, &p, GlassStatus::Active, true), expected, "{style:?}");
        }
    }
}

#[test]
fn beta_refraction_admits_the_real_material_for_both_styles() {
    let h = Harness::new(Density::Compact);
    for style in [Style::Classic, Style::LiquidGlass] {
        let p = theme::styled_palette(style, true, true, Accent::Violet, false);
        let look = Look { p, ..h.look };
        let (_, out) = paint(&h.ctx, &look, true, 1.0, vec![]);
        assert_eq!(images(&out).len(), 3, "{style:?}");
    }
}

#[test]
fn beta_refraction_enforces_all_live_glass_gates() {
    let p = theme::palette(true, true, Accent::Blue, false);
    let mut settings = Settings::default();
    assert!(eligible(&settings, &p, GlassStatus::Active, true));
    for status in [
        GlassStatus::TurnedOff,
        GlassStatus::TransparencyOff,
        GlassStatus::Unsupported,
        GlassStatus::HighContrast,
        GlassStatus::Rejected,
        GlassStatus::RendererFallback,
    ] {
        assert!(!eligible(&settings, &p, status, true));
    }
    assert!(!eligible(&settings, &p, GlassStatus::Active, false));
    for blocked in [
        Palette { high_contrast: true, ..p },
        Palette { glass: false, ..p },
        Palette { material: Material::LiquidGlass, ..p },
        Palette { material: Material::LiquidSolid, ..p },
    ] {
        assert!(!eligible(&settings, &blocked, GlassStatus::Active, true));
    }
    settings.glass = false;
    assert!(!eligible(&settings, &p, GlassStatus::Active, true));
    settings.glass = true;
    settings.style = Style::LiquidGlass;
    assert!(!eligible(&settings, &p, GlassStatus::Active, true));
}

fn input(time: f64, events: Vec<Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 330.0))),
        time: Some(time),
        events,
        ..Default::default()
    }
}

fn key(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key { key, pressed, repeat: false, physical_key: None, modifiers: Modifiers::NONE })
        .to_vec()
}

fn textures(ctx: &Context) -> usize {
    ctx.tex_manager().read().allocated().filter(|(_, m)| m.name == "Clear controls").count()
}

fn row(ui: &mut Ui, look: &Look, enabled: bool, opacity: f32) -> Vec<Response> {
    ui.painter().rect_filled(ui.max_rect(), 0, look.p.base);
    let pass = Pass::begin(ui, &look.p, enabled);
    ui.multiply_opacity(opacity);
    let results = widgets::card(look)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let a = button(ui, "Refresh");
                let b = small_button(ui, "Unpin");
                let c = add_button(ui, false, Button::new("Check file"));
                let d = widgets::icon_button(ui, look, Symbol::SpeakerSlash, "Unmute", Some(look.p.danger));
                let e = widgets::icon_button(ui, look, Symbol::ArrowClockwise, "Refresh devices", None);
                vec![a, b, c, d, e]
            })
            .inner
        })
        .inner;
    pass.finish(ui);
    results
}

// egui asserts on unconsumed texture deltas even during unwinding.
struct Tested(egui::FullOutput);
impl std::ops::Deref for Tested {
    type Target = egui::FullOutput;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Drop for Tested {
    fn drop(&mut self) {
        self.0.textures_delta.clear();
    }
}

fn paint(ctx: &Context, look: &Look, enabled: bool, opacity: f32, events: Vec<Event>) -> (Vec<Response>, Tested) {
    let mut buttons = vec![];
    let output = ctx.run_ui(input(ctx.cumulative_frame_nr() as f64 * 0.25, events), |ui| {
        buttons = row(ui, look, enabled, opacity);
    });
    (buttons, Tested(output))
}

fn images(out: &egui::FullOutput) -> Vec<&egui::Mesh> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Mesh(m) => Some(m.as_ref()),
            _ => None,
        })
        .collect()
}

#[test]
fn original_ids_geometry_clicks_and_sharp_foregrounds_survive_body_substitution() {
    for density in [Density::Comfortable, Density::Compact] {
        let h = Harness::new(density);
        let (a, stock) = paint(&h.ctx, &h.look, false, 1.0, vec![]);
        let (b, clear) = paint(&h.ctx, &h.look, true, 1.0, vec![]);
        assert_eq!(images(&clear).len(), 3, "resting icons stay bare, whatever their colour");
        for (old, new) in a.iter().zip(&b) {
            assert_eq!(
                (old.id, old.rect, old.interact_rect, old.sense, old.enabled()),
                (new.id, new.rect, new.interact_rect, new.sense, new.enabled())
            );
        }
        assert_eq!(stock.shapes.len(), clear.shapes.len());
        for (old, new) in stock.shapes.iter().zip(&clear.shapes) {
            if matches!(new.shape, Shape::Mesh(_)) {
                assert!(matches!(old.shape, Shape::Rect(_)));
                assert_eq!(old.clip_rect, new.clip_rect);
            } else {
                assert_eq!(old, new);
            }
        }

        for (i, item) in b.iter().enumerate() {
            let pos = item.rect.center();
            let pointer = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [vec![Event::PointerMoved(pos)], vec![pointer(true)]] {
                let (r, out) = paint(&h.ctx, &h.look, true, 1.0, events);
                assert!(!r.iter().any(Response::clicked));
                assert_eq!(images(&out).len(), if i >= 3 { 4 } else { 3 });
            }
            let (r, _) = paint(&h.ctx, &h.look, true, 1.0, vec![pointer(false)]);
            assert_eq!(r[i].clicked(), item.enabled());
            assert_eq!(r.iter().filter(|v| v.clicked()).count(), usize::from(item.enabled()));
        }
    }
}

#[test]
fn fades_focus_idle_and_texture_retirement_follow_the_actual_painter() {
    let h = Harness::new(Density::Comfortable);
    let ctx = &h.ctx;
    let (buttons, out) = paint(ctx, &h.look, true, 0.5, vec![]);
    let meshes = images(&out);
    assert_eq!(meshes.len(), 3);
    let alpha = |i: usize| meshes[i].vertices[0].color.a();
    assert_eq!(alpha(0), 128);
    assert!(alpha(2) < alpha(0) && alpha(2) > 0);

    buttons[0].request_focus();
    let (_, out) = paint(ctx, &h.look, true, 1.0, vec![]);
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Vec(parts) if matches!(parts.as_slice(),
        [Shape::Mesh(_), Shape::Rect(r)] if r.rect == buttons[0].rect.expand(2.0)
            && r.stroke.color == h.look.p.focus && r.stroke.width == 2.0))));

    let (r, _) = paint(ctx, &h.look, true, 1.0, key(Key::Space));
    assert!(r[0].clicked());

    for step in 0..8 {
        let (_, out) = paint(ctx, &h.look, true, 1.0, vec![]);
        assert_eq!(textures(ctx), 3);
        if step > 3 {
            assert!(out.textures_delta.is_empty());
            assert_eq!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX);
        }
    }
    let (_, out) = paint(ctx, &h.look, false, 1.0, vec![]);
    assert_eq!(textures(ctx), 0);
    assert_eq!(out.textures_delta.free.len(), 3);
    assert!(images(&out).is_empty());
}

#[test]
fn only_earlier_material_affects_the_body_even_if_later_ink_covers_the_control() {
    let h = Harness::new(Density::Comfortable);
    let draw = |before, after, label: &str| {
        let output = h.ctx.run_ui(input(1.0, vec![]), |ui| {
            let pass = Pass::begin(ui, &h.look.p, true);
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.card);
            ui.painter().line_segment([pos2(2.0, 2.0), pos2(61.0, 26.0)], (1.0, before));
            ui.painter().text(pos2(5.0, 5.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(12.0), after);
            let r = button(ui, "Refresh");
            ui.painter().rect_filled(r.rect, 0, after);
            pass.finish(ui);
        });
        let output = Tested(output);
        assert_eq!(images(&output).len(), 1);
        let id = images(&output)[0].texture_id;
        assert_ne!(id, TextureId::default());
        let uploaded = output.textures_delta.set.contains_key(&id);

        (id, uploaded)
    };
    let (id, uploaded) = draw(Color32::WHITE, Color32::RED, "first");
    assert!(uploaded);
    assert_eq!(draw(Color32::WHITE, Color32::GREEN, "different"), (id, false));
    assert_eq!(draw(Color32::BLUE, Color32::GREEN, "different"), (id, true));
}

#[test]
fn open_picker_keeps_trigger_focus_listbox_navigation_and_click_selection() {
    let h = Harness::new(Density::Comfortable);
    let items = ["Desk", "Headset", "Monitor"].map(|name| PickerItem {
        value: name,
        label: name.to_owned(),
        selected: name == "Desk",
    });
    let mut choices = vec![];
    let mut draw = |events| {
        h.run_with_events(400.0, 300.0, events, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            let (_, picked) = widgets::picker(ui, &h.look, Id::new("sound"), "Output", 200.0, "Desk".into(), &items);
            choices.extend(picked);
            // Drawn later on the background layer, so it is below the popup.
            ui.painter().circle_filled(pos2(70.0, 66.0), 7.0, Color32::WHITE);
            pass.finish(ui);
        })
    };
    draw(vec![]);
    draw(key(Key::Tab));
    let f = draw(key(Key::Enter));
    assert_eq!(textures(&h.ctx), 2, "trigger and popup");
    assert!(
        f.widgets.iter().any(|w| w.role == egui::accesskit::Role::ComboBox && w.focused && w.expanded == Some(true))
    );
    assert!(f.widgets.iter().any(|w| w.role == egui::accesskit::Role::ListBox));
    let f = draw(key(Key::ArrowDown));
    assert!(f.widgets.iter().any(|w| w.name == "Headset" && w.active));
    assert!(f.widgets.iter().any(|w| w.name == "Desk" && w.selected == Some(true)));
    draw(key(Key::Escape));
    assert_eq!(textures(&h.ctx), 1);
    draw(key(Key::Space));
    let f = draw(key(Key::End));
    let pos = f.widgets.iter().find(|w| w.name == "Headset").unwrap().bounds.unwrap().center();
    draw(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(vec![Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    assert_eq!(choices, ["Headset"]);
    assert_eq!(textures(&h.ctx), 1);
}

fn focused_button(density: Density, tight: bool) -> (Tested, Rect, Color32) {
    let h = Harness::new(density);
    let mut rect = Rect::NOTHING;
    let mut draw = |events| {
        let mut focused = false;
        let output = h.ctx.run_ui(input(h.ctx.cumulative_frame_nr() as f64 * 0.2, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect().shrink(20.0)));
            if tight && rect.is_positive() {
                child.set_clip_rect(rect);
            }
            let response = button(&mut child, "Refresh");
            rect = response.rect;
            focused = response.has_focus();
            if !tight {
                ui.painter().rect_filled(rect.expand(6.0), 0, Color32::RED);
            }
            pass.finish(ui);
        });
        (Tested(output), focused)
    };
    draw(vec![]);
    let (out, focused) = draw(key(Key::Tab));
    assert!(focused);
    (out, rect, h.look.p.focus)
}

#[test]
fn keyboard_focus_paints_with_the_button_before_its_label_and_opaque_siblings() {
    for density in [Density::Comfortable, Density::Compact] {
        let (out, rect, focus) = focused_button(density, false);
        let index = out.shapes.iter().position(|s| matches!(&s.shape, Shape::Text(_))).unwrap();
        assert!(matches!(&out.shapes[index - 1].shape, Shape::Vec(parts) if matches!(parts.as_slice(),
            [Shape::Mesh(_), Shape::Rect(r)] if r.rect == rect.expand(2.0) && r.stroke.color == focus
                && r.stroke_kind == StrokeKind::Outside)));
        assert!(matches!(&out.shapes.last().unwrap().shape, Shape::Rect(r) if r.fill == Color32::RED));
    }
}

#[test]
fn tightly_clipped_keyboard_focus_stays_inside_the_original_button_clip() {
    for density in [Density::Comfortable, Density::Compact] {
        let (out, rect, focus) = focused_button(density, true);
        assert!(out.shapes.iter().any(|s| s.clip_rect == rect
            && matches!(&s.shape, Shape::Vec(parts)
            if matches!(parts.as_slice(), [Shape::Mesh(_), Shape::Rect(r)]
                if r.rect == rect && r.stroke_kind == StrokeKind::Inside && r.stroke == Stroke::new(2.0, focus)))));
    }
}

#[test]
fn focus_only_icon_keeps_the_stock_plate_until_material_is_validated() {
    for density in [Density::Comfortable, Density::Compact] {
        let h = Harness::new(density);
        let draw = |enabled, events| {
            let mut stock_plate = false;
            let out = h.ctx.run_ui(input(h.ctx.cumulative_frame_nr() as f64 * 0.2, events), |ui| {
                let pass = Pass::begin(ui, &h.look.p, enabled);
                let r = widgets::icon_button(ui, &h.look, Symbol::ArrowClockwise, "Refresh", None);
                stock_plate = r.has_focus()
                    && ui.ctx().graphics(|g| {
                        g.get(ui.layer_id()).unwrap().all_entries().any(|s|
                        matches!(&s.shape, Shape::Rect(t) if t.rect == r.rect && t.fill == h.look.p.surface_hover))
                    });
                pass.finish(ui);
            });
            (Tested(out), stock_plate)
        };
        draw(false, vec![]);
        let (stock, focused) = draw(false, key(Key::Tab));
        assert!(focused);
        let (fallback, before_finish) = draw(true, vec![]);
        assert!(before_finish, "stock icon plate erased before eligibility check");
        assert_eq!(fallback.shapes, stock.shapes);
        assert_eq!(textures(&h.ctx), 0);
    }
}

fn check_picker_edge(dark: bool, origin: Pos2, bottom: bool, inset: f32, raw_base: bool) {
    let h = Harness::new(Density::Comfortable);
    let look = Look { p: theme::palette(dark, true, Accent::Violet, false), ..h.look };
    let p = look.p;
    theme::apply(&h.ctx, &p, &look.m, false);
    let screen = Rect::from_min_size(origin, vec2(481.0, 481.0) / 1.25);
    let items = [PickerItem { value: 1, label: "Desk".to_owned(), selected: true }];
    let mut at = pos2(if bottom { 40.0 } else { screen.right() - 160.0 - inset }, 40.0);
    let mut button = Id::NULL;
    let mut panel = Rect::NOTHING;
    let mut neutral = false;
    for step in 0..6 {
        let events = match step {
            1 => key(Key::Tab),
            2 => key(Key::Enter),
            _ => vec![],
        };
        let mut raw = input(f64::from(step) * 0.2, events);
        raw.screen_rect = Some(screen);
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(1.25);
        let out = h.ctx.run_ui(raw, |ui| {
            let base = if raw_base { screen } else { ui.max_rect() };
            ui.painter().rect_filled(base, 0, p.base);
            let pass = Pass::begin(ui, &p, true);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(at, screen.max)));
            let (r, _) = widgets::picker(&mut child, &look, Id::new("edge"), "Output", 160.0, "Desk".into(), &items);
            button = r.id;
            pass.finish(ui);
        });
        if step >= 3 {
            panel = h.ctx.memory(|m| m.area_rect(button.with("popup"))).expect("open picker");
            if step == 3 && bottom {
                at.y += screen.bottom() - panel.bottom() - inset;
            }
        }
        neutral = out.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Rect(r)
            if panel.contains(r.rect.center()) && r.fill == p.text.gamma_multiply(30.0 / 255.0)
                && r.stroke == Stroke::NONE)
        });
        out.drop_without_applying_deltas();
    }
    let gap = if bottom { screen.bottom() - panel.bottom() } else { screen.right() - panel.right() };
    assert!((gap - inset).abs() < 0.5 && gap < 12.0, "popup gap {gap} in {screen:?}");
    let cache = h.ctx.data(|d| d.get_temp::<Cache>(super::key()).unwrap());
    let trigger = cache.contains_key(&button);
    let popup = cache.contains_key(&button.with("popup"));
    assert_eq!(
        (trigger, popup, textures(&h.ctx), neutral),
        (true, true, 2, true),
        "dark={dark} origin={origin:?} bottom={bottom} inset={inset} raw={raw_base}"
    );
}

#[test]
fn fractional_viewport_edges_keep_both_picker_textures_and_the_neutral_selection() {
    for dark in [true, false] {
        for origin in [Pos2::ZERO, pos2(0.6, 0.6)] {
            for bottom in [false, true] {
                check_picker_edge(dark, origin, bottom, 4.0, false);
            }
        }
    }
}

#[test]
fn fractional_picker_uses_the_real_screen_extent_when_egui_rounds_the_root_outward() {
    for dark in [true, false] {
        for origin in [Pos2::ZERO, pos2(0.6, 0.6)] {
            for bottom in [false, true] {
                check_picker_edge(dark, origin, bottom, 4.0, true);
            }
        }
    }
}

#[test]
fn fractional_picker_keeps_the_trigger_when_its_last_texel_straddles_the_viewport() {
    for dark in [true, false] {
        for origin in [Pos2::ZERO, pos2(0.6, 0.6)] {
            check_picker_edge(dark, origin, false, 0.0, false);
        }
    }
}

#[test]
fn tightly_clipped_clear_icons_keep_keyboard_focus_without_changing_stock_fallback() {
    for density in [Density::Comfortable, Density::Compact] {
        for emphasized in [false, true] {
            let h = Harness::new(density);
            let mut rect = Rect::NOTHING;
            let mut draw = |enabled, material, events| {
                let out = h.ctx.run_ui(input(h.ctx.cumulative_frame_nr() as f64 * 0.2, events), |ui| {
                    if material {
                        ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                    }
                    let pass = Pass::begin(ui, &h.look.p, enabled);
                    if rect.is_positive() {
                        ui.set_clip_rect(rect);
                    }
                    let color = emphasized.then_some(h.look.p.accent);
                    rect = widgets::icon_button(ui, &h.look, Symbol::ArrowClockwise, "Refresh", color).rect;
                    pass.finish(ui);
                });
                Tested(out)
            };
            draw(false, false, vec![]);
            let stock = draw(false, false, key(Key::Tab));
            let missing = draw(true, false, vec![]);
            let clear = draw(true, true, vec![]);
            let ring = |s: &Shape| {
                matches!(s, Shape::Rect(r) if r.rect == rect
                && r.stroke_kind == StrokeKind::Inside && r.stroke == Stroke::new(2.0, h.look.p.focus))
            };
            assert!(clear.shapes.iter().any(|s| s.clip_rect == rect
                && match &s.shape {
                    Shape::Vec(parts) => parts.iter().any(ring),
                    shape => ring(shape),
                }));
            assert_eq!(textures(&h.ctx), 0, "focus alone draws no plate");
            assert_eq!(missing.shapes, stock.shapes);
        }
    }
}

#[test]
fn fractional_padding_extends_only_the_nearest_verified_material_on_all_four_edges() {
    let view = Rect::from_min_max(pos2(0.6, 0.6), pos2(25.4, 25.4));
    let bounds = Rect::from_min_max(Pos2::ZERO, pos2(26.0, 26.0));
    let draw = |gap: f32| {
        let mut base = view;
        base.max.x -= gap;
        let mut shapes = vec![(view, Shape::rect_filled(base, 0, Color32::BLACK))];
        // Only the first and last valid texel centers see colored material.
        for (lo, hi, color) in [(1.0, 2.0, Color32::RED), (24.0, 25.0, Color32::BLUE)] {
            for strip in
                [Rect::from_min_max(pos2(lo, 0.0), pos2(hi, 26.0)), Rect::from_min_max(pos2(0.0, lo), pos2(26.0, hi))]
            {
                shapes.push((strip, Shape::rect_filled(view.expand(2.0), 0, color)));
            }
        }
        let shapes: Vec<_> =
            shapes.into_iter().map(|(clip_rect, shape)| egui::epaint::ClippedShape { clip_rect, shape }).collect();
        material::Material::collect(shapes.iter(), bounds, view, 1.0, true).map(|m| m.raster())
    };
    let src = draw(0.0).expect("app-owned viewport covers the panel");
    assert_eq!(src.size, [26, 26]);
    for i in 0..26 {
        assert_eq!(src[(0, i)], src[(1, i)]);
        assert_eq!(src[(i, 0)], src[(i, 1)]);
        assert_eq!(src[(25, i)], src[(24, i)]);
        assert_eq!(src[(i, 25)], src[(i, 24)]);
    }
    assert_eq!((src[(0, 0)], src[(25, 25)]), (Color32::RED, Color32::BLUE));
    assert_eq!((src[(2, 2)], src[(23, 23)]), (Color32::BLACK, Color32::BLACK));
    assert!(draw(0.125).is_none(), "a real gap inside the viewport must invalidate the tile");
}

#[test]
fn keyboard_only_icon_focus_is_bare_and_keeps_its_ring() {
    let h = Harness::new(Density::Comfortable);
    let (buttons, _) = paint(&h.ctx, &h.look, true, 1.0, vec![]);
    let r = &buttons[4];
    r.request_focus();
    let (_, out) = paint(&h.ctx, &h.look, true, 1.0, vec![]);
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(t) if
        t.rect==r.rect.expand(2.0) && t.stroke.color==h.look.p.focus && t.stroke.width==2.0)));
    assert!(!out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(t) if t.rect==r.rect && t.fill.a()>0)));
    assert_eq!(images(&out).len(), 3);
}

#[test]
fn opted_in_menu_hover_and_selection_are_accent_independent() {
    let h = Harness::new(Density::Comfortable);
    let items = ["Desk", "Headset", "Monitor"].map(|name| PickerItem {
        value: name,
        label: name.to_owned(),
        selected: name == "Desk",
    });
    let mut over = Pos2::ZERO;
    for step in 0..8 {
        let events = match step {
            1 => key(Key::Tab),
            2 => key(Key::Enter),
            5 => vec![Event::PointerMoved(over)],
            6 => vec![Event::PointerButton {
                pos: over,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            _ => vec![],
        };
        let output = h.ctx.run_ui(input(f64::from(step) * 0.25, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            let (r, _) = widgets::picker(ui, &h.look, Id::new("neutral"), "Output", 240.0, "Desk".into(), &items);
            pass.finish(ui);
            let layer = LayerId::new(Order::Foreground, r.id.with("popup"));
            if step >= 4 {
                ui.ctx().graphics(|g| {
                    let list = g.get(layer).unwrap();
                    let p = h.look.p;
                    over = list
                        .all_entries()
                        .find_map(|s| match &s.shape {
                            Shape::Text(t) if t.galley.text() == "Headset" => {
                                Some(s.shape.visual_bounding_rect().center())
                            }
                            _ => None,
                        })
                        .unwrap();
                    if step >= 5 {
                        let colors = [p.accent, p.accent_soft];
                        for s in list.all_entries() {
                            if let Shape::Rect(t) = &s.shape {
                                assert!(!colors.contains(&t.fill) && !colors.contains(&t.stroke.color), "{step} {t:?}");
                            }
                        }
                    }
                });
            }
        });
        output.drop_without_applying_deltas();
    }
}

#[test]
fn the_selected_option_has_a_neutral_check_when_there_is_room() {
    let h = Harness::new(Density::Comfortable);
    let items = [PickerItem { value: 1, label: "Desk".to_owned(), selected: true }];
    let mut found = false;
    for events in [vec![], key(Key::Tab), key(Key::Enter), vec![]] {
        let output = h.ctx.run_ui(input(h.ctx.cumulative_frame_nr() as f64 * 0.2, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.card);
            let pass = Pass::begin(ui, &h.look.p, true);
            let (r, _) = widgets::picker(ui, &h.look, Id::new("check"), "Output", 240.0, "Desk".into(), &items);
            pass.finish(ui);
            let layer = LayerId::new(Order::Foreground, r.id.with("popup"));
            found = ui.ctx().graphics(|g| {
                g.get(layer).is_some_and(|list| {
                    list.all_entries().any(|s| {
                        matches!(&s.shape,Shape::LineSegment{stroke,..} if stroke.color==h.look.p.text)
                            && s.shape.visual_bounding_rect().left() > 180.0
                    })
                })
            });
        });
        output.drop_without_applying_deltas();
    }
    assert!(found, "checkmark missing from the selection");
}

#[test]
fn a_clipped_button_sees_the_deferred_card_fill_and_keeps_the_original_clip() {
    for dark in [true, false] {
        let h = Harness::new(Density::Compact);
        let look = Look { p: theme::palette(dark, true, Accent::Blue, false), ..h.look };
        let mut clip = Rect::NOTHING;
        let mut id = Id::NULL;
        let out = Tested(h.ctx.run_ui(input(0.0, vec![]), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, look.p.base);
            let pass = Pass::begin(ui, &look.p, true);
            widgets::card(&look).show(ui, |ui| {
                clip = ui.clip_rect().intersect(Rect::from_min_max(Pos2::ZERO, pos2(44.0, 90.0)));
                ui.set_clip_rect(clip);
                id = button(ui, "Refresh devices").id;
            });
            pass.finish(ui);
        }));
        let cache = h.ctx.data(|d| d.get_temp::<Cache>(super::key()).unwrap());
        let tile = &cache[&id];
        let image = tile.source.raster();
        assert_eq!(image[(10, image.height() / 2)], look.p.base.blend(look.p.card));
        let entry = out
            .shapes
            .iter()
            .find(|s| matches!(&s.shape, Shape::Mesh(m) if m.texture_id == tile.texture.id()))
            .unwrap();
        assert_eq!(entry.clip_rect, clip);
        assert!(entry.shape.visual_bounding_rect().right() > clip.right());
    }
}

#[test]
fn missing_or_unbounded_material_and_non_classic_styles_leave_stock_shapes() {
    let h = Harness::new(Density::Comfortable);
    let p = h.look.p;
    for (material, large, expected) in [
        (Some(p), false, 1),
        (None, false, 0),
        (Some(p), true, 0),
        (Some(Palette { high_contrast: true, ..p }), false, 0),
        (Some(Palette { material: Material::LiquidGlass, ..p }), false, 0),
        (Some(Palette { material: Material::LiquidSolid, ..p }), false, 0),
    ] {
        let mut raw = input(1.0, vec![]);
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 850.0)));
        let output = h.ctx.run_ui(raw, |ui| {
            if let Some(m) = material {
                ui.painter().rect_filled(ui.max_rect(), 0, m.base);
            }
            let pass = Pass::begin(ui, &material.unwrap_or(p), true);
            let size = if large { vec2(1550.0, 800.0) } else { vec2(90.0, 32.0) };
            add_button(ui, true, Button::new("Refresh").min_size(size));
            pass.finish(ui);
        });
        let out = Tested(output);
        assert_eq!(textures(&h.ctx), expected);
        assert_eq!(images(&out).len(), expected);
        if expected == 0 {
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape,Shape::Rect(b) if b.fill==p.surface && b.stroke.color==p.border))
            );
        }
    }
}

#[test]
fn an_open_menu_tracks_only_the_underlying_material_then_settles() {
    let h = Harness::new(Density::Comfortable);
    let ctx = &h.ctx;
    let p = h.look.p;
    let draw = |events, ink, x| {
        let mut id = Id::NULL;
        let output = ctx.run_ui(input(ctx.cumulative_frame_nr() as f64 * 0.25, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            let pass = Pass::begin(ui, &p, true);
            let items =
                ["A", "B", "C"].map(|name| PickerItem { value: name, label: name.to_owned(), selected: name == "A" });
            let (r, _) = widgets::picker(ui, &h.look, Id::new("backing"), "Output", 160.0, "A".into(), &items);
            id = r.id.with("popup");
            ui.painter().text(
                pos2(60.0, 80.0),
                egui::Align2::CENTER_CENTER,
                ink,
                egui::FontId::proportional(14.0),
                p.text,
            );
            ui.painter().rect_filled(Rect::from_min_size(pos2(x, 70.0), vec2(40.0, 6.0)), 3, p.text);
            ui.painter().circle_filled(pos2(x + 20.0, 73.0), 8.0, Color32::RED);
            pass.finish(ui);
        });
        let entry = ctx.data(|d| d.get_temp::<Cache>(super::key()).unwrap().get(&id).map(|entry| entry.texture.id()));
        (entry, Tested(output))
    };
    for events in [vec![], key(Key::Tab), key(Key::Enter), vec![], vec![]] {
        draw(events, "first", 60.0);
    }
    let (before, out) = draw(vec![], "second", 60.0);
    let id = before.expect("popup");
    assert!(!out.textures_delta.set.contains_key(&id));
    let (after, out) = draw(vec![], "second", 80.0);
    assert_eq!(after, Some(id));
    assert!(out.textures_delta.set.contains_key(&id));
    assert_eq!(out.textures_delta.set.len(), 1);
    assert_eq!(out.textures_delta.set[&id][0].pos, Some([0, 0]), "same-size popup upload");
    for _ in 0..4 {
        draw(vec![], "second", 80.0);
    }
    let (_, out) = draw(vec![], "second", 80.0);
    assert!(out.textures_delta.is_empty());
    assert_eq!(out.viewport_output[&egui::ViewportId::ROOT].repaint_delay, Duration::MAX);
    let (_, out) = draw(key(Key::Escape), "second", 80.0);
    assert!(out.textures_delta.free.contains(&id));
}

/// CPU side only: UI pass, popup raster and blur, and the texture update handed to the renderer.
#[test]
fn an_open_menu_over_a_changing_meter_reuses_one_bounded_tile() {
    let frames = if cfg!(debug_assertions) { 4 } else { 240 };
    let h = Harness::new(Density::Comfortable);
    let (ctx, p) = (&h.ctx, h.look.p);
    let draw = |events, meter: f32| {
        let mut id = Id::NULL;
        let start = std::time::Instant::now();
        let output = ctx.run_ui(input(ctx.cumulative_frame_nr() as f64 / 60.0, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            let pass = Pass::begin(ui, &p, true);
            let items = ["Studio speakers", "Headphones", "Display audio"].map(|name| PickerItem {
                value: name,
                label: name.to_owned(),
                selected: name == "Headphones",
            });
            let (r, _) = widgets::picker(ui, &h.look, Id::new("cost"), "Output", 384.0, "Headphones".into(), &items);
            id = r.id.with("popup");
            // The card, rails, fills, meters and thumbs that sit under the menu in the mixer.
            for row in 0..4 {
                let y = 60.0 + 26.0 * row as f32;
                let rail = Rect::from_min_size(pos2(20.0, y), vec2(360.0, 6.0));
                ui.painter().rect_filled(rail.expand(9.0), 10, p.card);
                ui.painter().rect_filled(rail, 3, p.track);
                let level = 360.0 * (meter + 0.17 * row as f32).fract();
                ui.painter().rect_filled(Rect::from_min_size(rail.min, vec2(level, 6.0)), 3, p.accent);
                ui.painter().circle_filled(pos2(20.0 + 200.0, y + 3.0), 9.0, Color32::WHITE);
            }
            pass.finish(ui);
        });
        let elapsed = start.elapsed().as_micros();
        let size = ctx.data(|d| {
            let cache = d.get_temp::<Cache>(super::key())?;
            cache.get(&id).map(|entry| (entry.texture.id(), entry.texture.size()))
        });
        (elapsed, size, Tested(output))
    };
    for events in [vec![], key(Key::Tab), key(Key::Enter)] {
        draw(events, 0.1);
    }
    for _ in 0..40 {
        draw(vec![], 0.1);
    }
    let (_, tile, _) = draw(vec![], 0.1);
    let (id, size) = tile.expect("open popup");
    assert!(size[0] * size[1] < 100_000, "{size:?}");
    let run = |moving: bool| {
        let mut times: Vec<_> = (0..frames)
            .map(|i| {
                let meter = if moving { ((i * 37 + 11) % 101) as f32 / 100.0 } else { 0.1 };
                let (time, tile, out) = draw(vec![], meter);
                assert_eq!(tile, Some((id, size)), "the popup keeps its texture");
                if moving {
                    assert_eq!(out.textures_delta.set[&id].len(), 1);
                    assert_eq!(out.textures_delta.set[&id][0].pos, Some([0, 0]), "no new storage");
                } else if i > 0 {
                    assert!(out.textures_delta.is_empty(), "a still backing costs no upload");
                }
                time
            })
            .collect();
        times.sort_unstable();
        (times[frames / 2], times[frames * 95 / 100], times[frames - 1])
    };
    let (still, moving) = (run(false), run(true));
    println!(
        "open menu {size:?} over {frames} frames, (median, p95, max) us: still {still:?}, moving meters {moving:?}"
    );
}

#[test]
fn each_visible_menu_frame_including_the_closing_click_keeps_its_opacity() {
    let run = |enabled| {
        let h = Harness::new(Density::Comfortable);
        let ctx = &h.ctx;
        theme::apply(ctx, &h.look.p, &h.look.m, true);
        let items = [PickerItem { value: 1, label: "Desk".to_owned(), selected: true }];
        let pos = pos2(320.0, 260.0);
        let mut frames = vec![];
        for step in 0..23 {
            let events = match step {
                1 => key(Key::Tab),
                2 => key(Key::Enter),
                18 => vec![Event::PointerMoved(pos)],
                19 | 20 => vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: step == 19,
                    modifiers: Modifiers::NONE,
                }],
                _ => vec![],
            };
            let mut found = None;
            let mut open = false;
            let mut shown = 0.0;
            let output = ctx.run_ui(input(f64::from(step) * 0.015, events), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                let pass = Pass::begin(ui, &h.look.p, enabled);
                let (r, _) = widgets::picker(ui, &h.look, Id::new("fading"), "Output", 150.0, "Desk".into(), &items);
                open = egui::ComboBox::is_open(ctx, r.id);
                pass.finish(ui);
                let popup = r.id.with("popup");
                let cache = ctx.data(|d| d.get_temp::<Cache>(super::key())).unwrap_or_default();
                if let Some(Optics::Panel(panel)) = cache.get(&popup).map(|e| e.optics) {
                    shown = panel.opacity;
                }
                let layer = LayerId::new(Order::Foreground, popup);
                found = ctx.graphics(|g| {
                    g.get(layer)?.all_entries().find_map(|s| {
                        let Shape::Vec(group) = &s.shape else {
                            return None;
                        };
                        match group.as_slice() {
                            [Shape::Rect(_), Shape::Rect(panel)] if panel.fill.a() != 0 => {
                                Some((false, panel.fill.a()))
                            }
                            // The tile carries the fade itself, so its corners can stay whole.
                            [Shape::Mesh(panel), Shape::Rect(hairline)] => {
                                assert_eq!(panel.vertices[0].color, Color32::WHITE);
                                assert_eq!(hairline.stroke.color, h.look.p.border.gamma_multiply(shown));
                                Some((true, (shown * 255.0).round() as u8))
                            }
                            _ => None,
                        }
                    })
                });
            });
            output.drop_without_applying_deltas();
            frames.push((open, found));
        }
        frames
    };
    let stock = run(false);
    let clear = run(true);
    assert!(stock.iter().any(|(_, v)| matches!(v, Some((false, 1..=254)))));
    assert!(matches!(stock[20], (false, Some((false, 255)))));
    for (step, ((open, panel), actual)) in stock.into_iter().zip(clear).enumerate() {
        assert_eq!(actual, (open, panel.map(|(_, a)| (true, a))), "frame {step}");
    }
}

#[test]
fn an_emphasized_icon_uses_the_same_neutral_lens_for_every_semantic_color() {
    for dark in [true, false] {
        let h = Harness::new(Density::Compact);
        let mut seen = None;
        let mut warm = 4;
        for accent in Accent::ALL {
            let look = Look { p: theme::palette(dark, true, accent, false), ..h.look };
            for color in [look.p.accent_ink, look.p.danger, look.p.playing] {
                let mut out = None;
                for _ in 0..std::mem::take(&mut warm) + 1 {
                    let at = vec![Event::PointerMoved(pos2(14.0, 14.0))];
                    out = Some(Tested(h.ctx.run_ui(input(0.0, at), |ui| {
                        ui.painter().rect_filled(ui.max_rect(), 0, look.p.base);
                        let pass = Pass::begin(ui, &look.p, true);
                        widgets::icon_button(ui, &look, Symbol::Checkmark, "Selected", Some(color));
                        pass.finish(ui);
                    })));
                }
                let out = out.unwrap();
                let id = images(&out).first().expect("hovered plate").texture_id;
                assert_eq!(*seen.get_or_insert(id), id);
                assert!(!out.textures_delta.set.contains_key(&id), "body changed for {color:?}");
                assert!(
                    out.shapes.iter().any(|s| matches!(&s.shape,Shape::LineSegment{stroke,..} if stroke.color==color))
                );
            }
        }
    }
}

/// A picker over a card with a rail, a thumb and text, as in the mixer.
fn covered_picker(h: &Harness, scale: f32, dx: f32, mut check: impl FnMut(&Ui, Id, Rect, usize)) {
    let p = h.look.p;
    let items = ["Desk", "Headset", "Monitor"].map(|name| PickerItem {
        value: name,
        label: name.to_owned(),
        selected: name == "Desk",
    });
    for step in 0..6 {
        let events = match step {
            1 => key(Key::Tab),
            2 => key(Key::Enter),
            _ => vec![],
        };
        let mut raw = input(f64::from(step) * 0.25, events);
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(scale);
        let output = h.ctx.run_ui(raw, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            let pass = Pass::begin(ui, &p, true);
            let at = Rect::from_min_size(pos2(20.0 + dx, 20.0 + dx), vec2(300.0, 40.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            let (r, _) =
                widgets::picker(&mut child, &h.look, Id::new("covered"), "Output", 240.0, "Desk".into(), &items);
            ui.painter().rect_filled(Rect::from_min_size(pos2(8.0, 60.0), vec2(440.0, 60.0)), 12, p.card);
            ui.painter().rect_filled(Rect::from_min_size(pos2(30.0, 90.0), vec2(400.0, 6.0)), 3, p.accent);
            ui.painter().circle_filled(pos2(120.0, 93.0), 8.0, Color32::WHITE);
            let font = egui::FontId::proportional(14.0);
            ui.painter().text(pos2(100.0, 110.0), egui::Align2::LEFT_TOP, "Sharp text below", font, p.text);
            // An older message in the same order as the popup, as a toast is.
            egui::Area::new(Id::new("note")).order(Order::Foreground).fixed_pos(pos2(40.0, 70.0)).show(
                ui.ctx(),
                |ui| {
                    ui.painter().rect_filled(Rect::from_min_size(pos2(40.0, 70.0), vec2(380.0, 30.0)), 6, p.danger);
                    ui.label("Saved. This must not show through the list.");
                },
            );
            // A message that comes back while the list is open. egui raises it above the list.
            if step == 0 || step == 5 {
                egui::Area::new(Id::new("late")).order(Order::Foreground).fixed_pos(pos2(60.0, 80.0)).show(
                    ui.ctx(),
                    |ui| {
                        ui.painter().rect_filled(Rect::from_min_size(pos2(60.0, 80.0), vec2(200.0, 20.0)), 0, p.warning)
                    },
                );
            }
            let before = ui.ctx().graphics(|g| g.get(ui.layer_id()).unwrap().all_entries().count());
            pass.finish(ui);
            if step == 5 {
                let cache = ui.ctx().data(|d| d.get_temp::<Cache>(super::key())).unwrap();
                let Optics::Panel(panel) = cache[&r.id.with("popup")].optics else { panic!("no popup tile") };
                check(ui, r.id.with("popup"), panel.rect, before);
            }
        });
        output.drop_without_applying_deltas();
    }
}

#[test]
fn a_popup_leaves_nothing_behind_it_and_keeps_everything_beside_it() {
    for dark in [true, false] {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for dx in [0.0, 0.25, 0.5, 0.75] {
                let mut h = Harness::new(Density::Comfortable);
                h.look.p = theme::palette(dark, true, Accent::Blue, false);
                theme::apply(&h.ctx, &h.look.p, &h.look.m, false);
                let mut checked = false;
                covered_picker(&h, scale, dx, |ui, _, hole, before| {
                    checked = true;
                    for v in [hole.min.x, hole.min.y, hole.max.x, hole.max.y].map(|v| v * scale) {
                        assert!((v - v.round()).abs() < 0.001, "{scale}, {dx}: the hole must sit on whole pixels");
                    }
                    ui.ctx().graphics(|g| {
                        let root: Vec<_> = g.get(LayerId::background()).unwrap().all_entries().collect();
                        assert!(root.len() > before, "the layer was not taken apart");
                        let inside = hole.shrink(0.01);
                        let late = g.get(LayerId::new(Order::Foreground, Id::new("late"))).unwrap();
                        let whole = |e: &egui::epaint::ClippedShape| {
                            matches!(&e.shape, Shape::Rect(r) if r.fill == h.look.p.warning && e.clip_rect.contains_rect(r.rect))
                        };
                        assert!(late.all_entries().any(whole), "a newer message is above the list");
                        let note = g.get(LayerId::new(Order::Foreground, Id::new("note"))).unwrap();
                        assert!(note.all_entries().any(|e| e.clip_rect.contains(pos2(410.0, 85.0))), "still beside it");
                        for entry in root.iter().copied().chain(note.all_entries()) {
                            let hidden = matches!(entry.shape, Shape::Noop) || !entry.clip_rect.intersects(inside);
                            assert!(hidden, "still drawn below the popup: {:?}", entry.shape);
                        }
                        // Beside the hole, the window tint still covers each point exactly once.
                        let tint = |at: Pos2| {
                            root.iter()
                                .filter(|e| {
                                    e.clip_rect.contains(at)
                                        && matches!(&e.shape, Shape::Rect(r) if r.fill == h.look.p.base && r.rect.contains(at))
                                })
                                .count()
                        };
                        let c = hole.center();
                        for at in [
                            pos2(c.x, hole.top() - 3.3),
                            pos2(c.x, hole.bottom() + 3.3),
                            pos2(hole.left() - 3.3, c.y),
                            pos2(hole.right() + 3.3, c.y),
                            pos2(hole.left() - 3.3, hole.bottom() + 3.3),
                            pos2(470.0, 320.0),
                        ] {
                            assert_eq!(tint(at), 1, "{scale}, {dx}: {at:?}");
                        }
                    });
                });
                assert!(checked);
            }
        }
    }
}

#[test]
fn a_fading_popup_blurs_its_material_once() {
    let h = Harness::new(Density::Comfortable);
    theme::apply(&h.ctx, &h.look.p, &h.look.m, true);
    let items = [PickerItem { value: 0, label: "Desk".to_owned(), selected: true }];
    let mut seen: Vec<(f32, std::sync::Arc<[egui::ColorImage; 2]>)> = vec![];
    for step in 0..30 {
        let events = match step {
            1 => key(Key::Tab),
            12 => key(Key::Enter),
            _ => vec![],
        };
        let output = h.ctx.run_ui(input(f64::from(step) * 0.02, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            let (r, _) = widgets::picker(ui, &h.look, Id::new("fade"), "Output", 240.0, "Desk".into(), &items);
            pass.finish(ui);
            let cache = ui.ctx().data(|d| d.get_temp::<Cache>(super::key())).unwrap();
            if let Some(Cached { optics: Optics::Panel(panel), soft: Some(soft), .. }) = cache.get(&r.id.with("popup"))
            {
                seen.push((panel.opacity, soft.clone()));
            }
        });
        output.drop_without_applying_deltas();
    }
    let fading = seen.iter().filter(|(opacity, _)| *opacity < 1.0).count();
    assert!(fading >= 3 && seen.len() > fading, "{:?}", seen.iter().map(|s| s.0).collect::<Vec<_>>());
    let last = &seen.last().unwrap().1;
    let reused = seen.iter().filter(|(_, soft)| std::sync::Arc::ptr_eq(soft, last)).count();
    assert!(reused + 3 >= seen.len(), "blurred again {} times", seen.len() - reused);
}

#[test]
fn an_open_menu_keeps_its_tile_when_controls_fill_the_budget() {
    let h = Harness::new(Density::Comfortable);
    let items = [PickerItem { value: 0, label: "Desk".to_owned(), selected: true }];
    for step in 0..6 {
        let events = match step {
            1 => key(Key::Tab),
            2 => key(Key::Enter),
            _ => vec![],
        };
        let output = h.ctx.run_ui(input(f64::from(step) * 0.25, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            let (r, _) = widgets::picker(ui, &h.look, Id::new("full"), "Output", 240.0, "Desk".into(), &items);
            for i in 0..90 {
                let at = pos2(8.0 + 28.0 * (i % 15) as f32, 150.0 + 28.0 * (i / 15) as f32);
                let mut child =
                    ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(26.0, 26.0))));
                button(&mut child, "x");
            }
            pass.finish(ui);
            let cache = ui.ctx().data(|d| d.get_temp::<Cache>(super::key())).unwrap();
            assert!(cache.len() <= MAX_TILES, "{} tiles", cache.len());
            assert!(step < 4 || cache.contains_key(&r.id.with("popup")), "step {step}");
        });
        output.drop_without_applying_deltas();
    }
}

#[test]
fn popup_shadow_and_hairline_never_darken_or_tint_the_translucent_panel() {
    let h = Harness::new(Density::Comfortable);
    covered_picker(&h, 1.0, 0.0, |ui, id, hole, _| {
        ui.ctx().graphics(|g| {
            let popup = g.get(LayerId::new(Order::Foreground, id)).expect("popup layer");
            let mut shadows = 0;
            for entry in popup.all_entries() {
                if let Shape::Rect(r) = &entry.shape
                    && r.blur_width > 0.0
                {
                    shadows += 1;
                    assert!(!entry.clip_rect.intersects(hole.shrink(0.01)), "shadow inside the panel");
                }
            }
            assert_eq!(shadows, 4);
        });
        let cache = ui.ctx().data(|d| d.get_temp::<Cache>(super::key())).unwrap();
        let source = cache.values().find(|e| matches!(e.optics, Optics::Panel(_))).unwrap().source.raster();
        assert!(!source.pixels.contains(&Color32::WHITE), "a thumb would cost the labels above it their contrast");
    });
}

/// Rows with a strong outline, and the option a screen reader is pointed at.
fn outlined(h: &Harness, events: Vec<Event>) -> (usize, Option<String>, Vec<(String, Rect)>) {
    let items = ["Desk", "Headset", "Monitor"].map(|name| PickerItem {
        value: name,
        label: name.to_owned(),
        selected: name == "Desk",
    });
    let mut count = 0;
    let frame = h.run_with_events(400.0, 300.0, events, |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
        let pass = Pass::begin(ui, &h.look.p, true);
        let (r, _) = widgets::picker(ui, &h.look, Id::new("outline"), "Output", 200.0, "Desk".into(), &items);
        let layer = LayerId::new(Order::Foreground, r.id.with("popup"));
        count = ui.ctx().graphics(|g| {
            g.get(layer).map_or(0, |l| {
                l.all_entries()
                    .filter(|s| {
                        matches!(&s.shape, Shape::Rect(r) if r.stroke.width == 2.0 && r.stroke.color == h.look.p.focus)
                    })
                    .count()
            })
        });
        pass.finish(ui);
    });
    let rows = frame
        .widgets
        .iter()
        .filter(|w| w.role == egui::accesskit::Role::ListBoxOption)
        .map(|w| (w.name.clone(), w.bounds.unwrap()))
        .collect();
    (count, frame.widgets.iter().find(|w| w.active).map(|w| w.name.clone()), rows)
}

#[test]
fn only_the_keyboard_draws_the_strong_row_outline_and_the_active_option_is_always_announced() {
    let h = Harness::new(Density::Comfortable);
    let click = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let at = pos2(60.0, 14.0);
    outlined(&h, vec![Event::PointerMoved(at)]);
    outlined(&h, vec![click(at, true)]);
    outlined(&h, vec![click(at, false)]);
    let (rings, active, rows) = outlined(&h, vec![]);
    assert_eq!((rings, active.as_deref(), rows.len()), (0, Some("Desk"), 3), "opened with the pointer");
    let (rings, active, _) = outlined(&h, key(Key::ArrowDown));
    assert_eq!((rings, active.as_deref()), (1, Some("Headset")), "arrow key");
    outlined(&h, vec![Event::PointerMoved(rows[2].1.center())]);
    let (rings, active, _) = outlined(&h, vec![Event::PointerMoved(rows[2].1.center() + vec2(3.0, 0.0))]);
    assert_eq!((rings, active.as_deref()), (0, Some("Monitor")), "pointer over a row");
    let (rings, active, _) = outlined(&h, key(Key::ArrowUp));
    assert_eq!((rings, active.as_deref()), (1, Some("Headset")), "back to the keyboard");
    outlined(&h, key(Key::Escape));
    let (rings, active, _) = outlined(&h, key(Key::Enter));
    assert_eq!((rings, active.as_deref()), (1, Some("Desk")), "opened with the keyboard");
}

#[test]
fn rows_of_an_open_menu_stay_where_they_are_under_the_pointer() {
    let h = Harness::new(Density::Comfortable);
    outlined(&h, vec![]);
    outlined(&h, key(Key::Tab));
    outlined(&h, key(Key::Enter));
    outlined(&h, vec![]);
    let (_, _, still) = outlined(&h, vec![]);
    assert_eq!(still.len(), 3);
    for (name, rect) in still.clone() {
        outlined(&h, vec![Event::PointerMoved(rect.center())]);
        let (_, _, hovered) = outlined(&h, vec![]);
        assert_eq!(hovered, still, "the pointer on {name} moved the list");
    }
}

#[test]
fn detached_views_use_the_same_plates_for_text_and_disabled_buttons() {
    use crate::{
        audio::{AudioHandle, AudioSnapshot},
        platform::{
            backdrop::Support,
            hotkey_model::{HotkeyAction, HotkeyStatus, Slot},
            icons::IconService,
            startup::LoginState,
        },
        ui::{
            hotkey_editor::HotkeyEditor,
            presets,
            settings_view::{self, SettingsCtx, TransferUi},
        },
    };
    let h = Harness::new(Density::Comfortable);
    let mut settings = Settings::default();
    let audio = AudioHandle::detached();
    let mut icons = IconService::detached();
    let mut shortcuts = HotkeyEditor::default();
    let mut profiles = presets::PresetEditor::default();
    let mut seen = vec![];
    for view in 0..3 {
        h.run(480.0, 3200.0, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            match view {
                0 => presets::show(
                    ui,
                    &h.look,
                    &mut profiles,
                    &mut settings,
                    &AudioSnapshot::default(),
                    &audio,
                    &mut vec![],
                ),
                1 => {
                    shortcuts.show_slots(
                        ui,
                        &h.look,
                        &mut settings.hotkeys,
                        &mut settings.hotkey_step,
                        &HotkeyStatus::default(),
                        &[Slot { action: HotkeyAction::ToggleOutputMute, target: None }],
                    );
                }
                _ => {
                    let mut cx = SettingsCtx {
                        look: &h.look,
                        settings: &mut settings,
                        login: &mut LoginState::Disabled,
                        glass: GlassStatus::Active,
                        support: Support::Full,
                        software_renderer: false,
                        can_switch_default: true,
                        can_route_apps: true,
                        confirm_route_reset: &mut false,
                        transfer: &mut TransferUi::default(),
                        audio: &audio,
                        icons: &mut icons,
                        settings_path: std::path::Path::new("fixture/settings.json"),
                        hotkeys: None,
                        hotkey_editor: &mut shortcuts,
                        errors: &mut vec![],
                    };
                    settings_view::show(ui, &mut cx);
                }
            }
            pass.finish(ui);
        });
        seen.push(textures(&h.ctx));
    }
    assert!(seen[0] == 1 && seen[1] == 2 && seen[2] >= 5, "profiles, shortcuts, settings {seen:?}");
}
