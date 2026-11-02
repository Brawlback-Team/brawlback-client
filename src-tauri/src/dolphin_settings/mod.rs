//! Keeps Dolphin's settings and the client's copy of them in sync.

use serde::{Deserialize, Serialize};

use crate::MAX_INTERNAL_RESOLUTION;

pub(crate) mod commands;
pub(crate) mod configure;
mod control;
mod gfx_ini;
mod ini;
mod main_ini;
mod status;

pub(crate) use control::create_dolphin_control;
pub(crate) use status::forward_dolphin_settings;

/// The aspect ratios the client offers. Dolphin's custom modes come after these.
const MAX_ASPECT_RATIO: u8 = 5;

/// Settings a running game can change, also carried by the control file and status reports. A
/// control file only names what changed, and a value the client cannot represent is left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinGraphicsSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    internal_resolution: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aspect_ratio: Option<u8>,
}

impl DolphinGraphicsSettings {
    /// Drops the values the client has no selection for.
    fn representable(self) -> Self {
        Self {
            internal_resolution: self
                .internal_resolution
                .filter(|value| *value <= MAX_INTERNAL_RESOLUTION),
            aspect_ratio: self.aspect_ratio.filter(|value| *value <= MAX_ASPECT_RATIO),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn representable_drops_only_the_values_the_client_cannot_show() {
        // Setup
        let settings = DolphinGraphicsSettings {
            internal_resolution: Some(3),
            aspect_ratio: Some(MAX_ASPECT_RATIO + 1),
        };

        // System under test
        let representable = settings.representable();

        // Validation
        assert_eq!(representable.internal_resolution, Some(3));
        assert_eq!(representable.aspect_ratio, None);
    }

    #[test]
    fn a_status_report_from_an_older_dolphin_still_parses() {
        // System under test
        let settings: DolphinGraphicsSettings =
            serde_json::from_str(r#"{"internalResolution":2}"#).expect("parse settings");

        // Validation
        assert_eq!(settings.internal_resolution, Some(2));
        assert_eq!(settings.aspect_ratio, None);
    }

    #[test]
    fn a_control_file_names_only_the_setting_that_changed() {
        // Setup
        let settings = DolphinGraphicsSettings {
            aspect_ratio: Some(2),
            ..Default::default()
        };

        // System under test
        let encoded = serde_json::to_string(&settings).expect("encode settings");

        // Validation
        assert_eq!(encoded, r#"{"aspectRatio":2}"#);
    }
}
