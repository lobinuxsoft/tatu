//! The two steps of "Reportar un problema": what the dialog shows, and the
//! GitHub link for what the user left in it. See `issue_report`.

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::SharedState;
use crate::issue_report::{Scrubber, environment, issue_url};

#[derive(Serialize)]
pub struct ReportDraft {
    environment: String,
    errors: String,
}

#[derive(Serialize)]
pub struct ReportLink {
    url: String,
    /// Some text was cut to fit in a link.
    shortened: bool,
}

fn scrubber(state: &State<'_, SharedState>) -> Result<Scrubber, String> {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME"));
    let state = state.lock().map_err(|e| e.to_string())?;
    Scrubber::new(&state, dirs::home_dir().as_deref(), user.ok().as_deref())
        .map_err(|e| e.to_string())
}

/// `errors`: the last failures the UI saw, already as text.
#[tauri::command]
pub async fn issue_report_draft(
    app: AppHandle,
    errors: Vec<String>,
    state: State<'_, SharedState>,
) -> Result<ReportDraft, String> {
    let scrubber = scrubber(&state)?;
    let version = app.package_info().version.to_string();
    Ok(ReportDraft {
        environment: scrubber.scrub(&environment(
            &version,
            &tatu_updater::InstallKind::current(),
        )),
        errors: scrubber.scrub(&errors.join("\n")),
    })
}

/// Scrubs again: the user may have pasted anything since the draft.
#[tauri::command]
pub async fn issue_report_link(
    description: String,
    environment: String,
    errors: String,
    state: State<'_, SharedState>,
) -> Result<ReportLink, String> {
    let scrubber = scrubber(&state)?;
    let (url, shortened) = issue_url(
        &scrubber.scrub(&description),
        &scrubber.scrub(&environment),
        &scrubber.scrub(&errors),
    );
    Ok(ReportLink { url, shortened })
}
