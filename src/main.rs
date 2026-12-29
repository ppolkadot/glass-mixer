#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use glass_mixer::app::{MixerApp, Profile, Simulate, StartOptions};
use glass_mixer::icon_art::render_app_icon;
use glass_mixer::platform::{exit_request, single_instance, startup, window};
use glass_mixer::settings::{
    DEFAULT_HEIGHT, DEFAULT_WIDTH, LoadOutcome, MIN_HEIGHT, MIN_WIDTH, SettingsStore, WindowGeometry,
};
use std::{path::PathBuf, process::ExitCode, sync::Arc};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    // Dispatch before logging, --exit, the single-instance mutex, profile I/O and startup repair.
    if preview_requested(&args) {
        let Ok(start) = preview_options(&args) else { return ExitCode::FAILURE };
        let _ = simplelog::WriteLogger::init(simplelog::LevelFilter::Info, Default::default(), std::io::stderr());
        return run_window(&args, start, None);
    }
    if args.iter().any(|arg| arg == "--dev-profile-check") {
        return if cfg!(debug_assertions) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    init_logging();
    install_panic_hook();
    log::info!("Glass Mixer {} starting (args: {:?})", env!("CARGO_PKG_VERSION"), &args[1..]);

    // Used by the uninstaller to stop the copy running from this executable's path.
    if args.iter().skip(1).any(|arg| arg.eq_ignore_ascii_case(exit_request::EXIT_ARG)) {
        let outcome = exit_request::request_exit_and_wait(exit_request::EXIT_WAIT);
        log::info!("--exit: {outcome:?}");
        return if outcome == exit_request::ExitOutcome::StillRunning { ExitCode::FAILURE } else { ExitCode::SUCCESS };
    }

    let Some(_instance) = single_instance::acquire() else {
        if should_activate_existing(&args, dev_profile_active()) {
            log::info!("another instance is running; activating it");
            window::activate_existing_instance();
        } else {
            log::info!("another instance is running; leaving it undisturbed");
        }
        return ExitCode::SUCCESS;
    };

    let dir = SettingsStore::default_dir().unwrap_or_else(|| PathBuf::from("."));
    let store = SettingsStore::new(&dir);
    let outcome = store.load();
    let load_error = outcome.warning().map(str::to_owned);
    if let LoadOutcome::FirstRun(_) = outcome {
        log::info!("first run: using default settings");
    }
    let settings = outcome.into_settings();
    if should_repair_startup_path(cfg!(debug_assertions), dev_profile_active()) {
        startup::repair_path_if_enabled();
    }

    let hidden = args.iter().any(|a| a == startup::MINIMIZED_ARG) || settings.start_minimized;
    let geometry = settings.window.and_then(WindowGeometry::sanitized);
    let restored_position = geometry.and_then(|g| on_screen(g, settings.window_position_physical));
    let geometry = geometry.filter(|_| restored_position.is_some());

    let start = StartOptions {
        profile: Profile::Live(store),
        settings,
        load_error,
        hidden,
        restored_position,
        force_opaque: false,
    };
    run_window(&args, start, geometry)
}

fn preview_requested(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| {
        let arg = a.to_ascii_lowercase();
        arg.starts_with("--optics-") || arg.starts_with("--preview")
    })
}

fn preview_options(args: &[String]) -> Result<StartOptions, ()> {
    use glass_mixer::settings::{Settings, Style, ThemeMode};
    let (mut replay, mut simulate) = (false, Simulate::default());
    let (mut style, mut scale, mut pattern, mut theme) = (None, None, false, ThemeMode::Dark);
    for arg in args.iter().skip(1) {
        match arg.as_str() {
            "--optics-preview" | "--optics-preview=classic" if style.is_none() => style = Some(Style::Classic),
            "--optics-preview=melted" if style.is_none() => style = Some(Style::LiquidGlass),
            "--preview-pattern" => pattern = true,
            "--preview-replay" => replay = true,
            "--preview-light" => theme = ThemeMode::Light,
            "--preview-high-contrast" => simulate.high_contrast = true,
            "--preview-no-animations" => simulate.no_animations = true,
            "--preview-no-transparency" => simulate.no_transparency = true,
            "--preview-no-backdrop" => simulate.no_backdrop = true,
            "--renderer=wgpu" => {}
            _ if arg.starts_with("--preview-scale=") && scale.is_none() => {
                scale = Some(match arg.strip_prefix("--preview-scale=") {
                    Some("100") => 1.0,
                    Some("125") => 1.25,
                    Some("150") => 1.5,
                    Some("200") => 2.0,
                    _ => return Err(()),
                });
            }
            _ => return Err(()),
        }
    }
    Ok(StartOptions {
        profile: Profile::Preview { pattern, scale, replay, simulate },
        settings: Settings { style: style.ok_or(())?, theme, ..Default::default() },
        load_error: None,
        hidden: false,
        restored_position: None,
        force_opaque: false,
    })
}

fn run_window(args: &[String], start: StartOptions, geometry: Option<WindowGeometry>) -> ExitCode {
    let preview = matches!(start.profile, Profile::Preview { .. });
    let icon = egui::IconData { rgba: render_app_icon(64, false), width: 64, height: 64 };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(if preview { "Glass Mixer - Optics Preview" } else { window::WINDOW_TITLE })
        .with_app_id(if preview { "GlassMixerOpticsPreview" } else { "GlassMixer" })
        .with_icon(Arc::new(icon))
        .with_min_inner_size([MIN_WIDTH, MIN_HEIGHT])
        // Always created visible: eframe shows the window after its first frame anyway.
        // When starting hidden, the app cloaks it and hides it once shown (no flash).
        .with_transparent(true);
    viewport = match geometry {
        Some(g) => viewport.with_inner_size([g.width, g.height]),
        None => viewport.with_inner_size([DEFAULT_WIDTH, DEFAULT_HEIGHT]),
    };
    let dev_renderer = std::env::var("GLASS_MIXER_DEV_RENDERER").ok();
    let result = if wants_wgpu_fallback(args, !preview && dev_profile_active(), dev_renderer.as_deref()) {
        run_with_renderer(eframe::Renderer::Wgpu, viewport, start)
    } else {
        run_with_renderer(eframe::Renderer::Glow, viewport.clone(), start.clone()).or_else(|gl_error| {
            log::warn!("OpenGL renderer failed ({gl_error}); trying the wgpu renderer with an opaque surface");
            run_with_renderer(eframe::Renderer::Wgpu, viewport, start)
        })
    };
    match result {
        Ok(()) => {
            log::info!("exited normally");
            ExitCode::SUCCESS
        }
        Err(e) => {
            log::error!("failed to start the user interface: {e}");
            if !preview {
                show_error(&format!("Glass Mixer couldn't start its window with either renderer.\n\n{e}"));
            }
            ExitCode::FAILURE
        }
    }
}

fn dev_profile_active() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("GLASS_MIXER_DEV_PROFILE").is_some_and(|dir| std::path::Path::new(&dir).is_absolute())
}

fn should_repair_startup_path(debug_build: bool, dev_profile: bool) -> bool {
    !debug_build && !dev_profile
}

fn should_activate_existing(args: &[String], dev_profile: bool) -> bool {
    !dev_profile && !preview_requested(args) && !args.iter().skip(1).any(|a| a == startup::MINIMIZED_ARG)
}

fn wants_wgpu_fallback(args: &[String], dev_profile: bool, dev_renderer: Option<&str>) -> bool {
    args.iter().skip(1).any(|arg| arg.eq_ignore_ascii_case("--renderer=wgpu"))
        || (dev_profile && dev_renderer.is_some_and(|value| value.eq_ignore_ascii_case("wgpu")))
}

fn run_with_renderer(
    renderer: eframe::Renderer,
    viewport: egui::ViewportBuilder,
    mut start: StartOptions,
) -> eframe::Result {
    let fallback = renderer == eframe::Renderer::Wgpu;
    start.force_opaque = fallback;
    let options = eframe::NativeOptions {
        viewport: viewport.with_transparent(!fallback),
        renderer,
        centered: start.restored_position.is_none(),
        persist_window: false,
        wgpu_options: fallback_wgpu_options(),
        ..Default::default()
    };
    eframe::run_native(window::WINDOW_TITLE, options, Box::new(move |cc| Ok(Box::new(MixerApp::new(cc, start)))))
}

/// The wgpu fallback uses Direct3D 12 or Vulkan, never wgpu's OpenGL backend: it
/// only runs after OpenGL has failed, and the GL backend's WGL thread can
/// deadlock with the driver's `DllMain` while the window is destroyed at exit.
/// The GL backend isn't compiled at all (see Cargo.toml); `WGPU_BACKEND` can
/// still narrow the choice to one backend for diagnostics.
fn fallback_wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu};
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = fallback_backends(wgpu::Backends::from_env(), dev_profile_active());
    WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(setup), ..Default::default() }
}

fn fallback_backends(
    from_env: Option<eframe::egui_wgpu::wgpu::Backends>,
    allow_gl_override: bool,
) -> eframe::egui_wgpu::wgpu::Backends {
    use eframe::egui_wgpu::wgpu::Backends;
    let default = Backends::DX12 | Backends::VULKAN;
    match from_env {
        Some(backends) if allow_gl_override => backends,
        Some(backends) => {
            let safe = backends - Backends::GL;
            if safe.is_empty() { default } else { safe }
        }
        None => default,
    }
}

#[derive(Clone, Copy)]
struct MonitorArea {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale: f32,
}

/// Version 1 positions were egui points divided by the *source monitor's* DPI.
/// Try every monitor. An ambiguous legacy position is centered rather than
/// guessed; version 2 positions are stored as physical screen pixels.
fn restore_position(g: WindowGeometry, physical: bool, monitors: &[MonitorArea]) -> Option<(i32, i32)> {
    let mut candidates = monitors.iter().filter_map(|m| {
        let scale = if physical { 1.0 } else { m.scale };
        let x = (g.x * scale).round() as i32;
        let y = (g.y * scale).round() as i32;
        let check_x = ((g.x + 40.0) * scale).round() as i32;
        let check_y = ((g.y + 20.0) * scale).round() as i32;
        (check_x >= m.left && check_x < m.right && check_y >= m.top && check_y < m.bottom).then_some((x, y))
    });
    let first = candidates.next()?;
    if candidates.next().is_some() { None } else { Some(first) }
}

fn on_screen(g: WindowGeometry, physical: bool) -> Option<(i32, i32)> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::core::BOOL;

    unsafe extern "system" fn visit(monitor: HMONITOR, _dc: HDC, _rect: *mut RECT, data: LPARAM) -> BOOL {
        let monitors = unsafe { &mut *(data.0 as *mut Vec<MonitorArea>) };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let mut x_dpi = 0;
            let mut y_dpi = 0;
            if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x_dpi, &mut y_dpi) }.is_ok() {
                let r = info.rcMonitor;
                monitors.push(MonitorArea {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                    scale: x_dpi as f32 / 96.0,
                });
            }
        }
        true.into()
    }

    let mut monitors = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(visit), LPARAM(&mut monitors as *mut _ as isize)) };
    restore_position(g, physical, &monitors)
}

fn log_dir() -> PathBuf {
    if dev_profile_active()
        && let Some(dir) = std::env::var_os("GLASS_MIXER_DEV_PROFILE")
    {
        return PathBuf::from(dir).join("logs");
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("GlassMixer")
}

struct RollingLog {
    path: PathBuf,
    file: Option<std::fs::File>,
    size: u64,
    limit: u64,
    line_start: bool,
}

impl RollingLog {
    fn open(path: PathBuf, limit: u64) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { path, file: Some(file), size, limit, line_start: true })
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        self.file.take();
        let old = self.path.with_file_name("glass-mixer.old.log");
        let _ = std::fs::rename(&self.path, old);
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        self.size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }
}

impl std::io::Write for RollingLog {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.line_start && self.size >= self.limit {
            self.rotate()?;
        }
        if self.file.is_none() {
            self.file = Some(std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?);
        }
        let written = std::io::Write::write(self.file.as_mut().expect("log is open"), buf)?;
        self.size = self.size.saturating_add(written as u64);
        if written > 0 {
            self.line_start = buf[written - 1] == b'\n';
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.as_mut().map_or(Ok(()), std::io::Write::flush)
    }
}

fn init_logging() {
    use simplelog::{ConfigBuilder, LevelFilter, WriteLogger};
    let dir = log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("glass-mixer.log");
    let config = ConfigBuilder::new()
        .add_filter_allow_str("glass_mixer")
        .set_time_offset_to_local()
        .unwrap_or_else(|b| b)
        .build();
    let level = if cfg!(debug_assertions) { LevelFilter::Debug } else { LevelFilter::Info };
    if let Ok(file) = RollingLog::open(path.clone(), 1024 * 1024) {
        let _ = WriteLogger::init(level, config, file);
        glass_mixer::diagnostics::set_log_file(path);
    }
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        default(info);
    }));
}

fn show_error(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::HSTRING;
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(window::WINDOW_TITLE), MB_OK | MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logging_rotates_after_a_line_crosses_the_limit() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!(
            "glass-mixer-log-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("glass-mixer.log");
        let mut log = RollingLog::open(path.clone(), 8).unwrap();
        log.write_all(b"one long ").unwrap();
        log.write_all(b"line\n").unwrap();
        log.write_all(b"next\n").unwrap();
        log.flush().unwrap();
        assert_eq!(std::fs::read(dir.join("glass-mixer.old.log")).unwrap(), b"one long line\n");
        assert_eq!(std::fs::read(&path).unwrap(), b"next\n");
        drop(log);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(dir.join("glass-mixer.old.log"));
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn wgpu_fallback_never_enables_the_opengl_backend_by_default() {
        use eframe::egui_wgpu::wgpu::Backends;
        let backends = fallback_backends(None, false);
        assert!(!backends.contains(Backends::GL), "wgpu's GL backend caused the exit deadlock (F-22)");
        assert!(backends.contains(Backends::DX12) && backends.contains(Backends::VULKAN));
        assert_eq!(
            fallback_backends(Some(Backends::GL), false),
            Backends::DX12 | Backends::VULKAN,
            "ambient WGPU_BACKEND=gl outside a dev profile must not re-enable the deadlocking GL backend"
        );
        assert_eq!(
            fallback_backends(Some(Backends::GL | Backends::DX12), false),
            Backends::DX12,
            "ambient WGPU_BACKEND strips GL outside a dev profile"
        );
        assert_eq!(
            fallback_backends(Some(Backends::GL), true),
            Backends::GL,
            "WGPU_BACKEND still overrides in a dev profile for diagnostics"
        );
        let options = fallback_wgpu_options();
        match options.wgpu_setup {
            eframe::egui_wgpu::WgpuSetup::CreateNew(setup) => {
                if !dev_profile_active() || std::env::var_os("WGPU_BACKEND").is_none() {
                    assert!(!setup.instance_descriptor.backends.contains(Backends::GL));
                }
            }
            other => panic!("unexpected wgpu setup {other:?}"),
        }
    }

    #[test]
    fn renderer_flag_or_dev_env_selects_the_wgpu_fallback() {
        let args = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(!wants_wgpu_fallback(&args(&["glass-mixer.exe"]), false, None));
        assert!(!wants_wgpu_fallback(&args(&["glass-mixer.exe"]), false, Some("wgpu")));
        assert!(wants_wgpu_fallback(&args(&["glass-mixer.exe"]), true, Some("wgpu")));
        assert!(wants_wgpu_fallback(&args(&["glass-mixer.exe", "--renderer=wgpu"]), false, None));
        assert!(wants_wgpu_fallback(&args(&["glass-mixer.exe", "--RENDERER=WGPU"]), false, None));
        assert!(!wants_wgpu_fallback(&args(&["glass-mixer.exe", "--renderer=glow"]), false, None));
    }

    #[test]
    fn preview_is_explicit_isolated_and_rejects_mixed_lifecycle_arguments() {
        use glass_mixer::settings::Style;
        let args =
            |flags: &[&str]| std::iter::once("app").chain(flags.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
        for (flag, style) in [("--optics-preview", Style::Classic), ("--optics-preview=melted", Style::LiquidGlass)] {
            let argv = args(&[flag, "--preview-scale=125", "--preview-pattern"]);
            assert!(preview_requested(&argv));
            let start = preview_options(&argv).unwrap();
            assert!(matches!(start.profile, Profile::Preview { pattern: true, scale: Some(1.25), replay: false, .. }));
            assert_eq!(start.settings.style, style);
            assert!(start.settings.glass && !start.hidden);
            for extra in [exit_request::EXIT_ARG, "--minimized", "--optics-preview", "--preview-scale=0", "--bad"] {
                assert!(preview_options(&args(&[flag, extra])).is_err());
            }
        }
        for flag in ["--preview-pattern", "--optics-preview=typo", "--OPTICS-PREVIEW"] {
            let argv = args(&[flag]);
            assert!(preview_requested(&argv) && preview_options(&argv).is_err());
        }
        assert!(!preview_requested(&args(&["--renderer=wgpu", "--minimized"])));
    }

    #[test]
    fn preview_simulates_one_windows_preference_per_flag() {
        use glass_mixer::app::Simulate;
        let none = Simulate::default();
        for (flag, expected) in [
            ("--preview-light", none),
            ("--preview-high-contrast", Simulate { high_contrast: true, ..none }),
            ("--preview-no-animations", Simulate { no_animations: true, ..none }),
            ("--preview-no-transparency", Simulate { no_transparency: true, ..none }),
            ("--preview-no-backdrop", Simulate { no_backdrop: true, ..none }),
        ] {
            let args = ["app", "--optics-preview", flag].map(str::to_owned);
            let start = preview_options(&args).unwrap();
            assert!(matches!(start.profile, Profile::Preview { simulate, .. } if simulate == expected), "{flag}");
        }
    }

    #[test]
    fn preview_never_activates_an_existing_mixer() {
        for flag in ["--optics-preview", "--optics-preview=melted", "--optics-preview=bad", "--preview-pattern"] {
            let args = vec!["glass-mixer.exe".to_owned(), flag.to_owned()];
            assert!(!should_activate_existing(&args, false), "{flag}");
        }
    }

    #[test]
    fn minimized_or_dev_profile_second_launch_skips_activation() {
        let args = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(should_activate_existing(&args(&["glass-mixer.exe"]), false));
        assert!(!should_activate_existing(&args(&["glass-mixer.exe", startup::MINIMIZED_ARG]), false));
        assert!(!should_activate_existing(&args(&["glass-mixer.exe"]), true));
    }

    #[test]
    fn restored_position_uses_the_target_monitors_dpi() {
        let monitors = [
            MonitorArea { left: 0, top: 0, right: 1920, bottom: 1080, scale: 1.0 },
            MonitorArea { left: 1920, top: 0, right: 4480, bottom: 1440, scale: 2.0 },
        ];
        let g = WindowGeometry { x: 2000.0, y: 100.0, width: 420.0, height: 640.0 };
        assert_eq!(restore_position(g, false, &monitors), Some((4000, 200)));
        assert_eq!(restore_position(WindowGeometry { x: 1100.0, ..g }, false, &monitors), None);
        assert_eq!(restore_position(WindowGeometry { x: 2200.0, y: 200.0, ..g }, true, &monitors), Some((2200, 200)));
        assert_eq!(restore_position(WindowGeometry { x: 5000.0, ..g }, true, &monitors), None);
    }

    #[test]
    fn startup_path_repair_is_skipped_in_debug_builds_and_dev_profiles() {
        assert!(should_repair_startup_path(false, false));
        assert!(!should_repair_startup_path(true, false));
        assert!(!should_repair_startup_path(false, true));
        assert!(!should_repair_startup_path(true, true));
    }
}
