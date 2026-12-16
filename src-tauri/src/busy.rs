//! Long-running work that must not be cut short by a self-update restart
//! (#384: "never update while a cartridge install, copy or perf session is
//! running"). Commands that copy or download for minutes hold a guard for as
//! long as they run; `update_install` refuses while any is held.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub struct LongTasks(Arc<AtomicUsize>);

/// Held for the whole operation, including any thread it spawns.
pub struct LongTaskGuard(Arc<AtomicUsize>);

impl LongTasks {
    pub fn begin(&self) -> LongTaskGuard {
        self.0.fetch_add(1, Ordering::SeqCst);
        LongTaskGuard(Arc::clone(&self.0))
    }

    pub fn any_running(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

impl Drop for LongTaskGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_overlapping_guards_moved_across_threads() {
        let tasks = LongTasks::default();
        assert!(!tasks.any_running());
        let a = tasks.begin();
        let b = tasks.begin();
        std::thread::spawn(move || drop(a)).join().unwrap();
        assert!(tasks.any_running());
        drop(b);
        assert!(!tasks.any_running());
    }
}
