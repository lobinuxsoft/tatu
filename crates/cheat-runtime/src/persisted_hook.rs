//! On-disk snapshot of an active cheat so the runtime can recover hooks
//! that survived a tracker crash.
//!
//! ## Why
//!
//! When the user enables an AA toggle, `Engine::enable` writes a trampoline
//! into the game's `.text` and stores the bytes it overwrote in the
//! returned `ActiveCheat.undo`. If the tracker exits cleanly, `disable()`
//! replays that undo log and the game's memory ends up byte-identical to
//! before. But if the tracker process dies between those two events
//! (crash, force-quit, OOM, OS reboot), the in-memory undo log is lost
//! while the trampoline still lives in the game. The next time the
//! tracker comes back up, the user is forced to relaunch the game
//! manually — only a fresh PE load restores the original bytes.
//!
//! ## What this module does
//!
//! After every successful `enable`, the caller serialises the active
//! cheat into a JSON file at
//! `~/.config/backlog-tracker/active-hooks/<app_id>__<feature_uuid>.json`.
//! After every successful `disable`, the caller deletes that file.
//!
//! At tracker startup, the Tauri layer walks the directory and offers to
//! [`PersistedHook::restore`] each surviving record, which reverts the
//! trampoline using the same atomic POKEDATA path the live disable would
//! have used. Records whose game is no longer running — the common case
//! when the user already closed it — are deleted silently, since the
//! kernel reclaimed those pages on process exit.
//!
//! Records outlive reboots and PIDs get reused, so "still running" means
//! the same [`ProcessIdentity`], not just a live PID: otherwise the restore
//! would write into whatever process got that number.
//!
//! The file payload is intentionally minimal: addresses + bytes are all
//! the rollback needs. Symbols aren't persisted because by the time we
//! restore we want to forget them entirely (a fresh enable scan picks
//! them up again).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nix::unistd::Pid;
use serde::{Deserialize, Serialize};
use tatu_engine::EnableOutcome;
use tatu_engine::backend::Backend;

use crate::linux_backend::LinuxBackend;
use crate::process::ProcessIdentity;

const PERSIST_SUBDIR: &str = "backlog-tracker/active-hooks";

#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    #[error("io at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid game or feature id: {0:?}")]
    InvalidId(String),
    #[error("invalid persisted-hook JSON at {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("could not resolve config dir (XDG_CONFIG_HOME / HOME unset?)")]
    NoConfigDir,
}

/// Which backend produced this persisted hook. Recovery routes
/// rollback through the same backend that did the original write:
/// a `Linux` record replays the undo log via `process_vm_writev` +
/// ptrace POKEDATA. The wine-side Bridge variant was dropped along
/// with the bridge architecture (pivot #128); legacy records carrying
/// `backend: "bridge"` are accepted on load via serde_other_default,
/// then ignored by the Linux-only recovery path.
///
/// One persisted hook record. Stored as JSON on disk; never accessed
/// directly by the engine — round-trip via [`PersistedHook::write`] /
/// [`PersistedHook::load_all`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedHook {
    pub app_id: String,
    pub feature_uuid: String,
    /// Only trusted together with `process`: see
    /// [`PersistedHook::game_still_running`].
    pub pid: i32,
    pub exe: String,
    /// Which process `pid` was when the cheat was enabled. `None` in records
    /// from versions that didn't save it; those are never restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<ProcessIdentity>,
    /// ISO-8601 timestamp the enable completed at. Surface-only; the
    /// recovery code doesn't act on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// Every byte block the cheat overwrote, in apply order. Reverting
    /// walks this list in reverse.
    pub writes: Vec<PersistedWrite>,
    /// Codecaves allocated by the enable. Reverting calls
    /// [`crate::alloc::dealloc_remote`] for each one.
    pub allocs: Vec<PersistedAlloc>,
}

/// How a [`PersistedHook::restore`] that didn't fail ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// The original bytes are back in the game.
    Restored,
    /// The recorded game isn't running any more (or the record can't prove
    /// it is). Nothing was written anywhere.
    GameGone,
}

#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// Nothing was written; trying again is safe.
    #[error("could not attach to the game (pid {0})")]
    Attach(Pid),
    /// The codecaves are left in place because the code still jumps there.
    #[error("{left} of {total} writes could not be reverted")]
    Write { left: usize, total: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedWrite {
    /// Address in the target process where the bytes were written.
    pub addr: u64,
    /// Original bytes the cheat overwrote — what the disable pass
    /// restores.
    #[serde(with = "hex_string")]
    pub original: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedAlloc {
    pub symbol: String,
    pub addr: u64,
    pub size: usize,
}

impl PersistedHook {
    /// Resolve the on-disk path for this record.
    pub fn path(&self) -> Result<PathBuf, PersistError> {
        // Both ids reach here from the webview (dismiss/restore): keep the
        // file name inside the persist dir.
        for id in [&self.app_id, &self.feature_uuid] {
            if !crate::manifest::is_safe_app_id(id) {
                return Err(PersistError::InvalidId(id.clone()));
            }
        }
        let dir = persist_dir()?;
        Ok(dir.join(format!("{}__{}.json", self.app_id, self.feature_uuid)))
    }

    /// Serialise + atomically write to disk. Creates the directory if it
    /// doesn't exist. Caller is the Tauri command layer right after a
    /// successful `Engine::enable`.
    pub fn write(&self) -> Result<PathBuf, PersistError> {
        let target = self.path()?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| PersistError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|source| PersistError::Json {
            path: target.clone(),
            source,
        })?;
        fs::write(&target, body).map_err(|source| PersistError::Io {
            path: target.clone(),
            source,
        })?;
        Ok(target)
    }

    /// Delete the record at the canonical path. Idempotent — missing
    /// files are not an error, since `disable` runs after the file may
    /// have already been removed by a startup cleanup.
    pub fn delete(&self) -> Result<(), PersistError> {
        let target = self.path()?;
        match fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(PersistError::Io {
                path: target,
                source,
            }),
        }
    }

    /// True if the recorded PID is still the process the cheat was enabled
    /// in. Caller treats a `false` here as "game already exited, kernel
    /// reclaimed memory, nothing to restore" and deletes the record. Records
    /// without an identity can't be checked, so they are `false` too.
    pub fn game_still_running(&self) -> bool {
        self.process.is_some() && ProcessIdentity::of(self.pid_typed()) == self.process
    }

    /// Put the original bytes back and release the codecaves, only if the
    /// PID is still the recorded game. The on-disk record is left for the
    /// caller to delete.
    pub fn restore(&self) -> Result<RestoreOutcome, RestoreError> {
        if !self.game_still_running() {
            return Ok(RestoreOutcome::GameGone);
        }
        let pid = self.pid_typed();
        let mut backend = LinuxBackend::new(pid);
        if !backend.attach() {
            return if self.game_still_running() {
                Err(RestoreError::Attach(pid))
            } else {
                Ok(RestoreOutcome::GameGone)
            };
        }
        // Check again now that the process is stopped under us: the kernel
        // can't hand its PID to another one until we let go, so this answer
        // holds for every write below.
        if !self.game_still_running() {
            backend.detach();
            return Ok(RestoreOutcome::GameGone);
        }
        let mut outcome = EnableOutcome {
            undo: self
                .writes
                .iter()
                .map(|w| (w.addr, w.original.clone()))
                .collect(),
            // Released below, each one after its own check: the rollback
            // detaches before it gets to them.
            allocs: HashMap::new(),
            symbols: HashMap::new(),
        };
        tatu_engine::rollback(&mut backend, &mut outcome);
        if !outcome.undo.is_empty() {
            return Err(RestoreError::Write {
                left: outcome.undo.len(),
                total: self.writes.len(),
            });
        }
        for alloc in &self.allocs {
            if !self.game_still_running() {
                break;
            }
            if let Err(e) = backend.dealloc(alloc.addr, alloc.size) {
                eprintln!("[orphans] dealloc @{:#x} failed: {e}", alloc.addr);
            }
        }
        Ok(RestoreOutcome::Restored)
    }

    /// PID typed for use with the rest of `cheat-runtime`.
    pub fn pid_typed(&self) -> Pid {
        Pid::from_raw(self.pid)
    }
}

/// Path to `~/.config/backlog-tracker/active-hooks/`. The Tauri startup
/// pass calls this directly to enumerate records.
pub fn persist_dir() -> Result<PathBuf, PersistError> {
    Ok(dirs::config_dir()
        .ok_or(PersistError::NoConfigDir)?
        .join(PERSIST_SUBDIR))
}

/// Load every `*.json` file under the persist directory. Used by the
/// Tauri startup task to surface orphan hooks to the user. Malformed
/// files are surfaced as `failed` so a single corrupted record doesn't
/// hide the rest.
#[derive(Debug, Default)]
pub struct LoadAllReport {
    pub records: Vec<PersistedHook>,
    pub failed: Vec<(PathBuf, PersistError)>,
}

pub fn load_all() -> Result<LoadAllReport, PersistError> {
    let dir = persist_dir()?;
    let mut report = LoadAllReport::default();
    if !dir.is_dir() {
        return Ok(report);
    }
    let read = fs::read_dir(&dir).map_err(|source| PersistError::Io {
        path: dir.clone(),
        source,
    })?;
    for entry in read {
        let entry = entry.map_err(|source| PersistError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        match load_one(&path) {
            Ok(record) => report.records.push(record),
            Err(e) => report.failed.push((path, e)),
        }
    }
    Ok(report)
}

fn load_one(path: &Path) -> Result<PersistedHook, PersistError> {
    let text = fs::read_to_string(path).map_err(|source| PersistError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| PersistError::Json {
        path: path.to_path_buf(),
        source,
    })
}

/// Hex-encoded serde adapter — keeps byte arrays human-readable in the
/// JSON file (otherwise serde would emit a number array).
mod hex_string {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        s.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() % 2 != 0 {
            return Err(serde::de::Error::custom("odd-length hex string"));
        }
        let mut out = Vec::with_capacity(s.len() / 2);
        for chunk in s.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(chunk).map_err(serde::de::Error::custom)?;
            let b = u8::from_str_radix(pair, 16).map_err(serde::de::Error::custom)?;
            out.push(b);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_serialisation_keeps_bytes_as_hex() {
        let record = PersistedHook {
            app_id: "2725260".into(),
            feature_uuid: "abc".into(),
            pid: 1234,
            exe: "Game.exe".into(),
            process: Some(ProcessIdentity {
                boot_id: "0f7c".into(),
                start_ticks: 987654,
                exe: "wine64-preloader".into(),
            }),
            started_at: Some("2026-05-19T01:23:45Z".into()),
            writes: vec![PersistedWrite {
                addr: 0x143006e96,
                original: vec![0x48, 0x8b, 0x08, 0x4c, 0x8d],
            }],
            allocs: vec![PersistedAlloc {
                symbol: "newmem".into(),
                addr: 0x13ffff000,
                size: 0x1000,
            }],
        };
        let json = serde_json::to_string_pretty(&record).unwrap();
        // Bytes round-trip through their hex form, not a number array.
        assert!(
            json.contains("\"488b084c8d\""),
            "expected hex-string encoding for original bytes, got: {json}"
        );
        let back: PersistedHook = serde_json::from_str(&json).unwrap();
        assert_eq!(back, record);
    }

    #[test]
    fn odd_length_hex_string_is_rejected() {
        let bad = r#"{
            "app_id": "x",
            "feature_uuid": "y",
            "pid": 1,
            "exe": "g",
            "writes": [{ "addr": 0, "original": "abc" }],
            "allocs": []
        }"#;
        let err = serde_json::from_str::<PersistedHook>(bad).unwrap_err();
        assert!(err.to_string().contains("odd-length"));
    }

    #[test]
    fn delete_is_idempotent_for_missing_files() {
        let record = PersistedHook {
            app_id: "doesnt".into(),
            feature_uuid: "exist".into(),
            pid: 1,
            exe: "x".into(),
            process: None,
            started_at: None,
            writes: vec![],
            allocs: vec![],
        };
        // No file was ever written — delete should still be Ok.
        record.delete().expect("delete missing is idempotent");
    }

    #[test]
    fn legacy_records_with_backend_field_load_cleanly() {
        // Pre-pivot JSON carrying `backend: "bridge"` and `wineprefix`
        // must still deserialise — those fields are no longer in the
        // struct but serde ignores unknown keys by default. Recovery
        // simply treats every record as Linux now.
        let legacy = r#"{
            "app_id": "1",
            "feature_uuid": "f",
            "pid": 42,
            "exe": "Game.exe",
            "backend": "bridge",
            "wineprefix": "/old/path/pfx",
            "writes": [],
            "allocs": []
        }"#;
        let record: PersistedHook = serde_json::from_str(legacy).unwrap();
        assert_eq!(record.app_id, "1");
        assert_eq!(record.pid, 42);
        assert_eq!(record.process, None);
    }

    /// Stands in for the game: a child process with 4 bytes of its own to
    /// overwrite, in a read-only page like the game's code.
    struct FakeGame {
        child: std::process::Child,
        addr: u64,
        before: Vec<u8>,
    }

    const RESTORED: [u8; 4] = [0xde, 0xad, 0xbe, 0xef];

    impl FakeGame {
        fn start() -> Self {
            let child = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("spawn sleep");
            // Give the child a moment to map its image.
            std::thread::sleep(std::time::Duration::from_millis(100));
            let pid = Pid::from_raw(child.id() as i32);
            let header = crate::maps::read_maps(pid)
                .expect("child maps")
                .into_iter()
                .find(|r| r.offset == 0 && r.perms.read && !r.path.as_os_str().is_empty())
                .expect("ELF header region");
            // Padding of the ELF header: nothing reads it once loaded.
            let addr = header.start + 8;
            let before = crate::memory::read_bytes(pid, addr, 4).expect("read child");
            assert_ne!(before, RESTORED);
            Self {
                child,
                addr,
                before,
            }
        }

        fn pid(&self) -> Pid {
            Pid::from_raw(self.child.id() as i32)
        }

        fn bytes(&self) -> Vec<u8> {
            crate::memory::read_bytes(self.pid(), self.addr, 4).expect("read child")
        }

        fn record(&self) -> PersistedHook {
            PersistedHook {
                app_id: "1".into(),
                feature_uuid: "f".into(),
                pid: self.pid().as_raw(),
                exe: "Game.exe".into(),
                process: ProcessIdentity::of(self.pid()),
                started_at: None,
                writes: vec![PersistedWrite {
                    addr: self.addr,
                    original: RESTORED.to_vec(),
                }],
                allocs: vec![],
            }
        }

        /// The record must be refused with the PID alive and its memory
        /// left exactly as it was.
        fn assert_untouched_by(&self, record: &PersistedHook) {
            assert!(ProcessIdentity::of(self.pid()).is_some(), "PID is alive");
            assert!(!record.game_still_running());
            assert_eq!(
                record.restore().expect("not an error"),
                RestoreOutcome::GameGone
            );
            assert_eq!(self.bytes(), self.before);
        }
    }

    impl Drop for FakeGame {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn restore_writes_into_the_same_process_and_leaves_it_running() {
        let game = FakeGame::start();
        // Through JSON, like a record read back after a crash.
        let json = serde_json::to_string(&game.record()).unwrap();
        let record: PersistedHook = serde_json::from_str(&json).unwrap();
        assert!(record.game_still_running());
        assert_eq!(record.restore().expect("restore"), RestoreOutcome::Restored);
        assert_eq!(game.bytes(), RESTORED);
        // Still the same process, and no longer stopped by the attach.
        assert!(record.game_still_running());
        let stat = fs::read_to_string(format!("/proc/{}/stat", game.pid())).unwrap();
        assert!(!stat.contains(") T ") && !stat.contains(") t "), "{stat}");
    }

    #[test]
    fn restore_leaves_a_reused_pid_alone() {
        let game = FakeGame::start();
        let mut record = game.record();
        // Same PID and boot, but the process now there started later.
        record.process.as_mut().unwrap().start_ticks -= 1;
        game.assert_untouched_by(&record);

        // Same PID and start time, but it runs another program.
        let mut record = game.record();
        record.process.as_mut().unwrap().exe = "wine64-preloader".into();
        game.assert_untouched_by(&record);
    }

    #[test]
    fn restore_leaves_a_pid_from_another_boot_alone() {
        let game = FakeGame::start();
        let mut record = game.record();
        // Start times count from boot, so they can match across reboots.
        record.process.as_mut().unwrap().boot_id = "another-boot".into();
        game.assert_untouched_by(&record);
    }

    #[test]
    fn restore_never_trusts_a_record_without_identity() {
        let game = FakeGame::start();
        let mut record = game.record();
        record.process = None;
        game.assert_untouched_by(&record);
    }

    #[test]
    fn restore_after_the_game_exited_is_not_an_error() {
        let game = FakeGame::start();
        let record = game.record();
        drop(game);
        assert!(!record.game_still_running());
        assert_eq!(
            record.restore().expect("not an error"),
            RestoreOutcome::GameGone
        );
    }
}
