//! Runs a real-audio integration suite with per-session before/after checks.

use std::{collections::BTreeMap, process::ExitCode};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eCapture, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::Interface;

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Session {
    volume: ISimpleAudioVolume,
    level: f32,
    muted: bool,
    pid: u32,
}

fn snapshot() -> windows::core::Result<BTreeMap<String, Session>> {
    let mut result = BTreeMap::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        for flow in [eRender, eCapture] {
            let collection = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..collection.GetCount()? {
                let device = collection.Item(i)?;
                let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
                let list = manager.GetSessionEnumerator()?;
                for j in 0..list.GetCount()? {
                    let control: IAudioSessionControl2 = list.GetSession(j)?.cast()?;
                    let ptr = control.GetSessionInstanceIdentifier()?;
                    let id = ptr.to_string();
                    CoTaskMemFree(Some(ptr.0 as *const _));
                    let volume: ISimpleAudioVolume = control.cast()?;
                    let session = Session {
                        level: volume.GetMasterVolume()?,
                        muted: volume.GetMute()?.as_bool(),
                        pid: control.GetProcessId().unwrap_or(0),
                        volume,
                    };
                    if result.insert(id?, session).is_some() {
                        return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_UNEXPECTED));
                    }
                }
            }
        }
    }
    Ok(result)
}

struct Baseline {
    sessions: BTreeMap<String, Session>,
    armed: bool,
}
impl Drop for Baseline {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let current = match snapshot() {
            Ok(current) => current,
            Err(e) => {
                eprintln!("RESTORE FAILED: could not re-enumerate sessions: {e}");
                return;
            }
        };
        for (id, session) in &self.sessions {
            if !current.contains_key(id) {
                continue;
            }
            unsafe {
                if session.volume.GetMasterVolume().is_ok_and(|v| (v - session.level).abs() > 0.0001)
                    && let Err(e) = session.volume.SetMasterVolume(session.level, std::ptr::null())
                {
                    eprintln!("RESTORE FAILED: {e}");
                }
                if session.volume.GetMute().is_ok_and(|v| v.as_bool() != session.muted)
                    && let Err(e) = session.volume.SetMute(session.muted, std::ptr::null())
                {
                    eprintln!("RESTORE FAILED: {e}");
                }
            }
        }
    }
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let target = std::env::args().nth(1).ok_or("pass audio_integration or devices_integration")?;
    if target != "audio_integration" && target != "devices_integration" {
        return Err("unsupported test target".into());
    }
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let _com = Com;
    let mut before = Baseline { sessions: snapshot()?, armed: true };
    for (id, s) in &before.sessions {
        println!("BEFORE | {id} | pid={} | {:.6} | muted={}", s.pid, s.level, s.muted);
    }
    let status = std::process::Command::new("cargo")
        .args(["test", "--test", &target, "--", "--ignored", "--test-threads=1"])
        .status()?;
    let after = snapshot()?;
    for (id, now) in &after {
        println!("AFTER | {id} | pid={} | {:.6} | muted={}", now.pid, now.level, now.muted);
        if !before.sessions.contains_key(id) {
            println!("NEW | {id}");
        }
    }
    for (id, original) in &before.sessions {
        let Some(now) = after.get(id) else {
            println!("DISAPPEARED | {id}");
            continue;
        };
        unsafe {
            if (now.level - original.level).abs() > 0.0001
                && let Err(e) = original.volume.SetMasterVolume(original.level, std::ptr::null())
            {
                eprintln!("RESTORE FAILED | {id} | volume: {e}");
            }
            if now.muted != original.muted
                && let Err(e) = original.volume.SetMute(original.muted, std::ptr::null())
            {
                eprintln!("RESTORE FAILED | {id} | mute: {e}");
            }
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    let final_state = snapshot()?;
    let mut unrestored = false;
    for (id, original) in &before.sessions {
        if let Some(now) = final_state.get(id) {
            let matches = (now.level - original.level).abs() <= 0.0001 && now.muted == original.muted;
            println!("FINAL | {id} | {:.6} | muted={} | matches={matches}", now.level, now.muted);
            unrestored |= !matches;
        } else {
            println!("FINAL DISAPPEARED | {id}");
        }
    }
    if !unrestored {
        before.armed = false;
    }
    Ok(status.success() && !unrestored)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("Audio test monitor failed: {e}");
            ExitCode::FAILURE
        }
    }
}
