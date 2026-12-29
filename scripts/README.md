# Development and packaging scripts

Run these from Windows PowerShell in the repository root.

| Script | Purpose |
| --- | --- |
| `lifecycle.ps1` | Launches a debug build with a temporary, isolated settings profile; checks its window, single-instance guard, close-to-tray, and clean timed shutdown. |
| `ui-automation.ps1` | Reads the visible window's UI Automation tree and checks the four view selectors (in the order Mixer, Devices, Presets, Settings), that Settings has a single route, that Settings toggles expose descriptions through `FullDescription` or `HelpText`, and that every interactive control has an accessible name. It then activates the window and checks that real `Tab` traversal focuses and scrolls an off-screen control into view. `-ExerciseAudio` optionally invokes System sounds mute and volume controls, restoring their original values. |
| `capture-window.ps1` | Saves the selected Glass Mixer window to `target/window-capture.png` with `PrintWindow`. |
| `verify-ui.ps1` | Launches an isolated debug instance, runs the read-only UI Automation check, and captures its window. |
| `hotkey-smoke.ps1` | Starts an isolated debug instance with Ctrl+Alt+F23 bound to show/hide, sends the chord, and checks both hidden and visible states. `-Minimized` also tests opening from a hidden startup. |
| `package.ps1` | Checks version consistency, builds a release portable zip and, when Inno Setup is installed, an installer, writes the SHA-256 checksums, and verifies the result. Both packages include `LICENSE` and `THIRD-PARTY-NOTICES.txt`. |
| `check-version.ps1` | Checks that `Cargo.toml`, `Cargo.lock`, `assets/app.manifest`, the installer defaults and the `CHANGELOG.md` heading agree, and that `upgrade-test.ps1` upgrades from the previous version (`-Tag` for a release tag, `-Exe` for a built executable). |
| `verify-package.ps1` | Opens the portable zip and the installer in `dist\` and checks their exact contents, versions, 64-bit build, embedded font notice, byte-exact licenses, signature state and checksums. `-WriteChecksums` writes `SHA256SUMS.txt`; `-RequireSigned` fails on unsigned files. |
| `release-notes.ps1` | Writes a version's release notes from its `CHANGELOG.md` section, with the downloads and the signing status. |
| `installer-smoke.ps1` | Builds two test installers under a different identity (separate install folder, uninstall entry and Start menu shortcut, built from the debug exe), then runs a fresh install, an upgrade over a running copy and an uninstall of a running copy, and proves the real installation unchanged. Needs Inno Setup 6 and a desktop session. `-KeepFiles` keeps the temporary folder. |
| `upgrade-test.ps1` | Run by `release.yml` only. On a disposable GitHub-hosted runner, installs the published setup (pinned by SHA-256), the exact candidate setup over it, the published one again and the candidate again, then uninstalls, all under the real identity. Checks executables, versions, files, shortcuts, launch at login and settings at each step, and that the app was never opened. Refuses to run on a desktop edition of Windows or where Glass Mixer exists. |
| `third-party-notices.ps1` | Writes `THIRD-PARTY-NOTICES.txt` (`-OutFile`) from `cargo metadata`: every crate compiled into the Windows executable, with its license and the license files it ships. `package.ps1` runs it; CI checks that it succeeds. |

The lifecycle, UI verification, and hotkey smoke scripts refresh the debug build before launching it. For direct UI Automation and capture, build and launch the app first:

```powershell
cargo build
powershell -ExecutionPolicy Bypass -File scripts\lifecycle.ps1
powershell -ExecutionPolicy Bypass -File scripts\ui-automation.ps1 -ProcessId 1234
powershell -ExecutionPolicy Bypass -File scripts\capture-window.ps1 -ProcessId 1234
```

The lifecycle script removes only its own temporary profile. In debug builds,
`GLASS_MIXER_DEV_PROFILE` also gives the app separate settings and a separate
single-instance mutex; `GLASS_MIXER_DEV_EXIT_AFTER_MS` makes it exit cleanly
after the given time. `GLASS_MIXER_DEV_RENDERER=wgpu` selects the opaque
fallback path for a debug-profile test, and `--renderer=wgpu` forces the
opaque fallback on the command line in both release and debug builds.
`lifecycle.ps1` and `verify-ui.ps1` also accept `-Renderer wgpu`. Release
builds ignore the `GLASS_MIXER_DEV_*` environment variables.

To look at the interface with sample data, without audio, a tray icon, shortcuts or
saved settings, use the preview options in
[Styles and refractive controls](../docs/REFRACTIVE_CONTROLS.md#preview-without-audio-or-settings).
They work in release and debug builds.

Packaging skips signing when `GLASS_MIXER_SIGN_CERT_SHA1` is unset. To sign,
install a code-signing certificate with its private key in the current user's
certificate store, then set the 40-digit thumbprint in that environment variable.
Set `GLASS_MIXER_SIGNTOOL` if `signtool.exe` is not on `PATH`. Optionally set
`GLASS_MIXER_SIGN_TIMESTAMP_URL` to an RFC 3161 timestamp service. The script
signs and verifies both the release exe and, if built, the installer before
reporting success. Keep the certificate and private key out of this repository.
