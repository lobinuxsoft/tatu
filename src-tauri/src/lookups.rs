//! The lookup that goes over the whole library asking about one game at a
//! time (its details, its DRM, the titles of a store) and that the job bar's
//! Cancel stops.

use std::sync::{Mutex, PoisonError};

use tatu_net::Cancel;
use tauri::State;

/// The stop signal of the one running. The frontend does them one after the
/// other; a new one stops whatever was left of the previous.
#[derive(Default)]
pub struct Lookups(Mutex<Cancel>);

impl Lookups {
    pub fn begin(&self) -> Cancel {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        current.cancel();
        *current = Cancel::new();
        current.clone()
    }

    /// A no-op when nothing is running.
    pub fn cancel(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancel();
    }
}

#[tauri::command]
pub fn cancel_lookup(lookups: State<'_, Lookups>) {
    lookups.cancel();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reaches_only_the_one_running() {
        let lookups = Lookups::default();
        lookups.cancel();
        let first = lookups.begin();
        assert!(!first.is_cancelled());
        let second = lookups.begin();
        assert!(first.is_cancelled() && !second.is_cancelled());
        lookups.cancel();
        assert!(second.is_cancelled());
        assert!(!lookups.begin().is_cancelled());
    }
}
