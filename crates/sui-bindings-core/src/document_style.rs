//! The style a binding gives a rich document view: a preset and the parts
//! of it the script changes.
//!
//! The style is kept as the script gave it, not as a finished
//! [`RichDocumentStyle`], and made into one from the view's theme whenever
//! the view lays its document out. What the script leaves alone therefore
//! follows the theme, and so does a color given as a theme color name.

use crate::application::normalized_option_name;
use crate::handles::BindingFontHandle;
use crate::theme::theme_color;
use sui::Color;
use sui::DefaultTheme;
use sui::FontStyle;
use sui::FontWeight;
use sui::RichDocumentStyle;
use sui::RichSpanStyle;
use sui::TextStyle;

/// The number of heading levels a style sets.
pub const RICH_HEADING_LEVELS: usize = 6;

/// A color in a document style: a fixed color, or the name of a theme color
/// (as `BindingTheme::color` takes it) that is looked up in the view's theme
/// each time, so it follows the theme.
#[derive(Debug, Clone, PartialEq)]
pub enum BindingThemeColor {
    Fixed(Color),
    Token(String),
}

impl BindingThemeColor {
    /// The theme color `name`, or an error if the theme has no such color.
    pub fn token(name: &str) -> Result<Self, String> {
        theme_color(&DefaultTheme::default(), name)?;
        Ok(Self::Token(name.to_owned()))
    }

    fn resolve(&self, theme: &DefaultTheme) -> Color {
        match self {
            Self::Fixed(color) => *color,
            // The name was checked when the color was made.
            Self::Token(name) => theme_color(theme, name).unwrap_or(theme.palette.text),
        }
    }
}

impl From<Color> for BindingThemeColor {
    fn from(value: Color) -> Self {
        Self::Fixed(value)
    }
}

/// The preset a document style starts from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BindingRichDocumentPreset {
    /// [`RichDocumentStyle::article`]: a document read on its own.
    #[default]
    Article,
    /// [`RichDocumentStyle::compact`]: a document set among other things.
    Compact,
}

impl BindingRichDocumentPreset {
    /// The preset named `article` or `compact`.
    pub fn from_name(name: &str) -> Result<Self, String> {
        match normalized_option_name(name).as_str() {
            "article" => Ok(Self::Article),
            "compact" => Ok(Self::Compact),
            _ => Err(format!(
                "unknown document style preset '{name}'; expected 'article' or 'compact'"
            )),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Article => "article",
            Self::Compact => "compact",
        }
    }

    fn style(self, theme: DefaultTheme) -> RichDocumentStyle {
        match self {
            Self::Article => RichDocumentStyle::article(theme),
            Self::Compact => RichDocumentStyle::compact(theme),
        }
    }
}

/// Changes to one kind of text of a document: body, quote, code, list
/// markers, or the text of a heading level. A part left `None` stays as the
/// preset has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindingRichTextStyle {
    pub color: Option<BindingThemeColor>,
    pub font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub font: Option<BindingFontHandle>,
    pub weight: Option<FontWeight>,
    pub style: Option<FontStyle>,
}

impl BindingRichTextStyle {
    fn validate(&self, name: &str) -> Result<(), String> {
        positive(self.font_size, name, "font size")?;
        positive(self.line_height, name, "line height")
    }

    fn apply(&self, text: &mut TextStyle, theme: &DefaultTheme) {
        if let Some(color) = &self.color {
            text.color = color.resolve(theme);
        }
        if let Some(font_size) = self.font_size {
            text.font_size = font_size;
        }
        if let Some(line_height) = self.line_height {
            text.line_height = line_height;
        }
        if let Some(font) = self.font {
            text.font = Some(font.into_sui());
        }
        if let Some(weight) = self.weight {
            text.weight = weight;
        }
        if let Some(style) = self.style {
            text.style = style;
        }
    }
}

/// Changes to the headings of one level: their text, and the space above
/// them on top of the gap between blocks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindingRichHeadingStyle {
    pub text: BindingRichTextStyle,
    pub space_above: Option<f32>,
}

/// Changes to what an inline span (strong, emphasized, linked, inline-code,
/// or table-header text) changes of the text it sits in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindingRichSpanStyle {
    pub color: Option<BindingThemeColor>,
    pub weight: Option<FontWeight>,
    pub style: Option<FontStyle>,
}

impl BindingRichSpanStyle {
    fn apply(&self, span: &mut RichSpanStyle, theme: &DefaultTheme) {
        if let Some(color) = &self.color {
            span.color = Some(color.resolve(theme));
        }
        if let Some(weight) = self.weight {
            span.weight = Some(weight);
        }
        if let Some(style) = self.style {
            span.style = Some(style);
        }
    }
}

/// The typography and spacing of a rich document view, as a preset and the
/// changes a script makes to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindingRichDocumentStyle {
    pub preset: BindingRichDocumentPreset,
    pub body: BindingRichTextStyle,
    /// Headings by level, the first level first.
    pub headings: [BindingRichHeadingStyle; RICH_HEADING_LEVELS],
    pub quote: BindingRichTextStyle,
    pub code: BindingRichTextStyle,
    pub list_marker: BindingRichTextStyle,
    pub strong: BindingRichSpanStyle,
    pub emphasis: BindingRichSpanStyle,
    pub link: BindingRichSpanStyle,
    pub inline_code: BindingRichSpanStyle,
    pub table_header: BindingRichSpanStyle,
    pub block_gap: Option<f32>,
    pub table_column_gap: Option<f32>,
    pub table_row_inset: Option<f32>,
}

impl BindingRichDocumentStyle {
    /// `preset` as it is.
    pub fn new(preset: BindingRichDocumentPreset) -> Self {
        Self {
            preset,
            ..Self::default()
        }
    }

    /// The preset named `article` or `compact`, as it is.
    pub fn preset(name: &str) -> Result<Self, String> {
        BindingRichDocumentPreset::from_name(name).map(Self::new)
    }

    /// Set the headings from the first level down. An entry that is `None`
    /// leaves its level as the preset has it, and so do the levels past the
    /// last entry.
    pub fn set_headings(
        &mut self,
        headings: impl IntoIterator<Item = Option<BindingRichHeadingStyle>>,
    ) -> Result<(), String> {
        let headings = headings.into_iter().collect::<Vec<_>>();
        if headings.len() > RICH_HEADING_LEVELS {
            return Err(format!(
                "a document style has {RICH_HEADING_LEVELS} heading levels, got {}",
                headings.len()
            ));
        }
        for (slot, heading) in self.headings.iter_mut().zip(headings) {
            *slot = heading.unwrap_or_default();
        }
        Ok(())
    }

    /// Check that sizes are finite and positive and spaces finite and not
    /// negative.
    pub fn validate(&self) -> Result<(), String> {
        self.body.validate("body")?;
        self.quote.validate("quote")?;
        self.code.validate("code")?;
        self.list_marker.validate("list marker")?;
        for (index, heading) in self.headings.iter().enumerate() {
            let name = format!("heading {}", index + 1);
            heading.text.validate(&name)?;
            not_negative(heading.space_above, &name, "space above")?;
        }
        not_negative(self.block_gap, "document", "block gap")?;
        not_negative(self.table_column_gap, "document", "table column gap")?;
        not_negative(self.table_row_inset, "document", "table row inset")
    }

    /// The finished style for `theme`.
    pub fn resolve(&self, theme: DefaultTheme) -> RichDocumentStyle {
        let mut style = self.preset.style(theme);
        // The presets make quotes, list markers, and headings from the body
        // text. A body font reaches all of them, and a body size and line
        // height reach quotes and list markers, which are set at body size.
        // Their own changes are applied after these, so they win.
        if let Some(font) = self.body.font {
            for text in [&mut style.quote, &mut style.list_marker]
                .into_iter()
                .chain(style.headings.iter_mut().map(|heading| &mut heading.text))
            {
                text.font = Some(font.into_sui());
            }
        }
        for text in [&mut style.quote, &mut style.list_marker] {
            if let Some(font_size) = self.body.font_size {
                text.font_size = font_size;
            }
            if let Some(line_height) = self.body.line_height {
                text.line_height = line_height;
            }
        }
        self.body.apply(&mut style.body, &theme);
        for (heading, binding) in style.headings.iter_mut().zip(&self.headings) {
            binding.text.apply(&mut heading.text, &theme);
            if let Some(space_above) = binding.space_above {
                heading.space_above = space_above;
            }
        }
        self.quote.apply(&mut style.quote, &theme);
        self.code.apply(&mut style.code, &theme);
        self.list_marker.apply(&mut style.list_marker, &theme);
        self.strong.apply(&mut style.strong, &theme);
        self.emphasis.apply(&mut style.emphasis, &theme);
        self.link.apply(&mut style.link, &theme);
        self.inline_code.apply(&mut style.inline_code, &theme);
        self.table_header.apply(&mut style.table_header, &theme);
        if let Some(block_gap) = self.block_gap {
            style.block_gap = block_gap;
        }
        if let Some(table_column_gap) = self.table_column_gap {
            style.table_column_gap = table_column_gap;
        }
        if let Some(table_row_inset) = self.table_row_inset {
            style.table_row_inset = table_row_inset;
        }
        style
    }
}

fn positive(value: Option<f32>, name: &str, field: &str) -> Result<(), String> {
    match value {
        Some(value) if !(value.is_finite() && value > 0.0) => Err(format!(
            "{name} {field} must be finite and positive, got {value}"
        )),
        _ => Ok(()),
    }
}

fn not_negative(value: Option<f32>, name: &str, field: &str) -> Result<(), String> {
    match value {
        Some(value) if !(value.is_finite() && value >= 0.0) => Err(format!(
            "{name} {field} must be finite and not negative, got {value}"
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_resolve_to_the_widget_presets() {
        for theme in [DefaultTheme::light(), DefaultTheme::dark()] {
            assert_eq!(
                BindingRichDocumentStyle::default().resolve(theme),
                RichDocumentStyle::article(theme)
            );
            assert_eq!(
                BindingRichDocumentStyle::preset("Compact")
                    .unwrap()
                    .resolve(theme),
                RichDocumentStyle::compact(theme)
            );
        }
        assert!(BindingRichDocumentStyle::preset("dense").is_err());
    }

    #[test]
    fn changes_apply_and_what_is_left_follows_the_theme() {
        let accent = Color::rgba(0.9, 0.2, 0.1, 1.0);
        let mut style = BindingRichDocumentStyle {
            block_gap: Some(14.0),
            body: BindingRichTextStyle {
                font_size: Some(17.0),
                ..BindingRichTextStyle::default()
            },
            code: BindingRichTextStyle {
                color: Some(accent.into()),
                ..BindingRichTextStyle::default()
            },
            link: BindingRichSpanStyle {
                color: Some(BindingThemeColor::token("success").unwrap()),
                weight: Some(FontWeight::NORMAL),
                style: None,
            },
            ..BindingRichDocumentStyle::new(BindingRichDocumentPreset::Compact)
        };
        style
            .set_headings([
                None,
                Some(BindingRichHeadingStyle {
                    text: BindingRichTextStyle::default(),
                    space_above: Some(20.0),
                }),
            ])
            .unwrap();

        for theme in [DefaultTheme::light(), DefaultTheme::dark()] {
            let preset = RichDocumentStyle::compact(theme);
            let resolved = style.resolve(theme);
            assert_eq!(resolved.block_gap, 14.0);
            assert_eq!(resolved.body.font_size, 17.0);
            // Quotes and list markers are body text.
            assert_eq!(resolved.quote.font_size, 17.0);
            assert_eq!(resolved.list_marker.font_size, 17.0);
            assert_eq!(resolved.code.color, accent);
            assert_eq!(resolved.link.color, Some(theme.colors.success));
            assert_eq!(resolved.link.weight, Some(FontWeight::NORMAL));
            assert_eq!(resolved.headings[0], preset.headings[0]);
            assert_eq!(resolved.headings[1].space_above, 20.0);
            assert_eq!(resolved.headings[1].text, preset.headings[1].text);
            // What the style leaves alone is the theme's.
            assert_eq!(resolved.body.color, preset.body.color);
            assert_eq!(resolved.code.font_size, preset.code.font_size);
            assert_eq!(resolved.inline_code, preset.inline_code);
        }
        assert_ne!(
            style.resolve(DefaultTheme::light()).body.color,
            style.resolve(DefaultTheme::dark()).body.color
        );
    }

    #[test]
    fn invalid_styles_are_rejected() {
        assert!(BindingThemeColor::token("not-a-color").is_err());
        assert!(BindingThemeColor::token("text-secondary").is_ok());

        let mut style = BindingRichDocumentStyle::default();
        assert!(style.set_headings(vec![None; 7]).is_err());
        assert!(style.set_headings(vec![None; 6]).is_ok());

        let invalid = [
            BindingRichDocumentStyle {
                block_gap: Some(-1.0),
                ..BindingRichDocumentStyle::default()
            },
            BindingRichDocumentStyle {
                table_row_inset: Some(f32::NAN),
                ..BindingRichDocumentStyle::default()
            },
            BindingRichDocumentStyle {
                code: BindingRichTextStyle {
                    font_size: Some(0.0),
                    ..BindingRichTextStyle::default()
                },
                ..BindingRichDocumentStyle::default()
            },
        ];
        for style in invalid {
            assert!(style.validate().is_err(), "{style:?}");
        }
        let mut heading = BindingRichDocumentStyle::default();
        heading
            .set_headings([Some(BindingRichHeadingStyle {
                text: BindingRichTextStyle::default(),
                space_above: Some(f32::INFINITY),
            })])
            .unwrap();
        assert!(heading.validate().is_err());
        assert!(BindingRichDocumentStyle::default().validate().is_ok());
    }
}
