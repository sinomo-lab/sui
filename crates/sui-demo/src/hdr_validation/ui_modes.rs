//! The same controls under each HDR theme mode, side by side, to show how
//! far each mode lets UI accents rise above SDR white.

use sui::prelude::*;
use sui::{GlowTone, GridTrack, HdrThemeMode};

use crate::app::{DemoTextRole, demo_text_style};
use crate::demo_support::NamedSection;
use crate::hdr_theme_mode::{
    EmissiveIndicator, ThemedCardFrame, hdr_mode_preview_theme, hdr_theme_mode_title,
};

pub(crate) const UI_MODES_NAME: &str = "HDR theme mode columns";

const MODES: [HdrThemeMode; 4] = [
    HdrThemeMode::Disabled,
    HdrThemeMode::WideGamutOnly,
    HdrThemeMode::ConstrainedHdr,
    HdrThemeMode::FullHdr,
];

fn mode_card(mode: HdrThemeMode) -> impl Widget {
    let theme = hdr_mode_preview_theme(mode);
    let title = hdr_theme_mode_title(mode);
    // A card shows its mode's own theme, whatever the theme of the page: a
    // scope gives that theme to the card and to every widget in it.
    ThemeScope::fixed(
        theme,
        ThemedCardFrame::new(
            Stack::vertical()
                .gap(10.0)
                .alignment(Alignment::Start)
                .with_child(Label::new(title).text_style(demo_text_style(
                    theme,
                    DemoTextRole::Emphasis,
                    theme.palette.text,
                )))
                .with_child(
                    Label::new(match mode {
                        HdrThemeMode::Disabled | HdrThemeMode::WideGamutOnly => {
                            "Accents stay at SDR white.".to_string()
                        }
                        HdrThemeMode::ConstrainedHdr | HdrThemeMode::FullHdr => format!(
                            "Accent {:.2}× · indicator {:.2}× · alert {:.2}× SDR white",
                            theme.hdr.luminance.semantic_accent,
                            theme.hdr.luminance.emissive_indicator,
                            theme.hdr.luminance.alert_pulse,
                        ),
                    })
                    .text_style(demo_text_style(
                        theme,
                        DemoTextRole::Metadata,
                        theme.palette.placeholder,
                    )),
                )
                .with_child(Button::primary(format!("{title} action")).min_width(180.0))
                .with_child(Switch::new(format!("{title} live")).checked(true))
                .with_child(
                    Stack::horizontal()
                        .gap(10.0)
                        .alignment(Alignment::Center)
                        .with_child(EmissiveIndicator::new(format!(
                            "{title} emissive indicator"
                        )))
                        .with_child(Label::new("Emissive indicator").text_style(demo_text_style(
                            theme,
                            DemoTextRole::Metadata,
                            theme.palette.placeholder,
                        ))),
                )
                // A live signal's glow takes the accent's HDR color where the
                // mode allows, as bright as an emissive indicator.
                .with_child(
                    Surface::field(Padding::all(
                        8.0,
                        Label::new(format!("{title} live signal")).text_style(demo_text_style(
                            theme,
                            DemoTextRole::Metadata,
                            theme.palette.text,
                        )),
                    ))
                    .corner_radius(14.0)
                    .glow(GlowTone::Accent),
                ),
        ),
    )
}

/// One card per HDR theme mode, two to a row.
pub(crate) fn ui_mode_columns() -> impl Widget {
    let mut grid = Grid::new([GridTrack::Fraction(1.0), GridTrack::Fraction(1.0)])
        .rows([GridTrack::Auto, GridTrack::Auto])
        .gap(14.0);
    for mode in MODES {
        grid.push(mode_card(mode));
    }
    NamedSection::new(UI_MODES_NAME, grid)
}
