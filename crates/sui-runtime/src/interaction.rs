//! Input geometry lives on the UI thread. It never enters a scene or GPU cache.
use std::{fmt, rc::Rc};

use rustc_hash::FxHashMap;
use sui_core::{Point, Rect, Transform, WidgetId};

use crate::{WidgetGraph, WidgetNodeSnapshot, WidgetPod};

/// A widget's input shape in the same logical space as its arranged bounds.
///
/// The rectangle is tested before the predicate. Store expensive shapes on the
/// widget and clone them from a region hook. Predicates should be pure.
#[derive(Clone)]
pub struct HitRegion {
    bounds: Rect,
    shape: Shape,
}

#[derive(Clone)]
enum Shape {
    Rect,
    Rounded(f32),
    Ellipse,
    Custom(Rc<dyn Fn(Point) -> bool>),
}

impl HitRegion {
    pub fn rect(bounds: Rect) -> Self {
        Self {
            bounds,
            shape: Shape::Rect,
        }
    }

    pub fn rounded_rect(bounds: Rect, radius: f32) -> Self {
        Self {
            bounds,
            shape: Shape::Rounded(
                radius
                    .max(0.)
                    .min(bounds.width().min(bounds.height()) * 0.5),
            ),
        }
    }

    pub fn ellipse(bounds: Rect) -> Self {
        Self {
            bounds,
            shape: Shape::Ellipse,
        }
    }

    pub fn circle(center: Point, radius: f32) -> Self {
        Self::ellipse(Rect::new(
            center.x - radius,
            center.y - radius,
            2. * radius,
            2. * radius,
        ))
    }

    /// A hit predicate bounded by `bounds`. A miss lets the runtime try the
    /// next target in paint order, before any events are delivered.
    pub fn custom(bounds: Rect, test: impl Fn(Point) -> bool + 'static) -> Self {
        Self {
            bounds,
            shape: Shape::Custom(Rc::new(test)),
        }
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn contains(&self, point: Point) -> bool {
        let r = self.bounds;
        if r.is_empty() || !r.contains(point) {
            return false;
        }
        let x = point.x - r.x();
        let y = point.y - r.y();
        match &self.shape {
            Shape::Rect => true,
            Shape::Rounded(radius) => {
                let dx = (radius - x.min(r.width() - x)).max(0.);
                let dy = (radius - y.min(r.height() - y)).max(0.);
                dx * dx + dy * dy <= radius * radius
            }
            Shape::Ellipse => {
                let dx = 2. * x / r.width() - 1.;
                let dy = 2. * y / r.height() - 1.;
                dx * dx + dy * dy <= 1.
            }
            Shape::Custom(test) => test(point),
        }
    }
}

type PointFn = dyn Fn(Rect, Point) -> Point;
type BoundsFn = dyn Fn(Rect, Rect) -> Rect;

/// CPU geometry for a visual effect that already moves pixels.
///
/// `to_input` maps a displayed point to the source sampled there. The reverse
/// direction positions accessibility bounds, drag origins and IME carets.
/// Points and bounds use the child's arranged coordinate space. Supply finite
/// values even outside the bounds for captured drags. Cloning shares the
/// functions. Replacing a map requires arrangement, not measurement.
#[derive(Clone)]
pub struct CoordinateMap(Rc<Mapping>);

enum Mapping {
    Affine {
        forward: Transform,
        inverse: Option<Transform>,
    },
    Custom {
        input: Box<PointFn>,
        output: Box<PointFn>,
        bounds: Option<Box<BoundsFn>>,
    },
}

impl fmt::Debug for CoordinateMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoordinateMap").finish_non_exhaustive()
    }
}

impl From<Transform> for CoordinateMap {
    fn from(forward: Transform) -> Self {
        Self(Rc::new(Mapping::Affine {
            forward,
            inverse: forward.inverse(),
        }))
    }
}

impl CoordinateMap {
    pub fn new(
        to_input: impl Fn(Rect, Point) -> Point + 'static,
        to_output: impl Fn(Rect, Point) -> Point + 'static,
    ) -> Self {
        Self(Rc::new(Mapping::Custom {
            input: Box::new(to_input),
            output: Box::new(to_output),
            bounds: None,
        }))
    }

    /// As `new`, in normalized texture coordinates. The top left is (0, 0)
    /// and the bottom right is (1, 1). Coordinates are not clamped.
    pub fn from_uv(
        to_input: impl Fn(Point) -> Point + 'static,
        to_output: impl Fn(Point) -> Point + 'static,
    ) -> Self {
        fn apply(r: Rect, p: Point, map: &dyn Fn(Point) -> Point) -> Point {
            if r.is_empty() {
                return p;
            }
            let uv = map(Point::new(
                (p.x - r.x()) / r.width(),
                (p.y - r.y()) / r.height(),
            ));
            Point::new(r.x() + uv.x * r.width(), r.y() + uv.y * r.height())
        }
        Self::new(
            move |r, p| apply(r, p, &to_input),
            move |r, p| apply(r, p, &to_output),
        )
    }

    /// Override the default nine-point estimate for projected rectangles.
    /// The function receives the map's bounds and a source rectangle in
    /// logical coordinates. Return an enclosing rectangle in display space.
    pub fn with_output_bounds(self, bounds: impl Fn(Rect, Rect) -> Rect + 'static) -> Self {
        let back = self.clone();
        Self(Rc::new(Mapping::Custom {
            input: Box::new(move |r, p| back.to_input(r, p)),
            output: Box::new(move |r, p| self.to_output(r, p)),
            bounds: Some(Box::new(bounds)),
        }))
    }

    pub fn to_input(&self, bounds: Rect, point: Point) -> Point {
        match self.0.as_ref() {
            Mapping::Affine { inverse, .. } => {
                inverse.map_or(Point::new(f32::NAN, f32::NAN), |t| t.transform_point(point))
            }
            Mapping::Custom { input, .. } => input(bounds, point),
        }
    }

    pub fn to_output(&self, bounds: Rect, point: Point) -> Point {
        match self.0.as_ref() {
            Mapping::Affine { forward, .. } => forward.transform_point(point),
            Mapping::Custom { output, .. } => output(bounds, point),
        }
    }

    pub fn output_bounds(&self, bounds: Rect, rect: Rect) -> Rect {
        match self.0.as_ref() {
            Mapping::Affine { forward, .. } => forward.transform_rect_bbox(rect),
            Mapping::Custom {
                bounds: Some(project),
                ..
            } => project(bounds, rect),
            Mapping::Custom { output, .. } => {
                let mut min = Point::new(f32::INFINITY, f32::INFINITY);
                let mut max = Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
                for x in [rect.x(), rect.x() + rect.width() * 0.5, rect.max_x()] {
                    for y in [rect.y(), rect.y() + rect.height() * 0.5, rect.max_y()] {
                        let p = output(bounds, Point::new(x, y));
                        if valid(p).is_none() {
                            return Rect::ZERO;
                        }
                        min.x = min.x.min(p.x);
                        min.y = min.y.min(p.y);
                        max.x = max.x.max(p.x);
                        max.y = max.y.max(p.y);
                    }
                }
                Rect::from_points(min, max)
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Interaction {
    regions: FxHashMap<WidgetId, Regions>,
    maps: FxHashMap<WidgetId, CoordinateMap>,
    layers: FxHashMap<WidgetId, Transform>,
    // A whole subtree shares one path. Only a map or a moving layer adds
    // a step. Ordinary windows allocate none of these collections.
    steps: Vec<Step>,
    paths: FxHashMap<WidgetId, usize>,
}

struct Regions {
    own: Option<HitRegion>,
    children: Option<HitRegion>,
}

struct Step {
    parent: Option<usize>,
    kind: StepKind,
}

enum StepKind {
    Affine {
        forward: Transform,
        inverse: Option<Transform>,
    },
    // The normal arrangement transform has already been applied by paint
    // and semantics. Undo it around a warp in the widget's own coordinates.
    Warp {
        map: CoordinateMap,
        bounds: Rect,
        space: Transform,
        inverse: Option<Transform>,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct Projection<'a> {
    steps: &'a [Step],
    head: Option<usize>,
}

fn valid(p: Point) -> Option<Point> {
    (p.x.is_finite() && p.y.is_finite()).then_some(p)
}

fn valid_rect(r: Rect) -> bool {
    r.x().is_finite() && r.y().is_finite() && r.max_x().is_finite() && r.max_y().is_finite()
}

impl Projection<'_> {
    pub fn is_identity(self) -> bool {
        self.head.is_none()
    }

    fn outer(self, step: &Step) -> Self {
        Self {
            head: step.parent,
            ..self
        }
    }

    fn affine(self) -> Option<Transform> {
        let step = &self.steps[self.head?];
        if step.parent.is_none()
            && let StepKind::Affine { forward, .. } = step.kind
        {
            Some(forward)
        } else {
            None
        }
    }

    pub fn input(self, point: Point) -> Option<Point> {
        self.input_from(point.into())
    }

    fn input_from(self, point: HitPoint) -> Option<Point> {
        if self.head == point.space {
            return Some(point.source);
        }
        let Some(index) = self.head else {
            // Consecutive affine steps may have been folded across the
            // cached parent. In that case start at the window again.
            return Some(point.window);
        };
        let step = &self.steps[index];
        let p = self.outer(step).input_from(point)?;
        valid(match &step.kind {
            StepKind::Affine { inverse, .. } => inverse.as_ref()?.transform_point(p),
            StepKind::Warp {
                map,
                bounds,
                space,
                inverse,
            } => space.transform_point(map.to_input(*bounds, inverse.as_ref()?.transform_point(p))),
        })
    }

    pub fn output(mut self, mut point: Point) -> Option<Point> {
        while let Some(index) = self.head {
            let step = &self.steps[index];
            point = valid(match &step.kind {
                StepKind::Affine { forward, .. } => forward.transform_point(point),
                StepKind::Warp {
                    map,
                    bounds,
                    space,
                    inverse,
                } => space.transform_point(
                    map.to_output(*bounds, inverse.as_ref()?.transform_point(point)),
                ),
            })?;
            self.head = step.parent;
        }
        Some(point)
    }

    pub fn rect(mut self, mut r: Rect) -> Rect {
        while let Some(index) = self.head {
            let step = &self.steps[index];
            r = match &step.kind {
                StepKind::Affine { forward, .. } => forward.transform_rect_bbox(r),
                StepKind::Warp {
                    map,
                    bounds,
                    space,
                    inverse,
                } => {
                    let Some(inverse) = inverse else {
                        return Rect::ZERO;
                    };
                    space.transform_rect_bbox(
                        map.output_bounds(*bounds, inverse.transform_rect_bbox(r)),
                    )
                }
            };
            if !valid_rect(r) {
                return Rect::ZERO;
            }
            self.head = step.parent;
        }
        r
    }
}

impl Interaction {
    pub fn clear(&mut self) {
        self.retire();
        self.layers.clear();
    }

    /// Release callbacks owned by the outgoing graph. Keep just the layer
    /// transforms for comparison until the next layout takes this storage.
    pub fn retire(&mut self) {
        self.regions.clear();
        self.maps.clear();
        self.steps.clear();
        self.paths.clear();
    }

    pub fn layers_changed(&self, previous: &Self) -> bool {
        self.layers != previous.layers
    }

    #[inline]
    pub fn collect(&mut self, pod: &WidgetPod, bounds: Rect, layer: bool, frame_time: f64) -> bool {
        let id = pod.id();
        let hit_self = pod.input_policy(bounds, &mut |own, children| {
            self.regions.insert(id, Regions { own, children });
        });
        if let Some(map) = pod.coordinate_map()
            && !matches!(map.0.as_ref(), Mapping::Affine { forward, .. } if forward.is_identity())
        {
            self.maps.insert(id, map.clone());
        }
        if layer {
            let properties = pod.current_layer_properties(frame_time);
            if properties.is_scaled() || properties.translation != sui_core::Vector::ZERO {
                self.layers.insert(id, properties.transform(bounds));
            }
        }
        hit_self
    }

    pub fn projection(&self, id: WidgetId) -> Projection<'_> {
        let head = if self.paths.is_empty() {
            None
        } else {
            self.paths.get(&id).copied()
        };
        Projection {
            steps: &self.steps,
            head,
        }
    }

    pub fn has_projections(&self) -> bool {
        !self.paths.is_empty()
    }

    // Consecutive layer transforms can be evaluated in one operation.
    fn push_affine(&mut self, mut parent: Option<usize>, mut forward: Transform) -> usize {
        if let Some(index) = parent
            && let StepKind::Affine { forward: outer, .. } = self.steps[index].kind
        {
            forward = forward.then(outer);
            parent = self.steps[index].parent;
        }
        let index = self.steps.len();
        self.steps.push(Step {
            parent,
            kind: StepKind::Affine {
                forward,
                inverse: forward.inverse(),
            },
        });
        index
    }

    // Nodes are collected in preorder. The arranged affine space remains
    // untouched: the renderer still needs it to construct the source scene.
    pub fn project(&mut self, nodes: &mut [WidgetNodeSnapshot]) {
        if self.paths.is_empty()
            && self.layers.is_empty()
            && self.maps.is_empty()
            && self.regions.is_empty()
        {
            return;
        }
        self.steps.clear();
        self.paths.clear();
        for node in nodes {
            let mut head = node.parent.and_then(|id| self.paths.get(&id).copied());
            if let Some(map) = self.maps.get(&node.id) {
                let space = node.presentation_transform;
                let inverse = node.inverse_presentation_transform;
                if let Mapping::Affine { forward, .. } = map.0.as_ref()
                    && let Some(inv) = inverse
                {
                    head = Some(self.push_affine(head, inv.then(*forward).then(space)));
                } else {
                    self.steps.push(Step {
                        parent: head,
                        kind: StepKind::Warp {
                            map: map.clone(),
                            bounds: node.local_bounds,
                            space,
                            inverse,
                        },
                    });
                    head = Some(self.steps.len() - 1);
                }
            }
            if let Some(&layer) = self.layers.get(&node.id)
                && let Some(inv) = node.inverse_presentation_transform
            {
                head =
                    Some(self.push_affine(head, inv.then(layer).then(node.presentation_transform)));
            }
            if let Some(head) = head {
                self.paths.insert(node.id, head);
            }
            let mut bounds = node.geometry.layout_bounds;
            if let Some(r) = self.regions.get(&node.id) {
                // Keep a conservative rectangle for the whole node. An
                // expanded target must also pass its parent's child clip.
                if let Some(own) = &r.own {
                    bounds = node
                        .presentation_transform
                        .transform_rect_bbox(own.bounds());
                }
                if !node.children.is_empty() {
                    bounds = bounds.union(r.children.as_ref().map_or(
                        node.geometry.layout_bounds,
                        |shape| {
                            node.presentation_transform
                                .transform_rect_bbox(shape.bounds())
                        },
                    ));
                }
            }
            // Keep the broad phase in source space. Each hit maps the
            // pointer once per distinct space, regardless of sibling count.
            node.geometry.input_bounds = bounds;
        }
    }

    pub fn sync_layers(
        &mut self,
        nodes: &mut [WidgetNodeSnapshot],
        layers: &std::collections::HashMap<WidgetId, sui_scene::SceneLayerDescriptor>,
    ) -> bool {
        let mut count = 0;
        let mut changed = false;
        for (id, descriptor) in layers {
            let props = descriptor.properties;
            if !props.is_scaled() && props.translation == sui_core::Vector::ZERO {
                continue;
            }
            count += 1;
            let transform = props.transform(descriptor.bounds);
            if self.layers.get(id) != Some(&transform) {
                self.layers.insert(*id, transform);
                changed = true;
            }
        }
        if count != self.layers.len() {
            self.layers.retain(|id, _| {
                layers.get(id).is_some_and(|l| {
                    l.properties.is_scaled() || l.properties.translation != sui_core::Vector::ZERO
                })
            });
            changed = true;
        }
        if changed {
            self.project(nodes);
        }
        changed
    }

    pub fn snapshot(&self, node: &mut WidgetNodeSnapshot) {
        let projection = self.projection(node.id);
        if projection.is_identity() {
            return;
        }
        node.geometry.input_bounds = projection.rect(node.geometry.input_bounds);
        node.geometry.paint_bounds = projection.rect(node.geometry.paint_bounds);
        if let Some(t) = projection.affine() {
            node.presentation_transform = node.presentation_transform.then(t);
            node.inverse_presentation_transform = node.presentation_transform.inverse();
        } else {
            // A matrix cannot represent this mapping. Point queries go
            // through Runtime::window_to_widget instead.
            node.inverse_presentation_transform = None;
        }
    }

    pub fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    pub fn self_region(&self, id: WidgetId) -> Option<&HitRegion> {
        self.regions.get(&id)?.own.as_ref()
    }

    pub fn child_region(&self, id: WidgetId) -> Option<&HitRegion> {
        self.regions.get(&id)?.children.as_ref()
    }

    #[inline]
    pub fn enter(&self, widget: WidgetId, point: HitPoint) -> Option<HitPoint> {
        if self.paths.is_empty() {
            return Some(point);
        }
        let path = self.projection(widget);
        if point.space == path.head {
            return Some(point);
        }
        Some(HitPoint {
            window: point.window,
            space: path.head,
            source: path.input_from(point)?,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HitPoint {
    pub window: Point,
    pub source: Point,
    space: Option<usize>,
}

impl From<Point> for HitPoint {
    fn from(window: Point) -> Self {
        Self {
            window,
            source: window,
            space: None,
        }
    }
}

impl WidgetGraph {
    pub(crate) fn window_to_widget(&self, widget: WidgetId, point: Point) -> Option<Point> {
        let inverse = self.node(widget)?.inverse_presentation_transform?;
        valid(inverse.transform_point(self.interaction.projection(widget).input(point)?))
    }

    pub(crate) fn widget_to_window(&self, widget: WidgetId, point: Point) -> Option<Point> {
        let p = self
            .node(widget)?
            .presentation_transform
            .transform_point(point);
        self.interaction.projection(widget).output(valid(p)?)
    }
    pub(crate) fn project_semantics(&self, nodes: &mut [sui_core::SemanticsNode]) {
        // Virtual semantic children may be emitted before or after their
        // owner. Only build a parent lookup if one actually needs it.
        let mut parents = None;
        for i in 0..nodes.len() {
            let mut id = nodes[i].id;
            if !self.contains(id)
                && let Some(parent) = nodes[i].parent
            {
                id = parent;
                if !self.contains(id) {
                    let links = parents.get_or_insert_with(|| {
                        nodes
                            .iter()
                            .filter_map(|n| n.parent.map(|p| (n.id, p)))
                            .collect::<FxHashMap<_, _>>()
                    });
                    for _ in 0..links.len() {
                        let Some(next) = links.get(&id) else { break };
                        id = *next;
                        if self.contains(id) {
                            break;
                        }
                    }
                }
            }
            nodes[i].bounds = self.interaction.projection(id).rect(nodes[i].bounds);
        }
    }

    // Floating layers and indexed stack surfaces can be tested directly,
    // bypassing the ordinary descent. Respect explicit ancestor masks.
    pub(crate) fn permits_descendant(&self, id: WidgetId, point: Point) -> bool {
        if !self.interaction.has_regions() {
            return true;
        }
        let mut parent = self.node(id).and_then(|node| node.parent);
        while let Some(ancestor) = parent {
            if let Some(mask) = self.interaction.child_region(ancestor)
                && !self
                    .window_to_widget(ancestor, point)
                    .is_some_and(|local| mask.contains(local))
            {
                return false;
            }
            parent = self.node(ancestor).and_then(|node| node.parent);
        }
        true
    }
}
