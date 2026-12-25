//! Geometry that belongs to a specific graph view. Two views can share a
//! model and spatial index while presenting their widgets at different sizes.
use super::*;
use crate::{GraphSpatialIndex, SnapshotRevisions};
use std::borrow::Cow;
use sui_core::Transform;
use sui_runtime::HitRegion;

pub(super) struct Placement {
    pub local: Rect,
    pub transform: Transform,
    pub screen: Rect,
    pub region: Option<HitRegion>,
    pub inverse: Option<Transform>,
    pub screen_space: bool,
    uniform: bool,
}

impl Placement {
    pub fn point(&self, point: Point) -> Point {
        self.transform.transform_point(point)
    }
}

struct Overrides {
    bounds: Rect,
    viewport: Viewport,
    revisions: SnapshotRevisions,
    nodes: HashMap<NodeId, Placement>,
    edges: HashMap<EdgeId, EdgeGeometry>,
    // Supplemental index in logical screen points. The model index cannot
    // find a fixed-size widget extending beyond its zoomed flow rectangle.
    spatial: GraphSpatialIndex,
}

#[derive(Default)]
pub(super) struct Presentation(Option<Box<Overrides>>);

impl Presentation {
    pub fn depends_on_origin(&self) -> bool {
        self.0.is_some()
    }

    pub fn resolve<N, E>(
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        registry: &NodeWidgetRegistry<N>,
    ) -> Self {
        if !registry.has_overrides() {
            return Self::default();
        }
        let mut view = Overrides::new(snapshot, bounds);
        let viewport = snapshot.viewport.to_canvas(bounds.size);
        let mut has_transforms = false;
        for (index, node) in snapshot.graph.nodes.iter().enumerate() {
            let Some(local) = snapshot.spatial.node_bounds(&node.id) else {
                continue;
            };
            let zoom = if registry.contains(&node.kind) {
                registry.zoom_behavior(&node.kind)
            } else {
                CanvasZoomBehavior::Uniform
            };
            let region = registry.hit_region(node, local);
            if zoom.is_uniform() && region.is_none() {
                continue;
            }
            let transform = zoom.transform(CanvasZoomContext {
                viewport,
                canvas_bounds: bounds,
                document_origin: Point::ZERO,
                content_bounds: local,
            });
            let inverse = transform.inverse();
            let screen = transform.transform_rect_bbox(local);
            if inverse.is_some() {
                let extent = region.as_ref().map_or(screen, |region| {
                    screen.union(transform.transform_rect_bbox(region.bounds()))
                });
                view.spatial
                    .insert_node_entry(node.id.clone(), extent, index);
            }
            has_transforms |= !zoom.is_uniform();
            view.nodes.insert(
                node.id.clone(),
                Placement {
                    local,
                    transform,
                    inverse,
                    screen,
                    region,
                    screen_space: matches!(zoom, CanvasZoomBehavior::ScreenSpace),
                    uniform: zoom.is_uniform(),
                },
            );
        }

        if has_transforms {
            for (index, edge) in snapshot.graph.edges.iter().enumerate() {
                if edge.hidden
                    || ![&edge.source, &edge.target]
                        .iter()
                        .any(|id| view.nodes.get(*id).is_some_and(|node| !node.uniform))
                {
                    continue;
                }
                if let Some(geometry) = view.edge_geometry(snapshot, edge) {
                    let extent = geometry
                        .path
                        .bounds()
                        .inflate(EDGE_HIT_RADIUS, EDGE_HIT_RADIUS);
                    view.spatial
                        .insert_edge_entry(edge.id.clone(), extent, index);
                    view.edges.insert(edge.id.clone(), geometry);
                }
            }
        }
        Self(Some(Box::new(view)))
    }

    // A widget can reserve extra touch space even when its type has no
    // registered graph region. Only enlarged targets need an index entry.
    pub fn include_widget_target<N, E>(
        &mut self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        index: usize,
        pod: &WidgetPod,
        transform: Transform,
    ) {
        let Some(region) = pod.hit_test_region() else {
            return;
        };
        let local = pod.bounds();
        if region.bounds().is_empty() || rect_contains_rect(local, region.bounds()) {
            return;
        }
        let Some(inverse) = transform.inverse() else {
            return;
        };
        let node = &snapshot.graph.nodes[index];
        let view = self
            .0
            .get_or_insert_with(|| Box::new(Overrides::new(snapshot, bounds)));
        let screen = transform.transform_rect_bbox(local);
        let extent = screen.union(transform.transform_rect_bbox(region.bounds()));
        view.spatial.upsert_node_bounds(node, index, Some(extent));
        view.nodes.entry(node.id.clone()).or_insert(Placement {
            local,
            transform,
            inverse: Some(inverse),
            screen,
            region: None,
            screen_space: false,
            uniform: true,
        });
    }

    pub fn is_current<N, E>(&self, snapshot: &GraphSnapshot<N, E>, bounds: Rect) -> bool {
        self.0.as_ref().is_some_and(|v| {
            v.bounds == bounds
                && v.viewport == snapshot.viewport
                && v.revisions == snapshot.revisions
        })
    }

    pub fn get(&self, id: &NodeId) -> Option<&Placement> {
        self.0.as_ref()?.nodes.get(id)
    }

    pub fn project_rect(&self, flow: Rect) -> Rect {
        self.0.as_ref().map_or(flow, |view| {
            view.viewport.flow_rect_to_screen(view.bounds, flow)
        })
    }

    pub fn transformed(&self, id: &NodeId) -> Option<&Placement> {
        self.get(id).filter(|p| !p.uniform)
    }

    pub fn edge(&self, id: &EdgeId) -> Option<&EdgeGeometry> {
        self.0.as_ref()?.edges.get(id)
    }

    pub fn edge_geometry<N, E>(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        edge: &Edge<E>,
        bounds: Rect,
    ) -> Option<Cow<'_, EdgeGeometry>> {
        if let Some(geometry) = self.edge(&edge.id) {
            return Some(Cow::Borrowed(geometry));
        }
        edge_geometry(&snapshot.graph, edge, snapshot.viewport, bounds).map(Cow::Owned)
    }

    pub fn node_rect<N>(
        &self,
        node: &Node<N>,
        viewport: Viewport,
        bounds: Rect,
        local: Rect,
    ) -> Rect {
        self.get(&node.id)
            .map_or_else(|| viewport.flow_rect_to_screen(bounds, local), |p| p.screen)
    }

    pub fn grips(&self, id: &NodeId, screen: Rect) -> [(ResizeDirection, Point); 8] {
        if let Some(placed) = self.transformed(id) {
            resize_handle_points(placed.local)
                .map(|(direction, point)| (direction, placed.point(point)))
        } else {
            resize_handle_points(screen)
        }
    }

    pub fn handle_point<N>(
        &self,
        node: &Node<N>,
        handle: &Handle,
        viewport: Viewport,
        bounds: Rect,
        local: Rect,
    ) -> Point {
        let p = handle_position_in_bounds(local, handle);
        self.get(&node.id).map_or_else(
            || viewport.flow_to_screen(bounds, p),
            |placed| placed.point(p),
        )
    }

    // Replace candidates for overridden nodes and their incident edges.
    // Every other node keeps using the shared flow-space index.
    pub fn nodes<N, E>(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        area: Rect,
    ) -> Vec<usize> {
        let mut indices = snapshot
            .spatial
            .query_node_indices(snapshot.viewport.screen_rect_to_flow(bounds, area));
        if let Some(view) = &self.0 {
            indices.retain(|&i| !view.nodes.contains_key(&snapshot.graph.nodes[i].id));
            indices.extend(view.spatial.query_node_indices(area));
        }
        sort_node_indices(snapshot, &mut indices);
        indices
    }

    pub fn edges<N, E>(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        bounds: Rect,
        area: Rect,
    ) -> Vec<usize> {
        let mut indices = snapshot
            .spatial
            .query_edge_indices(snapshot.viewport.screen_rect_to_flow(bounds, area));
        if let Some(view) = &self.0
            && !view.edges.is_empty()
        {
            indices.retain(|&i| !view.edges.contains_key(&snapshot.graph.edges[i].id));
            indices.extend(view.spatial.query_edge_indices(area));
        }
        sort_edge_indices(snapshot, &mut indices);
        indices
    }
}

impl Overrides {
    fn new<N, E>(snapshot: &GraphSnapshot<N, E>, bounds: Rect) -> Self {
        Self {
            bounds,
            viewport: snapshot.viewport,
            revisions: snapshot.revisions,
            nodes: HashMap::new(),
            edges: HashMap::new(),
            spatial: GraphSpatialIndex::empty(snapshot.spatial.revision()),
        }
    }

    // Reuse the graph's routing policies, with each port projected from
    // the actual node that owns it. Only affected edges use this path.
    fn edge_geometry<N, E>(
        &self,
        snapshot: &GraphSnapshot<N, E>,
        edge: &Edge<E>,
    ) -> Option<EdgeGeometry> {
        let end = |id: &NodeId, handle: Option<&HandleId>, kind| {
            let node = snapshot.graph.nodes.get(snapshot.spatial.node_index(id)?)?;
            let local = snapshot.spatial.node_bounds(id)?;
            let (point, side) = endpoint_in_bounds(node, local, handle, kind);
            let (point, obstacle) = if let Some(p) = self.nodes.get(id) {
                (p.point(point), p.screen)
            } else {
                (
                    self.viewport.flow_to_screen(self.bounds, point),
                    self.viewport.flow_rect_to_screen(self.bounds, local),
                )
            };
            Some((point, side, obstacle))
        };
        let (source, source_side, from) = end(
            &edge.source,
            edge.source_handle.as_ref(),
            HandleKind::Source,
        )?;
        let (target, target_side, to) = end(
            &edge.target,
            edge.target_handle.as_ref(),
            HandleKind::Target,
        )?;
        let (c1, c2) = crate::geometry::bezier_control_points(
            self.viewport.screen_to_flow(self.bounds, source),
            source_side,
            self.viewport.screen_to_flow(self.bounds, target),
            target_side,
            edge.kind,
            edge.path_options,
        );
        Some(make_edge_geometry_with_obstacles(
            source,
            source_side,
            target,
            target_side,
            edge.kind,
            edge.path_options,
            Some((from, to)),
            Some((
                self.viewport.flow_to_screen(self.bounds, c1),
                self.viewport.flow_to_screen(self.bounds, c2),
            )),
        ))
    }
}

/// Results at one pointer position. A port can be hovered along with its
/// owning body. Resize grips and output ports take priority on a press.
pub(super) struct NodeHits<'a, N> {
    pub node: Option<&'a Node<N>>,
    pub handle: Option<HandleHit<'a, N>>,
    pub resize: Option<ResizeHit<'a, N>>,
}

pub(super) struct Picker<'a, 'view, N, E> {
    pub snapshot: &'a GraphSnapshot<N, E>,
    pub bounds: Rect,
    pub presentation: &'view Presentation,
    pub widgets: Option<&'view RetainedNodeWidgets<N>>,
}

fn around(position: Point, radius: f32) -> Rect {
    Rect::new(
        position.x - radius,
        position.y - radius,
        2. * radius,
        2. * radius,
    )
}

impl<'a, N, E> Picker<'a, '_, N, E> {
    fn contains(&self, node: &Node<N>, local: Rect, position: Point) -> bool {
        let (point, shape) = if let Some(placed) = self.presentation.get(&node.id) {
            let Some(inverse) = placed.inverse else {
                return false;
            };
            (inverse.transform_point(position), placed.region.as_ref())
        } else {
            (
                self.snapshot.viewport.screen_to_flow(self.bounds, position),
                None,
            )
        };
        if let Some(region) = shape {
            return region.contains(point);
        }
        if let Some(widget) = self.widgets.and_then(|widgets| widgets.get(&node.id))
            && !widget.pod.is_inert()
            && let Some(region) = widget.pod.hit_test_region()
        {
            return region.contains(point);
        }
        local.contains(point)
    }

    pub fn nodes_at(
        &self,
        position: Point,
        kind: Option<HandleKind>,
        resize: bool,
    ) -> NodeHits<'a, N> {
        let snapshot = self.snapshot;
        let mut hits = NodeHits {
            node: None,
            handle: None,
            resize: None,
        };
        let radius = handle_hit_radius(snapshot.viewport.zoom);
        const RESIZE_RADIUS: f32 = 8.;
        let candidates = self.presentation.nodes(
            snapshot,
            self.bounds,
            around(position, radius.max(RESIZE_RADIUS)),
        );
        for index in candidates.into_iter().rev() {
            let Some(node) = snapshot.graph.nodes.get(index) else {
                continue;
            };
            if node.hidden {
                continue;
            }
            let Some(local) = snapshot.spatial.node_bounds(&node.id) else {
                continue;
            };
            if resize && node.selected && node.resizable && hits.resize.is_none() {
                let screen =
                    self.presentation
                        .node_rect(node, snapshot.viewport, self.bounds, local);
                for (direction, center) in self.presentation.grips(&node.id, screen) {
                    if HitRegion::circle(center, RESIZE_RADIUS).contains(position) {
                        hits.resize = Some(ResizeHit { node, direction });
                        break;
                    }
                }
            }
            if hits.handle.is_none() {
                hits.handle = node.handles.iter().find_map(|handle| {
                    if kind.is_some_and(|kind| kind != handle.kind) {
                        return None;
                    }
                    let center = self.presentation.handle_point(
                        node,
                        handle,
                        snapshot.viewport,
                        self.bounds,
                        local,
                    );
                    HitRegion::circle(center, radius)
                        .contains(position)
                        .then_some(HandleHit {
                            node,
                            handle,
                            position: center,
                        })
                });
            }
            if self.contains(node, local, position) {
                hits.node = Some(node);
                // This opaque body covers all lower bodies and grips.
                break;
            }
        }
        hits
    }

    pub fn edge_at(&self, position: Point) -> Option<&'a Edge<E>> {
        let snapshot = self.snapshot;
        self.presentation
            .edges(snapshot, self.bounds, around(position, EDGE_HIT_RADIUS))
            .into_iter()
            .rev()
            .filter_map(|i| snapshot.graph.edges.get(i))
            .find(|edge| {
                !edge.hidden
                    && edge.selectable
                    && self
                        .presentation
                        .edge_geometry(snapshot, edge, self.bounds)
                        .is_some_and(|geometry| {
                            edge_distance(&geometry, position) <= EDGE_HIT_RADIUS
                        })
            })
    }

    pub fn reconnect_at(&self, position: Point) -> Option<ReconnectHit<'a, E>> {
        let snapshot = self.snapshot;
        let radius = 10.;
        self.presentation
            .edges(snapshot, self.bounds, around(position, radius))
            .into_iter()
            .rev()
            .filter_map(|i| snapshot.graph.edges.get(i))
            .filter(|edge| edge.selected && !edge.hidden)
            .find_map(|edge| {
                let geometry = self
                    .presentation
                    .edge_geometry(snapshot, edge, self.bounds)?;
                for (endpoint, at, fixed_position, fixed_side) in [
                    (
                        HandleKind::Source,
                        geometry.source,
                        geometry.target,
                        geometry.target_side,
                    ),
                    (
                        HandleKind::Target,
                        geometry.target,
                        geometry.source,
                        geometry.source_side,
                    ),
                ] {
                    if edge.reconnectable.allows(endpoint)
                        && HitRegion::circle(at, radius).contains(position)
                    {
                        return Some(ReconnectHit {
                            edge,
                            endpoint,
                            fixed_position,
                            fixed_side,
                        });
                    }
                }
                None
            })
    }

    pub fn nearest_handle(
        &self,
        position: Point,
        kind: HandleKind,
        radius: f32,
    ) -> Option<HandleHit<'a, N>> {
        let snapshot = self.snapshot;
        let mut nearest = None;
        let mut distance = radius;
        let candidates = self
            .presentation
            .nodes(snapshot, self.bounds, around(position, radius));
        for (order, &index) in candidates.iter().enumerate().rev() {
            let Some(node) = snapshot.graph.nodes.get(index) else {
                continue;
            };
            if node.hidden || !node.connectable {
                continue;
            }
            let Some(local) = snapshot.spatial.node_bounds(&node.id) else {
                continue;
            };
            for handle in node
                .handles
                .iter()
                .filter(|handle| handle.kind == kind && handle.connectable)
            {
                let point = self.presentation.handle_point(
                    node,
                    handle,
                    snapshot.viewport,
                    self.bounds,
                    local,
                );
                let d = vector_length(position - point);
                if d > distance || (nearest.is_some() && d == distance) {
                    continue;
                }
                if candidates[order + 1..].iter().any(|&other| {
                    let top = &snapshot.graph.nodes[other];
                    !top.hidden
                        && snapshot
                            .spatial
                            .node_bounds(&top.id)
                            .is_some_and(|b| self.contains(top, b, point))
                }) {
                    continue;
                }
                distance = d;
                nearest = Some(HandleHit {
                    node,
                    handle,
                    position: point,
                });
            }
        }
        nearest
    }

    pub fn hit_test(&self, position: Point) -> NodeGraphHit {
        let hits = self.nodes_at(position, None, false);
        if let Some(hit) = hits.handle {
            NodeGraphHit::Handle {
                node: hit.node.id.clone(),
                handle: hit.handle.id.clone(),
                kind: hit.handle.kind,
            }
        } else if let Some(node) = hits.node {
            NodeGraphHit::Node(node.id.clone())
        } else if let Some(edge) = self.edge_at(position) {
            NodeGraphHit::Edge(edge.id.clone())
        } else {
            NodeGraphHit::Pane
        }
    }
}
