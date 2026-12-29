use super::*;
use crate::settings::{Accent, Density};
use crate::ui::{
    test_support::Harness,
    theme,
    widgets::{self, Symbol},
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use std::time::Duration;

mod switch;
mod volume;

const OPTIONS: [(usize, Symbol, &str); 4] = [
    (0, Symbol::SlidersHorizontal, "Mixer"),
    (1, Symbol::HifiSpeaker, "Devices"),
    (2, Symbol::SliderVertical3, "Profiles"),
    (3, Symbol::Gear, "Settings"),
];

fn glass(style: Style, dark: bool, motion: bool) -> Harness {
    let mut h = Harness::new(Density::Comfortable);
    h.look.p = theme::styled_palette(style, dark, true, Accent::Coral, false);
    theme::apply(&h.ctx, &h.look.p, &h.look.m, motion);
    h
}

fn event(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn input(time: f64, events: Vec<Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480.0, 220.0))),
        time: Some(time),
        events,
        ..Default::default()
    }
}

fn tiles(ctx: &Context) -> Cache {
    ctx.data(|d| d.get_temp(key())).unwrap_or_default()
}

fn dock(h: &Harness, current: &mut usize, events: Vec<Event>, clear: bool) -> Vec<Shape> {
    let p = &h.look.p;
    let mut output = h.ctx.run_ui(input(h.ctx.cumulative_frame_nr() as f64 / 60.0, events), |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0, p.base);
        ui.painter().line_segment([pos2(75.0, 0.0), pos2(135.0, 37.0)], (2.0, Color32::LIGHT_GREEN));
        let pass = Pass::begin(ui, p, clear);
        widgets::top_dock_menu(ui, &h.look, current, &OPTIONS, 348.0);
        pass.finish(ui);
    });
    output.textures_delta.clear();
    output.shapes.into_iter().map(|s| s.shape).collect()
}

/// One flat pill for the selection and a backing that is hardly there, in every state.
#[test]
fn live_dock_has_one_pill_on_a_nearly_invisible_bar_in_both_styles() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for dark in [false, true] {
            let h = glass(style, dark, false);
            let p = h.look.p;
            let mut current = 0;
            dock(&h, &mut current, vec![], true);
            assert_eq!(tiles(&h.ctx).len(), 1, "{style:?} collapsed trigger");
            let at = pos2(130.0, 18.0);
            dock(&h, &mut current, vec![Event::PointerMoved(at)], true);
            let shapes = dock(&h, &mut current, vec![], true);
            assert_eq!(tiles(&h.ctx).len(), 1, "only the selected option has a plate at rest");
            let labels = shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(labels, ["Mixer", "Devices", "Profiles", "Settings"]);
            let rects: Vec<_> = shapes
                .iter()
                .filter_map(|s| match s {
                    Shape::Rect(r) if r.rect.height() < 60.0 && r.rect.width() > 20.0 => Some(r),
                    _ => None,
                })
                .collect();
            let bar = rects.iter().find(|r| r.rect.width() == 348.0).expect("backing");
            assert!(bar.stroke.is_empty() && bar.fill.a() <= if dark { 5 } else { 45 }, "{bar:?}");
            let lines = rects.iter().find(|r| !r.stroke.is_empty() || r.rect.height() <= 2.0);
            assert!(lines.is_none(), "no outline or underline: {lines:?}");
            let hovered = crate::ui::widgets::segment_fills(&p, true).1;
            assert!(rects.iter().any(|r| r.fill == hovered), "hovered option");
            dock(&h, &mut current, vec![event(at, true)], true);
            assert_eq!(current, 0);
            dock(&h, &mut current, vec![event(at, false)], true);
            assert_eq!(current, 1);
            dock(&h, &mut current, vec![], false);
            assert!(tiles(&h.ctx).is_empty());
        }
    }
}

fn lifted(ctx: &Context) -> Vec<(Id, Lens)> {
    tiles(ctx)
        .into_iter()
        .filter_map(|(id, e)| match e.optics {
            Optics::Plate(lens, _) if lens.lift > 0.0 => Some((id, lens)),
            _ => None,
        })
        .collect()
}

#[test]
fn live_held_segment_lifts_and_the_pill_takes_the_lens_over() {
    for style in [Style::Classic, Style::LiquidGlass] {
        let h = glass(style, true, true);
        let mut current = 0;
        let mut run = |time: f64, events: Vec<Event>| {
            let mut out = h.ctx.run_ui(input(time, events), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                let pass = Pass::begin(ui, &h.look.p, true);
                let options = [(0, "Classic"), (1, "Melted Glass")];
                widgets::segmented(ui, &h.look, &mut current, &options, 210.0);
                pass.finish(ui);
            });
            out.textures_delta.clear();
            (lifted(&h.ctx), current, out.viewport_output[&egui::ViewportId::ROOT].repaint_delay)
        };
        let at = pos2(150.0, 15.0);
        run(0.0, vec![]);
        run(0.1, vec![Event::PointerMoved(at)]);
        assert!(run(0.4, vec![]).0.is_empty(), "hover never lifts");
        run(0.5, vec![event(at, true)]);
        let mut last = 0.0;
        for t in [0.53, 0.56, 0.59, 0.62, 0.65, 0.69] {
            let (lenses, value, _) = run(t, vec![]);
            assert_eq!((lenses.len(), value), (1, 0), "{t}");
            assert!(lenses[0].1.lift > last, "{t}: {} after {last}", lenses[0].1.lift);
            last = lenses[0].1.lift;
        }
        assert_eq!(last, 1.0, "fully held after 180 ms");
        assert!(run(1.8, vec![]).2 > Duration::from_millis(100), "a still hold does not repaint");
        // Held for over a second. The release still selects, at once.
        assert_eq!(run(1.81, vec![event(at, false)]).1, 1);
        let ids: Vec<_> = run(1.9, vec![]).0.into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), 2, "the segment hands the lens to the pill");
        for t in [2.0, 2.1, 2.2, 2.3] {
            run(t, vec![]);
        }
        let (lenses, _, delay) = run(2.4, vec![]);
        assert!(lenses.is_empty() && delay == Duration::MAX);
        assert_eq!(tiles(&h.ctx).len(), 1);
    }
}

#[test]
fn live_held_button_lifts_past_its_frame_and_lets_go_when_the_pointer_leaves() {
    for dark in [true, false] {
        for motion in [true, false] {
            let h = glass(Style::Classic, dark, motion);
            let mut clicks = 0;
            let rect = std::cell::Cell::new(Rect::NOTHING);
            let mut run = |time: f64, events: Vec<Event>| {
                let mut out = h.ctx.run_ui(input(time, events), |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                    let pass = Pass::begin(ui, &h.look.p, true);
                    ui.add_space(30.0);
                    let r = ui.horizontal(|ui| (ui.add_space(20.0), button(ui, "Use recommended window size")).1).inner;
                    rect.set(r.rect);
                    clicks += usize::from(r.clicked());
                    pass.finish(ui);
                });
                out.textures_delta.clear();
                (lifted(&h.ctx), clicks)
            };
            let (at, away) = (pos2(90.0, 45.0), pos2(300.0, 180.0));
            run(0.0, vec![]);
            run(0.1, vec![Event::PointerMoved(at)]);
            run(0.2, vec![event(at, true)]);
            let (held, _) = run(0.5, vec![]);
            assert_eq!(held.len(), usize::from(motion), "reduced motion keeps the flat pressed plate");
            if motion {
                assert_eq!((held[0].1.lift, held[0].1.rect.size()), (1.0, rect.get().expand(1.5).size()));
            }
            run(0.6, vec![Event::PointerMoved(away)]);
            assert!(run(0.9, vec![]).0.is_empty(), "leaving lets go");
            assert_eq!(run(1.0, vec![event(away, false)]).1, 0);
            run(1.1, vec![Event::PointerMoved(at)]);
            run(1.2, vec![event(at, true)]);
            run(2.5, vec![]);
            assert_eq!(run(2.6, vec![event(at, false)]).1, 1, "a long hold still clicks");
        }
    }
}

/// egui gives a click up after 0.8 s. Only a control that visibly answers to being held is exempt.
#[test]
fn live_long_holds_click_only_on_the_controls_that_rise() {
    // Clicks on [clear button, stock button, close light] after a hold, per place of the press.
    let hold = |place: usize, clear: bool, motion: bool, seconds: f64| {
        let h = glass(Style::Classic, true, motion);
        let mut clicks = [0; 3];
        let rects = std::cell::Cell::new([Rect::NOTHING; 3]);
        let mut run = |time: f64, events: Vec<Event>, clear: bool| {
            let mut out = h.ctx.run_ui(input(time, events), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                let pass = Pass::begin(ui, &h.look.p, clear);
                let light = widgets::window_controls(ui, pos2(30.0, 180.0), false)[0].clone();
                let responses = [button(ui, "Clear"), ui.button("Stock"), light];
                rects.set([0, 1, 2].map(|i| responses[i].rect));
                for (n, r) in clicks.iter_mut().zip(&responses) {
                    *n += usize::from(r.clicked());
                }
                pass.finish(ui);
            });
            out.textures_delta.clear();
        };
        run(0.0, vec![], clear);
        let at = rects.get()[place].center();
        run(0.1, vec![Event::PointerMoved(at)], clear);
        run(0.2, vec![event(at, true)], clear);
        for i in 1..=(seconds / 0.1) as usize {
            run(0.2 + i as f64 * 0.1, vec![], clear);
        }
        run(0.25 + seconds, vec![event(at, false)], clear);
        run(0.3 + seconds, vec![], clear);
        let limit = h.ctx.options(|o| o.input_options.max_click_duration);
        assert_eq!(limit, egui::InputOptions::default().max_click_duration, "the exemption ends with the press");
        clicks
    };
    for motion in [true, false] {
        for clear in [true, false] {
            for place in 0..3 {
                let mut short = [0; 3];
                short[place] = 1;
                assert_eq!(hold(place, clear, motion, 0.5), short, "a short click at {place}, clear={clear}");
                let long = if clear && place == 0 { short } else { [0; 3] };
                assert_eq!(hold(place, clear, motion, 1.4), long, "a long hold at {place}, clear={clear}");
            }
        }
    }
}

#[test]
fn live_losing_the_optics_during_a_hold_restores_the_click_limit() {
    let h = glass(Style::Classic, true, true);
    let run = |time: f64, events: Vec<Event>, clear: bool| {
        let mut out = h.ctx.run_ui(input(time, events), |ui| {
            let pass = Pass::begin(ui, &h.look.p, clear);
            button(ui, "Clear");
            pass.finish(ui);
        });
        out.textures_delta.clear();
        h.ctx.options(|o| o.input_options.max_click_duration)
    };
    let at = pos2(20.0, 12.0);
    let stock = egui::InputOptions::default().max_click_duration;
    assert_eq!(run(0.0, vec![], true), stock);
    run(0.1, vec![Event::PointerMoved(at)], true);
    assert_eq!(run(0.2, vec![event(at, true)], true), f64::INFINITY);
    assert_eq!(run(0.3, vec![], false), stock);
}

#[test]
fn live_dock_keyboard_focus_opens_the_same_lenses_and_reports_selection() {
    for style in [Style::Classic, Style::LiquidGlass] {
        let h = glass(style, true, false);
        let mut active = 2;
        let mut draw = |ui: &mut Ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            widgets::top_dock_menu(ui, &h.look, &mut active, &OPTIONS, 280.0);
            pass.finish(ui);
        };
        h.run(360.0, 100.0, &mut draw);
        let key = |key| {
            [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec()
        };
        let f = h.run_with_events(360.0, 100.0, key(Key::Tab), &mut draw);
        assert_eq!(tiles(&h.ctx).len(), 1);
        assert!(f.widgets.iter().any(|w| w.name == "Mixer" && w.focused));
        assert!(f.widgets.iter().any(|w| w.name == "Profiles" && w.toggled == Some(egui::accesskit::Toggled::True)));
        let f = h.run_with_events(360.0, 100.0, key(Key::Space), &mut draw);
        assert_eq!(f.widgets.iter().filter(|w| w.toggled == Some(egui::accesskit::Toggled::True)).count(), 1);
        assert!(f.widgets.iter().any(|w| w.name == "Mixer" && w.toggled == Some(egui::accesskit::Toggled::True)));
        assert!(!h.ctx.has_requested_repaint());
    }
}

#[test]
fn live_settings_segments_share_one_pill_and_keep_their_accessible_names() {
    for style in [Style::Classic, Style::LiquidGlass] {
        let h = glass(style, false, false);
        let mut current = style;
        let frame = h.run(300.0, 90.0, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            widgets::segmented(
                ui,
                &h.look,
                &mut current,
                &[(Style::Classic, "Classic"), (Style::LiquidGlass, "Melted Glass")],
                210.0,
            );
            pass.finish(ui);
        });
        assert_eq!(tiles(&h.ctx).len(), 1);
        assert!(
            frame.widgets.iter().any(|w| w.name == style.label() && w.toggled == Some(egui::accesskit::Toggled::True))
        );
    }
}

#[test]
fn live_dock_press_gives_a_crisp_cue_on_flat_material_without_moving_the_target() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for clear in [true, false] {
            let h = glass(style, false, false);
            let mut active = 0;
            let at = pos2(130.0, 18.0);
            dock(&h, &mut active, vec![], clear);
            dock(&h, &mut active, vec![Event::PointerMoved(at)], clear);
            let label = |shapes: Vec<Shape>| {
                shapes
                    .into_iter()
                    .find_map(|s| match s {
                        Shape::Text(text) if text.galley.text() == "Devices" => Some(text.pos),
                        _ => None,
                    })
                    .unwrap()
            };
            let rest = label(dock(&h, &mut active, vec![], clear));
            let down = label(dock(&h, &mut active, vec![event(at, true)], clear));
            assert_eq!(down - rest, vec2(0.0, 1.0));
            assert_eq!(active, 0);
            let up = label(dock(&h, &mut active, vec![event(at, false)], clear));
            assert_eq!(active, 1);
            assert_eq!(up, rest);
        }
    }
}

#[test]
fn live_segments_publish_the_committed_option_in_the_release_frame() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for is_dock in [true, false] {
            for clear in [true, false] {
                let h = glass(style, true, false);
                let mut current = 0;
                let mut draw = |ui: &mut Ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
                    let pass = Pass::begin(ui, &h.look.p, clear);
                    if is_dock {
                        widgets::top_dock_menu(ui, &h.look, &mut current, &OPTIONS, 348.0);
                    } else {
                        widgets::segmented(ui, &h.look, &mut current, &[(0, "Mixer"), (1, "Devices")], 174.0);
                    }
                    pass.finish(ui);
                };
                let at = pos2(130.0, 16.0);
                h.run(360.0, 100.0, &mut draw);
                h.run_with_events(360.0, 100.0, vec![Event::PointerMoved(at)], &mut draw);
                h.run_with_events(360.0, 100.0, vec![event(at, true)], &mut draw);
                let committed = h.run_with_events_frames(360.0, 100.0, vec![event(at, false)], 1, &mut draw);
                assert_eq!(current, 1);
                let toggled = committed
                    .widgets
                    .iter()
                    .filter(|w| w.toggled == Some(egui::accesskit::Toggled::True))
                    .map(|w| w.name.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(toggled, ["Devices"], "{style:?} dock={is_dock} clear={clear}");
            }
        }
    }
}

#[test]
fn live_segments_never_add_decorative_dock_badges_or_gloss_in_solid_and_opt_out_modes() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for glass_enabled in [false, true] {
            let mut h = glass(style, true, false);
            h.look.p = theme::styled_palette(style, true, glass_enabled, Accent::Blue, false);
            let mut current = 0;
            let p = h.look.p;
            let no_finish = |s: &Shape| match s {
                Shape::LineSegment { points, stroke } => {
                    points[0].distance(points[1]) < 30.0
                        || (stroke.color != p.highlight && stroke.color != p.dock_highlight)
                }
                Shape::Rect(r) => r.blur_width == 0.0 && (r.stroke.width == 0.0 || r.stroke.color != p.highlight),
                _ => true,
            };
            let collapsed = dock(&h, &mut current, vec![], false);
            assert!(collapsed.iter().all(no_finish), "{style:?}, collapsed");
            dock(&h, &mut current, vec![Event::PointerMoved(pos2(130.0, 16.0))], false);
            let open = dock(&h, &mut current, vec![], false);
            assert!(open.iter().all(no_finish), "{style:?}, expanded");
            assert!(open.iter().any(|s| matches!(s, Shape::Rect(r) if r.fill == p.selection)));
        }
    }
}

fn lights(h: &Harness, time: f64, events: Vec<Event>, zoom: bool, clear: bool) -> (Vec<f32>, usize, Duration) {
    let p = &h.look.p;
    let left = pos2(24.0, 25.0);
    let mut out = h.ctx.run_ui(input(time, events), |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0, p.base);
        let responses = widgets::window_controls(ui, left, false);
        let pass = Pass::begin(ui, p, clear);
        assert_eq!(responses.each_ref().map(|r| r.rect), widgets::window_control_rects(left));
        let action = widgets::paint_window_controls(
            ui,
            &h.look,
            &responses,
            widgets::WindowControlsState { focused: true, zoom_hovered: zoom, ..Default::default() },
        );
        assert_eq!(action, widgets::WindowAction::None);
        pass.finish(ui);
    });
    out.textures_delta.clear();
    let radii = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c) if c.fill.a() != 0 => Some(c.radius + c.stroke.width * 0.5),
            _ => None,
        })
        .collect();
    let arcs =
        out.shapes.iter().filter(|s| matches!(&s.shape,Shape::Path(p) if !p.closed && p.points.len()==11)).count();
    (radii, arcs, out.viewport_output[&egui::ViewportId::ROOT].repaint_delay)
}

#[test]
fn live_glass_lights_ease_only_the_hovered_lens_then_stop() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for index in 0..3 {
            let h = glass(style, true, true);
            let (rest, arcs, _) = lights(&h, 0.0, vec![], false, true);
            assert_eq!(arcs, 6, "{style:?}");
            assert_eq!(rest, vec![6.0; 3]);
            let at = pos2(24.0 + index as f32 * 20.0, 25.0);
            let mut previous = 6.0;
            for step in 1..=20 {
                let events = if step == 1 { vec![Event::PointerMoved(at)] } else { vec![] };
                let (radii, _, delay) = lights(&h, step as f64 * 0.01, events, index == 2, true);
                let radius = radii[index];
                assert!(radius >= previous && radius <= 6.2501);
                if step == 5 {
                    assert!(radius > 6.0 && radius < 6.25, "{style:?} {index} {radius}");
                }
                if step == 15 {
                    assert!((radius - 6.25).abs() < 0.001);
                }
                if step == 20 {
                    assert_eq!(delay, Duration::MAX);
                }
                for (other, r) in radii.iter().enumerate() {
                    if other != index {
                        assert_eq!(*r, 6.0);
                    }
                }
                previous = radius;
            }
            for step in 21..=40 {
                let events = if step == 21 { vec![Event::PointerMoved(pos2(200.0, 80.0))] } else { vec![] };
                let (radii, _, delay) = lights(&h, step as f64 * 0.01, events, false, true);
                if step == 25 {
                    assert!(radii[index] > 6.0 && radii[index] < 6.25);
                }
                if step == 40 {
                    assert_eq!(radii, rest);
                    assert_eq!(delay, Duration::MAX);
                }
            }
        }
    }
}

#[test]
fn live_dock_reveal_is_timed_from_entry_even_after_idle() {
    let h = glass(Style::LiquidGlass, true, true);
    let mut selected = 0;
    let mut width = |at, events| {
        let mut width = 0.0;
        let mut output = h.ctx.run_ui(input(at, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.base);
            let pass = Pass::begin(ui, &h.look.p, true);
            width = widgets::top_dock_menu(ui, &h.look, &mut selected, &OPTIONS, 348.0).unwrap().width();
            pass.finish(ui);
        });
        output.textures_delta.clear();
        width
    };
    assert_eq!(width(0.0, vec![]), 116.0);
    h.ctx.request_repaint();
    assert!(width(3.0, vec![Event::PointerMoved(pos2(130.0, 18.0))]) < 220.0);
    let midway = width(3.05, vec![]);
    assert!(midway > 160.0 && midway < 348.0);
    assert_eq!(width(3.18, vec![]), 348.0);
    assert_eq!(tiles(&h.ctx).len(), 1);
}

#[test]
fn live_light_hover_uses_the_event_time_after_idle_in_both_directions() {
    for style in [Style::Classic, Style::LiquidGlass] {
        let h = glass(style, true, true);
        lights(&h, 0.0, vec![], false, true);
        for (t, point, start, end) in [(3.0, pos2(24.0, 25.0), 6.0, 6.25), (7.0, pos2(160.0, 90.0), 6.25, 6.0)] {
            // Native event delivery can schedule the next paint after a long gap.
            h.ctx.request_repaint();
            let (first, _, _) = lights(&h, t, vec![Event::PointerMoved(point)], false, true);
            assert_eq!(first[0], start, "the idle interval is not part of the new hover");
            for elapsed in [0.03, 0.06, 0.09] {
                let (r, _, _) = lights(&h, t + elapsed, vec![], false, true);
                assert!(r[0] > 6.0 && r[0] < 6.25, "{elapsed} seconds: {r:?}");
            }
            let (last, _, _) = lights(&h, t + 0.125, vec![], false, true);
            assert_eq!(last, [end, 6.0, 6.0]);
            for i in 1..=4 {
                let (_, _, delay) = lights(&h, t + 0.14 + f64::from(i) * 0.02, vec![], false, true);
                if i == 4 {
                    assert_eq!(delay, Duration::MAX);
                }
            }
        }
    }
}

#[test]
fn live_lights_do_not_animate_when_motion_is_off_or_contrast_is_high() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for hc in [false, true] {
            let mut h = glass(style, false, false);
            h.look.p = theme::styled_palette(style, false, true, Accent::Blue, hc);
            theme::apply(&h.ctx, &h.look.p, &h.look.m, hc);
            lights(&h, 0.0, vec![], false, !hc);
            for step in 1..=10 {
                let (r, arcs, delay) = lights(&h, step as f64 * 0.01, vec![], true, !hc);
                assert_eq!(r, vec![6.0; 3]);
                assert_eq!(arcs, if hc { 0 } else { 6 });
                if step == 10 {
                    assert_eq!(delay, Duration::MAX);
                }
            }
        }
    }
}
