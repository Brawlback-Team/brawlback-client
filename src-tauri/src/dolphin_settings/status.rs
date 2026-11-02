//! Dolphin settings: status reports (running Dolphin to client).
//! A running game reports its settings in its status file. The session monitors pass each report
//! here, which forwards it to the UI as a dolphin-settings event.

use std::sync::atomic::Ordering;

use tauri::Emitter;

use super::DolphinGraphicsSettings;
use crate::{DolphinControl, DolphinStatus, MAX_INTERNAL_RESOLUTION};

/// Sends the client what Dolphin reports, unless a newer client change has not been applied yet:
/// that report would briefly undo the player's latest choice.
pub(crate) fn forward_dolphin_settings(
    app: &tauri::AppHandle,
    status: &DolphinStatus,
    control: &DolphinControl,
    last_settings: &mut Option<DolphinGraphicsSettings>,
) {
    let Some(settings) = status.settings else {
        return;
    };
    if status.applied_control_sequence.unwrap_or(0) < control.sequence.load(Ordering::Acquire)
        || settings.internal_resolution > MAX_INTERNAL_RESOLUTION
        || *last_settings == Some(settings)
    {
        return;
    }
    *last_settings = Some(settings);
    let _ = app.emit("dolphin-settings", settings);
}
