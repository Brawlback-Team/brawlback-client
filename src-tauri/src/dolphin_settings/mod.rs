//! Keeps Dolphin's settings and the client's copy of them in sync.

use serde::{Deserialize, Serialize};

pub(crate) mod commands;
pub(crate) mod configure;
mod control;
mod gfx_ini;
mod status;

pub(crate) use control::create_dolphin_control;
pub(crate) use status::forward_dolphin_settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinGraphicsSettings {
    internal_resolution: u8,
}
