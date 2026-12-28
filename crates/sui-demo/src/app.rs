use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use crate::hdr_theme_mode::set_hdr_theme_mode;
use crate::hdr_validation::build_hdr_validation_surface;
use crate::live_performance::LivePerformanceRoot;
use crate::settings::{
    RenderOptions, SETTINGS_TITLE, SettingsHost, default_render_options, settings_view,
};
use crate::text_editor::build_text_editor_surface;
use crate::text_rendering::build_text_rendering_page;
use crate::text_shaping::build_text_shaping_surface;
#[cfg(test)]
use crate::widget_book::build_widget_book_gallery;
use crate::widget_book::{build_widget_book_gallery_with_theme, register_widget_book_images};
#[cfg(test)]
use sui::PointerEventKind;
use sui::{
    Application, HdrThemeMode, InvalidationKind, InvalidationRequest, InvalidationTarget, KeyState,
    PointerButton, SemanticsAction, SemanticsNode, SemanticsRole, SemanticsValue, Vector,
    WidgetPodMutVisitor, WidgetPodVisitor, WindowRenderOptions, default_sui_logo_image,
    paint_text_line, prelude::*,
};

#[cfg(test)]
use crate::animation_demo::{
    ADD_THREE_LABEL, ANIMATION_DEMO_SCROLL_NAME, CHOREOGRAPHY_SECTION_NAME, CURVES_SECTION_NAME,
    DETAILS_TOGGLE_LABEL, FLING_PAD_NAME, FRAME_PACING_NAME, INTERRUPTION_COMPARISON_NAME,
    INTERRUPTION_SECTION_NAME, KEYED_LIST_NAME, LAYER_STAGE_NAME, MOTION_STATUS_NAME,
    REPAINT_STAGE_NAME, SHUFFLE_LABEL, STAGGER_NAME, STUDIO_EDITOR_NAME, STUDIO_PAUSE_LABEL,
    STUDIO_PLAY_LABEL, STUDIO_SECTION_NAME, UNDER_THE_HOOD_SECTION_NAME,
    WIDGET_MOTION_SECTION_NAME,
};
use crate::animation_demo::{ANIMATION_DEMO_TAB_LABEL, build_animation_demo};
use crate::command_demo::{self, COMMAND_DEMO_TAB_LABEL, CommandDemoState, build_command_demo};
#[cfg(test)]
use crate::command_demo::{COMMAND_DEMO_SCROLL_NAME, SEND_LABEL};
use crate::crt_monitor::build_monitor;
#[cfg(test)]
use crate::drag_drop_demo::DRAG_DROP_DEMO_SCROLL_NAME;
use crate::drag_drop_demo::{DRAG_DROP_TAB_LABEL, build_drag_drop_demo};
use crate::editorial_demo::{EDITORIAL_TAB_LABEL, build_editorial_demo};
#[cfg(test)]
use crate::layout_demo::LAYOUT_DEMO_SCROLL_NAME;
use crate::layout_demo::{LAYOUT_TAB_LABEL, build_layout_demo};
use crate::markdown_demo::build_markdown_render_demo;
#[cfg(test)]
use crate::markdown_demo::{
    MARKDOWN_RENDER_COOLDOWN_SECONDS, MARKDOWN_RENDER_DEMO_NAME, MARKDOWN_RENDER_SCROLL_NAME,
    MARKDOWN_SOURCE_EDITOR_NAME,
};
#[cfg(all(feature = "nodes", test))]
use crate::nodes_demo::{
    NODES_ADD_NODE_BUTTON, NODES_DEMO_NAME, NODES_INSPECTOR_NAME, NODES_LOG_NAME,
    NODES_MAIN_GRAPH_NAME, NODES_MINIMAP_NAME,
};
#[cfg(feature = "nodes")]
use crate::nodes_demo::{NODES_TAB_LABEL, build_nodes_demo};
use crate::paint_demo::{PAINT_TAB_LABEL, build_paint_demo};
use crate::shrinkwrap_demo::{SHRINKWRAP_TAB_LABEL, build_shrinkwrap_demo};
#[cfg(test)]
use crate::theme_editor::{
    THEME_EDITOR_CONTROLS_SCROLL_NAME, THEME_EDITOR_PREVIEW_SCROLL_NAME, THEME_SPACING_NAME,
};
use crate::theme_editor::{THEME_EDITOR_TAB_LABEL, build_theme_editor_demo};
#[cfg(test)]
use crate::vector_demo::{
    VECTOR_DOCUMENT_WIDTH, VECTOR_FILL_RULE_NAME, VECTOR_MIN_OBJECT_SIZE, VECTOR_OPACITY_NAME,
    VECTOR_ROTATION_NAME, VECTOR_STROKE_WIDTH_NAME, VECTOR_WIDTH_NAME,
};
use crate::vector_demo::{VECTOR_EDITOR_TAB_LABEL, build_vector_editor_demo};

const WINDOW_TITLE: &str = "SUI Demo";
const WINDOW_DESCRIPTION: &str =
    "Browser-style development workspace for the widget book and focused performance demos.";
#[cfg(any(target_arch = "wasm32", test))]
// Keep these tiny subsets in the module for fast built-in samples and as a
// fallback when the browser cannot fetch the complete fonts copied by Trunk.
const DEV_WEB_FALLBACK_FONTS: &[(&str, &[u8])] = &[
    (
        "Noto Sans CJK SC",
        include_bytes!("../assets/NotoSansCJKsc-DemoSubset.otf"),
    ),
    (
        "Noto Color Emoji",
        include_bytes!("../assets/NotoColorEmoji-DemoSubset.ttf"),
    ),
];
const WIDGET_BOOK_TAB_LABEL: &str = "Widget book";
const TEXT_RENDERING_TAB_LABEL: &str = "Text rendering";
const TEXT_SHAPING_TAB_LABEL: &str = "Scripts and shaping";
const TEXT_EDITOR_TAB_LABEL: &str = "Text editor";
const MARKDOWN_RENDER_TAB_LABEL: &str = "Rich documents";
const CRT_TAB_LABEL: &str = "CRT monitor";
const HDR_VALIDATION_TAB_LABEL: &str = "HDR validation";
const DEV_SHELL_TOOLBAR_HEIGHT: f32 = 44.0;
const DEV_SHELL_LOGO_BUTTON_SIZE: f32 = 32.0;
pub(crate) const DEV_SHELL_LOGO_IMAGE_HANDLE: ImageHandle = ImageHandle::new(0x5355_4900_0000_0001);
const DEV_SHELL_LOGO_IMAGE_SIZE: u32 = 128;
const DEV_SHELL_TAB_HEIGHT: f32 = 32.0;
const DEV_SHELL_TAB_GAP: f32 = 6.0;
const DEV_SHELL_TAB_VIEWPORT_PADDING: f32 = 4.0;
const DEV_SHELL_TAB_SCROLL_BUTTON_SIZE: f32 = 30.0;
const DEV_SHELL_TAB_SCROLL_BUTTON_GAP: f32 = 4.0;
const DEV_SHELL_TAB_SCROLL_BACK_NAME: &str = "Scroll tabs left";
const DEV_SHELL_TAB_SCROLL_FORWARD_NAME: &str = "Scroll tabs right";
const DEV_SHELL_PLUS_BUTTON_SIZE: f32 = 30.0;
const DEV_SHELL_THEME_SELECT_WIDTH: f32 = 140.0;
const DEV_SHELL_THEME_SELECT_HEIGHT: f32 = 34.0;
const DEV_SHELL_PICKER_TILE_HEIGHT: f32 = 124.0;
const DEV_SHELL_PICKER_TILE_GAP: f32 = 16.0;
const DEV_SHELL_PICKER_CARD_FOCUS_INSET: f32 = 4.0;
const DEV_SHELL_PICKER_SCROLL_NAME: &str = "Demo picker";
#[cfg(test)]
const DEV_SHELL_PICKER_SCROLL_BAR_NAME: &str = "Demo picker vertical scroll bar";
/// Where Settings first opens, in window coordinates; it stays inside the
/// content area below the toolbar.
const DEV_SHELL_DEFAULT_SETTINGS_BOUNDS: Rect = Rect::new(420.0, 72.0, 460.0, 620.0);
const DEV_SHELL_MIN_SETTINGS_SIZE: Size = Size::new(340.0, 260.0);
pub(crate) const DEV_SHELL_THEME_SELECT_NAME: &str = "Theme";
const DEV_SHELL_PICKER_TITLE: &str = "SUI Demo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(not(target_arch = "wasm32"))]
pub enum DesktopAutomationMode {
    WidgetBookScroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DemoTextRole {
    Metadata,
    Supporting,
    Body,
    CardTitle,
    Emphasis,
    SectionTitle,
    PageTitle,
}

impl DemoTextRole {
    pub(crate) fn token(self, theme: DefaultTheme) -> ThemeTextToken {
        match self {
            Self::Metadata => theme.text.xs,
            Self::Supporting => theme.text.sm,
            Self::Body | Self::CardTitle => theme.text.base,
            Self::Emphasis => theme.text.lg,
            Self::SectionTitle => theme.text.xl,
            Self::PageTitle => theme.text._3xl,
        }
    }

    pub(crate) fn weight(self, theme: DefaultTheme) -> FontWeight {
        let weight = match self {
            Self::PageTitle | Self::SectionTitle => theme.font_weights.semibold,
            Self::Emphasis | Self::CardTitle => theme.font_weights.medium,
            Self::Body | Self::Supporting | Self::Metadata => theme.font_weights.normal,
        };
        FontWeight::new(weight)
    }
}

pub(crate) fn dev_text_style(
    theme: DefaultTheme,
    token: ThemeTextToken,
    color: Color,
) -> TextStyle {
    TextStyle {
        font_size: token.size,
        line_height: token.line_height,
        color,
        ..theme.body_text_style()
    }
}

pub(crate) fn demo_text_style(theme: DefaultTheme, role: DemoTextRole, color: Color) -> TextStyle {
    let mut style = dev_text_style(theme, role.token(theme), color);
    style.weight = role.weight(theme);
    style
}

pub(crate) fn demo_mono_text_style(
    theme: DefaultTheme,
    role: DemoTextRole,
    color: Color,
) -> TextStyle {
    let token = role.token(theme);
    TextStyle {
        font_size: token.size,
        line_height: token.line_height,
        weight: role.weight(theme),
        ..theme.mono_text_style(color)
    }
}

/// The text style of `role` in the color `color` picks from the theme, for
/// `Label::text_style_with_theme`: the label makes it from the theme of the
/// scope it is shown under.
pub(crate) fn demo_text_style_with_theme<F>(
    role: DemoTextRole,
    color: F,
) -> impl Fn(&DefaultTheme) -> TextStyle + 'static
where
    F: Fn(&DefaultTheme) -> Color + 'static,
{
    move |theme| demo_text_style(*theme, role, color(theme))
}

/// [`demo_text_style_with_theme`] in the theme's monospace font.
pub(crate) fn demo_mono_text_style_with_theme<F>(
    role: DemoTextRole,
    color: F,
) -> impl Fn(&DefaultTheme) -> TextStyle + 'static
where
    F: Fn(&DefaultTheme) -> Color + 'static,
{
    move |theme| demo_mono_text_style(*theme, role, color(theme))
}

/// A built-in theme offered by the dev shell's theme select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevThemeChoice {
    Light,
    Dark,
    Neutral,
    NeutralDark,
    Void,
}

impl DevThemeChoice {
    pub(crate) const ALL: [Self; 5] = [
        Self::Light,
        Self::Dark,
        Self::Neutral,
        Self::NeutralDark,
        Self::Void,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Neutral => "Neutral",
            Self::NeutralDark => "Neutral dark",
            Self::Void => "Void",
        }
    }

    pub(crate) fn theme(self) -> DefaultTheme {
        match self {
            Self::Light => DefaultTheme::default(),
            Self::Dark => DefaultTheme::dark(),
            Self::Neutral => DefaultTheme::neutral(),
            Self::NeutralDark => DefaultTheme::neutral_dark(),
            Self::Void => DefaultTheme::void(),
        }
    }
}

/// What the theme select shows while a demo supplies the app theme.
pub(crate) const DEV_THEME_CUSTOM_LABEL: &str = "Custom";

/// Lets a demo replace the whole dev shell's theme, as the theme editor's
/// "Use as app theme" action does. The theme select returns to the built-in
/// themes.
#[derive(Clone)]
pub(crate) struct DevAppTheme {
    state: DevShellState,
}

impl DevAppTheme {
    pub(crate) fn apply(&self, ctx: &mut EventCtx, theme: DefaultTheme) {
        // The window's scope follows the theme. The theme select reads its
        // choice from a closure, so the window is painted again for it to
        // show "Custom", also when the theme itself is the one in use.
        self.state.use_custom_theme(theme);
        for kind in [InvalidationKind::Paint, InvalidationKind::Semantics] {
            ctx.request(InvalidationRequest::new(
                InvalidationTarget::Window(ctx.window_id()),
                kind,
            ));
        }
    }
}

#[derive(Clone)]
struct DevShellState {
    inner: Rc<RefCell<DevShellStateInner>>,
    /// The theme of the whole window, which its [`ThemeScope`] follows.
    theme: Signal<DefaultTheme>,
    /// Settings floats over the content, as the only view of this workspace.
    settings_workspace: FloatingWorkspaceState,
    settings_view: u64,
}

struct DevShellStateInner {
    open_tabs: Vec<usize>,
    active_tab: Option<usize>,
    picker_open: bool,
    /// The built-in theme in use, or `None` while the theme comes from a
    /// demo, such as the theme editor.
    theme_choice: Option<DevThemeChoice>,
    performance_overlay_visible: bool,
}

impl DevShellState {
    fn new() -> Self {
        let settings_workspace = FloatingWorkspaceState::new();
        let settings_view = settings_workspace.add_view(
            FloatingViewConfig::new(SETTINGS_TITLE, DEV_SHELL_DEFAULT_SETTINGS_BOUNDS)
                .min_size(DEV_SHELL_MIN_SETTINGS_SIZE)
                .visible(false)
                .closable(true),
        );
        Self {
            inner: Rc::new(RefCell::new(DevShellStateInner {
                open_tabs: Vec::new(),
                active_tab: None,
                picker_open: true,
                theme_choice: Some(DevThemeChoice::Light),
                performance_overlay_visible: false,
            })),
            theme: Signal::new(DevThemeChoice::Light.theme()),
            settings_workspace,
            settings_view,
        }
    }

    fn theme_signal(&self) -> Signal<DefaultTheme> {
        self.theme.clone()
    }

    fn performance_overlay_reader(&self) -> Rc<dyn Fn() -> bool> {
        let state = self.clone();
        Rc::new(move || state.performance_overlay_visible())
    }

    fn theme_choice(&self) -> Option<DevThemeChoice> {
        self.inner.borrow().theme_choice
    }

    fn choose_theme(&self, choice: DevThemeChoice) {
        self.inner.borrow_mut().theme_choice = Some(choice);
        self.theme.set(choice.theme());
    }

    /// Replaces the built-in theme until the theme select is next used.
    fn use_custom_theme(&self, theme: DefaultTheme) {
        self.inner.borrow_mut().theme_choice = None;
        self.theme.set(theme);
    }

    fn performance_overlay_visible(&self) -> bool {
        self.inner.borrow().performance_overlay_visible
    }

    fn set_performance_overlay_visible(&self, visible: bool) {
        self.inner.borrow_mut().performance_overlay_visible = visible;
    }

    fn open_tabs(&self) -> Vec<usize> {
        self.inner.borrow().open_tabs.clone()
    }

    fn active_tab(&self) -> Option<usize> {
        let inner = self.inner.borrow();
        inner
            .active_tab
            .filter(|index| inner.open_tabs.contains(index))
    }

    fn picker_visible(&self) -> bool {
        let inner = self.inner.borrow();
        inner.open_tabs.is_empty() || inner.picker_open || inner.active_tab.is_none()
    }

    fn open_demo(&self, index: usize) {
        let mut inner = self.inner.borrow_mut();
        if !inner.open_tabs.contains(&index) {
            inner.open_tabs.push(index);
        }
        inner.active_tab = Some(index);
        inner.picker_open = false;
    }

    fn select_tab(&self, index: usize) {
        let mut inner = self.inner.borrow_mut();
        if inner.open_tabs.contains(&index) {
            inner.active_tab = Some(index);
            inner.picker_open = false;
        }
    }

    fn close_tab(&self, index: usize) {
        let mut inner = self.inner.borrow_mut();
        let Some(position) = inner.open_tabs.iter().position(|tab| *tab == index) else {
            return;
        };
        inner.open_tabs.remove(position);
        if inner.active_tab == Some(index) {
            inner.active_tab = inner
                .open_tabs
                .get(position.min(inner.open_tabs.len().saturating_sub(1)))
                .copied();
            inner.picker_open = inner.active_tab.is_none();
        }
        if inner.open_tabs.is_empty() {
            inner.active_tab = None;
            inner.picker_open = true;
        }
    }

    fn show_picker(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.active_tab = None;
        inner.picker_open = true;
    }

    fn show_settings(&self) {
        self.settings_workspace
            .set_view_visible(self.settings_view, true);
        self.settings_workspace.bring_to_front(self.settings_view);
    }

    fn settings_visible(&self) -> bool {
        self.settings_workspace
            .snapshot(self.settings_view)
            .is_some_and(|view| view.visible)
    }
}

struct DevDemo {
    title: &'static str,
    description: &'static str,
    icon: IconGlyph,
    accent: DecorativeHue,
    child: Option<WidgetPod>,
    build_child: Option<Box<dyn FnOnce() -> WidgetPod>>,
}

impl DevDemo {
    fn lazy<W, F>(
        title: &'static str,
        description: &'static str,
        icon: IconGlyph,
        accent: DecorativeHue,
        build_child: F,
    ) -> Self
    where
        W: Widget + 'static,
        F: FnOnce() -> W + 'static,
    {
        Self {
            title,
            description,
            icon,
            accent,
            child: None,
            build_child: Some(Box::new(move || WidgetPod::new(build_child()))),
        }
    }

    fn ensure_child(&mut self) -> &mut WidgetPod {
        if self.child.is_none() {
            let build_child = self
                .build_child
                .take()
                .expect("unbuilt dev demo should retain its widget factory");
            self.child = Some(build_child());
        }
        self.child
            .as_mut()
            .expect("dev demo child should exist after construction")
    }
}

struct DevBrowserShell {
    state: DevShellState,
    command_demo_state: CommandDemoState,
    demos: Vec<DevDemo>,
    picker: SingleChild,
    tab_bar: SingleChild,
    tab_scroll_state: ScrollState,
    tab_scroll_to_end: Rc<Cell<bool>>,
    tab_scroll_back: SingleChild,
    tab_scroll_forward: SingleChild,
    main_menu: SingleChild,
    plus_button: SingleChild,
    theme_select: SingleChild,
    /// A transparent floating workspace over the content, holding Settings.
    settings: SingleChild,
    content_bounds: Rect,
}

impl DevBrowserShell {
    fn new(render_options: WindowRenderOptions) -> Self {
        Self::with_initial_demo(render_options, None)
    }

    fn with_initial_demo(render_options: WindowRenderOptions, initial_demo: Option<&str>) -> Self {
        set_hdr_theme_mode(HdrThemeMode::Disabled);
        // The toolkit ships no icon art; the demo draws its icons from Tabler.
        sui_tabler::install();
        let state = DevShellState::new();
        let tab_scroll_state = ScrollState::new();
        let tab_scroll_to_end = Rc::new(Cell::new(false));
        let command_demo_state = CommandDemoState::new();
        // Settings and the HDR validation page edit the same options.
        let options = RenderOptions::shared(render_options);
        let demos = build_dev_demo_entries(
            command_demo_state.clone(),
            DevAppTheme {
                state: state.clone(),
            },
            options.clone(),
        );
        if let Some(index) =
            initial_demo.and_then(|title| demos.iter().position(|demo| demo.title == title))
        {
            state.open_demo(index);
        }
        let demo_titles = demos.iter().map(|demo| demo.title).collect::<Vec<_>>();
        let settings = Self::settings_workspace(
            &state,
            options,
            demos
                .iter()
                .position(|demo| demo.title == HDR_VALIDATION_TAB_LABEL),
            Rc::clone(&tab_scroll_to_end),
        );

        let mut demo_buttons = WidgetChildren::with_capacity(demos.len());
        for (index, demo) in demos.iter().enumerate() {
            let open_state = state.clone();
            let scroll_to_end = Rc::clone(&tab_scroll_to_end);
            demo_buttons.push(
                ActionCard::new(demo.title, demo.description)
                    .icon(demo.icon)
                    .decorative(demo.accent)
                    .min_width(260.0)
                    .min_height(DEV_SHELL_PICKER_TILE_HEIGHT)
                    .on_press_with_ctx(move |ctx| {
                        ctx.clear_focus();
                        let newly_opened = !open_state.open_tabs().contains(&index);
                        open_state.open_demo(index);
                        if newly_opened {
                            scroll_to_end.set(true);
                        }
                        request_window_refresh(ctx, true);
                    }),
            );
        }
        let picker = ScrollView::vertical(Padding::all(
            DEV_SHELL_PICKER_CARD_FOCUS_INSET,
            DevDemoPickerGrid::new(demo_buttons),
        ))
        .name(DEV_SHELL_PICKER_SCROLL_NAME);

        let tab_titles = demo_titles.clone();
        let tab_tabs_state = state.clone();
        let tab_bar = BrowserTabBar::new("Open demos")
            .tabs_when(move || {
                tab_tabs_state
                    .open_tabs()
                    .into_iter()
                    .filter_map(|index| tab_titles.get(index).map(|title| (*title).to_string()))
                    .collect()
            })
            .selected_when({
                let selected_state = state.clone();
                move || {
                    let tabs = selected_state.open_tabs();
                    selected_state
                        .active_tab()
                        .and_then(|active| tabs.iter().position(|index| *index == active))
                }
            })
            .on_change_with_ctx({
                let select_state = state.clone();
                move |ctx, tab_index, _| {
                    if let Some(demo_index) = select_state.open_tabs().get(tab_index).copied() {
                        select_state.select_tab(demo_index);
                        request_window_refresh(ctx, true);
                    }
                }
            })
            .on_close_with_ctx({
                let close_state = state.clone();
                move |ctx, tab_index, _| {
                    if let Some(demo_index) = close_state.open_tabs().get(tab_index).copied() {
                        close_state.close_tab(demo_index);
                        request_window_refresh(ctx, true);
                    }
                }
            });
        let tab_bar = ScrollView::horizontal(Padding::all(DEV_SHELL_TAB_VIEWPORT_PADDING, tab_bar))
            .name("Open demo tabs viewport")
            .state(tab_scroll_state.clone())
            .overlay_scroll_bars(false);

        let scroll_back_state = tab_scroll_state.clone();
        let tab_scroll_back =
            IconButton::new(IconGlyph::ChevronLeft, DEV_SHELL_TAB_SCROLL_BACK_NAME)
                .appearance(ButtonAppearance::Ghost)
                .size(DEV_SHELL_TAB_SCROLL_BUTTON_SIZE)
                .icon_size(16.0)
                .on_press_with_ctx(move |ctx| {
                    scroll_dev_tab_strip(&scroll_back_state, -1.0, ctx);
                });

        let scroll_forward_state = tab_scroll_state.clone();
        let tab_scroll_forward =
            IconButton::new(IconGlyph::ChevronRight, DEV_SHELL_TAB_SCROLL_FORWARD_NAME)
                .appearance(ButtonAppearance::Ghost)
                .size(DEV_SHELL_TAB_SCROLL_BUTTON_SIZE)
                .icon_size(16.0)
                .on_press_with_ctx(move |ctx| {
                    scroll_dev_tab_strip(&scroll_forward_state, 1.0, ctx);
                });

        let picker_state = state.clone();
        let plus_button = IconButton::new(IconGlyph::Add, "Open demo")
            .size(DEV_SHELL_PLUS_BUTTON_SIZE)
            .icon_size(16.0)
            .on_press_with_ctx(move |ctx| {
                picker_state.show_picker();
                request_window_refresh(ctx, true);
            });

        let menu_state = state.clone();
        let main_menu = ContextMenu::new("SUI menu", SuiLogoButton::new())
            .activation_button(PointerButton::Primary)
            .item(MenuItem::new("Settings"))
            .on_activate_with_ctx(move |ctx, _, _| {
                menu_state.show_settings();
                ctx.clear_focus();
                request_window_refresh(ctx, true);
            });

        Self {
            state: state.clone(),
            command_demo_state,
            demos,
            picker: SingleChild::new(picker),
            tab_bar: SingleChild::new(tab_bar),
            tab_scroll_state,
            tab_scroll_to_end,
            tab_scroll_back: SingleChild::new(tab_scroll_back),
            tab_scroll_forward: SingleChild::new(tab_scroll_forward),
            main_menu: SingleChild::new(main_menu),
            plus_button: SingleChild::new(plus_button),
            theme_select: SingleChild::new(Self::theme_select(&state)),
            settings: SingleChild::new(settings),
            content_bounds: Rect::ZERO,
        }
    }

    /// The toolbar's theme dropdown: every built-in theme, with the current
    /// one selected. It shows "Custom" while a demo supplies the theme.
    fn theme_select(state: &DevShellState) -> Select {
        let selected_state = state.clone();
        let change_state = state.clone();
        Select::new(DEV_SHELL_THEME_SELECT_NAME)
            .options(DevThemeChoice::ALL.iter().map(|choice| choice.label()))
            .placeholder(DEV_THEME_CUSTOM_LABEL)
            .selected_when(move || {
                let current = selected_state.theme_choice()?;
                DevThemeChoice::ALL
                    .iter()
                    .position(|choice| *choice == current)
            })
            .on_change(move |index, _| {
                if let Some(choice) = DevThemeChoice::ALL.get(index) {
                    // The window's scope follows the signal, and with it
                    // everything the window shows.
                    change_state.choose_theme(*choice);
                }
            })
    }

    /// Settings, floating over the content. It opens the HDR validation
    /// page, the demo at `hdr_validation`, as a tab.
    fn settings_workspace(
        state: &DevShellState,
        options: RenderOptions,
        hdr_validation: Option<usize>,
        tab_scroll_to_end: Rc<Cell<bool>>,
    ) -> FloatingWorkspace {
        let overlay_state = state.clone();
        let show_overlay_state = state.clone();
        let open_state = state.clone();
        let host = SettingsHost {
            performance_overlay_visible: Rc::new(move || {
                overlay_state.performance_overlay_visible()
            }),
            show_performance_overlay: Rc::new(move |visible| {
                show_overlay_state.set_performance_overlay_visible(visible);
            }),
            open_hdr_validation: Rc::new(move |ctx| {
                let Some(index) = hdr_validation else {
                    return;
                };
                if !open_state.open_tabs().contains(&index) {
                    tab_scroll_to_end.set(true);
                }
                open_state.open_demo(index);
                request_window_refresh(ctx, true);
            }),
        };
        FloatingWorkspace::new(state.settings_workspace.clone())
            .transparent(true)
            .with_registered_view(state.settings_view, settings_view(options, host))
    }

    fn performance_overlay_reader(&self) -> Rc<dyn Fn() -> bool> {
        self.state.performance_overlay_reader()
    }

    /// The shell under the scope that gives the whole window its theme: the
    /// toolbar, the open demo, Settings and every popup take it from there.
    fn into_root(self) -> ThemeScope {
        ThemeScope::new(self.state.theme_signal(), self)
    }

    fn command_demo_state(&self) -> CommandDemoState {
        self.command_demo_state.clone()
    }

    fn root_size_for_constraints(constraints: Constraints) -> Size {
        constraints.clamp(Size::new(
            if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                1280.0
            },
            if constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                820.0
            },
        ))
    }

    fn toolbar_rect(bounds: Rect) -> Rect {
        Rect::new(
            bounds.x(),
            bounds.y(),
            bounds.width(),
            DEV_SHELL_TOOLBAR_HEIGHT,
        )
    }

    fn logo_rect(bounds: Rect) -> Rect {
        Rect::new(
            bounds.x() + 8.0,
            bounds.y() + ((DEV_SHELL_TOOLBAR_HEIGHT - DEV_SHELL_LOGO_BUTTON_SIZE) * 0.5),
            DEV_SHELL_LOGO_BUTTON_SIZE,
            DEV_SHELL_LOGO_BUTTON_SIZE,
        )
    }

    fn theme_rect(bounds: Rect) -> Rect {
        Rect::new(
            bounds.max_x() - DEV_SHELL_THEME_SELECT_WIDTH - 12.0,
            bounds.y() + ((DEV_SHELL_TOOLBAR_HEIGHT - DEV_SHELL_THEME_SELECT_HEIGHT) * 0.5),
            DEV_SHELL_THEME_SELECT_WIDTH,
            DEV_SHELL_THEME_SELECT_HEIGHT,
        )
    }

    fn tab_zone_rect(bounds: Rect) -> Rect {
        let left = bounds.x() + 50.0;
        let right = Self::theme_rect(bounds).x() - 10.0;
        Rect::new(
            left,
            bounds.y() + 2.0,
            (right - left).max(0.0),
            DEV_SHELL_TAB_HEIGHT + (DEV_SHELL_TAB_VIEWPORT_PADDING * 2.0),
        )
    }

    fn picker_grid_rect(content: Rect) -> Rect {
        let width = (content.width() - 72.0).clamp(0.0, 1180.0);
        let x = content.x() + ((content.width() - width) * 0.5);
        Rect::new(
            x,
            content.y() + 112.0,
            width,
            (content.height() - 152.0).max(0.0),
        )
    }

    fn arrange_tab_strip(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) -> Rect {
        let tab_zone = Self::tab_zone_rect(bounds);
        let max_tabs_width =
            (tab_zone.width() - DEV_SHELL_TAB_GAP - DEV_SHELL_PLUS_BUTTON_SIZE).max(0.0);
        let content_width = if self.state.open_tabs().is_empty() {
            0.0
        } else {
            self.tab_scroll_state.content_size().width
        };
        let overflowing = content_width > max_tabs_width + 0.5;

        let tabs_extent = if overflowing {
            max_tabs_width
        } else {
            content_width.min(max_tabs_width)
        };
        let button_y =
            tab_zone.y() + ((tab_zone.height() - DEV_SHELL_TAB_SCROLL_BUTTON_SIZE) * 0.5).max(0.0);

        let tabs_rect = if overflowing {
            let controls_width =
                (DEV_SHELL_TAB_SCROLL_BUTTON_SIZE * 2.0) + (DEV_SHELL_TAB_SCROLL_BUTTON_GAP * 2.0);
            let viewport_width = (tabs_extent - controls_width).max(0.0);
            let back_rect = Rect::new(
                tab_zone.x(),
                button_y,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
            );
            let viewport = Rect::new(
                back_rect.max_x() + DEV_SHELL_TAB_SCROLL_BUTTON_GAP,
                tab_zone.y(),
                viewport_width,
                tab_zone.height(),
            );
            let forward_rect = Rect::new(
                viewport.max_x() + DEV_SHELL_TAB_SCROLL_BUTTON_GAP,
                button_y,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
            );
            self.tab_scroll_back.arrange(ctx, back_rect);
            self.tab_scroll_forward.arrange(ctx, forward_rect);
            viewport
        } else {
            self.tab_scroll_back.arrange(ctx, Rect::ZERO);
            self.tab_scroll_forward.arrange(ctx, Rect::ZERO);
            Rect::new(tab_zone.x(), tab_zone.y(), tabs_extent, tab_zone.height())
        };
        self.tab_bar.arrange(ctx, tabs_rect);
        if self.tab_scroll_to_end.replace(false) {
            let max_offset = self.tab_scroll_state.max_offset();
            if self
                .tab_scroll_state
                .set_offset(Vector::new(max_offset.x, 0.0))
            {
                self.tab_bar.arrange(ctx, tabs_rect);
            }
        }

        let plus_x = (tab_zone.x() + tabs_extent + DEV_SHELL_TAB_GAP)
            .min(tab_zone.max_x() - DEV_SHELL_PLUS_BUTTON_SIZE)
            .max(tab_zone.x());

        Rect::new(
            plus_x,
            tab_zone.y() + ((tab_zone.height() - DEV_SHELL_PLUS_BUTTON_SIZE) * 0.5),
            DEV_SHELL_PLUS_BUTTON_SIZE,
            DEV_SHELL_PLUS_BUTTON_SIZE,
        )
    }

    fn tabs_overflow(&self) -> bool {
        self.tab_scroll_state.max_offset().x > 0.5
    }

    fn paint_toolbar(&self, ctx: &mut PaintCtx, theme: &DefaultTheme) {
        let bounds = ctx.bounds();
        let toolbar = Self::toolbar_rect(bounds);
        let palette = theme.palette;
        ctx.fill_rect(toolbar, theme.surfaces.window_subtle);
        ctx.fill_rect(
            Rect::new(toolbar.x(), toolbar.max_y() - 1.0, toolbar.width(), 1.0),
            palette.border,
        );
    }

    fn paint_picker(&self, ctx: &mut PaintCtx, theme: &DefaultTheme) {
        let content = self.content_bounds;
        let palette = theme.palette;
        ctx.fill_rect(content, palette.surface);
        let header = Rect::new(content.x(), content.y(), content.width(), 96.0);
        ctx.fill_rect(header, palette.surface_hover.with_alpha(0.45));
        let title_style = demo_text_style(*theme, DemoTextRole::PageTitle, palette.text);
        paint_text_line(
            ctx,
            Rect::new(
                content.x() + 40.0,
                content.y() + 24.0,
                content.width() - 80.0,
                32.0,
            ),
            DEV_SHELL_PICKER_TITLE,
            &title_style,
            TextAlign::Start,
        );
        let subtitle_style = demo_text_style(*theme, DemoTextRole::Supporting, palette.text_muted);
        paint_text_line(
            ctx,
            Rect::new(
                content.x() + 40.0,
                content.y() + 56.0,
                content.width() - 80.0,
                20.0,
            ),
            "Renderer, text, color, editor, and widget surfaces.",
            &subtitle_style,
            TextAlign::Start,
        );
    }
}

struct DevDemoPickerGrid {
    children: WidgetChildren,
}

impl DevDemoPickerGrid {
    fn new(children: WidgetChildren) -> Self {
        Self { children }
    }

    fn columns_for_width(width: f32) -> usize {
        if width >= 960.0 {
            3
        } else if width >= 620.0 {
            2
        } else {
            1
        }
    }

    fn column_width(width: f32, columns: usize) -> f32 {
        if columns == 0 {
            return 0.0;
        }
        ((width - (DEV_SHELL_PICKER_TILE_GAP * (columns.saturating_sub(1) as f32))).max(0.0)
            / columns as f32)
            .max(0.0)
    }

    fn content_height(child_count: usize, columns: usize) -> f32 {
        if child_count == 0 {
            return 0.0;
        }
        let rows = child_count.div_ceil(columns) as f32;
        (rows * DEV_SHELL_PICKER_TILE_HEIGHT) + ((rows - 1.0).max(0.0) * DEV_SHELL_PICKER_TILE_GAP)
    }
}

impl Widget for DevDemoPickerGrid {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let width = if constraints.max.width.is_finite() {
            constraints.max.width
        } else {
            constraints.min.width.max(1120.0)
        };
        let columns = Self::columns_for_width(width);
        let column_width = Self::column_width(width, columns);
        let child_constraints =
            Constraints::tight(Size::new(column_width, DEV_SHELL_PICKER_TILE_HEIGHT));
        for index in 0..self.children.len() {
            self.children.measure_child(index, ctx, child_constraints);
        }
        constraints.clamp(Size::new(
            width,
            Self::content_height(self.children.len(), columns),
        ))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            for index in 0..self.children.len() {
                self.children.arrange_child(index, ctx, Rect::ZERO);
            }
            return;
        }

        let columns = Self::columns_for_width(bounds.width());
        let column_width = Self::column_width(bounds.width(), columns);
        for index in 0..self.children.len() {
            let column = index % columns;
            let row = index / columns;
            let rect = Rect::new(
                bounds.x() + column as f32 * (column_width + DEV_SHELL_PICKER_TILE_GAP),
                bounds.y()
                    + row as f32 * (DEV_SHELL_PICKER_TILE_HEIGHT + DEV_SHELL_PICKER_TILE_GAP),
                column_width,
                DEV_SHELL_PICKER_TILE_HEIGHT,
            );
            self.children.arrange_child(index, ctx, rect);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.children.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.children.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.children.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.children.visit_children_mut(visitor);
    }
}

impl Widget for DevBrowserShell {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if ctx.phase() != sui::EventPhase::Target {
            return;
        }

        match event {
            Event::Keyboard(key) if key.state == KeyState::Pressed && ctx.is_focused() => {
                match key.key.as_str() {
                    "+" | "N" => self.state.show_picker(),
                    _ => return,
                }
                request_window_refresh(ctx, true);
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let root_size = Self::root_size_for_constraints(constraints);
        let content_size = Size::new(
            root_size.width,
            (root_size.height - DEV_SHELL_TOOLBAR_HEIGHT).max(0.0),
        );
        let content_constraints = Constraints::tight(content_size);

        let tab_zone = Self::tab_zone_rect(Rect::new(0.0, 0.0, root_size.width, root_size.height));
        self.tab_bar.measure(
            ctx,
            Constraints::new(
                Size::ZERO,
                Size::new(
                    (tab_zone.width() - DEV_SHELL_TAB_GAP - DEV_SHELL_PLUS_BUTTON_SIZE).max(0.0),
                    tab_zone.height(),
                ),
            ),
        );
        self.tab_scroll_back.measure(
            ctx,
            Constraints::tight(Size::new(
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
            )),
        );
        self.tab_scroll_forward.measure(
            ctx,
            Constraints::tight(Size::new(
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
                DEV_SHELL_TAB_SCROLL_BUTTON_SIZE,
            )),
        );

        self.main_menu.measure(ctx, constraints.loosen());
        self.plus_button.measure(
            ctx,
            Constraints::tight(Size::new(
                DEV_SHELL_PLUS_BUTTON_SIZE,
                DEV_SHELL_PLUS_BUTTON_SIZE,
            )),
        );
        self.theme_select.measure(
            ctx,
            Constraints::tight(Size::new(
                DEV_SHELL_THEME_SELECT_WIDTH,
                DEV_SHELL_THEME_SELECT_HEIGHT,
            )),
        );

        if self.state.picker_visible() {
            let content = Rect::new(
                0.0,
                DEV_SHELL_TOOLBAR_HEIGHT,
                root_size.width,
                content_size.height,
            );
            let grid = Self::picker_grid_rect(content);
            self.picker.measure(ctx, Constraints::tight(grid.size));
            // Match heading and disclosure faces while the user chooses a page.
            #[cfg(not(target_arch = "wasm32"))]
            ctx.layout()
                .prepare_emphasis(&ctx.theme().body_text_style());
        } else if let Some(active) = self.state.active_tab() {
            self.demos[active]
                .ensure_child()
                .measure(ctx, content_constraints);
        }

        if self.state.settings_visible() {
            self.settings.measure(ctx, content_constraints);
        }

        root_size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let plus_rect = self.arrange_tab_strip(ctx, bounds);
        self.plus_button.arrange(ctx, plus_rect);
        self.theme_select.arrange(ctx, Self::theme_rect(bounds));
        let menu_origin = Self::logo_rect(bounds).origin;
        let menu_size = self.main_menu.child().measured_size();
        self.main_menu.arrange(
            ctx,
            Rect::from_origin_size(
                menu_origin,
                Size::new(
                    menu_size.width.max(DEV_SHELL_LOGO_BUTTON_SIZE),
                    menu_size.height.max(DEV_SHELL_LOGO_BUTTON_SIZE),
                ),
            ),
        );

        self.content_bounds = Rect::new(
            bounds.x(),
            bounds.y() + DEV_SHELL_TOOLBAR_HEIGHT,
            bounds.width(),
            (bounds.height() - DEV_SHELL_TOOLBAR_HEIGHT).max(0.0),
        );

        if self.state.picker_visible() {
            let grid = Self::picker_grid_rect(self.content_bounds);
            self.picker.arrange(ctx, grid);
        } else {
            self.picker.arrange(ctx, Rect::ZERO);
            for (index, demo) in self.demos.iter_mut().enumerate() {
                if self.state.active_tab() == Some(index) {
                    demo.child
                        .as_mut()
                        .expect("active dev demo should be built during measurement")
                        .arrange(ctx, self.content_bounds);
                }
            }
        }

        if self.state.settings_visible() {
            self.settings.arrange(ctx, self.content_bounds);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let theme = ctx.theme();
        let palette = theme.palette;
        ctx.fill_bounds(palette.surface);

        if self.state.picker_visible() {
            self.paint_picker(ctx, &theme);
            self.picker.paint(ctx);
        } else if let Some(active) = self.state.active_tab() {
            self.demos[active]
                .child
                .as_ref()
                .expect("active dev demo should be built during measurement")
                .paint(ctx);
        }

        self.paint_toolbar(ctx, &theme);
        self.tab_bar.paint(ctx);
        if self.tabs_overflow() {
            self.tab_scroll_back.paint(ctx);
            self.tab_scroll_forward.paint(ctx);
        }
        self.plus_button.paint(ctx);
        self.theme_select.paint(ctx);
        if self.state.settings_visible() {
            self.settings.paint(ctx);
        }
        self.main_menu.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Tabs, ctx.bounds());
        node.name = Some("SUI demo browser".to_string());
        node.value = self
            .state
            .active_tab()
            .map(|index| SemanticsValue::Text(self.demos[index].title.to_string()));
        node.state.focused = ctx.is_focused();
        node.actions = vec![SemanticsAction::Focus, SemanticsAction::SetValue];
        ctx.push(node);

        self.tab_bar.semantics(ctx);
        if self.tabs_overflow() {
            self.tab_scroll_back.semantics(ctx);
            self.tab_scroll_forward.semantics(ctx);
        }
        self.plus_button.semantics(ctx);
        self.theme_select.semantics(ctx);
        if self.state.picker_visible() {
            self.picker.semantics(ctx);
        } else if let Some(active) = self.state.active_tab()
            && let Some(child) = self.demos[active].child.as_ref()
        {
            child.semantics(ctx);
        }
        if self.state.settings_visible() {
            self.settings.semantics(ctx);
        }
        self.main_menu.semantics(ctx);
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.tab_bar.visit_children(visitor);
        self.tab_scroll_back.visit_children(visitor);
        self.tab_scroll_forward.visit_children(visitor);
        if self.state.picker_visible() {
            self.picker.visit_children(visitor);
        } else if let Some(active) = self.state.active_tab()
            && let Some(child) = self.demos[active].child.as_ref()
        {
            visitor.visit(child);
        }
        self.plus_button.visit_children(visitor);
        self.theme_select.visit_children(visitor);
        if self.state.settings_visible() {
            self.settings.visit_children(visitor);
        }
        self.main_menu.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.tab_bar.visit_children_mut(visitor);
        self.tab_scroll_back.visit_children_mut(visitor);
        self.tab_scroll_forward.visit_children_mut(visitor);
        if self.state.picker_visible() {
            self.picker.visit_children_mut(visitor);
        } else if let Some(active) = self.state.active_tab()
            && let Some(child) = self.demos[active].child.as_mut()
        {
            visitor.visit(child);
        }
        self.plus_button.visit_children_mut(visitor);
        self.theme_select.visit_children_mut(visitor);
        if self.state.settings_visible() {
            self.settings.visit_children_mut(visitor);
        }
        self.main_menu.visit_children_mut(visitor);
    }
}

struct SuiLogoButton {
    image: SingleChild,
}

impl SuiLogoButton {
    fn new() -> Self {
        Self {
            image: SingleChild::new(
                Image::new(DEV_SHELL_LOGO_IMAGE_HANDLE)
                    .fit(ImageFit::Contain)
                    .size(Size::new(
                        DEV_SHELL_LOGO_BUTTON_SIZE,
                        DEV_SHELL_LOGO_BUTTON_SIZE,
                    ))
                    .show_border(false)
                    .corner_radius(0.0),
            ),
        }
    }
}

impl Widget for SuiLogoButton {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let size = constraints.clamp(Size::new(
            DEV_SHELL_LOGO_BUTTON_SIZE,
            DEV_SHELL_LOGO_BUTTON_SIZE,
        ));
        self.image.measure(ctx, Constraints::tight(size));
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.image.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.image.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Button, ctx.bounds());
        node.name = Some("SUI menu".to_string());
        node.actions = vec![SemanticsAction::Activate];
        ctx.push(node);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.image.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.image.visit_children_mut(visitor);
    }
}

fn build_dev_demo_entries(
    command_demo_state: CommandDemoState,
    app_theme: DevAppTheme,
    options: RenderOptions,
) -> Vec<DevDemo> {
    let text_options = options.clone();
    vec![
        {
            // The book has a theme switch of its own, whose "App" choice
            // follows the application's theme.
            let theme = app_theme.state.theme_signal();
            DevDemo::lazy(
                WIDGET_BOOK_TAB_LABEL,
                "Every component and its variations on one page.",
                IconGlyph::Blocks,
                DecorativeHue::Blue,
                move || build_widget_book_gallery_with_theme(theme),
            )
        },
        DevDemo::lazy(
            THEME_EDITOR_TAB_LABEL,
            "Edit a theme's colors and tokens and preview every change live.",
            IconGlyph::Palette,
            DecorativeHue::Magenta,
            move || build_theme_editor_demo(Some(app_theme.clone())),
        ),
        DevDemo::lazy(
            ANIMATION_DEMO_TAB_LABEL,
            "Curves, springs, interruption, a timeline editor, and render cost.",
            IconGlyph::Sparkles,
            DecorativeHue::Cyan,
            build_animation_demo,
        ),
        DevDemo::lazy(
            TEXT_RENDERING_TAB_LABEL,
            "Text settings and render policies, compared under a magnifier.",
            IconGlyph::Type,
            DecorativeHue::Violet,
            move || build_text_rendering_page(text_options),
        ),
        DevDemo::lazy(
            TEXT_SHAPING_TAB_LABEL,
            "Every script checked on this system, mixed directions, and line breaks.",
            IconGlyph::Languages,
            DecorativeHue::Red,
            build_text_shaping_surface,
        ),
        // The editor takes everything it draws from the window's theme
        // scope, so it is handed no theme.
        DevDemo::lazy(
            TEXT_EDITOR_TAB_LABEL,
            "Code, mixed-direction, input method, and large documents, with an inspector.",
            IconGlyph::FileCode,
            DecorativeHue::Teal,
            build_text_editor_surface,
        ),
        DevDemo::lazy(
            MARKDOWN_RENDER_TAB_LABEL,
            "Incremental Markdown, cross-block selection, code, attachments, and results.",
            IconGlyph::FileText,
            DecorativeHue::Green,
            build_markdown_render_demo,
        ),
        DevDemo::lazy(
            SHRINKWRAP_TAB_LABEL,
            "Animated container width, text wrapping, and tightly fitted chat bubbles.",
            IconGlyph::Chat,
            DecorativeHue::Blue,
            build_shrinkwrap_demo,
        ),
        DevDemo::lazy(
            EDITORIAL_TAB_LABEL,
            "Responsive columns and text flowing around moving, draggable obstacles.",
            IconGlyph::Newspaper,
            DecorativeHue::Amber,
            build_editorial_demo,
        ),
        DevDemo::lazy(
            CRT_TAB_LABEL,
            "Type on a green phosphor screen and toggle scanlines, glow, and curvature.",
            IconGlyph::Monitor,
            DecorativeHue::Green,
            // Leave room for the prompt below the demo toolbar.
            || build_monitor(17., 24.),
        ),
        DevDemo::lazy(
            HDR_VALIDATION_TAB_LABEL,
            "Headroom, highlight fitting, wide gamut, and banding, with capture.",
            IconGlyph::Sun,
            DecorativeHue::Orange,
            move || build_hdr_validation_surface(options),
        ),
        DevDemo::lazy(
            LAYOUT_TAB_LABEL,
            "Flex, grid, container queries, panes, and safe areas, in frames you can resize.",
            IconGlyph::LayoutDashboard,
            DecorativeHue::Teal,
            build_layout_demo,
        ),
        DevDemo::lazy(
            DRAG_DROP_TAB_LABEL,
            "A board of cards, assets to attach, drop zones that refuse, and a log of each drag.",
            IconGlyph::Move,
            DecorativeHue::Cyan,
            build_drag_drop_demo,
        ),
        DevDemo::lazy(
            PAINT_TAB_LABEL,
            "A pixel canvas painting workspace with editor-style panels.",
            IconGlyph::Brush,
            DecorativeHue::Magenta,
            build_paint_demo,
        ),
        DevDemo::lazy(
            VECTOR_EDITOR_TAB_LABEL,
            "Shapes and paths on an artboard, with layers and properties.",
            IconGlyph::PenTool,
            DecorativeHue::Violet,
            build_vector_editor_demo,
        ),
        #[cfg(feature = "nodes")]
        DevDemo::lazy(
            NODES_TAB_LABEL,
            "A color lab: typed ports, live values, undo, copy and paste, and menus.",
            IconGlyph::Workflow,
            DecorativeHue::Green,
            build_nodes_demo,
        ),
        DevDemo::lazy(
            COMMAND_DEMO_TAB_LABEL,
            "Routes traced live, a toolbar that leaves focus alone, and worker progress.",
            IconGlyph::Send,
            DecorativeHue::Red,
            move || build_command_demo(command_demo_state),
        ),
    ]
}

pub(crate) fn dev_demo_label_for_slug(slug: &str) -> Option<&'static str> {
    match slug {
        "widget-book" | "widgets" => Some(WIDGET_BOOK_TAB_LABEL),
        "theme-editor" | "theme-edit" | "theme-builder" | "themes" | "theme" => {
            Some(THEME_EDITOR_TAB_LABEL)
        }
        "animation" | "animations" | "animation-demo" => Some(ANIMATION_DEMO_TAB_LABEL),
        "commands" | "command-routing" | "application-commands" => Some(COMMAND_DEMO_TAB_LABEL),
        "shrinkwrap" | "shrinkwrap-chat" => Some(SHRINKWRAP_TAB_LABEL),
        "editorial" | "editorial-engine" => Some(EDITORIAL_TAB_LABEL),
        "crt" | "crt-monitor" => Some(CRT_TAB_LABEL),
        "text-rendering" | "text-comparison" | "comparison-surface" => {
            Some(TEXT_RENDERING_TAB_LABEL)
        }
        "scripts" | "shaping" | "text-shaping" | "text-validation" => Some(TEXT_SHAPING_TAB_LABEL),
        "text-editor" | "text-editing" => Some(TEXT_EDITOR_TAB_LABEL),
        "markdown" | "markdown-render" | "markdown-renderer" | "rich-document"
        | "rich-documents" => Some(MARKDOWN_RENDER_TAB_LABEL),
        "hdr-validation" | "color-validation" => Some(HDR_VALIDATION_TAB_LABEL),
        "layout" | "layouts" | "flex" => Some(LAYOUT_TAB_LABEL),
        "drag-drop" | "drag-and-drop" | "dnd" => Some(DRAG_DROP_TAB_LABEL),
        "paint" | "sui-paint" => Some(PAINT_TAB_LABEL),
        "vector-editor" | "vector" => Some(VECTOR_EDITOR_TAB_LABEL),
        #[cfg(feature = "nodes")]
        "nodes" | "node-graph" | "node-editor" | "sui-nodes" => Some(NODES_TAB_LABEL),
        _ => None,
    }
}

pub(crate) fn request_window_refresh(ctx: &mut EventCtx, include_ordering: bool) {
    ctx.request(InvalidationRequest::new(
        InvalidationTarget::Window(ctx.window_id()),
        InvalidationKind::Measure,
    ));
    if include_ordering {
        ctx.request(InvalidationRequest::new(
            InvalidationTarget::Window(ctx.window_id()),
            InvalidationKind::Ordering,
        ));
    }
    ctx.request(InvalidationRequest::new(
        InvalidationTarget::Window(ctx.window_id()),
        InvalidationKind::Paint,
    ));
    ctx.request(InvalidationRequest::new(
        InvalidationTarget::Window(ctx.window_id()),
        InvalidationKind::HitTest,
    ));
    ctx.request(InvalidationRequest::new(
        InvalidationTarget::Window(ctx.window_id()),
        InvalidationKind::Semantics,
    ));
}

fn scroll_dev_tab_strip(state: &ScrollState, direction: f32, ctx: &mut EventCtx) {
    let current = state.current_offset();
    let max_offset = state.max_offset();
    let step = (state.viewport_size().width * 0.75).max(120.0);
    let target_x = (current.x + (step * direction)).clamp(0.0, max_offset.x);
    if state.set_offset(Vector::new(target_x, 0.0)) {
        request_window_refresh(ctx, false);
    }
}

pub(crate) fn build_dev_application_with_widget_book_bounds_and_render_options(
    _widget_book_bounds: Rect,
    render_options: WindowRenderOptions,
) -> Application {
    let shell = DevBrowserShell::new(render_options);
    let performance_overlay_reader = shell.performance_overlay_reader();
    let command_demo_state = shell.command_demo_state();
    finish_dev_application_with_performance_overlay_reader(
        shell.into_root(),
        performance_overlay_reader,
        command_demo_state,
    )
    .with_window_render_options(render_options)
}

pub(crate) fn build_dev_application_with_initial_demo_and_render_options(
    initial_demo: Option<&str>,
    render_options: WindowRenderOptions,
) -> Application {
    let shell = DevBrowserShell::with_initial_demo(render_options, initial_demo);
    let performance_overlay_reader = shell.performance_overlay_reader();
    let command_demo_state = shell.command_demo_state();
    finish_dev_application_with_performance_overlay_reader(
        shell.into_root(),
        performance_overlay_reader,
        command_demo_state,
    )
    .with_window_render_options(render_options)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_dev_application_with_render_options_and_automation(
    render_options: WindowRenderOptions,
    automation: Option<DesktopAutomationMode>,
) -> Application {
    let initial_demo = automation.map(|mode| match mode {
        DesktopAutomationMode::WidgetBookScroll => WIDGET_BOOK_TAB_LABEL,
    });
    let shell = DevBrowserShell::with_initial_demo(render_options, initial_demo);
    let performance_overlay_reader = shell.performance_overlay_reader();
    let command_demo_state = shell.command_demo_state();
    finish_dev_application_with_performance_overlay_reader(
        shell.into_root(),
        performance_overlay_reader,
        command_demo_state,
    )
    .with_window_render_options(render_options)
}

#[cfg(test)]
fn finish_dev_application<W: Widget + 'static>(root: W) -> Application {
    let mut app = App::new();
    {
        let mut resources = app.resources();
        register_dev_application_resources(&mut resources);
    }

    app.window(Window::new(WINDOW_TITLE).root(LivePerformanceRoot::new(
        WINDOW_TITLE,
        WINDOW_DESCRIPTION,
        root,
    )))
    .into_application()
}

fn finish_dev_application_with_performance_overlay_reader<W: Widget + 'static>(
    root: W,
    performance_overlay_reader: Rc<dyn Fn() -> bool>,
    command_demo_state: CommandDemoState,
) -> Application {
    let mut app = App::new();
    {
        let mut resources = app.resources();
        register_dev_application_resources(&mut resources);
    }

    // The Commands page's listeners live with the application and the window.
    command_demo::install(
        app,
        Window::new(WINDOW_TITLE).root(
            LivePerformanceRoot::new(WINDOW_TITLE, WINDOW_DESCRIPTION, root)
                .performance_overlay_enabled_when(move || performance_overlay_reader()),
        ),
        &command_demo_state,
    )
    .into_application()
}

fn register_dev_application_resources(resources: &mut sui::ResourceRegistry<'_>) {
    register_widget_book_images(resources);
    crate::markdown_demo::register_rich_document_images(resources);
    #[cfg(target_arch = "wasm32")]
    register_dev_web_fallback_fonts(resources);
    resources
        .image(
            DEV_SHELL_LOGO_IMAGE_HANDLE,
            default_sui_logo_image(DEV_SHELL_LOGO_IMAGE_SIZE)
                .expect("default SUI logo SVG should rasterize for dev shell"),
        )
        .expect("dev shell logo SVG should register exactly once");
}

#[cfg(target_arch = "wasm32")]
fn register_dev_web_fallback_fonts(resources: &mut sui::ResourceRegistry<'_>) {
    for (name, font) in DEV_WEB_FALLBACK_FONTS {
        resources
            .font_bytes(font.to_vec())
            .unwrap_or_else(|error| panic!("{name} fallback font should register: {error}"));
    }
}

pub fn build_dev_application_with_widget_book_bounds(widget_book_bounds: Rect) -> Application {
    build_dev_application_with_widget_book_bounds_and_render_options(
        widget_book_bounds,
        default_render_options(),
    )
}

pub fn build_dev_application() -> Application {
    build_dev_application_with_widget_book_bounds(Rect::new(24.0, 24.0, 680.0, 760.0))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn build_dev_application_with_automation(
    automation: Option<DesktopAutomationMode>,
) -> Application {
    build_dev_application_with_render_options_and_automation(default_render_options(), automation)
}

#[cfg(test)]
mod hover_performance;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod frame_pacing;

#[cfg(test)]
mod tests {
    use super::*;
    use sui::WindowBuilder;

    use crate::paint_demo::{
        PAINT_ACTUAL_SIZE_NAME, PAINT_BLEND_MODE_NAME, PAINT_BRUSH_COLOR_NAME,
        PAINT_BRUSH_OPACITY_NAME, PAINT_BRUSH_PREVIEW_NAME, PAINT_BRUSH_SHAPE_NAME,
        PAINT_BRUSH_SIZE_NAME, PAINT_BRUSH_SIZE_PRESETS_NAME, PAINT_COLOR_EDITOR_NAME,
        PAINT_COLOR_PRESETS_NAME, PAINT_DOCUMENT_BAR_NAME, PAINT_DOCUMENT_COMMANDS_NAME,
        PAINT_DOCUMENT_HEIGHT, PAINT_DOCUMENT_NAME, PAINT_DOCUMENT_VIEW_COMMANDS_NAME,
        PAINT_DOCUMENT_WIDTH, PAINT_ERASER_PREVIEW_NAME, PAINT_FILL_BLEND_MODE_NAME,
        PAINT_FILL_OPACITY_NAME, PAINT_FIT_VIEW_NAME, PAINT_HISTORY_COMMANDS_NAME,
        PAINT_HORIZONTAL_RULER_NAME, PAINT_INITIAL_BRUSH_SIZE, PAINT_LAYER_BLEND_MODE_NAME,
        PAINT_LAYER_OPACITY_NAME, PAINT_LAYERS_NAME, PAINT_PAPER_COLOR, PAINT_PROPERTIES_NAME,
        PAINT_SCROLL_NAME, PAINT_SELECT_LAYER_ABOVE_NAME, PAINT_SELECT_LAYER_BELOW_NAME,
        PAINT_VERTICAL_RULER_NAME, PAINT_VIEW_COMMANDS_NAME, PAINT_ZOOM_IN_NAME,
        PAINT_ZOOM_OUT_NAME, PAINT_ZOOM_READOUT_NAME, build_paint_demo_with_state,
    };

    use std::{
        fs,
        path::PathBuf,
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use sui::diagnostics::{
        SceneStatisticsDetailMode, WindowPerformanceSnapshot,
        set_window_scene_statistics_detail_mode, window_performance_snapshot,
        window_scene_statistics_detail_mode,
    };
    use sui::{
        Brush, Event, KeyboardEvent, Point, PointerButton, PointerButtons, PointerEvent,
        PointerEventKind, Rect, RenderOutput, Result, Runtime, SceneCommand, ScrollDelta,
        SemanticsNode, SemanticsRole, StackOrderPolicy, ToggleState, Vector,
        WindowColorManagementMode, WindowDynamicRangeMode, WindowEvent, WindowId,
        WindowOutputColorPrimaries, WindowRenderOptions, WindowStemDarkening,
        WindowTextCoveragePolicy, WindowTextHinting, WindowToneMappingMode,
    };
    use sui_render_wgpu::{
        DebugCaptureArtifact, DebugCaptureEncoding, DebugCaptureRequest, DebugCaptureStage,
        DebugSdrVisualization, DisplayCapabilities,
    };
    use sui_testing::{
        Screenshot, TestApp, TestWindow, WindowSnapshot, hdr_clip_mask, hdr_headroom_heatmap,
        hdr_luminance_heatmap, write_hdr_exr,
    };

    use crate::settings::controls::*;
    use crate::settings::{
        DEVELOPER_SECTION_NAME, DISPLAY_SECTION_NAME, HDR_THEME_ROW_NAME,
        OPEN_HDR_VALIDATION_LABEL, OUTPUT_ROW_NAME, PERFORMANCE_OVERLAY_LABEL, RESET_LABEL,
        SDR_WHITE_ROW_NAME, SETTINGS_SCROLL_NAME, SHAPES_SECTION_NAME, TEXT_SECTION_NAME,
    };

    const FRONTING_TEST_TITLE: &str = "Fronting test";
    const SETTINGS_SCROLL_BAR_NAME: &str = "Settings controls vertical scroll bar";

    #[test]
    fn dev_demo_builds_its_widget_once_on_first_use() {
        let build_count = Rc::new(Cell::new(0));
        let factory_count = Rc::clone(&build_count);
        let mut demo = DevDemo::lazy(
            "Lazy demo",
            "Test lazy demo construction",
            IconGlyph::Add,
            DecorativeHue::Blue,
            move || {
                factory_count.set(factory_count.get() + 1);
                Label::new("Lazy content")
            },
        );

        assert!(demo.child.is_none());
        assert_eq!(build_count.get(), 0);
        let first_id = demo.ensure_child().id();
        let second_id = demo.ensure_child().id();
        assert_eq!(build_count.get(), 1);
        assert_eq!(first_id, second_id);
    }

    #[test]
    fn embedded_dev_web_font_subsets_shape_cjk_and_emoji_samples() {
        let cjk_handle = sui::FontHandle::new(41_001);
        let emoji_handle = sui::FontHandle::new(41_002);
        let mut fonts = sui::FontRegistry::new();
        fonts.insert(
            cjk_handle,
            sui::RegisteredFont::from_bytes(DEV_WEB_FALLBACK_FONTS[0].1.to_vec()),
        );
        fonts.insert(
            emoji_handle,
            sui::RegisteredFont::from_bytes(DEV_WEB_FALLBACK_FONTS[1].1.to_vec()),
        );

        let text_system = sui_text::TextSystem::new();
        let cjk_layout = text_system
            .shape_text(
                "你好 日本語 한국어 中文 候補を",
                sui::Size::new(360.0, 32.0),
                sui::TextStyle {
                    font: Some(cjk_handle),
                    ..sui::TextStyle::new(sui::Color::BLACK)
                },
                &fonts,
            )
            .expect("CJK fallback font should shape markdown sample text");
        let emoji_layout = text_system
            .shape_text(
                "🙂 ✅ 🎨",
                sui::Size::new(180.0, 32.0),
                sui::TextStyle {
                    font: Some(emoji_handle),
                    ..sui::TextStyle::new(sui::Color::BLACK)
                },
                &fonts,
            )
            .expect("emoji fallback font should shape markdown sample text");

        for glyph in cjk_layout
            .glyphs()
            .iter()
            .chain(emoji_layout.glyphs().iter())
        {
            assert_ne!(glyph.glyph_id, 0, "fallback font emitted missing glyph");
        }
    }

    fn unique_debug_artifact_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time is after unix epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "sui-hdr-debug-{}-{}-{}",
            std::process::id(),
            nonce,
            name
        ));
        std::fs::create_dir_all(&dir).expect("temporary HDR debug directory created");
        dir
    }

    #[test]
    fn dev_demo_defaults_use_linear_text() {
        let options = default_render_options();

        assert!(matches!(
            options.text_hinting.normalized(),
            WindowTextHinting::Slight { max_ppem }
                if (max_ppem - TEXT_HINTING_MAX_PPEM_LIMIT).abs() < f32::EPSILON
        ));
        assert_eq!(
            options.stem_darkening.normalized(),
            WindowStemDarkening::None
        );
        assert_eq!(
            options.text_coverage_policy.normalized(),
            WindowTextCoveragePolicy::Linear
        );
        assert_eq!(
            sui::WindowRenderSettings::from(options).text_compositing,
            sui::TextCompositing::Linear
        );
    }

    #[test]
    fn dev_application_attaches_default_render_options() {
        let app = build_dev_application();
        let options = app
            .initial_window_render_options()
            .expect("dev application should publish initial render options");

        assert_eq!(
            options.stem_darkening.normalized(),
            WindowStemDarkening::None
        );
        assert_eq!(
            options.text_coverage_policy.normalized(),
            WindowTextCoveragePolicy::Linear
        );
        assert_eq!(
            app.initial_window_render_settings()
                .unwrap()
                .text_compositing,
            sui::TextCompositing::Linear
        );
    }

    fn primary_pointer_event(
        pointer_id: u64,
        kind: PointerEventKind,
        position: Point,
        pressed: bool,
    ) -> Event {
        let mut event = PointerEvent::new(kind, position);
        event.pointer_id = pointer_id;
        event.button = Some(PointerButton::Primary);
        if pressed {
            event.buttons = PointerButtons::new(1);
        }
        Event::Pointer(event)
    }

    fn drag_primary_pointer(
        runtime: &mut Runtime,
        window_id: WindowId,
        pointer_id: u64,
        from: Point,
        to: Point,
    ) -> Result<()> {
        runtime.handle_event(
            window_id,
            primary_pointer_event(pointer_id, PointerEventKind::Move, from, false),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(pointer_id, PointerEventKind::Down, from, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(pointer_id, PointerEventKind::Move, to, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(pointer_id, PointerEventKind::Up, to, false),
        )
    }

    struct SolidFill {
        color: Color,
    }

    impl SolidFill {
        fn new(color: Color) -> Self {
            Self { color }
        }
    }

    impl Widget for SolidFill {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.max
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(self.color);
        }
    }

    fn build_fronting_test_application() -> Application {
        let workspace = FloatingWorkspaceState::new();
        let mut views = FloatingWorkspace::new(workspace).name(FRONTING_TEST_TITLE);
        views.push_view(
            FloatingViewConfig::new("First", Rect::new(24.0, 48.0, 320.0, 240.0))
                .min_size(Size::new(220.0, 160.0)),
            SolidFill::new(Color::rgba(0.86, 0.22, 0.18, 1.0)),
        );
        views.push_view(
            FloatingViewConfig::new("Second", Rect::new(220.0, 88.0, 320.0, 240.0))
                .min_size(Size::new(220.0, 160.0)),
            SolidFill::new(Color::rgba(0.16, 0.62, 0.28, 1.0)),
        );

        Application::new().window(
            WindowBuilder::new().title(FRONTING_TEST_TITLE).root(
                LivePerformanceRoot::new(
                    FRONTING_TEST_TITLE,
                    "Floating workspace fronting regression.",
                    views,
                )
                .show_performance_overlay(),
            ),
        )
    }

    fn build_floating_widget_book_test_application(widget_book_bounds: Rect) -> Application {
        set_hdr_theme_mode(HdrThemeMode::Disabled);
        let workspace = FloatingWorkspaceState::new();
        let mut views = FloatingWorkspace::new(workspace).name("Widget book floating regression");
        views.push_view(
            FloatingViewConfig::new(WIDGET_BOOK_TAB_LABEL, widget_book_bounds)
                .min_size(Size::new(420.0, 320.0)),
            build_widget_book_gallery(),
        );
        finish_dev_application(views)
    }

    fn build_floating_color_imagery_test_application(widget_book_bounds: Rect) -> Application {
        const WIDGET_BOOK_TEST_IMAGE_HANDLE: ImageHandle = ImageHandle::new(1);

        set_hdr_theme_mode(HdrThemeMode::Disabled);
        let workspace = FloatingWorkspaceState::new();
        let mut views = FloatingWorkspace::new(workspace).name("Widget book floating regression");
        let gallery = ScrollView::vertical(Padding::all(
            24.0,
            Stack::vertical()
                .gap(18.0)
                .alignment(Alignment::Stretch)
                .with_child(
                    SizedBox::new()
                        .height(580.0)
                        .child(Label::new("Color imagery scroll spacer")),
                )
                .with_child(
                    Stack::vertical()
                        .gap(16.0)
                        .alignment(Alignment::Start)
                        .with_child(
                            ColorSwatch::new(
                                crate::widget_book::COLOR_SWATCH_NAME,
                                Color::rgba(0.12, 0.55, 0.88, 1.0),
                            )
                            .size(Size::new(64.0, 36.0)),
                        )
                        .with_child(
                            SizedBox::new().width(220.0).height(220.0).child(
                                Image::new(WIDGET_BOOK_TEST_IMAGE_HANDLE)
                                    .semantic_name(crate::widget_book::DEMO_IMAGE_LABEL)
                                    .fit(ImageFit::Contain)
                                    .background(Color::rgba(0.92, 0.95, 0.98, 1.0))
                                    .corner_radius(12.0),
                            ),
                        ),
                )
                .with_child(
                    SizedBox::new()
                        .height(520.0)
                        .child(Label::new("Color imagery trailing spacer")),
                ),
        ))
        .name(crate::widget_book::GALLERY_SCROLL_NAME);
        views.push_view(
            FloatingViewConfig::new(WIDGET_BOOK_TAB_LABEL, widget_book_bounds)
                .min_size(Size::new(420.0, 320.0)),
            gallery,
        );
        finish_dev_application(views)
    }

    fn rects_overlap(a: Rect, b: Rect) -> bool {
        a.x() < b.max_x() && a.max_x() > b.x() && a.y() < b.max_y() && a.max_y() > b.y()
    }

    fn solid_stroke_colors_in_rect(output: &RenderOutput, region: Rect) -> Vec<Color> {
        let mut colors = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::StrokeRect {
                    rect,
                    brush: Brush::Solid(color),
                    ..
                } if rects_overlap(*rect, region) => colors.push(*color),
                SceneCommand::StrokePath {
                    path,
                    brush: Brush::Solid(color),
                    ..
                } if rects_overlap(path.bounds(), region) => colors.push(*color),
                _ => {}
            });
        colors
    }

    fn color_to_rgba8(color: Color) -> [u8; 4] {
        [
            (color.red.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.green.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.blue.clamp(0.0, 1.0) * 255.0).round() as u8,
            (color.alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    fn solid_fill_bounds_for_color_in_rect(
        output: &RenderOutput,
        expected: Color,
        region: Rect,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::FillRect {
                    rect,
                    brush: Brush::Solid(color),
                } if *color == expected && rects_overlap(*rect, region) => rects.push(*rect),
                SceneCommand::FillPath {
                    path,
                    brush: Brush::Solid(color),
                } if *color == expected && rects_overlap(path.bounds(), region) => {
                    rects.push(path.bounds());
                }
                _ => {}
            });
        rects
    }

    #[test]
    fn widget_book_scroll_does_not_repaint_pixels_outside_shrunken_floating_view() -> Result<()> {
        let initial_bounds = Rect::new(320.0, 28.0, 560.0, 520.0);
        let app = TestApp::new(move || {
            build_floating_widget_book_test_application(initial_bounds).build()
        })?;
        let window = app.main_window()?;

        let initial_snapshot = window.snapshot()?;
        let initial_view = find_named_node(
            &initial_snapshot,
            SemanticsRole::Window,
            WIDGET_BOOK_TAB_LABEL,
        );
        let resize_start = Point::new(
            initial_view.bounds.max_x() - 8.0,
            initial_view.bounds.max_y() - 8.0,
        );
        let resize_end = Point::new(
            initial_view.bounds.x() + 420.0,
            initial_view.bounds.y() + 328.0,
        );
        drag_pointer(&window, resize_start, resize_end)?;

        let before_snapshot = window.snapshot()?;
        let view = find_named_node(
            &before_snapshot,
            SemanticsRole::Window,
            WIDGET_BOOK_TAB_LABEL,
        );
        assert!(
            view.bounds.width() <= 440.0,
            "expected the widget book floating view to shrink horizontally for the regression, before={:?} after={:?}",
            initial_view.bounds,
            view.bounds,
        );
        assert!(
            view.bounds.height() <= 360.0,
            "expected the widget book floating view to shrink vertically for the regression, before={:?} after={:?}",
            initial_view.bounds,
            view.bounds,
        );

        let viewport = viewport_bounds(&before_snapshot);
        let probes = leak_probe_regions(view.bounds, viewport);
        assert!(
            !probes.is_empty(),
            "expected at least one valid probe region outside the widget book view, view={:?}, viewport={:?}",
            view.bounds,
            viewport,
        );

        let gallery = window
            .get_by_role(SemanticsRole::Window)
            .with_name(WIDGET_BOOK_TAB_LABEL)
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::widget_book::GALLERY_SCROLL_NAME);

        let before_frame = window.capture_screenshot()?;
        for _ in 0..6 {
            gallery.scroll_pixels(Vector::new(0.0, -120.0))?;
        }
        let after_snapshot = window.snapshot()?;
        let after_frame = window.capture_screenshot()?;

        for probe in probes {
            let before_crop = before_frame.crop(scale_bounds_for_screenshot(
                probe,
                &before_snapshot,
                &before_frame,
            ))?;
            let after_crop = after_frame.crop(scale_bounds_for_screenshot(
                probe,
                &after_snapshot,
                &after_frame,
            ))?;
            let diff_count = pixel_diff_count(&before_crop, &after_crop);
            assert_eq!(
                diff_count, 0,
                "scrolling inside the shrunken widget book view changed pixels outside the view bounds in probe {:?}",
                probe,
            );
        }

        Ok(())
    }

    #[test]
    fn dev_shell_clicking_floating_title_bar_reorders_frontmost_pixels() -> Result<()> {
        let app = TestApp::new(move || build_fronting_test_application().build())?;
        let window = app.main_window()?;

        let before_snapshot = window.snapshot()?;
        let first_view = find_named_node(&before_snapshot, SemanticsRole::Window, "First");
        let host = before_snapshot
            .widget_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should be present");
        assert_eq!(host.surfaces.len(), 2);
        let first_surface = host.surfaces[0];
        assert_eq!(host.surfaces[0], first_surface);

        let second_view = find_named_node(&before_snapshot, SemanticsRole::Window, "Second");
        let overlap_probe = overlap_probe(first_view.bounds, second_view.bounds);
        let before_frame = window.capture_screenshot()?;
        let before_pixel = sample_pixel(&before_frame, overlap_probe, &before_snapshot)?;

        let click_point = Point::new(first_view.bounds.x() + 32.0, first_view.bounds.y() + 18.0);
        click_pointer(&window, click_point)?;

        let after_snapshot = window.snapshot()?;
        let host = after_snapshot
            .widget_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present");
        assert_eq!(host.surfaces.len(), 2);
        assert_eq!(host.surfaces[1], first_surface);

        let after_frame = window.capture_screenshot()?;
        let after_pixel = sample_pixel(&after_frame, overlap_probe, &after_snapshot)?;

        assert_ne!(
            before_pixel, after_pixel,
            "expected overlap pixel to change after fronting"
        );
        assert!(
            after_pixel[0] > after_pixel[1],
            "expected first view color to be frontmost after click, pixel={after_pixel:?}"
        );
        Ok(())
    }

    #[test]
    fn dev_shell_dragging_floating_title_bar_keeps_dragged_view_frontmost() -> Result<()> {
        let app = TestApp::new(move || build_fronting_test_application().build())?;
        let window = app.main_window()?;
        let root = window.root();

        let before_snapshot = window.snapshot()?;
        let first_view = find_named_node(&before_snapshot, SemanticsRole::Window, "First");
        let first_surface = before_snapshot
            .widget_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .and_then(|host| host.surfaces.first().copied())
            .expect("first surface should be present before drag");
        let second_view = find_named_node(&before_snapshot, SemanticsRole::Window, "Second");
        let overlap_probe = overlap_probe(first_view.bounds, second_view.bounds);
        let before_frame = window.capture_screenshot()?;
        let before_pixel = sample_pixel(&before_frame, overlap_probe, &before_snapshot)?;

        let drag_start = Point::new(first_view.bounds.x() + 32.0, first_view.bounds.y() + 18.0);
        let drag_end = Point::new(drag_start.x + 24.0, drag_start.y + 8.0);
        root.dispatch_event(Event::Pointer(PointerEvent::new(
            PointerEventKind::Move,
            drag_start,
        )))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, drag_start);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        root.dispatch_event(Event::Pointer(down))?;

        let mut moved = PointerEvent::new(PointerEventKind::Move, drag_end);
        moved.buttons = PointerButtons::new(1);
        moved.delta = drag_end - drag_start;
        root.dispatch_event(Event::Pointer(moved))?;

        let during_drag_snapshot = window.snapshot()?;
        let during_drag_host = during_drag_snapshot
            .widget_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should be present during drag");
        assert_eq!(
            during_drag_host.surfaces.last().copied(),
            Some(first_surface)
        );
        let during_drag_frame = window.capture_screenshot()?;
        let during_drag_pixel =
            sample_pixel(&during_drag_frame, overlap_probe, &during_drag_snapshot)?;

        let mut up = PointerEvent::new(PointerEventKind::Up, drag_end);
        up.button = Some(PointerButton::Primary);
        root.dispatch_event(Event::Pointer(up))?;

        let after_snapshot = window.snapshot()?;
        let moved_first_view = find_named_node(&after_snapshot, SemanticsRole::Window, "First");
        assert!(moved_first_view.bounds.x() > first_view.bounds.x());
        assert!(moved_first_view.bounds.y() > first_view.bounds.y());
        let host = after_snapshot
            .widget_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present after drag");
        assert_eq!(host.surfaces.last().copied(), Some(first_surface));
        let after_frame = window.capture_screenshot()?;
        let after_pixel = sample_pixel(&after_frame, overlap_probe, &after_snapshot)?;

        assert_ne!(
            before_pixel, during_drag_pixel,
            "expected overlap pixel to change while dragging a fronted view"
        );
        assert!(
            during_drag_pixel[0] > during_drag_pixel[1],
            "expected dragged first view color to be frontmost during drag, pixel={during_drag_pixel:?}"
        );
        assert_ne!(
            before_pixel, after_pixel,
            "expected overlap pixel to stay changed after dragging a fronted view"
        );
        assert!(
            after_pixel[0] > after_pixel[1],
            "expected dragged first view color to remain frontmost, pixel={after_pixel:?}"
        );
        Ok(())
    }

    #[test]
    fn widget_book_image_and_swatch_stories_do_not_leak_outside_shrunken_floating_view()
    -> Result<()> {
        let initial_bounds = Rect::new(320.0, 28.0, 560.0, 520.0);
        let app = TestApp::new(move || {
            build_floating_color_imagery_test_application(initial_bounds).build()
        })?;
        let window = app.main_window()?;

        let initial_snapshot = window.snapshot()?;
        let initial_view = find_named_node(
            &initial_snapshot,
            SemanticsRole::Window,
            WIDGET_BOOK_TAB_LABEL,
        );
        let resize_start = Point::new(
            initial_view.bounds.max_x() - 8.0,
            initial_view.bounds.max_y() - 8.0,
        );
        let resize_end = Point::new(
            initial_view.bounds.x() + 420.0,
            initial_view.bounds.y() + 328.0,
        );
        drag_pointer(&window, resize_start, resize_end)?;

        assert_story_exit_does_not_repaint_outside_view(
            &window,
            SemanticsRole::Image,
            crate::widget_book::DEMO_IMAGE_LABEL,
        )?;
        assert_story_exit_does_not_repaint_outside_view(
            &window,
            SemanticsRole::ColorSwatch,
            crate::widget_book::COLOR_SWATCH_NAME,
        )?;

        Ok(())
    }

    #[test]
    fn settings_view_scrolls_without_repainting_outside_its_floating_bounds() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;

        let before_snapshot = window.snapshot()?;
        let settings_view =
            find_named_node(&before_snapshot, SemanticsRole::Window, SETTINGS_TITLE);
        let settings_scroll = find_named_node(
            &before_snapshot,
            SemanticsRole::ScrollView,
            SETTINGS_SCROLL_NAME,
        );
        let viewport = viewport_bounds(&before_snapshot);
        let probes = leak_probe_regions(settings_view.bounds, viewport);
        assert!(
            !probes.is_empty(),
            "expected probe regions around the settings floating view, view={:?}, viewport={:?}",
            settings_view.bounds,
            viewport,
        );

        let interior_probe = Rect::new(
            settings_scroll.bounds.x() + 16.0,
            settings_scroll.bounds.y() + 16.0,
            (settings_scroll.bounds.width() - 32.0).max(24.0),
            (settings_scroll.bounds.height() - 32.0).max(24.0),
        );
        let scroll = window
            .get_by_role(SemanticsRole::Window)
            .with_name(SETTINGS_TITLE)
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(SETTINGS_SCROLL_NAME);

        let before_frame = window.capture_screenshot()?;
        for _ in 0..4 {
            scroll.scroll_pixels(Vector::new(0.0, -160.0))?;
        }

        let after_snapshot = window.snapshot()?;
        let after_frame = window.capture_screenshot()?;

        let before_interior = before_frame.crop(scale_bounds_for_screenshot(
            interior_probe,
            &before_snapshot,
            &before_frame,
        ))?;
        let after_interior = after_frame.crop(scale_bounds_for_screenshot(
            interior_probe,
            &after_snapshot,
            &after_frame,
        ))?;
        assert!(
            pixel_diff_count(&before_interior, &after_interior) > 0,
            "expected scrolling the settings scroll view to change pixels inside the scroll viewport",
        );

        for probe in probes {
            let before_crop = before_frame.crop(scale_bounds_for_screenshot(
                probe,
                &before_snapshot,
                &before_frame,
            ))?;
            let after_crop = after_frame.crop(scale_bounds_for_screenshot(
                probe,
                &after_snapshot,
                &after_frame,
            ))?;
            let diff_count = pixel_diff_count(&before_crop, &after_crop);
            assert_eq!(
                diff_count, 0,
                "scrolling the settings view changed pixels outside the floating bounds in probe {:?}",
                probe,
            );
        }

        Ok(())
    }

    #[test]
    fn hdr_validation_view_is_present_in_dev_workspace() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, HDR_VALIDATION_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::hdr_validation::COLOR_VALIDATION_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        Ok(())
    }

    #[test]
    fn settings_summary_follows_the_presented_output() -> Result<()> {
        let app = TestApp::builder(|| build_dev_application().build())
            .display_capabilities(DisplayCapabilities::hdr(1000.0, 250.0))
            .launch()?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;
        let row = |name| semantic_text_value(&window, SemanticsRole::GenericContainer, name);

        let output = row(OUTPUT_ROW_NAME);
        assert!(output.starts_with("Native HDR"), "{output}");
        let sdr_white = row(SDR_WHITE_ROW_NAME);
        assert!(sdr_white.ends_with("nits, from the system"), "{sdr_white}");
        assert!(!row(HDR_THEME_ROW_NAME).is_empty());

        // Nothing but the output changes; the rows follow the next frame.
        choose_in_settings(&window, COLOR_MANAGEMENT_MODE_NAME, 1)?;
        assert_eq!(row(OUTPUT_ROW_NAME), "SDR, sRGB");
        Ok(())
    }

    #[test]
    fn hdr_validation_page_and_settings_edit_the_same_output_options() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, HDR_VALIDATION_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ComboBox)
            .with_name(TONE_MAPPING_MODE_NAME)
            .click()?;
        // Automatic, then Clamp, then Reinhard.
        window.focused().press("ArrowDown")?;
        window.focused().press("ArrowDown")?;
        window.focused().press("Enter")?;
        window.run_until_idle()?;
        assert_eq!(
            sui::window_render_options(window.id()).map(|options| options.tone_mapping_mode),
            Some(WindowToneMappingMode::Reinhard)
        );

        open_dev_shell_settings(&window)?;
        for name in [
            TONE_MAPPING_MODE_NAME.to_string(),
            in_settings(TONE_MAPPING_MODE_NAME),
        ] {
            assert_eq!(
                semantic_text_value(&window, SemanticsRole::ComboBox, &name),
                "Reinhard",
                "{name}"
            );
        }
        Ok(())
    }

    #[test]
    fn dev_workspace_omits_live_performance_overlay_by_default() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("dev application should render for overlay semantics");
        let semantics = runtime
            .semantics(window_id)
            .expect("dev application semantics should exist");

        assert!(
            semantics
                .iter()
                .all(|node| { node.name.as_deref() != Some("Live performance overlay") })
        );
    }

    #[test]
    fn dev_workspace_uses_picker_buttons_without_sidebar() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("dev application should render for picker semantics");
        let semantics = runtime
            .semantics(window_id)
            .expect("dev application semantics should exist");

        assert!(
            semantics.iter().all(|node| {
                !(node.role == SemanticsRole::List
                    && node.name.as_deref() == Some("Available views"))
            }),
            "expected the browser-style dev shell to omit the legacy sidebar"
        );
        for button in [
            WIDGET_BOOK_TAB_LABEL,
            THEME_EDITOR_TAB_LABEL,
            HDR_VALIDATION_TAB_LABEL,
            COMMAND_DEMO_TAB_LABEL,
            LAYOUT_TAB_LABEL,
            DRAG_DROP_TAB_LABEL,
            PAINT_TAB_LABEL,
            VECTOR_EDITOR_TAB_LABEL,
        ] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::Button && node.name.as_deref() == Some(button)
                }),
                "expected the demo picker to expose {button:?} as a button"
            );
        }
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Open demo")
            }),
            "expected the tab zone to expose the demo picker + button"
        );
    }

    #[test]
    fn dev_workspace_picker_exposes_scroll_bar_when_height_is_constrained() -> Result<()> {
        let mut runtime = build_dev_application().build()?;
        let window_id = runtime.window_ids()[0];
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(760.0, 360.0))),
        )?;

        let output = runtime.render(window_id)?;
        let scroll = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ScrollView
                    && node.name.as_deref() == Some(DEV_SHELL_PICKER_SCROLL_NAME)
            })
            .expect("demo picker scroll view should be present");
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(DEV_SHELL_PICKER_SCROLL_BAR_NAME)
            })
            .expect("demo picker scroll bar should be present");

        let max = match &scroll_bar.value {
            Some(SemanticsValue::Range { max, .. }) => *max,
            _ => panic!("demo picker scroll bar should expose range semantics"),
        };
        assert!(
            max > 0.0,
            "expected constrained demo picker to overflow vertically"
        );
        assert!(
            scroll_bar.bounds.x() >= scroll.bounds.x()
                && scroll_bar.bounds.max_x() <= scroll.bounds.max_x(),
            "expected picker scroll bar to overlay the scroll viewport"
        );

        Ok(())
    }

    #[test]
    fn dev_workspace_picker_card_focus_ring_fits_scroll_clip() -> Result<()> {
        let mut runtime = build_dev_application().build()?;
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let card = find_picker_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);

        runtime.handle_event(
            window_id,
            primary_pointer_event(81, PointerEventKind::Down, center_of(card.bounds), true),
        )?;
        settle_runtime_animations(&mut runtime, window_id);

        let focused = runtime.render(window_id)?;
        let card = find_picker_button(&focused.semantics, WIDGET_BOOK_TAB_LABEL);
        assert!(
            card.state.focused,
            "picker card should receive focus during pointer interaction"
        );

        let theme = DefaultTheme::default();
        let stroke_slack = theme.metrics.focus_ring_width * 0.5;
        let mut clips = Vec::new();
        let mut checked_ring = false;
        focused
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::PushClip { rect } => clips.push(*rect),
                SceneCommand::PopClip => {
                    clips.pop();
                }
                SceneCommand::StrokePath {
                    path,
                    brush: Brush::Solid(color),
                    ..
                } if *color == theme.palette.focus_ring
                    && rects_overlap(path.bounds(), card.bounds) =>
                {
                    checked_ring = true;
                    let ring = path.bounds().inflate(stroke_slack, stroke_slack);
                    assert!(
                        clips.iter().all(|clip| {
                            clip.x() <= ring.x() + 0.01
                                && clip.y() <= ring.y() + 0.01
                                && clip.max_x() + 0.01 >= ring.max_x()
                                && clip.max_y() + 0.01 >= ring.max_y()
                        }),
                        "focused picker card ring should fit inside every enclosing clip: ring={ring:?}, clips={clips:?}"
                    );
                }
                _ => {}
            });
        assert!(
            checked_ring,
            "focused picker card should paint a focus ring"
        );
        Ok(())
    }

    #[test]
    fn dev_shell_theme_select_lists_and_applies_every_theme() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime
            .render(window_id)
            .expect("dev application should render");
        let select = theme_select_node(&output.semantics, DevThemeChoice::Light);
        assert_eq!(select.state.expanded, Some(false));
        assert!(
            select.bounds.max_x() > output.semantics[0].bounds.max_x() - 40.0
                && select.bounds.y() < DEV_SHELL_TOOLBAR_HEIGHT,
            "the theme select sits at the top right of the toolbar"
        );

        // Pick each theme from the open list with the pointer, last first so
        // every pick changes the theme.
        let count = DevThemeChoice::ALL.len();
        for (index, choice) in DevThemeChoice::ALL.into_iter().enumerate().rev() {
            click_runtime_point(&mut runtime, window_id, center_of(select.bounds));
            let output = runtime
                .render(window_id)
                .expect("dev application should render the open theme list");
            let open =
                theme_select_node(&output.semantics, DevThemeChoice::ALL[(index + 1) % count]);
            assert_eq!(open.state.expanded, Some(true));

            let metrics = DefaultTheme::default().metrics;
            let row = Point::new(
                select.bounds.x() + select.bounds.width() * 0.5,
                select.bounds.max_y()
                    + metrics.select_menu_gap
                    + metrics.menu_padding.top
                    + (index as f32 + 0.5) * metrics.menu_row_height,
            );
            click_runtime_point(&mut runtime, window_id, row);
            let output = runtime
                .render(window_id)
                .expect("dev application should render the picked theme");
            let picked = theme_select_node(&output.semantics, choice);
            assert_eq!(picked.state.expanded, Some(false));
            assert!(
                crate::test_support::solid_fill_colors(&output)
                    .contains(&choice.theme().palette.surface),
                "the shell repaints with the {} theme",
                choice.label()
            );
        }
    }

    #[test]
    fn dev_shell_theme_select_follows_the_keyboard() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime
            .render(window_id)
            .expect("dev application should render");
        let select = theme_select_node(&output.semantics, DevThemeChoice::Light);
        assert!(select.actions.contains(&SemanticsAction::Focus));

        // Clicking focuses the select and opens its list; Escape closes it.
        click_runtime_point(&mut runtime, window_id, center_of(select.bounds));
        press_runtime_key(&mut runtime, window_id, "Escape");
        let output = runtime
            .render(window_id)
            .expect("dev application should render");
        let select = theme_select_node(&output.semantics, DevThemeChoice::Light);
        assert!(select.state.focused);
        assert_eq!(select.state.expanded, Some(false));

        press_runtime_key(&mut runtime, window_id, "ArrowDown");
        let output = runtime
            .render(window_id)
            .expect("dev application should render dark theme");
        theme_select_node(&output.semantics, DevThemeChoice::Dark);

        press_runtime_key(&mut runtime, window_id, "End");
        let output = runtime
            .render(window_id)
            .expect("dev application should render void theme");
        theme_select_node(&output.semantics, DevThemeChoice::Void);
    }

    #[test]
    fn dev_shell_top_tabs_animate_selection_indicator() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        let switch_duration = DefaultTheme::default().motion.tab_switch_duration();

        let output = runtime
            .render(window_id)
            .expect("dev application should render picker");
        let widget_book_card = find_picker_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);
        click_runtime_point(&mut runtime, window_id, center_of(widget_book_card.bounds));

        let output = runtime
            .render(window_id)
            .expect("dev application should render widget book tab");
        let open_demo = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Open demo")
            })
            .expect("open demo button should remain in the tab strip")
            .clone();
        click_runtime_point(&mut runtime, window_id, center_of(open_demo.bounds));

        let output = runtime
            .render(window_id)
            .expect("dev application should render picker again");
        let theme_editor_card = find_picker_button(&output.semantics, THEME_EDITOR_TAB_LABEL);
        click_runtime_point(&mut runtime, window_id, center_of(theme_editor_card.bounds));

        let output = runtime
            .render(window_id)
            .expect("dev application should render two top tabs");
        let from = top_tab_indicator_rect(
            find_top_tab_button(&output.semantics, THEME_EDITOR_TAB_LABEL).bounds,
        );
        let to = top_tab_indicator_rect(
            find_top_tab_button(&output.semantics, WIDGET_BOOK_TAB_LABEL).bounds,
        );
        let widget_book_tab = find_top_tab_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);
        click_runtime_point(&mut runtime, window_id, center_of(widget_book_tab.bounds));

        // The runtime drives the indicator: it needs no animation-frame
        // events, only a frame at the new time.
        runtime.tick(switch_duration * 0.5);
        dispatch_ready_events(&mut runtime);
        let mid = runtime
            .render(window_id)
            .expect("dev application should render mid tab animation");
        let mid_indicator = dev_shell_indicator_rect(&mid);
        assert!(
            mid_indicator.x() > to.x() && mid_indicator.x() < from.x(),
            "mid-animation indicator should sit between target and previous tabs: from={from:?}, to={to:?}, mid={mid_indicator:?}"
        );

        runtime.tick(switch_duration);
        dispatch_ready_events(&mut runtime);
        let settled = runtime
            .render(window_id)
            .expect("dev application should render settled tab animation");
        let settled_indicator = dev_shell_indicator_rect(&settled);
        assert!(
            (settled_indicator.x() - to.x()).abs() < 0.01,
            "settled indicator should land under the selected tab: to={to:?}, settled={settled_indicator:?}"
        );
        assert!(
            (settled_indicator.width() - to.width()).abs() < 0.01,
            "settled indicator should match the selected tab width: to={to:?}, settled={settled_indicator:?}"
        );
    }

    #[test]
    fn dev_shell_overflow_tabs_keep_their_width_and_scroll_horizontally() {
        let shell = DevBrowserShell::new(WindowRenderOptions::new(true, 1.0));
        let tab_titles = shell
            .demos
            .iter()
            .map(|demo| demo.title)
            .collect::<Vec<_>>();
        for index in 0..tab_titles.len() {
            shell.state.open_demo(index);
        }
        shell.tab_scroll_to_end.set(true);

        let mut runtime = finish_dev_application(shell.into_root())
            .build()
            .expect("overflowing dev application should build");
        let window_id = runtime.window_ids()[0];
        let initial = runtime
            .render(window_id)
            .expect("overflowing dev application should render");
        let back = initial
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(DEV_SHELL_TAB_SCROLL_BACK_NAME))
            .expect("overflowing tabs should show the back button")
            .clone();
        let forward = initial
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(DEV_SHELL_TAB_SCROLL_FORWARD_NAME))
            .expect("overflowing tabs should show the forward button")
            .clone();
        let tabs = tab_titles
            .iter()
            .map(|title| find_top_tab_button(&initial.semantics, title))
            .collect::<Vec<_>>();
        assert_eq!(
            tabs.len(),
            tab_titles.len(),
            "overflow must preserve geometry and semantics for every open tab"
        );
        assert!(
            tabs.iter()
                .all(|tab| tab.bounds.width()
                    >= DefaultTheme::default().metrics.tab_min_width - 0.01),
            "overflowing tabs must keep their natural minimum width: {tabs:?}"
        );

        let viewport_left = back.bounds.max_x() + DEV_SHELL_TAB_SCROLL_BUTTON_GAP;
        let viewport_right = forward.bounds.x() - DEV_SHELL_TAB_SCROLL_BUTTON_GAP;
        let last = tabs.last().expect("at least one demo tab should exist");
        assert!(
            last.bounds.x() >= viewport_left - 0.01 && last.bounds.max_x() <= viewport_right + 0.01,
            "a newly opened trailing tab should be revealed inside the viewport: last={:?}, viewport={viewport_left}..{viewport_right}",
            last.bounds
        );

        let initial_first_x = tabs[0].bounds.x();
        let mut scroll = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(
                (viewport_left + viewport_right) * 0.5,
                DEV_SHELL_TOOLBAR_HEIGHT * 0.5,
            ),
        );
        scroll.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(180.0, 0.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .expect("horizontal tab scroll should be handled");
        let scrolled_back = runtime
            .render(window_id)
            .expect("horizontally scrolled tabs should render");
        let scrolled_first_x = find_top_tab_button(&scrolled_back.semantics, tab_titles[0])
            .bounds
            .x();
        assert!(
            scrolled_first_x > initial_first_x,
            "horizontal scrolling should translate tab content: before={initial_first_x}, after={scrolled_first_x}"
        );

        let forward = scrolled_back
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(DEV_SHELL_TAB_SCROLL_FORWARD_NAME))
            .expect("forward tab button should remain visible after scrolling");
        click_runtime_point(&mut runtime, window_id, center_of(forward.bounds));
        let scrolled_forward = runtime
            .render(window_id)
            .expect("forward tab control should scroll the viewport");
        let forwarded_first_x = find_top_tab_button(&scrolled_forward.semantics, tab_titles[0])
            .bounds
            .x();
        assert!(
            forwarded_first_x < scrolled_first_x,
            "forward tab control should translate content toward later tabs: before={scrolled_first_x}, after={forwarded_first_x}"
        );
    }

    #[test]
    fn dev_shell_picker_card_transient_state_clears_after_opening_and_returning() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];

        let output = runtime
            .render(window_id)
            .expect("dev application should render picker");
        let card = find_picker_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);
        click_runtime_point(&mut runtime, window_id, center_of(card.bounds));

        runtime
            .render(window_id)
            .expect("dev application should render opened tab");
        let semantics = runtime
            .semantics(window_id)
            .expect("dev application semantics should exist");
        let open_demo = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Open demo")
            })
            .expect("open demo button should remain in the tab strip");
        let open_demo_bounds = open_demo.bounds;
        click_runtime_point(&mut runtime, window_id, center_of(open_demo_bounds));

        runtime
            .render(window_id)
            .expect("dev application should render picker again");
        settle_runtime_animations(&mut runtime, window_id);
        let output = runtime
            .render(window_id)
            .expect("dev application should render settled picker");
        let card = find_picker_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);
        assert!(
            !card.state.hovered,
            "picker card hover state should clear while the card is hidden after activation"
        );
        assert!(
            !card.state.focused,
            "picker card focus state should clear while the card is hidden after activation"
        );
        assert!(
            !contains_approx_color(
                &solid_stroke_colors_in_rect(&output, card.bounds),
                DefaultTheme::default().palette.focus_ring,
            ),
            "picker card focus glow should clear while the card is hidden after activation"
        );

        click_runtime_point(&mut runtime, window_id, center_of(card.bounds));
        runtime
            .render(window_id)
            .expect("dev application should render reopened tab");
        let semantics = runtime
            .semantics(window_id)
            .expect("dev application semantics should exist");
        let close_tab = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Close Widget book tab")
            })
            .expect("close-tab button should be available for the opened tab");
        let close_tab_bounds = close_tab.bounds;
        click_runtime_point(&mut runtime, window_id, center_of(close_tab_bounds));

        runtime
            .render(window_id)
            .expect("dev application should render picker after closing the only tab");
        settle_runtime_animations(&mut runtime, window_id);
        let output = runtime
            .render(window_id)
            .expect("dev application should render settled picker after closing the only tab");
        let card = find_picker_button(&output.semantics, WIDGET_BOOK_TAB_LABEL);
        assert!(
            !card.state.hovered,
            "picker card hover state should stay clear after returning by closing all tabs"
        );
        assert!(
            !card.state.focused,
            "picker card focus state should stay clear after returning by closing all tabs"
        );
        assert!(
            !contains_approx_color(
                &solid_stroke_colors_in_rect(&output, card.bounds),
                DefaultTheme::default().palette.focus_ring,
            ),
            "picker card focus glow should stay clear after returning by closing all tabs"
        );
    }

    #[test]
    fn dev_shell_active_tab_chrome_stays_neutral() {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(
                WindowRenderOptions::new(true, 1.0),
                Some(WIDGET_BOOK_TAB_LABEL),
            )
            .into_root(),
        )
        .build()
        .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime
            .render(window_id)
            .expect("dev application should render");
        let theme = DefaultTheme::default();
        let toolbar = Rect::new(
            0.0,
            0.0,
            output.frame.viewport.width,
            DEV_SHELL_TOOLBAR_HEIGHT,
        );

        assert!(
            !solid_stroke_colors_in_rect(&output, toolbar).contains(&theme.palette.border_focus),
            "active dev shell tab should not paint the focus border color"
        );
        assert!(
            !solid_stroke_colors_in_rect(&output, toolbar).contains(&theme.palette.focus_ring),
            "unfocused active dev shell tab should not paint a focus ring"
        );

        let active_tab = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(WIDGET_BOOK_TAB_LABEL)
            })
            .expect("active dev shell tab semantics should exist");
        let position = Point::new(
            active_tab.bounds.x() + active_tab.bounds.width() * 0.5,
            active_tab.bounds.y() + active_tab.bounds.height() * 0.5,
        );
        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("tab focus pointer event should be handled");
        settle_runtime_animations(&mut runtime, window_id);

        let focused = runtime
            .render(window_id)
            .expect("focused dev application should render");
        let focused_strokes = solid_stroke_colors_in_rect(&focused, toolbar);
        assert!(
            focused_strokes.contains(&theme.palette.focus_ring),
            "focused active dev shell tab should paint a focus ring; strokes={focused_strokes:?}"
        );
        assert!(
            !focused_strokes.contains(&theme.palette.border_focus),
            "focused active dev shell tab should still avoid selection border focus color"
        );

        let mut clips = Vec::new();
        let mut focus_ring_is_inside_every_clip = false;
        focused
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::PushClip { rect } => clips.push(*rect),
                SceneCommand::PopClip => {
                    clips.pop();
                }
                SceneCommand::StrokePath {
                    path,
                    brush: Brush::Solid(color),
                    ..
                } if *color == theme.palette.focus_ring
                    && rects_overlap(path.bounds(), active_tab.bounds) =>
                {
                    let ring = path.bounds();
                    focus_ring_is_inside_every_clip = clips.iter().all(|clip| {
                        clip.x() <= ring.x() + 0.01
                            && clip.y() <= ring.y() + 0.01
                            && clip.max_x() + 0.01 >= ring.max_x()
                            && clip.max_y() + 0.01 >= ring.max_y()
                    });
                }
                _ => {}
            });
        assert!(
            focus_ring_is_inside_every_clip,
            "focused tab highlight should fit inside every enclosing clip"
        );
    }

    #[test]
    fn dev_shell_main_menu_uses_compact_toolbar_metrics() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("dev application should render for toolbar semantics");
        let semantics = runtime
            .semantics(window_id)
            .expect("dev application semantics should exist");

        let menu_button = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("SUI menu")
            })
            .expect("expected compact SUI menu trigger");
        let open_demo = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Open demo")
            })
            .expect("expected compact open-demo button");

        assert_eq!(menu_button.bounds.height(), DEV_SHELL_LOGO_BUTTON_SIZE);
        assert_eq!(open_demo.bounds.height(), DEV_SHELL_PLUS_BUTTON_SIZE);
        assert!(menu_button.bounds.max_y() <= DEV_SHELL_TOOLBAR_HEIGHT);
        assert!(open_demo.bounds.max_y() <= DEV_SHELL_TOOLBAR_HEIGHT);
    }

    #[test]
    fn dev_shell_logo_button_draws_registered_svg_logo_image() {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime
            .render(window_id)
            .expect("dev application should render");

        let mut logo_rect = None;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawImage { rect, source } = command
                && source.image == DEV_SHELL_LOGO_IMAGE_HANDLE
            {
                logo_rect = Some(*rect);
            }
        });
        let logo_rect = logo_rect
            .expect("dev shell should render the SUI menu trigger from the registered logo image");
        let logo_image = output
            .frame
            .image_registry
            .get(DEV_SHELL_LOGO_IMAGE_HANDLE)
            .expect("dev shell logo image should be registered");

        assert_eq!(logo_rect.width(), DEV_SHELL_LOGO_BUTTON_SIZE);
        assert_eq!(logo_rect.height(), DEV_SHELL_LOGO_BUTTON_SIZE);
        assert_eq!(logo_image.width(), DEV_SHELL_LOGO_IMAGE_SIZE);
        assert_eq!(logo_image.height(), DEV_SHELL_LOGO_IMAGE_SIZE);
        assert!(
            logo_image
                .bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0),
            "the SVG-backed logo raster should contain visible pixels"
        );
    }

    #[test]
    fn paint_workspace_exposes_canvas_and_inspector_controls() {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("paint workspace should render");
        let semantics = runtime
            .semantics(window_id)
            .expect("paint workspace semantics should exist");

        let canvas = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("expected the paint workspace to expose the pixel canvas");
        let properties = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_PROPERTIES_NAME)
            })
            .expect("expected the paint workspace to expose the properties dock");
        assert!(
            canvas.bounds.max_x() <= properties.bounds.x() + 0.5,
            "paint canvas should not overlap the properties dock: canvas={:?}, properties={:?}",
            canvas.bounds,
            properties.bounds
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_COLOR_EDITOR_NAME)
                    && node.state.expanded == Some(false)
            }),
            "expected the full color editor to start collapsed"
        );
        assert!(
            !semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorPicker
                    && node.name.as_deref() == Some(PAINT_BRUSH_COLOR_NAME)
            }),
            "expected the hidden full color picker to stay out of the initial semantics tree"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_COLOR_PRESETS_NAME)
                    && node.value == Some(SemanticsValue::Text("Ocean #1438C7FF".to_string()))
            }),
            "expected the color presets to expose the selected brush color"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorSwatch
                    && node.name.as_deref() == Some(PAINT_BRUSH_COLOR_NAME)
                    && node.value == Some(SemanticsValue::Text("#1438C7FF".to_string()))
                    && node.actions.is_empty()
            }),
            "expected the visible brush color well to expose the current brush color"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorSwatch
                    && node.name.as_deref() == Some("Ocean")
                    && node.state.selected
            }),
            "expected the initial Ocean color preset to be selected"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Image
                    && node.name.as_deref() == Some(PAINT_BRUSH_PREVIEW_NAME)
                    && node.value
                        == Some(SemanticsValue::Text(
                            "Round brush, 18 px, 100% opacity".to_string(),
                        ))
            }),
            "expected the brush preview to expose the current brush settings"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_BRUSH_SIZE_PRESETS_NAME)
                    && node.value == Some(SemanticsValue::Text("18 px".to_string()))
            }),
            "expected the brush size presets to expose the selected preset"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("18 px")
                    && node.state.selected
            }),
            "expected the initial 18 px brush preset to be selected"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::List
                    && node.name.as_deref() == Some(PAINT_LAYERS_NAME)
                    && node.value == Some(SemanticsValue::Text("Paint".to_string()))
            }),
            "expected the paint workspace to expose the selected layer list"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ListItem
                    && node.name.as_deref() == Some("Paint")
                    && node.description.as_deref() == Some("Normal / 100%")
                    && node.value
                        == Some(SemanticsValue::Text(
                            "Normal / 100%; Visible; Unlocked".to_string(),
                        ))
                    && node.state.selected
            }),
            "expected the visible paint layer row to expose its detail and selection state"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ListItem
                    && node.name.as_deref() == Some("Paper")
                    && node.description.as_deref() == Some("Normal / 100%")
                    && node.value
                        == Some(SemanticsValue::Text(
                            "Normal / 100%; Visible; Locked".to_string(),
                        ))
                    && !node.state.selected
            }),
            "expected the visible paper layer row to expose its detail"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Hide Paint layer")
                    && node.value == Some(SemanticsValue::Text("Visible".to_string()))
                    && node.state.checked == Some(ToggleState::Checked)
            }),
            "expected the paint layer to expose a visibility toggle"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Lock Paint layer")
                    && node.value == Some(SemanticsValue::Text("Unlocked".to_string()))
                    && node.state.checked == Some(ToggleState::Unchecked)
            }),
            "expected the paint layer to expose an unlocked lock toggle"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Unlock Paper layer")
                    && node.value == Some(SemanticsValue::Text("Locked".to_string()))
                    && node.state.checked == Some(ToggleState::Checked)
            }),
            "expected the paper layer to expose a locked lock toggle"
        );
        for group in [
            "Paint toolbar",
            PAINT_HISTORY_COMMANDS_NAME,
            PAINT_VIEW_COMMANDS_NAME,
            PAINT_DOCUMENT_COMMANDS_NAME,
            "Paint tools",
            PAINT_DOCUMENT_BAR_NAME,
            PAINT_DOCUMENT_VIEW_COMMANDS_NAME,
            PAINT_HORIZONTAL_RULER_NAME,
            PAINT_VERTICAL_RULER_NAME,
        ] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::GenericContainer
                        && node.name.as_deref() == Some(group)
                }),
                "expected the paint workspace to expose the {group} group"
            );
        }
        for text in [PAINT_DOCUMENT_NAME, PAINT_PROPERTIES_NAME, "1920 x 1080 px"] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::Text && node.name.as_deref() == Some(text)
                }),
                "expected the paint workspace to expose {text:?}"
            );
        }
        let document_zoom = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some(PAINT_ZOOM_READOUT_NAME)
            })
            .expect("expected the document bar to expose the zoom level");
        let Some(SemanticsValue::Text(document_zoom_value)) = &document_zoom.value else {
            panic!("expected the document zoom readout to expose its visible value");
        };
        assert!(
            document_zoom_value.starts_with("Zoom "),
            "expected the document zoom readout value to match visible zoom text, got {document_zoom_value:?}"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Brush tool")
                    && node.state.selected
            }),
            "expected the active paint tool to be exposed as selected"
        );
        for button in [PAINT_ZOOM_OUT_NAME, PAINT_ZOOM_IN_NAME] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::Button && node.name.as_deref() == Some(button)
                }),
                "expected the document bar to expose the {button} button"
            );
        }
        for button in [
            "Undo",
            "Redo",
            PAINT_FIT_VIEW_NAME,
            PAINT_ACTUAL_SIZE_NAME,
            "Clear",
            "Export",
        ] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::Button && node.name.as_deref() == Some(button)
                }),
                "expected the paint toolbar to expose the {button} button"
            );
        }
        for button in ["Undo", "Redo"] {
            let node = semantics
                .iter()
                .find(|node| {
                    node.role == SemanticsRole::Button && node.name.as_deref() == Some(button)
                })
                .expect("toolbar history button should exist");
            assert!(node.state.disabled, "expected {button} to start disabled");
        }
        let clear = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Clear")
            })
            .expect("clear button should exist");
        assert!(
            clear.state.disabled,
            "empty paint document should not be clearable"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some("Paint status")
            }),
            "expected the paint workspace to expose a status bar"
        );
        for status in [
            "Tool Brush",
            "Brush 18 px / 100%",
            "Blend Normal",
            "Layer Paint / Normal / 100% / Unlocked",
            "Document 1920 x 1080 px",
            "Cursor --",
        ] {
            assert!(
                semantics.iter().any(|node| {
                    node.role == SemanticsRole::Text && node.name.as_deref() == Some(status)
                }),
                "expected the paint status bar to expose {status:?}"
            );
        }
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node
                        .name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("Zoom "))
            }),
            "expected the paint status bar to expose zoom"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::SpinBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SIZE_NAME)
                    && matches!(
                        node.value,
                        Some(SemanticsValue::Range { value, .. })
                            if (value - PAINT_INITIAL_BRUSH_SIZE as f64).abs() < f64::EPSILON
                    )
            }),
            "expected the brush size number input to expose its value"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_BRUSH_OPACITY_NAME)
            }),
            "expected the brush opacity slider to be accessible"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_LAYER_OPACITY_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: 1.0,
                            min: 0.0,
                            max: 1.0,
                        })
            }),
            "expected the selected layer opacity slider to expose its value"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_LAYER_BLEND_MODE_NAME)
                    && node.value == Some(SemanticsValue::Text("Normal".to_string()))
            }),
            "expected the selected layer blend mode select to expose its value"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SHAPE_NAME)
                    && node.value == Some(SemanticsValue::Text("Round".to_string()))
            }),
            "expected the brush shape select to expose the current brush shape"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BLEND_MODE_NAME)
                    && node.value == Some(SemanticsValue::Text("Normal".to_string()))
            }),
            "expected the blend mode select to expose the current blend mode"
        );
    }

    #[test]
    fn paint_workspace_theme_change_repaints_chrome_but_keeps_paper_color() -> Result<()> {
        let app = TestApp::new(|| {
            finish_dev_application(
                DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                    .into_root(),
            )
            .build()
        })?;
        let window = app.main_window()?;
        assert_dev_shell_active_tab(&window, PAINT_TAB_LABEL)?;

        let light_snapshot = window.snapshot()?;
        let light_canvas = find_named_node(&light_snapshot, SemanticsRole::Canvas, PAINT_TAB_LABEL);
        let light_properties = find_named_node(
            &light_snapshot,
            SemanticsRole::GenericContainer,
            PAINT_PROPERTIES_NAME,
        );
        let light_paper_probe = Rect::new(
            light_canvas.bounds.x() + light_canvas.bounds.width() * 0.5,
            light_canvas.bounds.y() + light_canvas.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let light_divider_probe = Rect::new(
            light_properties.bounds.x() - 1.0,
            light_canvas.bounds.y() + light_canvas.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let light_frame = window.capture_screenshot()?;
        let light_paper_pixel = sample_pixel(&light_frame, light_paper_probe, &light_snapshot)?;
        let light_divider_pixel = sample_pixel(&light_frame, light_divider_probe, &light_snapshot)?;
        assert_eq!(
            light_paper_pixel,
            color_to_rgba8(PAINT_PAPER_COLOR),
            "paint paper should render as the user content color before theme changes"
        );

        select_dev_theme(&window, DevThemeChoice::Dark)?;

        let dark_snapshot = window.snapshot()?;
        let dark_canvas = find_named_node(&dark_snapshot, SemanticsRole::Canvas, PAINT_TAB_LABEL);
        let dark_properties = find_named_node(
            &dark_snapshot,
            SemanticsRole::GenericContainer,
            PAINT_PROPERTIES_NAME,
        );
        let dark_paper_probe = Rect::new(
            dark_canvas.bounds.x() + dark_canvas.bounds.width() * 0.5,
            dark_canvas.bounds.y() + dark_canvas.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let dark_divider_probe = Rect::new(
            dark_properties.bounds.x() - 1.0,
            dark_canvas.bounds.y() + dark_canvas.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let dark_frame = window.capture_screenshot()?;
        let dark_paper_pixel = sample_pixel(&dark_frame, dark_paper_probe, &dark_snapshot)?;
        let dark_divider_pixel = sample_pixel(&dark_frame, dark_divider_probe, &dark_snapshot)?;

        assert_ne!(
            light_divider_pixel, dark_divider_pixel,
            "paint resize divider should repaint when the global theme changes"
        );
        assert_eq!(
            dark_paper_pixel,
            color_to_rgba8(PAINT_PAPER_COLOR),
            "paint paper should keep the user content color after theme changes"
        );
        assert_eq!(
            light_paper_pixel, dark_paper_pixel,
            "paint paper should not be themed"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_list_updates_selected_layer_status() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let layers = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::List && node.name.as_deref() == Some(PAINT_LAYERS_NAME)
            })
            .expect("layers list should exist");
        let position = Point::new(
            layers.bounds.x() + 104.0,
            layers.bounds.y() + layers.bounds.height() - 24.0,
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let layers = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::List && node.name.as_deref() == Some(PAINT_LAYERS_NAME)
            })
            .expect("layers list should still exist");
        assert_eq!(
            layers.value,
            Some(SemanticsValue::Text("Paper".to_string()))
        );
        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should still exist");
        assert!(paper.state.selected);
        assert_eq!(
            paper.value,
            Some(SemanticsValue::Text(
                "Normal / 100%; Visible; Locked".to_string()
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paper / Normal / 100% / Locked")
            }),
            "expected the status bar to expose the selected Paper layer"
        );

        let above = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(PAINT_SELECT_LAYER_ABOVE_NAME)
            })
            .expect("select layer above action should exist");
        assert!(
            above.actions.contains(&SemanticsAction::Activate),
            "select layer above should be enabled when Paper is selected"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(PAINT_SELECT_LAYER_BELOW_NAME)
                    && node.state.disabled
            }),
            "select layer below should be disabled at the bottom layer"
        );
        let position = Point::new(
            above.bounds.x() + (above.bounds.width() * 0.5),
            above.bounds.y() + (above.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 2;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 2;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 2;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        assert!(
            paint.state.selected,
            "expected the Paint layer row to follow the header action selection"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paint / Normal / 100% / Unlocked")
            }),
            "expected the status bar to expose the selected Paint layer"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_list_drag_reorders_layers() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(paint_state.display_above_paper());
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should exist");
        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should exist");

        drag_primary_pointer(
            &mut runtime,
            window_id,
            41,
            Point::new(
                paint.bounds.x() + 104.0,
                paint.bounds.y() + paint.bounds.height() * 0.5,
            ),
            Point::new(paint.bounds.x() + 104.0, paper.bounds.max_y() + 8.0),
        )?;

        let output = runtime.render(window_id)?;
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should still exist");
        assert!(paper.bounds.y() < paint.bounds.y());
        assert!(
            !paint_state.display_above_paper(),
            "paper should composite above paint after dragging it above the Paint layer"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paint / Normal / 100% / Unlocked")
            }),
            "reordering should not change the selected paint layer identity"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_visibility_toggle_updates_semantics() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let paper_visibility = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Hide Paper layer")
            })
            .expect("paper layer visibility button should exist");
        let position = Point::new(
            paper_visibility.bounds.x() + (paper_visibility.bounds.width() * 0.5),
            paper_visibility.bounds.y() + (paper_visibility.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 5;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 5;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 5;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let layers = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::List && node.name.as_deref() == Some(PAINT_LAYERS_NAME)
            })
            .expect("layers list should still exist");
        assert_eq!(
            layers.value,
            Some(SemanticsValue::Text("Paint".to_string()))
        );
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        assert!(paint.state.selected);
        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should still exist");
        assert!(!paper.state.selected);
        assert_eq!(
            paper.value,
            Some(SemanticsValue::Text(
                "Normal / 100%; Hidden; Locked".to_string()
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Show Paper layer")
                    && node.value == Some(SemanticsValue::Text("Hidden".to_string()))
                    && node.state.checked == Some(ToggleState::Unchecked)
            }),
            "expected the paper layer visibility toggle to expose the hidden state"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_paint_layer_display_controls_drive_canvas_state() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(paint_state.display_visible());
        assert_eq!(paint_state.display_opacity(), 1.0);
        assert_eq!(
            paint_state.display_blend_mode(),
            PixelCanvasBlendMode::Normal
        );

        let paint_visibility = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Hide Paint layer")
            })
            .expect("paint layer visibility button should exist");
        let visibility_position = Point::new(
            paint_visibility.bounds.x() + (paint_visibility.bounds.width() * 0.5),
            paint_visibility.bounds.y() + (paint_visibility.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, visibility_position);
        move_event.pointer_id = 12;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, visibility_position);
        down.pointer_id = 12;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, visibility_position);
        up.pointer_id = 12;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(!paint_state.display_visible());
        let canvas = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("paint canvas semantics should exist");
        assert!(
            matches!(
                canvas.value.as_ref(),
                Some(SemanticsValue::Text(value)) if value.contains("layer hidden")
            ),
            "expected the paint canvas semantics to report the hidden paint layer"
        );

        paint_state.set_display_visible(true);
        let output = runtime.render(window_id)?;
        let opacity = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_LAYER_OPACITY_NAME)
            })
            .expect("layer opacity slider should exist");
        let opacity_position = Point::new(
            opacity.bounds.x() + (opacity.bounds.width() * 0.5),
            opacity.bounds.y() + (opacity.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, opacity_position);
        move_event.pointer_id = 13;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, opacity_position);
        down.pointer_id = 13;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, opacity_position);
        up.pointer_id = 13;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;
        assert_eq!(paint_state.display_opacity(), 0.5);

        let output = runtime.render(window_id)?;
        let blend = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_LAYER_BLEND_MODE_NAME)
            })
            .expect("layer blend mode select should exist");
        let blend_position = Point::new(
            blend.bounds.x() + (blend.bounds.width() * 0.5),
            blend.bounds.y() + (blend.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, blend_position);
        move_event.pointer_id = 14;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, blend_position);
        down.pointer_id = 14;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, blend_position);
        up.pointer_id = 14;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;
        let expanded = runtime.render(window_id)?;

        let theme = DefaultTheme::default();
        let menu_height = blend.bounds.height() * PixelCanvasBlendMode::ALL.len() as f32;
        let below_space = (expanded.frame.viewport.height - blend.bounds.max_y()).max(0.0);
        let above_space = blend.bounds.y().max(0.0);
        let comfortable_below =
            menu_height + theme.metrics.select_menu_gap + theme.metrics.select_menu_edge_padding;
        let mut menu_y = if below_space < comfortable_below && above_space > below_space {
            blend.bounds.y() - theme.metrics.select_menu_gap - menu_height
        } else {
            blend.bounds.max_y() + theme.metrics.select_menu_gap
        };
        let min_y = theme.metrics.select_menu_edge_padding.min(blend.bounds.y());
        let max_y =
            (expanded.frame.viewport.height - menu_height - theme.metrics.select_menu_edge_padding)
                .max(0.0);
        if min_y <= max_y {
            menu_y = menu_y.clamp(min_y, max_y);
        }
        let option_position = Point::new(
            blend.bounds.x() + (blend.bounds.width() * 0.5),
            menu_y + (blend.bounds.height() * 1.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, option_position);
        move_event.pointer_id = 14;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, option_position);
        down.pointer_id = 14;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, option_position);
        up.pointer_id = 14;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;
        assert_eq!(
            paint_state.display_blend_mode(),
            PixelCanvasBlendMode::Multiply
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_paper_layer_display_controls_drive_canvas_state() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(paint_state.paper_visible());
        assert_eq!(paint_state.paper_opacity(), 1.0);
        assert!(paint_state.display_visible());
        assert_eq!(paint_state.display_opacity(), 1.0);

        let paper_visibility = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Hide Paper layer")
            })
            .expect("paper layer visibility button should exist");
        let visibility_position = Point::new(
            paper_visibility.bounds.x() + (paper_visibility.bounds.width() * 0.5),
            paper_visibility.bounds.y() + (paper_visibility.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, visibility_position);
        move_event.pointer_id = 15;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, visibility_position);
        down.pointer_id = 15;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, visibility_position);
        up.pointer_id = 15;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(!paint_state.paper_visible());
        assert!(paint_state.display_visible());
        let canvas = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("paint canvas semantics should exist");
        assert!(
            matches!(
                canvas.value.as_ref(),
                Some(SemanticsValue::Text(value)) if value.contains("paper layer hidden")
            ),
            "expected the paint canvas semantics to report the hidden paper layer"
        );

        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should exist");
        let paper_position = Point::new(
            paper.bounds.x() + (paper.bounds.width() * 0.5),
            paper.bounds.y() + (paper.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, paper_position);
        move_event.pointer_id = 16;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, paper_position);
        down.pointer_id = 16;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, paper_position);
        up.pointer_id = 16;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let opacity = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_LAYER_OPACITY_NAME)
            })
            .expect("layer opacity slider should exist");
        let opacity_position = Point::new(
            opacity.bounds.x() + (opacity.bounds.width() * 0.5),
            opacity.bounds.y() + (opacity.bounds.height() * 0.5),
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, opacity_position);
        move_event.pointer_id = 17;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, opacity_position);
        down.pointer_id = 17;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, opacity_position);
        up.pointer_id = 17;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert_eq!(paint_state.paper_opacity(), 0.5);
        assert_eq!(paint_state.display_opacity(), 1.0);
        let canvas = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("paint canvas semantics should exist");
        assert!(
            matches!(
                canvas.value.as_ref(),
                Some(SemanticsValue::Text(value)) if value.contains("paper opacity 50%")
            ),
            "expected the paint canvas semantics to report the paper opacity"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_lock_toggle_updates_semantics() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let paint_lock = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Lock Paint layer")
            })
            .expect("paint layer lock button should exist");
        let position = Point::new(
            paint_lock.bounds.x() + (paint_lock.bounds.width() * 0.5),
            paint_lock.bounds.y() + (paint_lock.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 9;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 9;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 9;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        assert!(paint.state.selected);
        assert_eq!(
            paint.value,
            Some(SemanticsValue::Text(
                "Normal / 100%; Visible; Locked".to_string()
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Unlock Paint layer")
                    && node.value == Some(SemanticsValue::Text("Locked".to_string()))
                    && node.state.checked == Some(ToggleState::Checked)
            }),
            "expected the paint layer lock toggle to expose the locked state"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_selected_locked_layer_makes_canvas_read_only() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(paint_state.is_editable());

        let paper = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paper")
            })
            .expect("paper layer row should exist");
        let position = Point::new(
            paper.bounds.x() + paper.bounds.width() * 0.5,
            paper.bounds.y() + paper.bounds.height() * 0.5,
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 10;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 10;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 10;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(!paint_state.is_editable());
        let canvas = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("paint canvas semantics should exist");
        assert!(
            matches!(
                canvas.value.as_ref(),
                Some(SemanticsValue::Text(value)) if value.contains("read only")
            ),
            "expected selected locked layer to make the canvas read only"
        );
        assert!(
            !canvas
                .actions
                .contains(&SemanticsAction::Custom("Paint".into())),
            "read-only canvas should not expose a Paint action"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paper / Normal / 100% / Locked")
            }),
            "expected the status bar to expose the locked selected layer"
        );

        let unlock = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Unlock Paper layer")
            })
            .expect("paper layer unlock control should exist");
        let unlock_position = Point::new(
            unlock.bounds.x() + unlock.bounds.width() * 0.5,
            unlock.bounds.y() + unlock.bounds.height() * 0.5,
        );
        let mut move_event = PointerEvent::new(PointerEventKind::Move, unlock_position);
        move_event.pointer_id = 11;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, unlock_position);
        down.pointer_id = 11;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, unlock_position);
        up.pointer_id = 11;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(paint_state.is_editable());
        let canvas = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("paint canvas semantics should exist");
        assert!(
            matches!(
                canvas.value.as_ref(),
                Some(SemanticsValue::Text(value)) if value.contains("editable")
            ),
            "expected unlocked selected layer to make the canvas editable"
        );
        assert!(
            canvas
                .actions
                .contains(&SemanticsAction::Custom("Paint".into())),
            "editable canvas should expose a Paint action"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paper / Normal / 100% / Unlocked")
            }),
            "expected the status bar to expose the unlocked selected layer"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_opacity_updates_layer_detail() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let opacity = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_LAYER_OPACITY_NAME)
            })
            .expect("layer opacity slider should exist");
        let position = Point::new(
            opacity.bounds.x() + (opacity.bounds.width() * 0.5),
            opacity.bounds.y() + (opacity.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 6;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 6;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 6;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let opacity = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_LAYER_OPACITY_NAME)
            })
            .expect("layer opacity slider should still exist");
        assert_eq!(
            opacity.value,
            Some(SemanticsValue::Range {
                value: 0.5,
                min: 0.0,
                max: 1.0,
            })
        );
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        assert_eq!(paint.description.as_deref(), Some("Normal / 50%"));
        assert_eq!(
            paint.value,
            Some(SemanticsValue::Text(
                "Normal / 50%; Visible; Unlocked".to_string()
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paint / Normal / 50% / Unlocked")
            }),
            "expected the status bar to expose the edited layer opacity"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_layer_blend_mode_updates_layer_detail() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let blend = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_LAYER_BLEND_MODE_NAME)
            })
            .expect("layer blend mode select should exist");
        let position = Point::new(
            blend.bounds.x() + (blend.bounds.width() * 0.5),
            blend.bounds.y() + (blend.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 8;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 8;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 8;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let _ = runtime.render(window_id)?;
        press_runtime_key(&mut runtime, window_id, "ArrowDown");
        press_runtime_key(&mut runtime, window_id, "Enter");

        let output = runtime.render(window_id)?;
        let blend = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_LAYER_BLEND_MODE_NAME)
            })
            .expect("layer blend mode select should still exist");
        assert_eq!(
            blend.value,
            Some(SemanticsValue::Text("Multiply".to_string()))
        );
        let paint = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Paint")
            })
            .expect("paint layer row should still exist");
        assert_eq!(paint.description.as_deref(), Some("Multiply / 100%"));
        assert_eq!(
            paint.value,
            Some(SemanticsValue::Text(
                "Multiply / 100%; Visible; Unlocked".to_string()
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Layer Paint / Multiply / 100% / Unlocked")
            }),
            "expected the status bar to expose the edited layer blend mode"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_brush_size_preset_updates_canvas_state() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let preset = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("36 px")
            })
            .expect("36 px brush preset should exist");
        let position = Point::new(
            preset.bounds.x() + (preset.bounds.width() * 0.5),
            preset.bounds.y() + (preset.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 3;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 3;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 3;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_BRUSH_SIZE_PRESETS_NAME)
                    && node.value == Some(SemanticsValue::Text("36 px".to_string()))
            }),
            "expected the brush size preset group to expose 36 px"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("36 px")
                    && node.state.selected
            }),
            "expected the 36 px preset to be selected"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::SpinBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SIZE_NAME)
                    && matches!(
                        node.value,
                        Some(SemanticsValue::Range { value, .. })
                            if (value - 36.0).abs() < f64::EPSILON
                    )
            }),
            "expected the brush size number input to sync to 36"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Image
                    && node.name.as_deref() == Some(PAINT_BRUSH_PREVIEW_NAME)
                    && node.value
                        == Some(SemanticsValue::Text(
                            "Round brush, 36 px, 100% opacity".to_string(),
                        ))
            }),
            "expected the brush preview to reflect the selected 36 px preset"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_color_preset_updates_brush_color() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        // At the default test window height, the palette starts under the fixed status bar.
        let scroll = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ScrollView
                    && node.name.as_deref() == Some(PAINT_SCROLL_NAME)
            })
            .expect("paint controls scroll view should exist");
        let mut scroll_event = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(scroll.bounds.x() + 16.0, scroll.bounds.y() + 16.0),
        );
        scroll_event.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -96.0)));
        runtime.handle_event(window_id, Event::Pointer(scroll_event))?;

        let output = runtime.render(window_id)?;
        let preset = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ColorSwatch && node.name.as_deref() == Some("Coral")
            })
            .expect("Coral color preset should exist");
        let position = Point::new(
            preset.bounds.x() + (preset.bounds.width() * 0.5),
            preset.bounds.y() + (preset.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 4;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 4;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 4;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_COLOR_PRESETS_NAME)
                    && node.value == Some(SemanticsValue::Text("Coral #E6522EFF".to_string()))
            }),
            "expected the color presets to expose Coral"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorSwatch
                    && node.name.as_deref() == Some("Coral")
                    && node.state.selected
            }),
            "expected the Coral preset to be selected"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorSwatch
                    && node.name.as_deref() == Some(PAINT_BRUSH_COLOR_NAME)
                    && node.value == Some(SemanticsValue::Text("#E6522EFF".to_string()))
                    && node.actions.is_empty()
            }),
            "expected the visible brush color well to sync to Coral"
        );
        assert!(
            !output.semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorPicker
                    && node.name.as_deref() == Some(PAINT_BRUSH_COLOR_NAME)
            }),
            "expected the full color picker to stay hidden while the editor is collapsed"
        );

        let scroll = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ScrollView
                    && node.name.as_deref() == Some(PAINT_SCROLL_NAME)
            })
            .expect("paint controls scroll view should exist");
        let mut scroll_event = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(scroll.bounds.x() + 16.0, scroll.bounds.max_y() - 16.0),
        );
        scroll_event.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -240.0)));
        runtime.handle_event(window_id, Event::Pointer(scroll_event))?;

        let output = runtime.render(window_id)?;
        let editor = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_COLOR_EDITOR_NAME)
            })
            .expect("color editor section should exist");
        let position = Point::new(editor.bounds.x() + 20.0, editor.bounds.y() + 8.0);
        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 5;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 5;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some(PAINT_COLOR_EDITOR_NAME)
                    && node.state.expanded == Some(true)
            }),
            "expected the color editor section to expand"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::ColorPicker
                    && node.name.as_deref() == Some(PAINT_BRUSH_COLOR_NAME)
                    && node.value == Some(SemanticsValue::Text("#E6522EFF".to_string()))
            }),
            "expected the expanded color picker to sync to the selected Coral color"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_tool_buttons_update_selected_tool() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let eraser = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Eraser tool")
            })
            .expect("eraser tool button should exist");
        let position = Point::new(
            eraser.bounds.x() + (eraser.bounds.width() * 0.5),
            eraser.bounds.y() + (eraser.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let eraser = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Eraser tool")
            })
            .expect("eraser tool button should still exist");
        let brush = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Brush tool")
            })
            .expect("brush tool button should still exist");

        assert!(
            eraser.state.selected,
            "eraser state after click: selected={}, bounds={:?}; brush selected={}, bounds={:?}; click={:?}",
            eraser.state.selected, eraser.bounds, brush.state.selected, brush.bounds, position
        );
        assert!(!brush.state.selected);
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Image
                    && node.name.as_deref() == Some(PAINT_ERASER_PREVIEW_NAME)
                    && node.value
                        == Some(SemanticsValue::Text(
                            "Round eraser, 18 px, 100% opacity".to_string(),
                        ))
            }),
            "expected eraser selection to swap in the eraser preview pane"
        );
        assert!(
            !output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Image
                    && node.name.as_deref() == Some(PAINT_BRUSH_PREVIEW_NAME)
            }),
            "brush preview should not remain exposed when the Eraser tool is active"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Eraser 18 px / 100%")
            }),
            "expected the status bar to expose eraser-specific tool settings"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_fill_and_pan_tools_swap_property_panes() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let fill = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Fill tool")
            })
            .expect("fill tool button should exist");
        let position = Point::new(
            fill.bounds.x() + (fill.bounds.width() * 0.5),
            fill.bounds.y() + (fill.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 6;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 6;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 6;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_FILL_OPACITY_NAME)
            }),
            "expected Fill to expose fill opacity"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_FILL_BLEND_MODE_NAME)
                    && node.value == Some(SemanticsValue::Text("Normal".to_string()))
            }),
            "expected Fill to expose fill blend mode"
        );
        assert!(
            !output.semantics.iter().any(|node| {
                node.role == SemanticsRole::SpinBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SIZE_NAME)
            }),
            "Fill should not expose brush size controls"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text && node.name.as_deref() == Some("Fill 100%")
            }),
            "expected the status bar to expose fill-specific tool settings"
        );

        let pan = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Pan tool")
            })
            .expect("pan tool button should exist");
        let position = Point::new(
            pan.bounds.x() + (pan.bounds.width() * 0.5),
            pan.bounds.y() + (pan.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 7;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 7;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 7;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(PAINT_FIT_VIEW_NAME)
            }),
            "expected Pan to expose fit view"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(PAINT_ACTUAL_SIZE_NAME)
            }),
            "expected Pan to expose actual size"
        );
        assert!(
            !output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(PAINT_FILL_OPACITY_NAME)
            }),
            "Pan should not expose fill opacity controls"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text && node.name.as_deref() == Some("Pan view")
            }),
            "expected the status bar to expose pan-specific tool settings"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_export_button_creates_export_snapshot() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(
            paint_state.latest_export_snapshot().is_none(),
            "export snapshot should not exist before clicking Export"
        );
        let export = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Export")
            })
            .expect("export button should exist");
        let position = Point::new(
            export.bounds.x() + (export.bounds.width() * 0.5),
            export.bounds.y() + (export.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let snapshot = paint_state
            .latest_export_snapshot()
            .expect("export button should request a canvas snapshot");
        assert_eq!(snapshot.name(), PAINT_TAB_LABEL);
        assert_eq!(snapshot.width(), PAINT_DOCUMENT_WIDTH);
        assert_eq!(snapshot.height(), PAINT_DOCUMENT_HEIGHT);
        assert_eq!(
            snapshot.byte_len(),
            PAINT_DOCUMENT_WIDTH * PAINT_DOCUMENT_HEIGHT * 4
        );
        assert!(
            snapshot
                .rgba8()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [0, 0, 0, 0]),
            "paint demo should start with an empty transparent canvas"
        );
        assert!(
            !output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node
                        .name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("Exported "))
            }),
            "export details should not take over the editor status bar"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_canvas_cursor_updates_status_bar() -> Result<()> {
        let paint_state = PixelCanvasState::new();
        let mut runtime = finish_dev_application(build_paint_demo_with_state(paint_state.clone()))
            .build()
            .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text && node.name.as_deref() == Some("Cursor --")
            }),
            "cursor status should start empty"
        );
        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should exist");
        let position = Point::new(
            canvas.bounds.x() + canvas.bounds.width() * 0.5,
            canvas.bounds.y() + canvas.bounds.height() * 0.5,
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 9;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let output = runtime.render(window_id)?;
        assert_eq!(
            paint_state.cursor_position(),
            Some(Point::new(
                PAINT_DOCUMENT_WIDTH as f32 * 0.5,
                PAINT_DOCUMENT_HEIGHT as f32 * 0.5
            ))
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text && node.name.as_deref() == Some("Cursor 960, 540")
            }),
            "cursor status should expose document coordinates"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_clear_button_records_undoable_canvas_change() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should exist");
        assert!(!canvas.actions.contains(&SemanticsAction::Undo));
        let clear = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Clear")
            })
            .expect("clear button should exist");
        assert!(clear.state.disabled);
        let paint_position = Point::new(
            canvas.bounds.x() + canvas.bounds.width() * 0.5,
            canvas.bounds.y() + canvas.bounds.height() * 0.5,
        );

        runtime.handle_event(
            window_id,
            primary_pointer_event(1, PointerEventKind::Move, paint_position, false),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(1, PointerEventKind::Down, paint_position, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(1, PointerEventKind::Up, paint_position, false),
        )?;

        let output = runtime.render(window_id)?;
        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should still exist after painting");
        assert!(canvas.actions.contains(&SemanticsAction::Undo));
        let clear = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Clear")
            })
            .expect("clear button should be enabled after painting");
        assert!(!clear.state.disabled);
        let position = Point::new(
            clear.bounds.x() + (clear.bounds.width() * 0.5),
            clear.bounds.y() + (clear.bounds.height() * 0.5),
        );

        runtime.handle_event(
            window_id,
            primary_pointer_event(2, PointerEventKind::Move, position, false),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(2, PointerEventKind::Down, position, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(2, PointerEventKind::Up, position, false),
        )?;

        let output = runtime.render(window_id)?;
        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should still exist");
        assert!(canvas.actions.contains(&SemanticsAction::Undo));
        let clear = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Clear")
            })
            .expect("clear button should still exist");
        assert!(clear.state.disabled);
        Ok(())
    }

    #[test]
    fn paint_workspace_blend_mode_select_updates_canvas_state() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let blend = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BLEND_MODE_NAME)
            })
            .expect("blend mode select should exist");
        let position = Point::new(
            blend.bounds.x() + (blend.bounds.width() * 0.5),
            blend.bounds.y() + (blend.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let _ = runtime.render(window_id)?;
        let option_position = Point::new(
            blend.bounds.x() + (blend.bounds.width() * 0.5),
            blend.bounds.y() + blend.bounds.height() + 6.0 + (blend.bounds.height() * 1.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, option_position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, option_position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, option_position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let blend = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BLEND_MODE_NAME)
            })
            .expect("blend mode select should still exist");
        assert_eq!(
            blend.value,
            Some(SemanticsValue::Text("Multiply".to_string()))
        );

        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should exist");
        let Some(SemanticsValue::Text(value)) = &canvas.value else {
            panic!("paint canvas should expose text value");
        };
        assert!(
            value.contains("blend Multiply"),
            "unexpected canvas value after blend selection: {value}"
        );
        Ok(())
    }

    #[test]
    fn paint_workspace_brush_shape_select_updates_canvas_state() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(default_render_options(), Some(PAINT_TAB_LABEL))
                .into_root(),
        )
        .build()
        .expect("paint workspace application should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let shape = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SHAPE_NAME)
            })
            .expect("brush shape select should exist");
        let position = Point::new(
            shape.bounds.x() + (shape.bounds.width() * 0.5),
            shape.bounds.y() + (shape.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let _ = runtime.render(window_id)?;
        let option_position = Point::new(
            shape.bounds.x() + (shape.bounds.width() * 0.5),
            shape.bounds.y() + shape.bounds.height() + 6.0 + (shape.bounds.height() * 0.5),
        );

        let mut move_event = PointerEvent::new(PointerEventKind::Move, option_position);
        move_event.pointer_id = 1;
        runtime.handle_event(window_id, Event::Pointer(move_event))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, option_position);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime.handle_event(window_id, Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, option_position);
        up.pointer_id = 1;
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up))?;

        let output = runtime.render(window_id)?;
        let shape = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(PAINT_BRUSH_SHAPE_NAME)
            })
            .expect("brush shape select should still exist");
        assert_eq!(
            shape.value,
            Some(SemanticsValue::Text("Square".to_string()))
        );

        let canvas = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Canvas && node.name.as_deref() == Some(PAINT_TAB_LABEL)
            })
            .expect("paint canvas should exist");
        let Some(SemanticsValue::Text(value)) = &canvas.value else {
            panic!("paint canvas should expose text value");
        };
        assert!(
            value.contains("shape Square"),
            "unexpected canvas value after brush shape selection: {value}"
        );
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_automation_builder_uses_browser_shell_layout() {
        let mut runtime = build_dev_application_with_automation(None)
            .build()
            .expect("desktop dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("desktop dev application should render");
        let semantics = runtime
            .semantics(window_id)
            .expect("desktop dev application semantics should exist");

        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Tabs && node.name.as_deref() == Some("SUI demo browser")
            }),
            "expected the desktop launch builder to use the browser-style dev shell"
        );
        assert!(
            semantics.iter().all(|node| {
                !(node.role == SemanticsRole::List
                    && node.name.as_deref() == Some("Available views"))
            }),
            "desktop launch builder should not expose the retired sidebar layout"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_automation_builder_opens_requested_demo() {
        let mut runtime =
            build_dev_application_with_automation(Some(DesktopAutomationMode::WidgetBookScroll))
                .build()
                .expect("desktop dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime
            .render(window_id)
            .expect("desktop dev application should render");
        let semantics = runtime
            .semantics(window_id)
            .expect("desktop dev application semantics should exist");
        let shell = semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Tabs && node.name.as_deref() == Some("SUI demo browser")
            })
            .expect("desktop dev shell tab semantics should exist");
        assert_eq!(
            shell.value,
            Some(SemanticsValue::Text(WIDGET_BOOK_TAB_LABEL.to_string()))
        );
    }

    #[test]
    fn hdr_validation_surface_debug_capture_exports_intermediate_artifacts() -> Result<()> {
        let options = WindowRenderOptions::new(true, 1.0)
            .with_color_management_mode(WindowColorManagementMode::PreferHdr)
            .with_output_color_primaries(WindowOutputColorPrimaries::DisplayP3)
            .with_dynamic_range_mode(WindowDynamicRangeMode::HighDynamicRange)
            .with_tone_mapping_mode(WindowToneMappingMode::Automatic)
            .with_system_sdr_content_brightness_enabled(false);
        let app = TestApp::new_no_vsync(move || {
            crate::hdr_validation::build_color_validation_application()
                .with_window_render_options(options)
        })?;
        let window = app.main_window()?;
        let artifact = window.capture_debug_frame(DebugCaptureRequest {
            stage: DebugCaptureStage::HdrIntermediate,
            encoding: DebugCaptureEncoding::Exr,
            sdr_visualization: DebugSdrVisualization::ToneMappedColor,
        })?;
        let DebugCaptureArtifact::HdrLinearRgbaF32(image) = artifact else {
            panic!("expected HDR debug capture artifact");
        };

        let max_channel = image
            .pixels()
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let artifact_dir = unique_debug_artifact_dir("color-validation");
        write_hdr_exr(&image, artifact_dir.join("hdr-intermediate.exr"))?;
        hdr_luminance_heatmap(&image)?.write_png(artifact_dir.join("luminance-map.png"))?;
        hdr_headroom_heatmap(&image, 1.0)?.write_png(artifact_dir.join("headroom-map.png"))?;
        hdr_clip_mask(&image, 1.0)?.write_png(artifact_dir.join("clip-mask.png"))?;

        let diagnostics = sui::diagnostics::window_output_diagnostics(window.id())
            .expect("output diagnostics should be published for visible HDR debug capture");
        std::fs::write(
            artifact_dir.join("output-diagnostics.txt"),
            format!(
                "supports_hdr={}
native_hdr_presentation_supported={}
preferred_dynamic_range={:?}
requested_color_management_mode={:?}
requested_output_primaries={:?}
requested_dynamic_range_mode={:?}
requested_tone_mapping_mode={:?}
requested_sdr_content_brightness_nits={:.0}
active_output_strategy={:?}
notes={}
",
                diagnostics.display_capabilities.supports_hdr,
                diagnostics
                    .display_capabilities
                    .native_hdr_presentation_supported,
                diagnostics.display_capabilities.preferred_dynamic_range,
                diagnostics.requested_color_management_mode,
                diagnostics.requested_output_primaries,
                diagnostics.requested_dynamic_range_mode,
                diagnostics.requested_tone_mapping_mode,
                diagnostics.requested_sdr_content_brightness_nits,
                diagnostics.active_output_strategy,
                diagnostics.display_capabilities.notes,
            ),
        )
        .expect("write output diagnostics artifact");

        let final_artifact = window.capture_debug_frame(DebugCaptureRequest {
            stage: DebugCaptureStage::FinalComposed,
            encoding: DebugCaptureEncoding::Exr,
            sdr_visualization: DebugSdrVisualization::ToneMappedColor,
        })?;
        let intermediate_max_channel = max_channel;
        let intermediate_max_luminance = image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|rgba| rgba[0] * 0.2126 + rgba[1] * 0.7152 + rgba[2] * 0.0722)
            .fold(f32::NEG_INFINITY, f32::max);
        let (final_max_channel, final_max_luminance, final_artifact_kind) = match final_artifact {
            DebugCaptureArtifact::HdrLinearRgbaF32(final_image) => {
                write_hdr_exr(&final_image, artifact_dir.join("final-composed.exr"))?;
                hdr_luminance_heatmap(&final_image)?
                    .write_png(artifact_dir.join("final-luminance-map.png"))?;
                let max_channel = final_image
                    .pixels()
                    .iter()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max);
                let max_luminance = final_image
                    .pixels()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|rgba| rgba[0] * 0.2126 + rgba[1] * 0.7152 + rgba[2] * 0.0722)
                    .fold(f32::NEG_INFINITY, f32::max);
                (max_channel, max_luminance, "hdr")
            }
            DebugCaptureArtifact::SdrRgba8(final_image) => {
                Screenshot::new(
                    final_image.width(),
                    final_image.height(),
                    final_image.into_pixels(),
                )?
                .write_png(artifact_dir.join("final-composed.png"))?;
                (1.0, 1.0, "sdr")
            }
        };
        std::fs::write(
            artifact_dir.join("capture-metrics.txt"),
            format!(
                "intermediate_max_channel={intermediate_max_channel}
intermediate_max_luminance={intermediate_max_luminance}
final_artifact_kind={final_artifact_kind}
final_max_channel={final_max_channel}
final_max_luminance={final_max_luminance}
"
            ),
        )
        .expect("write capture metrics artifact");

        assert!(artifact_dir.join("hdr-intermediate.exr").exists());
        assert!(artifact_dir.join("luminance-map.png").exists());
        assert!(artifact_dir.join("headroom-map.png").exists());
        assert!(artifact_dir.join("clip-mask.png").exists());
        assert!(artifact_dir.join("output-diagnostics.txt").exists());
        assert!(artifact_dir.join("capture-metrics.txt").exists());
        assert!(
            artifact_dir.join("final-composed.exr").exists()
                || artifact_dir.join("final-composed.png").exists()
        );
        assert!(
            max_channel > 1.0,
            "expected HDR validation surface to emit >1.0 scene-linear values, got max_channel={max_channel}; artifacts at {}",
            artifact_dir.display()
        );
        assert!(
            final_max_channel >= 1.0,
            "expected final composed capture to remain valid, got final_max_channel={final_max_channel}; artifacts at {}",
            artifact_dir.display()
        );

        Ok(())
    }

    #[test]
    fn hdr_validation_surface_scroll_reveals_overbright_hdr_probes() -> Result<()> {
        let options = WindowRenderOptions::new(true, 1.0)
            .with_color_management_mode(WindowColorManagementMode::PreferHdr)
            .with_output_color_primaries(WindowOutputColorPrimaries::DisplayP3)
            .with_dynamic_range_mode(WindowDynamicRangeMode::HighDynamicRange)
            .with_tone_mapping_mode(WindowToneMappingMode::Automatic)
            .with_system_sdr_content_brightness_enabled(false);
        let app = TestApp::new_no_vsync(move || {
            crate::hdr_validation::build_color_validation_application()
                .with_window_render_options(options)
        })?;
        let window = app.main_window()?;
        let scroll = window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::hdr_validation::COLOR_VALIDATION_SCROLL_NAME);
        scroll.scroll_pixels(Vector::new(0.0, -240.0))?;

        let artifact = window.capture_debug_frame(DebugCaptureRequest {
            stage: DebugCaptureStage::HdrIntermediate,
            encoding: DebugCaptureEncoding::Exr,
            sdr_visualization: DebugSdrVisualization::ToneMappedColor,
        })?;
        let DebugCaptureArtifact::HdrLinearRgbaF32(image) = artifact else {
            panic!("expected HDR debug capture artifact after scrolling");
        };

        let max_luminance = image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|rgba| rgba[0] * 0.2126 + rgba[1] * 0.7152 + rgba[2] * 0.0722)
            .fold(f32::NEG_INFINITY, f32::max);

        assert!(
            max_luminance > 1.0,
            "expected scrolled HDR validation surface to expose overbright probes, got max_luminance={max_luminance}"
        );
        Ok(())
    }

    #[test]
    fn controls_have_unique_names_with_settings_over_the_hdr_page() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, HDR_VALIDATION_TAB_LABEL)?;
        open_dev_shell_settings(&window)?;
        let snapshot = window.snapshot()?;

        let mut seen = std::collections::HashMap::<_, usize>::new();
        for node in &snapshot.accessibility.nodes {
            let control = matches!(
                node.role,
                SemanticsRole::Button
                    | SemanticsRole::CheckBox
                    | SemanticsRole::ComboBox
                    | SemanticsRole::Slider
                    | SemanticsRole::SpinBox
                    | SemanticsRole::Switch
                    | SemanticsRole::ColorSwatch
            );
            if control && let Some(name) = &node.name {
                *seen
                    .entry((format!("{:?}", node.role), name.as_str()))
                    .or_default() += 1;
            }
        }
        let duplicates = seen
            .into_iter()
            .filter(|(_, count)| *count > 1)
            .map(|((role, name), count)| format!("{count} × {role} {name:?}"))
            .collect::<Vec<_>>();
        assert!(duplicates.is_empty(), "{duplicates:#?}");
        // Settings' copies of the page's controls say where they are.
        find_named_node(&snapshot, SemanticsRole::ComboBox, TONE_MAPPING_MODE_NAME);
        find_named_node(
            &snapshot,
            SemanticsRole::ComboBox,
            &in_settings(TONE_MAPPING_MODE_NAME),
        );
        Ok(())
    }

    #[test]
    fn closing_a_tab_finishes_the_slide_on_the_last_display_frame() -> Result<()> {
        let shell = DevBrowserShell::with_initial_demo(
            WindowRenderOptions::new(true, 1.0),
            Some(WIDGET_BOOK_TAB_LABEL),
        );
        let editor = shell
            .demos
            .iter()
            .position(|demo| demo.title == THEME_EDITOR_TAB_LABEL)
            .unwrap();
        shell.state.open_demo(editor);
        let mut runtime = finish_dev_application(shell.into_root()).build()?;
        let window_id = runtime.window_ids()[0];
        runtime.set_frame_pacing(window_id, sui::FramePacing::Display)?;
        let before = runtime.render(window_id)?;
        let x =
            |output: &RenderOutput, name| find_top_tab_button(&output.semantics, name).bounds.x();
        let first = x(&before, WIDGET_BOOK_TAB_LABEL);
        let second = x(&before, THEME_EDITOR_TAB_LABEL);
        let plus = x(&before, "Open demo");
        let close = find_top_tab_button(&before.semantics, "Close Widget book tab");
        click_runtime_point(&mut runtime, window_id, center_of(close.bounds));
        runtime.render(window_id)?;

        // The desktop prepares each frame one refresh before it reaches the screen.
        let mut display_frame = |presentation: f64| -> Result<RenderOutput> {
            runtime.tick(presentation - 1.0 / 60.0);
            for event in runtime.begin_animation_frame(window_id, presentation)? {
                runtime.handle_event(window_id, event)?;
            }
            assert!(runtime.needs_render(window_id)?);
            runtime.render(window_id)
        };
        let duration = DefaultTheme::default().motion.exit_spec().duration();
        let mid = display_frame(duration * 0.5)?;
        let moving = x(&mid, THEME_EDITOR_TAB_LABEL);
        assert!(first < moving && moving < second);
        assert!(x(&mid, "Open demo") < plus);

        let end = display_frame(duration + 0.001)?;
        assert!(!runtime.has_pending_animation_frames(window_id)?);
        assert_eq!(x(&end, THEME_EDITOR_TAB_LABEL), first);
        assert!((x(&end, "Open demo") - (plus - (second - first))).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn closing_a_tab_moves_the_open_button_after_the_remaining_tabs() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, THEME_EDITOR_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name("Open demo")
            .click()?;
        open_dev_shell_demo(&window, WIDGET_BOOK_TAB_LABEL)?;
        let open_button = |snapshot: &WindowSnapshot| {
            find_named_node(snapshot, SemanticsRole::Button, "Open demo").bounds
        };
        let before = open_button(&window.snapshot()?);

        window
            .get_by_role(SemanticsRole::Button)
            .with_name("Close Widget book tab")
            .click()?;
        app.settle_animations()?;
        window.run_until_idle()?;

        let snapshot = window.snapshot()?;
        let after = open_button(&snapshot);
        let tab = find_named_node(&snapshot, SemanticsRole::Button, THEME_EDITOR_TAB_LABEL).bounds;
        assert!(
            after.x() > tab.max_x() && after.x() < tab.max_x() + 24.0,
            "the open button follows the remaining tab: {after:?}, tab {tab:?}"
        );
        // It is drawn there too, not left where it was.
        let center = |rect: Rect| {
            Rect::new(
                rect.x() + rect.width() * 0.5,
                rect.y() + rect.height() * 0.5,
                1.0,
                1.0,
            )
        };
        let screenshot = window.capture_screenshot()?;
        let background = sample_pixel(
            &screenshot,
            Rect::new(after.max_x() + 8.0, after.y() + 2.0, 1.0, 1.0),
            &snapshot,
        )?;
        assert_eq!(
            sample_pixel(&screenshot, center(before), &snapshot)?,
            background,
            "nothing is left where the button was"
        );
        assert_ne!(
            sample_pixel(&screenshot, center(after), &snapshot)?,
            background,
            "the button's glyph is where it went"
        );
        Ok(())
    }

    #[test]
    fn settings_groups_every_render_option() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;
        let named = |name: &str| -> Result<bool> {
            Ok(window
                .snapshot()?
                .accessibility
                .nodes
                .iter()
                .any(|node| node.name.as_deref() == Some(name)))
        };

        for name in [
            DISPLAY_SECTION_NAME,
            TEXT_SECTION_NAME,
            SHAPES_SECTION_NAME,
            DEVELOPER_SECTION_NAME,
            OUTPUT_ROW_NAME,
            SDR_WHITE_ROW_NAME,
            HDR_THEME_ROW_NAME,
            OPEN_HDR_VALIDATION_LABEL,
            PERFORMANCE_OVERLAY_LABEL,
            RESET_LABEL,
        ] {
            assert!(named(name)?, "Settings shows {name:?}");
        }
        for label in [
            COLOR_MANAGEMENT_MODE_NAME,
            OUTPUT_PRIMARIES_NAME,
            DYNAMIC_RANGE_MODE_NAME,
            TONE_MAPPING_MODE_NAME,
            SDR_CONTENT_BRIGHTNESS_NAME,
            USE_SYSTEM_SDR_BRIGHTNESS_LABEL,
            HDR_THEME_MODE_NAME,
            TEXT_COMPOSITING_NAME,
            TEXT_COVERAGE_POLICY_NAME,
            TEXT_HINTING_LABEL,
            TEXT_HINTING_MAX_PPEM_NAME,
            STEM_DARKENING_LABEL,
            OPTICAL_CENTERING_LABEL,
            FEATHERING_LABEL,
        ] {
            assert!(named(&in_settings(label))?, "Settings shows {label:?}");
        }

        // Settings that only matter with another one show with it.
        for label in [
            TEXT_COVERAGE_GAMMA_NAME,
            STEM_DARKENING_AMOUNT_NAME,
            STEM_DARKENING_MAX_PPEM_NAME,
        ] {
            assert!(
                !named(&in_settings(label))?,
                "{label:?} waits for the setting it depends on"
            );
        }
        choose_in_settings(&window, TEXT_COMPOSITING_NAME, 1)?;
        let changed = sui::window_render_settings(window.id()).unwrap();
        assert_eq!(changed.text_compositing, sui::TextCompositing::Srgb);
        assert_eq!(
            changed.options.text_coverage_policy,
            WindowTextCoveragePolicy::Linear
        );
        // Linear, then Perceptual, then Gamma.
        choose_in_settings(&window, TEXT_COVERAGE_POLICY_NAME, 2)?;
        assert_eq!(
            sui::window_render_settings(window.id())
                .unwrap()
                .text_compositing,
            sui::TextCompositing::Srgb
        );
        assert!(named(&in_settings(TEXT_COVERAGE_GAMMA_NAME))?);
        assert!(matches!(
            sui::window_render_options(window.id()).map(|options| options.text_coverage_policy),
            Some(WindowTextCoveragePolicy::Gamma(_))
        ));
        Ok(())
    }

    #[test]
    fn settings_toggle_controls_live_performance_overlay() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        set_window_scene_statistics_detail_mode(
            window.id(),
            SceneStatisticsDetailMode::Lightweight,
        );
        open_dev_shell_settings(&window)?;
        let overlay_shown = |window: &TestWindow| -> Result<bool> {
            Ok(window.snapshot()?.accessibility.nodes.iter().any(|node| {
                node.role == SemanticsRole::GenericContainer
                    && node.name.as_deref() == Some("Live performance overlay")
            }))
        };
        assert!(
            !overlay_shown(&window)?,
            "live performance overlay should be hidden by default"
        );

        reveal_in_settings(&window, SemanticsRole::Switch, PERFORMANCE_OVERLAY_LABEL)?;
        let switch = window
            .get_by_role(SemanticsRole::Switch)
            .with_name(PERFORMANCE_OVERLAY_LABEL);
        switch.click()?;
        window
            .root()
            .dispatch_event(Event::Window(WindowEvent::RedrawRequested))?;
        assert!(
            overlay_shown(&window)?,
            "the settings switch should show the live performance overlay"
        );
        assert_eq!(
            window_scene_statistics_detail_mode(window.id()),
            SceneStatisticsDetailMode::Detailed,
            "visible live performance overlay should enable detailed frame diagnostics"
        );

        switch.click()?;
        window
            .root()
            .dispatch_event(Event::Window(WindowEvent::RedrawRequested))?;
        assert!(
            !overlay_shown(&window)?,
            "the settings switch should hide the live performance overlay"
        );
        assert_eq!(
            window_scene_statistics_detail_mode(window.id()),
            SceneStatisticsDetailMode::Lightweight,
            "hiding the overlay should release the detailed frame diagnostics mode it enabled"
        );
        Ok(())
    }

    #[test]
    fn settings_reset_restores_the_defaults() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;

        let stem_darkening_name = in_settings(STEM_DARKENING_LABEL);
        reveal_in_settings(&window, SemanticsRole::Switch, &stem_darkening_name)?;
        window
            .get_by_role(SemanticsRole::Switch)
            .with_name(&stem_darkening_name)
            .click()?;
        assert!(matches!(
            sui::window_render_options(window.id()).map(|options| options.stem_darkening),
            Some(WindowStemDarkening::Enabled { .. })
        ));

        reveal_in_settings(&window, SemanticsRole::Button, RESET_LABEL)?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(RESET_LABEL)
            .click()?;
        assert_eq!(
            sui::window_render_options(window.id()),
            Some(default_render_options().clamped())
        );
        let stem_darkening = find_named_node(
            &window.snapshot()?,
            SemanticsRole::Switch,
            &stem_darkening_name,
        );
        assert_eq!(stem_darkening.state.checked, Some(ToggleState::Unchecked));
        Ok(())
    }

    #[test]
    fn settings_controls_repaint_when_theme_changes() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;
        let brightness_name = in_settings(SDR_CONTENT_BRIGHTNESS_NAME);
        reveal_in_settings(&window, SemanticsRole::SpinBox, &brightness_name)?;

        let light_snapshot = window.snapshot()?;
        let brightness = find_named_node(&light_snapshot, SemanticsRole::SpinBox, &brightness_name);
        let probe = Rect::new(
            brightness.bounds.x() + 8.0,
            brightness.bounds.y() + brightness.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let light_pixel = sample_pixel(&window.capture_screenshot()?, probe, &light_snapshot)?;

        select_dev_theme(&window, DevThemeChoice::Dark)?;

        let dark_snapshot = window.snapshot()?;
        let dark_pixel = sample_pixel(&window.capture_screenshot()?, probe, &dark_snapshot)?;

        assert_ne!(
            light_pixel, dark_pixel,
            "expected the settings number input surface to repaint after the theme changes"
        );
        Ok(())
    }

    /// A page shows the same after the window's scope switches to a theme
    /// as when it is built in that theme. The scope alone restyles it: the
    /// styles, fills and colors a page makes from the theme follow it, and
    /// nothing asks for the window to be laid out again.
    #[test]
    fn dev_shell_page_switched_to_a_theme_matches_one_built_in_it() -> Result<()> {
        // Tall enough for the widget book to show the size presets of its
        // first stories, which are built from the theme.
        const SIZE: Size = Size::new(1200.0, 1800.0);
        let open = |title: &'static str, dark_from_the_start: bool| -> Result<_> {
            let shell = DevBrowserShell::with_initial_demo(default_render_options(), Some(title));
            let state = shell.state.clone();
            if dark_from_the_start {
                state.choose_theme(DevThemeChoice::Dark);
            }
            let app = TestApp::from_runtime(finish_dev_application(shell.into_root()).build()?)?;
            let window = app.main_window()?;
            window.dispatch_event_now(Event::Window(WindowEvent::Resized(SIZE)))?;
            window.run_until_idle()?;
            Ok((app, state))
        };
        for title in [
            WIDGET_BOOK_TAB_LABEL,
            THEME_EDITOR_TAB_LABEL,
            TEXT_RENDERING_TAB_LABEL,
            LAYOUT_TAB_LABEL,
            DRAG_DROP_TAB_LABEL,
            PAINT_TAB_LABEL,
            VECTOR_EDITOR_TAB_LABEL,
            COMMAND_DEMO_TAB_LABEL,
        ] {
            let switched = {
                let (app, state) = open(title, false)?;
                let window = app.main_window()?;
                // The page is painted in the light theme first.
                let _ = window.capture_screenshot()?;
                state.choose_theme(DevThemeChoice::Dark);
                window.run_until_idle()?;
                window.capture_screenshot()?
            };
            let built = {
                let (app, _) = open(title, true)?;
                app.main_window()?.capture_screenshot()?
            };
            assert_eq!(
                (switched.width(), switched.height()),
                (built.width(), built.height())
            );
            // Two windows may round a blended channel one step apart, as the
            // screenshot comparisons of `sui_testing` allow.
            let differing = switched
                .pixels()
                .iter()
                .zip(built.pixels())
                .filter(|(switched, built)| switched.abs_diff(**built) > 1)
                .count();
            assert_eq!(
                differing, 0,
                "{title} differs after a live switch to the dark theme from the page built in it"
            );
        }
        Ok(())
    }

    #[test]
    fn dev_shell_scroll_bars_repaint_when_theme_changes() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window.dispatch_event_now(Event::Window(WindowEvent::Resized(Size::new(
            1100.0, 360.0,
        ))))?;
        open_dev_shell_settings(&window)?;

        let light_snapshot = window.snapshot()?;
        let picker_scroll_bar = find_named_node(
            &light_snapshot,
            SemanticsRole::Slider,
            DEV_SHELL_PICKER_SCROLL_BAR_NAME,
        );
        let settings_scroll_bar = find_named_node(
            &light_snapshot,
            SemanticsRole::Slider,
            SETTINGS_SCROLL_BAR_NAME,
        );
        let picker_probe = Rect::new(
            picker_scroll_bar.bounds.x() + picker_scroll_bar.bounds.width() * 0.5,
            picker_scroll_bar.bounds.y() + picker_scroll_bar.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let settings_probe = Rect::new(
            settings_scroll_bar.bounds.x() + settings_scroll_bar.bounds.width() * 0.5,
            settings_scroll_bar.bounds.y() + settings_scroll_bar.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let light_frame = window.capture_screenshot()?;
        let light_picker_pixel = sample_pixel(&light_frame, picker_probe, &light_snapshot)?;
        let light_settings_pixel = sample_pixel(&light_frame, settings_probe, &light_snapshot)?;

        select_dev_theme(&window, DevThemeChoice::Dark)?;

        let dark_snapshot = window.snapshot()?;
        let dark_frame = window.capture_screenshot()?;
        let dark_picker_pixel = sample_pixel(&dark_frame, picker_probe, &dark_snapshot)?;
        let dark_settings_pixel = sample_pixel(&dark_frame, settings_probe, &dark_snapshot)?;

        assert_ne!(
            light_picker_pixel, dark_picker_pixel,
            "expected the demo picker scroll bar to repaint after the theme changes"
        );
        assert_ne!(
            light_settings_pixel, dark_settings_pixel,
            "expected the settings scroll bar to repaint after the theme changes"
        );
        Ok(())
    }

    #[test]
    fn widget_book_controls_repaint_when_theme_changes() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, WIDGET_BOOK_TAB_LABEL)?;
        let gallery = window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::widget_book::GALLERY_SCROLL_NAME);
        scroll_story_until_visible(&window, &gallery, SemanticsRole::Button, "Download", 240)?;

        let light_snapshot = window.snapshot()?;
        let button = find_named_node(&light_snapshot, SemanticsRole::Button, "Download");
        // Probe the neutral stage just beside the button, which must follow
        // the scheme.
        let probe = Rect::new(
            button.bounds.x() - 6.0,
            button.bounds.y() + button.bounds.height() * 0.5,
            1.0,
            1.0,
        );
        let light_pixel = sample_pixel(&window.capture_screenshot()?, probe, &light_snapshot)?;

        select_dev_theme(&window, DevThemeChoice::Dark)?;

        let dark_snapshot = window.snapshot()?;
        let dark_pixel = sample_pixel(&window.capture_screenshot()?, probe, &dark_snapshot)?;

        assert_ne!(
            light_pixel, dark_pixel,
            "expected the widget book stage beside the button to repaint after the theme changes"
        );
        Ok(())
    }

    #[test]
    fn settings_hdr_theme_row_shows_the_mode_widgets_preview() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_settings(&window)?;

        let mode = crate::hdr_theme_mode::hdr_theme_mode();
        let select = semantic_text_value(
            &window,
            SemanticsRole::ComboBox,
            &in_settings(HDR_THEME_MODE_NAME),
        );
        assert_eq!(select, hdr_theme_mode_label(mode));
        let row = semantic_text_value(&window, SemanticsRole::GenericContainer, HDR_THEME_ROW_NAME);
        assert!(row.starts_with(hdr_theme_mode_label(mode)), "{row}");
        Ok(())
    }

    fn drag_pointer(window: &TestWindow, from: Point, to: Point) -> Result<()> {
        drag_pointer_with_samples(window, from, to, 1).map(|_| ())
    }

    fn wait_for_frame_advance(
        window: &TestWindow,
        previous_frame_index: u64,
        timeout: Duration,
    ) -> Result<Option<WindowPerformanceSnapshot>> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            window.run_until_idle()?;
            let performance = window.performance_snapshot()?;
            if performance.frame_index > previous_frame_index {
                return Ok(Some(performance));
            }

            if std::time::Instant::now() >= deadline {
                return Ok(None);
            }

            thread::sleep(Duration::from_millis(16));
        }
    }

    fn latest_published_frame(window: &TestWindow) -> Result<WindowPerformanceSnapshot> {
        window_performance_snapshot(window.id()).ok_or_else(|| {
            sui::Error::new(format!(
                "window {} does not have a published performance snapshot yet",
                window.id().get()
            ))
        })
    }

    fn ensure_live_overlay_detail_mode(window: &TestWindow) -> Result<()> {
        if window_scene_statistics_detail_mode(window.id()) != SceneStatisticsDetailMode::Detailed {
            set_window_scene_statistics_detail_mode(
                window.id(),
                SceneStatisticsDetailMode::Detailed,
            );
        }

        window
            .root()
            .dispatch_event(Event::Window(WindowEvent::RedrawRequested))?;
        assert_eq!(
            window_scene_statistics_detail_mode(window.id()),
            SceneStatisticsDetailMode::Detailed,
            "expected live performance diagnostics to run in detailed mode"
        );
        Ok(())
    }

    fn click_pointer(window: &TestWindow, position: Point) -> Result<()> {
        let root = window.root();

        root.dispatch_event(Event::Pointer(PointerEvent::new(
            PointerEventKind::Move,
            position,
        )))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        root.dispatch_event(Event::Pointer(down))?;

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.button = Some(PointerButton::Primary);
        root.dispatch_event(Event::Pointer(up)).map(|_| ())
    }

    fn scroll_pointer(window: &TestWindow, position: Point, delta: Vector) -> Result<()> {
        let root = window.root();

        root.dispatch_event(Event::Pointer(PointerEvent::new(
            PointerEventKind::Move,
            position,
        )))?;

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, position);
        scroll.scroll_delta = Some(sui::ScrollDelta::Pixels(delta));
        root.dispatch_event(Event::Pointer(scroll)).map(|_| ())
    }

    fn drag_pointer_with_samples(
        window: &TestWindow,
        from: Point,
        to: Point,
        steps: usize,
    ) -> Result<Vec<WindowPerformanceSnapshot>> {
        assert!(steps > 0, "drag steps must be greater than zero");

        let root = window.root();

        root.dispatch_event(Event::Pointer(PointerEvent::new(
            PointerEventKind::Move,
            from,
        )))?;

        let mut down = PointerEvent::new(PointerEventKind::Down, from);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        root.dispatch_event(Event::Pointer(down))?;

        let mut samples = Vec::with_capacity(steps);
        let total_delta = to - from;
        let mut previous = from;
        for step in 1..=steps {
            let progress = step as f32 / steps as f32;
            let position = Point::new(
                from.x + (total_delta.x * progress),
                from.y + (total_delta.y * progress),
            );
            let mut moved = PointerEvent::new(PointerEventKind::Move, position);
            moved.buttons = PointerButtons::new(1);
            moved.delta = position - previous;
            root.dispatch_event(Event::Pointer(moved))?;
            samples.push(window.performance_snapshot()?);
            previous = position;
        }

        let mut up = PointerEvent::new(PointerEventKind::Up, to);
        up.button = Some(PointerButton::Primary);
        root.dispatch_event(Event::Pointer(up)).map(|_| samples)
    }

    fn find_named_node(
        snapshot: &WindowSnapshot,
        role: SemanticsRole,
        name: &str,
    ) -> SemanticsNode {
        let matches = snapshot
            .accessibility
            .nodes
            .iter()
            .filter(|node| node.role == role && node.name.as_deref() == Some(name))
            .cloned()
            .collect::<Vec<_>>();

        match matches.as_slice() {
            [node] => node.clone(),
            [] => panic!("missing semantics node {:?} named {:?}", role, name),
            _ => panic!(
                "expected exactly one semantics node {:?} named {:?}, found {}",
                role,
                name,
                matches.len()
            ),
        }
    }

    fn find_picker_button(nodes: &[SemanticsNode], name: &str) -> SemanticsNode {
        let matches = nodes
            .iter()
            .filter(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(name)
                    && node.bounds.y() >= DEV_SHELL_TOOLBAR_HEIGHT
            })
            .cloned()
            .collect::<Vec<_>>();

        match matches.as_slice() {
            [node] => node.clone(),
            [] => panic!("missing picker button named {name:?}"),
            _ => panic!(
                "expected exactly one picker button named {name:?}, found {}",
                matches.len()
            ),
        }
    }

    fn find_top_tab_button(nodes: &[SemanticsNode], name: &str) -> SemanticsNode {
        let matches = nodes
            .iter()
            .filter(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some(name)
                    && node.bounds.y() < DEV_SHELL_TOOLBAR_HEIGHT
            })
            .cloned()
            .collect::<Vec<_>>();

        match matches.as_slice() {
            [node] => node.clone(),
            [] => panic!("missing top tab button named {name:?}"),
            _ => panic!(
                "expected exactly one top tab button named {name:?}, found {}",
                matches.len()
            ),
        }
    }

    fn top_tab_indicator_rect(tab: Rect) -> Rect {
        let theme = DefaultTheme::default();
        let padding = theme.metrics.tab_padding;
        let thickness = theme.interaction.active_indicator_thickness;
        Rect::new(
            tab.x() + padding.left,
            tab.max_y() - thickness,
            (tab.width() - padding.left - padding.right).max(0.0),
            thickness,
        )
    }

    fn dev_shell_indicator_rect(output: &RenderOutput) -> Rect {
        let theme = DefaultTheme::default();
        let toolbar_region = Rect::new(
            0.0,
            0.0,
            output.frame.viewport.width,
            DEV_SHELL_TOOLBAR_HEIGHT,
        );
        let matches =
            solid_fill_bounds_for_color_in_rect(output, theme.palette.accent, toolbar_region)
                .into_iter()
                .filter(|rect| rect.height() <= 4.0 && rect.y() < DEV_SHELL_TOOLBAR_HEIGHT)
                .collect::<Vec<_>>();

        match matches.as_slice() {
            [rect] => *rect,
            [] => panic!("missing dev shell tab indicator"),
            _ => panic!("expected one dev shell tab indicator, found {matches:?}"),
        }
    }

    /// The dev shell's theme select, which must show `choice`.
    fn theme_select_node(nodes: &[SemanticsNode], choice: DevThemeChoice) -> SemanticsNode {
        let matches = nodes
            .iter()
            .filter(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(DEV_SHELL_THEME_SELECT_NAME)
            })
            .collect::<Vec<_>>();

        let select = match matches.as_slice() {
            [node] => (*node).clone(),
            [] => panic!("missing theme select semantics node"),
            _ => panic!("expected exactly one theme select, found {}", matches.len()),
        };

        assert_eq!(
            select.value,
            Some(SemanticsValue::Text(choice.label().to_string())),
            "theme select should show the active theme"
        );
        select
    }

    /// Picks `choice` in the dev shell's theme select, as assistive
    /// technology would.
    fn select_dev_theme(window: &TestWindow, choice: DevThemeChoice) -> Result<()> {
        let snapshot = window.snapshot()?;
        let select = find_named_node(
            &snapshot,
            SemanticsRole::ComboBox,
            DEV_SHELL_THEME_SELECT_NAME,
        );
        window
            .root()
            .dispatch_event(Event::Semantics(sui::SemanticsEvent::new(
                select.id,
                sui::SemanticsActionRequest::SetValue(SemanticsValue::Text(
                    choice.label().to_string(),
                )),
            )))?;
        window.run_until_idle()
    }

    fn center_of(bounds: Rect) -> Point {
        Point::new(
            bounds.x() + bounds.width() * 0.5,
            bounds.y() + bounds.height() * 0.5,
        )
    }

    fn click_runtime_point(runtime: &mut Runtime, window_id: WindowId, position: Point) {
        runtime
            .handle_event(
                window_id,
                Event::Pointer(PointerEvent::new(PointerEventKind::Move, position)),
            )
            .expect("pointer move should dispatch");

        let mut down = PointerEvent::new(PointerEventKind::Down, position);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("pointer down should dispatch");

        let mut up = PointerEvent::new(PointerEventKind::Up, position);
        up.button = Some(PointerButton::Primary);
        runtime
            .handle_event(window_id, Event::Pointer(up))
            .expect("pointer up should dispatch");
    }

    fn press_runtime_key(runtime: &mut Runtime, window_id: WindowId, key: &str) {
        runtime
            .handle_event(
                window_id,
                Event::Keyboard(KeyboardEvent::new(key, KeyState::Pressed)),
            )
            .expect("key press should dispatch");
        runtime
            .handle_event(
                window_id,
                Event::Keyboard(KeyboardEvent::new(key, KeyState::Released)),
            )
            .expect("key release should dispatch");
    }

    fn dispatch_ready_events(runtime: &mut Runtime) -> usize {
        let ready = runtime.drain_ready_events();
        let count = ready.len();
        for (ready_window_id, event) in ready {
            runtime
                .handle_event(ready_window_id, event)
                .expect("ready event should dispatch");
        }
        count
    }

    fn settle_runtime_animations(runtime: &mut Runtime, window_id: WindowId) {
        runtime.tick(DefaultTheme::default().motion.focus_duration() + 0.01);
        dispatch_ready_events(runtime);
        runtime
            .render(window_id)
            .expect("runtime should render after settling animations");
    }

    fn contains_approx_color(colors: &[Color], expected: Color) -> bool {
        const CHANNEL_TOLERANCE: f32 = 1.0 / 255.0;

        colors.iter().any(|color| {
            color.space == expected.space
                && (color.red - expected.red).abs() <= CHANNEL_TOLERANCE
                && (color.green - expected.green).abs() <= CHANNEL_TOLERANCE
                && (color.blue - expected.blue).abs() <= CHANNEL_TOLERANCE
                && (color.alpha - expected.alpha).abs() <= CHANNEL_TOLERANCE
        })
    }

    fn assert_dev_shell_active_tab(window: &TestWindow, title: &str) -> Result<()> {
        let snapshot = window.snapshot()?;
        let shell = find_named_node(&snapshot, SemanticsRole::Tabs, "SUI demo browser");
        assert_eq!(
            shell.value,
            Some(SemanticsValue::Text(title.to_string())),
            "expected dev shell active tab to be {title:?}"
        );
        Ok(())
    }

    fn open_dev_shell_demo(window: &TestWindow, title: &str) -> Result<()> {
        // New stories can push cards below the picker viewport. Exercise the
        // same scroll-and-click path a user needs instead of clicking clipped
        // semantics bounds outside the scroll view.
        for _ in 0..8 {
            let snapshot = window.snapshot()?;
            let card = find_named_node(&snapshot, SemanticsRole::Button, title);
            let picker = find_named_node(
                &snapshot,
                SemanticsRole::ScrollView,
                DEV_SHELL_PICKER_SCROLL_NAME,
            );
            let card_y = card.bounds.y() + card.bounds.height() * 0.5;
            if card_y > picker.bounds.y() && card_y < picker.bounds.max_y() {
                window
                    .get_by_role(SemanticsRole::Button)
                    .with_name(title)
                    .click()?;
                return assert_dev_shell_active_tab(window, title);
            }
            let picker_y = picker.bounds.y() + picker.bounds.height() * 0.5;
            window
                .get_by_role(SemanticsRole::ScrollView)
                .with_name(DEV_SHELL_PICKER_SCROLL_NAME)
                .scroll_pixels(Vector::new(0.0, picker_y - card_y))?;
        }
        panic!("demo card {title:?} did not scroll into the picker viewport");
    }

    /// Scroll Settings until the control `name` is in view.
    fn reveal_in_settings(window: &TestWindow, role: SemanticsRole, name: &str) -> Result<()> {
        let scroll = window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(SETTINGS_SCROLL_NAME);
        let visible = |snapshot: &WindowSnapshot| {
            let nodes = &snapshot.accessibility.nodes;
            let control = nodes
                .iter()
                .find(|node| node.role == role && node.name.as_deref() == Some(name));
            let viewport = nodes.iter().find(|node| {
                node.role == SemanticsRole::ScrollView
                    && node.name.as_deref() == Some(SETTINGS_SCROLL_NAME)
            });
            control.zip(viewport).is_some_and(|(control, viewport)| {
                visible_area_ratio(control.bounds, viewport.bounds) >= 0.99
            })
        };
        for _ in 0..40 {
            if visible(&window.snapshot()?) {
                return Ok(());
            }
            scroll.scroll_pixels(Vector::new(0.0, -80.0))?;
        }
        Err(sui::Error::new(format!(
            "failed to scroll {role:?} named {name:?} into Settings"
        )))
    }

    /// The accessible name of Settings' control labeled `label`.
    fn in_settings(label: &str) -> String {
        Place::Settings.name(label)
    }

    /// Choose the option `steps_down` below the current one in the Settings
    /// select labeled `label`.
    fn choose_in_settings(window: &TestWindow, label: &str, steps_down: usize) -> Result<()> {
        let name = in_settings(label);
        reveal_in_settings(window, SemanticsRole::ComboBox, &name)?;
        window
            .get_by_role(SemanticsRole::ComboBox)
            .with_name(&name)
            .click()?;
        for _ in 0..steps_down {
            window.focused().press("ArrowDown")?;
        }
        window.focused().press("Enter")?;
        window.run_until_idle()
    }

    fn open_dev_shell_settings(window: &TestWindow) -> Result<()> {
        window
            .get_by_role(SemanticsRole::Button)
            .with_name("SUI menu")
            .click()?;
        window
            .get_by_role(SemanticsRole::MenuItem)
            .with_name(SETTINGS_TITLE)
            .click()?;
        window
            .get_by_role(SemanticsRole::Window)
            .with_name(SETTINGS_TITLE)
            .expect()
            .to_be_visible()
    }

    fn semantic_text_value(window: &TestWindow, role: SemanticsRole, name: &str) -> String {
        let snapshot = window
            .snapshot()
            .expect("window snapshot should be available");
        let node = snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| node.role == role && node.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("expected {role:?} named {name:?}"));
        match &node.value {
            Some(SemanticsValue::Text(value)) => value.clone(),
            other => panic!("expected text value for {name:?}, got {other:?}"),
        }
    }

    fn percentile_index(count: usize, percentile: f64) -> usize {
        assert!(count > 0, "percentile requires at least one sample");
        let percentile = percentile.clamp(0.0, 1.0);
        let rank = (count as f64 * percentile).ceil().max(1.0) as usize;
        (rank - 1).min(count - 1)
    }

    #[test]
    fn percentile_index_uses_nearest_rank_without_promoting_p95_to_max() {
        assert_eq!(percentile_index(24, 0.95), 22);
        assert_eq!(percentile_index(1, 0.95), 0);
    }

    #[test]
    fn retained_text_is_a_benchmark_not_a_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        let snapshot = window.snapshot()?;
        assert!(
            snapshot
                .accessibility
                .nodes
                .iter()
                .all(|node| node.name.as_deref() != Some("Retained text")),
            "the picker offers no retained text demo"
        );
        for title in [
            TEXT_RENDERING_TAB_LABEL,
            TEXT_SHAPING_TAB_LABEL,
            TEXT_EDITOR_TAB_LABEL,
        ] {
            window
                .get_by_role(SemanticsRole::Button)
                .with_name(title)
                .expect()
                .to_be_visible()?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "diagnostic benchmark for cold dev-workspace startup and lazy first-page opening"]
    fn dev_workspace_page_open_current_status_benchmark() -> Result<()> {
        let startup_started = std::time::Instant::now();
        let app = TestApp::new(|| build_dev_application().build())?;
        let startup_ms = startup_started.elapsed().as_secs_f64() * 1000.0;
        let window = app.main_window()?;

        let layout_started = std::time::Instant::now();
        open_dev_shell_demo(&window, LAYOUT_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(LAYOUT_DEMO_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        let layout_open_ms = layout_started.elapsed().as_secs_f64() * 1000.0;

        window
            .get_by_role(SemanticsRole::Button)
            .with_name("Open demo")
            .click()?;
        let rich_document_started = std::time::Instant::now();
        open_dev_shell_demo(&window, MARKDOWN_RENDER_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(MARKDOWN_RENDER_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        let rich_document_open_ms = rich_document_started.elapsed().as_secs_f64() * 1000.0;

        println!(
            "DEV_WORKSPACE_PAGE_OPEN_BENCHMARK startup_ms={startup_ms:.3} layout_first_open_ms={layout_open_ms:.3} rich_document_first_open_ms={rich_document_open_ms:.3}"
        );
        Ok(())
    }

    #[test]
    fn crt_glass_maps_clicks_to_the_same_character_as_the_flat_screen() -> Result<()> {
        let mut runtime = build_dev_application_with_initial_demo_and_render_options(
            Some(CRT_TAB_LABEL),
            default_render_options(),
        )
        .build()?;
        let id = runtime.window_ids()[0];
        runtime.handle_event(
            id,
            Event::Window(WindowEvent::Resized(Size::new(1280., 900.))),
        )?;
        let frame = runtime.render(id)?;
        let find = |name: &str| {
            frame
                .semantics
                .iter()
                .find(|n| n.name.as_deref() == Some(name))
                .unwrap()
        };
        let editor = find("Terminal buffer").id;
        let scan = center_of(find("SCAN").bounds);
        let bounds = runtime
            .widget_graph(id)?
            .nodes
            .into_iter()
            .find(|node| node.id == editor)
            .unwrap()
            .local_bounds;
        let corner = Point::new(bounds.x() + 2., bounds.y() + 2.);
        assert_ne!(runtime.hit_test(id, corner)?, Some(editor));
        let flat = Point::new(bounds.x() + 36., bounds.y() + 36.);
        let curved = runtime.widget_to_window(id, editor, flat)?.unwrap();
        assert!(curved.x > flat.x + 2. && curved.y > flat.y + 2.);
        let click = |runtime: &mut Runtime, position| -> Result<usize> {
            click_runtime_point(runtime, id, position);
            let frame = runtime.render(id)?;
            assert_eq!(runtime.focused_widget(id)?, Some(editor));
            let node = frame.semantics.iter().find(|n| n.id == editor).unwrap();
            Ok(node.editable_text.as_ref().unwrap().caret_offset)
        };
        let caret = click(&mut runtime, curved)?;
        click_runtime_point(&mut runtime, id, scan);
        runtime.render(id)?;
        assert_eq!(runtime.widget_to_window(id, editor, flat)?, Some(flat));
        assert_eq!(click(&mut runtime, flat)?, caret);
        Ok(())
    }

    #[test]
    fn crt_monitor_filters_a_live_editor_and_keeps_edits_across_tabs() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        let button = |name: &str| window.get_by_role(SemanticsRole::Button).with_name(name);
        let editor = window
            .get_by_role(SemanticsRole::TextInput)
            .with_name("Terminal buffer");
        editor.expect().to_be_hidden()?;
        open_dev_shell_demo(&window, CRT_TAB_LABEL)?;
        let original = semantic_text_value(&window, SemanticsRole::TextInput, "Terminal buffer");
        assert!(original.contains("HELLO, SUI!"));
        let filtered = editor.capture_screenshot()?;
        button("SCAN").click()?;
        let plain = editor.capture_screenshot()?;
        assert!(
            filtered.pixels() != plain.pixels(),
            "SCAN should change the screen"
        );
        editor.expect().to_have_value(&original)?;

        button("CLEAR").click()?;
        editor.expect().to_have_value("")?;
        editor.fill("LIST")?;
        button("Open demo").click()?;
        editor.expect().to_be_hidden()?;
        open_dev_shell_demo(&window, LAYOUT_TAB_LABEL)?;
        button(CRT_TAB_LABEL).click()?;
        editor.expect().to_have_value("LIST")?;
        button("RESET").click()?;
        editor.expect().to_have_value(original)?;
        Ok(())
    }

    #[test]
    fn dev_workspace_registers_layout_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(LAYOUT_TAB_LABEL)
            .expect()
            .to_be_visible()?;
        open_dev_shell_demo(&window, LAYOUT_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(LAYOUT_DEMO_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        Ok(())
    }

    #[cfg(feature = "nodes")]
    #[test]
    fn dev_workspace_registers_comprehensive_nodes_demo() -> Result<()> {
        let mut runtime = build_dev_application_with_initial_demo_and_render_options(
            Some(NODES_TAB_LABEL),
            WindowRenderOptions::new(true, 1.0),
        )
        .build()?;
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let find = |role, name: &str| {
            output
                .semantics
                .iter()
                .find(|node| node.role == role && node.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("missing {role:?} semantic node {name:?}"))
        };
        let shell = find(SemanticsRole::Tabs, "SUI demo browser");
        assert_eq!(
            shell.value,
            Some(SemanticsValue::Text(NODES_TAB_LABEL.to_string()))
        );
        for (role, name) in [
            (SemanticsRole::GenericContainer, NODES_DEMO_NAME),
            (SemanticsRole::Canvas, NODES_MAIN_GRAPH_NAME),
            (SemanticsRole::Canvas, NODES_MINIMAP_NAME),
            (SemanticsRole::Button, NODES_ADD_NODE_BUTTON),
            (SemanticsRole::Text, NODES_INSPECTOR_NAME),
            (SemanticsRole::Text, NODES_LOG_NAME),
        ] {
            assert!(
                !find(role, name).bounds.is_empty(),
                "expected {name:?} to have visible bounds"
            );
        }
        Ok(())
    }

    #[cfg(feature = "nodes")]
    #[test]
    fn nodes_demo_slug_routes_to_feature_gated_workspace() {
        assert_eq!(dev_demo_label_for_slug("nodes"), Some(NODES_TAB_LABEL));
        assert_eq!(
            dev_demo_label_for_slug("node-editor"),
            Some(NODES_TAB_LABEL)
        );
    }

    #[cfg(feature = "nodes")]
    #[test]
    #[ignore = "writes headless nodes-demo visual diagnostics under output/nodes-demo-layout"]
    fn capture_nodes_demo_layout_diagnostics() {
        let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("output")
            .join("nodes-demo-layout");
        fs::create_dir_all(&output).expect("create nodes demo output directory");

        for (slug, size) in [
            ("desktop-1280x720", Size::new(1280.0, 720.0)),
            ("compact-1024x720", Size::new(1024.0, 720.0)),
            ("narrow-800x600", Size::new(800.0, 600.0)),
            ("tall-1280x900", Size::new(1280.0, 900.0)),
        ] {
            let runtime = build_dev_application_with_initial_demo_and_render_options(
                Some(NODES_TAB_LABEL),
                WindowRenderOptions::new(true, 1.0),
            )
            .build()
            .expect("nodes demo runtime");
            let app = TestApp::from_runtime_with_frame_budget(runtime, 3)
                .expect("headless frame-budget harness");
            let window = app.main_window().expect("nodes demo window");
            window
                .dispatch_event_now(Event::Window(WindowEvent::Resized(size)))
                .expect("resize headless nodes demo");
            window.pump_frames(3).expect("pump nodes demo frames");
            window
                .capture_screenshot_now()
                .expect("capture nodes demo screenshot")
                .write_png(output.join(format!("{slug}.png")))
                .expect("write nodes demo screenshot");
            let snapshot = window.snapshot_now().expect("capture nodes demo snapshot");
            fs::write(output.join(format!("{slug}.txt")), format!("{snapshot:#?}"))
                .expect("write nodes demo snapshot");
            if slug == "desktop-1280x720" {
                let group = snapshot
                    .accessibility
                    .nodes
                    .iter()
                    .find(|node| node.name.as_deref() == Some("Brand palette group"))
                    .expect("palette group semantics");
                let select = Point::new(group.bounds.x() + 20.0, group.bounds.max_y() - 20.0);
                let mut down = PointerEvent::new(PointerEventKind::Down, select);
                down.pointer_id = 91;
                down.button = Some(PointerButton::Primary);
                down.buttons = PointerButtons::new(1);
                down.modifiers.control = true;
                window
                    .dispatch_event_now(Event::Pointer(down))
                    .expect("select pipeline group");
                let mut up = PointerEvent::new(PointerEventKind::Up, select);
                up.pointer_id = 91;
                up.button = Some(PointerButton::Primary);
                up.modifiers.control = true;
                window
                    .dispatch_event_now(Event::Pointer(up))
                    .expect("finish pipeline group selection");
                window
                    .pump_frames(3)
                    .expect("paint selected pipeline group");
                window
                    .capture_screenshot_now()
                    .expect("capture selected pipeline group")
                    .write_png(output.join("desktop-1280x720-group-and-child-selected.png"))
                    .expect("write selected pipeline group screenshot");
                let selected = window
                    .snapshot_now()
                    .expect("capture selected pipeline group snapshot");
                for name in ["Brand palette group", "Brand"] {
                    assert!(
                        selected.accessibility.nodes.iter().any(|node| {
                            node.name.as_deref() == Some(name) && node.state.selected
                        }),
                        "expected {name} to remain selected"
                    );
                }
                fs::write(
                    output.join("desktop-1280x720-group-and-child-selected.txt"),
                    format!("{selected:#?}"),
                )
                .expect("write selected pipeline group snapshot");

                let graph = selected
                    .accessibility
                    .nodes
                    .iter()
                    .find(|node| node.name.as_deref() == Some(NODES_MAIN_GRAPH_NAME))
                    .expect("main graph semantics");
                let zoom_anchor = Point::new(
                    graph.bounds.x() + (graph.bounds.width() * 0.5),
                    graph.bounds.y() + (graph.bounds.height() * 0.5),
                );
                let mut scroll = PointerEvent::new(PointerEventKind::Scroll, zoom_anchor);
                scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -300.0)));
                window
                    .dispatch_event_now(Event::Pointer(scroll))
                    .expect("zoom retained node widgets below 100 percent");
                window
                    .pump_frames(3)
                    .expect("paint uniformly zoomed node widgets");
                window
                    .capture_screenshot_now()
                    .expect("capture uniformly zoomed node widgets")
                    .write_png(output.join("desktop-1280x720-uniform-zoom-out.png"))
                    .expect("write uniformly zoomed node screenshot");
            }
        }
    }

    #[test]
    fn dev_workspace_registers_theme_editor_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(THEME_EDITOR_TAB_LABEL)
            .expect()
            .to_be_visible()?;
        open_dev_shell_demo(&window, THEME_EDITOR_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(THEME_EDITOR_CONTROLS_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(THEME_EDITOR_PREVIEW_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        window
            .get_by_role(SemanticsRole::Slider)
            .with_name(THEME_SPACING_NAME)
            .expect()
            .to_be_visible()?;
        Ok(())
    }

    #[test]
    fn dev_workspace_registers_drag_drop_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(DRAG_DROP_TAB_LABEL)
            .expect()
            .to_be_visible()?;
        open_dev_shell_demo(&window, DRAG_DROP_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(DRAG_DROP_DEMO_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        Ok(())
    }

    #[test]
    fn dev_workspace_registers_animation_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(ANIMATION_DEMO_TAB_LABEL)
            .expect()
            .to_be_visible()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(ANIMATION_DEMO_SCROLL_NAME)
            .expect()
            .to_be_visible()?;

        let snapshot = window.snapshot()?;
        for name in [
            MOTION_STATUS_NAME,
            CURVES_SECTION_NAME,
            "Bouncy spring curve",
            INTERRUPTION_SECTION_NAME,
            INTERRUPTION_COMPARISON_NAME,
            FLING_PAD_NAME,
            WIDGET_MOTION_SECTION_NAME,
            CHOREOGRAPHY_SECTION_NAME,
            KEYED_LIST_NAME,
            STAGGER_NAME,
            DETAILS_TOGGLE_LABEL,
            STUDIO_SECTION_NAME,
            STUDIO_EDITOR_NAME,
            UNDER_THE_HOOD_SECTION_NAME,
            LAYER_STAGE_NAME,
            REPAINT_STAGE_NAME,
            FRAME_PACING_NAME,
        ] {
            assert!(
                snapshot
                    .accessibility
                    .nodes
                    .iter()
                    .any(|node| node.name.as_deref() == Some(name)),
                "expected animation demo to expose {name:?}"
            );
        }

        Ok(())
    }

    /// Whether any accessibility node's name contains `text`.
    fn window_mentions(window: &TestWindow, text: &str) -> bool {
        window
            .snapshot()
            .expect("window snapshot should be available")
            .accessibility
            .nodes
            .iter()
            .any(|node| node.name.as_deref().is_some_and(|name| name.contains(text)))
    }

    #[test]
    fn animation_demo_motion_controls_set_the_app_policy() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;
        assert!(window_mentions(&window, "Following the system setting"));

        window
            .get_by_role(SemanticsRole::RadioButton)
            .with_name("Reduced")
            .click()?;
        assert!(window_mentions(&window, "fades play, movement jumps"));

        window
            .get_by_role(SemanticsRole::RadioButton)
            .with_name("0.25×")
            .click()?;
        assert!(window_mentions(&window, "at 0.25× speed"));

        window
            .get_by_role(SemanticsRole::RadioButton)
            .with_name("Off")
            .click()?;
        assert!(window_mentions(&window, "transitions finish immediately"));

        window
            .get_by_role(SemanticsRole::RadioButton)
            .with_name("System")
            .click()?;
        assert!(window_mentions(&window, "Following the system setting"));
        Ok(())
    }

    #[test]
    fn animation_demo_studio_resumes_playback_after_tab_switch() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;
        app.advance_time(0.18)?;

        window
            .get_by_role(SemanticsRole::Button)
            .with_name("Open demo")
            .click()?;
        open_dev_shell_demo(&window, LAYOUT_TAB_LABEL)?;
        app.advance_time(0.18)?;

        window
            .get_by_role(SemanticsRole::Button)
            .with_name(ANIMATION_DEMO_TAB_LABEL)
            .click()?;
        assert_dev_shell_active_tab(&window, ANIMATION_DEMO_TAB_LABEL)?;
        let restored_before_advance =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        app.advance_time(0.18)?;
        let restored_after_advance =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);

        assert_ne!(
            restored_before_advance, restored_after_advance,
            "the studio timeline should resume after switching back to the demo tab"
        );

        Ok(())
    }

    /// Scroll the animation demo until the control is in view, then click it.
    fn click_in_animation_demo(window: &TestWindow, role: SemanticsRole, name: &str) -> Result<()> {
        for _ in 0..8 {
            let snapshot = window.snapshot()?;
            let target = find_named_node(&snapshot, role.clone(), name);
            let page = find_named_node(
                &snapshot,
                SemanticsRole::ScrollView,
                ANIMATION_DEMO_SCROLL_NAME,
            );
            let target_y = target.bounds.y() + target.bounds.height() * 0.5;
            if target_y > page.bounds.y() + 24.0 && target_y < page.bounds.max_y() - 24.0 {
                return window.get_by_role(role).with_name(name).click();
            }
            let page_y = page.bounds.y() + page.bounds.height() * 0.5;
            window
                .get_by_role(SemanticsRole::ScrollView)
                .with_name(ANIMATION_DEMO_SCROLL_NAME)
                .scroll_pixels(Vector::new(0.0, page_y - target_y))?;
        }
        panic!("{name:?} did not scroll into the animation demo viewport");
    }

    /// How many task rows the keyed list shows to assistive technology.
    fn task_rows(window: &TestWindow) -> usize {
        window
            .snapshot()
            .expect("window snapshot should be available")
            .accessibility
            .nodes
            .iter()
            .filter(|node| node.name.as_deref() == Some("Remove task"))
            .count()
    }

    #[test]
    fn animation_demo_keyed_list_adds_removes_and_shuffles() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;
        assert_eq!(task_rows(&window), 4);

        click_in_animation_demo(&window, SemanticsRole::Button, ADD_THREE_LABEL)?;
        assert_eq!(task_rows(&window), 7, "new rows are live at once");
        app.advance_time(1.0)?;
        assert_eq!(task_rows(&window), 7);

        click_in_animation_demo(&window, SemanticsRole::Button, "Remove")?;
        assert_eq!(task_rows(&window), 6, "a leaving row drops out at once");
        click_in_animation_demo(&window, SemanticsRole::Button, SHUFFLE_LABEL)?;
        app.advance_time(1.0)?;
        assert_eq!(task_rows(&window), 6);
        Ok(())
    }

    #[test]
    fn animation_demo_studio_pause_holds_the_playhead() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;
        app.advance_time(0.12)?;

        click_in_animation_demo(&window, SemanticsRole::Button, STUDIO_PAUSE_LABEL)?;
        let paused =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        assert!(paused.contains("paused"), "got {paused:?}");
        app.advance_time(0.18)?;
        let still_paused =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        assert_eq!(paused, still_paused, "a paused studio holds its playhead");

        click_in_animation_demo(&window, SemanticsRole::Button, STUDIO_PLAY_LABEL)?;
        app.advance_time(0.18)?;
        let resumed =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        assert_ne!(still_paused, resumed, "playing moves the playhead again");

        Ok(())
    }

    #[test]
    fn animation_demo_studio_space_toggles_playback() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, ANIMATION_DEMO_TAB_LABEL)?;

        click_in_animation_demo(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME)?;
        let editor = window
            .get_by_role(SemanticsRole::GenericContainer)
            .with_name(STUDIO_EDITOR_NAME);
        editor.press(" ")?;
        let paused =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        assert!(paused.contains("paused"), "got {paused:?}");

        editor.press(" ")?;
        let playing =
            semantic_text_value(&window, SemanticsRole::GenericContainer, STUDIO_EDITOR_NAME);
        assert!(playing.contains("playing"), "got {playing:?}");
        Ok(())
    }

    #[test]
    fn dev_workspace_registers_markdown_render_demo() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(MARKDOWN_RENDER_TAB_LABEL)
            .expect()
            .to_be_visible()?;
        open_dev_shell_demo(&window, MARKDOWN_RENDER_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(MARKDOWN_RENDER_SCROLL_NAME)
            .expect()
            .to_be_visible()?;
        window
            .get_by_role(SemanticsRole::GenericContainer)
            .with_name(MARKDOWN_RENDER_DEMO_NAME)
            .expect()
            .to_be_visible()?;
        window
            .get_by_role(SemanticsRole::TextInput)
            .with_name(MARKDOWN_SOURCE_EDITOR_NAME)
            .expect()
            .to_be_visible()?;
        Ok(())
    }

    #[test]
    fn markdown_source_edit_updates_rendered_preview() -> Result<()> {
        let app = TestApp::new(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, MARKDOWN_RENDER_TAB_LABEL)?;

        let marker = "Live preview marker";
        window
            .get_by_role(SemanticsRole::TextInput)
            .with_name(MARKDOWN_SOURCE_EDITOR_NAME)
            .fill(format!("\n\n{marker}"))?;
        window.run_until_idle()?;

        let snapshot = window.snapshot()?;
        let rendered = snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| {
                matches!(node.role, SemanticsRole::Paragraph | SemanticsRole::Heading)
                    && node
                        .name
                        .as_deref()
                        .is_some_and(|text| text.contains(marker))
            })
            .expect("rendered rich-document text semantics present");
        let text = rendered
            .name
            .as_deref()
            .expect("rendered rich-document node was filtered by semantic name");
        assert!(
            text.contains(marker),
            "rendered markdown preview did not include edited source; text={text:?}"
        );
        Ok(())
    }

    #[test]
    fn markdown_source_edits_during_cooldown_update_after_timer() -> Result<()> {
        let app = TestApp::new_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        open_dev_shell_demo(&window, MARKDOWN_RENDER_TAB_LABEL)?;

        let source = window
            .get_by_role(SemanticsRole::TextInput)
            .with_name(MARKDOWN_SOURCE_EDITOR_NAME);
        source.fill("\n\nFirst marker")?;
        source.fill("\n\nSecond marker")?;
        app.advance_time(MARKDOWN_RENDER_COOLDOWN_SECONDS + 0.01)?;
        window.run_until_idle()?;

        let snapshot = window.snapshot()?;
        let rendered = snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| {
                matches!(node.role, SemanticsRole::Paragraph | SemanticsRole::Heading)
                    && node
                        .name
                        .as_deref()
                        .is_some_and(|text| text.contains("Second marker"))
            })
            .expect("rendered rich-document text semantics present");
        let text = rendered
            .name
            .as_deref()
            .expect("rendered rich-document node was filtered by semantic name");
        assert!(
            text.contains("Second marker"),
            "dirty markdown preview did not flush after cooldown; text={text:?}"
        );
        Ok(())
    }

    #[test]
    fn dev_workspace_registers_canvas_editor_demos() -> Result<()> {
        let mut runtime = build_dev_application()
            .build()
            .expect("dev application should build");
        let window_id = runtime.window_ids()[0];
        runtime.render(window_id)?;
        let semantics = runtime.semantics(window_id)?;

        for title in [PAINT_TAB_LABEL, VECTOR_EDITOR_TAB_LABEL] {
            assert!(
                semantics
                    .iter()
                    .any(|node| node.role == SemanticsRole::Button
                        && node.name.as_deref() == Some(title)),
                "expected browser-style demo picker to expose {title:?}"
            );
        }

        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(
                default_render_options(),
                Some(VECTOR_EDITOR_TAB_LABEL),
            )
            .into_root(),
        )
        .build()
        .expect("vector editor demo should build");
        let window_id = runtime.window_ids()[0];
        runtime.render(window_id)?;
        let semantics = runtime.semantics(window_id)?;

        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Canvas
                    && node.name.as_deref() == Some(VECTOR_EDITOR_TAB_LABEL)
            }),
            "expected vector editor to expose its canvas"
        );
        assert!(
            !semantics
                .iter()
                .any(|node| node.name.as_deref() == Some("Vector toolbar")
                    || node.name.as_deref() == Some("Select tool")),
            "expected vector editor to omit non-functional toolbar controls"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ListItem
                    && node.name.as_deref() == Some("Blue ellipse")
                    && node.value
                        == Some(SemanticsValue::Text(
                            "124 x 96 px / 78% fill; Visible; Unlocked".to_string(),
                        ))
            }),
            "expected vector object list to expose object values"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(VECTOR_WIDTH_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: 124.0,
                            min: f64::from(VECTOR_MIN_OBJECT_SIZE),
                            max: f64::from(VECTOR_DOCUMENT_WIDTH),
                        })
            }),
            "expected selected width slider"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(VECTOR_ROTATION_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: -12.0,
                            min: -180.0,
                            max: 180.0,
                        })
            }),
            "expected selected rotation slider"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(VECTOR_STROKE_WIDTH_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: 3.0,
                            min: 0.5,
                            max: 24.0,
                        })
            }),
            "expected stroke width slider"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(VECTOR_OPACITY_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: 0.78,
                            min: 0.0,
                            max: 1.0,
                        })
            }),
            "expected opacity slider"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::ComboBox
                    && node.name.as_deref() == Some(VECTOR_FILL_RULE_NAME)
                    && node.value == Some(SemanticsValue::Text("Nonzero".to_string()))
            }),
            "expected fill rule combo box"
        );
        assert!(
            semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Object Blue ellipse")
            }),
            "expected vector status bar to expose selected object"
        );

        Ok(())
    }

    #[test]
    fn dev_workspace_command_demo_has_its_listeners_installed() -> Result<()> {
        let app = TestApp::new(|| {
            build_dev_application_with_initial_demo_and_render_options(
                Some(COMMAND_DEMO_TAB_LABEL),
                default_render_options(),
            )
            .build()
        })?;
        let window = app.main_window()?;
        assert_dev_shell_active_tab(&window, COMMAND_DEMO_TAB_LABEL)?;
        window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(COMMAND_DEMO_SCROLL_NAME)
            .expect()
            .to_be_visible()?;

        // The page sends to the window's listeners by default.
        window
            .get_by_role(SemanticsRole::Button)
            .with_name(SEND_LABEL)
            .click()?;
        window.run_until_idle()?;
        let snapshot = window.snapshot()?;
        let controller = snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| node.name.as_deref() == Some("Window controller"))
            .expect("the window controller is on the map");
        assert!(
            matches!(&controller.value, Some(SemanticsValue::Text(status)) if status.ends_with("handled it")),
            "{:?}",
            controller.value
        );
        Ok(())
    }

    #[test]
    fn vector_editor_objects_list_drag_reorders_objects() -> Result<()> {
        let mut runtime = finish_dev_application(
            DevBrowserShell::with_initial_demo(
                default_render_options(),
                Some(VECTOR_EDITOR_TAB_LABEL),
            )
            .into_root(),
        )
        .build()
        .expect("vector editor demo should build");
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id)?;
        let blue = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Blue ellipse")
            })
            .expect("blue ellipse row should exist");
        let amber = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem
                    && node.name.as_deref() == Some("Amber ellipse")
            })
            .expect("amber ellipse row should exist");
        assert!(
            amber.bounds.y() < blue.bounds.y(),
            "default vector object list should show frontmost layers above lower layers"
        );

        drag_primary_pointer(
            &mut runtime,
            window_id,
            51,
            Point::new(
                blue.bounds.x() + 104.0,
                blue.bounds.y() + blue.bounds.height() * 0.5,
            ),
            Point::new(blue.bounds.x() + 104.0, amber.bounds.y() + 4.0),
        )?;

        let output = runtime.render(window_id)?;
        let blue = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem && node.name.as_deref() == Some("Blue ellipse")
            })
            .expect("blue ellipse row should still exist");
        let amber = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::ListItem
                    && node.name.as_deref() == Some("Amber ellipse")
            })
            .expect("amber ellipse row should still exist");
        assert!(blue.bounds.y() < amber.bounds.y());

        let amber_position = Point::new(
            amber.bounds.x() + amber.bounds.width() * 0.5,
            amber.bounds.y() + amber.bounds.height() * 0.5,
        );
        runtime.handle_event(
            window_id,
            primary_pointer_event(52, PointerEventKind::Down, amber_position, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer_event(52, PointerEventKind::Up, amber_position, false),
        )?;

        let output = runtime.render(window_id)?;
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Text
                    && node.name.as_deref() == Some("Object Amber ellipse")
            }),
            "clicking the reordered Amber row should select the Amber object"
        );
        assert!(
            output.semantics.iter().any(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some(VECTOR_WIDTH_NAME)
                    && node.value
                        == Some(SemanticsValue::Range {
                            value: 142.0,
                            min: f64::from(VECTOR_MIN_OBJECT_SIZE),
                            max: f64::from(VECTOR_DOCUMENT_WIDTH),
                        })
            }),
            "selected object controls should follow the reordered visual row"
        );
        Ok(())
    }

    #[test]
    #[ignore = "diagnostic benchmark for dragging the widget-book gallery scroll bar in the full dev workspace"]
    fn dev_workspace_widget_book_scrollbar_drag_live_no_vsync_benchmark() -> Result<()> {
        const DRAG_STEPS: usize = 42;
        const WARMUP_SAMPLES: usize = 6;

        let app = TestApp::new_visible_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        set_window_scene_statistics_detail_mode(window.id(), SceneStatisticsDetailMode::Detailed);
        open_dev_shell_demo(&window, WIDGET_BOOK_TAB_LABEL)?;

        let initial_snapshot = window.snapshot()?;
        let scroll_bar = find_named_node(
            &initial_snapshot,
            SemanticsRole::Slider,
            crate::widget_book::GALLERY_SCROLL_BAR_NAME,
        );
        let drag_start = Point::new(
            scroll_bar.bounds.x() + scroll_bar.bounds.width() * 0.5,
            scroll_bar.bounds.y() + 24.0,
        );
        let drag_end = Point::new(
            drag_start.x,
            (drag_start.y + 360.0).min(scroll_bar.bounds.max_y() - 24.0),
        );

        let frame_samples = drag_pointer_with_samples(&window, drag_start, drag_end, DRAG_STEPS)?;
        let measured_samples = frame_samples
            .into_iter()
            .skip(WARMUP_SAMPLES)
            .collect::<Vec<_>>();
        assert!(
            !measured_samples.is_empty(),
            "expected widget-book drag benchmark to record measured frame samples"
        );

        let frame_times_ms = measured_samples
            .iter()
            .map(|sample| sample.total_time_ms)
            .collect::<Vec<_>>();
        let valid_count = frame_times_ms.len();
        let total_frame_time_ms: f64 = frame_times_ms.iter().sum();
        let avg_ms = total_frame_time_ms / valid_count as f64;
        let min_ms = frame_times_ms
            .iter()
            .copied()
            .min_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let max_ms = frame_times_ms
            .iter()
            .copied()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let mut sorted = frame_times_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p95_index = percentile_index(valid_count, 0.95);
        let p95_ms = sorted[p95_index];
        let avg_visible_layers = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.visible_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_widget_count = measured_samples
            .iter()
            .map(|sample| sample.scene.total_widget_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_repaint_boundary_count = measured_samples
            .iter()
            .map(|sample| sample.scene.repaint_boundary_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_scene_layer_count = measured_samples
            .iter()
            .map(|sample| sample.scene.scene_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_stack_surface_count = measured_samples
            .iter()
            .map(|sample| sample.scene.stack_surface_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_overlay_layer_count = measured_samples
            .iter()
            .map(|sample| sample.scene.overlay_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_direct_packets = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.direct_packet_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_state_update_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_state_update_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_build_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_packet_build_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_build_count = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_packet_build_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_scene = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .scene_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_state = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .state_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_coordinate_space = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .coordinate_space_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_surface_acquire_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_acquire_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_surface_present_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_present_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_draws = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.draw_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_uploaded_vertex_bytes = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.uploaded_vertex_bytes as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_text_vertex_bytes = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.text_vertex_bytes as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_glyph_instances = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.text_glyph_instance_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_scene_commands = measured_samples
            .iter()
            .map(|sample| sample.scene.command_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_text_commands = measured_samples
            .iter()
            .map(|sample| sample.scene.text_command_count as f64)
            .sum::<f64>()
            / valid_count as f64;

        println!("\n=== SUI Demo Visible No-Vsync Widget-Book Scroll-Bar Drag Benchmark ===");
        println!("frames measured:   {valid_count}");
        println!(
            "avg frame time:    {avg_ms:.3} ms ({:.0} fps)",
            1000.0 / avg_ms
        );
        println!("min frame time:    {min_ms:.3} ms");
        println!("max frame time:    {max_ms:.3} ms");
        println!(
            "p95 frame time:    {p95_ms:.3} ms ({:.0} fps)",
            1000.0 / p95_ms
        );
        println!("avg scene cmds:    {avg_scene_commands:.2} ({avg_text_commands:.2} text)");
        println!("avg draws:         {avg_draws:.2}");
        println!("avg vertex bytes:  {:.0}", avg_uploaded_vertex_bytes);
        println!(
            "avg text bytes:    {:.0} ({avg_glyph_instances:.2} glyphs)",
            avg_text_vertex_bytes
        );
        println!("avg widgets:      {avg_widget_count:.2}");
        println!(
            "avg repaint(now): {avg_repaint_boundary_count:.2} ({avg_scene_layer_count:.2} scene | {avg_stack_surface_count:.2} stack | {avg_overlay_layer_count:.2} overlay)"
        );
        println!("avg visible layers:{avg_visible_layers:.2}");
        println!("avg direct packets:{avg_direct_packets:.2}");
        println!("avg state update:  {avg_state_update_ms:.3} ms");
        println!(
            "avg packet build:  {avg_packet_build_ms:.3} ms ({avg_packet_build_count:.2} packets)"
        );
        println!(
            "avg packet why:    scene {avg_packet_rebuild_scene:.2} | state {avg_packet_rebuild_state:.2} | coord {avg_packet_rebuild_coordinate_space:.2}"
        );
        println!(
            "avg surface:       acq {avg_surface_acquire_ms:.3} ms | pres {avg_surface_present_ms:.3} ms"
        );
        println!("===============================================\n");

        Ok(())
    }

    #[test]
    #[ignore = "diagnostic benchmark for steady-state visible no-vsync redraw rate in the full dev workspace"]
    fn dev_workspace_idle_visible_no_vsync_benchmark() -> Result<()> {
        let app = TestApp::new_visible_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        set_window_scene_statistics_detail_mode(window.id(), SceneStatisticsDetailMode::Detailed);

        let initial = window.performance_snapshot()?;
        let sample_duration = Duration::from_millis(1500);
        thread::sleep(sample_duration);
        let final_snapshot = window.performance_snapshot()?;
        let elapsed_s = sample_duration.as_secs_f64();
        let frame_delta = final_snapshot
            .frame_index
            .saturating_sub(initial.frame_index);
        let fps = frame_delta as f64 / elapsed_s;

        println!("\n=== SUI Demo Visible No-Vsync Idle Benchmark ===");
        println!("sample duration:   {:.3} s", elapsed_s);
        println!("frame delta:       {frame_delta}");
        println!("observed fps:      {fps:.1}");
        println!("last frame time:   {:.3} ms", final_snapshot.total_time_ms);
        println!(
            "last surface:      acq {:.3} ms | pres {:.3} ms",
            final_snapshot.renderer_submission.surface_acquire_time_us as f64 / 1000.0,
            final_snapshot.renderer_submission.surface_present_time_us as f64 / 1000.0,
        );
        println!(
            "last packet build: {:.3} ms (scene {} | state {} | coord {})",
            final_snapshot
                .renderer_submission
                .retained_packet_build_time_us as f64
                / 1000.0,
            final_snapshot
                .renderer_submission
                .retained_packet_rebuilds
                .scene_count,
            final_snapshot
                .renderer_submission
                .retained_packet_rebuilds
                .state_count,
            final_snapshot
                .renderer_submission
                .retained_packet_rebuilds
                .coordinate_space_count,
        );
        println!("==============================================\n");

        Ok(())
    }

    #[test]
    #[ignore = "diagnostic benchmark for visible no-vsync widget-book gallery scrolling in the full dev workspace"]
    fn dev_workspace_widget_book_scroll_live_no_vsync_benchmark() -> Result<()> {
        const TARGET_FRAMES: usize = 24;
        const MAX_SCROLL_INPUTS: usize = 96;
        const WARMUP_SAMPLES: usize = 4;
        const SCROLL_DELTA_Y: f32 = -80.0;

        let app = TestApp::new_visible_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        set_window_scene_statistics_detail_mode(window.id(), SceneStatisticsDetailMode::Detailed);
        open_dev_shell_demo(&window, WIDGET_BOOK_TAB_LABEL)?;

        let gallery = window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::widget_book::GALLERY_SCROLL_NAME);

        let mut previous_frame_index = window.performance_snapshot()?.frame_index;
        let mut frame_samples = Vec::with_capacity(TARGET_FRAMES);
        let mut scroll_inputs = 0usize;
        while frame_samples.len() < TARGET_FRAMES && scroll_inputs < MAX_SCROLL_INPUTS {
            gallery.scroll_pixels(Vector::new(0.0, SCROLL_DELTA_Y))?;
            let _snapshot = window.snapshot()?;
            if let Some(performance) =
                wait_for_frame_advance(&window, previous_frame_index, Duration::from_millis(150))?
            {
                previous_frame_index = performance.frame_index;
                frame_samples.push(performance);
            }
            scroll_inputs += 1;
        }
        if frame_samples.len() < TARGET_FRAMES {
            println!("\n=== SUI Demo Visible No-Vsync Widget-Book Scroll Benchmark ===");
            println!("scroll inputs:     {scroll_inputs}");
            println!("frames captured:   {}", frame_samples.len());
            println!(
                "note: live TestApp scroll input did not publish enough post-scroll frames for a reliable benchmark; a desktop-host harness is likely required for this path"
            );
            println!("===============================================\n");
            return Ok(());
        }

        let measured_samples = frame_samples
            .into_iter()
            .skip(WARMUP_SAMPLES)
            .collect::<Vec<_>>();
        assert!(
            !measured_samples.is_empty(),
            "expected no-vsync widget-book scroll benchmark to record measured frame samples"
        );

        let frame_times_ms = measured_samples
            .iter()
            .map(|sample| sample.total_time_ms)
            .collect::<Vec<_>>();
        let valid_count = frame_times_ms.len();
        let total_frame_time_ms: f64 = frame_times_ms.iter().sum();
        let avg_ms = total_frame_time_ms / valid_count as f64;
        let min_ms = frame_times_ms
            .iter()
            .copied()
            .min_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let max_ms = frame_times_ms
            .iter()
            .copied()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let mut sorted = frame_times_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p95_index = percentile_index(valid_count, 0.95);
        let p95_ms = sorted[p95_index];
        let avg_visible_layers = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.visible_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_widget_count = measured_samples
            .iter()
            .map(|sample| sample.scene.total_widget_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_repaint_boundary_count = measured_samples
            .iter()
            .map(|sample| sample.scene.repaint_boundary_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_scene_layer_count = measured_samples
            .iter()
            .map(|sample| sample.scene.scene_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_stack_surface_count = measured_samples
            .iter()
            .map(|sample| sample.scene.stack_surface_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_overlay_layer_count = measured_samples
            .iter()
            .map(|sample| sample.scene.overlay_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_direct_packets = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.direct_packet_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_state_update_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_state_update_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_build_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_packet_build_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_build_count = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_packet_build_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_scene = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .scene_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_state = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .state_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_coordinate_space = measured_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .coordinate_space_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_surface_acquire_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_acquire_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_surface_present_ms = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_present_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_draws = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.draw_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_uploaded_vertex_bytes = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.uploaded_vertex_bytes as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_text_vertex_bytes = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.text_vertex_bytes as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_glyph_instances = measured_samples
            .iter()
            .map(|sample| sample.renderer_submission.text_glyph_instance_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_scene_commands = measured_samples
            .iter()
            .map(|sample| sample.scene.command_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_text_commands = measured_samples
            .iter()
            .map(|sample| sample.scene.text_command_count as f64)
            .sum::<f64>()
            / valid_count as f64;

        println!("\n=== SUI Demo Visible No-Vsync Widget-Book Scroll Benchmark ===");
        println!("frames measured:   {valid_count}");
        println!(
            "avg frame time:    {avg_ms:.3} ms ({:.0} fps)",
            1000.0 / avg_ms
        );
        println!("min frame time:    {min_ms:.3} ms");
        println!("max frame time:    {max_ms:.3} ms");
        println!(
            "p95 frame time:    {p95_ms:.3} ms ({:.0} fps)",
            1000.0 / p95_ms
        );
        println!("avg scene cmds:    {avg_scene_commands:.2} ({avg_text_commands:.2} text)");
        println!("avg draws:         {avg_draws:.2}");
        println!("avg vertex bytes:  {:.0}", avg_uploaded_vertex_bytes);
        println!(
            "avg text bytes:    {:.0} ({avg_glyph_instances:.2} glyphs)",
            avg_text_vertex_bytes
        );
        println!("avg widgets:      {avg_widget_count:.2}");
        println!(
            "avg repaint(now): {avg_repaint_boundary_count:.2} ({avg_scene_layer_count:.2} scene | {avg_stack_surface_count:.2} stack | {avg_overlay_layer_count:.2} overlay)"
        );
        println!("avg visible layers:{avg_visible_layers:.2}");
        println!("avg direct packets:{avg_direct_packets:.2}");
        println!("avg state update:  {avg_state_update_ms:.3} ms");
        println!(
            "avg packet build:  {avg_packet_build_ms:.3} ms ({avg_packet_build_count:.2} packets)"
        );
        println!(
            "avg packet why:    scene {avg_packet_rebuild_scene:.2} | state {avg_packet_rebuild_state:.2} | coord {avg_packet_rebuild_coordinate_space:.2}"
        );
        println!(
            "avg surface:       acq {avg_surface_acquire_ms:.3} ms | pres {avg_surface_present_ms:.3} ms"
        );
        println!("===============================================\n");

        Ok(())
    }

    #[test]
    #[ignore = "diagnostic benchmark for real-time visible no-vsync widget-book scrolling in the full dev workspace"]
    fn dev_workspace_widget_book_scroll_realtime_visible_no_vsync_benchmark() -> Result<()> {
        const SCROLL_EVENTS: usize = 160;
        const INPUT_INTERVAL: Duration = Duration::from_millis(8);
        const TAIL_POLL_DURATION: Duration = Duration::from_millis(220);
        const SCROLL_DELTA_Y: f32 = -48.0;

        let app = TestApp::new_visible_no_vsync(|| build_dev_application().build())?;
        let window = app.main_window()?;
        set_window_scene_statistics_detail_mode(window.id(), SceneStatisticsDetailMode::Detailed);
        ensure_live_overlay_detail_mode(&window)?;
        open_dev_shell_demo(&window, WIDGET_BOOK_TAB_LABEL)?;

        let root = window.root();
        root.dispatch_event(Event::Window(WindowEvent::Focused(true)))?;

        let initial_snapshot = window.snapshot()?;
        let gallery = find_named_node(
            &initial_snapshot,
            SemanticsRole::ScrollView,
            crate::widget_book::GALLERY_SCROLL_NAME,
        );
        let scroll_point = Point::new(
            gallery.bounds.x() + gallery.bounds.width() * 0.5,
            gallery.bounds.y() + gallery.bounds.height() * 0.5,
        );
        let before_frame = window.capture_screenshot()?;

        let mut previous_frame_index = latest_published_frame(&window)?.frame_index;
        let mut frame_samples = Vec::new();

        let benchmark_start = std::time::Instant::now();
        for _ in 0..SCROLL_EVENTS {
            scroll_pointer(&window, scroll_point, Vector::new(0.0, SCROLL_DELTA_Y))?;

            thread::sleep(INPUT_INTERVAL);
            if let Some(snapshot) = window_performance_snapshot(window.id())
                .filter(|snapshot| snapshot.frame_index > previous_frame_index)
            {
                previous_frame_index = snapshot.frame_index;
                frame_samples.push(snapshot);
            }
        }

        let tail_deadline = std::time::Instant::now() + TAIL_POLL_DURATION;
        while std::time::Instant::now() < tail_deadline {
            thread::sleep(INPUT_INTERVAL);
            if let Some(snapshot) = window_performance_snapshot(window.id())
                .filter(|snapshot| snapshot.frame_index > previous_frame_index)
            {
                previous_frame_index = snapshot.frame_index;
                frame_samples.push(snapshot);
            }
        }

        let benchmark_elapsed_s = benchmark_start.elapsed().as_secs_f64();
        assert!(
            !frame_samples.is_empty(),
            "expected real-time widget-book scroll benchmark to capture at least one published frame"
        );

        let after_snapshot = window.snapshot()?;
        let after_frame = window.capture_screenshot()?;
        assert!(
            pixel_diff_count(&before_frame, &after_frame) > 0,
            "expected real-time widget-book scroll benchmark to change rendered pixels"
        );
        let after_gallery = find_named_node(
            &after_snapshot,
            SemanticsRole::ScrollView,
            crate::widget_book::GALLERY_SCROLL_NAME,
        );
        assert_eq!(
            after_gallery.bounds, gallery.bounds,
            "expected scrolling to keep the gallery viewport stable while its contents move"
        );

        let frame_times_ms = frame_samples
            .iter()
            .map(|sample| sample.total_time_ms)
            .collect::<Vec<_>>();
        let valid_count = frame_times_ms.len();
        let total_frame_time_ms: f64 = frame_times_ms.iter().sum();
        let avg_ms = total_frame_time_ms / valid_count as f64;
        let min_ms = frame_times_ms
            .iter()
            .copied()
            .min_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let max_ms = frame_times_ms
            .iter()
            .copied()
            .max_by(|a, b| a.total_cmp(b))
            .unwrap_or(0.0);
        let mut sorted = frame_times_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p95_index = percentile_index(valid_count, 0.95);
        let p95_ms = sorted[p95_index];
        let observed_fps = valid_count as f64 / benchmark_elapsed_s;
        let avg_surface_acquire_ms = frame_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_acquire_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_surface_present_ms = frame_samples
            .iter()
            .map(|sample| sample.renderer_submission.surface_present_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_state_update_ms = frame_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_state_update_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_build_ms = frame_samples
            .iter()
            .map(|sample| sample.renderer_submission.retained_packet_build_time_us as f64 / 1000.0)
            .sum::<f64>()
            / valid_count as f64;
        let avg_visible_layers = frame_samples
            .iter()
            .map(|sample| sample.renderer_submission.visible_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_widget_count = frame_samples
            .iter()
            .map(|sample| sample.scene.total_widget_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_repaint_boundary_count = frame_samples
            .iter()
            .map(|sample| sample.scene.repaint_boundary_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_scene_layer_count = frame_samples
            .iter()
            .map(|sample| sample.scene.scene_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_stack_surface_count = frame_samples
            .iter()
            .map(|sample| sample.scene.stack_surface_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_overlay_layer_count = frame_samples
            .iter()
            .map(|sample| sample.scene.overlay_layer_count as f64)
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_scene = frame_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .scene_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_state = frame_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .state_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;
        let avg_packet_rebuild_coordinate_space = frame_samples
            .iter()
            .map(|sample| {
                sample
                    .renderer_submission
                    .retained_packet_rebuilds
                    .coordinate_space_count as f64
            })
            .sum::<f64>()
            / valid_count as f64;

        println!("\n=== SUI Demo Realtime Visible No-Vsync Widget-Book Scroll Benchmark ===");
        println!("frames captured:   {valid_count}");
        println!("elapsed:           {:.3} s", benchmark_elapsed_s);
        println!("observed fps:      {observed_fps:.1}");
        println!(
            "avg frame time:    {avg_ms:.3} ms ({:.0} fps)",
            1000.0 / avg_ms
        );
        println!("min frame time:    {min_ms:.3} ms");
        println!("max frame time:    {max_ms:.3} ms");
        println!(
            "p95 frame time:    {p95_ms:.3} ms ({:.0} fps)",
            1000.0 / p95_ms
        );
        println!("avg widgets:      {avg_widget_count:.2}");
        println!(
            "avg repaint(now): {avg_repaint_boundary_count:.2} ({avg_scene_layer_count:.2} scene | {avg_stack_surface_count:.2} stack | {avg_overlay_layer_count:.2} overlay)"
        );
        println!("avg visible layers:{avg_visible_layers:.2}");
        println!("avg state update:  {avg_state_update_ms:.3} ms");
        println!("avg packet build:  {avg_packet_build_ms:.3} ms");
        println!(
            "avg packet why:    scene {avg_packet_rebuild_scene:.2} | state {avg_packet_rebuild_state:.2} | coord {avg_packet_rebuild_coordinate_space:.2}"
        );
        println!(
            "avg surface:       acq {avg_surface_acquire_ms:.3} ms | pres {avg_surface_present_ms:.3} ms"
        );
        println!("============================================================\n");

        Ok(())
    }

    fn viewport_bounds(snapshot: &WindowSnapshot) -> Rect {
        if let Some(scene) = &snapshot.scene_summary {
            return Rect::new(0.0, 0.0, scene.viewport.width, scene.viewport.height);
        }

        snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Window && node.name.as_deref() == Some(WINDOW_TITLE)
            })
            .map(|node| node.bounds)
            .unwrap_or(Rect::new(0.0, 0.0, 1280.0, 720.0))
    }

    fn assert_story_exit_does_not_repaint_outside_view(
        window: &TestWindow,
        role: SemanticsRole,
        name: &str,
    ) -> Result<()> {
        let gallery = window
            .get_by_role(SemanticsRole::Window)
            .with_name(WIDGET_BOOK_TAB_LABEL)
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(crate::widget_book::GALLERY_SCROLL_NAME);

        scroll_story_until_visible(window, &gallery, role.clone(), name, 240)?;
        let before_snapshot = window.snapshot()?;
        let viewport = viewport_bounds(&before_snapshot);
        let view = find_named_node(
            &before_snapshot,
            SemanticsRole::Window,
            WIDGET_BOOK_TAB_LABEL,
        );
        let probes = leak_probe_regions(view.bounds, viewport);
        assert!(
            !probes.is_empty(),
            "expected probe regions around the shrunken widget book view, view={:?}, viewport={:?}",
            view.bounds,
            viewport,
        );

        let before_frame = window.capture_screenshot()?;

        scroll_story_until_hidden(window, &gallery, role.clone(), name, 120)?;

        let after_snapshot = window.snapshot()?;
        let after_frame = window.capture_screenshot()?;

        for probe in probes {
            let before_crop = before_frame.crop(scale_bounds_for_screenshot(
                probe,
                &before_snapshot,
                &before_frame,
            ))?;
            let after_crop = after_frame.crop(scale_bounds_for_screenshot(
                probe,
                &after_snapshot,
                &after_frame,
            ))?;
            let diff_count = pixel_diff_count(&before_crop, &after_crop);
            assert_eq!(
                diff_count, 0,
                "scrolling story {:?} named {:?} fully outside the widget book viewport changed pixels outside the floating view in probe {:?}",
                role, name, probe,
            );
        }

        Ok(())
    }

    fn scroll_story_until_visible(
        window: &TestWindow,
        gallery: &sui_testing::Locator,
        role: SemanticsRole,
        name: &str,
        max_steps: usize,
    ) -> Result<()> {
        for _ in 0..max_steps {
            let snapshot = window.snapshot()?;
            if story_is_visible_in_gallery(&snapshot, &role, name) {
                return Ok(());
            }

            gallery.scroll_pixels(Vector::new(0.0, -120.0))?;
        }

        for _ in 0..max_steps.saturating_mul(2) {
            let snapshot = window.snapshot()?;
            if story_is_visible_in_gallery(&snapshot, &role, name) {
                return Ok(());
            }

            gallery.scroll_pixels(Vector::new(0.0, 120.0))?;
        }

        Err(sui::Error::new(format!(
            "failed to scroll story {:?} named {:?} into the widget book viewport",
            role, name,
        )))
    }

    fn scroll_story_until_hidden(
        window: &TestWindow,
        gallery: &sui_testing::Locator,
        role: SemanticsRole,
        name: &str,
        max_steps: usize,
    ) -> Result<()> {
        let mut last_observation = None;
        for _ in 0..max_steps {
            gallery.scroll_pixels(Vector::new(0.0, 24.0))?;

            let snapshot = window.snapshot()?;
            let Some(story) = find_named_node_optional(&snapshot, role.clone(), name) else {
                return Ok(());
            };
            let gallery_bounds = find_named_node(
                &snapshot,
                SemanticsRole::ScrollView,
                crate::widget_book::GALLERY_SCROLL_NAME,
            )
            .bounds;
            last_observation = Some((story.bounds, gallery_bounds));
            if visible_area_ratio(story.bounds, gallery_bounds) == 0.0 {
                return Ok(());
            }
        }

        let detail = last_observation
            .map(|(story_bounds, gallery_bounds)| {
                format!(
                    ", last story bounds={:?}, gallery bounds={:?}",
                    story_bounds, gallery_bounds
                )
            })
            .unwrap_or_default();

        Err(sui::Error::new(format!(
            "failed to scroll story {:?} named {:?} completely outside the widget book viewport{}",
            role, name, detail,
        )))
    }

    fn find_named_node_optional(
        snapshot: &WindowSnapshot,
        role: SemanticsRole,
        name: &str,
    ) -> Option<SemanticsNode> {
        snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| node.role == role && node.name.as_deref() == Some(name))
            .cloned()
    }

    fn story_is_visible_in_gallery(
        snapshot: &WindowSnapshot,
        role: &SemanticsRole,
        name: &str,
    ) -> bool {
        let Some(story) = snapshot
            .accessibility
            .nodes
            .iter()
            .find(|node| node.role == *role && node.name.as_deref() == Some(name))
        else {
            return false;
        };
        let Some(gallery) = snapshot.accessibility.nodes.iter().find(|node| {
            node.role == SemanticsRole::ScrollView
                && node.name.as_deref() == Some(crate::widget_book::GALLERY_SCROLL_NAME)
        }) else {
            return false;
        };

        // A one-pixel intersection is not enough for interaction or pixel probes. Typography and
        // DPI changes can otherwise leave the target technically visible while its center remains
        // outside the rendered viewport.
        visible_area_ratio(story.bounds, gallery.bounds) >= 0.75
    }

    fn visible_area_ratio(bounds: Rect, viewport: Rect) -> f32 {
        let Some(visible) = bounds.intersection(viewport) else {
            return 0.0;
        };
        let bounds_area = bounds.width() * bounds.height();
        if bounds_area <= 0.0 {
            return 0.0;
        }
        (visible.width() * visible.height()) / bounds_area
    }

    fn leak_probe_regions(view_bounds: Rect, viewport: Rect) -> Vec<Rect> {
        let margin = 8.0;
        let thickness = 48.0;
        let mut probes = Vec::new();

        let left_probe = Rect::new(
            view_bounds.x() - margin - thickness,
            view_bounds.y() + 16.0,
            thickness,
            (view_bounds.height() - 32.0).max(24.0),
        );
        if let Some(probe) = left_probe.intersection(viewport)
            && probe.width() >= 24.0
            && probe.height() >= 24.0
        {
            probes.push(probe);
        }

        let top_probe = Rect::new(
            view_bounds.x() + 16.0,
            view_bounds.y() - margin - thickness,
            (view_bounds.width() - 32.0).max(24.0),
            thickness,
        );
        if let Some(probe) = top_probe.intersection(viewport)
            && probe.width() >= 24.0
            && probe.height() >= 24.0
        {
            probes.push(probe);
        }

        let right_probe = Rect::new(
            view_bounds.max_x() + margin,
            view_bounds.y() + 16.0,
            thickness,
            (view_bounds.height() - 32.0).max(24.0),
        );
        if let Some(probe) = right_probe.intersection(viewport)
            && probe.width() >= 24.0
            && probe.height() >= 24.0
        {
            probes.push(probe);
        }

        let bottom_probe = Rect::new(
            view_bounds.x() + 16.0,
            view_bounds.max_y() + margin,
            (view_bounds.width() - 32.0).max(24.0),
            thickness,
        );
        if let Some(probe) = bottom_probe.intersection(viewport)
            && probe.width() >= 24.0
            && probe.height() >= 24.0
        {
            probes.push(probe);
        }

        probes
    }

    fn scale_bounds_for_screenshot(
        bounds: Rect,
        snapshot: &WindowSnapshot,
        screenshot: &Screenshot,
    ) -> Rect {
        let Some(scene) = &snapshot.scene_summary else {
            return bounds;
        };
        let viewport = scene.viewport;
        if viewport.width <= 0.0 || viewport.height <= 0.0 {
            return bounds;
        }

        let scale_x = screenshot.width() as f32 / viewport.width;
        let scale_y = screenshot.height() as f32 / viewport.height;
        Rect::new(
            bounds.x() * scale_x,
            bounds.y() * scale_y,
            bounds.width() * scale_x,
            bounds.height() * scale_y,
        )
    }

    fn pixel_diff_count(left: &Screenshot, right: &Screenshot) -> usize {
        assert_eq!(left.width(), right.width(), "screenshot widths differ");
        assert_eq!(left.height(), right.height(), "screenshot heights differ");

        left.pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(right.pixels().as_chunks::<4>().0.iter())
            .filter(|(left_pixel, right_pixel)| left_pixel != right_pixel)
            .count()
    }

    fn overlap_probe(first: Rect, second: Rect) -> Rect {
        let overlap = first
            .intersection(second)
            .expect("floating views should overlap for the probe");
        Rect::new(overlap.x() + 24.0, overlap.y() + 48.0, 1.0, 1.0)
    }

    fn sample_pixel(
        screenshot: &Screenshot,
        bounds: Rect,
        snapshot: &WindowSnapshot,
    ) -> Result<[u8; 4]> {
        let scaled = scale_bounds_for_screenshot(bounds, snapshot, screenshot);
        let pixel = screenshot.crop(scaled).map_err(|error| {
            sui::Error::new(format!(
                "sample pixel crop failed for bounds={bounds:?}, scaled={scaled:?}, screenshot={}x{}: {}",
                screenshot.width(),
                screenshot.height(),
                error
            ))
        })?;
        let rgba = pixel.pixels();
        Ok([rgba[0], rgba[1], rgba[2], rgba[3]])
    }
}
