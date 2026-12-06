use sui_core::Color;
use sui_text::{FontFamilyStack, FontStyle, FontWeight, TextStyle};

use crate::{DefaultTheme, ThemeTextToken};

/// What an inline span changes of the text it sits in. A part left `None`
/// stays as the surrounding text has it, so strong text in a heading keeps
/// the heading's size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RichSpanStyle {
    pub color: Option<Color>,
    pub weight: Option<FontWeight>,
    pub style: Option<FontStyle>,
    pub font_families: Option<FontFamilyStack>,
}

impl RichSpanStyle {
    /// Makes the span's changes to `text`.
    pub fn apply(&self, text: &mut TextStyle) {
        if let Some(color) = self.color {
            text.color = color;
        }
        if let Some(weight) = self.weight {
            text.weight = weight;
        }
        if let Some(style) = self.style {
            text.style = style;
        }
        if let Some(font_families) = self.font_families {
            text.font_families = Some(font_families);
        }
    }
}

/// How the headings of one level are set.
#[derive(Debug, Clone, PartialEq)]
pub struct RichHeadingStyle {
    pub text: TextStyle,
    /// Space above the heading on top of the gap between blocks. The first
    /// block of a document has none.
    pub space_above: f32,
}

/// The typography and spacing of a
/// [`RichDocumentView`](super::RichDocumentView).
///
/// Start from a preset and change what should differ:
///
/// ```ignore
/// RichDocumentView::new(document).style(|theme| RichDocumentStyle {
///     block_gap: 12.0,
///     ..RichDocumentStyle::compact(theme)
/// })
/// ```
///
/// Surfaces, rules, the selection, and syntax colors are not part of the
/// style: the view takes those from its theme.
#[derive(Debug, Clone, PartialEq)]
pub struct RichDocumentStyle {
    /// Paragraphs, list items, and table cells.
    pub body: TextStyle,
    /// Headings by level, the first level first.
    pub headings: [RichHeadingStyle; 6],
    /// Block quotes.
    pub quote: TextStyle,
    /// Code blocks, and the body of an expanded extension block.
    pub code: TextStyle,
    /// The bullets, numbers, and checkboxes of list items.
    pub list_marker: TextStyle,
    /// Strong text.
    pub strong: RichSpanStyle,
    /// Emphasized text.
    pub emphasis: RichSpanStyle,
    /// Links.
    pub link: RichSpanStyle,
    /// Inline code.
    pub inline_code: RichSpanStyle,
    /// The header row of a table.
    pub table_header: RichSpanStyle,
    /// The space between one block and the next.
    pub block_gap: f32,
    /// The space between the columns of a table.
    pub table_column_gap: f32,
    /// The space above and below the text of a table row.
    pub table_row_inset: f32,
}

impl RichDocumentStyle {
    /// A document that is read on its own, such as a report or a help page.
    /// Headings climb the theme's type ramp, from body size at the fifth
    /// and sixth levels to `text._3xl` at the first. This is the style a
    /// view has until it is given another.
    pub fn article(theme: DefaultTheme) -> Self {
        let body = theme.body_text_style();
        let heading = |token| RichHeadingStyle {
            text: heading_text_style(&body, token),
            space_above: 0.0,
        };
        Self {
            headings: [
                heading(theme.text._3xl),
                heading(theme.text._2xl),
                heading(theme.text.xl),
                heading(theme.text.lg),
                heading(theme.text.base),
                heading(theme.text.base),
            ],
            quote: TextStyle {
                color: theme.palette.text_muted,
                style: FontStyle::Italic,
                ..body.clone()
            },
            code: theme.mono_text_style(theme.palette.text),
            list_marker: TextStyle {
                color: theme.palette.text_muted,
                ..body.clone()
            },
            strong: RichSpanStyle {
                weight: Some(FontWeight::BOLD),
                ..RichSpanStyle::default()
            },
            emphasis: RichSpanStyle {
                style: Some(FontStyle::Italic),
                ..RichSpanStyle::default()
            },
            link: RichSpanStyle {
                color: Some(theme.palette.accent_soft_text),
                weight: Some(FontWeight::SEMIBOLD),
                ..RichSpanStyle::default()
            },
            inline_code: RichSpanStyle {
                color: Some(theme.palette.accent_soft_text),
                font_families: Some(theme.fonts.mono.into()),
                ..RichSpanStyle::default()
            },
            table_header: RichSpanStyle {
                weight: Some(FontWeight::SEMIBOLD),
                ..RichSpanStyle::default()
            },
            block_gap: 8.0,
            table_column_gap: 20.0,
            table_row_inset: 5.0,
            body,
        }
    }

    /// A document set among other things, such as a chat message or a note
    /// in a side panel. Headings stay near the size of the text they head:
    /// `text.xl` at the first level, `text.lg` at the second, and body size
    /// below that. With less size to mark them, they get space above
    /// instead.
    pub fn compact(theme: DefaultTheme) -> Self {
        let mut style = Self::article(theme);
        let levels = [
            (theme.text.xl, 6.0),
            (theme.text.lg, 6.0),
            (theme.text.base, 4.0),
            (theme.text.base, 4.0),
            (theme.text.base, 4.0),
            (theme.text.base, 4.0),
        ];
        for (heading, (token, space_above)) in style.headings.iter_mut().zip(levels) {
            heading.text = heading_text_style(&style.body, token);
            heading.space_above = space_above;
        }
        style
    }

    /// The style of headings of `level`, where the first level is 1. A
    /// level past the sixth is set as the sixth.
    pub fn heading(&self, level: u8) -> &RichHeadingStyle {
        &self.headings[usize::from(level.clamp(1, 6)) - 1]
    }
}

/// `style` at the size and line height of `token`.
pub(super) fn text_style_for_token(mut style: TextStyle, token: ThemeTextToken) -> TextStyle {
    style.font_size = token.size.max(1.0);
    style.line_height = token.line_height.max(1.0);
    style
}

fn heading_text_style(body: &TextStyle, token: ThemeTextToken) -> TextStyle {
    let mut style = text_style_for_token(body.clone(), token);
    style.weight = FontWeight::BOLD;
    style
}

#[cfg(test)]
mod tests {
    use sui_text::{FontStyle, FontWeight};

    use super::{RichDocumentStyle, RichSpanStyle};
    use crate::DefaultTheme;

    #[test]
    fn article_headings_climb_the_type_ramp() {
        let theme = DefaultTheme::default();
        let style = RichDocumentStyle::article(theme);
        let expected = [
            theme.text._3xl,
            theme.text._2xl,
            theme.text.xl,
            theme.text.lg,
            theme.text.base,
            theme.text.base,
        ];
        for (heading, token) in style.headings.iter().zip(expected) {
            assert_eq!(heading.text.font_size, token.size);
            assert_eq!(heading.text.line_height, token.line_height);
            assert_eq!(heading.text.weight, FontWeight::BOLD);
            assert_eq!(heading.space_above, 0.0);
        }
        assert_eq!(style.body, theme.body_text_style());
        assert_eq!(style.code, theme.mono_text_style(theme.palette.text));
    }

    #[test]
    fn compact_headings_stay_near_body_size_and_take_space_above() {
        let theme = DefaultTheme::default();
        let article = RichDocumentStyle::article(theme);
        let compact = RichDocumentStyle::compact(theme);
        let expected = [
            theme.text.xl,
            theme.text.lg,
            theme.text.base,
            theme.text.base,
            theme.text.base,
            theme.text.base,
        ];
        for (heading, token) in compact.headings.iter().zip(expected) {
            assert_eq!(heading.text.font_size, token.size);
            assert_eq!(heading.text.line_height, token.line_height);
            assert_eq!(heading.text.weight, FontWeight::BOLD);
            assert!(heading.space_above > 0.0);
        }
        // Everything but the headings is the article's.
        assert_eq!(
            RichDocumentStyle {
                headings: article.headings.clone(),
                ..compact
            },
            article
        );
    }

    #[test]
    fn heading_levels_past_the_ends_are_set_as_the_nearest() {
        let style = RichDocumentStyle::article(DefaultTheme::default());
        assert_eq!(style.heading(0), &style.headings[0]);
        assert_eq!(style.heading(1), &style.headings[0]);
        assert_eq!(style.heading(6), &style.headings[5]);
        assert_eq!(style.heading(9), &style.headings[5]);
    }

    #[test]
    fn span_style_changes_only_what_it_names() {
        let theme = DefaultTheme::default();
        let heading = RichDocumentStyle::article(theme).headings[0].text.clone();
        let mut text = heading.clone();
        RichSpanStyle {
            style: Some(FontStyle::Italic),
            ..RichSpanStyle::default()
        }
        .apply(&mut text);
        assert_eq!(text.style, FontStyle::Italic);
        assert_eq!(text.font_size, heading.font_size);
        assert_eq!(text.weight, heading.weight);
        assert_eq!(text.color, heading.color);
        assert_eq!(text.font_families, heading.font_families);
    }
}
