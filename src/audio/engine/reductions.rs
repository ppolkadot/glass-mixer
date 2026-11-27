//! Solo, focus-rule, and microphone-ducking reductions and ledger writes.

use super::error::ApplyError;
use super::session::{Session, SessionSet};
use super::{Engine, WinResult, iter_sessions};
use crate::audio::Shared;
use crate::audio::attenuation::{Ledger, Level, Reduction};
use crate::audio::callbacks::OWN_EVENT_CONTEXT;
use crate::audio::com::is_fatal;
use crate::audio::journal::Recovery;
use crate::audio::model::AppKey;

/// Solo and ducking state: what should be lowered, and the ledger of
/// what was written so it can be undone safely.
pub(super) struct Reductions {
    pub(super) solo: Option<AppKey>,
    pub(super) solo_level: Reduction,
    pub(super) focus_rules: Vec<(AppKey, Reduction)>,
    /// The settled foreground app, `None` until one is known.
    pub(super) foreground: Option<AppKey>,
    pub(super) mic: Option<(Reduction, Vec<AppKey>)>,
    pub(super) mic_active: bool,
    pub(super) ledger: Ledger,
}

impl Reductions {
    pub(super) fn wanted(&self, key: &AppKey) -> Option<Reduction> {
        // System sounds are short alerts; Solo leaves them alone.
        let solo = self.solo.as_ref().filter(|solo| *solo != key && *key != AppKey::System).map(|_| self.solo_level);
        let focus = self.background_reduction(key);
        let mic = self
            .mic
            .as_ref()
            .filter(|(_, targets)| self.mic_active && targets.contains(key))
            .map(|(reduction, _)| *reduction);
        [solo, focus, mic].into_iter().flatten().reduce(Reduction::combine)
    }

    /// The focus rule lowering `key` now, if another app is in the foreground.
    pub(super) fn background_reduction(&self, key: &AppKey) -> Option<Reduction> {
        let foreground = self.foreground.as_ref()?;
        if foreground == key {
            return None;
        }
        self.focus_rules.iter().find(|(rule, _)| rule == key).map(|(_, reduction)| *reduction)
    }

    pub(super) fn active(&self) -> bool {
        self.solo.is_some()
            || !self.ledger.is_empty()
            || self.mic_active
            || (self.foreground.is_some() && !self.focus_rules.is_empty())
    }
}

impl Engine {
    pub(super) fn toggle_solo(&mut self, key: &AppKey) -> Result<Option<String>, ApplyError> {
        if self.reductions.solo.as_ref() == Some(key) {
            return self.end_solo();
        }
        let name = self.app_name(key).ok_or_else(|| {
            ApplyError::Message("That app has no audio session right now, so it can't be soloed.".into())
        })?;
        log::info!("solo started for app {:016x}", key.log_id());
        self.reductions.solo = Some(key.clone());
        Ok(Some(format!("Solo: {name}")))
    }

    pub(super) fn end_solo(&mut self) -> Result<Option<String>, ApplyError> {
        let Some(key) = self.reductions.solo.take() else {
            return Ok(None);
        };
        log::info!("solo ended for app {:016x}", key.log_id());
        let name = self.app_name(&key).unwrap_or_else(|| "the app".into());
        Ok(Some(format!("Solo ended for {name}")))
    }

    /// Writes the reductions that should apply now and undoes those that ended.
    pub(super) fn apply_reductions(&mut self, shared: &Shared) -> WinResult<()> {
        self.reduction_retry_pending = false;
        let mut blocked = std::collections::HashSet::new();
        let mut released_keys = std::collections::HashSet::new();
        let mut released_sessions = Vec::new();
        for s in self.all_sessions() {
            let Some(stable) = &s.stable_id else { continue };
            if released_keys.contains(&(s.device_id.clone(), stable.clone())) {
                continue;
            }
            if self.reductions.ledger.contains(&s.instance_id) || !self.journal.borrow().has_key(&s.device_id, stable) {
                continue;
            }
            let current = unsafe {
                s.simple.GetMasterVolume().and_then(|volume| Ok(Level { volume, muted: s.simple.GetMute()?.as_bool() }))
            };
            let Ok(current) = current else {
                blocked.insert(s.instance_id.clone());
                continue;
            };
            let recovery = self.journal.borrow_mut().recovery(&s.device_id, stable, &s.instance_id, current, |id| {
                self.all_sessions().any(|live| live.instance_id == id)
            });
            let (recorded, base) = match recovery {
                Ok(Recovery::Restore(recorded, base)) => (recorded, base),
                Ok(Recovery::None) => continue,
                Ok(Recovery::Changed) => {
                    released_sessions.push((s.instance_id.clone(), current));
                    continue;
                }
                Ok(Recovery::Conflict) => {
                    released_keys.insert((s.device_id.clone(), stable.clone()));
                    for same in self.all_sessions().filter(|candidate| {
                        candidate.device_id == s.device_id && candidate.stable_id.as_ref() == Some(stable)
                    }) {
                        if let Ok(level) = unsafe {
                            same.simple
                                .GetMasterVolume()
                                .and_then(|volume| Ok(Level { volume, muted: same.simple.GetMute()?.as_bool() }))
                        } {
                            released_sessions.push((same.instance_id.clone(), level));
                        }
                    }
                    continue;
                }
                Err(e) => {
                    log::warn!("couldn't inspect pending restore: {e}");
                    blocked.insert(s.instance_id.clone());
                    continue;
                }
            };
            if let Err(e) = self.journal.borrow_mut().prepare(&s.device_id, stable, &recorded, base, current, base) {
                log::warn!("couldn't journal pending restore: {e}");
                blocked.insert(s.instance_id.clone());
                continue;
            }
            let restored = unsafe {
                s.simple
                    .SetMasterVolume(base.volume, &OWN_EVENT_CONTEXT)
                    .and_then(|()| s.simple.SetMute(base.muted, &OWN_EVENT_CONTEXT))
            };
            if restored.is_ok() {
                if let Err(e) = self.journal.borrow_mut().remove_instance(&s.device_id, &recorded) {
                    log::warn!("couldn't finish pending restore: {e}");
                    blocked.insert(s.instance_id.clone());
                }
            } else {
                log::warn!("couldn't restore a previously lowered session");
                blocked.insert(s.instance_id.clone());
            }
        }
        for (instance, level) in released_sessions {
            self.reductions.ledger.release(&instance, level);
        }
        self.reduction_retry_pending = !blocked.is_empty();
        if let Some(key) = &self.reductions.solo
            && !self.all_sessions().any(|s| &s.key == key)
        {
            log::info!("solo ended: app {:016x} has no audio session left", key.log_id());
            self.reductions.solo = None;
            shared.push_announcement("Solo ended: the app closed its audio.");
        }
        if !self.reductions.active() {
            return Ok(());
        }
        let sessions = iter_sessions(&self.sessions)
            .filter(|s| !blocked.contains(&s.instance_id))
            .map(|s| (s, s.instance_id.as_str(), s.name.as_str(), &s.key));
        let journal = self.journal.clone();
        self.reduction_retry_pending |= execute_reductions(
            &mut self.reductions,
            sessions,
            |s| unsafe {
                s.simple.GetMasterVolume().and_then(|volume| Ok(Level { volume, muted: s.simple.GetMute()?.as_bool() }))
            },
            |s, v| unsafe { s.simple.SetMasterVolume(v, &OWN_EVENT_CONTEXT) },
            |s, m| unsafe { s.simple.SetMute(m, &OWN_EVENT_CONTEXT) },
            |s, change| {
                let result = match change {
                    Some((base, current, target)) => match &s.stable_id {
                        Some(stable) => {
                            journal.borrow_mut().prepare(&s.device_id, stable, &s.instance_id, base, current, target)
                        }
                        None => Err(std::io::Error::other("session identifier unavailable")),
                    },
                    None => journal.borrow_mut().remove_instance(&s.device_id, &s.instance_id),
                };
                if let Err(e) = result {
                    log::warn!("couldn't update reduction journal: {e}");
                    false
                } else {
                    true
                }
            },
        )?;
        Ok(())
    }

    /// Puts back every level a reduction changed (when it is still the written
    /// one), before the sessions are released.
    pub(super) fn release_reductions(&mut self) {
        let sets: Vec<&SessionSet> = self.sessions.iter().collect();
        release_in(&mut self.reductions.ledger, &sets, &self.journal);
        self.reductions.ledger = Ledger::default();
    }
}

/// Restores the levels reductions changed in `sets` and forgets those sessions.
pub(super) fn release_in(
    ledger: &mut Ledger,
    sets: &[&SessionSet],
    journal: &std::rc::Rc<std::cell::RefCell<crate::audio::journal::Journal>>,
) {
    let mut failed = 0;
    for s in sets.iter().flat_map(|set| set.sessions.iter()) {
        if !ledger.contains(&s.instance_id) {
            continue;
        }
        let current = unsafe { s.simple.GetMasterVolume().and_then(|v| Ok((v, s.simple.GetMute()?))) };
        let Ok((volume, muted)) = current else {
            failed += 1;
            continue;
        };
        let current = Level { volume, muted: muted.as_bool() };
        if let Some(base) = ledger.reconcile(&s.instance_id, current, None) {
            let prepared = s.stable_id.as_ref().is_some_and(|stable| {
                journal.borrow_mut().prepare(&s.device_id, stable, &s.instance_id, base, current, base).is_ok()
            });
            if !prepared || write_reduction(ledger, s, current, base, true).is_err() {
                failed += 1;
                continue;
            }
        }
        if !ledger.contains(&s.instance_id)
            && let Err(e) = journal.borrow_mut().remove_instance(&s.device_id, &s.instance_id)
        {
            log::warn!("couldn't finish reduction journal: {e}");
        }
    }
    if failed > 0 {
        log::warn!("{failed} lowered session(s) could not be restored");
    }
}

/// Returns `true` when a nonfatal read or write failed, so another pass is needed.
pub(super) fn execute_reductions<'a, S: 'a>(
    reductions: &mut Reductions,
    sessions: impl Iterator<Item = (&'a S, &'a str, &'a str, &'a AppKey)> + Clone,
    mut read_level: impl FnMut(&S) -> WinResult<Level>,
    mut set_volume: impl FnMut(&S, f32) -> WinResult<()>,
    mut set_mute: impl FnMut(&S, bool) -> WinResult<()>,
    mut journal: impl FnMut(&S, Option<(Level, Level, Level)>) -> bool,
) -> WinResult<bool> {
    let mut retry_needed = false;
    for (s, instance_id, name, key) in sessions.clone() {
        let wanted = reductions.wanted(key);
        if wanted.is_none() && !reductions.ledger.contains(instance_id) {
            continue;
        }
        let current = match read_level(s) {
            Ok(level) => level,
            Err(e) if is_fatal(e.code()) => return Err(e),
            Err(e) => {
                log::debug!("couldn't read {name} for a reduction: {e}");
                retry_needed = true;
                continue;
            }
        };
        let target = reductions.ledger.reconcile(instance_id, current, wanted);
        if reductions.ledger.entry(instance_id).is_none_or(|(_, _, released)| released) && !journal(s, None) {
            retry_needed = true;
        }
        if let Some(target) = target {
            let base = reductions.ledger.entry(instance_id).expect("planned reduction has a ledger entry").0;
            if !journal(s, Some((base, current, target))) {
                retry_needed = true;
                continue;
            }
            if let Err(e) = write_reduction_with(
                &mut reductions.ledger,
                instance_id,
                current,
                target,
                wanted.is_none(),
                |v| set_volume(s, v),
                |m| set_mute(s, m),
            ) {
                if is_fatal(e.code()) {
                    return Err(e);
                }
                log::warn!("couldn't change {name} for a reduction: {e}");
                retry_needed = true;
            } else if !reductions.ledger.contains(instance_id) && !journal(s, None) {
                retry_needed = true;
            }
        }
    }
    reductions.ledger.retain(|id| sessions.clone().any(|(_, instance_id, _, _)| instance_id == id));
    Ok(retry_needed)
}

fn write_reduction_with(
    ledger: &mut Ledger,
    instance_id: &str,
    current: Level,
    level: Level,
    restoring: bool,
    set_volume: impl FnOnce(f32) -> WinResult<()>,
    set_mute: impl FnOnce(bool) -> WinResult<()>,
) -> WinResult<()> {
    set_volume(level.volume)?;
    ledger.record_written(instance_id, Level { volume: level.volume, muted: current.muted });
    set_mute(level.muted)?;
    ledger.record_written(instance_id, level);
    if restoring {
        ledger.finish_restore(instance_id);
    }
    Ok(())
}

fn write_reduction(
    ledger: &mut Ledger,
    session: &Session,
    current: Level,
    level: Level,
    restoring: bool,
) -> WinResult<()> {
    write_reduction_with(
        ledger,
        &session.instance_id,
        current,
        level,
        restoring,
        |v| unsafe { session.simple.SetMasterVolume(v, &OWN_EVENT_CONTEXT) },
        |m| unsafe { session.simple.SetMute(m, &OWN_EVENT_CONTEXT) },
    )
}

pub(super) fn apps_lowered_in_background(reductions: &Reductions, apps: &[AppKey]) -> Vec<AppKey> {
    apps.iter().filter(|key| reductions.background_reduction(key).is_some()).cloned().collect()
}
