//! The switch: flat paint, the thumb's lens while held, and one immediate change per click.
use super::*;
use egui::epaint::ClippedShape;

struct Fixture {
    h: Harness,
    on: bool,
    changes: usize,
    row: Rect,
    id: Id,
}

struct Frame {
    shapes: Vec<ClippedShape>,
    lens: Option<Rect>,
    delay: Duration,
}

impl Fixture {
    fn new(dark: bool, motion: bool, accent: Accent) -> Self {
        let mut h = glass(Style::Classic, dark, motion);
        h.look.p = theme::palette(dark, true, accent, false);
        theme::apply(&h.ctx, &h.look.p, &h.look.m, motion);
        Self { h, on: false, changes: 0, row: Rect::NOTHING, id: Id::NULL }
    }

    fn run(&mut self, time: f64, events: Vec<Event>) -> Frame {
        let p = self.h.look.p;
        let mut out = self.h.ctx.run_ui(input(time, events), |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, p.base);
            let pass = Pass::begin(ui, &p, true);
            ui.add_space(20.0);
            let r = widgets::toggle_row(ui, &self.h.look, &mut self.on, "Level meters", Some("Show live levels"));
            (self.row, self.id) = (r.rect, r.id);
            self.changes += usize::from(r.changed());
            pass.finish(ui);
        });
        out.textures_delta.clear();
        let lens = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Mesh(m) => Some(m.calc_bounds()),
            _ => None,
        });
        Frame { shapes: out.shapes, lens, delay: out.viewport_output[&egui::ViewportId::ROOT].repaint_delay }
    }

    fn track(&self) -> Rect {
        Rect::from_center_size(pos2(self.row.right() - 24.0, self.row.center().y), vec2(44.0, 24.0))
    }
}

#[test]
fn live_switch_is_flat_paint_in_every_state() {
    for dark in [true, false] {
        for accent in Accent::ALL {
            let mut f = Fixture::new(dark, false, accent);
            for on in [false, true] {
                f.on = on;
                f.run(0.0, vec![]);
                let frame = f.run(0.1, vec![]);
                let p = f.h.look.p;
                let near = f.track().expand(6.0);
                let mut circles = vec![];
                let mut rects = vec![];
                for s in &frame.shapes {
                    match &s.shape {
                        Shape::Circle(c) if near.contains(c.center) => circles.push((c.radius, c.fill)),
                        Shape::Rect(r) if near.contains_rect(r.rect) => rects.push(r.clone()),
                        Shape::LineSegment { points, .. } => assert!(!near.contains(points[0]), "a gloss line"),
                        _ => {}
                    }
                }
                assert_eq!(rects.len(), 1, "one flat track, no sheen, glow or rim");
                assert_eq!((rects[0].rect, rects[0].blur_width), (f.track(), 0.0));
                assert_eq!(rects[0].fill, if on { p.accent } else { p.switch_off });
                assert_eq!(circles.len(), if dark { 2 } else { 3 }, "shadow, thumb and the light theme's hairline");
                let thumb = circles[1].1;
                assert!(thumb.r().abs_diff(thumb.b()) < 8, "the thumb has no hue: {thumb:?}");
            }
        }
    }
}

#[test]
fn live_switch_lens_uses_the_thumb_law_and_the_value_changes_once_on_release() {
    for dark in [true, false] {
        let mut f = Fixture::new(dark, true, Accent::Violet);
        f.run(0.0, vec![]);
        let at = f.track().center();
        f.run(0.1, vec![Event::PointerMoved(at)]);
        assert!(f.run(0.4, vec![]).lens.is_none(), "hover never lifts");
        f.run(0.5, vec![event(at, true)]);
        assert!(f.run(0.56, vec![]).lens.is_some());
        let held = f.run(0.7, vec![]);
        let bounds = held.lens.expect("held lens");
        assert!(bounds.width() <= 40.0 && bounds.height() <= 34.0);
        assert!(bounds.contains_rect(Rect::from_center_size(f.track().center(), vec2(0.0, 27.0))), "full height");
        assert!(!held.shapes.iter().any(|s| matches!(s.shape, Shape::Circle(_))), "the lens replaces the thumb");
        assert_eq!((f.on, f.changes), (false, 0));
        let idle = f.run(1.9, vec![]);
        assert!(idle.lens.is_some() && idle.delay > Duration::from_millis(100), "a still hold does not repaint");
        f.run(2.0, vec![event(at, false)]);
        assert_eq!((f.on, f.changes), (true, 1), "at once, even after a long hold");
        for t in [2.05, 2.1, 2.2, 2.3] {
            f.run(t, vec![]);
        }
        let rest = f.run(2.5, vec![]);
        assert!(rest.lens.is_none() && rest.delay == Duration::MAX);
        assert_eq!((f.on, f.changes), (true, 1));
    }
}

#[test]
fn live_switch_lets_go_without_a_change_when_the_pointer_leaves() {
    let mut f = Fixture::new(true, true, Accent::Violet);
    f.run(0.0, vec![]);
    let at = f.track().center();
    let away = pos2(200.0, 190.0);
    f.run(0.1, vec![Event::PointerMoved(at)]);
    f.run(0.2, vec![event(at, true)]);
    assert!(f.run(0.5, vec![]).lens.is_some());
    assert!(f.run(0.55, vec![Event::PointerMoved(away)]).lens.is_some(), "it settles instead of snapping");
    f.run(0.65, vec![]);
    assert!(f.run(0.8, vec![]).lens.is_none());
    f.run(0.9, vec![Event::PointerMoved(at)]);
    assert!(f.run(1.2, vec![]).lens.is_none(), "coming back does not lift again");
    f.run(1.3, vec![Event::PointerMoved(away)]);
    f.run(1.4, vec![event(away, false)]);
    assert_eq!((f.on, f.changes), (false, 0));
}

#[test]
fn live_switch_keeps_settling_when_the_pointer_returns_during_the_same_press() {
    let mut f = Fixture::new(true, true, Accent::Violet);
    f.run(0.0, vec![]);
    // Close enough to the edge that egui still counts the short way out and back as one click.
    let at = pos2(f.track().center().x, f.row.top() + 0.2);
    f.run(0.1, vec![Event::PointerMoved(at)]);
    f.run(0.2, vec![event(at, true)]);
    assert!(f.run(0.5, vec![]).lens.is_some());
    f.run(0.52, vec![Event::PointerMoved(at - vec2(0.0, 5.6))]);
    f.run(0.56, vec![Event::PointerMoved(at)]);
    assert!(f.run(0.8, vec![]).lens.is_none(), "it must not rise again");
    f.run(0.85, vec![event(at, false)]);
    f.run(1.0, vec![event(at, true)]);
    assert!(f.run(1.2, vec![]).lens.is_some(), "a new press lifts it");
}

#[test]
fn live_switch_keys_automation_and_reduced_motion_never_lift() {
    let mut f = Fixture::new(true, true, Accent::Violet);
    f.run(0.0, vec![]);
    let press = |key| {
        [true, false]
            .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
            .to_vec()
    };
    f.run(0.1, press(Key::Tab));
    for (i, k) in [Key::Space, Key::Enter].into_iter().enumerate() {
        assert!(f.run(0.2 + i as f64, press(k)).lens.is_none());
        assert_eq!(f.changes, i + 1);
        assert!(f.run(0.3 + i as f64, vec![]).lens.is_none());
    }
    // A real automation click, as UI Automation delivers it.
    use egui::accesskit::{Action, ActionRequest, TreeId};
    f.changes = 0;
    for (i, on) in [true, false].into_iter().enumerate() {
        let at = 3.0 + i as f64;
        let target_node = f.id.accesskit_id();
        let request = ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None };
        assert!(f.run(at, vec![Event::AccessKitActionRequest(request)]).lens.is_none());
        assert_eq!((f.on, f.changes), (on, i + 1), "one change, in the same frame");
        for later in [0.05, 0.2, 0.5] {
            assert!(f.run(at + later, vec![]).lens.is_none());
        }
        assert_eq!((f.on, f.changes), (on, i + 1));
    }
    let mut f = Fixture::new(true, false, Accent::Violet);
    f.run(0.0, vec![]);
    let at = f.track().center();
    f.run(0.1, vec![Event::PointerMoved(at)]);
    f.run(0.2, vec![event(at, true)]);
    assert!(f.run(0.5, vec![]).lens.is_none());
    f.run(0.6, vec![event(at, false)]);
    assert_eq!((f.on, f.changes), (true, 1));
}
