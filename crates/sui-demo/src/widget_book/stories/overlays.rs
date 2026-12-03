use sui::prelude::*;
use sui::{PopoverAlignment, SemanticTone};

use super::super::registry::{Category, Story, StoryCtx};
use super::super::specimen::{Section, boxed, strip};
use super::sized;

pub(super) const STORIES: [Story; 6] = [
    Story {
        id: "menu",
        title: "Menu",
        api: "Menu, MenuItem",
        summary: "A list of commands with shortcuts, separators, disabled, and destructive items.",
        keywords: "commands dropdown items shortcut",
        category: Category::Overlays,
        build: menu,
    },
    Story {
        id: "context-menu",
        title: "Context menu",
        api: "ContextMenu",
        summary: "Opens on secondary click with nested submenus. Shown open in place here.",
        keywords: "right click submenu nested menu",
        category: Category::Overlays,
        build: context_menu,
    },
    Story {
        id: "tooltip",
        title: "Tooltip",
        api: "Tooltip",
        summary: "A short hint that appears while hovering a control. Shown open in place here.",
        keywords: "hint hover help",
        category: Category::Overlays,
        build: tooltip,
    },
    Story {
        id: "popover",
        title: "Popover",
        api: "Popover",
        summary: "A lightweight panel anchored to its trigger. Shown open in place here.",
        keywords: "flyout panel anchored inspector",
        category: Category::Overlays,
        build: popover,
    },
    Story {
        id: "dialog",
        title: "Dialog",
        api: "Dialog",
        summary: "A titled surface for confirmations and settings with primary and secondary actions.",
        keywords: "modal confirm settings sheet",
        category: Category::Overlays,
        build: dialog,
    },
    Story {
        id: "notification",
        title: "Notification",
        api: "NotificationHost, TransientNotification",
        summary: "Transient toasts, pinned in place here. Tone marks the kind of news; urgency only affects screen readers.",
        keywords: "toast snackbar alert message stack tone icon polite assertive",
        category: Category::Overlays,
        build: notification,
    },
];

fn command_items() -> [MenuItem; 4] {
    [
        MenuItem::new("New tab").shortcut("Ctrl+T"),
        MenuItem::new("Duplicate").shortcut("Ctrl+D"),
        MenuItem::new("Bake preview").enabled(false),
        MenuItem::new("Delete layer")
            .shortcut("Del")
            .separator_before(true)
            .destructive(true),
    ]
}

fn menu(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    vec![strip(
        theme,
        "",
        vec![
            (
                "Resting",
                boxed(sized(
                    240.0,
                    Menu::new("Command menu")
                        .items(command_items())
                        .theme(theme),
                )),
            ),
            (
                "Highlighted item",
                boxed(sized(
                    240.0,
                    Menu::new("Command menu, highlighted")
                        .items(command_items())
                        .highlighted(1)
                        .theme(theme),
                )),
            ),
        ],
    )]
}

fn context_menu(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    let target = |label: &str| {
        Surface::field(ctx.muted(label))
            .padding(Insets::all(12.0))
            .theme(theme)
    };
    let items = || {
        [
            MenuItem::new("Rename"),
            MenuItem::new("Duplicate").shortcut("Ctrl+D"),
            MenuItem::new("Move to").submenu([
                MenuItem::new("Archive"),
                MenuItem::new("Shared").submenu([
                    MenuItem::new("Team workspace"),
                    MenuItem::new("Project workspace"),
                ]),
            ]),
            MenuItem::new("Delete")
                .separator_before(true)
                .destructive(true),
        ]
    };
    vec![strip(
        theme,
        "",
        vec![
            (
                "Open",
                boxed(
                    ContextMenu::new("Layer context menu", target("Layer 08"))
                        .items(items())
                        .theme(theme)
                        .show_inline()
                        .highlighted_path([1]),
                ),
            ),
            (
                "Submenu open",
                boxed(
                    ContextMenu::new("Nested layer context menu", target("Layer 12"))
                        .items(items())
                        .theme(theme)
                        .show_inline()
                        .highlighted_path([2, 1]),
                ),
            ),
        ],
    )]
}

fn tooltip(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    let trigger = |label: &str| Button::new(label).theme(theme);
    vec![strip(
        theme,
        "",
        vec![
            (
                "Above",
                boxed(
                    Tooltip::new("Copy link to clipboard", trigger("Share"))
                        .theme(theme)
                        .show_inline(),
                ),
            ),
            (
                "Below",
                boxed(
                    Tooltip::new("Undo the last edit", trigger("Undo"))
                        .placement(TooltipPlacement::Below)
                        .theme(theme)
                        .show_inline(),
                ),
            ),
            (
                "Start aligned",
                boxed(
                    Tooltip::new("Enter sends, Shift+Enter adds a line", trigger("Send"))
                        .alignment(TooltipAlignment::Start)
                        .placement(TooltipPlacement::Below)
                        .theme(theme)
                        .show_inline(),
                ),
            ),
        ],
    )]
}

fn popover(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    let content = |title: &str, detail: &str| {
        Stack::vertical()
            .gap(6.0)
            .alignment(Alignment::Start)
            .with_child(ctx.text(title))
            .with_child(ctx.muted(detail))
    };
    vec![strip(
        theme,
        "",
        vec![
            (
                "Start aligned",
                boxed(
                    Popover::new(
                        "Layer details",
                        Button::new("Details").theme(theme),
                        content("Blend: Screen at 72%", "Mask feather: 8 px"),
                    )
                    .theme(theme)
                    .show_inline(),
                ),
            ),
            (
                "End aligned",
                boxed(
                    Popover::new(
                        "Share options",
                        Button::primary("Share").theme(theme),
                        content("Anyone with the link", "Can view and comment"),
                    )
                    .alignment(PopoverAlignment::End)
                    .theme(theme)
                    .show_inline(),
                ),
            ),
        ],
    )]
}

fn dialog(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    let settings = Stack::vertical()
        .gap(10.0)
        .alignment(Alignment::Stretch)
        .with_child(ctx.text("Autosave every 90 seconds"))
        .with_child(ctx.text("Export color profile: Display P3"));
    vec![strip(
        theme,
        "",
        vec![
            (
                "Settings",
                boxed(sized(
                    400.0,
                    Dialog::new("Project settings", settings)
                        .description("Applies to every document in this project.")
                        .secondary_action("Cancel", || {})
                        .primary_action("Apply", || {})
                        .theme(theme)
                        .show_inline(),
                )),
            ),
            (
                "Confirmation",
                boxed(sized(
                    340.0,
                    Dialog::new(
                        "Delete 3 layers?",
                        ctx.muted("Deleted layers stay in history until you close the document."),
                    )
                    .header_action(
                        IconButton::new(IconGlyph::Close, "Close dialog")
                            .appearance(ButtonAppearance::Ghost)
                            .theme(theme),
                    )
                    .secondary_action("Keep layers", || {})
                    .action(Button::danger("Delete").theme(theme))
                    .theme(theme)
                    .show_inline(),
                )),
            ),
        ],
    )]
}

fn notification(ctx: &StoryCtx) -> Vec<Section> {
    let theme = ctx.theme;
    let host = |notifications: Vec<TransientNotification>| {
        let center = NotificationCenter::new();
        for notification in notifications {
            center.push(notification);
        }
        NotificationHost::new(center)
            .theme(theme)
            .width(280.0)
            .show_inline()
    };
    let tones = [
        (SemanticTone::Accent, "New comment", IconGlyph::Chat),
        (SemanticTone::Info, "Update available", IconGlyph::Download),
        (SemanticTone::Success, "Changes saved", IconGlyph::Check),
        (
            SemanticTone::Warning,
            "Storage almost full",
            IconGlyph::Storage,
        ),
        (SemanticTone::Danger, "Export failed", IconGlyph::Alert),
    ];
    let toned = |with_icon: bool| {
        host(
            tones
                .into_iter()
                .map(|(tone, title, icon)| {
                    let notification = TransientNotification::new(title, "").tone(tone);
                    if with_icon {
                        notification.icon(icon)
                    } else {
                        notification
                    }
                })
                .collect(),
        )
    };
    vec![
        strip(
            theme,
            "",
            vec![
                (
                    "Title only",
                    boxed(host(vec![TransientNotification::new("Link copied", "")])),
                ),
                (
                    "With message",
                    boxed(host(vec![TransientNotification::new(
                        "Workspace indexed",
                        "42 files are ready for search.",
                    )])),
                ),
                (
                    "Stacked",
                    boxed(host(vec![
                        TransientNotification::new(
                            "Download complete",
                            "report.pdf is in Downloads.",
                        ),
                        TransientNotification::new("Sync resumed", "3 changes uploaded."),
                        TransientNotification::new("Draft saved", ""),
                    ])),
                ),
            ],
        ),
        strip(
            theme,
            "Tones",
            vec![
                ("Dot", boxed(toned(false))),
                ("Icon", boxed(toned(true))),
                (
                    "Icon and message",
                    boxed(host(vec![
                        TransientNotification::new("Link copied", "Anyone with the link can view.")
                            .icon(IconGlyph::Link),
                        TransientNotification::new("Changes saved", "Synced to 3 devices.")
                            .tone(SemanticTone::Success)
                            .icon(IconGlyph::Check),
                        TransientNotification::new("Export failed", "The disk is full.")
                            .tone(SemanticTone::Danger)
                            .icon(IconGlyph::Alert)
                            .urgency(NotificationUrgency::Assertive),
                    ])),
                ),
            ],
        ),
    ]
}
