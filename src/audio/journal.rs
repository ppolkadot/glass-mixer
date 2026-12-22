//! Durable recovery records for levels changed by reductions.

use super::attenuation::Level;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::PathBuf,
};

const LIMIT: usize = 64;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    device: String,
    session: String,
    instance: String,
    base: Level,
    expected: Vec<Level>,
}

#[derive(Default)]
pub(super) struct Journal {
    path: Option<PathBuf>,
    records: Vec<Record>,
    unavailable: bool,
    blocked_notice_sent: bool,
    #[cfg(test)]
    writes: usize,
}

#[derive(Debug, PartialEq)]
pub(super) enum Recovery {
    None,
    Changed,
    Conflict,
    Restore(String, Level),
}

impl Journal {
    #[cfg(test)]
    pub(super) fn write_count(&self) -> usize {
        self.writes
    }
    pub(super) fn has_key(&self, device: &str, session: &str) -> bool {
        self.records.iter().any(|r| r.device == device && r.session == session)
    }
    pub(super) fn load(dir: Option<PathBuf>) -> Self {
        let path = dir.map(|dir| dir.join("pending-restores.json"));
        let loaded =
            path.as_deref().ok_or_else(|| io::Error::other("No recovery storage directory")).and_then(|path| {
                let file = match fs::File::open(path) {
                    Ok(file) => file,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(e) => return Err(e),
                };
                let mut bytes = Vec::new();
                file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "Recovery journal exceeds the size limit"));
                }
                let records: Vec<Record> = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                let valid = |v: Level| v.volume.is_finite() && (0.0..=1.0).contains(&v.volume);
                let mut identities = std::collections::HashSet::new();
                if records.len() > LIMIT
                    || records.iter().any(|r| {
                        r.device.is_empty()
                            || r.session.is_empty()
                            || r.instance.is_empty()
                            || !identities.insert((r.device.as_str(), r.instance.as_str()))
                            || !valid(r.base)
                            || r.expected.is_empty()
                            || r.expected.len() > 3
                            || !r.expected.iter().copied().all(valid)
                    })
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Recovery journal contains invalid records",
                    ));
                }
                Ok(records)
            });
        match loaded {
            Ok(records) => Self { path, records, ..Self::default() },
            Err(e) => {
                // Keep the original at its known path, including across restarts.
                // Starting with an empty journal would overwrite evidence and owed restores.
                log::warn!("automatic volume reduction unavailable: {e}");
                Self { path, unavailable: true, ..Self::default() }
            }
        }
    }

    pub(super) fn take_blocked_notice(&mut self) -> bool {
        !std::mem::replace(&mut self.blocked_notice_sent, true)
    }

    fn replace(&mut self, records: Vec<Record>) -> io::Result<()> {
        if self.unavailable {
            return Err(io::Error::other("The recovery journal is unavailable"));
        }
        if records == self.records {
            return Ok(());
        }
        if let Some(path) = &self.path {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let bytes = serde_json::to_vec(&records).map_err(io::Error::other)?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err(io::Error::other("reduction journal is too large"));
            }
            let tmp = path.with_extension("json.tmp");
            let result = (|| {
                let mut file = fs::File::create(&tmp)?;
                io::Write::write_all(&mut file, &bytes)?;
                file.sync_all()?;
                drop(file);
                fs::rename(&tmp, path)
            })();
            if result.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            result?;
        }
        self.records = records;
        #[cfg(test)]
        {
            self.writes += 1;
        }
        Ok(())
    }

    pub(super) fn prepare(
        &mut self,
        device: &str,
        session: &str,
        instance: &str,
        base: Level,
        current: Level,
        target: Level,
    ) -> io::Result<()> {
        let mut records = self.records.clone();
        let intermediate = Level { volume: target.volume, muted: current.muted };
        let expected = vec![current, intermediate, target];
        let record =
            Record { device: device.into(), session: session.into(), instance: instance.into(), base, expected };
        if let Some(index) = records.iter().position(|r| r.instance == instance && r.device == device) {
            records[index] = record;
        } else {
            if records.len() >= LIMIT {
                return Err(io::Error::new(io::ErrorKind::StorageFull, "All recovery slots are occupied"));
            }
            records.push(record);
        }
        self.replace(records)
    }

    pub(super) fn remove_instance(&mut self, device: &str, instance: &str) -> io::Result<()> {
        let mut records = self.records.clone();
        records.retain(|r| r.device != device || r.instance != instance);
        self.replace(records)
    }

    pub(super) fn recovery(
        &mut self,
        device: &str,
        session: &str,
        instance: &str,
        current: Level,
        live: impl Fn(&str) -> bool,
    ) -> io::Result<Recovery> {
        let matching: Vec<&Record> =
            self.records.iter().filter(|r| r.device == device && r.session == session).collect();
        if matching.is_empty() {
            return Ok(Recovery::None);
        }
        let record = if let Some(exact) = matching.iter().find(|r| r.instance == instance).copied() {
            exact
        } else {
            if matching.iter().any(|r| live(&r.instance)) {
                return Ok(Recovery::None);
            }
            let base = matching[0].base;
            if matching.iter().any(|r| !r.base.matches(base)) {
                // An ambiguous relaunch is not proof the exact instances will never return.
                return Ok(Recovery::Conflict);
            }
            let mut eligible =
                matching.iter().filter(|r| r.expected.iter().any(|level| level.matches(current))).copied();
            let Some(record) = eligible.next() else {
                // This new instance changed its level; that says nothing about
                // the unresolved restores for the older instances.
                return Ok(Recovery::Changed);
            };
            if eligible.next().is_some() {
                return Ok(Recovery::Conflict);
            }
            record
        };
        if record.expected.iter().any(|level| level.matches(current)) {
            Ok(Recovery::Restore(record.instance.clone(), record.base))
        } else {
            let instance = record.instance.clone();
            self.remove_instance(device, &instance)?;
            Ok(Recovery::Changed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn level(volume: f32) -> Level {
        Level { volume, muted: false }
    }

    #[test]
    fn journal_is_written_before_the_caller_changes_volume_and_does_not_rewrite_identical_entries() {
        let dir = std::env::temp_dir().join(format!(
            "glass-mixer-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let mut journal = Journal::load(Some(dir.clone()));
        journal.prepare("d", "s", "i", level(1.0), level(1.0), level(0.5)).unwrap();
        assert!(dir.join("pending-restores.json").exists());
        let writes = journal.writes;
        journal.prepare("d", "s", "i", level(1.0), level(1.0), level(0.5)).unwrap();
        assert_eq!(journal.writes, writes);
        assert_eq!(
            Journal::load(Some(dir.clone())).recovery("d", "s", "new", level(0.5), |_| false).unwrap(),
            Recovery::Restore("i".into(), level(1.0))
        );
        let _ = fs::remove_file(dir.join("pending-restores.json"));
        let _ = fs::remove_dir(dir);
    }

    #[test]
    fn conflicting_bases_are_preserved_without_guessing() {
        let mut journal = Journal::default();
        journal.prepare("d", "s", "a", level(1.0), level(1.0), level(0.5)).unwrap();
        journal.prepare("d", "s", "b", level(0.8), level(0.8), level(0.4)).unwrap();
        assert_eq!(journal.recovery("d", "s", "new", level(0.5), |_| false).unwrap(), Recovery::Conflict);
        assert_eq!(journal.records.len(), 2);
    }

    #[test]
    fn recovery_only_uses_written_states_and_keeps_a_record_until_restore_succeeds() {
        let mut journal = Journal::default();
        let base = level(0.8);
        journal.prepare("d", "s", "old", base, base, level(0.4)).unwrap();
        assert_eq!(
            journal.recovery("d", "s", "new", level(0.4), |_| false).unwrap(),
            Recovery::Restore("old".into(), base)
        );
        assert!(journal.has_key("d", "s"), "a failed write must remain recoverable");
        journal.remove_instance("d", "old").unwrap();
        assert!(!journal.has_key("d", "s"));
        journal.prepare("d", "s", "old", base, base, level(0.4)).unwrap();
        assert_eq!(journal.recovery("d", "s", "new", level(0.6), |_| false).unwrap(), Recovery::Changed);
        assert!(journal.has_key("d", "s"), "a changed relaunch cannot retire an older record");
        assert_eq!(journal.recovery("d", "s", "old", level(0.6), |_| true).unwrap(), Recovery::Changed);
        assert!(!journal.has_key("d", "s"), "an exact instance changed by the user can be retired");
    }

    #[test]
    fn recovery_accepts_a_partially_written_volume_and_mute_pair() {
        let mut journal = Journal::default();
        let base = Level { volume: 0.8, muted: false };
        let target = Level { volume: 0.4, muted: true };
        let partial = Level { volume: 0.4, muted: false };
        journal.prepare("d", "s", "old", base, base, target).unwrap();
        assert_eq!(
            journal.recovery("d", "s", "new", partial, |_| false).unwrap(),
            Recovery::Restore("old".into(), base)
        );
    }

    #[test]
    fn an_intervened_live_instance_does_not_discard_another_instance() {
        let mut journal = Journal::default();
        journal.prepare("d", "s", "a", level(1.0), level(1.0), level(0.5)).unwrap();
        journal.prepare("d", "s", "b", level(1.0), level(1.0), level(0.5)).unwrap();
        assert_eq!(journal.recovery("d", "s", "a", level(0.7), |_| true).unwrap(), Recovery::Changed);
        assert_eq!(journal.records.len(), 1);
        assert_eq!(journal.records[0].instance, "b");
    }

    fn fixture_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "glass-mixer-journal-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ))
    }

    #[test]
    fn full_journal_keeps_each_owed_restore_after_reload() {
        let dir = fixture_dir("full");
        let mut journal = Journal::load(Some(dir.clone()));
        for i in 0..LIMIT {
            journal.prepare("d", &i.to_string(), &i.to_string(), level(1.0), level(1.0), level(0.5)).unwrap();
        }
        let path = dir.join("pending-restores.json");
        let prior = fs::read(&path).unwrap();
        assert!(journal.prepare("d", "extra", "extra", level(1.0), level(1.0), level(0.5)).is_err());
        assert_eq!(fs::read(&path).unwrap(), prior);
        let mut reloaded = Journal::load(Some(dir.clone()));
        assert_eq!(
            reloaded.recovery("d", "0", "new", level(0.5), |_| false).unwrap(),
            Recovery::Restore("0".into(), level(1.0))
        );
        reloaded.remove_instance("d", "0").unwrap();
        reloaded.prepare("d", "extra", "extra", level(1.0), level(1.0), level(0.5)).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn exact_instance_is_recovered_before_conflicting_base_fallback() {
        let mut journal = Journal::default();
        journal.prepare("d", "s", "a", level(1.0), level(1.0), level(0.5)).unwrap();
        journal.prepare("d", "s", "b", level(0.8), level(0.8), level(0.4)).unwrap();
        assert_eq!(
            journal.recovery("d", "s", "b", level(0.4), |_| true).unwrap(),
            Recovery::Restore("b".into(), level(0.8))
        );
        assert_eq!(journal.records.len(), 2);
    }

    #[test]
    fn malformed_journal_is_preserved_and_blocks_new_reductions() {
        let dir = fixture_dir("corrupt");
        fs::create_dir(&dir).unwrap();
        let path = dir.join("pending-restores.json");
        fs::write(&path, b"{broken").unwrap();
        let mut journal = Journal::load(Some(dir.clone()));
        assert!(journal.prepare("d", "s", "i", level(1.0), level(1.0), level(0.5)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn failed_replacement_keeps_the_old_record_on_disk_and_in_memory() {
        let dir = fixture_dir("write-failure");
        let mut j = Journal::load(Some(dir.clone()));
        j.prepare("d", "original", "a", level(1.0), level(1.0), level(0.5)).unwrap();
        let path = dir.join("pending-restores.json");
        let blocker = path.with_extension("json.tmp");
        let prior = fs::read(&path).unwrap();
        fs::create_dir(&blocker).unwrap();
        assert!(j.prepare("d", "new", "b", level(1.0), level(1.0), level(0.4)).is_err());
        assert!(!j.has_key("d", "new"));
        assert_eq!(fs::read(&path).unwrap(), prior);
        assert_eq!(
            Journal::load(Some(dir.clone())).recovery("d", "original", "a", level(0.5), |_| true).unwrap(),
            Recovery::Restore("a".into(), level(1.0))
        );
        fs::remove_dir(blocker).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn unexpected_relaunch_cannot_discard_a_different_instances_restore() {
        let mut j = Journal::default();
        j.prepare("d", "s", "a", level(1.0), level(1.0), level(0.5)).unwrap();
        j.prepare("d", "s", "b", level(1.0), level(1.0), level(0.4)).unwrap();
        assert_eq!(j.recovery("d", "s", "replacement", level(0.3), |_| false).unwrap(), Recovery::Changed);
        assert_eq!(j.recovery("d", "s", "a", level(0.5), |_| true).unwrap(), Recovery::Restore("a".into(), level(1.0)));
        assert_eq!(j.recovery("d", "s", "b", level(0.4), |_| true).unwrap(), Recovery::Restore("b".into(), level(1.0)));
    }

    #[test]
    fn duplicate_instance_records_are_not_loaded_or_overwritten() {
        let dir = fixture_dir("duplicate");
        fs::create_dir(&dir).unwrap();
        let path = dir.join("pending-restores.json");
        let mut j = Journal::default();
        j.prepare("d", "s", "i", level(1.0), level(1.0), level(0.5)).unwrap();
        let mut conflicting = j.records[0].clone();
        conflicting.base = level(0.8);
        j.records.push(conflicting);
        let bytes = serde_json::to_vec(&j.records).unwrap();
        fs::write(&path, &bytes).unwrap();
        let mut loaded = Journal::load(Some(dir.clone()));
        assert!(loaded.prepare("d", "new", "new", level(1.0), level(1.0), level(0.5)).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
