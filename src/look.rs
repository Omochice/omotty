//! The font and colors terminals are drawn with, and how their keyboard reads Option, from the felis `config.toml` so that omotty looks like the felis windows beside it.

use std::collections::BTreeMap;

use felis_client_core::EffectiveConfig;
use felis_client_core::config::{FontConfig, FontStyleConfig};
use felis_render_core::palette::{Theme, ThemeConfig};
use felis_shaping::{AxisSetting, FaceSpec, FontStack, ShapingError, StyleFaces};

/// The name omotty reads its `[client.omotty]` overrides of the felis config under.
const CLIENT_ID: &str = "omotty";

/// The font size felis falls back to when the config names none, in logical pixels.
const DEFAULT_FONT_SIZE_LOGICAL_PX: f32 = 13.0;

/// What the felis config says of every terminal in a window.
pub struct Look {
    font: FontConfig,
    theme: Theme,
    option_as_alt: bool,
}

impl Look {
    /// Reads the felis config, or felis's own defaults when it is missing or unusable.
    pub fn load() -> Self {
        let config = EffectiveConfig::load(CLIENT_ID);
        let theme = Theme::from_config(&ThemeConfig {
            fg: config.theme.foreground,
            bg: config.theme.background,
            palette: config.theme.palette.into_overrides(),
            cursor: config.cursor.color,
            // Left out because the window is opaque, so a translucent default background would only darken it.
            background_opacity: None,
            minimum_contrast: Some(config.theme.minimum_contrast),
        });
        Self {
            font: config.font,
            theme,
            option_as_alt: config.window.macos_option_as_alt,
        }
    }

    /// Finds the configured faces, with the system's fallbacks after them.
    ///
    /// # Errors
    /// Fails when the system has no font to fall back to.
    pub fn font_stack(&self) -> Result<FontStack, ShapingError> {
        let font = &self.font;
        let fallbacks: Vec<FaceSpec> = font.fallback.iter().map(face_spec).collect();
        let regular_axes = axis_settings(&font.axes);
        let bold = face_spec(&font.bold);
        let italic = face_spec(&font.italic);
        let bold_italic = face_spec(&font.bold_italic);
        FontStack::auto_discover(
            font.family.as_deref(),
            &font.features,
            &fallbacks,
            &StyleFaces {
                regular_weight: font.weight,
                regular_axes: &regular_axes,
                bold: &bold,
                italic: &italic,
                bold_italic: &bold_italic,
            },
        )
    }

    /// The configured font family, or `None` for the system monospace font.
    pub fn family(&self) -> Option<&str> {
        self.font.family.as_deref()
    }

    /// The font size, in logical pixels.
    pub fn font_size_logical_px(&self) -> f32 {
        self.font
            .sanitized_font_size_logical_px()
            .unwrap_or(DEFAULT_FONT_SIZE_LOGICAL_PX)
    }

    /// The `[width, height]` factors on the cell the font's metrics give.
    pub fn cell_scale(&self) -> [f32; 2] {
        self.font.cell_scale()
    }

    /// Whether Option on a Mac keyboard is Alt to the programs, rather than the key that picks characters such as `∫`.
    pub fn option_as_alt(&self) -> bool {
        self.option_as_alt
    }

    /// The colors before any program changes them.
    pub fn theme(&self) -> Theme {
        self.theme
    }
}

fn face_spec(style: &FontStyleConfig) -> FaceSpec {
    FaceSpec {
        family: style.family.clone(),
        features: style.features.clone(),
        weight: style.weight,
        axes: axis_settings(&style.axes),
    }
}

fn axis_settings(axes: &BTreeMap<String, f32>) -> Vec<AxisSetting> {
    // The loader has already warned about a tag that is not four bytes, so it is dropped here without another word.
    axes.iter()
        .filter_map(|(tag, &value)| {
            Some(AxisSetting {
                tag: tag.as_bytes().try_into().ok()?,
                value,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_keep_their_four_byte_tags_and_values() {
        let axes = BTreeMap::from([("wdth".to_owned(), 90.0), ("wght".to_owned(), 500.0)]);
        assert_eq!(
            axis_settings(&axes),
            vec![
                AxisSetting {
                    tag: *b"wdth",
                    value: 90.0
                },
                AxisSetting {
                    tag: *b"wght",
                    value: 500.0
                },
            ]
        );
    }

    #[test]
    fn an_axis_whose_tag_is_not_four_bytes_is_dropped() {
        let axes = BTreeMap::from([("wd".to_owned(), 90.0), ("weight".to_owned(), 500.0)]);
        assert_eq!(axis_settings(&axes), Vec::new());
    }

    #[test]
    fn a_style_table_carries_over_into_its_face() {
        let style = FontStyleConfig {
            family: Some("Firge".to_owned()),
            features: Some(vec!["calt".to_owned()]),
            weight: Some(700),
            axes: BTreeMap::from([("slnt".to_owned(), -10.0)]),
        };
        let face = face_spec(&style);
        assert_eq!(face.family.as_deref(), Some("Firge"));
        assert_eq!(face.features, Some(vec!["calt".to_owned()]));
        assert_eq!(face.weight, Some(700));
        assert_eq!(
            face.axes,
            vec![AxisSetting {
                tag: *b"slnt",
                value: -10.0
            }]
        );
    }

    #[test]
    fn a_missing_size_falls_back_to_the_default() {
        let look = Look {
            font: FontConfig::default(),
            option_as_alt: false,
            theme: Theme::default(),
        };
        assert_eq!(look.font_size_logical_px(), DEFAULT_FONT_SIZE_LOGICAL_PX);
    }
}
