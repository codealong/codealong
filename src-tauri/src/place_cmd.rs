//! Shared app-side helper for server calls that open or move a session into a `start::Place` and
//! then bring that place's app forward on this machine (`lib.rs` `resume_session`,
//! `switch_session_place`).

use crate::{blocking, front, peerfeed, quick, start, view};

pub(crate) async fn call_and_front(
    app: tauri::AppHandle,
    mirror: view::Mirror,
    key: String,
    place: start::Place,
    call: impl FnOnce() -> Result<serde_json::Value, String> + Send + 'static,
) -> Result<serde_json::Value, String> {
    blocking(move || {
        let said = call()?;
        if peerfeed::split_remote(&key).is_none() {
            if let Some(bundle) = quick::start_app(place, &mirror.read(|b| b.apps.terminal_id.clone())) {
                front::bring_forward(&app, bundle);
            }
        }
        Ok(said)
    })
    .await?
}
