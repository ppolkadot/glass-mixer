//! Deterministic, read-only inputs for the isolated native optics preview.
use crate::audio::{
    Activity, AppEntry, AppKey, AudioHandle, AudioSnapshot, BalanceState, DeviceInfo, DeviceState, EndpointState, Flow,
    Meters, Route, ServiceStatus, StreamEntry,
};
use egui::{Color32, Stroke, Ui, pos2};

/// Optional preview-only pointer replay for a native test runner. Fixed-size stdin
/// records carry only local coordinates and a pointer phase. No global input.
pub(super) fn replay(ctx: egui::Context) -> crossbeam_channel::Receiver<egui::Event> {
    use std::io::Read;
    let (tx, rx) = crossbeam_channel::bounded(4);
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut record = [0; 5];
        while input.read_exact(&mut record).is_ok() {
            let [phase, x0, x1, y0, y1] = record;
            let pos = pos2(f32::from(u16::from_le_bytes([x0, x1])), f32::from(u16::from_le_bytes([y0, y1])));
            let event = match phase {
                0 => egui::Event::PointerMoved(pos),
                1 | 2 if pos.y >= 60.0 || pos.x >= 110.0 => egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: phase == 1,
                    modifiers: egui::Modifiers::NONE,
                },
                _ => break,
            };
            if tx.send(event).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    rx
}

pub(super) fn audio() -> AudioHandle {
    let mut snap = AudioSnapshot {
        status: ServiceStatus::Ok,
        can_switch_default: true,
        can_route_apps: true,
        ..Default::default()
    };
    for (flow, names) in [
        (Flow::Output, ["Studio speakers", "Headphones", "Display audio"]),
        (Flow::Input, ["Studio microphone", "Headset microphone", "Line input"]),
    ] {
        let mut choices = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            let info = DeviceInfo { id: format!("preview-{flow:?}-{i}"), name: name.into(), is_default: i == 0 };
            let ep = EndpointState {
                id: info.id.clone(),
                name: name.into(),
                muted: false,
                balance: Some(0.0),
                volume: if flow == Flow::Output { 0.57 } else { 0.65 },
            };
            if info.is_default {
                match flow {
                    Flow::Output => snap.output = Some(ep.clone()),
                    Flow::Input => snap.input = Some(ep.clone()),
                }
            }
            choices.push(info.clone());
            snap.device_states.push(DeviceState { flow, info, state: Ok(ep) });
        }
        match flow {
            Flow::Output => snap.outputs = choices.into(),
            Flow::Input => snap.inputs = choices.into(),
        }
    }
    let mut meters = Meters { output: 0.54, input: 0.31, ..Default::default() };
    for (name, volume) in [("Steam", 0.38), ("Zen Browser", 0.79)] {
        let key = AppKey::Package(format!("preview.{name}"));
        meters.apps.insert(key.clone().into(), volume * 0.7);
        let activity = Activity::Playing;
        snap.apps.push(AppEntry {
            key,
            name: name.into(),
            exe_path: None,
            aumid: None,
            icon_resource: None,
            volume,
            muted: false,
            activity,
            session_count: 1,
            balance: BalanceState::Uniform(0.0),
            route: Route::SystemDefault,
            streams: vec![StreamEntry {
                id: format!("preview-{name}"),
                pid: 0,
                device_id: snap.outputs[0].id.clone(),
                volume,
                muted: false,
                activity,
            }],
        });
    }
    AudioHandle::preview(snap, meters)
}

/// Optional calibration lines, drawn by the app behind all normal widgets.
pub(super) fn paint_pattern(ui: &Ui, dark: bool) {
    let rect = ui.max_rect();
    let ink = if dark { Color32::from_white_alpha(84) } else { Color32::from_black_alpha(108) };
    let mut x = rect.left() - rect.height() * 0.37;
    while x < rect.right() {
        let a = pos2(x, rect.top());
        let b = pos2(x + rect.height() * 0.37, rect.bottom());
        ui.painter().line_segment([a, b], Stroke::new(1.8, ink));
        x += 23.0;
    }
}
