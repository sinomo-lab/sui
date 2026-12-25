use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{Arc, OnceLock},
};

use sui_core::{Point, Rect};
use sui_widgets::{CanvasItemId, CanvasPath, CanvasSpatialIndex};

use crate::{
    Edge, EdgeId, EdgeKind, GraphModel, HandleKind, Node, NodeId,
    geometry::{dot, endpoint_in_bounds, side_direction},
};

#[derive(Debug, Clone, Copy)]
pub(crate) enum GraphItem {
    Node(usize),
    Edge(usize),
}

#[derive(Debug, Clone)]
struct EdgeEntry {
    item: CanvasItemId,
    // Picking is optional. A build, including a budgeted one, never samples
    // curves. Cloning an index to edit a snapshot shares existing outlines.
    outline: OnceLock<Arc<CanvasPath>>,
}

#[derive(Debug, Clone)]
struct PendingSpatialEntry<I> {
    id: I,
    bounds: Rect,
    index: usize,
}

/// Progress returned by a budgeted spatial-index build step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphSpatialIndexBuildProgress {
    pub completed: usize,
    pub total: usize,
}

impl GraphSpatialIndexBuildProgress {
    pub const fn is_complete(self) -> bool {
        self.completed >= self.total
    }
}

/// UI-thread-friendly incremental builder for a graph spatial index.
///
/// Geometry is resolved once when the builder is created; grid insertion can
/// then be limited to a caller-selected number of nodes or edges per turn.
#[derive(Debug)]
pub struct GraphSpatialIndexBuilder {
    index: GraphSpatialIndex,
    nodes: std::vec::IntoIter<PendingSpatialEntry<NodeId>>,
    edges: std::vec::IntoIter<PendingSpatialEntry<EdgeId>>,
    completed: usize,
    total: usize,
}

/// Revisioned uniform-grid index used for graph culling and hit testing.
#[derive(Debug, Clone)]
pub struct GraphSpatialIndex {
    revision: u64,
    // A new document revision can share the entire grid when only labels,
    // selection, colors or application data changed.
    grid: Arc<GraphGrid>,
}

#[derive(Debug, Clone)]
struct GraphGrid {
    items: CanvasSpatialIndex<GraphItem>,
    nodes: HashMap<NodeId, CanvasItemId>,
    edges: HashMap<EdgeId, EdgeEntry>,
}

impl GraphSpatialIndex {
    const CELL_SIZE: f32 = 256.;

    pub fn new<N, E>(graph: &GraphModel<N, E>, revision: u64) -> Self {
        Self::builder(graph, revision).finish()
    }

    pub fn builder<N, E>(graph: &GraphModel<N, E>, revision: u64) -> GraphSpatialIndexBuilder {
        GraphSpatialIndexBuilder::new(graph, revision)
    }

    pub(crate) fn empty(revision: u64) -> Self {
        Self {
            revision,
            grid: Arc::new(GraphGrid {
                items: CanvasSpatialIndex::new(Self::CELL_SIZE),
                nodes: HashMap::new(),
                edges: HashMap::new(),
            }),
        }
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn cell_size(&self) -> f32 {
        Self::CELL_SIZE
    }

    pub fn node_bounds(&self, id: &NodeId) -> Option<Rect> {
        self.grid.items.bounds(*self.grid.nodes.get(id)?)
    }

    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize> {
        self.node_entry(id).map(|(index, _)| index)
    }

    pub(crate) fn node_entry(&self, id: &NodeId) -> Option<(usize, Rect)> {
        self.grid.node_entry(id)
    }

    pub fn edge_bounds(&self, id: &EdgeId) -> Option<Rect> {
        self.grid.items.bounds(self.grid.edges.get(id)?.item)
    }

    pub(crate) fn edge_outline(
        &self,
        id: &EdgeId,
        prepare: impl FnOnce() -> Option<CanvasPath>,
    ) -> Option<&CanvasPath> {
        let cache = &self.grid.edges.get(id)?.outline;
        if let Some(outline) = cache.get() {
            return Some(outline);
        }
        let outline = prepare()?;
        Some(cache.get_or_init(|| Arc::new(outline)))
    }

    pub(crate) fn visit(&self, area: Rect, mut visit: impl FnMut(GraphItem)) {
        self.grid.items.visit_rect(area, |_, &item| visit(item));
    }

    /// Return matching node and edge indices in model order in one traversal.
    pub fn query_indices(&self, area: Rect) -> (Vec<usize>, Vec<usize>) {
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        self.visit(area, |item| match item {
            GraphItem::Node(i) => nodes.push(i),
            GraphItem::Edge(i) => edges.push(i),
        });
        nodes.sort_unstable();
        edges.sort_unstable();
        (nodes, edges)
    }

    pub fn query_node_indices(&self, area: Rect) -> Vec<usize> {
        let mut indices = Vec::new();
        self.visit(area, |item| {
            if let GraphItem::Node(i) = item {
                indices.push(i)
            }
        });
        indices.sort_unstable();
        indices
    }

    pub fn query_edge_indices(&self, area: Rect) -> Vec<usize> {
        let mut indices = Vec::new();
        self.visit(area, |item| {
            if let GraphItem::Edge(i) = item {
                indices.push(i)
            }
        });
        indices.sort_unstable();
        indices
    }

    pub fn query_node_indices_at(&self, point: Point) -> Vec<usize> {
        let mut indices = Vec::new();
        self.grid.items.visit_point(point, |_, &item| {
            if let GraphItem::Node(i) = item {
                indices.push(i)
            }
        });
        indices.sort_unstable();
        indices
    }

    /// Update an index of `before` to match `after`. Non-geometric edits
    /// advance the revision and keep the grid and prepared paths shared.
    pub fn update<N, E>(
        &mut self,
        before: &GraphModel<N, E>,
        after: &GraphModel<N, E>,
        revision: u64,
    ) {
        self.revision = revision;
        let same_nodes = before.nodes.len() == after.nodes.len()
            && before
                .nodes
                .iter()
                .zip(&after.nodes)
                .all(|(a, b)| same_node_geometry(a, b));
        let same_edges = before.edges.len() == after.edges.len()
            && before
                .edges
                .iter()
                .zip(&after.edges)
                .all(|(a, b)| same_route(a, b));
        if same_nodes && same_edges {
            return;
        }
        let grid = Arc::make_mut(&mut self.grid);
        let changed = if same_nodes {
            HashSet::new()
        } else {
            grid.update_nodes(before, after)
        };
        if !same_edges || !changed.is_empty() {
            grid.update_edges(before, after, &changed);
        }
    }

    pub(crate) fn upsert_node_bounds<N>(
        &mut self,
        node: &Node<N>,
        index: usize,
        bounds: Option<Rect>,
    ) {
        Arc::make_mut(&mut self.grid).upsert_node_bounds(node, index, bounds);
    }

    pub(crate) fn insert_node_entry(&mut self, id: NodeId, bounds: Rect, index: usize) {
        Arc::make_mut(&mut self.grid).insert_node_entry(id, bounds, index);
    }

    pub(crate) fn insert_edge_entry(&mut self, id: EdgeId, bounds: Rect, index: usize) {
        Arc::make_mut(&mut self.grid).insert_edge_entry(id, bounds, index);
    }
}

fn same_node_geometry<N>(a: &Node<N>, b: &Node<N>) -> bool {
    a.id == b.id
        && a.position == b.position
        && a.size == b.size
        && a.origin == b.origin
        && a.parent_id == b.parent_id
        && a.hidden == b.hidden
        && same_ports(a, b)
}

fn same_ports<N>(a: &Node<N>, b: &Node<N>) -> bool {
    a.handles.len() == b.handles.len()
        && a.handles.iter().zip(&b.handles).all(|(a, b)| {
            a.id == b.id && a.kind == b.kind && a.position == b.position && a.offset == b.offset
        })
}

fn same_route<E>(a: &Edge<E>, b: &Edge<E>) -> bool {
    a.id == b.id
        && a.source == b.source
        && a.target == b.target
        && a.source_handle == b.source_handle
        && a.target_handle == b.target_handle
        && a.kind == b.kind
        && a.path_options == b.path_options
        && a.hidden == b.hidden
}

impl GraphGrid {
    fn node_entry(&self, id: &NodeId) -> Option<(usize, Rect)> {
        let item = *self.nodes.get(id)?;
        let GraphItem::Node(index) = *self.items.get(item)? else {
            return None;
        };
        Some((index, self.items.bounds(item)?))
    }

    fn update_nodes<N, E>(
        &mut self,
        before: &GraphModel<N, E>,
        after: &GraphModel<N, E>,
    ) -> HashSet<NodeId> {
        let mut changed = HashSet::new();
        if before.nodes.len() != after.nodes.len()
            || before
                .nodes
                .iter()
                .zip(&after.nodes)
                .any(|(a, b)| a.id != b.id)
        {
            let ids = after
                .nodes
                .iter()
                .map(|node| &node.id)
                .collect::<HashSet<_>>();
            self.nodes.retain(|id, &mut item| {
                if ids.contains(id) {
                    return true;
                }
                self.items.remove(item);
                changed.insert(id.clone());
                false
            });
        }
        let bounds = absolute_node_bounds(after);
        for (i, node) in after.nodes.iter().enumerate() {
            // A child can move with any ancestor even when its own local
            // rectangle has not changed. Root nodes need no further lookup.
            if node.parent_id.is_none()
                && before
                    .nodes
                    .get(i)
                    .is_some_and(|a| same_node_geometry(a, node))
            {
                continue;
            }
            let old = self.node_entry(&node.id);
            let new = bounds[i].filter(|_| !node.hidden);
            if old.map(|(_, rect)| rect) != new
                || old.is_some_and(|(index, _)| {
                    before
                        .nodes
                        .get(index)
                        .is_none_or(|old| !same_ports(old, node))
                })
            {
                self.upsert_node_bounds(node, i, new);
                changed.insert(node.id.clone());
            } else if let Some((index, _)) = old
                && index != i
            {
                *self.items.get_mut(self.nodes[&node.id]).unwrap() = GraphItem::Node(i);
            }
        }
        changed
    }

    fn update_edges<N, E>(
        &mut self,
        before: &GraphModel<N, E>,
        after: &GraphModel<N, E>,
        changed: &HashSet<NodeId>,
    ) {
        let reordered = before.edges.len() != after.edges.len()
            || before
                .edges
                .iter()
                .zip(&after.edges)
                .any(|(a, b)| a.id != b.id);
        if reordered {
            let ids = after
                .edges
                .iter()
                .map(|edge| &edge.id)
                .collect::<HashSet<_>>();
            self.edges.retain(|id, entry| {
                if ids.contains(id) {
                    return true;
                }
                self.items.remove(entry.item);
                false
            });
        }
        for (i, edge) in after.edges.iter().enumerate() {
            let previous = if reordered {
                self.edges
                    .get(&edge.id)
                    .and_then(|entry| match self.items.get(entry.item)? {
                        GraphItem::Edge(index) => before.edges.get(*index),
                        GraphItem::Node(_) => None,
                    })
            } else {
                before.edges.get(i)
            };
            if previous.is_some_and(|a| same_route(a, edge))
                && !changed.contains(&edge.source)
                && !changed.contains(&edge.target)
            {
                if reordered && let Some(entry) = self.edges.get(&edge.id) {
                    *self.items.get_mut(entry.item).unwrap() = GraphItem::Edge(i);
                }
                continue;
            }
            let bounds = edge_flow_bounds(edge, |id| {
                let (index, bounds) = self.node_entry(id)?;
                Some((after.nodes.get(index)?, bounds))
            });
            if let Some(bounds) = bounds {
                self.insert_edge_entry(edge.id.clone(), bounds, i);
            } else if let Some(entry) = self.edges.remove(&edge.id) {
                self.items.remove(entry.item);
            }
        }
    }

    fn upsert_node_bounds<N>(&mut self, node: &Node<N>, index: usize, bounds: Option<Rect>) {
        if let Some(bounds) = bounds.filter(|_| !node.hidden) {
            self.insert_node_entry(node.id.clone(), bounds, index);
        } else if let Some(item) = self.nodes.remove(&node.id) {
            self.items.remove(item);
        }
    }

    fn insert_node_entry(&mut self, id: NodeId, bounds: Rect, index: usize) {
        let value = GraphItem::Node(index);
        match self.nodes.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(self.items.insert(bounds, value));
            }
            Entry::Occupied(entry) => {
                let item = *entry.get();
                self.items.set_bounds(item, bounds);
                *self.items.get_mut(item).unwrap() = value;
            }
        }
    }

    fn insert_edge_entry(&mut self, id: EdgeId, bounds: Rect, index: usize) {
        let value = GraphItem::Edge(index);
        match self.edges.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(EdgeEntry {
                    item: self.items.insert(bounds, value),
                    outline: OnceLock::new(),
                });
            }
            Entry::Occupied(mut entry) => {
                let edge = entry.get_mut();
                self.items.set_bounds(edge.item, bounds);
                *self.items.get_mut(edge.item).unwrap() = value;
                edge.outline.take();
            }
        }
    }
}

impl GraphSpatialIndexBuilder {
    fn new<N, E>(graph: &GraphModel<N, E>, revision: u64) -> Self {
        let absolute_bounds = absolute_node_bounds(graph);
        let nodes_by_id = if graph.edges.is_empty() {
            HashMap::new()
        } else {
            graph
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(index, node)| {
                    absolute_bounds[index].map(|bounds| (&node.id, (node, bounds)))
                })
                .collect::<HashMap<_, _>>()
        };
        let nodes = graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.hidden)
            .filter_map(|(index, node)| {
                absolute_bounds[index].map(|bounds| PendingSpatialEntry {
                    id: node.id.clone(),
                    bounds,
                    index,
                })
            })
            .collect::<Vec<_>>();
        let edges = graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| !edge.hidden)
            .filter_map(|(index, edge)| {
                edge_flow_bounds(edge, |id| nodes_by_id.get(id).copied()).map(|bounds| {
                    PendingSpatialEntry {
                        id: edge.id.clone(),
                        bounds,
                        index,
                    }
                })
            })
            .collect::<Vec<_>>();
        let total = nodes.len() + edges.len();
        let mut index = GraphSpatialIndex::empty(revision);
        let grid = Arc::make_mut(&mut index.grid);
        grid.items.reserve(total);
        grid.nodes.reserve(nodes.len());
        grid.edges.reserve(edges.len());
        Self {
            index,
            nodes: nodes.into_iter(),
            edges: edges.into_iter(),
            completed: 0,
            total,
        }
    }

    pub const fn progress(&self) -> GraphSpatialIndexBuildProgress {
        GraphSpatialIndexBuildProgress {
            completed: self.completed,
            total: self.total,
        }
    }

    pub const fn index(&self) -> &GraphSpatialIndex {
        &self.index
    }

    /// Insert at most `max_items` nodes or edges and return current progress.
    pub fn advance(&mut self, max_items: usize) -> GraphSpatialIndexBuildProgress {
        if max_items == 0 || self.completed == self.total {
            return self.progress();
        }
        let grid = Arc::make_mut(&mut self.index.grid);
        let mut remaining = max_items;
        while remaining > 0 {
            if let Some(entry) = self.nodes.next() {
                grid.insert_node_entry(entry.id, entry.bounds, entry.index);
            } else if let Some(entry) = self.edges.next() {
                grid.insert_edge_entry(entry.id, entry.bounds, entry.index);
            } else {
                break;
            }
            self.completed += 1;
            remaining -= 1;
        }
        self.progress()
    }

    pub fn finish(mut self) -> GraphSpatialIndex {
        while !self.progress().is_complete() {
            self.advance(usize::MAX);
        }
        self.index
    }
}

fn absolute_node_bounds<N, E>(graph: &GraphModel<N, E>) -> Vec<Option<Rect>> {
    if graph.nodes.iter().all(|node| node.parent_id.is_none()) {
        return graph.nodes.iter().map(|node| Some(node.bounds())).collect();
    }
    let node_indices = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (&node.id, index))
        .collect::<HashMap<_, _>>();
    let mut resolved: Vec<Option<Rect>> = vec![None; graph.nodes.len()];
    let mut visited = vec![false; graph.nodes.len()];
    let mut chain = Vec::new();
    for start in 0..graph.nodes.len() {
        if visited[start] {
            continue;
        }
        chain.clear();
        let mut current = start;
        let base = loop {
            if visited[current] {
                // An unresolved visited node belongs to a cycle or a
                // previously visited chain with a missing parent.
                break resolved[current].map(|rect| rect.origin);
            }
            visited[current] = true;
            chain.push(current);
            let Some(parent) = &graph.nodes[current].parent_id else {
                break Some(Point::ZERO);
            };
            let Some(&index) = node_indices.get(parent) else {
                break None;
            };
            current = index;
        };
        let Some(mut origin) = base else { continue };
        for &index in chain.iter().rev() {
            let local = graph.nodes[index].bounds().origin;
            origin = Point::new(origin.x + local.x, origin.y + local.y);
            resolved[index] = Some(Rect::from_origin_size(origin, graph.nodes[index].size));
        }
    }
    resolved
}

fn edge_flow_bounds<'a, N: 'a, E>(
    edge: &Edge<E>,
    get: impl Fn(&NodeId) -> Option<(&'a Node<N>, Rect)>,
) -> Option<Rect> {
    if edge.hidden {
        return None;
    }
    let (source_node, source_bounds) = get(&edge.source)?;
    let (target_node, target_bounds) = get(&edge.target)?;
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
    let mut bounds =
        Rect::new(source.x, source.y, 0.01, 0.01).union(Rect::new(target.x, target.y, 0.01, 0.01));
    if matches!(edge.kind, EdgeKind::Step | EdgeKind::SmoothStep)
        && (dot(target - source, side_direction(source_side)) < 0.0
            || dot(source - target, side_direction(target_side)) < 0.0)
    {
        let clearance = edge
            .path_options
            .step_offset
            .max(edge.path_options.border_radius + 8.0)
            .max(20.0);
        bounds = source_bounds
            .union(target_bounds)
            .inflate(clearance + 12.0, clearance + 12.0);
    } else if matches!(edge.kind, EdgeKind::Step | EdgeKind::SmoothStep) {
        // The offset can push the middle turn past either endpoint.
        let offset = edge.path_options.step_offset.max(0.) * 0.25;
        bounds = bounds.inflate(offset, offset);
    } else if matches!(edge.kind, EdgeKind::Bezier | EdgeKind::SimpleBezier) {
        let (control_1, control_2) = crate::geometry::bezier_control_points(
            source,
            source_side,
            target,
            target_side,
            edge.kind,
            edge.path_options,
        );
        bounds = bounds
            .union(Rect::new(control_1.x, control_1.y, 0.01, 0.01))
            .union(Rect::new(control_2.x, control_2.y, 0.01, 0.01));
    }
    Some(bounds.inflate(12.0, 12.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edge, Node};
    use sui_core::Size;

    #[test]
    fn incremental_update_moves_only_changed_node_and_incident_edge() {
        let before = GraphModel::new(
            vec![
                Node::new("a", Point::new(0.0, 0.0), ()),
                Node::new("b", Point::new(600.0, 0.0), ()),
            ],
            vec![Edge::new("a-b", "a", "b", ())],
        )
        .unwrap();
        let mut after = before.clone();
        after.node_mut(&NodeId::from("a")).unwrap().position = Point::new(900.0, 500.0);
        let mut index = GraphSpatialIndex::new(&before, 1);

        index.update(&before, &after, 2);

        assert_eq!(index.revision(), 2);
        assert!(
            index
                .query_node_indices(Rect::new(850.0, 450.0, 300.0, 200.0))
                .contains(&0)
        );
        assert!(
            !index
                .query_node_indices(Rect::new(-20.0, -20.0, 300.0, 200.0))
                .contains(&0)
        );
        assert!(
            index
                .query_edge_indices(Rect::new(500.0, -100.0, 600.0, 700.0))
                .contains(&0)
        );
    }

    #[test]
    fn non_geometric_edits_advance_the_revision_without_copying_the_grid() {
        let before = GraphModel::new(
            vec![
                Node::new("a", Point::ZERO, 1),
                Node::new("b", Point::new(300., 40.), 2),
            ],
            vec![Edge::new("ab", "a", "b", 3)],
        )
        .unwrap();
        let mut after = before.clone();
        after.nodes[0].data = 10;
        after.nodes[0].handles[0].label = Some("renamed".to_string());
        after.nodes[1].selected = true;
        after.edges[0].selected = true;
        after.edges[0].data = 11;
        let original = GraphSpatialIndex::new(&before, 1);
        let mut edited = original.clone();
        edited.update(&before, &after, 2);
        assert_eq!(edited.revision(), 2);
        assert!(Arc::ptr_eq(&original.grid, &edited.grid));
        let mut moved = after.clone();
        moved.nodes[0].position.x = 130.;
        edited.update(&after, &moved, 3);
        assert!(!Arc::ptr_eq(&original.grid, &edited.grid));
        assert_eq!(original.node_bounds(&"a".into()).unwrap().x(), 0.);
        assert_eq!(edited.node_bounds(&"a".into()).unwrap().x(), 130.);
    }

    #[test]
    fn joint_queries_stay_in_model_order_across_reorder_hide_and_reinsert() {
        let mut graph = GraphModel::new(
            vec![
                Node::new("a", Point::new(-512., 0.), ()),
                Node::new("b", Point::new(128., 0.), ()),
                Node::new("c", Point::new(800., 0.), ()),
            ],
            vec![Edge::new("ab", "a", "b", ()), Edge::new("bc", "b", "c", ())],
        )
        .unwrap();
        let mut grid = GraphSpatialIndex::new(&graph, 0);
        for revision in 1..=5 {
            let mut next = graph.clone();
            match revision {
                1 => {
                    next.nodes.reverse();
                    next.edges.reverse();
                }
                2 => next.nodes[1].hidden = true,
                3 => {
                    next.nodes[1].hidden = false;
                    next.edges[1].hidden = true;
                }
                4 => {
                    next.edges.remove(0);
                    next.edges[0].hidden = false;
                }
                _ => next.edges.push(Edge::new("bc", "b", "c", ())),
            }
            grid.update(&graph, &next, revision);
            let expected = GraphSpatialIndex::new(&next, revision);
            for area in [
                Rect::new(-600., -100., 2000., 300.),
                Rect::new(-600., 0., 200., 100.),
                Rect::new(640., 0., 340., 100.),
            ] {
                let (nodes, edges) = grid.query_indices(area);
                assert_eq!(nodes, expected.query_node_indices(area));
                assert_eq!(edges, expected.query_edge_indices(area));
                assert_eq!(
                    grid.query_node_indices_at(area.origin),
                    expected.query_node_indices_at(area.origin)
                );
            }
            graph = next;
        }
    }

    #[test]
    fn backward_step_edge_bounds_include_the_outside_detour() {
        let graph = GraphModel::new(
            vec![
                Node::new("source", Point::new(220.0, 20.0), ()).size(Size::new(100.0, 80.0)),
                Node::new("target", Point::new(20.0, 180.0), ()).size(Size::new(100.0, 80.0)),
            ],
            vec![Edge::new("backward", "source", "target", ()).kind(EdgeKind::SmoothStep)],
        )
        .unwrap();
        let index = GraphSpatialIndex::new(&graph, 1);

        assert!(
            index
                .query_edge_indices(Rect::new(140.0, -20.0, 40.0, 24.0))
                .contains(&0),
            "the spatial index must include the detour above the two nodes"
        );
    }

    #[test]
    fn budgeted_builder_exposes_monotonic_partial_progress() {
        let graph = GraphModel::new(
            vec![
                Node::new("a", Point::new(0.0, 0.0), ()),
                Node::new("b", Point::new(600.0, 0.0), ()),
            ],
            vec![Edge::new("a-b", "a", "b", ())],
        )
        .unwrap();
        let mut builder = GraphSpatialIndex::builder(&graph, 7);

        assert_eq!(
            builder.progress(),
            GraphSpatialIndexBuildProgress {
                completed: 0,
                total: 3,
            }
        );
        assert_eq!(builder.advance(1).completed, 1);
        assert_eq!(
            builder
                .index()
                .query_node_indices(Rect::new(-20.0, -20.0, 300.0, 200.0)),
            vec![0]
        );
        assert!(!builder.progress().is_complete());

        let index = builder.finish();
        assert_eq!(index.revision(), 7);
        assert_eq!(
            index.query_node_indices(Rect::new(-20.0, -20.0, 900.0, 200.0)),
            vec![0, 1]
        );
        assert_eq!(
            index.query_edge_indices(Rect::new(-20.0, -20.0, 900.0, 200.0)),
            vec![0]
        );
    }
}
