use crate::draw::mix_color;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard},
};
use sui_text::TextAlign;

use sui_core::{
    CursorIcon, Event, InvalidationKind, InvalidationRequest, InvalidationTarget, KeyState, Point,
    PointerButton, PointerEventKind, Rect, SemanticsAction, SemanticsNode, SemanticsRole,
    SemanticsValue, Size, WakeEvent, WidgetId,
};
use sui_layout::{Axis, Constraints};
use sui_reactive::Signal;
use sui_runtime::{
    ArrangeCtx, EventCtx, EventPhase, LayerOptions, MeasureCtx, PaintBoundaryMode, PaintCtx,
    SemanticsCtx, SingleChild, StackHostOptions, StackOrderPolicy, Widget, WidgetPod,
    WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_scene::{LayerCompositionMode, StrokeStyle};

use crate::frame::{physical_pixels, stroke_border};
use crate::{
    ButtonAppearance, DefaultTheme, IconButton, IconGlyph, ThemeContext, Themed, WidgetTheme,
    containers::{ScrollBar, ScrollBarColorSource, ScrollBarColors, ScrollState, ScrollView},
    text_align::paint_text_line,
};

/// Widget state progress the runtime animates (see [`Progress`]).
type AnimatedScalar = crate::Progress;

fn retained_subtree_contains(root: &WidgetPod, target: WidgetId) -> bool {
    if root.id() == target {
        return true;
    }

    struct Finder {
        target: WidgetId,
        found: bool,
    }

    impl WidgetPodVisitor for Finder {
        fn visit(&mut self, child: &WidgetPod) {
            if self.found {
                return;
            }
            if child.id() == self.target {
                self.found = true;
            } else {
                child.visit_children(self);
            }
        }
    }

    let mut finder = Finder {
        target,
        found: false,
    };
    root.visit_children(&mut finder);
    finder.found
}

fn first_focusable_in(root: &WidgetPod) -> Option<WidgetId> {
    if root.accepts_focus() {
        return Some(root.id());
    }

    struct Finder {
        target: Option<WidgetId>,
    }

    impl WidgetPodVisitor for Finder {
        fn visit(&mut self, child: &WidgetPod) {
            if self.target.is_some() {
                return;
            }
            if child.accepts_focus() {
                self.target = Some(child.id());
            } else {
                child.visit_children(self);
            }
        }
    }

    let mut finder = Finder { target: None };
    root.visit_children(&mut finder);
    finder.target
}

fn set_animation_target(
    animation: &mut AnimatedScalar,
    target: f32,
    duration: f64,
    easing: crate::Easing,
    ctx: &mut EventCtx,
) -> bool {
    animation.animate(target, crate::AnimationSpec::tween(duration, easing), ctx)
}

fn set_hover_animation_target(
    animation: &mut AnimatedScalar,
    target: f32,
    theme: &DefaultTheme,
    ctx: &mut EventCtx,
) -> bool {
    set_animation_target(
        animation,
        target,
        theme.motion.hover_duration(),
        theme.motion.hover_easing(),
        ctx,
    )
}

fn set_press_animation_target(
    animation: &mut AnimatedScalar,
    target: f32,
    theme: &DefaultTheme,
    ctx: &mut EventCtx,
) -> bool {
    set_animation_target(
        animation,
        target,
        theme.motion.press_duration(),
        theme.motion.press_easing(),
        ctx,
    )
}

fn set_focus_animation_target(
    animation: &mut AnimatedScalar,
    target: f32,
    theme: &DefaultTheme,
    ctx: &mut EventCtx,
) -> bool {
    set_animation_target(
        animation,
        target,
        theme.motion.focus_duration(),
        theme.motion.focus_easing(),
        ctx,
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatingViewConfig {
    pub title: String,
    pub bounds: Rect,
    pub min_size: Size,
    pub visible: bool,
    /// Whether the view has a close button in its title bar, and closes on
    /// Escape. Closing hides the view.
    pub closable: bool,
}

impl Default for FloatingViewConfig {
    fn default() -> Self {
        Self::new("", Rect::ZERO)
    }
}

impl FloatingViewConfig {
    pub fn new(title: impl Into<String>, bounds: Rect) -> Self {
        Self {
            title: title.into(),
            bounds,
            min_size: Size::new(220.0, 160.0),
            visible: true,
            closable: false,
        }
    }

    /// Give the view a close button, and close it on Escape. Closing hides
    /// the view; show it again with [`FloatingWorkspaceState::set_view_visible`].
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// The smallest the view can be resized to; the workspace keeps it at
    /// least 120 by 120.
    pub fn min_size(mut self, min_size: Size) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatingViewSnapshot {
    pub id: u64,
    pub title: String,
    pub bounds: Rect,
    pub min_size: Size,
    pub visible: bool,
    pub maximized: bool,
    pub closable: bool,
    pub surface_widget_id: Option<WidgetId>,
}

#[derive(Debug, Clone, PartialEq)]
struct FloatingViewState {
    id: u64,
    title: String,
    bounds: Rect,
    min_size: Size,
    visible: bool,
    closable: bool,
    surface_widget_id: Option<WidgetId>,
}

#[derive(Debug, Default)]
struct FloatingWorkspaceStateInner {
    next_id: u64,
    views: Vec<FloatingViewState>,
    z_order: Vec<u64>,
    maximized_view: Option<u64>,
    active_resize_view: Option<u64>,
}

#[derive(Clone, Default)]
pub struct FloatingWorkspaceState {
    inner: Arc<Mutex<FloatingWorkspaceStateInner>>,
}

impl FloatingWorkspaceState {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_inner(&self) -> MutexGuard<'_, FloatingWorkspaceStateInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn add_view(&self, config: FloatingViewConfig) -> u64 {
        let mut inner = self.lock_inner();
        let id = inner.next_id.max(1);
        inner.next_id = id + 1;
        inner.views.push(FloatingViewState {
            id,
            title: config.title,
            bounds: config.bounds,
            min_size: Size::new(
                config.min_size.width.max(120.0),
                config.min_size.height.max(120.0),
            ),
            visible: config.visible,
            closable: config.closable,
            surface_widget_id: None,
        });
        inner.z_order.push(id);
        id
    }

    pub fn snapshots(&self) -> Vec<FloatingViewSnapshot> {
        let inner = self.lock_inner();
        inner
            .views
            .iter()
            .map(|view| FloatingViewSnapshot {
                id: view.id,
                title: view.title.clone(),
                bounds: view.bounds,
                min_size: view.min_size,
                visible: view.visible,
                maximized: inner.maximized_view == Some(view.id),
                closable: view.closable,
                surface_widget_id: view.surface_widget_id,
            })
            .collect()
    }

    pub fn snapshot(&self, view_id: u64) -> Option<FloatingViewSnapshot> {
        let inner = self.lock_inner();
        inner
            .views
            .iter()
            .find(|view| view.id == view_id)
            .map(|view| FloatingViewSnapshot {
                id: view.id,
                title: view.title.clone(),
                bounds: view.bounds,
                min_size: view.min_size,
                visible: view.visible,
                maximized: inner.maximized_view == Some(view.id),
                closable: view.closable,
                surface_widget_id: view.surface_widget_id,
            })
    }

    pub fn set_view_surface_widget(&self, view_id: u64, widget_id: WidgetId) -> bool {
        let mut inner = self.lock_inner();
        let Some(view) = inner.views.iter_mut().find(|view| view.id == view_id) else {
            return false;
        };
        if view.surface_widget_id == Some(widget_id) {
            return false;
        }
        view.surface_widget_id = Some(widget_id);
        true
    }

    pub fn view_surface_widget_id(&self, view_id: u64) -> Option<WidgetId> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .views
            .iter()
            .find(|view| view.id == view_id)
            .and_then(|view| view.surface_widget_id)
    }

    pub fn set_view_visible(&self, view_id: u64, visible: bool) -> bool {
        let mut inner = self.lock_inner();
        let Some(view) = inner.views.iter_mut().find(|view| view.id == view_id) else {
            return false;
        };
        if view.visible == visible {
            return false;
        }
        view.visible = visible;
        if !visible && inner.maximized_view == Some(view_id) {
            inner.maximized_view = None;
        }
        true
    }

    pub fn toggle_view_visible(&self, view_id: u64) -> Option<bool> {
        let next = self.snapshot(view_id).map(|view| !view.visible)?;
        self.set_view_visible(view_id, next);
        Some(next)
    }

    pub fn set_view_bounds(&self, view_id: u64, bounds: Rect) -> bool {
        let mut inner = self.lock_inner();
        let Some(view) = inner.views.iter_mut().find(|view| view.id == view_id) else {
            return false;
        };
        if view.bounds == bounds {
            return false;
        }
        view.bounds = bounds;
        true
    }

    pub fn bring_to_front(&self, view_id: u64) -> bool {
        let mut inner = self.lock_inner();
        let Some(index) = inner.z_order.iter().position(|id| *id == view_id) else {
            return false;
        };
        if index + 1 == inner.z_order.len() {
            return false;
        }
        let id = inner.z_order.remove(index);
        inner.z_order.push(id);
        true
    }

    pub fn set_view_maximized(&self, view_id: u64, maximized: bool) -> bool {
        let mut inner = self.lock_inner();
        let Some(index) = inner.views.iter().position(|view| view.id == view_id) else {
            return false;
        };
        if maximized {
            inner.views[index].visible = true;
            let ordering_changed =
                if let Some(order_index) = inner.z_order.iter().position(|id| *id == view_id) {
                    if order_index + 1 == inner.z_order.len() {
                        false
                    } else {
                        let id = inner.z_order.remove(order_index);
                        inner.z_order.push(id);
                        true
                    }
                } else {
                    inner.z_order.push(view_id);
                    true
                };
            if inner.maximized_view == Some(view_id) {
                return ordering_changed;
            }
            inner.maximized_view = Some(view_id);
            return true;
        }

        if inner.maximized_view != Some(view_id) {
            return false;
        }
        inner.maximized_view = None;
        true
    }

    pub fn active_view_ids(&self) -> Vec<u64> {
        let inner = self.lock_inner();
        if let Some(maximized) = inner.maximized_view {
            return inner
                .views
                .iter()
                .find(|view| view.id == maximized && view.visible)
                .map(|view| vec![view.id])
                .unwrap_or_default();
        }

        inner
            .z_order
            .iter()
            .copied()
            .filter(|id| {
                inner
                    .views
                    .iter()
                    .any(|view| view.id == *id && view.visible)
            })
            .collect()
    }

    pub fn active_resize_view(&self) -> Option<u64> {
        self.lock_inner().active_resize_view
    }

    pub fn set_active_resize_view(&self, view_id: Option<u64>) -> bool {
        let mut inner = self.lock_inner();
        if inner.active_resize_view == view_id {
            return false;
        }
        inner.active_resize_view = view_id;
        true
    }
}

struct FloatingWorkspaceEntry {
    view_id: u64,
    child: WidgetPod,
}

enum FloatingWorkspaceGestureKind {
    Move,
    Resize,
}

struct FloatingWorkspaceGesture {
    view_id: u64,
    pointer_id: u64,
    kind: FloatingWorkspaceGestureKind,
    pointer_origin: Point,
    initial_bounds: Rect,
}

/// The theme a [`FloatingWorkspace`] shares with the frames of its views,
/// which paint for it, and the colors it gives their scroll bars. The
/// workspace's setters change them, also after views are added, and each
/// frame builds its close button and scroll bars again when they change.
#[derive(Clone, Default)]
struct FloatingTheme(Rc<RefCell<FloatingThemeSource>>);

#[derive(Default)]
struct FloatingThemeSource {
    theme: WidgetTheme,
    scroll_bar_colors: ScrollBarColorSource,
    /// Counts the changes to `theme` and `scroll_bar_colors`, so that a
    /// frame can tell whether the parts it built still take them from where
    /// the workspace does.
    revision: u64,
}

impl FloatingTheme {
    fn set(&self, theme: DefaultTheme) {
        let mut source = self.0.borrow_mut();
        source.theme.set(theme);
        source.revision += 1;
    }

    fn set_reader(&self, reader: impl Fn() -> DefaultTheme + 'static) {
        let mut source = self.0.borrow_mut();
        source.theme.set_reader(reader);
        source.revision += 1;
    }

    fn set_scroll_bar_colors(&self, colors: ScrollBarColorSource) {
        let mut source = self.0.borrow_mut();
        source.scroll_bar_colors = colors;
        source.revision += 1;
    }

    fn follow(&self, ctx: &impl ThemeContext) {
        self.0.borrow().theme.follow(ctx);
    }

    fn get(&self) -> DefaultTheme {
        self.0.borrow().theme.get()
    }

    fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    /// Where the parts a frame builds take their theme from.
    fn source(&self) -> WidgetTheme {
        self.0.borrow().theme.clone()
    }

    /// Where the scroll bars a frame builds take their colors from.
    fn scroll_bar_colors(&self) -> ScrollBarColorSource {
        self.0.borrow().scroll_bar_colors.clone()
    }
}

pub struct FloatingWorkspace {
    theme: FloatingTheme,
    name: Option<String>,
    state: FloatingWorkspaceState,
    views: Vec<FloatingWorkspaceEntry>,
    gesture: Option<FloatingWorkspaceGesture>,
    transparent: bool,
}

impl FloatingWorkspace {
    pub fn new(state: FloatingWorkspaceState) -> Self {
        Self {
            theme: FloatingTheme::default(),
            name: None,
            state,
            views: Vec::new(),
            gesture: None,
            transparent: false,
        }
    }

    /// Lay the views over whatever is behind the workspace: it paints no
    /// background, and points outside every view reach what is behind it.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    /// Sets the theme of the workspace and of the frames of its views, in
    /// place of the theme it inherits.
    pub fn theme(self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    pub fn theme_when<F>(self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    /// Sets colors of their own for the scroll bars of the workspace's
    /// views, which show when a view's content overflows it. A field left
    /// unset keeps following the workspace's theme. See [`ScrollBarColors`].
    pub fn scroll_bar_colors(self, colors: ScrollBarColors) -> Self {
        self.theme
            .set_scroll_bar_colors(ScrollBarColorSource::Fixed(colors));
        self
    }

    /// Makes the colors of the views' scroll bars from the workspace's
    /// theme, and again whenever that theme changes. A field `colors` leaves
    /// unset keeps following the theme.
    pub fn scroll_bar_colors_with_theme(
        self,
        colors: impl Fn(&DefaultTheme) -> ScrollBarColors + 'static,
    ) -> Self {
        self.theme
            .set_scroll_bar_colors(ScrollBarColorSource::with_theme(colors));
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn shared_state(&self) -> FloatingWorkspaceState {
        self.state.clone()
    }

    pub fn with_view<W>(mut self, config: FloatingViewConfig, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.push_view(config, child);
        self
    }

    /// Attach a child to a view that was already registered in `state`.
    ///
    /// This is useful for language bindings and restored layouts where view
    /// identities are allocated before the retained widget is constructed.
    pub fn with_registered_view<W>(mut self, view_id: u64, child: W) -> Self
    where
        W: Widget + 'static,
    {
        assert!(
            self.state.snapshot(view_id).is_some(),
            "floating workspace view must be registered before attaching its widget"
        );
        let child = WidgetPod::new(FloatingViewSurface::new(
            self.theme.clone(),
            self.state.clone(),
            view_id,
            child,
        ));
        self.state.set_view_surface_widget(view_id, child.id());
        self.views.push(FloatingWorkspaceEntry { view_id, child });
        self
    }

    pub fn push_view<W>(&mut self, config: FloatingViewConfig, child: W) -> u64
    where
        W: Widget + 'static,
    {
        let view_id = self.state.add_view(config);
        let child = WidgetPod::new(FloatingViewSurface::new(
            self.theme.clone(),
            self.state.clone(),
            view_id,
            child,
        ));
        self.state.set_view_surface_widget(view_id, child.id());
        self.views.push(FloatingWorkspaceEntry { view_id, child });
        view_id
    }

    fn entry(&self, view_id: u64) -> Option<&FloatingWorkspaceEntry> {
        self.views.iter().find(|entry| entry.view_id == view_id)
    }

    fn entry_mut(&mut self, view_id: u64) -> Option<&mut FloatingWorkspaceEntry> {
        self.views.iter_mut().find(|entry| entry.view_id == view_id)
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn active_view_ids(&self) -> Vec<u64> {
        self.state.active_view_ids()
    }

    fn frontmost_hit(&self, host_bounds: Rect, position: Point) -> Option<FloatingWorkspaceHit> {
        let theme = self.resolved_theme();
        self.active_view_ids()
            .into_iter()
            .rev()
            .filter_map(|view_id| self.state.snapshot(view_id))
            .find_map(|view| {
                let bounds = resolved_floating_view_bounds(&theme, host_bounds, &view);
                if !bounds.contains(position) {
                    return None;
                }

                if !view.maximized
                    && floating_view_resize_handle_rect(&theme, bounds).contains(position)
                {
                    return Some(FloatingWorkspaceHit {
                        view_id: view.id,
                        region: FloatingWorkspaceHitRegion::ResizeHandle,
                    });
                }

                if !view.maximized
                    && view.closable
                    && floating_view_close_button_rect(&theme, bounds).contains(position)
                {
                    return Some(FloatingWorkspaceHit {
                        view_id: view.id,
                        region: FloatingWorkspaceHitRegion::CloseButton,
                    });
                }

                if !view.maximized
                    && floating_view_title_bar_rect(&theme, bounds).contains(position)
                {
                    return Some(FloatingWorkspaceHit {
                        view_id: view.id,
                        region: FloatingWorkspaceHitRegion::TitleBar,
                    });
                }

                Some(FloatingWorkspaceHit {
                    view_id: view.id,
                    region: FloatingWorkspaceHitRegion::Body,
                })
            })
    }

    fn update_drag(&mut self, host_bounds: Rect, position: Point) -> Option<Rect> {
        let Some(gesture) = &self.gesture else {
            return None;
        };
        let view = self.state.snapshot(gesture.view_id)?;

        let delta = position - gesture.pointer_origin;
        let previous_bounds = view.bounds;
        let next_bounds = match gesture.kind {
            FloatingWorkspaceGestureKind::Move => Rect::new(
                gesture.initial_bounds.x() + delta.x,
                gesture.initial_bounds.y() + delta.y,
                gesture.initial_bounds.width(),
                gesture.initial_bounds.height(),
            ),
            FloatingWorkspaceGestureKind::Resize => Rect::new(
                gesture.initial_bounds.x(),
                gesture.initial_bounds.y(),
                gesture.initial_bounds.width() + delta.x,
                gesture.initial_bounds.height() + delta.y,
            ),
        };
        let theme = self.resolved_theme();
        let clamped = clamp_floating_view_bounds(&theme, host_bounds, next_bounds, view.min_size);
        if !self.state.set_view_bounds(view.id, clamped) {
            return None;
        }

        Some(previous_bounds.union(clamped))
    }
}

impl Widget for FloatingWorkspace {
    fn depends_on_global_position(&self) -> bool {
        // Floating windows are clamped to the current workspace rectangle.
        true
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Move
                    && self
                        .gesture
                        .as_ref()
                        .is_some_and(|gesture| gesture.pointer_id == pointer.pointer_id) =>
            {
                let resizing = self.gesture.as_ref().is_some_and(|gesture| {
                    matches!(gesture.kind, FloatingWorkspaceGestureKind::Resize)
                });
                let refresh_target = if resizing {
                    self.gesture
                        .as_ref()
                        .and_then(|gesture| self.state.view_surface_widget_id(gesture.view_id))
                        .unwrap_or(ctx.widget_id())
                } else {
                    ctx.widget_id()
                };
                if let Some(dirty_region) = self.update_drag(ctx.bounds(), pointer.position) {
                    if resizing {
                        request_widget_refresh(ctx, refresh_target, true, false, dirty_region);
                    } else {
                        request_widget_refresh(ctx, refresh_target, false, false, dirty_region);
                    }
                }
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && pointer.button == Some(PointerButton::Primary)
                    && self
                        .gesture
                        .as_ref()
                        .is_some_and(|gesture| gesture.pointer_id == pointer.pointer_id) =>
            {
                let active_view = self.gesture.as_ref().and_then(|gesture| {
                    matches!(gesture.kind, FloatingWorkspaceGestureKind::Resize)
                        .then_some(gesture.view_id)
                });
                if self.state.set_active_resize_view(None) {
                    let refresh_target = active_view
                        .and_then(|view_id| self.state.view_surface_widget_id(view_id))
                        .unwrap_or(ctx.widget_id());
                    let refresh_region = active_view
                        .and_then(|view_id| self.state.snapshot(view_id).map(|view| view.bounds))
                        .unwrap_or(ctx.bounds());
                    request_widget_refresh(ctx, refresh_target, true, false, refresh_region);
                }
                self.gesture = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    && self
                        .gesture
                        .as_ref()
                        .is_some_and(|gesture| gesture.pointer_id == pointer.pointer_id) =>
            {
                let active_view = self.gesture.as_ref().and_then(|gesture| {
                    matches!(gesture.kind, FloatingWorkspaceGestureKind::Resize)
                        .then_some(gesture.view_id)
                });
                if self.state.set_active_resize_view(None) {
                    let refresh_target = active_view
                        .and_then(|view_id| self.state.view_surface_widget_id(view_id))
                        .unwrap_or(ctx.widget_id());
                    let refresh_region = active_view
                        .and_then(|view_id| self.state.snapshot(view_id).map(|view| view.bounds))
                        .unwrap_or(ctx.bounds());
                    request_widget_refresh(ctx, refresh_target, true, false, refresh_region);
                }
                self.gesture = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary) =>
            {
                let Some(hit) = self.frontmost_hit(ctx.bounds(), pointer.position) else {
                    return;
                };

                let ordering_changed = self.state.bring_to_front(hit.view_id);
                if ordering_changed {
                    ctx.request_ordering();
                    ctx.request_paint();
                    ctx.request_hit_test();
                }

                let Some(view) = self.state.snapshot(hit.view_id) else {
                    return;
                };
                // A closable view takes focus from its frame, so Escape
                // closes it.
                if view.closable
                    && matches!(
                        hit.region,
                        FloatingWorkspaceHitRegion::TitleBar
                            | FloatingWorkspaceHitRegion::ResizeHandle
                    )
                    && let Some(surface) = view.surface_widget_id
                {
                    ctx.request_focus_for(surface);
                }
                let theme = self.resolved_theme();
                let bounds = resolved_floating_view_bounds(&theme, ctx.bounds(), &view);
                match hit.region {
                    FloatingWorkspaceHitRegion::TitleBar => {
                        self.gesture = Some(FloatingWorkspaceGesture {
                            view_id: hit.view_id,
                            pointer_id: pointer.pointer_id,
                            kind: FloatingWorkspaceGestureKind::Move,
                            pointer_origin: pointer.position,
                            initial_bounds: bounds,
                        });
                        ctx.request_pointer_capture(pointer.pointer_id);
                        ctx.set_handled();
                    }
                    FloatingWorkspaceHitRegion::ResizeHandle => {
                        self.state.set_active_resize_view(Some(hit.view_id));
                        self.gesture = Some(FloatingWorkspaceGesture {
                            view_id: hit.view_id,
                            pointer_id: pointer.pointer_id,
                            kind: FloatingWorkspaceGestureKind::Resize,
                            pointer_origin: pointer.position,
                            initial_bounds: bounds,
                        });
                        ctx.request_pointer_capture(pointer.pointer_id);
                        ctx.set_handled();
                    }
                    FloatingWorkspaceHitRegion::CloseButton | FloatingWorkspaceHitRegion::Body => {}
                }
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let snapshots = self.state.snapshots();
        let fallback = snapshots.iter().fold(Size::ZERO, |size, view| {
            Size::new(
                size.width.max(view.bounds.max_x().max(0.0)),
                size.height.max(view.bounds.max_y().max(0.0)),
            )
        });
        let size = constraints.clamp(Size::new(
            if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                fallback.width
            },
            if constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                fallback.height
            },
        ));

        let host_bounds = Rect::from_origin_size(Point::ZERO, size);
        let theme = self.resolved_theme();
        for view_id in self.active_view_ids() {
            let Some(snapshot) = self.state.snapshot(view_id) else {
                continue;
            };
            let bounds = resolved_floating_view_bounds(&theme, host_bounds, &snapshot);
            if let Some(entry) = self.entry_mut(view_id) {
                entry.child.measure(ctx, Constraints::tight(bounds.size));
            }
        }

        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        for view_id in self.active_view_ids() {
            let Some(snapshot) = self.state.snapshot(view_id) else {
                continue;
            };
            let resolved = resolved_floating_view_bounds(&theme, bounds, &snapshot);
            if !snapshot.maximized && resolved != snapshot.bounds {
                self.state.set_view_bounds(view_id, resolved);
            }
            if let Some(entry) = self.entry_mut(view_id) {
                entry.child.arrange(ctx, resolved);
            }
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        if !self.transparent {
            let theme = self.resolved_theme();
            let palette = theme.palette;
            ctx.fill_bounds(palette.control);
            ctx.fill_rect(
                ctx.bounds().inflate(
                    -theme.metrics.floating_workspace_margin,
                    -theme.metrics.floating_workspace_margin,
                ),
                palette.surface_raised.with_alpha(0.72),
            );
        }

        for view_id in self.active_view_ids() {
            if let Some(entry) = self.entry(view_id) {
                entry.child.paint(ctx);
            }
        }
    }

    fn stack_host_options(&self) -> Option<StackHostOptions> {
        Some(StackHostOptions {
            order_policy: StackOrderPolicy::FocusFronted,
        })
    }

    fn hit_test_self(&self) -> bool {
        !self.transparent
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(
            ctx.widget_id(),
            SemanticsRole::GenericContainer,
            ctx.bounds(),
        );
        node.name = self.name.clone();
        node.state.focused = ctx.is_focused();
        ctx.push(node);

        for view_id in self.active_view_ids() {
            if let Some(entry) = self.entry(view_id) {
                entry.child.semantics(ctx);
            }
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for view_id in self.active_view_ids() {
            if let Some(entry) = self.entry(view_id) {
                visitor.visit(&entry.child);
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for view_id in self.active_view_ids() {
            if let Some(entry) = self.entry_mut(view_id) {
                visitor.visit(&mut entry.child);
            }
        }
    }
}

struct FloatingWorkspaceHit {
    view_id: u64,
    region: FloatingWorkspaceHitRegion,
}

enum FloatingWorkspaceHitRegion {
    TitleBar,
    CloseButton,
    ResizeHandle,
    Body,
}

struct FloatingViewSurface {
    theme: FloatingTheme,
    /// The [`FloatingTheme::revision`] the close button was built at.
    parts_revision: u64,
    state: FloatingWorkspaceState,
    view_id: u64,
    host: SingleChild,
    /// The close button of a closable view.
    close: Option<SingleChild>,
}

impl FloatingViewSurface {
    fn new<W>(theme: FloatingTheme, state: FloatingWorkspaceState, view_id: u64, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            parts_revision: theme.revision(),
            close: Self::close_button(&theme.source(), &state, view_id),
            host: SingleChild::new(FloatingViewHost::new(
                theme.clone(),
                state.clone(),
                view_id,
                child,
            )),
            theme,
            state,
            view_id,
        }
    }

    /// The close button of a closable view.
    fn close_button(
        theme: &WidgetTheme,
        state: &FloatingWorkspaceState,
        view_id: u64,
    ) -> Option<SingleChild> {
        state
            .snapshot(view_id)
            .filter(|view| view.closable)
            .map(|view| {
                let close_state = state.clone();
                SingleChild::new(
                    IconButton::new(IconGlyph::Close, format!("Close {}", view.title))
                        .appearance(ButtonAppearance::Ghost)
                        .on_press_with_ctx(move |ctx| close_view(&close_state, view_id, ctx))
                        .theme_from(theme),
                )
            })
    }

    /// Builds the close button again if the workspace's theme was set
    /// after it was built.
    fn refresh_parts(&mut self) {
        let revision = self.theme.revision();
        if revision != self.parts_revision {
            self.parts_revision = revision;
            self.close = Self::close_button(&self.theme.source(), &self.state, self.view_id);
        }
    }

    fn shows_close_button(&self) -> bool {
        self.close.is_some()
            && self
                .state
                .snapshot(self.view_id)
                .is_some_and(|view| !view.maximized)
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }
}

impl Widget for FloatingViewSurface {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Keyboard(key) = event
            && self.close.is_some()
            && ctx.phase() != EventPhase::Capture
            && key.state == KeyState::Pressed
            && key.key == "Escape"
        {
            close_view(&self.state, self.view_id, ctx);
            ctx.set_handled();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        self.refresh_parts();
        let size = self.host.measure(ctx, constraints);
        if self.shows_close_button() {
            let button = floating_view_close_button_rect(
                &self.resolved_theme(),
                Rect::from_origin_size(Point::ZERO, constraints.max),
            );
            if let Some(close) = &mut self.close {
                close.measure(ctx, Constraints::tight(button.size));
            }
        }
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        self.host.arrange(ctx, bounds);
        if self.shows_close_button() {
            let button = floating_view_close_button_rect(&self.resolved_theme(), bounds);
            if let Some(close) = &mut self.close {
                close.arrange(ctx, button);
            }
        }
    }

    fn accepts_focus(&self) -> bool {
        self.close.is_some()
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let Some(view) = self.state.snapshot(self.view_id) else {
            return;
        };

        let theme = self.resolved_theme();
        let palette = theme.palette;
        let metrics = theme.metrics;
        let border_width = metrics.border_width.max(1.0);
        ctx.push_clip_rect(ctx.bounds());
        ctx.fill_rect(ctx.bounds(), palette.surface_raised);
        if !view.maximized {
            let title_bar = floating_view_title_bar_rect(&theme, ctx.bounds());
            ctx.fill_rect(title_bar, palette.control_active);
            let title_padding = metrics.floating_view_title_padding;
            let text_end = if view.closable {
                floating_view_close_button_rect(&theme, ctx.bounds()).x()
            } else {
                title_bar.max_x() - title_padding.right
            };
            let text_slot = Rect::new(
                title_bar.x() + title_padding.left,
                title_bar.y() + title_padding.top,
                (text_end - title_bar.x() - title_padding.left).max(0.0),
                (title_bar.height() - title_padding.top - title_padding.bottom).max(0.0),
            );
            let title_style = theme.text_style(palette.text);
            ctx.push_clip_rect(text_slot);
            paint_text_line(ctx, text_slot, &view.title, &title_style, TextAlign::Start);
            ctx.pop_clip();
            if self.shows_close_button()
                && let Some(close) = &self.close
            {
                close.paint(ctx);
            }
        }
        self.host.paint(ctx);
        if !view.maximized {
            stroke_border(
                ctx,
                ctx.bounds(),
                0.0,
                physical_pixels(ctx, border_width),
                palette.border,
            );
            let handle = floating_view_resize_handle_rect(&theme, ctx.bounds());
            let accent = palette.border.with_alpha(0.95);
            let first_length = (metrics.floating_view_resize_handle_size * 0.56).max(6.0);
            let second_length = (metrics.floating_view_resize_handle_size * 0.34).max(4.0);
            let handle_inset = metrics.border_width.max(1.0);
            let handle_stroke = metrics.border_width.max(1.0) + 0.5;
            ctx.stroke(
                diagonal_handle_path(handle, first_length, handle_inset),
                accent,
                StrokeStyle::new(handle_stroke),
            );
            ctx.stroke(
                diagonal_handle_path(handle, second_length, handle_inset + theme.spacing),
                accent.with_alpha(0.72),
                StrokeStyle::new(handle_stroke),
            );
        }
        ctx.pop_clip();
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: LayerCompositionMode::Normal,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(view) = self.state.snapshot(self.view_id) {
            let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Window, ctx.bounds());
            node.name = Some(view.title);
            node.state.focused = ctx.is_focused();
            ctx.push(node);
        }
        if self.shows_close_button()
            && let Some(close) = &self.close
        {
            close.semantics(ctx);
        }
        self.host.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.host.visit_children(visitor);
        if self.shows_close_button()
            && let Some(close) = &self.close
        {
            close.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        let shows_close_button = self.shows_close_button();
        self.host.visit_children_mut(visitor);
        if shows_close_button && let Some(close) = &mut self.close {
            close.visit_children_mut(visitor);
        }
    }
}

/// Hide a closable view, and lay the window out again without it.
fn close_view(state: &FloatingWorkspaceState, view_id: u64, ctx: &mut EventCtx) {
    if !state.set_view_visible(view_id, false) {
        return;
    }
    let window = InvalidationTarget::Window(ctx.window_id());
    for kind in [
        InvalidationKind::Measure,
        InvalidationKind::Ordering,
        InvalidationKind::Paint,
        InvalidationKind::HitTest,
        InvalidationKind::Semantics,
    ] {
        ctx.request(InvalidationRequest::new(window, kind));
    }
}

struct FloatingViewHost {
    theme: FloatingTheme,
    /// The [`FloatingTheme::revision`] the scroll bars were built at.
    parts_revision: u64,
    state: FloatingWorkspaceState,
    view_id: u64,
    content: SingleChild,
    scroll_state: ScrollState,
    gutter: Size,
    vertical_scroll_bar: SingleChild,
    horizontal_scroll_bar: SingleChild,
}

impl FloatingViewHost {
    fn new<W>(theme: FloatingTheme, state: FloatingWorkspaceState, view_id: u64, child: W) -> Self
    where
        W: Widget + 'static,
    {
        let scroll_state = ScrollState::new();
        let scroll_view = ScrollView::both(child)
            .state(scroll_state.clone())
            .scroll_bars(false)
            .viewport_size_hint(true)
            .name("Floating view content");
        let (vertical_scroll_bar, horizontal_scroll_bar) =
            Self::scroll_bars(&theme.source(), &theme.scroll_bar_colors(), &scroll_state);
        Self {
            parts_revision: theme.revision(),
            theme,
            state,
            view_id,
            vertical_scroll_bar,
            horizontal_scroll_bar,
            content: SingleChild::new(scroll_view),
            scroll_state,
            gutter: Size::ZERO,
        }
    }

    /// The vertical and horizontal scroll bars beside the view's content.
    fn scroll_bars(
        theme: &WidgetTheme,
        colors: &ScrollBarColorSource,
        scroll_state: &ScrollState,
    ) -> (SingleChild, SingleChild) {
        (
            SingleChild::new(
                ScrollBar::vertical(scroll_state.clone())
                    .theme_from(theme)
                    .colors_from(colors)
                    .name("Vertical scroll bar"),
            ),
            SingleChild::new(
                ScrollBar::horizontal(scroll_state.clone())
                    .theme_from(theme)
                    .colors_from(colors)
                    .name("Horizontal scroll bar"),
            ),
        )
    }

    /// Builds the scroll bars again if the workspace's theme or its scroll
    /// bar colors were set after they were built.
    fn refresh_parts(&mut self) {
        let revision = self.theme.revision();
        if revision != self.parts_revision {
            self.parts_revision = revision;
            (self.vertical_scroll_bar, self.horizontal_scroll_bar) = Self::scroll_bars(
                &self.theme.source(),
                &self.theme.scroll_bar_colors(),
                &self.scroll_state,
            );
        }
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn resizing(&self) -> bool {
        self.state.active_resize_view() == Some(self.view_id)
    }
}

impl Widget for FloatingViewHost {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        self.refresh_parts();
        let Some(view) = self.state.snapshot(self.view_id) else {
            return constraints.max;
        };
        let theme = self.resolved_theme();
        let outer = constraints.max;
        let probe = Rect::from_origin_size(Point::ZERO, outer);
        let content = floating_view_content_rect(&theme, probe, view.maximized);
        let thickness = theme.metrics.scroll_bar_thickness;
        self.gutter = Size::ZERO;
        for _ in 0..3 {
            let viewport = crate::containers::scroll_viewport_size(content.size, self.gutter);
            self.content.measure(ctx, Constraints::tight(viewport));
            let next = crate::containers::scroll_bar_gutter(
                true,
                crate::ScrollAxes::Both,
                content.size,
                self.scroll_state.content_size(),
                thickness,
            );
            if next == self.gutter {
                break;
            }
            self.gutter = next;
        }
        self.vertical_scroll_bar.measure(
            ctx,
            Constraints::tight(Size::new(thickness, content.height())),
        );
        self.horizontal_scroll_bar.measure(
            ctx,
            Constraints::tight(Size::new(content.width(), thickness)),
        );
        constraints.clamp(outer)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        let Some(view) = self.state.snapshot(self.view_id) else {
            return;
        };
        let theme = self.resolved_theme();
        let content = floating_view_content_rect(&theme, bounds, view.maximized);
        self.gutter = crate::containers::scroll_bar_gutter(
            true,
            crate::ScrollAxes::Both,
            content.size,
            self.scroll_state.content_size(),
            theme.metrics.scroll_bar_thickness,
        );
        let viewport = crate::containers::scroll_viewport_size(content.size, self.gutter);
        self.content
            .arrange(ctx, Rect::from_origin_size(content.origin, viewport));
        self.vertical_scroll_bar.arrange(
            ctx,
            Rect::new(
                content.x() + viewport.width,
                content.y(),
                self.gutter.width,
                viewport.height,
            ),
        );
        self.horizontal_scroll_bar.arrange(
            ctx,
            Rect::new(
                content.x(),
                content.y() + viewport.height,
                viewport.width,
                self.gutter.height,
            ),
        );
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        ctx.push_clip_rect(ctx.bounds());
        self.content.paint(ctx);
        if !self.resizing() {
            if self.gutter.width > 0.0 {
                self.vertical_scroll_bar.paint(ctx);
            }
            if self.gutter.height > 0.0 {
                self.horizontal_scroll_bar.paint(ctx);
            }
        }
        ctx.pop_clip();
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: if self.resizing() {
                LayerCompositionMode::Normal
            } else {
                LayerCompositionMode::Scroll
            },
        }
    }

    fn stack_host_options(&self) -> Option<StackHostOptions> {
        Some(StackHostOptions::default())
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.content.semantics(ctx);
        if !self.resizing() {
            if self.gutter.width > 0.0 {
                self.vertical_scroll_bar.semantics(ctx);
            }
            if self.gutter.height > 0.0 {
                self.horizontal_scroll_bar.semantics(ctx);
            }
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.content.visit_children(visitor);
        if self.gutter.width > 0.0 && !self.resizing() {
            self.vertical_scroll_bar.visit_children(visitor);
        }
        if self.gutter.height > 0.0 && !self.resizing() {
            self.horizontal_scroll_bar.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.content.visit_children_mut(visitor);
        if self.gutter.width > 0.0 && !self.resizing() {
            self.vertical_scroll_bar.visit_children_mut(visitor);
        }
        if self.gutter.height > 0.0 && !self.resizing() {
            self.horizontal_scroll_bar.visit_children_mut(visitor);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitExtent {
    Fraction(f32),
    Pixels(f32),
}

impl SplitExtent {
    fn normalized(self) -> Self {
        match self {
            Self::Fraction(fraction) => Self::Fraction(fraction.clamp(0.0, 1.0)),
            Self::Pixels(pixels) => Self::Pixels(pixels.max(0.0)),
        }
    }
}

impl Default for SplitExtent {
    fn default() -> Self {
        Self::Fraction(0.5)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitPaneSide {
    First,
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitStateSnapshot {
    pub extent: SplitExtent,
    pub collapsed: Option<SplitPaneSide>,
    pub last_expanded_extent: SplitExtent,
}

impl SplitStateSnapshot {
    pub fn new(extent: SplitExtent) -> Self {
        let extent = extent.normalized();
        Self {
            extent,
            collapsed: None,
            last_expanded_extent: extent,
        }
    }
}

impl Default for SplitStateSnapshot {
    fn default() -> Self {
        Self::new(SplitExtent::default())
    }
}

/// Cloneable, observable split-pane state.
///
/// Applications may persist [`Self::snapshot`] in their own settings system
/// and later restore it with [`Self::apply_snapshot`]. SUI owns no storage or
/// serialization policy.
#[derive(Clone, Debug)]
pub struct SplitState {
    snapshot: Signal<SplitStateSnapshot>,
}

impl SplitState {
    pub fn new(extent: SplitExtent) -> Self {
        Self {
            snapshot: Signal::named("SplitState", SplitStateSnapshot::new(extent)),
        }
    }

    pub fn fraction(fraction: f32) -> Self {
        Self::new(SplitExtent::Fraction(fraction))
    }

    pub fn pixels(pixels: f32) -> Self {
        Self::new(SplitExtent::Pixels(pixels))
    }

    pub fn snapshot(&self) -> SplitStateSnapshot {
        self.snapshot.get()
    }

    pub fn apply_snapshot(&self, snapshot: SplitStateSnapshot) -> bool {
        let extent = snapshot.extent.normalized();
        let last_expanded_extent = snapshot.last_expanded_extent.normalized();
        self.snapshot.set(SplitStateSnapshot {
            extent,
            collapsed: snapshot.collapsed,
            last_expanded_extent,
        })
    }

    pub fn set_extent(&self, extent: SplitExtent) -> bool {
        let extent = extent.normalized();
        self.snapshot.update(|snapshot| {
            snapshot.extent = extent;
            snapshot.last_expanded_extent = extent;
            snapshot.collapsed = None;
        })
    }

    pub fn set_fraction(&self, fraction: f32) -> bool {
        self.set_extent(SplitExtent::Fraction(fraction))
    }

    pub fn set_pixels(&self, pixels: f32) -> bool {
        self.set_extent(SplitExtent::Pixels(pixels))
    }

    pub fn collapse(&self, side: SplitPaneSide) -> bool {
        self.snapshot.update(|snapshot| {
            if snapshot.collapsed.is_none() {
                snapshot.last_expanded_extent = snapshot.extent;
            }
            snapshot.collapsed = Some(side);
        })
    }

    pub fn expand(&self) -> bool {
        self.snapshot.update(|snapshot| {
            if snapshot.collapsed.is_some() {
                snapshot.extent = snapshot.last_expanded_extent;
                snapshot.collapsed = None;
            }
        })
    }

    pub fn toggle(&self, side: SplitPaneSide) -> bool {
        if self.snapshot().collapsed == Some(side) {
            self.expand()
        } else {
            self.collapse(side)
        }
    }

    pub(crate) fn observable(&self) -> &Signal<SplitStateSnapshot> {
        &self.snapshot
    }
}

impl Default for SplitState {
    fn default() -> Self {
        Self::new(SplitExtent::default())
    }
}

#[doc(alias = "ResizablePane")]
pub struct SplitView {
    theme: WidgetTheme,
    name: Option<String>,
    axis: Axis,
    state: SplitState,
    snapshot: SplitStateSnapshot,
    ratio: f32,
    min_first: f32,
    min_second: f32,
    divider_thickness: Option<f32>,
    first: SingleChild,
    second: SingleChild,
    hovered: bool,
    hover_animation: AnimatedScalar,
    drag_animation: AnimatedScalar,
    focus_animation: AnimatedScalar,
    drag_pointer: Option<u64>,
    divider_bounds: Rect,
    on_change: Option<Box<dyn FnMut(f32)>>,
    on_change_with_ctx: Option<Box<dyn FnMut(&mut EventCtx, f32)>>,
    first_last_focus: Cell<Option<WidgetId>>,
    second_last_focus: Cell<Option<WidgetId>>,
    pending_focus_restore: Cell<Option<SplitPaneSide>>,
}

impl SplitView {
    pub fn new<W1, W2>(axis: Axis, first: W1, second: W2) -> Self
    where
        W1: Widget + 'static,
        W2: Widget + 'static,
    {
        Self {
            theme: WidgetTheme::default(),
            name: None,
            axis,
            state: SplitState::default(),
            snapshot: SplitStateSnapshot::default(),
            ratio: 0.5,
            min_first: 120.0,
            min_second: 120.0,
            divider_thickness: None,
            first: SingleChild::new(first),
            second: SingleChild::new(second),
            hovered: false,
            hover_animation: AnimatedScalar::new(0.0),
            drag_animation: AnimatedScalar::new(0.0),
            focus_animation: AnimatedScalar::new(0.0),
            drag_pointer: None,
            divider_bounds: Rect::ZERO,
            on_change: None,
            on_change_with_ctx: None,
            first_last_focus: Cell::new(None),
            second_last_focus: Cell::new(None),
            pending_focus_restore: Cell::new(None),
        }
    }

    pub fn horizontal<W1, W2>(first: W1, second: W2) -> Self
    where
        W1: Widget + 'static,
        W2: Widget + 'static,
    {
        Self::new(Axis::Horizontal, first, second)
    }

    pub fn vertical<W1, W2>(first: W1, second: W2) -> Self
    where
        W1: Widget + 'static,
        W2: Widget + 'static,
    {
        Self::new(Axis::Vertical, first, second)
    }

    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn ratio(mut self, ratio: f32) -> Self {
        self.set_ratio(ratio);
        self
    }

    pub fn extent(mut self, extent: SplitExtent) -> Self {
        self.set_extent(extent);
        self
    }

    pub fn state(mut self, state: SplitState) -> Self {
        self.snapshot = state.snapshot();
        self.state = state;
        self.ratio = self.resolved_ratio_for_available(1.0);
        self
    }

    pub fn split_state(&self) -> SplitState {
        self.state.clone()
    }

    pub fn set_ratio(&mut self, ratio: f32) -> bool {
        self.set_extent(SplitExtent::Fraction(ratio))
    }

    pub fn set_extent(&mut self, extent: SplitExtent) -> bool {
        let changed = self.state.set_extent(extent);
        self.snapshot = self.state.snapshot();
        if let SplitExtent::Fraction(ratio) = self.snapshot.extent {
            self.ratio = ratio;
        }
        changed
    }

    pub fn min_first(mut self, min_first: f32) -> Self {
        self.min_first = min_first.max(0.0);
        self
    }

    pub fn min_second(mut self, min_second: f32) -> Self {
        self.min_second = min_second.max(0.0);
        self
    }

    pub fn divider_thickness(mut self, divider_thickness: f32) -> Self {
        self.divider_thickness = Some(divider_thickness.max(0.0));
        self
    }

    pub fn on_change<F>(mut self, on_change: F) -> Self
    where
        F: FnMut(f32) + 'static,
    {
        self.on_change = Some(Box::new(on_change));
        self
    }

    /// [`Self::on_change`], with the event context first.
    pub fn on_change_with_ctx<F>(mut self, on_change: F) -> Self
    where
        F: FnMut(&mut EventCtx, f32) + 'static,
    {
        self.on_change_with_ctx = Some(Box::new(on_change));
        self
    }

    pub fn first(&self) -> &sui_runtime::WidgetPod {
        self.first.child()
    }

    pub fn first_mut(&mut self) -> &mut sui_runtime::WidgetPod {
        self.first.child_mut()
    }

    pub fn second(&self) -> &sui_runtime::WidgetPod {
        self.second.child()
    }

    pub fn second_mut(&mut self) -> &mut sui_runtime::WidgetPod {
        self.second.child_mut()
    }

    pub fn current_ratio(&self) -> f32 {
        self.ratio
    }

    pub fn current_snapshot(&self) -> SplitStateSnapshot {
        self.state.snapshot()
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn resolved_divider_thickness(&self) -> f32 {
        let theme = self.resolved_theme();
        self.divider_thickness
            .unwrap_or(theme.metrics.split_view_divider_thickness)
            .max(theme.metrics.border_width.max(1.0))
    }

    fn divider_rect(&self, bounds: Rect) -> Rect {
        self.divider_bounds.translate(bounds.origin.to_vector())
    }

    fn divider_hit_rect(&self, bounds: Rect) -> Rect {
        let divider = self.divider_rect(bounds);
        let theme = self.resolved_theme();
        let target = theme
            .metrics
            .split_view_drag_target_thickness
            .max(self.resolved_divider_thickness());
        let extra = ((target - axis_main(self.axis, divider.size)).max(0.0)) * 0.5;
        let hit = match self.axis {
            Axis::Horizontal => divider.inflate(extra, 0.0),
            Axis::Vertical => divider.inflate(0.0, extra),
        };

        hit.intersection(bounds).unwrap_or(divider)
    }

    fn allowed_first_main_range(&self, available: f32) -> (f32, f32) {
        let available = available.max(0.0);
        let lower = self.min_first.min(available);
        let upper = (available - self.min_second).max(0.0);

        if lower <= upper {
            (lower, upper)
        } else {
            (0.0, available)
        }
    }

    fn divider_main_offset(&self, bounds: Rect) -> f32 {
        let divider = self.resolved_divider_thickness();
        let available = (axis_main(self.axis, bounds.size) - divider).max(0.0);
        match self.snapshot.collapsed {
            Some(SplitPaneSide::First) => return 0.0,
            Some(SplitPaneSide::Second) => return available,
            None => {}
        }
        let (lower, upper) = self.allowed_first_main_range(available);
        self.resolved_first_main(available).clamp(lower, upper)
    }

    fn resolved_first_main(&self, available: f32) -> f32 {
        match self.snapshot.extent {
            SplitExtent::Fraction(fraction) => available * fraction,
            SplitExtent::Pixels(pixels) => pixels,
        }
    }

    fn resolved_ratio_for_available(&self, available: f32) -> f32 {
        if available <= f32::EPSILON {
            return self.ratio.clamp(0.0, 1.0);
        }
        match self.snapshot.collapsed {
            Some(SplitPaneSide::First) => 0.0,
            Some(SplitPaneSide::Second) => 1.0,
            None => (self.resolved_first_main(available) / available).clamp(0.0, 1.0),
        }
    }

    fn sync_snapshot(&mut self, snapshot: SplitStateSnapshot, available: Option<f32>) {
        let previous_collapsed = self.snapshot.collapsed;
        self.snapshot = snapshot;
        if previous_collapsed != self.snapshot.collapsed {
            match previous_collapsed {
                Some(SplitPaneSide::First)
                    if self.snapshot.collapsed != Some(SplitPaneSide::First) =>
                {
                    self.pending_focus_restore.set(Some(SplitPaneSide::First));
                }
                Some(SplitPaneSide::Second)
                    if self.snapshot.collapsed != Some(SplitPaneSide::Second) =>
                {
                    self.pending_focus_restore.set(Some(SplitPaneSide::Second));
                }
                _ => {}
            }
        }
        if let Some(available) = available {
            self.ratio = self.resolved_ratio_for_available(available);
        } else if let SplitExtent::Fraction(ratio) = self.snapshot.extent {
            self.ratio = ratio;
        }
    }

    fn update_extent_from_first_main(&mut self, first_main: f32, available: f32) -> bool {
        let extent = match self.snapshot.extent {
            SplitExtent::Fraction(_) => SplitExtent::Fraction(if available <= f32::EPSILON {
                0.0
            } else {
                first_main / available
            }),
            SplitExtent::Pixels(_) => SplitExtent::Pixels(first_main),
        };
        let changed = self.state.set_extent(extent);
        self.sync_snapshot(self.state.snapshot(), Some(available));
        changed
    }

    fn update_hover(&mut self, hovered: bool, ctx: &mut EventCtx) {
        if self.hovered != hovered {
            let theme = self.resolved_theme();
            self.hovered = hovered;
            set_hover_animation_target(
                &mut self.hover_animation,
                hovered as u8 as f32,
                &theme,
                ctx,
            );
            ctx.request_paint();
            ctx.request_semantics();
        }
    }

    fn set_dragging(&mut self, dragging: bool, ctx: &mut EventCtx) {
        let theme = self.resolved_theme();
        set_press_animation_target(&mut self.drag_animation, dragging as u8 as f32, &theme, ctx);
        ctx.request_paint();
        ctx.request_semantics();
    }

    fn set_ratio_from_position(&mut self, ctx: &mut EventCtx, bounds: Rect, position: Point) {
        let divider = self.resolved_divider_thickness();
        let total = (axis_main(self.axis, bounds.size) - divider).max(0.0);
        if total <= 0.0 {
            return;
        }

        let pointer_main = axis_position(self.axis, position) - axis_origin(self.axis, bounds);
        let (lower, upper) = self.allowed_first_main_range(total);
        let clamped = pointer_main.clamp(lower, upper);
        if self.update_extent_from_first_main(clamped, total) {
            self.notify_change(ctx);
        }
    }

    fn nudge_ratio(&mut self, ctx: &mut EventCtx, delta: f32, available: f32) {
        let next = (self.ratio + delta).clamp(0.0, 1.0);
        self.set_first_main_and_notify(ctx, next * available, available);
    }

    fn set_first_main_and_notify(&mut self, ctx: &mut EventCtx, first_main: f32, available: f32) {
        if self.update_extent_from_first_main(first_main, available) {
            self.notify_change(ctx);
        }
    }

    /// Report the new split ratio to both change callbacks.
    fn notify_change(&mut self, ctx: &mut EventCtx) {
        if let Some(on_change) = &mut self.on_change {
            on_change(self.ratio);
        }
        if let Some(on_change) = &mut self.on_change_with_ctx {
            on_change(ctx, self.ratio);
        }
    }

    fn remember_focus(&self, focused: Option<WidgetId>) {
        let Some(focused) = focused else {
            return;
        };
        if retained_subtree_contains(self.first.child(), focused) {
            self.first_last_focus.set(Some(focused));
        } else if retained_subtree_contains(self.second.child(), focused) {
            self.second_last_focus.set(Some(focused));
        }
    }

    fn restore_pending_focus(&self, ctx: &mut EventCtx) {
        let Some(side) = self.pending_focus_restore.take() else {
            return;
        };
        let (pane, remembered) = match side {
            SplitPaneSide::First => (self.first.child(), self.first_last_focus.get()),
            SplitPaneSide::Second => (self.second.child(), self.second_last_focus.get()),
        };
        let target = remembered
            .filter(|target| retained_subtree_contains(pane, *target))
            .or_else(|| first_focusable_in(pane));
        if let Some(target) = target {
            ctx.request_focus_for(target);
            ctx.request_paint();
            ctx.request_semantics();
        }
    }
}

impl Widget for SplitView {
    fn supports_output_reuse(&self) -> bool {
        !self.theme.has_reader()
    }

    fn cursor_at(&self, bounds: Rect, point: Point) -> Option<CursorIcon> {
        // While the divider is dragged the pointer can run ahead of it.
        let over_divider =
            self.drag_pointer.is_some() || self.divider_hit_rect(bounds).contains(point);
        over_divider.then_some(match self.axis {
            Axis::Horizontal => CursorIcon::ColResize,
            Axis::Vertical => CursorIcon::RowResize,
        })
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        self.remember_focus(ctx.focused_widget_id());
        let divider = self.resolved_divider_thickness();
        let available = (axis_main(self.axis, ctx.bounds().size) - divider).max(0.0);
        self.sync_snapshot(self.state.snapshot(), Some(available));
        match event {
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
                if self.drag_pointer == Some(pointer.pointer_id) {
                    self.set_ratio_from_position(ctx, ctx.bounds(), pointer.position);
                    ctx.request_arrange();
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                } else if ctx.phase() != EventPhase::Capture {
                    self.update_hover(
                        self.divider_hit_rect(ctx.bounds())
                            .contains(pointer.position),
                        ctx,
                    );
                } else {
                    self.update_hover(false, ctx);
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && ctx.phase() != EventPhase::Capture
                    && pointer.button == Some(PointerButton::Primary)
                    && self
                        .divider_hit_rect(ctx.bounds())
                        .contains(pointer.position) =>
            {
                self.drag_pointer = Some(pointer.pointer_id);
                self.update_hover(true, ctx);
                self.set_dragging(true, ctx);
                ctx.request_focus();
                ctx.request_pointer_capture(pointer.pointer_id);
                self.set_ratio_from_position(ctx, ctx.bounds(), pointer.position);
                ctx.request_arrange();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && pointer.button == Some(PointerButton::Primary)
                    && self.drag_pointer == Some(pointer.pointer_id) =>
            {
                self.drag_pointer = None;
                self.set_dragging(false, ctx);
                self.update_hover(
                    self.divider_hit_rect(ctx.bounds())
                        .contains(pointer.position),
                    ctx,
                );
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    && self.drag_pointer == Some(pointer.pointer_id) =>
            {
                self.drag_pointer = None;
                self.set_dragging(false, ctx);
                self.update_hover(false, ctx);
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Leave => {
                if self.drag_pointer.is_none() {
                    self.update_hover(false, ctx);
                }
            }
            Event::Keyboard(key) if ctx.is_focused() && key.state == KeyState::Pressed => {
                let step = 0.05;
                let delta = match (self.axis, key.key.as_str()) {
                    (Axis::Horizontal, "ArrowLeft") | (Axis::Vertical, "ArrowUp") => -step,
                    (Axis::Horizontal, "ArrowRight") | (Axis::Vertical, "ArrowDown") => step,
                    (Axis::Horizontal, "Home") | (Axis::Vertical, "Home") => {
                        self.set_first_main_and_notify(ctx, 0.0, available);
                        ctx.request_arrange();
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                        return;
                    }
                    (Axis::Horizontal, "End") | (Axis::Vertical, "End") => {
                        self.set_first_main_and_notify(ctx, available, available);
                        ctx.request_arrange();
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                        return;
                    }
                    _ => return,
                };
                self.nudge_ratio(ctx, delta, available);
                ctx.request_arrange();
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Wake(WakeEvent::AnimationFrame { .. }) => {
                // A frame after arrangement restores focus into a pane.
                self.restore_pending_focus(ctx);
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let snapshot = ctx.observe(self.state.observable());
        self.sync_snapshot(snapshot, None);
        if self.pending_focus_restore.get().is_some() {
            ctx.request_animation_frame();
        }
        let divider = self.resolved_divider_thickness();

        let probe_constraints = constraints.loosen();
        let first_probe = self.first.measure(ctx, probe_constraints);
        let second_probe = self.second.measure(ctx, probe_constraints);
        let natural = axis_size(
            self.axis,
            axis_main(self.axis, first_probe) + divider + axis_main(self.axis, second_probe),
            axis_cross(self.axis, first_probe).max(axis_cross(self.axis, second_probe)),
        );

        let size = constraints.clamp(Size::new(
            if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                natural.width
            },
            if constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                natural.height
            },
        ));

        let total_main = axis_main(self.axis, size);
        self.sync_snapshot(snapshot, Some((total_main - divider).max(0.0)));
        let cross = axis_cross(self.axis, size);
        let divider_offset = self.divider_main_offset(Rect::from_origin_size(Point::ZERO, size));
        let first_main = divider_offset.max(0.0);
        let second_main = (total_main - divider - first_main).max(0.0);
        self.first
            .measure(ctx, split_child_constraints(self.axis, first_main, cross));
        self.second
            .measure(ctx, split_child_constraints(self.axis, second_main, cross));

        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        let divider = self.resolved_divider_thickness();
        let size = bounds.size;

        let total_main = axis_main(self.axis, size);
        self.sync_snapshot(self.state.snapshot(), Some((total_main - divider).max(0.0)));
        let cross = axis_cross(self.axis, size);
        let divider_offset = self.divider_main_offset(Rect::from_origin_size(Point::ZERO, size));
        let first_main = divider_offset.max(0.0);
        let second_main = (total_main - divider - first_main).max(0.0);
        let first_constraints = split_child_constraints(self.axis, first_main, cross);
        let second_constraints = split_child_constraints(self.axis, second_main, cross);
        let first_size = first_constraints.clamp(self.first.child().measured_size());
        let second_size = second_constraints.clamp(self.second.child().measured_size());

        self.first
            .arrange(ctx, Rect::from_origin_size(bounds.origin, first_size));
        let second_origin =
            bounds.origin + axis_point(self.axis, first_main + divider, 0.0).to_vector();
        self.second
            .arrange(ctx, Rect::from_origin_size(second_origin, second_size));

        self.divider_bounds = Rect::from_origin_size(
            axis_point(self.axis, first_size_main(self.axis, first_size), 0.0),
            axis_size(self.axis, divider, cross),
        );
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        self.remember_focus(ctx.focused_widget_id());
        if self.snapshot.collapsed != Some(SplitPaneSide::First) {
            self.first.paint(ctx);
        }
        if self.snapshot.collapsed != Some(SplitPaneSide::Second) {
            self.second.paint(ctx);
        }

        let theme = self.resolved_theme();
        let palette = theme.palette;
        let metrics = theme.metrics;
        let divider_bounds = self.divider_rect(ctx.bounds());
        let hover_color = mix_color(
            palette.border,
            palette.border_hover,
            self.hover_animation.get(ctx),
        );
        let focus_color = mix_color(
            hover_color,
            palette.border_focus,
            self.focus_animation.get(ctx),
        );
        let divider_color = mix_color(
            focus_color,
            palette.border_focus,
            self.drag_animation.get(ctx),
        );

        ctx.fill_rect(divider_bounds, divider_color);
        if self.resolved_divider_thickness() > metrics.border_width.max(1.0) {
            ctx.stroke_rect(
                divider_bounds,
                divider_color.with_alpha(0.72),
                StrokeStyle::new(metrics.border_width.max(1.0)),
            );
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Splitter, ctx.bounds());
        node.name = self.name.clone();
        node.state.focused = ctx.is_focused();
        node.value = Some(SemanticsValue::Number(self.ratio as f64));
        node.actions = vec![SemanticsAction::Focus, SemanticsAction::SetValue];
        ctx.push(node);
        self.remember_focus(ctx.focused_widget_id());
        if self.snapshot.collapsed != Some(SplitPaneSide::First) {
            self.first.semantics(ctx);
        }
        if self.snapshot.collapsed != Some(SplitPaneSide::Second) {
            self.second.semantics(ctx);
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, focused: bool) {
        let theme = self.resolved_theme();
        set_focus_animation_target(&mut self.focus_animation, focused as u8 as f32, &theme, ctx);
        ctx.request_paint();
        ctx.request_semantics();
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if self.snapshot.collapsed != Some(SplitPaneSide::First) {
            self.first.visit_children(visitor);
        }
        if self.snapshot.collapsed != Some(SplitPaneSide::Second) {
            self.second.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if self.snapshot.collapsed != Some(SplitPaneSide::First) {
            self.first.visit_children_mut(visitor);
        }
        if self.snapshot.collapsed != Some(SplitPaneSide::Second) {
            self.second.visit_children_mut(visitor);
        }
    }
}

struct FloatingWindowEntry {
    bounds: Rect,
    child: WidgetPod,
}

struct FloatingStackSurface {
    host: SingleChild,
}

impl FloatingStackSurface {
    fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            host: SingleChild::new(child),
        }
    }
}

impl Widget for FloatingStackSurface {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.host.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.host.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.host.paint(ctx);
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: LayerCompositionMode::Normal,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.host.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.host.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.host.visit_children_mut(visitor);
    }
}

pub struct FloatingStack {
    name: Option<String>,
    windows: Vec<FloatingWindowEntry>,
}

impl FloatingStack {
    pub fn new() -> Self {
        Self {
            name: None,
            windows: Vec::new(),
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn with_window<W>(mut self, bounds: Rect, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.push_window(bounds, child);
        self
    }

    pub fn push_window<W>(&mut self, bounds: Rect, child: W)
    where
        W: Widget + 'static,
    {
        self.windows.push(FloatingWindowEntry {
            bounds,
            child: WidgetPod::new(FloatingStackSurface::new(child)),
        });
    }

    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    fn frontmost_window_at(&self, host_bounds: Rect, position: Point) -> Option<usize> {
        self.windows
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, entry)| {
                entry
                    .bounds
                    .translate(host_bounds.origin.to_vector())
                    .contains(position)
                    .then_some(index)
            })
    }

    fn bring_to_front(&mut self, index: usize) -> bool {
        if index >= self.windows.len() || index + 1 == self.windows.len() {
            return false;
        }

        let entry = self.windows.remove(index);
        self.windows.push(entry);
        true
    }

    fn content_rect(&self) -> Rect {
        self.windows
            .iter()
            .fold(Rect::ZERO, |current, entry| current.union(entry.bounds))
    }
}

impl Default for FloatingStack {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for FloatingStack {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Pointer(pointer) = event
            && pointer.kind == PointerEventKind::Down
            && pointer.button == Some(PointerButton::Primary)
            && let Some(index) = self.frontmost_window_at(ctx.bounds(), pointer.position)
            && self.bring_to_front(index)
        {
            ctx.request_ordering();
            ctx.request_paint();
            ctx.request_hit_test();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        for entry in self.windows.iter_mut() {
            entry
                .child
                .measure(ctx, Constraints::tight(entry.bounds.size));
        }

        let content = self.content_rect();
        constraints.clamp(Size::new(
            content.max_x().max(0.0),
            content.max_y().max(0.0),
        ))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        for entry in self.windows.iter_mut() {
            entry
                .child
                .arrange(ctx, entry.bounds.translate(bounds.origin.to_vector()));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        for entry in &self.windows {
            entry.child.paint(ctx);
        }
    }

    fn stack_host_options(&self) -> Option<StackHostOptions> {
        Some(StackHostOptions {
            order_policy: StackOrderPolicy::FocusFronted,
        })
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(
            ctx.widget_id(),
            SemanticsRole::GenericContainer,
            self.content_rect()
                .translate(ctx.bounds().origin.to_vector()),
        );
        node.name = self.name.clone();
        node.state.focused = ctx.is_focused();
        ctx.push(node);

        for entry in &self.windows {
            entry.child.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for entry in &self.windows {
            visitor.visit(&entry.child);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for entry in &mut self.windows {
            visitor.visit(&mut entry.child);
        }
    }
}

fn split_child_constraints(axis: Axis, main: f32, cross: f32) -> Constraints {
    match axis {
        Axis::Horizontal => Constraints::tight(Size::new(main.max(0.0), cross.max(0.0))),
        Axis::Vertical => Constraints::tight(Size::new(cross.max(0.0), main.max(0.0))),
    }
}

fn axis_main(axis: Axis, size: Size) -> f32 {
    match axis {
        Axis::Horizontal => size.width,
        Axis::Vertical => size.height,
    }
}

fn axis_cross(axis: Axis, size: Size) -> f32 {
    match axis {
        Axis::Horizontal => size.height,
        Axis::Vertical => size.width,
    }
}

fn axis_size(axis: Axis, main: f32, cross: f32) -> Size {
    match axis {
        Axis::Horizontal => Size::new(main, cross),
        Axis::Vertical => Size::new(cross, main),
    }
}

fn axis_point(axis: Axis, main: f32, cross: f32) -> Point {
    match axis {
        Axis::Horizontal => Point::new(main, cross),
        Axis::Vertical => Point::new(cross, main),
    }
}

fn axis_position(axis: Axis, point: Point) -> f32 {
    match axis {
        Axis::Horizontal => point.x,
        Axis::Vertical => point.y,
    }
}

fn axis_origin(axis: Axis, rect: Rect) -> f32 {
    match axis {
        Axis::Horizontal => rect.x(),
        Axis::Vertical => rect.y(),
    }
}

fn first_size_main(axis: Axis, size: Size) -> f32 {
    axis_main(axis, size)
}

fn floating_view_title_bar_height(theme: &DefaultTheme) -> f32 {
    theme.metrics.floating_view_title_bar_height
}

fn floating_view_title_bar_rect(theme: &DefaultTheme, bounds: Rect) -> Rect {
    Rect::new(
        bounds.x(),
        bounds.y(),
        bounds.width(),
        floating_view_title_bar_height(theme).min(bounds.height()),
    )
}

fn floating_view_content_rect(theme: &DefaultTheme, bounds: Rect, maximized: bool) -> Rect {
    if maximized {
        return bounds;
    }

    let border = theme.metrics.border_width.max(1.0);
    let title_height = floating_view_title_bar_height(theme);
    Rect::new(
        bounds.x() + border,
        bounds.y() + title_height,
        (bounds.width() - (border * 2.0)).max(0.0),
        (bounds.height() - title_height - border).max(0.0),
    )
}

/// The close button of a closable view, at the end of its title bar.
fn floating_view_close_button_rect(theme: &DefaultTheme, bounds: Rect) -> Rect {
    let title_bar = floating_view_title_bar_rect(theme, bounds);
    let inset = theme
        .metrics
        .floating_view_title_padding
        .top
        .min(title_bar.height() * 0.25);
    let size = (title_bar.height() - inset * 2.0).max(0.0);
    Rect::new(
        title_bar.max_x() - inset - size,
        title_bar.y() + inset,
        size,
        size,
    )
}

fn floating_view_resize_handle_rect(theme: &DefaultTheme, bounds: Rect) -> Rect {
    let size = theme.metrics.floating_view_resize_handle_size;
    Rect::new(bounds.max_x() - size, bounds.max_y() - size, size, size)
}

fn clamp_floating_view_bounds(
    theme: &DefaultTheme,
    host_bounds: Rect,
    bounds: Rect,
    min_size: Size,
) -> Rect {
    let title_height = floating_view_title_bar_height(theme);
    let max_width = host_bounds.width().max(0.0);
    let max_height = host_bounds.height().max(0.0);
    let width = bounds.width().clamp(
        min_size.width.min(max_width),
        max_width.max(min_size.width.min(max_width)),
    );
    let height = bounds.height().clamp(
        min_size.height.min(max_height),
        max_height.max(min_size.height.min(max_height)),
    );
    let min_visible_width = width.min(56.0);
    let min_visible_height = height.min(title_height.max(32.0));
    let max_x = (host_bounds.max_x() - min_visible_width).max(host_bounds.x());
    let max_y = (host_bounds.max_y() - min_visible_height).max(host_bounds.y());
    Rect::new(
        bounds.x().clamp(host_bounds.x(), max_x),
        bounds.y().clamp(host_bounds.y(), max_y),
        width,
        height,
    )
}

fn resolved_floating_view_bounds(
    theme: &DefaultTheme,
    host_bounds: Rect,
    view: &FloatingViewSnapshot,
) -> Rect {
    if view.maximized {
        host_bounds
    } else {
        clamp_floating_view_bounds(theme, host_bounds, view.bounds, view.min_size)
    }
}

fn diagonal_handle_path(bounds: Rect, inset: f32, offset: f32) -> sui_core::Path {
    let start = Point::new(bounds.max_x() - inset, bounds.max_y() - offset);
    let end = Point::new(bounds.max_x() - offset, bounds.max_y() - inset);
    let mut builder = sui_core::PathBuilder::new();
    builder.move_to(start);
    builder.line_to(end);
    builder.build()
}

fn request_widget_refresh(
    ctx: &mut EventCtx,
    widget_id: WidgetId,
    include_measure: bool,
    include_ordering: bool,
    region: Rect,
) {
    let target = InvalidationTarget::Widget(widget_id);
    if include_measure {
        ctx.request(
            InvalidationRequest::new(target, InvalidationKind::Measure).with_region(region),
        );
    } else {
        ctx.request(
            InvalidationRequest::new(target, InvalidationKind::Arrange).with_region(region),
        );
    }
    if include_ordering {
        ctx.request(
            InvalidationRequest::new(target, InvalidationKind::Ordering).with_region(region),
        );
    }
    ctx.request(InvalidationRequest::new(target, InvalidationKind::Paint).with_region(region));
    ctx.request(InvalidationRequest::new(target, InvalidationKind::HitTest).with_region(region));
    ctx.request(InvalidationRequest::new(target, InvalidationKind::Semantics).with_region(region));
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use crate::draw::rect_center;

    use super::{
        FloatingStack, FloatingViewConfig, FloatingWorkspace, FloatingWorkspaceState, SplitExtent,
        SplitPaneSide, SplitState, SplitStateSnapshot, SplitView, floating_view_title_bar_rect,
    };
    use crate::DefaultTheme;
    use crate::containers::{ScrollBarColors, SizedBox};
    use sui_core::{
        Color, Event, KeyState, KeyboardEvent, Point, PointerButton, PointerButtons, PointerEvent,
        PointerEventKind, Rect, Result, ScrollDelta, SemanticsActionRequest, SemanticsNode,
        SemanticsRole, SemanticsValue, Size, Vector, WidgetId, WindowEvent,
    };
    use sui_layout::{Axis, Constraints};
    use sui_render_wgpu::{RgbaImage, WgpuRenderer};
    use sui_runtime::{
        Application, ArrangeCtx, EventCtx, MeasureCtx, PaintCtx, RenderOutput, Runtime,
        SemanticsCtx, SingleChild, StackOrderPolicy, Widget, WidgetPodMutVisitor, WidgetPodVisitor,
        WindowBuilder,
    };
    use sui_scene::{Brush, SceneCommand, SceneLayerUpdateKind};
    use sui_text::{FontRegistry, TextSystem};

    struct ColorFill {
        color: Color,
    }

    #[test]
    fn split_state_snapshot_round_trips_extent_and_collapse_state() {
        let state = SplitState::pixels(312.0);
        assert!(state.collapse(SplitPaneSide::First));
        let persisted = state.snapshot();
        assert_eq!(persisted.extent, SplitExtent::Pixels(312.0));
        assert_eq!(persisted.collapsed, Some(SplitPaneSide::First));

        let restored = SplitState::default();
        assert!(restored.apply_snapshot(persisted));
        assert_eq!(restored.snapshot(), persisted);
        assert!(restored.expand());
        assert_eq!(
            restored.snapshot(),
            SplitStateSnapshot {
                extent: SplitExtent::Pixels(312.0),
                collapsed: None,
                last_expanded_extent: SplitExtent::Pixels(312.0),
            }
        );
    }

    #[test]
    fn split_view_restores_focus_after_collapsed_pane_expands() -> Result<()> {
        let state = SplitState::fraction(0.5);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().width(420.0).height(180.0).child(
                SplitView::horizontal(
                    crate::Button::new("First action"),
                    crate::Button::new("Second action"),
                )
                .state(state.clone()),
            ),
        );

        let first_id = runtime
            .render(window_id)?
            .semantics
            .into_iter()
            .find(|node| node.name.as_deref() == Some("First action"))
            .expect("first pane action present")
            .id;
        assert!(runtime.handle_semantics_action(
            window_id,
            first_id,
            SemanticsActionRequest::Focus,
        )?);
        let _ = runtime.render(window_id)?;

        state.collapse(SplitPaneSide::First);
        let collapsed = runtime.render(window_id)?;
        assert!(!collapsed.semantics.iter().any(|node| node.id == first_id));
        assert_eq!(runtime.focused_widget(window_id)?, None);

        state.expand();
        let expanded = runtime.render(window_id)?;
        assert!(expanded.semantics.iter().any(|node| node.id == first_id));
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event)?;
        }
        assert_eq!(runtime.focused_widget(window_id)?, Some(first_id));
        Ok(())
    }

    impl ColorFill {
        fn new(color: Color) -> Self {
            Self { color }
        }
    }

    impl Widget for ColorFill {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: sui_layout::Constraints) -> Size {
            constraints.max
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(self.color);
        }
    }

    struct ConstraintProbe {
        name: String,
        desired: Size,
        color: Color,
        seen: Rc<RefCell<Vec<Constraints>>>,
    }

    impl ConstraintProbe {
        fn new(
            name: impl Into<String>,
            desired: Size,
            color: Color,
            seen: Rc<RefCell<Vec<Constraints>>>,
        ) -> Self {
            Self {
                name: name.into(),
                desired,
                color,
                seen,
            }
        }
    }

    impl Widget for ConstraintProbe {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.seen.borrow_mut().push(constraints);
            self.desired
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(self.color);
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let mut node = SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            );
            node.name = Some(self.name.clone());
            ctx.push(node);
        }
    }

    struct PointerDownProbe {
        name: String,
        desired: Size,
        seen: Rc<RefCell<Vec<String>>>,
    }

    impl PointerDownProbe {
        fn new(name: impl Into<String>, seen: Rc<RefCell<Vec<String>>>) -> Self {
            Self {
                name: name.into(),
                desired: Size::new(100.0, 40.0),
                seen,
            }
        }
    }

    impl Widget for PointerDownProbe {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if matches!(
                event,
                Event::Pointer(pointer)
                    if pointer.kind == PointerEventKind::Down
                        && pointer.button == Some(PointerButton::Primary)
            ) {
                self.seen.borrow_mut().push("down".to_string());
                ctx.set_handled();
            }
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.desired)
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.16, 0.36, 0.72, 1.0));
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let mut node = SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            );
            node.name = Some(self.name.clone());
            ctx.push(node);
        }
    }

    fn build_runtime<W>(root: W) -> (Runtime, sui_core::WindowId)
    where
        W: Widget + 'static,
    {
        let runtime = Application::new()
            .window(WindowBuilder::new().title("SplitView").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        (runtime, window_id)
    }

    fn primary_pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
        let mut buttons = PointerButtons::NONE;
        if pressed {
            buttons.insert(PointerButton::Primary);
        }

        Event::Pointer(PointerEvent {
            pointer_id: 1,
            kind,
            position,
            delta: Vector::ZERO,
            scroll_delta: None,
            button: Some(PointerButton::Primary),
            buttons,
            modifiers: sui_core::Modifiers::NONE,
            pointer_kind: sui_core::PointerKind::Mouse,
            is_primary: true,
        })
    }

    fn handle_ready_events(runtime: &mut Runtime) -> Result<usize> {
        let ready = runtime.drain_ready_events();
        let count = ready.len();
        for (window_id, event) in ready {
            runtime.handle_event(window_id, event)?;
        }
        Ok(count)
    }

    fn solid_fill_colors(output: &RenderOutput) -> Vec<Color> {
        let mut colors = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRect {
                brush: Brush::Solid(color),
                ..
            }
            | SceneCommand::FillPath {
                brush: Brush::Solid(color),
                ..
            } = command
            {
                colors.push(*color);
            }
        });
        colors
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

    fn render_rgba(
        runtime: &mut Runtime,
        renderer: &mut WgpuRenderer,
        window_id: sui_core::WindowId,
    ) -> Result<(RenderOutput, RgbaImage)> {
        let output = runtime.render(window_id)?;
        renderer.render(&output.frame)?;
        let image = renderer.capture_last_frame_rgba(window_id)?;
        Ok((output, image))
    }

    fn rgba_pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        let index = ((y as usize * image.width() as usize) + x as usize) * 4;
        let pixels = image.pixels();
        [
            pixels[index],
            pixels[index + 1],
            pixels[index + 2],
            pixels[index + 3],
        ]
    }

    fn text_run_for(output: &RenderOutput, text: &str) -> sui_text::TextRun {
        let mut found = None;
        output.frame.scene.visit_commands(&mut |command| {
            if found.is_some() {
                return;
            }
            found = match command {
                SceneCommand::DrawText(run) if run.text == text => Some(run.clone()),
                SceneCommand::DrawShapedText(run) => run
                    .resolve(output.frame.text_layout_registry.as_ref())
                    .filter(|layout| layout.text() == text)
                    .map(|layout| {
                        let measurement = layout.measurement();
                        let bounds = measurement.bounds;
                        let width = if bounds.width().is_finite() && bounds.width() > 0.0 {
                            bounds.width()
                        } else {
                            measurement.width
                        };
                        let mut style = layout.style().clone();
                        if let Some(color) = run.color_override {
                            style.color = color;
                        }
                        sui_text::TextRun {
                            rect: Rect::new(
                                run.origin.x + bounds.x(),
                                run.origin.y
                                    + ((layout.box_size().height - measurement.height).max(0.0)
                                        * 0.5),
                                width,
                                layout.style().line_height.max(measurement.height),
                            ),
                            text: layout.text().to_string(),
                            style,
                        }
                    }),
                _ => None,
            };
        });
        found.expect("text draw command present")
    }

    fn optical_visual_center(measurement: sui_text::TextMeasurement) -> f32 {
        let top = -measurement.cap_height.unwrap_or(measurement.ascent);
        let bottom = measurement.descent * 0.5;
        (top + bottom) * 0.5
    }

    fn text_run_layout(run: &sui_text::TextRun) -> sui_text::TextLayout {
        TextSystem::new()
            .shape_text(
                run.text.clone(),
                Size::new(f32::INFINITY, run.rect.height().max(1.0)),
                run.style.clone(),
                &FontRegistry::new(),
            )
            .expect("text run should shape")
    }

    fn scene_layer_widget_ids(scene: &sui_scene::Scene) -> Vec<WidgetId> {
        scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                SceneCommand::Layer(layer) => Some(layer.widget_id()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn split_view_drag_updates_ratio_and_semantics() -> Result<()> {
        let changes = Rc::new(RefCell::new(Vec::new()));
        let on_change = Rc::clone(&changes);
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(100.0).height(40.0),
                SizedBox::new().width(100.0).height(40.0),
            )
            .name("Editor split")
            .min_first(40.0)
            .min_second(40.0)
            .on_change(move |ratio| on_change.borrow_mut().push(ratio)),
        );

        let _ = runtime.render(window_id)?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(105.0, 20.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, Point::new(145.0, 20.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, Point::new(145.0, 20.0), false),
        )?;

        assert!(changes.borrow().last().is_some_and(|ratio| *ratio > 0.65));

        let output = runtime.render(window_id)?;
        let splitter = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Splitter)
            .expect("splitter semantics present");
        assert_eq!(splitter.name.as_deref(), Some("Editor split"));
        assert!(matches!(
            splitter.value,
            Some(SemanticsValue::Number(value)) if value > 0.65
        ));
        Ok(())
    }

    #[test]
    fn split_view_theme_when_reads_current_theme_for_divider() -> Result<()> {
        let mut light = DefaultTheme::default();
        light.palette.border = Color::rgba(0.18, 0.27, 0.36, 1.0);
        let mut dark = light;
        dark.palette.border = Color::rgba(0.74, 0.42, 0.16, 1.0);

        let theme = Rc::new(RefCell::new(light));
        let theme_reader = Rc::clone(&theme);
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(100.0).height(40.0),
                SizedBox::new().width(100.0).height(40.0),
            )
            .theme_when(move || *theme_reader.borrow())
            .min_first(40.0)
            .min_second(40.0),
        );

        let light_output = runtime.render(window_id)?;
        let light_fills = solid_fill_colors(&light_output);
        assert!(
            contains_approx_color(&light_fills, light.palette.border),
            "split divider should use the initial theme border; fills={light_fills:?}"
        );

        *theme.borrow_mut() = dark;
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(640.0, 180.0))),
        )?;
        let dark_output = runtime.render(window_id)?;
        let dark_fills = solid_fill_colors(&dark_output);
        assert!(
            contains_approx_color(&dark_fills, dark.palette.border),
            "split divider should use the current theme border after repaint; fills={dark_fills:?}"
        );
        assert!(
            !contains_approx_color(&dark_fills, light.palette.border),
            "split divider should not keep the stale theme border after repaint"
        );
        Ok(())
    }

    #[test]
    fn split_view_divider_hover_and_drag_use_theme_motion() -> Result<()> {
        let theme = DefaultTheme::default();
        let hover_duration = theme.motion.hover_duration();
        let press_duration = theme.motion.press_duration();
        let expected_hover = theme.palette.border_hover;
        let expected_drag = theme.palette.border_focus;
        let divider_x = 100.0 + theme.metrics.split_view_divider_thickness * 0.5;
        let divider_point = Point::new(divider_x, 20.0);
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(100.0).height(40.0),
                SizedBox::new().width(100.0).height(40.0),
            )
            .theme(theme)
            .min_first(40.0)
            .min_second(40.0),
        );

        runtime.render(window_id)?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, divider_point, false),
        )?;
        runtime.tick(hover_duration * 0.5);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let mid_hover = runtime.render(window_id)?;
        assert!(
            !solid_fill_colors(&mid_hover).contains(&expected_hover),
            "split divider hover should not snap to the settled hover color"
        );

        runtime.tick(hover_duration);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let settled_hover = runtime.render(window_id)?;
        assert!(solid_fill_colors(&settled_hover).contains(&expected_hover));

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, divider_point, true),
        )?;
        runtime.tick(hover_duration + press_duration * 0.5);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let mid_drag = runtime.render(window_id)?;
        assert!(
            !solid_fill_colors(&mid_drag).contains(&expected_drag),
            "split divider drag should not snap to the settled drag color"
        );

        runtime.tick(hover_duration + press_duration);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let settled_drag = runtime.render(window_id)?;
        assert!(solid_fill_colors(&settled_drag).contains(&expected_drag));

        Ok(())
    }

    #[test]
    fn split_view_divider_focus_uses_theme_motion() -> Result<()> {
        let theme = DefaultTheme::default();
        let focus_duration = theme.motion.focus_duration();
        let expected_focus = theme.palette.border_focus;
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(100.0).height(40.0),
                SizedBox::new().width(100.0).height(40.0),
            )
            .theme(theme)
            .min_first(40.0)
            .min_second(40.0),
        );

        runtime.render(window_id)?;
        runtime.handle_event(
            window_id,
            Event::Keyboard(KeyboardEvent::new("Tab", KeyState::Pressed)),
        )?;

        runtime.tick(focus_duration * 0.5);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let mid_focus = runtime.render(window_id)?;
        assert!(
            !solid_fill_colors(&mid_focus).contains(&expected_focus),
            "split divider focus should not snap to the settled focus color"
        );

        runtime.tick(focus_duration + 0.01);
        assert_eq!(handle_ready_events(&mut runtime)?, 0);
        let settled_focus = runtime.render(window_id)?;
        let settled_fills = solid_fill_colors(&settled_focus);
        assert!(
            contains_approx_color(&settled_fills, expected_focus),
            "split divider focus should settle to {expected_focus:?}; fills={settled_fills:?}"
        );

        Ok(())
    }

    #[test]
    fn split_view_allows_resize_below_combined_minimums() -> Result<()> {
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(320.0).height(180.0),
                SizedBox::new().width(320.0).height(180.0),
            )
            .min_first(236.0)
            .min_second(420.0)
            .divider_thickness(12.0),
        );

        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(664.0, 360.0))),
        )?;

        let output = runtime.render(window_id)?;

        assert_eq!(output.frame.viewport, Size::new(664.0, 360.0));
        Ok(())
    }

    #[test]
    fn split_view_default_divider_uses_thin_layout_gap() -> Result<()> {
        let first_constraints = Rc::new(RefCell::new(Vec::new()));
        let second_constraints = Rc::new(RefCell::new(Vec::new()));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().width(240.0).height(100.0).child(
                SplitView::new(
                    Axis::Horizontal,
                    ConstraintProbe::new(
                        "First pane",
                        Size::new(400.0, 100.0),
                        Color::rgba(0.22, 0.48, 0.72, 1.0),
                        Rc::clone(&first_constraints),
                    ),
                    ConstraintProbe::new(
                        "Second pane",
                        Size::new(400.0, 100.0),
                        Color::rgba(0.72, 0.48, 0.22, 1.0),
                        Rc::clone(&second_constraints),
                    ),
                )
                .min_first(40.0)
                .min_second(40.0),
            ),
        );

        let _ = runtime.render(window_id)?;

        let pane_width =
            (240.0 - DefaultTheme::default().metrics.split_view_divider_thickness) * 0.5;
        let expected = Constraints::tight(Size::new(pane_width, 100.0));
        assert_eq!(first_constraints.borrow().last(), Some(&expected));
        assert_eq!(second_constraints.borrow().last(), Some(&expected));
        Ok(())
    }

    #[test]
    fn pane_chrome_defaults_follow_theme_density() -> Result<()> {
        let compact = DefaultTheme::compact();
        let touch = DefaultTheme::touch();

        let (mut compact_runtime, compact_window) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(80.0).height(40.0),
                SizedBox::new().width(80.0).height(40.0),
            )
            .theme(compact)
            .min_first(0.0)
            .min_second(0.0),
        );
        let compact_size = compact_runtime.render(compact_window)?.frame.viewport;

        let (mut touch_runtime, touch_window) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(80.0).height(40.0),
                SizedBox::new().width(80.0).height(40.0),
            )
            .theme(touch)
            .min_first(0.0)
            .min_second(0.0),
        );
        let touch_size = touch_runtime.render(touch_window)?.frame.viewport;

        assert_eq!(
            compact_size.width,
            160.0 + compact.metrics.split_view_divider_thickness
        );
        assert_eq!(
            touch_size.width,
            160.0 + touch.metrics.split_view_divider_thickness
        );
        assert!(touch_size.width > compact_size.width);

        let bounds = Rect::new(0.0, 0.0, 240.0, 180.0);
        assert_eq!(
            super::floating_view_title_bar_rect(&compact, bounds).height(),
            compact.metrics.floating_view_title_bar_height
        );
        assert_eq!(
            super::floating_view_title_bar_rect(&touch, bounds).height(),
            touch.metrics.floating_view_title_bar_height
        );
        assert!(
            super::floating_view_content_rect(&touch, bounds, false).y()
                > super::floating_view_content_rect(&compact, bounds, false).y()
        );

        let compact_handle = super::floating_view_resize_handle_rect(&compact, bounds);
        let touch_handle = super::floating_view_resize_handle_rect(&touch, bounds);
        assert_eq!(
            compact_handle.size,
            Size::new(
                compact.metrics.floating_view_resize_handle_size,
                compact.metrics.floating_view_resize_handle_size,
            )
        );
        assert_eq!(
            touch_handle.size,
            Size::new(
                touch.metrics.floating_view_resize_handle_size,
                touch.metrics.floating_view_resize_handle_size,
            )
        );
        assert!(touch_handle.width() > compact_handle.width());
        Ok(())
    }

    #[test]
    fn split_view_measures_children_with_resolved_pane_constraints() -> Result<()> {
        let first_constraints = Rc::new(RefCell::new(Vec::new()));
        let second_constraints = Rc::new(RefCell::new(Vec::new()));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().width(240.0).height(100.0).child(
                SplitView::new(
                    Axis::Horizontal,
                    ConstraintProbe::new(
                        "First pane",
                        Size::new(400.0, 100.0),
                        Color::rgba(0.22, 0.48, 0.72, 1.0),
                        Rc::clone(&first_constraints),
                    ),
                    ConstraintProbe::new(
                        "Second pane",
                        Size::new(400.0, 100.0),
                        Color::rgba(0.72, 0.48, 0.22, 1.0),
                        Rc::clone(&second_constraints),
                    ),
                )
                .min_first(40.0)
                .min_second(40.0)
                .divider_thickness(8.0),
            ),
        );

        let _ = runtime.render(window_id)?;

        let expected = Constraints::tight(Size::new(116.0, 100.0));
        assert_eq!(
            first_constraints.borrow().last(),
            Some(&expected),
            "first pane should be remeasured with the resolved pane width"
        );
        assert_eq!(
            second_constraints.borrow().last(),
            Some(&expected),
            "second pane should be remeasured with the resolved pane width"
        );
        Ok(())
    }

    #[test]
    fn split_view_extra_drag_target_defers_to_child_hit() -> Result<()> {
        let changes = Rc::new(RefCell::new(Vec::new()));
        let on_change = Rc::clone(&changes);
        let child_events = Rc::new(RefCell::new(Vec::new()));
        let (mut runtime, window_id) = build_runtime(
            SplitView::new(
                Axis::Horizontal,
                SizedBox::new().width(100.0).height(40.0),
                PointerDownProbe::new("Second pane target", Rc::clone(&child_events)),
            )
            .min_first(40.0)
            .min_second(40.0)
            .on_change(move |ratio| on_change.borrow_mut().push(ratio)),
        );

        let _ = runtime.render(window_id)?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(105.0, 20.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, Point::new(145.0, 20.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, Point::new(145.0, 20.0), false),
        )?;

        assert_eq!(child_events.borrow().as_slice(), ["down"]);
        assert!(
            changes.borrow().is_empty(),
            "splitter should not drag when a child handles the enlarged hit area"
        );
        Ok(())
    }

    #[test]
    fn floating_stack_reorders_host_surfaces_on_pointer_focus() -> Result<()> {
        let (mut runtime, window_id) = build_runtime(
            FloatingStack::new()
                .name("floating workspace")
                .with_window(
                    Rect::new(0.0, 0.0, 120.0, 80.0),
                    SizedBox::new().width(120.0).height(80.0),
                )
                .with_window(
                    Rect::new(48.0, 0.0, 120.0, 80.0),
                    SizedBox::new().width(120.0).height(80.0),
                ),
        );

        let before = runtime.render(window_id)?;
        let before_graph = runtime.widget_graph(window_id)?;
        let host = before_graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should be present");
        assert_eq!(host.surfaces.len(), 2);
        let layer_widget_ids = scene_layer_widget_ids(&before.frame.scene);
        assert!(
            host.surfaces
                .iter()
                .all(|surface| layer_widget_ids.contains(surface))
        );
        let first_surface = host.surfaces[0];

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(12.0, 12.0), true),
        )?;
        let reordered = runtime.render(window_id)?;

        let after = runtime.widget_graph(window_id)?;
        let host = after
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present");
        assert_eq!(host.surfaces.len(), 2);
        assert_eq!(host.surfaces[1], first_surface);
        assert!(
            reordered
                .frame
                .layer_updates
                .iter()
                .any(|update| update.kind == SceneLayerUpdateKind::Ordering)
        );
        Ok(())
    }

    /// Lays `front` over `back`, both filling its bounds.
    struct Layered {
        back: SingleChild,
        front: SingleChild,
    }

    impl Widget for Layered {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.back.measure(ctx, Constraints::tight(constraints.max));
            self.front.measure(ctx, Constraints::tight(constraints.max));
            constraints.max
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            self.back.arrange(ctx, bounds);
            self.front.arrange(ctx, bounds);
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.back.paint(ctx);
            self.front.paint(ctx);
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.back.visit_children(visitor);
            self.front.visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.back.visit_children_mut(visitor);
            self.front.visit_children_mut(visitor);
        }
    }

    fn click(runtime: &mut Runtime, window_id: sui_core::WindowId, at: Point) -> Result<()> {
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Down, at, true))?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, at, false))?;
        Ok(())
    }

    fn has_window_named(runtime: &mut Runtime, window_id: sui_core::WindowId, name: &str) -> bool {
        runtime.render(window_id).expect("window renders");
        runtime
            .semantics(window_id)
            .expect("window semantics")
            .iter()
            .any(|node| node.role == SemanticsRole::Window && node.name.as_deref() == Some(name))
    }

    #[test]
    fn transparent_workspaces_let_points_outside_their_views_through() -> Result<()> {
        let presses = Rc::new(Cell::new(0));
        let behind_presses = Rc::clone(&presses);
        let mut workspace = FloatingWorkspace::new(FloatingWorkspaceState::new()).transparent(true);
        workspace.push_view(
            FloatingViewConfig::new("Tools", Rect::new(200.0, 16.0, 180.0, 140.0)),
            SizedBox::new().width(180.0).height(140.0),
        );
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().width(420.0).height(260.0).child(Layered {
                back: SingleChild::new(
                    crate::Button::new("Behind")
                        .on_press(move || behind_presses.set(behind_presses.get() + 1)),
                ),
                front: SingleChild::new(workspace),
            }),
        );

        let output = runtime.render(window_id)?;
        let workspace_background = DefaultTheme::default().palette.control;
        let mut painted_background = false;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRect { rect, brush } = command {
                painted_background |= rect.size == Size::new(420.0, 260.0)
                    && *brush == Brush::Solid(workspace_background);
            }
        });
        assert!(
            !painted_background,
            "a transparent workspace paints no background"
        );

        click(&mut runtime, window_id, Point::new(40.0, 40.0))?;
        assert_eq!(
            presses.get(),
            1,
            "a point outside every view reaches what is behind"
        );
        click(&mut runtime, window_id, Point::new(260.0, 120.0))?;
        assert_eq!(presses.get(), 1, "a view takes the points inside it");
        Ok(())
    }

    #[test]
    fn closable_views_close_from_their_button_and_on_escape() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        let view_id = workspace.push_view(
            FloatingViewConfig::new("Tools", Rect::new(16.0, 16.0, 240.0, 170.0)).closable(true),
            SizedBox::new().width(240.0).height(170.0),
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(420.0).height(260.0).child(workspace));
        assert!(has_window_named(&mut runtime, window_id, "Tools"));

        let close = runtime
            .semantics(window_id)?
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Close Tools")
            })
            .map(|node| node.bounds)
            .expect("a closable view has a close button");
        let title_bar = floating_view_title_bar_rect(
            &DefaultTheme::default(),
            Rect::new(16.0, 16.0, 240.0, 170.0),
        );
        assert!(
            title_bar.contains(rect_center(close)),
            "the close button is in the title bar"
        );
        click(&mut runtime, window_id, rect_center(close))?;
        assert!(!state.snapshot(view_id).expect("view state").visible);
        assert!(!has_window_named(&mut runtime, window_id, "Tools"));

        // Shown again, pressing its title bar focuses it, and Escape closes it.
        state.set_view_visible(view_id, true);
        runtime.handle_event(
            window_id,
            Event::Window(WindowEvent::Resized(Size::new(420.0, 260.0))),
        )?;
        assert!(has_window_named(&mut runtime, window_id, "Tools"));
        click(
            &mut runtime,
            window_id,
            Point::new(40.0, rect_center(title_bar).y),
        )?;
        assert_eq!(
            runtime.focused_widget(window_id)?,
            state
                .snapshot(view_id)
                .and_then(|view| view.surface_widget_id)
        );
        runtime.handle_event(
            window_id,
            Event::Keyboard(KeyboardEvent::new("Escape", KeyState::Pressed)),
        )?;
        assert!(!state.snapshot(view_id).expect("view state").visible);
        assert!(!has_window_named(&mut runtime, window_id, "Tools"));
        Ok(())
    }

    #[test]
    fn floating_workspace_drag_updates_view_bounds() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        let first_id = workspace.push_view(
            FloatingViewConfig::new("First", Rect::new(16.0, 16.0, 180.0, 140.0))
                .min_size(Size::new(140.0, 110.0)),
            SizedBox::new().width(180.0).height(140.0),
        );
        workspace.push_view(
            FloatingViewConfig::new("Second", Rect::new(240.0, 48.0, 180.0, 140.0))
                .min_size(Size::new(140.0, 110.0)),
            SizedBox::new().width(180.0).height(140.0),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));

        let _ = runtime.render(window_id)?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(48.0, 32.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, Point::new(132.0, 96.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, Point::new(132.0, 96.0), false),
        )?;

        let moved = state.snapshot(first_id).expect("first view state present");
        assert!(moved.bounds.x() > 72.0);
        assert!(moved.bounds.y() > 56.0);
        Ok(())
    }

    #[test]
    fn floating_workspace_resize_drag_remeasures_content_before_drop() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let seen_constraints = Rc::new(RefCell::new(Vec::new()));
        let mut workspace = FloatingWorkspace::new(state.clone());
        let view_id = workspace.push_view(
            FloatingViewConfig::new("Inspector", Rect::new(24.0, 24.0, 240.0, 180.0)),
            ConstraintProbe::new(
                "Resizable content",
                Size::new(420.0, 300.0),
                Color::rgba(0.22, 0.48, 0.72, 1.0),
                Rc::clone(&seen_constraints),
            ),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let _ = runtime.render(window_id)?;
        let initial_count = seen_constraints.borrow().len();
        let initial_constraints = *seen_constraints
            .borrow()
            .last()
            .expect("content should be measured initially");
        let initial_bounds = state.snapshot(view_id).expect("view state present").bounds;
        let handle =
            super::floating_view_resize_handle_rect(&DefaultTheme::default(), initial_bounds);
        let resize_start = Point::new(
            handle.x() + handle.width() * 0.5,
            handle.y() + handle.height() * 0.5,
        );
        let resize_end = Point::new(resize_start.x + 72.0, resize_start.y + 48.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, resize_start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, resize_end, true),
        )?;
        let _ = runtime.render(window_id)?;

        let seen = seen_constraints.borrow();
        let latest = seen
            .last()
            .copied()
            .expect("content should be measured after resize move");
        assert!(seen.len() > initial_count);
        assert!(latest.max.width > initial_constraints.max.width + 40.0);
        assert!(latest.max.height > initial_constraints.max.height + 20.0);

        Ok(())
    }

    #[test]
    fn floating_workspace_body_click_brings_view_to_front() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        let first_id = workspace.push_view(
            FloatingViewConfig::new("First", Rect::new(16.0, 16.0, 180.0, 140.0)),
            crate::Button::new("First action"),
        );
        workspace.push_view(
            FloatingViewConfig::new("Second", Rect::new(120.0, 40.0, 180.0, 140.0)),
            crate::Button::new("Second action"),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(420.0).height(260.0).child(workspace));

        let _ = runtime.render(window_id)?;
        let first_surface = state
            .snapshot(first_id)
            .and_then(|view| view.surface_widget_id)
            .expect("first view surface should be registered");
        let before = runtime.widget_graph(window_id)?;
        let host = before
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should be present");
        assert_eq!(host.surfaces.len(), 2);
        assert_eq!(host.surfaces[0], first_surface);
        assert_ne!(host.surfaces[1], first_surface);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(44.0, 88.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, Point::new(44.0, 88.0), false),
        )?;

        let reordered = runtime.render(window_id)?;
        let after = runtime.widget_graph(window_id)?;
        let host = after
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present");
        assert_eq!(host.surfaces.len(), 2);
        assert_eq!(host.surfaces[1], first_surface);
        assert!(
            reordered
                .frame
                .layer_updates
                .iter()
                .any(|update| update.kind == SceneLayerUpdateKind::Ordering)
        );
        Ok(())
    }

    #[test]
    fn floating_workspace_view_content_receives_size_hint_and_scroll_bars() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let seen_constraints = Rc::new(RefCell::new(Vec::new()));
        let mut workspace = FloatingWorkspace::new(state.clone());
        let view_id = workspace.push_view(
            FloatingViewConfig::new("Inspector", Rect::new(24.0, 24.0, 240.0, 180.0)),
            ConstraintProbe::new(
                "Overflowing content",
                Size::new(420.0, 300.0),
                Color::rgba(0.22, 0.48, 0.72, 1.0),
                Rc::clone(&seen_constraints),
            ),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let output = runtime.render(window_id)?;
        let snapshot = state.snapshot(view_id).expect("view state present");
        let content = super::floating_view_content_rect(
            &crate::DefaultTheme::default(),
            snapshot.bounds,
            snapshot.maximized,
        );
        let hinted = seen_constraints
            .borrow()
            .last()
            .copied()
            .expect("content should be measured");

        let thickness = crate::DefaultTheme::default().metrics.scroll_bar_thickness;
        assert_eq!(
            hinted.max,
            Size::new(content.width() - thickness, content.height() - thickness)
        );

        let vertical = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some("Vertical scroll bar")
            })
            .expect("vertical scroll bar semantics present");
        let horizontal = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some("Horizontal scroll bar")
            })
            .expect("horizontal scroll bar semantics present");

        assert!(!vertical.state.disabled);
        assert!(!horizontal.state.disabled);
        assert!(matches!(
            vertical.value,
            Some(SemanticsValue::Range { max, .. }) if max > 0.0
        ));
        assert!(matches!(
            horizontal.value,
            Some(SemanticsValue::Range { max, .. }) if max > 0.0
        ));
        Ok(())
    }

    #[test]
    fn floating_workspace_hands_its_scroll_bar_colors_to_the_bars_of_its_views() -> Result<()> {
        let thumb = Color::rgba(0.0, 1.0, 0.0, 1.0);
        let colors = ScrollBarColors {
            thumb: Some(thumb),
            ..ScrollBarColors::default()
        };
        // A view whose content overflows it both ways, so it shows both bars.
        let overflowing = || {
            let mut workspace = FloatingWorkspace::new(FloatingWorkspaceState::new());
            workspace.push_view(
                FloatingViewConfig::new("Inspector", Rect::new(24.0, 24.0, 240.0, 180.0)),
                ConstraintProbe::new(
                    "Overflowing content",
                    Size::new(420.0, 300.0),
                    Color::rgba(0.22, 0.48, 0.72, 1.0),
                    Rc::new(RefCell::new(Vec::new())),
                ),
            );
            workspace
        };
        let thumbs_painted = |workspace: FloatingWorkspace| -> Result<usize> {
            let (mut runtime, window_id) =
                build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
            let output = runtime.render(window_id)?;
            Ok(solid_fill_colors(&output)
                .iter()
                .filter(|color| color.with_alpha(1.0) == thumb)
                .count())
        };

        assert_eq!(
            thumbs_painted(overflowing())?,
            0,
            "no bar paints that color by itself"
        );
        // The colors are set after the view was added, and still reach the
        // vertical and the horizontal bar of its frame.
        assert_eq!(thumbs_painted(overflowing().scroll_bar_colors(colors))?, 2);
        assert_eq!(
            thumbs_painted(overflowing().scroll_bar_colors_with_theme(move |_| colors))?,
            2
        );
        Ok(())
    }

    #[test]
    fn floating_workspace_active_resize_clips_preview_without_host_scroll_bars() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let seen_constraints = Rc::new(RefCell::new(Vec::new()));
        let mut workspace = FloatingWorkspace::new(state.clone());
        let view_id = workspace.push_view(
            FloatingViewConfig::new("Inspector", Rect::new(24.0, 24.0, 240.0, 180.0)),
            ConstraintProbe::new(
                "Overflowing content",
                Size::new(420.0, 300.0),
                Color::rgba(0.22, 0.48, 0.72, 1.0),
                Rc::clone(&seen_constraints),
            ),
        );
        state.set_active_resize_view(Some(view_id));

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let output = runtime.render(window_id)?;

        assert!(output.semantics.iter().any(|node| {
            node.role == SemanticsRole::GenericContainer
                && node.name.as_deref() == Some("Overflowing content")
        }));
        assert!(!output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Slider
                && matches!(
                    node.name.as_deref(),
                    Some("Vertical scroll bar" | "Horizontal scroll bar")
                )
        }));
        Ok(())
    }

    #[test]
    fn floating_workspace_view_allows_horizontal_scrolling() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let seen_constraints = Rc::new(RefCell::new(Vec::new()));
        let mut workspace = FloatingWorkspace::new(state.clone());
        workspace.push_view(
            FloatingViewConfig::new("Inspector", Rect::new(24.0, 24.0, 240.0, 180.0)),
            ConstraintProbe::new(
                "Wide content",
                Size::new(520.0, 120.0),
                Color::rgba(0.22, 0.48, 0.72, 1.0),
                seen_constraints,
            ),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let before = runtime.render(window_id)?;
        let before_content_id = before
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Wide content"))
            .map(|node| node.id)
            .expect("content semantics present");
        let before_graph = runtime.widget_graph(window_id)?;
        let before_bounds = before_graph
            .nodes
            .iter()
            .find(|node| node.id == before_content_id)
            .map(|node| node.bounds)
            .expect("content graph node present");

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(72.0, 96.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(-80.0, 0.0)));
        runtime.handle_event(window_id, Event::Pointer(scroll))?;

        let after = runtime.render(window_id)?;
        let after_content_id = after
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Wide content"))
            .map(|node| node.id)
            .expect("content semantics present after scroll");
        let after_graph = runtime.widget_graph(window_id)?;
        let after_bounds = after_graph
            .nodes
            .iter()
            .find(|node| node.id == after_content_id)
            .map(|node| node.bounds)
            .expect("content graph node present after scroll");

        assert!(after_bounds.x() < before_bounds.x() - 40.0);
        Ok(())
    }

    #[test]
    fn floating_workspace_title_label_visual_center_matches_title_slot_center() -> Result<()> {
        let default_theme = DefaultTheme::default();
        let mut constrained_theme = default_theme;
        constrained_theme.metrics.floating_view_title_padding = sui_layout::Padding {
            left: 10.0,
            top: 9.0,
            right: 10.0,
            bottom: 9.0,
        };
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone()).theme(constrained_theme);
        let view_bounds = Rect::new(24.0, 24.0, 240.0, 180.0);
        workspace.push_view(
            FloatingViewConfig::new("Inspector", view_bounds),
            ColorFill::new(Color::rgba(0.22, 0.48, 0.72, 1.0)),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let output = runtime.render(window_id)?;
        let text = text_run_for(&output, "Inspector");
        let layout = text_run_layout(&text);
        let line = layout
            .lines()
            .first()
            .expect("floating view title should contain one line");
        let actual_visual_center =
            text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
        let title_bar = super::floating_view_title_bar_rect(&constrained_theme, view_bounds);
        let padding = constrained_theme.metrics.floating_view_title_padding;
        let title_slot = Rect::new(
            title_bar.x() + padding.left,
            title_bar.y() + padding.top,
            (title_bar.width() - padding.left - padding.right).max(0.0),
            (title_bar.height() - padding.top - padding.bottom).max(0.0),
        );
        let slot_center = title_slot.y() + (title_slot.height() * 0.5);

        assert!(
            (actual_visual_center - slot_center).abs() <= 0.75,
            "floating title visual center {actual_visual_center} did not match slot center {slot_center}; text rect {:?}, title slot {:?}",
            text.rect,
            title_slot
        );
        assert_eq!(
            text.style.line_height,
            default_theme
                .text_style(default_theme.palette.text)
                .line_height
        );
        Ok(())
    }

    #[test]
    fn floating_workspace_title_label_preserves_tall_measurement() -> Result<()> {
        let mut theme = DefaultTheme::default();
        theme.typography.body_font_size = 28.0;
        theme.typography.body_line_height = 12.0;
        theme.metrics.floating_view_title_bar_height = 68.0;
        theme.metrics.floating_view_title_padding = sui_layout::Padding {
            left: 12.0,
            top: 8.0,
            right: 12.0,
            bottom: 8.0,
        };

        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone()).theme(theme);
        let view_bounds = Rect::new(24.0, 24.0, 260.0, 190.0);
        workspace.push_view(
            FloatingViewConfig::new("Inspector", view_bounds),
            ColorFill::new(Color::rgba(0.22, 0.48, 0.72, 1.0)),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));
        let output = runtime.render(window_id)?;
        let text = text_run_for(&output, "Inspector");
        let layout = text_run_layout(&text);
        let line = layout
            .lines()
            .first()
            .expect("floating view title should contain one line");
        let actual_visual_center =
            text.rect.y() + line.baseline + optical_visual_center(layout.measurement());
        let title_bar = super::floating_view_title_bar_rect(&theme, view_bounds);
        let padding = theme.metrics.floating_view_title_padding;
        let title_slot = Rect::new(
            title_bar.x() + padding.left,
            title_bar.y() + padding.top,
            (title_bar.width() - padding.left - padding.right).max(0.0),
            (title_bar.height() - padding.top - padding.bottom).max(0.0),
        );
        let slot_center = title_slot.y() + (title_slot.height() * 0.5);

        assert_eq!(text.style.font_size, 28.0);
        assert_eq!(text.style.line_height, 12.0);
        assert!(text.rect.height() >= layout.measurement().height - 0.01);
        assert!(text.rect.height() > text.style.line_height);
        assert!((text.rect.x() - title_slot.x()).abs() < 0.75);
        assert!((actual_visual_center - slot_center).abs() <= 0.75);
        Ok(())
    }

    #[test]
    fn floating_workspace_title_bar_fronting_updates_renderer_output() -> Result<()> {
        let first_color = Color::rgba(0.82, 0.36, 0.18, 1.0);
        let second_color = Color::rgba(0.18, 0.54, 0.82, 1.0);
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        let first_id = workspace.push_view(
            FloatingViewConfig::new("First", Rect::new(16.0, 16.0, 180.0, 140.0)),
            ColorFill::new(first_color),
        );
        workspace.push_view(
            FloatingViewConfig::new("Second", Rect::new(120.0, 40.0, 180.0, 140.0)),
            ColorFill::new(second_color),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(420.0).height(260.0).child(workspace));
        let mut renderer = WgpuRenderer::default();

        let (_, initial_image) = render_rgba(&mut runtime, &mut renderer, window_id)?;
        let initial_pixel = rgba_pixel(&initial_image, 140, 100);
        assert!(initial_pixel[2] > initial_pixel[0]);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(44.0, 32.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, Point::new(44.0, 32.0), false),
        )?;

        let (reordered, reordered_image) = render_rgba(&mut runtime, &mut renderer, window_id)?;
        let host = runtime
            .widget_graph(window_id)?
            .stack_hosts
            .into_iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present");
        let first_surface = state
            .snapshot(first_id)
            .and_then(|view| view.surface_widget_id)
            .expect("first view surface should be registered");
        assert_eq!(host.surfaces.last().copied(), Some(first_surface));
        assert!(
            reordered
                .frame
                .layer_updates
                .iter()
                .any(|update| update.kind == SceneLayerUpdateKind::Ordering)
        );
        let reordered_pixel = rgba_pixel(&reordered_image, 140, 100);
        assert!(reordered_pixel[0] > reordered_pixel[2]);
        Ok(())
    }

    #[test]
    fn floating_workspace_title_bar_drag_keeps_fronted_view_visually_on_top() -> Result<()> {
        let first_color = Color::rgba(0.82, 0.36, 0.18, 1.0);
        let second_color = Color::rgba(0.18, 0.54, 0.82, 1.0);
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        let first_id = workspace.push_view(
            FloatingViewConfig::new("First", Rect::new(16.0, 16.0, 180.0, 140.0)),
            ColorFill::new(first_color),
        );
        workspace.push_view(
            FloatingViewConfig::new("Second", Rect::new(120.0, 40.0, 180.0, 140.0)),
            ColorFill::new(second_color),
        );

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(420.0).height(260.0).child(workspace));
        let mut renderer = WgpuRenderer::default();

        let (_, initial_image) = render_rgba(&mut runtime, &mut renderer, window_id)?;
        let initial_pixel = rgba_pixel(&initial_image, 140, 100);
        assert!(initial_pixel[2] > initial_pixel[0]);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, Point::new(44.0, 32.0), true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, Point::new(52.0, 36.0), true),
        )?;

        let (dragging, dragging_image) = render_rgba(&mut runtime, &mut renderer, window_id)?;
        let host = runtime
            .widget_graph(window_id)?
            .stack_hosts
            .into_iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("focus-fronted host should still be present");
        let first_surface = state
            .snapshot(first_id)
            .and_then(|view| view.surface_widget_id)
            .expect("first view surface should be registered");
        assert_eq!(host.surfaces.last().copied(), Some(first_surface));
        assert!(
            dragging
                .frame
                .layer_updates
                .iter()
                .any(|update| update.kind == SceneLayerUpdateKind::Ordering)
        );
        let dragging_pixel = rgba_pixel(&dragging_image, 140, 100);
        assert!(dragging_pixel[0] > dragging_pixel[2]);
        Ok(())
    }

    #[test]
    fn floating_workspace_popover_resolves_to_nearest_view_host() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().width(520.0).height(360.0).child(
                FloatingWorkspace::new(state)
                    .with_view(
                        FloatingViewConfig::new(
                            "Popover view",
                            Rect::new(24.0, 24.0, 240.0, 180.0),
                        ),
                        crate::Padding::all(
                            16.0,
                            crate::Popover::new(
                                "Options",
                                crate::Button::new("Open"),
                                crate::Label::new("Popover body"),
                            )
                            .open(true),
                        ),
                    )
                    .with_view(
                        FloatingViewConfig::new("Inspector", Rect::new(292.0, 64.0, 180.0, 140.0)),
                        SizedBox::new().width(180.0).height(140.0),
                    ),
            ),
        );

        let output = runtime.render(window_id)?;
        let graph = runtime.widget_graph(window_id)?;
        let popover = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Popover)
            .expect("popover semantics present");
        let node = graph
            .nodes
            .iter()
            .find(|node| node.id == popover.id)
            .expect("popover graph node present");

        assert_ne!(node.stack_host, graph.root);
        assert!(
            graph
                .stack_hosts
                .iter()
                .any(|host| host.host == node.stack_host)
        );
        Ok(())
    }

    #[test]
    fn floating_workspace_maximize_limits_workspace_host_surfaces() -> Result<()> {
        let state = FloatingWorkspaceState::new();
        let mut workspace = FloatingWorkspace::new(state.clone());
        workspace.push_view(
            FloatingViewConfig::new("First", Rect::new(16.0, 16.0, 180.0, 140.0)),
            SizedBox::new().width(180.0).height(140.0),
        );
        let second_id = workspace.push_view(
            FloatingViewConfig::new("Second", Rect::new(200.0, 32.0, 180.0, 140.0)),
            SizedBox::new().width(180.0).height(140.0),
        );
        state.set_view_maximized(second_id, true);

        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().width(520.0).height(360.0).child(workspace));

        let _ = runtime.render(window_id)?;
        let graph = runtime.widget_graph(window_id)?;
        let host = graph
            .stack_hosts
            .iter()
            .find(|host| host.order_policy == StackOrderPolicy::FocusFronted)
            .expect("workspace host present");

        assert_eq!(host.surfaces.len(), 1);
        Ok(())
    }
}

#[cfg(test)]
mod theme_scope_tests {
    use sui_core::{Rect, Size};

    use sui_layout::Constraints;
    use sui_reactive::Signal;
    use sui_runtime::{MeasureCtx, PaintCtx, Widget};

    use super::{FloatingViewConfig, FloatingWorkspace, FloatingWorkspaceState, SplitView};
    use crate::theme_scope_testing::{assert_follows_theme_scope, assert_paints_like_after};
    use crate::{DefaultTheme, ScrollBarColors, SizedBox, ThemeScope};

    /// Content that keeps its size whatever room it is offered, so that it
    /// overflows the view it is in and the view's frame shows scroll bars.
    /// It paints nothing, as content the caller supplies keeps its own theme.
    struct Oversized(Size);

    impl Widget for Oversized {
        fn measure(&mut self, _ctx: &mut MeasureCtx, _constraints: Constraints) -> Size {
            self.0
        }

        fn paint(&self, _ctx: &mut PaintCtx) {}
    }

    #[test]
    fn floating_workspaces_take_the_theme_of_their_scope() {
        // A closable view, with a close button in its title bar, and one
        // whose content overflows it, with scroll bars. The content paints
        // nothing, as content the caller supplies keeps its own theme.
        assert_follows_theme_scope(
            || {
                FloatingWorkspace::new(FloatingWorkspaceState::new())
                    .with_view(
                        FloatingViewConfig::new("Layers", Rect::new(24.0, 24.0, 220.0, 180.0))
                            .closable(true),
                        SizedBox::new().size(Size::new(120.0, 80.0)),
                    )
                    .with_view(
                        FloatingViewConfig::new("Preview", Rect::new(280.0, 40.0, 200.0, 160.0)),
                        Oversized(Size::new(600.0, 500.0)),
                    )
            },
            FloatingWorkspace::theme,
        );
    }

    #[test]
    fn floating_workspace_scroll_bar_colors_made_from_the_theme_follow_the_scope() {
        fn accent_thumb(theme: &DefaultTheme) -> ScrollBarColors {
            ScrollBarColors {
                thumb: Some(theme.palette.accent),
                ..ScrollBarColors::default()
            }
        }
        // A view whose content overflows it, so its frame shows scroll bars.
        fn workspace() -> FloatingWorkspace {
            FloatingWorkspace::new(FloatingWorkspaceState::new()).with_view(
                FloatingViewConfig::new("Preview", Rect::new(40.0, 40.0, 200.0, 160.0)),
                Oversized(Size::new(600.0, 500.0)),
            )
        }
        let dark = DefaultTheme::dark();
        let theme = Signal::new(DefaultTheme::default());
        let change = theme.clone();
        assert_paints_like_after(
            "a workspace whose bar colors are made from the theme, after the theme changed",
            ThemeScope::new(
                theme,
                workspace().scroll_bar_colors_with_theme(accent_thumb),
            ),
            move || {
                change.set(dark);
            },
            ThemeScope::fixed(dark, workspace().scroll_bar_colors(accent_thumb(&dark))),
        );
    }

    #[test]
    fn split_views_take_the_theme_of_their_scope() {
        // The panes paint nothing, as panes the caller supplies keep their
        // own theme.
        assert_follows_theme_scope(
            || SplitView::horizontal(SizedBox::new(), SizedBox::new()),
            SplitView::theme,
        );
        assert_follows_theme_scope(
            || SplitView::vertical(SizedBox::new(), SizedBox::new()).ratio(0.3),
            SplitView::theme,
        );
    }
}
