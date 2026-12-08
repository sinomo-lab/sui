//! The preview: one scroll that shows the edited theme everywhere at once.
//! Contrast problems come first, then surfaces, decorative hues, motion, and
//! widget book stories with their states laid out side by side.

use sui::prelude::*;
use sui::{Border, WidgetPodMutVisitor, WidgetPodVisitor};

use super::THEME_EDITOR_PREVIEW_SCROLL_NAME;
use super::contrast::{ContrastCheck, contrast_checks};
use super::motion::MotionSample;
use super::state::ThemeEditorState;
use crate::app::{DemoTextRole, demo_text_style};
use crate::demo_support::{DemoTextColor, NamedSection, demo_label};
use crate::widget_book::story_preview;

/// Widget book stories in the preview: the controls and overlays whose
/// colors, states, and shapes a theme decides.
pub(super) const PREVIEW_STORIES: [&str; 15] = [
    "button",
    "icon-button",
    "checkbox",
    "switch",
    "segmented-control",
    "slider",
    "text-input",
    "select",
    "tabs",
    "list-view",
    "context-menu",
    "tooltip",
    "dialog",
    "progress-bar",
    "status-badge",
];

pub(super) const CONTRAST_REPORT_NAME: &str = "Contrast report";
pub(super) const SURFACES_SPECIMEN_NAME: &str = "Surface tiers";
pub(super) const DECORATIVE_SPECIMEN_NAME: &str = "Decorative hues";

const PAGE_PADDING: f32 = 28.0;
const SECTION_GAP: f32 = 36.0;

/// One entry in the preview's scroll view. Every entry takes the edited
/// theme from the preview's scope. An entry that shows values of the theme
/// as its content is also built again when the theme changes. Only entries
/// near the viewport are laid out, so a drag in the color picker repaints
/// just what is on screen.
#[derive(Debug, Clone, Copy)]
enum PreviewItem {
    Header,
    Contrast,
    Surfaces,
    Decorative,
    Motion,
    Story(&'static str),
}

impl PreviewItem {
    fn all() -> impl Iterator<Item = Self> {
        [
            Self::Header,
            Self::Contrast,
            Self::Surfaces,
            Self::Decorative,
            Self::Motion,
        ]
        .into_iter()
        .chain(PREVIEW_STORIES.into_iter().map(Self::Story))
    }

    /// The item's widgets, inset by `insets`. The contrast report, the
    /// surface tiers and the decorative hues list values of `theme`, so
    /// they are built again from it when it changes.
    fn build(self, theme: &Signal<DefaultTheme>, insets: Insets) -> Padding {
        fn from_theme<W>(
            theme: &Signal<DefaultTheme>,
            build: fn(DefaultTheme) -> W,
        ) -> RebuildOnChange<DefaultTheme>
        where
            W: Widget + 'static,
        {
            RebuildOnChange::key_from(theme.clone(), move |theme| WidgetPod::new(build(*theme)))
        }
        match self {
            Self::Header => Padding::new(insets, header()),
            Self::Contrast => Padding::new(insets, from_theme(theme, contrast_report)),
            Self::Surfaces => Padding::new(
                insets,
                section(
                    "Surfaces and ink",
                    "Each surface tier with every text level and a field on it.",
                    from_theme(theme, surfaces),
                ),
            ),
            Self::Decorative => Padding::new(
                insets,
                section(
                    "Decorative hues",
                    "Tags on soft fills and solid swatches with large labels.",
                    from_theme(theme, decorative),
                ),
            ),
            Self::Motion => Padding::new(
                insets,
                section(
                    "Motion",
                    "Loops continuously so the speed setting is visible.",
                    MotionSample::new(),
                ),
            ),
            Self::Story(id) => Padding::new(insets, story_preview(id)),
        }
    }
}

pub(super) fn build_preview(state: ThemeEditorState) -> impl Widget {
    let theme = state.theme_signal();
    let items: Vec<PreviewItem> = PreviewItem::all().collect();
    let last = items.len() - 1;
    let page = items.into_iter().enumerate().fold(
        VirtualScrollView::new()
            .name(THEME_EDITOR_PREVIEW_SCROLL_NAME)
            .padding(Insets {
                left: PAGE_PADDING,
                top: 0.0,
                right: PAGE_PADDING,
                bottom: 0.0,
            })
            .gap(SECTION_GAP),
        |page, (index, item)| {
            // Edge gaps live in the first and last items; scroll view padding
            // would clip content short of the viewport's edges.
            let insets = Insets {
                left: 0.0,
                top: if index == 0 { PAGE_PADDING } else { 0.0 },
                right: 0.0,
                bottom: if index == last { PAGE_PADDING } else { 0.0 },
            };
            page.with_child(item.build(&theme, insets))
        },
    );
    // The preview shows the theme being edited, not the application's: a
    // scope of its own gives it to every widget in the preview.
    ThemeScope::new(theme, ThemeBackdrop::new(page))
}

fn header() -> impl Widget {
    Stack::vertical()
        .gap(6.0)
        .alignment(Alignment::Stretch)
        .with_child(demo_label(
            "Preview",
            DemoTextRole::PageTitle,
            DemoTextColor::Text,
        ))
        .with_child(demo_label(
            "Every edit lands here immediately. Component stories come from the widget book.",
            DemoTextRole::Supporting,
            DemoTextColor::Muted,
        ))
}

fn section<W>(title: &'static str, summary: &'static str, body: W) -> impl Widget
where
    W: Widget + 'static,
{
    Stack::vertical()
        .gap(8.0)
        .alignment(Alignment::Stretch)
        .with_child(demo_label(
            title,
            DemoTextRole::Emphasis,
            DemoTextColor::Text,
        ))
        .with_child(demo_label(
            summary,
            DemoTextRole::Supporting,
            DemoTextColor::Muted,
        ))
        .with_child(SizedBox::new().height(4.0))
        .with_child(body)
}

fn contrast_report(theme: DefaultTheme) -> impl Widget {
    let mut checks = contrast_checks(&theme);
    let failing = checks.iter().filter(|check| !check.passes()).count();
    checks.sort_by_key(|check| check.passes());
    let summary = if failing == 0 {
        format!("All {} checks pass.", checks.len())
    } else {
        format!(
            "{failing} of {} checks fail; they are listed first.",
            checks.len()
        )
    };
    let cells = checks.into_iter().fold(
        Flex::horizontal()
            .align_content(FlexAlignContent::Start)
            .gap(10.0)
            .wrap(FlexWrap::Wrap)
            .align_items(Alignment::Start),
        |cells, check| cells.with_item(contrast_cell(theme, check), FlexItem::fixed(250.0)),
    );
    NamedSection::new(
        CONTRAST_REPORT_NAME,
        Stack::vertical()
            .gap(8.0)
            .alignment(Alignment::Stretch)
            .with_child(Label::new("Contrast").text_style(demo_text_style(
                theme,
                DemoTextRole::Emphasis,
                theme.palette.text,
            )))
            .with_child(Label::new(summary).text_style(demo_text_style(
                theme,
                DemoTextRole::Supporting,
                if failing == 0 {
                    theme.palette.text_muted
                } else {
                    theme.palette.danger_soft_text
                },
            )))
            .with_child(SizedBox::new().height(4.0))
            .with_child(cells),
    )
}

fn contrast_cell(theme: DefaultTheme, check: ContrastCheck) -> impl Widget {
    let palette = theme.palette;
    let (tone_fill, tone_ink) = if check.passes() {
        (palette.success_soft, palette.success_soft_text)
    } else {
        (palette.danger_soft, palette.danger_soft_text)
    };
    let sample = Tile::new(
        check.background,
        theme.colors.neutrals.border_subtle,
        6.0,
        SizedBox::new()
            .size(Size::new(44.0, 32.0))
            .child(Align::new(
                Alignment::Center,
                Alignment::Center,
                Label::new("Aa").text_style(demo_text_style(
                    theme,
                    DemoTextRole::Body,
                    check.foreground,
                )),
            )),
    );
    let badge = Tile::new(
        tone_fill,
        tone_fill,
        10.0,
        Padding::new(
            Insets {
                left: 8.0,
                top: 1.0,
                right: 8.0,
                bottom: 1.0,
            },
            Label::new(check.badge()).text_style(demo_text_style(
                theme,
                DemoTextRole::Metadata,
                tone_ink,
            )),
        ),
    );
    Flex::horizontal()
        .gap(10.0)
        .align_items(Alignment::Center)
        .with_child(sample)
        .with_item(
            Stack::vertical()
                .gap(3.0)
                .alignment(Alignment::Start)
                .with_child(Label::new(check.label.clone()).text_style(demo_text_style(
                    theme,
                    DemoTextRole::Supporting,
                    palette.text,
                )))
                .with_child(badge),
            FlexItem::flex(1.0),
        )
}

fn surfaces(theme: DefaultTheme) -> impl Widget {
    let neutrals = theme.colors.neutrals;
    let tiers = [
        ("Window", neutrals.window),
        ("Subtle", neutrals.subtle),
        ("Panel", neutrals.panel),
        ("Overlay", neutrals.overlay),
    ];
    let row = tiers.into_iter().fold(
        Flex::horizontal()
            .align_content(FlexAlignContent::Start)
            .gap(12.0)
            .wrap(FlexWrap::Wrap)
            .align_items(Alignment::Start),
        |row, (name, fill)| row.with_item(surface_tile(theme, name, fill), FlexItem::fixed(200.0)),
    );
    NamedSection::new(SURFACES_SPECIMEN_NAME, row)
}

fn surface_tile(theme: DefaultTheme, name: &'static str, fill: Color) -> impl Widget {
    let neutrals = theme.colors.neutrals;
    let line = |text: &'static str, role: DemoTextRole, color: Color| {
        Label::new(text).text_style(demo_text_style(theme, role, color))
    };
    let field = Tile::new(
        neutrals.field,
        neutrals.border_control,
        theme.metrics.corner_radius,
        Padding::new(
            Insets {
                left: 8.0,
                top: 4.0,
                right: 8.0,
                bottom: 4.0,
            },
            line("Field", DemoTextRole::Supporting, neutrals.text_tertiary),
        ),
    );
    Tile::new(
        fill,
        neutrals.border_subtle,
        theme.metrics.corner_radius + 2.0,
        Padding::all(
            14.0,
            Stack::vertical()
                .gap(4.0)
                .alignment(Alignment::Stretch)
                .with_child(line(name, DemoTextRole::CardTitle, neutrals.text))
                .with_child(line(
                    "Secondary text",
                    DemoTextRole::Supporting,
                    neutrals.text_secondary,
                ))
                .with_child(line(
                    "Tertiary text",
                    DemoTextRole::Supporting,
                    neutrals.text_tertiary,
                ))
                .with_child(line(
                    "Disabled text",
                    DemoTextRole::Supporting,
                    neutrals.text_disabled,
                ))
                .with_child(SizedBox::new().height(4.0))
                .with_child(Tile::new(
                    neutrals.border,
                    neutrals.border,
                    0.0,
                    SizedBox::new().height(1.0),
                ))
                .with_child(SizedBox::new().height(4.0))
                .with_child(field),
        ),
    )
}

fn decorative(theme: DefaultTheme) -> impl Widget {
    let tags = DecorativeHue::ALL.into_iter().fold(
        Flex::horizontal()
            .align_content(FlexAlignContent::Start)
            .gap(8.0)
            .wrap(FlexWrap::Wrap)
            .align_items(Alignment::Center),
        |tags, hue| {
            let roles = theme.decorative.get(hue);
            tags.with_child(Tile::new(
                roles.soft,
                roles.border,
                12.0,
                Padding::new(
                    Insets {
                        left: 10.0,
                        top: 3.0,
                        right: 10.0,
                        bottom: 3.0,
                    },
                    Label::new(hue_name(hue)).text_style(demo_text_style(
                        theme,
                        DemoTextRole::Supporting,
                        roles.text,
                    )),
                ),
            ))
        },
    );
    let solids = DecorativeHue::ALL.into_iter().enumerate().fold(
        Flex::horizontal()
            .align_content(FlexAlignContent::Start)
            .gap(8.0)
            .wrap(FlexWrap::Wrap)
            .align_items(Alignment::Center),
        |solids, (index, hue)| {
            let roles = theme.decorative.get(hue);
            solids.with_child(Tile::new(
                roles.solid,
                roles.solid,
                10.0,
                SizedBox::new()
                    .size(Size::new(44.0, 44.0))
                    .child(Align::new(
                        Alignment::Center,
                        Alignment::Center,
                        Label::new(format!("{}", index + 1)).text_style(demo_text_style(
                            theme,
                            DemoTextRole::Emphasis,
                            roles.on_solid,
                        )),
                    )),
            ))
        },
    );
    NamedSection::new(
        DECORATIVE_SPECIMEN_NAME,
        Stack::vertical()
            .gap(12.0)
            .alignment(Alignment::Stretch)
            .with_child(tags)
            .with_child(solids),
    )
}

fn hue_name(hue: DecorativeHue) -> &'static str {
    match hue {
        DecorativeHue::Red => "Red",
        DecorativeHue::Orange => "Orange",
        DecorativeHue::Amber => "Amber",
        DecorativeHue::Green => "Green",
        DecorativeHue::Teal => "Teal",
        DecorativeHue::Cyan => "Cyan",
        DecorativeHue::Blue => "Blue",
        DecorativeHue::Violet => "Violet",
        DecorativeHue::Magenta => "Magenta",
    }
}

/// A filled, outlined, rounded box around its child, in exact colors rather
/// than theme roles.
struct Tile {
    fill: Color,
    border: Color,
    radius: f32,
    child: SingleChild,
}

impl Tile {
    fn new<W>(fill: Color, border: Color, radius: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            fill,
            border,
            radius,
            child: SingleChild::new(child),
        }
    }
}

impl Widget for Tile {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        ctx.fill_rrect_bordered(
            ctx.bounds(),
            [self.radius; 4],
            self.fill,
            Border {
                width: 1.0,
                color: self.border,
            },
        );
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

/// Paints the window color of the theme it inherits behind the preview,
/// following the theme as it changes.
struct ThemeBackdrop {
    child: SingleChild,
}

impl ThemeBackdrop {
    fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            child: SingleChild::new(child),
        }
    }
}

impl Widget for ThemeBackdrop {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        ctx.fill_rect(ctx.bounds(), ctx.theme().palette.surface);
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}
