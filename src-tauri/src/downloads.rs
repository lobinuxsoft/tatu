//! Every download in flight, each with the stop signal its own Cancel button
//! reaches by token.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use tatu_net::Cancel;
use tauri::State;

/// Several can run at once. A second download of the *same* thing is
/// refused: they'd write the same half-downloaded copy.
#[derive(Default)]
pub struct Downloads(Mutex<Running>);

#[derive(Default)]
struct Running {
    /// The frontend's token for one download → its stop signal.
    by_token: HashMap<String, Cancel>,
    /// What is being downloaded right now, by any of them.
    names: HashSet<String>,
}

/// One download; its token and names are released when dropped.
pub struct Download {
    downloads: Arc<Downloads>,
    token: String,
    names: Vec<String>,
    /// What its Cancel button sets.
    pub cancel: Cancel,
}

impl Downloads {
    /// Nothing is being downloaded.
    pub fn is_idle(&self) -> bool {
        self.0.lock().is_ok_and(|r| r.by_token.is_empty())
    }

    /// A download the UI can cancel by `token`, before knowing what it will
    /// fetch ([`Download::reserve`]). Held by the work it belongs to, which
    /// outlives the command's borrow of the state.
    pub fn claim(self: &Arc<Self>, token: &str) -> Result<Download, String> {
        let mut running = self.0.lock().map_err(|e| e.to_string())?;
        let cancel = Cancel::new();
        running.by_token.insert(token.to_string(), cancel.clone());
        Ok(Download {
            downloads: Arc::clone(self),
            token: token.to_string(),
            names: Vec::new(),
            cancel,
        })
    }

    /// A no-op for a token that isn't running: a late click racing the
    /// download's own end isn't an error.
    pub fn cancel(&self, token: &str) {
        if let Ok(running) = self.0.lock()
            && let Some(cancel) = running.by_token.get(token)
        {
            cancel.cancel();
        }
    }
}

impl Download {
    /// Take what this download will fetch, or refuse: another one is already
    /// fetching one of them.
    pub fn reserve(&mut self, names: &[&str]) -> Result<(), String> {
        let mut running = self.downloads.0.lock().map_err(|e| e.to_string())?;
        if let Some(busy) = names.iter().find(|name| running.names.contains(**name)) {
            return Err(format!("Ya se está descargando {busy}"));
        }
        for name in names {
            running.names.insert((*name).to_string());
            self.names.push((*name).to_string());
        }
        Ok(())
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        if let Ok(mut running) = self.downloads.0.lock() {
            running.by_token.remove(&self.token);
            for name in &self.names {
                running.names.remove(name);
            }
        }
    }
}

/// Runs `work` off the main thread and waits for it, or for `cancel`: a
/// lookup it is in the middle of can't hold Cancel back. Left behind that
/// way, `work` must write nothing more, so it checks `cancel` (or downloads
/// with it) right before writing.
pub async fn blocking(
    cancel: Cancel,
    work: impl FnOnce(&Cancel) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let signal = cancel.clone();
        tatu_net::run(&cancel, move || work(&signal))?
    })
    .await
    .map_err(|e| format!("Task error: {e}"))?
}

/// Every Cancel button of a download: stops the one started under `token`.
#[tauri::command]
pub fn cancel_download(downloads: State<'_, Arc<Downloads>>, token: String) {
    downloads.cancel(&token);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_does_not_wait_for_a_stuck_lookup() {
        let cancel = Cancel::new();
        let button = cancel.clone();
        let started = std::time::Instant::now();
        let stuck = blocking(cancel, move |signal| {
            button.cancel();
            std::thread::sleep(std::time::Duration::from_secs(20));
            signal.check()?;
            unreachable!("it checks before writing");
        });
        assert_eq!(
            tauri::async_runtime::block_on(stuck),
            Err("Descarga cancelada".to_string())
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn downloads_run_side_by_side_but_never_on_the_same_file() {
        let downloads = Arc::new(Downloads::default());
        let mut first = downloads.claim("t1").unwrap();
        first.reserve(&["nvngx_dlss.dll"]).unwrap();
        // Another game, another file: fine. The same file: refused.
        let mut second = downloads.claim("t2").unwrap();
        second.reserve(&["libxess.dll"]).unwrap();
        assert!(
            downloads
                .claim("t3")
                .unwrap()
                .reserve(&["nvngx_dlss.dll"])
                .is_err()
        );

        // Cancel reaches the one that asked for it, and no other.
        downloads.cancel("t2");
        assert!(!first.cancel.is_cancelled());
        assert!(second.cancel.is_cancelled());
        downloads.cancel("gone");

        // Finished: its files and token are free again.
        drop(first);
        let mut third = downloads.claim("t4").unwrap();
        third.reserve(&["nvngx_dlss.dll"]).unwrap();
        drop(second);
        drop(third);
        let running = downloads.0.lock().unwrap();
        assert!(running.names.is_empty() && running.by_token.is_empty());
    }
}
