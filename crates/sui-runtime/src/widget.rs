#![allow(clippy::too_many_arguments, clippy::type_complexity)]

use std::{
    cell::Cell,
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{
    Command, CommandDelivery, CommandKey, CommandSender, CommandTarget, CoordinateMap, HitRegion,
    command::{QueuedCommand, queued_command},
    diagnostics::{WidgetTimingPhase, record_widget_timing, start_widget_timing},
    inherited::{self, InheritedScope, InheritedValues},
    interaction::{Interaction, Projection},
    motion::{FrameClock, Motion},
    overlay::OverlayOptions,
    reactive::{ObservationPhase, ObservationScope},
};
use sui_animation::{AnimationSpec, Interpolate};

use sui_core::{
    AsyncWakeToken, Clipboard, Color, CursorGrabMode, CursorIcon, DpiInfo, DragPayload,
    DragScopeId, DragSessionId, DropEffect, DropEffects, Event, ImageHandle, InvalidationKind,
    InvalidationRequest, InvalidationTarget, MotionPolicy, Path, Point, Rect, SemanticsAction,
    SemanticsNode, SemanticsRole, Size, TimerToken, Transform, UrlOpener, Vector, WakeEvent,
    WidgetId, WindowId,
};
use sui_layout::{Axis, Constraints, IntrinsicSize, LayoutContext};
use sui_reactive::{Observable, Signal};
use sui_scene::{
    Border, Brush, ImageRegistry, ImageSource, LayerCompositionMode, LayerProperties,
    RegisteredExternalImage, RegisteredImage, Scene, SceneCommand, SceneLayer,
    SceneLayerDescriptor, SceneLayerId, Shader, ShadowParams, StrokeStyle, TextRenderPolicy,
    WidgetShader,
};
use sui_text::{
    FontRegistry, PersistentTextLayout, ShapedText, ShapedTextWindow, TextLayout, TextLayoutHandle,
    TextLayoutRequest, TextMeasurement, TextRun, TextStyle, TextSystem,
};

static NEXT_WIDGET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TIMER_TOKEN: AtomicU64 = AtomicU64::new(1);
static NEXT_ASYNC_WAKE_TOKEN: AtomicU64 = AtomicU64::new(1);
static NEXT_DRAG_SESSION_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_drag_session_id() -> DragSessionId {
    DragSessionId::new(NEXT_DRAG_SESSION_ID.fetch_add(1, Ordering::Relaxed))
}
const WIDGET_IMAGE_HANDLE_NAMESPACE: u64 = 1 << 63;
const TRANSFORM_EQ_ULPS: f32 = 16.0;

fn relative_transform(child: Transform, parent: Transform) -> Transform {
    if (child.is_identity() && parent.is_identity()) || transforms_nearly_equal(child, parent) {
        return Transform::IDENTITY;
    }
    parent
        .inverse()
        .map(|inverse| child.then(inverse))
        .unwrap_or(child)
}

fn transforms_nearly_equal(left: Transform, right: Transform) -> bool {
    let nearly_equal = |left: f32, right: f32| {
        let scale = left.abs().max(right.abs()).max(1.0);
        (left - right).abs() <= f32::EPSILON * TRANSFORM_EQ_ULPS * scale
    };
    nearly_equal(left.xx, right.xx)
        && nearly_equal(left.yx, right.yx)
        && nearly_equal(left.xy, right.xy)
        && nearly_equal(left.yy, right.yy)
        && nearly_equal(left.dx, right.dx)
        && nearly_equal(left.dy, right.dy)
}

fn event_for_transform(event: &Event, inverse: Transform, projection: Projection<'_>) -> Event {
    if inverse.is_identity() && projection.is_identity() {
        return event.clone();
    }
    // A drag can be captured before a scale becomes singular. Do not
    // lose its eventual up/cancel or feed NaNs to the widget.
    let map = |p| inverse.transform_point(projection.input(p).unwrap_or(p));
    match event {
        Event::Pointer(pointer) => {
            let mut pointer = pointer.clone();
            let position = pointer.position;
            pointer.position = map(position);
            // Nonlinear displacements depend on both ends of the vector.
            pointer.delta = if projection.is_identity() || pointer.delta == Vector::ZERO {
                inverse.transform_vector(pointer.delta)
            } else {
                pointer.position - map(position + (Vector::ZERO - pointer.delta))
            };
            if let Some(sui_core::ScrollDelta::Pixels(delta)) = &mut pointer.scroll_delta {
                *delta = if projection.is_identity() || *delta == Vector::ZERO {
                    inverse.transform_vector(*delta)
                } else {
                    map(position + *delta) - pointer.position
                };
            }
            Event::Pointer(pointer)
        }
        Event::Drag(drag) => {
            let mut drag = drag.clone();
            drag.position = map(drag.position);
            drag.start_position = map(drag.start_position);
            Event::Drag(drag)
        }
        _ => event.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventPhase {
    Capture,
    Target,
    Bubble,
}

pub trait WidgetPodVisitor {
    fn visit(&mut self, child: &WidgetPod);
}

pub trait WidgetPodMutVisitor {
    fn visit(&mut self, child: &mut WidgetPod);
}

/// One opt-in diagnostic value published by a widget for live inspection.
///
/// Values are deliberately presentation-neutral strings. Widgets should expose
/// compact operational state here (cache sizes, visible ranges, parser
/// revisions, and similar data), never user content or other sensitive data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetDiagnostic {
    pub name: String,
    pub value: String,
}

/// Collector passed to [`Widget::diagnostics`].
#[derive(Debug, Default)]
pub struct WidgetDiagnosticsCtx {
    entries: Vec<WidgetDiagnostic>,
}

impl WidgetDiagnosticsCtx {
    pub fn record(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.entries.push(WidgetDiagnostic {
            name: name.into(),
            value: value.into(),
        });
    }

    fn into_entries(self) -> Vec<WidgetDiagnostic> {
        self.entries
    }
}

/// On-demand widget-specific state included in an inspector snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetDiagnosticsSnapshot {
    pub widget_id: WidgetId,
    pub widget_name: &'static str,
    pub entries: Vec<WidgetDiagnostic>,
}

/// How a widget's accessibility callback can be reused between invalidations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticsReuse {
    /// Run the callback whenever the tree is requested.
    Never,
    /// Reuse output only for unchanged geometry.
    Exact,
    /// Move a single node anchored at its widget's bounds. Other fragments
    /// fall back to exact geometry. The runtime checks the ID, bounds and
    /// node count.
    WidgetBounds,
}

pub trait Widget {
    // Built-in controls may recycle their empty boxes. This never transfers
    // a widget's identity, subscriptions, layout caches or application data.
    #[doc(hidden)]
    fn __sui_box(self) -> Box<dyn Widget>
    where
        Self: Sized + 'static,
    {
        Box::new(self)
    }

    #[doc(hidden)]
    fn __sui_release(self: Box<Self>) {}

    fn event(&mut self, _ctx: &mut EventCtx, _event: &Event) {}

    /// Receive a typed command addressed directly to this widget. Commands are
    /// target-only and do not capture or bubble through the widget tree.
    fn command(&mut self, _ctx: &mut EventCtx, _command: &Command<'_>) {}

    fn debug_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Publish widget-specific state for an inspector snapshot.
    ///
    /// The runtime only calls this while explicitly capturing a snapshot, so
    /// normal event, layout, and paint passes pay no cost for this hook.
    fn diagnostics(&self, _ctx: &mut WidgetDiagnosticsCtx) {}

    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.max
    }

    /// Compute a provisional size. Containers can override this to query child
    /// sizes without committing their final layouts. The default preserves
    /// existing custom widgets by delegating to `measure`; it may mutate state.
    /// Child `measure` calls still commit state. Use child size probes explicitly
    /// when only their scalar results are needed.
    /// Results must match `measure` for the same content and constraints.
    /// A final `measure` is still required before arrangement after a probe miss.
    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure(ctx, constraints)
    }

    /// Whether a height constraint only clamps the result of an otherwise
    /// identical unbounded-height size probe. Opt in only when no child
    /// measurement, dependency or width depends on the available height.
    /// The committed measurement always runs independently of this hint.
    fn clamps_probe_height(&self) -> bool {
        false
    }

    /// Whether size and axis probes should always measure at unbounded
    /// height and share the result for a given width. Only opt in if that
    /// captures all dependencies and costs no more than a bounded probe.
    /// A scrolling document, for example, can stop at the viewport even
    /// when it can reuse an existing unbounded result.
    fn prefers_natural_height_probe(&self) -> bool {
        false
    }

    /// Query one component of `measure_size` under exactly the same constraints.
    /// Overrides may avoid computing the other component, but must return the
    /// same extent. Like size probes, this does not replace final measurement.
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        let size = self.measure_size(ctx, constraints);
        match axis {
            Axis::Horizontal => size.width,
            Axis::Vertical => size.height,
        }
    }

    /// Whether the horizontal intrinsic size at the widget's natural
    /// height is exactly `IntrinsicSize::fixed(natural.width)`. Opt in only
    /// if the unbounded size probe observes all the same dependencies.
    /// A shrinkable widget such as a wrapping label must keep its own minimum.
    fn intrinsic_width_is_natural(&self) -> bool {
        false
    }

    /// Report the smallest and preferred extent along one axis.
    ///
    /// The conservative default treats the ordinary natural measurement as
    /// unbreakable. Text and other shrinkable widgets can override this to
    /// expose a smaller minimum without changing the normal measure contract.
    fn intrinsic_size(
        &mut self,
        ctx: &mut MeasureCtx,
        axis: Axis,
        available_cross: f32,
    ) -> IntrinsicSize {
        let cross = if available_cross.is_finite() {
            available_cross.max(0.0)
        } else {
            f32::INFINITY
        };
        let constraints = match axis {
            Axis::Horizontal => Constraints::new(Size::ZERO, Size::new(f32::INFINITY, cross)),
            Axis::Vertical => Constraints::new(Size::ZERO, Size::new(cross, f32::INFINITY)),
        };
        let size = self.measure_size(ctx, constraints);
        IntrinsicSize::fixed(match axis {
            Axis::Horizontal => size.width,
            Axis::Vertical => size.height,
        })
    }

    /// How far below its top edge the widget's first baseline lies when it
    /// is arranged at `size`, for the layout its last `measure` committed.
    ///
    /// Containers ask this during their own `measure`, after measuring the
    /// child, to align text by its baseline, as a row flex aligned by
    /// [`Alignment::Baseline`](sui_layout::Alignment::Baseline) does. Text
    /// reports the baseline of its first line where it paints it. A
    /// container reports a child's baseline, offset by where it places the
    /// child. `None`, the default, is a widget with no baseline, such as an
    /// icon or an image; a parent aligns it by its bottom edge.
    fn first_baseline(&self, _ctx: &MeasureCtx, _size: Size) -> Option<f32> {
        None
    }

    /// Arrange children relative to `bounds`. The runtime can move a clean
    /// subtree without arranging it again. Use the current context or pod
    /// bounds when painting, handling events and producing accessibility.
    fn arrange(&mut self, _ctx: &mut ArrangeCtx, _bounds: Rect) {}

    fn paint(&self, _ctx: &mut PaintCtx) {}

    /// Return true if a translation in the window changes more than where
    /// this widget appears. Examples include saving absolute coordinates
    /// during arrange, drawing relative to the window instead of the widget,
    /// or including the screen position in an accessible name.
    ///
    /// A move then runs arrange again and invalidates paint and semantics,
    /// even inside scroll content or an independently retained layer.
    /// Changing this policy requires a new arrangement.
    fn depends_on_global_position(&self) -> bool {
        false
    }

    /// Keep calling this widget's paint callback during paint traversals
    /// even when its bounds are outside the viewport. Use this for
    /// unbounded ink or required side effects. Descendants make their own
    /// decisions. This does not schedule extra frames.
    fn paint_when_offscreen(&self) -> bool {
        false
    }

    /// Can the widget's own ink be omitted at this particular viewport?
    ///
    /// By default ink stays within the arranged bounds. Override this for
    /// known overhangs or effects, or use [`Self::paint_when_offscreen`]
    /// for an unconditional opt-out. The runtime checks descendants,
    /// focus and independent layers separately.
    ///
    /// This is a read-only query. Use `bounds` for the widget's geometry.
    /// `ctx` belongs to the enclosing container and provides shared drawing
    /// resources such as DPI and font metrics.
    fn can_skip_paint(&self, _bounds: Rect, _viewport: Rect, _ctx: &PaintCtx) -> bool {
        true
    }

    /// Retain paint and semantics between targeted invalidations. Output
    /// must depend only on widget state, context and observed sources.
    /// Changes must invalidate the widget. Return false for untracked
    /// readers or callbacks that must run on every traversal. This also
    /// prevents caching enclosing fragments. Explicit subtree/window
    /// requests invalidate the requested output.
    /// A source observed only in paint or semantics invalidates that callback,
    /// not its descendants. Mutating child state requires a child/subtree request.
    ///
    /// By default a clean widget can reuse its paint across a move by
    /// whole device pixels. See [`Self::depends_on_global_position`].
    fn supports_output_reuse(&self) -> bool {
        true
    }

    /// Allow semantics to be retained independently of paint. The callback
    /// must be free of side effects and every content change must invalidate
    /// the widget. Use [`SemanticsReuse::WidgetBounds`] only if the name,
    /// value, actions and state are independent of the widget's position.
    fn semantics_reuse(&self) -> SemanticsReuse {
        if !self.supports_output_reuse() {
            SemanticsReuse::Never
        } else if self.depends_on_global_position() {
            SemanticsReuse::Exact
        } else {
            SemanticsReuse::WidgetBounds
        }
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions::default()
    }

    fn layer_properties(&self) -> LayerProperties {
        LayerProperties::default()
    }

    /// Layer properties for the frame shown at `frame_time`. Override this
    /// instead of [`Widget::layer_properties`] when they come from [`Motion`]
    /// values; the runtime refreshes them without repainting when the motion
    /// invalidates `Transform` or `Effect`.
    fn layer_properties_at(&self, frame_time: f64) -> LayerProperties {
        let _ = frame_time;
        self.layer_properties()
    }

    fn stack_host_options(&self) -> Option<StackHostOptions> {
        None
    }

    fn stack_surface_options(&self) -> Option<StackSurfaceOptions> {
        None
    }

    /// Describe this widget as the logical owner of a presented overlay.
    ///
    /// The overlay's rendered surfaces may be retained descendants. Returning
    /// options here lets the window runtime coordinate nesting, focus,
    /// dismissal, modality, and diagnostics independently of paint ownership.
    fn overlay_options(&self) -> Option<OverlayOptions> {
        None
    }

    fn semantics(&self, _ctx: &mut SemanticsCtx) {}

    fn accepts_focus(&self) -> bool {
        false
    }

    /// Whether points inside this widget that none of its children take hit
    /// the widget itself. Containers laid over other content, like a layer of
    /// floating views, return `false` so those points reach what is behind
    /// them.
    fn hit_test_self(&self) -> bool {
        true
    }

    /// Override the rectangular target of this widget only. The runtime
    /// snapshots the region when building the input graph. Request
    /// `EventCtx::request_hit_test` when the shape changes without layout.
    /// A false `hit_test_self` still disables the widget's own target.
    fn hit_test_region(&self, _bounds: Rect) -> Option<HitRegion> {
        None
    }

    /// Restrict or extend the area in which descendants can be targeted.
    /// The default is the arranged rectangle. This is independent of the
    /// widget's own target and does not change painting or captured events.
    fn child_hit_test_region(&self, _bounds: Rect) -> Option<HitRegion> {
        None
    }

    // One virtual call for all three hooks. The ordinary implementation
    // reduces to returning a boolean, without creating any shape storage.
    #[doc(hidden)]
    fn __sui_input_policy(
        &self,
        bounds: Rect,
        set_regions: &mut dyn FnMut(Option<HitRegion>, Option<HitRegion>),
    ) -> bool {
        let own = self.hit_test_region(bounds);
        let children = self.child_hit_test_region(bounds);
        if own.is_some() || children.is_some() {
            set_regions(own, children);
        }
        self.hit_test_self()
    }

    fn focus_changed(&mut self, _ctx: &mut EventCtx, _focused: bool) {}

    /// Whether a point this widget's floating layer painted, and none of its
    /// children claimed, belongs to the widget.
    ///
    /// A layer drawn over other content takes the pointer wherever it
    /// painted, so that a widget that draws a menu or a list outside its own
    /// bounds is hit there. That area also holds what the layer draws around
    /// itself, such as a shadow. A widget whose surface is its arranged
    /// `bounds` returns whether the point is inside them, and a point in the
    /// margin then goes to whatever is behind the layer. The default takes
    /// every point.
    fn layer_hit_test(&self, _bounds: Rect, _point: Point) -> bool {
        true
    }

    /// The pointer cursor to show while the pointer is at `point`, over this
    /// widget or over a descendant that does not choose a cursor itself.
    ///
    /// `bounds` is where the widget is arranged, and `point` is in the same
    /// coordinates. `None`, the default, leaves the choice to the nearest
    /// ancestor that makes one, and the cursor is [`CursorIcon::Default`]
    /// when none does. Return `Some(CursorIcon::Default)` to show the
    /// standard cursor whatever an ancestor asks for, as a scroll bar inside
    /// a text editor does. A surface that floats over other content, such as
    /// a popover or a menu, takes nothing from the widgets under it.
    ///
    /// While this widget has captured the pointer, the runtime asks it for
    /// the cursor wherever the pointer is, so the cursor of a drag holds
    /// until the drag ends.
    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        None
    }

    /// The pointer cursor for a point that this widget takes before its
    /// descendants do, as a widget that acts on a press in the capture phase
    /// takes it.
    ///
    /// A choice made here holds whatever the descendants under the pointer
    /// choose, floating surfaces included: a workspace returns the resize
    /// cursor over the corner handle it draws on a floating panel, whatever
    /// the panel holds there. The runtime asks from the root down and takes
    /// the first choice. Use [`Self::cursor_at`] for everything else.
    fn capture_cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        None
    }

    /// The values this widget provides to itself and to every widget under
    /// it, however deep. A widget reads the nearest value of a type from its
    /// context, as with [`MeasureCtx::inherited`], and a value provided here
    /// hides one of the same type from further up.
    ///
    /// Build the set once and return a clone of it. The runtime tells one
    /// set from another by identity, and measures the subtree again when a
    /// widget returns a different one. To change a value, provide it from a
    /// source such as a `Signal` and set the signal: only the widgets that
    /// read the value are then measured or painted again.
    fn provides(&self) -> Option<InheritedValues> {
        None
    }

    /// Keyboard focus entered or left this widget's subtree.
    ///
    /// `within` is `true` once this widget or one of its descendants holds
    /// focus, and `false` once none does. Focus moving between two widgets
    /// of the subtree does not call it. A container that should stay open
    /// while its content is used, and close when the user moves on, follows
    /// this rather than [`Self::focus_changed`], which only reports the
    /// container's own focus.
    fn focus_within_changed(&mut self, _ctx: &mut EventCtx, _within: bool) {}

    /// Visit this widget's logical children.
    ///
    /// The children do not need to correspond to every piece of state or every
    /// visual element a widget owns internally. A widget may expose retained
    /// local children, generated/virtual children, remote children represented
    /// by local pods, or only the subset that should cooperate with the SUI
    /// runtime for this pass.
    fn visit_children(&self, _visitor: &mut dyn WidgetPodVisitor) {}

    /// Mutably visit this widget's logical children.
    ///
    /// This is the mutable counterpart to [`Widget::visit_children`]; SUI uses
    /// it as a cooperation point for the retained runtime, not as ownership of
    /// a widget's complete internal model.
    fn visit_children_mut(&mut self, _visitor: &mut dyn WidgetPodMutVisitor) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintBoundaryMode {
    Flat,
    Explicit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerOptions {
    pub paint_boundary: PaintBoundaryMode,
    pub composition_mode: LayerCompositionMode,
}

impl LayerOptions {
    pub const fn emits_layer(self) -> bool {
        matches!(self.paint_boundary, PaintBoundaryMode::Explicit)
    }

    // Below an arranged transform, placement still applies within the
    // layer, but its parent owns the repaint boundary and stacking order.
    pub(crate) fn for_boundary(self, transform: Transform) -> Self {
        if transform.is_identity() {
            self
        } else {
            Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackOrderPolicy {
    Stable,
    FocusFronted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackHostOptions {
    pub order_policy: StackOrderPolicy,
}

impl Default for StackHostOptions {
    fn default() -> Self {
        Self {
            order_policy: StackOrderPolicy::Stable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackSurfaceOptions {
    pub dynamic_ordering: bool,
    pub transient: bool,
    pub hit_test: bool,
}

impl Default for StackSurfaceOptions {
    fn default() -> Self {
        Self {
            dynamic_ordering: true,
            transient: false,
            hit_test: true,
        }
    }
}

impl Default for LayerOptions {
    fn default() -> Self {
        Self {
            paint_boundary: PaintBoundaryMode::Flat,
            composition_mode: LayerCompositionMode::Normal,
        }
    }
}

pub struct SingleChild {
    child: WidgetPod,
}

impl SingleChild {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::from_pod(WidgetPod::new(child))
    }

    /// Creates a child whose scene is retained behind an explicit paint boundary.
    ///
    /// This is useful for containers that move their complete child subtree as a
    /// unit. The child's own composition mode and layer properties are preserved;
    /// only a flat paint boundary is promoted to an explicit one.
    pub fn new_with_paint_boundary<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        let mut child = WidgetPod::new(child);
        child.force_paint_boundary = true;
        Self::from_pod(child)
    }

    /// Returns this child wrapper with an explicit paint boundary forced on.
    /// The consuming form keeps layer-topology changes in builder flows.
    pub fn with_paint_boundary(mut self) -> Self {
        self.child.force_paint_boundary = true;
        self
    }

    pub fn from_pod(child: WidgetPod) -> Self {
        Self { child }
    }

    pub fn child(&self) -> &WidgetPod {
        &self.child
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        &mut self.child
    }

    pub fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    pub fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.probe_measure(ctx, constraints)
    }

    pub fn measure_axis(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        axis: Axis,
    ) -> f32 {
        self.child.probe_measure_axis(ctx, constraints, axis)
    }

    /// The child's first baseline when it is arranged at `size`: see
    /// [`WidgetPod::first_baseline`].
    pub fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    pub fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    pub fn arrange_transformed(
        &mut self,
        ctx: &mut ArrangeCtx,
        bounds: Rect,
        transform: Transform,
    ) {
        self.child.arrange_transformed(ctx, bounds, transform);
    }

    /// Apply the interaction geometry of a separately drawn visual effect.
    pub fn arrange_mapped(
        &mut self,
        ctx: &mut ArrangeCtx,
        bounds: Rect,
        map: impl Into<CoordinateMap>,
    ) {
        self.child.arrange_mapped(ctx, bounds, map);
    }

    pub fn set_bounds(&mut self, bounds: Rect) {
        self.child.set_bounds(bounds);
    }

    pub fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    pub fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    pub fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        visitor.visit(&self.child);
    }

    pub fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        visitor.visit(&mut self.child);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FocusRestorePolicy {
    /// Restore only a descendant that previously held focus.
    LastFocused,
    /// Focus the first currently mounted focusable descendant.
    FirstFocusable,
    /// Prefer the last focused descendant, falling back to the first focusable one.
    #[default]
    LastFocusedOrFirstFocusable,
}

#[derive(Debug, Default)]
struct FocusScopeStateInner {
    last_focused: Option<WidgetId>,
    restore_requested: bool,
    /// The pending restore was asked for by application code and takes
    /// focus even from outside the scope.
    restore_forced: bool,
}

/// Shared retained focus history for a [`FocusScope`].
///
/// Presentation policies call [`Self::request_restore`] when a previously
/// hidden pane or route becomes visible. The associated scope performs the
/// focus change on its next runtime wake without rebuilding its child subtree,
/// unless focus is by then on a widget outside the scope.
#[derive(Clone, Debug)]
pub struct FocusScopeState {
    inner: Arc<Mutex<FocusScopeStateInner>>,
    restore_revision: Signal<u64>,
    last_focused_signal: Signal<Option<WidgetId>>,
}

impl FocusScopeState {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FocusScopeStateInner::default())),
            restore_revision: Signal::named("FocusScopeState::restore", 0),
            last_focused_signal: Signal::named("FocusScopeState::last_focused", None),
        }
    }

    /// The widget in the scope that had focus last, which may since have
    /// moved elsewhere. Commands for "the editor you were using", such as a
    /// toolbar's, go to it.
    pub fn last_focused(&self) -> Option<WidgetId> {
        self.lock_inner().last_focused
    }

    /// [`Self::last_focused`] as a value to observe, so a widget showing it
    /// follows focus into the scope.
    pub fn last_focused_observable(
        &self,
    ) -> impl Observable<Option<WidgetId>> + Clone + Send + Sync + 'static {
        self.last_focused_signal
            .select_named("FocusScopeState::last_focused", |widget| *widget)
    }

    pub fn request_restore(&self) -> bool {
        let changed = {
            let mut inner = self.lock_inner();
            if inner.restore_requested {
                false
            } else {
                inner.restore_requested = true;
                true
            }
        };
        if changed {
            self.restore_revision
                .update(|revision| *revision = revision.wrapping_add(1));
        }
        changed
    }

    /// Move focus into the scope at its next frame: to the descendant chosen
    /// by the scope's restore policy, even when focus is currently outside
    /// the scope. Use this for application-driven focus, such as focusing a
    /// search field; [`Self::request_restore`] leaves focus the person moved
    /// elsewhere alone.
    pub fn request_focus(&self) -> bool {
        self.lock_inner().restore_forced = true;
        self.request_restore()
    }

    pub fn clear(&self) {
        let restore_was_requested = {
            let mut inner = self.lock_inner();
            let restore_was_requested = inner.restore_requested;
            inner.last_focused = None;
            inner.restore_requested = false;
            inner.restore_forced = false;
            restore_was_requested
        };
        self.last_focused_signal.set(None);
        if restore_was_requested {
            self.restore_revision
                .update(|revision| *revision = revision.wrapping_add(1));
        }
    }

    fn remember(&self, widget_id: WidgetId) {
        let changed = {
            let mut inner = self.lock_inner();
            let changed = inner.last_focused != Some(widget_id);
            inner.last_focused = Some(widget_id);
            changed
        };
        // Set outside the lock, and only on a change: scopes remember focus
        // on every event and paint.
        if changed {
            self.last_focused_signal.set(Some(widget_id));
        }
    }

    fn restore_requested(&self) -> bool {
        self.lock_inner().restore_requested
    }

    /// Finish the pending restore and report whether it was forced.
    fn complete_restore(&self) -> bool {
        let mut inner = self.lock_inner();
        inner.restore_requested = false;
        std::mem::take(&mut inner.restore_forced)
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, FocusScopeStateInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Default for FocusScopeState {
    fn default() -> Self {
        Self::new()
    }
}

/// Retains focus history for a stable child subtree.
///
/// The scope does not impose visibility or navigation behavior. Adaptive
/// containers keep the scope and its child mounted, then request restoration
/// through [`FocusScopeState`] when the subtree is presented again.
pub struct FocusScope {
    state: FocusScopeState,
    restore_policy: FocusRestorePolicy,
    child: SingleChild,
}

impl FocusScope {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            state: FocusScopeState::new(),
            restore_policy: FocusRestorePolicy::default(),
            child: SingleChild::new(child),
        }
    }

    pub fn state(mut self, state: FocusScopeState) -> Self {
        self.state = state;
        self
    }

    pub fn restore_policy(mut self, restore_policy: FocusRestorePolicy) -> Self {
        self.restore_policy = restore_policy;
        self
    }

    pub fn child(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }

    fn restore_target(&self) -> Option<WidgetId> {
        let last_focused = self
            .state
            .last_focused()
            .filter(|target| pod_contains(self.child.child(), *target));
        match self.restore_policy {
            FocusRestorePolicy::LastFocused => last_focused,
            FocusRestorePolicy::FirstFocusable => first_focusable(self.child.child()),
            FocusRestorePolicy::LastFocusedOrFirstFocusable => {
                last_focused.or_else(|| first_focusable(self.child.child()))
            }
        }
    }

    fn remember_current_focus(&self, focused_widget_id: Option<WidgetId>) {
        if let Some(focused) = focused_widget_id
            && pod_contains(self.child.child(), focused)
        {
            self.state.remember(focused);
        }
    }
}

impl Widget for FocusScope {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        self.remember_current_focus(ctx.focused_widget_id());
        if matches!(event, Event::Wake(WakeEvent::AnimationFrame { .. }))
            && self.state.restore_requested()
        {
            let target = self.restore_target();
            let forced = self.state.complete_restore();
            // Restoring recovers focus that hiding content lost. Focus the
            // person has since put somewhere else stays there, unless the
            // application asked for focus explicitly.
            let focused_elsewhere = !forced
                && ctx
                    .focused_widget_id()
                    .is_some_and(|focused| !pod_contains(self.child.child(), focused));
            if !focused_elsewhere && let Some(target) = target {
                ctx.request_focus_for(target);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let _ = ctx.observe(&self.state.restore_revision);
        if self.state.restore_requested() {
            ctx.request_animation_frame();
        }
        self.child.measure(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.remember_current_focus(ctx.focused_widget_id());
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.remember_current_focus(ctx.focused_widget_id());
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

fn pod_contains(root: &WidgetPod, target: WidgetId) -> bool {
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

fn first_focusable(root: &WidgetPod) -> Option<WidgetId> {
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

#[derive(Default)]
pub struct WidgetChildren {
    children: Vec<WidgetPod>,
}

// Two-child rows explicitly reserve two slots. Recycle just these
// empty backing arrays, bounded by half a MiB per UI thread. Larger lists
// have unrelated sizes and go back to the allocator.
const SMALL_CHILD_CAPACITY: usize = 2;
const MAX_CHILD_BUFFERS: usize = (512 * 1024) / (SMALL_CHILD_CAPACITY * size_of::<WidgetPod>());

thread_local! {
    static SPARE_CHILDREN: std::cell::RefCell<Vec<Vec<WidgetPod>>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Drop for WidgetChildren {
    fn drop(&mut self) {
        if self.children.capacity() == SMALL_CHILD_CAPACITY {
            // Dropping a child can itself recycle buffers or run user code.
            self.children.clear();
            let _ = SPARE_CHILDREN.try_with(|spares| {
                let mut spares = spares.borrow_mut();
                if spares.len() < MAX_CHILD_BUFFERS {
                    spares.push(std::mem::take(&mut self.children));
                }
            });
        }
    }
}

impl WidgetChildren {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        if capacity == SMALL_CHILD_CAPACITY
            && let Ok(Some(children)) = SPARE_CHILDREN.try_with(|spares| spares.borrow_mut().pop())
        {
            return Self { children };
        }
        Self {
            children: Vec::with_capacity(capacity),
        }
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        self.push_pod(WidgetPod::new(child));
    }

    pub fn push_pod(&mut self, child: WidgetPod) {
        self.children.push(child);
    }

    pub fn len(&self) -> usize {
        self.children.len()
    }

    pub fn is_empty(&self) -> bool {
        self.children.is_empty()
    }

    pub fn as_slice(&self) -> &[WidgetPod] {
        &self.children
    }

    pub fn as_mut_slice(&mut self) -> &mut [WidgetPod] {
        &mut self.children
    }

    pub fn measure_child(
        &mut self,
        index: usize,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
    ) -> Size {
        self.children[index].measure(ctx, constraints)
    }

    pub fn intrinsic_size_child(
        &mut self,
        index: usize,
        ctx: &mut MeasureCtx,
        axis: Axis,
        available_cross: f32,
    ) -> IntrinsicSize {
        self.children[index].intrinsic_size(ctx, axis, available_cross)
    }

    pub fn arrange_child(&mut self, index: usize, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.children[index].arrange(ctx, bounds);
    }

    /// Transform one child's paint, input and semantics together.
    pub fn arrange_child_transformed(
        &mut self,
        index: usize,
        ctx: &mut ArrangeCtx,
        bounds: Rect,
        transform: Transform,
    ) {
        self.children[index].arrange_transformed(ctx, bounds, transform);
    }

    /// Match a child's interaction geometry to a separately drawn effect.
    pub fn arrange_child_mapped(
        &mut self,
        index: usize,
        ctx: &mut ArrangeCtx,
        bounds: Rect,
        map: impl Into<CoordinateMap>,
    ) {
        self.children[index].arrange_mapped(ctx, bounds, map);
    }

    pub fn paint(&self, ctx: &mut PaintCtx) {
        for child in &self.children {
            child.paint(ctx);
        }
    }

    pub fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut children = self.children.as_slice();
        // For a flat list, replay names in order without repeatedly moving
        // cache entries to the front of the LRU or cloning their handles.
        if children.len() >= 16
            && ctx.presentation_transform.is_identity()
            && let Some(cache) = &ctx.output_cache
            && children.iter().all(|child| {
                !child.is_inert()
                    && child.presentation_transform().is_identity()
                    && child.widget.semantics_reuse() == SemanticsReuse::WidgetBounds
            })
        {
            let copied = cache.replay_names(children, |id, bounds, role, name| {
                ctx.nodes.push_named(id, bounds, role, name, &[]);
            });
            crate::layout_work::record(|work| work.semantics_cache_hits += copied as u64);
            children = &children[copied..];
        }
        for child in children {
            child.semantics(ctx);
        }
    }

    pub fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for child in &self.children {
            visitor.visit(child);
        }
    }

    pub fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for child in &mut self.children {
            visitor.visit(child);
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyedReconcile {
    pub inserted: usize,
    pub removed: usize,
    pub moved: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub duplicate_keys: usize,
}

struct KeyedChild<K, T> {
    key: K,
    value: Signal<T>,
    child: WidgetPod,
}

/// Layout-neutral retained child collection reconciled by stable application
/// keys.
///
/// Existing [`WidgetPod`] instances are moved rather than recreated. Each
/// child also receives a per-item [`Signal`] so changing item data can update
/// the retained widget without replacing it.
pub struct KeyedChildren<K, T> {
    entries: Vec<KeyedChild<K, T>>,
}

impl<K, T> KeyedChildren<K, T> {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &Signal<T>, &WidgetPod)> {
        self.entries
            .iter()
            .map(|entry| (&entry.key, &entry.value, &entry.child))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &Signal<T>, &mut WidgetPod)> {
        self.entries
            .iter_mut()
            .map(|entry| (&entry.key, &entry.value, &mut entry.child))
    }

    pub fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for entry in &self.entries {
            visitor.visit(&entry.child);
        }
    }

    pub fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for entry in &mut self.entries {
            visitor.visit(&mut entry.child);
        }
    }
}

impl<K, T> KeyedChildren<K, T>
where
    K: Clone + Eq + Hash,
    T: Clone + PartialEq + 'static,
{
    pub fn reconcile<I, KF, B, W>(
        &mut self,
        items: I,
        mut key_for: KF,
        mut build: B,
    ) -> KeyedReconcile
    where
        I: IntoIterator<Item = T>,
        KF: FnMut(&T) -> K,
        B: FnMut(&K, Signal<T>) -> W,
        W: Widget + 'static,
    {
        let previous_len = self.entries.len();
        let mut previous = std::mem::take(&mut self.entries)
            .into_iter()
            .enumerate()
            .map(|(index, entry)| (entry.key.clone(), (index, entry)))
            .collect::<HashMap<_, _>>();
        let mut seen = HashSet::new();
        let mut next = Vec::new();
        let mut report = KeyedReconcile::default();

        for item in items {
            let key = key_for(&item);
            if !seen.insert(key.clone()) {
                report.duplicate_keys += 1;
                continue;
            }

            let next_index = next.len();
            if let Some((previous_index, entry)) = previous.remove(&key) {
                if previous_index != next_index {
                    report.moved += 1;
                }
                if entry.value.set(item) {
                    report.updated += 1;
                } else {
                    report.unchanged += 1;
                }
                next.push(entry);
            } else {
                let value = Signal::named("Keyed item", item);
                let child = WidgetPod::new(build(&key, value.clone()));
                next.push(KeyedChild { key, value, child });
                report.inserted += 1;
            }
        }

        report.removed = previous.len();
        debug_assert_eq!(previous_len + report.inserted, next.len() + report.removed);
        self.entries = next;
        report
    }
}

impl<K, T> Default for KeyedChildren<K, T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Standard retained-widget adapter used by the SUI runtime.
///
/// `WidgetPod` gives a `Widget` stable identity, cached layout state, event
/// routing participation, and scene/semantics cooperation. It is the default
/// local retained model, but a widget's own internals may still use custom
/// state, virtualization, worker threads, or remote systems before rejoining
/// SUI through widget contexts and scene output.
pub struct WidgetPod {
    id: WidgetId,
    layout_state: LayoutState,
    // A transformed coordinate space is distinct even at identity. Keep
    // the pointer-aligned space outside the scalar layout state.
    parent_space: ParentSpace,
    probe_cache: Option<Box<ProbeCache>>,
    query_context: Option<crate::measure_cache::QueryContext>,
    last_probe_invalidation: u64,
    force_paint_boundary: bool,
    // A later layer-only repaint starts below its enclosing paint scope.
    full_layer_paint: Cell<bool>,
    // Remains valid on a cache hit. The next graph pass gathers these
    // dependencies for each independently translatable paint boundary.
    painted_on_pixel_grid: Cell<bool>,
    inert: bool,
    observed_phases: Cell<u8>,
    /// What this widget sees of the values provided above it and by itself,
    /// as of its last measure. Every context made for the widget carries it.
    inherited: Option<Rc<InheritedScope>>,
    widget: OwnedWidget,
}

// Keep the widget last in the pod's drop order, including for arbitrary
// user destructors. The zero-sized replacement requires no allocation.
struct OwnedWidget(Box<dyn Widget>);

impl std::ops::Deref for OwnedWidget {
    type Target = dyn Widget;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl std::ops::DerefMut for OwnedWidget {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.0
    }
}

impl Drop for OwnedWidget {
    fn drop(&mut self) {
        struct Empty;
        impl Widget for Empty {}
        std::mem::replace(&mut self.0, Box::new(Empty)).__sui_release();
    }
}

impl Drop for WidgetPod {
    fn drop(&mut self) {
        crate::layout_work::record(|work| work.dropped += 1);
        crate::reactive::clear_widget(self.id);
        if let Some(cache) = self.probe_cache.take() {
            let _ = SPARE_PROBES.try_with(|spares| {
                let mut spares = spares.borrow_mut();
                if spares.len() < 4096 {
                    spares.push(cache);
                }
            });
        }
    }
}

// Rebuilt subtrees discard thousands of these small, fixed-size allocations
// together. Keep at most 640 KiB on the UI thread and no widget references.
thread_local! {
    #[allow(clippy::vec_box)]
    static SPARE_PROBES: std::cell::RefCell<Vec<Box<ProbeCache>>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn acquire_probe_cache() -> Box<ProbeCache> {
    if let Some(mut cache) = SPARE_PROBES.with(|spares| spares.borrow_mut().pop()) {
        *cache = ProbeCache::default();
        cache
    } else {
        Box::default()
    }
}

// Four recent natural constraints plus one cross extent per intrinsic axis.
// Allocate only for widgets actually queried by a multi-pass layout.
#[derive(Default)]
struct ProbeCache {
    revision: u64,
    // A window hit occupies the first slot but already has a shared copy.
    latest_shared: bool,
    measurements: [Option<(Constraints, Option<Axis>, Size)>; 4],
    intrinsics: [Option<(f32, IntrinsicSize)>; 2],
}

/// All flat descendants in a scrolling subtree can share the same
/// displacement from the arrangement that established their geometry.
#[derive(Debug)]
struct ScrollOrigin {
    owner: WidgetId,
    delta: Cell<Vector>,
    has_transform: Cell<bool>,
}

#[derive(Debug)]
enum ParentSpace {
    Flat,
    Transformed(Transform),
    Mapped(CoordinateMap),
    Scrolled(Rc<ScrollOrigin>),
}

#[derive(Debug)]
struct LayoutState {
    measured_size: Size,
    arranged_bounds: Rect,
    presentation_transform: Transform,
    last_constraints: Constraints,
    measure_valid: bool,
    arrange_valid: bool,
    // Includes descendants, so moving an ancestor cannot bypass the path
    // to a child that needs fresh global coordinates.
    position_dependent: bool,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            measured_size: Size::ZERO,
            arranged_bounds: Rect::ZERO,
            presentation_transform: Transform::IDENTITY,
            last_constraints: Constraints::default(),
            measure_valid: false,
            arrange_valid: false,
            position_dependent: false,
        }
    }
}

impl WidgetPod {
    pub fn new<W>(widget: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new_boxed(widget.__sui_box())
    }

    /// Retain a type-erased widget without inserting an additional adapter
    /// into the logical widget tree.
    ///
    /// Dynamic widget registries use this when the concrete widget type is
    /// selected from application data at runtime.
    pub fn new_boxed(widget: Box<dyn Widget>) -> Self {
        crate::layout_work::record(|work| work.constructed += 1);
        Self {
            id: WidgetId::new(NEXT_WIDGET_ID.fetch_add(1, Ordering::Relaxed)),
            layout_state: LayoutState::default(),
            parent_space: ParentSpace::Flat,
            probe_cache: None,
            query_context: None,
            last_probe_invalidation: 0,
            force_paint_boundary: false,
            full_layer_paint: Cell::new(false),
            painted_on_pixel_grid: Cell::new(false),
            inert: false,
            observed_phases: Cell::new(0),
            inherited: None,
            widget: OwnedWidget(widget),
        }
    }

    /// Takes up the scope of inherited values this widget stands in: the
    /// values `above` it, with its own over them. Returns whether that is a
    /// different scope from the one the widget had, as when the widget was
    /// moved under another provider. What was measured under the old scope
    /// no longer holds then.
    fn adopt_inherited(&mut self, above: Option<&Rc<InheritedScope>>) -> bool {
        let scope = InheritedScope::resolve(self.inherited.as_ref(), above, self.widget.provides());
        if inherited::same_scope(self.inherited.as_ref(), scope.as_ref()) {
            return false;
        }
        self.inherited = scope;
        self.layout_state.measure_valid = false;
        self.layout_state.arrange_valid = false;
        // Sizes probed under the old scope are not this widget's any more,
        // here or in the window's shared cache.
        if let Some(cache) = &mut self.probe_cache {
            let revision = cache.revision.wrapping_add(1);
            **cache = ProbeCache {
                revision,
                ..Default::default()
            };
        }
        true
    }

    pub const fn id(&self) -> WidgetId {
        self.id
    }

    /// Whether this subtree is inert: still painted, but out of hit testing,
    /// focus, and semantics. Containers make content inert while it animates
    /// out, so it looks gone to everything but the eye.
    pub const fn is_inert(&self) -> bool {
        self.inert
    }

    /// Make this subtree inert or live again (see [`WidgetPod::is_inert`]).
    /// Focus and pointer capture inside an inert subtree are released when
    /// the runtime next refreshes its widget graph, after the current layout
    /// pass.
    pub fn set_inert(&mut self, inert: bool) {
        self.inert = inert;
    }

    pub fn debug_name(&self) -> &'static str {
        self.widget.debug_name()
    }

    pub fn diagnostics_snapshot(&self) -> WidgetDiagnosticsSnapshot {
        let mut ctx = WidgetDiagnosticsCtx::default();
        self.widget.diagnostics(&mut ctx);
        WidgetDiagnosticsSnapshot {
            widget_id: self.id,
            widget_name: self.widget.debug_name(),
            entries: ctx.into_entries(),
        }
    }

    pub fn collect_diagnostics(&self, output: &mut Vec<WidgetDiagnosticsSnapshot>) {
        let snapshot = self.diagnostics_snapshot();
        if !snapshot.entries.is_empty() {
            output.push(snapshot);
        }
        let mut visitor = CollectDiagnosticsVisitor { output };
        self.visit_children(&mut visitor);
    }

    /// Current bounds in the parent's drawing coordinates. A scroll may
    /// have moved the entire subtree since the last arrangement.
    pub fn bounds(&self) -> Rect {
        match &self.parent_space {
            ParentSpace::Scrolled(origin) => self
                .layout_state
                .arranged_bounds
                .translate(origin.delta.get()),
            _ => self.layout_state.arranged_bounds,
        }
    }

    fn store_bounds(&mut self, bounds: Rect) {
        self.layout_state.arranged_bounds = match &self.parent_space {
            ParentSpace::Scrolled(origin) => bounds.translate(Vector::ZERO - origin.delta.get()),
            _ => bounds,
        };
    }

    pub const fn measured_size(&self) -> Size {
        self.layout_state.measured_size
    }

    pub const fn presentation_transform(&self) -> Transform {
        self.layout_state.presentation_transform
    }

    /// The widget's explicit input shape in its arranged coordinates.
    /// A container with its own picking logic can use this to respect
    /// holes in a child's target when an unhandled event bubbles up.
    /// This queries the widget hook, without visiting descendants or
    /// applying ancestor masks, transforms or pointer capture.
    pub fn hit_test_region(&self) -> Option<HitRegion> {
        self.widget.hit_test_region(self.bounds())
    }

    pub fn set_bounds(&mut self, bounds: Rect) {
        let delta = bounds.origin - self.bounds().origin;
        crate::layout_work::record(|work| work.translations += u64::from(delta != Vector::ZERO));
        self.store_bounds(bounds);
        self.layout_state.measured_size = bounds.size;
        self.layout_state.arrange_valid = true;
        self.translate_descendants(delta);
    }

    /// Whether this widget opts into height-clamped size probes.
    /// See [`Widget::clamps_probe_height`].
    pub fn clamps_probe_height(&self) -> bool {
        self.widget.clamps_probe_height()
    }

    /// Query a size without requiring the widget's retained layout to match it.
    ///
    /// Keep four recent results locally, backed by the window's bounded query
    /// cache. Widget revisions and layout contexts invalidate both tiers.
    /// Call `measure` with the final constraints before arrangement: a probe hit
    /// does not restore child layouts, text handles, or other committed state.
    /// Final `measure` calls in dirty/forced subtrees still always execute.
    pub fn probe_measure(&mut self, parent_ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.probe_measure_query(parent_ctx, constraints, None)
    }

    /// Size-only query for one axis; shares the exact-key, invalidation and
    /// bounded eviction rules of `probe_measure`. Widgets opting into
    /// natural-height probes share a full size across axes.
    pub fn probe_measure_axis(
        &mut self,
        parent_ctx: &mut MeasureCtx,
        constraints: Constraints,
        axis: Axis,
    ) -> f32 {
        let size = self.probe_measure_query(parent_ctx, constraints, Some(axis));
        match axis {
            Axis::Horizontal => size.width,
            Axis::Vertical => size.height,
        }
    }

    fn probe_measure_query(
        &mut self,
        parent_ctx: &mut MeasureCtx,
        constraints: Constraints,
        axis: Option<Axis>,
    ) -> Size {
        crate::layout_work::record(|work| work.probe_requests += 1);
        // A height-clamped widget needs one natural size per width. Flex
        // asks for an axis, then the full size at its allocated height.
        // Share that scalar result without skipping the committed measure.
        if self.widget.prefers_natural_height_probe() {
            let natural = Constraints::new(
                Size::new(constraints.min.width, 0.0),
                Size::new(constraints.max.width, f32::INFINITY),
            );
            return constraints.clamp(self.cached_probe(parent_ctx, natural, None));
        }
        self.cached_probe(parent_ctx, constraints, axis)
    }

    fn cached_probe(
        &mut self,
        parent_ctx: &mut MeasureCtx,
        constraints: Constraints,
        axis: Option<Axis>,
    ) -> Size {
        let must_remeasure = self.invalidate_probes(parent_ctx);
        let scope_changed = self.adopt_inherited(parent_ctx.inherited.as_ref());
        if let Some(size) = self.probe_cache.as_ref().and_then(|cache| {
            cache
                .measurements
                .iter()
                .flatten()
                .find(|(key, kind, _)| *key == constraints && *kind == axis)
                .map(|(_, _, size)| *size)
        }) {
            crate::layout_work::record(|work| work.probe_cache_hits += 1);
            return size;
        }
        if axis.is_none()
            && let Some((prior, None, size)) = self
                .probe_cache
                .as_ref()
                .and_then(|cache| cache.measurements[0])
            && prior.max.height == f32::INFINITY
            && prior.min.height == 0.0
            && prior.max.width == constraints.max.width
            && prior.min.width == constraints.min.width
            && self.clamps_probe_height()
        {
            crate::layout_work::record(|work| work.probe_cache_hits += 1);
            return constraints.clamp(size);
        }
        let cache = self.probe_cache.get_or_insert_with(acquire_probe_cache);
        let revision = cache.revision;
        let shared = parent_ctx
            .query_cache
            .as_ref()
            .filter(|_| parent_ctx.scope.reusable_queries && cache.measurements[3].is_some());
        let key = shared
            .and_then(|_| crate::measure_cache::QueryKey::new(self.id, revision, constraints))
            .map(|key| key.with_axis(axis));
        let cached = shared
            .zip(parent_ctx.query_context)
            .zip(key.as_ref())
            .and_then(|((shared, context), key)| shared.borrow_mut().get(context, key));
        let size = if let Some(size) = cached {
            crate::layout_work::record(|work| {
                work.probe_cache_hits += 1;
                work.shared_probe_cache_hits += 1;
            });
            size
        } else {
            self.measure_impl(
                parent_ctx,
                constraints,
                true,
                axis,
                must_remeasure,
                scope_changed,
            )
        };
        let cache = self.probe_cache.get_or_insert_with(acquire_probe_cache);
        // Spill only a displaced answer to the window. Cycling through
        // more widths than fit locally would cause every probe to go to
        // the window if every hit rotated the array. A window hit replaces
        // only the first slot, keeping the last natural size available for
        // a following intrinsic query.
        if !cache.latest_shared {
            let victim = if cached.is_some() {
                0
            } else {
                cache.measurements.len() - 1
            };
            if let Some((prior, kind, value)) = cache.measurements[victim]
                && let Some(shared) = parent_ctx
                    .query_cache
                    .as_ref()
                    .filter(|_| parent_ctx.scope.reusable_queries)
                && let Some(context) = parent_ctx.query_context
                && let Some(old) = crate::measure_cache::QueryKey::new(self.id, revision, prior)
            {
                shared.borrow_mut().put(context, old.with_axis(kind), value);
            }
            if cached.is_none() {
                cache.measurements.rotate_right(1);
            }
        }
        cache.latest_shared = cached.is_some();
        cache.measurements[0] = Some((constraints, axis, size));
        size
    }

    fn invalidate_probes(&mut self, ctx: &MeasureCtx) -> bool {
        let context = ctx.query_context;
        let context_changed = self.query_context != context;
        self.query_context = context;
        let dirty = context_changed || ctx.child_force() || ctx.scope().must_remeasure(self.id);
        if context_changed {
            self.layout_state.measure_valid = false;
            self.layout_state.arrange_valid = false;
        }
        if dirty
            && (context_changed
                || !ctx.scope().reusable_queries
                || self.last_probe_invalidation != ctx.scope().generation)
        {
            if let Some(cache) = &mut self.probe_cache {
                let revision = cache.revision.wrapping_add(1);
                **cache = ProbeCache {
                    revision,
                    ..Default::default()
                };
            }
            // A reused external context disables scalar caching, but its final
            // measure must not erase dependencies read by earlier probes.
            if context_changed || self.last_probe_invalidation != ctx.scope().generation {
                crate::reactive::clear_probe_observations(self.id, &self.observed_phases);
            }
            self.last_probe_invalidation = ctx.scope().generation;
        }
        dirty
    }

    pub fn measure(&mut self, parent_ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let must_remeasure = self.invalidate_probes(parent_ctx);
        let scope_changed = self.adopt_inherited(parent_ctx.inherited.as_ref());
        self.measure_impl(
            parent_ctx,
            constraints,
            false,
            None,
            must_remeasure,
            scope_changed,
        )
    }

    // Both paths have already invalidated the cache and adopted the current
    // inherited scope. In particular, don't do that twice on a probe miss.
    fn measure_impl(
        &mut self,
        parent_ctx: &mut MeasureCtx,
        constraints: Constraints,
        size_only: bool,
        axis: Option<Axis>,
        must_remeasure: bool,
        scope_changed: bool,
    ) -> Size {
        let probing = size_only || parent_ctx.probing;
        crate::layout_work::record(|work| work.measure_requests += 1);
        // Incremental-layout fast path. Cache invalidation is driven entirely by
        // the measure recursion (never a separate tree walk), so it cannot diverge
        // from how parents actually reach their children:
        //
        // - `force` is true when this pod sits inside a subtree rooted at a widget
        //   that changed this frame; such a pod always re-measures (which also
        //   preserves any side effects of measuring more than once per pass).
        // - otherwise a pod whose own id is listed dirty re-measures, while a clean
        //   pod measured before under identical constraints returns its cached size
        //   without recursing.
        // The window starts layout with a context bearing the root's own ID.
        // Its local invalidation must not also count as a forced ancestor.
        let force = if parent_ctx.widget_id == self.id {
            parent_ctx.force
        } else {
            parent_ctx.child_force()
        };
        if !probing
            && !must_remeasure
            && self.layout_state.measure_valid
            && self.layout_state.last_constraints == constraints
        {
            crate::layout_work::record(|work| work.measure_cache_hits += 1);
            return self.layout_state.measured_size;
        }
        crate::layout_work::record(|work| {
            work.measure_executions += 1;
            work.size_measure_executions += u64::from(size_only);
            work.forced_measures += u64::from(must_remeasure);
            work.constraint_changes += u64::from(
                self.layout_state.measure_valid
                    && self.layout_state.last_constraints != constraints,
            );
            work.first_measures += u64::from(!self.layout_state.measure_valid);
        });

        let mut child_ctx = parent_ctx.child(self.id, self.bounds(), force);
        child_ctx.probing = probing;
        child_ctx.set_inherited(self.inherited.clone());
        if scope_changed {
            child_ctx.request_paint();
            child_ctx.request_semantics();
        }
        let started = start_widget_timing();
        let observations = ObservationScope::new(
            parent_ctx.window_id(),
            self.id,
            if probing {
                ObservationPhase::MeasureProbe
            } else {
                ObservationPhase::Measure
            },
            &self.observed_phases,
        );
        let size = if let Some(axis) = axis {
            let extent = self.widget.measure_axis(&mut child_ctx, constraints, axis);
            match axis {
                Axis::Horizontal => Size::new(extent, 0.0),
                Axis::Vertical => Size::new(0.0, extent),
            }
        } else if size_only {
            self.widget.measure_size(&mut child_ctx, constraints)
        } else {
            self.widget.measure(&mut child_ctx, constraints)
        };
        drop(observations);
        record_widget_timing(
            self.id,
            self.widget.debug_name(),
            WidgetTimingPhase::Measure,
            started,
        );
        // An axis query has no complete size to publish as committed geometry.
        if axis.is_none() {
            self.layout_state.measured_size = size;
            self.layout_state.last_constraints = constraints;
        }
        self.layout_state.measure_valid = !size_only;
        // Keep measurement probes separate from the last arranged geometry.
        // Parents can measure a clean sibling more than once before giving it
        // the same final bounds; those probes must not invalidate its paint or
        // arrangement cache. Explicitly invalidated subtrees still arrange even
        // if their outer bounds are unchanged (their internal layout may differ).
        if must_remeasure {
            self.layout_state.arrange_valid = false;
        }
        parent_ctx.extend_invalidations(child_ctx.take_invalidations());
        parent_ctx.extend_wake_requests(child_ctx.take_wake_requests());
        size
    }

    pub fn intrinsic_size(
        &mut self,
        parent_ctx: &mut MeasureCtx,
        axis: Axis,
        available_cross: f32,
    ) -> IntrinsicSize {
        crate::layout_work::record(|work| match axis {
            Axis::Horizontal => work.intrinsic_horizontal += 1,
            Axis::Vertical => work.intrinsic_vertical += 1,
        });
        self.invalidate_probes(parent_ctx);
        self.adopt_inherited(parent_ctx.inherited.as_ref());
        let axis_index = match axis {
            Axis::Horizontal => 0,
            Axis::Vertical => 1,
        };
        let cross = available_cross;
        if let Some((key, size)) = self
            .probe_cache
            .as_ref()
            .and_then(|cache| cache.intrinsics[axis_index])
            && key == cross
        {
            crate::layout_work::record(|work| work.intrinsic_cache_hits += 1);
            return size;
        }
        // A grid asks for the natural size immediately before the minimum
        // width. An eligible row can answer both from the same full probe.
        if axis == Axis::Horizontal
            && let Some(cache) = &mut self.probe_cache
            && let Some((constraints, None, natural)) = cache.measurements[0]
            && constraints == Constraints::UNBOUNDED
            && cross == natural.height
            && self.widget.intrinsic_width_is_natural()
        {
            let width = IntrinsicSize::fixed(natural.width);
            cache.intrinsics[axis_index] = Some((cross, width));
            crate::layout_work::record(|work| work.intrinsic_cache_hits += 1);
            return width;
        }
        crate::layout_work::record(|work| work.intrinsic_executions += 1);
        let force = parent_ctx.child_force();
        let mut child_ctx = parent_ctx.child(self.id, self.bounds(), force);
        child_ctx.probing = true;
        child_ctx.set_inherited(self.inherited.clone());
        // The default intrinsic implementation invokes Widget::measure directly.
        // Its scalar result does not describe the retained final measurement.
        self.layout_state.measure_valid = false;
        let started = start_widget_timing();
        let phase = match axis {
            Axis::Horizontal => ObservationPhase::IntrinsicHorizontal,
            Axis::Vertical => ObservationPhase::IntrinsicVertical,
        };
        let observations = ObservationScope::new(
            parent_ctx.window_id(),
            self.id,
            phase,
            &self.observed_phases,
        );
        let intrinsic = self.widget.intrinsic_size(&mut child_ctx, axis, cross);
        drop(observations);
        record_widget_timing(
            self.id,
            self.widget.debug_name(),
            WidgetTimingPhase::Measure,
            started,
        );
        parent_ctx.extend_invalidations(child_ctx.take_invalidations());
        parent_ctx.extend_wake_requests(child_ctx.take_wake_requests());
        let intrinsic = IntrinsicSize::new(intrinsic.minimum, intrinsic.natural);
        self.probe_cache
            .get_or_insert_with(acquire_probe_cache)
            .intrinsics[axis_index] = Some((cross, intrinsic));
        intrinsic
    }

    /// How far below its top edge the widget's first baseline lies when it
    /// is arranged at `size`, for the layout its last `measure` committed:
    /// see [`Widget::first_baseline`]. Call it after measuring the child,
    /// usually with [`Self::measured_size`]. A value that is not finite
    /// counts as none.
    pub fn first_baseline(&self, parent_ctx: &MeasureCtx, size: Size) -> Option<f32> {
        let mut ctx = parent_ctx.child(self.id, self.bounds(), parent_ctx.child_force());
        // The widget reads the values it inherits, its own among them, as
        // it does when it is measured.
        ctx.set_inherited(self.inherited.clone());
        self.widget
            .first_baseline(&ctx, size)
            .filter(|baseline| baseline.is_finite())
    }

    pub fn arrange(&mut self, parent_ctx: &mut ArrangeCtx, bounds: Rect) {
        self.arrange_with_transform(parent_ctx, bounds, None, parent_ctx.scroll_origin.clone());
    }

    /// Arrange content whose only response to a changed origin is to move
    /// its children together. Pure scrolls update one shared displacement.
    /// Descendants must be arranged through their pods. Position-dependent
    /// widgets, size changes, explicit rearrangements and transforms keep
    /// the full path.
    pub fn arrange_scroll_content(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if ctx.scroll_origin.is_some() || !ctx.presentation_transform().is_identity() {
            self.arrange(ctx, bounds);
            return;
        }
        let origin = match &self.parent_space {
            ParentSpace::Scrolled(origin) if origin.owner == self.id => {
                if !origin.has_transform.get()
                    && !self.layout_state.position_dependent
                    && self.layout_state.arrange_valid
                    && self.layout_state.arranged_bounds.size == bounds.size
                    && !ctx.scope().must_rearrange(self.id)
                {
                    let delta = bounds.origin - self.layout_state.arranged_bounds.origin;
                    crate::layout_work::record(|work| {
                        work.arrange_requests += 1;
                        work.arrange_cache_hits += 1;
                        work.translations += u64::from(delta != origin.delta.get());
                    });
                    origin.delta.set(delta);
                    return;
                }
                Rc::clone(origin)
            }
            _ => Rc::new(ScrollOrigin {
                owner: self.id,
                delta: Cell::new(Vector::ZERO),
                has_transform: Cell::new(false),
            }),
        };
        self.arrange_with_transform(ctx, bounds, None, Some(origin));
    }

    /// Arrange this widget in parent coordinates and apply an affine transform
    /// to its complete retained subtree for paint, input, and semantics.
    pub fn arrange_transformed(
        &mut self,
        parent_ctx: &mut ArrangeCtx,
        bounds: Rect,
        transform: Transform,
    ) {
        if let Some(origin) = &parent_ctx.scroll_origin {
            // A transform has its own axes. Keep propagating translations
            // explicitly when the subtree mixes coordinate spaces.
            origin.has_transform.set(true);
        }
        self.arrange_with_transform(parent_ctx, bounds, Some(transform), None);
    }

    /// Arrange a child whose parent already moves its pixels, for example
    /// by sampling a child texture in a shader. The map affects input,
    /// cursors, accessibility and IME geometry without moving pixels again.
    /// Use `arrange_transformed` to move both pixels and input with one matrix.
    pub fn arrange_mapped(
        &mut self,
        ctx: &mut ArrangeCtx,
        bounds: Rect,
        map: impl Into<CoordinateMap>,
    ) {
        if let Some(origin) = &ctx.scroll_origin {
            origin.has_transform.set(true);
        }
        self.arrange_with_transform(ctx, bounds, None, None);
        self.parent_space = ParentSpace::Mapped(map.into());
    }

    #[inline]
    pub(crate) fn coordinate_map(&self) -> Option<&CoordinateMap> {
        if let ParentSpace::Mapped(map) = &self.parent_space {
            Some(map)
        } else {
            None
        }
    }

    fn arrange_with_transform(
        &mut self,
        parent_ctx: &mut ArrangeCtx,
        bounds: Rect,
        transform: Option<Transform>,
        scroll_origin: Option<Rc<ScrollOrigin>>,
    ) {
        crate::layout_work::record(|work| work.arrange_requests += 1);
        let parent_transform = parent_ctx.presentation_transform();
        let presentation_transform =
            transform.map_or(parent_transform, |t| t.then(parent_transform));
        let previous = self.bounds();
        let same_origin = match (&self.parent_space, &scroll_origin) {
            (ParentSpace::Scrolled(old), Some(new)) => Rc::ptr_eq(old, new),
            (ParentSpace::Scrolled(_), None) | (_, Some(_)) => false,
            _ => true,
        };
        self.parent_space = match (&scroll_origin, transform) {
            (Some(origin), _) => ParentSpace::Scrolled(Rc::clone(origin)),
            (_, Some(transform)) => ParentSpace::Transformed(transform),
            _ => ParentSpace::Flat,
        };
        let delta = bounds.origin - previous.origin;
        if same_origin
            && self.layout_state.arrange_valid
            && !parent_ctx.scope().must_rearrange(self.id)
            && previous.size == bounds.size
            // Recompute fractional placements from the container's current
            // origin. Repeatedly adding rounded deltas can make retained
            // children differ from a freshly laid out tree.
            && (previous == bounds
                || (!self.layout_state.position_dependent
                    && delta.x.fract() == 0.0
                    && delta.y.fract() == 0.0
                    && scroll_origin.as_ref().is_none_or(|o| !o.has_transform.get())))
            && (!self.layout_state.position_dependent
                || self.layout_state.presentation_transform == presentation_transform)
        {
            if previous.origin != bounds.origin {
                self.store_bounds(bounds);
                self.translate_descendants(delta);
                crate::layout_work::record(|work| work.translations += 1);
            }
            if self.layout_state.presentation_transform != presentation_transform {
                self.layout_state.presentation_transform = presentation_transform;
                let mut visitor = ReprojectPresentationVisitor {
                    parent_transform: presentation_transform,
                };
                self.visit_children_mut(&mut visitor);
            }
            parent_ctx.position_dependent |= self.layout_state.position_dependent;
            crate::layout_work::record(|work| work.arrange_cache_hits += 1);
            return;
        }
        crate::layout_work::record(|work| work.arrange_executions += 1);
        let size_changed = previous.size != bounds.size;
        crate::layout_work::record(|work| work.translations += u64::from(delta != Vector::ZERO));
        self.store_bounds(bounds);
        self.layout_state.presentation_transform = presentation_transform;
        self.layout_state.arrange_valid = true;
        self.translate_descendants(delta);

        let mut child_ctx = ArrangeCtx::new_at_with_transform(
            parent_ctx.window_id(),
            self.id,
            parent_ctx.dpi(),
            parent_ctx.current_time(),
            self.layout_state.presentation_transform,
            Rc::clone(parent_ctx.scope_rc()),
        );
        child_ctx.scroll_origin = scroll_origin;
        child_ctx.inherited = self.inherited.clone();
        child_ctx.invalidations = parent_ctx.spare_invalidations.pop().unwrap_or_default();
        child_ctx.spare_invalidations = std::mem::take(&mut parent_ctx.spare_invalidations);
        // Event dispatch may eagerly arrange before render compares the graph.
        // Record damage only for a committed size change, never a measure probe.
        if size_changed {
            child_ctx.request_paint();
        }
        let started = start_widget_timing();
        let observations = ObservationScope::new(
            parent_ctx.window_id(),
            self.id,
            ObservationPhase::Arrange,
            &self.observed_phases,
        );
        self.widget.arrange(&mut child_ctx, bounds);
        drop(observations);
        self.layout_state.position_dependent =
            child_ctx.position_dependent || self.widget.depends_on_global_position();
        parent_ctx.position_dependent |= self.layout_state.position_dependent;
        record_widget_timing(
            self.id,
            self.widget.debug_name(),
            WidgetTimingPhase::Arrange,
            started,
        );
        parent_ctx.extend_wake_requests(child_ctx.take_wake_requests());
        parent_ctx.spare_invalidations = child_ctx.spare_invalidations;
        if child_ctx.invalidations.capacity() > 0 {
            parent_ctx
                .invalidations
                .append(&mut child_ctx.invalidations);
            parent_ctx.spare_invalidations.push(child_ctx.invalidations);
        }
    }

    pub fn paint(&self, parent_ctx: &mut PaintCtx) {
        self.paint_into(parent_ctx, true);
    }

    /// Query this subtree against a viewport obtained from
    /// [`PaintCtx::paint_viewport`]. Keep independently moving layers,
    /// transformed content and the focused widget on the normal path.
    pub fn can_skip_paint(&self, viewport: Rect, ctx: &PaintCtx) -> bool {
        !self.current_layer_options().emits_layer() && self.can_skip_flat_paint(viewport, ctx)
    }

    fn can_skip_flat_paint(&self, viewport: Rect, ctx: &PaintCtx) -> bool {
        let bounds = self.bounds();
        if !(bounds.max_y() < viewport.y()
            || bounds.y() > viewport.max_y()
            || bounds.max_x() < viewport.x()
            || bounds.x() > viewport.max_x())
            || !self.layout_state.measure_valid
            || !self.layout_state.arrange_valid
            || !self.layout_state.presentation_transform.is_identity()
            || matches!(
                self.parent_space,
                ParentSpace::Transformed(_) | ParentSpace::Mapped(_)
            )
            || ctx.focused_widget_id() == Some(self.id)
            || self.widget.paint_when_offscreen()
            || !self.widget.can_skip_paint(bounds, viewport, ctx)
        {
            return false;
        }
        // A container's layout box need not enclose its children. Check
        // them even when the container itself draws nothing.
        struct Check<'a> {
            viewport: Rect,
            ctx: &'a PaintCtx,
            hidden: bool,
        }
        impl WidgetPodVisitor for Check<'_> {
            fn visit(&mut self, child: &WidgetPod) {
                self.hidden = self.hidden && child.can_skip_paint(self.viewport, self.ctx);
            }
        }
        let mut check = Check {
            viewport,
            ctx,
            hidden: true,
        };
        self.visit_children(&mut check);
        check.hidden
    }

    fn paint_into(&self, parent_ctx: &mut PaintCtx, emit_layer: bool) {
        let presentation_transform = self.layout_state.presentation_transform;
        let relative_transform =
            relative_transform(presentation_transform, parent_ctx.presentation_transform());
        // A layer below an arranged transform is still owned by its
        // enclosing paint boundary. Keep its presentation *inside* that
        // transform so translation and scale operate in child coordinates.
        let has_layer = emit_layer && self.requested_layer_options().emits_layer();
        let inner_layer = has_layer && !presentation_transform.is_identity();
        let layered = has_layer && !inner_layer;
        if layered {
            self.full_layer_paint.set(!parent_ctx.viewport_paint);
        }
        let clip = if !has_layer && relative_transform.is_identity() {
            parent_ctx.active_clip()
        } else {
            None
        };
        let viewport = clip.map(|rect| {
            let fringe = parent_ctx.resources.fringe;
            rect.inflate(fringe, fringe)
        });
        if emit_layer
            && let Some(viewport) = viewport
            && self.can_skip_flat_paint(viewport, parent_ctx)
        {
            // A partial fragment must never be translated into a different
            // viewport. Keep complete siblings independently reusable.
            parent_ctx.mark_viewport_used();
            return;
        }
        let child_cache = parent_ctx
            .output_cache
            .as_ref()
            .filter(|_| self.widget.supports_output_reuse());
        // A required callback prevents reuse of its own fragment and its
        // ancestors, but ordinary children still make their own decisions.
        let output_cache = child_cache.filter(|_| !self.widget.paint_when_offscreen());
        if parent_ctx.output_cache.is_some() && output_cache.is_none() {
            parent_ctx.output_reusable = false;
        }
        let key = crate::output_cache::GeometryKey {
            bounds: self.bounds(),
            transform: presentation_transform,
        };
        let cached = output_cache
            .and_then(|cache| cache.paint(self.id, key, &parent_ctx.resources.text_system))
            .filter(|(hit, delta)| viewport.is_none_or(|v| hit.children_intersect(v, *delta)));
        let cached = match cached {
            Some((hit, delta)) if relative_transform.is_identity() && !has_layer => {
                crate::layout_work::record(|work| work.paint_cache_hits += 1);
                match hit {
                    crate::output_cache::CachedPaint::Scene(fragment) => {
                        parent_ctx.record_widget_paint_bounds(
                            self.id,
                            fragment
                                .scene
                                .paint_bounds()
                                .map(|b| b.translate(delta))
                                .unwrap_or(self.bounds()),
                        );
                        parent_ctx.scene.append_translated(&fragment.scene, delta);
                        parent_ctx.append_moved_bounds(&fragment.bounds, delta);
                        parent_ctx
                            .extend_ime_composition_rect(fragment.ime.map(|b| b.translate(delta)));
                    }
                    crate::output_cache::CachedPaint::Text {
                        paint_bounds,
                        blocks,
                    } => {
                        parent_ctx
                            .record_widget_paint_bounds(self.id, paint_bounds.translate(delta));
                        for block in blocks {
                            parent_ctx.scene.extend(block.labels.iter().cloned().map(
                                |mut label| {
                                    label.origin += delta;
                                    SceneCommand::DrawShapedText(label)
                                },
                            ));
                            parent_ctx.append_moved_bounds(&block.bounds, delta);
                        }
                    }
                }
                return;
            }
            Some((crate::output_cache::CachedPaint::Scene(fragment), delta)) => {
                Some((fragment, delta))
            }
            _ => None,
        };
        let (mut scene, images, mut widget_paint_bounds, mut ime_composition_rect) =
            if let Some((fragment, delta)) = cached {
                crate::layout_work::record(|work| work.paint_cache_hits += 1);
                if delta == Vector::ZERO {
                    (
                        fragment.scene.clone(),
                        Vec::new(),
                        fragment.bounds.clone(),
                        fragment.ime,
                    )
                } else {
                    let (scene, bounds, ime) = fragment.moved(delta);
                    (scene, Vec::new(), bounds, ime)
                }
            } else {
                let mut child_ctx =
                    parent_ctx.child(self.id, self.bounds(), presentation_transform);
                if !emit_layer && self.full_layer_paint.get() {
                    child_ctx.viewport_paint = false;
                }
                child_ctx.inherited = self.inherited.clone();
                child_ctx.output_cache = child_cache.cloned();
                // A layer can be translated independently of the clip
                // containing it. Only flat children share that viewport.
                child_ctx.inherited_clip = clip;
                crate::layout_work::record(|work| work.paint_executions += 1);
                let started = start_widget_timing();
                let observations = ObservationScope::new(
                    parent_ctx.window_id(),
                    self.id,
                    ObservationPhase::Paint,
                    &self.observed_phases,
                );
                self.widget.paint(&mut child_ctx);
                self.painted_on_pixel_grid
                    .set(child_ctx.used_pixel_grid.get());
                if child_ctx.output_reusable && output_cache.is_some() {
                    child_ctx.output_reusable = observations.output_reusable();
                }
                drop(observations);
                record_widget_timing(
                    self.id,
                    self.widget.debug_name(),
                    WidgetTimingPhase::Paint,
                    started,
                );

                parent_ctx.output_reusable &= child_ctx.output_reusable;
                let can_reuse = child_ctx.output_reusable;
                let parts = child_ctx.into_parts();
                if can_reuse
                    && parts.1.is_empty()
                    && let Some(cache) = output_cache
                {
                    cache.put_paint(self.id, key, &parts.0, &parts.2, parts.3);
                }
                parts
            };
        // Keep the widget's own ink before layering. Its displayed bounds
        // are projected by the input graph, including its own layer.
        let source_ink = inner_layer.then(|| {
            relative_transform.transform_rect_bbox(scene.paint_bounds().unwrap_or(self.bounds()))
        });
        if inner_layer {
            let descriptor = self.build_layer_descriptor(&scene, parent_ctx.frame_time);
            scene = [SceneCommand::Layer(SceneLayer::from_descriptor(
                descriptor, scene,
            ))]
            .into_iter()
            .collect();
        }
        if !relative_transform.is_identity() {
            let mut transformed = Scene::new();
            transformed.push(SceneCommand::PushTransform {
                transform: relative_transform,
            });
            transformed.append(scene);
            transformed.push(SceneCommand::PopTransform);
            scene = transformed;
            for (_, bounds) in &mut widget_paint_bounds {
                *bounds = relative_transform.transform_rect_bbox(*bounds);
            }
            ime_composition_rect =
                ime_composition_rect.map(|bounds| relative_transform.transform_rect_bbox(bounds));
        }
        let paint_bounds = source_ink
            .or_else(|| scene.paint_bounds())
            .unwrap_or_else(|| relative_transform.transform_rect_bbox(self.bounds()));
        parent_ctx.record_widget_paint_bounds(self.id, paint_bounds);
        if layered {
            parent_ctx.push_layer(
                self.build_layer_descriptor(&scene, parent_ctx.frame_time),
                scene,
            );
            parent_ctx.extend_widget_paint_bounds(widget_paint_bounds);
        } else if let Some(scene) = parent_ctx.scene.append_recycling(scene) {
            parent_ctx
                .widget_paint_bounds
                .append(&mut widget_paint_bounds);
            parent_ctx.resources.spare.borrow_mut().push(PaintBuffers {
                scene,
                bounds: widget_paint_bounds,
            });
        } else {
            parent_ctx.extend_widget_paint_bounds(widget_paint_bounds);
        }
        parent_ctx.extend_images(images);
        parent_ctx.extend_ime_composition_rect(ime_composition_rect);
    }

    pub(crate) fn paint_layer_contents_for(
        &mut self,
        target: WidgetId,
        parent_ctx: &mut PaintCtx,
    ) -> bool {
        self.find_mut(target, &mut |pod| {
            pod.paint_into(parent_ctx, false);
        })
        .is_some()
    }

    pub(crate) fn layer_descriptor_for(
        &mut self,
        target: WidgetId,
        scene: &Scene,
        frame_time: f64,
    ) -> Option<SceneLayerDescriptor> {
        self.find_mut(target, &mut |pod| {
            pod.build_layer_descriptor(scene, frame_time)
        })
    }

    pub fn semantics(&self, parent_ctx: &mut SemanticsCtx) {
        if self.inert {
            return;
        }
        let presentation_transform = self.layout_state.presentation_transform;
        let relative_transform =
            relative_transform(presentation_transform, parent_ctx.presentation_transform());
        let reuse = if parent_ctx.output_cache.is_some() {
            self.widget.semantics_reuse()
        } else {
            SemanticsReuse::Never
        };
        let output_cache = if reuse == SemanticsReuse::Never {
            parent_ctx.output_reusable = false;
            None
        } else {
            parent_ctx.output_cache.as_ref()
        };
        let key = crate::output_cache::GeometryKey {
            bounds: self.bounds(),
            transform: presentation_transform,
        };
        if let Some((fragment, moved)) = output_cache.and_then(|cache| {
            cache.semantics_for(self.id, key, reuse == SemanticsReuse::WidgetBounds)
        }) {
            crate::layout_work::record(|work| work.semantics_cache_hits += 1);
            let start = parent_ctx.nodes.written;
            use crate::output_cache::SemanticFragment;
            match fragment {
                SemanticFragment::Named(role, name) => {
                    parent_ctx
                        .nodes
                        .push_named(self.id, key.bounds, role, &name, &[]);
                }
                SemanticFragment::Nodes(nodes) => {
                    parent_ctx.nodes.extend_from_slice(&nodes);
                    if moved {
                        // Use exact arranged bounds even on fractional scrolls.
                        parent_ctx.nodes.slots[start].bounds = key.bounds;
                    }
                }
            }
            if !relative_transform.is_identity() {
                for node in parent_ctx.nodes.suffix_mut(start) {
                    node.bounds = relative_transform.transform_rect_bbox(node.bounds);
                }
            }
            return;
        }
        // Append directly to the frame buffer. Only the suffix belongs to
        // this widget, including for caching and relative transforms.
        let start = parent_ctx.nodes.written;
        let mut child_ctx = SemanticsCtx {
            output_cache: output_cache.cloned(),
            output_reusable: true,
            window_id: parent_ctx.window_id,
            widget_id: self.id,
            root_widget_id: parent_ctx.root_widget_id,
            focused_widget_id: parent_ctx.focused_widget_id,
            bounds: key.bounds,
            presentation_transform,
            nodes: std::mem::take(&mut parent_ctx.nodes),
            start,
            inherited: self.inherited.clone(),
        };
        crate::layout_work::record(|work| work.semantics_executions += 1);
        let started = start_widget_timing();
        let observations = ObservationScope::new(
            parent_ctx.window_id(),
            self.id,
            ObservationPhase::Semantics,
            &self.observed_phases,
        );
        self.widget.semantics(&mut child_ctx);
        if child_ctx.output_reusable && child_ctx.output_cache.is_some() {
            child_ctx.output_reusable = observations.output_reusable();
        }
        drop(observations);
        record_widget_timing(
            self.id,
            self.widget.debug_name(),
            WidgetTimingPhase::Semantics,
            started,
        );
        parent_ctx.output_reusable &= child_ctx.output_reusable;
        if child_ctx.output_reusable
            && let Some(cache) = &child_ctx.output_cache
        {
            cache.put_semantics(
                self.id,
                key,
                child_ctx.nodes(),
                reuse == SemanticsReuse::WidgetBounds,
            );
        }
        if !relative_transform.is_identity() {
            for node in child_ctx.nodes.suffix_mut(start) {
                node.bounds = relative_transform.transform_rect_bbox(node.bounds);
            }
        }
        parent_ctx.nodes = child_ctx.nodes;
    }

    /// Return whether this retained widget is a focus target.
    ///
    /// Adaptive containers use this while selecting a restoration fallback for
    /// a subtree that has just become visible again.
    pub fn accepts_focus(&self) -> bool {
        self.widget.accepts_focus()
    }

    /// Visit this pod's direct children. Public so container widgets can walk
    /// their own subtree (e.g. to derive a focus-within visual by comparing
    /// descendant ids against the focused widget id — sui has no focus-within
    /// event, and any focus change repaints every window, so polling at paint
    /// time stays correct).
    pub fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.widget.visit_children(visitor);
    }

    pub(crate) fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.widget.visit_children_mut(visitor);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_event_for_path(
        &mut self,
        path: &[WidgetId],
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        phase: EventPhase,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        event: &Event,
        interaction: &Interaction,
    ) -> Option<EventDispatch> {
        self.find_mut_path(path, &mut |pod| {
            pod.dispatch_event(
                window_id,
                dpi_info,
                current_time,
                phase,
                focused_widget,
                services,
                command_sender,
                event,
                interaction,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_event_for(
        &mut self,
        target: WidgetId,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        phase: EventPhase,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        event: &Event,
        interaction: &Interaction,
    ) -> Option<EventDispatch> {
        self.find_mut(target, &mut |pod| {
            pod.dispatch_event(
                window_id,
                dpi_info,
                current_time,
                phase,
                focused_widget,
                services,
                command_sender,
                event,
                interaction,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_command_for_path(
        &mut self,
        path: &[WidgetId],
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        command: &Command<'_>,
    ) -> Option<EventDispatch> {
        self.find_mut_path(path, &mut |pod| {
            pod.dispatch_command(
                window_id,
                dpi_info,
                current_time,
                focused_widget,
                services,
                command_sender,
                command,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_command_for(
        &mut self,
        target: WidgetId,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        command: &Command<'_>,
    ) -> Option<EventDispatch> {
        self.find_mut(target, &mut |pod| {
            pod.dispatch_command(
                window_id,
                dpi_info,
                current_time,
                focused_widget,
                services,
                command_sender,
                command,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn notify_focus_change_for(
        &mut self,
        target: WidgetId,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        focused: bool,
    ) -> Option<EventDispatch> {
        self.find_mut(target, &mut |pod| {
            pod.focus_changed(
                window_id,
                dpi_info,
                current_time,
                focused_widget,
                services,
                command_sender,
                focused,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn notify_focus_change_for_path(
        &mut self,
        path: &[WidgetId],
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        focused: bool,
    ) -> Option<EventDispatch> {
        self.find_mut_path(path, &mut |pod| {
            pod.focus_changed(
                window_id,
                dpi_info,
                current_time,
                focused_widget,
                services,
                command_sender,
                focused,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn notify_focus_within_change_for_path(
        &mut self,
        path: &[WidgetId],
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        within: bool,
    ) -> Option<EventDispatch> {
        self.find_mut_path(path, &mut |pod| {
            pod.focus_within_changed(
                window_id,
                dpi_info,
                current_time,
                focused_widget,
                services,
                command_sender,
                within,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_event(
        &mut self,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        phase: EventPhase,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        event: &Event,
        interaction: &Interaction,
    ) -> EventDispatch {
        let projection = interaction.projection(self.id);
        let local_event = event_for_transform(
            event,
            self.layout_state
                .presentation_transform
                .inverse()
                .unwrap_or(Transform::IDENTITY),
            projection,
        );
        let mut ctx = EventCtx::new(
            window_id,
            self.id,
            self.bounds(),
            dpi_info,
            current_time,
            phase,
            focused_widget,
            services.clone(),
            command_sender.clone(),
        );
        ctx.inherited = self.inherited.clone();
        self.widget.event(&mut ctx, &local_event);
        let mut drag_requests = ctx.take_drag_requests();
        for request in &mut drag_requests {
            match request {
                DragRequest::Begin(request) => {
                    request.position = self
                        .layout_state
                        .presentation_transform
                        .transform_point(request.position);
                    request.position = projection
                        .output(request.position)
                        .unwrap_or(request.position);
                }
                DragRequest::RefreshTargets => {}
            }
        }
        EventDispatch {
            handled: ctx.is_handled(),
            invalidations: ctx.take_invalidations(),
            focus_request: ctx.take_focus_request(),
            wake_requests: ctx.take_wake_requests(),
            pointer_capture_requests: ctx.take_pointer_capture_requests(),
            cursor_requests: ctx.take_cursor_requests(),
            drag_requests,
            drop_acceptances: ctx.take_drop_acceptances(),
            posted_events: ctx.take_posted_events(),
            posted_commands: ctx.take_posted_commands(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_command(
        &mut self,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        command: &Command<'_>,
    ) -> EventDispatch {
        let mut ctx = EventCtx::new(
            window_id,
            self.id,
            self.bounds(),
            dpi_info,
            current_time,
            EventPhase::Target,
            focused_widget,
            services.clone(),
            command_sender.clone(),
        );
        ctx.inherited = self.inherited.clone();
        self.widget.command(&mut ctx, command);
        ctx.into_dispatch()
    }

    fn focus_changed(
        &mut self,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        focused: bool,
    ) -> EventDispatch {
        let mut ctx = EventCtx::new(
            window_id,
            self.id,
            self.bounds(),
            dpi_info,
            current_time,
            EventPhase::Target,
            focused_widget,
            services.clone(),
            command_sender.clone(),
        );
        ctx.inherited = self.inherited.clone();
        self.widget.focus_changed(&mut ctx, focused);
        EventDispatch {
            handled: ctx.is_handled(),
            invalidations: ctx.take_invalidations(),
            focus_request: ctx.take_focus_request(),
            wake_requests: ctx.take_wake_requests(),
            pointer_capture_requests: ctx.take_pointer_capture_requests(),
            cursor_requests: ctx.take_cursor_requests(),
            drag_requests: ctx.take_drag_requests(),
            drop_acceptances: ctx.take_drop_acceptances(),
            posted_events: ctx.take_posted_events(),
            posted_commands: ctx.take_posted_commands(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn focus_within_changed(
        &mut self,
        window_id: WindowId,
        dpi_info: DpiInfo,
        current_time: f64,
        focused_widget: Option<WidgetId>,
        services: &HostServices,
        command_sender: &CommandSender,
        within: bool,
    ) -> EventDispatch {
        let mut ctx = EventCtx::new(
            window_id,
            self.id,
            self.bounds(),
            dpi_info,
            current_time,
            EventPhase::Target,
            focused_widget,
            services.clone(),
            command_sender.clone(),
        );
        ctx.inherited = self.inherited.clone();
        self.widget.focus_within_changed(&mut ctx, within);
        EventDispatch {
            handled: ctx.is_handled(),
            invalidations: ctx.take_invalidations(),
            focus_request: ctx.take_focus_request(),
            wake_requests: ctx.take_wake_requests(),
            pointer_capture_requests: ctx.take_pointer_capture_requests(),
            cursor_requests: ctx.take_cursor_requests(),
            drag_requests: ctx.take_drag_requests(),
            drop_acceptances: ctx.take_drop_acceptances(),
            posted_events: ctx.take_posted_events(),
            posted_commands: ctx.take_posted_commands(),
        }
    }

    /// The cursor the widgets along `path` choose for `point`, a window
    /// position. A widget nearer the end of the path overrides those before
    /// it, and a floating surface discards what the widgets before it chose.
    pub(crate) fn cursor_for_path(
        &self,
        path: &[WidgetId],
        point: Point,
        interaction: &Interaction,
    ) -> Option<CursorIcon> {
        self.path_cursor(path, point, interaction)
            .and_then(|chosen| chosen.cursor)
    }

    fn path_cursor(
        &self,
        path: &[WidgetId],
        point: Point,
        interaction: &Interaction,
    ) -> Option<PathCursor> {
        let (&current, rest) = path.split_first()?;
        if current != self.id {
            return None;
        }

        let local = self
            .layout_state
            .presentation_transform
            .inverse()
            .unwrap_or(Transform::IDENTITY)
            .transform_point(interaction.projection(self.id).input(point)?);
        let bounds = self.bounds();
        if let Some(taken) = self.widget.capture_cursor_at(bounds, local) {
            return Some(PathCursor {
                cursor: Some(taken),
                settled: true,
            });
        }
        let own = self.widget.cursor_at(bounds, local);
        let floating = self.widget.stack_surface_options().is_some();
        let mut visitor = CursorPathVisitor {
            interaction,
            path: rest,
            point,
            found: None,
        };
        if !rest.is_empty() {
            self.widget.visit_children(&mut visitor);
        }
        Some(match visitor.found {
            Some(below) if below.settled => below,
            Some(below) => PathCursor {
                cursor: below.cursor.or(own),
                settled: floating,
            },
            None => PathCursor {
                cursor: own,
                settled: floating,
            },
        })
    }

    fn find_mut<R, F>(&mut self, target: WidgetId, f: &mut F) -> Option<R>
    where
        F: FnMut(&mut WidgetPod) -> R,
    {
        if self.id == target {
            return Some(f(self));
        }

        let mut result = None;
        let mut visitor = FindMutVisitor {
            target,
            callback: f,
            result: &mut result,
        };
        self.visit_children_mut(&mut visitor);
        result
    }

    fn find_mut_path<R, F>(&mut self, path: &[WidgetId], f: &mut F) -> Option<R>
    where
        F: FnMut(&mut WidgetPod) -> R,
    {
        let (&current, rest) = path.split_first()?;
        if current != self.id {
            return None;
        }

        if rest.is_empty() {
            return Some(f(self));
        }

        let mut result = None;
        let mut visitor = FindPathMutVisitor {
            path: rest,
            callback: f,
            result: &mut result,
        };
        self.visit_children_mut(&mut visitor);
        result
    }

    fn translate_descendants(&mut self, delta: Vector) {
        if delta == Vector::ZERO {
            return;
        }

        let mut visitor = TranslateVisitor {
            delta,
            parent_transform: self.layout_state.presentation_transform,
        };
        self.visit_children_mut(&mut visitor);
    }

    fn translate_subtree(&mut self, delta: Vector) {
        if delta == Vector::ZERO {
            return;
        }

        self.layout_state.arranged_bounds = self.layout_state.arranged_bounds.translate(delta);
        if self.layout_state.position_dependent {
            self.layout_state.arrange_valid = false;
        }
        self.translate_descendants(delta);
    }

    fn reproject_presentation_subtree(&mut self, parent_transform: Transform) {
        if self.layout_state.position_dependent {
            self.layout_state.arrange_valid = false;
        }
        self.layout_state.presentation_transform = match self.parent_space {
            ParentSpace::Transformed(t) => t.then(parent_transform),
            _ => parent_transform,
        };
        let mut visitor = ReprojectPresentationVisitor {
            parent_transform: self.layout_state.presentation_transform,
        };
        self.visit_children_mut(&mut visitor);
    }

    pub(crate) fn build_layer_descriptor(
        &self,
        scene: &Scene,
        frame_time: f64,
    ) -> SceneLayerDescriptor {
        let options = self.current_layer_options();
        SceneLayerDescriptor::new(SceneLayerId::from_widget(self.id), self.id, self.bounds())
            .with_content_bounds(scene.content_bounds().unwrap_or(self.bounds()))
            .with_paint_bounds(scene.paint_bounds().unwrap_or(self.bounds()))
            .with_properties(self.current_layer_properties(frame_time))
            .with_clip_to_ancestors(matches!(
                options.composition_mode,
                LayerCompositionMode::Normal
            ))
            .with_composition_mode(options.composition_mode)
    }

    pub(crate) fn depends_on_global_position(&self) -> bool {
        self.widget.depends_on_global_position()
    }

    pub(crate) fn painted_on_pixel_grid(&self) -> bool {
        self.painted_on_pixel_grid.get()
    }

    #[inline]
    pub(crate) fn requested_layer_options(&self) -> LayerOptions {
        let mut options = self.widget.layer_options();
        if self.force_paint_boundary {
            options.paint_boundary = PaintBoundaryMode::Explicit;
        }
        options
    }

    fn current_layer_options(&self) -> LayerOptions {
        self.requested_layer_options()
            .for_boundary(self.presentation_transform())
    }

    pub(crate) fn current_layer_properties(&self, frame_time: f64) -> LayerProperties {
        self.widget.layer_properties_at(frame_time)
    }

    pub(crate) fn current_stack_host_options(&self) -> Option<StackHostOptions> {
        self.widget.stack_host_options()
    }

    pub(crate) fn current_stack_surface_options(&self) -> Option<StackSurfaceOptions> {
        self.widget.stack_surface_options()
    }

    #[inline]
    pub(crate) fn input_policy(
        &self,
        bounds: Rect,
        set_regions: &mut dyn FnMut(Option<HitRegion>, Option<HitRegion>),
    ) -> bool {
        self.widget.__sui_input_policy(bounds, set_regions)
    }

    pub(crate) fn current_overlay_options(&self) -> Option<OverlayOptions> {
        self.widget.overlay_options()
    }

    /// Whether `target`'s widget takes `point` in its floating layer. `None` if
    /// the widget is gone.
    pub(crate) fn layer_hit_test_for(&mut self, target: WidgetId, point: Point) -> Option<bool> {
        self.find_mut(target, &mut |pod| {
            pod.widget.layer_hit_test(pod.bounds(), point)
        })
    }

    pub(crate) fn layer_composition_mode_for(
        &mut self,
        target: WidgetId,
    ) -> Option<LayerCompositionMode> {
        self.find_mut(target, &mut |pod| {
            pod.current_layer_options().composition_mode
        })
    }
}

struct ReprojectPresentationVisitor {
    parent_transform: Transform,
}

impl WidgetPodMutVisitor for ReprojectPresentationVisitor {
    fn visit(&mut self, pod: &mut WidgetPod) {
        pod.reproject_presentation_subtree(self.parent_transform);
    }
}

struct TranslateVisitor {
    delta: Vector,
    parent_transform: Transform,
}

impl WidgetPodMutVisitor for TranslateVisitor {
    fn visit(&mut self, child: &mut WidgetPod) {
        if let ParentSpace::Transformed(relative) = &mut child.parent_space {
            // Move the transformed coordinate space in parent units. Its
            // contents retain their own local positions, even under zoom.
            *relative = relative.then(Transform::translation_vector(self.delta));
            child.reproject_presentation_subtree(self.parent_transform);
        } else {
            child.translate_subtree(self.delta);
        }
    }
}

struct CollectDiagnosticsVisitor<'a> {
    output: &'a mut Vec<WidgetDiagnosticsSnapshot>,
}

impl WidgetPodVisitor for CollectDiagnosticsVisitor<'_> {
    fn visit(&mut self, child: &WidgetPod) {
        child.collect_diagnostics(self.output);
    }
}

struct FindMutVisitor<'a, F, R>
where
    F: FnMut(&mut WidgetPod) -> R,
{
    target: WidgetId,
    callback: &'a mut F,
    result: &'a mut Option<R>,
}

impl<F, R> WidgetPodMutVisitor for FindMutVisitor<'_, F, R>
where
    F: FnMut(&mut WidgetPod) -> R,
{
    fn visit(&mut self, child: &mut WidgetPod) {
        if self.result.is_none() {
            *self.result = child.find_mut(self.target, self.callback);
        }
    }
}

/// The cursor the widgets along the rest of a path choose.
#[derive(Debug, Clone, Copy)]
struct PathCursor {
    cursor: Option<CursorIcon>,
    /// Whether the widgets further up the path have no say: the choice was
    /// taken ahead of the descendants, or the path went through a floating
    /// surface, which takes no cursor from the widgets above it.
    settled: bool,
}

/// Follows a path of widget ids one step down.
struct CursorPathVisitor<'a> {
    interaction: &'a Interaction,
    path: &'a [WidgetId],
    point: Point,
    found: Option<PathCursor>,
}

impl WidgetPodVisitor for CursorPathVisitor<'_> {
    fn visit(&mut self, child: &WidgetPod) {
        if self.found.is_none() && self.path.first().copied() == Some(child.id) {
            self.found = child.path_cursor(self.path, self.point, self.interaction);
        }
    }
}

struct FindPathMutVisitor<'a, F, R>
where
    F: FnMut(&mut WidgetPod) -> R,
{
    path: &'a [WidgetId],
    callback: &'a mut F,
    result: &'a mut Option<R>,
}

impl<F, R> WidgetPodMutVisitor for FindPathMutVisitor<'_, F, R>
where
    F: FnMut(&mut WidgetPod) -> R,
{
    fn visit(&mut self, child: &mut WidgetPod) {
        if self.result.is_none() && self.path.first().copied() == Some(child.id) {
            *self.result = child.find_mut_path(self.path, self.callback);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusRequest {
    Focus(WidgetId),
    Clear,
    /// Leave focus where it is, overriding the runtime's default.
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WakeRequest {
    ScheduleTimer {
        token: TimerToken,
        deadline: f64,
        target: WidgetId,
    },
    CancelTimer {
        token: TimerToken,
    },
    RegisterAsync {
        token: AsyncWakeToken,
        target: WidgetId,
    },
    UnregisterAsync {
        token: AsyncWakeToken,
    },
    RequestAnimationFrame {
        target: WidgetId,
    },
    Motion {
        target: WidgetId,
        kind: InvalidationKind,
        until: f64,
    },
    MotionEnd {
        target: WidgetId,
        kind: InvalidationKind,
        until: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerCaptureRequest {
    Capture { pointer_id: u64, target: WidgetId },
    Release { pointer_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorRequest {
    Grab {
        target: WidgetId,
        mode: CursorGrabMode,
    },
    Visibility {
        target: WidgetId,
        visible: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct BeginDragRequest {
    pub session_id: DragSessionId,
    pub scope_id: DragScopeId,
    pub pointer_id: u64,
    pub source: WidgetId,
    pub position: Point,
    pub payload: DragPayload,
    pub allowed_effects: DropEffects,
    pub preview_label: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum DragRequest {
    Begin(BeginDragRequest),
    RefreshTargets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DropAcceptanceRequest {
    pub target: WidgetId,
    pub effect: DropEffect,
}

/// An event queued by a widget for delivery to another widget once the
/// current dispatch finishes.
#[derive(Debug, Clone)]
pub(crate) struct PostedEventRequest {
    pub target: WidgetId,
    pub event: Event,
}

/// A typed, target-only command posted during widget dispatch.
#[derive(Debug, Clone)]
pub(crate) struct PostedCommandRequest {
    pub command: QueuedCommand,
}

#[derive(Debug, Clone)]
pub(crate) struct EventDispatch {
    pub handled: bool,
    pub invalidations: Vec<InvalidationRequest>,
    pub focus_request: Option<FocusRequest>,
    pub wake_requests: Vec<WakeRequest>,
    pub pointer_capture_requests: Vec<PointerCaptureRequest>,
    pub cursor_requests: Vec<CursorRequest>,
    pub drag_requests: Vec<DragRequest>,
    pub drop_acceptances: Vec<DropAcceptanceRequest>,
    pub posted_events: Vec<PostedEventRequest>,
    pub posted_commands: Vec<PostedCommandRequest>,
}

/// Platform services shared by every window of a runtime and handed to each
/// event context.
#[derive(Debug, Clone, Default)]
pub(crate) struct HostServices {
    pub(crate) clipboard: Clipboard,
    pub(crate) url_opener: UrlOpener,
}

#[derive(Debug, Clone)]
pub struct EventCtx {
    window_id: WindowId,
    widget_id: WidgetId,
    bounds: Rect,
    dpi_info: DpiInfo,
    current_time: f64,
    phase: EventPhase,
    focused_widget_id: Option<WidgetId>,
    services: HostServices,
    command_sender: CommandSender,
    handled: bool,
    invalidations: Vec<InvalidationRequest>,
    focus_request: Option<FocusRequest>,
    wake_requests: Vec<WakeRequest>,
    pointer_capture_requests: Vec<PointerCaptureRequest>,
    cursor_requests: Vec<CursorRequest>,
    drag_requests: Vec<DragRequest>,
    drop_acceptances: Vec<DropAcceptanceRequest>,
    posted_events: Vec<PostedEventRequest>,
    posted_commands: Vec<PostedCommandRequest>,
    inherited: Option<Rc<InheritedScope>>,
}

impl EventCtx {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        dpi_info: DpiInfo,
        current_time: f64,
        phase: EventPhase,
        focused_widget_id: Option<WidgetId>,
        services: HostServices,
        command_sender: CommandSender,
    ) -> Self {
        Self {
            window_id,
            widget_id,
            bounds,
            dpi_info,
            current_time,
            phase,
            focused_widget_id,
            services,
            command_sender,
            handled: false,
            invalidations: Vec::new(),
            focus_request: None,
            wake_requests: Vec::new(),
            pointer_capture_requests: Vec::new(),
            cursor_requests: Vec::new(),
            drag_requests: Vec::new(),
            drop_acceptances: Vec::new(),
            posted_events: Vec::new(),
            posted_commands: Vec::new(),
            inherited: None,
        }
    }

    /// The nearest value of type `T` that this widget, one of its ancestors
    /// or the window provides, as it is now, or `None` when none does.
    /// Handling an event does not follow the value: read it in measure or
    /// paint for the widget to be measured or painted again when it changes.
    pub fn inherited<T: 'static>(&self) -> Option<T> {
        inherited::source::<T>(self.inherited.as_ref()).map(|source| source.get())
    }

    /// Read a shared snapshot with the same observation rules as `inherited`.
    pub fn inherited_shared<T: 'static>(&self) -> Option<Rc<T>> {
        inherited::snapshot(self.inherited.as_ref(), |_| {})
    }

    fn into_dispatch(mut self) -> EventDispatch {
        EventDispatch {
            handled: self.is_handled(),
            invalidations: self.take_invalidations(),
            focus_request: self.take_focus_request(),
            wake_requests: self.take_wake_requests(),
            pointer_capture_requests: self.take_pointer_capture_requests(),
            cursor_requests: self.take_cursor_requests(),
            drag_requests: self.take_drag_requests(),
            drop_acceptances: self.take_drop_acceptances(),
            posted_events: self.take_posted_events(),
            posted_commands: self.take_posted_commands(),
        }
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.widget_id
    }

    /// Read an observable and subscribe this widget to the requested
    /// invalidation kind.
    pub fn observe<T, O>(&self, observable: &O, kind: InvalidationKind) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe(self.window_id, self.widget_id, observable, kind)
    }

    /// Record a development diagnostic explaining a structural widget rebuild.
    pub fn record_rebuild(&self, widget_name: &'static str, reason: impl Into<String>) {
        crate::diagnostics::record_widget_rebuild(
            self.window_id,
            self.widget_id,
            widget_name,
            reason,
        );
    }

    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    pub const fn dpi(&self) -> DpiInfo {
        self.dpi_info
    }

    pub const fn current_time(&self) -> f64 {
        self.current_time
    }

    /// The motion policy that transitions started now should follow.
    pub fn motion_policy(&self) -> MotionPolicy {
        crate::motion_policy()
    }

    /// Animate `motion` toward `target` with `spec`, under the motion
    /// policy. The runtime invalidates this widget (with the motion's
    /// invalidation kind) every frame until the transition ends; read the
    /// value with `motion.get(ctx)`. Returns whether a transition started.
    pub fn animate<T>(&mut self, motion: &mut Motion<T>, target: T, spec: AnimationSpec) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        self.animate_after(motion, target, 0.0, spec)
    }

    /// Like `animate`, starting `delay` seconds from now. Use a
    /// [`Stagger`](sui_animation::Stagger) to start a group of transitions one
    /// after another.
    pub fn animate_after<T>(
        &mut self,
        motion: &mut Motion<T>,
        target: T,
        delay: f64,
        spec: AnimationSpec,
    ) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        let before = motion.target();
        let until = motion.start_after(target, self.current_time, delay, spec);
        if before != target {
            // The value may change right away (an instant jump under the
            // motion policy), so repaint now as well as every frame.
            self.request_widget(motion.invalidation());
        }
        if let Some(until) = until {
            self.track_motion(until, motion.invalidation());
        }
        until.is_some()
    }

    /// Keep invalidating this widget with `kind` every animation frame until
    /// `until` (in frame time), for presentation that is a function of time.
    pub fn track_motion(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_for(self.widget_id, until, kind);
    }

    /// Like `track_motion`, for another widget: a container animating a
    /// child's layer keeps the child's layer updated until `until`.
    pub fn track_motion_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::Motion {
            target,
            kind,
            until,
        });
    }

    /// Invalidate this widget with `kind` once, at the first frame at or
    /// after `until`: for state that changes when a motion ends, such as
    /// content that stops taking space once it has faded out.
    pub fn track_motion_end(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_end_for(self.widget_id, until, kind);
    }

    /// Like `track_motion_end`, for another widget.
    pub fn track_motion_end_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::MotionEnd {
            target,
            kind,
            until,
        });
    }

    pub const fn phase(&self) -> EventPhase {
        self.phase
    }

    pub const fn focused_widget_id(&self) -> Option<WidgetId> {
        self.focused_widget_id
    }

    pub fn is_focused(&self) -> bool {
        self.focused_widget_id == Some(self.widget_id)
    }

    pub const fn is_handled(&self) -> bool {
        self.handled
    }

    pub fn set_handled(&mut self) {
        self.handled = true;
    }

    /// Shared clipboard service for this window. Backed by the OS clipboard
    /// when the platform installed a native backend, otherwise by in-process
    /// storage shared across the runtime.
    pub fn clipboard(&self) -> &Clipboard {
        &self.services.clipboard
    }

    pub fn clipboard_text(&self) -> Option<String> {
        self.services.clipboard.text()
    }

    pub fn set_clipboard_text(&mut self, text: impl AsRef<str>) {
        self.services.clipboard.set_text(text);
    }

    /// Shared URL-opening service for this window. Opens URLs through the
    /// platform when it installed a native backend, otherwise opens nothing.
    pub fn url_opener(&self) -> &UrlOpener {
        &self.services.url_opener
    }

    /// Hand `url` to the platform to open in the default browser or the app
    /// registered for its scheme, returning whether a handler accepted it.
    /// URLs the runtime's [`UrlPolicy`](sui_core::UrlPolicy) rejects are
    /// dropped.
    pub fn open_url(&mut self, url: impl AsRef<str>) -> bool {
        self.services.url_opener.open(url)
    }

    /// Return the runtime's cloneable typed command producer.
    ///
    /// Widget callbacks can use this to address window or application
    /// controllers without routing through an ancestor widget. Delivery is
    /// queued until the current event dispatch completes.
    pub fn command_sender(&self) -> &CommandSender {
        &self.command_sender
    }

    /// Queue an event for delivery to `target` after the current dispatch
    /// completes. Used to route commands (for example clipboard actions from
    /// a context menu) to a specific widget outside the normal hit-test or
    /// focus routing.
    pub fn post_event(&mut self, target: WidgetId, event: Event) {
        self.posted_events
            .push(PostedEventRequest { target, event });
    }

    /// Queue a typed command for target-only delivery after the current widget
    /// dispatch completes.
    pub fn post_command<T>(&mut self, target: WidgetId, key: CommandKey<T>, payload: T)
    where
        T: Send + Sync + 'static,
    {
        self.posted_commands.push(PostedCommandRequest {
            command: queued_command(
                CommandTarget::Widget {
                    window_id: self.window_id,
                    widget_id: target,
                },
                CommandDelivery::Directed,
                key,
                payload,
            ),
        });
    }

    pub fn request_focus(&mut self) {
        self.focus_request = Some(FocusRequest::Focus(self.widget_id));
    }

    /// Request focus for a retained widget in the current window.
    ///
    /// Containers use this to restore focus to a descendant after adaptive
    /// presentation changes. The target must be mounted in the widget graph by
    /// the time the current event dispatch completes.
    pub fn request_focus_for(&mut self, widget_id: WidgetId) {
        self.focus_request = Some(FocusRequest::Focus(widget_id));
    }

    pub fn clear_focus(&mut self) {
        self.focus_request = Some(FocusRequest::Clear);
    }

    /// Leave focus where it is. A pointer press otherwise focuses the widget
    /// pressed, or clears focus when it cannot take it; a toolbar button that
    /// acts on an editor keeps the editor focused this way. Tab and
    /// assistive technology still focus the widget as usual.
    pub fn keep_focus(&mut self) {
        self.focus_request = Some(FocusRequest::Keep);
    }

    pub fn schedule_timer_at(&mut self, deadline: f64) -> TimerToken {
        let token = TimerToken::new(NEXT_TIMER_TOKEN.fetch_add(1, Ordering::Relaxed));
        self.wake_requests.push(WakeRequest::ScheduleTimer {
            token,
            deadline,
            target: self.widget_id,
        });
        token
    }

    pub fn schedule_timer_after(&mut self, delay: f64) -> TimerToken {
        self.schedule_timer_at(self.current_time + delay)
    }

    pub fn cancel_timer(&mut self, token: TimerToken) {
        self.wake_requests.push(WakeRequest::CancelTimer { token });
    }

    pub fn register_async_wakeup(&mut self) -> AsyncWakeToken {
        let token = AsyncWakeToken::new(NEXT_ASYNC_WAKE_TOKEN.fetch_add(1, Ordering::Relaxed));
        self.wake_requests.push(WakeRequest::RegisterAsync {
            token,
            target: self.widget_id,
        });
        token
    }

    pub fn unregister_async_wakeup(&mut self, token: AsyncWakeToken) {
        self.wake_requests
            .push(WakeRequest::UnregisterAsync { token });
    }

    pub fn request_animation_frame(&mut self) {
        self.wake_requests.push(WakeRequest::RequestAnimationFrame {
            target: self.widget_id,
        });
    }

    pub fn request_pointer_capture(&mut self, pointer_id: u64) {
        self.pointer_capture_requests
            .push(PointerCaptureRequest::Capture {
                pointer_id,
                target: self.widget_id,
            });
    }

    pub fn release_pointer_capture(&mut self, pointer_id: u64) {
        self.pointer_capture_requests
            .push(PointerCaptureRequest::Release { pointer_id });
    }

    /// Request host-level cursor grabbing for this widget.
    ///
    /// The request is best effort. Desktop hosts try [`CursorGrabMode::Locked`]
    /// first and then fall back to [`CursorGrabMode::Confined`]. Relative mouse
    /// motion is routed to this widget while a grab is active. Request
    /// [`CursorGrabMode::None`] to release a grab owned by this widget.
    pub fn request_cursor_grab(&mut self, mode: CursorGrabMode) {
        self.cursor_requests.push(CursorRequest::Grab {
            target: self.widget_id,
            mode,
        });
    }

    /// Request whether the host system cursor is visible for this widget.
    ///
    /// Cursor visibility is independent of cursor grabbing. Focus loss always
    /// restores visibility.
    pub fn request_cursor_visibility(&mut self, visible: bool) {
        self.cursor_requests.push(CursorRequest::Visibility {
            target: self.widget_id,
            visible,
        });
    }

    /// Start a drag of `payload` with the pointer `pointer_id`. The source
    /// allows `allowed_effects`: a single [`DropEffect`] or a
    /// [`DropEffects`] set, whose [`DropEffects::default_effect`] applies
    /// when no modifier key asks for another.
    pub fn begin_drag(
        &mut self,
        scope_id: DragScopeId,
        pointer_id: u64,
        position: Point,
        payload: DragPayload,
        allowed_effects: impl Into<DropEffects>,
        preview_label: Option<String>,
    ) -> DragSessionId {
        let session_id = next_drag_session_id();
        self.drag_requests
            .push(DragRequest::Begin(BeginDragRequest {
                session_id,
                scope_id,
                pointer_id,
                source: self.widget_id,
                position,
                payload,
                allowed_effects: allowed_effects.into(),
                preview_label,
            }));
        session_id
    }

    /// Ask the runtime to work out again which drop targets an active drag is
    /// over, as content moved under a pointer that did not. Scroll views call
    /// this when they scroll during a drag.
    pub fn refresh_drag_targets(&mut self) {
        self.drag_requests.push(DragRequest::RefreshTargets);
    }

    pub fn accept_drop(&mut self, effect: DropEffect) {
        if effect.is_none() {
            return;
        }
        self.drop_acceptances.push(DropAcceptanceRequest {
            target: self.widget_id,
            effect,
        });
    }

    /// Refuse a drop here even if an enclosing target would accept it.
    /// Use this on `Over` to protect a specific region of a larger target.
    pub fn reject_drop(&mut self) {
        self.drop_acceptances.push(DropAcceptanceRequest {
            target: self.widget_id,
            effect: DropEffect::None,
        });
    }

    pub fn request(&mut self, request: InvalidationRequest) {
        self.invalidations.push(request);
    }

    pub fn request_measure(&mut self) {
        self.request_widget(InvalidationKind::Measure);
    }

    pub fn request_arrange(&mut self) {
        self.request_widget(InvalidationKind::Arrange);
    }

    pub fn request_ordering(&mut self) {
        self.request_widget(InvalidationKind::Ordering);
    }

    pub fn request_paint(&mut self) {
        self.request_widget(InvalidationKind::Paint);
    }

    pub fn request_paint_rect(&mut self, rect: Rect) {
        self.request(
            InvalidationRequest::new(
                InvalidationTarget::Widget(self.widget_id),
                InvalidationKind::Paint,
            )
            .with_region(rect),
        );
    }

    pub fn request_transform(&mut self) {
        self.request_widget(InvalidationKind::Transform);
    }

    pub fn request_effect(&mut self) {
        self.request_widget(InvalidationKind::Effect);
    }

    pub fn request_visibility(&mut self) {
        self.request_widget(InvalidationKind::Visibility);
    }

    pub fn request_hit_test(&mut self) {
        self.request_widget(InvalidationKind::HitTest);
    }

    pub fn request_text(&mut self) {
        self.request_widget(InvalidationKind::Text);
    }

    /// Refresh accessibility information. Hosts may publish this update
    /// without presenting a frame. If the visible output also changed,
    /// request a repaint with [`Self::request_paint`].
    pub fn request_semantics(&mut self) {
        self.request_widget(InvalidationKind::Semantics);
    }

    pub fn request_resources(&mut self) {
        self.request_widget(InvalidationKind::Resources);
    }

    pub fn invalidations(&self) -> &[InvalidationRequest] {
        &self.invalidations
    }

    pub(crate) fn take_invalidations(&mut self) -> Vec<InvalidationRequest> {
        std::mem::take(&mut self.invalidations)
    }

    pub(crate) fn take_focus_request(&mut self) -> Option<FocusRequest> {
        self.focus_request.take()
    }

    pub(crate) fn take_wake_requests(&mut self) -> Vec<WakeRequest> {
        std::mem::take(&mut self.wake_requests)
    }

    pub(crate) fn take_pointer_capture_requests(&mut self) -> Vec<PointerCaptureRequest> {
        std::mem::take(&mut self.pointer_capture_requests)
    }

    pub(crate) fn take_cursor_requests(&mut self) -> Vec<CursorRequest> {
        std::mem::take(&mut self.cursor_requests)
    }

    pub(crate) fn take_drag_requests(&mut self) -> Vec<DragRequest> {
        std::mem::take(&mut self.drag_requests)
    }

    pub(crate) fn take_drop_acceptances(&mut self) -> Vec<DropAcceptanceRequest> {
        std::mem::take(&mut self.drop_acceptances)
    }

    pub(crate) fn take_posted_events(&mut self) -> Vec<PostedEventRequest> {
        std::mem::take(&mut self.posted_events)
    }

    pub(crate) fn take_posted_commands(&mut self) -> Vec<PostedCommandRequest> {
        std::mem::take(&mut self.posted_commands)
    }

    fn request_widget(&mut self, kind: InvalidationKind) {
        self.request(InvalidationRequest::new(
            InvalidationTarget::Widget(self.widget_id),
            kind,
        ));
    }
}

/// Per-measure-pass invalidation scope, shared (via `Rc`) by every `MeasureCtx`
/// in a single pass. Drives which pods may reuse their cached measure.
///
/// - `force_all`: ignore all caches and re-measure everything (bootstrap, resize,
///   or any frame whose dirty set could not be resolved to concrete widgets).
/// - `dirty`: pods that must recompute their own measure — the changed widgets
///   plus every ancestor on the path from the root (an ancestor's layout can
///   depend on a descendant's size).
/// - `subtree_roots`: the changed widgets themselves. By default their
///   descendants also measure again, since a parent may have mutated them.
static NEXT_MEASURE_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub(crate) struct MeasureScope {
    generation: u64,
    reusable_queries: bool,
    force_all: bool,
    dirty: HashSet<WidgetId>,
    subtree_roots: HashSet<WidgetId>,
}

/// Per-arrange-pass invalidation scope used to skip clean retained subtrees.
#[derive(Debug, Default)]
pub(crate) struct ArrangeScope {
    force_all: bool,
    dirty: HashSet<WidgetId>,
}

impl ArrangeScope {
    pub(crate) fn force_all() -> Self {
        Self {
            force_all: true,
            dirty: HashSet::new(),
        }
    }

    pub(crate) fn scoped(dirty: HashSet<WidgetId>) -> Self {
        Self {
            force_all: false,
            dirty,
        }
    }

    fn must_rearrange(&self, widget_id: WidgetId) -> bool {
        self.force_all || self.dirty.contains(&widget_id)
    }
}

impl Default for MeasureScope {
    fn default() -> Self {
        Self {
            generation: NEXT_MEASURE_GENERATION.fetch_add(1, Ordering::Relaxed),
            reusable_queries: true,
            force_all: false,
            dirty: HashSet::new(),
            subtree_roots: HashSet::new(),
        }
    }
}

impl MeasureScope {
    pub(crate) fn is_full_invalidation(&self) -> bool {
        self.force_all
    }

    pub(crate) fn force_all() -> Self {
        Self {
            force_all: true,
            dirty: HashSet::new(),
            subtree_roots: HashSet::new(),
            ..Self::default()
        }
    }

    pub(crate) fn scoped(dirty: HashSet<WidgetId>, subtree_roots: HashSet<WidgetId>) -> Self {
        Self {
            force_all: false,
            dirty,
            subtree_roots,
            ..Self::default()
        }
    }

    fn must_remeasure(&self, widget_id: WidgetId) -> bool {
        self.force_all || self.dirty.contains(&widget_id)
    }

    fn forces_subtree(&self, widget_id: WidgetId) -> bool {
        self.subtree_roots.contains(&widget_id)
    }
}

#[derive(Debug, Clone)]
pub struct MeasureCtx {
    window_id: WindowId,
    widget_id: WidgetId,
    bounds: Rect,
    layout: LayoutContext,
    current_time: f64,
    invalidations: Vec<InvalidationRequest>,
    wake_requests: Vec<WakeRequest>,
    scope: Rc<MeasureScope>,
    /// Whether the pod this ctx belongs to is inside a forced subtree.
    force: bool,
    retain_child_measurements: bool,
    probing: bool,
    query_cache: Option<crate::measure_cache::SharedQueryCache>,
    query_context: Option<crate::measure_cache::QueryContext>,
    inherited: Option<Rc<InheritedScope>>,
}

impl MeasureCtx {
    pub fn with_layout(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        layout: LayoutContext,
    ) -> Self {
        // External / test callers get full-measure semantics by default.
        Self::with_layout_scoped(
            window_id,
            widget_id,
            bounds,
            layout,
            0.0,
            Rc::new(MeasureScope {
                // External callers can reuse this context across arbitrary
                // measure calls, without the runtime's per-pass lifetime.
                reusable_queries: false,
                ..MeasureScope::force_all()
            }),
            true,
        )
    }

    pub(crate) fn with_layout_scoped(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        layout: LayoutContext,
        current_time: f64,
        scope: Rc<MeasureScope>,
        force: bool,
    ) -> Self {
        Self {
            window_id,
            widget_id,
            bounds,
            layout,
            current_time,
            invalidations: Vec::new(),
            wake_requests: Vec::new(),
            scope,
            force,
            retain_child_measurements: false,
            probing: false,
            query_cache: None,
            query_context: None,
            inherited: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        dpi_info: DpiInfo,
        text_system: Arc<TextSystem>,
        font_registry: Arc<FontRegistry>,
        image_registry: Arc<ImageRegistry>,
    ) -> Self {
        Self::with_layout(
            window_id,
            widget_id,
            bounds,
            LayoutContext::new(dpi_info, text_system, font_registry, image_registry),
        )
    }

    pub(crate) fn new_scoped_at(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        dpi_info: DpiInfo,
        text_system: Arc<TextSystem>,
        font_registry: Arc<FontRegistry>,
        image_registry: Arc<ImageRegistry>,
        scope: Rc<MeasureScope>,
        current_time: f64,
    ) -> Self {
        Self::with_layout_scoped(
            window_id,
            widget_id,
            bounds,
            LayoutContext::new(dpi_info, text_system, font_registry, image_registry),
            current_time,
            scope,
            false,
        )
    }

    /// Identifies the layout pass shared by probes and committed measurements.
    /// Child contexts and clones share the same token. A separate pass, even
    /// one entered reentrantly, receives a new token. Contexts constructed
    /// externally with [`Self::with_layout`] return `None`.
    ///
    /// A token only scopes reuse to the pass and its layout resources.
    /// Re-read mutable inputs, keep observing dependencies and check that the
    /// query still matches before using a previous result.
    pub fn measurement_pass_id(&self) -> Option<std::num::NonZeroU64> {
        std::num::NonZeroU64::new(self.scope.generation).filter(|_| self.scope.reusable_queries)
    }

    pub(crate) fn set_query_cache(&mut self, cache: crate::measure_cache::SharedQueryCache) {
        self.query_context = Some(cache.borrow().context());
        self.query_cache = Some(cache);
    }

    pub(crate) fn scope(&self) -> &MeasureScope {
        &self.scope
    }

    /// Allow clean children to reuse measurements when this widget itself
    /// was invalidated. Call only when each retained child tracks its own
    /// inputs and the parent replaces children whose inputs it changes.
    /// Ancestor invalidations, dirty children, new constraints and changes
    /// to the inherited layout context still require fresh measurements.
    pub fn retain_child_measurements(&mut self) {
        self.retain_child_measurements = true;
    }

    pub(crate) fn child_force(&self) -> bool {
        self.force || (!self.retain_child_measurements && self.scope.forces_subtree(self.widget_id))
    }

    /// Build the measure ctx for a child pod, carrying the shared scope and the
    /// child's resolved force flag.
    pub(crate) fn child(&self, widget_id: WidgetId, bounds: Rect, force: bool) -> Self {
        let mut child = Self::with_layout_scoped(
            self.window_id,
            widget_id,
            bounds,
            self.layout.clone(),
            self.current_time,
            Rc::clone(&self.scope),
            force,
        );
        child.probing = self.probing;
        child.query_cache = self.query_cache.clone();
        child.query_context = self.query_context;
        child.inherited = self.inherited.clone();
        child
    }

    /// Sets the values the widget this context is for sees from above.
    pub(crate) fn set_inherited(&mut self, inherited: Option<Rc<InheritedScope>>) {
        self.inherited = inherited;
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.widget_id
    }

    /// The nearest value of type `T` that this widget, one of its ancestors
    /// or the window provides, or `None` when none does. The widget is
    /// measured again when the value changes.
    pub fn inherited<T: 'static>(&self) -> Option<T> {
        inherited::source::<T>(self.inherited.as_ref()).map(|source| self.observe(source.as_ref()))
    }

    /// Read a shared snapshot with the same observation rules as `inherited`.
    pub fn inherited_shared<T: 'static>(&self) -> Option<Rc<T>> {
        inherited::snapshot(self.inherited.as_ref(), |source| {
            crate::reactive::track(
                self.window_id,
                self.widget_id,
                source,
                InvalidationKind::Measure,
            )
        })
    }

    /// Read an observable whose changes affect measurement.
    pub fn observe<T, O>(&self, observable: &O) -> T
    where
        O: Observable<T> + ?Sized,
    {
        self.observe_with(observable, InvalidationKind::Measure)
    }

    /// Observe a structural revision when reconciling a child collection.
    /// Changes request measurement and refresh this widget's output. Clean
    /// retained children that opt into output reuse may keep their paint and
    /// accessibility output. Replaced children always have fresh IDs.
    ///
    /// Use this only if retained children observe their own content or are
    /// invalidated separately. Mutating their state directly requires an
    /// ordinary subtree invalidation. Call [`Self::retain_child_measurements`]
    /// separately when their cached measurements are valid too.
    pub fn observe_structure<T, O>(&self, observable: &O) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe_structure(self.window_id, self.widget_id, observable)
    }

    /// Read an observable and explicitly declare the resulting invalidation.
    pub fn observe_with<T, O>(&self, observable: &O, kind: InvalidationKind) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe(self.window_id, self.widget_id, observable, kind)
    }

    /// Observe a value by reference and request `kind` when it changes.
    /// The source may hold a read lock during `read`. Do not write to it
    /// or invoke callbacks that could write to it from the reader.
    pub fn observe_ref<T, O>(
        &self,
        observable: &O,
        kind: InvalidationKind,
        mut read: impl FnMut(&T),
    ) where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::track(self.window_id, self.widget_id, observable, kind);
        observable.read(&mut read);
    }

    /// Record a development diagnostic explaining a structural widget rebuild.
    pub fn record_rebuild(&self, widget_name: &'static str, reason: impl Into<String>) {
        crate::diagnostics::record_widget_rebuild(
            self.window_id,
            self.widget_id,
            widget_name,
            reason,
        );
    }

    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    pub const fn layout(&self) -> &LayoutContext {
        &self.layout
    }

    pub const fn dpi(&self) -> DpiInfo {
        self.layout.dpi()
    }

    pub const fn current_time(&self) -> f64 {
        self.current_time
    }

    /// The motion policy that transitions started now should follow.
    pub fn motion_policy(&self) -> MotionPolicy {
        crate::motion_policy()
    }

    /// Animate `motion` toward `target` with `spec`, under the motion
    /// policy. The runtime invalidates this widget (with the motion's
    /// invalidation kind) every frame until the transition ends; read the
    /// value with `motion.get(ctx)`. Returns whether a transition started.
    pub fn animate<T>(&mut self, motion: &mut Motion<T>, target: T, spec: AnimationSpec) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        self.animate_after(motion, target, 0.0, spec)
    }

    /// Like `animate`, starting `delay` seconds from now. Use a
    /// [`Stagger`](sui_animation::Stagger) to start a group of transitions one
    /// after another.
    pub fn animate_after<T>(
        &mut self,
        motion: &mut Motion<T>,
        target: T,
        delay: f64,
        spec: AnimationSpec,
    ) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        let before = motion.target();
        let until = motion.start_after(target, self.current_time, delay, spec);
        if before != target {
            // The value may change right away (an instant jump under the
            // motion policy), so repaint now as well as every frame.
            self.request_widget(motion.invalidation());
        }
        if let Some(until) = until {
            self.track_motion(until, motion.invalidation());
        }
        until.is_some()
    }

    /// Keep invalidating this widget with `kind` every animation frame until
    /// `until` (in frame time), for presentation that is a function of time.
    pub fn track_motion(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_for(self.widget_id, until, kind);
    }

    /// Like `track_motion`, for another widget: a container animating a
    /// child's layer keeps the child's layer updated until `until`.
    pub fn track_motion_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::Motion {
            target,
            kind,
            until,
        });
    }

    /// Invalidate this widget with `kind` once, at the first frame at or
    /// after `until`: for state that changes when a motion ends, such as
    /// content that stops taking space once it has faded out.
    pub fn track_motion_end(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_end_for(self.widget_id, until, kind);
    }

    /// Like `track_motion_end`, for another widget.
    pub fn track_motion_end_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::MotionEnd {
            target,
            kind,
            until,
        });
    }

    pub fn request(&mut self, request: InvalidationRequest) {
        self.invalidations.push(request);
    }

    pub fn request_measure(&mut self) {
        self.request_widget(InvalidationKind::Measure);
    }

    pub fn request_arrange(&mut self) {
        self.request_widget(InvalidationKind::Arrange);
    }

    pub fn request_ordering(&mut self) {
        self.request_widget(InvalidationKind::Ordering);
    }

    pub fn request_paint(&mut self) {
        self.request_widget(InvalidationKind::Paint);
    }

    /// Refresh accessibility information. Hosts may publish this update
    /// without presenting a frame. If the visible output also changed,
    /// request a repaint with [`Self::request_paint`].
    pub fn request_semantics(&mut self) {
        self.request_widget(InvalidationKind::Semantics);
    }

    pub fn request_animation_frame(&mut self) {
        self.wake_requests.push(WakeRequest::RequestAnimationFrame {
            target: self.widget_id,
        });
    }

    pub fn invalidations(&self) -> &[InvalidationRequest] {
        &self.invalidations
    }

    pub(crate) fn take_invalidations(&mut self) -> Vec<InvalidationRequest> {
        std::mem::take(&mut self.invalidations)
    }

    pub(crate) fn take_wake_requests(&mut self) -> Vec<WakeRequest> {
        std::mem::take(&mut self.wake_requests)
    }

    pub(crate) fn extend_invalidations(&mut self, invalidations: Vec<InvalidationRequest>) {
        self.invalidations.extend(invalidations);
    }

    pub(crate) fn extend_wake_requests(&mut self, wake_requests: Vec<WakeRequest>) {
        self.wake_requests.extend(wake_requests);
    }

    fn request_widget(&mut self, kind: InvalidationKind) {
        self.request(InvalidationRequest::new(
            InvalidationTarget::Widget(self.widget_id),
            kind,
        ));
    }
}

#[derive(Debug, Clone)]
pub struct ArrangeCtx {
    window_id: WindowId,
    widget_id: WidgetId,
    dpi_info: DpiInfo,
    current_time: f64,
    presentation_transform: Transform,
    scope: Rc<ArrangeScope>,
    scroll_origin: Option<Rc<ScrollOrigin>>,
    position_dependent: bool,
    invalidations: Vec<InvalidationRequest>,
    // A freshly arranged subtree emits paint requests at every level.
    // Pass empty storage between siblings while keeping their requests local.
    spare_invalidations: Vec<Vec<InvalidationRequest>>,
    wake_requests: Vec<WakeRequest>,
    inherited: Option<Rc<InheritedScope>>,
}

impl ArrangeCtx {
    #[cfg(test)]
    pub(crate) fn new(window_id: WindowId, widget_id: WidgetId, dpi_info: DpiInfo) -> Self {
        Self::new_at(window_id, widget_id, dpi_info, 0.0)
    }

    #[cfg(test)]
    pub(crate) fn new_at(
        window_id: WindowId,
        widget_id: WidgetId,
        dpi_info: DpiInfo,
        current_time: f64,
    ) -> Self {
        Self::new_at_with_transform(
            window_id,
            widget_id,
            dpi_info,
            current_time,
            Transform::IDENTITY,
            Rc::new(ArrangeScope::force_all()),
        )
    }

    pub(crate) fn new_scoped_at(
        window_id: WindowId,
        widget_id: WidgetId,
        dpi_info: DpiInfo,
        current_time: f64,
        scope: Rc<ArrangeScope>,
    ) -> Self {
        Self::new_at_with_transform(
            window_id,
            widget_id,
            dpi_info,
            current_time,
            Transform::IDENTITY,
            scope,
        )
    }

    pub(crate) fn new_at_with_transform(
        window_id: WindowId,
        widget_id: WidgetId,
        dpi_info: DpiInfo,
        current_time: f64,
        presentation_transform: Transform,
        scope: Rc<ArrangeScope>,
    ) -> Self {
        Self {
            window_id,
            widget_id,
            dpi_info,
            current_time,
            presentation_transform,
            scope,
            scroll_origin: None,
            position_dependent: false,
            invalidations: Vec::new(),
            spare_invalidations: Vec::new(),
            wake_requests: Vec::new(),
            inherited: None,
        }
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.widget_id
    }

    pub const fn presentation_transform(&self) -> Transform {
        self.presentation_transform
    }

    pub(crate) fn scope(&self) -> &ArrangeScope {
        self.scope.as_ref()
    }

    pub(crate) fn scope_rc(&self) -> &Rc<ArrangeScope> {
        &self.scope
    }

    /// The nearest value of type `T` that this widget, one of its ancestors
    /// or the window provides, or `None` when none does. The widget is
    /// arranged again when the value changes.
    pub fn inherited<T: 'static>(&self) -> Option<T> {
        inherited::source::<T>(self.inherited.as_ref()).map(|source| self.observe(source.as_ref()))
    }

    /// Read a shared snapshot with the same observation rules as `inherited`.
    pub fn inherited_shared<T: 'static>(&self) -> Option<Rc<T>> {
        inherited::snapshot(self.inherited.as_ref(), |source| {
            crate::reactive::track(
                self.window_id,
                self.widget_id,
                source,
                InvalidationKind::Arrange,
            )
        })
    }

    /// Read an observable whose changes affect arrangement.
    pub fn observe<T, O>(&self, observable: &O) -> T
    where
        O: Observable<T> + ?Sized,
    {
        self.observe_with(observable, InvalidationKind::Arrange)
    }

    /// Read an observable and explicitly declare the resulting invalidation.
    pub fn observe_with<T, O>(&self, observable: &O, kind: InvalidationKind) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe(self.window_id, self.widget_id, observable, kind)
    }

    pub const fn dpi(&self) -> DpiInfo {
        self.dpi_info
    }

    pub const fn current_time(&self) -> f64 {
        self.current_time
    }

    /// The motion policy that transitions started now should follow.
    pub fn motion_policy(&self) -> MotionPolicy {
        crate::motion_policy()
    }

    /// Animate `motion` toward `target` with `spec`, under the motion
    /// policy. The runtime invalidates this widget (with the motion's
    /// invalidation kind) every frame until the transition ends; read the
    /// value with `motion.get(ctx)`. Returns whether a transition started.
    pub fn animate<T>(&mut self, motion: &mut Motion<T>, target: T, spec: AnimationSpec) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        self.animate_after(motion, target, 0.0, spec)
    }

    /// Like `animate`, starting `delay` seconds from now. Use a
    /// [`Stagger`](sui_animation::Stagger) to start a group of transitions one
    /// after another.
    pub fn animate_after<T>(
        &mut self,
        motion: &mut Motion<T>,
        target: T,
        delay: f64,
        spec: AnimationSpec,
    ) -> bool
    where
        T: Interpolate + Copy + PartialEq,
    {
        let before = motion.target();
        let until = motion.start_after(target, self.current_time, delay, spec);
        if before != target {
            // The value may change right away (an instant jump under the
            // motion policy), so repaint now as well as every frame.
            self.request_widget(motion.invalidation());
        }
        if let Some(until) = until {
            self.track_motion(until, motion.invalidation());
        }
        until.is_some()
    }

    /// Keep invalidating this widget with `kind` every animation frame until
    /// `until` (in frame time), for presentation that is a function of time.
    pub fn track_motion(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_for(self.widget_id, until, kind);
    }

    /// Like `track_motion`, for another widget: a container animating a
    /// child's layer keeps the child's layer updated until `until`.
    pub fn track_motion_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::Motion {
            target,
            kind,
            until,
        });
    }

    /// Invalidate this widget with `kind` once, at the first frame at or
    /// after `until`: for state that changes when a motion ends, such as
    /// content that stops taking space once it has faded out.
    pub fn track_motion_end(&mut self, until: f64, kind: InvalidationKind) {
        self.track_motion_end_for(self.widget_id, until, kind);
    }

    /// Like `track_motion_end`, for another widget.
    pub fn track_motion_end_for(&mut self, target: WidgetId, until: f64, kind: InvalidationKind) {
        self.wake_requests.push(WakeRequest::MotionEnd {
            target,
            kind,
            until,
        });
    }

    pub fn request(&mut self, request: InvalidationRequest) {
        self.invalidations.push(request);
    }

    pub fn request_measure(&mut self) {
        self.request_widget(InvalidationKind::Measure);
    }

    pub fn request_arrange(&mut self) {
        self.request_widget(InvalidationKind::Arrange);
    }

    pub fn request_ordering(&mut self) {
        self.request_widget(InvalidationKind::Ordering);
    }

    pub fn request_paint(&mut self) {
        self.request_widget(InvalidationKind::Paint);
    }

    /// Refresh accessibility information. Hosts may publish this update
    /// without presenting a frame. If the visible output also changed,
    /// request a repaint with [`Self::request_paint`].
    pub fn request_semantics(&mut self) {
        self.request_widget(InvalidationKind::Semantics);
    }

    pub fn request_transform(&mut self) {
        self.request_widget(InvalidationKind::Transform);
    }

    /// Schedule an animation frame for this widget after arrangement.
    ///
    /// This is useful for retained layout transitions, which discover their
    /// new destination during arrange rather than during event delivery.
    pub fn request_animation_frame(&mut self) {
        self.wake_requests.push(WakeRequest::RequestAnimationFrame {
            target: self.widget_id,
        });
    }

    pub fn invalidations(&self) -> &[InvalidationRequest] {
        &self.invalidations
    }

    pub(crate) fn take_invalidations(&mut self) -> Vec<InvalidationRequest> {
        std::mem::take(&mut self.invalidations)
    }

    pub(crate) fn take_wake_requests(&mut self) -> Vec<WakeRequest> {
        std::mem::take(&mut self.wake_requests)
    }

    pub(crate) fn extend_wake_requests(&mut self, wake_requests: Vec<WakeRequest>) {
        self.wake_requests.extend(wake_requests);
    }

    fn request_widget(&mut self, kind: InvalidationKind) {
        self.request(InvalidationRequest::new(
            InvalidationTarget::Widget(self.widget_id),
            kind,
        ));
    }
}

#[derive(Debug)]
struct PaintResources {
    text_system: Arc<TextSystem>,
    font_registry: Arc<FontRegistry>,
    image_registry: Arc<ImageRegistry>,
    viewport_used: Cell<bool>,
    fringe: f32,
    // Empty storage shared only by this paint traversal. No borrow is
    // held across a widget callback or a nested paint.
    spare: std::cell::RefCell<Vec<PaintBuffers>>,
}

#[derive(Debug, Default)]
struct PaintBuffers {
    scene: Scene,
    bounds: Vec<(WidgetId, Rect)>,
}

#[derive(Debug, Clone)]
pub struct PaintCtx {
    pub(crate) output_cache: Option<crate::output_cache::OutputScope>,
    output_reusable: bool,
    used_pixel_grid: Cell<bool>,
    viewport_paint: bool,
    window_id: WindowId,
    widget_id: WidgetId,
    focused_widget_id: Option<WidgetId>,
    bounds: Rect,
    presentation_transform: Transform,
    // Includes raw transform pushes surrounding nested drawing callbacks.
    // Only the arranged presentation space is advertised to child pods.
    paint_transform: Transform,
    dpi_info: DpiInfo,
    resources: Rc<PaintResources>,
    scene: Scene,
    inherited_clip: Option<Rect>,
    images: Vec<(ImageHandle, PaintImageResource)>,
    /// Every painted widget's bounds, in paint order; a later entry for the
    /// same widget replaces an earlier one. Children append to their parent,
    /// so a list keeps merging linear in the subtree's size.
    widget_paint_bounds: Vec<(WidgetId, Rect)>,
    ime_composition_rect: Option<Rect>,
    frame_time: f64,
    inherited: Option<Rc<InheritedScope>>,
}

macro_rules! impl_animate_ctx {
    ($($ctx:ty),*) => {$(
        impl crate::motion::AnimateCtx for $ctx {
            fn animate_after<T>(
                &mut self,
                motion: &mut Motion<T>,
                target: T,
                delay: f64,
                spec: AnimationSpec,
            ) -> bool
            where
                T: Interpolate + Copy + PartialEq,
            {
                <$ctx>::animate_after(self, motion, target, delay, spec)
            }
        }
    )*};
}

impl_animate_ctx!(EventCtx, MeasureCtx, ArrangeCtx);

impl FrameClock for PaintCtx {
    fn frame_time(&self) -> f64 {
        self.frame_time
    }
}

impl FrameClock for EventCtx {
    fn frame_time(&self) -> f64 {
        self.current_time
    }
}

impl FrameClock for MeasureCtx {
    fn frame_time(&self) -> f64 {
        self.current_time
    }
}

impl FrameClock for ArrangeCtx {
    fn frame_time(&self) -> f64 {
        self.current_time
    }
}

#[derive(Debug, Clone)]
pub(crate) enum PaintImageResource {
    Cpu(RegisteredImage),
    External(RegisteredExternalImage),
}

impl PaintCtx {
    /// The motion policy in effect, for paint that depends on it (such as
    /// an entrance offset that reduced motion turns off).
    pub fn motion_policy(&self) -> MotionPolicy {
        crate::motion_policy()
    }

    /// What the window's output can show, or `None` before the platform has
    /// said. Painting reads it as an observation, so the widget is painted
    /// again when it changes.
    pub fn output_color_range(&self) -> Option<crate::OutputColorRange> {
        self.observe(&crate::window_output_color_range_signal(self.window_id))
    }

    pub(crate) fn new(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        focused_widget_id: Option<WidgetId>,
        dpi_info: DpiInfo,
        text_system: Arc<TextSystem>,
        font_registry: Arc<FontRegistry>,
        image_registry: Arc<ImageRegistry>,
    ) -> Self {
        // Keep a conservative fringe for snapping, feathering and
        // antialiasing. Individual widgets can account for wider ink.
        let feather = crate::window_render_options(window_id)
            .filter(|options| options.feathering_enabled)
            .map_or(0.0, |options| options.feather_width);
        let fringe = (feather * 0.5).max(1.0) + dpi_info.physical_pixels_to_logical(2.0);
        Self::with_resources(
            window_id,
            widget_id,
            bounds,
            focused_widget_id,
            dpi_info,
            Rc::new(PaintResources {
                text_system,
                font_registry,
                image_registry,
                viewport_used: Cell::new(false),
                fringe,
                spare: Default::default(),
            }),
            Transform::IDENTITY,
        )
    }

    fn child(&self, id: WidgetId, bounds: Rect, transform: Transform) -> Self {
        let mut child = Self::with_resources(
            self.window_id,
            id,
            bounds,
            self.focused_widget_id,
            self.dpi_info,
            Rc::clone(&self.resources),
            transform,
        )
        .with_frame_time(self.frame_time);
        child.viewport_paint = self.viewport_paint;
        child
    }

    fn nested_paint(&self, id: WidgetId, bounds: Rect, transform: Transform) -> Self {
        let mut child = self.child(id, bounds, transform.then(self.presentation_transform));
        child.paint_transform = transform.then(self.current_paint_transform());
        child.inherited = self.inherited.clone();
        child.output_cache = self.output_cache.clone();
        child
    }

    // Nested paint scopes belong to the same widget. Separate child pods
    // record their own grid use when they paint.
    fn inherit_paint_dependencies(&mut self, child: &Self) {
        self.output_reusable &= child.output_reusable;
        self.used_pixel_grid
            .set(self.used_pixel_grid.get() || child.used_pixel_grid.get());
    }

    fn with_resources(
        window_id: WindowId,
        widget_id: WidgetId,
        bounds: Rect,
        focused_widget_id: Option<WidgetId>,
        dpi_info: DpiInfo,
        resources: Rc<PaintResources>,
        presentation_transform: Transform,
    ) -> Self {
        let buffers = resources.spare.borrow_mut().pop().unwrap_or_default();
        Self {
            output_cache: None,
            output_reusable: true,
            used_pixel_grid: Cell::new(false),
            viewport_paint: true,
            window_id,
            widget_id,
            focused_widget_id,
            bounds,
            presentation_transform,
            paint_transform: presentation_transform,
            dpi_info,
            resources,
            scene: buffers.scene,
            inherited_clip: None,
            images: Vec::new(),
            widget_paint_bounds: buffers.bounds,
            ime_composition_rect: None,
            frame_time: 0.0,
            inherited: None,
        }
    }

    pub(crate) const fn with_frame_time(mut self, frame_time: f64) -> Self {
        self.frame_time = frame_time;
        self
    }

    /// The time this frame is expected on screen. Read [`Motion`] values at
    /// this time (`motion.get(ctx)`).
    pub const fn frame_time(&self) -> f64 {
        self.frame_time
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.widget_id
    }

    pub const fn presentation_transform(&self) -> Transform {
        self.presentation_transform
    }

    /// The nearest value of type `T` that this widget, one of its ancestors
    /// or the window provides, or `None` when none does. The widget is
    /// painted again when the value changes.
    pub fn inherited<T: 'static>(&self) -> Option<T> {
        inherited::source::<T>(self.inherited.as_ref()).map(|source| self.observe(source.as_ref()))
    }

    /// Read a shared snapshot with the same observation rules as `inherited`.
    pub fn inherited_shared<T: 'static>(&self) -> Option<Rc<T>> {
        inherited::snapshot(self.inherited.as_ref(), |source| {
            crate::reactive::track(
                self.window_id,
                self.widget_id,
                source,
                InvalidationKind::Paint,
            )
        })
    }

    /// Read an observable whose changes affect painting.
    pub fn observe<T, O>(&self, observable: &O) -> T
    where
        O: Observable<T> + ?Sized,
    {
        self.observe_with(observable, InvalidationKind::Paint)
    }

    /// Read an observable and explicitly declare the resulting invalidation.
    pub fn observe_with<T, O>(&self, observable: &O, kind: InvalidationKind) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe(self.window_id, self.widget_id, observable, kind)
    }

    pub const fn focused_widget_id(&self) -> Option<WidgetId> {
        self.focused_widget_id
    }

    pub fn is_focused(&self) -> bool {
        self.focused_widget_id == Some(self.widget_id)
    }

    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    pub const fn dpi(&self) -> DpiInfo {
        self.dpi_info
    }

    pub fn measure_text(
        &self,
        text: impl Into<String>,
        style: TextStyle,
    ) -> sui_core::Result<TextMeasurement> {
        self.resources
            .text_system
            .measure_text(text, style, self.resources.font_registry.as_ref())
    }

    pub fn shape_text(
        &self,
        text: impl Into<String>,
        box_size: Size,
        style: TextStyle,
    ) -> sui_core::Result<TextLayout> {
        self.resources.text_system.shape_text(
            text,
            box_size,
            style,
            self.resources.font_registry.as_ref(),
        )
    }

    /// Fonts used for this paint. A weak reference to this registry lets
    /// cached glyph bounds detect a change without retaining font data.
    pub fn font_registry(&self) -> &Arc<FontRegistry> {
        &self.resources.font_registry
    }

    /// Shape a plain paragraph with the current font registry.
    pub fn layout_plain_text(
        &self,
        text: &str,
        style: &TextStyle,
        paragraph: sui_text::TextParagraphStyle,
        box_size: Option<Size>,
    ) -> sui_core::Result<TextLayout> {
        self.resources.text_system.layout_plain_text(
            text,
            style,
            paragraph,
            box_size,
            &self.resources.font_registry,
        )
    }

    pub fn layout_text_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout> {
        self.resources
            .text_system
            .layout_document(request, self.resources.font_registry.as_ref())
    }

    pub fn clear(&mut self, color: Color) {
        self.scene.push(SceneCommand::Clear(color));
    }

    pub fn fill(&mut self, path: impl Into<Path>, brush: impl Into<Brush>) {
        self.scene.push(SceneCommand::FillPath {
            path: path.into(),
            brush: brush.into(),
        });
    }

    pub fn fill_rect(&mut self, rect: Rect, brush: impl Into<Brush>) {
        self.scene.push(SceneCommand::FillRect {
            rect,
            brush: brush.into(),
        });
    }

    pub fn fill_bounds(&mut self, brush: impl Into<Brush>) {
        self.fill_rect(self.bounds, brush);
    }

    /// Align the four edges of a painted box to the nearest physical pixels.
    /// Use the returned rectangle for both the background and its inside
    /// border. Layout, child placement and hit testing stay in logical units.
    ///
    /// This includes the widget's presentation transform and translations
    /// pushed while drawing it. Use [`WidgetPod::arrange_transformed`] for
    /// transforms that child widgets should see. Scaled, mirrored, rotated
    /// or skewed content keeps its original geometry. For continuous motion
    /// use the unsnapped box.
    pub fn snap_rect_to_pixels(&self, rect: Rect) -> Rect {
        let Some(offset) = self.pixel_grid_offset() else {
            return rect;
        };
        if rect.is_empty() {
            return rect;
        }
        self.used_pixel_grid.set(true);
        let scale = self.dpi_info.pixels_per_point();
        // Break ties in the same direction on both sides of zero so a
        // whole-pixel scroll cannot change the size of the box.
        let snap =
            |value: f32, shift: f32| (((value + shift) * scale + 0.5).floor() / scale) - shift;
        let left = snap(rect.x(), offset.x);
        let top = snap(rect.y(), offset.y);
        let right = snap(rect.max_x(), offset.x);
        let bottom = snap(rect.max_y(), offset.y);
        Rect::new(left, top, right - left, bottom - top)
    }

    /// Round a positive logical stroke width to at least one whole physical
    /// pixel. As with [`Self::snap_rect_to_pixels`], only translations snap.
    /// For a one-device-pixel line use [`DpiInfo::hairline_width`].
    pub fn snap_width_to_pixels(&self, width: f32) -> f32 {
        if width <= 0.0 {
            return 0.0;
        }
        if self.pixel_grid_offset().is_none() {
            return width;
        }
        let scale = self.dpi_info.pixels_per_point();
        (width * scale).round().max(1.0) / scale
    }

    fn current_paint_transform(&self) -> Transform {
        let local = self.scene.current_transform();
        if local.is_identity() {
            self.paint_transform
        } else {
            local.then(self.paint_transform)
        }
    }

    fn pixel_grid_offset(&self) -> Option<Vector> {
        let transform = self.current_paint_transform();
        (transform.xx == 1.0 && transform.yy == 1.0 && transform.xy == 0.0 && transform.yx == 0.0)
            .then_some(Vector::new(transform.dx, transform.dy))
    }

    pub fn stroke(&mut self, path: impl Into<Path>, brush: impl Into<Brush>, stroke: StrokeStyle) {
        self.scene.push(SceneCommand::StrokePath {
            path: path.into(),
            brush: brush.into(),
            stroke,
        });
    }

    pub fn stroke_rect(&mut self, rect: Rect, brush: impl Into<Brush>, stroke: StrokeStyle) {
        self.scene.push(SceneCommand::StrokeRect {
            rect,
            brush: brush.into(),
            stroke,
        });
    }

    pub fn stroke_bounds(&mut self, brush: impl Into<Brush>, stroke: StrokeStyle) {
        self.stroke_rect(self.bounds, brush, stroke);
    }

    pub fn draw_text(&mut self, rect: Rect, text: impl Into<String>, style: TextStyle) {
        let text = text.into();
        let paint_color = style.color;
        let mut layout_style = style.clone();
        layout_style.color = Color::WHITE;
        let layout_run = TextRun {
            rect,
            text: text.clone(),
            style: layout_style,
        };
        let fallback_run = TextRun { rect, text, style };

        match self.resources.text_system.shape_text_run_persistent(
            Some(stable_text_run_handle(&layout_run)),
            &layout_run,
            self.resources.font_registry.as_ref(),
        ) {
            Ok(layout) => self.scene.push(SceneCommand::DrawShapedText(
                ShapedText::new(rect.origin, &layout).with_color(paint_color),
            )),
            Err(_) => self.scene.push(SceneCommand::DrawText(fallback_run)),
        }
    }

    pub fn draw_text_layout(&mut self, origin: Point, layout: &TextLayout) {
        let handle = self.resources.text_system.register_layout(layout);
        self.scene
            .push(SceneCommand::DrawShapedText(ShapedText::from_layout(
                origin, handle, layout,
            )));
    }

    pub fn draw_text_layout_with_color(
        &mut self,
        origin: Point,
        layout: &TextLayout,
        color: Color,
    ) {
        let handle = self.resources.text_system.register_layout(layout);
        self.scene.push(SceneCommand::DrawShapedText(
            ShapedText::from_layout(origin, handle, layout).with_color(color),
        ));
    }

    pub fn draw_persistent_text_layout(&mut self, origin: Point, layout: &PersistentTextLayout) {
        self.resources.text_system.touch_persistent_layout(layout);
        self.scene
            .push(SceneCommand::DrawShapedText(ShapedText::new(
                origin, layout,
            )));
    }

    pub fn draw_persistent_text_layout_with_color(
        &mut self,
        origin: Point,
        layout: &PersistentTextLayout,
        color: Color,
    ) {
        self.resources.text_system.touch_persistent_layout(layout);
        self.scene.push(SceneCommand::DrawShapedText(
            ShapedText::new(origin, layout).with_color(color),
        ));
    }

    pub fn draw_persistent_text_layout_window(
        &mut self,
        origin: Point,
        layout: &PersistentTextLayout,
        line_range: std::ops::Range<usize>,
    ) {
        self.resources.text_system.touch_persistent_layout(layout);
        self.scene
            .push(SceneCommand::DrawShapedTextWindow(ShapedTextWindow::new(
                origin, layout, line_range,
            )));
    }

    pub fn draw_persistent_text_layout_window_with_color(
        &mut self,
        origin: Point,
        layout: &PersistentTextLayout,
        line_range: std::ops::Range<usize>,
        color: Color,
    ) {
        self.resources.text_system.touch_persistent_layout(layout);
        self.scene.push(SceneCommand::DrawShapedTextWindow(
            ShapedTextWindow::new(origin, layout, line_range).with_color(color),
        ));
    }

    pub fn label(&mut self, rect: Rect, text: impl Into<String>, color: Color) {
        self.draw_text(rect, text, TextStyle::new(color));
    }

    pub fn push_text_render_policy(&mut self, policy: TextRenderPolicy) {
        self.scene.push(SceneCommand::PushTextRenderPolicy {
            policy: policy.normalized(),
        });
    }

    /// Begin a text scope with independent glyph coverage and compositing.
    /// Call [`Self::pop_text_render_policy`] after drawing its contents.
    pub fn push_text_render_settings(&mut self, settings: sui_scene::TextRenderSettings) {
        self.scene.push_text_render_settings(settings.normalized());
    }

    pub fn pop_text_render_policy(&mut self) {
        self.scene.push(SceneCommand::PopTextRenderPolicy);
    }

    pub fn draw_image(&mut self, rect: Rect, image: sui_core::ImageHandle) {
        self.scene.push(SceneCommand::DrawImage {
            rect,
            source: ImageSource::new(image),
        });
    }

    pub fn image_registered(&self, image: ImageHandle) -> bool {
        self.resources.image_registry.contains(image)
            || self.images.iter().any(|(handle, _)| *handle == image)
    }

    pub fn draw_image_source(&mut self, rect: Rect, source: ImageSource) {
        self.scene.push(SceneCommand::DrawImage { rect, source });
    }

    pub fn draw_image_quad(&mut self, points: [Point; 4], image: ImageHandle) {
        self.draw_image_quad_source(points, ImageSource::new(image));
    }

    pub fn draw_image_quad_source(&mut self, points: [Point; 4], source: ImageSource) {
        self.scene
            .push(SceneCommand::DrawImageQuad { points, source });
    }

    pub fn widget_image_handle(&self, slot: u64) -> ImageHandle {
        let mut hasher = DefaultHasher::new();
        self.widget_id.hash(&mut hasher);
        slot.hash(&mut hasher);
        ImageHandle::new(WIDGET_IMAGE_HANDLE_NAMESPACE | (hasher.finish() >> 1))
    }

    pub fn register_image(&mut self, handle: ImageHandle, image: RegisteredImage) {
        self.images.push((handle, PaintImageResource::Cpu(image)));
    }

    /// Register renderer-neutral metadata for an externally owned image.
    ///
    /// The active renderer must have a matching backend resource registered
    /// for `handle`. The external resource remains app-owned; this only makes
    /// its dimensions available to layout and scene construction for the
    /// current frame.
    pub fn register_external_image(&mut self, handle: ImageHandle, image: RegisteredExternalImage) {
        self.images
            .push((handle, PaintImageResource::External(image)));
    }

    pub fn draw_shader_rect(&mut self, rect: Rect, shader: WidgetShader) {
        self.scene
            .push(SceneCommand::DrawShaderRect { rect, shader });
    }

    /// Shade a rectangle with application WGSL. The shader sees local UVs
    /// even when an ancestor transforms the rectangle or clips part of it.
    pub fn draw_custom_shader(&mut self, rect: Rect, shader: Shader) {
        self.scene.push(SceneCommand::DrawCustomShader {
            rect,
            shader,
            input: None,
        });
    }

    /// Isolate the callback's drawing in `rect` and pass it to the shader as
    /// `sample_child(uv)`. The outer clip applies to the result. Input and
    /// semantics stay in the child's original coordinate system.
    pub fn with_shader_effect<R>(
        &mut self,
        rect: Rect,
        shader: Shader,
        paint: impl FnOnce(&mut PaintCtx) -> R,
    ) -> R {
        let mut child = self.nested_paint(self.widget_id, rect, Transform::IDENTITY);
        // A filter may sample elsewhere in the input, outside the visible
        // portion of the output. Only the input extent can cull descendants.
        child.inherited_clip = Some(rect);
        let result = paint(&mut child);
        self.inherit_paint_dependencies(&child);
        let (input, images, bounds, ime) = child.into_parts();
        self.scene.push(SceneCommand::DrawCustomShader {
            rect,
            shader,
            input: Some(Arc::new(input)),
        });
        self.extend_widget_paint_bounds(bounds);
        self.extend_images(images);
        self.extend_ime_composition_rect(ime);
        result
    }

    /// Fill a rounded rectangle (per-corner radii `[tl, tr, br, bl]`) with a brush.
    pub fn fill_rrect(&mut self, rect: Rect, radii: [f32; 4], brush: impl Into<Brush>) {
        self.scene.push(SceneCommand::FillRoundedRect {
            rect,
            radii,
            brush: brush.into(),
            border: None,
            shadow: None,
        });
    }

    /// Fill a rounded rectangle with a brush and stroke an inset border.
    pub fn fill_rrect_bordered(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        brush: impl Into<Brush>,
        border: Border,
    ) {
        self.scene.push(SceneCommand::FillRoundedRect {
            rect,
            radii,
            brush: brush.into(),
            border: Some(border),
            shadow: None,
        });
    }

    /// Paint just a soft drop shadow for a rounded rectangle (no fill).
    pub fn draw_shadow(&mut self, rect: Rect, radii: [f32; 4], shadow: ShadowParams) {
        self.scene.push(SceneCommand::FillRoundedRect {
            rect,
            radii,
            brush: Brush::Solid(Color::TRANSPARENT),
            border: None,
            shadow: Some(shadow),
        });
    }

    /// Fill a rounded rectangle with a brush behind a soft drop shadow.
    pub fn fill_rrect_with_shadow(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        brush: impl Into<Brush>,
        shadow: ShadowParams,
    ) {
        self.scene.push(SceneCommand::FillRoundedRect {
            rect,
            radii,
            brush: brush.into(),
            border: None,
            shadow: Some(shadow),
        });
    }

    pub fn push_clip(&mut self, path: impl Into<Path>) {
        self.scene
            .push(SceneCommand::PushClipPath { path: path.into() });
    }

    fn active_clip(&self) -> Option<Rect> {
        if !self.viewport_paint || !self.presentation_transform.is_identity() {
            return None;
        }
        self.scene.current_clip_bounds(self.inherited_clip)
    }

    pub(crate) fn set_root_viewport(&mut self, viewport: Rect) {
        self.inherited_clip = Some(viewport);
    }

    /// The conservative bounds of the current paint clip in drawing
    /// coordinates, including the window viewport when painting the root
    /// scene. `None` means the extent is unknown and all content
    /// must be painted. Independently moving layers start a new scope.
    ///
    /// Only omit output whose entire ink (including overhang and effects)
    /// lies outside these bounds. Do not skip callbacks with side effects.
    /// Reading this makes the fragment and its ancestors ineligible for
    /// reuse, since a later scroll can expose different content.
    pub fn paint_viewport(&mut self) -> Option<Rect> {
        self.output_reusable = false;
        let clip = self.active_clip()?;
        self.mark_viewport_used();
        Some(clip)
    }

    fn mark_viewport_used(&mut self) {
        self.output_reusable = false;
        self.resources.viewport_used.set(true);
    }

    /// Keep offscreen commands while painting a subtree, for example
    /// when exporting a complete scene. Rendering clips still apply.
    pub fn with_full_paint<R>(&mut self, paint: impl FnOnce(&mut Self) -> R) -> R {
        let previous = std::mem::replace(&mut self.viewport_paint, false);
        let result = paint(self);
        self.viewport_paint = previous;
        result
    }

    pub(crate) fn used_viewport(&self) -> bool {
        self.resources.viewport_used.get()
    }

    pub fn push_clip_rect(&mut self, rect: Rect) {
        self.scene.push(SceneCommand::PushClip { rect });
    }

    pub fn pop_clip(&mut self) {
        self.scene.push(SceneCommand::PopClip);
    }

    pub fn push_transform(&mut self, transform: Transform) {
        self.scene.push(SceneCommand::PushTransform { transform });
    }

    /// Paint several retained children or drawing operations under one shared
    /// affine transform.
    ///
    /// Unlike a raw [`Self::push_transform`] call, the nested context also
    /// advertises the transformed presentation space to retained child pods.
    /// Children arranged with the same presentation transform can therefore
    /// append their scenes directly instead of emitting an identical
    /// `PushTransform`/`PopTransform` pair for every child. Paint bounds and IME
    /// geometry produced inside the callback are mapped back into this
    /// context's coordinate space when the group is appended.
    pub fn with_transform<R>(
        &mut self,
        transform: Transform,
        paint: impl FnOnce(&mut PaintCtx) -> R,
    ) -> R {
        let mut child_ctx = self.nested_paint(self.widget_id, self.bounds, transform);
        let output = paint(&mut child_ctx);
        self.inherit_paint_dependencies(&child_ctx);
        let (scene, images, mut widget_paint_bounds, ime_composition_rect) = child_ctx.into_parts();

        if !scene.commands().is_empty() {
            self.scene.push(SceneCommand::PushTransform { transform });
            self.scene.append(scene);
            self.scene.push(SceneCommand::PopTransform);
        }
        for (_, bounds) in &mut widget_paint_bounds {
            *bounds = transform.transform_rect_bbox(*bounds);
        }
        self.extend_widget_paint_bounds(widget_paint_bounds);
        self.extend_images(images);
        self.extend_ime_composition_rect(
            ime_composition_rect.map(|bounds| transform.transform_rect_bbox(bounds)),
        );
        output
    }

    pub fn translate(&mut self, delta: Vector) {
        self.push_transform(Transform::translation_vector(delta));
    }

    pub fn pop_transform(&mut self) {
        self.scene.push(SceneCommand::PopTransform);
    }

    pub fn push(&mut self, command: SceneCommand) {
        self.scene.push(command);
    }

    /// Insert a stable retained scene layer owned by another logical widget.
    ///
    /// Canvas-style containers use this to keep world-space drawing cached
    /// beneath a changing outer transform. Reusing `owner` preserves renderer
    /// packet identity; changing `scene` still invalidates the packet by its
    /// content signature. The owner must be exposed through normal widget
    /// visitation so runtime ordering and diagnostics can resolve it.
    pub fn push_retained_scene_layer(&mut self, owner: WidgetId, bounds: Rect, scene: Arc<Scene>) {
        let content_bounds = scene.content_bounds().unwrap_or(bounds);
        let paint_bounds = scene.paint_bounds().unwrap_or(bounds);
        let descriptor = SceneLayerDescriptor::new(SceneLayerId::from_widget(owner), owner, bounds)
            .with_content_bounds(content_bounds)
            .with_paint_bounds(paint_bounds)
            .with_hit_test(false);
        self.scene
            .push(SceneCommand::Layer(SceneLayer::from_shared_descriptor(
                descriptor, scene,
            )));
        self.record_widget_paint_bounds(owner, paint_bounds);
    }

    /// Paint a logical widget subtree into one retained scene layer.
    ///
    /// The callback uses the current presentation space, so this composes with
    /// [`Self::with_transform`] without repeating the transform in every child.
    /// A stable `owner` lets the renderer reuse the layer packet when the
    /// callback produces identical scene content on a later frame. Child paint
    /// bounds, resource registrations, invalidations, and IME geometry are
    /// merged back into this context.
    pub fn with_retained_scene_layer<R>(
        &mut self,
        owner: WidgetId,
        bounds: Rect,
        paint: impl FnOnce(&mut PaintCtx) -> R,
    ) -> R {
        let mut child_ctx = self.nested_paint(owner, bounds, Transform::IDENTITY);
        let output = paint(&mut child_ctx);
        self.inherit_paint_dependencies(&child_ctx);
        let (scene, images, widget_paint_bounds, ime_composition_rect) = child_ctx.into_parts();

        if !scene.commands().is_empty() {
            self.push_retained_scene_layer(owner, bounds, Arc::new(scene));
        }
        self.extend_widget_paint_bounds(widget_paint_bounds);
        self.extend_images(images);
        self.extend_ime_composition_rect(ime_composition_rect);
        output
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    pub fn set_ime_composition_rect(&mut self, rect: Rect) {
        self.ime_composition_rect = Some(rect);
    }

    pub fn clear_ime_composition_rect(&mut self) {
        self.ime_composition_rect = None;
    }

    pub const fn ime_composition_rect(&self) -> Option<Rect> {
        self.ime_composition_rect
    }

    pub(crate) fn push_layer(&mut self, descriptor: SceneLayerDescriptor, scene: Scene) {
        self.scene
            .push(SceneCommand::Layer(SceneLayer::from_descriptor(
                descriptor, scene,
            )));
    }

    pub(crate) fn record_widget_paint_bounds(&mut self, widget_id: WidgetId, paint_bounds: Rect) {
        self.widget_paint_bounds.push((widget_id, paint_bounds));
    }

    fn append_moved_bounds(&mut self, bounds: &[(WidgetId, Rect)], delta: Vector) {
        if delta == Vector::ZERO {
            self.widget_paint_bounds.extend_from_slice(bounds);
        } else {
            self.widget_paint_bounds
                .extend(bounds.iter().map(|(id, b)| (*id, b.translate(delta))));
        }
    }

    pub(crate) fn extend_widget_paint_bounds(
        &mut self,
        mut widget_paint_bounds: Vec<(WidgetId, Rect)>,
    ) {
        if self.widget_paint_bounds.is_empty() {
            self.widget_paint_bounds = widget_paint_bounds;
        } else {
            self.widget_paint_bounds.append(&mut widget_paint_bounds);
        }
    }

    pub(crate) fn extend_images(&mut self, images: Vec<(ImageHandle, PaintImageResource)>) {
        self.images.extend(images);
    }

    pub(crate) fn extend_ime_composition_rect(&mut self, ime_composition_rect: Option<Rect>) {
        if ime_composition_rect.is_some() {
            self.ime_composition_rect = ime_composition_rect;
        }
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        Scene,
        Vec<(ImageHandle, PaintImageResource)>,
        Vec<(WidgetId, Rect)>,
        Option<Rect>,
    ) {
        (
            self.scene,
            self.images,
            self.widget_paint_bounds,
            self.ime_composition_rect,
        )
    }
}

fn stable_text_run_handle(run: &TextRun) -> TextLayoutHandle {
    let mut hasher = DefaultHasher::new();
    run.text.hash(&mut hasher);
    run.rect.size.width.to_bits().hash(&mut hasher);
    run.rect.size.height.to_bits().hash(&mut hasher);
    run.style.font.map(|font| font.get()).hash(&mut hasher);
    run.style.font_size.to_bits().hash(&mut hasher);
    run.style.line_height.to_bits().hash(&mut hasher);
    run.style.weight.value().hash(&mut hasher);
    run.style.style.hash(&mut hasher);
    run.style.stretch.hash(&mut hasher);
    run.style.features.hash(&mut hasher);
    TextLayoutHandle::new(hasher.finish().max(1))
}

// The unused suffix is storage from a previous presentation, never input
// to this frame. Positions can belong to entirely different widget IDs.
#[derive(Default, Clone)]
struct SemanticsBuffer {
    slots: Vec<SemanticsNode>,
    written: usize,
}

impl std::fmt::Debug for SemanticsBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.slots[..self.written].fmt(f)
    }
}

impl SemanticsBuffer {
    fn push(&mut self, node: SemanticsNode) {
        if let Some(slot) = self.slots.get_mut(self.written) {
            *slot = node;
        } else {
            self.slots.push(node);
        }
        self.written += 1;
    }

    fn push_named(
        &mut self,
        id: WidgetId,
        bounds: Rect,
        role: SemanticsRole,
        name: &str,
        actions: &[SemanticsAction],
    ) -> &mut SemanticsNode {
        let index = self.written;
        if index == self.slots.len() {
            self.slots.push(SemanticsNode::new(id, role, bounds));
        } else {
            // The previous frame may have used this slot for an entirely
            // different role. Keep the name/action buffers, reset every
            // other field, and avoid moving a full node through the stack.
            let slot = &mut self.slots[index];
            slot.id = id;
            slot.role = role;
            slot.bounds = bounds;
            slot.parent = None;
            slot.description = None;
            slot.value = None;
            slot.numeric_step = None;
            slot.state = Default::default();
            slot.editable_text = None;
            slot.relations = Default::default();
            slot.popup = None;
            slot.live_region = None;
        }
        self.written += 1;
        let node = &mut self.slots[index];
        name.clone_into(node.name.get_or_insert_default());
        if actions.is_empty() {
            node.actions.clear();
        } else {
            actions.clone_into(&mut node.actions);
        }
        node
    }

    fn extend_from_slice(&mut self, nodes: &[SemanticsNode]) {
        let spare = &mut self.slots[self.written..];
        let count = spare.len().min(nodes.len());
        spare[..count].clone_from_slice(&nodes[..count]);
        self.slots.extend_from_slice(&nodes[count..]);
        self.written += nodes.len();
    }

    fn suffix_mut(&mut self, start: usize) -> &mut [SemanticsNode] {
        &mut self.slots[start..self.written]
    }
}

#[derive(Debug, Clone)]
pub struct SemanticsCtx {
    pub(crate) output_cache: Option<crate::output_cache::OutputScope>,
    output_reusable: bool,
    window_id: WindowId,
    widget_id: WidgetId,
    root_widget_id: WidgetId,
    focused_widget_id: Option<WidgetId>,
    bounds: Rect,
    presentation_transform: Transform,
    nodes: SemanticsBuffer,
    // Nodes before this offset belong to ancestors and earlier siblings.
    start: usize,
    inherited: Option<Rc<InheritedScope>>,
}

impl SemanticsCtx {
    pub(crate) fn new(
        window_id: WindowId,
        widget_id: WidgetId,
        root_widget_id: WidgetId,
        bounds: Rect,
        focused_widget_id: Option<WidgetId>,
    ) -> Self {
        Self {
            output_cache: None,
            output_reusable: true,
            window_id,
            widget_id,
            root_widget_id,
            focused_widget_id,
            bounds,
            presentation_transform: Transform::IDENTITY,
            nodes: SemanticsBuffer::default(),
            start: 0,
            inherited: None,
        }
    }

    pub const fn window_id(&self) -> WindowId {
        self.window_id
    }

    pub const fn widget_id(&self) -> WidgetId {
        self.widget_id
    }

    /// The nearest value of type `T` that this widget, one of its ancestors
    /// or the window provides, or `None` when none does. The widget's
    /// semantics are built again when the value changes.
    pub fn inherited<T: 'static>(&self) -> Option<T> {
        inherited::source::<T>(self.inherited.as_ref()).map(|source| self.observe(source.as_ref()))
    }

    /// Read a shared snapshot with the same observation rules as `inherited`.
    pub fn inherited_shared<T: 'static>(&self) -> Option<Rc<T>> {
        inherited::snapshot(self.inherited.as_ref(), |source| {
            crate::reactive::track(
                self.window_id,
                self.widget_id,
                source,
                InvalidationKind::Semantics,
            )
        })
    }

    /// Read an observable whose changes affect semantics.
    pub fn observe<T, O>(&self, observable: &O) -> T
    where
        O: Observable<T> + ?Sized,
    {
        self.observe_with(observable, InvalidationKind::Semantics)
    }

    /// Read an observable and explicitly declare the resulting invalidation.
    pub fn observe_with<T, O>(&self, observable: &O, kind: InvalidationKind) -> T
    where
        O: Observable<T> + ?Sized,
    {
        crate::reactive::observe(self.window_id, self.widget_id, observable, kind)
    }

    pub const fn root_widget_id(&self) -> WidgetId {
        self.root_widget_id
    }

    pub const fn focused_widget_id(&self) -> Option<WidgetId> {
        self.focused_widget_id
    }

    pub fn is_focused(&self) -> bool {
        self.focused_widget_id == Some(self.widget_id)
    }

    pub const fn bounds(&self) -> Rect {
        self.bounds
    }

    pub const fn presentation_transform(&self) -> Transform {
        self.presentation_transform
    }

    pub fn push(&mut self, node: SemanticsNode) {
        self.nodes.push(node);
    }

    /// Emit a node at this widget's bounds, reusing storage for its name
    /// and actions when possible. Other fields start at their defaults.
    pub fn push_named(
        &mut self,
        role: SemanticsRole,
        name: &str,
        actions: &[SemanticsAction],
    ) -> &mut SemanticsNode {
        self.nodes
            .push_named(self.widget_id, self.bounds, role, name, actions)
    }

    /// Nodes emitted by this widget and its descendants so far.
    pub fn nodes(&self) -> &[SemanticsNode] {
        &self.nodes.slots[self.start..self.nodes.written]
    }

    pub(crate) fn prepare_nodes(&mut self, spare: Option<Vec<SemanticsNode>>, count: usize) {
        let slots = &mut self.nodes.slots;
        if let Some(spare) = spare
            && spare.capacity() <= count.max(64).saturating_mul(4)
        {
            *slots = spare;
        }
        slots.reserve(count.saturating_sub(slots.len()));
    }

    pub(crate) fn into_nodes(mut self) -> Vec<SemanticsNode> {
        debug_assert_eq!(self.start, 0, "only the root owns the complete tree");
        self.nodes.slots.truncate(self.nodes.written);
        self.nodes.slots
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::CommandSender;

    use super::{
        ArrangeCtx, EventCtx, EventPhase, HostServices, KeyedChildren, MeasureCtx, MeasureScope,
        PaintCtx, SemanticsCtx, SingleChild, WakeRequest, Widget, WidgetChildren, WidgetPod,
        WidgetPodMutVisitor, WidgetPodVisitor, relative_transform,
    };
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;
    use sui_core::{
        Color, DpiInfo, ImageHandle, InvalidationKind, Point, Rect, SemanticsNode, SemanticsRole,
        Size, Transform, Vector, WidgetId, WindowId,
    };

    #[test]
    fn recycled_child_storage_drops_widgets_and_assigns_fresh_ids() {
        struct Child(Rc<Cell<usize>>);
        impl Widget for Child {}
        impl Drop for Child {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let drops = Rc::new(Cell::new(0));
        let mut row = WidgetChildren::with_capacity(2);
        row.push(Child(drops.clone()));
        row.push(Child(drops.clone()));
        let ids = row.as_slice().iter().map(WidgetPod::id).collect::<Vec<_>>();
        let storage = row.as_slice().as_ptr();
        drop(row);
        assert_eq!(drops.get(), 2);
        let mut next = WidgetChildren::with_capacity(2);
        assert!(next.is_empty());
        assert_eq!(next.as_slice().as_ptr(), storage);
        next.push(Child(drops.clone()));
        assert!(!ids.contains(&next.as_slice()[0].id()));
    }

    #[test]
    fn hit_testing_in_preorder_respects_overlaps_and_nested_siblings() {
        struct Group(WidgetChildren);
        impl Widget for Group {
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
        }
        let pod = |children, bounds| {
            let mut pod = WidgetPod::new(Group(children));
            pod.layout_state.arranged_bounds = bounds;
            pod
        };
        let bounds = Rect::new(0.0, 0.0, 64.0, 64.0);
        for nested_first in [false, true] {
            let mut leaves = WidgetChildren::new();
            leaves.push_pod(pod(WidgetChildren::new(), bounds));
            let inner = leaves.as_slice()[0].id();
            let branch = pod(leaves, bounds);
            let front = pod(WidgetChildren::new(), Rect::new(0.0, 0.0, 16.0, 16.0));
            let outer = front.id();
            let mut row = WidgetChildren::new();
            row.push_pod(branch);
            row.push_pod(front);
            if !nested_first {
                row.as_mut_slice().reverse();
            }
            let mut root = WidgetChildren::new();
            root.push_pod(pod(row, bounds));
            let root = pod(root, bounds);
            let mut graph = crate::WidgetGraph::empty(root.id());
            graph.rebuild_in_place(&root, None, &Default::default());
            assert_eq!(graph.hit_test(Point::new(30.0, 30.0)), Some(inner));
            assert_eq!(
                graph.hit_test(Point::new(8.0, 8.0)),
                Some(if nested_first { outer } else { inner })
            );
        }
    }

    #[test]
    fn relative_transform_canonicalizes_shared_transform_roundoff() {
        let parent = Transform::new(0.32, 0.0, 0.0, 0.32, 1430.0, 510.0);
        let roundoff = Transform::new(0.32000002, 0.0, 0.0, 0.31999996, 1430.0001, 509.99994);
        assert_eq!(relative_transform(roundoff, parent), Transform::IDENTITY);

        let translated = Transform::new(0.32, 0.0, 0.0, 0.32, 1430.01, 510.0);
        assert!(!relative_transform(translated, parent).is_identity());
    }
    use sui_layout::{Constraints, LayoutContext};
    use sui_scene::{ImageRegistry, RegisteredImage, SceneCommand, StrokeStyle};
    use sui_text::{FontRegistry, FontWeight, TextRun, TextStyle, TextSystem};

    fn measure_ctx(window_id: WindowId, widget_id: WidgetId) -> MeasureCtx {
        MeasureCtx::new(
            window_id,
            widget_id,
            Rect::ZERO,
            DpiInfo::default(),
            std::sync::Arc::new(TextSystem::new()),
            std::sync::Arc::new(FontRegistry::new()),
            std::sync::Arc::new(ImageRegistry::new()),
        )
    }

    #[test]
    fn paint_viewport_follows_flat_children_but_not_layers_or_transforms() {
        struct Read(Rc<Cell<Option<Rect>>>);
        impl Widget for Read {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.set(ctx.paint_viewport());
                ctx.fill_bounds(Color::WHITE);
            }
        }
        let seen = Rc::new(Cell::new(None));
        let mut child = WidgetPod::new(Read(seen.clone()));
        let outer = Rect::new(2.0, 4.0, 20.0, 30.0);
        child.set_bounds(outer);
        let mut paint = PaintCtx::new(
            WindowId::new(11),
            WidgetId::new(4),
            outer,
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::default(),
            Arc::default(),
        );
        let cache = crate::output_cache::OutputCache::shared();
        paint.output_cache = crate::output_cache::OutputCache::paint_scope(&cache);
        paint.push_clip_rect(outer);
        child.paint(&mut paint);
        assert_eq!(seen.get(), Some(outer));
        assert!(paint.used_viewport());
        assert!(!paint.output_reusable);
        paint.push_clip_rect(Rect::new(10.0, 12.0, 20.0, 30.0));
        child.paint(&mut paint);
        assert_eq!(seen.get(), Some(Rect::new(10.0, 12.0, 12.0, 22.0)));
        paint.push_transform(Transform::translation(0.0, 5.0));
        child.paint(&mut paint);
        assert_eq!(seen.get(), None);
        paint.pop_transform();
        paint.pop_clip();
        paint.push_clip_rect(Rect::new(80.0, 60.0, 1.0, 1.0));
        child.paint(&mut paint);
        assert_eq!(seen.get(), Some(Rect::ZERO));
        paint.pop_clip();
        child.force_paint_boundary = true;
        child.paint(&mut paint);
        assert_eq!(seen.get(), None);
    }

    #[test]
    fn measure_ctx_wraps_reusable_layout_context() {
        let mut images = ImageRegistry::new();
        images.insert(
            ImageHandle::new(9),
            RegisteredImage::from_rgba8(3, 2, vec![255; 3 * 2 * 4]).unwrap(),
        );
        let layout = LayoutContext::new(
            DpiInfo::new(
                1.5,
                Some(144.0),
                Size::new(200.0, 100.0),
                Size::new(300.0, 150.0),
            ),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(images),
        );

        let measure = MeasureCtx::with_layout(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::new(4.0, 6.0, 32.0, 18.0),
            layout.clone(),
        );

        assert_eq!(measure.dpi(), layout.dpi());
        assert_eq!(measure.bounds(), Rect::new(4.0, 6.0, 32.0, 18.0));
        assert_eq!(
            measure.layout().image_size(ImageHandle::new(9)),
            Some(Size::new(3.0, 2.0))
        );
    }

    #[test]
    fn pixel_alignment_follows_paint_translations_and_leaves_transformed_geometry_alone() {
        let bounds = Rect::new(10.25, 8.6, 75.7, 25.25);
        for scale in [1., 1.25, 1.5, 2., 2.625] {
            let mut ctx = PaintCtx::new(
                WindowId::new(1),
                WidgetId::new(2),
                bounds,
                None,
                DpiInfo::new(scale, None, Size::ZERO, Size::ZERO),
                Arc::new(TextSystem::new()),
                Arc::new(FontRegistry::new()),
                Arc::new(ImageRegistry::new()),
            );
            let aligned = ctx.snap_rect_to_pixels(bounds);
            assert_eq!(ctx.snap_width_to_pixels(0.), 0.);
            assert_eq!(ctx.snap_width_to_pixels(0.1), ctx.dpi().hairline_width());
            let dx = 0.25;
            let dy = -13.25;
            let translated = ctx.with_transform(Transform::translation(dx, 0.), |ctx| {
                ctx.translate(Vector::new(0., dy));
                let r = ctx.snap_rect_to_pixels(bounds);
                for (edge, reference, offset) in [
                    (r.x(), bounds.x(), dx),
                    (r.max_x(), bounds.max_x(), dx),
                    (r.y(), bounds.y(), dy),
                    (r.max_y(), bounds.max_y(), dy),
                ] {
                    let px = (edge + offset) * scale;
                    assert!((px - px.round()).abs() < 1e-4, "{px} at {scale}");
                    assert!((edge - reference).abs() * scale <= 0.5001);
                }
                assert_eq!(ctx.snap_rect_to_pixels(r), r);
                ctx.pop_transform();
                r
            });
            // Reversing the two translation scopes has the same visual
            // result, including inside a separately recorded scene.
            ctx.translate(Vector::new(0., dy));
            let owner = ctx.widget_id();
            ctx.with_transform(Transform::translation(dx, 0.), |ctx| {
                ctx.with_retained_scene_layer(owner, bounds, |ctx| {
                    assert_eq!(ctx.snap_rect_to_pixels(bounds), translated);
                    assert_eq!(ctx.presentation_transform(), Transform::translation(dx, 0.));
                });
            });
            ctx.pop_transform();
            for transform in [
                Transform::scale(1.2, 1.2),
                Transform::scale(-1., 1.),
                Transform::rotation(0.3),
                Transform::new(1., 0.1, 0., 1., 0., 0.),
            ] {
                ctx.push_transform(transform);
                assert_eq!(ctx.snap_rect_to_pixels(bounds), bounds);
                assert_eq!(ctx.snap_width_to_pixels(0.3), 0.3);
                ctx.with_transform(Transform::translation(dx, dy), |ctx| {
                    assert_eq!(ctx.snap_rect_to_pixels(bounds), bounds);
                    assert_eq!(ctx.snap_width_to_pixels(0.3), 0.3);
                });
                ctx.pop_transform();
            }
            assert_eq!(ctx.bounds(), bounds);
            assert_eq!(ctx.snap_rect_to_pixels(bounds), aligned);
        }
    }

    #[test]
    fn snapping_half_pixels_commutes_with_whole_pixel_moves_across_zero() {
        let mut ctx = PaintCtx::new(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::ZERO,
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        let r = Rect::new(0.5, 0.5, 5., 1.);
        let snapped = ctx.snap_rect_to_pixels(r);
        for step in -8..=8 {
            ctx.translate(Vector::new(step as f32, step as f32));
            assert_eq!(ctx.snap_rect_to_pixels(r), snapped);
            ctx.pop_transform();
        }
    }

    #[test]
    fn measure_and_paint_ctx_expose_dpi_info() {
        let dpi = DpiInfo::new(
            2.0,
            Some(192.0),
            sui_core::Size::new(320.0, 180.0),
            sui_core::Size::new(640.0, 360.0),
        );

        let measure = MeasureCtx::new(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::ZERO,
            dpi,
            std::sync::Arc::new(TextSystem::new()),
            std::sync::Arc::new(FontRegistry::new()),
            std::sync::Arc::new(ImageRegistry::new()),
        );
        let paint = PaintCtx::new(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            dpi,
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        let event = EventCtx::new(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            dpi,
            0.0,
            EventPhase::Target,
            None,
            HostServices::default(),
            CommandSender::new(),
        );

        assert_eq!(measure.dpi(), dpi);
        assert_eq!(paint.dpi(), dpi);
        assert_eq!(event.dpi(), dpi);
    }

    struct LabelWidget;

    impl Widget for LabelWidget {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> sui_core::Size {
            constraints.clamp(sui_core::Size::new(48.0, 20.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.2, 0.3, 0.4, 1.0));
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push(SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::Text,
                ctx.bounds(),
            ));
        }
    }

    #[test]
    fn scrolling_a_zoomed_child_moves_its_origin_in_parent_units() {
        let mut child = WidgetPod::new(BoundsLeaf);
        let mut ctx =
            ArrangeCtx::new_at(WindowId::new(1), WidgetId::new(2), DpiInfo::default(), 0.0);
        let bounds = Rect::new(20., 30., 90., 36.);
        let transform = Transform::scale(0.5, 0.5).then(Transform::translation(35., 40.));
        child.arrange_transformed(&mut ctx, bounds, transform);
        let delta = Vector::new(0., -96.);
        super::TranslateVisitor {
            delta,
            parent_transform: Transform::IDENTITY,
        }
        .visit(&mut child);
        assert_eq!(child.bounds(), bounds);
        assert_eq!(
            child
                .presentation_transform()
                .transform_rect_bbox(child.bounds()),
            transform.transform_rect_bbox(bounds).translate(delta)
        );
    }

    #[test]
    fn scrolling_through_identity_keeps_the_child_in_local_coordinates() {
        let mut child = WidgetPod::new(BoundsLeaf);
        let mut ctx = ArrangeCtx::new(WindowId::new(1), WidgetId::new(2), DpiInfo::default());
        let bounds = Rect::new(8.0, 4.0, 20.0, 10.0);
        child.arrange_transformed(&mut ctx, bounds, Transform::translation(0.0, 40.0));
        let parent = Transform::scale(2.0, 0.5);
        for y in [0.0, -40.0] {
            super::TranslateVisitor {
                delta: Vector::new(0.0, -40.0),
                parent_transform: parent,
            }
            .visit(&mut child);
            assert_eq!(child.bounds(), bounds);
            assert_eq!(
                child.presentation_transform(),
                Transform::translation(0.0, y).then(parent)
            );
        }
    }

    struct BoundsLeaf;

    impl Widget for BoundsLeaf {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.max
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_rect(
                Rect::new(10.0, 10.0, 80.0, 50.0),
                Color::rgba(0.2, 0.3, 0.4, 1.0),
            );
        }
    }

    struct BoundsWrapper {
        child: WidgetPod,
        clip: Option<Rect>,
        translation: Vector,
    }

    impl BoundsWrapper {
        fn new(child: impl Widget + 'static, clip: Option<Rect>, translation: Vector) -> Self {
            Self {
                child: WidgetPod::new(child),
                clip,
                translation,
            }
        }
    }

    impl Widget for BoundsWrapper {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.child.measure(ctx, constraints)
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            self.child.arrange(ctx, bounds);
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            if let Some(clip) = self.clip {
                ctx.push_clip_rect(clip);
            }
            if self.translation != Vector::ZERO {
                ctx.translate(self.translation);
            }

            self.child.paint(ctx);

            if self.translation != Vector::ZERO {
                ctx.pop_transform();
            }
            if self.clip.is_some() {
                ctx.pop_clip();
            }
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            visitor.visit(&self.child);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            visitor.visit(&mut self.child);
        }
    }

    #[test]
    fn event_ctx_tracks_widget_scoped_invalidations_and_focus() {
        let mut ctx = EventCtx::new(
            WindowId::new(1),
            WidgetId::new(2),
            Rect::new(8.0, 12.0, 24.0, 36.0),
            DpiInfo::default(),
            0.0,
            EventPhase::Target,
            None,
            HostServices::default(),
            CommandSender::new(),
        );

        ctx.request_measure();
        ctx.request_paint_rect(Rect::new(8.0, 12.0, 24.0, 36.0));
        ctx.request_transform();
        ctx.request_effect();
        ctx.request_visibility();
        ctx.request_animation_frame();
        ctx.request_focus();
        ctx.set_handled();

        assert!(ctx.is_handled());
        assert_eq!(ctx.bounds(), Rect::new(8.0, 12.0, 24.0, 36.0));
        assert_eq!(ctx.invalidations().len(), 5);
        assert_eq!(ctx.invalidations()[0].kind, InvalidationKind::Measure);
        assert_eq!(
            ctx.invalidations()[1].region,
            Some(Rect::new(8.0, 12.0, 24.0, 36.0))
        );
        assert_eq!(ctx.invalidations()[2].kind, InvalidationKind::Transform);
        assert_eq!(ctx.invalidations()[3].kind, InvalidationKind::Effect);
        assert_eq!(ctx.invalidations()[4].kind, InvalidationKind::Visibility);
        assert_eq!(
            ctx.take_wake_requests(),
            vec![WakeRequest::RequestAnimationFrame {
                target: WidgetId::new(2)
            }]
        );
    }

    #[test]
    fn request_animation_frame_enqueues_widget_for_next_frame() {
        let mut ctx = EventCtx::new(
            WindowId::new(4),
            WidgetId::new(9),
            Rect::new(0.0, 0.0, 20.0, 10.0),
            DpiInfo::default(),
            16.0,
            EventPhase::Target,
            None,
            HostServices::default(),
            CommandSender::new(),
        );

        ctx.request_animation_frame();

        assert_eq!(
            ctx.take_wake_requests(),
            vec![WakeRequest::RequestAnimationFrame {
                target: WidgetId::new(9)
            }]
        );
    }

    struct CountingChild {
        measures: Rc<Cell<u32>>,
    }

    impl Widget for CountingChild {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> sui_core::Size {
            self.measures.set(self.measures.get() + 1);
            constraints.clamp(sui_core::Size::new(10.0, 10.0))
        }
    }

    struct PassthroughParent {
        child: WidgetPod,
    }

    impl Widget for PassthroughParent {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> sui_core::Size {
            self.child.measure(ctx, constraints)
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            visitor.visit(&self.child);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            visitor.visit(&mut self.child);
        }
    }

    fn scoped_measure_ctx(root_id: WidgetId, scope: MeasureScope) -> MeasureCtx {
        MeasureCtx::new_scoped_at(
            WindowId::new(1),
            root_id,
            Rect::ZERO,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
            Rc::new(scope),
            0.0,
        )
    }

    #[test]
    fn scalar_probes_preserve_final_state_and_have_bounded_storage() {
        struct Probe {
            calls: Rc<Cell<u32>>,
            width: Rc<Cell<f32>>,
        }
        impl Widget for Probe {
            fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.calls.set(self.calls.get() + 1);
                self.width.set(constraints.max.width);
                constraints.clamp(Size::new(30.0, 10.0))
            }
        }
        let calls = Rc::new(Cell::new(0));
        let width = Rc::new(Cell::new(0.0));
        let mut pod = WidgetPod::new(Probe {
            calls: calls.clone(),
            width: width.clone(),
        });
        let root = WidgetId::new(u64::MAX);
        let constraint = |width| Constraints::tight(Size::new(width, 10.0));
        let mut clean = scoped_measure_ctx(root, MeasureScope::default());
        pod.probe_measure(&mut clean, constraint(10.0));
        pod.probe_measure(&mut clean, constraint(20.0));
        pod.measure(&mut clean, constraint(100.0));
        let before = calls.get();
        assert_eq!(pod.probe_measure(&mut clean, constraint(10.0)).width, 10.0);
        pod.measure(&mut clean, constraint(100.0));
        assert_eq!(calls.get(), before);
        assert_eq!(width.get(), 100.0);
        assert_eq!(pod.measured_size().width, 100.0);
        pod.probe_measure(&mut clean, constraint(30.0));
        pod.probe_measure(&mut clean, constraint(40.0));
        pod.probe_measure(&mut clean, constraint(50.0));
        pod.probe_measure(&mut clean, constraint(10.0)); // oldest entry was evicted
        assert_eq!(calls.get(), before + 4);
        assert_eq!(
            pod.probe_cache
                .as_ref()
                .unwrap()
                .measurements
                .iter()
                .flatten()
                .count(),
            4
        );
    }

    #[test]
    fn size_only_hooks_require_explicit_forwarding_and_final_commit() {
        struct Leaf {
            queries: Rc<Cell<u32>>,
            commits: Rc<Cell<u32>>,
            width: Rc<Cell<f32>>,
        }
        impl Widget for Leaf {
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.queries.set(self.queries.get() + 1);
                c.clamp(Size::new(20.0, 10.0))
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.commits.set(self.commits.get() + 1);
                self.width.set(c.max.width);
                c.clamp(Size::new(20.0, 10.0))
            }
        }
        struct Forwarder(WidgetPod);
        impl Widget for Forwarder {
            fn measure_size(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.probe_measure(ctx, c)
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.measure(ctx, c);
                self.0.measured_size()
            }
        }
        let queries = Rc::new(Cell::new(0));
        let commits = Rc::new(Cell::new(0));
        let width = Rc::new(Cell::new(0.0));
        let mut pod = WidgetPod::new(Forwarder(WidgetPod::new(Leaf {
            queries: queries.clone(),
            commits: commits.clone(),
            width: width.clone(),
        })));
        let mut ctx = scoped_measure_ctx(WidgetId::new(u64::MAX), MeasureScope::default());
        let c = Constraints::tight(Size::new(100.0, 10.0));
        assert_eq!(pod.probe_measure(&mut ctx, c), c.max);
        assert_eq!(queries.get(), 1);
        assert_eq!(commits.get(), 0);
        assert_eq!(width.get(), 0.0);
        assert_eq!(pod.measure(&mut ctx, c), c.max);
        assert_eq!(
            commits.get(),
            1,
            "a size probe cannot satisfy final measurement"
        );
        pod.probe_measure(&mut ctx, Constraints::tight(Size::new(50.0, 10.0)));
        pod.measure(&mut ctx, c);
        assert_eq!(commits.get(), 2);
        assert_eq!(width.get(), 100.0);
    }

    #[test]
    fn natural_width_reuse_requires_an_opt_in_and_a_current_full_probe() {
        use sui_layout::{Axis, IntrinsicSize};

        struct Row {
            fixed: bool,
            intrinsic_calls: Rc<Cell<usize>>,
            commits: Rc<Cell<usize>>,
        }
        impl Widget for Row {
            fn intrinsic_width_is_natural(&self) -> bool {
                self.fixed
            }
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(80.0, 24.0))
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.commits.set(self.commits.get() + 1);
                self.measure_size(ctx, c)
            }
            fn intrinsic_size(
                &mut self,
                _: &mut MeasureCtx,
                axis: Axis,
                cross: f32,
            ) -> IntrinsicSize {
                self.intrinsic_calls.set(self.intrinsic_calls.get() + 1);
                if axis == Axis::Horizontal {
                    IntrinsicSize::new(
                        if self.fixed && cross == 24.0 {
                            80.0
                        } else {
                            12.0
                        },
                        80.0,
                    )
                } else {
                    IntrinsicSize::fixed(24.0)
                }
            }
        }
        for fixed in [true, false] {
            let intrinsic_calls = Rc::new(Cell::new(0));
            let commits = Rc::new(Cell::new(0));
            let mut row = WidgetPod::new(Row {
                fixed,
                intrinsic_calls: intrinsic_calls.clone(),
                commits: commits.clone(),
            });
            let root = WidgetId::new(u64::MAX);
            let mut ctx = scoped_measure_ctx(root, MeasureScope::default());
            let c = Constraints::UNBOUNDED;
            let natural = row.probe_measure(&mut ctx, c);
            let width = row.intrinsic_size(&mut ctx, Axis::Horizontal, natural.height);
            assert_eq!(width.minimum, if fixed { 80.0 } else { 12.0 });
            let initial = usize::from(!fixed);
            assert_eq!(intrinsic_calls.get(), initial);
            assert_eq!(row.measure(&mut ctx, c), natural);
            assert_eq!(commits.get(), 1);
            assert_eq!(
                row.intrinsic_size(&mut ctx, Axis::Horizontal, 10.0).minimum,
                12.0
            );
            assert_eq!(
                row.intrinsic_size(&mut ctx, Axis::Vertical, 24.0).natural,
                24.0
            );
            assert_eq!(intrinsic_calls.get(), initial + 2);

            let mut dirty = scoped_measure_ctx(root, MeasureScope::force_all());
            row.probe_measure_axis(&mut dirty, c, Axis::Horizontal);
            row.intrinsic_size(&mut dirty, Axis::Horizontal, natural.height);
            assert_eq!(intrinsic_calls.get(), initial + 3);
        }
    }

    #[test]
    fn height_only_probe_reuse_is_opt_in_and_does_not_cross_widget_lifetimes() {
        struct Probe {
            calls: Rc<Cell<u32>>,
            width: f32,
            clamp_height: bool,
        }
        impl Widget for Probe {
            fn clamps_probe_height(&self) -> bool {
                self.clamp_height
            }
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.calls.set(self.calls.get() + 1);
                c.clamp(Size::new(self.width, 20.0))
            }
        }
        let mut ctx = scoped_measure_ctx(WidgetId::new(u64::MAX), MeasureScope::default());
        for (width, clamp_height) in [(80.0, true), (20.0, false), (40.0, true)] {
            let calls = Rc::new(Cell::new(0));
            let mut pod = WidgetPod::new(Probe {
                calls: calls.clone(),
                width,
                clamp_height,
            });
            assert_eq!(
                pod.probe_measure(&mut ctx, Constraints::UNBOUNDED),
                Size::new(width, 20.0)
            );
            let c = Constraints::new(Size::ZERO, Size::new(f32::INFINITY, 10.0));
            assert_eq!(pod.probe_measure(&mut ctx, c), Size::new(width, 10.0));
            assert_eq!(calls.get(), if clamp_height { 1 } else { 2 });
            let narrower = Constraints::new(Size::ZERO, Size::new(8.0, 10.0));
            assert_eq!(pod.probe_measure(&mut ctx, narrower), narrower.max);
            assert_eq!(calls.get(), if clamp_height { 2 } else { 3 });
        }
    }

    #[test]
    fn flex_axis_and_size_probes_share_only_a_current_natural_height() {
        use sui_layout::Axis;
        struct Label(Rc<Cell<usize>>);
        impl Widget for Label {
            fn prefers_natural_height_probe(&self) -> bool {
                true
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.set(self.0.get() + 1);
                c.clamp(Size::new(90.0, 30.0))
            }
        }
        let calls = Rc::new(Cell::new(0));
        let mut child = WidgetPod::new(Label(calls.clone()));
        let root = WidgetId::new(u64::MAX);
        let mut ctx = scoped_measure_ctx(root, MeasureScope::default());
        let small = Constraints::new(Size::ZERO, Size::new(60.0, 12.0));
        let tall = Constraints::new(Size::new(0.0, 35.0), Size::new(60.0, 40.0));
        assert_eq!(
            child.probe_measure_axis(&mut ctx, small, Axis::Vertical),
            12.0
        );
        assert_eq!(
            child.probe_measure_axis(&mut ctx, tall, Axis::Horizontal),
            60.0
        );
        assert_eq!(child.probe_measure(&mut ctx, tall), Size::new(60.0, 35.0));
        assert_eq!(calls.get(), 1);
        assert_eq!(child.measure(&mut ctx, small), small.max);
        assert_eq!(calls.get(), 2);
        let mut dirty = scoped_measure_ctx(root, MeasureScope::force_all());
        assert_eq!(child.probe_measure(&mut dirty, tall), Size::new(60.0, 35.0));
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn default_size_hook_preserves_stateful_child_measure_contract() {
        struct Leaf(Rc<Cell<f32>>);
        impl Widget for Leaf {
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                Size::new(c.max.width, 10.0)
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.set(c.max.width);
                Size::new(c.max.width, 10.0)
            }
        }
        struct Legacy {
            child: WidgetPod,
            width: Rc<Cell<f32>>,
        }
        impl Widget for Legacy {
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.child.measure(ctx, c);
                // Custom containers can consume state committed by child.measure.
                Size::new(self.width.get(), 10.0)
            }
        }
        let width = Rc::new(Cell::new(0.0));
        let mut pod = WidgetPod::new(Legacy {
            child: WidgetPod::new(Leaf(width.clone())),
            width: width.clone(),
        });
        let mut ctx = scoped_measure_ctx(WidgetId::new(u64::MAX), MeasureScope::default());
        let c = |width| Constraints::new(Size::ZERO, Size::new(width, 20.0));
        assert_eq!(pod.probe_measure(&mut ctx, c(100.0)).width, 100.0);
        assert_eq!(pod.probe_measure(&mut ctx, c(200.0)).width, 200.0);
        assert_eq!(pod.probe_measure(&mut ctx, c(100.0)).width, 100.0);
        assert_eq!(pod.measure(&mut ctx, c(100.0)).width, 100.0);
        assert_eq!(width.get(), 100.0);
    }

    #[test]
    fn axis_queries_are_distinct_and_invalidate_with_the_window_context() {
        use sui_layout::Axis;
        struct Leaf(Rc<Cell<u32>>, Rc<Cell<f32>>);
        impl Widget for Leaf {
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.set(self.0.get() + 1);
                c.clamp(Size::new(self.1.get(), 13.0))
            }
        }
        let calls = Rc::new(Cell::new(0));
        let value = Rc::new(Cell::new(27.0));
        let mut pod = WidgetPod::new(Leaf(calls.clone(), value.clone()));
        let shared = crate::measure_cache::MeasureQueryCache::shared();
        let root = WidgetId::new(u64::MAX);
        let mut ctx = scoped_measure_ctx(root, MeasureScope::default());
        ctx.set_query_cache(shared.clone());
        let c = Constraints::new(Size::ZERO, Size::new(100.0, 100.0));
        for width in 100..110 {
            let c = Constraints::new(Size::ZERO, Size::new(width as f32, 100.0));
            assert_eq!(pod.probe_measure_axis(&mut ctx, c, Axis::Horizontal), 27.0);
            assert_eq!(pod.probe_measure_axis(&mut ctx, c, Axis::Vertical), 13.0);
            assert_eq!(pod.probe_measure(&mut ctx, c), Size::new(27.0, 13.0));
        }
        let before = calls.get();
        assert_eq!(pod.probe_measure_axis(&mut ctx, c, Axis::Horizontal), 27.0);
        assert_eq!(pod.probe_measure_axis(&mut ctx, c, Axis::Vertical), 13.0);
        assert_eq!(pod.probe_measure(&mut ctx, c), Size::new(27.0, 13.0));
        assert_eq!(
            calls.get(),
            before,
            "overflow hits must preserve query kind"
        );
        assert_eq!(pod.measure(&mut ctx, c), Size::new(27.0, 13.0));
        assert_eq!(calls.get(), before + 1, "axis hits cannot commit layout");
        value.set(41.0);
        shared.borrow_mut().invalidate_context();
        let mut next = scoped_measure_ctx(root, MeasureScope::default());
        next.set_query_cache(shared);
        assert_eq!(pod.probe_measure_axis(&mut next, c, Axis::Horizontal), 41.0);
        assert_eq!(pod.measure(&mut next, c), Size::new(41.0, 13.0));
    }

    #[test]
    fn overflow_probes_keep_local_answers_and_the_latest_natural_width() {
        struct Leaf(Rc<Cell<usize>>);
        impl Widget for Leaf {
            fn intrinsic_width_is_natural(&self) -> bool {
                true
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.set(self.0.get() + 1);
                c.clamp(Size::new(90.0, 12.0))
            }
        }
        let calls = Rc::new(Cell::new(0));
        let mut child = WidgetPod::new(Leaf(calls.clone()));
        let shared = crate::measure_cache::MeasureQueryCache::shared();
        let mut ctx = scoped_measure_ctx(WidgetId::new(u64::MAX), MeasureScope::default());
        ctx.set_query_cache(shared.clone());
        let width = |n: f32| Constraints::new(Size::ZERO, Size::new(n, f32::INFINITY));
        for n in [f32::INFINITY, 10.0, 20.0, 30.0, 40.0, 50.0] {
            child.probe_measure(&mut ctx, width(n));
        }
        let revision = child.probe_cache.as_ref().unwrap().revision;
        let id = child.id();
        let in_window = |n| {
            let key = crate::measure_cache::QueryKey::new(id, revision, width(n)).unwrap();
            let mut window = shared.borrow_mut();
            let context = window.context();
            window.get(context, &key).is_some()
        };
        assert!(in_window(f32::INFINITY));
        assert!(
            !in_window(50.0),
            "resident queries do not need a shared copy"
        );
        let natural = child.probe_measure(&mut ctx, Constraints::UNBOUNDED);
        assert_eq!(
            child.intrinsic_size(&mut ctx, sui_layout::Axis::Horizontal, natural.height),
            sui_layout::IntrinsicSize::fixed(90.0)
        );
        for _ in 0..3 {
            for n in [10.0, 20.0, 30.0, 40.0, 50.0, f32::INFINITY] {
                assert_eq!(child.probe_measure(&mut ctx, width(n)).width, n.min(90.0));
            }
        }
        assert!(
            !in_window(30.0),
            "a sweep should leave local queries resident"
        );
        assert_eq!(calls.get(), 6);
    }

    #[test]
    fn window_query_cache_reuses_evicted_local_entries_and_respects_all_invalidations() {
        struct Leaf(Rc<Cell<f32>>, Rc<Cell<u32>>);
        impl Widget for Leaf {
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.1.set(self.1.get() + 1);
                c.clamp(Size::new(self.0.get(), 10.0))
            }
        }
        let value = Rc::new(Cell::new(20.0));
        let calls = Rc::new(Cell::new(0));
        let mut pod = WidgetPod::new(Leaf(value.clone(), calls.clone()));
        let shared = crate::measure_cache::MeasureQueryCache::shared();
        let root = WidgetId::new(u64::MAX);
        let mut clean = scoped_measure_ctx(root, MeasureScope::default());
        clean.set_query_cache(shared.clone());
        let constraint = |width| Constraints::new(Size::ZERO, Size::new(width, 20.0));
        for width in 100..104 {
            pod.probe_measure(&mut clean, constraint(width as f32));
        }
        for width in 100..104 {
            let key = crate::measure_cache::QueryKey::new(
                pod.id(),
                pod.probe_cache.as_ref().unwrap().revision,
                constraint(width as f32),
            )
            .unwrap();
            let mut window = shared.borrow_mut();
            let context = window.context();
            assert!(
                window.get(context, &key).is_none(),
                "small query sets should stay in the local cache"
            );
        }
        for width in 104..110 {
            pod.probe_measure(&mut clean, constraint(width as f32));
        }
        let before = calls.get();
        assert_eq!(pod.probe_measure(&mut clean, constraint(100.0)).width, 20.0);
        assert_eq!(
            calls.get(),
            before,
            "the window cache should survive local eviction"
        );
        value.set(30.0);
        let mut dirty = scoped_measure_ctx(
            root,
            MeasureScope::scoped(HashSet::from([pod.id()]), HashSet::new()),
        );
        dirty.set_query_cache(shared.clone());
        assert_eq!(pod.probe_measure(&mut dirty, constraint(100.0)).width, 30.0);
        pod.measure(&mut clean, constraint(100.0));
        value.set(40.0);
        shared.borrow_mut().invalidate_context(); // Pod not visited during invalidation.
        clean.set_query_cache(shared.clone()); // Start a pass in the new context.
        assert_eq!(pod.measure(&mut clean, constraint(100.0)).width, 40.0);
        let mut external =
            MeasureCtx::with_layout(clean.window_id(), root, Rect::ZERO, clean.layout().clone());
        value.set(50.0);
        assert_eq!(
            pod.probe_measure(&mut external, constraint(100.0)).width,
            50.0
        );
        value.set(60.0);
        assert_eq!(
            pod.probe_measure(&mut external, constraint(100.0)).width,
            60.0
        );
        assert_eq!(pod.probe_measure(&mut clean, constraint(100.0)).width, 60.0);
        // Crossing into another window/context also invalidates committed state.
        let mut other = scoped_measure_ctx(root, MeasureScope::default());
        other.set_query_cache(crate::measure_cache::MeasureQueryCache::shared());
        value.set(70.0);
        assert_eq!(pod.measure(&mut other, constraint(100.0)).width, 70.0);
    }

    #[test]
    fn probe_invalidation_discards_all_constraints_and_preserves_forced_callbacks() {
        struct Probe(Rc<Cell<u32>>);
        impl Widget for Probe {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.0.set(self.0.get() + 1);
                ctx.request_paint();
                ctx.request_animation_frame();
                constraints.clamp(Size::new(self.0.get() as f32, 10.0))
            }
        }
        let calls = Rc::new(Cell::new(0));
        let mut pod = WidgetPod::new(Probe(calls.clone()));
        let root = WidgetId::new(u64::MAX);
        let a = Constraints::new(Size::ZERO, Size::new(100.0, 10.0));
        let b = Constraints::new(Size::ZERO, Size::new(200.0, 10.0));
        let mut initial = scoped_measure_ctx(root, MeasureScope::force_all());
        pod.probe_measure(&mut initial, a);
        pod.probe_measure(&mut initial, b);
        let mut dirty = scoped_measure_ctx(
            root,
            MeasureScope::scoped(HashSet::from([pod.id()]), HashSet::new()),
        );
        pod.probe_measure(&mut dirty, a);
        pod.measure(&mut dirty, a);
        pod.measure(&mut dirty, a);
        assert_eq!(
            calls.get(),
            5,
            "forced ordinary callbacks must still execute"
        );
        assert_eq!(dirty.invalidations.len(), 3);
        assert_eq!(dirty.wake_requests.len(), 3);
        let mut clean = scoped_measure_ctx(root, MeasureScope::default());
        pod.probe_measure(&mut clean, b);
        assert_eq!(
            calls.get(),
            6,
            "an unqueried constraint survived invalidation"
        );
        let mut subtree = scoped_measure_ctx(
            root,
            MeasureScope::scoped(HashSet::new(), HashSet::from([root])),
        );
        pod.probe_measure(&mut subtree, b);
        assert_eq!(calls.get(), 7);
        let mut resized = scoped_measure_ctx(root, MeasureScope::force_all());
        pod.probe_measure(&mut resized, b);
        assert_eq!(calls.get(), 8);
    }

    #[test]
    fn external_measure_context_keeps_full_measure_semantics_when_reused() {
        struct Leaf(Rc<Cell<f32>>);
        impl Widget for Leaf {
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(self.0.get(), 10.0))
            }
        }
        struct Parent(WidgetPod);
        impl Widget for Parent {
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                let natural = self.0.probe_measure(ctx, Constraints::UNBOUNDED);
                self.0.measure(ctx, c);
                c.clamp(natural)
            }
        }
        let value = Rc::new(Cell::new(20.0));
        let mut pod = WidgetPod::new(Parent(WidgetPod::new(Leaf(value.clone()))));
        let root = WidgetId::new(u64::MAX);
        let template = scoped_measure_ctx(root, MeasureScope::force_all());
        let mut ctx = MeasureCtx::with_layout(
            template.window_id(),
            root,
            Rect::ZERO,
            template.layout().clone(),
        );
        let constraints = Constraints::new(Size::ZERO, Size::new(100.0, 20.0));
        assert_eq!(pod.measure(&mut ctx, constraints).width, 20.0);
        value.set(40.0);
        assert_eq!(pod.measure(&mut ctx, constraints).width, 40.0);
    }

    #[test]
    fn dirty_probes_reuse_results_within_a_pass_but_final_measurement_still_executes() {
        let calls = Rc::new(Cell::new(0));
        let mut pod = WidgetPod::new(CountingChild {
            measures: calls.clone(),
        });
        let root = WidgetId::new(u64::MAX);
        let constraints = Constraints::tight(Size::new(100.0, 10.0));
        let mut pass = scoped_measure_ctx(root, MeasureScope::force_all());
        pod.probe_measure(&mut pass, constraints);
        pod.probe_measure(&mut pass, constraints);
        assert_eq!(calls.get(), 1);
        pod.measure(&mut pass, constraints);
        pod.measure(&mut pass, constraints);
        assert_eq!(calls.get(), 3);
        pod.intrinsic_size(&mut pass, sui_layout::Axis::Horizontal, 10.0);
        pod.intrinsic_size(&mut pass, sui_layout::Axis::Horizontal, 10.0);
        assert_eq!(calls.get(), 4);
        let mut next = scoped_measure_ctx(root, MeasureScope::force_all());
        pod.probe_measure(&mut next, constraints);
        assert_eq!(
            calls.get(),
            5,
            "a new dirty pass must invalidate the previous queries"
        );
    }

    #[test]
    fn intrinsic_cache_keys_include_axis_and_cross_extent() {
        struct Probe(Rc<Cell<u32>>);
        impl Widget for Probe {
            fn intrinsic_size(
                &mut self,
                _: &mut MeasureCtx,
                axis: sui_layout::Axis,
                cross: f32,
            ) -> sui_layout::IntrinsicSize {
                self.0.set(self.0.get() + 1);
                let offset = if axis == sui_layout::Axis::Horizontal {
                    1.0
                } else {
                    2.0
                };
                sui_layout::IntrinsicSize::fixed(cross + offset)
            }
        }
        let calls = Rc::new(Cell::new(0));
        let mut pod = WidgetPod::new(Probe(calls.clone()));
        let root = WidgetId::new(u64::MAX);
        let mut clean = scoped_measure_ctx(root, MeasureScope::default());
        for _ in 0..2 {
            assert_eq!(
                pod.intrinsic_size(&mut clean, sui_layout::Axis::Horizontal, 10.0)
                    .natural,
                11.0
            );
            assert_eq!(
                pod.intrinsic_size(&mut clean, sui_layout::Axis::Vertical, 10.0)
                    .natural,
                12.0
            );
        }
        assert_eq!(calls.get(), 2);
        assert_eq!(
            pod.intrinsic_size(&mut clean, sui_layout::Axis::Horizontal, 20.0)
                .natural,
            21.0
        );
        assert_eq!(calls.get(), 3);
        let mut dirty = scoped_measure_ctx(
            root,
            MeasureScope::scoped(HashSet::from([pod.id()]), HashSet::new()),
        );
        pod.measure(&mut dirty, Constraints::tight(Size::new(10.0, 10.0)));
        pod.intrinsic_size(&mut clean, sui_layout::Axis::Vertical, 10.0);
        assert_eq!(
            calls.get(),
            4,
            "ordinary dirty measurement must also clear intrinsic probes"
        );
    }

    #[test]
    fn intrinsic_probe_cannot_leave_a_cached_final_layout_in_the_wrong_state() {
        struct StatefulMeasure(Rc<Cell<f32>>);
        impl Widget for StatefulMeasure {
            fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.0.set(constraints.max.width);
                constraints.clamp(Size::new(20.0, 20.0))
            }
        }
        let committed_width = Rc::new(Cell::new(0.0));
        let mut pod = WidgetPod::new(StatefulMeasure(committed_width.clone()));
        let root = WidgetId::new(u64::MAX);
        let final_constraints = Constraints::tight(Size::new(100.0, 20.0));
        let mut initial = scoped_measure_ctx(root, MeasureScope::force_all());
        pod.measure(&mut initial, final_constraints);
        let mut clean =
            scoped_measure_ctx(root, MeasureScope::scoped(HashSet::new(), HashSet::new()));
        pod.intrinsic_size(&mut clean, sui_layout::Axis::Horizontal, 20.0);
        pod.measure(&mut clean, final_constraints);
        assert_eq!(
            committed_width.get(),
            100.0,
            "a scalar cache hit did not restore the final layout state"
        );
    }

    #[test]
    fn retaining_child_measurements_only_relaxes_the_parents_own_invalidation() {
        struct RetainingParent(WidgetPod);
        impl Widget for RetainingParent {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                ctx.retain_child_measurements();
                self.0.probe_measure(ctx, constraints);
                self.0.measure(ctx, constraints)
            }
        }
        let calls = Rc::new(Cell::new(0));
        let child = WidgetPod::new(CountingChild {
            measures: calls.clone(),
        });
        let child_id = child.id();
        let mut parent = WidgetPod::new(RetainingParent(child));
        let parent_id = parent.id();
        let root = WidgetId::new(u64::MAX);
        let mut measure = |scope, width| {
            calls.set(0);
            let mut ctx = scoped_measure_ctx(root, scope);
            parent.measure(&mut ctx, Constraints::tight(Size::new(width, 10.0)));
            calls.get()
        };
        let local = || MeasureScope::scoped([parent_id].into(), [parent_id].into());
        assert_eq!(measure(MeasureScope::force_all(), 100.0), 2);
        assert_eq!(
            measure(local(), 100.0),
            0,
            "reuse both the probe and the committed size"
        );
        assert_eq!(measure(local(), 80.0), 2, "width changed");
        let both = MeasureScope::scoped([parent_id, child_id].into(), [parent_id, child_id].into());
        assert_eq!(measure(both, 80.0), 2, "the child is independently dirty");
        let ancestor = MeasureScope::scoped([root].into(), [root].into());
        assert_eq!(measure(ancestor, 80.0), 2, "an ancestor forces the subtree");
        assert_eq!(measure(MeasureScope::force_all(), 80.0), 2);
    }

    #[test]
    fn measure_cache_skips_clean_subtrees_and_forces_changed_ones() {
        let measures = Rc::new(Cell::new(0u32));
        let child = WidgetPod::new(CountingChild {
            measures: Rc::clone(&measures),
        });
        let mut parent = WidgetPod::new(PassthroughParent { child });
        let parent_id = parent.id();
        let outside = WidgetId::new(u64::MAX);
        let constraints = Constraints::tight(sui_core::Size::new(10.0, 10.0));

        // 1. First pass (force_all) measures everything, populating caches.
        let mut ctx = scoped_measure_ctx(outside, MeasureScope::force_all());
        parent.measure(&mut ctx, constraints);
        assert_eq!(measures.get(), 1, "initial pass must measure the child");

        // 2. A pass where nothing is dirty short-circuits the clean parent before
        //    it ever recurses, so the child is not re-measured.
        let mut ctx = scoped_measure_ctx(
            outside,
            MeasureScope::scoped(HashSet::new(), HashSet::new()),
        );
        parent.measure(&mut ctx, constraints);
        assert_eq!(measures.get(), 1, "clean subtree must be skipped");

        // 3. Re-measuring only the parent (ancestor) without marking it a subtree
        //    root recomputes the parent but lets the clean child short-circuit.
        let mut dirty = HashSet::new();
        dirty.insert(parent_id);
        let mut ctx = scoped_measure_ctx(outside, MeasureScope::scoped(dirty, HashSet::new()));
        parent.measure(&mut ctx, constraints);
        assert_eq!(
            measures.get(),
            1,
            "ancestor-only re-measure must not force the subtree"
        );

        // 4. Marking the parent a subtree root forces its whole subtree to
        //    re-measure even though the child was never individually invalidated.
        //    This is the case that the popover/stack-surface regression needed.
        let mut dirty = HashSet::new();
        dirty.insert(parent_id);
        let mut roots = HashSet::new();
        roots.insert(parent_id);
        let mut ctx = scoped_measure_ctx(outside, MeasureScope::scoped(dirty, roots));
        parent.measure(&mut ctx, constraints);
        assert_eq!(
            measures.get(),
            2,
            "a changed widget must force its descendants to re-measure"
        );
    }

    #[test]
    fn widget_pod_merges_child_measure_arrange_paint_and_semantics() {
        let mut pod = WidgetPod::new(LabelWidget);
        pod.set_bounds(Rect::new(4.0, 6.0, 0.0, 0.0));

        let mut measure = measure_ctx(WindowId::new(3), WidgetId::new(4));
        let size = pod.measure(
            &mut measure,
            Constraints::tight(sui_core::Size::new(64.0, 32.0)),
        );
        let mut arrange = ArrangeCtx::new(WindowId::new(3), WidgetId::new(4), DpiInfo::default());
        pod.arrange(&mut arrange, Rect::new(4.0, 6.0, 64.0, 32.0));

        let mut paint = PaintCtx::new(
            WindowId::new(3),
            WidgetId::new(4),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        pod.paint(&mut paint);

        let mut semantics = SemanticsCtx::new(
            WindowId::new(3),
            WidgetId::new(4),
            WidgetId::new(4),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
        );
        pod.semantics(&mut semantics);

        assert_eq!(size, sui_core::Size::new(64.0, 32.0));
        assert_eq!(pod.bounds(), Rect::new(4.0, 6.0, 64.0, 32.0));
        assert_eq!(paint.scene().commands().len(), 1);
        assert!(matches!(
            paint.scene().commands()[0],
            SceneCommand::FillRect { .. }
        ));
        assert_eq!(semantics.nodes().len(), 1);
    }

    #[test]
    fn shared_origin_moves_flat_content_and_detaches_on_reparenting() {
        struct Content {
            child: WidgetPod,
            zoom: bool,
            calls: Rc<std::cell::Cell<usize>>,
        }
        impl Widget for Content {
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.calls.set(self.calls.get() + 1);
                if self.zoom {
                    self.child.arrange_transformed(
                        ctx,
                        Rect::from_origin_size(Point::ZERO, bounds.size),
                        Transform::scale(0.5, 0.5)
                            .then(Transform::translation_vector(bounds.origin.to_vector())),
                    );
                } else {
                    self.child.arrange(ctx, bounds);
                }
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                visitor.visit(&self.child);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                visitor.visit(&mut self.child);
            }
        }
        struct CheckChild(Rect);
        impl WidgetPodVisitor for CheckChild {
            fn visit(&mut self, child: &WidgetPod) {
                let actual = child
                    .layout_state
                    .presentation_transform
                    .transform_rect_bbox(child.bounds());
                assert_eq!(actual, self.0);
            }
        }
        let mut ctx = ArrangeCtx::new_scoped_at(
            WindowId::new(1),
            WidgetId::new(2),
            DpiInfo::default(),
            0.0,
            Rc::new(super::ArrangeScope::scoped(Default::default())),
        );
        for zoom in [false, true] {
            let calls = Rc::new(std::cell::Cell::new(0));
            let mut pod = WidgetPod::new(Content {
                child: WidgetPod::new(BoundsLeaf),
                zoom,
                calls: calls.clone(),
            });
            let bounds = |y| Rect::new(10.0, y, 32.0, 80.0);
            let child = |y| {
                if zoom {
                    Rect::new(10.0, y, 16.0, 40.0)
                } else {
                    bounds(y)
                }
            };
            for y in [0.0, -25.5, -10.25] {
                pod.arrange_scroll_content(&mut ctx, bounds(y));
                assert_eq!(pod.bounds(), bounds(y));
                pod.visit_children(&mut CheckChild(child(y)));
            }
            assert_eq!(calls.get(), if zoom { 3 } else { 1 });
            // The new parent can have the same bounds. Drop the old space
            // even in that case, then translate the subtree normally.
            pod.arrange(&mut ctx, bounds(-10.25));
            assert!(matches!(pod.parent_space, super::ParentSpace::Flat));
            pod.arrange(&mut ctx, bounds(16.0));
            pod.visit_children(&mut CheckChild(child(16.0)));
            assert_eq!(calls.get(), if zoom { 5 } else { 3 });
        }
    }

    #[test]
    fn remeasured_subtree_arranges_children_outside_the_dirty_scope() {
        let window_id = WindowId::new(1);
        let parent_id = WidgetId::new(2);
        struct ArrangedBounds(Rc<std::cell::Cell<Rect>>);
        impl Widget for ArrangedBounds {
            fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
                constraints.max
            }
            fn arrange(&mut self, _: &mut ArrangeCtx, bounds: Rect) {
                self.0.set(bounds);
            }
        }
        let actual = Rc::new(std::cell::Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)));
        let mut pod = WidgetPod::new(BoundsWrapper::new(
            ArrangedBounds(actual.clone()),
            None,
            Vector::ZERO,
        ));
        let mut measure = measure_ctx(window_id, parent_id);
        pod.measure(&mut measure, Constraints::tight(Size::new(100.0, 80.0)));
        let mut arrange = ArrangeCtx::new(window_id, parent_id, DpiInfo::default());
        pod.arrange(&mut arrange, Rect::new(0.0, 0.0, 100.0, 80.0));
        // A splitter measures this clean sibling with new constraints. Its own
        // ID is deliberately absent from the scoped arrangement invalidation.
        pod.measure(&mut measure, Constraints::tight(Size::new(180.0, 80.0)));
        let mut arrange = ArrangeCtx::new_scoped_at(
            window_id,
            parent_id,
            DpiInfo::default(),
            0.0,
            Rc::new(super::ArrangeScope::scoped(
                [parent_id].into_iter().collect(),
            )),
        );
        pod.arrange(&mut arrange, Rect::new(0.0, 0.0, 180.0, 80.0));
        struct BoundsVisitor(Vec<Rect>);
        impl WidgetPodVisitor for BoundsVisitor {
            fn visit(&mut self, child: &WidgetPod) {
                self.0.push(child.bounds());
            }
        }
        let mut visitor = BoundsVisitor(Vec::new());
        pod.visit_children(&mut visitor);
        assert_eq!(visitor.0, vec![Rect::new(0.0, 0.0, 180.0, 80.0)]);
        assert_eq!(actual.get(), Rect::new(0.0, 0.0, 180.0, 80.0));
    }

    #[test]
    fn single_child_wraps_measure_arrange_and_visitation() {
        struct CaptureVisitor {
            ids: Vec<WidgetId>,
        }

        impl WidgetPodVisitor for CaptureVisitor {
            fn visit(&mut self, child: &WidgetPod) {
                self.ids.push(child.id());
            }
        }

        impl WidgetPodMutVisitor for CaptureVisitor {
            fn visit(&mut self, child: &mut WidgetPod) {
                self.ids.push(child.id());
            }
        }

        let mut child = SingleChild::new(LabelWidget);
        let mut measure = measure_ctx(WindowId::new(7), WidgetId::new(8));
        let size = child.measure(
            &mut measure,
            Constraints::tight(sui_core::Size::new(80.0, 24.0)),
        );
        let mut arrange = ArrangeCtx::new(WindowId::new(7), WidgetId::new(8), DpiInfo::default());
        child.arrange(&mut arrange, Rect::new(12.0, 18.0, 80.0, 24.0));

        let mut visitor = CaptureVisitor { ids: Vec::new() };
        child.visit_children(&mut visitor);
        child.visit_children_mut(&mut visitor);

        assert_eq!(size, sui_core::Size::new(80.0, 24.0));
        assert_eq!(child.child().bounds(), Rect::new(12.0, 18.0, 80.0, 24.0));
        assert_eq!(visitor.ids, vec![child.child().id(), child.child().id()]);
    }

    #[test]
    fn widget_children_bulk_paint_and_semantics_delegate_to_all_children() {
        let mut children = WidgetChildren::with_capacity(2);
        children.push(LabelWidget);
        children.push(LabelWidget);

        let mut measure = measure_ctx(WindowId::new(9), WidgetId::new(10));
        children.measure_child(
            0,
            &mut measure,
            Constraints::tight(sui_core::Size::new(40.0, 18.0)),
        );
        children.measure_child(
            1,
            &mut measure,
            Constraints::tight(sui_core::Size::new(60.0, 18.0)),
        );
        let mut arrange = ArrangeCtx::new(WindowId::new(9), WidgetId::new(10), DpiInfo::default());
        children.arrange_child(0, &mut arrange, Rect::new(0.0, 0.0, 40.0, 18.0));
        children.arrange_child(1, &mut arrange, Rect::new(44.0, 0.0, 60.0, 18.0));

        let mut paint = PaintCtx::new(
            WindowId::new(9),
            WidgetId::new(10),
            Rect::new(0.0, 0.0, 120.0, 40.0),
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        children.paint(&mut paint);

        let mut semantics = SemanticsCtx::new(
            WindowId::new(9),
            WidgetId::new(10),
            WidgetId::new(10),
            Rect::new(0.0, 0.0, 120.0, 40.0),
            None,
        );
        children.semantics(&mut semantics);

        assert_eq!(children.len(), 2);
        assert_eq!(paint.scene().commands().len(), 2);
        assert_eq!(semantics.nodes().len(), 2);
    }

    #[test]
    fn keyed_children_preserve_pods_and_update_item_signals() {
        let mut children = KeyedChildren::<u64, (u64, String)>::new();
        let first = children.reconcile(
            [(1, "one".to_string()), (2, "two".to_string())],
            |item| item.0,
            |_key, _value| LabelWidget,
        );
        assert_eq!(first.inserted, 2);
        let first_ids = children
            .iter()
            .map(|(key, _, child)| (*key, child.id()))
            .collect::<HashMap<_, _>>();

        let second = children.reconcile(
            [
                (2, "two updated".to_string()),
                (1, "one".to_string()),
                (3, "three".to_string()),
            ],
            |item| item.0,
            |_key, _value| LabelWidget,
        );
        assert_eq!(second.inserted, 1);
        assert_eq!(second.removed, 0);
        assert_eq!(second.moved, 2);
        assert_eq!(second.updated, 1);
        assert_eq!(second.unchanged, 1);

        let entries = children
            .iter()
            .map(|(key, value, child)| (*key, value.get(), child.id()))
            .collect::<Vec<_>>();
        assert_eq!(
            entries.iter().map(|(key, _, _)| *key).collect::<Vec<_>>(),
            vec![2, 1, 3]
        );
        assert_eq!(entries[0].1.1, "two updated");
        assert_eq!(entries[0].2, first_ids[&2]);
        assert_eq!(entries[1].2, first_ids[&1]);
    }

    #[test]
    fn nested_paint_wrappers_preserve_content_and_clipped_paint_bounds() {
        let inner = BoundsWrapper::new(
            BoundsLeaf,
            Some(Rect::new(0.0, 0.0, 60.0, 60.0)),
            Vector::new(0.0, 7.0),
        );
        let outer = BoundsWrapper::new(
            inner,
            Some(Rect::new(0.0, 0.0, 100.0, 100.0)),
            Vector::new(5.0, 0.0),
        );
        // This pass-through level exercises the balanced Scene::append summary path
        // after the clipped/transformed child stream has returned to identity state.
        let mut root = WidgetPod::new(BoundsWrapper::new(outer, None, Vector::ZERO));
        let window_id = WindowId::new(17);
        let root_id = WidgetId::new(18);
        let bounds = Rect::new(0.0, 0.0, 120.0, 100.0);
        let mut measure = measure_ctx(window_id, root_id);
        root.measure(&mut measure, Constraints::tight(bounds.size));
        let mut arrange = ArrangeCtx::new(window_id, root_id, DpiInfo::default());
        root.arrange(&mut arrange, bounds);

        let mut paint = PaintCtx::new(
            window_id,
            root_id,
            bounds,
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        root.paint(&mut paint);

        assert_eq!(
            paint.scene().content_bounds(),
            Some(Rect::new(15.0, 17.0, 80.0, 50.0))
        );
        assert_eq!(
            paint.scene().paint_bounds(),
            Some(Rect::new(15.0, 17.0, 50.0, 43.0))
        );
        assert_eq!(
            paint.scene().paint_bounds(),
            paint.scene().clone().paint_bounds()
        );
    }

    #[test]
    fn paint_ctx_emits_extended_scene_commands() {
        let mut paint = PaintCtx::new(
            WindowId::new(11),
            WidgetId::new(12),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );

        let mut path = sui_core::Path::builder();
        path.move_to(Point::new(4.0, 5.0))
            .line_to(Point::new(24.0, 5.0))
            .line_to(Point::new(14.0, 15.0))
            .close();
        paint.stroke(path.build(), Color::WHITE, StrokeStyle::new(2.0));
        paint.draw_text(
            Rect::new(8.0, 10.0, 80.0, 20.0),
            "hello",
            TextStyle::new(Color::BLACK),
        );
        paint.draw_image(
            Rect::new(0.0, 0.0, 16.0, 16.0),
            sui_core::ImageHandle::new(3),
        );
        paint.push_clip(sui_core::Path::circle(Point::new(12.0, 12.0), 8.0));
        paint.push_clip_rect(Rect::new(0.0, 0.0, 50.0, 50.0));
        paint.translate(Vector::new(3.0, 4.0));
        paint.pop_transform();
        paint.pop_clip();
        paint.pop_clip();

        assert!(matches!(
            paint.scene().commands()[0],
            SceneCommand::StrokePath { .. }
        ));
        assert!(matches!(
            paint.scene().commands()[1],
            SceneCommand::DrawShapedText(_)
        ));
        assert!(matches!(
            paint.scene().commands()[2],
            SceneCommand::DrawImage { .. }
        ));
        assert!(matches!(
            paint.scene().commands()[3],
            SceneCommand::PushClipPath { .. }
        ));
        assert!(matches!(
            paint.scene().commands()[4],
            SceneCommand::PushClip { .. }
        ));
        assert!(matches!(
            paint.scene().commands()[5],
            SceneCommand::PushTransform { .. }
        ));
        assert!(matches!(
            paint.scene().commands()[6],
            SceneCommand::PopTransform
        ));
        assert!(matches!(paint.scene().commands()[7], SceneCommand::PopClip));
        assert!(matches!(paint.scene().commands()[8], SceneCommand::PopClip));
    }

    #[test]
    fn stable_text_run_handle_ignores_color_and_includes_layout_style() {
        let run = TextRun {
            rect: Rect::new(8.0, 10.0, 80.0, 20.0),
            text: "hello".to_string(),
            style: TextStyle::new(Color::BLACK),
        };
        let mut recolored = run.clone();
        recolored.style.color = Color::WHITE;
        let mut bold = run.clone();
        bold.style.weight = FontWeight::BOLD;

        assert_eq!(
            super::stable_text_run_handle(&run),
            super::stable_text_run_handle(&recolored)
        );
        assert_ne!(
            super::stable_text_run_handle(&run),
            super::stable_text_run_handle(&bold)
        );
    }

    #[test]
    fn paint_ctx_draw_text_uses_color_override_for_paint_color() {
        let text_system = Arc::new(TextSystem::new());
        let mut paint = PaintCtx::new(
            WindowId::new(12),
            WidgetId::new(13),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            DpiInfo::default(),
            Arc::clone(&text_system),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        let paint_color = Color::BLACK;
        paint.draw_text(
            Rect::new(8.0, 10.0, 80.0, 20.0),
            "hello",
            TextStyle::new(paint_color),
        );

        let SceneCommand::DrawShapedText(text) = &paint.scene().commands()[0] else {
            panic!("draw_text should emit shaped text when layout succeeds");
        };
        assert_eq!(text.color_override, Some(paint_color));

        let registry = text_system.text_layout_registry();
        let layout = text
            .resolve(registry.as_ref())
            .expect("drawn shaped text should resolve from the registry");
        assert_eq!(layout.style().color, Color::WHITE);
    }

    #[test]
    fn paint_ctx_draw_persistent_text_layout_reinserts_pruned_layout() {
        let text_system = Arc::new(TextSystem::new());
        let layout = text_system
            .shape_text_persistent(
                None,
                "held",
                Size::new(80.0, 20.0),
                TextStyle::new(Color::WHITE),
                &FontRegistry::new(),
            )
            .unwrap();
        text_system.retain_persistent_layouts(&std::collections::HashSet::new());
        assert!(!text_system.text_layout_registry().contains(layout.handle()));

        let mut paint = PaintCtx::new(
            WindowId::new(12),
            WidgetId::new(13),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            DpiInfo::default(),
            Arc::clone(&text_system),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        paint.draw_persistent_text_layout(Point::ZERO, &layout);

        assert!(text_system.text_layout_registry().contains(layout.handle()));
        assert!(matches!(
            paint.scene().commands()[0],
            SceneCommand::DrawShapedText(_)
        ));
    }

    #[test]
    fn text_layout_shapes_in_measure_and_paints_as_shaped_scene_output() {
        let layout = measure_ctx(WindowId::new(13), WidgetId::new(14))
            .layout()
            .shape_text(
                "hello",
                sui_core::Size::new(80.0, 20.0),
                TextStyle::new(Color::BLACK),
            )
            .unwrap();

        let mut paint = PaintCtx::new(
            WindowId::new(13),
            WidgetId::new(14),
            Rect::new(0.0, 0.0, 120.0, 60.0),
            None,
            DpiInfo::default(),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(ImageRegistry::new()),
        );
        let origin = Point::new(8.0, 10.0);
        paint.draw_text_layout(origin, &layout);
        paint.set_ime_composition_rect(layout.caret_rect(3).translate(origin.to_vector()));

        assert!(matches!(
            paint.scene().commands()[0],
            SceneCommand::DrawShapedText(_)
        ));
        assert!(paint.ime_composition_rect().is_some());
        assert!(!layout.selection_rects(1..4).is_empty());
    }
}
