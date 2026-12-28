use sui_core::Color;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeatheringOptions {
    pub enabled: bool,
    pub width: f32,
}

impl Default for FeatheringOptions {
    fn default() -> Self {
        Self::new(false, crate::resources::DEFAULT_FEATHER_WIDTH)
    }
}

impl FeatheringOptions {
    pub const fn new(enabled: bool, width: f32) -> Self {
        Self { enabled, width }
    }

    pub fn clamped(self) -> Self {
        Self {
            enabled: self.enabled,
            width: self.width.max(0.0),
        }
    }

    pub fn effective_width(self) -> f32 {
        if self.enabled {
            self.width.max(0.0)
        } else {
            0.0
        }
    }
}

pub use sui_scene::TextRenderMode;
use sui_scene::{TextRenderPolicy, TextRenderSettings};

/// Merge once at the scope boundary. Both packet traversal and direct
/// drawing must retain the outer choices when a child changes one field.
pub(crate) fn scoped_text_policy(
    parent: Option<TextRenderSettings>,
    mut settings: TextRenderSettings,
) -> TextRenderSettings {
    let parent = parent.unwrap_or_default();
    settings.compositing = settings.compositing.or(parent.compositing);
    let parent = parent.policy;
    let policy = settings.policy.normalized();
    settings.policy = TextRenderPolicy {
        render_mode: policy.render_mode.or(parent.render_mode),
        subpixel_order: policy.subpixel_order.or(parent.subpixel_order),
        hinting: policy.hinting.or(parent.hinting),
        stem_darkening: policy.stem_darkening.or(parent.stem_darkening),
        coverage_policy: policy.coverage_policy.or(parent.coverage_policy),
    };
    settings
}

/// The renderer's name for [`sui_scene::TextRenderHinting`].
pub type TextHinting = sui_scene::TextRenderHinting;

/// The renderer's name for [`sui_scene::TextRenderStemDarkening`].
pub type StemDarkening = sui_scene::TextRenderStemDarkening;

// Chrome 153 on Linux sets gamma 1.2 and contrast 0.2. Skia stores the
// exponent in unsigned 2.6 fixed point (truncate) and contrast in UNORM8.
// Use this one A8 model on every target. See docs/text-system.md for the
// reference revision and the distinction between the mask and RGB blending.
const MASK_GAMMA: f32 = 76.0 / 64.0;
const MASK_CONTRAST: f32 = 51.0 / 255.0;

fn expand_level(level: u8) -> u8 {
    (level << 5) | (level << 2) | (level >> 1)
}

/// Each foreground channel is first reduced to three bits, then expanded
/// for the fixed-point luminance calculation. The top three bits of that
/// result select one of eight rows. Quantizing after the dot product instead
/// selects different masks for some saturated colors.
pub(crate) fn mask_row(color: Color) -> u8 {
    let [r, g, b] = encoded_rgb(color).map(|v| u32::from(expand_level(v >> 5)));
    ((54 * r + 183 * g + 19 * b) >> 13) as u8
}

/// A coverage mask depends on the foreground alone. Skia builds its ramp
/// against the complementary gray. The actual backdrop is used later by
/// the source-over compositor. The two grays never coincide for 8 levels.
pub(crate) fn mask_table() -> &'static [[u8; 256]; 8] {
    static TABLE: std::sync::OnceLock<[[u8; 256]; 8]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|row| {
            let text = f32::from(expand_level(row as u8)) / 255.;
            let other = 1. - text;
            let t = text.powf(MASK_GAMMA);
            let b = other.powf(MASK_GAMMA);
            std::array::from_fn(|i| {
                let u = i as f32 / 255.;
                let a = apply_coverage_boost(u, MASK_CONTRAST * b);
                let gray = (t * a + b * (1. - a)).powf(1. / MASK_GAMMA);
                (255. * (gray - other) / (text - other)).round() as u8
            })
        })
    })
}

fn encoded_rgb(color: Color) -> [u8; 3] {
    let c = color.to_linear_srgb();
    [c.red, c.green, c.blue].map(|v| (linear_srgb_to_encoded_unit(v) * 255.).round() as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TextCoveragePolicy {
    /// Apply foreground-dependent browser mask correction. Select
    /// [`crate::TextCompositing::Srgb`] separately for browser blending.
    Perceptual,
    /// Explicit scalar compensation between two encoded gray endpoints.
    PerceptualLuminance {
        text: f32,
        background: f32,
    },
    /// Use the rasterizer's actual coverage.
    #[default]
    Linear,
    Gamma(f32),
    CoverageBoost(f32),
    TwoCoverageMinusCoverageSq,
}

impl TextCoveragePolicy {
    pub fn normalized(self) -> Self {
        match self {
            Self::Perceptual => Self::Perceptual,
            Self::PerceptualLuminance { text, background }
                if text.is_finite() && background.is_finite() =>
            {
                Self::PerceptualLuminance {
                    text: text.clamp(0.0, 1.0),
                    background: background.clamp(0.0, 1.0),
                }
            }
            Self::PerceptualLuminance { .. } => Self::Linear,
            Self::Linear => Self::Linear,
            Self::Gamma(gamma) if gamma.is_finite() && gamma > 0.0 => Self::Gamma(gamma),
            Self::Gamma(_) => Self::Linear,
            Self::CoverageBoost(amount) if amount.is_finite() && amount > 0.0 => {
                Self::CoverageBoost(amount.clamp(0.0, 1.0))
            }
            Self::CoverageBoost(_) => Self::Linear,
            Self::TwoCoverageMinusCoverageSq => Self::TwoCoverageMinusCoverageSq,
        }
    }

    /// Resolve the foreground mask for scalar evaluation with [`Self::apply`].
    /// This never involves the color underneath the text.
    pub fn resolved_for_text_color(self, color: Color) -> Self {
        match self.normalized() {
            Self::Perceptual if !is_sdr_color(color) => Self::Linear,
            Self::Perceptual => {
                // Equal endpoints select a mask without a second blend correction.
                let text = f32::from(expand_level(mask_row(color))) / 255.;
                Self::PerceptualLuminance {
                    text,
                    background: text,
                }
            }
            other => other,
        }
    }

    /// Evaluate the mask alone. Unresolved perceptual coverage assumes black ink.
    pub fn apply(self, coverage: f32) -> f32 {
        let coverage = coverage.clamp(0.0, 1.0);
        match self.normalized() {
            Self::Perceptual => perceptual_text_coverage(coverage, 0.0, 0.0),
            Self::PerceptualLuminance { text, background } => {
                perceptual_text_coverage(coverage, text, background)
            }
            Self::Linear => coverage,
            Self::Gamma(gamma) => coverage.powf(gamma),
            Self::CoverageBoost(amount) => apply_coverage_boost(coverage, amount),
            Self::TwoCoverageMinusCoverageSq => (2.0 * coverage) - (coverage * coverage),
        }
    }
}

pub(crate) fn is_sdr_color(color: Color) -> bool {
    let c = color.to_linear_srgb();
    [c.red, c.green, c.blue]
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}

/// Convert an encoded-space mask to coverage on a linear-light target
/// for an explicit pair of neutral gray levels.
pub(crate) fn perceptual_text_coverage(coverage: f32, text: f32, background: f32) -> f32 {
    let row = (text * 255.).round() as u8 >> 5;
    let index = (coverage.clamp(0., 1.) * 255.).round() as usize;
    let a = f32::from(mask_table()[usize::from(row)][index]) / 255.;
    let fg = encoded_srgb_to_linear_unit(text);
    let bg = encoded_srgb_to_linear_unit(background);
    if a == 0. || a == 1. || (fg - bg).abs() < 1e-4 {
        return a;
    }
    let value = encoded_srgb_to_linear_unit(background + (text - background) * a);
    ((value - bg) / (fg - bg)).clamp(0., 1.)
}

fn encoded_srgb_to_linear_unit(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Chrome/Skia's per-channel sRGB mask correction, followed by conversion of
/// the resulting encoded-space composite into coverage for our linear target.
/// Uses the Windows reference contrast of 1.0. This is LCD-only; the portable
/// grayscale policy uses the A8 correction table.
#[cfg(test)]
pub(crate) fn lcd_text_coverage(coverage: f32, text: f32, background: f32) -> f32 {
    let c = coverage.clamp(0.0, 1.0);
    if c == 0.0 || c == 1.0 {
        return c;
    }
    let guessed_bg = 1.0 - text;
    let guessed_linear = encoded_srgb_to_linear_unit(guessed_bg);
    let foreground_linear = encoded_srgb_to_linear_unit(text);
    let a = apply_coverage_boost(c, guessed_linear);
    let encoded_alpha = if (text - guessed_bg).abs() < 1.0 / 256.0 {
        a
    } else {
        (linear_srgb_to_encoded_unit(foreground_linear * a + guessed_linear * (1.0 - a))
            - guessed_bg)
            / (text - guessed_bg)
    }
    .clamp(0.0, 1.0);
    let bg = encoded_srgb_to_linear_unit(background);
    if (foreground_linear - bg).abs() < 1e-4 {
        return c;
    }
    let desired = encoded_srgb_to_linear_unit(background + (text - background) * encoded_alpha);
    ((desired - bg) / (foreground_linear - bg)).clamp(0.0, 1.0)
}

pub(crate) fn pack_background(color: Color) -> u32 {
    let [r, g, b] = encoded_rgb(color).map(u32::from);
    (r << 16) | (g << 8) | b
}

pub(crate) fn apply_coverage_boost(coverage: f32, amount: f32) -> f32 {
    coverage + (coverage * (1.0 - coverage) * amount.clamp(0.0, 1.0))
}

pub(crate) fn linear_srgb_to_encoded_unit(channel: f32) -> f32 {
    let value = channel.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        (1.055 * value.powf(1.0 / 2.4)) - 0.055
    }
}

/// The render mode and subpixel order a window renders text with.
///
/// `system_order` is the subpixel order the system antialiases text for on
/// the window's display, or `None` when the window does not follow the
/// system. A system that requests RGB/BGR smoothing turns on LCD text at every
/// scale; an explicit RGB/BGR `order` still chooses the channel order.
/// Otherwise the configured mode and order stand, so an order alone still does
/// not select LCD mode.
pub(crate) fn resolve_window_text_mode(
    mode: TextRenderMode,
    order: sui_scene::TextSubpixelOrder,
    system_order: Option<sui_scene::TextSubpixelOrder>,
) -> (TextRenderMode, sui_scene::TextSubpixelOrder) {
    use sui_scene::TextSubpixelOrder;
    let system_lcd = system_order.filter(|order| *order != TextSubpixelOrder::None);
    match system_lcd {
        Some(system) if mode == TextRenderMode::Grayscale => {
            let order = if order == TextSubpixelOrder::None {
                system
            } else {
                order
            };
            (TextRenderMode::LcdSubpixel, order)
        }
        _ => (mode, order),
    }
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    #[test]
    fn foreground_quantization_precedes_luminance() {
        let row = |r: u8, g: u8, b: u8| {
            mask_row(Color::rgba(
                r as f32 / 255.,
                g as f32 / 255.,
                b as f32 / 255.,
                1.,
            ))
        };
        // These land on opposite sides of a row boundary if the channels
        // are left at 8 bits until after computing luminance.
        assert_eq!(row(0, 75, 144), 1);
        assert_eq!(row(32, 64, 128), 2);
        for v in 0..=255 {
            assert_eq!(row(v, v, v), v >> 5);
        }
    }

    #[test]
    fn a8_ramps_match_the_linux_chrome_reference() {
        // Skia's 3-bit mask table using 2.6 gamma and UNORM8 contrast.
        // See docs/text-system.md for the source revision and construction.
        let reference = [
            [0, 16, 64, 125, 187, 235, 255],
            [0, 17, 65, 129, 192, 240, 255],
            [0, 17, 67, 131, 194, 241, 255],
            [0, 17, 68, 133, 196, 241, 255],
            [0, 18, 69, 134, 197, 241, 255],
            [0, 18, 71, 136, 198, 242, 255],
            [0, 20, 73, 138, 199, 242, 255],
            [0, 25, 80, 143, 201, 242, 255],
        ];
        for (row, samples) in mask_table().iter().zip(reference) {
            assert!(row.is_sorted());
            assert_eq!([0, 16, 64, 128, 192, 240, 255].map(|i| row[i]), samples);
        }
    }
}
