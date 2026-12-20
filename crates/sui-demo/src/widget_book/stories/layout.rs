use sui::prelude::*;
use sui::{GlowTone, SemanticTone, ShadowBox, ShadowParams, ShadowPlacement, StatusBadge};

use super::super::SPLIT_VIEW_NAME;
use super::super::registry::{Category, Story, StoryCtx};
use super::super::specimen::{BoxedWidget, Section, boxed, example, grid, strip};
use super::sized;
use crate::app::{DemoTextRole, demo_text_style_with_theme};

pub(super) const STORIES: [Story; 12] = [
    Story {
        id: "surface",
        title: "Surface",
        api: "Surface",
        summary: "Themed backgrounds for app regions, with elevation, appearance, and tone.",
        keywords: "panel card background elevation shadow",
        category: Category::Layout,
        build: surface,
    },
    Story {
        id: "shadows-and-glows",
        title: "Shadows and glows",
        api: "Surface::shadow, Surface::glow, ShadowBox, paint_theme_glow",
        summary: "Theme shadows around and inside boxes, and the glows live signals wear.",
        keywords: "shadow elevation inset glow halo box-shadow",
        category: Category::Layout,
        build: shadows_and_glows,
    },
    Story {
        id: "separator",
        title: "Separator and section label",
        api: "Separator, SectionLabel",
        summary: "Hairlines between groups and small labels that title a group.",
        keywords: "divider rule hairline heading",
        category: Category::Layout,
        build: separator,
    },
    Story {
        id: "form-section",
        title: "Form section",
        api: "FormSection, FieldGroup, FormRow, PropertyRow, DetailRow",
        summary: "Grouped settings rows with stacked or inline labels and read-only details.",
        keywords: "form settings rows inspector property",
        category: Category::Layout,
        build: form_section,
    },
    Story {
        id: "panel-section",
        title: "Panel section and dock panel",
        api: "PanelSection, DockPanel",
        summary: "Collapsible inspector groups inside a titled dock panel.",
        keywords: "inspector collapsible dock",
        category: Category::Layout,
        build: panel_section,
    },
    Story {
        id: "split-view",
        title: "Split view",
        api: "SplitView",
        summary: "Two panes separated by a draggable divider.",
        keywords: "splitter resizable panes divider resizablepane",
        category: Category::Layout,
        build: split_view,
    },
    Story {
        id: "dock-workspace",
        title: "Dock workspace",
        api: "DockWorkspace, DockWorkspaceState, DockPanelOptions, DockPlacement",
        summary: "Tab groups and splits the user rearranges by dragging tabs.",
        keywords: "docking tabs panels float close reorder workspace layout",
        category: Category::Layout,
        build: dock_workspace,
    },
    Story {
        id: "pane-layouts",
        title: "Pane layouts",
        api: "FixedPaneSplit, Dock, MeasuredBottomDock, TrailingSlotRow",
        summary: "Fixed-size panes, docked header and footer slots, and trailing slots.",
        keywords: "dock fixed pane slots shell",
        category: Category::Layout,
        build: pane_layouts,
    },
    Story {
        id: "scroll-view",
        title: "Scroll view",
        api: "ScrollView, VirtualScrollView, ScrollBarColors",
        summary: "Bounded, scrollable content; the virtual variant lays out only visible children. A view can give its scroll bars colors of their own.",
        keywords: "scroll overflow virtual estimate scrollbar colors thumb track",
        category: Category::Layout,
        build: scroll_view,
    },
    Story {
        id: "pointer-cursors",
        title: "Pointer cursors",
        api: "CursorRegion, CursorIcon, Widget::cursor_at",
        summary: "The cursor a widget shows under the pointer, and a region that sets one.",
        keywords: "cursor pointer hand i-beam resize mouse hover",
        category: Category::Layout,
        build: pointer_cursors,
    },
    Story {
        id: "baseline-alignment",
        title: "Baseline alignment",
        api: "Alignment::Baseline, FlexItem::align_self, Widget::first_baseline",
        summary: "Rows that line up text of different sizes on its first baseline.",
        keywords: "baseline align-items text typography row flex",
        category: Category::Layout,
        build: baseline_alignment,
    },
    Story {
        id: "theme-scope",
        title: "Theme scope",
        api: "ThemeScope, ThemeScope::map, Window::provide, Label::text_style_with_theme, Background::from_theme, ThemeContext::theme, WidgetTheme",
        summary: "A theme given to everything under a scope, with none set on each widget.",
        keywords: "theme scope inherit map derived dark light compact size sidebar live switch",
        category: Category::Layout,
        build: theme_scope,
    },
];

fn theme_scope(_ctx: &StoryCtx) -> Vec<Section> {
    // A status line whose fill, icon color and text style are not a widget's
    // defaults: each is made from the theme of the scope the line is under.
    let status =
        || {
            Background::from_theme(
                |theme| theme.palette.control,
                Padding::all(
                    8.0,
                    Flex::horizontal()
                        .gap(6.0)
                        .align_items(Alignment::Center)
                        .with_child(
                            Icon::new(IconGlyph::History)
                                .color_with_theme(|theme| theme.palette.text_muted),
                        )
                        .with_child(Label::new("Synced a minute ago").text_style_with_theme(
                            |theme| theme.mono_text_style(theme.palette.text_muted),
                        )),
                ),
            )
        };
    // A small form whose widgets have no theme set on them: they take the
    // theme of the scope the form is put under.
    let form = |name: &'static str| {
        Surface::panel(
            Stack::vertical()
                .gap(8.0)
                .with_child(Label::new("Sync settings"))
                .with_child(sized(
                    200.0,
                    TextInput::new(format!("{name} scope server")).placeholder("Server"),
                ))
                .with_child(Checkbox::new("Sync on start").checked(true))
                .with_child(
                    Flex::horizontal()
                        .gap(8.0)
                        .with_child(Button::primary("Save"))
                        .with_child(Button::new("Cancel")),
                )
                .with_child(status()),
        )
        .padding(Insets::all(12.0))
    };
    let scoped = |name: &'static str, scope: DefaultTheme| {
        (name, boxed(ThemeScope::fixed(scope, form(name))))
    };
    // The theme above the scope at a control size. The scope holds no theme:
    // it makes one from the theme it is put under, and follows that theme.
    let resized = |name: &'static str, size: ControlSize| {
        (
            name,
            boxed(ThemeScope::map(
                move |theme| theme.with_size(size),
                form(name),
            )),
        )
    };

    let live = Signal::new(DefaultTheme::light());
    let switch = {
        let live = live.clone();
        Button::new("Switch theme").on_press(move || {
            let next = if live.get().colors.scheme == ThemeColorScheme::Light {
                DefaultTheme::dark()
            } else {
                DefaultTheme::light()
            };
            live.set(next);
        })
    };

    vec![
        strip(
            "One scope themes everything under it",
            vec![
                scoped("Light", DefaultTheme::light()),
                scoped("Dark", DefaultTheme::dark()),
                scoped(
                    "Dark and compact",
                    DefaultTheme::dark().with_size(ControlSize::Small),
                ),
            ],
        ),
        strip(
            "A theme set on a widget wins over its scope",
            vec![(
                "Dark scope",
                boxed(ThemeScope::fixed(
                    DefaultTheme::dark(),
                    Surface::panel(
                        Flex::horizontal()
                            .gap(8.0)
                            .with_child(Button::new("Inherits"))
                            .with_child(Button::new("Light").theme(DefaultTheme::light())),
                    )
                    .padding(Insets::all(12.0)),
                )),
            )],
        ),
        strip(
            "A scope made from the theme above it",
            vec![
                resized("Small", ControlSize::Small),
                resized("Medium", ControlSize::Medium),
                resized("Large", ControlSize::Large),
            ],
        ),
        example(
            "A scope that follows a signal, and one made from it",
            Stack::vertical()
                .gap(8.0)
                .with_child(switch)
                .with_child(ThemeScope::new(
                    live,
                    Flex::horizontal()
                        .gap(12.0)
                        .align_items(Alignment::Start)
                        .with_child(form("Live"))
                        .with_child(ThemeScope::map(
                            |theme| theme.with_size(ControlSize::Small),
                            form("Live and small"),
                        )),
                )),
        ),
    ]
}

fn baseline_alignment(ctx: &StoryCtx) -> Vec<Section> {
    const ALIGNMENTS: [(Alignment, &str); 3] = [
        (Alignment::Start, "Start"),
        (Alignment::Center, "Center"),
        (Alignment::Baseline, "Baseline"),
    ];
    let rows = |build: &dyn Fn(Alignment) -> Flex| {
        ALIGNMENTS
            .iter()
            .map(|(alignment, _)| boxed(build(*alignment)))
            .collect::<Vec<BoxedWidget>>()
    };
    let row = |alignment| Flex::horizontal().gap(10.0).align_items(alignment);
    vec![
        grid(
            "Each row aligns its children by the alignment above it",
            &ALIGNMENTS.map(|(_, name)| name),
            vec![
                (
                    "Title and caption",
                    rows(&|alignment| {
                        row(alignment)
                            .with_child(ctx.text("Invoices").font_size(26.0))
                            .with_child(ctx.muted("12 unpaid").font_size(13.0))
                    }),
                ),
                (
                    "Label and button",
                    rows(&|alignment| {
                        row(alignment)
                            .with_child(ctx.text("Draft").font_size(20.0))
                            .with_child(Button::new("Publish"))
                    }),
                ),
                (
                    "Padded label and icon",
                    rows(&|alignment| {
                        row(alignment)
                            .with_child(ctx.text("Storage").font_size(22.0))
                            .with_child(Padding::new(
                                Insets {
                                    left: 0.0,
                                    top: 14.0,
                                    right: 0.0,
                                    bottom: 0.0,
                                },
                                ctx.muted("82% used").font_size(12.0),
                            ))
                            .with_child(IconButton::new(IconGlyph::Search, "Search"))
                    }),
                ),
            ],
        ),
        example(
            "One child joins the baseline group with align_self; the icon has no baseline, so its bottom edge sits on it",
            Flex::horizontal()
                .gap(10.0)
                .align_items(Alignment::Start)
                .with_child(ctx.text("Starts at the top").font_size(13.0))
                .with_item(
                    ctx.text("Heading").font_size(28.0),
                    FlexItem::new().align_self(Alignment::Baseline),
                )
                .with_item(
                    ctx.muted("on the heading's baseline").font_size(12.0),
                    FlexItem::new().align_self(Alignment::Baseline),
                )
                .with_item(
                    IconButton::new(IconGlyph::Search, "Search"),
                    FlexItem::new().align_self(Alignment::Baseline),
                ),
        ),
    ]
}

fn pointer_cursors(ctx: &StoryCtx) -> Vec<Section> {
    let region = |icon: CursorIcon, name: &'static str| {
        (
            name,
            boxed(CursorRegion::new(
                icon,
                Surface::panel(ctx.text("Point here")).padding(Insets::all(12.0)),
            )),
        )
    };
    vec![
        strip(
            "Cursor regions",
            vec![
                region(CursorIcon::Pointer, "Pointer"),
                region(CursorIcon::Crosshair, "Crosshair"),
                region(CursorIcon::Grab, "Grab"),
                region(CursorIcon::Help, "Help"),
                region(CursorIcon::Progress, "Progress"),
                region(CursorIcon::NotAllowed, "Not allowed"),
            ],
        ),
        strip(
            "Built-in widgets",
            vec![
                (
                    "Text field",
                    boxed(sized(
                        180.0,
                        TextInput::new("Cursor story field").placeholder("Text cursor"),
                    )),
                ),
                (
                    "Link",
                    boxed(Link::new("Pointing hand", "https://example.com")),
                ),
                (
                    "Selectable text",
                    boxed(ctx.text("Text to select").selectable(SelectionScope::new())),
                ),
                (
                    "Field in a region",
                    boxed(CursorRegion::new(
                        CursorIcon::Pointer,
                        Surface::panel(sized(
                            140.0,
                            TextInput::new("Cursor story nested field").placeholder("Still text"),
                        ))
                        .padding(Insets::all(12.0)),
                    )),
                ),
            ],
        ),
    ]
}

fn shadows_and_glows(ctx: &StoryCtx) -> Vec<Section> {
    let card = |label: &str| {
        SizedBox::new()
            .width(104.0)
            .height(64.0)
            .child(Align::center(ctx.muted(label)))
    };
    type Token = fn(&DefaultTheme) -> ThemeShadow;
    let box_shadows: [(&str, Token); 7] = [
        ("2xs", |theme| theme.shadows.box_shadow._2xs),
        ("xs", |theme| theme.shadows.box_shadow.xs),
        ("sm", |theme| theme.shadows.box_shadow.sm),
        ("md", |theme| theme.shadows.box_shadow.md),
        ("lg", |theme| theme.shadows.box_shadow.lg),
        ("xl", |theme| theme.shadows.box_shadow.xl),
        ("2xl", |theme| theme.shadows.box_shadow._2xl),
    ];
    let inset_shadows: [(&str, Token); 4] = [
        ("2xs", |theme| theme.shadows.inset._2xs),
        ("xs", |theme| theme.shadows.inset.xs),
        ("sm", |theme| theme.shadows.inset.sm),
        ("Deeper", |_| {
            ThemeShadow::single(ThemeShadowLayer {
                offset_x: 0.0,
                offset_y: 3.0,
                blur: 10.0,
                spread: 0.0,
                color: Color::BLACK.with_alpha(0.35),
                inset: true,
            })
        }),
    ];
    vec![
        strip(
            "Box shadows",
            box_shadows
                .into_iter()
                .map(|(label, token)| {
                    (
                        label,
                        boxed(
                            Surface::panel(card(label))
                                .corner_radius(10.0)
                                .shadow(token),
                        ),
                    )
                })
                .collect(),
        ),
        strip(
            "Inset shadows",
            inset_shadows
                .into_iter()
                .map(|(label, token)| {
                    (
                        label,
                        boxed(
                            Surface::field(card(label))
                                .corner_radius(10.0)
                                .shadow(token),
                        ),
                    )
                })
                .collect(),
        ),
        strip(
            "Glows",
            vec![
                (
                    "Accent",
                    boxed(
                        Surface::panel(card("Live"))
                            .corner_radius(10.0)
                            .glow(GlowTone::Accent),
                    ),
                ),
                (
                    "Secondary",
                    boxed(
                        Surface::panel(card("Voice"))
                            .corner_radius(32.0)
                            .glow(GlowTone::Secondary),
                    ),
                ),
                ("Primary action", boxed(Button::primary("Publish"))),
                ("Busy", boxed(Spinner::new("Syncing").label("Syncing"))),
                (
                    "Shadow box",
                    boxed(
                        ShadowBox::new(ColorSwatch(DecorativeHue::Violet))
                            .corner_radius(12.0)
                            .shadow(|theme| theme.shadows.box_shadow.md)
                            .glow(GlowTone::Secondary),
                    ),
                ),
            ],
        )
        .caption_with_theme(|theme| {
            if theme.glows.accent.first.is_some() {
                "Glows".to_string()
            } else {
                "Glows: none in light themes".to_string()
            }
        }),
        strip(
            "Under a translucent fill",
            vec![
                ("Behind", boxed(Translucent::new(ShadowPlacement::Behind))),
                ("Outside", boxed(Translucent::new(ShadowPlacement::Outside))),
            ],
        ),
    ]
}

/// A block of one decorative color of its theme that paints its own face,
/// for [`ShadowBox`].
struct ColorSwatch(DecorativeHue);

impl Widget for ColorSwatch {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(64.0, 64.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let color = ctx.theme().decorative.get(self.0).solid;
        ctx.fill(Path::rounded_rect(ctx.bounds(), 12.0), color);
    }
}

/// A see-through box casting a shadow with `placement`: behind shows through
/// the fill, outside leaves the box clear. The shadow takes the accent color
/// so it shows on dark backgrounds too, where a black one would not.
struct Translucent {
    placement: ShadowPlacement,
}

impl Translucent {
    fn new(placement: ShadowPlacement) -> Self {
        Self { placement }
    }
}

impl Widget for Translucent {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(104.0, 64.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let bounds = ctx.bounds();
        let palette = ctx.theme().palette;
        let shadow = ShadowParams::new(0.0, 8.0, 18.0, 0.0, palette.accent.with_alpha(0.6))
            .with_placement(self.placement);
        ctx.draw_shadow(bounds, [10.0; 4], shadow);
        ctx.fill(
            Path::rounded_rect(bounds, 10.0),
            palette.text.with_alpha(0.12),
        );
    }
}

fn surface(_ctx: &StoryCtx) -> Vec<Section> {
    type Ink = fn(&DefaultTheme) -> Color;
    let tile = |label: &str, color: Ink| {
        SizedBox::new()
            .width(116.0)
            .height(64.0)
            .child(Align::center(Label::new(label).text_style_with_theme(
                demo_text_style_with_theme(DemoTextRole::Supporting, color),
            )))
    };
    let muted: Ink = |theme| theme.palette.text_muted;
    let roles = [
        ("Window", SurfaceRole::Window),
        ("Sidebar", SurfaceRole::Sidebar),
        ("Panel", SurfaceRole::Panel),
        ("Titlebar", SurfaceRole::Titlebar),
        ("Field", SurfaceRole::Field),
    ];
    let elevations = [
        ("None", SurfaceElevation::None),
        ("Small", SurfaceElevation::Small),
        ("Medium", SurfaceElevation::Medium),
        ("Large", SurfaceElevation::Large),
    ];
    let appearances = [
        (
            "Standard",
            SurfaceAppearance::Standard,
            SemanticTone::Neutral,
        ),
        ("Raised", SurfaceAppearance::Raised, SemanticTone::Neutral),
        ("Soft accent", SurfaceAppearance::Soft, SemanticTone::Accent),
        (
            "Soft success",
            SurfaceAppearance::Soft,
            SemanticTone::Success,
        ),
        (
            "Filled accent",
            SurfaceAppearance::Filled,
            SemanticTone::Accent,
        ),
    ];
    vec![
        strip(
            "Roles",
            roles
                .into_iter()
                .map(|(label, role)| {
                    (
                        label,
                        boxed(
                            Surface::new(role, tile(label, muted))
                                .border(SurfaceBorder::All)
                                .corner_radius(8.0),
                        ),
                    )
                })
                .collect(),
        ),
        strip(
            "Elevation",
            elevations
                .into_iter()
                .map(|(label, elevation)| {
                    (
                        label,
                        boxed(
                            Surface::panel(tile(label, muted))
                                .elevation(elevation)
                                .corner_radius(8.0),
                        ),
                    )
                })
                .collect(),
        ),
        strip(
            "Appearance and tone",
            appearances
                .into_iter()
                .map(|(label, appearance, tone)| {
                    (
                        label,
                        boxed(
                            Surface::panel(tile(
                                label,
                                if appearance == SurfaceAppearance::Filled {
                                    |theme| theme.palette.accent_text
                                } else {
                                    muted
                                },
                            ))
                            .appearance(appearance)
                            .tone(tone)
                            .corner_radius(8.0),
                        ),
                    )
                })
                .collect(),
        ),
    ]
}

fn separator(_ctx: &StoryCtx) -> Vec<Section> {
    vec![
        strip(
            "Separators",
            vec![
                ("Horizontal", boxed(sized(200.0, Separator::horizontal()))),
                (
                    "Inset",
                    boxed(sized(200.0, Separator::horizontal().inset(24.0))),
                ),
                (
                    "Vertical",
                    boxed(SizedBox::new().height(48.0).child(Separator::vertical())),
                ),
            ],
        ),
        strip(
            "Section label",
            vec![
                ("Default", boxed(SectionLabel::new("Inspector"))),
                (
                    "Accent",
                    boxed(
                        SectionLabel::new("Recent").color_with_theme(|theme| theme.palette.accent),
                    ),
                ),
            ],
        ),
    ]
}

fn form_section(_ctx: &StoryCtx) -> Vec<Section> {
    vec![example(
        "",
        sized(
            420.0,
            FormSection::new(
                "Publish settings",
                FieldGroup::new()
                    .fill_width(true)
                    .gap(10.0)
                    .with_child(FormRow::new(
                        "Target",
                        TextInput::new("Publish target").value("staging"),
                    ))
                    .with_child(FormRow::new(
                        "Channel",
                        Select::new("Publish channel")
                            .options(["Stable", "Beta", "Nightly"])
                            .selected(1),
                    ))
                    .with_child(
                        PropertyRow::new(
                            "Opacity",
                            Slider::new("Opacity property value")
                                .range(0.0, 100.0)
                                .value(72.0),
                        )
                        .inline(),
                    )
                    .with_child(DetailRow::new("Last publish", "2 min ago"))
                    .with_child(DetailRow::new("Build", "sui-042 (release)")),
            )
            .description("Applies to every environment in this cluster.")
            .header_action(Button::new("Reset")),
        ),
    )]
}

fn panel_section(ctx: &StoryCtx) -> Vec<Section> {
    let details = |first: &str, second: &str| {
        Stack::vertical()
            .gap(6.0)
            .alignment(Alignment::Stretch)
            .with_child(ctx.muted(first))
            .with_child(ctx.muted(second))
    };
    vec![strip(
        "",
        vec![
            (
                "Dock panel",
                boxed(sized(
                    300.0,
                    DockPanel::new(
                        "Inspector",
                        Stack::vertical()
                            .gap(8.0)
                            .alignment(Alignment::Stretch)
                            .with_child(
                                PanelSection::new(
                                    "Layer",
                                    details("Blend: Screen", "Mask feather: 8 px"),
                                )
                                .collapsible(true),
                            )
                            .with_child(
                                PanelSection::new("Effects", details("Glow", "Drop shadow"))
                                    .collapsible(true)
                                    .expanded(false),
                            ),
                    )
                    .name("Inspector dock panel"),
                )),
            ),
            (
                "Header action",
                boxed(sized(
                    260.0,
                    PanelSection::new("Transform", details("X 120  Y 48", "Rotation 0°"))
                        .header_action(IconButton::new(
                            IconGlyph::MoreHorizontal,
                            "Transform options",
                        )),
                )),
            ),
        ],
    )]
}

fn split_view(ctx: &StoryCtx) -> Vec<Section> {
    let pane = |title: &str, detail: &str, role: SurfaceRole| {
        Surface::new(
            role,
            Stack::vertical()
                .gap(6.0)
                .alignment(Alignment::Stretch)
                .with_child(ctx.text(title))
                .with_child(ctx.muted(detail)),
        )
        .padding(Insets::all(14.0))
        .fill()
    };
    vec![
        example(
            "Horizontal",
            SizedBox::new().width(560.0).height(160.0).child(
                SplitView::horizontal(
                    pane(
                        "Viewport",
                        "Drag the divider to resize.",
                        SurfaceRole::Window,
                    ),
                    pane(
                        "Inspector",
                        "Keeps its minimum width.",
                        SurfaceRole::Sidebar,
                    ),
                )
                .name(SPLIT_VIEW_NAME)
                .ratio(0.62)
                .min_second(160.0),
            ),
        ),
        example(
            "Vertical",
            SizedBox::new().width(360.0).height(200.0).child(
                SplitView::vertical(
                    pane("Editor", "Source text", SurfaceRole::Window),
                    pane("Console", "Build output", SurfaceRole::Panel),
                )
                .name("Console split")
                .ratio(0.6),
            ),
        ),
    ]
}

fn dock_workspace(_ctx: &StoryCtx) -> Vec<Section> {
    const FILES: DockPanelId = DockPanelId::new(1);
    const EDITOR: DockPanelId = DockPanelId::new(2);
    const NOTES: DockPanelId = DockPanelId::new(3);
    const INSPECTOR: DockPanelId = DockPanelId::new(4);
    const OUTPUT: DockPanelId = DockPanelId::new(5);
    const PALETTE: DockPanelId = DockPanelId::new(6);

    let body = |title: &str, detail: &str| dock_body(title, detail);
    let state = DockWorkspaceState::new(
        DockWorkspaceSnapshot::new(DockNode::split(
            Axis::Horizontal,
            0.24,
            DockNode::tabs([FILES], FILES),
            DockNode::split(
                Axis::Vertical,
                0.68,
                DockNode::split(
                    Axis::Horizontal,
                    0.7,
                    DockNode::tabs([EDITOR, NOTES], EDITOR),
                    DockNode::tabs([INSPECTOR], INSPECTOR),
                ),
                DockNode::tabs([OUTPUT], OUTPUT),
            ),
        ))
        .with_floating(DockFloatingGroup::new(
            1,
            [PALETTE],
            PALETTE,
            Rect::new(440.0, 150.0, 250.0, 170.0),
        )),
    )
    .expect("the story layout is valid");
    let workspace = DockWorkspace::new(state)
        .name("Story dock workspace")
        .with_panel(
            FILES,
            DockPanelOptions::new("Files")
                .icon(IconGlyph::Folder)
                .min_size(Size::new(140.0, 0.0)),
            body("Files", "Keeps a minimum width."),
        )
        .with_panel(
            EDITOR,
            DockPanelOptions::new("main.rs")
                .icon(IconGlyph::FileText)
                .closable(true)
                .dirty(true),
            body("main.rs", "Unsaved, closable document tab."),
        )
        .with_panel(
            NOTES,
            DockPanelOptions::new("notes.md")
                .icon(IconGlyph::FileText)
                .closable(true),
            body("notes.md", "Drag a tab along its header to reorder."),
        )
        .with_panel(
            INSPECTOR,
            "Inspector",
            body("Inspector", "Drag a tab to an edge to split."),
        )
        .with_panel(
            OUTPUT,
            DockPanelOptions::new("Output").closable(true),
            body("Output", "Drop a tab outside every group to float it."),
        )
        .with_panel(
            PALETTE,
            DockPanelOptions::new("Palette")
                .icon(IconGlyph::Brush)
                .min_size(Size::new(220.0, 110.0)),
            body(
                "Palette",
                "Floating. Resize from the corner; it stops at its minimum size.",
            ),
        );
    vec![
        example(
            "Tabs, splits, a floating group, and tab options",
            SizedBox::new().width(720.0).height(340.0).child(workspace),
        ),
        example(
            "Panels added, closed, and restored at runtime",
            dock_runtime_panels(),
        ),
    ]
}

fn dock_body(title: &str, detail: &str) -> Surface {
    let ctx = StoryCtx;
    Surface::window(
        Stack::vertical()
            .gap(6.0)
            .alignment(Alignment::Stretch)
            .with_child(ctx.text(title))
            .with_child(ctx.muted(detail)),
    )
    .padding(Insets::all(14.0))
    .fill()
}

/// A workspace whose document tabs are created by its panel builder and
/// dropped on close, beside a console that close only hides.
fn dock_runtime_panels() -> impl Widget + 'static {
    const CONSOLE: DockPanelId = DockPanelId::new(1);
    const FIRST_DOCUMENT: u64 = 100;

    let document_options = |number: u64| {
        DockPanelOptions::new(format!("untitled-{number}"))
            .icon(IconGlyph::FileText)
            .closable(true)
    };
    let first = DockPanelId::new(FIRST_DOCUMENT);
    let state = DockWorkspaceState::new(DockWorkspaceSnapshot::new(DockNode::split(
        Axis::Horizontal,
        0.64,
        DockNode::tabs([first], first),
        DockNode::tabs([CONSOLE], CONSOLE),
    )))
    .expect("the story layout is valid");
    let workspace = DockWorkspace::new(state.clone())
        .name("Story runtime dock workspace")
        .with_panel(
            first,
            document_options(1),
            dock_body("untitled-1", "Closing a document removes it."),
        )
        .with_panel(
            CONSOLE,
            DockPanelOptions::new("Console").closable(true),
            dock_body("Console", "Closing the console only hides it."),
        )
        .panel_builder(move |panel| {
            let number = panel.get() - FIRST_DOCUMENT + 1;
            Box::new(dock_body(
                &format!("untitled-{number}"),
                "Built by the workspace's panel builder.",
            ))
        })
        .on_close_request(|panel| {
            if panel == CONSOLE {
                DockCloseAction::Hide
            } else {
                DockCloseAction::Remove
            }
        });

    let new_document = {
        let state = state.clone();
        let mut next = FIRST_DOCUMENT + 1;
        Button::new("New document")
            .icon(IconGlyph::Add)
            .on_press(move || {
                // The center of the root joins the first tab group, which is
                // the document group while any document is open.
                let added = state.add_panel(
                    DockPanelId::new(next),
                    document_options(next - FIRST_DOCUMENT + 1),
                    DockPlacement::Root(DockZone::Center),
                );
                if added.is_ok() {
                    next += 1;
                }
            })
    };
    let show_console = Button::new("Show console")
        .appearance(ButtonAppearance::Outline)
        .on_press(move || {
            let _ = state.show(CONSOLE);
        });

    Stack::vertical()
        .gap(10.0)
        .alignment(Alignment::Start)
        .with_child(
            Stack::horizontal()
                .gap(8.0)
                .with_child(new_document)
                .with_child(show_console),
        )
        .with_child(SizedBox::new().width(720.0).height(260.0).child(workspace))
}

/// Outlines a layout sample so panes that share the stage color stay visible.
fn framed<W>(child: W) -> Surface
where
    W: Widget + 'static,
{
    Surface::window(child).border(SurfaceBorder::All).fill()
}

fn pane_layouts(ctx: &StoryCtx) -> Vec<Section> {
    let fill = |role: SurfaceRole, label: &str| {
        Surface::new(role, ctx.muted(label))
            .padding(Insets::all(10.0))
            .fill()
    };
    vec![strip(
        "",
        vec![
            (
                "Fixed pane split",
                boxed(
                    SizedBox::new().width(280.0).height(130.0).child(framed(
                        FixedPaneSplit::horizontal(
                            fill(SurfaceRole::Sidebar, "Fixed 96 px"),
                            Separator::vertical(),
                            fill(SurfaceRole::Window, "Flexible"),
                        )
                        .fixed_first(96.0)
                        .divider_extent(1.0),
                    )),
                ),
            ),
            (
                "Dock",
                boxed(
                    SizedBox::new().width(280.0).height(130.0).child(framed(
                        Dock::new(fill(SurfaceRole::Window, "Body fills the rest"))
                            .top(32.0, fill(SurfaceRole::Titlebar, "Top slot"))
                            .bottom(32.0, fill(SurfaceRole::Titlebar, "Bottom slot")),
                    )),
                ),
            ),
            (
                "Measured bottom dock",
                boxed(SizedBox::new().width(280.0).height(130.0).child(framed(
                    MeasuredBottomDock::new(
                        fill(SurfaceRole::Window, "Body"),
                        StatusBar::new().text_segment("Measured footer"),
                    ),
                ))),
            ),
            (
                "Trailing slot row",
                boxed(
                    SizedBox::new().width(280.0).height(34.0).child(
                        TrailingSlotRow::new(
                            ctx.text("Replication"),
                            StatusBadge::new("Active").tone(SemanticTone::Success),
                        )
                        .trailing_width(96.0)
                        .trailing_height(28.0)
                        .gap(10.0),
                    ),
                ),
            ),
        ],
    )]
}

fn scroll_view(ctx: &StoryCtx) -> Vec<Section> {
    let rows = |prefix: &str| {
        (1..=12).fold(
            Stack::vertical().gap(8.0).alignment(Alignment::Stretch),
            |stack, index| stack.with_child(ctx.text(format!("{prefix} {index}"))),
        )
    };
    let virtual_rows = (1..=40).fold(
        VirtualScrollView::new()
            .name("Virtual scroll sample")
            .padding(Insets::all(10.0))
            .gap(8.0),
        |view, index| view.with_child(ctx.text(format!("Virtual row {index}"))),
    );
    // Rows of uneven height that count as 20 high until the view measures
    // them, so the scroll bar settles as the list is scrolled.
    let estimated_rows = (1..=40).fold(
        VirtualScrollView::new()
            .name("Estimated scroll sample")
            .padding(Insets::all(10.0))
            .gap(8.0)
            .estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
        |view, index| {
            view.with_child(
                SizedBox::new()
                    .height(20.0 + (index % 3) as f32 * 14.0)
                    .child(ctx.text(format!("Estimated row {index}"))),
            )
        },
    );
    vec![strip(
        "",
        vec![
            (
                "Scroll view",
                boxed(
                    SizedBox::new().width(240.0).height(140.0).child(
                        Surface::field(
                            ScrollView::vertical(Padding::all(10.0, rows("Scroll item")))
                                .name("Inner scroll view"),
                        )
                        .fill(),
                    ),
                ),
            ),
            (
                "Virtual scroll view",
                boxed(
                    SizedBox::new()
                        .width(240.0)
                        .height(140.0)
                        .child(Surface::field(virtual_rows).fill()),
                ),
            ),
            (
                "Estimated item heights",
                boxed(
                    SizedBox::new()
                        .width(240.0)
                        .height(140.0)
                        .child(Surface::field(estimated_rows).fill()),
                ),
            ),
            (
                "Scroll bar colors",
                boxed(
                    SizedBox::new().width(240.0).height(140.0).child(
                        Surface::field(
                            // The thumb in the theme's accent, in every theme.
                            ScrollView::vertical(Padding::all(10.0, rows("Accent bar item")))
                                .name("Scroll view with bar colors")
                                .scroll_bar_colors_with_theme(|theme| ScrollBarColors {
                                    thumb: Some(theme.palette.accent),
                                    thumb_hover: Some(theme.palette.accent_hover),
                                    thumb_active: Some(theme.palette.accent_pressed),
                                    ..ScrollBarColors::default()
                                }),
                        )
                        .fill(),
                    ),
                ),
            ),
        ],
    )]
}
