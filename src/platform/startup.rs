//! Launch at Windows login via the per-user `Run` registry key (no admin needed).
//!
//! The registry is the single source of truth: the setting is not duplicated in
//! `settings.json`, so it can't drift if the user changes it in Task Manager.

use super::reg_string;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_SZ, RRF_RT_REG_BINARY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "GlassMixer";
pub const MINIMIZED_ARG: &str = "--minimized";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginState {
    Disabled,
    Enabled,
    /// Registered, but disabled in Task Manager's Startup apps page.
    BlockedByUser,
    ApprovalUnknown,
}

fn command_line() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {MINIMIZED_ARG}", exe.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Approval {
    Missing,
    Allowed,
    Blocked,
    Unknown,
}

fn classify_approval(error: WIN32_ERROR, size: u32, first: u8) -> Approval {
    match (error, size, first) {
        (ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND, _, _) => Approval::Missing,
        (ERROR_SUCCESS, 12, 2 | 6) => Approval::Allowed,
        (ERROR_SUCCESS, 12, value) if value & 1 == 1 => Approval::Blocked,
        _ => Approval::Unknown,
    }
}

fn startup_approval() -> Approval {
    let mut data = [0u8; 12];
    let mut size = data.len() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(APPROVED_KEY),
            &HSTRING::from(VALUE_NAME),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    classify_approval(err, size, data[0])
}

pub fn state() -> LoginState {
    if reg_string(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME).is_none() {
        return LoginState::Disabled;
    }
    match startup_approval() {
        Approval::Missing | Approval::Allowed => LoginState::Enabled,
        Approval::Blocked => LoginState::BlockedByUser,
        Approval::Unknown => LoginState::ApprovalUnknown,
    }
}

fn write_run_command(command: &str) -> WIN32_ERROR {
    let wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            &HSTRING::from(VALUE_NAME),
            REG_SZ.0,
            Some(wide.as_ptr() as *const _),
            (wide.len() * 2) as u32,
        )
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let run_key = HSTRING::from(RUN_KEY);
    let name = HSTRING::from(VALUE_NAME);
    if enabled {
        let cmd = command_line().ok_or("Couldn't determine the application path.")?;
        let err = write_run_command(&cmd);
        err.ok().map_err(|e| format!("Couldn't enable launch at login: {}", e.message()))?;
        // Clear a previous "disabled in Task Manager" flag, since the user explicitly opted in.
        let approved = [2u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let _ = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(APPROVED_KEY),
                &name,
                REG_BINARY.0,
                Some(approved.as_ptr() as *const _),
                approved.len() as u32,
            )
        };
        log::info!("launch at login enabled: {cmd}");
    } else {
        let err = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &run_key, &name) };
        if !matches!(err, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Err(format!("Couldn't disable launch at login: {}", err.to_hresult().message()));
        }
        log::info!("launch at login disabled");
    }
    Ok(())
}

fn registered_exe(command: &str) -> Option<&std::path::Path> {
    let command = command.trim();
    let path = if let Some(quoted) = command.strip_prefix('"') {
        let (path, rest) = quoted.split_once('"')?;
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        path
    } else {
        let (path, rest) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
        if !rest.trim().is_empty() && !rest.trim_start().starts_with('-') {
            return None;
        }
        path
    };
    let path = std::path::Path::new(path);
    if path.is_absolute() { Some(path) } else { None }
}

fn can_repair(original: &str, observed: Option<&str>, approval: Approval, missing_exe: bool) -> bool {
    missing_exe && observed == Some(original) && matches!(approval, Approval::Missing | Approval::Allowed)
}

/// Repair only the Run path. Automatic repair never writes StartupApproved.
pub fn repair_path_if_enabled() {
    let Some(current) = reg_string(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME) else { return };
    let missing_exe = registered_exe(&current).is_some_and(|path| path.try_exists().is_ok_and(|exists| !exists));
    if !missing_exe {
        return;
    }
    let Some(replacement) = command_line() else { return };
    let approval = startup_approval();
    let observed = reg_string(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
    if can_repair(&current, observed.as_deref(), approval, missing_exe) && replacement != current {
        let result = write_run_command(&replacement);
        if result.is_err() {
            log::warn!("couldn't repair launch at login: {}", result.to_hresult().message());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_the_executable_and_starts_minimized() {
        let expected = format!("\"{}\" {MINIMIZED_ARG}", std::env::current_exe().unwrap().display());
        assert_eq!(command_line().as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn extracts_registered_executable_without_guessing_ambiguous_paths() {
        assert_eq!(
            registered_exe(r#""C:\Program Files\Glass Mixer\glass-mixer.exe" --minimized"#),
            Some(std::path::Path::new(r"C:\Program Files\Glass Mixer\glass-mixer.exe"))
        );
        assert_eq!(registered_exe(r"C:\Apps\mixer.exe --minimized"), Some(std::path::Path::new(r"C:\Apps\mixer.exe")));
        assert_eq!(registered_exe(r"C:\Program Files\mixer.exe --minimized"), None);
        assert_eq!(registered_exe(r#""C:\Apps\mixer.exe"#), None);
        assert_eq!(registered_exe(""), None);
    }
    #[test]
    fn repair_preserves_disabled_unknown_and_concurrently_changed_registrations() {
        let stale = r#""C:\Gone\glass-mixer.exe" --minimized"#;
        let current = r#""C:\New\glass-mixer.exe" --minimized"#;
        for (observed, approval, gone, expected) in [
            (Some(stale), Approval::Missing, true, true),
            (Some(stale), Approval::Allowed, true, true),
            (Some(stale), Approval::Blocked, true, false),
            (Some(stale), Approval::Unknown, true, false),
            (None, Approval::Allowed, true, false),
            (Some(current), Approval::Allowed, true, false),
            (Some(stale), Approval::Allowed, false, false),
        ] {
            assert_eq!(can_repair(stale, observed, approval, gone), expected);
        }
    }

    #[test]
    fn startup_approval_distinguishes_absence_from_denial_and_bad_data() {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        assert_eq!(classify_approval(ERROR_FILE_NOT_FOUND, 0, 0), Approval::Missing);
        assert_eq!(classify_approval(ERROR_ACCESS_DENIED, 12, 2), Approval::Unknown);
        assert_eq!(classify_approval(ERROR_SUCCESS, 0, 2), Approval::Unknown);
        assert_eq!(classify_approval(ERROR_SUCCESS, 12, 0), Approval::Unknown);
        assert_eq!(classify_approval(ERROR_SUCCESS, 12, 3), Approval::Blocked);
        assert_eq!(classify_approval(ERROR_SUCCESS, 12, 6), Approval::Allowed);
    }
}
