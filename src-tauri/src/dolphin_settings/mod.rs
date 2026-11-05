//! Keeps Dolphin's settings and the client's copy of them in sync.

use serde::{Deserialize, Serialize};

use crate::MAX_INTERNAL_RESOLUTION;

pub(crate) mod commands;
pub(crate) mod configure;
mod control;
mod gfx_ini;
mod ini;
mod main_ini;
mod post_processing;
mod status;

pub(crate) use control::create_dolphin_control;
pub(crate) use status::forward_dolphin_settings;

/// The aspect ratios the client offers. Dolphin's custom modes come after these.
const MAX_ASPECT_RATIO: u8 = 5;

/// Dolphin's shader compilation modes: specialized, exclusive ubershaders, hybrid ubershaders and
/// skip drawing.
const MAX_SHADER_COMPILATION_MODE: u8 = 3;

/// Dolphin's volume slider runs from 0 to 100 percent.
const MAX_VOLUME: u8 = 100;

/// This Dolphin build defaults to 10 percent, unlike upstream Dolphin.
pub(crate) fn default_volume() -> u8 {
    10
}

/// Dolphin's default on Windows, where Cubeb is always available.
pub(crate) fn default_audio_backend() -> String {
    "Cubeb".into()
}

/// This Dolphin build defaults to skip drawing, unlike upstream Dolphin.
pub(crate) fn default_shader_compilation_mode() -> u8 {
    3
}

/// Dolphin's MSAA and SSAA keys, which its Graphics window sets together. One sample is no
/// anti-aliasing, whatever SSAA says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AntiAliasing {
    samples: u32,
    supersampling: bool,
}

impl Default for AntiAliasing {
    fn default() -> Self {
        Self {
            samples: 1,
            supersampling: false,
        }
    }
}

impl AntiAliasing {
    /// The sample counts the client offers. Which ones work depends on the GPU, and Dolphin falls
    /// back to none for one it does not support.
    fn is_representable(self) -> bool {
        matches!(self.samples, 1 | 2 | 4 | 8)
    }
}

/// Dolphin's ForceTextureFiltering and MaxAnisotropy keys, which its Graphics window sets together.
/// Mode is default, nearest or linear; anisotropy is -1 for default, or 0 to 4 for 1x to 16x.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TextureFiltering {
    mode: u8,
    anisotropy: i8,
}

impl Default for TextureFiltering {
    fn default() -> Self {
        Self {
            mode: 0,
            anisotropy: -1,
        }
    }
}

impl TextureFiltering {
    /// The pairs Dolphin's Graphics window offers. Other pairs only come from editing GFX.ini.
    fn is_representable(self) -> bool {
        match (self.mode, self.anisotropy) {
            (0, -1..=4) | (1, 0) | (2, 0..=4) => true,
            _ => false,
        }
    }
}

/// The on-screen display toggles the client offers, all in GFX.ini's [Settings].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum OnScreenDisplayToggle {
    ShowFps,
    ShowFrameTimes,
    ShowNetplayPing,
    ShowNetplayChat,
}

impl OnScreenDisplayToggle {
    fn ini_key(self) -> &'static str {
        match self {
            Self::ShowFps => "ShowFPS",
            Self::ShowFrameTimes => "ShowFTimes",
            Self::ShowNetplayPing => "ShowNetPlayPing",
            Self::ShowNetplayChat => "ShowNetPlayMessages",
        }
    }

    /// This Dolphin build shows FPS by default, unlike upstream Dolphin.
    fn default_value(self) -> bool {
        !matches!(self, Self::ShowFrameTimes)
    }
}

/// The ClientSettings default for the toggles Dolphin shows by default.
pub(crate) fn default_shown() -> bool {
    true
}

/// Settings a running game can change, also carried by the control file and status reports. A
/// control file only names what changed, and a value the client cannot represent is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinGraphicsSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    internal_resolution: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aspect_ratio: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shader_compilation_mode: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anti_aliasing: Option<AntiAliasing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    texture_filtering: Option<TextureFiltering>,
    /// The shader's file name without .glsl, or empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post_processing_shader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_fps: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_frame_times: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_netplay_ping: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_netplay_chat: Option<bool>,
    /// Saved in Dolphin.ini rather than GFX.ini. The only setting Configure Dolphin applies live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume: Option<u8>,
}

impl DolphinGraphicsSettings {
    fn on_screen_display_mut(&mut self, toggle: OnScreenDisplayToggle) -> &mut Option<bool> {
        match toggle {
            OnScreenDisplayToggle::ShowFps => &mut self.show_fps,
            OnScreenDisplayToggle::ShowFrameTimes => &mut self.show_frame_times,
            OnScreenDisplayToggle::ShowNetplayPing => &mut self.show_netplay_ping,
            OnScreenDisplayToggle::ShowNetplayChat => &mut self.show_netplay_chat,
        }
    }

    /// Drops the values the client has no selection for. `post_processing_shaders` is what the
    /// client offers, from `post_processing::available_shaders`.
    fn representable(self, post_processing_shaders: &[String]) -> Self {
        Self {
            internal_resolution: self
                .internal_resolution
                .filter(|value| *value <= MAX_INTERNAL_RESOLUTION),
            aspect_ratio: self.aspect_ratio.filter(|value| *value <= MAX_ASPECT_RATIO),
            shader_compilation_mode: self
                .shader_compilation_mode
                .filter(|value| *value <= MAX_SHADER_COMPILATION_MODE),
            anti_aliasing: self.anti_aliasing.filter(|value| value.is_representable()),
            texture_filtering: self
                .texture_filtering
                .filter(|value| value.is_representable()),
            post_processing_shader: self
                .post_processing_shader
                .filter(|shader| shader.is_empty() || post_processing_shaders.contains(shader)),
            volume: self.volume.filter(|value| *value <= MAX_VOLUME),
            ..self
        }
    }
}

/// Settings Dolphin only reads when a game starts, unlike those a running game reports back. A value
/// the client cannot represent is left out, so the client keeps its own and the rest still sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DolphinStartupSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    start_fullscreen: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video_backend: Option<String>,
    /// Saved in GFX.ini rather than Dolphin.ini.
    #[serde(skip_serializing_if = "Option::is_none")]
    wait_for_shaders_before_starting: Option<bool>,
    /// Saved in GFX.ini rather than Dolphin.ini.
    #[serde(skip_serializing_if = "Option::is_none")]
    load_custom_textures: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_backend: Option<String>,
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
            shader_compilation_mode: Some(MAX_SHADER_COMPILATION_MODE + 1),
            ..Default::default()
        };

        // System under test
        let representable = settings.representable(&[]);

        // Validation
        assert_eq!(representable.internal_resolution, Some(3));
        assert_eq!(representable.aspect_ratio, None);
        assert_eq!(representable.shader_compilation_mode, None);
    }

    #[test]
    fn representable_keeps_only_the_enhancements_the_client_offers() {
        // Setup
        let shaders = vec!["FXAA".to_string()];
        let offered = DolphinGraphicsSettings {
            anti_aliasing: Some(AntiAliasing {
                samples: 4,
                supersampling: true,
            }),
            texture_filtering: Some(TextureFiltering {
                mode: 2,
                anisotropy: 4,
            }),
            post_processing_shader: Some("FXAA".into()),
            ..Default::default()
        };
        let not_offered = DolphinGraphicsSettings {
            anti_aliasing: Some(AntiAliasing {
                samples: 16,
                supersampling: false,
            }),
            // Dolphin's window has no nearest filtering with more than 1x anisotropic.
            texture_filtering: Some(TextureFiltering {
                mode: 1,
                anisotropy: 2,
            }),
            post_processing_shader: Some("crt_lottes_fast".into()),
            ..Default::default()
        };

        // System under test
        let kept = offered.clone().representable(&shaders);
        let dropped = not_offered.representable(&shaders);

        // Validation
        assert_eq!(kept, offered);
        assert_eq!(dropped, DolphinGraphicsSettings::default());
    }

    #[test]
    fn no_post_processing_shader_is_always_representable() {
        // Setup
        let settings = DolphinGraphicsSettings {
            post_processing_shader: Some(String::new()),
            ..Default::default()
        };

        // System under test
        let representable = settings.representable(&[]);

        // Validation
        assert_eq!(representable.post_processing_shader, Some(String::new()));
    }

    #[test]
    fn a_status_report_from_an_older_dolphin_still_parses() {
        // System under test
        let settings: DolphinGraphicsSettings =
            serde_json::from_str(r#"{"internalResolution":2}"#).expect("parse settings");

        // Validation
        assert_eq!(settings.internal_resolution, Some(2));
        assert_eq!(settings.aspect_ratio, None);
        assert_eq!(settings.shader_compilation_mode, None);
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
