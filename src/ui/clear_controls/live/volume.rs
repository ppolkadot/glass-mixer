//! Replay the real volume response, paint order and texture uploads. No window or audio engine.
use super::*;
use egui::{ColorImage, TextureId, Vec2, ViewportId, epaint::ClippedShape};

struct Fixture {
    h: Harness,
    scale: f32,
    row: Rect,
    value: f32,
    meter: f32,
    clear: bool,
    clipped: bool,
    focused: bool,
    muted: bool,
    balance: bool,
    fill_budget: bool,
}

struct Frame {
    holding: bool,
    shapes: Vec<ClippedShape>,
    tile: Option<(TextureId, Rect)>,
    image: Option<ColorImage>,
    partial: bool,
    delay: Duration,
    accessible: bool,
}

impl Fixture {
    fn new(style: Style, dark: bool, scale: f32, width: f32, value: f32) -> Self {
        Self {
            h: glass(style, dark, true),
            scale,
            row: Rect::from_min_size(pos2(8.0, 268.0), vec2(width, 26.0)),
            value,
            meter: 0.02,
            clear: true,
            clipped: false,
            focused: true,
            muted: false,
            balance: false,
            fill_budget: false,
        }
    }

    fn center(&self) -> Pos2 {
        let fraction = if self.balance { 0.5 + self.value * 0.5 } else { self.value };
        pos2(self.row.left() + 8.0 + fraction * (self.row.width() - 16.0), self.row.center().y)
    }

    fn run(&mut self, time: f64, events: Vec<Event>) -> Frame {
        let mut raw = input(time, events);
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(560.0, 864.0)));
        raw.viewports.get_mut(&ViewportId::ROOT).unwrap().native_pixels_per_point = Some(self.scale);
        raw.focused = self.focused;
        let p = &self.h.look.p;
        let mut holding = false;
        let mut out = self.h.ctx.run_ui(raw, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            ui.painter().rect_filled(ui.max_rect(), 0, p.card);
            let pass = Pass::begin(ui, p, self.clear);
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(self.row));
            if self.clipped {
                row.set_clip_rect(self.row);
            }
            let make = if self.balance { widgets::Slider::balance } else { widgets::Slider::volume };
            let mut slider = make(&mut self.value, "Output volume", self.row.width()).for_target("output");
            slider.meter = (!self.balance).then_some(self.meter);
            slider.muted = self.muted;
            holding = slider.show(&mut row, p).holding;
            if self.fill_budget {
                let rect = Rect::from_min_size(pos2(8.0, 320.0), Vec2::splat(512.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                add_button(&mut child, true, egui::Button::new("Idle").min_size(rect.size()));
            }
            pass.finish(ui);
        });
        let tile = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Mesh(m) => Some((m.texture_id, m.calc_bounds())),
            _ => None,
        });
        let image = tile.and_then(|(id, _)| {
            let egui::ImageData::Color(color) = &out.textures_delta.set.get(&id)?.last()?.image;
            Some((**color).clone())
        });
        let partial = tile.is_some_and(|(id, _)| {
            out.textures_delta.set.get(&id).is_some_and(|d| d.len() == 1 && d[0].pos == Some([0, 0]))
        });
        out.textures_delta.clear();
        let accessible = out.platform_output.accesskit_update.is_some_and(|update| {
            use egui::accesskit::{Action, Role};
            update.nodes.iter().any(|(_, node)| {
                node.role() == Role::Slider
                    && node.numeric_value() == Some((f64::from(self.value) * 100.0).round())
                    && node.numeric_value_step() == Some(if self.balance { 2.0 } else { 1.0 })
                    && node.numeric_value_jump() == Some(if self.balance { 20.0 } else { 10.0 })
                    && [Action::SetValue, Action::Increment, Action::Decrement]
                        .into_iter()
                        .all(|a| node.supports_action(a))
            })
        });
        Frame {
            holding,
            shapes: out.shapes,
            tile,
            image,
            partial,
            delay: out.viewport_output[&ViewportId::ROOT].repaint_delay,
            accessible,
        }
    }

    fn press(&mut self) -> Frame {
        let at = self.center();
        self.run(0.0, vec![]);
        self.run(0.01, vec![Event::PointerMoved(at)]);
        self.run(0.21, vec![]);
        let press = self.run(0.25, vec![event(at, true)]);
        assert!(press.holding && press.tile.is_none());
        press
    }
}

#[test]
fn live_volume_lens_bends_the_real_rail_and_preserves_value_focus_and_idle() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for dark in [true, false] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let mut f = Fixture::new(style, dark, scale, 160.0, 0.5);
                f.press();
                let lifted = f.run(0.45, vec![]);
                assert!(lifted.holding && lifted.accessible);
                assert_eq!(f.value, 0.5);
                let (id, bounds) = lifted.tile.expect("full Z volume lens missing");
                let image = lifted.image.unwrap();
                assert!(bounds.width() <= 34.0 && bounds.height() <= 28.0);
                assert!(!lifted.shapes.iter().any(|s| matches!(s.shape, Shape::Circle(_))));
                let mut bent = 0;
                let mut ink = Rect::NOTHING;
                for (i, c) in image.pixels.iter().enumerate() {
                    let px = vec2((i % image.width()) as f32, (i / image.width()) as f32);
                    let at = bounds.min + (px + Vec2::splat(0.5)) / scale;
                    let local = at - f.center();
                    if c.a() > 12 {
                        ink.extend_with(at);
                    }
                    if local.x < -2.0 && local.y.abs() >= 3.5 && c.r().saturating_sub(c.g()) > 35 {
                        bent += 1;
                    }
                }
                assert!(ink.width() >= 24.0 && ink.height() >= 20.0, "{ink:?} {scale}");
                assert!(bent > 3, "straight rail at {scale}, {style:?}, dark={dark}");
                for _ in 0..3 {
                    f.run(0.55, vec![]);
                }
                let settled = f.run(0.65, vec![]);
                assert_eq!(settled.tile.unwrap().0, id);
                assert!(settled.image.is_none());
                assert_eq!(settled.delay, Duration::MAX);
                let drag_at = pos2(f.row.right() + 20.0, f.center().y);
                let moved = f.run(0.66, vec![Event::PointerMoved(drag_at)]);
                assert_eq!(f.value, 1.0);
                assert_eq!(moved.tile.unwrap().0, id);
                assert!(moved.image.is_some());
                let released = f.run(0.67, vec![event(drag_at, false)]);
                assert!(!released.holding && released.tile.is_some());
                assert!(f.run(0.76, vec![]).tile.is_some());
                let end = f.run(0.87, vec![]);
                assert!(end.tile.is_none());
                assert!(end.shapes.iter().any(|s| matches!(s.shape, Shape::Circle(_))));
                assert!(!f.h.ctx.tex_manager().read().allocated().any(|(key, _)| *key == id));
            }
        }
    }
}

#[test]
fn live_volume_lens_has_soft_depth_without_a_bright_rim_or_sheen() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for dark in [true, false] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let mut f = Fixture::new(style, dark, scale, 160.0, 0.5);
                f.press();
                let lifted = f.run(0.45, vec![]);
                let (_, bounds) = lifted.tile.unwrap();
                let image = lifted.image.unwrap();
                let backing = Color32::from_gray(if dark { 64 } else { 200 });
                // Above and below the rail, so only the lens finish is measured.
                let (mut body, mut n, mut brightest, mut darkest) = (0.0, 0.0, 0.0_f32, 255.0_f32);
                let mut outside = 0.0_f32;
                // Light comes from the upper left, so opposite corners of the body differ softly.
                let (mut lit, mut shaded) = ((0.0, 0.0), (0.0, 0.0));
                for (i, px) in image.pixels.iter().enumerate() {
                    let q = vec2((i % image.width()) as f32, (i / image.width()) as f32);
                    let v = bounds.min + (q + Vec2::splat(0.5)) / scale - f.center();
                    let edge = 11.0 - (v - vec2(v.x.clamp(-2.0, 2.0), 0.0)).length();
                    let level = f32::from(backing.blend(*px).g());
                    if v.y.abs() < 6.5 {
                        continue;
                    }
                    if edge > 0.5 / scale {
                        brightest = brightest.max(level);
                        darkest = darkest.min(level);
                        if edge > 2.5 {
                            body += level;
                            n += 1.0;
                            let side = if v.x < 0.0 && v.y < 0.0 {
                                Some(&mut lit)
                            } else if v.x > 0.0 && v.y > 0.0 {
                                Some(&mut shaded)
                            } else {
                                None
                            };
                            if let Some((sum, count)) = side {
                                *sum += level;
                                *count += 1.0;
                            }
                        }
                    } else if edge < -1.5 && v.y < 0.0 {
                        outside = outside.max(level);
                    }
                }
                let body = body / n;
                let depth = lit.0 / lit.1 - shaded.0 / shaded.1;
                let case = format!("{style:?} dark={dark} {scale}x body {body:.0}");
                assert!((3.0..=24.0).contains(&depth), "{case}, depth {depth}");
                assert!(brightest - body <= 14.0, "{case}, brightest {brightest}");
                assert!(body - darkest <= if dark { 14.0 } else { 70.0 }, "{case}, darkest {darkest}");
                // Dark glass shows the clear body. Light glass keeps its thin neutral outline.
                let visible = if dark { body - outside } else { body - darkest };
                assert!(visible >= 6.0, "{case}: lens is invisible against {outside}");
            }
        }
    }
}

#[test]
fn live_volume_lens_preserves_stock_near_rest_including_the_short_meter_tie() {
    let mut worst = 0;
    for style in [Style::Classic, Style::LiquidGlass] {
        for dark in [true, false] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for (width, value) in [(60.0, 0.0), (160.0, 0.5), (300.0, 0.03), (300.0, 1.0)] {
                    let mut f = Fixture::new(style, dark, scale, width, value);
                    let stock = f.press();
                    let first = f.run(0.25 + 1.0 / 120.0, vec![]);
                    f.run(0.45, vec![]);
                    f.run(0.5, vec![event(f.center(), false)]);
                    let last = f.run(0.68 - 1.0 / 120.0, vec![]);
                    for frame in [first, last] {
                        let (_, bounds) = frame.tile.expect("missing transition");
                        let before = material::Material::collect(
                            stock.shapes.iter().filter(|s| !matches!(&s.shape,Shape::Rect(r) if r.stroke.width>0.0)),
                            bounds,
                            bounds,
                            scale,
                            true,
                        )
                        .unwrap()
                        .raster();
                        let backing =
                            material::Material::collect(stock.shapes.iter().take(2), bounds, bounds, scale, true)
                                .unwrap()
                                .raster();
                        let tile = frame.image.unwrap();
                        for (i, &px) in tile.pixels.iter().enumerate() {
                            let a = before.pixels[i].to_array();
                            let b = backing.pixels[i].blend(px).to_array();
                            let diff = (0..4).map(|j| a[j].abs_diff(b[j])).max().unwrap();
                            worst = worst.max(diff);
                            let q = vec2((i % tile.width()) as f32, (i / tile.width()) as f32);
                            let at = bounds.min + (q + Vec2::splat(0.5)) / scale;
                            let edge = (at.distance(f.center()) - 9.0).abs() < 2.5;
                            assert!(
                                diff <= if edge { 16 } else { 2 },
                                "{style:?} {scale} {width} {value} {at:?} {a:?} {b:?}"
                            );
                        }
                    }
                    assert_eq!(f.value, value);
                }
            }
        }
    }
    println!("live stock versus first/last frame, maximum RGBA change {worst}");
}

#[test]
fn live_volume_lens_cancels_without_rearming_or_changing_an_ongoing_drag() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for guard in ["clipped", "off", "motion", "focus", "dpi", "escape"] {
            let mut f = Fixture::new(style, true, 1.25, 300.0, 0.57);
            f.press();
            assert!(f.run(0.46, vec![]).tile.is_some());
            let mut events = vec![];
            match guard {
                "clipped" => f.clipped = true,
                "off" => f.clear = false,
                "motion" => theme::apply(&f.h.ctx, &f.h.look.p, &f.h.look.m, false),
                "focus" => f.focused = false,
                "dpi" => f.scale = 1.5,
                _ => events.push(Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }),
            }
            let frame = f.run(0.47, events);
            assert!(frame.tile.is_none(), "{guard}");
            assert_eq!(frame.holding, matches!(guard, "clipped" | "off" | "motion"), "{guard}");
            f.clear = true;
            f.clipped = false;
            f.focused = true;
            theme::apply(&f.h.ctx, &f.h.look.p, &f.h.look.m, true);
            f.run(0.48, vec![]);
            assert!(f.run(0.70, vec![]).tile.is_none(), "resumed {guard}");
            assert_eq!(f.value, 0.57);
        }
    }
}

#[test]
fn live_volume_lens_keeps_the_balance_tick_and_signed_endpoints() {
    for style in [Style::Classic, Style::LiquidGlass] {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut f = Fixture::new(style, true, scale, 220.0, 0.0);
            f.balance = true;
            let at = f.row.center();
            f.press();
            let centered = f.run(0.46, vec![]);
            assert!(centered.holding && centered.accessible);
            let (id, bounds) = centered.tile.expect("missing balance lens");
            let image = centered.image.unwrap();
            // The vertical tick survives, including the portion above the rail.
            let mut mark = false;
            for (i, c) in image.pixels.iter().enumerate() {
                let px = vec2((i % image.width()) as f32, (i / image.width()) as f32);
                let local = bounds.min + (px + Vec2::splat(0.5)) / scale - at;
                if local.x.abs() < 1.5 && local.y < -3.5 && c.a() >= 120 {
                    mark = true;
                }
            }
            assert!(mark, "{style:?} {scale}");
            for (step, x, expected) in [(1, 2.0, -1.0), (2, at.x + 1.0, 0.0), (3, 245.0, 1.0)] {
                let drag = f.run(0.46 + step as f64 * 0.03, vec![Event::PointerMoved(pos2(x, at.y))]);
                assert_eq!(f.value, expected);
                assert_eq!(drag.tile.unwrap().0, id);
                assert!(drag.holding && drag.accessible);
            }
        }
    }
}

#[test]
fn live_volume_lens_updates_the_meter_only_when_unmuted_and_keeps_alpha() {
    let mut f = Fixture::new(Style::LiquidGlass, true, 2.0, 300.0, 0.57);
    f.press();
    let start = f.run(0.46, vec![]);
    let (id, bounds) = start.tile.unwrap();
    f.meter = 0.56;
    let meter = f.run(0.47, vec![]);
    assert_eq!(meter.tile.unwrap().0, id);
    let (a, b) = (start.image.unwrap(), meter.image.unwrap());
    let mut changed = 0;
    for (i, (old, new)) in a.pixels.iter().zip(&b.pixels).enumerate() {
        let px = vec2((i % a.width()) as f32, (i / a.width()) as f32);
        let local = bounds.min + (px + Vec2::splat(0.5)) / f.scale - f.center();
        if old != new && local.y.abs() >= 3.5 {
            changed += 1;
        }
        if local.y.abs() > 12.5 {
            assert_eq!(*new, Color32::TRANSPARENT);
        }
        if local.x > 4.0 && local.x < 6.0 && local.y > 6.0 && local.y < 8.0 {
            assert!(new.a() > 0 && new.a() < 90);
        }
    }
    assert!(changed > 20, "meter remained straight");
    f.muted = true;
    assert!(f.run(0.48, vec![]).image.is_some());
    f.meter = 0.14;
    let unchanged = f.run(0.49, vec![]);
    assert_eq!(unchanged.tile.unwrap().0, id);
    assert!(unchanged.image.is_none());
}

#[test]
fn live_volume_lens_does_not_lose_the_drag_to_a_large_idle_button() {
    let mut f = Fixture::new(Style::Classic, true, 2.0, 300.0, 0.5);
    f.press();
    f.fill_budget = true;
    let frame = f.run(0.46, vec![]);
    let name = f.h.ctx.tex_manager().read().meta(frame.tile.unwrap().0).unwrap().name.clone();
    assert_eq!(name, "Z volume lens");
    assert!(tiles(&f.h.ctx).is_empty(), "the idle button must keep its stock frame");
    assert!(frame.shapes.iter().any(|s| matches!(&s.shape,Shape::Rect(r) if r.rect.width() == 512.0)));
}

#[test]
fn live_volume_lens_uses_one_fixed_allocation_for_fractional_drags() {
    use std::time::Instant;
    let frames = if cfg!(debug_assertions) { 6 } else { 120 };
    for scale in [1.0, 1.25, 1.5, 2.0] {
        for style in [Style::Classic, Style::LiquidGlass] {
            let mut f = Fixture::new(style, true, scale, 300.0, 0.5);
            f.press();
            let start = f.run(0.46, vec![]);
            let (id, _) = start.tile.unwrap();
            let size = start.image.unwrap().size;
            assert!(size[0] * size[1] <= ((32.0 * scale).ceil() as usize + 1) * ((26.0 * scale).ceil() as usize + 1));
            let mut times = Vec::new();
            for i in 0..frames {
                let x = 16.0 + ((i * 61) % 280) as f32 + if i % 2 == 0 { 0.25 } else { 0.0 };
                let now = 0.50 + i as f64 / 120.0;
                f.meter = ((i * 71) % 101) as f32 / 100.0;
                let start = Instant::now();
                let drag = f.run(now, vec![Event::PointerMoved(pos2(x, f.row.center().y))]);
                times.push(start.elapsed().as_micros());
                assert_eq!(drag.tile.unwrap().0, id);
                assert!(drag.partial, "storage reallocated at {scale}x step {i}");
                assert_eq!(drag.image.unwrap().size, size);
            }
            times.sort_unstable();
            println!(
                "fixture UI + Z + AccessKit {style:?} {scale}x {frames} drags, tile={size:?}, median={} us, p95={} us, max={} us",
                times[frames / 2],
                times[frames * 95 / 100],
                times[frames - 1]
            );
            f.clear = false;
            assert!(f.run(2.0, vec![]).tile.is_none());
            assert!(f.h.ctx.tex_manager().read().meta(id).is_none());
        }
    }
}

#[test]
fn live_volume_lens_rejects_ineligible_starts() {
    for mode in ["off", "clipped", "motion", "scale"] {
        let mut f = Fixture::new(Style::LiquidGlass, true, 1.0, 160.0, 0.5);
        match mode {
            "off" => f.clear = false,
            "clipped" => f.clipped = true,
            "motion" => theme::apply(&f.h.ctx, &f.h.look.p, &f.h.look.m, false),
            _ => f.scale = 0.75,
        }
        f.press();
        f.clear = true;
        f.clipped = false;
        theme::apply(&f.h.ctx, &f.h.look.p, &f.h.look.m, true);
        f.run(0.46, vec![]);
        let held = f.run(0.67, vec![]);
        assert!(held.holding && held.tile.is_none(), "{mode}");
    }
}

/// Recorded from the build whose slider was approved on 2026-12-27.
#[test]
fn the_approved_slider_lens_is_unchanged_byte_for_byte() {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut feed = |byte: u8| hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    let mut frames = 0;
    for style in [Style::Classic, Style::LiquidGlass] {
        for dark in [true, false] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                for (value, balance) in [(0.0, false), (0.37, false), (1.0, false), (-0.4, true)] {
                    let mut f = Fixture::new(style, dark, scale, 160.0, value);
                    f.balance = balance;
                    f.meter = 0.3;
                    f.press();
                    for time in [0.30, 0.34, 0.45] {
                        let frame = f.run(time, vec![]);
                        let (_, bounds) = frame.tile.expect("lens");
                        let image = frame.image.expect("new pixels");
                        for v in [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y] {
                            v.to_le_bytes().into_iter().for_each(&mut feed);
                        }
                        image.pixels.iter().flat_map(|p| p.to_array()).for_each(&mut feed);
                        frames += 1;
                    }
                }
            }
        }
    }
    assert_eq!((frames, format!("{hash:016x}")), (192, "9458f856d0f0526d".into()));
}
