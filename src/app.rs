//! Application lifecycle: wires the audio engine, tray, backdrop, settings and
//! views together, and owns the single shutdown path.

use crate::audio::{AudioHandle, NoticeLevel};
use crate::platform::backdrop::{self, Applied, BackdropRejection, BackdropRetryKey, Support};
use crate::platform::exit_request::ExitListener;
use crate::platform::fonts;
use crate::platform::foreground::ForegroundWatch;
use crate::platform::hotkeys::{HotkeyEvent, HotkeyService};
use crate::platform::icons::IconService;
use crate::platform::startup::{self, LoginState};
use crate::platform::sysprefs::SystemPrefs;
use crate::platform::tray::{Tray, TrayAction};
use crate::platform::window::{self, Hwnd};
use crate::settings::{Accent, Backdrop, Settings, SettingsStore, ThemeMode, WindowGeometry};
use crate::ui::hotkey_editor::HotkeyEditor;
use crate::ui::toasts::{Toast, ToastExpiry, draw_toasts, push_toast};
use crate::ui::{GlassStatus, Look, mixer, settings_view, theme};
use crossbeam_channel::Receiver;
use egui::{CornerRadius, Margin, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(800);
const SAVE_RETRY_INITIAL: Duration = Duration::from_secs(2);
const SAVE_RETRY_MAX: Duration = Duration::from_secs(30);
const PREFS_INTERVAL: Duration = Duration::from_secs(30);

struct SaveSchedule {
    due: Option<Instant>,
    retry: Duration,
    failed: bool,
}

impl Default for SaveSchedule {
    fn default() -> Self {
        Self { due: None, retry: SAVE_RETRY_INITIAL, failed: false }
    }
}

impl SaveSchedule {
    fn mark_dirty(&mut self, now: Instant) {
        if self.due.is_none() {
            self.due = Some(now + SAVE_DEBOUNCE);
        }
    }

    fn success(&mut self) {
        *self = Self::default();
    }

    fn failure(&mut self, now: Instant) -> bool {
        self.due = Some(now + self.retry);
        self.retry = (self.retry * 2).min(SAVE_RETRY_MAX);
        !std::mem::replace(&mut self.failed, true)
    }
}

/// Meters repaint the window on every change. A software renderer rasterizes
/// each frame on the CPU, so at meter rates the controls themselves would lag.
fn meters_wanted(shown: bool, show_meters: bool, software_renderer: bool) -> bool {
    shown && show_meters && !software_renderer
}

#[derive(Clone, Copy)]
struct GlassPolicy {
    key: BackdropRetryKey,
    support: Support,
    force_opaque: bool,
    transparency: bool,
}

impl GlassPolicy {
    fn status(self, rejection: &BackdropRejection) -> GlassStatus {
        if !self.key.glass {
            GlassStatus::TurnedOff
        } else if self.force_opaque {
            GlassStatus::RendererFallback
        } else if self.key.high_contrast {
            GlassStatus::HighContrast
        } else if !self.transparency {
            GlassStatus::TransparencyOff
        } else if self.support == Support::None {
            GlassStatus::Unsupported
        } else if !rejection.may_try(self.key) {
            GlassStatus::Rejected
        } else {
            GlassStatus::Active
        }
    }

    /// A missing window leaves the last applied request unchanged.
    fn apply_if_changed(
        self,
        rejection: &mut BackdropRejection,
        last: &mut Option<(Option<Backdrop>, bool)>,
        dark: bool,
        apply: impl FnOnce(Option<Backdrop>) -> Option<Applied>,
    ) -> Option<Applied> {
        rejection.reset_for(self.key);
        let requested = (self.status(rejection) == GlassStatus::Active).then_some(self.key.backdrop);
        if *last == Some((requested, dark)) {
            return None;
        }
        let applied = apply(requested)?;
        if requested.is_some() {
            rejection.record(self.key, applied);
        }
        // A retry key change can allow another attempt before the next solid frame.
        *last = (requested.is_none() || applied.glass).then_some((requested, dark));
        Some(applied)
    }
}

mod preview;

#[derive(Clone)]
pub enum Profile {
    Live(SettingsStore),
    /// Explicit, service-free preview. No path exists to load from or save to.
    Preview {
        pattern: bool,
        scale: Option<f32>,
        replay: bool,
        simulate: Simulate,
    },
}

/// Windows preferences that the preview pretends to see. The system itself is never changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Simulate {
    pub high_contrast: bool,
    pub no_animations: bool,
    pub no_transparency: bool,
    /// A Windows version without system backdrops.
    pub no_backdrop: bool,
}

impl Profile {
    fn store(&self) -> Option<&SettingsStore> {
        match self {
            Self::Live(store) => Some(store),
            Self::Preview { .. } => None,
        }
    }

    fn system_prefs(&self) -> SystemPrefs {
        let prefs = SystemPrefs::read();
        let Self::Preview { simulate, .. } = *self else { return prefs };
        SystemPrefs {
            transparency: prefs.transparency && !simulate.no_transparency,
            animations: prefs.animations && !simulate.no_animations,
            high_contrast: prefs.high_contrast || simulate.high_contrast,
            build: if simulate.no_backdrop { 19045 } else { prefs.build },
            ..prefs
        }
    }
}

#[derive(Clone)]
pub struct StartOptions {
    pub profile: Profile,
    pub settings: Settings,
    pub load_error: Option<String>,
    /// Start with only the tray icon.
    pub hidden: bool,
    pub restored_position: Option<(i32, i32)>,
    /// The fallback renderer uses a solid surface when OpenGL initialization fails.
    pub force_opaque: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Mixer,
    Devices,
    Presets,
    Settings,
}

/// Logs the renderer and graphics adapter in use. Returns whether frames are
/// rendered in software (WARP, the "Microsoft Basic Render Driver"), and a
/// description for the diagnostic report.
fn log_renderer(cc: &eframe::CreationContext<'_>) -> (bool, String) {
    if let Some(state) = &cc.wgpu_render_state {
        let info = state.adapter.get_info();
        log::info!(
            "renderer: wgpu fallback, {:?} on \"{}\" ({:?}, driver {} {})",
            info.backend,
            info.name,
            info.device_type,
            info.driver,
            info.driver_info
        );
        for adapter in &state.available_adapters {
            let a = adapter.get_info();
            log::debug!("available wgpu adapter: {:?} \"{}\" ({:?})", a.backend, a.name, a.device_type);
        }
        let software = info.device_type == eframe::egui_wgpu::wgpu::DeviceType::Cpu;
        if software {
            log::info!("software rendering: level meters are paused");
        }
        (software, format!("wgpu fallback, {:?} on \"{}\" ({:?})", info.backend, info.name, info.device_type))
    } else {
        if cc.gl.is_some() {
            log::info!("renderer: OpenGL (glow)");
        }
        (false, "OpenGL (glow)".to_owned())
    }
}

pub struct MixerApp {
    audio: AudioHandle,
    icons: IconService,
    hotkeys: Option<HotkeyService>,
    hotkey_editor: HotkeyEditor,
    preset_editor: crate::ui::presets::PresetEditor,
    last_hotkey_errors: Vec<String>,
    profile: Profile,
    replay: Option<Receiver<egui::Event>>,
    settings: Settings,
    settings_seen: Settings,
    save_schedule: SaveSchedule,
    prefs: SystemPrefs,
    prefs_checked: Instant,
    support: Support,
    backdrop_key: Option<(Option<Backdrop>, bool)>,
    check_backdrop_on_show: bool,
    applied: Option<Applied>,
    backdrop_rejection: BackdropRejection,
    hwnd: Option<Hwnd>,
    appearance_watch: Option<window::AppearanceWatch>,
    caption: Option<crate::platform::caption::Caption>,
    tray: Option<Tray>,
    tray_rx: Receiver<TrayAction>,
    exit_listener: Option<ExitListener>,
    view: View,
    view_shown: View,
    mixer: mixer::MixerState,
    login: LoginState,
    toasts: Vec<Toast>,
    confirm_route_reset: bool,
    foreground: Option<ForegroundWatch>,
    transfer_ui: settings_view::TransferUi,
    /// Settings from a confirmed import, applied at the start of the next frame so
    /// every part of the app picks up the change the way it does for any setting.
    import_to_apply: Option<Settings>,
    exiting: bool,
    has_icon_font: bool,
    look: Look,
    style_key: Option<(Look, bool)>,
    shut_down: bool,
    /// Started with `--minimized`: hide once eframe has shown the (cloaked) window.
    pending_start_hide: bool,
    force_opaque: bool,
    software_renderer: bool,
    renderer: String,
    /// Warnings and errors shown to the user, for the diagnostic report.
    recent_notices: std::collections::VecDeque<crate::diagnostics::RecentNotice>,
    #[cfg(debug_assertions)]
    dev_exit_at: Option<Instant>,
}

impl MixerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: StartOptions) -> Self {
        let (software_renderer, renderer) = log_renderer(cc);
        let ctx = cc.egui_ctx.clone();
        let has_icon_font = fonts::install(&ctx, opts.settings.typeface);
        let hwnd = cc.window_handle().ok().and_then(|h| match h.as_raw() {
            RawWindowHandle::Win32(w) => Some(Hwnd(w.hwnd.get())),
            _ => None,
        });
        if let (Some(h), Some((x, y))) = (hwnd, opts.restored_position)
            && let Err(e) = window::set_outer_position(h, x, y)
        {
            log::warn!("couldn't restore the window position: {e}");
        }

        let live = opts.profile.store().is_some();
        if let Profile::Preview { scale: Some(scale), .. } = opts.profile {
            let native = cc.winit_window().map_or(1.0, |w| w.scale_factor() as f32);
            ctx.set_zoom_factor(scale / native);
        }
        let audio = match opts.profile.store() {
            Some(store) => AudioHandle::start_with_profile(store.path().parent().map(std::path::Path::to_path_buf)),
            None => preview::audio(),
        };
        audio.send(crate::audio::Command::SetPresetRules(opts.settings.presets.clone()));
        send_audio_preferences(&audio, &opts.settings);
        {
            let ctx = ctx.clone();
            audio.add_listener(move || ctx.request_repaint());
        }
        let icons = if live {
            let ctx = ctx.clone();
            IconService::start(move || ctx.request_repaint())
        } else {
            IconService::detached()
        };
        let (tray_tx, tray_rx) = crossbeam_channel::unbounded();
        // `--exit` (used by the uninstaller) takes the same path as the tray's Exit.
        let exit_listener = if live {
            let (tx, ctx) = (tray_tx.clone(), ctx.clone());
            ExitListener::start(move || {
                let _ = tx.send(TrayAction::Exit);
                ctx.request_repaint();
            })
        } else {
            None
        };
        let mut toasts = Vec::new();
        let tray = match hwnd.filter(|_| live) {
            Some(h) => match Tray::create(h, audio.clone(), tray_tx, ctx.clone()) {
                Ok(t) => Some(t),
                Err(e) => {
                    log::error!("tray icon unavailable: {e}");
                    toasts.push(Toast {
                        level: NoticeLevel::Error,
                        text: "The tray icon couldn't be created, so closing the window will exit.".into(),
                        expiry: ToastExpiry::new(Duration::from_secs(10)),
                    });
                    None
                }
            },
            None => None,
        };
        // The show/hide shortcut must never hide the only way back to the UI.
        let hotkeys = if tray.is_some() {
            hwnd.and_then(|_| match HotkeyService::start(audio.clone(), ctx.clone()) {
                Ok(service) => {
                    // A start-hidden window is cloaked until its first frame; a show
                    // request before then would be lost, so register after hiding.
                    if !opts.hidden
                        && let Err(e) = service.configure(&opts.settings.hotkeys, opts.settings.hotkey_step)
                    {
                        log::warn!("global shortcut setup: {e}");
                    }
                    Some(service)
                }
                Err(e) => {
                    log::warn!("global shortcuts unavailable: {e}");
                    None
                }
            })
        } else {
            None
        };
        // Never strand the user with no window and no tray icon.
        let start_hidden = opts.hidden && tray.is_some();
        if opts.hidden
            && tray.is_none()
            && let Some(h) = hwnd
        {
            window::show(h);
        }
        if start_hidden && let Some(h) = hwnd {
            window::set_cloaked(h, true);
        }

        let prefs = opts.profile.system_prefs();
        let support = Support::for_build(prefs.build);
        log::info!(
            "Windows build {}, backdrop support {:?}, dark={}, transparency={}, animations={}, high contrast={}",
            prefs.build,
            support,
            prefs.dark,
            prefs.transparency,
            prefs.animations,
            prefs.high_contrast
        );
        let look = Look {
            p: theme::palette(true, false, opts.settings.accent, false),
            m: theme::metrics(opts.settings.density),
            icons: has_icon_font,
            tracking: opts.settings.typeface == crate::settings::Typeface::Polaris,
        };
        let mut app = Self {
            audio,
            icons,
            hotkeys,
            hotkey_editor: HotkeyEditor::default(),
            preset_editor: crate::ui::presets::PresetEditor::default(),
            last_hotkey_errors: Vec::new(),
            replay: matches!(opts.profile, Profile::Preview { replay: true, .. }).then(|| preview::replay(ctx.clone())),
            profile: opts.profile,
            settings: opts.settings.clone(),
            settings_seen: opts.settings,
            save_schedule: SaveSchedule::default(),
            prefs,
            prefs_checked: Instant::now(),
            support,
            backdrop_key: None,
            check_backdrop_on_show: hwnd.is_some() && support == Support::Full,
            applied: None,
            backdrop_rejection: BackdropRejection::default(),
            hwnd,
            appearance_watch: hwnd.and_then(|h| window::AppearanceWatch::attach(h, ctx.clone())),
            caption: hwnd.and_then(|h| crate::platform::caption::Caption::attach(h, ctx.clone())),
            tray,
            tray_rx,
            exit_listener,
            view: View::Mixer,
            view_shown: View::Mixer,
            mixer: mixer::MixerState::default(),
            login: if live { startup::state() } else { LoginState::Disabled },
            toasts,
            confirm_route_reset: false,
            foreground: None,
            transfer_ui: settings_view::TransferUi::default(),
            import_to_apply: None,
            exiting: false,
            has_icon_font,
            look,
            style_key: None,
            shut_down: false,
            pending_start_hide: start_hidden,
            force_opaque: opts.force_opaque,
            software_renderer,
            renderer,
            recent_notices: std::collections::VecDeque::new(),
            #[cfg(debug_assertions)]
            dev_exit_at: std::env::var_os("GLASS_MIXER_DEV_PROFILE")
                .and_then(|_| std::env::var("GLASS_MIXER_DEV_EXIT_AFTER_MS").ok())
                .and_then(|value| value.parse::<u64>().ok())
                .map(|ms| Instant::now() + Duration::from_millis(ms)),
        };
        if let Some(err) = opts.load_error {
            app.toast(NoticeLevel::Warning, err);
        }
        app.refresh_look(&ctx);
        app.update_foreground_watch();
        app
    }

    fn effective_dark(&self) -> bool {
        match self.settings.theme {
            ThemeMode::System => self.prefs.dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }

    fn backdrop_retry_key(&self) -> BackdropRetryKey {
        BackdropRetryKey {
            glass: self.settings.glass,
            backdrop: self.settings.backdrop,
            theme: self.settings.theme,
            dark: self.prefs.dark,
            high_contrast: self.prefs.high_contrast,
            build: self.prefs.build,
        }
    }

    fn glass_policy(&self) -> GlassPolicy {
        GlassPolicy {
            key: self.backdrop_retry_key(),
            support: self.support,
            force_opaque: self.force_opaque,
            transparency: self.prefs.transparency,
        }
    }

    fn glass_status(&self) -> GlassStatus {
        self.glass_policy().status(&self.backdrop_rejection)
    }

    /// Applies the backdrop and egui style when anything affecting them changed.
    fn refresh_look(&mut self, ctx: &egui::Context) {
        let dark = self.effective_dark() || self.prefs.high_contrast;
        if let Some(applied) = self.glass_policy().apply_if_changed(
            &mut self.backdrop_rejection,
            &mut self.backdrop_key,
            dark,
            |requested| self.hwnd.map(|h| backdrop::apply(h, self.support, requested, dark)),
        ) {
            log::info!("backdrop applied: {applied:?}");
            self.applied = Some(applied);
        }
        let glass = self.applied.is_some_and(|a| a.glass);
        let look = Look {
            p: theme::styled_palette(self.settings.style, dark, glass, self.settings.accent, self.prefs.high_contrast),
            m: theme::metrics(self.settings.density),
            icons: self.has_icon_font,
            tracking: self.settings.typeface == crate::settings::Typeface::Polaris,
        };
        if apply_style_if_changed(ctx, &mut self.style_key, look, self.prefs.animations) {
            if let Some(h) = self.hwnd {
                backdrop::set_border(h, self.support, &look.p);
            }
            if let Some(tray) = self.tray.as_ref() {
                tray.set_palette(tray_palette(&look.p, dark, self.settings.accent, self.prefs.high_contrast));
            }
        }
        self.look = look;
    }

    fn mark_dirty(&mut self) {
        if self.profile.store().is_some() {
            self.save_schedule.mark_dirty(Instant::now());
        }
    }

    fn save_if_due(&mut self, ctx: &egui::Context, force: bool) {
        let Some(store) = self.profile.store() else { return };
        let (wait, error) = flush_save_if_due(store, &self.settings, &mut self.save_schedule, Instant::now(), force);
        if let Some(delay) = wait
            && !force
        {
            ctx.request_repaint_after(delay);
        }
        if let Some(msg) = error {
            self.toast(NoticeLevel::Error, msg);
        }
    }
}

fn flush_save_if_due(
    store: &SettingsStore,
    settings: &Settings,
    schedule: &mut SaveSchedule,
    now: Instant,
    force: bool,
) -> (Option<Duration>, Option<String>) {
    let Some(due) = schedule.due else { return (None, None) };
    if !force && now < due {
        return (Some(due - now), None);
    }
    match store.save(settings) {
        Ok(()) => {
            schedule.success();
            (None, None)
        }
        Err(e) => {
            log::error!("saving settings failed: {e}");
            let show_error = schedule.failure(now);
            let msg = show_error.then(|| format!("Couldn't save settings: {e}"));
            (schedule.due.map(|due| due - now), msg)
        }
    }
}

impl MixerApp {
    fn toast(&mut self, level: NoticeLevel, text: String) {
        self.notify(crate::audio::Notice { level, text, announce: false, unconfirmed_control: None });
    }

    /// Shows a notice in the window, and in the tray while hidden.
    fn notify(&mut self, notice: crate::audio::Notice) {
        let crate::audio::Notice { level, text, announce, unconfirmed_control } = notice;
        if let Some(control) = unconfirmed_control {
            self.mixer.clear_unconfirmed_control(&control);
        }
        if level != NoticeLevel::Info {
            self.recent_notices.push_back(crate::diagnostics::RecentNotice { level, text: text.clone() });
            while self.recent_notices.len() > crate::diagnostics::MAX_NOTICES {
                self.recent_notices.pop_front();
            }
        }
        if self.settings.hidden_notifications
            && self.hwnd.is_some_and(|h| !window::is_shown(h))
            && let Some(tray) = self.tray.as_mut()
        {
            if announce {
                tray.announce(&text);
            } else {
                tray.notify(level, &text);
            }
        }
        push_toast(&mut self.toasts, level, text);
    }

    fn hide_to_tray(&mut self) {
        if let Some(h) = self.hwnd {
            window::hide(h);
        }
        self.audio.set_meters_wanted(false);
    }

    /// Show/hide shortcut. Ignored once exit has begun.
    fn toggle_window(&mut self) {
        if self.exiting || self.shut_down {
            return;
        }
        let Some(h) = self.hwnd else {
            return;
        };
        if window::is_shown(h) && window::is_foreground(h) {
            self.hide_to_tray();
        } else {
            window::show(h);
        }
    }

    fn unix_now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
    }

    /// Writes the preferences to a file in the exports folder and shows the folder.
    fn export_settings(&mut self) {
        let Some(store) = self.profile.store() else { return };
        let dir = crate::transfer::exports_dir(store.path());
        let text = crate::transfer::export(&self.settings, env!("CARGO_PKG_VERSION"));
        match crate::transfer::save(&dir, crate::transfer::EXPORT_PREFIX, Self::unix_now(), &text) {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Err(e) = window::open_folder(&dir) {
                    log::warn!("couldn't open the exports folder: {e}");
                }
                self.toast(NoticeLevel::Info, format!("Settings exported: {name}"));
            }
            Err(e) => self.toast(NoticeLevel::Error, format!("Couldn't export the settings: {e}")),
        }
    }

    /// Reads and checks the file named in the Settings page; shows what it holds.
    fn check_import(&mut self) {
        let path = std::path::PathBuf::from(self.transfer_ui.path.trim().trim_matches('"'));
        self.transfer_ui.error = None;
        self.transfer_ui.candidate = None;
        match crate::transfer::read_import_file(&path) {
            Ok(import) => {
                let mut lines = crate::transfer::summary(&import.settings);
                lines.extend(import.notes.iter().map(|note| format!("Not read: {note}")));
                self.transfer_ui.candidate = Some((import.settings, lines));
            }
            Err(e) => self.transfer_ui.error = Some(e),
        }
    }

    /// Confirmed: backs up the current settings, then queues the import. Without a
    /// backup, nothing is replaced.
    fn confirm_import(&mut self) {
        let Some((imported, _)) = self.transfer_ui.candidate.clone() else { return };
        let Some(store) = self.profile.store() else { return };
        let dir = crate::transfer::exports_dir(store.path());
        let backup = crate::transfer::export(&self.settings, env!("CARGO_PKG_VERSION"));
        match crate::transfer::save(&dir, crate::transfer::BACKUP_PREFIX, Self::unix_now(), &backup) {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.import_to_apply = Some(crate::transfer::merge_keeping_this_pc(&self.settings, imported));
                self.transfer_ui.candidate = None;
                self.transfer_ui.path.clear();
                self.toast(
                    NoticeLevel::Info,
                    format!("Settings imported. Your previous settings were saved as {name}."),
                );
            }
            Err(e) => self.toast(
                NoticeLevel::Error,
                format!("Couldn't save a backup of your current settings, so nothing was imported: {e}"),
            ),
        }
    }

    fn diagnostic_report(&self) -> String {
        let snapshot = self.audio.snapshot();
        let hotkeys = self.hotkeys.as_ref().map(HotkeyService::status);
        let notices: Vec<_> = self.recent_notices.iter().cloned().collect();
        let log_tail = crate::diagnostics::read_log_tail(crate::diagnostics::log_lines());
        let unix_seconds = Self::unix_now();
        crate::diagnostics::build(&crate::diagnostics::Inputs {
            settings: &self.settings,
            snapshot: &snapshot,
            prefs: &self.prefs,
            renderer: &self.renderer,
            software_renderer: self.software_renderer,
            hotkeys: hotkeys.as_ref(),
            notices: &notices,
            log_tail: &log_tail,
            unix_seconds,
        })
    }

    /// Writes the diagnostic report beside the logs and shows the folder.
    fn save_diagnostic_report(&mut self) {
        let Some(dir) = crate::diagnostics::reports_dir() else {
            return self.toast(NoticeLevel::Error, "Couldn't find a folder for the diagnostic report.".into());
        };
        let report = self.diagnostic_report();
        let unix_seconds = Self::unix_now();
        match crate::diagnostics::save(&report, &dir, unix_seconds) {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Err(e) = window::open_folder(&dir) {
                    log::warn!("couldn't open the diagnostics folder: {e}");
                }
                self.toast(NoticeLevel::Info, format!("Diagnostic report saved: {name}"));
            }
            Err(e) => self.toast(NoticeLevel::Error, format!("Couldn't save the diagnostic report: {e}")),
        }
    }

    /// The foreground watcher runs only while a focus rule exists.
    fn update_foreground_watch(&mut self) {
        let wanted = self.profile.store().is_some() && !self.settings.focus_rules.is_empty() && !self.shut_down;
        if wanted == self.foreground.is_some() {
            return;
        }
        self.foreground = if wanted {
            let audio = self.audio.clone();
            match ForegroundWatch::start(move |pid| audio.send(crate::audio::Command::ForegroundChanged { pid })) {
                Ok(watch) => Some(watch),
                Err(e) => {
                    self.toast(NoticeLevel::Error, format!("{e} Background lowering is unavailable."));
                    None
                }
            }
        } else {
            None
        };
    }

    fn activate_profile(&mut self, name: &str) {
        match self.settings.presets.iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(profile) => self.audio.send(crate::audio::Command::ActivateProfile(profile.clone())),
            None => self.toast(
                NoticeLevel::Warning,
                format!("The profile \"{name}\" no longer exists, so its shortcut does nothing."),
            ),
        }
    }

    fn request_exit(&mut self, ctx: &egui::Context) {
        log::info!("exit requested");
        self.exiting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    /// Single shutdown path: persist settings, remove the tray icon, stop threads.
    fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.exit_listener = None;
        if let Some(store) = self.profile.store()
            && self.save_schedule.due.take().is_some()
            && let Err(e) = store.save(&self.settings)
        {
            log::error!("saving settings on exit failed: {e}");
        }
        self.appearance_watch = None;
        self.caption = None;
        self.tray = None;
        self.hotkeys = None;
        self.foreground = None;
        self.audio.shutdown();
        self.icons.shutdown();
        log::info!("shutdown complete");
    }

    fn finish_title_bar(
        &self,
        ui: &egui::Ui,
        bar: &TitleBar,
        lights: Option<(&[egui::Response; 3], crate::ui::widgets::WindowControlsState)>,
        dock: Option<egui::Rect>,
    ) {
        use crate::platform::caption::{Layout, toggle_zoom};
        use crate::ui::widgets::{WindowAction, paint_window_controls};
        let (Some(caption), Some(hwnd), Some((lights, state))) = (&self.caption, self.hwnd, lights) else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let mut controls = vec![caption_rect(lights[0].rect, ppp), caption_rect(lights[1].rect, ppp)];
        controls.extend(dock.map(|r| caption_rect(r, ppp)));
        caption.set_layout(Layout {
            height: (bar.height * ppp).ceil() as i32,
            controls,
            zoom: Some(caption_rect(lights[2].rect, ppp)),
        });
        match paint_window_controls(ui, &self.look, lights, state) {
            WindowAction::Close => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            WindowAction::Minimize => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
            WindowAction::Zoom => toggle_zoom(hwnd),
            WindowAction::None => {}
        }
    }

    fn track_window(&mut self, ctx: &egui::Context, shown: bool) {
        if !shown {
            return;
        }
        let (outer, inner, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false))
        });
        let outer_pos = outer.zip(self.hwnd).and_then(|(_, h)| window::outer_position(h));
        let inner_size = inner.map(|inner| (inner.width(), inner.height()));
        if record_window_geometry(&mut self.settings, shown, maximized, outer_pos, inner_size) {
            self.settings_seen.window = self.settings.window;
            self.mark_dirty();
        }
    }
}

/// Preferences the engine acts on by itself (shortcuts reach it directly).
fn send_audio_preferences(audio: &AudioHandle, settings: &Settings) {
    use crate::audio::{Command, MicDucking, attenuation::Reduction, automation::MicGateConfig};
    audio.send(Command::SetPinnedOutputs(settings.pinned_devices.iter().map(|d| d.id.clone()).collect()));
    audio.send(Command::SetSoloOptions { factor: settings.solo.factor(), mute: settings.solo.mute });
    let keep = |percent: u8| f32::from(percent.min(90)) / 100.0;
    audio.send(Command::SetFocusRules(
        settings
            .focus_rules
            .iter()
            .map(|rule| (rule.key.clone(), Reduction { factor: keep(rule.keep_percent), mute: rule.mute }))
            .collect(),
    ));
    let mic = &settings.mic_ducking;
    audio.send(Command::SetMicDucking((mic.enabled && !mic.targets.is_empty()).then(|| MicDucking {
        gate: MicGateConfig {
            threshold: f32::from(mic.threshold_percent.clamp(1, 60)) / 100.0,
            attack: Duration::from_millis(u64::from(mic.attack_ms.clamp(20, 2000))),
            release: Duration::from_millis(u64::from(mic.release_ms.clamp(100, 5000))),
        },
        reduction: Reduction { factor: keep(mic.keep_percent), mute: false },
        targets: mic.targets.clone(),
    })));
}

/// Where the custom title bar puts the window controls and the view switcher.
/// The controls share the switcher's row when the window is wide enough;
/// otherwise they get a row of their own above it.
struct TitleBar {
    /// Height of the draggable area, in points.
    height: f32,
    /// Top margin of the content below.
    content_top: f32,
    lights_center: egui::Pos2,
    dock_width: f32,
    /// The dock's left edge, relative to the padded content.
    dock_offset: f32,
}

const DOCK_MAX_WIDTH: f32 = 348.0;
const DOCK_MIN_SHARED_WIDTH: f32 = 280.0;

impl TitleBar {
    fn new(full: egui::Rect, look: &Look, resize_top: Option<f32>) -> Self {
        use crate::ui::widgets::{DOCK_HEIGHT, LIGHT_PITCH, LIGHT_TARGET_HEIGHT, LIGHTS_WIDTH};
        let pad = look.m.pad;
        let available = full.width() - 2.0 * pad;
        let reserve = LIGHTS_WIDTH + look.m.gap;
        let shared = resize_top.is_some() && available - reserve >= DOCK_MIN_SHARED_WIDTH;
        let dock_width = (available - if shared { reserve } else { 0.0 }).min(DOCK_MAX_WIDTH);
        let dock_offset = ((available - dock_width) / 2.0).max(if shared { reserve } else { 0.0 });
        let row_top = pad.max(resize_top.unwrap_or(0.0).ceil());
        let row_height = if shared { DOCK_HEIGHT } else { LIGHT_TARGET_HEIGHT };
        let height = if resize_top.is_some() { row_top + row_height } else { 0.0 };
        Self {
            height,
            content_top: if resize_top.is_some() && !shared { height } else { row_top },
            lights_center: egui::pos2(full.left() + pad + LIGHT_PITCH / 2.0, full.top() + row_top + row_height / 2.0),
            dock_width,
            dock_offset,
        }
    }
}

fn caption_rect(r: egui::Rect, ppp: f32) -> windows::Win32::Foundation::RECT {
    windows::Win32::Foundation::RECT {
        left: (r.left() * ppp).round() as i32,
        top: (r.top() * ppp).floor() as i32,
        right: (r.right() * ppp).round() as i32,
        bottom: (r.bottom() * ppp).ceil() as i32,
    }
}

fn record_window_geometry(
    settings: &mut Settings,
    shown: bool,
    maximized: bool,
    outer_pos: Option<(f32, f32)>,
    inner_size: Option<(f32, f32)>,
) -> bool {
    if !shown || maximized {
        return false;
    }
    let (Some((x, y)), Some((width, height))) = (outer_pos, inner_size) else {
        return false;
    };
    if width <= 0.0 || height <= 0.0 {
        return false;
    }
    let g = WindowGeometry { x, y, width, height };
    let changed = crate::settings::geometry_changed(settings.window, settings.window_position_physical, g);
    if changed {
        settings.window = Some(g);
        settings.window_position_physical = true;
    }
    changed
}

impl eframe::App for MixerApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(events) = &self.replay {
            // Only scripted previews replace pointer input. Native close and resize still work.
            raw.events.clear();
            if let Ok(event) = events.try_recv() {
                log::info!("preview pass={} ppp={} {event:?}", ctx.cumulative_pass_nr(), ctx.pixels_per_point());
                raw.events.push(event);
                if !events.is_empty() {
                    ctx.request_repaint();
                }
            }
        }
    }

    /// Runs before every frame and also while the window is hidden (on repaint
    /// requests from the audio engine, tray or icon threads).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        if let Some(deadline) = self.dev_exit_at {
            if Instant::now() >= deadline {
                self.dev_exit_at = None;
                self.request_exit(ctx);
            } else {
                ctx.request_repaint_after(deadline - Instant::now());
            }
        }
        if self.pending_start_hide
            && let Some(h) = self.hwnd
        {
            if window::is_visible(h) {
                self.pending_start_hide = false;
                self.hide_to_tray();
                window::set_cloaked(h, false);
                if let Some(service) = &self.hotkeys
                    && let Err(e) = service.configure(&self.settings.hotkeys, self.settings.hotkey_step)
                {
                    log::warn!("global shortcut setup after hidden start: {e}");
                }
            } else {
                ctx.request_repaint();
            }
        }
        for action in self.tray_rx.try_iter().collect::<Vec<_>>() {
            match action {
                TrayAction::Exit => self.request_exit(ctx),
            }
        }

        let (close_requested, minimized) =
            ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized.unwrap_or(false)));
        if close_requested && !self.exiting {
            if self.settings.close_to_tray && self.tray.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray();
            } else {
                self.exiting = true;
            }
        }
        if minimized
            && self.settings.minimize_to_tray
            && self.tray.is_some()
            && self.hwnd.is_some_and(window::is_visible)
        {
            self.hide_to_tray();
        }

        // The shortcut thread only queues window actions; the UI thread performs
        // them, so exit never waits on a cross-thread window call.
        let hotkey_events = self.hotkeys.as_ref().map(HotkeyService::take_events).unwrap_or_default();
        for event in hotkey_events {
            match event {
                HotkeyEvent::ToggleWindow => self.toggle_window(),
                HotkeyEvent::ActivateProfile(name) => self.activate_profile(&name),
            }
        }

        let shown = self.hwnd.is_none_or(window::is_shown);
        if !shown {
            crate::ui::widgets::cancel_slider_gesture(ctx);
        }
        self.audio.set_meters_wanted(meters_wanted(shown, self.settings.show_meters, self.software_renderer));

        let snapshot = self.audio.snapshot();
        self.icons.sync_live_apps(
            snapshot
                .apps
                .iter()
                .map(|app| app.key.clone())
                .chain(self.settings.pinned_apps.iter().map(|p| p.key.clone())),
        );
        if let Some(tray) = self.tray.as_mut() {
            tray.update(&snapshot);
        }
        for n in self.audio.take_notices() {
            self.notify(n);
        }
        if let Some(service) = &self.hotkeys {
            let errors = service.status().messages();
            if errors != self.last_hotkey_errors {
                self.last_hotkey_errors = errors.clone();
                for error in errors {
                    self.toast(NoticeLevel::Warning, error);
                }
            }
        }

        let toast_now = Instant::now();
        for toast in &mut self.toasts {
            toast.expiry.tick(shown, toast_now);
        }

        // A notification is consumed even while the window is hidden, so a System
        // theme change reaches the tray without an idle polling loop.
        let notified = self.appearance_watch.as_ref().is_some_and(window::AppearanceWatch::take_changed);
        if notified || (shown && self.prefs_checked.elapsed() >= PREFS_INTERVAL) {
            self.prefs_checked = Instant::now();
            let prefs = self.profile.system_prefs();
            if prefs != self.prefs {
                log::info!("system preferences changed: {prefs:?}");
                self.prefs = prefs;
            }
        }
        if shown {
            // Win32 appearance/DPI messages trigger an immediate repaint; keep a slow fallback timer.
            ctx.request_repaint_after(PREFS_INTERVAL);
        }
        self.track_window(ctx, shown);
        // The first successful DWM write can predate the first visible frame.
        // Invalidate a stale request once. Keep policy and rejection gates intact.
        if shown && self.check_backdrop_on_show {
            self.check_backdrop_on_show = false;
            if let (Some(hwnd), Some(applied)) = (self.hwnd, self.applied)
                && backdrop::changed_on_show(hwnd, applied)
            {
                log::info!("backdrop changed during first show, reapplying window policy");
                self.backdrop_key = None;
            }
        }
        self.refresh_look(ctx);
        self.save_if_due(ctx, false);

        let ready = self.icons.take_ready();
        if !ready.is_empty() {
            self.mixer.ingest_icons(ctx, ready);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        use crate::ui::widgets::{Symbol, WindowControlsState, top_dock_menu, window_controls};

        let look = self.look;
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, look.p.base);
        if let Profile::Preview { pattern: true, .. } = self.profile {
            preview::paint_pattern(ui, look.p.dark);
        }
        let snapshot = self.audio.snapshot();
        let meters = self.audio.meters();
        if let Some(imported) = self.import_to_apply.take() {
            self.settings = imported;
            forget_import_drafts(&mut self.mixer, &mut self.hotkey_editor, &mut self.preset_editor);
            ui.ctx().request_repaint();
        }
        let mut errors = Vec::new();
        let (mut save_report, mut copy_report) = (false, false);
        let (mut export_now, mut check_now, mut import_now) = (false, false, false);

        let ppp = ui.ctx().pixels_per_point();
        let resize_top = self.caption.as_ref().map(|caption| caption.top_resize_px() as f32 / ppp);
        let bar = TitleBar::new(ui.max_rect(), &look, resize_top);
        let lights = self.caption.as_ref().map(|caption| {
            let viewport = ui.ctx().input(|i| (i.viewport().focused, i.viewport().maximized));
            let state = WindowControlsState {
                focused: viewport.0.unwrap_or(true),
                maximized: viewport.1.unwrap_or(false),
                zoom_hovered: caption.zoom_hovered(),
                zoom_pressed: caption.zoom_pressed(),
            };
            (window_controls(ui, bar.lights_center, state.maximized), state)
        });
        let margin = Margin { top: bar.content_top as i8, ..Margin::same(look.m.pad as i8) };
        let clear =
            crate::ui::clear_controls::eligible(&self.settings, &look.p, self.glass_status(), frame.gl().is_some());
        let controls = crate::ui::clear_controls::Pass::begin(ui, &look.p, clear);
        let dock = egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let look = self.look;
            let previous_view = self.view;
            let dock = ui.horizontal_top(|ui| {
                ui.add_space(bar.dock_offset);
                top_dock_menu(
                    ui,
                    &look,
                    &mut self.view,
                    &[
                        (View::Mixer, Symbol::SlidersHorizontal, "Mixer"),
                        (View::Devices, Symbol::HifiSpeaker, "Devices"),
                        (View::Presets, Symbol::SliderVertical3, "Profiles"),
                        (View::Settings, Symbol::Gear, "Settings"),
                    ],
                    bar.dock_width,
                )
            });
            if self.view != previous_view {
                match self.view {
                    View::Devices => self.audio.send(crate::audio::Command::LoadDevices),
                    // Task Manager can change the launch-at-login state behind our back.
                    View::Settings if self.profile.store().is_some() => self.login = startup::state(),
                    View::Mixer | View::Presets | View::Settings => {}
                }
            }
            ui.add_space(look.m.gap);
            if self.view != self.view_shown {
                let ease = theme::motion::ease;
                ui.ctx().animate_bool_with_time_and_easing(
                    egui::Id::new(("view", self.view_shown as u8)),
                    false,
                    0.0,
                    ease,
                );
                ui.ctx().animate_bool_with_time_and_easing(egui::Id::new(("view", self.view as u8)), false, 0.0, ease);
                self.view_shown = self.view;
            }
            let view_t = ui.ctx().animate_bool_with_time_and_easing(
                egui::Id::new(("view", self.view as u8)),
                true,
                theme::duration(ui, theme::motion::VIEW),
                theme::motion::ease,
            );
            ui.scope(|ui| {
                ui.multiply_opacity(view_t);
                match self.view {
                    View::Devices | View::Mixer => {
                        let mut cx = mixer::MixerCtx {
                            audio: &self.audio,
                            snap: &snapshot,
                            meters: &meters,
                            look: &look,
                            settings: &mut self.settings,
                            icons: &mut self.icons,
                        };
                        if self.view == View::Devices {
                            mixer::show_devices(ui, &mut self.mixer, &mut cx);
                        } else if let mixer::Outcome::OpenDevices = mixer::show(ui, &mut self.mixer, &mut cx) {
                            self.audio.send(crate::audio::Command::LoadDevices);
                            self.view = View::Devices;
                        }
                    }
                    View::Settings => {
                        let glass = self.glass_status();
                        let mut cx = settings_view::SettingsCtx {
                            look: &look,
                            settings: &mut self.settings,
                            login: &mut self.login,
                            glass,
                            support: self.support,
                            software_renderer: self.software_renderer,
                            can_switch_default: snapshot.can_switch_default,
                            can_route_apps: snapshot.can_route_apps,
                            confirm_route_reset: &mut self.confirm_route_reset,
                            transfer: &mut self.transfer_ui,
                            audio: &self.audio,
                            icons: &mut self.icons,
                            settings_path: self.profile.store().map_or(std::path::Path::new(""), SettingsStore::path),
                            hotkeys: self.hotkeys.as_ref(),
                            hotkey_editor: &mut self.hotkey_editor,
                            errors: &mut errors,
                        };
                        match settings_view::show_page(ui, &mut cx, self.profile.store().is_none()) {
                            settings_view::Outcome::Back => self.view = View::Mixer,
                            settings_view::Outcome::SaveDiagnostics => save_report = true,
                            settings_view::Outcome::CopyDiagnostics => copy_report = true,
                            settings_view::Outcome::ExportSettings => export_now = true,
                            settings_view::Outcome::CheckImport => check_now = true,
                            settings_view::Outcome::ApplyImport => import_now = true,
                            settings_view::Outcome::None => {}
                        }
                    }
                    View::Presets => crate::ui::presets::show(
                        ui,
                        &look,
                        &mut self.preset_editor,
                        &mut self.settings,
                        &snapshot,
                        &self.audio,
                        &mut errors,
                    ),
                }
            });
            dock.inner
        });
        self.finish_title_bar(ui, &bar, lights.as_ref().map(|(r, s)| (r, *s)), dock.inner);

        if self.settings != self.settings_seen {
            if self.settings.presets != self.settings_seen.presets {
                self.audio.send(crate::audio::Command::SetPresetRules(self.settings.presets.clone()));
            }
            if self.settings.typeface != self.settings_seen.typeface {
                fonts::install(ui.ctx(), self.settings.typeface);
            }
            if self.settings.pinned_devices != self.settings_seen.pinned_devices
                || self.settings.solo != self.settings_seen.solo
                || self.settings.focus_rules != self.settings_seen.focus_rules
                || self.settings.mic_ducking != self.settings_seen.mic_ducking
            {
                send_audio_preferences(&self.audio, &self.settings);
                self.update_foreground_watch();
            }
            if (self.settings.hotkeys != self.settings_seen.hotkeys
                || self.settings.hotkey_step != self.settings_seen.hotkey_step)
                && let Some(service) = &self.hotkeys
                && let Err(e) = service.configure(&self.settings.hotkeys, self.settings.hotkey_step)
            {
                errors.push(e);
            }
            self.settings_seen = self.settings.clone();
            self.mark_dirty();
            let ctx = ui.ctx().clone();
            self.refresh_look(&ctx);
            ctx.request_repaint();
        }
        for e in errors {
            self.toast(NoticeLevel::Error, e);
        }
        if save_report {
            self.save_diagnostic_report();
        }
        if copy_report {
            ui.ctx().copy_text(self.diagnostic_report());
            self.toast(NoticeLevel::Info, "Diagnostic report copied.".into());
        }
        if export_now {
            self.export_settings();
        }
        if check_now {
            self.check_import();
        }
        if import_now {
            self.confirm_import();
        }
        draw_toasts(ui, &mut self.toasts, &look);
        // Last, so that an open list can also hide a message behind it.
        controls.finish(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.look.p.glass { [0.0, 0.0, 0.0, 0.0] } else { self.look.p.base.to_normalized_gamma_f32() }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

impl Drop for MixerApp {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Drops every unsaved edit that refers to the settings an import just replaced.
/// An imported profile may share a name with the one being renamed, so its draft
/// can't be told apart from the old one and must not carry over.
fn forget_import_drafts(
    mixer: &mut mixer::MixerState,
    hotkeys: &mut HotkeyEditor,
    presets: &mut crate::ui::presets::PresetEditor,
) {
    mixer.forget_drafts();
    *hotkeys = HotkeyEditor::default();
    *presets = crate::ui::presets::PresetEditor::default();
}

/// The tray menu always sits on an opaque menu surface.
fn tray_palette(p: &theme::Palette, dark: bool, accent: Accent, high_contrast: bool) -> theme::Palette {
    if p.material == theme::Material::Classic { *p } else { theme::palette(dark, false, accent, high_contrast) }
}

/// Applies the egui style unless this exact look and animation preference is
/// already applied. Returns whether it was applied.
fn apply_style_if_changed(ctx: &egui::Context, seen: &mut Option<(Look, bool)>, look: Look, animations: bool) -> bool {
    let key = (look, animations);
    if *seen == Some(key) {
        return false;
    }
    theme::apply(ctx, &look.p, &look.m, animations);
    *seen = Some(key);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Accent, Density, Style};

    fn acrylic_policy() -> GlassPolicy {
        GlassPolicy {
            key: BackdropRetryKey {
                glass: true,
                backdrop: Backdrop::Acrylic,
                theme: ThemeMode::Dark,
                dark: true,
                high_contrast: false,
                build: 22621,
            },
            support: Support::Full,
            force_opaque: false,
            transparency: true,
        }
    }

    #[test]
    fn preview_full_app_has_no_live_services_or_profile_writes() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let opts = StartOptions {
            profile: Profile::Preview { pattern: false, scale: None, replay: false, simulate: Simulate::default() },
            settings: Settings::default(),
            load_error: None,
            hidden: false,
            restored_position: None,
            force_opaque: false,
        };
        let mut app = MixerApp::new(&cc, opts);
        app.mark_dirty();
        assert!(app.profile.store().is_none() && app.save_schedule.due.is_none());
        assert!(app.foreground.is_none() && app.tray.is_none() && app.hotkeys.is_none() && app.exit_listener.is_none());
        let snap = app.audio.snapshot();
        assert_eq!(snap.apps.len(), 2);
        assert_eq!(snap.input.as_ref().unwrap().volume, 0.65);
        assert_eq!(snap.output.as_ref().unwrap().volume, 0.57);
        app.shutdown();
    }

    #[test]
    fn simulated_preferences_reach_every_solid_fallback_and_nothing_else() {
        let prefs = |simulate| Profile::Preview { pattern: false, scale: None, replay: false, simulate }.system_prefs();
        let real = SystemPrefs::read();
        assert_eq!(prefs(Simulate::default()), real);
        for (simulate, expected) in [
            (Simulate { high_contrast: true, ..Default::default() }, GlassStatus::HighContrast),
            (Simulate { no_transparency: true, ..Default::default() }, GlassStatus::TransparencyOff),
            (Simulate { no_backdrop: true, ..Default::default() }, GlassStatus::Unsupported),
        ] {
            let seen = prefs(simulate);
            let policy = acrylic_policy();
            let policy = GlassPolicy {
                key: BackdropRetryKey { high_contrast: simulate.high_contrast, build: seen.build, ..policy.key },
                support: Support::for_build(if simulate.no_backdrop { seen.build } else { 22621 }),
                transparency: !simulate.no_transparency,
                ..policy
            };
            assert_eq!((seen.high_contrast, seen.dark), (real.high_contrast || simulate.high_contrast, real.dark));
            assert_eq!(seen.transparency, real.transparency && !simulate.no_transparency);
            assert_eq!(policy.status(&BackdropRejection::default()), expected);
        }
        let still = prefs(Simulate { no_animations: true, ..Default::default() });
        assert_eq!(still, SystemPrefs { animations: false, ..real });
    }

    #[test]
    fn rejected_acrylic_is_distinct_from_unsupported_windows() {
        let policy = acrylic_policy();
        let mut rejection = BackdropRejection::default();
        assert_eq!(policy.status(&rejection), GlassStatus::Active);
        rejection.record(policy.key, Applied { glass: false, dark: true, kind: None });
        let status = policy.status(&rejection);
        assert_ne!(status, GlassStatus::Unsupported, "DWM rejected Acrylic on a supported build");
        assert_ne!(status, GlassStatus::Active);
        assert!(status.description().contains("rejected"));
    }

    #[test]
    fn glass_gates_take_precedence_over_rejection() {
        let blocked = |policy: GlassPolicy, expected: GlassStatus| {
            let mut rejection = BackdropRejection::default();
            let solid = Applied { glass: false, dark: true, kind: None };
            assert_eq!(policy.status(&rejection), expected);
            let applied = policy.apply_if_changed(&mut rejection, &mut None, true, |requested| {
                assert_eq!(requested, None);
                Some(solid)
            });
            assert_eq!(applied, Some(solid));
            assert!(rejection.may_try(policy.key));
            rejection.record(policy.key, solid);
            assert_eq!(policy.status(&rejection), expected);
        };
        let mut policy = acrylic_policy();
        blocked(GlassPolicy { force_opaque: true, ..policy }, GlassStatus::RendererFallback);
        policy.transparency = false;
        blocked(policy, GlassStatus::TransparencyOff);
        policy.key.high_contrast = true;
        blocked(policy, GlassStatus::HighContrast);
        blocked(GlassPolicy { transparency: true, ..policy }, GlassStatus::HighContrast);
        policy.force_opaque = true;
        blocked(policy, GlassStatus::RendererFallback);
        policy.key.glass = false;
        blocked(policy, GlassStatus::TurnedOff);

        let mut policy = acrylic_policy();
        policy.key.build = 19045;
        policy.support = Support::for_build(policy.key.build);
        blocked(policy, GlassStatus::Unsupported);
        policy.key.build = 22000;
        policy.support = Support::for_build(policy.key.build);
        let mut rejection = BackdropRejection::default();
        assert_eq!(policy.status(&rejection), GlassStatus::Active);
        rejection.record(policy.key, Applied { glass: false, dark: true, kind: None });
        assert_eq!(policy.status(&rejection), GlassStatus::Rejected);
    }

    #[test]
    fn switching_from_rejected_acrylic_attempts_mica_once() {
        for mica_accepted in [true, false] {
            let mut policy = acrylic_policy();
            let acrylic = policy.key;
            let mut rejection = BackdropRejection::default();
            let mut last = None;
            for (kind, accepted) in [(Backdrop::Acrylic, false), (Backdrop::Mica, mica_accepted)] {
                policy.key.backdrop = kind;
                let mut calls = Vec::new();
                for _ in 0..4 {
                    let _ = policy.apply_if_changed(&mut rejection, &mut last, true, |requested| {
                        calls.push(requested);
                        let kind = requested.filter(|_| accepted);
                        Some(Applied { glass: kind.is_some(), dark: true, kind })
                    });
                }
                if accepted {
                    assert_eq!(calls, [Some(kind)]);
                    assert_eq!(policy.status(&rejection), GlassStatus::Active);
                } else {
                    assert_eq!(calls, [Some(kind), None], "one attempt followed by one clear");
                    assert_eq!(policy.status(&rejection), GlassStatus::Rejected);
                }
            }
            assert!(rejection.may_try(acrylic));
        }
    }

    #[test]
    fn retry_key_change_before_cleanup_allows_a_new_attempt() {
        let mut policy = acrylic_policy();
        let mut rejection = BackdropRejection::default();
        let mut last = None;
        for theme in [ThemeMode::Dark, ThemeMode::System] {
            policy.key.theme = theme;
            let applied = policy.apply_if_changed(&mut rejection, &mut last, true, |requested| {
                assert_eq!(requested, Some(Backdrop::Acrylic));
                Some(Applied { glass: false, dark: true, kind: None })
            });
            assert!(applied.is_some());
        }
    }

    #[test]
    fn title_bar_light_targets_clear_the_resize_band_at_fractional_scales() {
        use crate::ui::widgets::window_control_rects;

        for density in [Density::Comfortable, Density::Compact] {
            let look = crate::ui::test_support::Harness::new(density).look;
            for (ppp, resize_px) in [(1.0, 8), (1.25, 10), (1.5, 12), (1.75, 14), (2.0, 16), (1.3, 11)] {
                for width in [360.0, 480.0] {
                    let full = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 480.0));
                    let bar = TitleBar::new(full, &look, Some(resize_px as f32 / ppp));
                    let rects = window_control_rects(bar.lights_center);
                    for rect in rects {
                        let px = caption_rect(rect, ppp);
                        assert_eq!(rect.size(), egui::vec2(20.0, 28.0));
                        assert!(px.top >= resize_px && px.bottom <= (bar.height * ppp).ceil() as i32);
                    }
                    assert!(
                        rects
                            .windows(2)
                            .all(|pair| { caption_rect(pair[0], ppp).right == caption_rect(pair[1], ppp).left })
                    );
                    let dock_left = look.m.pad + bar.dock_offset;
                    assert!(dock_left + bar.dock_width <= width - look.m.pad);
                    if width == 480.0 {
                        assert_eq!(bar.height, bar.content_top + crate::ui::widgets::DOCK_HEIGHT);
                        assert!(dock_left >= rects[2].right() + look.m.gap);
                    } else {
                        assert_eq!(bar.height, bar.content_top);
                    }
                }
            }
        }
    }

    #[test]
    fn an_import_discards_a_rename_draft_even_for_a_profile_of_the_same_name() {
        use crate::audio::{AudioHandle, AudioSnapshot, preferences::VolumePreset};
        use crate::ui::presets::{self, PresetEditor};
        let harness = crate::ui::test_support::Harness::new(Density::Comfortable);
        let (audio, snapshot) = (AudioHandle::detached(), AudioSnapshot::default());
        // The imported settings hold a different profile that is also named "Work".
        let mut imported = Settings {
            presets: vec![VolumePreset { name: "Work".into(), ..Default::default() }],
            ..Default::default()
        };
        let mut rename_fields = |editor: &mut PresetEditor| {
            let mut errors = Vec::new();
            let frame = harness.run(500.0, 900.0, |ui| {
                presets::show(ui, &harness.look, editor, &mut imported, &snapshot, &audio, &mut errors)
            });
            frame.widgets.iter().filter(|w| w.name.starts_with("New name for ")).count()
        };
        let mut editor = PresetEditor::default();
        editor.start_rename_for_test("Work");
        assert_eq!(rename_fields(&mut editor), 1, "without the reset the draft attaches to the imported profile");

        let (mut mixer, mut hotkeys) = (mixer::MixerState::default(), HotkeyEditor::default());
        forget_import_drafts(&mut mixer, &mut hotkeys, &mut editor);
        assert_eq!(rename_fields(&mut editor), 0, "an import must not keep an old rename draft");
    }

    #[test]
    fn changing_only_style_reapplies_egui_style_once() {
        let h = crate::ui::test_support::Harness::new(Density::Comfortable);
        let classic = Look { p: theme::styled_palette(Style::Classic, true, true, Accent::Violet, false), ..h.look };
        let melted = Look { p: theme::styled_palette(Style::LiquidGlass, true, true, Accent::Violet, false), ..h.look };
        assert_ne!(classic, melted);
        let mut seen = None;
        assert!(apply_style_if_changed(&h.ctx, &mut seen, classic, true));
        assert_eq!(h.ctx.global_style().visuals.hyperlink_color, classic.p.accent_text);
        assert!(!apply_style_if_changed(&h.ctx, &mut seen, classic, true));
        assert!(apply_style_if_changed(&h.ctx, &mut seen, melted, true));
        assert_eq!(h.ctx.global_style().visuals.hyperlink_color, melted.p.accent_text);
        assert!(!apply_style_if_changed(&h.ctx, &mut seen, melted, true));
    }

    #[test]
    fn tray_palette_is_opaque_classic_for_melted_materials() {
        for dark in [false, true] {
            for glass in [false, true] {
                for accent in Accent::ALL {
                    for high_contrast in [false, true] {
                        let p = theme::styled_palette(Style::LiquidGlass, dark, glass, accent, high_contrast);
                        let tray = tray_palette(&p, dark, accent, high_contrast);
                        if p.material == theme::Material::Classic {
                            assert_eq!(tray, p);
                            continue;
                        }
                        assert_eq!(tray, theme::palette(dark, false, accent, high_contrast));
                        assert!(!tray.glass);
                        assert_eq!(tray.base.a(), 255);
                        assert_eq!(tray.card.a(), 255);
                        assert_eq!(tray.dock.a(), 255);
                    }
                }
            }
        }
    }

    #[test]
    fn animation_preference_invalidates_the_style_without_a_palette_change() {
        let h = crate::ui::test_support::Harness::new(Density::Comfortable);
        let mut seen = None;
        assert!(apply_style_if_changed(&h.ctx, &mut seen, h.look, true));
        assert!(h.ctx.global_style().animation_time > 0.0);
        assert!(apply_style_if_changed(&h.ctx, &mut seen, h.look, false));
        assert_eq!(h.ctx.global_style().animation_time, 0.0);
        assert!(!apply_style_if_changed(&h.ctx, &mut seen, h.look, false));
        assert!(apply_style_if_changed(&h.ctx, &mut seen, h.look, true));
        assert!(h.ctx.global_style().animation_time > 0.0);
    }

    #[test]
    fn meters_run_while_shown_except_with_a_software_renderer() {
        assert!(meters_wanted(true, true, false));
        assert!(!meters_wanted(false, true, false), "hidden");
        assert!(!meters_wanted(true, false, false), "meters turned off");
        assert!(!meters_wanted(true, true, true), "software rendering");
    }

    #[test]
    fn window_tracking_ignores_hidden_or_empty_frames_and_marks_real_changes() {
        let mut settings = Settings {
            window: Some(WindowGeometry { x: 100.0, y: 120.0, width: 480.0, height: 720.0 }),
            window_position_physical: false,
            ..Default::default()
        };
        assert!(
            !record_window_geometry(&mut settings, false, false, Some((200.0, 220.0)), Some((480.0, 720.0))),
            "hidden windows must not overwrite saved geometry"
        );
        assert!(
            !record_window_geometry(&mut settings, true, true, Some((0.0, 0.0)), Some((1920.0, 1080.0))),
            "maximized frames must not overwrite saved normal geometry"
        );
        assert!(
            !record_window_geometry(&mut settings, true, false, Some((200.0, 220.0)), Some((0.0, 720.0))),
            "minimized/zero-width inner rect must be ignored"
        );
        assert!(
            record_window_geometry(&mut settings, true, false, Some((100.0, 120.0)), Some((480.0, 720.0))),
            "legacy logical coordinates upgrade to physical once"
        );
        assert!(settings.window_position_physical);
        assert!(
            !record_window_geometry(&mut settings, true, false, Some((100.2, 120.1)), Some((480.0, 720.0))),
            "sub-pixel jitter does not dirty settings"
        );
        assert!(
            record_window_geometry(&mut settings, true, false, Some((140.0, 160.0)), Some((500.0, 740.0))),
            "real move/resize updates geometry"
        );
        assert_eq!(settings.window, Some(WindowGeometry { x: 140.0, y: 160.0, width: 500.0, height: 740.0 }));
    }

    #[test]
    fn failed_save_keeps_dirty_state_for_retry_and_toasts_once_per_streak() {
        let root = std::env::temp_dir().join(format!("glass-mixer-save-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(&root);
        // A regular file where a directory is expected makes SettingsStore::save fail.
        std::fs::write(&root, b"not a directory").unwrap();
        let store = SettingsStore::new(&root);
        let settings = Settings::default();
        let t0 = Instant::now();
        let mut schedule = SaveSchedule::default();
        schedule.mark_dirty(t0);

        let (wait, err) = flush_save_if_due(&store, &settings, &mut schedule, t0 + SAVE_DEBOUNCE, false);
        assert_eq!(wait, Some(Duration::from_secs(2)));
        assert!(err.is_some(), "first failure surfaces an error toast");
        assert_eq!(schedule.due, Some(t0 + SAVE_DEBOUNCE + Duration::from_secs(2)));
        assert!(schedule.failed);

        let mut t1 = t0 + SAVE_DEBOUNCE + Duration::from_secs(2);
        for seconds in [4, 8, 16, 30, 30] {
            let (wait, err2) = flush_save_if_due(&store, &settings, &mut schedule, t1, false);
            assert!(err2.is_none(), "repeated failure suppresses duplicate toast");
            assert_eq!(wait, Some(Duration::from_secs(seconds)));
            t1 += Duration::from_secs(seconds);
        }

        // Removing the obstacle lets the next retry succeed and clears both flags.
        std::fs::remove_file(&root).unwrap();
        let (wait, err3) = flush_save_if_due(&store, &settings, &mut schedule, t1, true);
        assert!(wait.is_none());
        assert!(err3.is_none());
        assert!(schedule.due.is_none());
        assert!(!schedule.failed);
        assert_eq!(schedule.retry, SAVE_RETRY_INITIAL);
        let _ = std::fs::remove_dir_all(&root);
    }
}
