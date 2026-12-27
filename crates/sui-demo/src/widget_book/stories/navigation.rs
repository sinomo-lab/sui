use sui::prelude::*;

use super::super::registry::{Category, Story, StoryCtx};
use super::super::specimen::{Section, boxed, example, grid, strip};
use super::selection::size_strip;
use super::sized;

pub(super) const STORIES: [Story; 4] = [
    Story {
        id: "tab-bar",
        title: "Tab bar",
        api: "TabBar",
        summary: "Switches between peer views; the selected tab carries an accent underline.",
        keywords: "tabs workspace switcher strip",
        category: Category::Navigation,
        build: tab_bar,
    },
    Story {
        id: "tabs",
        title: "Tabs",
        api: "Tabs",
        summary: "A tab bar that owns its panels and shows the selected one.",
        keywords: "tab panel inspector pages",
        category: Category::Navigation,
        build: tabs,
    },
    Story {
        id: "browser-tab-bar",
        title: "Browser tab bar",
        api: "BrowserTabBar",
        summary: "Closable document tabs for editor and browser chrome.",
        keywords: "documents close tabs editor",
        category: Category::Navigation,
        build: browser_tab_bar,
    },
    Story {
        id: "breadcrumb",
        title: "Breadcrumb",
        api: "Breadcrumb",
        summary: "Shows the path to the current location; earlier segments navigate back.",
        keywords: "path bar location hierarchy pathbar",
        category: Category::Navigation,
        build: breadcrumb,
    },
];

fn tab_bar(ctx: &StoryCtx) -> Vec<Section> {
    let tabs = ["Canvas", "Inspector", "Export"];
    vec![
        strip(
            "Selection",
            vec![
                (
                    "First selected",
                    boxed(sized(
                        300.0,
                        TabBar::new("Workspace tabs").tabs(tabs).selected(0),
                    )),
                ),
                (
                    "Last selected",
                    boxed(sized(
                        300.0,
                        TabBar::new("Workspace tabs, export").tabs(tabs).selected(2),
                    )),
                ),
                (
                    "Disabled",
                    boxed(sized(
                        300.0,
                        TabBar::new("Workspace tabs, disabled")
                            .tabs(tabs)
                            .selected(0)
                            .enabled(false),
                    )),
                ),
            ],
        ),
        size_strip(ctx, || {
            sized(
                240.0,
                TabBar::new("Sized tabs")
                    .tabs(["Canvas", "Inspect"])
                    .selected(1),
            )
        }),
    ]
}

fn tabs(ctx: &StoryCtx) -> Vec<Section> {
    let panel = |title: &str, detail: &str| {
        Padding::all(
            4.0,
            Stack::vertical()
                .gap(6.0)
                .alignment(Alignment::Stretch)
                .with_child(ctx.text(title))
                .with_child(ctx.muted(detail)),
        )
    };
    vec![example(
        "",
        SizedBox::new().width(460.0).height(150.0).child(
            Tabs::new("Inspector tabs")
                .selected(1)
                .tab(
                    "Layout",
                    panel("Layout", "Alignment, spacing, and geometry."),
                )
                .tab(
                    "Data",
                    panel(
                        "Selection: 4 layers, 2 masks",
                        "Bound to the active document.",
                    ),
                )
                .tab("History", panel("History", "Undo groups and checkpoints.")),
        ),
    )]
}

fn browser_tab_bar(_ctx: &StoryCtx) -> Vec<Section> {
    vec![
        example(
            "",
            sized(
                560.0,
                BrowserTabBar::new("Open documents")
                    .tabs(["main.rs", "theme.rs", "widget_book.rs", "README.md"])
                    .selected(Some(1)),
            ),
        ),
        // Short names in tabs narrower than the theme's minimum.
        example(
            "Minimum tab width",
            sized(
                560.0,
                BrowserTabBar::new("Open notes")
                    .tabs(["a", "b", "c", "d"])
                    .selected(Some(0))
                    .min_tab_width(56.0),
            ),
        ),
    ]
}

fn breadcrumb(_ctx: &StoryCtx) -> Vec<Section> {
    let items = |labels: &[&str]| {
        labels
            .iter()
            .map(|label| BreadcrumbItem::new(*label))
            .collect::<Vec<_>>()
    };
    // One trail in less and less room: scrolled to its end and cut at the
    // edges, or showing whole items behind one "…" for those left out.
    let trail = |width: f32, overflow: BreadcrumbOverflow, name: String| {
        boxed(sized(
            width,
            Breadcrumb::new(name)
                .items(items(&["sinomo", "website", "assets", "images"]))
                .current(3)
                .overflow(overflow),
        ))
    };
    let overflow = [
        ("360 wide", 360.0),
        ("260 wide", 260.0),
        ("170 wide", 170.0),
        ("110 wide", 110.0),
    ]
    .into_iter()
    .map(|(label, width)| {
        let scrolling = format!("Scrolling folder path, {label}");
        let collapsing = format!("Collapsing folder path, {label}");
        (
            label,
            vec![
                trail(width, BreadcrumbOverflow::Scroll, scrolling),
                trail(width, BreadcrumbOverflow::CollapseStart, collapsing),
            ],
        )
    })
    .collect();
    vec![
        strip(
            "",
            vec![
                (
                    "Short",
                    boxed(
                        Breadcrumb::new("Project path")
                            .items(items(&["Workspace", "Starfall"]))
                            .current(1),
                    ),
                ),
                (
                    "Deep",
                    boxed(
                        Breadcrumb::new("Material path")
                            .items(items(&[
                                "Workspace",
                                "Projects",
                                "Starfall",
                                "Materials",
                                "Glass",
                            ]))
                            .current(4),
                    ),
                ),
                (
                    "Path bar",
                    boxed(
                        Breadcrumb::new("Asset path bar")
                            .items(items(&["Assets", "Textures", "hero.png"]))
                            .current(2),
                    ),
                ),
            ],
        ),
        grid("Overflow", &["Scroll", "Collapse start"], overflow),
    ]
}
