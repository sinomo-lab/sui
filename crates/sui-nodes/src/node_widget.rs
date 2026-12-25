use std::{cell::RefCell, collections::HashMap, fmt, rc::Rc};

use sui_core::{Rect, Size};
use sui_layout::Constraints;
use sui_reactive::Signal;
use sui_runtime::{
    ArrangeCtx, HitRegion, MeasureCtx, PaintCtx, SemanticsCtx, SingleChild, Widget, WidgetPod,
    WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_widgets::CanvasZoomBehavior;

use crate::{Node, NodeId};

/// Observable model supplied to a retained custom node widget.
pub type NodeSignal<N> = Signal<Node<N>>;

type NodeWidgetFactory<N> = dyn FnMut(&NodeId, NodeSignal<N>) -> Box<dyn Widget> + 'static;
type NodeRegionFn<N> = dyn Fn(&Node<N>, Rect) -> HitRegion;

/// Registry of retained widget factories keyed by [`Node::kind`].
pub struct NodeWidgetRegistry<N> {
    factories: HashMap<String, Box<NodeWidgetFactory<N>>>,
    zoom_behaviors: HashMap<String, CanvasZoomBehavior>,
    hit_regions: HashMap<String, Box<NodeRegionFn<N>>>,
}

impl<N> NodeWidgetRegistry<N> {
    pub fn new() -> Self {
        Self {
            factories: HashMap::new(),
            zoom_behaviors: HashMap::new(),
            hit_regions: HashMap::new(),
        }
    }

    pub fn register<F, W>(&mut self, kind: impl Into<String>, mut factory: F) -> bool
    where
        F: FnMut(&NodeId, NodeSignal<N>) -> W + 'static,
        W: Widget + 'static,
    {
        self.factories
            .insert(
                kind.into(),
                Box::new(move |id, node| Box::new(factory(id, node))),
            )
            .is_none()
    }

    pub fn with<F, W>(mut self, kind: impl Into<String>, factory: F) -> Self
    where
        F: FnMut(&NodeId, NodeSignal<N>) -> W + 'static,
        W: Widget + 'static,
    {
        self.register(kind, factory);
        self
    }

    pub fn contains(&self, kind: &str) -> bool {
        self.factories.contains_key(kind)
    }

    pub fn remove(&mut self, kind: &str) -> bool {
        self.zoom_behaviors.remove(kind);
        self.hit_regions.remove(kind);
        self.factories.remove(kind).is_some()
    }

    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.factories.keys().map(String::as_str)
    }

    pub fn set_zoom_behavior(
        &mut self,
        kind: impl Into<String>,
        behavior: CanvasZoomBehavior,
    ) -> Option<CanvasZoomBehavior> {
        self.zoom_behaviors.insert(kind.into(), behavior)
    }

    pub fn with_zoom_behavior(
        mut self,
        kind: impl Into<String>,
        behavior: CanvasZoomBehavior,
    ) -> Self {
        self.set_zoom_behavior(kind, behavior);
        self
    }

    pub(crate) fn zoom_behavior(&self, kind: &str) -> CanvasZoomBehavior {
        self.zoom_behaviors.get(kind).cloned().unwrap_or_default()
    }

    /// Define a node body's input shape, in the same flow coordinates as
    /// its absolute bounds. This also masks controls inside retained nodes.
    /// Connection and resize grips remain independent targets.
    pub fn set_hit_region(
        &mut self,
        kind: impl Into<String>,
        region: impl Fn(&Node<N>, Rect) -> HitRegion + 'static,
    ) {
        self.hit_regions.insert(kind.into(), Box::new(region));
    }

    /// Builder form of [`Self::set_hit_region`].
    pub fn with_hit_region(
        mut self,
        kind: impl Into<String>,
        region: impl Fn(&Node<N>, Rect) -> HitRegion + 'static,
    ) -> Self {
        self.set_hit_region(kind, region);
        self
    }

    pub(crate) fn has_overrides(&self) -> bool {
        !self.zoom_behaviors.is_empty() || !self.hit_regions.is_empty()
    }

    pub(crate) fn hit_region(&self, node: &Node<N>, bounds: Rect) -> Option<HitRegion> {
        self.hit_regions
            .get(&node.kind)
            .map(|resolve| resolve(node, bounds))
    }

    fn build(&mut self, node: &Node<N>, signal: NodeSignal<N>) -> Option<WidgetPod> {
        self.factories
            .get_mut(&node.kind)
            .map(|factory| WidgetPod::new_boxed(factory(&node.id, signal)))
    }
}

impl<N> Default for NodeWidgetRegistry<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<N> fmt::Debug for NodeWidgetRegistry<N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut kinds = self
            .factories
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        kinds.sort_unstable();
        formatter
            .debug_struct("NodeWidgetRegistry")
            .field("kinds", &kinds)
            .field("zoom_behaviors", &self.zoom_behaviors)
            .field("hit_regions", &self.hit_regions.keys())
            .finish()
    }
}

pub(crate) struct RetainedNodeWidget<N> {
    pub id: NodeId,
    kind: String,
    pub signal: NodeSignal<N>,
    pub pod: WidgetPod,
    pub mask: Option<Rc<RefCell<Option<HitRegion>>>>,
}

// Only explicitly masked node kinds need an extra boundary. Both picking
// paths use the region computed by the graph during arrangement.
struct NodeMask {
    child: SingleChild,
    region: Rc<RefCell<Option<HitRegion>>>,
}

impl Widget for NodeMask {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }
    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }
    fn hit_test_self(&self) -> bool {
        false
    }
    fn child_hit_test_region(&self, _: Rect) -> Option<HitRegion> {
        self.region.borrow().clone()
    }
    fn paint(&self, ctx: &mut PaintCtx) {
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

pub(crate) struct RetainedNodeWidgets<N> {
    entries: Vec<RetainedNodeWidget<N>>,
    indices: HashMap<NodeId, usize>,
    paint_order: Vec<usize>,
}

impl<N> Default for RetainedNodeWidgets<N> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            indices: HashMap::new(),
            paint_order: Vec::new(),
        }
    }
}

impl<N> RetainedNodeWidgets<N>
where
    N: Clone + PartialEq + 'static,
{
    pub fn reconcile(&mut self, nodes: &[Node<N>], registry: &mut NodeWidgetRegistry<N>) -> bool {
        let previous_ids = self
            .entries
            .iter()
            .map(|entry| (entry.id.clone(), entry.pod.id()))
            .collect::<Vec<_>>();
        let mut previous = std::mem::take(&mut self.entries)
            .into_iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect::<HashMap<_, _>>();
        let mut next = Vec::new();

        for node in nodes {
            if !registry.contains(&node.kind) {
                continue;
            }
            if let Some(entry) = previous.remove(&node.id)
                && entry.kind == node.kind
            {
                entry.signal.set(node.clone());
                next.push(entry);
                continue;
            }

            let signal = Signal::named(format!("Node {}", node.id), node.clone());
            if let Some(mut pod) = registry.build(node, signal.clone()) {
                let mask = registry
                    .hit_regions
                    .contains_key(&node.kind)
                    .then(|| Rc::new(RefCell::new(None)));
                if let Some(region) = &mask {
                    pod = WidgetPod::new(NodeMask {
                        child: SingleChild::from_pod(pod),
                        region: region.clone(),
                    });
                }
                // Offscreen nodes can exist for many frames before their
                // first arrangement, including widgets with padded targets.
                pod.set_inert(true);
                next.push(RetainedNodeWidget {
                    id: node.id.clone(),
                    kind: node.kind.clone(),
                    signal,
                    pod,
                    mask,
                });
            }
        }

        self.entries = next;
        self.indices.clear();
        self.indices.extend(
            self.entries
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.id.clone(), index)),
        );
        let next_ids = self
            .entries
            .iter()
            .map(|entry| (entry.id.clone(), entry.pod.id()))
            .collect::<Vec<_>>();
        previous_ids != next_ids
    }
}

impl<N> RetainedNodeWidgets<N> {
    /// Input traversal must use the same order as painting. Sort the
    /// indices, keeping the pods, their identities and their state intact.
    pub fn order_by<K: Ord>(&mut self, key: impl Fn(&NodeId) -> K) {
        self.paint_order.clear();
        self.paint_order.extend(0..self.entries.len());
        self.paint_order
            .sort_by_cached_key(|&i| key(&self.entries[i].id));
    }

    pub fn get(&self, id: &NodeId) -> Option<&RetainedNodeWidget<N>> {
        self.indices
            .get(id)
            .and_then(|index| self.entries.get(*index))
    }

    pub fn get_mut(&mut self, id: &NodeId) -> Option<&mut RetainedNodeWidget<N>> {
        let index = self.indices.get(id).copied()?;
        self.entries.get_mut(index)
    }

    pub fn contains(&self, id: &NodeId) -> bool {
        self.get(id).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn paint_node(&self, ctx: &mut PaintCtx, id: &NodeId) {
        if let Some(entry) = self.get(id) {
            entry.pod.paint(ctx);
        }
    }

    pub fn semantics_node(&self, ctx: &mut SemanticsCtx, id: &NodeId) {
        if let Some(entry) = self.get(id) {
            entry.pod.semantics(ctx);
        }
    }

    pub fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for &index in &self.paint_order {
            visitor.visit(&self.entries[index].pod);
        }
    }

    pub fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for &index in &self.paint_order {
            visitor.visit(&mut self.entries[index].pod);
        }
    }
}
