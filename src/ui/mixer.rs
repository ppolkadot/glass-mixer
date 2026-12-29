//! The main mixer view: output device and master volume, per-app rows, and the
//! input (microphone) section.
//!
//! Values shown come from the latest Windows snapshot. While the user drags a
//! slider (and briefly afterwards) the locally chosen value is shown instead, so
//! the thumb doesn't jitter while the engine catches up; once the hold expires
//! the display returns to whatever Windows reports.

use super::Look;
use super::clear_controls as controls;
use super::widgets::{self, Scrim, Slider, Symbol, card, fallback_tile, icon_button, percent_label, semibold};
use crate::audio::{
    Activity, AppEntry, AppKey, AudioHandle, AudioSnapshot, BalanceState, Command, EndpointState, Flow, Meters, Route,
    ServiceStatus, matches_filter, show_with_idle_filter, to_percent,
};
use crate::platform::icons::{IconKey, IconResult, IconService};
use crate::settings::Settings;
use egui::{
    Align, Color32, CornerRadius, FontId, Key, Layout, Margin, Rect, RichText, Sense, Shape, TextureHandle,
    TextureOptions, Ui, Vec2, pos2, text::LayoutJob, vec2,
};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const HOLD: Duration = Duration::from_millis(450);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Ctl {
    Device(String),
    App(AppKey),
    /// One session of an app, by instance identifier.
    Stream(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Target {
    Volume(Ctl),
    Balance(Ctl),
}

/// Icon textures of apps that left the list, kept so a relaunch shows its icon
/// at once without another upload.
const RECENT_ICONS: usize = 32;

/// An uploaded icon (or a failed lookup) and a hash of its pixels, so a result
/// identical to what is already on the GPU isn't uploaded again.
struct CachedIcon {
    texture: Option<TextureHandle>,
    pixels: u64,
    last_live: Instant,
}

fn pixel_hash(image: &egui::ColorImage) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.size.hash(&mut hasher);
    for pixel in &image.pixels {
        pixel.to_array().hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Default)]
pub struct MixerState {
    pub filter: String,
    expanded: HashSet<AppKey>,
    overrides: HashMap<Target, (f32, Instant)>,
    textures: HashMap<IconKey, CachedIcon>,
    names: HashMap<AppKey, String>,
    /// Device choices sent to Windows and not yet visible in a snapshot.
    routing: HashMap<AppKey, (Option<String>, Instant)>,
    /// Names the user gave apps: a copy of the setting, refreshed when it changes.
    custom_names: HashMap<AppKey, String>,
    custom_source: Vec<crate::audio::preferences::AppName>,
    rename: HashMap<AppKey, String>,
}

impl MixerState {
    /// Drops icons of other pixel sizes and failed lookups of apps that left;
    /// keeps the most recently live [`RECENT_ICONS`] icons of apps that left.
    fn prune_cache(&mut self, live: &HashSet<AppKey>, px: u32) {
        let now = Instant::now();
        self.textures.retain(|(key, size), icon| {
            if live.contains(key) {
                icon.last_live = now;
            }
            *size == px && (live.contains(key) || icon.texture.is_some())
        });
        let mut gone: Vec<_> = self
            .textures
            .iter()
            .filter(|((key, _), _)| !live.contains(key))
            .map(|(k, i)| (i.last_live, k.clone()))
            .collect();
        if gone.len() > RECENT_ICONS {
            gone.sort_by_key(|(last_live, _)| std::cmp::Reverse(*last_live));
            for (_, key) in gone.drain(RECENT_ICONS..) {
                self.textures.remove(&key);
            }
        }
        let textures = &self.textures;
        self.names.retain(|key, _| live.contains(key) || textures.contains_key(&(key.clone(), px)));
        self.rename.retain(|key, _| live.contains(key));
    }
    #[cfg(test)]
    fn cached_icon_keys(&self) -> HashSet<IconKey> {
        self.textures.keys().cloned().collect()
    }

    fn texture(&self, key: &IconKey) -> Option<&TextureHandle> {
        self.textures.get(key).and_then(|icon| icon.texture.as_ref())
    }
    fn value(&self, target: &Target, truth: f32) -> f32 {
        match self.overrides.get(target) {
            Some((v, until)) if Instant::now() < *until => *v,
            _ => truth,
        }
    }

    fn hold(&mut self, target: Target, value: f32) {
        self.overrides.insert(target, (value, Instant::now() + HOLD));
    }

    pub fn clear_unconfirmed_control(&mut self, command: &Command) {
        let (target, rejected) = match command {
            Command::SetDeviceVolume { id, volume } => (Target::Volume(Ctl::Device(id.clone())), *volume),
            Command::SetDeviceBalance { id, balance } => (Target::Balance(Ctl::Device(id.clone())), *balance),
            Command::SetAppVolume { key, volume } => (Target::Volume(Ctl::App(key.clone())), *volume),
            Command::SetAppBalance { key, balance } => (Target::Balance(Ctl::App(key.clone())), *balance),
            Command::SetStreamVolume { id, volume } => (Target::Volume(Ctl::Stream(id.clone())), *volume),
            Command::SetAppOutput { key, device } => {
                if self.routing.get(key).is_some_and(|(pending, _)| pending == device) {
                    self.routing.remove(key);
                }
                return;
            }
            _ => return,
        };
        // A queued failure for an older edit must not clear a newer choice.
        if self.overrides.get(&target).is_some_and(|(pending, _)| *pending == rejected) {
            self.overrides.remove(&target);
        }
    }

    fn expire(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.overrides.retain(|_, (_, until)| *until > now);
        if let Some(next) = self.overrides.values().map(|(_, u)| *u).min() {
            ctx.request_repaint_after(next - now);
        }
    }

    /// Forgets the text typed into rename fields (settings were replaced).
    pub fn forget_drafts(&mut self) {
        self.rename.clear();
    }

    pub fn ingest_icons(&mut self, ctx: &egui::Context, results: Vec<(IconKey, IconResult)>) {
        for (key, result) in results {
            if let Some(name) = result.display_name {
                self.names.insert(key.0.clone(), name);
            }
            let pixels = result.image.as_ref().map_or(0, pixel_hash);
            if let Some(icon) = self.textures.get_mut(&key)
                && icon.texture.is_some()
                && icon.pixels == pixels
            {
                continue;
            }
            let texture =
                result.image.map(|img| ctx.load_texture(format!("app-icon-{:?}", key), img, TextureOptions::LINEAR));
            self.textures.insert(key, CachedIcon { texture, pixels, last_live: Instant::now() });
        }
    }

    /// What the row shows: the user's name, else the one Windows reports for a
    /// packaged app, else the session's name.
    fn display_name<'a>(&'a self, app: &'a AppEntry) -> &'a str {
        let custom = crate::audio::preferences::normalized_key(&app.key).and_then(|key| self.custom_names.get(&key));
        custom.map(String::as_str).unwrap_or_else(|| self.default_name(app))
    }

    /// The name without the user's change.
    fn default_name<'a>(&'a self, app: &'a AppEntry) -> &'a str {
        self.names.get(&app.key).map(String::as_str).unwrap_or(&app.name)
    }
}

pub enum Outcome {
    None,
    /// The user asked for the balance and sound-property controls, which live in Devices.
    OpenDevices,
}

pub struct MixerCtx<'a> {
    pub audio: &'a AudioHandle,
    pub snap: &'a AudioSnapshot,
    pub meters: &'a Meters,
    pub look: &'a Look,
    pub settings: &'a mut Settings,
    pub icons: &'a mut IconService,
}

pub fn show(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx) -> Outcome {
    st.expire(ui.ctx());
    if st.custom_source != cx.settings.app_names {
        st.custom_source.clone_from(&cx.settings.app_names);
        st.custom_names = st.custom_source.iter().map(|n| (n.key.clone(), n.name.clone())).collect();
    }
    let live: HashSet<AppKey> = cx
        .snap
        .apps
        .iter()
        .map(|a| a.key.clone())
        .chain(cx.settings.pinned_apps.iter().map(|p| p.key.clone()))
        .collect();
    let icon_px = (cx.look.m.icon * ui.ctx().pixels_per_point()).ceil() as u32;
    st.prune_cache(&live, icon_px);
    cx.icons.prepare_pixel_size(icon_px);
    let gap = cx.look.m.gap as i8;
    let mut outcome = Outcome::None;

    egui::Panel::top("mixer-header")
        .frame(egui::Frame::NONE.inner_margin(Margin { bottom: gap, ..Margin::ZERO }))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            if header(ui, st, cx) {
                outcome = Outcome::OpenDevices;
            }
        });
    egui::Panel::bottom("mixer-footer")
        .frame(egui::Frame::NONE.inner_margin(Margin { top: gap, ..Margin::ZERO }))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| input_section(ui, st, cx));
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| apps_section(ui, st, cx));
    outcome
}

/// Returns `true` when the Devices view (balance, sound properties) was requested.
fn header(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx) -> bool {
    let look = cx.look;
    let mut open_devices = false;
    let card_resp = card(look).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let ServiceStatus::Unavailable(message) = &cx.snap.status {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                widgets::paint_symbol(ui.painter(), icon_rect, Symbol::ExclamationTriangleFill, look.p.danger);
                ui.label(RichText::new(message).color(look.p.text));
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Glass Mixer keeps retrying.").small().color(look.p.text_muted));
                if controls::button(ui, "Retry now").clicked() {
                    cx.audio.send(Command::Refresh);
                }
            });
            ui.add_space(4.0);
        }

        if let Some(solo) = &cx.snap.solo {
            let name = cx.snap.apps.iter().find(|a| &a.key == solo).map_or("an app", |a| st.display_name(a));
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                widgets::paint_symbol(ui.painter(), icon_rect, Symbol::Headphones { filled: true }, look.p.accent_ink);
                // The button is placed first, so a long name truncates instead of pushing it out.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::scroll_on_focus(controls::small_button(ui, "End solo")).clicked() {
                        cx.audio.send(Command::EndSolo);
                    }
                    let text = if cx.settings.solo.mute {
                        format!("Solo: {name} · others muted")
                    } else {
                        format!("Solo: {name} · others at {}%", cx.settings.solo.keep_percent)
                    };
                    ui.add(egui::Label::new(RichText::new(&text).color(look.p.text)).truncate()).on_hover_text(text);
                });
            });
        }
        if cx.snap.mic_ducking {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                widgets::paint_symbol(ui.painter(), icon_rect, Symbol::Mic, look.p.accent_ink);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let off = widgets::scroll_on_focus(controls::small_button(ui, "Turn off"));
                    widgets::set_name(ui, &off, "Turn off microphone ducking");
                    if off.clicked() {
                        cx.settings.mic_ducking.enabled = false;
                    }
                    let text = "Mic ducking active";
                    ui.add(egui::Label::new(RichText::new(text).color(look.p.text)).truncate());
                });
            });
        }
        ui.horizontal(|ui| {
            let out_sym = cx
                .snap
                .output
                .as_ref()
                .map_or(Symbol::HifiSpeaker, |ep| widgets::device_symbol(Flow::Output, &ep.name));
            device_label(ui, look, out_sym);
            let width = ui.available_width();
            device_combo(ui, cx, Flow::Output, width);
        });
        match &cx.snap.output {
            Some(ep) => {
                endpoint_row(ui, st, cx, Flow::Output, ep, false, Some(&mut open_devices));
            }
            None if cx.snap.status == ServiceStatus::Starting => {
                ui.label(RichText::new("Connecting to Windows audio…").color(look.p.text_muted));
            }
            None if cx.snap.status == ServiceStatus::Ok => {
                ui.label(RichText::new("Connect speakers or headphones.").small().color(look.p.text_muted));
            }
            None => {}
        }
    });
    widgets::card_highlight(ui, look, card_resp.response.rect);
    open_devices
}

fn input_section(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx) {
    let look = cx.look;
    let card_resp = card(look).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if cx.snap.input.is_none() && cx.snap.inputs.is_empty() {
            ui.horizontal(|ui| {
                device_label(ui, look, Symbol::MicSlash);
                let label = match &cx.snap.status {
                    ServiceStatus::Starting => "Waiting for Windows audio",
                    ServiceStatus::Unavailable(_) => "Input unavailable",
                    ServiceStatus::Ok => "No input device",
                };
                ui.label(RichText::new(label).color(look.p.text_muted));
            });
            return;
        }
        ui.horizontal(|ui| {
            device_label(ui, look, Symbol::Mic);
            let width = ui.available_width();
            device_combo(ui, cx, Flow::Input, width);
        });
        if let Some(ep) = &cx.snap.input {
            endpoint_row(ui, st, cx, Flow::Input, ep, false, None);
        }
    });
    widgets::card_highlight(ui, look, card_resp.response.rect);
}

fn device_label(ui: &mut Ui, look: &Look, sym: Symbol) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(look.m.button), Sense::hover());
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    widgets::paint_symbol(ui.painter(), icon_rect, sym, look.p.text_muted);
}

fn device_combo(ui: &mut Ui, cx: &mut MixerCtx, flow: Flow, width: f32) {
    let devices = cx.snap.devices(flow);
    let current = cx.snap.endpoint(flow);
    let none = match (&cx.snap.status, flow) {
        (ServiceStatus::Starting, _) => "Connecting to Windows audio",
        (ServiceStatus::Unavailable(_), Flow::Output) => "Output unavailable",
        (ServiceStatus::Unavailable(_), Flow::Input) => "Input unavailable",
        (ServiceStatus::Ok, Flow::Output) => "No output device",
        (ServiceStatus::Ok, Flow::Input) => "No input device",
    };
    let selected = current
        .and_then(|ep| devices.iter().find(|d| d.id == ep.id))
        .map(|d| crate::audio::device_label(d, devices))
        .unwrap_or_else(|| none.into());
    let can_switch = cx.snap.can_switch_default && !devices.is_empty();
    let kind = match flow {
        Flow::Output => "output",
        Flow::Input => "input",
    };
    ui.add_enabled_ui(can_switch, |ui| {
        let items: Vec<_> = devices
            .iter()
            .map(|d| widgets::PickerItem {
                value: d.id.clone(),
                label: crate::audio::device_label(d, devices),
                selected: d.is_default,
            })
            .collect();
        let name = format!("{} device", if flow == Flow::Output { "Output" } else { "Input" });
        let text = RichText::new(&selected).font(semibold(14.0));
        let (response, picked) =
            widgets::picker(ui, cx.look, egui::Id::new(("device", kind)), &name, width.max(80.0), text, &items);
        if let Some(id) = picked.filter(|id| devices.iter().any(|d| d.id == *id && !d.is_default)) {
            cx.audio.send(Command::SetDefaultDevice { flow, id });
        }
        let hint = if can_switch {
            selected.clone()
        } else if devices.is_empty() {
            if cx.snap.status == ServiceStatus::Ok { format!("No {kind} devices are available") } else { none.into() }
        } else {
            "Switching the default device isn't available on this system".to_string()
        };
        response.on_hover_text(&hint).on_disabled_hover_text(&hint);
    });
}

/// Volume row for an endpoint. `details` adds the balance and sound-property section,
/// which only the Devices view (a full-height scroll area) has room for.
fn endpoint_row(
    ui: &mut Ui,
    st: &mut MixerState,
    cx: &mut MixerCtx,
    flow: Flow,
    ep: &EndpointState,
    details: bool,
    open_devices: Option<&mut bool>,
) {
    let look = cx.look;
    ui.horizontal(|ui| {
        let target = Target::Volume(Ctl::Device(ep.id.clone()));
        let mut v = st.value(&target, ep.volume);
        let (sym, what) = match flow {
            Flow::Output => (Symbol::volume(v, ep.muted), "output"),
            Flow::Input => (if ep.muted { Symbol::MicSlash } else { Symbol::Mic }, "microphone"),
        };
        let label = format!("{} {what}: {}", if ep.muted { "Unmute" } else { "Mute" }, ep.name);
        let emphasis = ep.muted.then_some(look.p.danger);
        if icon_button(ui, look, sym, &label, emphasis).clicked() {
            cx.audio.send(Command::SetDeviceMute { id: ep.id.clone(), muted: !ep.muted });
        }
        let extra = if open_devices.is_some() { look.m.button + ui.spacing().item_spacing.x } else { 0.0 };
        let width = ui.available_width() - 42.0 - ui.spacing().item_spacing.x - extra;
        let meter =
            (cx.settings.show_meters && cx.snap.endpoint(flow).is_some_and(|d| d.id == ep.id)).then_some(match flow {
                Flow::Output => cx.meters.output,
                Flow::Input => cx.meters.input,
            });
        let a11y = format!("{} volume", ep.name);
        let response = Slider { muted: ep.muted, meter, ..Slider::volume(&mut v, &a11y, width) }
            .for_target(&target)
            .wheel_percent(cx.settings.wheel_step)
            .show(ui, &look.p);
        if response.changed() {
            st.hold(target.clone(), v);
            cx.audio.send(Command::SetDeviceVolume { id: ep.id.clone(), volume: v });
        } else if response.holding {
            st.hold(target, v);
        }
        let pct = if ep.muted { "Muted".to_string() } else { format!("{}%", to_percent(v)) };
        percent_label(ui, look, &pct, ep.muted);
        if let Some(open) = open_devices
            && icon_button(ui, look, Symbol::SlidersHorizontal, "Balance and sound properties", None).clicked()
        {
            *open = true;
        }
    });
    if details {
        ui.push_id((&ep.id, "properties"), |ui| {
            let resp = egui::CollapsingHeader::new("Balance and sound properties").show(ui, |ui| {
                endpoint_balance(ui, st, cx, ep);
                sound_properties(ui, cx, flow, ep);
            });
            widgets::scroll_on_focus(resp.header_response);
        });
    }
}

fn sound_properties(ui: &mut Ui, cx: &MixerCtx, flow: Flow, ep: &EndpointState) {
    let muted = cx.look.p.text_muted;
    if let Some(props) = cx.snap.properties.get(&ep.id) {
        match &props.default_format {
            Ok(format) => {
                ui.add(
                    egui::Label::new(RichText::new(format!("Default format: {format}")).small().color(muted)).wrap(),
                );
            }
            Err(reason) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Default format unavailable: {reason}")).small().color(muted),
                    )
                    .wrap(),
                );
            }
        }
        if let Ok(format) = &props.mix_format {
            ui.add(egui::Label::new(RichText::new(format!("Mix format: {format}")).small().color(muted)).wrap());
        }
        match &props.enhancements {
            Ok(enabled) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("System effects: {}", if *enabled { "On" } else { "Off" }))
                            .small()
                            .color(muted),
                    )
                    .wrap(),
                );
            }
            Err(_) => {
                ui.add(
                    egui::Label::new(RichText::new("System effects: not reported by this device").small().color(muted))
                        .wrap(),
                );
            }
        }
        if flow == Flow::Output {
            match &props.spatial {
                Ok(support) => {
                    ui.add(egui::Label::new(RichText::new(support.to_string()).small().color(muted)).wrap());
                }
                Err(reason) => {
                    ui.add(egui::Label::new(RichText::new(reason).small().color(muted)).wrap());
                }
            }
        }
    } else {
        ui.label(RichText::new("Loading sound properties…").small().color(muted));
    }
    ui.horizontal_wrapped(|ui| {
        if widgets::scroll_on_focus(controls::button(ui, "Open Windows sound settings")).clicked() {
            cx.audio.send(Command::OpenSoundSettings);
        }
        if widgets::scroll_on_focus(controls::button(ui, "Open mono audio settings")).clicked() {
            cx.audio.send(Command::OpenMonoSettings);
        }
    });
}

fn endpoint_balance(ui: &mut Ui, st: &mut MixerState, cx: &MixerCtx, ep: &EndpointState) {
    if let Some(balance) = ep.balance {
        ui.horizontal(|ui| {
            ui.label("Balance");
            ui.label("L");
            let target = Target::Balance(Ctl::Device(ep.id.clone()));
            let mut b = st.value(&target, balance);
            let response =
                Slider::balance(&mut b, &format!("{} balance", ep.name), (ui.available_width() - 60.0).min(220.0))
                    .for_target(&target)
                    .show(ui, &cx.look.p);
            if response.changed() || response.reset {
                st.hold(target.clone(), b);
                cx.audio.send(Command::SetDeviceBalance { id: ep.id.clone(), balance: b });
            } else if response.holding {
                st.hold(target, b);
            }
            ui.label("R");
            response.response.on_hover_text("Double-click to center");
        });
    } else {
        ui.add(
            egui::Label::new(RichText::new("Balance: unavailable (not stereo)").small().color(cx.look.p.text_muted))
                .wrap(),
        );
    }
}

pub fn show_devices(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx) {
    st.expire(ui.ctx());
    let look = cx.look;
    let scrim = Scrim::begin(ui, &look.p);
    let header = ui.horizontal(|ui| {
        ui.label(RichText::new("Devices").font(semibold(18.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, look, Symbol::ArrowClockwise, "Refresh", None).clicked() {
                cx.audio.send(Command::LoadDevices);
            }
        });
    });
    scrim.end(ui, look, header.response.rect);
    ui.add_space(4.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for flow in [Flow::Output, Flow::Input] {
            if flow == Flow::Input {
                ui.add_space(look.m.gap * 0.5);
            }
            let scrim = Scrim::begin(ui, &look.p);
            let title = ui.label(
                RichText::new(if flow == Flow::Output { "Outputs" } else { "Inputs" })
                    .font(semibold(13.0))
                    .color(look.p.text_muted),
            );
            scrim.end(ui, look, title.rect);
            ui.add_space(4.0);
            let devices = cx.snap.devices(flow);
            if devices.is_empty() {
                let scrim = Scrim::begin(ui, &look.p);
                let empty = ui.label(RichText::new("No active devices").small().color(look.p.text_muted));
                scrim.end(ui, look, empty.rect);
            }
            for d in devices {
                ui.push_id(&d.id, |ui| {
                    let card_resp = card(cx.look).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                            widgets::paint_symbol(
                                ui.painter(),
                                icon_rect,
                                widgets::device_symbol(flow, &d.name),
                                cx.look.p.text_muted,
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(crate::audio::device_label(d, devices)).font(semibold(14.0)),
                                )
                                .truncate(),
                            );
                        });
                        if d.is_default {
                            ui.label(RichText::new("Default device").small().color(cx.look.p.accent_text));
                        } else if widgets::scroll_on_focus(controls::add_button(
                            ui,
                            cx.snap.can_switch_default,
                            egui::Button::new("Make default"),
                        ))
                        .clicked()
                        {
                            cx.audio.send(Command::SetDefaultDevice { flow, id: d.id.clone() });
                        }
                        match cx.snap.device_states.iter().find(|s| s.info.id == d.id) {
                            Some(s) => match &s.state {
                                Ok(ep) => endpoint_row(ui, st, cx, flow, ep, true, None),
                                Err(e) => {
                                    ui.label(RichText::new(e).small().color(cx.look.p.danger));
                                }
                            },
                            None => {
                                ui.label(RichText::new("Opening device…").small().color(cx.look.p.text_muted));
                            }
                        }
                        if flow == Flow::Output {
                            widgets::row_divider(ui, cx.look);
                            let mut pinned = cx.settings.pinned_devices.iter().any(|p| p.id == d.id);
                            let pin = widgets::scroll_on_focus(ui.checkbox(&mut pinned, "Pin for output cycling"));
                            widgets::set_name(ui, &pin, &format!("Pin {} for output cycling", d.name));
                            if pin.on_hover_text("Included in the Next pinned output shortcut.").changed() {
                                if pinned {
                                    cx.settings.pinned_devices.push(crate::audio::preferences::PinnedDevice {
                                        id: d.id.clone(),
                                        name: d.name.clone(),
                                    });
                                } else {
                                    cx.settings.pinned_devices.retain(|p| p.id != d.id);
                                }
                            }
                            if let Some(index) = cx.settings.pinned_devices.iter().position(|p| p.id == d.id) {
                                let len = cx.settings.pinned_devices.len();
                                if len > 1 {
                                    let mut delta = 0;
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("Cycle position {}", index + 1))
                                                .small()
                                                .color(cx.look.p.text_muted),
                                        );
                                        let names =
                                            (format!("Cycle {} earlier", d.name), format!("Cycle {} later", d.name));
                                        delta = order_buttons(
                                            ui,
                                            index,
                                            len,
                                            ("Earlier", "Later"),
                                            (&names.0, &names.1),
                                            false,
                                        );
                                    });
                                    crate::audio::preferences::move_item(&mut cx.settings.pinned_devices, index, delta);
                                }
                            }
                        }
                    });
                    widgets::card_highlight(ui, cx.look, card_resp.response.rect);
                });
                ui.add_space(cx.look.m.gap);
            }
            if flow == Flow::Output {
                disconnected_pins(ui, cx, devices);
            }
        }
    });
}

/// Pinned outputs that aren't connected stay in the cycle order; they can be unpinned here.
fn disconnected_pins(ui: &mut Ui, cx: &mut MixerCtx, connected: &[crate::audio::DeviceInfo]) {
    let missing: Vec<_> = cx
        .settings
        .pinned_devices
        .iter()
        .filter(|pin| !connected.iter().any(|d| d.id.eq_ignore_ascii_case(&pin.id)))
        .cloned()
        .collect();
    let look = cx.look;
    for pin in missing {
        ui.push_id(("pinned-offline", &pin.id), |ui| {
            let scrim = Scrim::begin(ui, &look.p);
            let row = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let unpin = widgets::scroll_on_focus(controls::small_button(ui, "Unpin"));
                widgets::set_name(ui, &unpin, &format!("Unpin {}", pin.name));
                if unpin.clicked() {
                    cx.settings.pinned_devices.retain(|p| p.id != pin.id);
                }
                if let Some(index) = cx.settings.pinned_devices.iter().position(|p| p.id == pin.id) {
                    let len = cx.settings.pinned_devices.len();
                    let names = (format!("Cycle {} earlier", pin.name), format!("Cycle {} later", pin.name));
                    let delta = order_buttons(ui, index, len, ("Earlier", "Later"), (&names.0, &names.1), true);
                    crate::audio::preferences::move_item(&mut cx.settings.pinned_devices, index, delta);
                }
                let text = format!("{} · pinned, not connected", pin.name);
                let label = ui
                    .add(egui::Label::new(RichText::new(&text).color(look.p.text_muted)).truncate())
                    .on_hover_text(text);
                // The layout takes all the height that is left; back only what it shows.
                label.rect.union(unpin.rect)
            });
            scrim.end(ui, look, row.inner);
        });
    }
}

fn apps_section(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx) {
    let look = cx.look;
    let mut idle_matches = 0;
    let visible: Vec<AppEntry> = crate::audio::preferences::rows_with_pins(&cx.snap.apps, &cx.settings.pinned_apps)
        .into_iter()
        .filter(|a| matches_filter(st.display_name(a), &st.filter))
        .filter(|a| {
            let visible = cx.settings.pinned_apps.iter().any(|p| p.key == a.key)
                || show_with_idle_filter(&a.key, a.activity, cx.settings.show_inactive_apps);
            idle_matches += usize::from(!visible);
            visible
        })
        .collect();

    let search_id = ui.make_persistent_id("apps-filter");
    let restore_key = search_id.with("restore-after-reveal");
    let restore_after_draw = ui.ctx().data(|d| d.get_temp::<egui::Id>(restore_key)).filter(|&button_id| {
        let may_restore = ui.memory(|mem| mem.focused().is_none_or(|id| id == button_id));
        let activation_released = !ui.input(|i| i.key_down(Key::Enter) || i.key_down(Key::Space));
        if !may_restore || activation_released {
            ui.ctx().data_mut(|d| d.remove::<egui::Id>(restore_key));
        }
        may_restore && activation_released
    });
    let scrim = Scrim::begin(ui, &look.p);
    let header = ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.label(RichText::new("Apps").font(semibold(15.0)));
        ui.label(RichText::new(format!("{}", visible.len())).small().color(look.p.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, look, Symbol::ArrowClockwise, "Refresh audio devices and apps", None).clicked() {
                cx.icons.retry_failed();
                cx.audio.send(Command::Refresh);
            }
            if !st.filter.is_empty() && icon_button(ui, look, Symbol::XMark, "Clear app filter", None).clicked() {
                st.filter.clear();
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut st.filter)
                    .id(search_id)
                    .hint_text("Filter apps")
                    .desired_width(ui.available_width().min(152.0)),
            );
            // Pending repeats can share the release frame; draw the editor first
            // so that it never interprets those events as filter input.
            if restore_after_draw
                .is_some_and(|button_id| ui.memory(|mem| mem.focused().is_none_or(|id| id == button_id)))
                || ui.input(|i| i.modifiers.command && i.key_pressed(Key::F))
            {
                search.request_focus();
            }
            if search.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                st.filter.clear();
            }

            widgets::set_name(ui, &search, "Filter apps");
            search.on_hover_text("Ctrl+F");
            let (mag_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            widgets::paint_symbol(ui.painter(), mag_rect, Symbol::MagnifyingGlass, look.p.text_muted);
        });
    });
    scrim.end(ui, look, header.response.rect);
    ui.add_space(4.0);

    if visible.is_empty() {
        // The header already describes audio startup/recovery; an empty snapshot
        // must not imply that there were no matching applications.
        if cx.snap.status != ServiceStatus::Ok {
            return;
        }
        ui.add_space(24.0);
        let scrim = Scrim::begin(ui, &look.p);
        let group = ui.vertical_centered(|ui| {
            let searching = !st.filter.trim().is_empty();
            let reveal_idle = searching && idle_matches > 0;
            let text = if reveal_idle {
                if idle_matches == 1 {
                    "1 idle app matches.".into()
                } else {
                    format!("{idle_matches} idle apps match.")
                }
            } else if searching {
                format!("No apps match “{}”.", st.filter.trim())
            } else {
                "No active apps.\nApps appear here when they play sound.".into()
            };
            ui.label(RichText::new(text).color(look.p.text_muted));
            if reveal_idle {
                let button = controls::button(ui, "Show idle apps");
                if button.clicked() {
                    cx.settings.show_inactive_apps = true;
                    // The button disappears. Wait out held activation keys before
                    // focusing an editor that would otherwise receive their repeats.
                    if ui.input(|i| i.key_down(Key::Enter) || i.key_down(Key::Space)) {
                        ui.memory_mut(|mem| mem.surrender_focus(button.id));
                        ui.ctx().data_mut(|d| d.insert_temp(restore_key, button.id));
                    } else {
                        ui.memory_mut(|mem| mem.request_focus(search_id));
                    }
                }
            }
        });
        scrim.end(ui, look, group.response.rect);
        return;
    }

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for app in &visible {
            app_row(ui, st, cx, app);
        }
    });
}

fn placeholder_row(ui: &mut Ui, st: &MixerState, cx: &mut MixerCtx, app: &AppEntry) {
    let look = cx.look;
    let name = st.display_name(app).to_owned();
    ui.push_id((&app.key, "offline"), |ui| {
        let card_resp = card(look).show(ui, |ui| {
            // Fill the row, so long names truncate instead of widening the card.
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let px = (look.m.icon * ui.ctx().pixels_per_point()).ceil() as u32;
                cx.icons.request(app, px);
                ui.scope(|ui| {
                    ui.multiply_opacity(0.45);
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(look.m.icon), Sense::hover());
                    if let Some(tex) = st.texture(&(app.key.clone(), px)) {
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::from_gray(128),
                        );
                    } else {
                        let sym = (app.key == AppKey::System).then_some(Symbol::SystemSounds);
                        fallback_tile(ui, rect, &name, look, sym);
                    }
                });
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&name).font(semibold(14.0)).color(look.p.text_muted)).truncate(),
                    );
                    ui.label(RichText::new("Not running").small().color(look.p.text_muted));
                });
            });
            ui.add_enabled_ui(false, |ui| {
                ui.horizontal(|ui| {
                    icon_button(ui, look, Symbol::SpeakerSlash, &format!("{name} mute unavailable"), None);
                    widgets::unavailable_slider(ui, look, &format!("{name} volume unavailable, not running"));
                });
            });
            ui.horizontal_wrapped(|ui| {
                let unpin = widgets::scroll_on_focus(controls::button(ui, "Unpin"));
                // The visible text is short so the row fits; the accessible name says which app.
                widgets::set_name(ui, &unpin, &format!("Unpin {name}"));
                if unpin
                    .on_hover_text("Moved or uninstalled? Unpin this row, then pin the app again when it plays.")
                    .clicked()
                {
                    cx.settings.pinned_apps.retain(|p| p.key != app.key);
                }
            });
        });
        widgets::card_highlight(ui, look, card_resp.response.rect);
        ui.add_space(4.0);
    });
}

fn app_row(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx, app: &AppEntry) {
    if app.session_count == 0 {
        placeholder_row(ui, st, cx, app);
        return;
    }
    let look = cx.look;
    let p = &look.p;
    let m = &look.m;
    let name = st.display_name(app).to_string();
    let expanded = st.expanded.contains(&app.key);
    let bg = ui.painter().add(Shape::Noop);

    let block = ui.vertical(|ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.set_min_height(m.row_height - 8.0);
            ui.add_space(4.0);
            let px = (m.icon * ui.ctx().pixels_per_point()).ceil() as u32;
            cx.icons.request(app, px);
            let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(m.icon), Sense::hover());
            match st.texture(&(app.key.clone(), px)) {
                Some(tex) => {
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    let tint = if app.muted {
                        Color32::from_white_alpha(150)
                    } else if app.activity == Activity::Playing {
                        Color32::WHITE
                    } else {
                        Color32::from_white_alpha(185)
                    };
                    ui.painter().image(tex.id(), icon_rect, uv, tint);
                }
                _ => {
                    let sym = (app.key == AppKey::System).then_some(Symbol::SystemSounds);
                    fallback_tile(ui, icon_rect, &name, look, sym);
                }
            }

            let pinned = cx.settings.pinned_apps.iter().any(|pin| pin.key == app.key);
            let soloed = cx.snap.solo.as_ref() == Some(&app.key);
            // The Solo button takes its room from the name, so the slider keeps its width.
            let (name_min, solo_room) =
                if pinned || soloed { (52.0, m.button + ui.spacing().item_spacing.x) } else { (84.0, 0.0) };
            let name_w = (ui.available_width() * 0.34 - solo_room).clamp(name_min, 210.0);
            let (nrect, nresp) = ui.allocate_exact_size(vec2(name_w, m.row_height - 10.0), Sense::click());
            let show_chev = nresp.hovered() || nresp.has_focus() || expanded;
            let chev_room = if show_chev { 14.0 } else { 4.0 };
            let mut job = LayoutJob::simple_singleline(name.clone(), semibold(14.0), p.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width((name_w - chev_room).max(20.0));
            let galley = ui.painter().layout_job(job);

            let (a11y_status, status_color) = if app.muted {
                ("Muted", p.danger_text)
            } else if app.activity == Activity::Playing {
                ("Playing", p.playing_text)
            } else {
                ("Idle", p.text_muted)
            };
            let mut parts: Vec<String> = Vec::new();
            if app.muted {
                parts.push("Muted".into());
            } else if app.activity == Activity::Playing {
                parts.push("Playing".into());
            }
            let reduction = match &cx.snap.solo {
                Some(solo) if *solo == app.key => Some("Solo"),
                Some(_) if app.key != AppKey::System => Some("Lowered by Solo"),
                _ if cx.snap.background_lowered.contains(&app.key) => Some("Lowered"),
                _ if cx.snap.mic_ducking && cx.settings.mic_ducking.targets.contains(&app.key) => Some("Lowered"),
                _ => None,
            };
            if let Some(r) = reduction {
                parts.push(r.into());
            } else if app.session_count > 1 && parts.len() < 2 {
                parts.push(format!("{} streams", app.session_count));
            }

            let compact = m.row_height < 46.0;
            let name_y =
                if compact || parts.is_empty() { nrect.center().y - galley.size().y / 2.0 } else { nrect.top() + 3.0 };
            let title_width = galley.size().x;
            ui.painter().galley(pos2(nrect.left() + 2.0, name_y), galley, p.text);
            if show_chev {
                let chev_x = (nrect.left() + 4.0 + title_width + 5.0).min(nrect.right() - 6.0);
                let chev_rect = Rect::from_center_size(pos2(chev_x, name_y + 8.5), Vec2::splat(9.0));
                let sym = if expanded { Symbol::ChevronDown } else { Symbol::ChevronRight };
                widgets::paint_symbol(ui.painter(), chev_rect, sym, p.text_muted);
            }
            if !compact && !parts.is_empty() {
                let sy = nrect.top() + 23.0;
                let mut x = nrect.left() + 2.0;
                if app.activity == Activity::Playing && !app.muted {
                    ui.painter().circle_filled(pos2(x + 3.0, sy + 7.5), 3.0, p.playing);
                    x += 10.0;
                }
                let text = parts.join(" · ");
                let mut sjob = LayoutJob::simple_singleline(text, FontId::proportional(12.0), status_color);
                sjob.wrap = egui::text::TextWrapping::truncate_at_width((nrect.right() - x - 2.0).max(16.0));
                let sgalley = ui.painter().layout_job(sjob);
                ui.painter().galley(pos2(x, sy), sgalley, status_color);
            }
            let details_word = if expanded { "Hide details" } else { "Show details" };
            widgets::focus_ring(ui, nrect, &nresp, p, look.m.radius_inner);
            let a11y = format!("{name}, {a11y_status}. {details_word}");
            nresp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &a11y));
            let nresp = nresp.on_hover_text(format!("{name}: {a11y_status}"));
            if nresp.clicked() {
                if expanded {
                    st.expanded.remove(&app.key);
                } else {
                    st.expanded.insert(app.key.clone());
                }
            }

            let target = Target::Volume(Ctl::App(app.key.clone()));
            let mut v = st.value(&target, app.volume);
            if pinned || soloed {
                let label = if soloed { format!("End solo for {name}") } else { format!("Solo {name}") };
                if icon_button(ui, look, Symbol::Headphones { filled: soloed }, &label, soloed.then_some(p.accent_ink))
                    .clicked()
                {
                    cx.audio.send(Command::ToggleSolo { key: app.key.clone() });
                }
            }
            let mute_label = format!("{} {name}", if app.muted { "Unmute" } else { "Mute" });
            let emphasis = app.muted.then_some(p.danger);
            if icon_button(ui, look, Symbol::volume(v, app.muted), &mute_label, emphasis).clicked() {
                cx.audio.send(Command::SetAppMute { key: app.key.clone(), muted: !app.muted });
            }
            let width = ui.available_width() - 42.0 - ui.spacing().item_spacing.x - 4.0;
            let meter = cx.settings.show_meters.then(|| cx.meters.apps.get(&app.key).copied().unwrap_or(0.0));
            let a11y = format!("{name} volume");
            let response = Slider { muted: app.muted, meter, ..Slider::volume(&mut v, &a11y, width) }
                .for_target(&target)
                .wheel_percent(cx.settings.wheel_step)
                .show(ui, p);
            if response.changed() {
                st.hold(target.clone(), v);
                cx.audio.send(Command::SetAppVolume { key: app.key.clone(), volume: v });
            } else if response.holding {
                st.hold(target, v);
            }
            percent_label(ui, look, &format!("{}%", to_percent(v)), app.muted);
        });

        let mut coll = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            ui.make_persistent_id(("app-details", &app.key)),
            expanded,
        );
        coll.set_open(expanded);
        coll.show_body_unindented(ui, |ui| {
            let sub = egui::Frame::NONE
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(look.m.radius_inner))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    details(ui, st, cx, app, &name);
                });
            widgets::card_highlight(ui, look, sub.response.rect);
        });
        ui.add_space(4.0);
    });

    let rect = block.response.rect;
    let hovered = ui.rect_contains_pointer(rect);
    let hover_t = ui.ctx().animate_bool(ui.make_persistent_id(("row-hover", &app.key)), hovered || expanded);
    let radius = CornerRadius::same(look.m.radius_inner);
    let hover = (hover_t > 0.005).then(|| {
        Shape::rect_filled(rect, radius, p.surface_hover.gamma_multiply(hover_t * if expanded { 0.75 } else { 1.0 }))
    });
    if p.scrim != Color32::TRANSPARENT {
        let mut shapes = vec![Shape::rect_filled(rect, radius, p.scrim)];
        shapes.extend(hover);
        ui.painter().set(bg, Shape::Vec(shapes));
    } else if let Some(hover) = hover {
        ui.painter().set(bg, hover);
    }
}

fn details(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx, app: &AppEntry, name: &str) {
    let look = cx.look;
    let p = &look.p;
    let indent = 0.0;
    if let Some(pin) = crate::audio::preferences::PinnedApp::from_app(app) {
        let mut pinned = cx.settings.pinned_apps.iter().any(|p| p.key == pin.key);
        if widgets::scroll_on_focus(ui.checkbox(&mut pinned, format!("Pin {name}"))).changed() {
            if pinned {
                cx.settings.pinned_apps.push(pin);
            } else {
                cx.settings.pinned_apps.retain(|p| p.key != pin.key);
            }
        }
    }
    if let Some(key) = crate::audio::preferences::normalized_key(&app.key) {
        rename_row(ui, st, cx, app, &key, indent);
        if let Some(index) = cx.settings.pinned_apps.iter().position(|pin| pin.key == key) {
            let len = cx.settings.pinned_apps.len();
            let mut delta = 0;
            ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.label(RichText::new("Order").color(p.text_muted));
                let names = (format!("Move {name} up"), format!("Move {name} down"));
                delta = order_buttons(ui, index, len, ("Move up", "Move down"), (&names.0, &names.1), false);
            });
            crate::audio::preferences::move_item(&mut cx.settings.pinned_apps, index, delta);
        }
    }
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.label(RichText::new("Balance").color(p.text_muted));
        match app.balance {
            BalanceState::Uniform(balance) => {
                ui.label(RichText::new("L").small().color(p.text_muted));
                let target = Target::Balance(Ctl::App(app.key.clone()));
                let mut b = st.value(&target, balance);
                let width = (ui.available_width() - 70.0).min(220.0);
                let a11y = format!("{name} balance");
                let response = Slider { muted: app.muted, ..Slider::balance(&mut b, &a11y, width) }
                    .for_target(&target)
                    .show(ui, p);
                if response.changed() || response.reset {
                    st.hold(target.clone(), b);
                    cx.audio.send(Command::SetAppBalance { key: app.key.clone(), balance: b });
                } else if response.holding {
                    st.hold(target, b);
                }
                ui.label(RichText::new("R").small().color(p.text_muted));
            }
            BalanceState::Mixed => {
                ui.label(RichText::new("Differs between streams").small().color(p.text_muted))
                    .on_hover_text("Resets all streams to center.");
                if widgets::scroll_on_focus(controls::small_button(ui, "Center all")).clicked() {
                    cx.audio.send(Command::SetAppBalance { key: app.key.clone(), balance: 0.0 });
                }
            }
            BalanceState::Unavailable => {
                ui.label(RichText::new("Not available for this app").small().color(p.text_muted));
            }
        }
    });
    if app.key != AppKey::System {
        output_choice(ui, st, cx, app, name, indent);
    }
    if cx.settings.pinned_apps.iter().any(|pin| pin.key == app.key) {
        focus_rule(ui, cx, app, name, indent);
    }
    if app.streams.len() > 1 {
        streams(ui, st, cx, app, name, indent);
    }
    let source = match (&app.key, &app.exe_path) {
        (AppKey::System, _) => "Windows system sounds".to_string(),
        (AppKey::Package(aumid), _) => format!("Packaged app · {aumid}"),
        (_, Some(path)) => path.display().to_string(),
        (AppKey::Pid(pid), None) => format!("Process {pid} (path unavailable)"),
        _ => String::new(),
    };
    ui.horizontal(|ui| {
        ui.add_space(indent);
        let mut job = LayoutJob::simple_singleline(source.clone(), FontId::proportional(11.5), p.text_muted);
        job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width() - 8.0);
        ui.label(job).on_hover_text(source);
    });
}

/// "Lower while in the background" for a pinned app (opt-in).
fn focus_rule(ui: &mut Ui, cx: &mut MixerCtx, app: &AppEntry, name: &str, indent: f32) {
    let rules = &mut cx.settings.focus_rules;
    let index = rules.iter().position(|r| r.key == app.key);
    let mut on = index.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.add_space(indent);
        let toggle = widgets::scroll_on_focus(ui.checkbox(&mut on, "Lower in background"));
        widgets::set_name(ui, &toggle, &format!("Lower {name} while another app is in front"));
        let toggled = toggle.on_hover_text("Restores volume when this app returns to the front.").changed();
        if toggled && on {
            rules.push(crate::settings::FocusRule {
                key: app.key.clone(),
                name: name.to_owned(),
                keep_percent: 30,
                mute: false,
            });
        } else if toggled {
            rules.retain(|r| r.key != app.key);
        }
        if let Some(rule) = rules.iter_mut().find(|r| r.key == app.key) {
            let keep =
                ui.add_enabled(!rule.mute, egui::DragValue::new(&mut rule.keep_percent).range(0..=90).suffix("%"));
            widgets::set_name(ui, &keep, &format!("{name} keeps this percent of its volume in the background"));
            widgets::scroll_on_focus(keep);
            let mute = widgets::scroll_on_focus(ui.checkbox(&mut rule.mute, "Mute"));
            widgets::set_name(ui, &mute, &format!("Mute {name} in the background"));
        }
    });
}

/// How long a device choice shows as "Applying…" before the snapshot is trusted again.
const ROUTING_PENDING: Duration = Duration::from_secs(3);

/// What the output-device status line says for an app.
fn route_status(app: &AppEntry, snap: &AudioSnapshot, name: &str) -> String {
    let device_name = |id: &str| snap.outputs.iter().find(|d| d.id.eq_ignore_ascii_case(id)).map(|d| d.name.as_str());
    match &app.route {
        _ if !snap.can_route_apps => "Choosing a device per app isn't supported on this version of Windows.".into(),
        Route::SystemDefault => "Follows the system default output.".into(),
        Route::Unknown => format!("Unavailable. {name} may be running as administrator."),
        Route::Device(id) => match device_name(id) {
            None => "Set to a device that isn't connected; Windows uses the default until it returns.".into(),
            Some(device) if app.streams.iter().any(|s| s.device_id.eq_ignore_ascii_case(id)) => {
                format!("Plays on {device}.")
            }
            Some(device) => {
                format!("Set to {device}. Some apps switch only when they restart playback.")
            }
        },
    }
}

/// The output device an app uses, chosen per app (Windows remembers it for the app).
fn output_choice(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx, app: &AppEntry, name: &str, indent: f32) {
    let look = cx.look;
    let p = &look.p;
    let now = Instant::now();
    let snapshot_route = match &app.route {
        Route::Device(id) => Some(id.clone()),
        _ => None,
    };
    // Device IDs may come back in another letter case.
    let same = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    };
    let pending = st
        .routing
        .get(&app.key)
        .filter(|(want, at)| now - *at < ROUTING_PENDING && !same(want, &snapshot_route))
        .cloned();
    let shown = pending.as_ref().map_or(snapshot_route.clone(), |(want, _)| want.clone());
    if pending.is_none() {
        st.routing.remove(&app.key);
    } else {
        ui.ctx().request_repaint_after(ROUTING_PENDING);
    }
    let label = |id: &Option<String>| match id {
        None => "System default".to_owned(),
        Some(id) => cx
            .snap
            .outputs
            .iter()
            .find(|d| d.id.eq_ignore_ascii_case(id))
            .map_or_else(|| "Disconnected device".to_owned(), |d| crate::audio::device_label(d, &cx.snap.outputs)),
    };
    let mut choice = None;
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.label(RichText::new("Output").color(p.text_muted));
        ui.add_enabled_ui(cx.snap.can_route_apps && app.route != Route::Unknown, |ui| {
            let items: Vec<_> = std::iter::once(None)
                .chain(cx.snap.outputs.iter().map(|d| Some(d.id.clone())))
                .map(|option| widgets::PickerItem {
                    label: label(&option),
                    selected: same(&option, &shown),
                    value: option,
                })
                .collect();
            let (response, picked) = widgets::picker(
                ui,
                look,
                egui::Id::new(("app-output", &app.key)),
                &format!("{name} output device"),
                (ui.available_width() - 8.0).clamp(80.0, 240.0),
                RichText::new(label(&shown)),
                &items,
            );
            choice = picked.filter(|option| !same(option, &shown));
            response.on_hover_text("Saved per app across restarts.");
        });
    });
    if let Some(device) = choice {
        st.routing.insert(app.key.clone(), (device.clone(), now));
        cx.audio.send(Command::SetAppOutput { key: app.key.clone(), device });
    }
    if pending.is_some() || !cx.snap.can_route_apps || !matches!(app.route, Route::SystemDefault) {
        let status = if pending.is_some() { "Applying…".to_owned() } else { route_status(app, cx.snap, name) };
        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.add(egui::Label::new(RichText::new(status).small().color(p.text_muted)).wrap());
        });
    }
}

/// Two small buttons that move a list item; returns -1 (earlier), 1 (later) or 0.
/// The ends of the list have their button disabled. `right_to_left` is for rows
/// laid out right to left, where the buttons are added in reverse so they still
/// read Earlier, Later.
fn order_buttons(
    ui: &mut Ui,
    index: usize,
    len: usize,
    texts: (&str, &str),
    names: (&str, &str),
    right_to_left: bool,
) -> isize {
    let mut delta = 0;
    let mut add = |ui: &mut Ui, enabled: bool, text: &str, name: &str, step: isize| {
        let button = controls::add_button(ui, enabled, egui::Button::new(text).small());
        widgets::set_name(ui, &button, name);
        if widgets::scroll_on_focus(button).clicked() {
            delta = step;
        }
    };
    let (earlier, later) = ((index > 0, texts.0, names.0, -1), (index + 1 < len, texts.1, names.1, 1));
    for (enabled, text, name, step) in if right_to_left { [later, earlier] } else { [earlier, later] } {
        add(ui, enabled, text, name, step);
    }
    delta
}

/// A name of the user's own for an app. It is applied when the field loses focus
/// (Enter, or clicking elsewhere); an empty field, or Reset, goes back to the
/// name Windows reports.
fn rename_row(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx, app: &AppEntry, key: &AppKey, indent: f32) {
    let p = &cx.look.p;
    let original = st.default_name(app).to_owned();
    let current = crate::audio::preferences::custom_name(&cx.settings.app_names, key).map(str::to_owned);
    let draft = st.rename.entry(key.clone()).or_insert_with(|| current.clone().unwrap_or_default());
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.label(RichText::new("Name").color(p.text_muted));
        let width = (ui.available_width() - 90.0).clamp(80.0, 200.0);
        let field = ui.add(egui::TextEdit::singleline(draft).hint_text(&original).desired_width(width).char_limit(60));
        widgets::set_name(ui, &field, &format!("Display name for {original}"));
        let field = widgets::scroll_on_focus(field);
        if field.lost_focus() && crate::audio::preferences::set_custom_name(&mut cx.settings.app_names, key, draft) {
            *draft = crate::audio::preferences::custom_name(&cx.settings.app_names, key).unwrap_or_default().to_owned();
        }
        let reset = controls::add_button(ui, current.is_some(), egui::Button::new("Reset").small());
        widgets::set_name(ui, &reset, &format!("Reset the name of {original}"));
        if widgets::scroll_on_focus(reset).clicked() {
            crate::audio::preferences::set_custom_name(&mut cx.settings.app_names, key, "");
            draft.clear();
        }
    });
}

/// Per-session controls, for apps whose streams need different levels.
fn streams(ui: &mut Ui, st: &mut MixerState, cx: &mut MixerCtx, app: &AppEntry, name: &str, indent: f32) {
    let look = cx.look;
    let p = &look.p;
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.label(RichText::new("Streams").color(p.text_muted));
    });
    for (i, stream) in app.streams.iter().enumerate() {
        let n = i + 1;
        let activity = if stream.activity == Activity::Playing { "playing" } else { "idle" };
        ui.push_id(("stream", &stream.id), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.label(RichText::new(format!("{n}")).small().color(p.text_muted))
                    .on_hover_text(format!("Stream {n} (PID {}), {activity}", stream.pid));
                let mute = format!("{} {name} stream {n}", if stream.muted { "Unmute" } else { "Mute" });
                let target = Target::Volume(Ctl::Stream(stream.id.clone()));
                let mut v = st.value(&target, stream.volume);
                if icon_button(ui, look, Symbol::volume(v, stream.muted), &mute, stream.muted.then_some(p.danger))
                    .clicked()
                {
                    cx.audio.send(Command::SetStreamMute { id: stream.id.clone(), muted: !stream.muted });
                }
                let width = ui.available_width() - 42.0 - ui.spacing().item_spacing.x - 4.0;
                let a11y = format!("{name} stream {n} volume");
                let response = Slider { muted: stream.muted, ..Slider::volume(&mut v, &a11y, width) }
                    .for_target(&target)
                    .wheel_percent(cx.settings.wheel_step)
                    .show(ui, p);
                if response.changed() {
                    st.hold(target.clone(), v);
                    cx.audio.send(Command::SetStreamVolume { id: stream.id.clone(), volume: v });
                } else if response.holding {
                    st.hold(target, v);
                }
                percent_label(ui, look, &format!("{}%", to_percent(v)), stream.muted);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(shade: u8) -> egui::ColorImage {
        egui::ColorImage::new([2, 2], vec![Color32::from_gray(shade); 4])
    }

    fn icon(image: Option<egui::ColorImage>) -> IconResult {
        IconResult { image, display_name: None }
    }

    #[test]
    fn cache_prunes_old_pixel_sizes_and_failed_lookups_of_apps_that_left() {
        let ctx = egui::Context::default();
        let (a, b, c) = (AppKey::Exe("a.exe".into()), AppKey::Exe("b.exe".into()), AppKey::Exe("c.exe".into()));
        let mut state = MixerState::default();
        state.ingest_icons(
            &ctx,
            vec![((a.clone(), 28), icon(None)), ((a.clone(), 42), icon(None)), ((b.clone(), 42), icon(None))],
        );
        state.ingest_icons(&ctx, vec![((c.clone(), 42), icon(Some(image(9))))]);
        state.names.insert(b.clone(), "B".into());
        state.names.insert(c.clone(), "C".into());
        state.prune_cache(&HashSet::from([a.clone()]), 42);
        assert_eq!(
            state.cached_icon_keys(),
            HashSet::from([(a, 42), (c.clone(), 42)]),
            "b's failed lookup goes; c's icon stays for a relaunch"
        );
        assert!(!state.names.contains_key(&b));
        assert!(state.names.contains_key(&c));
    }

    #[test]
    fn the_output_status_says_what_windows_actually_does() {
        let device =
            |id: &str, name: &str| crate::audio::DeviceInfo { id: id.into(), name: name.into(), is_default: false };
        let stream = |device_id: &str| crate::audio::StreamEntry {
            id: "s".into(),
            pid: 1,
            device_id: device_id.into(),
            volume: 1.0,
            muted: false,
            activity: Activity::Playing,
        };
        let mut snap = AudioSnapshot {
            outputs: vec![device("hp", "Headphones"), device("tv", "TV")].into(),
            ..Default::default()
        };
        let mut app = crate::audio::preferences::PinnedApp {
            key: AppKey::Exe("a.exe".into()),
            name: "A".into(),
            exe_path: None,
            aumid: None,
        }
        .placeholder();
        app.streams = vec![stream("hp")];
        assert!(route_status(&app, &snap, "A").contains("isn't supported"));
        snap.can_route_apps = true;
        assert_eq!(route_status(&app, &snap, "A"), "Follows the system default output.");
        app.route = Route::Device("tv".into());
        assert!(route_status(&app, &snap, "A").contains("switch only when they restart"), "not moved yet");
        app.streams = vec![stream("tv")];
        assert_eq!(route_status(&app, &snap, "A"), "Plays on TV.");
        app.route = Route::Device("gone".into());
        assert!(route_status(&app, &snap, "A").contains("isn't connected"));
        app.route = Route::Unknown;
        assert!(route_status(&app, &snap, "A").contains("administrator"));
    }

    #[test]
    fn identical_icons_are_not_uploaded_again_but_changed_ones_are() {
        let ctx = egui::Context::default();
        let key = (AppKey::Exe("a.exe".into()), 28);
        let mut state = MixerState::default();
        state.ingest_icons(&ctx, vec![(key.clone(), icon(Some(image(10))))]);
        let first = state.texture(&key).expect("uploaded").id();
        state.ingest_icons(&ctx, vec![(key.clone(), icon(Some(image(10))))]);
        assert_eq!(state.texture(&key).unwrap().id(), first, "a relaunch with the same icon reuses the texture");
        state.ingest_icons(&ctx, vec![(key.clone(), icon(Some(image(200))))]);
        assert_ne!(state.texture(&key).unwrap().id(), first, "an updated executable's icon replaces it");
        state.ingest_icons(&ctx, vec![(key.clone(), icon(None))]);
        assert!(state.texture(&key).is_none(), "a failed lookup is shown as the fallback tile");
    }

    #[test]
    fn only_the_most_recent_icons_of_apps_that_left_are_kept() {
        let ctx = egui::Context::default();
        let mut state = MixerState::default();
        let keys: Vec<_> = (0..RECENT_ICONS + 8).map(|i| AppKey::Exe(format!("app{i}.exe"))).collect();
        for key in &keys {
            state.ingest_icons(&ctx, vec![((key.clone(), 28), icon(Some(image(1))))]);
            state.prune_cache(&HashSet::from([key.clone()]), 28);
            std::thread::sleep(Duration::from_millis(1));
        }
        state.prune_cache(&HashSet::new(), 28);
        assert_eq!(state.textures.len(), RECENT_ICONS);
        assert!(state.texture(&(keys.last().unwrap().clone(), 28)).is_some(), "the latest is kept");
        assert!(state.texture(&(keys[0].clone(), 28)).is_none(), "the oldest is evicted");
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use crate::audio::preferences::PinnedApp;
    use crate::audio::{DeviceInfo, DeviceState, EndpointState};
    use crate::settings::{Density, MIN_WIDTH};
    use crate::ui::test_support::{Frame, Harness, is_interactive, past_right_edge, unnamed};

    #[derive(Clone, Debug)]
    enum Painted {
        Fill(Rect, Color32),
        Text(Rect, String),
    }

    fn flatten(shape: &Shape, clip: Rect, out: &mut Vec<Painted>) {
        match shape {
            Shape::Vec(list) => {
                for s in list {
                    flatten(s, clip, out);
                }
            }
            Shape::Rect(r) if r.fill != Color32::TRANSPARENT && clip.intersects(r.rect) => {
                out.push(Painted::Fill(r.rect.intersect(clip), r.fill));
            }
            Shape::Text(t) if !t.galley.text().is_empty() => {
                let rect = t.visual_bounding_rect();
                if clip.intersects(rect) {
                    out.push(Painted::Text(rect.intersect(clip), t.galley.text().to_owned()));
                }
            }
            _ => {}
        }
    }

    fn paint_frame(
        harness: &Harness,
        width: f32,
        height: f32,
        events: Vec<egui::Event>,
        mut ui_fn: impl FnMut(&mut Ui),
    ) -> Vec<Painted> {
        let mut painted = Vec::new();
        for pass in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
                time: Some(pass as f64 * 0.02),
                events: events.clone(),
                ..Default::default()
            };
            let output = harness.ctx.run_ui(input, |ui| ui_fn(ui));
            if pass == 5 {
                for clipped in &output.shapes {
                    flatten(&clipped.shape, clipped.clip_rect, &mut painted);
                }
            }
            output.drop_without_applying_deltas();
        }
        painted
    }

    fn guard_violations(p: &crate::ui::theme::Palette, painted: &[Painted]) -> Vec<String> {
        let allowed = [p.card, p.scrim, p.dock, p.surface_strong];
        let mut backing = Vec::new();
        let mut violations = Vec::new();
        for item in painted {
            match item {
                Painted::Fill(rect, fill) if allowed.contains(fill) => backing.push(*rect),
                Painted::Text(rect, text) => {
                    let covered = backing.iter().any(|b| {
                        rect.min.x >= b.min.x - 1.0
                            && rect.max.x <= b.max.x + 1.0
                            && rect.min.y >= b.min.y - 1.0
                            && rect.max.y <= b.max.y + 1.0
                    });
                    if !covered {
                        violations.push(format!(
                            "{text:?} at ({:.1},{:.1})-({:.1},{:.1})",
                            rect.min.x, rect.min.y, rect.max.x, rect.max.y
                        ));
                    }
                }
                _ => {}
            }
        }
        violations
    }

    fn melted_harness(density: Density, dark: bool) -> Harness {
        melted_surface_harness(density, dark, true)
    }

    fn melted_surface_harness(density: Density, dark: bool, glass: bool) -> Harness {
        let mut h = Harness::new(density);
        h.look.p = crate::ui::theme::styled_palette(
            crate::settings::Style::LiquidGlass,
            dark,
            glass,
            crate::settings::Accent::Violet,
            false,
        );
        crate::ui::theme::apply(&h.ctx, &h.look.p, &h.look.m, false);
        h
    }

    fn paint_devices(
        h: &Harness,
        width: f32,
        height: f32,
        snap: &AudioSnapshot,
        settings: &mut Settings,
    ) -> Vec<Painted> {
        let look = h.look;
        let audio = AudioHandle::detached();
        let meters = Meters::default();
        let mut state = MixerState::default();
        let mut icons = IconService::detached();
        paint_frame(h, width, height, Vec::new(), |ui| {
            let mut cx = MixerCtx {
                audio: &audio,
                snap,
                meters: &meters,
                look: &look,
                settings: &mut *settings,
                icons: &mut icons,
            };
            show_devices(ui, &mut state, &mut cx);
        })
    }

    fn paint_profiles(h: &Harness, width: f32, height: f32, settings: &mut Settings) -> Vec<Painted> {
        let look = h.look;
        let audio = AudioHandle::detached();
        let snapshot = AudioSnapshot::default();
        let mut editor = crate::ui::presets::PresetEditor::default();
        let mut errors = Vec::new();
        paint_frame(h, width, height, Vec::new(), |ui| {
            crate::ui::presets::show(ui, &look, &mut editor, settings, &snapshot, &audio, &mut errors);
        })
    }

    fn paint_settings(h: &Harness, width: f32, height: f32, settings: &mut Settings) -> Vec<Painted> {
        let look = h.look;
        let audio = AudioHandle::detached();
        let mut icons = IconService::detached();
        let mut editor = crate::ui::hotkey_editor::HotkeyEditor::default();
        let mut login = crate::platform::startup::LoginState::Disabled;
        let mut confirm = false;
        let mut transfer = crate::ui::settings_view::TransferUi::default();
        let mut errors = Vec::new();
        let path = std::path::PathBuf::from(r"C:\settings.json");
        paint_frame(h, width, height, Vec::new(), |ui| {
            let mut cx = crate::ui::settings_view::SettingsCtx {
                look: &look,
                settings: &mut *settings,
                login: &mut login,
                glass: crate::ui::GlassStatus::Active,
                support: crate::platform::backdrop::Support::Full,
                software_renderer: false,
                can_switch_default: true,
                can_route_apps: true,
                confirm_route_reset: &mut confirm,
                transfer: &mut transfer,
                audio: &audio,
                icons: &mut icons,
                settings_path: &path,
                hotkeys: None,
                hotkey_editor: &mut editor,
                errors: &mut errors,
            };
            crate::ui::settings_view::show(ui, &mut cx);
        })
    }

    #[test]
    fn solid_melted_text_shapes_sit_on_an_earlier_backing_fill() {
        let mut violations = Vec::new();
        for dark in [true, false] {
            let theme_name = if dark { "dark" } else { "light" };
            let density = Density::Comfortable;
            let (width, height) = (448.0, 640.0);

            // Mixer with apps present, one hovered, one expanded and one offline pin.
            {
                let h = melted_surface_harness(density, dark, false);
                let look = h.look;
                let audio = AudioHandle::detached();
                let meters = Meters::default();
                let mut snap = snapshot();
                snap.apps = vec![
                    app(AppKey::System, "System sounds"),
                    app(AppKey::Exe(r"c:\apps\player.exe".into()), "Media Player"),
                    app(AppKey::Exe(r"c:\apps\chat.exe".into()), "Chat"),
                ];
                let mut settings = Settings::default();
                settings.pinned_apps.push(offline_pin());
                let mut state = MixerState::default();
                state.expanded.insert(snap.apps[1].key.clone());
                let mut icons = IconService::detached();
                let probe = h.run(width, height, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show(ui, &mut state, &mut cx);
                });
                let hover = probe
                    .widgets
                    .iter()
                    .find(|w| w.name.starts_with("Media Player,"))
                    .and_then(|w| w.bounds)
                    .expect("Media Player row")
                    .center();
                let painted = paint_frame(&h, width, height, vec![egui::Event::PointerMoved(hover)], |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show(ui, &mut state, &mut cx);
                });
                violations.extend(
                    guard_violations(&look.p, &painted).into_iter().map(|v| format!("{theme_name} mixer: {v}")),
                );
            }

            // Mixer empty state.
            {
                let h = melted_surface_harness(density, dark, false);
                let snap = AudioSnapshot { status: ServiceStatus::Ok, ..Default::default() };
                let mut settings = Settings::default();
                let mut state = MixerState::default();
                let mut icons = IconService::detached();
                let painted = paint_frame(&h, width, height, Vec::new(), |ui| {
                    let audio = AudioHandle::detached();
                    let meters = Meters::default();
                    let look = h.look;
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show(ui, &mut state, &mut cx);
                });
                violations.extend(
                    guard_violations(&h.look.p, &painted).into_iter().map(|v| format!("{theme_name} mixer empty: {v}")),
                );
            }

            // Mixer filter with no match.
            {
                let h = melted_surface_harness(density, dark, false);
                let snap = snapshot();
                let mut settings = Settings::default();
                let mut state = MixerState { filter: "no-such-app".into(), ..Default::default() };
                let mut icons = IconService::detached();
                let painted = paint_frame(&h, width, height, Vec::new(), |ui| {
                    let audio = AudioHandle::detached();
                    let meters = Meters::default();
                    let look = h.look;
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show(ui, &mut state, &mut cx);
                });
                violations.extend(
                    guard_violations(&h.look.p, &painted)
                        .into_iter()
                        .map(|v| format!("{theme_name} mixer filter: {v}")),
                );
            }

            // Devices with a disconnected pin.
            {
                let h = melted_surface_harness(density, dark, false);
                let snap = snapshot();
                let mut settings = Settings::default();
                settings
                    .pinned_devices
                    .push(crate::audio::preferences::PinnedDevice { id: "gone".into(), name: "Gone Output".into() });
                let painted = paint_devices(&h, width, height, &snap, &mut settings);
                violations.extend(
                    guard_violations(&h.look.p, &painted).into_iter().map(|v| format!("{theme_name} devices pin: {v}")),
                );
            }

            // Devices with no devices.
            {
                let h = melted_surface_harness(density, dark, false);
                let snap = AudioSnapshot { status: ServiceStatus::Ok, ..Default::default() };
                let mut settings = Settings::default();
                let painted = paint_devices(&h, width, height, &snap, &mut settings);
                violations.extend(
                    guard_violations(&h.look.p, &painted)
                        .into_iter()
                        .map(|v| format!("{theme_name} devices empty: {v}")),
                );
            }

            // Profiles empty and with entries.
            {
                let h = melted_surface_harness(density, dark, false);
                let mut settings = Settings::default();
                let painted = paint_profiles(&h, width, height, &mut settings);
                violations.extend(
                    guard_violations(&h.look.p, &painted)
                        .into_iter()
                        .map(|v| format!("{theme_name} profiles empty: {v}")),
                );
                settings
                    .presets
                    .push(crate::audio::preferences::VolumePreset { name: "Gaming".into(), ..Default::default() });
                let painted = paint_profiles(&h, width, height, &mut settings);
                violations.extend(
                    guard_violations(&h.look.p, &painted).into_iter().map(|v| format!("{theme_name} profiles: {v}")),
                );
            }

            // Settings, tall enough to show every section without scrolling.
            {
                let h = melted_surface_harness(density, dark, false);
                let mut settings = Settings::default();
                let painted = paint_settings(&h, width, 6000.0, &mut settings);
                assert!(painted.iter().any(|item| matches!(item, Painted::Text(_, text) if text == "About")));
                violations.extend(
                    guard_violations(&h.look.p, &painted).into_iter().map(|v| format!("{theme_name} settings: {v}")),
                );
            }
        }
        assert!(violations.is_empty(), "text without a backing fill:\n{}", violations.join("\n"));
    }

    #[test]
    fn solid_melted_backings_keep_their_ends_and_stay_as_small_as_their_row() {
        let h = melted_surface_harness(Density::Comfortable, true, false);
        let look = h.look;
        let (width, height) = (448.0, 640.0);
        // The fill behind a text, as it stays visible after clipping.
        let behind = |painted: &[Painted], wanted: &str| -> (Rect, Rect) {
            let text = painted.iter().find_map(|item| match item {
                Painted::Text(rect, text) if text.starts_with(wanted) => Some(*rect),
                _ => None,
            });
            let text = text.unwrap_or_else(|| panic!("{wanted:?} is not visible"));
            let fill = painted.iter().find_map(|item| match item {
                Painted::Fill(rect, fill) if *fill == look.p.scrim && rect.contains_rect(text) => Some(*rect),
                _ => None,
            });
            (text, fill.unwrap_or_else(|| panic!("{wanted:?} has no backing")))
        };
        let (audio, snap, meters) = (AudioHandle::detached(), snapshot(), Meters::default());
        let (mut settings, mut icons, mut state) =
            (Settings::default(), IconService::detached(), MixerState::default());
        settings
            .pinned_devices
            .push(crate::audio::preferences::PinnedDevice { id: "gone".into(), name: "Gone Output".into() });

        // The Apps header sits in a panel that clips at the content's sides.
        let pad = look.m.pad;
        let mixer = paint_frame(&h, width, height, Vec::new(), |ui| {
            egui::Frame::NONE.inner_margin(Margin::same(pad as i8)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            });
        });
        let (_, apps) = behind(&mixer, "Apps");
        assert_eq!((apps.min.x, apps.max.x), (pad - 8.0, width - pad + 8.0), "the Apps backing lost its ends");

        let devices = paint_devices(&h, width, height, &snap, &mut settings);
        let (text, pin) = behind(&devices, "Gone Output");
        assert!(pin.height() <= text.height() + 24.0, "the offline pin backing is {} pt tall", pin.height());
    }

    fn uncovered_in(region: Rect, fills: &[Rect], step: f32) -> f32 {
        let mut area = 0.0;
        let mut y = region.min.y + step * 0.5;
        while y < region.max.y {
            let mut x = region.min.x + step * 0.5;
            while x < region.max.x {
                if !fills.iter().any(|r| r.contains(pos2(x, y))) {
                    area += step * step;
                }
                x += step;
            }
            y += step;
        }
        area
    }

    #[test]
    fn melted_mixer_leaves_the_window_open_between_rows_and_at_margins() {
        let h = melted_harness(Density::Comfortable, true);
        let look = h.look;
        let (width, height) = (480.0, 720.0);
        let pad = look.m.pad;
        let audio = AudioHandle::detached();
        let snap = snapshot();
        let meters = Meters::default();
        let mut settings = Settings::default();
        let mut state = MixerState::default();
        let mut icons = IconService::detached();
        let render = |ui: &mut Ui, settings: &mut Settings, state: &mut MixerState, icons: &mut IconService| {
            egui::Frame::NONE.inner_margin(Margin::same(pad as i8)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let mut cx = MixerCtx { audio: &audio, snap: &snap, meters: &meters, look: &look, settings, icons };
                show(ui, state, &mut cx);
            });
        };
        let frame = h.run(width, height, |ui| render(ui, &mut settings, &mut state, &mut icons));
        let painted = paint_frame(&h, width, height, Vec::new(), |ui| {
            render(ui, &mut settings, &mut state, &mut icons);
        });
        let allowed = [look.p.card, look.p.scrim, look.p.dock];
        let fills: Vec<Rect> = painted
            .iter()
            .filter_map(|item| match item {
                Painted::Fill(rect, fill) if allowed.contains(fill) => Some(*rect),
                _ => None,
            })
            .collect();
        let row_rect = |prefix: &str| -> Rect {
            let widget = frame.widgets.iter().find(|w| w.name.starts_with(prefix)).unwrap_or_else(|| {
                panic!("missing row widget {prefix:?}: {:?}", frame.widgets.iter().map(|w| &w.name).collect::<Vec<_>>())
            });
            let row = widget.bounds.expect("row bounds");
            assert!(!fills.iter().any(|r| r.contains(row.center())), "extra backing on {prefix:?}: {fills:?}");
            row
        };
        let first = row_rect("System sounds,");
        let second = row_rect("A Media Player");
        let content = Rect::from_min_max(pos2(pad, pad), pos2(width - pad, height - pad));
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
        let margins = [
            Rect::from_min_max(pos2(0.0, 0.0), pos2(width, pad)),
            Rect::from_min_max(pos2(0.0, height - pad), pos2(width, height)),
            Rect::from_min_max(pos2(0.0, pad), pos2(pad, height - pad)),
            Rect::from_min_max(pos2(width - pad, pad), pos2(width, height - pad)),
        ];
        let margin_open: f32 = margins.iter().map(|m| uncovered_in(*m, &fills, 1.0)).sum();
        assert!(uncovered_in(window, &fills, 1.0) > 0.0, "whole window covered by card/scrim/dock fills: {fills:?}");
        assert!(margin_open > 0.0, "window margins fully covered by card/scrim/dock fills: {fills:?}");
        assert!(second.min.y > first.max.y, "app rows overlap: first={first:?} second={second:?} fills={fills:?}");
        let gap = Rect::from_min_max(pos2(content.min.x, first.max.y), pos2(content.max.x, second.min.y));
        assert!(gap.height() > 0.0, "app rows touch: first={first:?} second={second:?}");
        let shrink = 0.25;
        let inside = gap.shrink(shrink);
        let covering: Vec<Rect> = fills.iter().copied().filter(|r| r.intersects(inside)).collect();
        assert!(
            covering.is_empty(),
            "gap between app rows {gap:?} is covered by {covering:?}; first={first:?} second={second:?} fills={fills:?}"
        );
        assert!(uncovered_in(gap, &fills, 0.5) > 0.0, "gap between app rows {gap:?} is not open");
    }

    #[test]
    fn settled_melted_mixer_frame_requests_no_repaint() {
        for dark in [true, false] {
            let h = melted_harness(Density::Comfortable, dark);
            let look = h.look;
            let audio = AudioHandle::detached();
            let snap = snapshot();
            let meters = Meters::default();
            let mut settings = Settings::default();
            let mut state = MixerState::default();
            let mut icons = IconService::detached();
            h.run(448.0, 640.0, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            });
            assert!(!h.ctx.has_requested_repaint(), "Melted dark={dark} Mixer asked for a repaint after settling");
        }
    }

    #[test]
    fn classic_and_melted_accessible_bounds_match() {
        use crate::settings::Accent;
        type Shot = Vec<(egui::accesskit::Role, String, Option<Rect>)>;

        fn shot(frame: &Frame) -> Shot {
            frame.widgets.iter().map(|w| (w.role, w.name.clone(), w.bounds)).collect()
        }
        fn classic_harness(density: Density) -> Harness {
            let mut h = Harness::new(density);
            h.look.p = crate::ui::theme::palette(true, false, Accent::Violet, false);
            crate::ui::theme::apply(&h.ctx, &h.look.p, &h.look.m, false);
            h
        }

        let mixer = |h: &Harness, width: f32| -> Shot {
            let look = h.look;
            let audio = AudioHandle::detached();
            let snap = snapshot();
            let meters = Meters::default();
            let mut settings = Settings::default();
            settings.pinned_apps.push(offline_pin());
            let mut state = MixerState::default();
            let mut icons = IconService::detached();
            let frame = h.run(width, 720.0, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            });
            shot(&frame)
        };
        let devices = |h: &Harness, width: f32| -> Shot {
            let look = h.look;
            let audio = AudioHandle::detached();
            let snap = snapshot();
            let meters = Meters::default();
            let mut settings = Settings::default();
            settings
                .pinned_devices
                .push(crate::audio::preferences::PinnedDevice { id: "gone".into(), name: "Gone Output".into() });
            let mut state = MixerState::default();
            let mut icons = IconService::detached();
            let frame = h.run(width, 720.0, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show_devices(ui, &mut state, &mut cx);
            });
            shot(&frame)
        };
        let profiles = |h: &Harness, width: f32| -> Shot {
            let look = h.look;
            let audio = AudioHandle::detached();
            let snapshot = AudioSnapshot::default();
            let mut settings = Settings::default();
            settings
                .presets
                .push(crate::audio::preferences::VolumePreset { name: "Gaming".into(), ..Default::default() });
            let mut editor = crate::ui::presets::PresetEditor::default();
            let mut errors = Vec::new();
            let frame = h.run(width, 720.0, |ui| {
                crate::ui::presets::show(ui, &look, &mut editor, &mut settings, &snapshot, &audio, &mut errors);
            });
            shot(&frame)
        };
        let settings_view = |h: &Harness, width: f32| -> Shot {
            let look = h.look;
            let audio = AudioHandle::detached();
            let mut icons = IconService::detached();
            let mut editor = crate::ui::hotkey_editor::HotkeyEditor::default();
            let mut login = crate::platform::startup::LoginState::Disabled;
            let mut confirm = false;
            let mut transfer = crate::ui::settings_view::TransferUi::default();
            let mut errors = Vec::new();
            let mut settings = Settings::default();
            let path = std::path::PathBuf::from(r"C:\settings.json");
            let frame = h.run(width, 720.0, |ui| {
                let mut cx = crate::ui::settings_view::SettingsCtx {
                    look: &look,
                    settings: &mut settings,
                    login: &mut login,
                    glass: crate::ui::GlassStatus::Active,
                    support: crate::platform::backdrop::Support::Full,
                    software_renderer: false,
                    can_switch_default: true,
                    can_route_apps: true,
                    confirm_route_reset: &mut confirm,
                    transfer: &mut transfer,
                    audio: &audio,
                    icons: &mut icons,
                    settings_path: &path,
                    hotkeys: None,
                    hotkey_editor: &mut editor,
                    errors: &mut errors,
                };
                crate::ui::settings_view::show(ui, &mut cx);
            });
            shot(&frame)
        };

        for density in [Density::Comfortable, Density::Compact] {
            for width in [360.0_f32, 480.0] {
                let classic = classic_harness(density);
                let melted = melted_harness(density, true);
                let cases = [
                    ("mixer", mixer(&classic, width), mixer(&melted, width)),
                    ("devices", devices(&classic, width), devices(&melted, width)),
                    ("profiles", profiles(&classic, width), profiles(&melted, width)),
                    ("settings", settings_view(&classic, width), settings_view(&melted, width)),
                ];
                for (view, classic_bounds, melted_bounds) in cases {
                    assert_eq!(
                        classic_bounds, melted_bounds,
                        "accessibility bounds changed between Classic and Melted for {view} at width {width} density {density:?}"
                    );
                }
            }
        }
    }

    const LONG_DEVICE: &str = "HDMI-1 (NVIDIA High Definition Audio)";
    const LONG_MIC: &str = "Microphone (USB Audio Device With A Long Name)";

    fn endpoint(id: &str, name: &str, volume: f32) -> EndpointState {
        EndpointState { id: id.into(), name: name.into(), volume, muted: false, balance: Some(0.0) }
    }

    fn device(id: &str, name: &str) -> DeviceInfo {
        DeviceInfo { id: id.into(), name: name.into(), is_default: true }
    }

    fn app(key: AppKey, name: &str) -> AppEntry {
        AppEntry {
            key,
            name: name.into(),
            exe_path: None,
            aumid: None,
            icon_resource: None,
            volume: 1.0,
            muted: false,
            activity: Activity::Idle,
            session_count: 1,
            balance: BalanceState::Unavailable,
            streams: Vec::new(),
            route: crate::audio::Route::SystemDefault,
        }
    }

    pub(super) fn snapshot() -> AudioSnapshot {
        AudioSnapshot {
            status: ServiceStatus::Ok,
            output: Some(endpoint("out", LONG_DEVICE, 1.0)),
            input: Some(endpoint("in", LONG_MIC, 0.5)),
            outputs: vec![device("out", LONG_DEVICE)].into(),
            inputs: vec![device("in", LONG_MIC)].into(),
            apps: vec![
                app(AppKey::System, "System sounds"),
                app(AppKey::Exe(r"c:\apps\player.exe".into()), "A Media Player With A Remarkably Long Display Name"),
            ],
            can_switch_default: true,
            ..Default::default()
        }
    }

    fn offline_pin() -> PinnedApp {
        PinnedApp {
            key: AppKey::Exe(r"c:\apps\gone.exe".into()),
            name: "Gone App With A Rather Long Display Name".into(),
            exe_path: None,
            aumid: None,
        }
    }

    /// Renders the Mixer view at the content width of a window `window_width` wide.
    fn render_mixer(density: Density, window_width: f32, settings: Settings) -> (f32, Frame) {
        let harness = Harness::new(density);
        let look = harness.look;
        let width = window_width - 2.0 * look.m.pad;
        let (audio, snap, meters) = (AudioHandle::detached(), snapshot(), Meters::default());
        let (mut settings, mut icons, mut state) = (settings, IconService::detached(), MixerState::default());
        let frame = harness.run(width, 560.0, |ui| {
            let mut cx = MixerCtx {
                audio: &audio,
                snap: &snap,
                meters: &meters,
                look: &look,
                settings: &mut settings,
                icons: &mut icons,
            };
            show(ui, &mut state, &mut cx);
        });
        (width, frame)
    }

    fn assert_fits(what: &str, width: f32, frame: &Frame) {
        let clipped: Vec<_> = past_right_edge(&frame.widgets, width)
            .iter()
            .map(|w| format!("{:?} '{}' {:?}", w.role, w.name, w.bounds))
            .collect();
        assert!(clipped.is_empty(), "{what}: controls past the right edge ({width}): {clipped:#?}");
        assert!(
            frame.content_right <= width + 0.5,
            "{what}: content reaches {} in a {width}-wide window",
            frame.content_right
        );
    }

    #[test]
    fn app_filter_explains_hidden_idle_matches_only_when_audio_is_ready() {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let (audio, meters) = (AudioHandle::detached(), Meters::default());
        let mut snap = snapshot();
        let mut settings = Settings { show_inactive_apps: false, ..Settings::default() };
        let (mut state, mut icons) = (MixerState::default(), IconService::detached());
        state.filter = "media player".into();
        let mut render = |snap: &AudioSnapshot, events| {
            harness.run_with_events(328.0, 560.0, events, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            })
        };
        let frame = render(&snap, vec![]);
        assert!(frame.widgets.iter().any(|w| w.name == "1 idle app matches."));
        assert!(frame.widgets.iter().any(|w| w.name == "Show idle apps" && is_interactive(w.role)));
        for status in [ServiceStatus::Starting, ServiceStatus::Unavailable("Offline".into())] {
            snap.status = status;
            let frame = render(&snap, vec![]);
            assert!(!frame.widgets.iter().any(|w| w.name.starts_with("No apps match") || w.name == "Show idle apps"));
        }
        snap.status = ServiceStatus::Ok;
        let frame = render(&snap, vec![]);
        let button = frame.widgets.iter().find(|w| w.name == "Show idle apps").unwrap();
        let pos = button.bounds.expect("button bounds").center();
        use egui::{Event, Modifiers, PointerButton};
        let press =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        render(&snap, vec![Event::PointerMoved(pos), press(true)]);
        let frame = render(&snap, vec![press(false)]);
        assert!(frame.widgets.iter().any(|w| w.name.contains("A Media Player With A Remarkably Long Display Name")));
        assert!(frame.widgets.iter().any(|w| w.name == "Filter apps" && w.focused));
        assert!(!frame.widgets.iter().any(|w| w.name == "Show idle apps"));
        assert!(settings.show_inactive_apps);
    }

    #[test]
    fn mixer_does_not_mistake_audio_recovery_for_missing_devices() {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let (audio, meters) = (AudioHandle::detached(), Meters::default());
        let (mut settings, mut state, mut icons) =
            (Settings::default(), MixerState::default(), IconService::detached());
        let mut render = |status| {
            let snap = AudioSnapshot { status, ..Default::default() };
            harness.run(328.0, 560.0, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            })
        };
        for status in [ServiceStatus::Starting, ServiceStatus::Unavailable("Offline".into())] {
            let offline = matches!(status, ServiceStatus::Unavailable(_));
            let frame = render(status);
            assert!(!frame.widgets.iter().any(|w| matches!(
                w.name.as_str(),
                "No input device" | "No output device" | "Connect speakers or headphones."
            ) || w.value.as_deref() == Some("No output device")));
            assert_eq!(frame.widgets.iter().filter(|w| w.name == "Retry now").count(), usize::from(offline));
        }
        let frame = render(ServiceStatus::Ok);
        assert!(frame.widgets.iter().any(|w| w.name == "No input device"));
        assert!(frame.widgets.iter().any(|w| w.name == "Connect speakers or headphones."));
    }

    #[test]
    fn revealing_idle_apps_with_a_held_key_preserves_filter_and_focus() {
        use egui::{Event, Modifiers, accesskit};

        for key in [Key::Enter, Key::Space] {
            let harness = Harness::new(Density::Comfortable);
            let look = harness.look;
            let (audio, commands) = AudioHandle::detached_recording();
            let (snap, meters) = (snapshot(), Meters::default());
            let mut settings = Settings { show_inactive_apps: false, ..Settings::default() };
            let (mut state, mut icons) = (MixerState::default(), IconService::detached());
            state.filter = "media player".into();
            let mut render = |events| {
                harness.run_with_events(328.0, 560.0, events, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show(ui, &mut state, &mut cx);
                })
            };
            let frame = render(vec![]);
            let button = frame.widgets.iter().find(|w| w.name == "Show idle apps").unwrap();
            let focus = render(vec![Event::AccessKitActionRequest(accesskit::ActionRequest {
                action: accesskit::Action::Focus,
                target_tree: accesskit::TreeId::ROOT,
                target_node: button.node,
                data: None,
            })]);
            assert!(focus.widgets.iter().any(|w| w.name == "Show idle apps" && w.focused));
            let key_input =
                |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            render(vec![key_input(true)]);
            for _ in 0..3 {
                let mut events = vec![key_input(true)];
                if key == Key::Space {
                    events.push(Event::Text(" ".into()));
                }
                render(events);
            }
            let mut release_batch = vec![key_input(true)];
            if key == Key::Space {
                release_batch.push(Event::Text(" ".into()));
            }
            release_batch.push(key_input(false));
            let frame = render(release_batch);
            assert!(frame.widgets.iter().any(|w| w.name == "Filter apps" && w.focused), "{key:?}");
            assert!(settings.show_inactive_apps, "{key:?}");
            assert_eq!(state.filter, "media player", "{key:?}");
            assert!(commands.try_recv().is_err(), "{key:?}");
        }
    }

    #[test]
    fn output_picker_commits_only_on_enter_and_restores_focus() {
        use crate::audio::Msg;
        use egui::{Event, Modifiers, PointerButton};
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let (audio, commands) = AudioHandle::detached_recording();
        let (mut settings, mut icons, mut state) =
            (Settings::default(), IconService::detached(), MixerState::default());
        let mut snap = snapshot();
        std::sync::Arc::make_mut(&mut snap.outputs).push(DeviceInfo {
            id: "second".into(),
            name: "Second output".into(),
            is_default: false,
        });
        let meters = Meters::default();
        let mut render = |events| {
            harness.run_with_events(450.0, 560.0, events, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            })
        };
        let output = |frame: &Frame| frame.widgets.iter().find(|w| w.name == "Output device").unwrap().clone();
        let pos = output(&render(vec![])).bounds.unwrap().center();
        let click =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let key = |key| {
            vec![
                Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
                Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE },
            ]
        };
        render(vec![Event::PointerMoved(pos), click(true)]);
        render(vec![click(false)]);
        render(key(Key::End));
        assert!(commands.try_recv().is_err(), "moving inside the picker must not send an audio command");
        let frame = render(key(Key::Enter));
        let sent: Vec<_> = commands.try_iter().collect();
        assert!(
            matches!(&sent[..], [Msg::Cmd(Command::SetDefaultDevice { flow: Flow::Output, id })] if id == "second"),
            "Enter should select only the highlighted output, got: {sent:?}"
        );
        assert!(output(&frame).focused, "focus must return to the output picker");
        render(key(Key::Enter));
        render(key(Key::End));
        let frame = render(key(Key::Escape));
        assert!(output(&frame).focused, "Escape should restore picker focus");
        assert!(commands.try_recv().is_err(), "cancelling must not send an audio command");
    }

    /// The real Mixer view with four devices and a recorder instead of the audio engine.
    struct Picker {
        harness: Harness,
        audio: AudioHandle,
        sent: crossbeam_channel::Receiver<crate::audio::Msg>,
        settings: Settings,
        icons: IconService,
        state: MixerState,
        snap: AudioSnapshot,
        name: &'static str,
    }

    const PICKERS: [&str; 3] = ["Output device", "Input device", "App1 output device"];

    fn key_event(key: Key, pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers: egui::Modifiers::NONE }
    }

    impl Picker {
        /// Focuses the named picker with Tab, list closed.
        fn new(name: &'static str) -> Self {
            let (audio, sent) = AudioHandle::detached_recording();
            let devices = ["Alpha", "Bravo", "Charlie", "Delta"].map(|n| {
                let mut d = device(&format!("id-{n}"), n);
                d.is_default = n == "Bravo";
                d
            });
            let mut snap = snapshot();
            snap.outputs = std::sync::Arc::new(devices.to_vec());
            snap.inputs = snap.outputs.clone();
            snap.output = Some(endpoint("id-Bravo", "Bravo", 0.3));
            snap.input = snap.output.clone();
            snap.can_switch_default = true;
            snap.can_route_apps = true;
            snap.apps = (0..5)
                .map(|i| {
                    let mut a = app(AppKey::Exe(format!(r"c:\apps\a{i}.exe")), &format!("App{i}"));
                    a.volume = 0.3;
                    a.activity = Activity::Playing;
                    a
                })
                .collect();
            // Windows may report the saved route in another letter case.
            snap.apps[1].route = Route::Device("ID-BRAVO".into());
            let mut state = MixerState::default();
            state.expanded.insert(snap.apps[1].key.clone());
            let harness = Harness::new(Density::Comfortable);
            let (settings, icons) = (Settings::default(), IconService::detached());
            let mut picker = Self { harness, audio, sent, settings, icons, state, snap, name };
            picker.pass(vec![]);
            let focused = (0..60).any(|_| picker.key(Key::Tab).widgets.iter().any(|w| w.focused && w.name == name));
            assert!(focused, "Tab never reached {name}");
            picker.commands();
            picker
        }

        fn pass(&mut self, events: Vec<egui::Event>) -> Frame {
            self.frames(events, 4)
        }

        fn frames(&mut self, events: Vec<egui::Event>, frames: usize) -> Frame {
            let Self { harness, audio, settings, icons, state, snap, .. } = self;
            let (look, meters) = (harness.look, Meters::default());
            harness.run_with_events_frames(450.0, 700.0, events, frames, |ui| {
                let pass = look.p.glass.then(|| {
                    ui.painter().rect_filled(ui.max_rect(), 0, look.p.base);
                    let active = controls::eligible(settings, &look.p, crate::ui::GlassStatus::Active, true);
                    controls::Pass::begin(ui, &look.p, active)
                });
                let mut cx = MixerCtx { audio, snap, meters: &meters, look: &look, settings, icons };
                show(ui, state, &mut cx);
                if let Some(pass) = pass {
                    pass.finish(ui);
                }
            })
        }

        fn key(&mut self, key: Key) -> Frame {
            self.pass(vec![key_event(key, true, false), key_event(key, false, false)])
        }

        fn commands(&mut self) -> Vec<String> {
            self.sent
                .try_iter()
                .filter_map(|m| if let crate::audio::Msg::Cmd(c) = m { Some(format!("{c:?}")) } else { None })
                .collect()
        }

        fn set_devices(&mut self, devices: Vec<DeviceInfo>) {
            self.snap.outputs = std::sync::Arc::new(devices);
            self.snap.inputs = self.snap.outputs.clone();
        }

        /// (list open, trigger focused, highlighted option)
        fn status(&self, frame: &Frame) -> (bool, bool, String) {
            let trigger = frame.widgets.iter().find(|w| w.name == self.name).expect("picker");
            let active = frame.widgets.iter().find(|w| w.active).map_or("-".into(), |w| w.name.clone());
            (trigger.expanded == Some(true), trigger.focused, active)
        }

        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) -> Frame {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.pass(vec![egui::Event::PointerMoved(from)]);
            self.pass(vec![button(from, true)]);
            self.pass(vec![egui::Event::PointerMoved(to)]);
            self.pass(vec![button(to, false)])
        }
    }

    fn widget<'a>(frame: &'a Frame, name: &str) -> &'a crate::ui::test_support::Widget {
        frame.widgets.iter().find(|w| w.name == name).unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn clear_controls_match_the_device_pickers_and_accesskit_commits_once() {
        use crate::settings::Style;
        use egui::accesskit::{Action, ActionRequest, TreeId};
        for (name, style) in
            PICKERS.into_iter().flat_map(|name| [Style::Classic, Style::LiquidGlass].map(|s| (name, s)))
        {
            let mut p = Picker::new(name);
            p.settings.style = style;
            p.settings.beta_refraction = false;
            p.harness.look.p = crate::ui::theme::styled_palette(style, true, true, Default::default(), false);
            crate::ui::theme::apply(&p.harness.ctx, &p.harness.look.p, &p.harness.look.m, false);
            let closed = p.pass(vec![]);
            let opened = p.key(Key::Enter);
            let moved = p.key(Key::ArrowDown);
            p.key(Key::Escape);
            p.settings.beta_refraction = true;
            let compare = |off: &Frame, on: &Frame| {
                assert_eq!(off.content_right, on.content_right);
                assert_eq!(off.widgets.len(), on.widgets.len());
                for (a, b) in off.widgets.iter().zip(&on.widgets) {
                    let fields = |w: &crate::ui::test_support::Widget| {
                        (
                            w.node,
                            w.role,
                            w.name.clone(),
                            w.value.clone(),
                            w.bounds,
                            w.disabled,
                            w.focused,
                            w.expanded,
                            w.selected,
                            w.active,
                        )
                    };
                    assert_eq!(fields(a), fields(b), "{name}");
                }
            };
            let tiles = |p: &Picker| {
                p.harness.ctx.tex_manager().read().allocated().filter(|(_, m)| m.name == "Clear controls").count()
            };
            compare(&closed, &p.pass(vec![]));
            let rest = tiles(&p);
            assert!(rest >= 3, "missing {style:?} triggers for {name}");
            compare(&opened, &p.key(Key::Enter));
            assert_eq!(tiles(&p), rest + 1, "missing {name} panel");
            let on = p.key(Key::ArrowDown);
            compare(&moved, &on);
            assert!(p.commands().is_empty());
            let target_node = widget(&on, "Charlie").node;
            let request = ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None };
            let frame = p.pass(vec![egui::Event::AccessKitActionRequest(request)]);
            assert_eq!(p.status(&frame), (false, true, "-".into()));
            let sent = p.commands();
            assert!(sent.len() == 1 && sent[0].contains("id-Charlie"), "{name}: {sent:?}");
            assert_eq!(tiles(&p), rest);
            p.settings.beta_refraction = false;
            p.pass(vec![]);
            assert_eq!(tiles(&p), 0);
        }
    }

    #[test]
    fn clear_controls_reorder_buttons_remain_named_and_keep_their_end_stops() {
        use crate::ui::clear_controls::Pass;
        let h = Harness::new(Density::Compact);
        let frame = h.run(360.0, 100.0, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, h.look.p.card);
            let pass = Pass::begin(ui, &h.look.p, true);
            ui.horizontal(|ui| {
                assert_eq!(order_buttons(ui, 0, 2, ("Earlier", "Later"), ("Move up", "Move down"), false), 0);
            });
            pass.finish(ui);
        });
        assert!(widget(&frame, "Move up").disabled);
        assert!(!widget(&frame, "Move down").disabled);
        assert_eq!(h.ctx.tex_manager().read().allocated().filter(|(_, m)| m.name == "Clear controls").count(), 2);
    }

    #[test]
    fn picker_keys_move_only_the_highlight() {
        for name in PICKERS {
            let mut p = Picker::new(name);
            let first = if name == PICKERS[2] { "System default" } else { "Alpha" };
            let frame = p.key(Key::Enter);
            assert_eq!(p.status(&frame), (true, true, "Bravo".into()));
            for (key, want) in [
                (Key::ArrowDown, "Charlie"),
                (Key::ArrowDown, "Delta"),
                (Key::ArrowDown, "Delta"),
                (Key::Home, first),
                (Key::ArrowUp, first),
                (Key::End, "Delta"),
                (Key::ArrowUp, "Charlie"),
                (Key::ArrowLeft, "Charlie"),
                (Key::ArrowRight, "Charlie"),
            ] {
                let frame = p.key(key);
                assert_eq!(p.status(&frame), (true, true, want.into()), "{name}: {key:?}");
            }
            assert!(p.commands().is_empty(), "{name}: moving must not send anything");
            let frame = p.key(Key::Enter);
            assert_eq!(p.status(&frame), (false, true, "-".into()));
            let sent = p.commands();
            assert!(sent.len() == 1 && sent[0].contains("id-Charlie") && !sent[0].contains("Volume"), "{sent:?}");
        }
    }

    #[test]
    fn picker_keyboard_navigation_wins_over_batched_hover() {
        for name in PICKERS {
            let mut p = Picker::new(name);
            let frame = p.key(Key::Enter);
            let bravo = widget(&frame, "Bravo").bounds.unwrap().center();
            let frame = p.pass(vec![
                egui::Event::PointerMoved(bravo),
                key_event(Key::End, true, false),
                key_event(Key::End, false, false),
            ]);
            assert_eq!(p.status(&frame).2, "Delta", "{name}: hover cannot retarget keyboard focus");
            p.key(Key::Enter);
            let commands = p.commands();
            assert!(commands.len() == 1 && commands[0].contains("id-Delta"), "{name}: {commands:?}");
        }
    }

    #[test]
    fn picker_disappearing_highlight_does_not_fall_through_to_changed_default() {
        for name in PICKERS {
            let mut p = Picker::new(name);
            p.key(Key::Enter);
            p.key(Key::ArrowDown);
            let mut devices = p.snap.outputs.to_vec();
            devices.retain(|d| d.id != "id-Charlie");
            for d in &mut devices {
                d.is_default = d.id == "id-Delta";
            }
            p.set_devices(devices);
            p.snap.apps[1].route = Route::Device("id-Delta".into());
            let frame = p.pass(vec![]);
            assert_eq!(p.status(&frame).2, "-", "{name}: disappearance is not user selection");
            p.key(Key::Enter);
            assert!(p.commands().is_empty(), "{name}: enter must not fall through");
        }
    }

    #[test]
    fn picker_closes_without_sending() {
        for name in PICKERS {
            let mut p = Picker::new(name);
            p.key(Key::Enter);
            p.key(Key::End);
            let frame = p.key(Key::Escape);
            assert_eq!(p.status(&frame), (false, true, "-".into()), "{name}: Escape restores focus");
            let frame = p.key(Key::Enter);
            assert_eq!(p.status(&frame).2, "Bravo", "{name}: reopening starts at the current choice");
            p.key(Key::Enter);
            p.key(Key::Enter);
            p.key(Key::End);
            let frame = p.key(Key::Tab);
            let (open, focused, _) = p.status(&frame);
            assert!(!open && !focused, "{name}: Tab closes and moves on");
            assert!(p.commands().is_empty(), "{name}: the current choice, Escape and Tab send nothing");
        }
    }

    #[test]
    fn picker_ignores_a_held_enter() {
        let mut p = Picker::new(PICKERS[0]);
        p.pass(vec![key_event(Key::Enter, true, false)]);
        for _ in 0..4 {
            let frame = p.pass(vec![key_event(Key::Enter, true, true)]);
            assert!(p.status(&frame).0, "a held key must not pick");
        }
        p.pass(vec![key_event(Key::Enter, false, false)]);
        p.key(Key::End);
        p.pass(vec![key_event(Key::Enter, true, false)]);
        for _ in 0..4 {
            let frame = p.pass(vec![key_event(Key::Enter, true, true)]);
            assert!(!p.status(&frame).0, "a held key must not reopen");
        }
        assert_eq!(p.commands().len(), 1);
    }

    #[test]
    fn picker_never_retargets_when_devices_change() {
        for name in PICKERS {
            let on_charlie = || {
                let mut p = Picker::new(name);
                p.key(Key::Enter);
                p.key(Key::ArrowDown);
                p
            };
            // Another device disappears and the rest are reordered.
            let mut p = on_charlie();
            let mut devices = p.snap.outputs.to_vec();
            devices.remove(0);
            devices.reverse();
            p.set_devices(devices);
            let frame = p.pass(vec![]);
            assert_eq!(p.status(&frame).2, "Charlie");
            p.key(Key::Enter);
            assert!(p.commands().concat().contains("id-Charlie"));

            // The highlighted device disappears in the pass that delivers Enter.
            let mut p = on_charlie();
            let devices = p.snap.outputs.iter().filter(|d| d.id != "id-Charlie").cloned().collect();
            p.set_devices(devices);
            p.key(Key::Enter);
            assert!(p.commands().is_empty(), "{name}: Enter must not fall through to a neighbour");

            // Switching becomes unavailable.
            let mut p = on_charlie();
            p.snap.can_switch_default = false;
            p.snap.can_route_apps = false;
            let frame = p.pass(vec![]);
            assert!(!p.status(&frame).0 && !frame.widgets.iter().any(|w| w.name == "Charlie"));
        }
        // The saved device is gone: nothing is highlighted, so Enter picks nothing.
        let mut p = Picker::new(PICKERS[2]);
        p.snap.apps[1].route = Route::Device("id-Gone".into());
        let frame = p.key(Key::Enter);
        assert_eq!(p.status(&frame).2, "-");
        p.key(Key::Enter);
        assert!(p.commands().is_empty());
    }

    #[test]
    fn picker_first_open_blocks_wheel_without_settling_frames() {
        use egui::{Event, Modifiers, MouseWheelUnit, TouchPhase, accesskit::Role};
        for name in PICKERS {
            let (mut closed, mut open) = (Picker::new(name), Picker::new(name));
            let frame = open.frames(vec![key_event(Key::Enter, true, false), key_event(Key::Enter, false, false)], 1);
            assert!(open.status(&frame).0, "{name}");
            let list = frame
                .widgets
                .iter()
                .filter(|w| w.role == Role::ListBoxOption)
                .filter_map(|w| w.bounds)
                .fold(egui::Rect::NOTHING, |a, b| a | b)
                .expand(12.0);
            let slider = frame
                .widgets
                .iter()
                .filter(|w| w.role == Role::Slider)
                .filter_map(|w| w.bounds)
                .find(|bounds| bounds.bottom() < 600.0 && !list.intersects(*bounds))
                .expect("visible background slider");
            let pos = slider.center();
            let wheel = || {
                vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta: vec2(0.0, 1.0),
                        phase: TouchPhase::Move,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            closed.frames(wheel(), 1);
            assert!(!closed.commands().is_empty(), "{name}: closed control must actually respond");
            open.frames(wheel(), 1);
            assert!(open.commands().is_empty(), "{name}: wheel escaped on the first frame");
        }
    }

    #[test]
    fn picker_blocks_background_input_until_closed() {
        use egui::accesskit::Role;
        for name in PICKERS {
            let (mut closed, mut open) = (Picker::new(name), Picker::new(name));
            let frame = open.key(Key::Enter);
            let list = frame
                .widgets
                .iter()
                .filter(|w| w.role == Role::ListBoxOption)
                .filter_map(|w| w.bounds)
                .fold(egui::Rect::NOTHING, |a, b| a | b)
                .expand(10.0);
            let sliders: Vec<_> = frame
                .widgets
                .iter()
                .filter(|w| w.role == Role::Slider)
                .filter_map(|w| Some((w.name.clone(), w.bounds?)))
                .filter(|(_, b)| b.bottom() < 600.0 && !list.intersects(*b))
                .collect();
            assert!(!sliders.is_empty());
            let at = |b: &egui::Rect, k: f32| egui::pos2(b.left() + k * b.width(), b.center().y);
            for (slider, b) in &sliders {
                for p in [&mut closed, &mut open] {
                    p.pass(vec![egui::Event::PointerMoved(at(b, 0.8))]);
                    p.pass(vec![egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: vec2(0.0, 1.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                    }]);
                }
                assert!(!closed.commands().is_empty(), "{name}: {slider} should react while the list is closed");
                assert!(open.commands().is_empty(), "{name}: wheel reached {slider} behind the list");
            }
            let (slider, b) = sliders.last().unwrap();
            let frame = open.drag(at(b, 0.7), at(b, 0.8));
            assert!(!open.status(&frame).0 && open.commands().is_empty(), "{name}: outside press only dismisses");
            open.drag(at(b, 0.4), at(b, 0.5));
            assert!(!open.commands().is_empty(), "{name}: {slider} works again on the next press");
        }
    }

    #[test]
    fn picker_pointer_and_screen_reader_clicks_pick_once() {
        use egui::accesskit::{Action, ActionRequest, TreeId};
        for name in PICKERS {
            let mut p = Picker::new(name);
            let trigger = widget(&p.pass(vec![]), name).bounds.unwrap().center();
            let frame = p.drag(trigger, trigger);
            assert!(p.status(&frame).0);
            let delta = widget(&frame, "Delta").bounds.unwrap().center();
            let frame = p.drag(delta, delta);
            assert!(!p.status(&frame).0);
            let sent = p.commands();
            assert!(sent.len() == 1 && sent[0].contains("id-Delta"), "{name}: {sent:?}");

            let mut p = Picker::new(name);
            let target_node = widget(&p.key(Key::Enter), "Charlie").node;
            let request = ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node, data: None };
            let frame = p.pass(vec![egui::Event::AccessKitActionRequest(request)]);
            assert_eq!(p.status(&frame), (false, true, "-".into()), "{name}: closes and restores focus");
            let sent = p.commands();
            assert!(sent.len() == 1 && sent[0].contains("id-Charlie"), "{name}: {sent:?}");
        }
    }

    #[test]
    fn picker_exposes_a_list_to_screen_readers() {
        use egui::accesskit::Role;
        for name in PICKERS {
            let mut p = Picker::new(name);
            let closed = p.pass(vec![]);
            assert_eq!(widget(&closed, name).expanded, Some(false));
            let frame = p.key(Key::Enter);
            let trigger = widget(&frame, name);
            assert_eq!((trigger.role, trigger.value.as_deref()), (Role::ComboBox, Some("Bravo")));
            assert_eq!(frame.widgets.iter().filter(|w| w.role == Role::ListBox).count(), 1);
            let options: Vec<_> = frame.widgets.iter().filter(|w| w.role == Role::ListBoxOption).collect();
            assert_eq!(options.len(), if name == PICKERS[2] { 5 } else { 4 });
            for option in options {
                assert_eq!(option.selected, Some(option.name == "Bravo"), "{name}: {}", option.name);
            }
        }
    }

    #[test]
    fn default_output_switch_does_not_send_a_volume_command_to_replacement() {
        use crate::audio::Msg;
        use egui::{Event, Modifiers, PointerButton, pos2};
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let (audio, commands) = AudioHandle::detached_recording();
        let (mut settings, mut icons, mut state) =
            (Settings::default(), IconService::detached(), MixerState::default());
        let mut snap = snapshot();
        snap.output = Some(endpoint("out-a", LONG_DEVICE, 0.3));
        let meters = Meters::default();
        let mut render = |snap: &AudioSnapshot, events| {
            harness.run_with_events(450.0, 560.0, events, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            })
        };
        let frame = render(&snap, vec![]);
        let slider = frame.widgets.iter().find(|w| w.name == format!("{LONG_DEVICE} volume")).unwrap();
        let rect = slider.bounds.unwrap();
        let x = |p: f32| pos2(rect.left() + 8.0 + p * (rect.width() - 16.0), rect.center().y);
        let btn = |p, pressed| Event::PointerButton {
            pos: x(p),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(&snap, vec![Event::PointerMoved(x(0.50))]);
        render(&snap, vec![btn(0.50, true)]);
        render(&snap, vec![Event::PointerMoved(x(0.55))]);
        let sent: Vec<_> = commands.try_iter().collect();
        assert!(
            sent.iter().any(|msg| matches!(
                msg, Msg::Cmd(Command::SetDeviceVolume { id, volume }) if id == "out-a" && (*volume - 0.55).abs() < 0.01
            )),
            "the initial drag never reached A: {sent:?}"
        );
        snap.output = Some(endpoint("out-b", LONG_DEVICE, 0.7));
        let frame = render(&snap, vec![]);
        let slider = frame.widgets.iter().find(|w| w.name == format!("{LONG_DEVICE} volume")).unwrap();
        assert!(!slider.focused);
        assert_eq!(slider.numeric_value, Some(70.0));
        render(&snap, vec![Event::PointerMoved(x(0.90))]);
        render(&snap, vec![btn(0.90, false)]);
        assert!(!commands.try_iter().any(|msg| matches!(
            msg, Msg::Cmd(Command::SetDeviceVolume { id, .. }) if id == "out-b"
        )));
        render(&snap, vec![Event::PointerMoved(x(0.40))]);
        render(&snap, vec![btn(0.40, true)]);
        let received: Vec<_> = commands
            .try_iter()
            .filter_map(|msg| match msg {
                Msg::Cmd(Command::SetDeviceVolume { id, volume }) => Some((id, volume)),
                _ => None,
            })
            .collect();
        assert_eq!(received.len(), 1, "{received:?}");
        assert_eq!(received[0].0, "out-b");
        assert!((received[0].1 - 0.40).abs() < 0.01);
    }

    #[test]
    fn mixer_view_stays_inside_a_minimum_width_window() {
        for density in [Density::Comfortable, Density::Compact] {
            let (width, frame) = render_mixer(density, MIN_WIDTH, Settings::default());
            assert_fits(&format!("{density:?}"), width, &frame);
        }
    }

    #[test]
    fn offline_pin_with_a_long_name_stays_inside_the_window() {
        for window in [MIN_WIDTH, 480.0] {
            let mut settings = Settings::default();
            settings.pinned_apps.push(offline_pin());
            let (width, frame) = render_mixer(Density::Comfortable, window, settings);
            assert_fits(&format!("window {window}"), width, &frame);
        }
    }

    #[test]
    fn every_mixer_control_has_an_accessible_name() {
        let mut settings = Settings::default();
        settings.pinned_apps.push(offline_pin());
        let (_, frame) = render_mixer(Density::Comfortable, MIN_WIDTH, settings);
        let nameless: Vec<_> = unnamed(&frame.widgets).iter().map(|w| format!("{:?} {:?}", w.role, w.bounds)).collect();
        assert!(nameless.is_empty(), "controls without an accessible name: {nameless:#?}");
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        for expected in
            ["Output device", "Input device", "Filter apps", "Unpin Gone App With A Rather Long Display Name"]
        {
            assert!(names.contains(&expected), "missing accessible name '{expected}' in {names:?}");
        }
    }

    #[test]
    fn mixer_view_has_a_single_settings_route_and_no_properties_panel() {
        let (_, frame) = render_mixer(Density::Comfortable, 480.0, Settings::default());
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(!names.contains(&"Settings"), "the header gear duplicated the Settings tab: {names:?}");
        assert!(
            !names.iter().any(|n| n.contains("Open Windows sound settings")),
            "sound properties belong to the Devices view: {names:?}"
        );
    }

    #[test]
    fn each_balance_state_shows_its_own_control_and_fits() {
        let key = AppKey::Exe(r"c:\apps\player.exe".into());
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let slider = "A Media Player With A Remarkably Long Display Name balance";
        for (balance, has_slider, has_center) in [
            (BalanceState::Uniform(0.3), true, false),
            (BalanceState::Mixed, false, true),
            (BalanceState::Unavailable, false, false),
        ] {
            let mut snap = snapshot();
            snap.apps[1].balance = balance;
            let (audio, meters) = (AudioHandle::detached(), Meters::default());
            let (mut settings, mut icons, mut state) =
                (Settings::default(), IconService::detached(), MixerState::default());
            state.expanded.insert(key.clone());
            let frame = harness.run(width, 560.0, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            });
            let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
            assert_eq!(names.contains(&slider), has_slider, "{balance:?}: {names:?}");
            assert_eq!(names.contains(&"Center all"), has_center, "{balance:?}: {names:?}");
            assert_fits(&format!("{balance:?}"), width, &frame);
        }
    }

    fn render_with(snap: &AudioSnapshot, settings: &mut Settings, expanded: &[AppKey], devices: bool) -> (f32, Frame) {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let (audio, meters) = (AudioHandle::detached(), Meters::default());
        let (mut icons, mut state) = (IconService::detached(), MixerState::default());
        state.expanded.extend(expanded.iter().cloned());
        let frame = harness.run(width, 900.0, |ui| {
            let mut cx = MixerCtx {
                audio: &audio,
                snap,
                meters: &meters,
                look: &look,
                settings: &mut *settings,
                icons: &mut icons,
            };
            if devices {
                show_devices(ui, &mut state, &mut cx);
            } else {
                show(ui, &mut state, &mut cx);
            }
        });
        (width, frame)
    }

    #[test]
    fn solo_streams_and_device_pins_have_named_controls_that_fit() {
        let player = AppKey::Exe(r"c:\apps\player.exe".into());
        let player_name = "A Media Player With A Remarkably Long Display Name";
        let mut snap = snapshot();
        let stream = |id: &str, volume: f32| crate::audio::StreamEntry {
            id: id.into(),
            pid: 42,
            device_id: "out".into(),
            volume,
            muted: false,
            activity: Activity::Playing,
        };
        snap.apps[1].session_count = 2;
        snap.apps[1].streams = vec![stream("s1", 0.3), stream("s2", 0.9)];

        let mut settings = Settings::default();
        let (width, frame) = render_with(&snap, &mut settings, std::slice::from_ref(&player), false);
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(!names.iter().any(|n| n.starts_with("Solo ")), "unpinned apps have no Solo button: {names:?}");
        for expected in [format!("{player_name} stream 1 volume"), format!("Mute {player_name} stream 2")] {
            assert!(names.contains(&expected.as_str()), "missing {expected}: {names:?}");
        }
        assert_fits("streams", width, &frame);

        settings.pinned_apps.push(PinnedApp::from_app(&snap.apps[1]).unwrap());
        let (width, frame) = render_with(&snap, &mut settings, &[], false);
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(names.contains(&format!("Solo {player_name}").as_str()), "{names:?}");
        assert_fits("pinned", width, &frame);

        snap.solo = Some(player.clone());
        let (width, frame) = render_with(&snap, &mut settings, &[], false);
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(names.contains(&format!("End solo for {player_name}").as_str()), "{names:?}");
        assert!(names.contains(&"End solo"), "the header offers a way out: {names:?}");
        assert_fits("solo", width, &frame);

        // A pinned, expanded app offers its focus rule; mic ducking shows a way to turn it off.
        snap.solo = None;
        snap.mic_ducking = true;
        settings.focus_rules.push(crate::settings::FocusRule {
            key: player.clone(),
            name: player_name.into(),
            keep_percent: 30,
            mute: false,
        });
        let (width, frame) = render_with(&snap, &mut settings, std::slice::from_ref(&player), false);
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        for expected in [
            format!("Lower {player_name} while another app is in front"),
            format!("{player_name} keeps this percent of its volume in the background"),
            format!("{player_name} output device"),
            "Turn off microphone ducking".to_owned(),
        ] {
            assert!(names.contains(&expected.as_str()), "missing {expected}: {names:?}");
        }
        assert_fits("focus and ducking", width, &frame);

        settings
            .pinned_devices
            .push(crate::audio::preferences::PinnedDevice { id: "gone".into(), name: "Bluetooth Headphones".into() });
        let mut devices = device_snapshot();
        devices.solo = None;
        let (width, frame) = render_with(&devices, &mut settings, &[], true);
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(names.contains(&format!("Pin {LONG_DEVICE} for output cycling").as_str()), "{names:?}");
        assert!(names.contains(&"Unpin Bluetooth Headphones"), "a disconnected pin can be removed: {names:?}");
        assert_fits("devices", width, &frame);
    }

    fn named_widgets(frame: &Frame) -> Vec<(&str, bool)> {
        frame.widgets.iter().map(|w| (w.name.as_str(), w.disabled)).collect()
    }

    fn pin(key: &AppKey, name: &str) -> PinnedApp {
        PinnedApp { key: key.clone(), name: name.into(), exe_path: None, aumid: None }
    }

    #[test]
    fn custom_names_and_order_controls_are_named_disabled_at_the_ends_and_fit() {
        use crate::audio::preferences::AppName;
        let (player, other) = (AppKey::Exe(r"c:\apps\player.exe".into()), AppKey::Exe(r"c:\apps\other.exe".into()));
        let player_name = "A Media Player With A Remarkably Long Display Name";
        let mut snap = snapshot();
        snap.apps.push(app(other.clone(), "Other"));
        let mut settings =
            Settings { pinned_apps: vec![pin(&player, player_name), pin(&other, "Other")], ..Default::default() };
        settings.app_names.push(AppName { key: player.clone(), name: "Player".into() });

        let (width, frame) = render_with(&snap, &mut settings, &[player.clone(), other.clone()], false);
        let widgets = named_widgets(&frame);
        let has = |name: &str, disabled: bool| widgets.contains(&(name, disabled));
        assert!(
            frame.widgets.iter().any(|w| w.name.starts_with("Player, ")),
            "the custom name replaces the reported one: {widgets:?}"
        );
        assert!(!frame.widgets.iter().any(|w| w.name.starts_with(player_name) && w.name.contains("details")));
        assert!(has(&format!("Display name for {player_name}"), false), "{widgets:?}");
        assert!(has(&format!("Reset the name of {player_name}"), false), "a renamed app can be reset");
        assert!(has("Reset the name of Other", true), "an app with no custom name has nothing to reset");
        assert!(has("Move Player up", true) && has("Move Player down", false), "the first pin can only move down");
        assert!(has("Move Other up", false) && has("Move Other down", true), "the last pin can only move up");
        assert_fits("rename and order", width, &frame);
    }

    #[test]
    fn typing_a_name_and_pressing_enter_renames_the_app_and_reset_clears_it() {
        use egui::{Event, Key, Modifiers, PointerButton};
        let player = AppKey::Exe(r"c:\apps\player.exe".into());
        let player_name = "A Media Player With A Remarkably Long Display Name";
        let snap = snapshot();
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let (audio, meters) = (AudioHandle::detached(), Meters::default());
        let (mut icons, mut state) = (IconService::detached(), MixerState::default());
        let settings = std::cell::RefCell::new(Settings::default());
        state.expanded.insert(player.clone());
        let mut frame = |events: Vec<Event>| {
            harness.run_with_events(width, 900.0, events, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings.borrow_mut(),
                    icons: &mut icons,
                };
                show(ui, &mut state, &mut cx);
            })
        };
        let centre = |frame: &Frame, name: &str| {
            frame.widgets.iter().find(|w| w.name == name).and_then(|w| w.bounds).expect(name).center()
        };
        let click = |pos: egui::Pos2, pressed: bool| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ]
        };
        let field = format!("Display name for {player_name}");

        let first = frame(Vec::new());
        let pos = centre(&first, &field);
        frame(click(pos, true));
        frame(click(pos, false));
        frame(vec![Event::Text("My Player".into())]);
        for pressed in [true, false] {
            frame(vec![Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        let after = frame(Vec::new());
        assert!(after.widgets.iter().any(|w| w.name.starts_with("My Player, ")), "the row shows the new name");
        assert_eq!(
            settings.borrow().app_names,
            vec![crate::audio::preferences::AppName { key: player.clone(), name: "My Player".into() }]
        );

        let reset = centre(&after, &format!("Reset the name of {player_name}"));
        frame(click(reset, true));
        frame(click(reset, false));
        let cleared = frame(Vec::new());
        assert!(settings.borrow().app_names.is_empty(), "Reset removes the custom name");
        let names: Vec<&str> = cleared.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(names.iter().any(|n| n.starts_with(player_name)), "the row is back to the reported name: {names:?}");
        assert!(!names.iter().any(|n| n.starts_with("My Player")));
    }

    #[test]
    fn pinned_output_cycle_buttons_are_named_and_fit_for_connected_and_missing_devices() {
        let mut settings = Settings {
            pinned_devices: vec![
                crate::audio::preferences::PinnedDevice { id: "out".into(), name: LONG_DEVICE.into() },
                crate::audio::preferences::PinnedDevice { id: "gone".into(), name: "Bluetooth Headphones".into() },
            ],
            ..Default::default()
        };
        let (width, frame) = render_with(&device_snapshot(), &mut settings, &[], true);
        let widgets = named_widgets(&frame);
        let has = |name: &str, disabled: bool| widgets.contains(&(name, disabled));
        assert!(has(&format!("Cycle {LONG_DEVICE} earlier"), true), "the first pin can't go earlier: {widgets:?}");
        assert!(has(&format!("Cycle {LONG_DEVICE} later"), false));
        assert!(has("Cycle Bluetooth Headphones earlier", false), "{widgets:?}");
        assert!(has("Cycle Bluetooth Headphones later", true), "the last pin can't go later");
        assert_fits("cycle order", width, &frame);
    }

    fn device_snapshot() -> AudioSnapshot {
        let mut snap = snapshot();
        snap.device_states = vec![DeviceState {
            flow: Flow::Output,
            info: device("out", LONG_DEVICE),
            state: Ok(endpoint("out", LONG_DEVICE, 1.0)),
        }];
        snap
    }

    #[test]
    fn devices_view_has_the_properties_section_and_fits() {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let (snap, audio, meters) = (device_snapshot(), AudioHandle::detached(), Meters::default());
        let (mut settings, mut icons, mut state) =
            (Settings::default(), IconService::detached(), MixerState::default());
        let frame = harness.run(width, 600.0, |ui| {
            let mut cx = MixerCtx {
                audio: &audio,
                snap: &snap,
                meters: &meters,
                look: &look,
                settings: &mut settings,
                icons: &mut icons,
            };
            show_devices(ui, &mut state, &mut cx);
        });
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        assert!(names.contains(&"Balance and sound properties"), "properties section missing: {names:?}");
        assert_fits("devices view", width, &frame);
        assert!(unnamed(&frame.widgets).is_empty(), "unnamed controls: {:?}", unnamed(&frame.widgets));
    }

    #[test]
    fn sound_property_controls_are_named_and_fit_at_minimum_width() {
        let harness = Harness::new(Density::Comfortable);
        let look = harness.look;
        let width = MIN_WIDTH - 2.0 * look.m.pad;
        let (snap, audio, meters) = (device_snapshot(), AudioHandle::detached(), Meters::default());
        let (mut settings, mut icons, mut state) =
            (Settings::default(), IconService::detached(), MixerState::default());
        let ep = endpoint("out", LONG_DEVICE, 1.0);
        let frame = harness.run(width, 900.0, |ui| {
            let cx = MixerCtx {
                audio: &audio,
                snap: &snap,
                meters: &meters,
                look: &look,
                settings: &mut settings,
                icons: &mut icons,
            };
            endpoint_balance(ui, &mut state, &cx, &ep);
            sound_properties(ui, &cx, Flow::Output, &ep);
        });
        let names: Vec<_> = frame.widgets.iter().map(|w| w.name.as_str()).collect();
        for expected in
            ["Open Windows sound settings", "Open mono audio settings", "HDMI-1 (NVIDIA High Definition Audio) balance"]
        {
            assert!(names.contains(&expected), "missing '{expected}' in {names:?}");
        }
        assert_fits("sound properties", width, &frame);
    }

    #[test]
    fn expanded_devices_view_with_mono_stereo_and_error_states_fits_and_operates() {
        use crate::audio::properties::DeviceProperties;

        for density in [Density::Comfortable, Density::Compact] {
            let harness = Harness::new(density);
            let look = harness.look;
            let width = MIN_WIDTH - 2.0 * look.m.pad;
            let height = 440.0;
            let mut snap = snapshot();
            snap.outputs = vec![
                DeviceInfo { id: "out-stereo".into(), name: LONG_DEVICE.into(), is_default: true },
                DeviceInfo { id: "out-mono".into(), name: "Mono Speaker Dock".into(), is_default: false },
                DeviceInfo { id: "out-err".into(), name: "Disconnected Optical Output".into(), is_default: false },
            ]
            .into();
            snap.inputs = vec![
                DeviceInfo { id: "in-mono".into(), name: LONG_MIC.into(), is_default: true },
                DeviceInfo { id: "in-stereo".into(), name: "Studio Stereo Line In".into(), is_default: false },
            ]
            .into();
            snap.device_states = vec![
                DeviceState {
                    flow: Flow::Output,
                    info: snap.outputs[0].clone(),
                    state: Ok(EndpointState {
                        id: "out-stereo".into(),
                        name: LONG_DEVICE.into(),
                        volume: 0.8,
                        muted: false,
                        balance: Some(0.4),
                    }),
                },
                DeviceState {
                    flow: Flow::Output,
                    info: snap.outputs[1].clone(),
                    state: Ok(EndpointState {
                        id: "out-mono".into(),
                        name: "Mono Speaker Dock".into(),
                        volume: 0.6,
                        muted: false,
                        balance: None,
                    }),
                },
                DeviceState {
                    flow: Flow::Output,
                    info: snap.outputs[2].clone(),
                    state: Err("Device unavailable: 0x88890004".into()),
                },
                DeviceState {
                    flow: Flow::Input,
                    info: snap.inputs[0].clone(),
                    state: Ok(EndpointState {
                        id: "in-mono".into(),
                        name: LONG_MIC.into(),
                        volume: 0.5,
                        muted: false,
                        balance: None,
                    }),
                },
                DeviceState {
                    flow: Flow::Input,
                    info: snap.inputs[1].clone(),
                    state: Ok(EndpointState {
                        id: "in-stereo".into(),
                        name: "Studio Stereo Line In".into(),
                        volume: 0.7,
                        muted: false,
                        balance: Some(-0.25),
                    }),
                },
            ];
            std::sync::Arc::make_mut(&mut snap.properties).insert(
                "out-mono".into(),
                DeviceProperties {
                    default_format: Err("Exclusive mode active".into()),
                    mix_format: Err("Mix format unavailable".into()),
                    enhancements: Err("Property unavailable".into()),
                    spatial: Err("Spatial audio state unavailable on this endpoint.".into()),
                },
            );

            let (audio, meters) = (AudioHandle::detached(), Meters::default());
            let (mut settings, mut icons, mut state) =
                (Settings::default(), IconService::detached(), MixerState::default());

            // Expand all 4 "Balance and sound properties" collapsing sections inside the cards via Tab + Space.
            let _ = harness.run(width, height, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show_devices(ui, &mut state, &mut cx);
            });
            let mut opened = 0;
            for _ in 0..40 {
                let frame = harness.send_key(width, height, Key::Tab, egui::Modifiers::NONE, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show_devices(ui, &mut state, &mut cx);
                });
                if frame.widgets.iter().any(|w| w.focused && w.name == "Balance and sound properties") {
                    let _ = harness.send_key(width, height, Key::Space, egui::Modifiers::NONE, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        show_devices(ui, &mut state, &mut cx);
                    });
                    opened += 1;
                    if opened == 4 {
                        break;
                    }
                }
            }
            assert_eq!(opened, 4, "all 4 Balance and sound properties headers must be reachable and expandable");

            let frame = harness.run(width, height, |ui| {
                let mut cx = MixerCtx {
                    audio: &audio,
                    snap: &snap,
                    meters: &meters,
                    look: &look,
                    settings: &mut settings,
                    icons: &mut icons,
                };
                show_devices(ui, &mut state, &mut cx);
            });
            assert_fits(&format!("expanded devices view ({density:?})"), width, &frame);
            assert!(unnamed(&frame.widgets).is_empty(), "unnamed controls: {:?}", unnamed(&frame.widgets));
            let unavailable_count =
                frame.widgets.iter().filter(|w| w.name == "Balance: unavailable (not stereo)").count();
            assert_eq!(unavailable_count, 2, "both mono output and mono input must expose unavailable balance text");
            assert!(
                frame.widgets.iter().any(|w| w.name.contains("Default format unavailable: Exclusive mode active")),
                "error property text must be present"
            );

            // Shift+Tab back up until the top stereo balance slider is focused and inside the viewport,
            // then double-click off-center so only double_clicked() recenters it to 0.0.
            let mut bal_rect = None;
            for _ in 0..24 {
                let f = harness.send_key(width, height, Key::Tab, egui::Modifiers::SHIFT, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show_devices(ui, &mut state, &mut cx);
                });
                if let Some(w) = f.widgets.iter().find(|w| w.focused && w.name == format!("{LONG_DEVICE} balance")) {
                    bal_rect = w.bounds;
                    break;
                }
            }
            let bal_rect = bal_rect.expect("stereo balance slider bounds in viewport");
            let click_pos = pos2(bal_rect.left() + bal_rect.width() * 0.75, bal_rect.center().y);
            for pressed in [true, false, true, false] {
                let _ = harness.run_with_events(
                    width,
                    height,
                    vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        show_devices(ui, &mut state, &mut cx);
                    },
                );
            }
            assert_eq!(
                state.value(&Target::Balance(Ctl::Device("out-stereo".into())), 0.4),
                0.0,
                "double-clicking stereo balance slider must recenter it to 0.0"
            );
        }
    }

    #[test]
    fn keyboard_tab_shift_tab_and_slider_keys_keep_focus_visible_in_mixer_and_devices() {
        for density in [Density::Comfortable, Density::Compact] {
            for (window_width, height) in [(MIN_WIDTH, 440.0), (480.0, 720.0)] {
                let harness = Harness::new(density);
                let look = harness.look;
                let width = window_width - 2.0 * look.m.pad;
                let mut snap = device_snapshot();
                snap.apps = (0..14)
                    .map(|i| {
                        let mut entry =
                            app(AppKey::Exe(format!(r"c:\apps\app_{i}.exe")), &format!("Application Number {i}"));
                        entry.balance = BalanceState::Uniform(0.0);
                        entry
                    })
                    .collect();
                let (audio, meters) = (AudioHandle::detached(), Meters::default());
                let (mut settings, mut icons, mut state) =
                    (Settings::default(), IconService::detached(), MixerState::default());
                settings.pinned_apps.push(offline_pin());
                state.expanded.insert(AppKey::Exe(r"c:\apps\app_6.exe".into()));

                let _ = harness.run(width, height, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    let _ = show(ui, &mut state, &mut cx);
                });

                // Tab forward through the offline pin and all live app rows to the last live app at the bottom.
                let mut reached_unpin = false;
                let mut reached_last_live_app = false;
                for _ in 0..80 {
                    let frame = harness.send_key(width, height, Key::Tab, egui::Modifiers::NONE, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        let _ = show(ui, &mut state, &mut cx);
                    });
                    let focused = frame.widgets.iter().find(|w| w.focused && is_interactive(w.role));
                    if let Some(widget) = focused {
                        if let Some(b) = widget.bounds {
                            assert!(
                                b.min.y >= -1.0 && b.max.y <= height + 1.0,
                                "focused control '{}' off-screen at {b:?} in {width}x{height} ({density:?})",
                                widget.name
                            );
                        }
                        if widget.name == "Unpin Gone App With A Rather Long Display Name" {
                            reached_unpin = true;
                        }
                        if widget.name == "Application Number 13 volume" {
                            reached_last_live_app = true;
                            break;
                        }
                    }
                }
                assert!(reached_unpin, "Tab traversal in Mixer must reach the offline pin control");
                assert!(reached_last_live_app, "Tab traversal in Mixer must reach the bottom live app row");

                // Shift+Tab backward all the way back to the first app volume slider.
                let mut reached_first_app = false;
                for _ in 0..80 {
                    let frame = harness.send_key(width, height, Key::Tab, egui::Modifiers::SHIFT, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        let _ = show(ui, &mut state, &mut cx);
                    });
                    let focused = frame.widgets.iter().find(|w| w.focused && is_interactive(w.role));
                    if let Some(widget) = focused {
                        if let Some(b) = widget.bounds {
                            assert!(
                                b.min.y >= -1.0 && b.max.y <= height + 1.0,
                                "Shift+Tab focused control '{}' off-screen at {b:?} in {width}x{height} ({density:?})",
                                widget.name
                            );
                        }
                        if widget.name == "Application Number 0 volume" {
                            reached_first_app = true;
                            break;
                        }
                    }
                }
                assert!(reached_first_app, "Shift+Tab traversal must return to the top app volume slider");

                // Exercise slider keyboard keys (Home, ArrowRight, PageUp, End, ArrowLeft, PageDown)
                // while Application Number 0 volume slider is focused.
                let target = Target::Volume(Ctl::App(AppKey::Exe(r"c:\apps\app_0.exe".into())));
                let mut key_step = |k: Key| -> f32 {
                    let _ = harness.send_key(width, height, k, egui::Modifiers::NONE, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        let _ = show(ui, &mut state, &mut cx);
                    });
                    state.value(&target, 1.0)
                };
                assert!((key_step(Key::Home) - 0.0).abs() < 0.005);
                assert!((key_step(Key::ArrowRight) - 0.01).abs() < 0.005);
                assert!((key_step(Key::PageUp) - 0.11).abs() < 0.005);
                assert!((key_step(Key::End) - 1.0).abs() < 0.005);
                assert!((key_step(Key::ArrowLeft) - 0.99).abs() < 0.005);
                assert!((key_step(Key::PageDown) - 0.89).abs() < 0.005);

                // Exercise Tab, Space (on CollapsingHeader), and Shift+Tab inside show_devices.
                let dev_harness = Harness::new(density);
                let dev_look = dev_harness.look;
                let mut dev_state = MixerState::default();
                let _ = dev_harness.run(width, height, |ui| {
                    let mut cx = MixerCtx {
                        audio: &audio,
                        snap: &snap,
                        meters: &meters,
                        look: &dev_look,
                        settings: &mut settings,
                        icons: &mut icons,
                    };
                    show_devices(ui, &mut dev_state, &mut cx);
                });
                let mut reached_mono_settings = false;
                for _ in 0..24 {
                    let frame = dev_harness.send_key(width, height, Key::Tab, egui::Modifiers::NONE, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &dev_look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        show_devices(ui, &mut dev_state, &mut cx);
                    });
                    if let Some(widget) = frame.widgets.iter().find(|w| w.focused && is_interactive(w.role)) {
                        if let Some(b) = widget.bounds {
                            assert!(
                                b.min.y >= -1.0 && b.max.y <= height + 1.0,
                                "Devices focused control '{}' off-screen at {b:?} in {width}x{height} ({density:?})",
                                widget.name
                            );
                        }
                        if widget.name == "Balance and sound properties" {
                            let _ = dev_harness.send_key(width, height, Key::Space, egui::Modifiers::NONE, |ui| {
                                let mut cx = MixerCtx {
                                    audio: &audio,
                                    snap: &snap,
                                    meters: &meters,
                                    look: &dev_look,
                                    settings: &mut settings,
                                    icons: &mut icons,
                                };
                                show_devices(ui, &mut dev_state, &mut cx);
                            });
                        }
                        if widget.name == "Open mono audio settings" {
                            reached_mono_settings = true;
                        }
                    }
                }
                assert!(reached_mono_settings, "Tab + Space in Devices must reach Open mono audio settings");
                for _ in 0..16 {
                    let frame = dev_harness.send_key(width, height, Key::Tab, egui::Modifiers::SHIFT, |ui| {
                        let mut cx = MixerCtx {
                            audio: &audio,
                            snap: &snap,
                            meters: &meters,
                            look: &dev_look,
                            settings: &mut settings,
                            icons: &mut icons,
                        };
                        show_devices(ui, &mut dev_state, &mut cx);
                    });
                    if let Some(widget) = frame.widgets.iter().find(|w| w.focused && is_interactive(w.role))
                        && let Some(b) = widget.bounds
                    {
                        assert!(
                            b.min.y >= -1.0 && b.max.y <= height + 1.0,
                            "Devices Shift+Tab focused control '{}' off-screen at {b:?} in {width}x{height} ({density:?})",
                            widget.name
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod control_failure_tests {
    use super::*;

    #[test]
    fn failed_control_removes_matching_override_but_keeps_newer_distinct_value() {
        let mut state = MixerState::default();
        let target = Target::Volume(Ctl::Device("device".into()));
        state.hold(target.clone(), 0.7);
        state.clear_unconfirmed_control(&Command::SetDeviceVolume { id: "device".into(), volume: 0.5 });
        assert_eq!(state.value(&target, 0.2), 0.7);
        state.clear_unconfirmed_control(&Command::SetDeviceVolume { id: "device".into(), volume: 0.7 });
        assert_eq!(state.value(&target, 0.2), 0.2);
    }
}
