use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use sui_core::{
    Color, Event, InvalidationKind, InvalidationRequest, InvalidationTarget, KeyState, Path, Point,
    PointerButton, PointerEvent, PointerEventKind, PointerKind, Rect, ScrollDelta, SemanticsAction,
    SemanticsActionRequest, SemanticsNode, SemanticsRole, SemanticsValue, Size, Vector, WakeEvent,
    WidgetId,
};
use sui_layout::Constraints;
use sui_runtime::{
    ArrangeCtx, EventCtx, EventPhase, LayerOptions, MeasureCtx, PaintBoundaryMode, PaintCtx,
    SemanticsCtx, StackSurfaceOptions, Widget, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_scene::{Border, Brush, Scene, SceneCommand, StrokeStyle};
use sui_text::{TextAlign, TextStyle};
use sui_widgets::{
    CanvasGridStyle, CanvasSurface, CanvasZoomBehavior, CanvasZoomContext, DefaultTheme,
    WidgetTheme, paint_text_line,
};

use crate::node_widget::RetainedNodeWidgets;
use crate::{
    Connection, Edge, EdgeId, EdgeKind, EdgeMarker, EdgePathOptions, FitViewOptions, GraphModel,
    GraphSnapshot, Handle, HandleId, HandleKind, HandlePosition, Node, NodeGraphState, NodeId,
    NodeSizeMode, NodeWidgetRegistry, Viewport,
};

mod presentation;
use presentation::{Picker, Presentation};

const EDGE_HIT_RADIUS: f32 = 8.0;
const EDGE_HIT_STEPS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundVariant {
    Dots,
    Cross,
    #[default]
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionMode {
    #[default]
    Full,
    Partial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeDirection {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeChange {
    Selected {
        id: NodeId,
        selected: bool,
    },
    Position {
        id: NodeId,
        position: Point,
        dragging: bool,
    },
    Dimensions {
        id: NodeId,
        position: Point,
        size: Size,
        resizing: bool,
    },
    Removed {
        id: NodeId,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EdgeChange {
    Selected { id: EdgeId, selected: bool },
    Added { id: EdgeId },
    Reconnected { id: EdgeId, connection: Connection },
    Removed { id: EdgeId },
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeGraphEvent {
    NodesChanged(Vec<NodeChange>),
    EdgesChanged(Vec<EdgeChange>),
    ViewportChanged(Viewport),
    Connect(Connection),
    ConnectionStarted {
        source: NodeId,
        handle: HandleId,
    },
    ConnectionEnded {
        connection: Option<Connection>,
    },
    NodeClicked {
        id: NodeId,
        position: Point,
    },
    EdgeClicked {
        id: EdgeId,
        position: Point,
    },
    PaneClicked {
        position: Point,
    },
    NodeDoubleClicked {
        id: NodeId,
        position: Point,
    },
    PaneDoubleClicked {
        position: Point,
    },
    NodeEntered(NodeId),
    NodeLeft(NodeId),
    EdgeEntered(EdgeId),
    EdgeLeft(EdgeId),
    NodeDragStarted(Vec<NodeId>),
    NodeDragStopped(Vec<NodeId>),
    NodeResizeStarted {
        id: NodeId,
        direction: ResizeDirection,
    },
    NodeResizeStopped {
        id: NodeId,
        position: Point,
        size: Size,
    },
    EdgeReconnectStarted {
        id: EdgeId,
        endpoint: HandleKind,
    },
    EdgeReconnectEnded {
        id: EdgeId,
        connection: Option<Connection>,
    },
    SelectionStarted,
    SelectionEnded,
    ViewportChangeStarted(Viewport),
    ViewportChangeEnded(Viewport),
    SelectionChanged {
        nodes: Vec<NodeId>,
        edges: Vec<EdgeId>,
    },
    /// A connection or reconnection was dropped on a handle that refused
    /// it, with the reason the graph's rule or model gave.
    ConnectionRefused {
        connection: Connection,
        reason: String,
    },
    /// A context menu was asked for: a right-click that did not drag, or
    /// the Menu key or Shift+F10. `position` is where to open the menu.
    ContextMenu {
        target: NodeGraphHit,
        position: Point,
    },
    /// Nodes were copied to the state's clipboard.
    Copied(Vec<NodeId>),
    /// Nodes were pasted or duplicated from the keyboard.
    Pasted(Vec<NodeId>),
    Undone,
    Redone,
}

/// Renderer-independent hit result for applications that attach their own
/// event model to [`NodeGraphSurface`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeGraphHit {
    Handle {
        node: NodeId,
        handle: HandleId,
        kind: HandleKind,
    },
    Node(NodeId),
    Edge(EdgeId),
    Pane,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodePaintContext {
    pub bounds: Rect,
    pub viewport: Viewport,
    pub hovered: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdgePaintContext {
    pub path: Path,
    pub source: Point,
    pub target: Point,
    pub midpoint: Point,
    pub viewport: Viewport,
    pub hovered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeGraphConfig {
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub zoom_speed: f32,
    pub zoom_on_scroll: bool,
    pub zoom_on_pinch: bool,
    pub pan_on_scroll: bool,
    pub pan_on_scroll_speed: f32,
    pub zoom_on_double_click: bool,
    pub double_click_interval: f64,
    pub pan_on_drag: bool,
    pub selection_on_drag: bool,
    pub nodes_draggable: bool,
    pub nodes_connectable: bool,
    pub edges_reconnectable: bool,
    pub nodes_resizable: bool,
    pub resize_keep_aspect_ratio: bool,
    pub auto_pan_on_node_drag: bool,
    pub auto_pan_on_connect: bool,
    pub auto_pan_on_selection: bool,
    pub auto_pan_margin: f32,
    pub auto_pan_speed: f32,
    pub connection_line_kind: EdgeKind,
    pub elements_selectable: bool,
    pub delete_key_enabled: bool,
    pub snap_to_grid: Option<Size>,
    pub fit_view_on_init: bool,
    pub fit_view: FitViewOptions,
    pub grid_spacing: f32,
    pub background_variant: BackgroundVariant,
    pub selection_mode: SelectionMode,
    /// Skip retained widget layout, painting, and semantics outside the viewport.
    pub cull_offscreen: bool,
    /// Screen-space overscan retained around the viewport when culling.
    pub culling_margin: f32,
    /// Cache eligible edges in one flow-space retained layer.
    pub retain_edge_world: bool,
    /// Minimum edge count at which the retained layer amortizes its boundary.
    pub retained_edge_world_min: usize,
    /// Maximum edge count retained in one layer before falling back to culling.
    pub retained_edge_world_max: usize,
    /// Retain sufficiently large uniform custom-node groups in flow space.
    pub retain_node_world: bool,
    /// Minimum visible uniform custom-node count needed to create a layer.
    pub retained_node_world_min: usize,
    /// How far from a handle, in screen pixels, a connection being dragged
    /// snaps to it.
    pub connection_radius: f32,
    /// Show handle labels beside their handles.
    pub handle_labels: bool,
}

impl Default for NodeGraphConfig {
    fn default() -> Self {
        Self {
            min_zoom: 0.1,
            max_zoom: 4.0,
            zoom_speed: 0.002,
            zoom_on_scroll: true,
            zoom_on_pinch: true,
            pan_on_scroll: false,
            pan_on_scroll_speed: 0.5,
            zoom_on_double_click: true,
            double_click_interval: 0.32,
            pan_on_drag: true,
            selection_on_drag: false,
            nodes_draggable: true,
            nodes_connectable: true,
            edges_reconnectable: true,
            nodes_resizable: true,
            resize_keep_aspect_ratio: false,
            auto_pan_on_node_drag: true,
            auto_pan_on_connect: true,
            auto_pan_on_selection: true,
            auto_pan_margin: 32.0,
            auto_pan_speed: 12.0,
            connection_line_kind: EdgeKind::Bezier,
            elements_selectable: true,
            delete_key_enabled: true,
            snap_to_grid: None,
            fit_view_on_init: false,
            fit_view: FitViewOptions::default(),
            grid_spacing: 24.0,
            background_variant: BackgroundVariant::Lines,
            selection_mode: SelectionMode::Full,
            cull_offscreen: true,
            culling_margin: 64.0,
            retain_edge_world: true,
            retained_edge_world_min: 256,
            retained_edge_world_max: 4_096,
            retain_node_world: true,
            retained_node_world_min: 128,
            connection_radius: 24.0,
            handle_labels: true,
        }
    }
}

impl NodeGraphConfig {
    fn normalized(self) -> Self {
        let min_zoom = self.min_zoom.max(0.001);
        Self {
            min_zoom,
            max_zoom: self.max_zoom.max(min_zoom),
            zoom_speed: self.zoom_speed.max(0.0001),
            pan_on_scroll_speed: self.pan_on_scroll_speed.max(0.01),
            double_click_interval: self.double_click_interval.max(0.05),
            auto_pan_margin: self.auto_pan_margin.max(4.0),
            auto_pan_speed: self.auto_pan_speed.max(0.1),
            grid_spacing: self.grid_spacing.max(1.0),
            culling_margin: self.culling_margin.max(0.0),
            retained_edge_world_max: self
                .retained_edge_world_max
                .max(self.retained_edge_world_min),
            retained_node_world_min: self.retained_node_world_min.max(1),
            connection_radius: self.connection_radius.max(0.0),
            snap_to_grid: self
                .snap_to_grid
                .map(|size| Size::new(size.width.max(1.0), size.height.max(1.0))),
            ..self
        }
    }
}

/// Widget-owned colors for node graph presentation.
///
/// Every unset field resolves from SUI's semantic theme at paint time, so
/// applications can switch themes without rebuilding the graph.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NodeGraphAppearance {
    pub background: Option<Color>,
    pub grid: Option<Color>,
    pub node: Option<Color>,
    /// Optional hover fill. Unset nodes keep their normal fill on hover.
    pub node_hovered: Option<Color>,
    pub node_border: Option<Color>,
    pub node_text: Option<Color>,
    pub selection: Option<Color>,
    pub edge: Option<Color>,
    pub edge_selected: Option<Color>,
    pub source_handle: Option<Color>,
    pub target_handle: Option<Color>,
    pub marquee_fill: Option<Color>,
    pub marquee_border: Option<Color>,
}

#[derive(Debug, Clone, Copy)]
struct ResolvedAppearance {
    background: Color,
    grid: Color,
    node: Color,
    node_hovered: Color,
    node_border: Color,
    node_text: Color,
    selection: Color,
    edge: Color,
    edge_selected: Color,
    source_handle: Color,
    target_handle: Color,
    marquee_fill: Color,
    marquee_border: Color,
}

impl NodeGraphAppearance {
    fn resolve(self, theme: &DefaultTheme) -> ResolvedAppearance {
        let selection = self.selection.unwrap_or(theme.palette.accent);
        let node = self.node.unwrap_or(theme.palette.surface_raised);
        ResolvedAppearance {
            background: self.background.unwrap_or(theme.palette.surface),
            grid: self.grid.unwrap_or(theme.palette.border.with_alpha(0.28)),
            node,
            node_hovered: self.node_hovered.unwrap_or(node),
            node_border: self.node_border.unwrap_or(theme.palette.border),
            node_text: self.node_text.unwrap_or(theme.palette.text),
            selection,
            edge: self
                .edge
                .unwrap_or(theme.palette.text_muted.with_alpha(0.74)),
            edge_selected: self.edge_selected.unwrap_or(selection),
            source_handle: self.source_handle.unwrap_or(theme.palette.accent),
            target_handle: self.target_handle.unwrap_or(theme.palette.text_muted),
            marquee_fill: self.marquee_fill.unwrap_or(selection.with_alpha(0.13)),
            marquee_border: self.marquee_border.unwrap_or(selection.with_alpha(0.84)),
        }
    }
}

#[derive(Debug, Clone)]
enum Interaction {
    Pan {
        pointer_id: u64,
        last_position: Point,
        /// Where a right-press started, while it has not moved far enough
        /// to be a drag: releasing it asks for a context menu.
        click_origin: Option<Point>,
    },
    DragNodes {
        pointer_id: u64,
        start_flow: Point,
        original_flow_bounds: Rect,
        // Linear map from a model movement to its displayed movement in
        // the graph's flow axes. Fixed-size nodes still follow the camera.
        drag_axes: Option<sui_core::Transform>,
        last_pointer: Point,
        origins: Vec<(NodeId, Point)>,
    },
    ResizeNode {
        pointer_id: u64,
        node: NodeId,
        direction: ResizeDirection,
        start: Point,
        original_bounds: Rect,
        origin: Point,
    },
    Marquee {
        pointer_id: u64,
        start: Point,
        current: Point,
        additive: bool,
    },
    Connect {
        pointer_id: u64,
        source: NodeId,
        source_handle: HandleId,
        source_position: Point,
        source_side: HandlePosition,
        current: Point,
    },
    ReconnectEdge {
        pointer_id: u64,
        edge: EdgeId,
        endpoint: HandleKind,
        fixed_position: Point,
        fixed_side: HandlePosition,
        current: Point,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FocusedElement {
    Node(NodeId),
    Edge(EdgeId),
}

#[derive(Debug, Clone, Copy)]
struct PinchGesture {
    pointers: [u64; 2],
    last_center: Point,
    last_distance: f32,
}

struct GraphWorldLayerMarker;

impl Widget for GraphWorldLayerMarker {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::ZERO)
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            ..LayerOptions::default()
        }
    }

    fn stack_surface_options(&self) -> Option<StackSurfaceOptions> {
        Some(StackSurfaceOptions {
            hit_test: false,
            ..StackSurfaceOptions::default()
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct EdgeWorldCacheKey {
    nodes_revision: u64,
    edges_revision: u64,
    color: Color,
    hovered: Option<EdgeId>,
    focused: Option<EdgeId>,
}

#[derive(Default)]
struct EdgeWorldCache {
    key: Option<EdgeWorldCacheKey>,
    scene: Arc<Scene>,
    bounds: Rect,
    retained_edges: Arc<HashSet<EdgeId>>,
}

#[derive(PartialEq)]
struct EdgeAnimationCacheKey {
    nodes_revision: u64,
    edges_revision: u64,
    viewport: Viewport,
    bounds: Rect,
    color: Color,
    selected_color: Color,
    hovered: Option<EdgeId>,
    focused: Option<EdgeId>,
}

struct AnimatedEdge {
    path: EdgeAnimationPath,
    speed: f32,
    color: Color,
}

#[derive(Default)]
struct EdgeAnimationState {
    time: f64,
    key: Option<EdgeAnimationCacheKey>,
    edges: Vec<AnimatedEdge>,
}

/// The graph owns scheduling and geometry updates; only this layer repaints
/// during steady animation, leaving nodes, labels, and edge strokes retained.
struct EdgeAnimationLayer(Rc<RefCell<EdgeAnimationState>>);

impl Widget for EdgeAnimationLayer {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::ZERO)
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let animation = self.0.borrow();
        ctx.push_clip_rect(ctx.bounds());
        for edge in &animation.edges {
            for particle in 0..3 {
                let t = edge_particle_phase(animation.time, edge.speed, particle);
                let point = edge.path.point_at(t);
                // A circular rounded rect uses the renderer's analytic primitive
                // instead of uploading a new curve path for each moving dot.
                ctx.fill_rrect(
                    Rect::new(point.x - 2.4, point.y - 2.4, 4.8, 4.8),
                    [2.4; 4],
                    edge.color,
                );
            }
        }
        ctx.pop_clip();
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            ..LayerOptions::default()
        }
    }

    fn stack_surface_options(&self) -> Option<StackSurfaceOptions> {
        Some(StackSurfaceOptions {
            hit_test: false,
            ..StackSurfaceOptions::default()
        })
    }
}

impl Interaction {
    fn pointer_id(&self) -> u64 {
        match self {
            Self::Pan { pointer_id, .. }
            | Self::DragNodes { pointer_id, .. }
            | Self::ResizeNode { pointer_id, .. }
            | Self::Marquee { pointer_id, .. }
            | Self::Connect { pointer_id, .. }
            | Self::ReconnectEdge { pointer_id, .. } => *pointer_id,
        }
    }
}

type ChangeCallback = Box<dyn FnMut(NodeGraphEvent)>;
type ConnectionRule<N, E> = Box<dyn Fn(&Connection, &GraphModel<N, E>) -> Result<(), String>>;
type ContextMenuCallback = Box<dyn FnMut(&mut EventCtx, NodeGraphHit, Point)>;

/// The handle a connection being dragged has snapped to, and whether it
/// takes the connection.
#[derive(Debug, Clone)]
struct ConnectionCandidate {
    connection: Connection,
    /// Where the handle is, in screen coordinates, and its side.
    position: Point,
    side: HandlePosition,
    verdict: Result<(), String>,
}

/// How a handle looks while a connection is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleEmphasis {
    Normal,
    /// It would take the connection.
    Available,
    /// It would not.
    Dimmed,
}
type EdgeFactory<E> = Box<dyn FnMut(Connection) -> Edge<E>>;
type NodePaintFn<N> = dyn Fn(&mut PaintCtx, &Node<N>, NodePaintContext);
type EdgePaintFn<E> = dyn Fn(&mut PaintCtx, &Edge<E>, EdgePaintContext);
type NodePainter<N> = Box<NodePaintFn<N>>;
type EdgePainter<E> = Box<EdgePaintFn<E>>;

pub struct NodeGraph<N = (), E = ()> {
    name: String,
    state: NodeGraphState<N, E>,
    last_measured_nodes_revision: u64,
    theme: WidgetTheme,
    appearance: NodeGraphAppearance,
    config: NodeGraphConfig,
    desired_size: Size,
    interaction: Option<Interaction>,
    hovered_node: Option<NodeId>,
    hovered_edge: Option<EdgeId>,
    hovered_handle: Option<(NodeId, HandleId, HandleKind)>,
    focused_element: Option<FocusedElement>,
    edge_animation: Rc<RefCell<EdgeAnimationState>>,
    edge_animation_layer: WidgetPod,
    viewport_transition_running: bool,
    last_primary_down: Option<(f64, Point)>,
    active_touches: BTreeMap<u64, Point>,
    pinch_gesture: Option<PinchGesture>,
    built_in_events: bool,
    arranged_once: bool,
    next_edge_id: u64,
    on_change: Option<ChangeCallback>,
    connection_validator: Option<ConnectionRule<N, E>>,
    /// The handle the connection being dragged snaps to.
    connection_candidate: Option<ConnectionCandidate>,
    /// While an edge is reconnected: the graph without it, which the new
    /// connection is checked against, and its connection before the drag.
    reconnect_base: Option<(Arc<GraphModel<N, E>>, Connection)>,
    /// Which handles take the connection being dragged, as they are asked.
    handle_verdicts: RefCell<HashMap<(NodeId, HandleId, HandleKind), bool>>,
    on_context_menu: Option<ContextMenuCallback>,
    edge_factory: Option<EdgeFactory<E>>,
    node_painter: Option<NodePainter<N>>,
    edge_painter: Option<EdgePainter<E>>,
    node_widget_registry: NodeWidgetRegistry<N>,
    node_widgets: RetainedNodeWidgets<N>,
    presentation: Presentation,
    // Standalone surface queries can precede layout, or use a different
    // viewport. Never replace the geometry being displayed with a query.
    query_presentation: std::cell::Cell<Presentation>,
    world_layer: WidgetPod,
    world_layer_active: bool,
    node_world_layers: [WidgetPod; 2],
    node_world_layer_active: [bool; 2],
    edge_world_cache: RefCell<EdgeWorldCache>,
    active_node_widgets: HashSet<NodeId>,
    visible_node_indices: Vec<usize>,
    visible_edge_indices: Vec<usize>,
}

impl<N, E> NodeGraph<N, E>
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    pub fn new(name: impl Into<String>, state: NodeGraphState<N, E>) -> Self {
        let name = name.into();
        let edge_animation = Rc::new(RefCell::new(EdgeAnimationState::default()));
        Self {
            name,
            state,
            last_measured_nodes_revision: u64::MAX,
            theme: WidgetTheme::default(),
            appearance: NodeGraphAppearance::default(),
            config: NodeGraphConfig::default(),
            desired_size: Size::new(720.0, 480.0),
            interaction: None,
            hovered_node: None,
            hovered_edge: None,
            hovered_handle: None,
            focused_element: None,
            edge_animation_layer: WidgetPod::new(EdgeAnimationLayer(Rc::clone(&edge_animation))),
            edge_animation,
            viewport_transition_running: false,
            last_primary_down: None,
            active_touches: BTreeMap::new(),
            pinch_gesture: None,
            built_in_events: true,
            arranged_once: false,
            next_edge_id: 1,
            on_change: None,
            connection_validator: None,
            connection_candidate: None,
            reconnect_base: None,
            handle_verdicts: RefCell::new(HashMap::new()),
            on_context_menu: None,
            edge_factory: None,
            node_painter: None,
            edge_painter: None,
            node_widget_registry: NodeWidgetRegistry::new(),
            node_widgets: RetainedNodeWidgets::default(),
            presentation: Presentation::default(),
            query_presentation: std::cell::Cell::default(),
            world_layer: WidgetPod::new(GraphWorldLayerMarker),
            world_layer_active: false,
            node_world_layers: [
                WidgetPod::new(GraphWorldLayerMarker),
                WidgetPod::new(GraphWorldLayerMarker),
            ],
            node_world_layer_active: [false; 2],
            edge_world_cache: RefCell::new(EdgeWorldCache::default()),
            active_node_widgets: HashSet::new(),
            visible_node_indices: Vec::new(),
            visible_edge_indices: Vec::new(),
        }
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

    pub fn appearance(mut self, appearance: NodeGraphAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn config(mut self, config: NodeGraphConfig) -> Self {
        self.config = config.normalized();
        self
    }

    pub fn desired_size(mut self, size: Size) -> Self {
        self.desired_size = Size::new(size.width.max(1.0), size.height.max(1.0));
        self
    }

    pub fn on_change<F>(mut self, on_change: F) -> Self
    where
        F: FnMut(NodeGraphEvent) + 'static,
    {
        self.on_change = Some(Box::new(on_change));
        self
    }

    pub fn is_valid_connection<F>(self, validator: F) -> Self
    where
        F: Fn(&Connection, &GraphModel<N, E>) -> bool + 'static,
    {
        self.connection_rule(move |connection, graph| {
            if validator(connection, graph) {
                Ok(())
            } else {
                Err("This connection is not allowed".to_string())
            }
        })
    }

    /// Decide which connections the graph accepts, and say why it refuses
    /// the others. While a connection is dragged, handles that would refuse
    /// it dim, and the reason shows beside the pointer when it snaps to one;
    /// dropping it there emits [`NodeGraphEvent::ConnectionRefused`]. A
    /// reconnected edge is checked against the graph without it.
    pub fn connection_rule<F>(mut self, rule: F) -> Self
    where
        F: Fn(&Connection, &GraphModel<N, E>) -> Result<(), String> + 'static,
    {
        self.connection_validator = Some(Box::new(rule));
        self
    }

    /// Called when a context menu is asked for, with what it is for and
    /// where to open it, in window coordinates. Right-clicking an element
    /// that is not selected selects it first, so the menu acts on it. A
    /// context menu opened here with [`sui_widgets::ContextMenuHandle`]
    /// lists what applies to the target.
    pub fn on_context_menu<F>(mut self, on_context_menu: F) -> Self
    where
        F: FnMut(&mut EventCtx, NodeGraphHit, Point) + 'static,
    {
        self.on_context_menu = Some(Box::new(on_context_menu));
        self
    }

    pub fn edge_factory<F>(mut self, factory: F) -> Self
    where
        F: FnMut(Connection) -> Edge<E> + 'static,
    {
        self.edge_factory = Some(Box::new(factory));
        self
    }

    /// Override node body painting while retaining graph hit testing,
    /// selection, dragging, and handle rendering.
    pub fn node_painter<F>(mut self, painter: F) -> Self
    where
        F: Fn(&mut PaintCtx, &Node<N>, NodePaintContext) + 'static,
    {
        self.node_painter = Some(Box::new(painter));
        self
    }

    /// Override complete edge painting while retaining edge hit testing and
    /// selection behavior.
    pub fn edge_painter<F>(mut self, painter: F) -> Self
    where
        F: Fn(&mut PaintCtx, &Edge<E>, EdgePaintContext) + 'static,
    {
        self.edge_painter = Some(Box::new(painter));
        self
    }

    fn registry_mut(&mut self) -> &mut NodeWidgetRegistry<N> {
        self.presentation = Presentation::default();
        self.query_presentation.take();
        &mut self.node_widget_registry
    }

    /// Register a retained custom widget for nodes whose [`Node::kind`]
    /// matches `kind`.
    ///
    /// Existing nodes keep their [`sui_runtime::WidgetPod`] identity while
    /// their observable [`crate::NodeSignal`] is updated.
    pub fn node_type<F, W>(mut self, kind: impl Into<String>, factory: F) -> Self
    where
        F: FnMut(&NodeId, crate::NodeSignal<N>) -> W + 'static,
        W: Widget + 'static,
    {
        self.registry_mut().register(kind, factory);
        self
    }

    pub fn node_types(mut self, registry: NodeWidgetRegistry<N>) -> Self {
        *self.registry_mut() = registry;
        self
    }

    /// Override how retained widgets of `kind` respond to Canvas zoom.
    /// Uniform subtree scaling is the default.
    pub fn node_zoom_behavior(
        mut self,
        kind: impl Into<String>,
        behavior: CanvasZoomBehavior,
    ) -> Self {
        self.registry_mut().set_zoom_behavior(kind, behavior);
        self
    }

    /// Override the body and retained subtree's hit region for one node
    /// kind. The resolver receives absolute flow bounds. A retained root
    /// can also supply its own [`Widget::hit_test_region`] after arrangement.
    pub fn node_hit_region(
        mut self,
        kind: impl Into<String>,
        region: impl Fn(&Node<N>, Rect) -> sui_runtime::HitRegion + 'static,
    ) -> Self {
        self.registry_mut().set_hit_region(kind, region);
        self
    }

    pub fn state_handle(&self) -> NodeGraphState<N, E> {
        self.state.clone()
    }

    fn picker<'g>(&self, snapshot: &'g GraphSnapshot<N, E>, bounds: Rect) -> Picker<'g, '_, N, E> {
        Picker {
            snapshot,
            bounds,
            presentation: &self.presentation,
            widgets: Some(&self.node_widgets),
        }
    }

    /// Pick using this view's zoom policies, node regions and mounted
    /// widgets. The position and bounds use the graph's event coordinates.
    pub fn hit_test(&self, bounds: Rect, position: Point) -> NodeGraphHit {
        let snapshot = self.state.snapshot();
        let picker = self.picker(&snapshot, bounds);
        if !self.node_widget_registry.has_overrides()
            || self.presentation.is_current(&snapshot, bounds)
        {
            return picker.hit_test(position);
        }
        let mut view = self.query_presentation.take();
        if !view.is_current(&snapshot, bounds) {
            view = Presentation::resolve(&snapshot, bounds, &self.node_widget_registry);
        }
        let hit = Picker {
            presentation: &view,
            ..picker
        }
        .hit_test(position);
        self.query_presentation.set(view);
        hit
    }

    /// Convert this interactive graph into a paint-only surface. Retained
    /// child widgets continue receiving their own events.
    pub fn into_surface(mut self) -> NodeGraphSurface<N, E> {
        self.built_in_events = false;
        NodeGraphSurface { graph: self }
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn emit(&mut self, event: NodeGraphEvent) {
        if let Some(on_change) = &mut self.on_change {
            on_change(event);
        }
    }

    fn emit_selection(&mut self) {
        let snapshot = self.state.snapshot();
        self.emit(NodeGraphEvent::SelectionChanged {
            nodes: snapshot.graph.selected_node_ids(),
            edges: snapshot.graph.selected_edge_ids(),
        });
    }

    fn cancel_interaction_for_pinch(&mut self) {
        let Some(interaction) = self.interaction.take() else {
            return;
        };
        match interaction {
            Interaction::Pan { .. } => {
                self.emit(NodeGraphEvent::ViewportChangeEnded(self.state.viewport()));
            }
            Interaction::DragNodes { origins, .. } => {
                let snapshot = self.state.snapshot();
                let dragged_ids = origins.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
                let changes = origins
                    .iter()
                    .filter_map(|(id, _)| {
                        snapshot.graph.node(id).map(|node| NodeChange::Position {
                            id: id.clone(),
                            position: node.position,
                            dragging: false,
                        })
                    })
                    .collect::<Vec<_>>();
                if !changes.is_empty() {
                    self.emit(NodeGraphEvent::NodesChanged(changes));
                }
                self.emit(NodeGraphEvent::NodeDragStopped(dragged_ids));
                self.state.end_undo_group();
            }
            Interaction::ResizeNode { node, .. } => {
                let snapshot = self.state.snapshot();
                if let Some(node) = snapshot.graph.node(&node) {
                    let position = node.position;
                    let size = node.size;
                    let id = node.id.clone();
                    self.emit(NodeGraphEvent::NodesChanged(vec![NodeChange::Dimensions {
                        id: id.clone(),
                        position,
                        size,
                        resizing: false,
                    }]));
                    self.emit(NodeGraphEvent::NodeResizeStopped { id, position, size });
                }
                self.state.end_undo_group();
            }
            Interaction::Marquee { .. } => self.emit(NodeGraphEvent::SelectionEnded),
            Interaction::Connect { .. } => {
                self.emit(NodeGraphEvent::ConnectionEnded { connection: None });
            }
            Interaction::ReconnectEdge { edge, .. } => {
                self.emit(NodeGraphEvent::EdgeReconnectEnded {
                    id: edge,
                    connection: None,
                });
            }
        }
        self.end_connection();
        self.hovered_handle = None;
    }

    fn handle_touch_gesture(
        &mut self,
        ctx: &mut EventCtx,
        pointer: &PointerEvent,
        config: NodeGraphConfig,
    ) -> bool {
        match pointer.kind {
            PointerEventKind::Down if ctx.bounds().contains(pointer.position) => {
                self.active_touches
                    .insert(pointer.pointer_id, pointer.position);
                if self.pinch_gesture.is_some() {
                    ctx.request_pointer_capture(pointer.pointer_id);
                    return true;
                }
                if self.active_touches.len() < 2 {
                    return false;
                }
                let mut touches = self.active_touches.iter();
                let Some((&first_id, &first)) = touches.next() else {
                    return false;
                };
                let Some((&second_id, &second)) = touches.next() else {
                    return false;
                };
                let center = midpoint(first, second);
                self.cancel_interaction_for_pinch();
                self.last_primary_down = None;
                self.pinch_gesture = Some(PinchGesture {
                    pointers: [first_id, second_id],
                    last_center: center,
                    last_distance: vector_length(second - first).max(1.0),
                });
                ctx.request_pointer_capture(first_id);
                ctx.request_pointer_capture(second_id);
                self.emit(NodeGraphEvent::ViewportChangeStarted(self.state.viewport()));
                self.request_update(ctx);
                true
            }
            PointerEventKind::Move => {
                let Some(position) = self.active_touches.get_mut(&pointer.pointer_id) else {
                    return false;
                };
                *position = pointer.position;
                let Some(gesture) = self.pinch_gesture else {
                    return false;
                };
                let Some(&first) = self.active_touches.get(&gesture.pointers[0]) else {
                    return false;
                };
                let Some(&second) = self.active_touches.get(&gesture.pointers[1]) else {
                    return false;
                };
                let center = midpoint(first, second);
                let distance = vector_length(second - first).max(1.0);
                let mut viewport = self.state.viewport();
                viewport.pan_by(center - gesture.last_center);
                viewport.zoom_at(
                    ctx.bounds(),
                    center,
                    distance / gesture.last_distance,
                    config.min_zoom,
                    config.max_zoom,
                );
                if let Some(gesture) = &mut self.pinch_gesture {
                    gesture.last_center = center;
                    gesture.last_distance = distance;
                }
                if self.state.set_viewport(viewport) {
                    self.emit(NodeGraphEvent::ViewportChanged(viewport));
                }
                self.request_update(ctx);
                true
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                if self.active_touches.remove(&pointer.pointer_id).is_none() {
                    return false;
                }
                let Some(gesture) = self.pinch_gesture else {
                    return false;
                };
                ctx.release_pointer_capture(pointer.pointer_id);
                if !gesture.pointers.contains(&pointer.pointer_id) {
                    return true;
                }
                self.pinch_gesture = None;
                self.emit(NodeGraphEvent::ViewportChangeEnded(self.state.viewport()));
                if pointer.kind == PointerEventKind::Cancel {
                    for pointer_id in self.active_touches.keys().copied().collect::<Vec<_>>() {
                        ctx.release_pointer_capture(pointer_id);
                    }
                    self.active_touches.clear();
                } else if config.pan_on_drag {
                    if let Some((&pointer_id, &position)) = self.active_touches.iter().next() {
                        for extra in self
                            .active_touches
                            .keys()
                            .copied()
                            .filter(|id| *id != pointer_id)
                            .collect::<Vec<_>>()
                        {
                            ctx.release_pointer_capture(extra);
                        }
                        self.active_touches.retain(|id, _| *id == pointer_id);
                        self.interaction = Some(Interaction::Pan {
                            pointer_id,
                            last_position: position,
                            click_origin: None,
                        });
                        ctx.request_pointer_capture(pointer_id);
                        self.emit(NodeGraphEvent::ViewportChangeStarted(self.state.viewport()));
                    }
                } else {
                    for pointer_id in self.active_touches.keys().copied().collect::<Vec<_>>() {
                        ctx.release_pointer_capture(pointer_id);
                    }
                    self.active_touches.clear();
                }
                self.request_update(ctx);
                true
            }
            _ => self.pinch_gesture.is_some(),
        }
    }

    fn request_update(&self, ctx: &mut EventCtx) {
        if !self.node_widgets.is_empty() {
            ctx.request_transform();
        }
        ctx.request_paint();
        ctx.request_semantics();
    }

    fn next_default_edge(&mut self, connection: Connection) -> Edge<E> {
        loop {
            let id = EdgeId::new(format!("edge-{}", self.next_edge_id));
            self.next_edge_id = self.next_edge_id.saturating_add(1);
            if self.state.snapshot().graph.edge(&id).is_none() {
                let mut edge = Edge::new(
                    id,
                    connection.source.clone(),
                    connection.target.clone(),
                    E::default(),
                );
                edge.source_handle = connection.source_handle.clone();
                edge.target_handle = connection.target_handle.clone();
                return edge;
            }
        }
    }

    /// Whether `graph` accepts `connection`: the model's own checks, then
    /// the application's rule.
    fn connection_verdict(
        &self,
        graph: &GraphModel<N, E>,
        connection: &Connection,
    ) -> Result<(), String> {
        graph
            .validate_connection(connection)
            .map_err(|error| error.to_string())?;
        self.connection_validator
            .as_ref()
            .map_or(Ok(()), |rule| rule(connection, graph))
    }

    /// The connection dropping the current drag on `handle` would make.
    fn candidate_connection(&self, node: &Node<N>, handle: &Handle) -> Option<Connection> {
        match self.interaction.as_ref()? {
            Interaction::Connect {
                source,
                source_handle,
                ..
            } => (handle.kind == HandleKind::Target).then(|| Connection {
                source: source.clone(),
                source_handle: Some(source_handle.clone()),
                target: node.id.clone(),
                target_handle: Some(handle.id.clone()),
            }),
            Interaction::ReconnectEdge { endpoint, .. } => {
                if handle.kind != *endpoint {
                    return None;
                }
                let (_, original) = self.reconnect_base.as_ref()?;
                let mut connection = original.clone();
                match endpoint {
                    HandleKind::Source => {
                        connection.source = node.id.clone();
                        connection.source_handle = Some(handle.id.clone());
                    }
                    HandleKind::Target => {
                        connection.target = node.id.clone();
                        connection.target_handle = Some(handle.id.clone());
                    }
                }
                Some(connection)
            }
            _ => None,
        }
    }

    /// Whether dropping the current drag on `handle` would connect. A
    /// reconnection is judged against the graph without the edge it moves.
    fn candidate_verdict(
        &self,
        graph: &GraphModel<N, E>,
        node: &Node<N>,
        handle: &Handle,
    ) -> Option<(Connection, Result<(), String>)> {
        if !node.connectable || !handle.connectable || node.hidden {
            return None;
        }
        let connection = self.candidate_connection(node, handle)?;
        let graph = self
            .reconnect_base
            .as_ref()
            .map_or(graph, |(base, _)| base.as_ref());
        let verdict = self.connection_verdict(graph, &connection);
        Some((connection, verdict))
    }

    /// How `handle` looks while a connection is dragged: handles that would
    /// take it stand out, and the rest dim.
    fn handle_emphasis(
        &self,
        graph: &GraphModel<N, E>,
        node: &Node<N>,
        handle: &Handle,
    ) -> HandleEmphasis {
        match &self.interaction {
            Some(Interaction::Connect {
                source,
                source_handle,
                ..
            }) if *source == node.id
                && *source_handle == handle.id
                && handle.kind == HandleKind::Source =>
            {
                return HandleEmphasis::Normal;
            }
            Some(Interaction::Connect { .. } | Interaction::ReconnectEdge { .. }) => {}
            _ => return HandleEmphasis::Normal,
        }
        let key = (node.id.clone(), handle.id.clone(), handle.kind);
        let cached = self.handle_verdicts.borrow().get(&key).copied();
        let available = cached.unwrap_or_else(|| {
            let available = self
                .candidate_verdict(graph, node, handle)
                .is_some_and(|(_, verdict)| verdict.is_ok());
            self.handle_verdicts.borrow_mut().insert(key, available);
            available
        });
        if available {
            HandleEmphasis::Available
        } else {
            HandleEmphasis::Dimmed
        }
    }

    /// Snap the connection being dragged to the nearest handle that could
    /// end it, within the connection radius of `position`.
    fn update_connection_candidate(
        &mut self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        position: Point,
    ) {
        let kind = match &self.interaction {
            Some(Interaction::Connect { .. }) => HandleKind::Target,
            Some(Interaction::ReconnectEdge { endpoint, .. }) => *endpoint,
            _ => {
                self.connection_candidate = None;
                return;
            }
        };
        let radius = self
            .config
            .connection_radius
            .max(handle_hit_radius(snapshot.viewport.zoom));
        let hit = self
            .picker(snapshot, bounds)
            .nearest_handle(position, kind, radius);
        self.hovered_handle = hit
            .as_ref()
            .map(|hit| (hit.node.id.clone(), hit.handle.id.clone(), hit.handle.kind));
        self.connection_candidate = hit.and_then(|hit| {
            let (connection, verdict) =
                self.candidate_verdict(&snapshot.graph, hit.node, hit.handle)?;
            Some(ConnectionCandidate {
                connection,
                position: hit.position,
                side: hit.handle.position,
                verdict,
            })
        });
    }

    fn end_connection(&mut self) {
        self.connection_candidate = None;
        self.reconnect_base = None;
        self.handle_verdicts.borrow_mut().clear();
    }

    /// Ask for a context menu for `target` at `position`, selecting the
    /// target first if it is not already selected.
    fn open_context_menu(&mut self, ctx: &mut EventCtx, target: NodeGraphHit, position: Point) {
        let config = self.config.normalized();
        let mut changes = ElementChanges::default();
        if config.elements_selectable {
            let snapshot = self.state.snapshot();
            match &target {
                NodeGraphHit::Node(id) | NodeGraphHit::Handle { node: id, .. } => {
                    if snapshot
                        .graph
                        .node(id)
                        .is_some_and(|node| node.selectable && !node.selected)
                    {
                        self.state.update(|snapshot| {
                            apply_node_selection(snapshot.graph_mut(), id, false, &mut changes);
                        });
                    }
                }
                NodeGraphHit::Edge(id) => {
                    if snapshot
                        .graph
                        .edge(id)
                        .is_some_and(|edge| edge.selectable && !edge.selected)
                    {
                        self.state.update(|snapshot| {
                            apply_edge_selection(snapshot.graph_mut(), id, false, &mut changes);
                        });
                    }
                }
                NodeGraphHit::Pane => {}
            }
        }
        emit_element_changes(self, changes);
        self.emit(NodeGraphEvent::ContextMenu {
            target: target.clone(),
            position,
        });
        if let Some(on_context_menu) = &mut self.on_context_menu {
            on_context_menu(ctx, target, position);
        }
        self.request_update(ctx);
    }

    /// What a context menu from the keyboard is for, and where it opens:
    /// the focused element, else the first selected one, else the pane.
    fn keyboard_context_target(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
    ) -> (NodeGraphHit, Point) {
        let element = self.focused_element.clone().or_else(|| {
            snapshot
                .graph
                .selected_node_ids()
                .into_iter()
                .next()
                .map(FocusedElement::Node)
                .or_else(|| {
                    snapshot
                        .graph
                        .selected_edge_ids()
                        .into_iter()
                        .next()
                        .map(FocusedElement::Edge)
                })
        });
        let center_on_screen = |flow| center(snapshot.viewport.flow_rect_to_screen(bounds, flow));
        match element {
            Some(FocusedElement::Node(id)) => {
                if let Some(node) = self.presentation.get(&id) {
                    return (NodeGraphHit::Node(id), center(node.screen));
                }
                if let Some(flow) = snapshot.spatial.node_bounds(&id) {
                    return (NodeGraphHit::Node(id), center_on_screen(flow));
                }
            }
            Some(FocusedElement::Edge(id)) => {
                if let Some(edge) = self.presentation.edge(&id) {
                    return (NodeGraphHit::Edge(id), edge.midpoint);
                }
                if let Some(flow) = snapshot.spatial.edge_bounds(&id) {
                    return (NodeGraphHit::Edge(id), center_on_screen(flow));
                }
            }
            None => {}
        }
        (NodeGraphHit::Pane, center(bounds))
    }

    fn paint_retained_edge_world(
        &self,
        ctx: &mut PaintCtx,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        color: Color,
        focused_edge: Option<&EdgeId>,
    ) -> Option<Arc<HashSet<EdgeId>>> {
        if !self.world_layer_active {
            return None;
        }

        let key = EdgeWorldCacheKey {
            nodes_revision: snapshot.revisions.nodes,
            edges_revision: snapshot.revisions.edges,
            color,
            hovered: self.hovered_edge.clone(),
            focused: focused_edge.cloned(),
        };
        let mut cache = self.edge_world_cache.borrow_mut();
        if cache.key.as_ref() != Some(&key) {
            let mut scene = Scene::new();
            let mut retained_edges = HashSet::new();
            let node_lookup = snapshot
                .graph
                .nodes
                .iter()
                .filter_map(|node| {
                    snapshot
                        .spatial
                        .node_bounds(&node.id)
                        .map(|bounds| (&node.id, (node, bounds)))
                })
                .collect::<HashMap<_, _>>();
            for edge in &snapshot.graph.edges {
                if self.presentation.edge(&edge.id).is_some()
                    || !edge_is_retained_world_candidate(
                        edge,
                        self.hovered_edge.as_ref(),
                        focused_edge,
                    )
                {
                    continue;
                }
                let Some(geometry) = edge_geometry_from_lookup(&node_lookup, edge) else {
                    continue;
                };
                let color = node_lookup
                    .get(&edge.source)
                    .and_then(|(node, _)| source_handle_color(node, edge))
                    .unwrap_or(color);
                scene.push(SceneCommand::StrokePath {
                    path: geometry.path.clone(),
                    brush: Brush::Solid(color),
                    stroke: StrokeStyle::new(1.5),
                });
                if let Some(marker) = edge.marker_start {
                    append_marker_scene(
                        &mut scene,
                        geometry.source,
                        scale_vector(geometry.source_tangent, -1.0),
                        marker,
                        color,
                    );
                }
                if let Some(marker) = edge.marker_end {
                    append_marker_scene(
                        &mut scene,
                        geometry.target,
                        geometry.target_tangent,
                        marker,
                        color,
                    );
                }
                retained_edges.insert(edge.id.clone());
            }
            let fallback_bounds = snapshot
                .graph
                .bounds()
                .unwrap_or(Rect::ZERO)
                .inflate(16.0, 16.0);
            cache.bounds = scene
                .paint_bounds()
                .unwrap_or(fallback_bounds)
                .inflate(2.0, 2.0);
            cache.scene = Arc::new(scene);
            cache.retained_edges = Arc::new(retained_edges);
            cache.key = Some(key);
        }

        let retained = Arc::clone(&cache.retained_edges);
        if !cache.scene.commands().is_empty() {
            let scene = cache.scene.clone();
            let layer_bounds = cache.bounds;
            let transform = snapshot
                .viewport
                .to_canvas(bounds.size)
                .transform(bounds, Point::ZERO);
            let owner = self.world_layer.id();
            drop(cache);
            ctx.with_transform(transform, |ctx| {
                ctx.push_retained_scene_layer(owner, layer_bounds, scene);
            });
        }
        Some(retained)
    }

    fn prepare_edge_animation(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        appearance: ResolvedAppearance,
        focused_edge: Option<&EdgeId>,
    ) {
        let mut animation = self.edge_animation.borrow_mut();
        if self.edge_painter.is_some() {
            animation.edges.clear();
            animation.key = None;
            return;
        }
        let key = EdgeAnimationCacheKey {
            nodes_revision: snapshot.revisions.nodes,
            edges_revision: snapshot.revisions.edges,
            viewport: snapshot.viewport,
            bounds,
            color: appearance.edge,
            selected_color: appearance.edge_selected,
            hovered: self.hovered_edge.clone(),
            focused: focused_edge.cloned(),
        };
        if animation.key.as_ref() == Some(&key) {
            return;
        }
        animation.edges = self
            .visible_edge_indices
            .iter()
            .filter_map(|index| {
                let edge = snapshot.graph.edges.get(*index)?;
                if !edge.animated || edge.hidden {
                    return None;
                }
                let geometry = self.presentation.edge_geometry(snapshot, edge, bounds)?;
                // The spatial query includes an interaction margin; do not animate
                // edges that cannot contribute any pixels to the clipped viewport.
                geometry
                    .path
                    .bounds()
                    .inflate(2.4, 2.4)
                    .intersection(bounds)?;
                Some(AnimatedEdge {
                    path: EdgeAnimationPath::new(&geometry.path),
                    speed: edge.animation_speed,
                    color: if edge.selected || focused_edge == Some(&edge.id) {
                        appearance.edge_selected
                    } else if self.hovered_edge.as_ref() == Some(&edge.id) {
                        appearance.edge_selected.with_alpha(0.72)
                    } else {
                        edge_source_color(&snapshot.graph, edge).unwrap_or(appearance.edge)
                    },
                })
            })
            .collect();
        animation.key = Some(key);
    }
}

/// Paint-only node graph UI with no built-in graph interaction model.
///
/// The surface observes [`NodeGraphState`] and renders the same graph, canvas
/// content, retained child widgets, semantics, and viewport as [`NodeGraph`].
/// It does not interpret pointer, keyboard, or semantic actions. Retained child
/// widgets remain normal independent SUI widgets, and an application can wrap
/// the surface with its own event controller that mutates the shared state.
pub struct NodeGraphSurface<N = (), E = ()> {
    graph: NodeGraph<N, E>,
}

impl<N, E> NodeGraphSurface<N, E>
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    pub fn new(name: impl Into<String>, state: NodeGraphState<N, E>) -> Self {
        NodeGraph::new(name, state).into_surface()
    }

    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.graph = self.graph.theme(theme);
        self
    }

    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.graph = self.graph.theme_when(theme);
        self
    }

    pub fn appearance(mut self, appearance: NodeGraphAppearance) -> Self {
        self.graph = self.graph.appearance(appearance);
        self
    }

    pub fn config(mut self, config: NodeGraphConfig) -> Self {
        self.graph = self.graph.config(config);
        self
    }

    pub fn desired_size(mut self, size: Size) -> Self {
        self.graph = self.graph.desired_size(size);
        self
    }

    pub fn node_painter<F>(mut self, painter: F) -> Self
    where
        F: Fn(&mut PaintCtx, &Node<N>, NodePaintContext) + 'static,
    {
        self.graph = self.graph.node_painter(painter);
        self
    }

    pub fn edge_painter<F>(mut self, painter: F) -> Self
    where
        F: Fn(&mut PaintCtx, &Edge<E>, EdgePaintContext) + 'static,
    {
        self.graph = self.graph.edge_painter(painter);
        self
    }

    pub fn node_type<F, W>(mut self, kind: impl Into<String>, factory: F) -> Self
    where
        F: FnMut(&NodeId, crate::NodeSignal<N>) -> W + 'static,
        W: Widget + 'static,
    {
        self.graph = self.graph.node_type(kind, factory);
        self
    }

    pub fn node_types(mut self, registry: NodeWidgetRegistry<N>) -> Self {
        self.graph = self.graph.node_types(registry);
        self
    }

    pub fn node_zoom_behavior(
        mut self,
        kind: impl Into<String>,
        behavior: CanvasZoomBehavior,
    ) -> Self {
        self.graph = self.graph.node_zoom_behavior(kind, behavior);
        self
    }

    /// Set the body and subtree mask, as in [`NodeGraph::node_hit_region`].
    pub fn node_hit_region(
        mut self,
        kind: impl Into<String>,
        region: impl Fn(&Node<N>, Rect) -> sui_runtime::HitRegion + 'static,
    ) -> Self {
        self.graph = self.graph.node_hit_region(kind, region);
        self
    }

    pub fn state_handle(&self) -> NodeGraphState<N, E> {
        self.graph.state_handle()
    }

    pub fn hit_test(&self, bounds: Rect, position: Point) -> NodeGraphHit {
        self.graph.hit_test(bounds, position)
    }

    pub fn into_interactive(mut self) -> NodeGraph<N, E> {
        self.graph.built_in_events = true;
        self.graph
    }
}

impl<N, E> From<NodeGraph<N, E>> for NodeGraphSurface<N, E>
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    fn from(graph: NodeGraph<N, E>) -> Self {
        graph.into_surface()
    }
}

impl<N, E> Widget for NodeGraphSurface<N, E>
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    fn event(&mut self, _ctx: &mut EventCtx, _event: &Event) {}

    fn depends_on_global_position(&self) -> bool {
        self.graph.depends_on_global_position()
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        <NodeGraph<N, E> as Widget>::measure(&mut self.graph, ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        <NodeGraph<N, E> as Widget>::arrange(&mut self.graph, ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        <NodeGraph<N, E> as Widget>::paint(&self.graph, ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        <NodeGraph<N, E> as Widget>::semantics(&self.graph, ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        <NodeGraph<N, E> as Widget>::visit_children(&self.graph, visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        <NodeGraph<N, E> as Widget>::visit_children_mut(&mut self.graph, visitor);
    }
}

#[derive(Debug, Clone, Copy)]
struct HandleHit<'a, N> {
    node: &'a Node<N>,
    handle: &'a Handle,
    position: Point,
}

#[derive(Debug, Clone, Copy)]
struct ResizeHit<'a, N> {
    node: &'a Node<N>,
    direction: ResizeDirection,
}

#[derive(Debug, Clone, Copy)]
struct ReconnectHit<'a, E> {
    edge: &'a Edge<E>,
    endpoint: HandleKind,
    fixed_position: Point,
    fixed_side: HandlePosition,
}

#[derive(Debug, Clone)]
struct EdgeGeometry {
    path: Path,
    source: Point,
    target: Point,
    control_1: Point,
    control_2: Point,
    midpoint: Point,
    source_tangent: Vector,
    target_tangent: Vector,
    source_side: HandlePosition,
    target_side: HandlePosition,
    kind: EdgeKind,
    polyline: Option<EdgePolyline>,
}

#[derive(Debug, Clone, Copy)]
struct EdgePolyline {
    points: [Point; 6],
    len: usize,
}

impl EdgePolyline {
    fn new(input: &[Point]) -> Self {
        debug_assert!(input.len() <= 6);
        let mut points = [Point::ZERO; 6];
        let mut len = 0;
        for point in input.iter().copied() {
            if len > 0 && vector_length(point - points[len - 1]) <= 0.001 {
                continue;
            }
            if len >= 2 {
                let incoming = points[len - 1] - points[len - 2];
                let outgoing = point - points[len - 1];
                if cross(incoming, outgoing).abs() <= 0.001 && dot(incoming, outgoing) >= 0.0 {
                    points[len - 1] = point;
                    continue;
                }
            }
            points[len] = point;
            len += 1;
        }
        Self { points, len }
    }

    fn as_slice(&self) -> &[Point] {
        &self.points[..self.len]
    }

    fn midpoint(&self) -> Point {
        self.point_at(0.5)
    }

    fn point_at(&self, t: f32) -> Point {
        let points = self.as_slice();
        if points.len() < 2 {
            return points.first().copied().unwrap_or(Point::ZERO);
        }
        let total = points
            .windows(2)
            .map(|segment| vector_length(segment[1] - segment[0]))
            .sum::<f32>();
        if total <= f32::EPSILON {
            return points[0];
        }
        let mut remaining = total * t.clamp(0.0, 1.0);
        for segment in points.windows(2) {
            let length = vector_length(segment[1] - segment[0]);
            if remaining <= length {
                return lerp_point(segment[0], segment[1], remaining / length.max(f32::EPSILON));
            }
            remaining -= length;
        }
        *points.last().expect("edge polyline has points")
    }
}

impl<N, E> Widget for NodeGraph<N, E>
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        // Descendant controls get first refusal. If a retained node child does
        // not handle the event, normal bubbling reaches the graph here.
        if !self.built_in_events {
            return;
        }
        let snapshot = ctx.observe(&self.state.signal, InvalidationKind::Paint);
        let config = self.config.normalized();
        if ctx.phase() == EventPhase::Capture {
            if snapshot.interactive
                && config.zoom_on_pinch
                && let Event::Pointer(pointer) = event
                && pointer.pointer_kind == PointerKind::Touch
                && self.handle_touch_gesture(ctx, pointer, config)
            {
                ctx.set_handled();
            }
            return;
        }
        if snapshot.interactive
            && config.zoom_on_pinch
            && let Event::Pointer(pointer) = event
            && pointer.pointer_kind == PointerKind::Touch
            && self.handle_touch_gesture(ctx, pointer, config)
        {
            ctx.set_handled();
            return;
        }

        if !snapshot.interactive
            && matches!(
                event,
                Event::Pointer(_) | Event::Keyboard(_) | Event::RawMouseMotion(_)
            )
        {
            if let Event::Pointer(pointer) = event
                && pointer.kind == PointerEventKind::Down
                && ctx.bounds().contains(pointer.position)
            {
                ctx.request_focus();
                ctx.set_handled();
            }
            return;
        }

        if let Event::Pointer(pointer) = event
            && pointer.kind == PointerEventKind::Down
            && pointer.button == Some(PointerButton::Primary)
        {
            let is_double_click = self.last_primary_down.is_some_and(|(time, position)| {
                ctx.current_time() - time <= config.double_click_interval
                    && vector_length(pointer.position - position) <= 4.0
            });
            self.last_primary_down =
                (!is_double_click).then_some((ctx.current_time(), pointer.position));
            if is_double_click && config.zoom_on_double_click {
                if let Some(node) = self
                    .picker(&snapshot, ctx.bounds())
                    .nodes_at(pointer.position, None, false)
                    .node
                {
                    self.emit(NodeGraphEvent::NodeDoubleClicked {
                        id: node.id.clone(),
                        position: pointer.position,
                    });
                } else {
                    self.emit(NodeGraphEvent::PaneDoubleClicked {
                        position: pointer.position,
                    });
                }
                let mut viewport = snapshot.viewport;
                viewport.zoom_at(
                    ctx.bounds(),
                    pointer.position,
                    1.2,
                    config.min_zoom,
                    config.max_zoom,
                );
                self.emit(NodeGraphEvent::ViewportChangeStarted(snapshot.viewport));
                if self.state.set_viewport(viewport) {
                    self.emit(NodeGraphEvent::ViewportChanged(viewport));
                }
                self.emit(NodeGraphEvent::ViewportChangeEnded(viewport));
                self.request_update(ctx);
                ctx.set_handled();
                return;
            }
        }

        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Scroll
                    && (config.zoom_on_scroll || config.pan_on_scroll)
                    && ctx.bounds().contains(pointer.position) =>
            {
                let delta = scroll_offset(pointer.scroll_delta, pointer.delta);
                let amount = if delta.y.abs() >= delta.x.abs() {
                    delta.y
                } else {
                    delta.x
                };
                let mut next = snapshot.viewport;
                if config.pan_on_scroll && !(pointer.modifiers.control || pointer.modifiers.meta) {
                    next.pan_by(Vector::new(
                        delta.x * config.pan_on_scroll_speed,
                        delta.y * config.pan_on_scroll_speed,
                    ));
                } else {
                    next.zoom_at(
                        ctx.bounds(),
                        pointer.position,
                        (amount * config.zoom_speed).exp(),
                        config.min_zoom,
                        config.max_zoom,
                    );
                }
                if self.state.set_viewport(next) {
                    self.emit(NodeGraphEvent::ViewportChangeStarted(snapshot.viewport));
                    self.emit(NodeGraphEvent::ViewportChanged(next));
                    self.emit(NodeGraphEvent::ViewportChangeEnded(next));
                    self.request_update(ctx);
                }
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && ctx.bounds().contains(pointer.position)
                    && matches!(
                        pointer.button,
                        Some(PointerButton::Middle | PointerButton::Secondary)
                    ) =>
            {
                self.interaction = Some(Interaction::Pan {
                    pointer_id: pointer.pointer_id,
                    last_position: pointer.position,
                    click_origin: (pointer.button == Some(PointerButton::Secondary))
                        .then_some(pointer.position),
                });
                self.emit(NodeGraphEvent::ViewportChangeStarted(snapshot.viewport));
                ctx.request_focus();
                ctx.request_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && ctx.bounds().contains(pointer.position) =>
            {
                let bounds = ctx.bounds();
                let picker = self.picker(&snapshot, bounds);
                let hits = picker.nodes_at(
                    pointer.position,
                    Some(HandleKind::Source),
                    config.nodes_resizable,
                );
                if let Some(hit) = hits.resize {
                    // The whole resize is one undo step.
                    self.state.begin_undo_group();
                    self.interaction = Some(Interaction::ResizeNode {
                        pointer_id: pointer.pointer_id,
                        node: hit.node.id.clone(),
                        direction: hit.direction,
                        start: pointer.position,
                        original_bounds: hit.node.bounds(),
                        origin: hit.node.origin,
                    });
                    self.emit(NodeGraphEvent::NodeResizeStarted {
                        id: hit.node.id.clone(),
                        direction: hit.direction,
                    });
                } else if config.edges_reconnectable
                    && let Some(hit) = picker.reconnect_at(pointer.position)
                {
                    let mut base = snapshot.graph.as_ref().clone();
                    base.remove_edge(&hit.edge.id);
                    self.end_connection();
                    self.reconnect_base = Some((Arc::new(base), hit.edge.connection()));
                    self.interaction = Some(Interaction::ReconnectEdge {
                        pointer_id: pointer.pointer_id,
                        edge: hit.edge.id.clone(),
                        endpoint: hit.endpoint,
                        fixed_position: hit.fixed_position,
                        fixed_side: hit.fixed_side,
                        current: pointer.position,
                    });
                    self.emit(NodeGraphEvent::EdgeReconnectStarted {
                        id: hit.edge.id.clone(),
                        endpoint: hit.endpoint,
                    });
                } else if config.nodes_connectable
                    && let Some(hit) = hits
                        .handle
                        .filter(|hit| hit.node.connectable && hit.handle.connectable)
                {
                    self.end_connection();
                    self.interaction = Some(Interaction::Connect {
                        pointer_id: pointer.pointer_id,
                        source: hit.node.id.clone(),
                        source_handle: hit.handle.id.clone(),
                        source_position: hit.position,
                        source_side: hit.handle.position,
                        current: pointer.position,
                    });
                    self.hovered_handle =
                        Some((hit.node.id.clone(), hit.handle.id.clone(), hit.handle.kind));
                    self.emit(NodeGraphEvent::ConnectionStarted {
                        source: hit.node.id.clone(),
                        handle: hit.handle.id.clone(),
                    });
                } else if let Some(node) = hits.node {
                    let id = node.id.clone();
                    self.emit(NodeGraphEvent::NodeClicked {
                        id: id.clone(),
                        position: pointer.position,
                    });
                    let draggable = node.draggable && config.nodes_draggable;
                    let mut changes = ElementChanges::default();
                    if config.elements_selectable && node.selectable {
                        self.state.update(|snapshot| {
                            apply_node_selection(
                                snapshot.graph_mut(),
                                &id,
                                pointer.modifiers.control || pointer.modifiers.meta,
                                &mut changes,
                            );
                        });
                    }
                    emit_element_changes(self, changes);

                    if draggable {
                        let current = self.state.snapshot();
                        let origins = current
                            .graph
                            .nodes
                            .iter()
                            .filter(|candidate| {
                                candidate.selected
                                    && candidate.draggable
                                    && !has_selected_ancestor(&current.graph, candidate)
                            })
                            .map(|candidate| (candidate.id.clone(), candidate.position))
                            .collect::<Vec<_>>();
                        if !origins.is_empty() {
                            let drag_axes = self
                                .presentation
                                .transformed(&id)
                                .filter(|p| !p.screen_space)
                                .and_then(|p| {
                                    current
                                        .viewport
                                        .transform(bounds)
                                        .inverse()
                                        .map(|inverse| p.transform.then(inverse))
                                });
                            let original_flow_bounds = dragged_subtree_bounds(
                                &current,
                                &self.presentation,
                                bounds,
                                &origins,
                            )
                            .unwrap_or_else(|| {
                                current
                                    .graph
                                    .node(&origins[0].0)
                                    .and_then(|node| current.graph.node_bounds(node))
                                    .unwrap_or(Rect::ZERO)
                            });
                            // The whole drag is one undo step.
                            self.state.begin_undo_group();
                            self.emit(NodeGraphEvent::NodeDragStarted(
                                origins.iter().map(|(id, _)| id.clone()).collect(),
                            ));
                            self.interaction = Some(Interaction::DragNodes {
                                pointer_id: pointer.pointer_id,
                                start_flow: current
                                    .viewport
                                    .screen_to_flow(bounds, pointer.position),
                                original_flow_bounds,
                                drag_axes,
                                last_pointer: pointer.position,
                                origins,
                            });
                        }
                    }
                } else if let Some(edge) = picker.edge_at(pointer.position) {
                    let id = edge.id.clone();
                    self.emit(NodeGraphEvent::EdgeClicked {
                        id: id.clone(),
                        position: pointer.position,
                    });
                    let mut changes = ElementChanges::default();
                    if config.elements_selectable && edge.selectable {
                        self.state.update(|snapshot| {
                            apply_edge_selection(
                                snapshot.graph_mut(),
                                &id,
                                pointer.modifiers.control || pointer.modifiers.meta,
                                &mut changes,
                            );
                        });
                    }
                    emit_element_changes(self, changes);
                } else if config.selection_on_drag || pointer.modifiers.shift {
                    self.emit(NodeGraphEvent::SelectionStarted);
                    self.interaction = Some(Interaction::Marquee {
                        pointer_id: pointer.pointer_id,
                        start: pointer.position,
                        current: pointer.position,
                        additive: pointer.modifiers.control || pointer.modifiers.meta,
                    });
                } else if config.pan_on_drag {
                    self.emit(NodeGraphEvent::PaneClicked {
                        position: pointer.position,
                    });
                    self.emit(NodeGraphEvent::ViewportChangeStarted(snapshot.viewport));
                    let mut changes = ElementChanges::default();
                    if config.elements_selectable {
                        self.state.update(|snapshot| {
                            clear_selection(snapshot.graph_mut(), &mut changes);
                        });
                    }
                    emit_element_changes(self, changes);
                    self.interaction = Some(Interaction::Pan {
                        pointer_id: pointer.pointer_id,
                        last_position: pointer.position,
                        click_origin: None,
                    });
                }

                ctx.request_focus();
                ctx.request_pointer_capture(pointer.pointer_id);
                self.request_update(ctx);
                ctx.set_handled();
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
                let bounds = ctx.bounds();
                let Some(interaction) = self.interaction.clone() else {
                    let picker = self.picker(&snapshot, bounds);
                    let hits = picker.nodes_at(pointer.position, None, false);
                    let next_handle = hits
                        .handle
                        .map(|hit| (hit.node.id.clone(), hit.handle.id.clone(), hit.handle.kind));
                    let next_node = hits.node.map(|node| node.id.clone());
                    let next_edge = if next_node.is_none() {
                        picker.edge_at(pointer.position).map(|edge| edge.id.clone())
                    } else {
                        None
                    };
                    if self.hovered_handle != next_handle
                        || self.hovered_node != next_node
                        || self.hovered_edge != next_edge
                    {
                        let previous_node = self.hovered_node.clone();
                        let previous_edge = self.hovered_edge.clone();
                        self.hovered_handle = next_handle;
                        self.hovered_node = next_node.clone();
                        self.hovered_edge = next_edge.clone();
                        if previous_node != next_node {
                            if let Some(id) = previous_node {
                                self.emit(NodeGraphEvent::NodeLeft(id));
                            }
                            if let Some(id) = next_node {
                                self.emit(NodeGraphEvent::NodeEntered(id));
                            }
                        }
                        if previous_edge != next_edge {
                            if let Some(id) = previous_edge {
                                self.emit(NodeGraphEvent::EdgeLeft(id));
                            }
                            if let Some(id) = next_edge {
                                self.emit(NodeGraphEvent::EdgeEntered(id));
                            }
                        }
                        ctx.request_paint();
                    }
                    return;
                };

                if interaction.pointer_id() != pointer.pointer_id {
                    return;
                }
                let auto_pan_enabled = match &interaction {
                    Interaction::DragNodes { .. } | Interaction::ResizeNode { .. } => {
                        config.auto_pan_on_node_drag
                    }
                    Interaction::Connect { .. } | Interaction::ReconnectEdge { .. } => {
                        config.auto_pan_on_connect
                    }
                    Interaction::Marquee { .. } => config.auto_pan_on_selection,
                    Interaction::Pan { .. } => false,
                };
                let mut auto_pan_axes = [true, true];
                match interaction {
                    Interaction::Pan {
                        pointer_id,
                        last_position,
                        click_origin,
                    } => {
                        // A right-press is a click until it moves this far.
                        let click_origin = click_origin
                            .filter(|origin| vector_length(pointer.position - *origin) <= 4.0);
                        let delta = if click_origin.is_some() {
                            Vector::ZERO
                        } else {
                            pointer.position - last_position
                        };
                        let mut viewport = snapshot.viewport;
                        viewport.pan_by(delta);
                        if self.state.set_viewport(viewport) {
                            self.emit(NodeGraphEvent::ViewportChanged(viewport));
                        }
                        self.interaction = Some(Interaction::Pan {
                            pointer_id,
                            last_position: if click_origin.is_some() {
                                last_position
                            } else {
                                pointer.position
                            },
                            click_origin,
                        });
                    }
                    Interaction::DragNodes {
                        pointer_id,
                        start_flow,
                        original_flow_bounds,
                        drag_axes,
                        last_pointer,
                        origins,
                    } => {
                        auto_pan_axes = drag_auto_pan_axes(bounds, last_pointer, pointer.position);
                        let mut post_pan_viewport = snapshot.viewport;
                        if auto_pan_enabled
                            && let Some(delta) = masked_auto_pan_delta(
                                bounds,
                                pointer.position,
                                config.auto_pan_margin,
                                config.auto_pan_speed,
                                auto_pan_axes,
                            )
                        {
                            post_pan_viewport.pan_by(delta);
                        }
                        let mut movement =
                            snapshot.viewport.screen_to_flow(bounds, pointer.position) - start_flow;
                        let inverse = drag_axes.and_then(sui_core::Transform::inverse);
                        let to_model = |delta| inverse.map_or(delta, |m| m.transform_vector(delta));
                        if let Some(grid) = config.snap_to_grid
                            && let Some((_, origin)) = origins.first()
                        {
                            let snapped = snap_point(*origin + to_model(movement), grid) - *origin;
                            movement = drag_axes.map_or(snapped, |m| m.transform_vector(snapped));
                        }
                        // Clamp the displayed footprint, then store positions
                        // back in model coordinates for undo and snapping.
                        let flow_delta = to_model(clamp_drag_delta_to_visible(
                            movement,
                            original_flow_bounds,
                            post_pan_viewport.visible_flow_rect(bounds),
                        ));
                        let mut changes = Vec::new();
                        self.state.update(|snapshot| {
                            for (id, origin) in &origins {
                                let position = *origin + flow_delta;
                                let graph = snapshot.graph_mut();
                                if graph.node(id).is_some_and(|node| node.position != position)
                                    && let Some(position) = graph.move_node(id, position)
                                {
                                    changes.push(NodeChange::Position {
                                        id: id.clone(),
                                        position,
                                        dragging: true,
                                    });
                                }
                            }
                        });
                        if !changes.is_empty() {
                            self.emit(NodeGraphEvent::NodesChanged(changes));
                        }
                        self.interaction = Some(Interaction::DragNodes {
                            pointer_id,
                            start_flow,
                            original_flow_bounds,
                            drag_axes,
                            last_pointer: pointer.position,
                            origins,
                        });
                    }
                    Interaction::ResizeNode {
                        pointer_id,
                        node,
                        direction,
                        start,
                        original_bounds,
                        origin,
                    } => {
                        let delta = pointer.position - start;
                        let zoom = snapshot.viewport.zoom.max(0.001);
                        let placement = self.presentation.transformed(&node);
                        let flow_delta = placement.and_then(|p| p.inverse).map_or_else(
                            || Vector::new(delta.x / zoom, delta.y / zoom),
                            |inverse| inverse.transform_vector(delta),
                        );
                        if let Some(model) = snapshot.graph.node(&node) {
                            let (position, size) = resized_node_geometry(
                                original_bounds,
                                origin,
                                direction,
                                flow_delta,
                                model.min_size,
                                model.max_size,
                                config.resize_keep_aspect_ratio || pointer.modifiers.shift,
                            );
                            // The size of a screen-space node is in points, but
                            // its upper-left anchor still moves in flow units.
                            let position = if placement.is_some_and(|p| p.screen_space) {
                                let offset =
                                    Vector::new(origin.x * size.width, origin.y * size.height);
                                let movement = position - original_bounds.origin - offset;
                                original_bounds.origin
                                    + Vector::new(movement.x / zoom, movement.y / zoom)
                                    + offset
                            } else {
                                position
                            };
                            if self.state.resize_node(&node, position, size) {
                                self.emit(NodeGraphEvent::NodesChanged(vec![
                                    NodeChange::Dimensions {
                                        id: node.clone(),
                                        position,
                                        size,
                                        resizing: true,
                                    },
                                ]));
                            }
                        }
                        self.interaction = Some(Interaction::ResizeNode {
                            pointer_id,
                            node,
                            direction,
                            start,
                            original_bounds,
                            origin,
                        });
                    }
                    Interaction::Marquee {
                        pointer_id,
                        start,
                        additive,
                        ..
                    } => {
                        self.interaction = Some(Interaction::Marquee {
                            pointer_id,
                            start,
                            current: pointer.position,
                            additive,
                        });
                    }
                    Interaction::Connect {
                        pointer_id,
                        source,
                        source_handle,
                        source_position,
                        source_side,
                        ..
                    } => {
                        self.interaction = Some(Interaction::Connect {
                            pointer_id,
                            source,
                            source_handle,
                            source_position,
                            source_side,
                            current: pointer.position,
                        });
                        self.update_connection_candidate(&snapshot, bounds, pointer.position);
                    }
                    Interaction::ReconnectEdge {
                        pointer_id,
                        edge,
                        endpoint,
                        fixed_position,
                        fixed_side,
                        ..
                    } => {
                        self.interaction = Some(Interaction::ReconnectEdge {
                            pointer_id,
                            edge,
                            endpoint,
                            fixed_position,
                            fixed_side,
                            current: pointer.position,
                        });
                        self.update_connection_candidate(&snapshot, bounds, pointer.position);
                    }
                }
                if auto_pan_enabled
                    && let Some(delta) = masked_auto_pan_delta(
                        bounds,
                        pointer.position,
                        config.auto_pan_margin,
                        config.auto_pan_speed,
                        auto_pan_axes,
                    )
                {
                    let mut viewport = self.state.viewport();
                    viewport.pan_by(delta);
                    if self.state.set_viewport(viewport) {
                        self.emit(NodeGraphEvent::ViewportChanged(viewport));
                    }
                }
                self.request_update(ctx);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    || pointer.kind == PointerEventKind::Cancel =>
            {
                let Some(interaction) = self.interaction.clone() else {
                    return;
                };
                if interaction.pointer_id() != pointer.pointer_id {
                    return;
                }
                let cancelled = pointer.kind == PointerEventKind::Cancel;
                let mut context_menu = None;
                match interaction {
                    Interaction::Pan { click_origin, .. } => {
                        self.emit(NodeGraphEvent::ViewportChangeEnded(self.state.viewport()));
                        if click_origin.is_some() && !cancelled {
                            context_menu = Some(
                                self.picker(&snapshot, ctx.bounds())
                                    .hit_test(pointer.position),
                            );
                        }
                    }
                    Interaction::DragNodes { origins, .. } => {
                        let current = self.state.snapshot();
                        let dragged_ids =
                            origins.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
                        let changes = origins
                            .iter()
                            .filter_map(|(id, _)| {
                                current.graph.node(id).map(|node| NodeChange::Position {
                                    id: id.clone(),
                                    position: node.position,
                                    dragging: false,
                                })
                            })
                            .collect::<Vec<_>>();
                        if !changes.is_empty() {
                            self.emit(NodeGraphEvent::NodesChanged(changes));
                        }
                        self.emit(NodeGraphEvent::NodeDragStopped(dragged_ids));
                        self.state.end_undo_group();
                    }
                    Interaction::ResizeNode { node, .. } => {
                        let current = self.state.snapshot();
                        if let Some(node) = current.graph.node(&node) {
                            self.emit(NodeGraphEvent::NodesChanged(vec![NodeChange::Dimensions {
                                id: node.id.clone(),
                                position: node.position,
                                size: node.size,
                                resizing: false,
                            }]));
                            self.emit(NodeGraphEvent::NodeResizeStopped {
                                id: node.id.clone(),
                                position: node.position,
                                size: node.size,
                            });
                        }
                        self.state.end_undo_group();
                    }
                    Interaction::Marquee {
                        start,
                        current,
                        additive,
                        ..
                    } if !cancelled => {
                        let selection = screen_rect_from_points(start, current);
                        let flow_selection = snapshot
                            .viewport
                            .screen_rect_to_flow(ctx.bounds(), selection);
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| {
                            apply_marquee_selection(
                                snapshot.graph_mut(),
                                &self.presentation,
                                flow_selection,
                                additive,
                                config.selection_mode,
                                &mut changes,
                            );
                        });
                        emit_element_changes(self, changes);
                        self.emit(NodeGraphEvent::SelectionEnded);
                    }
                    Interaction::Marquee { .. } => {
                        self.emit(NodeGraphEvent::SelectionEnded);
                    }
                    Interaction::Connect { .. } if !cancelled => {
                        self.update_connection_candidate(&snapshot, ctx.bounds(), pointer.position);
                        let mut completed = None;
                        match self.connection_candidate.take() {
                            Some(ConnectionCandidate {
                                connection,
                                verdict: Ok(()),
                                ..
                            }) => {
                                completed = Some(connection.clone());
                                self.emit(NodeGraphEvent::Connect(connection.clone()));
                                let edge = if let Some(factory) = &mut self.edge_factory {
                                    factory(connection)
                                } else {
                                    self.next_default_edge(connection)
                                };
                                let id = edge.id.clone();
                                if self.state.add_edge(edge).is_ok() {
                                    self.emit(NodeGraphEvent::EdgesChanged(vec![
                                        EdgeChange::Added { id },
                                    ]));
                                }
                            }
                            Some(ConnectionCandidate {
                                connection,
                                verdict: Err(reason),
                                ..
                            }) => {
                                self.emit(NodeGraphEvent::ConnectionRefused { connection, reason });
                            }
                            None => {}
                        }
                        self.emit(NodeGraphEvent::ConnectionEnded {
                            connection: completed,
                        });
                    }
                    Interaction::Connect { .. } => {
                        self.emit(NodeGraphEvent::ConnectionEnded { connection: None });
                    }
                    Interaction::ReconnectEdge { edge, .. } if !cancelled => {
                        self.update_connection_candidate(&snapshot, ctx.bounds(), pointer.position);
                        let mut completed = None;
                        match self.connection_candidate.take() {
                            Some(ConnectionCandidate {
                                connection,
                                verdict: Ok(()),
                                ..
                            }) => {
                                let replacement = connection.clone();
                                if self
                                    .state
                                    .update_edge(&edge, move |edge| edge.reconnect(replacement))
                                    .unwrap_or(false)
                                {
                                    completed = Some(connection.clone());
                                    self.emit(NodeGraphEvent::EdgesChanged(vec![
                                        EdgeChange::Reconnected {
                                            id: edge.clone(),
                                            connection,
                                        },
                                    ]));
                                }
                            }
                            Some(ConnectionCandidate {
                                connection,
                                verdict: Err(reason),
                                ..
                            }) => {
                                self.emit(NodeGraphEvent::ConnectionRefused { connection, reason });
                            }
                            None => {}
                        }
                        self.emit(NodeGraphEvent::EdgeReconnectEnded {
                            id: edge,
                            connection: completed,
                        });
                    }
                    Interaction::ReconnectEdge { edge, .. } => {
                        self.emit(NodeGraphEvent::EdgeReconnectEnded {
                            id: edge,
                            connection: None,
                        });
                    }
                }
                self.interaction = None;
                self.hovered_handle = None;
                self.end_connection();
                ctx.release_pointer_capture(pointer.pointer_id);
                if let Some(target) = context_menu {
                    self.open_context_menu(ctx, target, pointer.position);
                }
                self.request_update(ctx);
                ctx.set_handled();
            }
            Event::Semantics(semantics) => {
                if semantics.target == ctx.widget_id() {
                    match &semantics.action {
                        SemanticsActionRequest::Focus => ctx.request_focus(),
                        SemanticsActionRequest::Blur => ctx.clear_focus(),
                        SemanticsActionRequest::Custom { name, .. } if name == "Fit view" => {
                            self.state.fit_view(ctx.bounds().size, config.fit_view);
                        }
                        _ => return,
                    }
                    self.request_update(ctx);
                    ctx.set_handled();
                    return;
                }
                let Some(element) =
                    semantics_element_for(ctx.widget_id(), &snapshot, semantics.target)
                else {
                    return;
                };
                match &semantics.action {
                    SemanticsActionRequest::Focus => {
                        self.focused_element = Some(element);
                        ctx.request_focus();
                    }
                    SemanticsActionRequest::Blur => {
                        if self.focused_element.as_ref() == Some(&element) {
                            self.focused_element = None;
                        }
                    }
                    SemanticsActionRequest::Activate => {
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| match &element {
                            FocusedElement::Node(id) => {
                                apply_node_selection(snapshot.graph_mut(), id, false, &mut changes)
                            }
                            FocusedElement::Edge(id) => {
                                apply_edge_selection(snapshot.graph_mut(), id, false, &mut changes)
                            }
                        });
                        self.focused_element = Some(element);
                        emit_element_changes(self, changes);
                    }
                    SemanticsActionRequest::Custom { name, .. } if name == "Delete" => {
                        let deleted = match &element {
                            FocusedElement::Node(id) => {
                                self.state.delete_elements(std::slice::from_ref(id), &[])
                            }
                            FocusedElement::Edge(id) => {
                                self.state.delete_elements(&[], std::slice::from_ref(id))
                            }
                        };
                        let changes = ElementChanges {
                            nodes: deleted
                                .nodes
                                .into_iter()
                                .map(|node| NodeChange::Removed { id: node.id })
                                .collect(),
                            edges: deleted
                                .edges
                                .into_iter()
                                .map(|edge| EdgeChange::Removed { id: edge.id })
                                .collect(),
                        };
                        self.focused_element = None;
                        emit_element_changes(self, changes);
                    }
                    _ => return,
                }
                self.request_update(ctx);
                ctx.set_handled();
            }
            Event::Wake(WakeEvent::AnimationFrame { delta, .. }) => {
                if let Some(mut transition) = snapshot.viewport_transition {
                    if !self.viewport_transition_running {
                        self.viewport_transition_running = true;
                        self.emit(NodeGraphEvent::ViewportChangeStarted(transition.from));
                    }
                    let (viewport, finished) = transition.advance(*delta);
                    self.state.update(|snapshot| {
                        snapshot.viewport = viewport;
                        snapshot.viewport_transition = (!finished).then_some(transition);
                    });
                    self.emit(NodeGraphEvent::ViewportChanged(viewport));
                    if finished {
                        self.viewport_transition_running = false;
                        self.emit(NodeGraphEvent::ViewportChangeEnded(viewport));
                    } else {
                        ctx.request_animation_frame();
                    }
                    self.request_update(ctx);
                }
                if self.edge_painter.is_some()
                    && self.visible_edge_indices.iter().any(|index| {
                        snapshot
                            .graph
                            .edges
                            .get(*index)
                            .is_some_and(|edge| edge.animated && !edge.hidden)
                    })
                {
                    // Custom painters own the complete edge appearance and may
                    // animate it themselves, so preserve their repaint contract.
                    ctx.request_paint();
                    ctx.request_animation_frame();
                }
                let mut animation = self.edge_animation.borrow_mut();
                if !animation.edges.is_empty() {
                    // Wrap each particle after applying its edge's speed. Wrapping
                    // the shared clock resets fractional-speed edges every second.
                    animation.time += delta.max(0.0);
                    ctx.request(InvalidationRequest::new(
                        InvalidationTarget::Widget(self.edge_animation_layer.id()),
                        InvalidationKind::Paint,
                    ));
                    ctx.request_animation_frame();
                }
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Leave => {
                if self.interaction.is_none() {
                    let node = self.hovered_node.take();
                    let edge = self.hovered_edge.take();
                    let handle = self.hovered_handle.take();
                    let changed = node.is_some() || edge.is_some() || handle.is_some();
                    if let Some(id) = node {
                        self.emit(NodeGraphEvent::NodeLeft(id));
                    }
                    if let Some(id) = edge {
                        self.emit(NodeGraphEvent::EdgeLeft(id));
                    }
                    if changed {
                        ctx.request_paint();
                    }
                }
            }
            Event::Keyboard(key) if ctx.is_focused() && key.state == KeyState::Pressed => {
                match key.key.as_str() {
                    "Tab" => {
                        let elements = focusable_elements(&snapshot);
                        if elements.is_empty() {
                            return;
                        }
                        let current = self
                            .focused_element
                            .as_ref()
                            .and_then(|focused| elements.iter().position(|item| item == focused));
                        let next = if key.modifiers.shift {
                            current.map_or(elements.len() - 1, |index| {
                                index.checked_sub(1).unwrap_or(elements.len() - 1)
                            })
                        } else {
                            current.map_or(0, |index| (index + 1) % elements.len())
                        };
                        self.focused_element = Some(elements[next].clone());
                        ctx.request_focus();
                    }
                    "Enter" | " " if self.focused_element.is_some() => {
                        let element = self.focused_element.clone().unwrap();
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| match &element {
                            FocusedElement::Node(id) => {
                                apply_node_selection(snapshot.graph_mut(), id, false, &mut changes)
                            }
                            FocusedElement::Edge(id) => {
                                apply_edge_selection(snapshot.graph_mut(), id, false, &mut changes)
                            }
                        });
                        emit_element_changes(self, changes);
                    }
                    "Delete" | "Backspace" if config.delete_key_enabled => {
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| {
                            delete_selected(snapshot.graph_mut(), &mut changes);
                        });
                        emit_element_changes(self, changes);
                    }
                    "z" | "Z" if key.modifiers.control || key.modifiers.meta => {
                        if key.modifiers.shift {
                            if self.state.redo() {
                                self.emit(NodeGraphEvent::Redone);
                            }
                        } else if self.state.undo() {
                            self.emit(NodeGraphEvent::Undone);
                        }
                    }
                    "y" | "Y" if key.modifiers.control || key.modifiers.meta => {
                        if self.state.redo() {
                            self.emit(NodeGraphEvent::Redone);
                        }
                    }
                    "c" | "C" if key.modifiers.control || key.modifiers.meta => {
                        let selected = snapshot.graph.selected_node_ids();
                        if self.state.copy() {
                            self.emit(NodeGraphEvent::Copied(selected));
                        }
                    }
                    "x" | "X"
                        if (key.modifiers.control || key.modifiers.meta)
                            && config.delete_key_enabled =>
                    {
                        let selected = snapshot.graph.selected_node_ids();
                        if self.state.copy() {
                            self.emit(NodeGraphEvent::Copied(selected));
                            let mut changes = ElementChanges::default();
                            self.state.update(|snapshot| {
                                delete_selected(snapshot.graph_mut(), &mut changes);
                            });
                            emit_element_changes(self, changes);
                        }
                    }
                    "v" | "V" if key.modifiers.control || key.modifiers.meta => {
                        if let Ok(pasted) = self.state.paste()
                            && !pasted.is_empty()
                        {
                            self.emit(NodeGraphEvent::Pasted(pasted));
                            self.emit_selection();
                        }
                    }
                    "d" | "D" if key.modifiers.control || key.modifiers.meta => {
                        if let Ok(pasted) = self.state.duplicate()
                            && !pasted.is_empty()
                        {
                            self.emit(NodeGraphEvent::Pasted(pasted));
                            self.emit_selection();
                        }
                    }
                    "ContextMenu" => {
                        let (target, position) =
                            self.keyboard_context_target(&snapshot, ctx.bounds());
                        self.open_context_menu(ctx, target, position);
                    }
                    "F10" if key.modifiers.shift => {
                        let (target, position) =
                            self.keyboard_context_target(&snapshot, ctx.bounds());
                        self.open_context_menu(ctx, target, position);
                    }
                    "a" | "A" if key.modifiers.control || key.modifiers.meta => {
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| {
                            select_all(snapshot.graph_mut(), &mut changes);
                        });
                        emit_element_changes(self, changes);
                    }
                    "Escape" => {
                        self.interaction = None;
                        let mut changes = ElementChanges::default();
                        self.state.update(|snapshot| {
                            clear_selection(snapshot.graph_mut(), &mut changes);
                        });
                        emit_element_changes(self, changes);
                    }
                    "Home" => {
                        if self.state.fit_view(ctx.bounds().size, config.fit_view) {
                            self.emit(NodeGraphEvent::ViewportChanged(self.state.viewport()));
                        }
                    }
                    "=" | "+" | "-" => {
                        let mut viewport = snapshot.viewport;
                        let factor: f32 = if key.key == "-" { 1.0 / 1.2 } else { 1.2 };
                        viewport.zoom_at(
                            ctx.bounds(),
                            center(ctx.bounds()),
                            factor,
                            config.min_zoom,
                            config.max_zoom,
                        );
                        if self.state.set_viewport(viewport) {
                            self.emit(NodeGraphEvent::ViewportChanged(viewport));
                        }
                    }
                    "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => {
                        let step = if key.modifiers.shift { 10.0 } else { 1.0 };
                        let delta = match key.key.as_str() {
                            "ArrowLeft" => Vector::new(-step, 0.0),
                            "ArrowRight" => Vector::new(step, 0.0),
                            "ArrowUp" => Vector::new(0.0, -step),
                            _ => Vector::new(0.0, step),
                        };
                        let mut changes = Vec::new();
                        self.state.update(|snapshot| {
                            let graph = snapshot.graph_mut();
                            let ids = graph
                                .nodes
                                .iter()
                                .filter(|node| {
                                    node.selected
                                        && node.draggable
                                        && config.nodes_draggable
                                        && !has_selected_ancestor(graph, node)
                                })
                                .map(|node| node.id.clone())
                                .collect::<Vec<_>>();
                            for id in ids {
                                let mut position = graph.node(&id).unwrap().position + delta;
                                if let Some(grid) = config.snap_to_grid {
                                    position = snap_point(position, grid);
                                }
                                if let Some(position) = graph.move_node(&id, position) {
                                    changes.push(NodeChange::Position {
                                        id,
                                        position,
                                        dragging: false,
                                    });
                                }
                            }
                        });
                        if !changes.is_empty() {
                            self.emit(NodeGraphEvent::NodesChanged(changes));
                        }
                    }
                    _ => return,
                }
                self.request_update(ctx);
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let snapshot = self.state.snapshot();
        self.edge_animation_layer
            .measure(ctx, Constraints::tight(Size::ZERO));
        self.world_layer_active = self.edge_painter.is_none()
            && self.config.retain_edge_world
            && (self.config.retained_edge_world_min..=self.config.retained_edge_world_max)
                .contains(&snapshot.graph.edges.len());
        if self.world_layer_active {
            self.world_layer
                .measure(ctx, Constraints::tight(Size::ZERO));
        }
        if self.config.retain_node_world {
            for layer in &mut self.node_world_layers {
                layer.measure(ctx, Constraints::tight(Size::ZERO));
            }
        }
        self.last_measured_nodes_revision = snapshot.revisions.nodes;
        let structure_changed = self
            .node_widgets
            .reconcile(&snapshot.graph.nodes, &mut self.node_widget_registry);
        self.node_widgets.order_by(|id| {
            snapshot
                .spatial
                .node_index(id)
                .map(|index| node_paint_key(&snapshot, index))
        });
        let mut measured_sizes = Vec::new();
        for node in snapshot.graph.nodes.iter().filter(|node| !node.hidden) {
            let Some(entry) = self.node_widgets.get_mut(&node.id) else {
                continue;
            };
            let child_constraints = match node.size_mode {
                NodeSizeMode::Fixed => Constraints::tight(node.size),
                NodeSizeMode::Content { min, max } => Constraints::new(min, max),
            };
            let measured = entry.pod.measure(ctx, child_constraints);
            if matches!(node.size_mode, NodeSizeMode::Content { .. }) && measured != node.size {
                measured_sizes.push((node.id.clone(), measured));
            }
        }

        if !measured_sizes.is_empty() {
            // Sizes the graph measured are not edits to undo.
            self.state.update_untracked(|snapshot| {
                for (id, size) in &measured_sizes {
                    if let Some(node) = snapshot.graph_mut().node_mut(id) {
                        node.size = *size;
                    }
                }
            });
        }
        if structure_changed || !measured_sizes.is_empty() {
            ctx.request_arrange();
            ctx.request_paint();
            ctx.request_semantics();
        }

        constraints.clamp(Size::new(
            if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                self.desired_size.width
            },
            if constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                self.desired_size.height
            },
        ))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.edge_animation_layer.arrange(ctx, bounds);
        self.state.set_viewport_size(bounds.size);
        if !self.arranged_once && self.config.fit_view_on_init {
            self.state.fit_view(bounds.size, self.config.fit_view);
            ctx.request_paint();
            ctx.request_semantics();
        }
        let snapshot = ctx.observe_with(&self.state.signal, InvalidationKind::Transform);
        self.world_layer_active = self.edge_painter.is_none()
            && self.config.retain_edge_world
            && (self.config.retained_edge_world_min..=self.config.retained_edge_world_max)
                .contains(&snapshot.graph.edges.len());
        if self.world_layer_active {
            self.world_layer.arrange(ctx, bounds);
        }
        if snapshot.revisions.nodes != self.last_measured_nodes_revision {
            ctx.request_measure();
        }
        self.query_presentation.take();
        self.presentation = Presentation::resolve(&snapshot, bounds, &self.node_widget_registry);
        let visible = bounds.inflate(self.config.culling_margin, self.config.culling_margin);
        if self.config.cull_offscreen {
            self.visible_node_indices = self.presentation.nodes(&snapshot, bounds, visible);
            self.visible_edge_indices = self.presentation.edges(&snapshot, bounds, visible);
        } else {
            self.visible_node_indices = (0..snapshot.graph.nodes.len()).collect();
            self.visible_edge_indices = (0..snapshot.graph.edges.len()).collect();
            sort_node_indices(&snapshot, &mut self.visible_node_indices);
            sort_edge_indices(&snapshot, &mut self.visible_edge_indices);
        }

        let foreground_start = node_foreground_start(&snapshot, &self.visible_node_indices);
        let (background_node_indices, foreground_node_indices) =
            self.visible_node_indices.split_at(foreground_start);
        self.node_world_layer_active = [
            self.config.retain_node_world
                && uniform_custom_node_layer_candidate(
                    &snapshot,
                    background_node_indices,
                    &self.node_widgets,
                    &self.node_widget_registry,
                    self.config.retained_node_world_min,
                ),
            self.config.retain_node_world
                && uniform_custom_node_layer_candidate(
                    &snapshot,
                    foreground_node_indices,
                    &self.node_widgets,
                    &self.node_widget_registry,
                    self.config.retained_node_world_min,
                ),
        ];
        for (active, layer) in self
            .node_world_layer_active
            .iter()
            .zip(&mut self.node_world_layers)
        {
            if *active {
                layer.arrange(ctx, bounds);
            }
        }

        let next_active_node_widgets = self
            .visible_node_indices
            .iter()
            .filter_map(|index| snapshot.graph.nodes.get(*index))
            .filter(|node| !node.hidden && self.node_widgets.contains(&node.id))
            .map(|node| node.id.clone())
            .collect::<HashSet<_>>();
        let leaving_node_widgets = self
            .active_node_widgets
            .difference(&next_active_node_widgets)
            .cloned()
            .collect::<Vec<_>>();
        for id in leaving_node_widgets {
            if let Some(entry) = self.node_widgets.get_mut(&id) {
                if let Some(mask) = &entry.mask {
                    *mask.borrow_mut() = None;
                }
                entry.pod.set_inert(true);
                entry.pod.arrange(ctx, Rect::ZERO);
            }
        }

        let uniform = snapshot
            .viewport
            .to_canvas(bounds.size)
            .transform(bounds, Point::ZERO);
        for index in &self.visible_node_indices {
            let Some(node) = snapshot.graph.nodes.get(*index) else {
                continue;
            };
            if node.hidden {
                continue;
            }
            let Some(entry) = self.node_widgets.get_mut(&node.id) else {
                continue;
            };
            entry.pod.set_inert(false);
            let child_bounds = graph_node_bounds(&snapshot.graph, node);
            let placement = self.presentation.get(&node.id);
            if let Some(mask) = &entry.mask {
                *mask.borrow_mut() = placement.and_then(|p| p.region.clone());
            }
            let transform = placement.map_or(uniform, |p| p.transform);
            entry.pod.arrange_transformed(ctx, child_bounds, transform);
            self.presentation
                .include_widget_target(&snapshot, bounds, *index, &entry.pod, transform);
        }
        self.active_node_widgets = next_active_node_widgets;
        if self.visible_edge_indices.iter().any(|index| {
            snapshot
                .graph
                .edges
                .get(*index)
                .is_some_and(|edge| edge.animated && !edge.hidden)
        }) {
            ctx.request_animation_frame();
        }
        if snapshot.viewport_transition.is_some() {
            ctx.request_animation_frame();
        }
        self.arranged_once = true;
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let snapshot = ctx.observe(&self.state.signal);
        let theme = self.resolved_theme();
        let appearance = self.appearance.resolve(&theme);
        let bounds = ctx.bounds();
        let focused_node = match &self.focused_element {
            Some(FocusedElement::Node(id)) => Some(id),
            _ => None,
        };
        let focused_edge = match &self.focused_element {
            Some(FocusedElement::Edge(id)) => Some(id),
            _ => None,
        };

        CanvasSurface::new(snapshot.viewport.to_canvas(bounds.size))
            .grid_spacing(self.config.grid_spacing)
            .grid_style(match self.config.background_variant {
                BackgroundVariant::Dots => CanvasGridStyle::Dots,
                BackgroundVariant::Cross => CanvasGridStyle::Cross,
                BackgroundVariant::Lines => CanvasGridStyle::Lines,
            })
            .paint_background(ctx, bounds, appearance.background, appearance.grid);
        ctx.push_clip_rect(bounds);
        let foreground_start = node_foreground_start(&snapshot, &self.visible_node_indices);
        let (background_node_indices, foreground_node_indices) =
            self.visible_node_indices.split_at(foreground_start);
        let emphasis =
            |node: &Node<N>, handle: &Handle| self.handle_emphasis(&snapshot.graph, node, handle);
        let overlay = NodeOverlayOptions {
            presentation: &self.presentation,
            appearance,
            theme: &theme,
            hovered_handle: self.hovered_handle.as_ref(),
            nodes_resizable: self.config.nodes_resizable,
            handle_labels: self.config.handle_labels,
            focused_node,
            emphasis: &emphasis,
        };
        paint_nodes(
            ctx,
            &snapshot,
            bounds,
            background_node_indices,
            NodePaintOptions {
                appearance,
                hovered_node: self.hovered_node.as_ref(),
                theme: &theme,
                painter: self.node_painter.as_deref(),
                custom_nodes: &self.node_widgets,
                registry: &self.node_widget_registry,
                retained_layer_owner: self.node_world_layer_active[0]
                    .then(|| self.node_world_layers[0].id()),
                overlay,
            },
        );
        let retained_edges =
            self.paint_retained_edge_world(ctx, &snapshot, bounds, appearance.edge, focused_edge);
        paint_edges(
            ctx,
            &snapshot,
            bounds,
            &self.visible_edge_indices,
            retained_edges.as_deref(),
            EdgePaintOptions {
                presentation: &self.presentation,
                appearance,
                hovered_edge: self.hovered_edge.as_ref(),
                theme: &theme,
                painter: self.edge_painter.as_deref(),
                edges_reconnectable: self.config.edges_reconnectable,
                focused_edge,
            },
        );
        self.prepare_edge_animation(&snapshot, bounds, appearance, focused_edge);
        if !self.edge_animation.borrow().edges.is_empty() {
            self.edge_animation_layer.paint(ctx);
        }
        paint_connection(
            ctx,
            ConnectionPaint {
                interaction: self.interaction.as_ref(),
                candidate: self.connection_candidate.as_ref(),
                appearance,
                theme: &theme,
                kind: self.config.connection_line_kind,
                bounds,
            },
        );
        paint_nodes(
            ctx,
            &snapshot,
            bounds,
            foreground_node_indices,
            NodePaintOptions {
                appearance,
                hovered_node: self.hovered_node.as_ref(),
                theme: &theme,
                painter: self.node_painter.as_deref(),
                custom_nodes: &self.node_widgets,
                registry: &self.node_widget_registry,
                retained_layer_owner: self.node_world_layer_active[1]
                    .then(|| self.node_world_layers[1].id()),
                overlay,
            },
        );
        if let Some(Interaction::Marquee { start, current, .. }) = self.interaction {
            let rect = screen_rect_from_points(start, current);
            ctx.fill_rect(rect, appearance.marquee_fill);
            ctx.stroke_rect(rect, appearance.marquee_border, StrokeStyle::new(1.0));
        }
        ctx.pop_clip();

        let border = if ctx.is_focused() {
            theme.palette.focus_ring
        } else {
            theme.palette.border
        };
        ctx.stroke_rect(bounds, border, StrokeStyle::new(theme.metrics.border_width));
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let snapshot = ctx.observe(&self.state.signal);
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Canvas, ctx.bounds());
        node.name = Some(self.name.clone());
        node.description = Some(if self.built_in_events {
            "Node graph editor. Arrow keys move selected nodes; Delete removes selected elements; Control+Z and Control+Shift+Z undo and redo; Control+C, Control+X, Control+V, and Control+D copy, cut, paste, and duplicate; the Menu key or Shift+F10 opens a context menu; Home fits the graph."
                .to_string()
        } else {
            "Paint-only node graph surface controlled by application state.".to_string()
        });
        node.value = Some(SemanticsValue::Text(format!(
            "{} nodes, {} edges, {} selected, zoom {:.0}%",
            snapshot.graph.nodes.len(),
            snapshot.graph.edges.len(),
            snapshot.graph.selected_node_ids().len() + snapshot.graph.selected_edge_ids().len(),
            snapshot.viewport.zoom * 100.0
        )));
        node.state.focused = ctx.is_focused();
        if self.built_in_events {
            node.actions = vec![
                SemanticsAction::Focus,
                SemanticsAction::Custom("Fit view".into()),
            ];
        }
        ctx.push(node);

        for index in &self.visible_node_indices {
            let Some(graph_node) = snapshot.graph.nodes.get(*index) else {
                continue;
            };
            if graph_node.hidden {
                continue;
            }
            let element = FocusedElement::Node(graph_node.id.clone());
            let Some(flow_bounds) = snapshot.graph.node_bounds(graph_node) else {
                continue;
            };
            let mut node = SemanticsNode::new(
                element_semantics_id(ctx.widget_id(), &element),
                SemanticsRole::GenericContainer,
                self.presentation.node_rect(
                    graph_node,
                    snapshot.viewport,
                    ctx.bounds(),
                    flow_bounds,
                ),
            );
            node.parent = Some(ctx.widget_id());
            node.name = Some(
                graph_node
                    .aria_label
                    .clone()
                    .unwrap_or_else(|| graph_node.label.clone()),
            );
            node.description = Some(format!(
                "{} node with {} connection handles",
                graph_node.kind,
                graph_node.handles.len()
            ));
            node.state.selected = graph_node.selected;
            node.state.disabled = !graph_node.selectable;
            node.state.focused = self.focused_element.as_ref() == Some(&element);
            if self.built_in_events && graph_node.focusable {
                node.actions.push(SemanticsAction::Focus);
            }
            if self.built_in_events && graph_node.selectable {
                node.actions.push(SemanticsAction::Activate);
            }
            if self.built_in_events && graph_node.deletable {
                node.actions.push(SemanticsAction::Custom("Delete".into()));
            }
            ctx.push(node);
        }

        for index in &self.visible_node_indices {
            let Some(graph_node) = snapshot.graph.nodes.get(*index) else {
                continue;
            };
            if graph_node.hidden {
                continue;
            }
            let parent = element_semantics_id(
                ctx.widget_id(),
                &FocusedElement::Node(graph_node.id.clone()),
            );
            let node_name = graph_node
                .aria_label
                .as_deref()
                .unwrap_or(&graph_node.label);
            let radius = handle_hit_radius(snapshot.viewport.zoom);
            for handle in &graph_node.handles {
                let position = self.presentation.handle_point(
                    graph_node,
                    handle,
                    snapshot.viewport,
                    ctx.bounds(),
                    graph_node_bounds(&snapshot.graph, graph_node),
                );
                let mut node = SemanticsNode::new(
                    handle_semantics_id(ctx.widget_id(), &graph_node.id, handle),
                    SemanticsRole::GenericContainer,
                    Rect::new(
                        position.x - radius,
                        position.y - radius,
                        radius * 2.0,
                        radius * 2.0,
                    ),
                );
                node.parent = Some(parent);
                node.name = Some(handle.name().to_string());
                let connections = snapshot
                    .graph
                    .handle_connections(&graph_node.id, handle.kind, Some(&handle.id))
                    .len();
                node.description = Some(format!(
                    "{} of {node_name}, {}",
                    match handle.kind {
                        HandleKind::Source => "Output",
                        HandleKind::Target => "Input",
                    },
                    match connections {
                        0 => "not connected".to_string(),
                        1 => "1 connection".to_string(),
                        count => format!("{count} connections"),
                    }
                ));
                node.state.disabled = !handle.connectable;
                ctx.push(node);
            }
        }

        for index in &self.visible_edge_indices {
            let Some(edge) = snapshot.graph.edges.get(*index) else {
                continue;
            };
            if edge.hidden {
                continue;
            }
            let element = FocusedElement::Edge(edge.id.clone());
            let Some(flow_bounds) = snapshot.spatial.edge_bounds(&edge.id) else {
                continue;
            };
            let mut node = SemanticsNode::new(
                element_semantics_id(ctx.widget_id(), &element),
                SemanticsRole::GenericContainer,
                self.presentation.edge(&edge.id).map_or_else(
                    || {
                        snapshot
                            .viewport
                            .flow_rect_to_screen(ctx.bounds(), flow_bounds)
                    },
                    |geometry| {
                        geometry
                            .path
                            .bounds()
                            .inflate(EDGE_HIT_RADIUS, EDGE_HIT_RADIUS)
                    },
                ),
            );
            node.parent = Some(ctx.widget_id());
            node.name = Some(edge.aria_label.clone().unwrap_or_else(|| {
                edge.label
                    .clone()
                    .unwrap_or_else(|| format!("{} to {}", edge.source, edge.target))
            }));
            node.description = Some(format!("{:?} edge", edge.kind));
            node.state.selected = edge.selected;
            node.state.disabled = !edge.selectable;
            node.state.focused = self.focused_element.as_ref() == Some(&element);
            if self.built_in_events && edge.focusable {
                node.actions.push(SemanticsAction::Focus);
            }
            if self.built_in_events && edge.selectable {
                node.actions.push(SemanticsAction::Activate);
            }
            if self.built_in_events && edge.deletable {
                node.actions.push(SemanticsAction::Custom("Delete".into()));
            }
            ctx.push(node);
        }
        for index in &self.visible_node_indices {
            let Some(graph_node) = snapshot.graph.nodes.get(*index) else {
                continue;
            };
            self.node_widgets.semantics_node(ctx, &graph_node.id);
        }
    }

    fn depends_on_global_position(&self) -> bool {
        // The supplemental index holds points in the graph's event space.
        // A translated graph must refresh them along with its child pods.
        self.presentation.depends_on_origin()
    }

    fn accepts_focus(&self) -> bool {
        self.built_in_events
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, _focused: bool) {
        self.request_update(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if self.node_world_layer_active[0] {
            visitor.visit(&self.node_world_layers[0]);
        }
        if self.world_layer_active {
            visitor.visit(&self.world_layer);
        }
        visitor.visit(&self.edge_animation_layer);
        if self.node_world_layer_active[1] {
            visitor.visit(&self.node_world_layers[1]);
        }
        self.node_widgets.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if self.node_world_layer_active[0] {
            visitor.visit(&mut self.node_world_layers[0]);
        }
        if self.world_layer_active {
            visitor.visit(&mut self.world_layer);
        }
        visitor.visit(&mut self.edge_animation_layer);
        if self.node_world_layer_active[1] {
            visitor.visit(&mut self.node_world_layers[1]);
        }
        self.node_widgets.visit_children_mut(visitor);
    }
}

#[derive(Debug, Default)]
struct ElementChanges {
    nodes: Vec<NodeChange>,
    edges: Vec<EdgeChange>,
}

fn element_semantics_id(owner: WidgetId, element: &FocusedElement) -> WidgetId {
    let (tag, value) = match element {
        FocusedElement::Node(id) => (4_u64, id.as_str()),
        FocusedElement::Edge(id) => (5_u64, id.as_str()),
    };
    let mut hash = 0xcbf29ce484222325_u64 ^ owner.get();
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    const LOW_MASK: u64 = (1_u64 << 49) - 1;
    WidgetId::new((tag << 49) | (hash & LOW_MASK))
}

/// A stable semantics id for a handle, distinct from every element's.
fn handle_semantics_id(owner: WidgetId, node: &NodeId, handle: &Handle) -> WidgetId {
    let kind = match handle.kind {
        HandleKind::Source => 1_u8,
        HandleKind::Target => 2_u8,
    };
    let mut hash = 0xcbf29ce484222325_u64 ^ owner.get();
    for byte in node
        .as_str()
        .bytes()
        .chain([0])
        .chain(handle.id.as_str().bytes())
        .chain([kind])
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    const LOW_MASK: u64 = (1_u64 << 49) - 1;
    WidgetId::new((6_u64 << 49) | (hash & LOW_MASK))
}

fn semantics_element_for<N, E>(
    owner: WidgetId,
    snapshot: &GraphSnapshot<N, E>,
    target: WidgetId,
) -> Option<FocusedElement> {
    snapshot
        .graph
        .nodes
        .iter()
        .filter(|node| !node.hidden && node.focusable)
        .map(|node| FocusedElement::Node(node.id.clone()))
        .chain(
            snapshot
                .graph
                .edges
                .iter()
                .filter(|edge| !edge.hidden && edge.focusable)
                .map(|edge| FocusedElement::Edge(edge.id.clone())),
        )
        .find(|element| element_semantics_id(owner, element) == target)
}

fn focusable_elements<N, E>(snapshot: &GraphSnapshot<N, E>) -> Vec<FocusedElement> {
    snapshot
        .graph
        .nodes
        .iter()
        .filter(|node| !node.hidden && node.focusable)
        .map(|node| FocusedElement::Node(node.id.clone()))
        .chain(
            snapshot
                .graph
                .edges
                .iter()
                .filter(|edge| !edge.hidden && edge.focusable)
                .map(|edge| FocusedElement::Edge(edge.id.clone())),
        )
        .collect()
}

impl ElementChanges {
    fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }
}

fn emit_element_changes<N, E>(graph: &mut NodeGraph<N, E>, changes: ElementChanges)
where
    N: Clone + PartialEq + 'static,
    E: Clone + PartialEq + Default + 'static,
{
    if changes.is_empty() {
        return;
    }
    if !changes.nodes.is_empty() {
        graph.emit(NodeGraphEvent::NodesChanged(changes.nodes));
    }
    if !changes.edges.is_empty() {
        graph.emit(NodeGraphEvent::EdgesChanged(changes.edges));
    }
    graph.emit_selection();
}

fn apply_node_selection<N, E>(
    graph: &mut GraphModel<N, E>,
    id: &NodeId,
    toggle: bool,
    changes: &mut ElementChanges,
) {
    if toggle {
        if let Some(node) = graph.node_mut(id) {
            node.selected = !node.selected;
            changes.nodes.push(NodeChange::Selected {
                id: id.clone(),
                selected: node.selected,
            });
        }
        return;
    }

    for node in &mut graph.nodes {
        let selected = node.id == *id;
        if node.selected != selected {
            node.selected = selected;
            changes.nodes.push(NodeChange::Selected {
                id: node.id.clone(),
                selected,
            });
        }
    }
    for edge in &mut graph.edges {
        if edge.selected {
            edge.selected = false;
            changes.edges.push(EdgeChange::Selected {
                id: edge.id.clone(),
                selected: false,
            });
        }
    }
}

fn apply_edge_selection<N, E>(
    graph: &mut GraphModel<N, E>,
    id: &EdgeId,
    toggle: bool,
    changes: &mut ElementChanges,
) {
    if toggle {
        if let Some(edge) = graph.edge_mut(id) {
            edge.selected = !edge.selected;
            changes.edges.push(EdgeChange::Selected {
                id: id.clone(),
                selected: edge.selected,
            });
        }
        return;
    }

    for node in &mut graph.nodes {
        if node.selected {
            node.selected = false;
            changes.nodes.push(NodeChange::Selected {
                id: node.id.clone(),
                selected: false,
            });
        }
    }
    for edge in &mut graph.edges {
        let selected = edge.id == *id;
        if edge.selected != selected {
            edge.selected = selected;
            changes.edges.push(EdgeChange::Selected {
                id: edge.id.clone(),
                selected,
            });
        }
    }
}

fn clear_selection<N, E>(graph: &mut GraphModel<N, E>, changes: &mut ElementChanges) {
    for node in &mut graph.nodes {
        if node.selected {
            node.selected = false;
            changes.nodes.push(NodeChange::Selected {
                id: node.id.clone(),
                selected: false,
            });
        }
    }
    for edge in &mut graph.edges {
        if edge.selected {
            edge.selected = false;
            changes.edges.push(EdgeChange::Selected {
                id: edge.id.clone(),
                selected: false,
            });
        }
    }
}

fn select_all<N, E>(graph: &mut GraphModel<N, E>, changes: &mut ElementChanges) {
    for node in graph
        .nodes
        .iter_mut()
        .filter(|node| node.selectable && !node.hidden)
    {
        if !node.selected {
            node.selected = true;
            changes.nodes.push(NodeChange::Selected {
                id: node.id.clone(),
                selected: true,
            });
        }
    }
    for edge in graph
        .edges
        .iter_mut()
        .filter(|edge| edge.selectable && !edge.hidden)
    {
        if !edge.selected {
            edge.selected = true;
            changes.edges.push(EdgeChange::Selected {
                id: edge.id.clone(),
                selected: true,
            });
        }
    }
}

fn apply_marquee_selection<N, E>(
    graph: &mut GraphModel<N, E>,
    presentation: &Presentation,
    selection: Rect,
    additive: bool,
    mode: SelectionMode,
    changes: &mut ElementChanges,
) {
    for index in 0..graph.nodes.len() {
        let (selection, bounds) = {
            let node = &graph.nodes[index];
            if !node.selectable || node.hidden {
                continue;
            }
            if let Some(placed) = presentation.transformed(&node.id) {
                (presentation.project_rect(selection), placed.screen)
            } else {
                (selection, graph_node_bounds(graph, node))
            }
        };
        let node = &mut graph.nodes[index];
        let intersects = match mode {
            SelectionMode::Full => rect_contains_rect(selection, bounds),
            SelectionMode::Partial => bounds.intersection(selection).is_some(),
        };
        let selected = if additive {
            node.selected || intersects
        } else {
            intersects
        };
        if node.selected != selected {
            node.selected = selected;
            changes.nodes.push(NodeChange::Selected {
                id: node.id.clone(),
                selected,
            });
        }
    }
    let selected_edges = graph
        .edges
        .iter()
        .filter(|edge| edge.selectable && !edge.hidden)
        .map(|edge| {
            let selected = if let Some(edge) = presentation.edge(&edge.id) {
                edge_intersects_rect(edge, presentation.project_rect(selection), mode)
            } else {
                edge_geometry(graph, edge, Viewport::default(), Rect::ZERO)
                    .is_some_and(|geometry| edge_intersects_rect(&geometry, selection, mode))
            };
            (edge.id.clone(), selected)
        })
        .collect::<Vec<_>>();
    for (id, intersects) in selected_edges {
        let Some(edge) = graph.edge_mut(&id) else {
            continue;
        };
        let selected = if additive {
            edge.selected || intersects
        } else {
            intersects
        };
        if edge.selected != selected {
            edge.selected = selected;
            changes.edges.push(EdgeChange::Selected { id, selected });
        }
    }
}

fn edge_intersects_rect(geometry: &EdgeGeometry, selection: Rect, mode: SelectionMode) -> bool {
    match mode {
        SelectionMode::Full => {
            selection.contains(geometry.source) && selection.contains(geometry.target)
        }
        SelectionMode::Partial => match geometry.kind {
            EdgeKind::Straight => {
                segment_intersects_rect(geometry.source, geometry.target, selection)
            }
            EdgeKind::Step | EdgeKind::SmoothStep => geometry.polyline.is_some_and(|polyline| {
                polyline
                    .as_slice()
                    .windows(2)
                    .any(|segment| segment_intersects_rect(segment[0], segment[1], selection))
            }),
            EdgeKind::Bezier | EdgeKind::SimpleBezier => (0..=EDGE_HIT_STEPS).any(|step| {
                selection.contains(cubic_point(
                    geometry.source,
                    geometry.control_1,
                    geometry.control_2,
                    geometry.target,
                    step as f32 / EDGE_HIT_STEPS as f32,
                ))
            }),
        },
    }
}

fn delete_selected<N, E>(graph: &mut GraphModel<N, E>, changes: &mut ElementChanges) {
    let mut removed_nodes = graph
        .nodes
        .iter()
        .filter(|node| node.selected && node.deletable)
        .map(|node| node.id.clone())
        .collect::<HashSet<_>>();
    let selected_roots = removed_nodes.iter().cloned().collect::<Vec<_>>();
    for id in selected_roots {
        removed_nodes.extend(
            graph
                .descendants(&id)
                .into_iter()
                .map(|node| node.id.clone()),
        );
    }
    let removed_edges = graph
        .edges
        .iter()
        .filter(|edge| {
            (edge.selected && edge.deletable)
                || removed_nodes.contains(&edge.source)
                || removed_nodes.contains(&edge.target)
        })
        .map(|edge| edge.id.clone())
        .collect::<HashSet<_>>();

    graph.nodes.retain(|node| !removed_nodes.contains(&node.id));
    graph.edges.retain(|edge| !removed_edges.contains(&edge.id));
    changes.nodes.extend(
        removed_nodes
            .into_iter()
            .map(|id| NodeChange::Removed { id }),
    );
    changes.edges.extend(
        removed_edges
            .into_iter()
            .map(|id| EdgeChange::Removed { id }),
    );
}

fn has_selected_ancestor<N, E>(graph: &GraphModel<N, E>, node: &Node<N>) -> bool {
    let mut current = node.parent_id.as_ref();
    let mut seen = HashSet::new();
    while let Some(parent) = current {
        if !seen.insert(parent) {
            return false;
        }
        let Some(parent_node) = graph.node(parent) else {
            return false;
        };
        if parent_node.selected {
            return true;
        }
        current = parent_node.parent_id.as_ref();
    }
    false
}

fn node_paint_key<N, E>(snapshot: &GraphSnapshot<N, E>, index: usize) -> (i32, usize, bool, usize) {
    let node = &snapshot.graph.nodes[index];
    (
        node.z_index,
        node_depth_from_node(&snapshot.graph, node),
        node.selected,
        index,
    )
}

fn sort_node_indices<N, E>(snapshot: &GraphSnapshot<N, E>, indices: &mut [usize]) {
    // Pointer queries usually return just a handful of candidates. Never
    // allocate sort keys for the entire document for a local query.
    indices.sort_by_cached_key(|&index| node_paint_key(snapshot, index));
}

fn node_foreground_start<N, E>(snapshot: &GraphSnapshot<N, E>, indices: &[usize]) -> usize {
    indices
        .iter()
        .position(|index| {
            snapshot
                .graph
                .nodes
                .get(*index)
                .is_none_or(|node| node.z_index >= 0)
        })
        .unwrap_or(indices.len())
}

fn uniform_custom_node_layer_candidate<N, E>(
    snapshot: &GraphSnapshot<N, E>,
    indices: &[usize],
    custom_nodes: &RetainedNodeWidgets<N>,
    registry: &NodeWidgetRegistry<N>,
    minimum: usize,
) -> bool
where
    N: Clone + PartialEq + 'static,
{
    indices.len() >= minimum
        && indices.iter().all(|index| {
            snapshot.graph.nodes.get(*index).is_some_and(|node| {
                !node.hidden
                    && custom_nodes.contains(&node.id)
                    && registry.zoom_behavior(&node.kind).is_uniform()
            })
        })
}

fn node_depth_from_node<N, E>(graph: &GraphModel<N, E>, node: &Node<N>) -> usize {
    let Some(mut current) = node.parent_id.as_ref() else {
        return 0;
    };
    let mut depth = 0;
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(current) {
            break;
        }
        depth += 1;
        let Some(parent) = graph.node(current) else {
            break;
        };
        let Some(next) = parent.parent_id.as_ref() else {
            break;
        };
        current = next;
    }
    depth
}

fn sort_edge_indices<N, E>(snapshot: &GraphSnapshot<N, E>, indices: &mut [usize]) {
    indices.sort_by_key(|index| {
        snapshot
            .graph
            .edges
            .get(*index)
            .map_or((false, i32::MIN, *index), |edge| {
                (edge.selected, edge.z_index, *index)
            })
    });
}

/// Pick graph elements using only the model and its viewport. Use
/// [`NodeGraph::hit_test`] or [`NodeGraphSurface::hit_test`] for a view
/// that has registered widget shapes or non-uniform zoom policies.
pub fn node_graph_hit_test<N, E>(
    snapshot: &GraphSnapshot<N, E>,
    bounds: Rect,
    position: Point,
) -> NodeGraphHit {
    Picker {
        snapshot,
        bounds,
        presentation: &Presentation::default(),
        widgets: None,
    }
    .hit_test(position)
}

#[cfg(test)]
fn handle_position<N, E>(graph: &GraphModel<N, E>, node: &Node<N>, handle: &Handle) -> Point {
    let bounds = graph_node_bounds(graph, node);
    handle_position_in_bounds(bounds, handle)
}

fn handle_position_in_bounds(bounds: Rect, handle: &Handle) -> Point {
    match handle.position {
        HandlePosition::Left => {
            Point::new(bounds.x(), bounds.y() + bounds.height() * handle.offset)
        }
        HandlePosition::Right => {
            Point::new(bounds.max_x(), bounds.y() + bounds.height() * handle.offset)
        }
        HandlePosition::Top => Point::new(bounds.x() + bounds.width() * handle.offset, bounds.y()),
        HandlePosition::Bottom => {
            Point::new(bounds.x() + bounds.width() * handle.offset, bounds.max_y())
        }
    }
}

fn graph_node_bounds<N, E>(graph: &GraphModel<N, E>, node: &Node<N>) -> Rect {
    graph.node_bounds(node).unwrap_or_else(|| node.bounds())
}

fn resize_handle_points(rect: Rect) -> [(ResizeDirection, Point); 8] {
    let center_x = rect.x() + rect.width() * 0.5;
    let center_y = rect.y() + rect.height() * 0.5;
    [
        (ResizeDirection::NorthWest, rect.origin),
        (ResizeDirection::North, Point::new(center_x, rect.y())),
        (
            ResizeDirection::NorthEast,
            Point::new(rect.max_x(), rect.y()),
        ),
        (ResizeDirection::East, Point::new(rect.max_x(), center_y)),
        (
            ResizeDirection::SouthEast,
            Point::new(rect.max_x(), rect.max_y()),
        ),
        (ResizeDirection::South, Point::new(center_x, rect.max_y())),
        (
            ResizeDirection::SouthWest,
            Point::new(rect.x(), rect.max_y()),
        ),
        (ResizeDirection::West, Point::new(rect.x(), center_y)),
    ]
}

#[allow(clippy::too_many_arguments)]
fn resized_node_geometry(
    original: Rect,
    origin: Point,
    direction: ResizeDirection,
    delta: Vector,
    min_size: Size,
    max_size: Size,
    keep_aspect_ratio: bool,
) -> (Point, Size) {
    let west = matches!(
        direction,
        ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest
    );
    let east = matches!(
        direction,
        ResizeDirection::East | ResizeDirection::NorthEast | ResizeDirection::SouthEast
    );
    let north = matches!(
        direction,
        ResizeDirection::North | ResizeDirection::NorthEast | ResizeDirection::NorthWest
    );
    let south = matches!(
        direction,
        ResizeDirection::South | ResizeDirection::SouthEast | ResizeDirection::SouthWest
    );
    let mut left = original.x();
    let mut right = original.max_x();
    let mut top = original.y();
    let mut bottom = original.max_y();
    if west {
        left += delta.x;
    }
    if east {
        right += delta.x;
    }
    if north {
        top += delta.y;
    }
    if south {
        bottom += delta.y;
    }

    let min_width = min_size.width.max(1.0);
    let min_height = min_size.height.max(1.0);
    let max_width = max_size.width.max(min_width);
    let max_height = max_size.height.max(min_height);
    let mut width = (right - left).clamp(min_width, max_width);
    let mut height = (bottom - top).clamp(min_height, max_height);
    if keep_aspect_ratio {
        let aspect = original.width() / original.height().max(1.0);
        if matches!(direction, ResizeDirection::North | ResizeDirection::South) {
            width = (height * aspect).clamp(min_width, max_width);
        } else {
            height = (width / aspect.max(0.001)).clamp(min_height, max_height);
        }
    }
    if west {
        left = right - width;
    } else {
        right = left + width;
    }
    if north {
        top = bottom - height;
    } else {
        bottom = top + height;
    }
    let _ = (right, bottom);
    (
        Point::new(left + width * origin.x, top + height * origin.y),
        Size::new(width, height),
    )
}

fn endpoint<N, E>(
    graph: &GraphModel<N, E>,
    node: &Node<N>,
    requested: Option<&HandleId>,
    kind: HandleKind,
) -> (Point, HandlePosition) {
    endpoint_in_bounds(node, graph_node_bounds(graph, node), requested, kind)
}

fn endpoint_in_bounds<N>(
    node: &Node<N>,
    bounds: Rect,
    requested: Option<&HandleId>,
    kind: HandleKind,
) -> (Point, HandlePosition) {
    let handle = requested
        .and_then(|id| node.handle_by_id(id, kind))
        .or_else(|| node.first_handle(kind));
    handle.map_or_else(
        || match kind {
            HandleKind::Source => (
                Point::new(bounds.max_x(), bounds.y() + bounds.height() * 0.5),
                HandlePosition::Right,
            ),
            HandleKind::Target => (
                Point::new(bounds.x(), bounds.y() + bounds.height() * 0.5),
                HandlePosition::Left,
            ),
        },
        |handle| (handle_position_in_bounds(bounds, handle), handle.position),
    )
}

fn edge_geometry<N, E>(
    graph: &GraphModel<N, E>,
    edge: &Edge<E>,
    viewport: Viewport,
    bounds: Rect,
) -> Option<EdgeGeometry> {
    let source_node = graph.node(&edge.source)?;
    let target_node = graph.node(&edge.target)?;
    if source_node.hidden || target_node.hidden {
        return None;
    }
    let source_bounds = graph_node_bounds(graph, source_node);
    let target_bounds = graph_node_bounds(graph, target_node);
    let (source, source_side) = endpoint(
        graph,
        source_node,
        edge.source_handle.as_ref(),
        HandleKind::Source,
    );
    let (target, target_side) = endpoint(
        graph,
        target_node,
        edge.target_handle.as_ref(),
        HandleKind::Target,
    );
    // Bend limits are graph-space lengths, just like the retained edge world.
    // Project the same controls for direct drawing and precise hit testing.
    let (control_1, control_2) = crate::geometry::bezier_control_points(
        source,
        source_side,
        target,
        target_side,
        edge.kind,
        edge.path_options,
    );
    Some(make_edge_geometry_with_obstacles(
        viewport.flow_to_screen(bounds, source),
        source_side,
        viewport.flow_to_screen(bounds, target),
        target_side,
        edge.kind,
        edge.path_options,
        Some((
            viewport.flow_rect_to_screen(bounds, source_bounds),
            viewport.flow_rect_to_screen(bounds, target_bounds),
        )),
        Some((
            viewport.flow_to_screen(bounds, control_1),
            viewport.flow_to_screen(bounds, control_2),
        )),
    ))
}

fn edge_geometry_from_lookup<N, E>(
    nodes: &HashMap<&NodeId, (&Node<N>, Rect)>,
    edge: &Edge<E>,
) -> Option<EdgeGeometry> {
    let (source_node, source_bounds) = *nodes.get(&edge.source)?;
    let (target_node, target_bounds) = *nodes.get(&edge.target)?;
    if source_node.hidden || target_node.hidden {
        return None;
    }
    let (source, source_side) = endpoint_in_bounds(
        source_node,
        source_bounds,
        edge.source_handle.as_ref(),
        HandleKind::Source,
    );
    let (target, target_side) = endpoint_in_bounds(
        target_node,
        target_bounds,
        edge.target_handle.as_ref(),
        HandleKind::Target,
    );
    Some(make_edge_geometry_with_obstacles(
        source,
        source_side,
        target,
        target_side,
        edge.kind,
        edge.path_options,
        Some((source_bounds, target_bounds)),
        None,
    ))
}

fn make_edge_geometry(
    source: Point,
    source_side: HandlePosition,
    target: Point,
    target_side: HandlePosition,
    kind: EdgeKind,
    options: EdgePathOptions,
) -> EdgeGeometry {
    make_edge_geometry_with_obstacles(
        source,
        source_side,
        target,
        target_side,
        kind,
        options,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn make_edge_geometry_with_obstacles(
    source: Point,
    source_side: HandlePosition,
    target: Point,
    target_side: HandlePosition,
    kind: EdgeKind,
    options: EdgePathOptions,
    obstacles: Option<(Rect, Rect)>,
    bezier_controls: Option<(Point, Point)>,
) -> EdgeGeometry {
    let (control_1, control_2) = bezier_controls.unwrap_or_else(|| {
        crate::geometry::bezier_control_points(
            source,
            source_side,
            target,
            target_side,
            kind,
            options,
        )
    });
    let mut builder = Path::builder();
    builder.move_to(source);
    let (midpoint, source_tangent, target_tangent, polyline) = match kind {
        EdgeKind::Straight => {
            builder.line_to(target);
            (
                lerp_point(source, target, 0.5),
                target - source,
                target - source,
                None,
            )
        }
        EdgeKind::Step | EdgeKind::SmoothStep => {
            let polyline =
                step_edge_polyline(source, source_side, target, target_side, options, obstacles);
            let points = polyline.as_slice();
            if kind == EdgeKind::SmoothStep {
                append_rounded_polyline(&mut builder, points, options.border_radius);
            } else {
                for point in points.iter().copied().skip(1) {
                    builder.line_to(point);
                }
            }
            let source_tangent = points.get(1).copied().unwrap_or(target) - source;
            let target_tangent = target
                - points
                    .get(points.len().saturating_sub(2))
                    .copied()
                    .unwrap_or(source);
            (
                polyline.midpoint(),
                source_tangent,
                target_tangent,
                Some(polyline),
            )
        }
        EdgeKind::Bezier | EdgeKind::SimpleBezier => {
            builder.cubic_to(control_1, control_2, target);
            (
                cubic_point(source, control_1, control_2, target, 0.5),
                control_1 - source,
                target - control_2,
                None,
            )
        }
    };
    EdgeGeometry {
        path: builder.build(),
        source,
        target,
        control_1,
        control_2,
        midpoint,
        source_tangent,
        target_tangent,
        source_side,
        target_side,
        kind,
        polyline,
    }
}

fn step_edge_polyline(
    source: Point,
    source_side: HandlePosition,
    target: Point,
    target_side: HandlePosition,
    options: EdgePathOptions,
    obstacles: Option<(Rect, Rect)>,
) -> EdgePolyline {
    let source_direction = side_direction(source_side);
    let target_direction = side_direction(target_side);
    let target_is_behind_source = dot(target - source, source_direction) < 0.0;
    let source_is_behind_target = dot(source - target, target_direction) < 0.0;
    if (target_is_behind_source || source_is_behind_target)
        && let Some((source_bounds, target_bounds)) = obstacles
        && let Some(route) = obstacle_avoiding_step_polyline(
            source,
            source_direction,
            source_bounds,
            target,
            target_direction,
            target_bounds,
            options,
        )
    {
        return route;
    }

    let horizontal_source = matches!(source_side, HandlePosition::Left | HandlePosition::Right);
    if horizontal_source {
        let mid_x = ((source.x + target.x) * 0.5)
            + (source_direction.x * options.step_offset.max(0.0) * 0.25);
        EdgePolyline::new(&[
            source,
            Point::new(mid_x, source.y),
            Point::new(mid_x, target.y),
            target,
        ])
    } else {
        let mid_y = ((source.y + target.y) * 0.5)
            + (source_direction.y * options.step_offset.max(0.0) * 0.25);
        EdgePolyline::new(&[
            source,
            Point::new(source.x, mid_y),
            Point::new(target.x, mid_y),
            target,
        ])
    }
}

#[allow(clippy::too_many_arguments)]
fn obstacle_avoiding_step_polyline(
    source: Point,
    source_direction: Vector,
    source_bounds: Rect,
    target: Point,
    target_direction: Vector,
    target_bounds: Rect,
    options: EdgePathOptions,
) -> Option<EdgePolyline> {
    let clearance = options
        .step_offset
        .max(options.border_radius + 8.0)
        .max(20.0);
    let source_exit = source + scale_vector(source_direction, clearance);
    let target_exit = target + scale_vector(target_direction, clearance);
    let union = source_bounds.union(target_bounds);
    let left = union.x() - clearance;
    let right = union.max_x() + clearance;
    let top = union.y() - clearance;
    let bottom = union.max_y() + clearance;
    let candidates = [
        [
            source,
            source_exit,
            Point::new(source_exit.x, top),
            Point::new(target_exit.x, top),
            target_exit,
            target,
        ],
        [
            source,
            source_exit,
            Point::new(source_exit.x, bottom),
            Point::new(target_exit.x, bottom),
            target_exit,
            target,
        ],
        [
            source,
            source_exit,
            Point::new(left, source_exit.y),
            Point::new(left, target_exit.y),
            target_exit,
            target,
        ],
        [
            source,
            source_exit,
            Point::new(right, source_exit.y),
            Point::new(right, target_exit.y),
            target_exit,
            target,
        ],
    ];
    let route_is_clear = |points: &[Point; 6]| {
        points[1..5].windows(2).all(|segment| {
            !segment_crosses_rect_interior(segment[0], segment[1], source_bounds)
                && !segment_crosses_rect_interior(segment[0], segment[1], target_bounds)
        })
    };
    if let Some(points) = between_node_step_candidate(
        source,
        source_exit,
        source_direction,
        source_bounds,
        target,
        target_exit,
        target_bounds,
    ) && route_is_clear(&points)
    {
        return Some(EdgePolyline::new(&points));
    }

    let preference = if source_direction.x.abs() > source_direction.y.abs() {
        [0, 1, 2, 3]
    } else {
        [2, 3, 0, 1]
    };
    preference
        .into_iter()
        .map(|index| candidates[index])
        .find(route_is_clear)
        .map(|points| EdgePolyline::new(&points))
}

#[allow(clippy::too_many_arguments)]
fn between_node_step_candidate(
    source: Point,
    source_exit: Point,
    source_direction: Vector,
    source_bounds: Rect,
    target: Point,
    target_exit: Point,
    target_bounds: Rect,
) -> Option<[Point; 6]> {
    if source_direction.x.abs() > source_direction.y.abs() {
        let corridor = if source_bounds.max_y() <= target_bounds.y() {
            Some((source_bounds.max_y() + target_bounds.y()) * 0.5)
        } else if target_bounds.max_y() <= source_bounds.y() {
            Some((target_bounds.max_y() + source_bounds.y()) * 0.5)
        } else {
            None
        }?;
        Some([
            source,
            source_exit,
            Point::new(source_exit.x, corridor),
            Point::new(target_exit.x, corridor),
            target_exit,
            target,
        ])
    } else {
        let corridor = if source_bounds.max_x() <= target_bounds.x() {
            Some((source_bounds.max_x() + target_bounds.x()) * 0.5)
        } else if target_bounds.max_x() <= source_bounds.x() {
            Some((target_bounds.max_x() + source_bounds.x()) * 0.5)
        } else {
            None
        }?;
        Some([
            source,
            source_exit,
            Point::new(corridor, source_exit.y),
            Point::new(corridor, target_exit.y),
            target_exit,
            target,
        ])
    }
}

fn segment_crosses_rect_interior(start: Point, end: Point, rect: Rect) -> bool {
    const EPSILON: f32 = 0.001;
    if (start.y - end.y).abs() <= EPSILON {
        start.y > rect.y() + EPSILON
            && start.y < rect.max_y() - EPSILON
            && start.x.min(end.x) < rect.max_x() - EPSILON
            && start.x.max(end.x) > rect.x() + EPSILON
    } else if (start.x - end.x).abs() <= EPSILON {
        start.x > rect.x() + EPSILON
            && start.x < rect.max_x() - EPSILON
            && start.y.min(end.y) < rect.max_y() - EPSILON
            && start.y.max(end.y) > rect.y() + EPSILON
    } else {
        true
    }
}

fn append_rounded_polyline(builder: &mut sui_core::PathBuilder, points: &[Point], radius: f32) {
    if points.len() < 2 {
        return;
    }
    let radius = radius.max(0.0);
    for index in 1..points.len() - 1 {
        let previous = points[index - 1];
        let corner = points[index];
        let next = points[index + 1];
        let incoming = corner - previous;
        let outgoing = next - corner;
        let incoming_length = vector_length(incoming);
        let outgoing_length = vector_length(outgoing);
        let local_radius = radius.min(incoming_length * 0.5).min(outgoing_length * 0.5);
        let before =
            corner + scale_vector(incoming, -local_radius / incoming_length.max(f32::EPSILON));
        let after =
            corner + scale_vector(outgoing, local_radius / outgoing_length.max(f32::EPSILON));
        builder.line_to(before).quad_to(corner, after);
    }
    builder.line_to(*points.last().expect("polyline has points"));
}

fn side_direction(side: HandlePosition) -> Vector {
    match side {
        HandlePosition::Left => Vector::new(-1.0, 0.0),
        HandlePosition::Right => Vector::new(1.0, 0.0),
        HandlePosition::Top => Vector::new(0.0, -1.0),
        HandlePosition::Bottom => Vector::new(0.0, 1.0),
    }
}

fn edge_distance(geometry: &EdgeGeometry, point: Point) -> f32 {
    match geometry.kind {
        EdgeKind::Straight => point_segment_distance(point, geometry.source, geometry.target),
        EdgeKind::Step | EdgeKind::SmoothStep => {
            geometry.polyline.map_or(f32::INFINITY, |polyline| {
                polyline
                    .as_slice()
                    .windows(2)
                    .map(|segment| point_segment_distance(point, segment[0], segment[1]))
                    .fold(f32::INFINITY, f32::min)
            })
        }
        EdgeKind::Bezier | EdgeKind::SimpleBezier => {
            let mut distance = f32::INFINITY;
            let mut previous = geometry.source;
            for step in 1..=EDGE_HIT_STEPS {
                let current = cubic_point(
                    geometry.source,
                    geometry.control_1,
                    geometry.control_2,
                    geometry.target,
                    step as f32 / EDGE_HIT_STEPS as f32,
                );
                distance = distance.min(point_segment_distance(point, previous, current));
                previous = current;
            }
            distance
        }
    }
}

fn edge_particle_phase(time: f64, speed: f32, particle: usize) -> f32 {
    (time * f64::from(speed) + particle as f64 / 3.0).rem_euclid(1.0) as f32
}

/// A distance lookup shared by the particles on one edge. Sampling the drawn
/// path also keeps particles on the rounded corners of SmoothStep edges.
struct EdgeAnimationPath {
    samples: Vec<(Point, f32)>,
}

impl EdgeAnimationPath {
    fn new(path: &Path) -> Self {
        use sui_core::PathElement;

        const CURVE_STEPS: usize = 64;
        let mut samples = Vec::new();
        let mut current = Point::ZERO;
        let mut length = 0.0;
        for element in path.elements() {
            let start = current;
            let steps = match element {
                PathElement::QuadTo { .. } | PathElement::CubicTo { .. } => CURVE_STEPS,
                _ => 1,
            };
            for step in 1..=steps {
                let t = step as f32 / steps as f32;
                let point = match *element {
                    PathElement::MoveTo(to) | PathElement::LineTo(to) => to,
                    PathElement::QuadTo { ctrl, to } => {
                        lerp_point(lerp_point(start, ctrl, t), lerp_point(ctrl, to, t), t)
                    }
                    PathElement::CubicTo { ctrl1, ctrl2, to } => {
                        cubic_point(start, ctrl1, ctrl2, to, t)
                    }
                    // Edge paths are open, with a single contour.
                    PathElement::Close => continue,
                };
                if !matches!(element, PathElement::MoveTo(_)) {
                    length += vector_length(point - current);
                }
                samples.push((point, length));
                current = point;
            }
        }
        Self { samples }
    }

    fn point_at(&self, t: f32) -> Point {
        let Some(&(last, length)) = self.samples.last() else {
            return Point::ZERO;
        };
        let distance = length * t.clamp(0.0, 1.0);
        let index = self
            .samples
            .partition_point(|(_, length)| *length < distance);
        if index == 0 {
            return self.samples[0].0;
        }
        let Some(&(end, end_length)) = self.samples.get(index) else {
            return last;
        };
        let (start, start_length) = self.samples[index - 1];
        lerp_point(
            start,
            end,
            (distance - start_length) / (end_length - start_length),
        )
    }
}

struct EdgePaintOptions<'a, E> {
    presentation: &'a Presentation,
    appearance: ResolvedAppearance,
    hovered_edge: Option<&'a EdgeId>,
    theme: &'a DefaultTheme,
    painter: Option<&'a EdgePaintFn<E>>,
    edges_reconnectable: bool,
    focused_edge: Option<&'a EdgeId>,
}

fn edge_is_retained_world_candidate<E>(
    edge: &Edge<E>,
    hovered_edge: Option<&EdgeId>,
    focused_edge: Option<&EdgeId>,
) -> bool {
    !edge.hidden
        && !edge.selected
        && edge.label.is_none()
        && hovered_edge != Some(&edge.id)
        && focused_edge != Some(&edge.id)
}

fn paint_edges<N, E>(
    ctx: &mut PaintCtx,
    snapshot: &GraphSnapshot<N, E>,
    bounds: Rect,
    indices: &[usize],
    retained_edges: Option<&HashSet<EdgeId>>,
    options: EdgePaintOptions<'_, E>,
) {
    let EdgePaintOptions {
        presentation,
        appearance,
        hovered_edge,
        theme,
        painter,
        edges_reconnectable,
        focused_edge,
    } = options;
    for index in indices {
        let Some(edge) = snapshot.graph.edges.get(*index) else {
            continue;
        };
        if edge.hidden {
            continue;
        }
        if retained_edges.is_some_and(|retained| retained.contains(&edge.id)) {
            continue;
        }
        let Some(geometry) = presentation.edge_geometry(snapshot, edge, bounds) else {
            continue;
        };
        let hovered = hovered_edge == Some(&edge.id);
        let focused = focused_edge == Some(&edge.id);
        if let Some(painter) = painter {
            painter(
                ctx,
                edge,
                EdgePaintContext {
                    path: geometry.path.clone(),
                    source: geometry.source,
                    target: geometry.target,
                    midpoint: geometry.midpoint,
                    viewport: snapshot.viewport,
                    hovered,
                },
            );
            continue;
        }
        let color = if edge.selected || focused {
            appearance.edge_selected
        } else if hovered {
            appearance.edge_selected.with_alpha(0.72)
        } else {
            edge_source_color(&snapshot.graph, edge).unwrap_or(appearance.edge)
        };
        let width = if edge.selected || focused {
            2.5
        } else if hovered {
            2.0
        } else {
            1.5
        };
        ctx.stroke(geometry.path.clone(), color, StrokeStyle::new(width));
        if edge.selected && edges_reconnectable {
            if edge.reconnectable.allows(HandleKind::Source) {
                ctx.fill(Path::circle(geometry.source, 5.5), appearance.background);
                ctx.stroke(
                    Path::circle(geometry.source, 5.5),
                    appearance.edge_selected,
                    StrokeStyle::new(1.5),
                );
            }
            if edge.reconnectable.allows(HandleKind::Target) {
                ctx.fill(Path::circle(geometry.target, 5.5), appearance.background);
                ctx.stroke(
                    Path::circle(geometry.target, 5.5),
                    appearance.edge_selected,
                    StrokeStyle::new(1.5),
                );
            }
        }
        if let Some(marker) = edge.marker_start {
            paint_marker(
                ctx,
                geometry.source,
                scale_vector(geometry.source_tangent, -1.0),
                marker,
                color,
            );
        }
        if let Some(marker) = edge.marker_end {
            paint_marker(ctx, geometry.target, geometry.target_tangent, marker, color);
        }
        if let Some(label) = &edge.label {
            let text_style = TextStyle {
                font_size: theme.text.xs.size,
                line_height: theme.text.xs.line_height,
                color: theme.palette.text_muted,
                ..theme.body_text_style()
            };
            let measured = ctx
                .measure_text(label.clone(), text_style.clone())
                .ok()
                .map(|measurement| measurement.bounds.size)
                .unwrap_or(Size::new(label.len() as f32 * 7.0, 16.0));
            let label_rect = Rect::new(
                geometry.midpoint.x - (measured.width * 0.5) - 5.0,
                geometry.midpoint.y - (measured.height * 0.5) - 2.0,
                measured.width + 10.0,
                measured.height + 4.0,
            );
            ctx.fill(
                Path::rounded_rect(label_rect, 4.0),
                appearance.background.with_alpha(0.94),
            );
            ctx.draw_text(
                Rect::new(
                    label_rect.x() + 5.0,
                    label_rect.y() + 2.0,
                    measured.width,
                    measured.height,
                ),
                label.clone(),
                text_style,
            );
        }
    }
}

struct ConnectionPaint<'a> {
    interaction: Option<&'a Interaction>,
    candidate: Option<&'a ConnectionCandidate>,
    appearance: ResolvedAppearance,
    theme: &'a DefaultTheme,
    kind: EdgeKind,
    bounds: Rect,
}

/// The connection being dragged: to the pointer, or to the handle it snapped
/// to, in the accent color where the handle takes it and the danger color
/// with the reason where it does not.
fn paint_connection(ctx: &mut PaintCtx, options: ConnectionPaint<'_>) {
    let ConnectionPaint {
        interaction,
        candidate,
        appearance,
        theme,
        kind,
        bounds,
    } = options;
    let (geometry, pointer) = match interaction {
        Some(Interaction::Connect {
            source_position,
            source_side,
            current,
            ..
        }) => {
            let (end, end_side) = candidate
                .map_or((*current, opposite_side(*source_side)), |candidate| {
                    (candidate.position, candidate.side)
                });
            (
                make_edge_geometry(
                    *source_position,
                    *source_side,
                    end,
                    end_side,
                    kind,
                    EdgePathOptions::default(),
                ),
                *current,
            )
        }
        Some(Interaction::ReconnectEdge {
            endpoint,
            fixed_position,
            fixed_side,
            current,
            ..
        }) => {
            let (moving, moving_side) = candidate
                .map_or((*current, opposite_side(*fixed_side)), |candidate| {
                    (candidate.position, candidate.side)
                });
            let geometry = match endpoint {
                HandleKind::Source => make_edge_geometry(
                    moving,
                    moving_side,
                    *fixed_position,
                    *fixed_side,
                    kind,
                    EdgePathOptions::default(),
                ),
                HandleKind::Target => make_edge_geometry(
                    *fixed_position,
                    *fixed_side,
                    moving,
                    moving_side,
                    kind,
                    EdgePathOptions::default(),
                ),
            };
            (geometry, *current)
        }
        _ => return,
    };
    let verdict = candidate.map(|candidate| &candidate.verdict);
    let color = match verdict {
        Some(Ok(())) => appearance.selection,
        Some(Err(_)) => theme.palette.danger,
        None => appearance.edge_selected.with_alpha(0.86),
    };
    ctx.stroke(geometry.path, color, StrokeStyle::new(2.0));
    if let Some(Err(reason)) = verdict {
        paint_refusal(ctx, theme, bounds, pointer, reason);
    }
}

/// Why the handle under a connection refuses it, in a note beside the
/// pointer.
fn paint_refusal(
    ctx: &mut PaintCtx,
    theme: &DefaultTheme,
    bounds: Rect,
    pointer: Point,
    reason: &str,
) {
    const PADDING: f32 = 8.0;
    let style = TextStyle {
        font_size: theme.text.xs.size,
        line_height: theme.text.xs.line_height,
        color: theme.palette.danger_soft_text,
        ..theme.body_text_style()
    };
    let width = ctx
        .measure_text(reason.to_string(), style.clone())
        .ok()
        .map(|measurement| measurement.bounds.width())
        .unwrap_or(reason.len() as f32 * 6.5);
    let mut note = Rect::new(
        pointer.x + 14.0,
        pointer.y + 14.0,
        width + PADDING * 2.0,
        style.line_height + PADDING,
    );
    if note.max_x() > bounds.max_x() {
        note = Rect::new(
            pointer.x - 14.0 - note.width(),
            note.y(),
            note.width(),
            note.height(),
        );
    }
    if note.max_y() > bounds.max_y() {
        note = Rect::new(
            note.x(),
            pointer.y - 14.0 - note.height(),
            note.width(),
            note.height(),
        );
    }
    // Opaque beneath the tint, so edges behind the note do not show through.
    ctx.fill_rrect(note, [6.0; 4], theme.palette.surface_raised);
    ctx.fill_rrect_bordered(
        note,
        [6.0; 4],
        theme.palette.danger_soft,
        Border {
            width: 1.0,
            color: theme.palette.danger_border,
        },
    );
    paint_text_line(
        ctx,
        Rect::new(
            note.x() + PADDING,
            note.y(),
            note.width() - PADDING * 2.0,
            note.height(),
        ),
        reason,
        &style,
        TextAlign::Start,
    );
}

struct NodePaintOptions<'a, N> {
    appearance: ResolvedAppearance,
    hovered_node: Option<&'a NodeId>,
    theme: &'a DefaultTheme,
    painter: Option<&'a NodePaintFn<N>>,
    custom_nodes: &'a RetainedNodeWidgets<N>,
    registry: &'a NodeWidgetRegistry<N>,
    retained_layer_owner: Option<WidgetId>,
    overlay: NodeOverlayOptions<'a, N>,
}

fn paint_nodes<N, E>(
    ctx: &mut PaintCtx,
    snapshot: &GraphSnapshot<N, E>,
    bounds: Rect,
    indices: &[usize],
    options: NodePaintOptions<'_, N>,
) where
    N: Clone + PartialEq + 'static,
{
    let NodePaintOptions {
        appearance,
        hovered_node,
        theme,
        painter,
        custom_nodes,
        registry,
        retained_layer_owner,
        overlay,
    } = options;
    let label_style = TextStyle {
        font_size: theme.text.sm.size,
        line_height: theme.text.sm.line_height,
        color: appearance.node_text,
        ..theme.body_text_style()
    };
    let canvas_viewport = snapshot.viewport.to_canvas(bounds.size);
    let shared_transform = canvas_viewport.transform(bounds, Point::ZERO);
    let mut cursor = 0;
    while cursor < indices.len() {
        let uniform_custom = retained_layer_owner.is_some()
            && indices
                .get(cursor)
                .and_then(|index| snapshot.graph.nodes.get(*index))
                .is_some_and(|node| {
                    custom_nodes.contains(&node.id)
                        && registry.zoom_behavior(&node.kind).is_uniform()
                });
        if uniform_custom {
            let start = cursor;
            while indices
                .get(cursor)
                .and_then(|index| snapshot.graph.nodes.get(*index))
                .is_some_and(|node| {
                    custom_nodes.contains(&node.id)
                        && registry.zoom_behavior(&node.kind).is_uniform()
                })
            {
                cursor += 1;
            }
            ctx.with_transform(shared_transform, |ctx| {
                let layer_bounds = snapshot.graph.bounds().unwrap_or(Rect::ZERO);
                let paint_group = |ctx: &mut PaintCtx| {
                    for index in &indices[start..cursor] {
                        let Some(node) = snapshot.graph.nodes.get(*index) else {
                            continue;
                        };
                        let rect = graph_node_bounds(&snapshot.graph, node);
                        paint_default_node_body(
                            ctx,
                            node,
                            rect,
                            Viewport::new(snapshot.viewport.x, snapshot.viewport.y, 1.0),
                            1.0,
                            appearance,
                            theme,
                            hovered_node == Some(&node.id),
                            false,
                            &label_style,
                        );
                        custom_nodes.paint_node(ctx, &node.id);
                    }
                };
                if let Some(owner) = retained_layer_owner {
                    ctx.with_retained_scene_layer(owner, layer_bounds, paint_group);
                } else {
                    paint_group(ctx);
                }
            });
            // The retained layer must stay identical while the graph zooms,
            // and overlays are sized in screen pixels, so this group's
            // overlays follow all of its bodies instead of each its own.
            for index in &indices[start..cursor] {
                let Some(node) = snapshot.graph.nodes.get(*index) else {
                    continue;
                };
                let rect = snapshot
                    .viewport
                    .flow_rect_to_screen(bounds, graph_node_bounds(&snapshot.graph, node));
                if rect.intersection(bounds).is_some() {
                    paint_node_overlay(ctx, snapshot, bounds, node, rect, overlay);
                }
            }
            continue;
        }

        let Some(index) = indices.get(cursor) else {
            break;
        };
        cursor += 1;
        let Some(node) = snapshot.graph.nodes.get(*index) else {
            continue;
        };
        if node.hidden {
            continue;
        }
        let rect = overlay.presentation.node_rect(
            node,
            snapshot.viewport,
            bounds,
            graph_node_bounds(&snapshot.graph, node),
        );
        if rect.intersection(bounds).is_none() {
            continue;
        }
        let hovered = hovered_node == Some(&node.id);
        if let Some(placed) = overlay.presentation.transformed(&node.id) {
            ctx.with_transform(placed.transform, |ctx| {
                paint_default_node_body(
                    ctx,
                    node,
                    placed.local,
                    Viewport::default(),
                    1.0,
                    appearance,
                    theme,
                    hovered,
                    false,
                    &label_style,
                );
                custom_nodes.paint_node(ctx, &node.id);
            });
        } else if custom_nodes.contains(&node.id) {
            paint_default_node_body(
                ctx,
                node,
                rect,
                snapshot.viewport,
                1.0,
                appearance,
                theme,
                hovered,
                false,
                &label_style,
            );
            custom_nodes.paint_node(ctx, &node.id);
        } else if let Some(painter) = painter {
            painter(
                ctx,
                node,
                NodePaintContext {
                    bounds: rect,
                    viewport: snapshot.viewport,
                    hovered,
                },
            );
        } else {
            paint_default_node_body(
                ctx,
                node,
                rect,
                snapshot.viewport,
                1.0,
                appearance,
                theme,
                hovered,
                true,
                &label_style,
            );
        }
        paint_node_overlay(ctx, snapshot, bounds, node, rect, overlay);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_default_node_body<N>(
    ctx: &mut PaintCtx,
    node: &Node<N>,
    rect: Rect,
    viewport: Viewport,
    command_scale: f32,
    appearance: ResolvedAppearance,
    theme: &DefaultTheme,
    hovered: bool,
    paint_label: bool,
    label_style: &TextStyle,
) {
    let fill = if hovered {
        appearance.node_hovered
    } else {
        appearance.node
    };
    let command_scale = command_scale.max(0.001);
    let corner_radius = (theme.metrics.corner_radius * viewport.zoom)
        .clamp(3.0, theme.metrics.corner_radius * 1.5)
        / command_scale;
    let border = if node.selected {
        appearance.selection
    } else {
        appearance.node_border
    };
    ctx.fill_rrect_bordered(
        rect,
        [corner_radius; 4],
        fill,
        Border {
            width: (if node.selected { 2.25 } else { 1.0 }) / command_scale,
            color: border,
        },
    );

    if paint_label && rect.width() >= 28.0 && rect.height() >= 18.0 {
        let padding = (12.0 * viewport.zoom).clamp(6.0, 14.0);
        ctx.push_clip_rect(rect);
        ctx.draw_text(
            Rect::new(
                rect.x() + padding,
                rect.y() + padding,
                (rect.width() - (padding * 2.0)).max(1.0),
                (rect.height() - (padding * 2.0)).max(1.0),
            ),
            node.label.clone(),
            label_style.clone(),
        );
        ctx.pop_clip();
    }
}

type HandleEmphasisFn<'a, N> = dyn Fn(&Node<N>, &Handle) -> HandleEmphasis + 'a;

struct NodeOverlayOptions<'a, N> {
    presentation: &'a Presentation,
    appearance: ResolvedAppearance,
    theme: &'a DefaultTheme,
    hovered_handle: Option<&'a (NodeId, HandleId, HandleKind)>,
    nodes_resizable: bool,
    handle_labels: bool,
    focused_node: Option<&'a NodeId>,
    emphasis: &'a HandleEmphasisFn<'a, N>,
}

impl<N> Clone for NodeOverlayOptions<'_, N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N> Copy for NodeOverlayOptions<'_, N> {}

/// Paints what sits on top of one node's body: its selection ring, resize
/// handles, and connection handles with their labels.
///
/// It runs right after that node's body, so a node stacked above covers these
/// along with the body they belong to. `rect` is the node's screen bounds.
fn paint_node_overlay<N, E>(
    ctx: &mut PaintCtx,
    snapshot: &GraphSnapshot<N, E>,
    bounds: Rect,
    node: &Node<N>,
    rect: Rect,
    options: NodeOverlayOptions<'_, N>,
) {
    let NodeOverlayOptions {
        presentation,
        appearance,
        theme,
        hovered_handle,
        nodes_resizable,
        handle_labels,
        focused_node,
        emphasis,
    } = options;
    if node.selected || focused_node == Some(&node.id) {
        let outline = |ctx: &mut PaintCtx, rect| {
            ctx.stroke(
                Path::rounded_rect(rect, 5.0),
                appearance.selection,
                StrokeStyle::new(2.25),
            )
        };
        if let Some(placed) = presentation.transformed(&node.id) {
            ctx.push_transform(placed.transform);
            outline(ctx, placed.local);
            ctx.pop_transform();
        } else {
            outline(ctx, rect);
        }
        if nodes_resizable && node.resizable {
            for (_, point) in presentation.grips(&node.id, rect) {
                let handle = Rect::new(point.x - 3.5, point.y - 3.5, 7.0, 7.0);
                ctx.fill_rrect_bordered(
                    handle,
                    [0.0; 4],
                    appearance.background,
                    Border {
                        width: 1.5,
                        color: appearance.selection,
                    },
                );
            }
        }
    }
    for handle in &node.handles {
        let position = presentation.handle_point(
            node,
            handle,
            snapshot.viewport,
            bounds,
            graph_node_bounds(&snapshot.graph, node),
        );
        let radius = handle_paint_radius(snapshot.viewport.zoom);
        let hovered = hovered_handle.is_some_and(|(node_id, handle_id, kind)| {
            node_id == &node.id && handle_id == &handle.id && *kind == handle.kind
        });
        let emphasis = emphasis(node, handle);
        let color = handle.color.unwrap_or(match handle.kind {
            HandleKind::Source => appearance.source_handle,
            HandleKind::Target => appearance.target_handle,
        });
        if emphasis == HandleEmphasis::Available {
            ctx.stroke(
                Path::circle(position, radius + 3.5),
                appearance.selection.with_alpha(0.72),
                StrokeStyle::new(1.5),
            );
        }
        if hovered {
            ctx.fill(
                Path::circle(position, radius + 3.0),
                appearance.selection.with_alpha(0.22),
            );
        }
        ctx.fill_rrect_bordered(
            Rect::new(
                position.x - radius,
                position.y - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            [radius; 4],
            if !handle.connectable {
                color.with_alpha(0.38)
            } else if emphasis == HandleEmphasis::Dimmed {
                color.with_alpha(0.25)
            } else {
                color
            },
            Border {
                width: 1.25,
                color: appearance.background,
            },
        );
        if handle_labels && let Some(label) = &handle.label {
            paint_handle_label(
                ctx,
                theme,
                rect,
                position,
                radius,
                handle.position,
                label,
                snapshot.viewport.zoom,
                emphasis == HandleEmphasis::Dimmed,
            );
        }
    }
}

/// A handle's label, inside its node beside the handle and centered on it,
/// scaled with the graph and left out when too small to read.
#[allow(clippy::too_many_arguments)]
fn paint_handle_label(
    ctx: &mut PaintCtx,
    theme: &DefaultTheme,
    node_rect: Rect,
    anchor: Point,
    radius: f32,
    side: HandlePosition,
    label: &str,
    zoom: f32,
    dimmed: bool,
) {
    let font_size = theme.text.xs.size * zoom;
    if font_size < 7.0 {
        return;
    }
    let style = TextStyle {
        font_size,
        line_height: theme.text.xs.line_height * zoom,
        color: theme
            .palette
            .text_muted
            .with_alpha(if dimmed { 0.45 } else { 1.0 }),
        ..theme.body_text_style()
    };
    let height = style.line_height;
    let gap = radius + 4.0 * zoom;
    // Beside a side handle, a row centered on it; below or above a top or
    // bottom handle, a row centered across it.
    let across = (anchor.x - node_rect.x())
        .min(node_rect.max_x() - anchor.x)
        .max(0.0);
    let (row, align) = match side {
        HandlePosition::Left => (
            Rect::new(
                anchor.x + gap,
                anchor.y - height * 0.5,
                (node_rect.max_x() - anchor.x - gap).max(0.0),
                height,
            ),
            TextAlign::Start,
        ),
        HandlePosition::Right => (
            Rect::new(
                node_rect.x(),
                anchor.y - height * 0.5,
                (anchor.x - gap - node_rect.x()).max(0.0),
                height,
            ),
            TextAlign::End,
        ),
        HandlePosition::Top => (
            Rect::new(anchor.x - across, anchor.y + gap, across * 2.0, height),
            TextAlign::Center,
        ),
        HandlePosition::Bottom => (
            Rect::new(
                anchor.x - across,
                anchor.y - gap - height,
                across * 2.0,
                height,
            ),
            TextAlign::Center,
        ),
    };
    ctx.push_clip_rect(node_rect);
    paint_text_line(ctx, row, label, &style, align);
    ctx.pop_clip();
}

/// The color an edge takes from its source handle, if that handle has one.
fn edge_source_color<N, E>(graph: &GraphModel<N, E>, edge: &Edge<E>) -> Option<Color> {
    source_handle_color(graph.node(&edge.source)?, edge)
}

fn source_handle_color<N, E>(node: &Node<N>, edge: &Edge<E>) -> Option<Color> {
    let handle = match &edge.source_handle {
        Some(id) => node.handle_by_id(id, HandleKind::Source),
        None => node.first_handle(HandleKind::Source),
    }?;
    handle.color.map(|color| color.with_alpha(0.82))
}

fn paint_marker(
    ctx: &mut PaintCtx,
    target: Point,
    tangent: Vector,
    marker: EdgeMarker,
    color: Color,
) {
    let length = vector_length(tangent);
    if length <= 0.001 {
        return;
    }
    let direction = Vector::new(tangent.x / length, tangent.y / length);
    let perpendicular = Vector::new(-direction.y, direction.x);
    let base = target + scale_vector(direction, -9.0);
    match marker {
        EdgeMarker::Circle => ctx.fill(Path::circle(target, 4.5), color),
        EdgeMarker::Arrow | EdgeMarker::ArrowClosed => {
            let mut builder = Path::builder();
            builder
                .move_to(base + scale_vector(perpendicular, 4.5))
                .line_to(target)
                .line_to(base + scale_vector(perpendicular, -4.5));
            if marker == EdgeMarker::ArrowClosed {
                builder.close();
                ctx.fill(builder.build(), color);
            } else {
                ctx.stroke(builder.build(), color, StrokeStyle::new(1.5));
            }
        }
    }
}

fn append_marker_scene(
    scene: &mut Scene,
    target: Point,
    tangent: Vector,
    marker: EdgeMarker,
    color: Color,
) {
    let length = vector_length(tangent);
    if length <= 0.001 {
        return;
    }
    let direction = Vector::new(tangent.x / length, tangent.y / length);
    let perpendicular = Vector::new(-direction.y, direction.x);
    let base = target + scale_vector(direction, -9.0);
    match marker {
        EdgeMarker::Circle => scene.push(SceneCommand::FillPath {
            path: Path::circle(target, 4.5),
            brush: Brush::Solid(color),
        }),
        EdgeMarker::Arrow | EdgeMarker::ArrowClosed => {
            let mut builder = Path::builder();
            builder
                .move_to(base + scale_vector(perpendicular, 4.5))
                .line_to(target)
                .line_to(base + scale_vector(perpendicular, -4.5));
            if marker == EdgeMarker::ArrowClosed {
                builder.close();
                scene.push(SceneCommand::FillPath {
                    path: builder.build(),
                    brush: Brush::Solid(color),
                });
            } else {
                scene.push(SceneCommand::StrokePath {
                    path: builder.build(),
                    brush: Brush::Solid(color),
                    stroke: StrokeStyle::new(1.5),
                });
            }
        }
    }
}

fn cubic_point(from: Point, control_1: Point, control_2: Point, to: Point, t: f32) -> Point {
    let t = t.clamp(0.0, 1.0);
    let inverse = 1.0 - t;
    Point::new(
        (inverse.powi(3) * from.x)
            + (3.0 * inverse.powi(2) * t * control_1.x)
            + (3.0 * inverse * t.powi(2) * control_2.x)
            + (t.powi(3) * to.x),
        (inverse.powi(3) * from.y)
            + (3.0 * inverse.powi(2) * t * control_1.y)
            + (3.0 * inverse * t.powi(2) * control_2.y)
            + (t.powi(3) * to.y),
    )
}

fn point_segment_distance(point: Point, start: Point, end: Point) -> f32 {
    let segment = end - start;
    let length_squared = (segment.x * segment.x) + (segment.y * segment.y);
    if length_squared <= f32::EPSILON {
        return vector_length(point - start);
    }
    let relative = point - start;
    let t = ((relative.x * segment.x) + (relative.y * segment.y)) / length_squared;
    let closest = start + scale_vector(segment, t.clamp(0.0, 1.0));
    vector_length(point - closest)
}

fn scroll_offset(delta: Option<ScrollDelta>, fallback: Vector) -> Vector {
    match delta {
        Some(ScrollDelta::Lines(delta)) => Vector::new(delta.x * 48.0, delta.y * 48.0),
        Some(ScrollDelta::Pixels(delta)) => delta,
        None => fallback,
    }
}

fn screen_rect_from_points(first: Point, second: Point) -> Rect {
    Rect::from_points(
        Point::new(first.x.min(second.x), first.y.min(second.y)),
        Point::new(first.x.max(second.x), first.y.max(second.y)),
    )
}

fn auto_pan_delta(bounds: Rect, position: Point, margin: f32, speed: f32) -> Option<Vector> {
    let margin = margin.max(1.0);
    let axis = |position: f32, min: f32, max: f32| {
        if position < min + margin {
            speed * (1.0 - ((position - min).max(0.0) / margin))
        } else if position > max - margin {
            -speed * (1.0 - ((max - position).max(0.0) / margin))
        } else {
            0.0
        }
    };
    let delta = Vector::new(
        axis(position.x, bounds.x(), bounds.max_x()),
        axis(position.y, bounds.y(), bounds.max_y()),
    );
    (delta != Vector::ZERO).then_some(delta)
}

fn drag_auto_pan_axes(bounds: Rect, last: Point, current: Point) -> [bool; 2] {
    let axis = |last: f32, current: f32, min: f32, max: f32| {
        if last > max || current > max {
            current > last
        } else if last < min || current < min {
            current < last
        } else {
            true
        }
    };
    [
        axis(last.x, current.x, bounds.x(), bounds.max_x()),
        axis(last.y, current.y, bounds.y(), bounds.max_y()),
    ]
}

fn masked_auto_pan_delta(
    bounds: Rect,
    position: Point,
    margin: f32,
    speed: f32,
    axes: [bool; 2],
) -> Option<Vector> {
    let mut delta = auto_pan_delta(bounds, position, margin, speed)?;
    if !axes[0] {
        delta.x = 0.0;
    }
    if !axes[1] {
        delta.y = 0.0;
    }
    (delta != Vector::ZERO).then_some(delta)
}

fn dragged_subtree_bounds<N, E>(
    snapshot: &GraphSnapshot<N, E>,
    presentation: &Presentation,
    bounds: Rect,
    origins: &[(NodeId, Point)],
) -> Option<Rect> {
    let roots = origins.iter().map(|(id, _)| id).collect::<HashSet<_>>();
    snapshot
        .graph
        .nodes
        .iter()
        .filter(|node| {
            let mut current = Some(*node);
            while let Some(node) = current {
                if roots.contains(&node.id) {
                    return true;
                }
                current = node
                    .parent_id
                    .as_ref()
                    .and_then(|id| snapshot.spatial.node_index(id))
                    .and_then(|index| snapshot.graph.nodes.get(index));
            }
            false
        })
        .filter_map(|node| {
            if let Some(placed) = presentation.transformed(&node.id) {
                Some(snapshot.viewport.screen_rect_to_flow(bounds, placed.screen))
            } else {
                snapshot.spatial.node_bounds(&node.id)
            }
        })
        .reduce(Rect::union)
}

fn clamp_drag_delta_to_visible(delta: Vector, original: Rect, visible: Rect) -> Vector {
    let clamp_axis = |delta: f32, original_min: f32, original_max: f32, min: f32, max: f32| {
        let minimum = min - original_min;
        let maximum = max - original_max;
        if minimum <= maximum {
            delta.clamp(minimum, maximum)
        } else {
            ((min + max) - (original_min + original_max)) * 0.5
        }
    };
    Vector::new(
        clamp_axis(
            delta.x,
            original.x(),
            original.max_x(),
            visible.x(),
            visible.max_x(),
        ),
        clamp_axis(
            delta.y,
            original.y(),
            original.max_y(),
            visible.y(),
            visible.max_y(),
        ),
    )
}

fn rect_contains_rect(outer: Rect, inner: Rect) -> bool {
    outer.contains(inner.origin) && outer.contains(Point::new(inner.max_x(), inner.max_y()))
}

fn segment_intersects_rect(start: Point, end: Point, rect: Rect) -> bool {
    if rect.contains(start) || rect.contains(end) {
        return true;
    }
    let top_left = rect.origin;
    let top_right = Point::new(rect.max_x(), rect.y());
    let bottom_right = Point::new(rect.max_x(), rect.max_y());
    let bottom_left = Point::new(rect.x(), rect.max_y());
    segments_intersect(start, end, top_left, top_right)
        || segments_intersect(start, end, top_right, bottom_right)
        || segments_intersect(start, end, bottom_right, bottom_left)
        || segments_intersect(start, end, bottom_left, top_left)
}

fn segments_intersect(a: Point, b: Point, c: Point, d: Point) -> bool {
    let ab = b - a;
    let cd = d - c;
    let denominator = cross(ab, cd);
    if denominator.abs() <= f32::EPSILON {
        return false;
    }
    let offset = c - a;
    let t = cross(offset, cd) / denominator;
    let u = cross(offset, ab) / denominator;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

fn cross(first: Vector, second: Vector) -> f32 {
    (first.x * second.y) - (first.y * second.x)
}

fn dot(first: Vector, second: Vector) -> f32 {
    (first.x * second.x) + (first.y * second.y)
}

fn snap_point(point: Point, grid: Size) -> Point {
    Point::new(
        (point.x / grid.width).round() * grid.width,
        (point.y / grid.height).round() * grid.height,
    )
}

fn handle_paint_radius(zoom: f32) -> f32 {
    (5.0 * zoom).clamp(3.5, 8.0)
}

fn handle_hit_radius(zoom: f32) -> f32 {
    handle_paint_radius(zoom) + 5.0
}

fn opposite_side(side: HandlePosition) -> HandlePosition {
    match side {
        HandlePosition::Left => HandlePosition::Right,
        HandlePosition::Right => HandlePosition::Left,
        HandlePosition::Top => HandlePosition::Bottom,
        HandlePosition::Bottom => HandlePosition::Top,
    }
}

fn center(rect: Rect) -> Point {
    Point::new(
        rect.x() + rect.width() * 0.5,
        rect.y() + rect.height() * 0.5,
    )
}

fn lerp_point(from: Point, to: Point, t: f32) -> Point {
    Point::new(
        from.x + ((to.x - from.x) * t),
        from.y + ((to.y - from.y) * t),
    )
}

fn scale_vector(vector: Vector, factor: f32) -> Vector {
    Vector::new(vector.x * factor, vector.y * factor)
}

fn midpoint(first: Point, second: Point) -> Point {
    Point::new(
        first.x + ((second.x - first.x) * 0.5),
        first.y + ((second.y - first.y) * 0.5),
    )
}

fn vector_length(vector: Vector) -> f32 {
    ((vector.x * vector.x) + (vector.y * vector.y)).sqrt()
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::*;
    use sui_core::{PointerButtons, PointerEvent};
    use sui_runtime::{Application, Runtime, WindowBuilder};

    use crate::NodeSignal;

    mod picking;

    struct RetainedTestNode {
        node: NodeSignal<()>,
    }

    struct InteractiveTestNode {
        presses: Rc<Cell<u32>>,
    }

    struct PaintOrderTestNode {
        name: &'static str,
        order: Rc<RefCell<Vec<&'static str>>>,
    }

    struct MeasureCountingNode {
        measures: Rc<Cell<u32>>,
    }

    struct LifecycleCountingNode {
        arranges: Rc<Cell<u32>>,
        paints: Rc<Cell<u32>>,
        semantics: Rc<Cell<u32>>,
    }

    #[test]
    fn node_hover_fill_is_opt_in() {
        let theme = DefaultTheme::default();
        let resolved = NodeGraphAppearance::default().resolve(&theme);
        assert_eq!(resolved.node_hovered, resolved.node);

        let node = Color::rgba(0.1, 0.2, 0.3, 1.0);
        let resolved = NodeGraphAppearance {
            node: Some(node),
            ..NodeGraphAppearance::default()
        }
        .resolve(&theme);
        assert_eq!(resolved.node_hovered, node);

        let hovered = Color::rgba(0.4, 0.5, 0.6, 1.0);
        let resolved = NodeGraphAppearance {
            node: Some(node),
            node_hovered: Some(hovered),
            ..NodeGraphAppearance::default()
        }
        .resolve(&theme);
        assert_eq!(resolved.node_hovered, hovered);
    }

    impl Widget for InteractiveTestNode {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if let Event::Pointer(pointer) = event
                && pointer.kind == PointerEventKind::Down
                && pointer.button == Some(PointerButton::Primary)
            {
                self.presses.set(self.presses.get() + 1);
                ctx.set_handled();
            }
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(180.0, 72.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.22, 0.32, 0.48, 1.0));
        }
    }

    impl Widget for PaintOrderTestNode {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(120.0, 64.0))
        }

        fn paint(&self, _ctx: &mut PaintCtx) {
            self.order.borrow_mut().push(self.name);
        }
    }

    impl Widget for MeasureCountingNode {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.measures.set(self.measures.get().saturating_add(1));
            constraints.clamp(Size::new(120.0, 64.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.2, 0.3, 0.4, 1.0));
        }
    }

    impl Widget for LifecycleCountingNode {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(120.0, 64.0))
        }

        fn arrange(&mut self, _ctx: &mut ArrangeCtx, _bounds: Rect) {
            self.arranges.set(self.arranges.get().saturating_add(1));
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.paints.set(self.paints.get().saturating_add(1));
            ctx.fill_bounds(Color::rgba(0.2, 0.3, 0.4, 1.0));
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.semantics.set(self.semantics.get().saturating_add(1));
            let mut node = SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            );
            node.name = Some("lifecycle widget".to_string());
            ctx.push(node);
        }
    }

    impl Widget for RetainedTestNode {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let node = ctx.observe(&self.node);
            constraints.clamp(Size::new(
                48.0 + (node.label.chars().count() as f32 * 8.0),
                84.0,
            ))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.18, 0.28, 0.42, 1.0));
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let node = ctx.observe(&self.node);
            let mut semantics =
                SemanticsNode::new(ctx.widget_id(), SemanticsRole::Button, ctx.bounds());
            semantics.name = Some(node.label);
            semantics.actions = vec![SemanticsAction::Focus, SemanticsAction::Activate];
            ctx.push(semantics);
        }

        fn accepts_focus(&self) -> bool {
            true
        }
    }

    fn graph() -> GraphModel<(), ()> {
        GraphModel::new(
            vec![
                Node::new("source", Point::new(20.0, 40.0), ()),
                Node::new("target", Point::new(360.0, 180.0), ()),
            ],
            vec![Edge::new("edge", "source", "target", ())],
        )
        .unwrap()
    }

    fn build_runtime(state: NodeGraphState<(), ()>) -> (Runtime, sui_core::WindowId) {
        build_runtime_with_graph(NodeGraph::new("Graph", state))
    }

    fn build_runtime_with_widget<W>(root: W) -> (Runtime, sui_core::WindowId)
    where
        W: Widget + 'static,
    {
        let runtime = Application::new()
            .window(WindowBuilder::new().title("Node graph").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        (runtime, window_id)
    }

    fn build_runtime_with_graph(graph: NodeGraph<(), ()>) -> (Runtime, sui_core::WindowId) {
        build_runtime_with_widget(graph)
    }

    fn primary_pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
        let mut buttons = PointerButtons::NONE;
        if pressed {
            buttons.insert(PointerButton::Primary);
        }
        let mut pointer = PointerEvent::new(kind, position);
        pointer.pointer_id = 7;
        pointer.button = Some(PointerButton::Primary);
        pointer.buttons = buttons;
        Event::Pointer(pointer)
    }

    fn touch_pointer(
        pointer_id: u64,
        kind: PointerEventKind,
        position: Point,
        pressed: bool,
    ) -> Event {
        let mut pointer = match primary_pointer(kind, position, pressed) {
            Event::Pointer(pointer) => pointer,
            _ => unreachable!(),
        };
        pointer.pointer_id = pointer_id;
        pointer.pointer_kind = PointerKind::Touch;
        Event::Pointer(pointer)
    }

    #[test]
    fn default_navigation_zooms_in_place_instead_of_wheel_panning() {
        let config = NodeGraphConfig::default();

        assert!(config.zoom_on_scroll);
        assert!(config.zoom_on_pinch);
        assert!(!config.pan_on_scroll);
    }

    #[test]
    fn default_wheel_zoom_keeps_pointer_flow_position_anchored() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::default();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let pointer_position = Point::new(bounds.x() + 180.0, bounds.y() + 140.0);
        let before_viewport = state.viewport();
        let anchored_flow = before_viewport.screen_to_flow(bounds, pointer_position);
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, pointer_position);
        wheel.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, 120.0)));

        runtime.handle_event(window_id, Event::Pointer(wheel))?;

        let after_viewport = state.viewport();
        let after_flow = after_viewport.screen_to_flow(bounds, pointer_position);
        assert!(after_viewport.zoom > before_viewport.zoom);
        assert!(vector_length(after_flow - anchored_flow) < 0.001);
        Ok(())
    }

    #[test]
    fn touch_pinch_zooms_around_the_gesture_centroid() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::default();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let center = Point::new(bounds.x() + 300.0, bounds.y() + 220.0);
        let first = Point::new(center.x - 50.0, center.y);
        let second = Point::new(center.x + 50.0, center.y);
        let anchored_flow = state.viewport().screen_to_flow(bounds, center);

        runtime.handle_event(
            window_id,
            touch_pointer(31, PointerEventKind::Down, first, true),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(47, PointerEventKind::Down, second, true),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(
                31,
                PointerEventKind::Move,
                Point::new(center.x - 100.0, center.y),
                true,
            ),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(
                47,
                PointerEventKind::Move,
                Point::new(center.x + 100.0, center.y),
                true,
            ),
        )?;

        let viewport = state.viewport();
        assert!(
            (viewport.zoom - 2.0).abs() < 0.001,
            "expected 2x pinch zoom, got {viewport:?}"
        );
        assert!(vector_length(viewport.screen_to_flow(bounds, center) - anchored_flow) < 0.001);

        runtime.handle_event(
            window_id,
            touch_pointer(47, PointerEventKind::Up, second, false),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(31, PointerEventKind::Up, first, false),
        )?;
        Ok(())
    }

    #[test]
    fn touch_pinch_preempts_retained_child_pointer_handling() -> sui_core::Result<()> {
        let presses = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("custom", Point::new(40.0, 60.0), ())
                    .kind("interactive")
                    .size(Size::new(300.0, 200.0)),
            ],
            Vec::new(),
        )
        .expect("valid retained graph");
        let counter = Rc::clone(&presses);
        let graph =
            NodeGraph::new("Graph", state.clone()).node_type("interactive", move |_id, _node| {
                InteractiveTestNode {
                    presses: Rc::clone(&counter),
                }
            });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let viewport = state.viewport();
        let first = viewport.flow_to_screen(bounds, Point::new(100.0, 130.0));
        let second = viewport.flow_to_screen(bounds, Point::new(260.0, 130.0));

        runtime.handle_event(
            window_id,
            touch_pointer(51, PointerEventKind::Down, first, true),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(52, PointerEventKind::Down, second, true),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(
                51,
                PointerEventKind::Move,
                Point::new(first.x - 40.0, first.y),
                true,
            ),
        )?;
        runtime.handle_event(
            window_id,
            touch_pointer(
                52,
                PointerEventKind::Move,
                Point::new(second.x + 40.0, second.y),
                true,
            ),
        )?;

        assert!(state.viewport().zoom > viewport.zoom);
        assert_eq!(presses.get(), 1, "second touch should start the pinch");
        Ok(())
    }

    #[test]
    fn node_hit_testing_respects_viewport_transform_and_z_order() {
        let mut graph = graph();
        graph
            .nodes
            .push(Node::new("front", Point::new(20.0, 40.0), ()).size(Size::new(80.0, 40.0)));
        let bounds = Rect::new(10.0, 20.0, 800.0, 600.0);
        let viewport = Viewport::new(50.0, 30.0, 2.0);
        let position = viewport.flow_to_screen(bounds, Point::new(40.0, 50.0));
        let snapshot = GraphSnapshot::new(graph).viewport(viewport);

        assert_eq!(
            Picker {
                snapshot: &snapshot,
                bounds,
                presentation: &Presentation::default(),
                widgets: None
            }
            .nodes_at(position, None, false)
            .node
            .map(|node| node.id.clone()),
            Some(NodeId::from("front"))
        );
        assert_eq!(
            node_graph_hit_test(&snapshot, bounds, position),
            NodeGraphHit::Node(NodeId::from("front"))
        );
    }

    #[test]
    fn marquee_adds_intersecting_nodes_without_dropping_existing_selection() {
        let mut graph = graph();
        graph.nodes[1].selected = true;
        let mut changes = ElementChanges::default();

        apply_marquee_selection(
            &mut graph,
            &Presentation::default(),
            Rect::new(0.0, 0.0, 240.0, 160.0),
            true,
            SelectionMode::Partial,
            &mut changes,
        );

        assert!(graph.nodes[0].selected);
        assert!(graph.nodes[1].selected);
        assert_eq!(changes.nodes.len(), 1);
    }

    #[test]
    fn deleting_a_selected_node_reports_its_incident_edge() {
        let mut graph = graph();
        graph.nodes[0].selected = true;
        let mut changes = ElementChanges::default();

        delete_selected(&mut graph, &mut changes);

        assert!(
            graph
                .nodes
                .iter()
                .all(|node| node.id != NodeId::from("source"))
        );
        assert!(graph.edges.is_empty());
        assert_eq!(changes.nodes.len(), 1);
        assert_eq!(changes.edges.len(), 1);
    }

    #[test]
    fn bezier_hit_distance_is_small_on_the_curve() {
        let geometry = make_edge_geometry(
            Point::new(20.0, 40.0),
            HandlePosition::Right,
            Point::new(320.0, 180.0),
            HandlePosition::Left,
            EdgeKind::Bezier,
            EdgePathOptions::default(),
        );

        assert!(edge_distance(&geometry, geometry.midpoint) < 0.01);
        assert!(edge_distance(&geometry, Point::new(20.0, 300.0)) > 40.0);
    }

    #[test]
    fn spatial_index_includes_configured_bezier_curves() {
        for kind in [EdgeKind::Bezier, EdgeKind::SimpleBezier] {
            for curvature in [0.0, 0.5, 1.5] {
                let mut source =
                    Node::new("source", Point::new(100.0, 100.0), ()).size(Size::new(100.0, 80.0));
                source.handles = vec![Handle::source("out", HandlePosition::Right)];
                let mut target =
                    Node::new("target", Point::new(100.0, 200.0), ()).size(Size::new(100.0, 80.0));
                target.handles = vec![Handle::target("in", HandlePosition::Right)];
                let edge = Edge::new("edge", "source", "target", ())
                    .handles("out", "in")
                    .kind(kind)
                    .path_options(EdgePathOptions {
                        curvature,
                        ..Default::default()
                    });
                let snapshot =
                    GraphSnapshot::new(GraphModel::new(vec![source, target], vec![edge]).unwrap());
                let bounds = Rect::new(0.0, 0.0, 600.0, 400.0);
                let geometry = edge_geometry(
                    &snapshot.graph,
                    &snapshot.graph.edges[0],
                    snapshot.viewport,
                    bounds,
                )
                .unwrap();
                let indexed = snapshot.spatial.edge_bounds(&EdgeId::from("edge")).unwrap();
                for step in 0..=24 {
                    let point = cubic_point(
                        geometry.source,
                        geometry.control_1,
                        geometry.control_2,
                        geometry.target,
                        step as f32 / 24.0,
                    );
                    assert!(
                        indexed.contains(point),
                        "{kind:?}, curvature={curvature}, point={point:?}"
                    );
                    assert_eq!(
                        snapshot.spatial.query_edge_indices(Rect::new(
                            point.x - 1.0,
                            point.y - 1.0,
                            2.0,
                            2.0
                        )),
                        vec![0]
                    );
                }
                assert_eq!(
                    node_graph_hit_test(&snapshot, bounds, geometry.midpoint),
                    NodeGraphHit::Edge(EdgeId::from("edge"))
                );
                for zoom in [0.1, 0.5, 1.0, 2.0, 4.0] {
                    let mut zoomed = snapshot.clone();
                    zoomed.viewport = Viewport::new(12.0, 8.0, zoom);
                    let midpoint = zoomed.viewport.flow_to_screen(bounds, geometry.midpoint);
                    let drawn = edge_geometry(
                        &zoomed.graph,
                        &zoomed.graph.edges[0],
                        zoomed.viewport,
                        bounds,
                    )
                    .unwrap();
                    assert!((drawn.midpoint.x - midpoint.x).abs() < 0.001);
                    assert!((drawn.midpoint.y - midpoint.y).abs() < 0.001);
                    assert_eq!(
                        Picker {
                            snapshot: &zoomed,
                            bounds,
                            presentation: &Presentation::default(),
                            widgets: None
                        }
                        .edge_at(midpoint)
                        .map(|edge| &edge.id),
                        Some(&EdgeId::from("edge"))
                    );
                }
            }
        }
    }

    #[test]
    fn smooth_step_uses_rounded_path_corners() {
        let geometry = make_edge_geometry(
            Point::new(20.0, 40.0),
            HandlePosition::Right,
            Point::new(320.0, 180.0),
            HandlePosition::Left,
            EdgeKind::SmoothStep,
            EdgePathOptions {
                border_radius: 12.0,
                ..EdgePathOptions::default()
            },
        );

        assert!(
            geometry
                .path
                .elements()
                .iter()
                .any(|element| matches!(element, sui_core::PathElement::QuadTo { .. }))
        );
    }

    #[test]
    fn backward_smooth_step_routes_between_separated_nodes() {
        let source_bounds = Rect::new(220.0, 20.0, 100.0, 80.0);
        let target_bounds = Rect::new(20.0, 180.0, 100.0, 80.0);
        let source = Point::new(source_bounds.max_x(), 60.0);
        let target = Point::new(target_bounds.x(), 220.0);
        let geometry = make_edge_geometry_with_obstacles(
            source,
            HandlePosition::Right,
            target,
            HandlePosition::Left,
            EdgeKind::SmoothStep,
            EdgePathOptions {
                border_radius: 12.0,
                step_offset: 24.0,
                ..EdgePathOptions::default()
            },
            Some((source_bounds, target_bounds)),
            None,
        );
        let polyline = geometry.polyline.expect("smooth step polyline");
        let points = polyline.as_slice();

        assert!(points[1].x > source.x, "edge must leave the source outward");
        assert!(
            points[points.len() - 2].x < target.x,
            "edge must approach the target from outside"
        );
        let corridor = (source_bounds.max_y() + target_bounds.y()) * 0.5;
        assert!(
            points
                .iter()
                .any(|point| (point.y - corridor).abs() <= 0.001),
            "the route should use the free corridor between the nodes"
        );
        assert!(points.iter().all(|point| {
            point.y >= source_bounds.y().min(target_bounds.y())
                && point.y <= source_bounds.max_y().max(target_bounds.max_y())
        }));
        assert!(points[1..points.len() - 1].windows(2).all(|segment| {
            !segment_crosses_rect_interior(segment[0], segment[1], source_bounds)
                && !segment_crosses_rect_interior(segment[0], segment[1], target_bounds)
        }));
        assert!(edge_distance(&geometry, geometry.midpoint) < 0.01);
    }

    #[test]
    fn backward_smooth_step_keeps_a_stable_exterior_side_across_zoom() {
        for zoom in [0.5_f32, 0.8, 1.0, 1.5, 2.0] {
            let source_bounds = Rect::new(220.0 * zoom, 80.0 * zoom, 100.0 * zoom, 80.0 * zoom);
            let target_bounds = Rect::new(20.0 * zoom, 100.0 * zoom, 100.0 * zoom, 80.0 * zoom);
            let source = Point::new(source_bounds.max_x(), 120.0 * zoom);
            let target = Point::new(target_bounds.x(), 140.0 * zoom);
            let geometry = make_edge_geometry_with_obstacles(
                source,
                HandlePosition::Right,
                target,
                HandlePosition::Left,
                EdgeKind::SmoothStep,
                EdgePathOptions::default(),
                Some((source_bounds, target_bounds)),
                None,
            );
            let points = geometry
                .polyline
                .expect("smooth step polyline")
                .as_slice()
                .to_vec();
            assert!(
                points
                    .iter()
                    .any(|point| point.y < source_bounds.y().min(target_bounds.y())),
                "overlapping nodes should consistently use the upper exterior route at zoom {zoom}"
            );
            assert!(
                points
                    .iter()
                    .all(|point| point.y <= source_bounds.max_y().max(target_bounds.max_y())),
                "the route must not flick to the lower side at zoom {zoom}"
            );
        }
    }

    #[test]
    fn auto_pan_points_back_toward_visible_content() {
        let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
        assert_eq!(
            auto_pan_delta(bounds, Point::new(2.0, 150.0), 32.0, 12.0),
            Some(Vector::new(11.25, 0.0))
        );
        assert_eq!(
            auto_pan_delta(bounds, Point::new(398.0, 298.0), 32.0, 12.0),
            Some(Vector::new(-11.25, -11.25))
        );
    }

    #[test]
    fn snapping_uses_independent_axis_intervals() {
        assert_eq!(
            snap_point(Point::new(24.0, 39.0), Size::new(10.0, 16.0)),
            Point::new(20.0, 32.0)
        );
    }

    #[test]
    fn runtime_pointer_drag_moves_a_node_in_flow_coordinates() -> sui_core::Result<()> {
        let state = NodeGraphState::from_model(graph());
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let start = state
            .viewport()
            .flow_to_screen(bounds, Point::new(80.0, 70.0));
        let end = start + Vector::new(45.0, 30.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        assert_eq!(
            state
                .graph()
                .node(&NodeId::from("source"))
                .expect("source node")
                .position,
            Point::new(65.0, 70.0)
        );
        Ok(())
    }

    #[test]
    fn captured_node_drag_stays_inside_and_reentry_cursor_lands_on_node() -> sui_core::Result<()> {
        let state = NodeGraphState::from_model(graph());
        let graph = NodeGraph::new("Captured drag graph", state.clone()).config(NodeGraphConfig {
            auto_pan_on_node_drag: true,
            auto_pan_margin: 32.0,
            auto_pan_speed: 12.0,
            ..NodeGraphConfig::default()
        });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let start_flow = Point::new(80.0, 70.0);
        let start = state.viewport().flow_to_screen(bounds, start_flow);
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        let outside = Point::new(bounds.max_x() + 80.0, start.y);
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, outside, true),
        )?;
        let outward_snapshot = state.snapshot();
        let outward_node = outward_snapshot
            .graph
            .node(&NodeId::from("source"))
            .expect("dragged source");
        let outward_bounds = outward_snapshot.viewport.flow_rect_to_screen(
            bounds,
            outward_snapshot
                .graph
                .node_bounds(outward_node)
                .expect("dragged source bounds"),
        );
        assert!(
            rect_contains_rect(bounds, outward_bounds),
            "auto-pan and drag clamping must keep the complete node inside the canvas"
        );

        let outward_position = outward_node.position;
        let outward_viewport = outward_snapshot.viewport;
        let reversing_outside = outside + Vector::new(-24.0, 0.0);
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, reversing_outside, true),
        )?;
        assert_eq!(
            state
                .node(&NodeId::from("source"))
                .expect("source while reversing outside")
                .position,
            outward_position,
            "inward cursor motion outside the canvas must not move the node outward"
        );
        assert_eq!(
            state.viewport(),
            outward_viewport,
            "auto-pan must pause on the reversing axis while the cursor is outside"
        );

        let returning = Point::new(bounds.max_x() - 1.0, start.y);
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, returning, true),
        )?;
        let returning_snapshot = state.snapshot();
        let returning_node = returning_snapshot
            .graph
            .node(&NodeId::from("source"))
            .expect("returning source");
        let returning_bounds = returning_snapshot.viewport.flow_rect_to_screen(
            bounds,
            returning_snapshot
                .graph
                .node_bounds(returning_node)
                .expect("returning source bounds"),
        );
        assert!(
            returning_bounds.contains(returning),
            "the cursor must re-enter the canvas inside the clamped node"
        );
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, returning, false),
        )?;
        Ok(())
    }

    #[test]
    fn runtime_handle_drag_creates_a_valid_edge() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("source", Point::new(20.0, 40.0), ()),
                Node::new("target", Point::new(360.0, 180.0), ()),
            ],
            Vec::new(),
        )
        .expect("valid graph");
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let snapshot = state.snapshot();
        let source = snapshot.graph.node(&NodeId::from("source")).unwrap();
        let source_handle = source.first_handle(HandleKind::Source).unwrap();
        let target = snapshot.graph.node(&NodeId::from("target")).unwrap();
        let target_handle = target.first_handle(HandleKind::Target).unwrap();
        let start = snapshot.viewport.flow_to_screen(
            bounds,
            handle_position(&snapshot.graph, source, source_handle),
        );
        let end = snapshot.viewport.flow_to_screen(
            bounds,
            handle_position(&snapshot.graph, target, target_handle),
        );

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        let graph = state.graph();
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].source, NodeId::from("source"));
        assert_eq!(graph.edges[0].target, NodeId::from("target"));
        Ok(())
    }

    #[test]
    fn retained_custom_node_keeps_identity_and_publishes_measured_size() -> sui_core::Result<()> {
        let builds = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("custom", Point::new(30.0, 40.0), ())
                    .kind("retained")
                    .label("Retained custom node")
                    .content_sized(Size::new(80.0, 40.0), Size::new(400.0, 200.0)),
            ],
            Vec::new(),
        )
        .expect("valid graph");
        let build_counter = Rc::clone(&builds);
        let graph =
            NodeGraph::new("Graph", state.clone()).node_type("retained", move |_id, node| {
                build_counter.set(build_counter.get() + 1);
                RetainedTestNode { node }
            });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);

        let first = runtime.render(window_id)?;
        let first_semantics = first
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Retained custom node"))
            .expect("custom node semantics");
        let first_id = first_semantics.id;
        assert_eq!(builds.get(), 1);
        assert_eq!(
            state.graph().node(&NodeId::from("custom")).unwrap().size,
            Size::new(208.0, 84.0)
        );

        state.set_node_position(&NodeId::from("custom"), Point::new(180.0, 120.0));
        let second = runtime.render(window_id)?;
        let second_semantics = second
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Retained custom node"))
            .expect("custom node semantics after update");

        assert_eq!(builds.get(), 1);
        assert_eq!(second_semantics.id, first_id);
        assert_ne!(
            second_semantics.bounds.origin,
            first_semantics.bounds.origin
        );
        Ok(())
    }

    #[test]
    fn retained_node_widgets_uniformly_scale_with_canvas_zoom() -> sui_core::Result<()> {
        let make_state = || {
            NodeGraphState::from_snapshot(
                GraphSnapshot::new(
                    GraphModel::new(
                        vec![
                            Node::new("custom", Point::new(30.0, 40.0), ())
                                .kind("retained")
                                .label("Retained custom node")
                                .content_sized(Size::new(80.0, 40.0), Size::new(400.0, 200.0)),
                        ],
                        Vec::new(),
                    )
                    .expect("valid graph"),
                )
                .viewport(Viewport::new(0.0, 0.0, 2.0)),
            )
        };

        let uniform_state = make_state();
        let uniform = NodeGraph::new("Uniform graph", uniform_state.clone())
            .node_type("retained", |_id, node| RetainedTestNode { node });
        let (mut runtime, window_id) = build_runtime_with_graph(uniform);
        let output = runtime.render(window_id)?;
        let uniform_bounds = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Retained custom node")
            })
            .expect("uniform retained semantics")
            .bounds;
        assert_eq!(uniform_bounds.size, Size::new(416.0, 168.0));

        let screen_state = make_state();
        let screen_space = NodeGraph::new("Screen-space graph", screen_state)
            .node_type("retained", |_id, node| RetainedTestNode { node })
            .node_zoom_behavior("retained", CanvasZoomBehavior::ScreenSpace);
        let (mut runtime, window_id) = build_runtime_with_graph(screen_space);
        let output = runtime.render(window_id)?;
        let screen_bounds = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button
                    && node.name.as_deref() == Some("Retained custom node")
            })
            .expect("screen-space retained semantics")
            .bounds;
        assert_eq!(screen_bounds.size, Size::new(208.0, 84.0));
        Ok(())
    }

    #[test]
    fn viewport_only_zoom_does_not_remeasure_retained_nodes() -> sui_core::Result<()> {
        let measures = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("measured", Point::new(30.0, 40.0), ())
                    .kind("measured")
                    .size(Size::new(120.0, 64.0)),
            ],
            Vec::new(),
        )
        .expect("valid graph");
        let counter = Rc::clone(&measures);
        let graph = NodeGraph::new("Measured graph", state.clone()).node_type(
            "measured",
            move |_id, _node| MeasureCountingNode {
                measures: Rc::clone(&counter),
            },
        );
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        runtime.render(window_id)?;
        let initial_measures = measures.get();

        state.set_viewport(Viewport::new(40.0, 30.0, 1.75));
        runtime.render(window_id)?;

        assert_eq!(measures.get(), initial_measures);
        Ok(())
    }

    #[test]
    fn offscreen_retained_nodes_skip_arrange_paint_and_semantics() -> sui_core::Result<()> {
        let arranges = Rc::new(Cell::new(0));
        let paints = Rc::new(Cell::new(0));
        let semantics = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("near", Point::new(30.0, 40.0), ())
                    .kind("counted")
                    .size(Size::new(120.0, 64.0)),
                Node::new("far", Point::new(10_000.0, 40.0), ())
                    .kind("counted")
                    .size(Size::new(120.0, 64.0)),
            ],
            Vec::new(),
        )
        .expect("valid graph");
        let arrange_counter = Rc::clone(&arranges);
        let paint_counter = Rc::clone(&paints);
        let semantics_counter = Rc::clone(&semantics);
        let graph = NodeGraph::new("Culled graph", state.clone()).node_type(
            "counted",
            move |_id, _node| LifecycleCountingNode {
                arranges: Rc::clone(&arrange_counter),
                paints: Rc::clone(&paint_counter),
                semantics: Rc::clone(&semantics_counter),
            },
        );
        let (mut runtime, window_id) = build_runtime_with_graph(graph);

        let initial = runtime.render(window_id)?;
        assert_eq!(arranges.get(), 1);
        assert_eq!(paints.get(), 1);
        assert_eq!(semantics.get(), 1);
        let initial_widget_bounds = initial
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("lifecycle widget"))
            .expect("visible retained widget semantics")
            .bounds;

        state.set_viewport(Viewport::new(0.0, 0.0, 0.9));
        let zoomed = runtime.render(window_id)?;
        assert_eq!(
            arranges.get(),
            1,
            "viewport-only projection should reuse retained child arrangement"
        );
        assert_eq!(paints.get(), 2);
        assert_eq!(semantics.get(), 2);
        let zoomed_widget_bounds = zoomed
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("lifecycle widget"))
            .expect("reprojected retained widget semantics")
            .bounds;
        assert!(
            (zoomed_widget_bounds.width() - (initial_widget_bounds.width() * 0.9)).abs() < 0.01
        );
        assert!(
            (zoomed_widget_bounds.height() - (initial_widget_bounds.height() * 0.9)).abs() < 0.01
        );

        state.set_viewport(Viewport::new(-9_950.0, 0.0, 1.0));
        runtime.render(window_id)?;
        assert_eq!(arranges.get(), 3, "one node leaves and one enters");
        assert_eq!(paints.get(), 3);
        assert_eq!(semantics.get(), 3);
        Ok(())
    }

    #[test]
    fn large_static_edge_world_reuses_flow_space_scene_across_zoom() -> sui_core::Result<()> {
        let edge_count = NodeGraphConfig::default().retained_edge_world_min;
        let nodes = (0..=edge_count)
            .map(|index| {
                Node::new(
                    format!("world-node-{index}"),
                    Point::new(index as f32 * 32.0, (index % 7) as f32 * 48.0),
                    (),
                )
                .size(Size::new(24.0, 20.0))
            })
            .collect::<Vec<_>>();
        let edges = (0..edge_count)
            .map(|index| {
                Edge::new(
                    format!("world-edge-{index}"),
                    format!("world-node-{index}"),
                    format!("world-node-{}", index + 1),
                    (),
                )
            })
            .collect::<Vec<_>>();
        let state = NodeGraphState::new(nodes, edges).expect("valid retained edge world");
        let (mut runtime, window_id) = build_runtime(state.clone());

        let first = runtime.render(window_id)?;
        let mut first_layers = Vec::new();
        first
            .frame
            .scene
            .visit_layers(&mut |layer| first_layers.push(Arc::clone(&layer.scene)));
        let first_world = first_layers
            .into_iter()
            .find(|scene| scene.commands().len() == edge_count * 2)
            .expect("static strokes and markers should occupy one retained world layer");

        state.set_viewport(Viewport::new(-120.0, 48.0, 0.72));
        let second = runtime.render(window_id)?;
        let mut second_layers = Vec::new();
        second
            .frame
            .scene
            .visit_layers(&mut |layer| second_layers.push(Arc::clone(&layer.scene)));
        let second_world = second_layers
            .into_iter()
            .find(|scene| scene.commands().len() == edge_count * 2)
            .expect("retained edge world should survive viewport changes");

        assert!(Arc::ptr_eq(&first_world, &second_world));
        Ok(())
    }

    #[test]
    fn uniform_custom_node_layer_is_stable_across_zoom() -> sui_core::Result<()> {
        let nodes = vec![
            Node::new("retained-a", Point::new(20.0, 30.0), ())
                .kind("retained")
                .size(Size::new(100.0, 48.0)),
            Node::new("retained-b", Point::new(180.0, 90.0), ())
                .kind("retained")
                .size(Size::new(100.0, 48.0)),
        ];
        let state = NodeGraphState::<(), ()>::new(nodes, Vec::new()).expect("valid node world");
        let graph = NodeGraph::new("Retained node world", state.clone())
            .config(NodeGraphConfig {
                cull_offscreen: false,
                retain_edge_world: false,
                retained_node_world_min: 1,
                ..NodeGraphConfig::default()
            })
            .node_type("retained", |_id, _node| InteractiveTestNode {
                presses: Rc::new(Cell::new(0)),
            });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);

        let first = runtime.render(window_id)?;
        let mut first_layers = Vec::new();
        first
            .frame
            .scene
            .visit_layers(&mut |layer| first_layers.push(Arc::clone(&layer.scene)));
        let first_world = first_layers
            .into_iter()
            .find(|scene| {
                scene
                    .commands()
                    .iter()
                    .any(|command| matches!(command, SceneCommand::FillRoundedRect { .. }))
            })
            .expect("uniform custom nodes should occupy a retained layer");

        assert!(
            first_world
                .commands()
                .iter()
                .all(|command| !matches!(command, SceneCommand::PushTransform { .. }))
        );
        for frame in 0..160 {
            let zoom = 0.62 + ((frame % 17) as f32 * 0.013);
            state.set_viewport(Viewport::new(-40.0, 24.0, zoom));
            let output = runtime.render(window_id)?;
            let mut layers = Vec::new();
            output
                .frame
                .scene
                .visit_layers(&mut |layer| layers.push(Arc::clone(&layer.scene)));
            let world = layers
                .into_iter()
                .find(|scene| {
                    scene
                        .commands()
                        .iter()
                        .any(|command| matches!(command, SceneCommand::FillRoundedRect { .. }))
                })
                .expect("retained custom-node layer should survive zoom");
            assert_eq!(first_world, world, "node layer drifted at frame {frame}");
            assert!(
                world
                    .commands()
                    .iter()
                    .all(|command| !matches!(command, SceneCommand::PushTransform { .. }))
            );
        }
        Ok(())
    }

    #[test]
    fn selected_background_node_paints_below_edges_and_descendants() -> sui_core::Result<()> {
        let mut group = Node::new("group", Point::new(20.0, 20.0), ())
            .kind("background")
            .size(Size::new(320.0, 220.0))
            .z_index(-10);
        group.selected = true;
        let child = Node::new("child", Point::new(70.0, 70.0), ())
            .kind("foreground")
            .parent("group");
        let state = NodeGraphState::new(
            vec![group, child],
            vec![Edge::new("edge", "group", "child", ())],
        )
        .expect("valid nested graph");
        let order = Rc::new(RefCell::new(Vec::new()));
        let background_order = Rc::clone(&order);
        let foreground_order = Rc::clone(&order);
        let edge_order = Rc::clone(&order);
        let graph = NodeGraph::new("Graph", state)
            .node_type("background", move |_id, _node| PaintOrderTestNode {
                name: "background",
                order: Rc::clone(&background_order),
            })
            .node_type("foreground", move |_id, _node| PaintOrderTestNode {
                name: "foreground",
                order: Rc::clone(&foreground_order),
            })
            .edge_painter(move |_ctx, _edge, _paint| {
                edge_order.borrow_mut().push("edge");
            });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);

        runtime.render(window_id)?;

        assert_eq!(&*order.borrow(), &["background", "edge", "foreground"]);
        Ok(())
    }

    #[test]
    fn retained_child_control_consumes_pointer_without_dragging_node() -> sui_core::Result<()> {
        let presses = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![Node::new("custom", Point::new(40.0, 60.0), ()).kind("interactive")],
            Vec::new(),
        )
        .unwrap();
        let counter = Rc::clone(&presses);
        let graph =
            NodeGraph::new("Graph", state.clone()).node_type("interactive", move |_id, _node| {
                InteractiveTestNode {
                    presses: Rc::clone(&counter),
                }
            });
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .unwrap()
            .bounds;
        let start = state
            .viewport()
            .flow_to_screen(bounds, Point::new(120.0, 90.0));
        let end = start + Vector::new(60.0, 30.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        assert_eq!(presses.get(), 1);
        assert_eq!(
            state.node(&NodeId::from("custom")).unwrap().position,
            Point::new(40.0, 60.0)
        );
        Ok(())
    }

    #[test]
    fn paint_only_surface_ignores_graph_drag_events() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![Node::new("node", Point::new(40.0, 60.0), ())],
            Vec::new(),
        )
        .expect("valid graph");
        let surface = NodeGraphSurface::new("Paint-only graph", state.clone());
        let (mut runtime, window_id) = build_runtime_with_widget(surface);
        let output = runtime.render(window_id)?;
        let graph_semantics = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("surface semantics");
        let bounds = graph_semantics.bounds;
        let start = state
            .viewport()
            .flow_to_screen(bounds, Point::new(90.0, 90.0));
        let end = start + Vector::new(80.0, 40.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        assert_eq!(
            state.node(&NodeId::from("node")).unwrap().position,
            Point::new(40.0, 60.0)
        );
        assert!(graph_semantics.actions.is_empty());
        Ok(())
    }

    #[test]
    fn retained_widgets_remain_interactive_on_paint_only_surface() -> sui_core::Result<()> {
        let presses = Rc::new(Cell::new(0));
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("custom", Point::new(40.0, 60.0), ())
                    .kind("interactive")
                    .size(Size::new(180.0, 72.0)),
            ],
            Vec::new(),
        )
        .expect("valid graph");
        let counter = Rc::clone(&presses);
        let surface = NodeGraphSurface::new("Paint-only graph", state.clone()).node_type(
            "interactive",
            move |_id, _node| InteractiveTestNode {
                presses: Rc::clone(&counter),
            },
        );
        let (mut runtime, window_id) = build_runtime_with_widget(surface);
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("surface semantics")
            .bounds;
        let position = state
            .viewport()
            .flow_to_screen(bounds, Point::new(100.0, 90.0));

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, position, true),
        )?;

        assert_eq!(presses.get(), 1);
        assert_eq!(
            state.node(&NodeId::from("custom")).unwrap().position,
            Point::new(40.0, 60.0)
        );
        Ok(())
    }

    #[test]
    fn runtime_resize_handle_updates_node_dimensions() -> sui_core::Result<()> {
        let mut node = Node::new("node", Point::new(40.0, 60.0), ())
            .size(Size::new(180.0, 80.0))
            .resizable(true)
            .size_limits(Size::new(100.0, 50.0), Size::new(400.0, 300.0));
        node.selected = true;
        let state = NodeGraphState::<(), ()>::new(vec![node], Vec::new()).unwrap();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let start = state
            .viewport()
            .flow_to_screen(bounds, Point::new(220.0, 140.0));
        let end = start + Vector::new(50.0, 30.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        let node = state.node(&NodeId::from("node")).unwrap();
        assert_eq!(node.position, Point::new(40.0, 60.0));
        assert_eq!(node.size, Size::new(230.0, 110.0));
        Ok(())
    }

    #[test]
    fn runtime_reconnects_selected_edge_endpoint() -> sui_core::Result<()> {
        let mut edge = Edge::new("edge", "a", "b", ());
        edge.selected = true;
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("a", Point::new(20.0, 40.0), ()),
                Node::new("b", Point::new(340.0, 40.0), ()),
                Node::new("c", Point::new(340.0, 220.0), ()),
            ],
            vec![edge],
        )
        .unwrap();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds;
        let snapshot = state.snapshot();
        let b = snapshot.graph.node(&NodeId::from("b")).unwrap();
        let b_target = b.first_handle(HandleKind::Target).unwrap();
        let c = snapshot.graph.node(&NodeId::from("c")).unwrap();
        let c_target = c.first_handle(HandleKind::Target).unwrap();
        let start = snapshot
            .viewport
            .flow_to_screen(bounds, handle_position(&snapshot.graph, b, b_target));
        let end = snapshot
            .viewport
            .flow_to_screen(bounds, handle_position(&snapshot.graph, c, c_target));

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, end, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        let edge = state.edge(&EdgeId::from("edge")).unwrap();
        assert_eq!(edge.source, NodeId::from("a"));
        assert_eq!(edge.target, NodeId::from("c"));
        assert_eq!(edge.target_handle, Some(HandleId::from("target")));
        Ok(())
    }

    #[test]
    fn per_element_semantics_focus_activate_and_delete_node() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![Node::new("node", Point::new(40.0, 60.0), ()).label("Accessible node")],
            Vec::new(),
        )
        .unwrap();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let first = runtime.render(window_id)?;
        let node_id = first
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Accessible node"))
            .expect("node semantic")
            .id;

        assert!(runtime.handle_semantics_action(
            window_id,
            node_id,
            SemanticsActionRequest::Focus,
        )?);
        assert!(runtime.handle_semantics_action(
            window_id,
            node_id,
            SemanticsActionRequest::Activate,
        )?);
        assert!(state.node(&NodeId::from("node")).unwrap().selected);
        assert!(
            runtime
                .render(window_id)?
                .semantics
                .iter()
                .find(|node| node.id == node_id)
                .unwrap()
                .state
                .focused
        );

        assert!(runtime.handle_semantics_action(
            window_id,
            node_id,
            SemanticsActionRequest::Custom {
                name: "Delete".to_string(),
                value: None,
            },
        )?);
        assert!(state.node(&NodeId::from("node")).is_none());
        Ok(())
    }

    #[test]
    fn connection_interaction_emits_start_connect_and_end_lifecycle() -> sui_core::Result<()> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&events);
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("source", Point::new(20.0, 40.0), ()),
                Node::new("target", Point::new(360.0, 180.0), ()),
            ],
            Vec::new(),
        )
        .unwrap();
        let graph = NodeGraph::new("Graph", state.clone())
            .on_change(move |event| captured.borrow_mut().push(event));
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .unwrap()
            .bounds;
        let snapshot = state.snapshot();
        let source = snapshot.graph.node(&NodeId::from("source")).unwrap();
        let target = snapshot.graph.node(&NodeId::from("target")).unwrap();
        let start = snapshot.viewport.flow_to_screen(
            bounds,
            handle_position(
                &snapshot.graph,
                source,
                source.first_handle(HandleKind::Source).unwrap(),
            ),
        );
        let end = snapshot.viewport.flow_to_screen(
            bounds,
            handle_position(
                &snapshot.graph,
                target,
                target.first_handle(HandleKind::Target).unwrap(),
            ),
        );

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))?;

        let events = events.borrow();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, NodeGraphEvent::ConnectionStarted { .. }))
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, NodeGraphEvent::Connect(_)))
        );
        assert!(events.iter().any(|event| matches!(
            event,
            NodeGraphEvent::ConnectionEnded {
                connection: Some(_)
            }
        )));
        Ok(())
    }

    #[test]
    fn edge_particle_motion_is_continuous_across_seconds_and_long_sessions() {
        for speed in [0.25, 0.75, 1.0, 1.25, 2.5] {
            for time in [0.99, 1.99, 86_400.99, 31_536_000.99] {
                for particle in 0..3 {
                    let before = edge_particle_phase(time, speed, particle);
                    let after = edge_particle_phase(time + 0.02, speed, particle);
                    let advance = (after - before).rem_euclid(1.0);
                    assert!((advance - 0.02 * speed).abs() < 0.00001);
                }
            }
        }
    }

    #[test]
    fn edge_particles_travel_equal_distances_on_uneven_beziers() {
        // A straight cubic with very uneven parameter speed isolates the
        // distance mapping from changes of direction along a curve.
        let mut builder = Path::builder();
        builder.move_to(Point::ZERO);
        builder.cubic_to(
            Point::new(1.0, 0.0),
            Point::new(2.0, 0.0),
            Point::new(300.0, 0.0),
        );
        let motion = EdgeAnimationPath::new(&builder.build());
        for step in 0..=20 {
            let point = motion.point_at(step as f32 / 20.0);
            assert!((point.x - step as f32 * 15.0).abs() < 0.001);
            assert_eq!(point.y, 0.0);
        }
    }

    #[test]
    fn edge_particles_follow_rounded_corners_and_degenerate_paths() {
        let mut builder = Path::builder();
        builder.move_to(Point::ZERO);
        builder.line_to(Point::new(80.0, 0.0));
        builder.quad_to(Point::new(100.0, 0.0), Point::new(100.0, 20.0));
        builder.line_to(Point::new(100.0, 100.0));
        let motion = EdgeAnimationPath::new(&builder.build());
        let midpoint = motion.point_at(0.5);
        assert!((midpoint.x - 95.0).abs() < 0.01);
        assert!((midpoint.y - 5.0).abs() < 0.01);

        let mut builder = Path::builder();
        let point = Point::new(10.0, 20.0);
        builder.move_to(point);
        builder.line_to(point);
        let motion = EdgeAnimationPath::new(&builder.build());
        for t in [0.0, 0.5, 1.0] {
            assert_eq!(motion.point_at(t), point);
        }
    }

    #[test]
    fn animated_edge_does_not_reset_at_one_second() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("a", Point::new(20.0, 40.0), ()),
                Node::new("b", Point::new(540.0, 40.0), ()),
            ],
            vec![
                Edge::new("edge", "a", "b", ())
                    .kind(EdgeKind::Straight)
                    .animated(true)
                    .animation_speed(0.75),
            ],
        )
        .unwrap();
        let (mut runtime, window_id) = build_runtime(state);
        runtime.render(window_id)?;
        let mut positions = Vec::new();
        for (frame_index, time, delta) in [(1, 0.99, 0.99), (2, 1.01, 0.02)] {
            runtime.handle_event(
                window_id,
                Event::Wake(WakeEvent::AnimationFrame {
                    time,
                    delta,
                    frame_index,
                }),
            )?;
            let output = runtime.render(window_id)?;
            let mut particles = Vec::new();
            let mut collect = |scene: &Scene| {
                for command in scene.commands() {
                    if let SceneCommand::FillRoundedRect { rect: bounds, .. } = command
                        && (bounds.width() - 4.8).abs() < 0.001
                        && (bounds.height() - 4.8).abs() < 0.001
                    {
                        particles.push(Point::new(
                            bounds.x() + bounds.width() * 0.5,
                            bounds.y() + bounds.height() * 0.5,
                        ));
                    }
                }
            };
            collect(&output.frame.scene);
            output
                .frame
                .scene
                .visit_layers(&mut |layer| collect(&layer.scene));
            assert_eq!(particles.len(), 3);
            positions.push(particles[0]);
        }
        let advance = positions[1].x - positions[0].x;
        assert!(
            advance > 0.0 && advance < 10.0,
            "particle jumped by {advance}"
        );
        Ok(())
    }

    #[test]
    fn animation_frames_reuse_graph_paint_and_particle_geometry() -> sui_core::Result<()> {
        let mut model = graph();
        model.edges[0].animated = true;
        let state = NodeGraphState::new(model.nodes, model.edges).unwrap();
        let paints = Rc::new(Cell::new(0));
        let count = Rc::clone(&paints);
        let graph = NodeGraph::new("Animated graph", state).node_painter(move |ctx, _, paint| {
            count.set(count.get() + 1);
            ctx.fill_rect(paint.bounds, Color::WHITE);
        });
        let animation = Rc::clone(&graph.edge_animation);
        let layer_id = graph.edge_animation_layer.id();
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        runtime.render(window_id)?;
        let initial_paints = paints.get();
        assert!(initial_paints > 0);
        let samples = animation.borrow().edges[0].path.samples.as_ptr();
        for frame in 1..=120 {
            runtime.handle_event(
                window_id,
                Event::Wake(WakeEvent::AnimationFrame {
                    time: frame as f64 / 60.0,
                    delta: 1.0 / 60.0,
                    frame_index: frame,
                }),
            )?;
            let output = runtime.render(window_id)?;
            assert_eq!(
                paints.get(),
                initial_paints,
                "animation repainted stationary nodes"
            );
            assert_eq!(animation.borrow().edges[0].path.samples.as_ptr(), samples);
            let mut particle_count = 0;
            output.frame.scene.visit_layers(&mut |layer| {
                if layer.descriptor.owner == layer_id {
                    particle_count += layer
                        .scene
                        .commands()
                        .iter()
                        .filter(|command| matches!(command, SceneCommand::FillRoundedRect { .. }))
                        .count();
                }
            });
            assert_eq!(particle_count, 3);
        }
        assert!((animation.borrow().time - 2.0).abs() < 0.00001);
        Ok(())
    }

    #[test]
    fn animation_cache_tracks_edits_viewport_and_visibility() -> sui_core::Result<()> {
        let mut model = graph();
        model.edges[0].animated = true;
        let state = NodeGraphState::new(model.nodes, model.edges).unwrap();
        let graph = NodeGraph::new("Animated graph", state.clone());
        let selected_color = graph
            .appearance
            .resolve(&graph.resolved_theme())
            .edge_selected;
        let animation = Rc::clone(&graph.edge_animation);
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        runtime.render(window_id)?;
        let initial_source = animation.borrow().edges[0].path.point_at(0.0);
        state.set_viewport(Viewport::new(40.0, 20.0, 1.0));
        runtime.render(window_id)?;
        assert_eq!(
            animation.borrow().edges[0].path.point_at(0.0),
            initial_source + Vector::new(40.0, 20.0)
        );
        state
            .update_node(&NodeId::from("source"), |node| node.position.x += 30.0)
            .unwrap();
        state
            .update_edge(&EdgeId::from("edge"), |edge| {
                edge.animation_speed = 0.25;
                edge.selected = true;
            })
            .unwrap();
        runtime.render(window_id)?;
        {
            let animation = animation.borrow();
            assert_eq!(
                animation.edges[0].path.point_at(0.0),
                initial_source + Vector::new(70.0, 20.0)
            );
            assert_eq!(animation.edges[0].speed, 0.25);
            assert_eq!(animation.edges[0].color, selected_color);
        }
        state.set_viewport(Viewport::new(100_000.0, 100_000.0, 1.0));
        runtime.render(window_id)?;
        assert!(animation.borrow().edges.is_empty());
        // Consume the outstanding wake. An entirely offscreen graph must not
        // schedule any more animation work until its viewport changes.
        for (id, event) in runtime.drain_ready_events() {
            runtime.handle_event(id, event)?;
        }
        assert!(runtime.next_wakeup_time(window_id)?.is_none());
        state.set_viewport(Viewport::default());
        runtime.render(window_id)?;
        assert_eq!(animation.borrow().edges.len(), 1);
        assert!(runtime.next_wakeup_time(window_id)?.is_some());
        state
            .update_edge(&EdgeId::from("edge"), |edge| edge.animated = false)
            .unwrap();
        runtime.render(window_id)?;
        assert!(animation.borrow().edges.is_empty());
        Ok(())
    }

    #[test]
    fn animated_custom_edge_painters_keep_receiving_frames() -> sui_core::Result<()> {
        let mut model = graph();
        model.edges[0].animated = true;
        let state = NodeGraphState::new(model.nodes, model.edges).unwrap();
        let paints = Rc::new(Cell::new(0));
        let count = Rc::clone(&paints);
        let graph = NodeGraph::new("Custom animated graph", state)
            .edge_painter(move |_, _, _| count.set(count.get() + 1));
        let animation = Rc::clone(&graph.edge_animation);
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        runtime.render(window_id)?;
        let before = paints.get();
        runtime.handle_event(
            window_id,
            Event::Wake(WakeEvent::AnimationFrame {
                time: 0.02,
                delta: 0.02,
                frame_index: 1,
            }),
        )?;
        runtime.render(window_id)?;
        assert!(paints.get() > before);
        assert!(animation.borrow().edges.is_empty());
        Ok(())
    }

    #[test]
    fn animated_edge_requests_follow_up_animation_frames() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("a", Point::new(20.0, 40.0), ()),
                Node::new("b", Point::new(340.0, 180.0), ()),
            ],
            vec![Edge::new("edge", "a", "b", ()).animated(true)],
        )
        .unwrap();
        let (mut runtime, window_id) = build_runtime(state);

        runtime.render(window_id)?;
        let ready = runtime.drain_ready_events();

        assert!(
            ready
                .iter()
                .any(|(_, event)| matches!(event, Event::Wake(WakeEvent::AnimationFrame { .. })))
        );
        Ok(())
    }

    fn canvas_bounds(runtime: &mut Runtime, window_id: sui_core::WindowId) -> Rect {
        runtime
            .render(window_id)
            .unwrap()
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .expect("graph semantics")
            .bounds
    }

    fn handle_on_screen<N, E>(
        state: &NodeGraphState<N, E>,
        bounds: Rect,
        node: &str,
        handle: &str,
        kind: HandleKind,
    ) -> Point
    where
        N: Clone + PartialEq + 'static,
        E: Clone + PartialEq + 'static,
    {
        let snapshot = state.snapshot();
        let node = snapshot.graph.node(&NodeId::from(node)).unwrap();
        let handle = node.handle_by_id(&HandleId::from(handle), kind).unwrap();
        snapshot
            .viewport
            .flow_to_screen(bounds, handle_position(&snapshot.graph, node, handle))
    }

    fn secondary_pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
        let mut pointer = match primary_pointer(kind, position, pressed) {
            Event::Pointer(pointer) => pointer,
            _ => unreachable!(),
        };
        pointer.button = Some(PointerButton::Secondary);
        pointer.buttons = if pressed {
            let mut buttons = PointerButtons::NONE;
            buttons.insert(PointerButton::Secondary);
            buttons
        } else {
            PointerButtons::NONE
        };
        Event::Pointer(pointer)
    }

    fn key(name: &str, control: bool, shift: bool) -> Event {
        let mut key = sui_core::KeyboardEvent::new(name, KeyState::Pressed);
        key.modifiers.control = control;
        key.modifiers.shift = shift;
        Event::Keyboard(key)
    }

    fn drag(
        runtime: &mut Runtime,
        window_id: sui_core::WindowId,
        from: Point,
        to: Point,
    ) -> sui_core::Result<()> {
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, from, true),
        )?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Move, to, true))?;
        runtime.handle_event(window_id, primary_pointer(PointerEventKind::Up, to, false))
    }

    const COLOR_PORT: Color = Color::rgba(0.6, 0.3, 0.9, 1.0);
    const NUMBER_PORT: Color = Color::rgba(0.95, 0.65, 0.1, 1.0);

    /// A color source and a node with a color input and a number input.
    fn typed_state() -> NodeGraphState<(), ()> {
        NodeGraphState::new(
            vec![
                Node::new("color", Point::new(20.0, 40.0), ()).handles([Handle::source(
                    "out",
                    HandlePosition::Right,
                )
                .label("color")
                .color(COLOR_PORT)]),
                Node::new("mix", Point::new(360.0, 40.0), ())
                    .label("Mix")
                    .size(Size::new(180.0, 120.0))
                    .handles([
                        Handle::target("a", HandlePosition::Left)
                            .offset(0.3)
                            .label("a")
                            .color(COLOR_PORT),
                        Handle::target("t", HandlePosition::Left)
                            .offset(0.7)
                            .label("t")
                            .color(NUMBER_PORT),
                    ]),
            ],
            Vec::new(),
        )
        .unwrap()
    }

    /// Colors must match: `a` takes colors, `t` numbers.
    fn typed_rule(connection: &Connection, _graph: &GraphModel<(), ()>) -> Result<(), String> {
        match connection.target_handle.as_ref().map(HandleId::as_str) {
            Some("t") => Err("A color can't feed the number input t".to_string()),
            _ => Ok(()),
        }
    }

    #[test]
    fn handles_show_their_color_and_are_named_for_screen_readers() -> sui_core::Result<()> {
        let (mut runtime, window_id) = build_runtime(typed_state());
        let output = runtime.render(window_id)?;

        let input = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("t"))
            .expect("the t handle has semantics");
        assert_eq!(
            input.description.as_deref(),
            Some("Input of Mix, not connected")
        );
        let mut fills = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRoundedRect {
                brush: Brush::Solid(color),
                ..
            } = command
            {
                fills.push(*color);
            }
        });
        assert!(fills.contains(&COLOR_PORT) && fills.contains(&NUMBER_PORT));
        Ok(())
    }

    /// `mix` with its `a` handle under `cover`, which is stacked above it.
    fn covered_handle_state() -> NodeGraphState<(), ()> {
        NodeGraphState::new(
            vec![
                Node::new("mix", Point::new(200.0, 100.0), ())
                    .size(Size::new(180.0, 120.0))
                    .handles([Handle::target("a", HandlePosition::Left)
                        .label("a")
                        .color(COLOR_PORT)]),
                Node::new("cover", Point::new(120.0, 110.0), ()).size(Size::new(140.0, 100.0)),
            ],
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn a_node_stacked_above_covers_the_handles_of_the_node_below() -> sui_core::Result<()> {
        let (mut runtime, window_id) = build_runtime(covered_handle_state());
        let output = runtime.render(window_id)?;
        let bounds_of = |name: &str| {
            output
                .semantics
                .iter()
                .find(|node| node.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name} has semantics"))
                .bounds
        };
        let handle = bounds_of("a");
        let handle_center = Point::new(
            handle.x() + handle.width() * 0.5,
            handle.y() + handle.height() * 0.5,
        );
        let cover = bounds_of("cover");
        assert!(cover.contains(handle_center), "the handle is under cover");

        // Painting is back to front: the handle comes before the body that
        // hides it.
        let mut fills = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRoundedRect {
                rect,
                brush: Brush::Solid(color),
                ..
            } = command
            {
                fills.push((*rect, *color));
            }
        });
        let handle_fill = fills
            .iter()
            .position(|(_, color)| *color == COLOR_PORT)
            .expect("the handle is painted");
        let cover_body = fills
            .iter()
            .position(|(rect, _)| rect.size == cover.size && rect.origin == cover.origin)
            .expect("the covering node's body is painted");
        assert!(
            handle_fill < cover_body,
            "handle painted at {handle_fill}, the covering body at {cover_body}"
        );
        Ok(())
    }

    #[test]
    fn a_covered_handle_is_not_hit_through_the_node_above() {
        let state = covered_handle_state();
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let graph = NodeGraph::new("Graph", state.clone());
        let viewport = state.snapshot().viewport;
        // The handle sits on the left edge of `mix`, halfway down.
        let covered = viewport.flow_to_screen(bounds, Point::new(200.0, 160.0));
        assert_eq!(
            graph.hit_test(bounds, covered),
            NodeGraphHit::Node(NodeId::new("cover"))
        );

        // Moved clear of the covering node, the same handle is hit again.
        assert!(state.set_node_position(&NodeId::new("cover"), Point::new(500.0, 400.0)));
        assert!(matches!(
            graph.hit_test(bounds, covered),
            NodeGraphHit::Handle { .. }
        ));
    }

    #[test]
    fn handle_labels_center_on_their_handles() -> sui_core::Result<()> {
        let (mut runtime, window_id) = build_runtime(typed_state());
        let output = runtime.render(window_id)?;
        for name in ["a", "t", "color"] {
            let handle = output
                .semantics
                .iter()
                .find(|node| node.name.as_deref() == Some(name))
                .expect("the handle has semantics")
                .bounds;
            let handle_y = handle.y() + handle.height() * 0.5;
            let mut label_center = None;
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::DrawShapedText(run) = command
                    && let Some(layout) = run.resolve(output.frame.text_layout_registry.as_ref())
                    && layout.text() == name
                {
                    // Where the capital letters' middle is, as text centers.
                    let measurement = layout.measurement();
                    let baseline = layout.lines()[0].baseline;
                    let cap = measurement.cap_height.unwrap_or(measurement.ascent);
                    label_center =
                        Some(run.origin.y + baseline + (measurement.descent * 0.5 - cap) * 0.5);
                }
            });
            let label_center = label_center.expect("the label is drawn");
            assert!(
                (label_center - handle_y).abs() < 0.75,
                "{name}: label centers at {label_center}, its handle at {handle_y}"
            );
        }
        Ok(())
    }

    #[test]
    fn edges_take_the_color_of_their_source_handle() -> sui_core::Result<()> {
        let state = typed_state();
        state
            .add_edge(Edge::new("edge", "color", "mix", ()).handles("out", "a"))
            .unwrap();
        let (mut runtime, window_id) = build_runtime(state);
        let output = runtime.render(window_id)?;
        let mut strokes = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::StrokePath {
                brush: Brush::Solid(color),
                ..
            } = command
            {
                strokes.push(*color);
            }
        });
        assert!(
            strokes.contains(&COLOR_PORT.with_alpha(0.82)),
            "{strokes:?}"
        );
        Ok(())
    }

    #[test]
    fn a_connection_snaps_to_a_nearby_handle_and_a_refusal_says_why() -> sui_core::Result<()> {
        let state = typed_state();
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&events);
        let (mut runtime, window_id) = build_runtime_with_graph(
            NodeGraph::new("Graph", state.clone())
                .connection_rule(typed_rule)
                .on_change(move |event| log.borrow_mut().push(event)),
        );
        let bounds = canvas_bounds(&mut runtime, window_id);
        let out = handle_on_screen(&state, bounds, "color", "out", HandleKind::Source);
        let a = handle_on_screen(&state, bounds, "mix", "a", HandleKind::Target);
        let t = handle_on_screen(&state, bounds, "mix", "t", HandleKind::Target);

        // Dropped beside the handle, not on it.
        drag(&mut runtime, window_id, out, a + Vector::new(-14.0, 4.0))?;
        let graph = state.graph();
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].target_handle, Some(HandleId::from("a")));

        // Not a double-click.
        runtime.tick(1.0);
        drag(&mut runtime, window_id, out, t)?;
        assert_eq!(state.graph().edges.len(), 1, "t refuses it");
        assert!(events.borrow().iter().any(|event| matches!(
            event,
            NodeGraphEvent::ConnectionRefused { reason, connection }
                if reason == "A color can't feed the number input t"
                    && connection.target_handle == Some(HandleId::from("t"))
        )));
        Ok(())
    }

    #[test]
    fn a_connection_being_dragged_dims_the_handles_that_refuse_it() -> sui_core::Result<()> {
        let state = typed_state();
        let (mut runtime, window_id) = build_runtime_with_graph(
            NodeGraph::new("Graph", state.clone()).connection_rule(typed_rule),
        );
        let bounds = canvas_bounds(&mut runtime, window_id);
        let out = handle_on_screen(&state, bounds, "color", "out", HandleKind::Source);
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, out, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Move, Point::new(300.0, 300.0), true),
        )?;
        let output = runtime.render(window_id)?;
        let mut fills = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRoundedRect {
                brush: Brush::Solid(color),
                ..
            } = command
            {
                fills.push(*color);
            }
        });
        assert!(fills.contains(&NUMBER_PORT.with_alpha(0.25)), "t dims");
        assert!(fills.contains(&COLOR_PORT), "a stays bright");
        Ok(())
    }

    #[test]
    fn a_reconnection_is_checked_against_the_graph_without_its_edge() -> sui_core::Result<()> {
        // Each input takes one edge.
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("source", Point::new(20.0, 40.0), ()),
                Node::new("target", Point::new(360.0, 40.0), ()),
            ],
            vec![{
                let mut edge = Edge::new("edge", "source", "target", ());
                edge.selected = true;
                edge
            }],
        )
        .unwrap();
        let (mut runtime, window_id) = build_runtime_with_graph(
            NodeGraph::new("Graph", state.clone()).connection_rule(|connection, graph| {
                if graph
                    .incoming_edges(&connection.target)
                    .iter()
                    .any(|edge| edge.target_handle == connection.target_handle)
                {
                    Err("That input already has a connection".to_string())
                } else {
                    Ok(())
                }
            }),
        );
        let bounds = canvas_bounds(&mut runtime, window_id);
        let end = handle_on_screen(&state, bounds, "target", "target", HandleKind::Target);
        drag(&mut runtime, window_id, end, end + Vector::new(-3.0, 3.0))?;
        let edges = state.graph().edges;
        assert_eq!(edges.len(), 1);
        assert_eq!(
            edges[0].target,
            NodeId::from("target"),
            "dropped back on its own input"
        );
        Ok(())
    }

    #[test]
    fn a_right_click_asks_for_a_context_menu_and_selects_what_it_is_for() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::from_model(graph());
        let asked = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&asked);
        let (mut runtime, window_id) = build_runtime_with_graph(
            NodeGraph::new("Graph", state.clone()).on_context_menu(move |_, target, position| {
                record.borrow_mut().push((target, position));
            }),
        );
        let bounds = canvas_bounds(&mut runtime, window_id);
        let node = state
            .snapshot()
            .viewport
            .flow_to_screen(bounds, Point::new(60.0, 60.0));
        runtime.handle_event(
            window_id,
            secondary_pointer(PointerEventKind::Down, node, true),
        )?;
        runtime.handle_event(
            window_id,
            secondary_pointer(PointerEventKind::Up, node, false),
        )?;
        assert_eq!(
            asked.borrow().as_slice(),
            &[(NodeGraphHit::Node(NodeId::from("source")), node)]
        );
        assert!(state.node(&NodeId::from("source")).unwrap().selected);

        // A right-drag pans instead.
        let viewport = state.viewport();
        let pane = Point::new(bounds.max_x() - 20.0, bounds.max_y() - 20.0);
        runtime.handle_event(
            window_id,
            secondary_pointer(PointerEventKind::Down, pane, true),
        )?;
        runtime.handle_event(
            window_id,
            secondary_pointer(PointerEventKind::Move, pane + Vector::new(-40.0, 0.0), true),
        )?;
        runtime.handle_event(
            window_id,
            secondary_pointer(PointerEventKind::Up, pane + Vector::new(-40.0, 0.0), false),
        )?;
        assert_eq!(asked.borrow().len(), 1);
        assert_ne!(state.viewport(), viewport);

        // The Menu key asks for the selected node's menu.
        runtime.handle_event(window_id, key("ContextMenu", false, false))?;
        assert_eq!(asked.borrow().len(), 2);
        assert_eq!(
            asked.borrow()[1].0,
            NodeGraphHit::Node(NodeId::from("source"))
        );
        Ok(())
    }

    #[test]
    fn keyboard_shortcuts_undo_redo_copy_paste_and_duplicate() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::from_model(graph()).with_history(20);
        let (mut runtime, window_id) = build_runtime(state.clone());
        let bounds = canvas_bounds(&mut runtime, window_id);
        let node = state
            .snapshot()
            .viewport
            .flow_to_screen(bounds, Point::new(60.0, 60.0));
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, node, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, node, false),
        )?;
        assert!(!state.can_undo(), "selecting is not a step");

        runtime.handle_event(window_id, key("d", true, false))?;
        assert!(state.node(&NodeId::from("source-copy")).is_some());
        runtime.handle_event(window_id, key("z", true, false))?;
        assert!(state.node(&NodeId::from("source-copy")).is_none());
        runtime.handle_event(window_id, key("z", true, true))?;
        assert!(state.node(&NodeId::from("source-copy")).is_some());

        runtime.handle_event(window_id, key("c", true, false))?;
        runtime.handle_event(window_id, key("v", true, false))?;
        assert!(
            state.node(&NodeId::from("source-copy-2")).is_some(),
            "{:?}",
            state
                .graph()
                .nodes
                .iter()
                .map(|node| &node.id)
                .collect::<Vec<_>>()
        );
        runtime.handle_event(window_id, key("y", true, false))?;
        assert_eq!(state.graph().nodes.len(), 4, "nothing to redo");
        Ok(())
    }

    #[test]
    fn a_drag_is_one_undo_step() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::from_model(graph()).with_history(20);
        let (mut runtime, window_id) = build_runtime(state.clone());
        let bounds = canvas_bounds(&mut runtime, window_id);
        let viewport = state.viewport();
        let start = viewport.flow_to_screen(bounds, Point::new(60.0, 60.0));
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, start, true),
        )?;
        for step in 1..=4 {
            runtime.handle_event(
                window_id,
                primary_pointer(
                    PointerEventKind::Move,
                    start + Vector::new(20.0 * step as f32, 0.0),
                    true,
                ),
            )?;
        }
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, start + Vector::new(80.0, 0.0), false),
        )?;
        assert_eq!(state.history_status().undo_steps, 1);
        assert!(state.undo());
        assert_eq!(
            state.node(&NodeId::from("source")).unwrap().position,
            Point::new(20.0, 40.0)
        );
        Ok(())
    }

    #[test]
    fn sizes_the_graph_measures_are_not_undo_steps() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::new(
            vec![
                Node::new("custom", Point::ZERO, ())
                    .kind("custom")
                    .content_sized(Size::new(40.0, 40.0), Size::new(400.0, 400.0)),
            ],
            Vec::new(),
        )
        .unwrap()
        .with_history(20);
        let (mut runtime, window_id) = build_runtime_with_graph(
            NodeGraph::new("Graph", state.clone())
                .node_type("custom", |_, _| SizedBoxLike(Size::new(120.0, 60.0))),
        );
        runtime.render(window_id)?;
        assert_eq!(
            state.node(&NodeId::from("custom")).unwrap().size,
            Size::new(120.0, 60.0)
        );
        assert!(!state.can_undo());
        Ok(())
    }

    struct SizedBoxLike(Size);

    impl Widget for SizedBoxLike {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.0)
        }
    }

    fn node_benchmark_document() -> (Vec<Node<()>>, Vec<Edge<()>>) {
        const COLUMNS: usize = 24;
        const ROWS: usize = 16;
        let mut nodes = Vec::with_capacity(COLUMNS * ROWS);
        let mut edges = Vec::new();
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let index = row * COLUMNS + column;
                nodes.push(
                    Node::new(
                        format!("node-{index}"),
                        Point::new(column as f32 * 50.0, row as f32 * 34.0),
                        (),
                    )
                    .kind("benchmark")
                    .size(Size::new(44.0, 28.0)),
                );
                if column > 0 {
                    edges.push(Edge::new(
                        format!("edge-{index}"),
                        format!("node-{}", index - 1),
                        format!("node-{index}"),
                        (),
                    ));
                }
            }
        }
        (nodes, edges)
    }

    fn node_benchmark_percentile(samples: &mut [f64], quantile: f64) -> f64 {
        samples.sort_by(f64::total_cmp);
        let index = ((samples.len().saturating_sub(1)) as f64 * quantile).round() as usize;
        samples.get(index).copied().unwrap_or(0.0)
    }

    fn run_node_render_benchmark(retained: bool) -> (f64, f64, f64, u32, usize) {
        const WARMUP: usize = 20;
        const FRAMES: usize = 180;
        let (nodes, edges) = node_benchmark_document();
        let state = NodeGraphState::new(nodes, edges).expect("valid benchmark graph");
        let measures = Rc::new(Cell::new(0_u32));
        let graph = NodeGraph::new("Node benchmark", state.clone()).config(NodeGraphConfig {
            min_zoom: 0.1,
            max_zoom: 2.0,
            background_variant: BackgroundVariant::Dots,
            ..NodeGraphConfig::default()
        });
        let graph = if retained {
            let counter = Rc::clone(&measures);
            graph.node_type("benchmark", move |_id, _node| MeasureCountingNode {
                measures: Rc::clone(&counter),
            })
        } else {
            graph
        };
        let (mut runtime, window_id) = build_runtime_with_graph(graph);
        runtime.render(window_id).expect("initial benchmark render");
        let initial_measures = measures.get();
        let viewport_size = state.viewport_size();
        let center = Point::new(597.0, 269.0);

        for frame in 0..WARMUP {
            let zoom = 0.55 + ((frame % 11) as f32 * 0.035);
            state.set_viewport(Viewport::centered_on(center, viewport_size, zoom, 0.1, 2.0));
            runtime.render(window_id).expect("warm benchmark frame");
        }

        let mut samples = Vec::with_capacity(FRAMES);
        let mut command_count = 0usize;
        for frame in 0..FRAMES {
            let zoom = 0.50 + ((frame % 29) as f32 * 0.015);
            state.set_viewport(Viewport::centered_on(center, viewport_size, zoom, 0.1, 2.0));
            let started = std::time::Instant::now();
            let output = runtime.render(window_id).expect("node benchmark frame");
            samples.push(started.elapsed().as_secs_f64() * 1_000_000.0);
            command_count = output.frame.scene.commands().len();
            std::hint::black_box(command_count);
        }
        assert_eq!(
            measures.get(),
            initial_measures,
            "viewport-only benchmark frames must not remeasure retained nodes"
        );
        let average = samples.iter().sum::<f64>() / samples.len() as f64;
        let mut ordered = samples.clone();
        let p50 = node_benchmark_percentile(&mut ordered, 0.50);
        let p95 = node_benchmark_percentile(&mut samples, 0.95);
        (average, p50, p95, initial_measures, command_count)
    }

    #[test]
    #[ignore = "diagnostic benchmark for node graph indexing and retained zoom frames"]
    fn node_graph_current_status_benchmark() {
        const COLUMNS: usize = 100;
        const ROWS: usize = 100;
        const QUERIES: usize = 2_000;
        let mut nodes = Vec::with_capacity(COLUMNS * ROWS);
        let mut edges = Vec::with_capacity((COLUMNS - 1) * ROWS + (ROWS - 1) * COLUMNS);
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let index = row * COLUMNS + column;
                nodes.push(
                    Node::new(
                        format!("large-{index}"),
                        Point::new(column as f32 * 24.0, row as f32 * 18.0),
                        (),
                    )
                    .size(Size::new(20.0, 14.0)),
                );
                if column > 0 {
                    edges.push(Edge::new(
                        format!("large-h-{index}"),
                        format!("large-{}", index - 1),
                        format!("large-{index}"),
                        (),
                    ));
                }
                if row > 0 {
                    edges.push(Edge::new(
                        format!("large-v-{index}"),
                        format!("large-{}", index - COLUMNS),
                        format!("large-{index}"),
                        (),
                    ));
                }
            }
        }
        let model_started = std::time::Instant::now();
        let graph = GraphModel::new(nodes, edges).expect("valid large benchmark graph");
        let model_us = model_started.elapsed().as_secs_f64() * 1_000_000.0;
        let index_started = std::time::Instant::now();
        let mut builder = crate::GraphSpatialIndex::builder(&graph, 1);
        let index_prepare_us = index_started.elapsed().as_secs_f64() * 1_000_000.0;
        let mut index_steps = 0usize;
        let mut index_max_step_us = 0.0_f64;
        while !builder.progress().is_complete() {
            let step_started = std::time::Instant::now();
            builder.advance(512);
            index_max_step_us =
                index_max_step_us.max(step_started.elapsed().as_secs_f64() * 1_000_000.0);
            index_steps += 1;
        }
        let spatial = builder.finish();
        let index_us = index_started.elapsed().as_secs_f64() * 1_000_000.0;
        let query_started = std::time::Instant::now();
        let mut candidates = 0usize;
        for query in 0..QUERIES {
            let x = (query % 97) as f32 * 23.0;
            let y = (query % 89) as f32 * 17.0;
            let area = Rect::new(x, y, 240.0, 180.0);
            candidates += spatial.query_node_indices(area).len();
            candidates += spatial.query_edge_indices(area).len();
        }
        let query_us = query_started.elapsed().as_secs_f64() * 1_000_000.0;
        std::hint::black_box(candidates);

        let (painted_avg, painted_p50, painted_p95, _, painted_commands) =
            run_node_render_benchmark(false);
        let (retained_avg, retained_p50, retained_p95, retained_measures, retained_commands) =
            run_node_render_benchmark(true);
        println!(
            "NODE_GRAPH_BENCHMARK model_nodes=10000 model_edges={} model_build_us={model_us:.2} spatial_build_us={index_us:.2} spatial_prepare_us={index_prepare_us:.2} spatial_steps={index_steps} spatial_max_step_us={index_max_step_us:.2} queries={QUERIES} query_total_us={query_us:.2} query_avg_us={:.3} query_candidates={candidates} render_nodes=384 render_edges=368 frames=180 painted_avg_us={painted_avg:.2} painted_p50_us={painted_p50:.2} painted_p95_us={painted_p95:.2} retained_avg_us={retained_avg:.2} retained_p50_us={retained_p50:.2} retained_p95_us={retained_p95:.2} retained_ratio={:.3} retained_measures={retained_measures} painted_commands={painted_commands} retained_commands={retained_commands}",
            graph.edges.len(),
            query_us / QUERIES as f64,
            retained_avg / painted_avg.max(0.001),
        );
    }

    #[test]
    fn double_click_zoom_is_anchored_on_the_pane() -> sui_core::Result<()> {
        let state = NodeGraphState::<(), ()>::default();
        let (mut runtime, window_id) = build_runtime(state.clone());
        let output = runtime.render(window_id)?;
        let bounds = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Canvas)
            .unwrap()
            .bounds;
        let position = Point::new(bounds.x() + 300.0, bounds.y() + 220.0);

        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, position, true),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Up, position, false),
        )?;
        runtime.handle_event(
            window_id,
            primary_pointer(PointerEventKind::Down, position, true),
        )?;

        assert!((state.viewport().zoom - 1.2).abs() < 0.001);
        Ok(())
    }

    fn theme_window(root: impl Widget + 'static) -> (Runtime, sui_core::WindowId) {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Theme").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        runtime
            .handle_event(
                window_id,
                Event::Window(sui_core::WindowEvent::Resized(Size::new(640.0, 480.0))),
            )
            .unwrap();
        (runtime, window_id)
    }

    /// The shapes the window paints, which carry the theme's colors.
    fn painted_shapes(runtime: &mut Runtime, window_id: sui_core::WindowId) -> Vec<String> {
        let output = runtime.render(window_id).unwrap();
        let mut shapes = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if matches!(
                command,
                SceneCommand::FillRect { .. }
                    | SceneCommand::StrokeRect { .. }
                    | SceneCommand::FillPath { .. }
                    | SceneCommand::StrokePath { .. }
                    | SceneCommand::FillRoundedRect { .. }
            ) {
                shapes.push(format!("{command:?}"));
            }
        });
        shapes
    }

    /// Asserts that the widget `build` makes paints, under a scope, what it
    /// paints with the scope's theme set on it, and follows the scope's
    /// theme when it changes.
    fn assert_follows_theme_scope<W>(
        build: impl Fn() -> W,
        set_theme: impl Fn(W, DefaultTheme) -> W,
    ) where
        W: Widget + 'static,
    {
        use sui_widgets::ThemeScope;

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let paint = |root: ThemeScope| {
            let (mut runtime, window_id) = theme_window(root);
            painted_shapes(&mut runtime, window_id)
        };
        let plain = paint(ThemeScope::fixed(light, build()));
        let expected = paint(ThemeScope::fixed(light, set_theme(build(), dark)));
        assert_ne!(plain, expected, "the theme shows in what the widget paints");
        assert_eq!(paint(ThemeScope::fixed(dark, build())), expected);

        let theme = sui_reactive::Signal::new(light);
        let (mut runtime, window_id) = theme_window(ThemeScope::new(theme.clone(), build()));
        assert_eq!(painted_shapes(&mut runtime, window_id), plain);
        theme.set(dark);
        assert_eq!(painted_shapes(&mut runtime, window_id), expected);
    }

    #[test]
    fn graph_widgets_take_the_theme_of_their_scope() {
        assert_follows_theme_scope(
            || NodeGraph::new("Graph", typed_state()),
            |graph, theme| graph.theme(theme),
        );
        assert_follows_theme_scope(
            || NodeGraphSurface::new("Surface", typed_state()),
            |surface, theme| surface.theme(theme),
        );
        assert_follows_theme_scope(
            || crate::NodeControls::new("Controls", typed_state()),
            |controls, theme| controls.theme(theme),
        );
        assert_follows_theme_scope(
            || crate::NodeMiniMap::new("Map", typed_state()),
            |map, theme| map.theme(theme),
        );
    }
}
