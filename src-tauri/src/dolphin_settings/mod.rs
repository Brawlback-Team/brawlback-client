//! Keeps Dolphin's settings and the client's copy of them in sync.

use serde::{Deserialize, Serialize};

pub(crate) mod commands;
pub(crate) mod configure;
mod control;
mod gfx_ini;
mod ini;
mod main_ini;
mod status;

pub(crate) use control::create_dolphin_control;
pub(crate) use status::forward_dolphin_settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinGraphicsSettings {
    internal_resolution: u8,
}

/// Settings Dolphin only reads when a game starts, unlike those a running game reports back. A value
/// the client cannot represent is left out, so the client keeps its own and the rest still sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinStartupSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    start_fullscreen: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video_backend: Option<String>,
}
