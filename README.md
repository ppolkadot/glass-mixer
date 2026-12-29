# Glass Mixer

![](assets/readme-icon.png)

**Turn down the game without turning down the call.** Glass Mixer is a native
Windows tray app for controlling each app's volume, switching speakers and
microphones, and sending an app to a different output.

[Download for Windows](https://github.com/ppolkadot/glass-mixer/releases/latest) · [What's new](https://github.com/ppolkadot/glass-mixer/blob/main/CHANGELOG.md) · [Report a problem](https://github.com/ppolkadot/glass-mixer/issues)

[![Windows CI](https://github.com/ppolkadot/glass-mixer/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ppolkadot/glass-mixer/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

## Download and start

- **Installer (.exe):** Adds a Start menu shortcut and an uninstaller. No administrator rights needed.
- **Portable (.zip):** Extract the ZIP and open **glass-mixer.exe**. Settings still live in your Windows user folder.

Both downloads are unsigned, so Windows SmartScreen may warn on first run.
The [signing policy](https://github.com/ppolkadot/glass-mixer/blob/main/CODE_SIGNING_POLICY.md) explains the current signing status.
Check a download before you run it. In PowerShell, compare this value with the
matching line in the release's **SHA256SUMS.txt** file:

```powershell
(Get-FileHash .\glass-mixer-0.9.0-setup.exe -Algorithm SHA256).Hash.ToLower()
```

1. Open Glass Mixer from the system tray. If you don't see it, check the tray overflow.
2. Play audio in the app you want to control. In **Mixer**, use its slider or mute button.
   Select the app's name to see balance, pinning, and any available output choices.
3. The top and bottom pickers change the Windows **default** output and input.
   To route just one app, use the output choice in that app's details.
   **Devices** lists the active speakers and microphones.

Closing the window normally leaves Glass Mixer in the tray. To quit, choose
**Exit** in the tray menu.

## Make it work the way you listen

- **Keep your usual apps close.** Pin them, search with **Ctrl+F**, or hide idle
  apps. If an idle app matches your search, choose **Show idle apps** to reveal it.
- **Save a setup you use often.** A preset can remember app levels and mutes,
  and optionally device choices or the master volume. Use **Apply now** when you
  want to restore it.
- **Make room for one app.** Solo, lower an app in the background, or duck it
  when you speak. Ducking reads the mic level; it doesn't record audio.
- **Pick a look.** Choose the Classic or Melted Glass style, a light or dark theme,
  and one of 14 accents under **Settings → Appearance**.
- **Use the keyboard.** Tab through controls. In a device picker, use the arrow
  keys to move, Enter to select, and Escape to close. Sliders respond to the arrow
  keys and the wheel. Global shortcuts are optional and unassigned by default.

## Windows support

Requires 64-bit Windows 10 version 1809 or later, or Windows 11. The app is
built in Rust on Windows Core Audio. It runs locally, without a web view or
telemetry.

Windows 11 can use Acrylic or Mica; Windows 10 uses a solid background.
**Settings → Glass effect** explains when glass isn't available. Glass Mixer
follows Windows high-contrast, transparency, and animation preferences.

**Refractive controls (beta)** bend what the app draws under a control while you
hold it. They are on by default wherever glass is active, and never capture your
desktop. If you prefer standard controls, turn them off in **Settings → Appearance**.
See [Styles and refractive controls](https://github.com/ppolkadot/glass-mixer/blob/main/docs/REFRACTIVE_CONTROLS.md).

Windows doesn't expose every sound as a separate app session. Per-app routing
and default-device switching also depend on Windows interfaces that aren't
available everywhere. If an app doesn't move to a new output, restart its
playback. See the [validation matrix](https://github.com/ppolkadot/glass-mixer/blob/main/docs/VALIDATION_MATRIX.md) for which
tests have been recorded. Physical audio devices and Narrator were not
manually tested for 0.9.0.

## Get help

If an app is missing, play something in it first. If a device list looks stale,
use **Settings → Refresh audio devices**. For other problems, open
**Settings → About** to generate a local diagnostic report. Review it before
sharing, and remove personal information from any logs you attach. Settings
are stored in **%APPDATA%\GlassMixer**; logs are under **%LOCALAPPDATA%\GlassMixer**.

## Build from source

Use the Windows MSVC Rust toolchain, Visual Studio Build Tools with the
**Desktop development with C++** workload, and a Windows SDK. The minimum
supported Rust version is 1.95. Inno Setup 6 is needed to build the installer.

```powershell
cargo build --release --locked
cargo test --locked
```

The executable is **target\release\glass-mixer.exe**. For packaging and manual
checks, see [Releasing](https://github.com/ppolkadot/glass-mixer/blob/main/docs/RELEASING.md), [Testing](https://github.com/ppolkadot/glass-mixer/blob/main/docs/TESTING.md), and
[Development scripts](https://github.com/ppolkadot/glass-mixer/blob/main/scripts/README.md). See [Architecture](https://github.com/ppolkadot/glass-mixer/blob/main/docs/ARCHITECTURE.md)
for how the UI and audio engine fit together.

Before opening a pull request, also run `cargo fmt --check` and
`cargo clippy --locked --all-targets -- -D warnings`. If you report a bug,
include the Windows version, affected device or app, and steps to reproduce it.

## License

Glass Mixer is [MIT licensed](LICENSE). Downloads include third-party notices
and the licenses for [Salted Flutters Polaris](https://github.com/ppolkadot/glass-mixer/blob/main/assets/fonts/LICENSE.txt) and
[Google Sans](https://github.com/ppolkadot/glass-mixer/blob/main/assets/fonts/GoogleSans-OFL.txt).
