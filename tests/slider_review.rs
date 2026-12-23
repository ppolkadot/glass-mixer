#![cfg(windows)]
fn show(s: Slider, i: usize, ui: &mut egui::Ui, p: &theme::Palette) -> (egui::Response, bool) {
    let r = s.for_target(i).show(ui, p);
    (r.response, r.reset)
}
use egui::{Event, Modifiers, PointerButton as B, Pos2, RawInput, Rect, pos2, vec2};
use glass_mixer::settings::{Accent, Density};
use glass_mixer::ui::{theme, widgets::Slider};
struct R {
    ctx: egui::Context,
    t: f64,
    v: [f32; 8],
    rect: [Rect; 8],
    n: usize,
    scroll: Option<f32>,
    bal: bool,
    top: f32,
    discard: bool,
    changes: usize,
    resets: usize,
}
impl R {
    fn new(n: usize) -> Self {
        let ctx = egui::Context::default();
        let p = theme::palette(true, false, Accent::Violet, false);
        theme::apply(&ctx, &p, &theme::metrics(Density::Comfortable), false);
        let mut r = Self {
            ctx,
            t: 0.0,
            v: [0.3; 8],
            rect: [Rect::NOTHING; 8],
            n,
            scroll: None,
            bal: false,
            top: 0.0,
            discard: false,
            changes: 0,
            resets: 0,
        };
        for _ in 0..4 {
            r.f(vec![]);
        }
        r
    }
    fn f(&mut self, events: Vec<Event>) {
        self.t += 0.02;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            time: Some(self.t),
            focused: true,
            events,
            ..Default::default()
        };
        let p = theme::palette(true, false, Accent::Violet, false);
        let (n, scroll, bal, top, discard) = (self.n, self.scroll, self.bal, self.top, self.discard);
        let (v, rect, changes, resets) = (&mut self.v, &mut self.rect, &mut self.changes, &mut self.resets);
        let mut pass = 0;
        self.ctx
            .run_ui(raw, |ui| {
                pass += 1;
                if discard && pass == 1 {
                    ui.ctx().request_discard("probe");
                }
                ui.add_space(top);
                let mut rows = |ui: &mut egui::Ui| {
                    for i in 0..n {
                        let s = if bal {
                            Slider::balance(&mut v[i], "x", 300.0)
                        } else {
                            Slider::volume(&mut v[i], "x", 300.0)
                        };
                        let (r, reset) = show(s, i, ui, &p);
                        rect[i] = r.rect;
                        *changes += usize::from(r.changed());
                        *resets += usize::from(reset);
                    }
                };
                match scroll {
                    Some(h) => {
                        egui::ScrollArea::vertical().max_height(h).auto_shrink([false, false]).show(ui, |ui| rows(ui));
                    }
                    None => rows(ui),
                }
            })
            .drop_without_applying_deltas();
    }
    fn x(&self, i: usize, k: f32) -> Pos2 {
        let r = self.rect[i];
        pos2(r.left() + 8.0 + k * (r.width() - 16.0), r.center().y)
    }
}
fn b(pos: Pos2, button: B, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
}
fn m(p: Pos2) -> Event {
    Event::PointerMoved(p)
}
#[track_caller]
fn near(what: &str, got: f32, want: f32) {
    assert!((got - want).abs() < 0.002, "{what}: got {got:.3}, want {want:.3}");
}

#[test]
fn drag_past_window_edge_reaches_the_end() {
    let mut r = R::new(1);
    let s = r.x(0, 0.5);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true)]);
    let q = r.x(0, 0.8);
    r.f(vec![m(q)]);
    // winit sends CursorLeft and then CursorMoved from one WM_MOUSEMOVE while the mouse is captured.
    r.f(vec![Event::PointerGone, m(pos2(900.0, s.y))]);
    near("outside window", r.v[0], 1.0);
    let q = r.x(0, 0.5);
    r.f(vec![m(q)]);
    near("back inside, still held", r.v[0], 0.5);
}

#[test]
fn touch_double_tap_still_maximizes() {
    // egui-winit ends every touch with a primary release followed by PointerGone.
    let mut r = R::new(1);
    let s = r.x(0, 0.4);
    for _ in 0..2 {
        r.f(vec![m(s), b(s, B::Primary, true)]);
        r.f(vec![b(s, B::Primary, false), Event::PointerGone]);
    }
    near("double tap", r.v[0], 1.0);
}

#[test]
fn release_then_press_on_other_slider_in_one_pass_leaves_first_alone() {
    let mut r = R::new(2);
    let s = r.x(0, 0.5);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true)]);
    let q = r.x(0, 0.6);
    r.f(vec![m(q)]);
    let o = r.x(1, 0.9);
    r.f(vec![b(q, B::Primary, false), m(o), b(o, B::Primary, true)]);
    near("first slider, same pass", r.v[0], 0.6);
    let o = r.x(1, 0.1);
    r.f(vec![m(o)]);
    near("first slider, next move", r.v[0], 0.6);
    near("second slider follows", r.v[1], 0.1);
}

#[test]
fn drag_on_partly_visible_scrolled_row_keeps_following() {
    let mut r = R::new(8);
    r.scroll = Some(115.0);
    for _ in 0..3 {
        r.f(vec![]);
    }
    let i = (0..8).find(|&i| r.rect[i].top() < 115.0 && r.rect[i].bottom() > 116.0).expect("clipped row");
    let s = pos2(r.x(i, 0.5).x, r.rect[i].top() + 4.0);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true)]);
    near("press", r.v[i], 0.5);
    r.f(vec![]);
    let q = pos2(r.x(i, 0.8).x, s.y);
    r.f(vec![m(q)]);
    near("drag", r.v[i], 0.8);
}

#[test]
fn drag_survives_a_vertical_shift() {
    let mut r = R::new(1);
    let s = r.x(0, 0.5);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true)]);
    r.top = 20.0;
    r.f(vec![]);
    let q = r.x(0, 0.8);
    r.f(vec![m(q)]);
    near("after shift", r.v[0], 0.8);
}

#[test]
fn drag_survives_discarded_passes() {
    let mut r = R::new(1);
    r.discard = true;
    let s = r.x(0, 0.5);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true)]);
    let q = r.x(0, 0.8);
    r.f(vec![m(q)]);
    near("drag", r.v[0], 0.8);
}

#[test]
fn press_release_press_and_click_in_one_pass() {
    let mut r = R::new(1);
    let s = r.x(0, 0.8);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true), b(s, B::Primary, false)]);
    near("click", r.v[0], 0.8);
    let mut r = R::new(1);
    let s = r.x(0, 0.4);
    r.f(vec![m(s)]);
    r.f(vec![b(s, B::Primary, true), b(s, B::Primary, false), b(s, B::Primary, true)]);
    near("p r p", r.v[0], 0.4);
    let q = r.x(0, 0.6);
    r.f(vec![m(q)]);
    near("then drag", r.v[0], 0.6);
}

#[test]
fn release_then_press_before_old_row_is_drawn_stays_on_new_target() {
    let mut r = R::new(2);
    let start = r.x(1, 0.5);
    r.f(vec![m(start)]);
    r.f(vec![b(start, B::Primary, true)]);
    let release = r.x(1, 0.6);
    r.f(vec![m(release)]);
    let next = r.x(0, 0.9);
    r.f(vec![b(release, B::Primary, false), m(next), b(next, B::Primary, true)]);
    near("old slider", r.v[1], 0.6);
    near("new slider initiated", r.v[0], 0.9);
    r.f(vec![m(r.x(0, 0.15))]);
    near("new slider still follows", r.v[0], 0.15);
}

#[test]
fn release_and_next_press_in_one_pass_can_still_double_click_same_slider() {
    let mut r = R::new(1);
    let p = r.x(0, 0.4);
    r.f(vec![m(p), b(p, B::Primary, true)]);
    r.f(vec![b(p, B::Primary, false), b(p, B::Primary, true)]);
    r.f(vec![b(p, B::Primary, false)]);
    near("double-click still resets", r.v[0], 1.0);
}

#[test]
fn batched_complete_click_after_a_release_is_delivered_to_b() {
    let mut r = R::new(2);
    let start = r.x(0, 0.5);
    r.f(vec![m(start), b(start, B::Primary, true)]);
    let release = r.x(0, 0.6);
    r.f(vec![m(release)]);
    let next = r.x(1, 0.9);
    r.f(vec![b(release, B::Primary, false), m(next), b(next, B::Primary, true), b(next, B::Primary, false)]);
    near("old slider keeps its release", r.v[0], 0.6);
    near("batched click on new slider", r.v[1], 0.9);
}

#[test]
fn lost_old_release_does_not_borrow_a_later_release_from_another_slider() {
    let mut r = R::new(2);
    let start = r.x(0, 0.5);
    r.f(vec![m(start), b(start, B::Primary, true)]);
    let old = r.x(0, 0.6);
    r.f(vec![m(old)]);
    let next = r.x(1, 0.9);
    r.f(vec![m(next), b(next, B::Primary, true), b(next, B::Primary, false), b(next, B::Primary, true)]);
    near("lost release never writes a different slider's position to A", r.v[0], 0.6);
}
