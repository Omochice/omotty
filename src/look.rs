//! The font and colors terminals are drawn with, and how their keyboard reads Option and how far the wheel scrolls them, from the felis `config.toml` so that omotty looks like the felis windows beside it.

use std::collections::BTreeMap;

use felis_client_core::EffectiveConfig;
use felis_client_core::config::{Backdrop, ClipboardConfig, FontConfig, FontStyleConfig};
use felis_render_core::palette::{Theme, ThemeConfig};
use felis_shaping::{AxisSetting, FaceSpec, FontStack, ShapingError, StyleFaces};
use omotty_core::domain::font_size::FontSize;

/// The name omotty reads its `[client.omotty]` overrides of the felis config under.
const CLIENT_ID: &str = "omotty";

/// What omotty's own settings say of the window in place of the felis config, where they say anything.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WindowSettings {
    /// How opaque the backgrounds are, from 0 to 1.
    pub opacity: Option<f32>,
    /// Whether what shows through is blurred.
    pub blur: Option<bool>,
}

/// What the felis config says of every terminal in a window.
pub struct Look {
    font: FontConfig,
    theme: Theme,
    option_as_alt: bool,
    opacity: f32,
    blur: bool,
    programs_copy: bool,
    lines_per_notch: f64,
}

impl Look {
    /// Reads the felis config, or felis's own defaults when it is missing or unusable, with `window` over it.
    pub fn load(window: WindowSettings) -> Self {
        let config = EffectiveConfig::load(CLIENT_ID);
        let theme = Theme::from_config(&ThemeConfig {
            fg: config.theme.foreground,
            bg: config.theme.background,
            palette: config.theme.palette.into_overrides(),
            cursor: config.cursor.color,
            // Kept out of the theme and in `opacity`, because felis also draws text in the background color, on inverted cells and under the cursor, and that text is to stay solid.
            background_opacity: None,
            minimum_contrast: Some(config.theme.minimum_contrast),
        });
        Self {
            font: config.font,
            theme,
            option_as_alt: config.window.macos_option_as_alt,
            opacity: window
                .opacity
                .unwrap_or_else(|| config.window.clamped_opacity()),
            blur: window
                .blur
                .unwrap_or(config.window.backdrop == Backdrop::Blur),
            programs_copy: programs_copy(&config.clipboard),
            lines_per_notch: config.mouse.clamped_scroll_multiplier(),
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

    /// The configured font size, or `None` when the config names none that can be used.
    pub fn font_size(&self) -> Option<FontSize> {
        self.font
            .sanitized_font_size_logical_px()
            .map(FontSize::new)
    }

    /// The `[width, height]` factors on the cell the font's metrics give.
    pub fn cell_scale(&self) -> [f32; 2] {
        self.font.cell_scale()
    }

    /// Whether Option on a Mac keyboard is Alt to the programs, rather than the key that picks characters such as `∫`.
    pub fn option_as_alt(&self) -> bool {
        self.option_as_alt
    }

    /// How opaque the backgrounds of the window are, from 0 to 1.
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Whether anything behind the window shows through it.
    pub fn translucent(&self) -> bool {
        self.opacity < 1.0
    }

    /// Whether what shows through the window is blurred.
    pub fn blurred(&self) -> bool {
        self.blur && self.translucent()
    }

    /// Whether what a program copies goes on the system clipboard.
    pub fn programs_copy(&self) -> bool {
        self.programs_copy
    }
    /// How many lines a notch of the wheel scrolls.
    pub fn lines_per_notch(&self) -> f64 {
        self.lines_per_notch
    }

    /// Whether terminals show light text on a dark background before any program changes their colors.
    pub fn dark(&self) -> bool {
        luminance(self.theme.bg) < luminance(self.theme.fg)
    }

    /// The colors before any program changes them.
    pub fn theme(&self) -> Theme {
        self.theme
    }
}

/// How bright `color`, given as linear red, green, blue and opacity, looks.
fn luminance([r, g, b, _]: [f32; 4]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn programs_copy(clipboard: &ClipboardConfig) -> bool {
    clipboard.use_os_clipboard && clipboard.osc_52.writes_to_system()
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
    use felis_client_core::config::Osc52Policy;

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
    fn programs_copy_only_where_both_clipboard_settings_allow_it() {
        for (use_os_clipboard, osc_52, copies) in [
            (true, Osc52Policy::System, true),
            (false, Osc52Policy::System, false),
            (true, Osc52Policy::Mirror, false),
        ] {
            let clipboard = ClipboardConfig {
                use_os_clipboard,
                osc_52,
            };
            assert_eq!(programs_copy(&clipboard), copies, "{clipboard:?}");
        }
    }

    fn plain() -> Look {
        Look {
            font: FontConfig::default(),
            option_as_alt: false,
            opacity: 1.0,
            blur: false,
            programs_copy: false,
            lines_per_notch: 3.0,
            theme: Theme::default(),
        }
    }

    #[test]
    fn the_font_size_is_the_configured_one_if_there_is_any() {
        assert_eq!(plain().font_size(), None);
        let look = Look {
            font: FontConfig {
                size_px: Some(16.0),
                ..FontConfig::default()
            },
            ..plain()
        };
        assert_eq!(look.font_size(), Some(FontSize::new(16.0)));
    }

    #[test]
    fn a_background_darker_than_the_text_on_it_is_dark() {
        for (foreground, background, dark) in [
            ("#e5e5e5", "#0d0d12", true),
            ("#839496", "#002b36", true),
            ("#657b83", "#fdf6e3", false),
            ("#ffff00", "#0000ff", true),
        ] {
            let look = Look {
                theme: Theme::from_config(&ThemeConfig {
                    fg: Some(foreground.to_owned()),
                    bg: Some(background.to_owned()),
                    ..ThemeConfig::default()
                }),
                ..plain()
            };
            assert_eq!(look.dark(), dark, "{foreground} on {background}");
        }
        assert!(plain().dark());
    }

    #[test]
    fn an_opaque_window_blurs_nothing() {
        let blur = Look {
            blur: true,
            ..plain()
        };
        assert!(!blur.translucent());
        assert!(!blur.blurred());
        let look = Look {
            opacity: 0.9,
            ..blur
        };
        assert!(look.translucent());
        assert!(look.blurred());
    }
}
