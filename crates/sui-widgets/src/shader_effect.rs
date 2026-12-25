use sui_core::{ImageHandle, Rect, Size};
use sui_layout::{Axis, Constraints};
use sui_reactive::Observable;
use sui_runtime::{
    ArrangeCtx, CoordinateMap, HitRegion, MeasureCtx, PaintCtx, SemanticsCtx, SingleChild, Widget,
    WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_scene::{Shader, ShaderUniform};

/// Filters the pixels of a live child with a WGSL fragment shader.
///
/// The input and output are bounded by the arranged rectangle. A filter
/// changes pixels only unless supplied with a matching CPU coordinate map.
pub struct ShaderEffect {
    shader: Shader,
    bindings: Vec<Box<dyn Fn(&PaintCtx, &mut Shader)>>,
    map: Option<Box<dyn Fn(&ArrangeCtx) -> CoordinateMap>>,
    input_region: Option<Box<dyn Fn(Rect) -> HitRegion>>,
    child: Option<SingleChild>,
}

impl ShaderEffect {
    /// Build an effect. With no child it draws procedurally in the space
    /// assigned by its parent.
    pub fn new(shader: Shader) -> Self {
        Self {
            shader,
            bindings: Vec::new(),
            map: None,
            input_region: None,
            child: None,
        }
    }

    /// Supply the live subtree sampled by `sample_child`.
    pub fn child(mut self, child: impl Widget + 'static) -> Self {
        self.child = Some(SingleChild::new(child));
        self
    }

    /// Describe a warp already performed by the shader. The map's input
    /// direction should match the texture coordinates passed to `sample_child`.
    pub fn coordinate_map(self, map: impl Into<CoordinateMap>) -> Self {
        let map = map.into();
        self.coordinate_map_with(move |_| map.clone())
    }

    /// Resolve an immutable mapping during arrangement. Use `ctx.observe`
    /// to track the same signals as the shader's geometry uniforms.
    pub fn coordinate_map_with(
        mut self,
        map: impl Fn(&ArrangeCtx) -> CoordinateMap + 'static,
    ) -> Self {
        self.map = Some(Box::new(map));
        self
    }

    /// Restrict input on the displayed side of the filter, before mapping.
    pub fn input_region(mut self, region: impl Fn(Rect) -> HitRegion + 'static) -> Self {
        self.input_region = Some(Box::new(region));
        self
    }

    /// Set a constant scalar, vector, or color on the shader.
    pub fn uniform(mut self, name: impl AsRef<str>, value: impl Into<ShaderUniform>) -> Self {
        self.shader.set_uniform(name, value);
        self
    }

    /// Observe the input during painting. Changes repaint just the effect,
    /// allowing the renderer to reuse the child texture.
    pub fn uniform_from<T: Into<ShaderUniform> + 'static>(
        mut self,
        name: impl Into<String>,
        value: impl Observable<T> + 'static,
    ) -> Self {
        let name = name.into();
        self.bindings.push(Box::new(move |ctx, shader| {
            shader.set_uniform(&name, ctx.observe(&value));
        }));
        self
    }

    /// Sample a registered image through the corresponding WGSL function.
    pub fn texture(mut self, name: impl AsRef<str>, image: ImageHandle) -> Self {
        self.shader.set_texture(name, image);
        self
    }

    /// Repaint when the observable selects a different image handle.
    pub fn texture_from(
        mut self,
        name: impl Into<String>,
        image: impl Observable<ImageHandle> + 'static,
    ) -> Self {
        let name = name.into();
        self.bindings.push(Box::new(move |ctx, shader| {
            shader.set_texture(&name, ctx.observe(&image));
        }));
        self
    }
}

impl Widget for ShaderEffect {
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.child.as_mut().map_or_else(
            || match axis {
                Axis::Horizontal => constraints.min.width,
                Axis::Vertical => constraints.min.height,
            },
            |c| c.measure_axis(ctx, constraints, axis),
        )
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child
            .as_mut()
            .map_or(constraints.min, |c| c.measure(ctx, constraints))
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child
            .as_mut()
            .map_or(constraints.min, |c| c.measure_size(ctx, constraints))
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.as_ref()?.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if let Some(child) = &mut self.child {
            if let Some(map) = &self.map {
                child.arrange_mapped(ctx, bounds, map(ctx));
            } else {
                child.arrange(ctx, bounds);
            }
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let mut shader = self.shader.clone();
        for read in &self.bindings {
            read(ctx, &mut shader);
        }
        if let Some(child) = &self.child {
            ctx.with_shader_effect(ctx.bounds(), shader, |ctx| child.paint(ctx));
        } else {
            ctx.draw_custom_shader(ctx.bounds(), shader);
        }
    }

    fn hit_test_self(&self) -> bool {
        false
    }

    fn child_hit_test_region(&self, bounds: Rect) -> Option<HitRegion> {
        self.input_region.as_ref().map(|region| region(bounds))
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(child) = &self.child {
            child.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if let Some(child) = &self.child {
            child.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if let Some(child) = &mut self.child {
            child.visit_children_mut(visitor);
        }
    }
}
