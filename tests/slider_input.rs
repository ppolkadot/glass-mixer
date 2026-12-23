//! Frame-driven tests of the native slider. No window, engine, or real audio.
#![cfg(windows)]

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use glass_mixer::settings::{Accent, Density};
use glass_mixer::ui::{theme, widgets::Slider};

struct Replay {
    ctx: egui::Context,
    time: f64,
    volumes: [f32; 2],
    rect: Rect,
    focused: bool,
    enabled: bool,
    width: f32,
}

impl Replay {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let palette = theme::palette(true, false, Accent::Violet, false);
        theme::apply(&ctx, &palette, &theme::metrics(Density::Comfortable), false);
        let mut replay = Self {
            ctx,
            time: 0.0,
            volumes: [0.3, 0.7],
            rect: Rect::NOTHING,
            focused: true,
            enabled: true,
            width: 300.0,
        };
        for _ in 0..3 {
            replay.frame(Some(0), vec![]);
        }
        replay
    }

    fn frame(&mut self, endpoint: Option<usize>, events: Vec<Event>) -> bool {
        self.time += 0.02;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 100.0))),
            time: Some(self.time),
            focused: self.focused,
            events,
            ..Default::default()
        };
        let palette = theme::palette(true, false, Accent::Violet, false);
        let mut changed = false;
        self.ctx
            .run_ui(raw, |ui| {
                ui.add_enabled_ui(self.enabled, |ui| {
                    if let Some(endpoint) = endpoint {
                        let response = Slider::volume(&mut self.volumes[endpoint], "Speakers volume", self.width)
                            .for_target(endpoint)
                            .show(ui, &palette);
                        self.rect = response.rect;
                        changed |= response.changed();
                    }
                });
            })
            .drop_without_applying_deltas();
        changed
    }

    fn rail(&self, value: f32) -> Pos2 {
        pos2(self.rect.left() + 8.0 + value * (self.rect.width() - 16.0), self.rect.center().y)
    }

    fn button(&mut self, endpoint: usize, pointer: Pos2, button: PointerButton, pressed: bool) -> bool {
        self.frame(
            Some(endpoint),
            vec![
                Event::PointerMoved(pointer),
                Event::PointerButton { pos: pointer, button, pressed, modifiers: Modifiers::NONE },
            ],
        )
    }

    fn at(&mut self, endpoint: usize, ratio: f32, pressed: bool) -> bool {
        self.button(endpoint, self.rail(ratio), PointerButton::Primary, pressed)
    }

    fn move_to(&mut self, endpoint: usize, ratio: f32) -> bool {
        self.frame(Some(endpoint), vec![Event::PointerMoved(self.rail(ratio))])
    }
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "expected {expected}, got {actual}");
}

#[test]
fn secondary_and_middle_do_not_change_volume() {
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        let mut ui = Replay::new();
        let point = ui.rail(0.8);
        ui.move_to(0, 0.8);
        assert!(!ui.button(0, point, button, true));
        assert!(!ui.move_to(0, 0.9));
        near(ui.volumes[0], 0.3);
    }
}

#[test]
fn off_centre_grab_keeps_its_offset() {
    let mut ui = Replay::new();
    let point = ui.rail(0.3) + vec2(6.0, 0.0);
    ui.frame(Some(0), vec![Event::PointerMoved(point)]);
    assert!(!ui.button(0, point, PointerButton::Primary, true));
    near(ui.volumes[0], 0.3);
    let moved = point + vec2(28.4, 0.0);
    assert!(ui.frame(Some(0), vec![Event::PointerMoved(moved)]));
    near(ui.volumes[0], 0.4);
}

#[test]
fn held_gesture_cannot_write_replacement_or_resume_on_return() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.5);
    assert!(ui.at(0, 0.5, true));
    assert!(ui.move_to(0, 0.55));
    assert!(!ui.frame(Some(1), vec![]));
    assert!(!ui.move_to(1, 0.9));
    near(ui.volumes[1], 0.7);
    assert!(!ui.move_to(0, 0.9));
    near(ui.volumes[0], 0.55);
    assert!(!ui.at(1, 0.9, false));
    ui.move_to(1, 0.45);
    assert!(ui.at(1, 0.45, true));
    near(ui.volumes[1], 0.45);
}

#[test]
fn disabling_or_removing_row_ends_drag() {
    for disable in [false, true] {
        let mut ui = Replay::new();
        ui.move_to(0, 0.5);
        ui.at(0, 0.5, true);
        ui.move_to(0, 0.55);
        if disable {
            ui.enabled = false;
            ui.frame(Some(0), vec![]);
            ui.enabled = true;
        } else {
            ui.frame(None, vec![]);
        }
        assert!(!ui.move_to(0, 0.9));
        near(ui.volumes[0], 0.55);
    }
}

#[test]
fn fresh_click_on_replacement_is_not_double_click_to_max() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.4);
    ui.at(0, 0.4, true);
    ui.at(0, 0.4, false);
    ui.frame(Some(1), vec![]);
    ui.at(1, 0.4, true);
    ui.at(1, 0.4, false);
    near(ui.volumes[1], 0.4);
}

#[test]
fn same_target_double_click_still_maximizes_volume() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.4);
    for pressed in [true, false, true, false] {
        ui.at(0, 0.4, pressed);
    }
    near(ui.volumes[0], 1.0);
}

#[test]
fn replacement_cannot_inherit_a_press_released_as_a_double_click() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.4);
    ui.at(0, 0.4, true);
    ui.at(0, 0.4, false);
    ui.at(0, 0.4, true);
    ui.frame(Some(1), vec![]);
    assert!(!ui.at(1, 0.4, false));
    near(ui.volumes[1], 0.7);
}

#[test]
fn blur_or_pointer_loss_requires_a_fresh_press() {
    for blur in [true, false] {
        let mut ui = Replay::new();
        ui.move_to(0, 0.5);
        ui.at(0, 0.5, true);
        ui.move_to(0, 0.55);
        if blur {
            ui.focused = false;
            ui.frame(Some(0), vec![Event::WindowFocused(false)]);
            ui.focused = true;
        } else {
            ui.frame(Some(0), vec![Event::PointerGone]);
        }
        assert!(!ui.move_to(0, 0.9));
        near(ui.volumes[0], 0.55);
    }
}

#[test]
fn hover_after_release_in_same_frame_cannot_write_volume() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.5);
    ui.at(0, 0.5, true);
    ui.move_to(0, 0.55);
    let release = Event::PointerButton {
        pos: ui.rail(0.55),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    assert!(!ui.frame(Some(0), vec![release, Event::PointerMoved(ui.rail(0.90))]));
    near(ui.volumes[0], 0.55);
}

#[test]
fn click_history_expires_when_a_row_disappears() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.4);
    ui.at(0, 0.4, true);
    ui.at(0, 0.4, false);
    ui.frame(None, vec![]);
    ui.frame(Some(0), vec![]);
    ui.at(0, 0.4, true);
    ui.at(0, 0.4, false);
    near(ui.volumes[0], 0.4);
}

#[test]
fn resize_during_drag_does_not_write_volume() {
    let mut ui = Replay::new();
    ui.move_to(0, 0.5);
    ui.at(0, 0.5, true);
    ui.move_to(0, 0.55);
    ui.width = 200.0;
    assert!(!ui.move_to(0, 0.57));
    assert!(!ui.move_to(0, 0.9));
    near(ui.volumes[0], 0.55);
}
