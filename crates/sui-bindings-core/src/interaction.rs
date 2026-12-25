//! Geometry decorators shared by Python, Node and Wasm. Only the optional
//! predicates and nonlinear maps need calls back into the host language.
use std::sync::Arc;

use sui::{
    ArrangeCtx, Axis, Constraints, CoordinateMap, HitRegion, MeasureCtx, PaintCtx, Point, Rect,
    SemanticsCtx, SingleChild, Size, Transform, Widget, WidgetPodMutVisitor, WidgetPodVisitor,
};

use crate::support::run_foreign_callback;
use crate::widget_descriptor::BindingWidgetKind;
use crate::{
    BindingWidget, ForeignCallbackFailure, ForeignCallbackPhase, ForeignCallbackResult,
    ForeignErrorSink, ForeignWidgetId,
};

type Callback<T> = Arc<dyn Fn(Rect, Point) -> ForeignCallbackResult<T> + Send + Sync>;

#[derive(Clone)]
pub(crate) enum Geometry {
    Transform(Transform),
    Mask(Callback<bool>),
    Map(Callback<Point>, Callback<Point>),
}

impl BindingWidget {
    fn with_geometry(self, geometry: Geometry) -> Self {
        Self::from_kind(BindingWidgetKind::Geometry {
            child: self,
            geometry,
        })
    }

    /// Move the child visually and interactively, relative to its top left.
    pub fn transformed(self, transform: Transform) -> Self {
        self.with_geometry(Geometry::Transform(transform))
    }

    /// Gate the widget and its descendants before routing a pointer.
    pub fn with_hit_test(
        self,
        accepts: impl Fn(Rect, Point) -> ForeignCallbackResult<bool> + Send + Sync + 'static,
    ) -> Self {
        self.with_geometry(Geometry::Mask(Arc::new(accepts)))
    }

    /// Describe the input and output directions of a visual warp.
    pub fn with_coordinate_map(
        self,
        input: impl Fn(Rect, Point) -> ForeignCallbackResult<Point> + Send + Sync + 'static,
        output: impl Fn(Rect, Point) -> ForeignCallbackResult<Point> + Send + Sync + 'static,
    ) -> Self {
        self.with_geometry(Geometry::Map(Arc::new(input), Arc::new(output)))
    }
}

pub(crate) struct GeometryHost {
    child: SingleChild,
    geometry: Geometry,
    id: ForeignWidgetId,
    errors: ForeignErrorSink,
}

impl GeometryHost {
    pub(crate) fn new(
        child: impl Widget + 'static,
        geometry: Geometry,
        errors: ForeignErrorSink,
    ) -> Self {
        Self {
            child: SingleChild::new(child),
            geometry,
            id: ForeignWidgetId::default(),
            errors,
        }
    }

    fn point_callback(
        &self,
        callback: &Callback<Point>,
    ) -> impl Fn(Rect, Point) -> Point + 'static {
        let (errors, id, callback) = (self.errors.clone(), self.id, Arc::clone(callback));
        move |bounds, point| {
            // Reject the hit on callback failure. An identity fallback could
            // send a press to an unrelated location in the source image.
            let invalid = Point::new(f32::NAN, f32::NAN);
            run_foreign_callback(id, &errors, ForeignCallbackPhase::Arrange, invalid, || {
                let p = callback(bounds, point)?;
                if p.x.is_finite() && p.y.is_finite() {
                    Ok(p)
                } else {
                    Err(ForeignCallbackFailure::new(
                        "coordinate map must return two finite numbers",
                    ))
                }
            })
        }
    }
}

fn anchored(t: Transform, b: Rect) -> Transform {
    Transform::translation(-b.x(), -b.y())
        .then(t)
        .then(Transform::translation(b.x(), b.y()))
}

impl Widget for GeometryHost {
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, c: Constraints, axis: Axis) -> f32 {
        self.child.measure_axis(ctx, c, axis)
    }
    fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
        self.child.measure(ctx, c)
    }
    fn measure_size(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
        self.child.measure_size(ctx, c)
    }
    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        match &self.geometry {
            Geometry::Transform(t) => {
                self.child
                    .arrange_transformed(ctx, bounds, anchored(*t, bounds))
            }
            Geometry::Mask(_) => self.child.arrange(ctx, bounds),
            Geometry::Map(input, output) => {
                let map =
                    CoordinateMap::new(self.point_callback(input), self.point_callback(output));
                self.child.arrange_mapped(ctx, bounds, map);
            }
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }
    fn child_hit_test_region(&self, bounds: Rect) -> Option<HitRegion> {
        match &self.geometry {
            Geometry::Transform(t) => Some(HitRegion::rect(
                anchored(*t, bounds).transform_rect_bbox(bounds),
            )),
            Geometry::Mask(test) => {
                let (errors, id, test) = (self.errors.clone(), self.id, Arc::clone(test));
                Some(HitRegion::custom(bounds, move |point| {
                    run_foreign_callback(id, &errors, ForeignCallbackPhase::Event, false, || {
                        test(bounds, point)
                    })
                }))
            }
            Geometry::Map(..) => None,
        }
    }
    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx)
    }
    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor)
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor)
    }
}
