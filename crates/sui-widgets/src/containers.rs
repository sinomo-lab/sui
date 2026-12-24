use crate::draw::{inset_rect, mix_color};
use std::{borrow::Cow, cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use sui_core::{
    Color, CursorIcon, DragEvent, DragEventKind, Event, InvalidationKind, InvalidationRequest,
    InvalidationTarget, KeyState, Path, Point, PointerButton, PointerEvent, PointerEventKind,
    PointerKind, Rect, ScrollDelta, SemanticsAction, SemanticsActionRequest, SemanticsNode,
    SemanticsRole, SemanticsValue, Size, Vector, WakeEvent, WidgetId, WindowEvent,
};
use sui_layout::{
    Alignment, Axis, Constraints, FlexAlignContent, FlexItem, FlexItemMeasure, FlexJustify,
    FlexLayout, FlexMeasurePhase, FlexStyle, FlexWrap, IntrinsicSize, Padding as Insets,
    arrange_flex, flex_layout_with_probes, flex_main_size,
};
use sui_reactive::Observable;
use sui_runtime::{
    ArrangeCtx, Command, EventCtx, EventPhase, FrameClock, LayerOptions, MeasureCtx,
    PaintBoundaryMode, PaintCtx, REACTIVE_CHANGED, SemanticsCtx, SingleChild, Widget,
    WidgetChildren, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_scene::{Brush, LayerCompositionMode};

use crate::frame::{physical_pixels, snap_to_pixels, stroke_border};
use crate::{DefaultTheme, Themed, ThemedValue, WidgetTheme};

pub struct Padding {
    insets: Insets,
    fill_child_width: bool,
    fill_child_height: bool,
    child: SingleChild,
}

impl Padding {
    pub fn new<W>(insets: Insets, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            insets,
            fill_child_width: false,
            fill_child_height: false,
            child: SingleChild::new(child),
        }
    }

    pub fn all<W>(value: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(Insets::all(value), child)
    }

    pub fn horizontal<W>(value: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        let value = value.max(0.0);
        Self::new(
            Insets {
                left: value,
                top: 0.0,
                right: value,
                bottom: 0.0,
            },
            child,
        )
    }

    pub fn vertical<W>(value: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        let value = value.max(0.0);
        Self::new(
            Insets {
                left: 0.0,
                top: value,
                right: 0.0,
                bottom: value,
            },
            child,
        )
    }

    pub fn symmetric<W>(horizontal: f32, vertical: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(
            Insets {
                left: horizontal.max(0.0),
                top: vertical.max(0.0),
                right: horizontal.max(0.0),
                bottom: vertical.max(0.0),
            },
            child,
        )
    }

    pub fn insets(&self) -> Insets {
        self.insets
    }

    pub fn fill_child_width(mut self, fill_child_width: bool) -> Self {
        self.fill_child_width = fill_child_width;
        self
    }

    pub fn fill_child_height(mut self, fill_child_height: bool) -> Self {
        self.fill_child_height = fill_child_height;
        self
    }

    pub fn fill_child(mut self) -> Self {
        self.fill_child_width = true;
        self.fill_child_height = true;
        self
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }

    /// Where the child goes in `bounds`.
    fn child_rect(&self, bounds: Rect) -> Rect {
        let content = inset_rect(bounds, self.insets);
        let measured = self.child.child().measured_size();
        let child_size = Size::new(
            if self.fill_child_width {
                content.width()
            } else {
                measured.width.min(content.width())
            },
            if self.fill_child_height {
                content.height()
            } else {
                measured.height.min(content.height())
            },
        );
        Rect::from_origin_size(content.origin, child_size)
    }
}

impl Widget for Padding {
    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        let (min, max, padding) = match axis {
            Axis::Horizontal => (
                constraints.min.width,
                constraints.max.width,
                self.insets.left + self.insets.right,
            ),
            Axis::Vertical => (
                constraints.min.height,
                constraints.max.height,
                self.insets.top + self.insets.bottom,
            ),
        };
        if min == max {
            return min;
        }
        let extent =
            self.child
                .measure_axis(ctx, inset_constraints(constraints, self.insets), axis);
        (extent + padding).clamp(min, max)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints = inset_constraints(constraints, self.insets);
        let child_size = self.child.measure(ctx, child_constraints);

        constraints.clamp(expand_size(child_size, self.insets))
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints = inset_constraints(constraints, self.insets);
        let child_size = self.child.measure_size(ctx, child_constraints);

        constraints.clamp(expand_size(child_size, self.insets))
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        child_baseline(&self.child, ctx, self.child_rect(size_rect(size)))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let rect = self.child_rect(bounds);
        self.child.arrange(ctx, rect);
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

pub struct Align {
    horizontal: Alignment,
    vertical: Alignment,
    child: SingleChild,
}

impl Align {
    pub fn new<W>(horizontal: Alignment, vertical: Alignment, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            horizontal,
            vertical,
            child: SingleChild::new(child),
        }
    }

    pub fn center<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(Alignment::Center, Alignment::Center, child)
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }

    /// Where the child goes in `bounds`.
    fn child_rect(&self, bounds: Rect) -> Rect {
        let child_size = self.child.child().measured_size();
        Rect::from_origin_size(
            Point::new(
                bounds.x() + aligned_offset(self.horizontal, bounds.width() - child_size.width),
                bounds.y() + aligned_offset(self.vertical, bounds.height() - child_size.height),
            ),
            child_size,
        )
    }
}

impl Widget for Align {
    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        let (min, max, alignment) = match axis {
            Axis::Horizontal => (
                constraints.min.width,
                constraints.max.width,
                self.horizontal,
            ),
            Axis::Vertical => (
                constraints.min.height,
                constraints.max.height,
                self.vertical,
            ),
        };
        if min == max || (alignment == Alignment::Stretch && max.is_finite()) {
            return max;
        }
        let child_constraints =
            aligned_child_constraints(constraints, self.horizontal, self.vertical);
        self.child
            .measure_axis(ctx, child_constraints, axis)
            .clamp(min, max)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints =
            aligned_child_constraints(constraints, self.horizontal, self.vertical);
        let child_size = self.child.measure(ctx, child_constraints);
        constraints.clamp(Size::new(
            stretched_dimension(self.horizontal, constraints.max.width, child_size.width),
            stretched_dimension(self.vertical, constraints.max.height, child_size.height),
        ))
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints =
            aligned_child_constraints(constraints, self.horizontal, self.vertical);
        let child_size = self.child.measure_size(ctx, child_constraints);
        constraints.clamp(Size::new(
            stretched_dimension(self.horizontal, constraints.max.width, child_size.width),
            stretched_dimension(self.vertical, constraints.max.height, child_size.height),
        ))
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        child_baseline(&self.child, ctx, self.child_rect(size_rect(size)))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let rect = self.child_rect(bounds);
        self.child.arrange(ctx, rect);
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

/// Fills its bounds with a brush behind its child.
pub struct Background {
    /// The theme a brush set with [`Background::brush_with_theme`] is made
    /// from.
    theme: WidgetTheme,
    brush: ThemedValue<Brush>,
    child: SingleChild,
}

impl Background {
    pub fn new<W>(brush: impl Into<Brush>, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            theme: WidgetTheme::default(),
            brush: ThemedValue::Fixed(brush.into()),
            child: SingleChild::new(child),
        }
    }

    /// A background filled with the brush `brush` makes from its theme, as
    /// [`Self::brush_with_theme`] sets it.
    ///
    /// ```ignore
    /// Background::from_theme(|theme| theme.palette.surface, content)
    /// ```
    pub fn from_theme<F, B, W>(brush: F, child: W) -> Self
    where
        F: Fn(&DefaultTheme) -> B + 'static,
        B: Into<Brush>,
        W: Widget + 'static,
    {
        Self {
            theme: WidgetTheme::default(),
            brush: ThemedValue::with_theme(move |theme| brush(theme).into()),
            child: SingleChild::new(child),
        }
    }

    /// Make a brush set with [`Self::brush_with_theme`] from `theme`, in
    /// place of the theme the background inherits.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    /// [`Self::theme`], reading the theme each time the background paints.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    pub fn brush_when<F, B>(mut self, brush: F) -> Self
    where
        F: Fn() -> B + 'static,
        B: Into<Brush>,
    {
        self.brush = ThemedValue::reader(move || brush().into());
        self
    }

    /// Fill with the brush `brush` makes from the background's theme: the
    /// theme set on the background, or else the one it inherits from a
    /// [`ThemeScope`] or its window.
    ///
    /// `brush` is a function of the theme. The background calls it when it
    /// paints, and keeps what it painted until the theme changes. For a
    /// brush that follows other state, use [`Self::brush_when`].
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn brush_with_theme<F, B>(mut self, brush: F) -> Self
    where
        F: Fn(&DefaultTheme) -> B + 'static,
        B: Into<Brush>,
    {
        self.brush = ThemedValue::with_theme(move |theme| brush(theme).into());
        self
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }
}

impl Widget for Background {
    fn supports_output_reuse(&self) -> bool {
        // What a reader returns can change with nothing telling the runtime.
        // A brush made from the theme changes with the theme alone, which
        // the background follows unless a reader supplies that too.
        !self.brush.is_reader() && !(self.brush.uses_theme() && self.theme.has_reader())
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.child.measure_axis(ctx, constraints, axis)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure_size(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if self.brush.uses_theme() {
            // Only a brush made from the theme has the background painted
            // again when the theme changes.
            self.theme.follow(ctx);
        }
        ctx.fill_bounds(self.brush.get(&self.theme));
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

pub struct SemanticRegion {
    name: String,
    name_reader: Option<Box<dyn Fn() -> String>>,
    description: Option<String>,
    description_reader: Option<Box<dyn Fn() -> String>>,
    role: SemanticsRole,
    child: SingleChild,
}

impl SemanticRegion {
    pub fn new<W>(name: impl Into<String>, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            name: name.into(),
            name_reader: None,
            description: None,
            description_reader: None,
            role: SemanticsRole::GenericContainer,
            child: SingleChild::new(child),
        }
    }

    pub fn name_when<F>(mut self, name: F) -> Self
    where
        F: Fn() -> String + 'static,
    {
        self.name_reader = Some(Box::new(name));
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self.description_reader = None;
        self
    }

    pub fn description_when<F>(mut self, description: F) -> Self
    where
        F: Fn() -> String + 'static,
    {
        self.description_reader = Some(Box::new(description));
        self
    }

    pub fn role(mut self, role: SemanticsRole) -> Self {
        self.role = role;
        self
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }

    fn name_text(&self) -> String {
        self.name_reader
            .as_ref()
            .map(|reader| reader())
            .unwrap_or_else(|| self.name.clone())
    }

    fn description_text(&self) -> Option<String> {
        self.description_reader
            .as_ref()
            .map(|reader| reader())
            .or_else(|| self.description.clone())
    }
}

impl Widget for SemanticRegion {
    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.child.measure_axis(ctx, constraints, axis)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure_size(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), self.role.clone(), ctx.bounds());
        node.name = Some(self.name_text());
        node.description = self.description_text();
        ctx.push(node);
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

/// Shows a pointer cursor over its child.
///
/// The cursor applies wherever the child and its descendants choose none of
/// their own, so a region around a card shows its cursor over the card's
/// labels and not over a text field inside it.
pub struct CursorRegion {
    icon: CursorIcon,
    child: SingleChild,
}

impl CursorRegion {
    pub fn new<W>(icon: CursorIcon, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            icon,
            child: SingleChild::new(child),
        }
    }

    pub const fn icon(&self) -> CursorIcon {
        self.icon
    }

    pub fn set_icon(&mut self, icon: CursorIcon) {
        self.icon = icon;
    }
}

impl Widget for CursorRegion {
    fn supports_output_reuse(&self) -> bool {
        true
    }

    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.child.measure_axis(ctx, constraints, axis)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure_size(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        Some(self.icon)
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

pub struct SizedBox {
    width: Option<f32>,
    height: Option<f32>,
    child: Option<SingleChild>,
}

impl SizedBox {
    pub fn new() -> Self {
        Self {
            width: None,
            height: None,
            child: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width.max(0.0));
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height.max(0.0));
        self
    }

    pub fn size(mut self, size: Size) -> Self {
        self.width = Some(size.width.max(0.0));
        self.height = Some(size.height.max(0.0));
        self
    }

    pub fn child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.child = Some(SingleChild::new(child));
        self
    }

    pub fn child_pod(&self) -> Option<&WidgetPod> {
        self.child.as_ref().map(SingleChild::child)
    }

    pub fn child_mut(&mut self) -> Option<&mut WidgetPod> {
        self.child.as_mut().map(SingleChild::child_mut)
    }
}

impl Default for SizedBox {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SizedBox {
    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        let (min, max, explicit) = match axis {
            Axis::Horizontal => (constraints.min.width, constraints.max.width, self.width),
            Axis::Vertical => (constraints.min.height, constraints.max.height, self.height),
        };
        if let Some(value) = explicit {
            return value.clamp(min, max);
        }
        if min == max {
            return min;
        }
        let child_constraints = sized_box_constraints(constraints, self.width, self.height);
        self.child
            .as_mut()
            .map_or(0.0, |child| {
                child.measure_axis(ctx, child_constraints, axis)
            })
            .clamp(min, max)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints = sized_box_constraints(constraints, self.width, self.height);
        let child_size = if let Some(child) = &mut self.child {
            child.measure(ctx, child_constraints)
        } else {
            Size::ZERO
        };

        constraints.clamp(Size::new(
            self.width.unwrap_or(child_size.width),
            self.height.unwrap_or(child_size.height),
        ))
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let child_constraints = sized_box_constraints(constraints, self.width, self.height);
        let child_size = if let Some(child) = &mut self.child {
            child.measure_size(ctx, child_constraints)
        } else {
            Size::ZERO
        };

        constraints.clamp(Size::new(
            self.width.unwrap_or(child_size.width),
            self.height.unwrap_or(child_size.height),
        ))
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        let child = self.child.as_ref()?;
        let measured = child.child().measured_size();
        child.first_baseline(
            ctx,
            Size::new(
                measured.width.min(size.width),
                measured.height.min(size.height),
            ),
        )
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if let Some(child) = &mut self.child {
            let measured = child.child().measured_size();
            let child_size = Size::new(
                measured.width.min(bounds.width()),
                measured.height.min(bounds.height()),
            );
            child.arrange(ctx, Rect::from_origin_size(bounds.origin, child_size));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if let Some(child) = &self.child {
            child.paint(ctx);
        }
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

/// Keep an edge fringe for pixel snapping, glyph rasterization and
/// antialiasing. A child also accounts for its own overhang and effects.
pub(crate) fn paint_children(children: &WidgetChildren, ctx: &mut PaintCtx, viewport_paint: bool) {
    if viewport_paint && let Some(clip) = ctx.paint_viewport() {
        let feather = sui_runtime::window_render_options(ctx.window_id())
            .filter(|options| options.feathering_enabled)
            .map_or(0.0, |options| options.feather_width);
        let margin = (feather * 0.5).max(1.0) + ctx.dpi().physical_pixels_to_logical(2.0);
        let viewport = clip.inflate(margin, margin);
        for child in children.as_slice() {
            if !child.can_skip_paint(viewport, ctx) {
                child.paint(ctx);
            }
        }
    } else {
        children.paint(ctx);
    }
}

// Descendants can overflow the parent, own a layer or have a custom
// paint callback. A group may be omitted only if every child agrees.
pub(crate) fn can_skip_children(children: &WidgetChildren, viewport: Rect, ctx: &PaintCtx) -> bool {
    children
        .as_slice()
        .iter()
        .all(|child| child.can_skip_paint(viewport, ctx))
}

pub struct Stack {
    axis: Axis,
    spacing: f32,
    alignment: Alignment,
    children: WidgetChildren,
    viewport_paint: bool,
}

impl Stack {
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            spacing: 0.0,
            alignment: Alignment::Start,
            children: WidgetChildren::new(),
            viewport_paint: false,
        }
    }

    /// Skip painting eligible offscreen children while preserving layout,
    /// input and accessibility for the entire stack. Defaults to false.
    /// Custom widgets can opt in with [`Widget::can_skip_paint`].
    pub fn viewport_paint(mut self, enabled: bool) -> Self {
        self.viewport_paint = enabled;
        self
    }

    pub fn horizontal() -> Self {
        Self::new(Axis::Horizontal)
    }

    pub fn vertical() -> Self {
        Self::new(Axis::Vertical)
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.spacing = gap.max(0.0);
        self
    }

    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }

    pub fn with_child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.push(child);
        self
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        if self.children.is_empty() {
            self.children = WidgetChildren::with_capacity(2);
        }
        self.children.push(child);
    }

    pub fn children(&self) -> &[WidgetPod] {
        self.children.as_slice()
    }

    pub fn children_mut(&mut self) -> &mut [WidgetPod] {
        self.children.as_mut_slice()
    }
}

impl Stack {
    fn measure_children(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        size_only: bool,
    ) -> Size {
        let max_main = axis_main(self.axis, constraints.max);
        let max_cross = axis_cross(self.axis, constraints.max);
        let stretch_cross = self.alignment == Alignment::Stretch && max_cross.is_finite();
        let mut main_extent = 0.0;
        let mut cross_extent: f32 = 0.0;

        for (index, child) in self.children.as_mut_slice().iter_mut().enumerate() {
            let spacing_before = if index == 0 { 0.0 } else { self.spacing };
            let remaining_main = (max_main - main_extent - spacing_before).max(0.0);
            let child_constraints =
                stack_child_constraints(self.axis, remaining_main, max_cross, stretch_cross);
            let child_size = if size_only {
                child.probe_measure(ctx, child_constraints)
            } else {
                child.measure(ctx, child_constraints)
            };
            main_extent += spacing_before + axis_main(self.axis, child_size);
            cross_extent = cross_extent.max(axis_cross(self.axis, child_size));
        }

        constraints.clamp(axis_size(self.axis, main_extent, cross_extent))
    }

    // Use the same placement for baseline queries and arrangement without
    // building a temporary vector of rectangles for every row.
    fn child_placement(&self, bounds: Rect) -> impl FnMut(Size) -> Rect + use<> {
        let (axis, alignment, spacing) = (self.axis, self.alignment, self.spacing);
        let cross_available = axis_cross(axis, bounds.size);
        let mut main_offset = 0.0;
        move |measured| {
            let child_size = stack_arranged_child_size(axis, alignment, measured, cross_available);
            let cross_offset =
                aligned_offset(alignment, cross_available - axis_cross(axis, child_size));
            let rect = Rect::from_origin_size(
                bounds.origin + axis_point(axis, main_offset, cross_offset).to_vector(),
                child_size,
            );
            main_offset += axis_main(axis, child_size);
            main_offset += spacing;
            rect
        }
    }
}

impl Widget for Stack {
    reuse_widget_boxes!(STACKS, Self::vertical());

    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn intrinsic_width_is_natural(&self) -> bool {
        // The default intrinsic query only changes the row's height constraint.
        // Its width is the sum of the same child widths and gaps.
        self.axis == Axis::Horizontal
            && self
                .children
                .as_slice()
                .iter()
                .all(WidgetPod::clamps_probe_height)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_children(ctx, constraints, false)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_children(ctx, constraints, true)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        // The baseline of the first child that has one, as a block takes
        // the baseline of its first line.
        let mut place = self.child_placement(size_rect(size));
        self.children.as_slice().iter().find_map(|child| {
            let rect = place(child.measured_size());
            Some(rect.y() + child.first_baseline(ctx, rect.size)?)
        })
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let mut place = self.child_placement(bounds);
        for child in self.children.as_mut_slice() {
            child.arrange(ctx, place(child.measured_size()));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        paint_children(&self.children, ctx, self.viewport_paint);
    }

    fn can_skip_paint(&self, _: Rect, viewport: Rect, ctx: &PaintCtx) -> bool {
        can_skip_children(&self.children, viewport, ctx)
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

pub struct TrailingSlotRow {
    body: SingleChild,
    trailing: SingleChild,
    trailing_width: f32,
    trailing_height: f32,
    gap: f32,
}

impl TrailingSlotRow {
    pub fn new<B, T>(body: B, trailing: T) -> Self
    where
        B: Widget + 'static,
        T: Widget + 'static,
    {
        Self {
            body: SingleChild::new(body),
            trailing: SingleChild::new(trailing),
            trailing_width: 0.0,
            trailing_height: 0.0,
            gap: 0.0,
        }
    }

    pub fn trailing_width(mut self, width: f32) -> Self {
        self.trailing_width = width.max(0.0);
        self
    }

    pub fn trailing_height(mut self, height: f32) -> Self {
        self.trailing_height = height.max(0.0);
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    pub fn body(&self) -> &WidgetPod {
        self.body.child()
    }

    pub fn body_mut(&mut self) -> &mut WidgetPod {
        self.body.child_mut()
    }

    pub fn trailing(&self) -> &WidgetPod {
        self.trailing.child()
    }

    pub fn trailing_mut(&mut self) -> &mut WidgetPod {
        self.trailing.child_mut()
    }

    fn layout_rects(&self, bounds: Rect) -> (Rect, Rect) {
        let trailing_height = self
            .trailing_height
            .min(bounds.width())
            .min(bounds.height())
            .max(0.0);
        let trailing_width = self.trailing_width.min(bounds.width()).max(0.0);
        let gap = if trailing_width > 0.0 && bounds.width() > trailing_width {
            self.gap.min(bounds.width() - trailing_width).max(0.0)
        } else {
            0.0
        };
        let body_width = (bounds.width() - trailing_width - gap).max(0.0);
        let body = Rect::new(bounds.x(), bounds.y(), body_width, bounds.height());
        let trailing = Rect::new(
            bounds.x() + body_width + gap,
            bounds.y() + ((bounds.height() - trailing_height) * 0.5).max(0.0),
            trailing_width,
            trailing_height,
        );
        (body, trailing)
    }
}

impl Widget for TrailingSlotRow {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let width = if constraints.max.width.is_finite() {
            constraints.max.width
        } else {
            constraints.min.width.max(self.trailing_width)
        };
        if !constraints.max.height.is_finite() {
            let provisional_height = constraints.min.height.max(self.trailing_height);
            let bounds = Rect::new(0.0, 0.0, width, provisional_height);
            let (body, trailing) = self.layout_rects(bounds);
            let body_size = self.body.measure(
                ctx,
                Constraints::new(
                    Size::new(body.width(), 0.0),
                    Size::new(body.width(), f32::INFINITY),
                ),
            );
            self.trailing.measure(
                ctx,
                Constraints::tight(Size::new(trailing.width(), self.trailing_height)),
            );
            let height = body_size
                .height
                .max(self.trailing_height)
                .max(constraints.min.height);
            return constraints.clamp(Size::new(width, height));
        }

        let height = constraints.max.height.max(constraints.min.height);
        let bounds = Rect::new(0.0, 0.0, width, height);
        let (body, trailing) = self.layout_rects(bounds);
        self.body.measure(
            ctx,
            Constraints::tight(Size::new(body.width(), body.height())),
        );
        self.trailing.measure(
            ctx,
            Constraints::tight(Size::new(trailing.width(), trailing.height())),
        );
        constraints.clamp(Size::new(width, height))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let (body, trailing) = self.layout_rects(bounds);
        self.body.arrange(ctx, body);
        self.trailing.arrange(ctx, trailing);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.body.paint(ctx);
        self.trailing.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.body.semantics(ctx);
        self.trailing.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.body.visit_children(visitor);
        self.trailing.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.body.visit_children_mut(visitor);
        self.trailing.visit_children_mut(visitor);
    }
}

/// Vertical dock layout with optional fixed-height top and bottom slots.
///
/// The body fills the remaining height. This is a layout primitive, not a themed panel: callers
/// provide their own surfaces, separators, status bars, and scroll views.
pub struct Dock {
    top: Option<SingleChild>,
    bottom: Option<SingleChild>,
    body: SingleChild,
    top_height: f32,
    bottom_height: f32,
    fallback_width: f32,
    fallback_body_height: f32,
}

impl Dock {
    pub fn new<W>(body: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            top: None,
            bottom: None,
            body: SingleChild::new(body),
            top_height: 0.0,
            bottom_height: 0.0,
            fallback_width: 320.0,
            fallback_body_height: 240.0,
        }
    }

    pub fn top<W>(mut self, height: f32, widget: W) -> Self
    where
        W: Widget + 'static,
    {
        self.top = Some(SingleChild::new(widget));
        self.top_height = height.max(0.0);
        self
    }

    pub fn bottom<W>(mut self, height: f32, widget: W) -> Self
    where
        W: Widget + 'static,
    {
        self.bottom = Some(SingleChild::new(widget));
        self.bottom_height = height.max(0.0);
        self
    }

    pub fn fallback_width(mut self, width: f32) -> Self {
        self.fallback_width = width.max(0.0);
        self
    }

    pub fn fallback_body_height(mut self, height: f32) -> Self {
        self.fallback_body_height = height.max(0.0);
        self
    }

    pub fn top_child(&self) -> Option<&WidgetPod> {
        self.top.as_ref().map(SingleChild::child)
    }

    pub fn top_child_mut(&mut self) -> Option<&mut WidgetPod> {
        self.top.as_mut().map(SingleChild::child_mut)
    }

    pub fn body(&self) -> &WidgetPod {
        self.body.child()
    }

    pub fn body_mut(&mut self) -> &mut WidgetPod {
        self.body.child_mut()
    }

    pub fn bottom_child(&self) -> Option<&WidgetPod> {
        self.bottom.as_ref().map(SingleChild::child)
    }

    pub fn bottom_child_mut(&mut self) -> Option<&mut WidgetPod> {
        self.bottom.as_mut().map(SingleChild::child_mut)
    }

    fn width_for_measure(&self, constraints: Constraints) -> f32 {
        if constraints.max.width.is_finite() {
            constraints.max.width
        } else {
            constraints.min.width.max(self.fallback_width)
        }
    }
}

impl Widget for Dock {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let width = self.width_for_measure(constraints);
        let top_h = self.top_height.max(0.0);
        let bottom_h = self.bottom_height.max(0.0);

        let top_size = if let Some(top) = &mut self.top {
            top.measure(ctx, Constraints::tight(Size::new(width, top_h)))
        } else {
            Size::ZERO
        };
        let bottom_size = if let Some(bottom) = &mut self.bottom {
            bottom.measure(ctx, Constraints::tight(Size::new(width, bottom_h)))
        } else {
            Size::ZERO
        };

        let available_body_h = if constraints.max.height.is_finite() {
            (constraints.max.height - top_h - bottom_h).max(0.0)
        } else {
            self.fallback_body_height
        };
        let body_size = self.body.measure(
            ctx,
            Constraints::new(
                Size::new(width, 0.0),
                Size::new(width, available_body_h.max(0.0)),
            ),
        );

        let height = if constraints.max.height.is_finite() {
            constraints.max.height
        } else {
            top_h + body_size.height + bottom_h
        };
        let width = width
            .max(top_size.width)
            .max(body_size.width)
            .max(bottom_size.width);
        constraints.clamp(Size::new(width, height))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let top_h = self.top_height.min(bounds.height()).max(0.0);
        let bottom_h = self
            .bottom_height
            .min((bounds.height() - top_h).max(0.0))
            .max(0.0);
        let body_h = (bounds.height() - top_h - bottom_h).max(0.0);

        if let Some(top) = &mut self.top {
            top.arrange(
                ctx,
                Rect::new(bounds.x(), bounds.y(), bounds.width(), top_h),
            );
        }
        self.body.arrange(
            ctx,
            Rect::new(bounds.x(), bounds.y() + top_h, bounds.width(), body_h),
        );
        if let Some(bottom) = &mut self.bottom {
            bottom.arrange(
                ctx,
                Rect::new(
                    bounds.x(),
                    bounds.max_y() - bottom_h,
                    bounds.width(),
                    bottom_h,
                ),
            );
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.body.paint(ctx);
        if let Some(top) = &self.top {
            top.paint(ctx);
        }
        if let Some(bottom) = &self.bottom {
            bottom.paint(ctx);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(top) = &self.top {
            top.semantics(ctx);
        }
        self.body.semantics(ctx);
        if let Some(bottom) = &self.bottom {
            bottom.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if let Some(top) = &self.top {
            top.visit_children(visitor);
        }
        self.body.visit_children(visitor);
        if let Some(bottom) = &self.bottom {
            bottom.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if let Some(top) = &mut self.top {
            top.visit_children_mut(visitor);
        }
        self.body.visit_children_mut(visitor);
        if let Some(bottom) = &mut self.bottom {
            bottom.visit_children_mut(visitor);
        }
    }
}

/// Vertical dock layout where the bottom child is measured to its natural height.
///
/// This is useful for composer/status panels that grow with content while the body takes whatever
/// height remains above them.
pub struct MeasuredBottomDock {
    body: SingleChild,
    bottom: SingleChild,
    fallback_size: Size,
}

impl MeasuredBottomDock {
    pub fn new<B, T>(body: B, bottom: T) -> Self
    where
        B: Widget + 'static,
        T: Widget + 'static,
    {
        Self {
            body: SingleChild::new(body),
            bottom: SingleChild::new(bottom),
            fallback_size: Size::new(640.0, 640.0),
        }
    }

    pub fn fallback_size(mut self, size: Size) -> Self {
        self.fallback_size = Size::new(size.width.max(0.0), size.height.max(0.0));
        self
    }

    pub fn body(&self) -> &WidgetPod {
        self.body.child()
    }

    pub fn body_mut(&mut self) -> &mut WidgetPod {
        self.body.child_mut()
    }

    pub fn bottom(&self) -> &WidgetPod {
        self.bottom.child()
    }

    pub fn bottom_mut(&mut self) -> &mut WidgetPod {
        self.bottom.child_mut()
    }
}

impl Widget for MeasuredBottomDock {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let width = if constraints.max.width.is_finite() {
            constraints.max.width
        } else {
            constraints.min.width.max(self.fallback_size.width)
        };
        let height = if constraints.max.height.is_finite() {
            constraints.max.height
        } else {
            constraints.min.height.max(self.fallback_size.height)
        };
        let bottom_size = self.bottom.measure(
            ctx,
            Constraints::new(Size::new(width, 0.0), Size::new(width, height)),
        );
        let bottom_h = bottom_size.height.min(height).max(0.0);
        let body_h = (height - bottom_h).max(0.0);
        self.body
            .measure(ctx, Constraints::tight(Size::new(width, body_h)));
        constraints.clamp(Size::new(width, body_h + bottom_h))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let bottom_h = self
            .bottom
            .child()
            .measured_size()
            .height
            .min(bounds.height())
            .max(0.0);
        let body_h = (bounds.height() - bottom_h).max(0.0);
        self.body.arrange(
            ctx,
            Rect::new(bounds.x(), bounds.y(), bounds.width(), body_h),
        );
        self.bottom.arrange(
            ctx,
            Rect::new(
                bounds.x(),
                bounds.max_y() - bottom_h,
                bounds.width(),
                bottom_h,
            ),
        );
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.body.paint(ctx);
        self.bottom.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.body.semantics(ctx);
        self.bottom.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.body.visit_children(visitor);
        self.bottom.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.body.visit_children_mut(visitor);
        self.bottom.visit_children_mut(visitor);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FixedPane {
    First,
    Second,
}

pub struct FixedPaneSplit {
    axis: Axis,
    fixed_pane: FixedPane,
    fixed_extent: f32,
    divider_extent: f32,
    fallback_flexible_extent: f32,
    first: SingleChild,
    divider: SingleChild,
    second: SingleChild,
}

impl FixedPaneSplit {
    pub fn new<F, D, S>(axis: Axis, first: F, divider: D, second: S) -> Self
    where
        F: Widget + 'static,
        D: Widget + 'static,
        S: Widget + 'static,
    {
        Self {
            axis,
            fixed_pane: FixedPane::First,
            fixed_extent: 0.0,
            divider_extent: 1.0,
            fallback_flexible_extent: 320.0,
            first: SingleChild::new(first),
            divider: SingleChild::new(divider),
            second: SingleChild::new(second),
        }
    }

    pub fn horizontal<F, D, S>(first: F, divider: D, second: S) -> Self
    where
        F: Widget + 'static,
        D: Widget + 'static,
        S: Widget + 'static,
    {
        Self::new(Axis::Horizontal, first, divider, second)
    }

    pub fn vertical<F, D, S>(first: F, divider: D, second: S) -> Self
    where
        F: Widget + 'static,
        D: Widget + 'static,
        S: Widget + 'static,
    {
        Self::new(Axis::Vertical, first, divider, second)
    }

    pub fn fixed_first(mut self, extent: f32) -> Self {
        self.fixed_pane = FixedPane::First;
        self.fixed_extent = extent.max(0.0);
        self
    }

    pub fn fixed_second(mut self, extent: f32) -> Self {
        self.fixed_pane = FixedPane::Second;
        self.fixed_extent = extent.max(0.0);
        self
    }

    pub fn divider_extent(mut self, extent: f32) -> Self {
        self.divider_extent = extent.max(0.0);
        self
    }

    pub fn fallback_flexible_extent(mut self, extent: f32) -> Self {
        self.fallback_flexible_extent = extent.max(0.0);
        self
    }

    pub fn first(&self) -> &WidgetPod {
        self.first.child()
    }

    pub fn first_mut(&mut self) -> &mut WidgetPod {
        self.first.child_mut()
    }

    pub fn divider(&self) -> &WidgetPod {
        self.divider.child()
    }

    pub fn divider_mut(&mut self) -> &mut WidgetPod {
        self.divider.child_mut()
    }

    pub fn second(&self) -> &WidgetPod {
        self.second.child()
    }

    pub fn second_mut(&mut self) -> &mut WidgetPod {
        self.second.child_mut()
    }

    fn split_extents(&self, total_main: f32) -> (f32, f32, f32) {
        let divider = self.divider_extent.min(total_main).max(0.0);
        let available = (total_main - divider).max(0.0);
        match self.fixed_pane {
            FixedPane::First => {
                let first = self.fixed_extent.min(available).max(0.0);
                (first, divider, (available - first).max(0.0))
            }
            FixedPane::Second => {
                let second = self.fixed_extent.min(available).max(0.0);
                ((available - second).max(0.0), divider, second)
            }
        }
    }

    fn child_constraints(&self, main: f32, cross: Option<f32>) -> Constraints {
        Constraints::new(
            axis_size(self.axis, main, cross.unwrap_or(0.0)),
            axis_size(self.axis, main, cross.unwrap_or(f32::INFINITY)),
        )
    }

    fn child_rect(&self, bounds: Rect, main_offset: f32, main: f32) -> Rect {
        Rect::from_origin_size(
            bounds.origin + axis_point(self.axis, main_offset, 0.0).to_vector(),
            axis_size(self.axis, main, axis_cross(self.axis, bounds.size)),
        )
    }
}

impl Widget for FixedPaneSplit {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let total_main = if axis_main(self.axis, constraints.max).is_finite() {
            axis_main(self.axis, constraints.max)
        } else {
            self.fixed_extent + self.divider_extent + self.fallback_flexible_extent
        };
        let cross_max = axis_cross(self.axis, constraints.max);
        let tight_cross = cross_max.is_finite().then_some(cross_max);
        let (first_main, divider_main, second_main) = self.split_extents(total_main);

        let first_size = self
            .first
            .measure(ctx, self.child_constraints(first_main, tight_cross));
        let divider_size = self
            .divider
            .measure(ctx, self.child_constraints(divider_main, tight_cross));
        let second_size = self
            .second
            .measure(ctx, self.child_constraints(second_main, tight_cross));

        let cross = tight_cross.unwrap_or_else(|| {
            axis_cross(self.axis, first_size)
                .max(axis_cross(self.axis, divider_size))
                .max(axis_cross(self.axis, second_size))
                .max(axis_cross(self.axis, constraints.min))
        });
        constraints.clamp(axis_size(self.axis, total_main, cross))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let (first_main, divider_main, second_main) =
            self.split_extents(axis_main(self.axis, bounds.size));
        self.first
            .arrange(ctx, self.child_rect(bounds, 0.0, first_main));
        self.divider
            .arrange(ctx, self.child_rect(bounds, first_main, divider_main));
        self.second.arrange(
            ctx,
            self.child_rect(bounds, first_main + divider_main, second_main),
        );
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.first.paint(ctx);
        self.divider.paint(ctx);
        self.second.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.first.semantics(ctx);
        self.divider.semantics(ctx);
        self.second.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.first.visit_children(visitor);
        self.divider.visit_children(visitor);
        self.second.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.first.visit_children_mut(visitor);
        self.divider.visit_children_mut(visitor);
        self.second.visit_children_mut(visitor);
    }
}

pub struct Flex {
    style: FlexStyle,
    items: Vec<FlexItem>,
    children: WidgetChildren,
    viewport_paint: bool,
    measured: Option<MeasuredFlex>,
}

/// Where a committed measure put the children of a [`Flex`], with what that
/// layout was made from, so that arranging can tell whether it still holds.
struct MeasuredFlex {
    style: FlexStyle,
    items: Vec<FlexItem>,
    /// The sizes and any baselines from the child measurements.
    children: Vec<FlexItemMeasure>,
    layout: FlexLayout,
}

impl Flex {
    pub fn new(axis: Axis) -> Self {
        Self {
            style: FlexStyle::new(axis),
            items: Vec::new(),
            children: WidgetChildren::new(),
            viewport_paint: false,
            measured: None,
        }
    }

    /// Skip painting eligible offscreen children while preserving layout,
    /// input and accessibility for the entire flex. Defaults to false.
    /// Custom widgets can opt in with [`Widget::can_skip_paint`].
    pub fn viewport_paint(mut self, enabled: bool) -> Self {
        self.viewport_paint = enabled;
        self
    }

    pub fn horizontal() -> Self {
        Self::new(Axis::Horizontal)
    }

    pub fn vertical() -> Self {
        Self::new(Axis::Vertical)
    }

    pub fn with_style(mut self, style: FlexStyle) -> Self {
        self.style = style;
        self
    }

    pub fn wrap(mut self, wrap: FlexWrap) -> Self {
        self.style = self.style.wrap(wrap);
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.style = self.style.gap(gap);
        self
    }

    pub fn main_gap(mut self, gap: f32) -> Self {
        self.style = self.style.main_gap(gap);
        self
    }

    pub fn cross_gap(mut self, gap: f32) -> Self {
        self.style = self.style.cross_gap(gap);
        self
    }

    pub fn justify(mut self, justify: FlexJustify) -> Self {
        self.style = self.style.justify(justify);
        self
    }

    /// Where children sit across the flex: up and down in a row, side to
    /// side in a column. Unless this is set they stretch, each as deep as
    /// its line. [`Alignment::Baseline`] lines up the first baselines of
    /// the children of a row, which they report through
    /// [`Widget::first_baseline`]. See [`FlexStyle::align_items`].
    pub fn align_items(mut self, alignment: Alignment) -> Self {
        self.style = self.style.align_items(alignment);
        self
    }

    /// Where the lines of a wrapping flex sit across the room they leave.
    /// Unless this is set they share that room. See
    /// [`FlexStyle::align_content`].
    pub fn align_content(mut self, alignment: FlexAlignContent) -> Self {
        self.style = self.style.align_content(alignment);
        self
    }

    pub fn with_child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.items.push(FlexItem::new());
        self
    }

    pub fn with_item<W>(mut self, child: W, item: FlexItem) -> Self
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.items.push(item);
        self
    }

    pub fn spacer(mut self) -> Self {
        self.push_spacer();
        self
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.items.push(FlexItem::new());
    }

    pub fn push_item<W>(&mut self, child: W, item: FlexItem)
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.items.push(item);
    }

    pub fn push_spacer(&mut self) {
        self.children.push(SizedBox::new());
        self.items.push(FlexItem::fill());
    }

    pub const fn style(&self) -> FlexStyle {
        self.style
    }

    /// Each child's [`FlexItem`] layout settings, in child order.
    pub fn flex_items(&self) -> &[FlexItem] {
        &self.items
    }

    pub fn flex_items_mut(&mut self) -> &mut [FlexItem] {
        &mut self.items
    }

    /// The [`FlexItem`] layout settings of child `index`.
    pub fn flex_item(&self, index: usize) -> Option<FlexItem> {
        self.items.get(index).copied()
    }

    /// Replace the [`FlexItem`] layout settings of child `index`, returning
    /// whether that child exists.
    pub fn set_flex_item(&mut self, index: usize, item: FlexItem) -> bool {
        let Some(slot) = self.items.get_mut(index) else {
            return false;
        };
        *slot = item;
        true
    }

    pub fn children(&self) -> &[WidgetPod] {
        self.children.as_slice()
    }

    pub fn children_mut(&mut self) -> &mut [WidgetPod] {
        self.children.as_mut_slice()
    }
}

impl Flex {
    // A non-wrapping column of ordinary auto items asks for their total
    // height plus gaps. When every child declares that height only clamps
    // its size, the widths are also known from that first query. A final
    // measure must still allocate the heights and commit each item.
    fn probe_auto_column(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
    ) -> Option<Size> {
        if self.style.axis != Axis::Vertical
            || self.style.wrap != FlexWrap::NoWrap
            || constraints.min.width > constraints.max.width
            || !self.style.main_gap.is_finite()
            || self.style.main_gap < 0.0
            || !self.items.iter().all(|item| *item == FlexItem::new())
            || !self
                .children
                .as_slice()
                .iter()
                .all(WidgetPod::clamps_probe_height)
        {
            return None;
        }
        let width = constraints.max.width.max(0.0);
        let fixed = self.style.align_items == Alignment::Stretch
            && constraints.min.width == width
            && width.is_finite();
        let available = Constraints::new(
            Size::new(if fixed { width } else { 0.0 }, 0.0),
            Size::new(width, f32::INFINITY),
        );
        let mut natural = Size::ZERO;
        for child in self.children.as_mut_slice() {
            let size = available.clamp(child.probe_measure(ctx, available));
            natural.width = natural.width.max(size.width);
            natural.height += size.height;
        }
        natural.height += self.style.main_gap * self.items.len().saturating_sub(1) as f32;
        Some(constraints.clamp(natural))
    }

    fn measure_flex(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        commit: bool,
    ) -> Size {
        let axis = self.style.axis;
        let style = self.style;
        // Only the items of a row that align by baseline need one.
        let aligns_by_baseline = |item: &FlexItem| {
            axis == Axis::Horizontal
                && item.align_self.unwrap_or(style.align_items) == Alignment::Baseline
        };
        // Probes leave the committed layout alone. Reuse its child buffers
        // only when a new measure is about to replace it.
        let mut old = if commit { self.measured.take() } else { None };
        let mut children = old
            .as_mut()
            .map(|m| std::mem::take(&mut m.children))
            .unwrap_or_default();
        if commit {
            children.resize(self.items.len(), FlexItemMeasure::default());
        }
        let layout = flex_layout_with_probes(style, &self.items, constraints, |index, c, phase| {
            let child = &mut self.children.as_mut_slice()[index];
            let wants_baseline = aligns_by_baseline(&self.items[index]);
            match phase {
                FlexMeasurePhase::Probe => {
                    let main = child.probe_measure_axis(ctx, c, axis);
                    FlexItemMeasure::new(match axis {
                        Axis::Horizontal => Size::new(main, 0.0),
                        Axis::Vertical => Size::new(0.0, main),
                    })
                }
                // A child reports its baseline for the layout it committed,
                // so even a size-only query of the flex measures one that
                // aligns by baseline.
                FlexMeasurePhase::Commit if commit || wants_baseline => {
                    let size = child.measure(ctx, c);
                    let baseline = wants_baseline
                        .then(|| child.first_baseline(ctx, size))
                        .flatten();
                    let measure = FlexItemMeasure::new(size).baseline(baseline);
                    if commit {
                        children[index] = measure;
                    }
                    measure
                }
                FlexMeasurePhase::Commit => FlexItemMeasure::new(child.probe_measure(ctx, c)),
            }
        });
        let size = layout.size;
        if commit {
            let mut items = old.map(|m| m.items).unwrap_or_default();
            items.clone_from(&self.items);
            self.measured = Some(MeasuredFlex {
                style: self.style,
                items,
                children,
                layout,
            });
        }
        size
    }

    /// Borrow the committed layout when the children, style and assigned
    /// size still match. Only the returned layout remains borrowed, so
    /// arrange can walk the children directly without copying every rect.
    fn layout_at<'a>(
        measured: Option<&'a MeasuredFlex>,
        style: FlexStyle,
        items: &[FlexItem],
        children: &[WidgetPod],
        size: Size,
    ) -> Cow<'a, FlexLayout> {
        if let Some(measured) = measured
            && measured.children.len() == children.len()
            && children
                .iter()
                .zip(&measured.children)
                .all(|(child, item)| child.measured_size() == item.size)
        {
            if measured.layout.size == size && measured.style == style && measured.items == items {
                return Cow::Borrowed(&measured.layout);
            }
            return Cow::Owned(arrange_flex(style, items, size, &measured.children));
        }
        let measures = children
            .iter()
            .map(WidgetPod::measured_size)
            .collect::<Vec<_>>();
        Cow::Owned(arrange_flex(style, items, size, &measures))
    }
}

impl Widget for Flex {
    fn supports_output_reuse(&self) -> bool {
        true
    }
    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        let extent = |size: Size| match axis {
            Axis::Horizontal => size.width,
            Axis::Vertical => size.height,
        };
        if extent(constraints.min) == extent(constraints.max) {
            return extent(constraints.min);
        }
        if axis != self.style.axis {
            return extent(self.measure_size(ctx, constraints));
        }
        flex_main_size(self.style, &self.items, constraints, |index, c| {
            self.children.as_mut_slice()[index].probe_measure_axis(ctx, c, axis)
        })
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if let Some(size) = self.probe_auto_column(ctx, constraints) {
            return size;
        }
        self.measure_flex(ctx, constraints, false)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_flex(ctx, constraints, true)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        // As in CSS: the baseline the first line's items aligned by
        // baseline share, or else that of the first item, which one
        // without a baseline has at its bottom edge.
        let layout = Self::layout_at(
            self.measured.as_ref(),
            self.style,
            &self.items,
            self.children.as_slice(),
            size,
        );
        if let Some(baseline) = layout.lines.first().and_then(|line| line.baseline) {
            return Some(baseline);
        }
        let first = layout.items.first()?;
        let child = self.children.as_slice().first()?;
        Some(
            first.rect.y()
                + child
                    .first_baseline(ctx, first.rect.size)
                    .unwrap_or(first.rect.height()),
        )
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        // A flex arranged at the size it was measured at places its children
        // where that measure put them. Arranged at another size, or without
        // such a measure, it resolves a layout from the sizes its children
        // were last measured at, and the baselines that measure found.
        let layout = Self::layout_at(
            self.measured.as_ref(),
            self.style,
            &self.items,
            self.children.as_slice(),
            bounds.size,
        );
        for (index, item) in layout.items.iter().enumerate() {
            self.children
                .arrange_child(index, ctx, item.rect.translate(bounds.origin.to_vector()));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        paint_children(&self.children, ctx, self.viewport_paint);
    }

    fn can_skip_paint(&self, _: Rect, viewport: Rect, ctx: &PaintCtx) -> bool {
        can_skip_children(&self.children, viewport, ctx)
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

pub struct SwitchView {
    selected: usize,
    selected_reader: Option<Box<dyn Fn() -> usize>>,
    selected_source: Option<Arc<dyn Observable<usize>>>,
    children: WidgetChildren,
}

impl SwitchView {
    pub fn new() -> Self {
        Self {
            selected: 0,
            selected_reader: None,
            selected_source: None,
            children: WidgetChildren::new(),
        }
    }

    pub fn selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self.selected_reader = None;
        self.selected_source = None;
        self
    }

    pub fn selected_when<F>(mut self, selected: F) -> Self
    where
        F: Fn() -> usize + 'static,
    {
        self.selected_reader = Some(Box::new(selected));
        self.selected_source = None;
        self
    }

    /// Bind the active child index to an observable value while retaining all
    /// child widget pods and their local state.
    pub fn selected_from<O>(mut self, selected: O) -> Self
    where
        O: Observable<usize> + 'static,
    {
        self.selected = selected.get();
        self.selected_reader = None;
        self.selected_source = Some(Arc::new(selected));
        self
    }

    pub fn with_child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        self.children.push(child);
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.active_index()
    }

    pub fn children(&self) -> &[WidgetPod] {
        self.children.as_slice()
    }

    pub fn children_mut(&mut self) -> &mut [WidgetPod] {
        self.children.as_mut_slice()
    }

    fn active_index(&self) -> Option<usize> {
        let selected = self
            .selected_source
            .as_ref()
            .map(|source| source.get())
            .or_else(|| self.selected_reader.as_ref().map(|reader| reader()))
            .unwrap_or(self.selected);
        (selected < self.children.as_slice().len()).then_some(selected)
    }
}

impl Default for SwitchView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SwitchView {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if let Some(source) = &self.selected_source {
            self.selected = ctx.observe(source.as_ref());
        }
        let Some(index) = self.active_index() else {
            return constraints.clamp(Size::ZERO);
        };

        self.children.as_mut_slice()[index].measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if let Some(index) = self.active_index() {
            self.children.as_mut_slice()[index].arrange(ctx, bounds);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if let Some(index) = self.active_index() {
            self.children.as_slice()[index].paint(ctx);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(index) = self.active_index() {
            self.children.as_slice()[index].semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if let Some(index) = self.active_index() {
            visitor.visit(&self.children.as_slice()[index]);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if let Some(index) = self.active_index() {
            visitor.visit(&mut self.children.as_mut_slice()[index]);
        }
    }
}

/// Hosts a child subtree that is rebuilt whenever a caller-supplied key changes.
///
/// This is useful for composed widgets whose child list is fixed at construction time, such as
/// segmented views, breadcrumbs, and virtualized tables. The container checks the key during
/// measure, on pointer release, and on redraw. When the key changes it replaces the child pod and
/// requests a fresh layout/paint pass.
pub struct RebuildOnChange<K: PartialEq + Clone> {
    key_fn: Option<Box<dyn Fn() -> K>>,
    key_source: Option<Arc<dyn Observable<K>>>,
    build: Box<dyn Fn(&K) -> WidgetPod>,
    last_key: K,
    child: WidgetPod,
}

impl<K: PartialEq + Clone> RebuildOnChange<K> {
    /// Rebuild from the key `key_fn` returns, read during measure, on
    /// pointer release, and on redraw.
    pub fn key_when<KF, BF>(key_fn: KF, build: BF) -> Self
    where
        KF: Fn() -> K + 'static,
        BF: Fn(&K) -> WidgetPod + 'static,
    {
        let last_key = key_fn();
        let child = build(&last_key);
        Self {
            key_fn: Some(Box::new(key_fn)),
            key_source: None,
            build: Box::new(build),
            last_key,
            child,
        }
    }

    /// Rebuild from an observable structural key.
    ///
    /// Unlike [`Self::key_when`], this form wakes the runtime and targets
    /// this host automatically when the key changes.
    pub fn key_from<O, BF>(key_source: O, build: BF) -> Self
    where
        O: Observable<K> + 'static,
        BF: Fn(&K) -> WidgetPod + 'static,
        K: 'static,
    {
        let last_key = key_source.get();
        let child = build(&last_key);
        Self {
            key_fn: None,
            key_source: Some(Arc::new(key_source)),
            build: Box::new(build),
            last_key,
            child,
        }
    }

    fn current_key(&self) -> K {
        self.key_source
            .as_ref()
            .map(|source| source.get())
            .or_else(|| self.key_fn.as_ref().map(|key_fn| key_fn()))
            .expect("RebuildOnChange requires a key reader or observable")
    }

    pub fn refresh(&mut self) -> bool {
        let key = self.current_key();
        if key != self.last_key {
            self.child = (self.build)(&key);
            self.last_key = key;
            true
        } else {
            false
        }
    }

    pub fn child_pod(&self) -> &WidgetPod {
        &self.child
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        &mut self.child
    }
}

impl<K: PartialEq + Clone + 'static> Widget for RebuildOnChange<K> {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Some(source) = &self.key_source {
            let _ = ctx.observe(source.as_ref(), InvalidationKind::Measure);
        }
        let pointer_up = matches!(
            event,
            Event::Pointer(pointer) if matches!(pointer.kind, PointerEventKind::Up)
        );
        let redraw = matches!(event, Event::Window(WindowEvent::RedrawRequested));
        if (pointer_up || redraw) && self.refresh() {
            ctx.record_rebuild(
                std::any::type_name::<Self>(),
                "caller-supplied structural key changed",
            );
            ctx.request_measure();
            ctx.request_arrange();
            ctx.request_paint();
            ctx.request_semantics();
        }
    }

    fn command(&mut self, ctx: &mut EventCtx, command: &Command<'_>) {
        if command.is(REACTIVE_CHANGED) && self.refresh() {
            ctx.record_rebuild(
                std::any::type_name::<Self>(),
                "observable structural key changed",
            );
            ctx.request_measure();
            ctx.request_arrange();
            ctx.request_paint();
            ctx.request_semantics();
            ctx.set_handled();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if let Some(source) = &self.key_source {
            let _ = ctx.observe(source.as_ref());
        }
        if self.refresh() {
            ctx.record_rebuild(
                std::any::type_name::<Self>(),
                "caller-supplied structural key changed during measure",
            );
        }
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        visitor.visit(&self.child);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        visitor.visit(&mut self.child);
    }
}

/// Hosts a child subtree that is rebuilt whenever layout constraints resolve to a new key.
///
/// This is useful for breakpoint-driven layouts where the available width or height changes which
/// control set should be mounted. The container owns the child replacement and invalidation; the
/// caller only provides the key derivation and child builder.
pub struct RebuildOnConstraints<K: PartialEq + Clone> {
    key_fn: Box<dyn Fn(Constraints) -> K>,
    build: Box<dyn Fn(&K) -> WidgetPod>,
    last_key: K,
    child: WidgetPod,
}

impl<K: PartialEq + Clone> RebuildOnConstraints<K> {
    pub fn new<KF, BF>(initial_key: K, key_fn: KF, build: BF) -> Self
    where
        KF: Fn(Constraints) -> K + 'static,
        BF: Fn(&K) -> WidgetPod + 'static,
    {
        let child = build(&initial_key);
        Self {
            key_fn: Box::new(key_fn),
            build: Box::new(build),
            last_key: initial_key,
            child,
        }
    }

    pub fn refresh_for_constraints(&mut self, constraints: Constraints) -> bool {
        let key = (self.key_fn)(constraints);
        if key != self.last_key {
            self.child = (self.build)(&key);
            self.last_key = key;
            true
        } else {
            false
        }
    }

    pub fn child_pod(&self) -> &WidgetPod {
        &self.child
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        &mut self.child
    }
}

impl<K: PartialEq + Clone + 'static> Widget for RebuildOnConstraints<K> {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let pointer_up = matches!(
            event,
            Event::Pointer(pointer) if matches!(pointer.kind, PointerEventKind::Up)
        );
        let redraw = matches!(event, Event::Window(WindowEvent::RedrawRequested));
        let bounds = ctx.bounds();
        if (pointer_up || redraw)
            && self.refresh_for_constraints(Constraints::tight(Size::new(
                bounds.width(),
                bounds.height(),
            )))
        {
            ctx.record_rebuild(
                std::any::type_name::<Self>(),
                "constraint-derived structural key changed",
            );
            ctx.request_measure();
            ctx.request_arrange();
            ctx.request_paint();
            ctx.request_semantics();
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if self.refresh_for_constraints(constraints) {
            ctx.record_rebuild(
                std::any::type_name::<Self>(),
                "constraint-derived structural key changed during measure",
            );
        }
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        visitor.visit(&self.child);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        visitor.visit(&mut self.child);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAxes {
    None,
    Vertical,
    Horizontal,
    Both,
}

impl ScrollAxes {
    const fn allows_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    const fn allows_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// How far a touch moves before it scrolls rather than presses.
pub(crate) const TOUCH_SCROLL_DRAG_THRESHOLD: f32 = 4.0;

/// How close to a scroll view's edge a drag starts scrolling it.
const DRAG_AUTO_SCROLL_EDGE: f32 = 40.0;
/// How fast a drag at the very edge scrolls, in pixels a second.
const DRAG_AUTO_SCROLL_SPEED: f32 = 1_200.0;

/// Scrolling a scroll view while a drag hovers near its edges.
#[derive(Debug, Clone, Copy)]
struct DragAutoScroll {
    enabled: bool,
    /// Pixels a second; zero when the drag is not near an edge.
    velocity: Vector,
}

impl Default for DragAutoScroll {
    fn default() -> Self {
        Self {
            enabled: true,
            velocity: Vector::ZERO,
        }
    }
}

impl DragAutoScroll {
    fn is_scrolling(&self) -> bool {
        self.velocity != Vector::ZERO
    }

    fn stop(&mut self) {
        self.velocity = Vector::ZERO;
    }

    /// Follow `drag` over a scroll view showing `viewport`, which scrolls
    /// along the axes marked in `axes` (horizontal, vertical).
    fn follow(&mut self, ctx: &mut EventCtx, drag: &DragEvent, viewport: Rect, axes: (bool, bool)) {
        if !self.enabled {
            return;
        }
        let was_scrolling = self.is_scrolling();
        match drag.kind {
            DragEventKind::Enter | DragEventKind::Over => {
                let speed = |scrolls: bool, position: f32, start: f32, end: f32| {
                    if scrolls {
                        drag_edge_speed(position, start, end)
                    } else {
                        0.0
                    }
                };
                self.velocity = Vector::new(
                    speed(axes.0, drag.position.x, viewport.x(), viewport.max_x()),
                    speed(axes.1, drag.position.y, viewport.y(), viewport.max_y()),
                );
            }
            DragEventKind::Leave if drag.target == Some(ctx.widget_id()) => self.stop(),
            DragEventKind::Drop | DragEventKind::End => self.stop(),
            DragEventKind::Leave => {}
        }
        if self.is_scrolling() && !was_scrolling {
            ctx.request_animation_frame();
        }
    }

    /// How far to scroll for a frame `delta` seconds after the last one.
    fn step(&self, delta: f64) -> Vector {
        // A long gap, like the first frame after a pause, would jump.
        let seconds = delta.clamp(0.0, 1.0 / 20.0) as f32;
        Vector::new(self.velocity.x * seconds, self.velocity.y * seconds)
    }
}

/// Signed scrolling speed for a drag at `position` along an axis whose
/// visible span is `start..end`: faster the closer it is to either edge.
fn drag_edge_speed(position: f32, start: f32, end: f32) -> f32 {
    let zone = DRAG_AUTO_SCROLL_EDGE.min((end - start) / 4.0);
    if zone <= 0.0 {
        return 0.0;
    }
    let ramp = |distance: f32| {
        let closeness = 1.0 - (distance / zone).clamp(0.0, 1.0);
        closeness * closeness * DRAG_AUTO_SCROLL_SPEED
    };
    if position < start + zone {
        -ramp(position - start)
    } else if position > end - zone {
        ramp(end - position)
    } else {
        0.0
    }
}

/// How far back before release a touch drag's speed is measured, in seconds.
const TOUCH_VELOCITY_WINDOW: f64 = 0.1;
/// A finger that rested this long before lifting releases without speed.
const TOUCH_VELOCITY_STALE: f64 = 0.05;
const TOUCH_VELOCITY_SAMPLES: usize = 8;
/// How quickly a fling slows, per second: velocity decays by `e^-friction`
/// each second, close to the 0.998-per-millisecond deceleration of iOS.
const TOUCH_FLING_FRICTION: f32 = 2.0;
/// Release speeds below this, in pixels a second, stop where they lift.
const TOUCH_FLING_MIN_SPEED: f32 = 60.0;
/// A fling ends once it slows below this, in pixels a second.
const TOUCH_FLING_STOP_SPEED: f32 = 12.0;
const TOUCH_FLING_MAX_SPEED: f32 = 8_000.0;

/// Recent positions of a touch drag, for its speed when the finger lifts.
#[derive(Debug, Clone, Copy)]
struct TouchVelocity {
    samples: [(f64, Point); TOUCH_VELOCITY_SAMPLES],
    len: usize,
    next: usize,
}

impl TouchVelocity {
    fn new(time: f64, position: Point) -> Self {
        let mut velocity = Self {
            samples: [(time, position); TOUCH_VELOCITY_SAMPLES],
            len: 0,
            next: 0,
        };
        velocity.push(time, position);
        velocity
    }

    fn push(&mut self, time: f64, position: Point) {
        self.samples[self.next] = (time, position);
        self.next = (self.next + 1) % TOUCH_VELOCITY_SAMPLES;
        self.len = (self.len + 1).min(TOUCH_VELOCITY_SAMPLES);
    }

    fn sample(&self, back: usize) -> (f64, Point) {
        self.samples[(self.next + TOUCH_VELOCITY_SAMPLES - back) % TOUCH_VELOCITY_SAMPLES]
    }

    /// The finger's velocity in pixels a second as it lifts at `time`.
    fn release(&self, time: f64) -> Vector {
        if self.len < 2 {
            return Vector::ZERO;
        }
        let newest = self.sample(1);
        if time - newest.0 > TOUCH_VELOCITY_STALE {
            return Vector::ZERO;
        }
        let mut oldest = newest;
        for back in 2..=self.len {
            let sample = self.sample(back);
            if newest.0 - sample.0 > TOUCH_VELOCITY_WINDOW {
                break;
            }
            oldest = sample;
        }
        let span = newest.0 - oldest.0;
        if span <= f64::EPSILON {
            return Vector::ZERO;
        }
        let distance = newest.1 - oldest.1;
        let span = span as f32;
        Vector::new(distance.x / span, distance.y / span)
    }
}

/// Scrolling that coasts on after a touch drag lets go, slowing to a stop.
#[derive(Debug, Clone, Copy, Default)]
struct TouchFling {
    /// Scroll offset change in pixels a second; zero when not coasting.
    velocity: Vector,
}

impl TouchFling {
    fn is_active(&self) -> bool {
        self.velocity != Vector::ZERO
    }

    /// Stop coasting, reporting whether it was.
    fn stop(&mut self) -> bool {
        let was_active = self.is_active();
        self.velocity = Vector::ZERO;
        was_active
    }

    /// Coast at `velocity`, in scroll offset pixels a second, when it is
    /// fast enough to be a fling.
    fn start(&mut self, ctx: &mut EventCtx, velocity: Vector) {
        let speed = velocity.x.hypot(velocity.y);
        if !speed.is_finite() || speed < TOUCH_FLING_MIN_SPEED {
            self.stop();
            return;
        }
        let scale = (TOUCH_FLING_MAX_SPEED / speed).min(1.0);
        self.velocity = Vector::new(velocity.x * scale, velocity.y * scale);
        ctx.request_animation_frame();
    }

    /// How far to scroll for a frame `delta` seconds after the last one,
    /// slowing the fling by as much.
    fn step(&mut self, delta: f64) -> Vector {
        // A long gap, like the first frame after a pause, would jump.
        let seconds = delta.clamp(0.0, 1.0 / 20.0) as f32;
        let decay = (-TOUCH_FLING_FRICTION * seconds).exp();
        // The distance covered while the velocity decays over the frame.
        let travel = (1.0 - decay) / TOUCH_FLING_FRICTION;
        let step = Vector::new(self.velocity.x * travel, self.velocity.y * travel);
        self.velocity = Vector::new(self.velocity.x * decay, self.velocity.y * decay);
        if self.velocity.x.hypot(self.velocity.y) < TOUCH_FLING_STOP_SPEED {
            self.stop();
        }
        step
    }

    /// Drop the motion along any axis where `step` moved nothing, as at a
    /// scroll limit.
    fn block(&mut self, step: Vector, moved: Vector) {
        if step.x != 0.0 && moved.x.abs() <= f32::EPSILON {
            self.velocity.x = 0.0;
        }
        if step.y != 0.0 && moved.y.abs() <= f32::EPSILON {
            self.velocity.y = 0.0;
        }
    }
}

type OffsetChangeCallback = Rc<dyn Fn(Vector)>;
type OffsetChangeCallbackWithCtx = Rc<dyn Fn(&mut EventCtx, Vector)>;

/// A scroll view's `on_offset_change` callbacks and the offset they last saw.
#[derive(Default)]
struct OffsetChange {
    callback: Option<OffsetChangeCallback>,
    callback_with_ctx: Option<OffsetChangeCallbackWithCtx>,
    notified: Vector,
}

impl OffsetChange {
    fn is_watched(&self) -> bool {
        self.callback.is_some() || self.callback_with_ctx.is_some()
    }

    /// Tell the callbacks about `offset` if it differs from what they saw.
    fn notify(&mut self, ctx: &mut EventCtx, offset: Vector) {
        if offset == self.notified {
            return;
        }
        self.notified = offset;
        if let Some(callback) = self.callback.clone() {
            callback(offset);
        }
        if let Some(callback) = self.callback_with_ctx.clone() {
            callback(ctx, offset);
        }
    }

    /// Layout moved the view to `offset`, as for a scroll bar drag or a
    /// jump to an item. Layout has no event context to pass, so the
    /// callbacks hear about it on the next animation frame.
    fn defer<C>(&self, ctx: &mut C, offset: Vector)
    where
        C: ScrollInvalidationCtx,
    {
        if offset != self.notified && self.is_watched() {
            ctx.request_animation_frame();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TouchScrollGesture {
    pointer_id: u64,
    start_position: Point,
    dragging: bool,
    velocity: TouchVelocity,
}

impl TouchScrollGesture {
    fn new(pointer: &PointerEvent, time: f64) -> Self {
        Self {
            pointer_id: pointer.pointer_id,
            start_position: pointer.position,
            dragging: false,
            velocity: TouchVelocity::new(time, pointer.position),
        }
    }

    /// The scroll velocity to coast at when the finger lifts at `time`:
    /// opposite the finger's, along the axes the view scrolls.
    fn release_velocity(&self, time: f64, axes: ScrollAxes) -> Vector {
        let finger = self.velocity.release(time);
        Vector::new(
            if axes.allows_horizontal() {
                -finger.x
            } else {
                0.0
            },
            if axes.allows_vertical() {
                -finger.y
            } else {
                0.0
            },
        )
    }

    fn matches(self, pointer: &PointerEvent) -> bool {
        self.pointer_id == pointer.pointer_id
    }

    fn passed_threshold(self, pointer: &PointerEvent, axes: ScrollAxes) -> bool {
        let distance = pointer.position - self.start_position;
        let distance_squared = match axes {
            ScrollAxes::None => 0.0,
            ScrollAxes::Vertical => distance.y * distance.y,
            ScrollAxes::Horizontal => distance.x * distance.x,
            ScrollAxes::Both => distance.x * distance.x + distance.y * distance.y,
        };
        distance_squared >= TOUCH_SCROLL_DRAG_THRESHOLD * TOUCH_SCROLL_DRAG_THRESHOLD
    }
}

/// Controls the child's measured extent along a scrollable axis.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum ContentExtent {
    /// Let the child choose its preferred unbounded extent.
    #[default]
    Natural,
    /// Give the child a finite maximum equal to the viewport.
    Viewport,
    /// Keep the child at least as large as the viewport while allowing growth.
    AtLeastViewport,
    /// Keep the child at least as large as an explicit logical-pixel extent.
    AtLeast(f32),
    /// Measure the child at its reported minimum readable extent.
    MinContent,
}

impl ContentExtent {
    fn resolve(self, viewport: f32, minimum_content: f32) -> (f32, f32) {
        let viewport = if viewport.is_finite() {
            viewport.max(0.0)
        } else {
            0.0
        };
        match self {
            Self::Natural => (0.0, f32::INFINITY),
            Self::Viewport => (0.0, viewport),
            Self::AtLeastViewport => (viewport, f32::INFINITY),
            Self::AtLeast(extent) => (
                if extent.is_finite() {
                    extent.max(0.0)
                } else {
                    0.0
                },
                f32::INFINITY,
            ),
            Self::MinContent => {
                let extent = if minimum_content.is_finite() {
                    minimum_content.max(0.0)
                } else {
                    0.0
                };
                (extent, extent)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    Visible,
    Clip,
    Scroll,
    Auto,
}

impl Overflow {
    const fn is_scrollable(self) -> bool {
        matches!(self, Self::Scroll | Self::Auto)
    }

    const fn clips_paint(self) -> bool {
        !matches!(self, Self::Visible)
    }
}

#[derive(Debug, Clone)]
pub struct ScrollState {
    inner: Rc<RefCell<ScrollStateInner>>,
}

#[derive(Debug, Clone)]
struct ScrollStateInner {
    axes: ScrollAxes,
    viewport: Size,
    content_size: Size,
    offset: Vector,
    pending_virtual_item: Option<usize>,
    /// Share the latest measured offsets with the view. Scrolling can
    /// arrange many times without changing a single row's height.
    virtual_item_offsets: Option<Rc<Vec<f32>>>,
    /// Set by a bound view that measures only the children near its
    /// viewport: the offsets, exclusive, it can move to without bringing in
    /// a child it has not measured. A move outside them must measure the
    /// view again and not only arrange it.
    measure_free_offsets: Option<(f32, f32)>,
    /// A measure of the bound view was requested for the view itself, which
    /// measures every child it reaches from scratch.
    view_measure_requested: bool,
    scroll_view_id: Option<WidgetId>,
    scroll_content_id: Option<WidgetId>,
    scroll_bar_ids: Vec<WidgetId>,
}

impl ScrollState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn viewport_size(&self) -> Size {
        self.inner.borrow().viewport
    }

    pub fn content_size(&self) -> Size {
        self.inner.borrow().content_size
    }

    pub fn current_offset(&self) -> Vector {
        let inner = self.inner.borrow();
        clamp_shared_offset(inner.axes, inner.viewport, inner.content_size, inner.offset)
    }

    pub fn max_offset(&self) -> Vector {
        let inner = self.inner.borrow();
        shared_max_offset(inner.viewport, inner.content_size)
    }

    pub(crate) fn bind_scroll_view(&self, scroll_view_id: WidgetId, scroll_content_id: WidgetId) {
        let mut inner = self.inner.borrow_mut();
        if inner.scroll_view_id != Some(scroll_view_id) {
            inner.measure_free_offsets = None;
        }
        inner.scroll_view_id = Some(scroll_view_id);
        inner.scroll_content_id = Some(scroll_content_id);
    }

    fn bind_scroll_bar(&self, scroll_bar_id: WidgetId) {
        let mut inner = self.inner.borrow_mut();
        if !inner.scroll_bar_ids.contains(&scroll_bar_id) {
            inner.scroll_bar_ids.push(scroll_bar_id);
        }
    }

    pub(crate) fn sync_metrics(
        &self,
        axes: ScrollAxes,
        viewport: Size,
        content_size: Size,
    ) -> bool {
        let mut inner = self.inner.borrow_mut();
        let next_offset = clamp_shared_offset(axes, viewport, content_size, inner.offset);
        let changed = inner.axes != axes
            || inner.viewport != viewport
            || inner.content_size != content_size
            || inner.offset != next_offset;
        inner.axes = axes;
        inner.viewport = viewport;
        inner.content_size = content_size;
        inner.offset = next_offset;
        changed
    }

    pub(crate) fn sync_unmeasured_axes(&self, axes: ScrollAxes) {
        let mut inner = self.inner.borrow_mut();
        if inner.viewport == Size::ZERO && inner.content_size == Size::ZERO {
            inner.axes = axes;
            inner.offset = axis_limited_offset(axes, inner.offset);
        }
    }

    /// Updates the shared scroll offset, clamped to the current viewport and
    /// content metrics. Returns whether the effective offset changed.
    ///
    /// Widgets bound to this state observe the new offset on their next layout
    /// pass; event handlers should request the corresponding invalidation.
    pub fn set_offset(&self, offset: Vector) -> bool {
        let mut inner = self.inner.borrow_mut();
        let next_offset = if inner.viewport == Size::ZERO && inner.content_size == Size::ZERO {
            axis_limited_offset(inner.axes, offset)
        } else {
            clamp_shared_offset(inner.axes, inner.viewport, inner.content_size, offset)
        };
        if inner.offset == next_offset {
            return false;
        }
        inner.offset = next_offset;
        true
    }

    /// Queues a virtual-scroll item to align with the viewport start on the
    /// next layout pass. Returns whether the pending request changed.
    ///
    /// Resolving the request during layout keeps the target aligned with the
    /// item's latest measured position, including requests made before the
    /// first render.
    pub fn scroll_to_item(&self, index: usize) -> bool {
        let mut inner = self.inner.borrow_mut();
        if inner.pending_virtual_item == Some(index) {
            return false;
        }
        inner.pending_virtual_item = Some(index);
        true
    }

    /// Queues a virtual-scroll item and invalidates the bound viewport so the
    /// jump is laid out and repainted in the frame requested by an event.
    pub fn scroll_to_item_with_ctx(&self, index: usize, ctx: &mut EventCtx) -> bool {
        if !self.scroll_to_item(index) {
            return false;
        }

        let subscribers = self.subscribers();
        if let Some(scroll_view_id) = subscribers.scroll_view_id {
            let mut inner = self.inner.borrow_mut();
            inner.view_measure_requested = inner.measure_free_offsets.is_some();
            drop(inner);
            for kind in [
                InvalidationKind::Measure,
                InvalidationKind::Paint,
                InvalidationKind::HitTest,
                InvalidationKind::Semantics,
            ] {
                ctx.request(InvalidationRequest::new(
                    InvalidationTarget::Widget(scroll_view_id),
                    kind,
                ));
            }
        }
        for scroll_bar_id in subscribers.scroll_bar_ids {
            request_scroll_bar_refresh(ctx, scroll_bar_id);
        }
        true
    }

    /// Index of the virtual-scroll item whose extent contains the content
    /// offset `y`, measured from the top of the scrolled content. Offsets past
    /// the last item resolve to the last item; returns `None` before the bound
    /// [`VirtualScrollView`] has been laid out or when it has no items.
    ///
    /// Scroll-spy navigation compares this against the current offset, for
    /// example `virtual_item_at(current_offset().y + threshold)`.
    pub fn virtual_item_at(&self, y: f32) -> Option<usize> {
        let inner = self.inner.borrow();
        let offsets = inner.virtual_item_offsets.as_ref()?;
        if offsets.is_empty() {
            return None;
        }
        Some(
            offsets
                .partition_point(|top| *top <= y)
                .saturating_sub(1)
                .min(offsets.len() - 1),
        )
    }

    /// Index of the virtual-scroll item at the top edge of the viewport.
    pub fn first_visible_item(&self) -> Option<usize> {
        self.virtual_item_at(self.current_offset().y)
    }

    /// Content-space top of a virtual-scroll item from the latest layout.
    pub fn virtual_item_offset(&self, index: usize) -> Option<f32> {
        self.inner
            .borrow()
            .virtual_item_offsets
            .as_ref()?
            .get(index)
            .copied()
    }

    fn sync_virtual_item_offsets(&self, offsets: &Rc<Vec<f32>>) {
        self.inner.borrow_mut().virtual_item_offsets = Some(Rc::clone(offsets));
    }

    pub(crate) fn take_pending_virtual_item(&self) -> Option<usize> {
        self.inner.borrow_mut().pending_virtual_item.take()
    }

    fn set_measure_free_offsets(&self, offsets: (f32, f32)) {
        self.inner.borrow_mut().measure_free_offsets = Some(offsets);
    }

    /// Asks for a measure of the bound view when it measures only the
    /// children near its viewport and the offset has moved where it brings
    /// in a child the view has not measured. Returns whether it did.
    fn request_view_measure<C>(&self, ctx: &mut C) -> bool
    where
        C: ScrollInvalidationCtx,
    {
        let mut inner = self.inner.borrow_mut();
        let Some((low, high)) = inner.measure_free_offsets else {
            return false;
        };
        let offset =
            clamp_shared_offset(inner.axes, inner.viewport, inner.content_size, inner.offset).y;
        let Some(scroll_view_id) = inner
            .scroll_view_id
            .filter(|_| offset <= low || offset >= high)
        else {
            return false;
        };
        inner.view_measure_requested = true;
        ctx.push_invalidation(InvalidationRequest::new(
            InvalidationTarget::Widget(scroll_view_id),
            InvalidationKind::Measure,
        ));
        true
    }

    fn take_view_measure_requested(&self) -> bool {
        std::mem::take(&mut self.inner.borrow_mut().view_measure_requested)
    }

    fn pending_virtual_item(&self) -> Option<usize> {
        self.inner.borrow().pending_virtual_item
    }

    pub(crate) fn subscribers(&self) -> ScrollStateSubscribers {
        let inner = self.inner.borrow();
        ScrollStateSubscribers {
            scroll_view_id: inner.scroll_view_id,
            scroll_content_id: inner.scroll_content_id,
            scroll_bar_ids: inner.scroll_bar_ids.clone(),
        }
    }
}

impl Default for ScrollState {
    fn default() -> Self {
        Self {
            inner: Rc::new(RefCell::new(ScrollStateInner {
                axes: ScrollAxes::Vertical,
                viewport: Size::ZERO,
                content_size: Size::ZERO,
                offset: Vector::ZERO,
                pending_virtual_item: None,
                virtual_item_offsets: None,
                measure_free_offsets: None,
                view_measure_requested: false,
                scroll_view_id: None,
                scroll_content_id: None,
                scroll_bar_ids: Vec::new(),
            })),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ScrollStateSubscribers {
    pub(crate) scroll_view_id: Option<WidgetId>,
    pub(crate) scroll_content_id: Option<WidgetId>,
    pub(crate) scroll_bar_ids: Vec<WidgetId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollBarAxis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollBarAppearance {
    Gutter,
    Overlay,
}

#[derive(Debug, Clone, Copy)]
struct ScrollBarMetrics {
    track: Rect,
    thumb: Rect,
    max_scroll: f32,
}

/// Widget state progress the runtime animates (see [`Progress`]).
type AnimatedScalar = crate::Progress;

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

/// Colors of a scroll bar, set on the widget that shows the bar. A field left
/// unset resolves from the semantic roles of that widget's theme on every
/// paint, so a bar with some colors of its own follows the theme in the
/// others.
///
/// A bar draws each part at the opacity of its state: an overlay bar is
/// fainter at rest than under the pointer. The alpha of a color set here
/// scales that opacity, so a transparent `track` leaves the thumb alone.
///
/// ```ignore
/// use sui::prelude::*;
///
/// // A track and a thumb of the view's own, in every theme.
/// let fixed = ScrollView::vertical(rows).scroll_bar_colors(ScrollBarColors {
///     track: Some(Color::TRANSPARENT),
///     thumb: Some(Color::rgba(0.5, 0.5, 0.5, 1.0)),
///     ..ScrollBarColors::default()
/// });
///
/// // Colors made from the theme the view inherits, and made again when that
/// // theme changes.
/// let muted = ScrollView::vertical(rows).scroll_bar_colors_with_theme(|theme| ScrollBarColors {
///     thumb: Some(theme.palette.border),
///     ..ScrollBarColors::default()
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollBarColors {
    /// The track the thumb moves in.
    pub track: Option<Color>,
    /// The thumb at rest.
    pub thumb: Option<Color>,
    /// The thumb under the pointer, or with keyboard focus.
    pub thumb_hover: Option<Color>,
    /// The thumb while it is dragged.
    pub thumb_active: Option<Color>,
    /// The outline of the thumb.
    pub border: Option<Color>,
}

/// Where a widget that shows a scroll bar takes the bar's colors from.
#[derive(Clone, Default)]
pub(crate) enum ScrollBarColorSource {
    /// The roles of the widget's theme alone.
    #[default]
    Theme,
    /// Colors that stay as they are.
    Fixed(ScrollBarColors),
    /// Colors made from the widget's theme.
    WithTheme(Rc<dyn Fn(&DefaultTheme) -> ScrollBarColors>),
}

impl ScrollBarColorSource {
    pub(crate) fn with_theme(make: impl Fn(&DefaultTheme) -> ScrollBarColors + 'static) -> Self {
        Self::WithTheme(Rc::new(make))
    }

    /// The colors the widget has of its own, in `theme`.
    pub(crate) fn resolve(&self, theme: &DefaultTheme) -> ScrollBarColors {
        match self {
            Self::Theme => ScrollBarColors::default(),
            Self::Fixed(colors) => *colors,
            Self::WithTheme(make) => make(theme),
        }
    }
}

/// One color of a scroll bar, with the share of its state's opacity the
/// color is drawn at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollBarPart {
    pub(crate) color: Color,
    pub(crate) opacity: f32,
}

impl ScrollBarPart {
    /// The color `set` on the widget, at that color's own alpha, or else the
    /// theme's `role` at full strength.
    pub(crate) fn new(set: Option<Color>, role: Color) -> Self {
        match set {
            Some(color) => Self {
                color,
                opacity: color.alpha.clamp(0.0, 1.0),
            },
            None => Self {
                color: role,
                opacity: 1.0,
            },
        }
    }

    fn mix(self, to: Self, amount: f32) -> Self {
        Self {
            color: mix_color(self.color, to.color, amount),
            opacity: self.opacity + (to.opacity - self.opacity) * amount.clamp(0.0, 1.0),
        }
    }
}

pub struct ScrollBar {
    theme: WidgetTheme,
    colors: ScrollBarColorSource,
    state: ScrollState,
    axis: ScrollBarAxis,
    name: Option<String>,
    width: Option<f32>,
    hovered: bool,
    dragging: bool,
    hover_animation: AnimatedScalar,
    drag_animation: AnimatedScalar,
    focus_animation: AnimatedScalar,
    pointer_id: Option<u64>,
    drag_thumb_offset: f32,
    appearance: ScrollBarAppearance,
    focusable: bool,
}

impl ScrollBar {
    pub fn vertical(state: ScrollState) -> Self {
        Self {
            theme: WidgetTheme::default(),
            colors: ScrollBarColorSource::Theme,
            state,
            axis: ScrollBarAxis::Vertical,
            name: None,
            width: None,
            hovered: false,
            dragging: false,
            hover_animation: AnimatedScalar::new(0.0),
            drag_animation: AnimatedScalar::new(0.0),
            focus_animation: AnimatedScalar::new(0.0),
            pointer_id: None,
            drag_thumb_offset: 0.0,
            appearance: ScrollBarAppearance::Gutter,
            focusable: true,
        }
    }

    pub fn horizontal(state: ScrollState) -> Self {
        Self {
            axis: ScrollBarAxis::Horizontal,
            ..Self::vertical(state)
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

    /// Sets colors of the bar's own. A field left unset keeps following the
    /// bar's theme. See [`ScrollBarColors`].
    pub fn colors(mut self, colors: ScrollBarColors) -> Self {
        self.colors = ScrollBarColorSource::Fixed(colors);
        self
    }

    /// Makes the bar's colors from its theme, and again whenever that theme
    /// changes. A field `colors` leaves unset keeps following the theme.
    pub fn colors_with_theme(
        mut self,
        colors: impl Fn(&DefaultTheme) -> ScrollBarColors + 'static,
    ) -> Self {
        self.colors = ScrollBarColorSource::with_theme(colors);
        self
    }

    /// Takes its colors from where the widget that builds the bar takes
    /// them.
    pub(crate) fn colors_from(mut self, colors: &ScrollBarColorSource) -> Self {
        self.colors = colors.clone();
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width.max(8.0));
        self
    }

    fn overlay(mut self) -> Self {
        self.appearance = ScrollBarAppearance::Overlay;
        self.focusable = false;
        self
    }

    fn resolved_width(&self) -> f32 {
        let theme = self.resolved_theme();
        self.width.unwrap_or(theme.metrics.scroll_bar_thickness)
    }

    fn resolved_track_width(&self, clock: &impl FrameClock) -> f32 {
        let expanded = self.resolved_width();
        match self.appearance {
            ScrollBarAppearance::Gutter => expanded,
            ScrollBarAppearance::Overlay => {
                let collapsed = OVERLAY_SCROLL_BAR_IDLE_THICKNESS.min(expanded);
                collapsed + (expanded - collapsed) * self.hover_animation.get(clock).clamp(0.0, 1.0)
            }
        }
    }

    fn resolved_min_thumb_length(&self) -> f32 {
        self.resolved_theme().metrics.scroll_bar_min_thumb_length
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn track_rect(&self, bounds: Rect, clock: &impl FrameClock) -> Rect {
        let width = self.resolved_track_width(clock);
        match self.axis {
            ScrollBarAxis::Vertical => {
                let x = match self.appearance {
                    ScrollBarAppearance::Gutter => {
                        bounds.x() + ((bounds.width() - width) * 0.5).max(0.0)
                    }
                    ScrollBarAppearance::Overlay => (bounds.max_x() - width).max(bounds.x()),
                };
                Rect::new(x, bounds.y(), width.min(bounds.width()), bounds.height())
            }
            ScrollBarAxis::Horizontal => {
                let y = match self.appearance {
                    ScrollBarAppearance::Gutter => {
                        bounds.y() + ((bounds.height() - width) * 0.5).max(0.0)
                    }
                    ScrollBarAppearance::Overlay => (bounds.max_y() - width).max(bounds.y()),
                };
                Rect::new(bounds.x(), y, bounds.width(), width.min(bounds.height()))
            }
        }
    }

    fn metrics(&self, bounds: Rect, clock: &impl FrameClock) -> Option<ScrollBarMetrics> {
        let viewport = self.state.viewport_size();
        let content = self.state.content_size();
        let viewport_extent = self.axis_size(viewport);
        let content_extent = self.axis_size(content);
        let bounds_extent = self.axis_rect_length(bounds);
        if viewport_extent <= 0.0 || content_extent <= viewport_extent || bounds_extent <= 0.0 {
            return None;
        }

        let track = self.track_rect(bounds, clock);
        let track_extent = self.axis_rect_length(track);
        let ratio = (viewport_extent / content_extent).clamp(0.08, 1.0);
        let thumb_extent = (track_extent * ratio)
            .max(self.resolved_min_thumb_length())
            .min(track_extent);
        let max_scroll = (content_extent - viewport_extent).max(0.0);
        let travel = (track_extent - thumb_extent).max(0.0);
        let offset = self
            .axis_offset(self.state.current_offset())
            .clamp(0.0, max_scroll.max(0.0));
        let thumb_start = self.axis_rect_start(track)
            + if travel <= f32::EPSILON || max_scroll <= f32::EPSILON {
                0.0
            } else {
                travel * (offset / max_scroll)
            };
        let thumb = match self.axis {
            ScrollBarAxis::Vertical => {
                Rect::new(track.x(), thumb_start, track.width(), thumb_extent)
            }
            ScrollBarAxis::Horizontal => {
                Rect::new(thumb_start, track.y(), thumb_extent, track.height())
            }
        };

        Some(ScrollBarMetrics {
            track,
            thumb,
            max_scroll,
        })
    }

    fn axis_size(&self, size: Size) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => size.height,
            ScrollBarAxis::Horizontal => size.width,
        }
    }

    fn axis_offset(&self, offset: Vector) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => offset.y,
            ScrollBarAxis::Horizontal => offset.x,
        }
    }

    fn axis_rect_start(&self, rect: Rect) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => rect.y(),
            ScrollBarAxis::Horizontal => rect.x(),
        }
    }

    fn axis_rect_length(&self, rect: Rect) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => rect.height(),
            ScrollBarAxis::Horizontal => rect.width(),
        }
    }

    fn axis_rect_max(&self, rect: Rect) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => rect.max_y(),
            ScrollBarAxis::Horizontal => rect.max_x(),
        }
    }

    fn pointer_position(&self, position: Point) -> f32 {
        match self.axis {
            ScrollBarAxis::Vertical => position.y,
            ScrollBarAxis::Horizontal => position.x,
        }
    }

    fn set_hovered(&mut self, hovered: bool, ctx: &mut EventCtx) {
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
        if self.dragging != dragging {
            let theme = self.resolved_theme();
            self.dragging = dragging;
            set_press_animation_target(
                &mut self.drag_animation,
                dragging as u8 as f32,
                &theme,
                ctx,
            );
            ctx.request_paint();
            ctx.request_semantics();
        }
    }

    fn request_dependents<C>(&self, ctx: &mut C, source_widget_id: WidgetId)
    where
        C: ScrollInvalidationCtx,
    {
        let subscribers = self.state.subscribers();
        if let Some(scroll_view_id) = subscribers.scroll_view_id
            && scroll_view_id != source_widget_id
        {
            request_scroll_view_refresh(ctx, scroll_view_id, subscribers.scroll_content_id);
            let _ = self.state.request_view_measure(ctx);
        }
        for scroll_bar_id in subscribers.scroll_bar_ids {
            if scroll_bar_id != source_widget_id {
                request_scroll_bar_refresh(ctx, scroll_bar_id);
            }
        }
    }

    fn set_axis_offset<C>(
        &mut self,
        ctx: &mut C,
        source_widget_id: WidgetId,
        axis_offset: f32,
    ) -> bool
    where
        C: ScrollInvalidationCtx,
    {
        let current = self.state.current_offset();
        let next = match self.axis {
            ScrollBarAxis::Vertical => Vector::new(current.x, axis_offset),
            ScrollBarAxis::Horizontal => Vector::new(axis_offset, current.y),
        };
        if !self.state.set_offset(next) {
            return false;
        }
        self.request_dependents(ctx, source_widget_id);
        true
    }

    fn set_from_pointer_position<C>(
        &mut self,
        ctx: &mut C,
        source_widget_id: WidgetId,
        metrics: ScrollBarMetrics,
        pointer_position: f32,
        drag_anchor: f32,
    ) -> bool
    where
        C: ScrollInvalidationCtx,
    {
        let thumb_extent = self.axis_rect_length(metrics.thumb);
        let travel = (self.axis_rect_length(metrics.track) - thumb_extent).max(0.0);
        let thumb_start = (pointer_position - drag_anchor).clamp(
            self.axis_rect_start(metrics.track),
            self.axis_rect_max(metrics.track) - thumb_extent,
        );
        let fraction = if travel <= f32::EPSILON {
            0.0
        } else {
            (thumb_start - self.axis_rect_start(metrics.track)) / travel
        };
        self.set_axis_offset(ctx, source_widget_id, metrics.max_scroll * fraction)
    }

    fn page_step(&self) -> f32 {
        let viewport = self.state.viewport_size();
        (self.axis_size(viewport) * 0.85).max(40.0)
    }
}

impl Widget for ScrollBar {
    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        // A scroll bar is not part of what it scrolls: over text, it does
        // not show the cursor for selecting text.
        Some(CursorIcon::Default)
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let metrics = self.metrics(ctx.bounds(), ctx);

        match event {
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
                self.set_hovered(
                    pointer_supports_hover(pointer.pointer_kind)
                        && ctx.bounds().contains(pointer.position),
                    ctx,
                );
                if self.dragging
                    && self.pointer_id == Some(pointer.pointer_id)
                    && let Some(metrics) = metrics
                    && self.set_from_pointer_position(
                        ctx,
                        ctx.widget_id(),
                        metrics,
                        self.pointer_position(pointer.position),
                        self.drag_thumb_offset,
                    )
                {
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Enter => {
                self.set_hovered(pointer_supports_hover(pointer.pointer_kind), ctx);
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Leave => {
                if !self.dragging || self.pointer_id != Some(pointer.pointer_id) {
                    self.set_hovered(false, ctx);
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && ctx.bounds().contains(pointer.position) =>
            {
                let Some(metrics) = metrics else {
                    return;
                };

                self.set_hovered(pointer_supports_hover(pointer.pointer_kind), ctx);
                self.set_dragging(true, ctx);
                self.pointer_id = Some(pointer.pointer_id);
                self.drag_thumb_offset = if metrics.thumb.contains(pointer.position) {
                    self.pointer_position(pointer.position) - self.axis_rect_start(metrics.thumb)
                } else {
                    self.axis_rect_length(metrics.thumb) * 0.5
                };
                let _ = self.set_from_pointer_position(
                    ctx,
                    ctx.widget_id(),
                    metrics,
                    self.pointer_position(pointer.position),
                    self.drag_thumb_offset,
                );
                ctx.request_pointer_capture(pointer.pointer_id);
                if self.focusable {
                    ctx.request_focus();
                }
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && pointer.button == Some(PointerButton::Primary)
                    && self.pointer_id == Some(pointer.pointer_id) =>
            {
                if self.dragging
                    && let Some(metrics) = metrics
                {
                    let _ = self.set_from_pointer_position(
                        ctx,
                        ctx.widget_id(),
                        metrics,
                        self.pointer_position(pointer.position),
                        self.drag_thumb_offset,
                    );
                }
                self.set_dragging(false, ctx);
                self.pointer_id = None;
                self.set_hovered(
                    pointer_supports_hover(pointer.pointer_kind)
                        && ctx.bounds().contains(pointer.position),
                    ctx,
                );
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    && self.pointer_id == Some(pointer.pointer_id) =>
            {
                self.set_dragging(false, ctx);
                self.pointer_id = None;
                self.set_hovered(false, ctx);
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Semantics(semantics) if semantics.target == ctx.widget_id() => {
                let current = f64::from(self.axis_offset(self.state.current_offset()));
                let next = match &semantics.action {
                    SemanticsActionRequest::Increment => Some(current + 40.0),
                    SemanticsActionRequest::Decrement => Some(current - 40.0),
                    SemanticsActionRequest::SetValue(SemanticsValue::Number(value)) => Some(*value),
                    SemanticsActionRequest::SetValue(SemanticsValue::Range { value, .. }) => {
                        Some(*value)
                    }
                    _ => None,
                };
                let Some(next) = next.filter(|value| value.is_finite()) else {
                    return;
                };
                let next = next as f32;
                if !next.is_finite() {
                    return;
                }
                if self.set_axis_offset(ctx, ctx.widget_id(), next) {
                    ctx.request_paint();
                    ctx.request_semantics();
                }
                ctx.set_handled();
            }
            Event::Keyboard(key) if ctx.is_focused() && key.state == KeyState::Pressed => {
                let max_scroll = self.axis_offset(self.state.max_offset());
                if max_scroll <= f32::EPSILON {
                    return;
                }

                let current = self.axis_offset(self.state.current_offset());
                let next = match key.key.as_str() {
                    "ArrowUp" if self.axis == ScrollBarAxis::Vertical => Some(current - 40.0),
                    "ArrowDown" if self.axis == ScrollBarAxis::Vertical => Some(current + 40.0),
                    "ArrowLeft" if self.axis == ScrollBarAxis::Horizontal => Some(current - 40.0),
                    "ArrowRight" if self.axis == ScrollBarAxis::Horizontal => Some(current + 40.0),
                    "PageUp" => Some(current - self.page_step()),
                    "PageDown" => Some(current + self.page_step()),
                    "Home" => Some(0.0),
                    "End" => Some(max_scroll),
                    _ => None,
                };

                if let Some(next) = next {
                    if self.set_axis_offset(ctx, ctx.widget_id(), next) {
                        ctx.request_paint();
                        ctx.request_semantics();
                    }
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        self.state.bind_scroll_bar(ctx.widget_id());
        let width = self.resolved_width();
        let desired = match self.axis {
            ScrollBarAxis::Vertical => Size::new(
                width,
                if constraints.max.height.is_finite() {
                    constraints.max.height.max(0.0)
                } else {
                    40.0
                }
                .max(40.0),
            ),
            ScrollBarAxis::Horizontal => Size::new(
                if constraints.max.width.is_finite() {
                    constraints.max.width.max(0.0)
                } else {
                    40.0
                }
                .max(40.0),
                width,
            ),
        };
        constraints.clamp(desired)
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let Some(metrics) = self.metrics(ctx.bounds(), ctx) else {
            return;
        };

        let theme = self.resolved_theme();
        let palette = theme.palette;
        let track = metrics.track;
        let thumb = metrics.thumb;
        let track_radius = (track.width() * 0.5).min(track.height() * 0.5);
        let thumb_radius = (thumb.width() * 0.5).min(thumb.height() * 0.5);
        let interaction = self
            .hover_animation
            .get(ctx)
            .max(self.drag_animation.get(ctx))
            .max(self.focus_animation.get(ctx));
        let track_alpha = match self.appearance {
            ScrollBarAppearance::Gutter => 0.7,
            ScrollBarAppearance::Overlay => 0.08 + 0.32 * interaction,
        };
        let thumb_alpha = match self.appearance {
            ScrollBarAppearance::Gutter => 0.95,
            ScrollBarAppearance::Overlay => 0.68 + 0.27 * interaction,
        };
        let border_alpha = match self.appearance {
            ScrollBarAppearance::Gutter => 0.9,
            ScrollBarAppearance::Overlay => 0.42 + 0.36 * interaction,
        };
        // Each part is the color set on the bar, or else the theme's role.
        let colors = self.colors.resolve(&theme);
        let track_part = ScrollBarPart::new(colors.track, palette.control_active);
        let thumb_part = ScrollBarPart::new(colors.thumb, palette.placeholder)
            .mix(
                ScrollBarPart::new(colors.thumb_hover, palette.border_strong),
                self.hover_animation
                    .get(ctx)
                    .max(self.focus_animation.get(ctx)),
            )
            .mix(
                ScrollBarPart::new(colors.thumb_active, palette.text_muted),
                self.drag_animation.get(ctx),
            );
        let border_part = ScrollBarPart::new(colors.border, palette.border);
        ctx.fill(
            Path::rounded_rect(track, track_radius),
            track_part
                .color
                .with_alpha(track_alpha * track_part.opacity),
        );
        let thumb = snap_to_pixels(ctx, thumb);
        ctx.fill(
            Path::rounded_rect(thumb, thumb_radius),
            thumb_part
                .color
                .clamped()
                .with_alpha(thumb_alpha * thumb_part.opacity),
        );
        stroke_border(
            ctx,
            thumb,
            thumb_radius,
            physical_pixels(ctx, theme.metrics.border_width.max(1.0)),
            mix_color(
                border_part
                    .color
                    .with_alpha(border_alpha * border_part.opacity),
                palette.focus_ring,
                self.focus_animation.get(ctx),
            )
            .clamped(),
        );
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let max_scroll = self.axis_offset(self.state.max_offset()).max(0.0);
        let current = self
            .axis_offset(self.state.current_offset())
            .clamp(0.0, max_scroll.max(0.0));
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Slider, ctx.bounds());
        node.name = self.name.clone();
        node.value = Some(SemanticsValue::Range {
            value: f64::from(current),
            min: 0.0,
            max: f64::from(max_scroll),
        });
        node.state.disabled = max_scroll <= f32::EPSILON;
        node.state.focused = ctx.is_focused();
        node.state.hovered = self.hovered;
        node.actions = if self.focusable {
            vec![
                SemanticsAction::Focus,
                SemanticsAction::Increment,
                SemanticsAction::Decrement,
                SemanticsAction::SetValue,
            ]
        } else {
            vec![
                SemanticsAction::Increment,
                SemanticsAction::Decrement,
                SemanticsAction::SetValue,
            ]
        };
        ctx.push(node);
    }

    fn accepts_focus(&self) -> bool {
        self.focusable
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, focused: bool) {
        let theme = self.resolved_theme();
        set_focus_animation_target(&mut self.focus_animation, focused as u8 as f32, &theme, ctx);
        ctx.request_paint();
        ctx.request_semantics();
    }
}

const OVERLAY_SCROLL_BAR_IDLE_THICKNESS: f32 = 4.0;

fn pointer_supports_hover(pointer_kind: PointerKind) -> bool {
    matches!(pointer_kind, PointerKind::Mouse | PointerKind::Pen)
}

/// Resolve classic scrollbar gutters from an initially unobstructed viewport.
/// A gutter on either axis can make the opposite axis overflow as well.
pub(crate) fn scroll_bar_gutter(
    enabled: bool,
    axes: ScrollAxes,
    outer: Size,
    content: Size,
    thickness: f32,
) -> Size {
    let mut gutter = Size::ZERO;
    if enabled {
        for _ in 0..3 {
            sui_runtime::record_scrollbar_gutter_iteration();
            let viewport = scroll_viewport_size(outer, gutter);
            let next = Size::new(
                if axes.allows_vertical() && content.height > viewport.height + f32::EPSILON {
                    thickness.max(0.0).min(outer.width.max(0.0))
                } else {
                    gutter.width
                },
                if axes.allows_horizontal() && content.width > viewport.width + f32::EPSILON {
                    thickness.max(0.0).min(outer.height.max(0.0))
                } else {
                    gutter.height
                },
            );
            if next == gutter {
                break;
            }
            gutter = next;
        }
    }
    gutter
}

pub(crate) fn scroll_viewport_size(outer: Size, gutter: Size) -> Size {
    Size::new(
        (outer.width - gutter.width).max(0.0),
        (outer.height - gutter.height).max(0.0),
    )
}

pub(crate) struct ScrollBars {
    corner: SingleChild,
    vertical: Option<SingleChild>,
    horizontal: Option<SingleChild>,
    show_vertical: bool,
    show_horizontal: bool,
}

impl ScrollBars {
    /// Bars that take their theme from where the scroll view that builds
    /// them takes its own: the theme or the reader set on the view, or else
    /// the theme they inherit, which is the one the view inherits. They take
    /// the `colors` set on the view as well.
    pub(crate) fn themed(
        state: ScrollState,
        theme: &WidgetTheme,
        colors: &ScrollBarColorSource,
        name: Option<&str>,
        axes: ScrollAxes,
    ) -> Self {
        // Compact thumb styling is independent of layout: the full hit area
        // lives inside a reserved gutter, outside the content viewport.
        let vertical = axes.allows_vertical().then(|| {
            let vertical_name = name
                .map(|name| format!("{name} vertical scroll bar"))
                .unwrap_or_else(|| "Vertical scroll bar".to_string());
            SingleChild::new_with_paint_boundary(
                ScrollBar::vertical(state.clone())
                    .theme_from(theme)
                    .colors_from(colors)
                    .name(vertical_name)
                    .overlay(),
            )
        });

        let horizontal = axes.allows_horizontal().then(|| {
            let horizontal_name = name
                .map(|name| format!("{name} horizontal scroll bar"))
                .unwrap_or_else(|| "Horizontal scroll bar".to_string());
            SingleChild::new_with_paint_boundary(
                ScrollBar::horizontal(state)
                    .theme_from(theme)
                    .colors_from(colors)
                    .name(horizontal_name)
                    .overlay(),
            )
        });

        Self {
            corner: SingleChild::new(SizedBox::new()),
            vertical,
            horizontal,
            show_vertical: false,
            show_horizontal: false,
        }
    }

    pub(crate) fn set_visibility(&mut self, axes: ScrollAxes, max_offset: Vector) {
        let show_vertical =
            self.vertical.is_some() && axes.allows_vertical() && max_offset.y > f32::EPSILON;
        let show_horizontal =
            self.horizontal.is_some() && axes.allows_horizontal() && max_offset.x > f32::EPSILON;
        self.show_vertical = show_vertical;
        self.show_horizontal = show_horizontal;
    }

    pub(crate) fn measure(&mut self, ctx: &mut MeasureCtx, viewport: Size, thickness: f32) {
        self.corner
            .measure(ctx, Constraints::tight(Size::new(thickness, thickness)));
        if let Some(vertical) = &mut self.vertical {
            vertical.measure(
                ctx,
                Constraints::tight(Size::new(thickness, viewport.height.max(0.0))),
            );
        }
        if let Some(horizontal) = &mut self.horizontal {
            horizontal.measure(
                ctx,
                Constraints::tight(Size::new(viewport.width.max(0.0), thickness)),
            );
        }
    }

    pub(crate) fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect, thickness: f32) {
        let gutter = Size::new(
            if self.show_vertical {
                thickness.min(bounds.width()).max(0.0)
            } else {
                0.0
            },
            if self.show_horizontal {
                thickness.min(bounds.height()).max(0.0)
            } else {
                0.0
            },
        );
        let viewport = scroll_viewport_size(bounds.size, gutter);
        if let Some(vertical) = &mut self.vertical {
            vertical.arrange(
                ctx,
                Rect::new(
                    bounds.x() + viewport.width,
                    bounds.y(),
                    gutter.width,
                    if self.show_vertical {
                        viewport.height
                    } else {
                        0.0
                    },
                ),
            );
        }
        if let Some(horizontal) = &mut self.horizontal {
            horizontal.arrange(
                ctx,
                Rect::new(
                    bounds.x(),
                    bounds.y() + viewport.height,
                    if self.show_horizontal {
                        viewport.width
                    } else {
                        0.0
                    },
                    gutter.height,
                ),
            );
        }
        // The shared corner also owns its hit area so clicks cannot reach
        // scrolled content painted behind the two gutters.
        self.corner.arrange(
            ctx,
            Rect::new(
                bounds.x() + viewport.width,
                bounds.y() + viewport.height,
                gutter.width,
                gutter.height,
            ),
        );
    }

    pub(crate) fn paint(&self, ctx: &mut PaintCtx) {
        if let Some(vertical) = &self.vertical {
            vertical.paint(ctx);
        }
        if let Some(horizontal) = &self.horizontal {
            horizontal.paint(ctx);
        }
    }

    pub(crate) fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.show_vertical
            && let Some(vertical) = &self.vertical
        {
            vertical.semantics(ctx);
        }
        if self.show_horizontal
            && let Some(horizontal) = &self.horizontal
        {
            horizontal.semantics(ctx);
        }
    }

    pub(crate) fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.corner.visit_children(visitor);
        if let Some(vertical) = &self.vertical {
            vertical.visit_children(visitor);
        }
        if let Some(horizontal) = &self.horizontal {
            horizontal.visit_children(visitor);
        }
    }

    pub(crate) fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.corner.visit_children_mut(visitor);
        if let Some(vertical) = &mut self.vertical {
            vertical.visit_children_mut(visitor);
        }
        if let Some(horizontal) = &mut self.horizontal {
            horizontal.visit_children_mut(visitor);
        }
    }
}

pub struct ScrollView {
    theme: WidgetTheme,
    scroll_bar_colors: ScrollBarColorSource,
    name: Option<String>,
    state: ScrollState,
    overflow_x: Overflow,
    overflow_y: Overflow,
    content_width: ContentExtent,
    content_height: ContentExtent,
    shrink_height: bool,
    gutter: Size,
    offset: Vector,
    content_size: Size,
    focus_animation: AnimatedScalar,
    retain_content: bool,
    local_content: bool,
    scroll_bars: bool,
    bars: Option<ScrollBars>,
    touch_scroll: Option<TouchScrollGesture>,
    touch_fling: TouchFling,
    offset_change: OffsetChange,
    drag_auto_scroll: DragAutoScroll,
    child: SingleChild,
}

impl ScrollView {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            theme: WidgetTheme::default(),
            scroll_bar_colors: ScrollBarColorSource::Theme,
            name: None,
            state: ScrollState::new(),
            overflow_x: Overflow::Clip,
            overflow_y: Overflow::Auto,
            content_width: ContentExtent::Natural,
            content_height: ContentExtent::Natural,
            shrink_height: false,
            gutter: Size::ZERO,
            offset: Vector::ZERO,
            content_size: Size::ZERO,
            focus_animation: AnimatedScalar::new(0.0),
            retain_content: false,
            local_content: false,
            scroll_bars: true,
            bars: None,
            touch_scroll: None,
            touch_fling: TouchFling::default(),
            offset_change: OffsetChange::default(),
            drag_auto_scroll: DragAutoScroll::default(),
            child: SingleChild::new(child),
        }
    }

    pub fn vertical<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(child)
    }

    pub fn horizontal<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(child).axes(ScrollAxes::Horizontal)
    }

    pub fn both<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self::new(child).axes(ScrollAxes::Both)
    }

    pub fn axes(mut self, axes: ScrollAxes) -> Self {
        self.overflow_x = if axes.allows_horizontal() {
            Overflow::Auto
        } else {
            Overflow::Clip
        };
        self.overflow_y = if axes.allows_vertical() {
            Overflow::Auto
        } else {
            Overflow::Clip
        };
        self.content_width = ContentExtent::Natural;
        self.content_height = ContentExtent::Natural;
        self.state.sync_unmeasured_axes(self.scroll_axes());
        self
    }

    pub fn overflow(mut self, overflow: Overflow) -> Self {
        self.overflow_x = overflow;
        self.overflow_y = overflow;
        self.content_width = if overflow.is_scrollable() {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self.state.sync_unmeasured_axes(self.scroll_axes());
        self
    }

    pub fn overflow_x(mut self, overflow: Overflow) -> Self {
        self.overflow_x = overflow;
        self.content_width = if overflow.is_scrollable() {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self.state.sync_unmeasured_axes(self.scroll_axes());
        self
    }

    pub fn overflow_y(mut self, overflow: Overflow) -> Self {
        self.overflow_y = overflow;
        self.state.sync_unmeasured_axes(self.scroll_axes());
        self
    }

    /// Select how the child width is derived when horizontal overflow is enabled.
    pub const fn content_width(mut self, extent: ContentExtent) -> Self {
        self.content_width = extent;
        self
    }

    /// Select how the child height is derived when vertical overflow is enabled.
    pub const fn content_height(mut self, extent: ContentExtent) -> Self {
        self.content_height = extent;
        self
    }

    /// Fit short content while retaining vertical scrolling when it exceeds
    /// the available height. Parent minimum constraints still take precedence.
    pub const fn shrink_height(mut self, enabled: bool) -> Self {
        self.shrink_height = enabled;
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the theme of the view and of its built-in scroll bars.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        // Built bars are made again, from the new theme.
        self.bars = None;
        self
    }

    /// Reads the theme of the view and of its built-in scroll bars from
    /// `theme` each time it is needed.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self.bars = None;
        self
    }

    /// Sets colors of the view's built-in scroll bars. A field left unset keeps following the
    /// view's theme. See [`ScrollBarColors`].
    pub fn scroll_bar_colors(mut self, colors: ScrollBarColors) -> Self {
        self.scroll_bar_colors = ScrollBarColorSource::Fixed(colors);
        // Built bars are made again, with the new colors.
        self.bars = None;
        self
    }

    /// Makes the colors of the view's built-in scroll bars from the view's theme, and again
    /// whenever that theme changes. A field `colors` leaves unset keeps
    /// following the theme.
    pub fn scroll_bar_colors_with_theme(
        mut self,
        colors: impl Fn(&DefaultTheme) -> ScrollBarColors + 'static,
    ) -> Self {
        self.scroll_bar_colors = ScrollBarColorSource::with_theme(colors);
        self.bars = None;
        self
    }

    pub fn state(mut self, state: ScrollState) -> Self {
        self.state = state;
        self.state.sync_unmeasured_axes(self.scroll_axes());
        self.bars = None;
        self
    }

    /// Controls the built-in scroll bars beside overflowing content.
    /// Disable this when composing a standalone [`ScrollBar`] with the same
    /// [`ScrollState`].
    /// Compatibility name for `scroll_bars`. Built-in bars reserve layout space.
    pub fn overlay_scroll_bars(self, enabled: bool) -> Self {
        self.scroll_bars(enabled)
    }

    /// Whether a drag held near an edge scrolls the view. On by default.
    pub fn auto_scroll_on_drag(mut self, enabled: bool) -> Self {
        self.drag_auto_scroll.enabled = enabled;
        self
    }

    /// Called with the new offset whenever the view scrolls, whatever moved
    /// it: the wheel, a touch drag or fling, keys, a scroll bar, or code.
    /// Changes made during layout, such as a scroll bar drag or a jump to an
    /// item, arrive on the next animation frame.
    pub fn on_offset_change<F>(mut self, callback: F) -> Self
    where
        F: Fn(Vector) + 'static,
    {
        self.offset_change.callback = Some(Rc::new(callback));
        self
    }

    pub fn on_offset_change_with_ctx<F>(mut self, callback: F) -> Self
    where
        F: Fn(&mut EventCtx, Vector) + 'static,
    {
        self.offset_change.callback_with_ctx = Some(Rc::new(callback));
        self
    }

    /// Show built-in scrollbars in their own gutters when content overflows.
    pub fn scroll_bars(mut self, enabled: bool) -> Self {
        self.scroll_bars = enabled;
        if !enabled {
            self.bars = None;
        }
        self
    }

    pub const fn viewport_size_hint(mut self, enabled: bool) -> Self {
        self.content_width = if enabled {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self.content_height = if enabled {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self
    }

    pub const fn viewport_width_hint(mut self, enabled: bool) -> Self {
        self.content_width = if enabled {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self
    }

    pub const fn viewport_height_hint(mut self, enabled: bool) -> Self {
        self.content_height = if enabled {
            ContentExtent::Viewport
        } else {
            ContentExtent::Natural
        };
        self
    }

    /// Share a scroll origin across the content instead of rearranging
    /// every row on each scroll. Use for position-independent layouts
    /// (e.g. a stack of labels). Children must be arranged via their pods
    /// and must not rely on arrange callbacks for changes of position alone.
    /// Input, painting and accessibility still see current window positions.
    pub fn local_content_layout(mut self, enabled: bool) -> Self {
        self.local_content = enabled;
        self
    }

    /// Retains the complete child subtree behind a paint boundary so scrolling
    /// can move it with a composition-only transform.
    ///
    /// This is best for content that is expensive to repaint but cheap to
    /// composite. Very large text or deeply layered scenes may render faster
    /// with the default flattened path.
    pub fn retain_content_layer(mut self) -> Self {
        self.retain_content = true;
        let child = self.child;
        self.child = child.with_paint_boundary();
        self
    }

    pub const fn current_offset(&self) -> Vector {
        self.offset
    }

    pub fn set_offset(&mut self, offset: Vector) {
        self.state.sync_unmeasured_axes(self.scroll_axes());
        let _ = self.state.set_offset(offset);
        self.offset = self.state.current_offset();
    }

    pub fn child_pod(&self) -> &WidgetPod {
        self.child.child()
    }

    pub fn child_mut(&mut self) -> &mut WidgetPod {
        self.child.child_mut()
    }

    pub fn replace_child<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        self.child = if self.retain_content {
            SingleChild::new_with_paint_boundary(child)
        } else {
            SingleChild::new(child)
        };
    }

    fn clamp_offset(&self, viewport: Size, offset: Vector) -> Vector {
        let max_x = (self.content_size.width - viewport.width).max(0.0);
        let max_y = (self.content_size.height - viewport.height).max(0.0);

        Vector::new(
            if self.overflow_x.is_scrollable() {
                offset.x.clamp(0.0, max_x)
            } else {
                0.0
            },
            if self.overflow_y.is_scrollable() {
                offset.y.clamp(0.0, max_y)
            } else {
                0.0
            },
        )
    }

    fn scroll_axes(&self) -> ScrollAxes {
        match (
            self.overflow_x.is_scrollable(),
            self.overflow_y.is_scrollable(),
        ) {
            (true, true) => ScrollAxes::Both,
            (true, false) => ScrollAxes::Horizontal,
            (false, true) => ScrollAxes::Vertical,
            (false, false) => ScrollAxes::None,
        }
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn ensure_scroll_bars(&mut self) {
        let axes = self.scroll_axes();
        if self.scroll_bars && axes != ScrollAxes::None && self.bars.is_none() {
            self.bars = Some(ScrollBars::themed(
                self.state.clone(),
                &self.theme,
                &self.scroll_bar_colors,
                self.name.as_deref(),
                axes,
            ));
        }
    }

    fn touch_delta(&self, pointer: &PointerEvent) -> Vector {
        let delta = Vector::new(-pointer.delta.x, -pointer.delta.y);
        match self.scroll_axes() {
            ScrollAxes::None => Vector::ZERO,
            ScrollAxes::Vertical => Vector::new(0.0, delta.y),
            ScrollAxes::Horizontal => Vector::new(delta.x, 0.0),
            ScrollAxes::Both => delta,
        }
    }

    fn has_touch_overflow(&self) -> bool {
        let max_offset = self.state.max_offset();
        (self.scroll_axes().allows_horizontal() && max_offset.x > f32::EPSILON)
            || (self.scroll_axes().allows_vertical() && max_offset.y > f32::EPSILON)
    }

    fn handle_touch_pointer(&mut self, ctx: &mut EventCtx, pointer: &PointerEvent, viewport: Size) {
        if pointer.pointer_kind != PointerKind::Touch {
            if pointer.kind == PointerEventKind::Down && ctx.bounds().contains(pointer.position) {
                self.touch_fling.stop();
            }
            return;
        }

        match pointer.kind {
            PointerEventKind::Down
                if pointer.is_primary
                    && pointer.button == Some(PointerButton::Primary)
                    && self.viewport_rect(ctx.bounds()).contains(pointer.position)
                    && self.has_touch_overflow() =>
            {
                self.touch_scroll = Some(TouchScrollGesture::new(pointer, ctx.current_time()));
                // A touch that catches a fling only stops it, rather than also
                // pressing whatever lies beneath.
                if self.touch_fling.stop() {
                    ctx.set_handled();
                }
            }
            PointerEventKind::Move => {
                let Some(gesture) = self.touch_scroll else {
                    return;
                };
                if !gesture.matches(pointer) || ctx.phase() == EventPhase::Capture {
                    return;
                }
                if let Some(gesture) = &mut self.touch_scroll {
                    gesture.velocity.push(ctx.current_time(), pointer.position);
                }
                if !gesture.dragging && !gesture.passed_threshold(pointer, self.scroll_axes()) {
                    return;
                }

                let delta = self.touch_delta(pointer);
                let relevant_delta = delta.x.abs().max(delta.y.abs());
                if relevant_delta <= f32::EPSILON {
                    if gesture.dragging {
                        ctx.set_handled();
                    }
                    return;
                }

                if self.scroll_by(viewport, delta, ctx) {
                    if !gesture.dragging {
                        if let Some(gesture) = &mut self.touch_scroll {
                            gesture.dragging = true;
                        }
                        ctx.request_pointer_capture(pointer.pointer_id);
                    }
                    ctx.set_handled();
                } else if !gesture.dragging {
                    if let Some(gesture) = &mut self.touch_scroll {
                        gesture.dragging = true;
                    }
                    // Claim the pan even at a hard boundary so controls beneath it receive
                    // Cancel and the gesture can reverse direction. Leave the event unhandled
                    // so an enclosing scroll view can still take ownership and move instead.
                    ctx.request_pointer_capture(pointer.pointer_id);
                }
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                let Some(gesture) = self.touch_scroll else {
                    return;
                };
                if !gesture.matches(pointer) {
                    return;
                }
                self.touch_scroll = None;
                if gesture.dragging && ctx.phase() != EventPhase::Capture {
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.set_handled();
                    if pointer.kind == PointerEventKind::Up {
                        let velocity =
                            gesture.release_velocity(ctx.current_time(), self.scroll_axes());
                        self.touch_fling.start(ctx, velocity);
                    }
                }
            }
            _ => {}
        }
    }

    fn should_clip_paint(&self) -> bool {
        self.overflow_x.clips_paint() || self.overflow_y.clips_paint()
    }

    fn viewport_rect(&self, bounds: Rect) -> Rect {
        Rect::from_origin_size(
            bounds.origin,
            scroll_viewport_size(bounds.size, self.gutter),
        )
    }

    fn clip_rect(&self, bounds: Rect) -> Rect {
        let bounds = self.viewport_rect(bounds);
        let large = 1_000_000.0;
        let x = if self.overflow_x.clips_paint() {
            bounds.x()
        } else {
            -large
        };
        let width = if self.overflow_x.clips_paint() {
            bounds.width()
        } else {
            large * 2.0
        };
        let y = if self.overflow_y.clips_paint() {
            bounds.y()
        } else {
            -large
        };
        let height = if self.overflow_y.clips_paint() {
            bounds.height()
        } else {
            large * 2.0
        };
        Rect::new(x, y, width, height)
    }

    fn scroll_by(&mut self, viewport: Size, delta: Vector, ctx: &mut EventCtx) -> bool {
        let next = self.clamp_offset(viewport, self.offset + delta);
        if next != self.offset {
            self.offset = next;
            self.publish_state(ctx, viewport);
            // Arranging again moves the content, and the runtime paints the
            // view again for that. A paint request would have every widget
            // under the view painted again, where the ones that only moved
            // keep what they painted.
            ctx.request_arrange();
            // Flat content and shared scroll origins already move with the
            // arrange pass. A transform request forces a child arrangement.
            if self.retain_content && !self.local_content {
                ctx.request(InvalidationRequest::new(
                    InvalidationTarget::Widget(self.child.child().id()),
                    InvalidationKind::Transform,
                ));
            }
            // Arrange already schedules semantics. An explicit subtree
            // request would discard the content of rows that only moved.
            ctx.refresh_drag_targets();
            self.offset_change.notify(ctx, self.offset);
            true
        } else {
            false
        }
    }

    fn sync_state<C>(&mut self, ctx: &mut C, viewport: Size)
    where
        C: ScrollInvalidationCtx + ScrollWidgetCtx,
    {
        let state = &self.state;

        state.bind_scroll_view(ctx.widget_id(), self.child.child().id());
        if state.sync_metrics(self.scroll_axes(), viewport, self.content_size) {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                request_scroll_bar_refresh(ctx, scroll_bar_id);
            }
        }
        self.offset = self.clamp_offset(viewport, state.current_offset());
        if state.set_offset(self.offset) {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                request_scroll_bar_refresh(ctx, scroll_bar_id);
            }
        }
        self.offset_change.defer(ctx, self.offset);
    }

    fn publish_state(&self, ctx: &mut EventCtx, viewport: Size) {
        let state = &self.state;

        state.bind_scroll_view(ctx.widget_id(), self.child.child().id());
        let _ = state.sync_metrics(self.scroll_axes(), viewport, self.content_size);
        if state.set_offset(self.offset) {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                if scroll_bar_id != ctx.widget_id() {
                    request_scroll_bar_refresh(ctx, scroll_bar_id);
                }
            }
        }
    }
}

pub struct VirtualScrollView {
    overscan_fraction: f32,
    theme: WidgetTheme,
    scroll_bar_colors: ScrollBarColorSource,
    name: Option<String>,
    padding: Insets,
    spacing: f32,
    state: ScrollState,
    offset_y: f32,
    last_arranged_offset_y: f32,
    content_height: f32,
    item_offsets: Rc<Vec<f32>>,
    visible_range: Range<usize>,
    focus_animation: AnimatedScalar,
    scroll_bars: bool,
    bars: Option<ScrollBars>,
    touch_scroll: Option<TouchScrollGesture>,
    touch_fling: TouchFling,
    offset_change: OffsetChange,
    drag_auto_scroll: DragAutoScroll,
    children: WidgetChildren,
    /// Gives the height of each child the view does not measure: see
    /// [`Self::estimated_item_heights`].
    item_height_estimate: Option<ItemHeightEstimate>,
    /// The height each child takes in the layout while heights are estimated.
    item_heights: Vec<f32>,
    /// The height each child had when it was last measured.
    measured_heights: Vec<Option<f32>>,
    /// The width each child had when it was last measured.
    measured_widths: Vec<f32>,
    /// The children the latest measure measured, at the constraints the view
    /// arranges them with. Any other child is measured before it is shown.
    measured_now: Vec<bool>,
    /// The layout pass in which each child was last measured; 0 for never.
    measured_in_pass: Vec<u64>,
    /// The layout pass under way, counted by arranges from 1.
    layout_pass: u64,
    /// The children the latest arrange placed, which are the ones in the
    /// widget graph. A change to any other child reaches no layout pass.
    arranged_range: Range<usize>,
    /// Children this pass measured that may have answered with a size kept
    /// from before they left the widget graph.
    stale_suspects: Vec<usize>,
    /// The viewport height of the latest arrange, which can be taller than
    /// the one the view was measured with.
    arranged_viewport_height: f32,
    /// The unmeasured range the latest arrange asked a measure for, so an
    /// arrange that keeps finding the same children asks only once.
    retried_range: Option<Range<usize>>,
    /// The view asked for a measure of itself, which measures every child it
    /// reaches from scratch. The arrange of that pass takes it.
    measure_requested: bool,
    /// A layout pass found children it could not measure, or could not
    /// measure from scratch. Layout cannot ask for another pass, so the view
    /// asks on the next animation frame.
    measure_on_next_frame: bool,
    /// A measure that estimates heights moved the children or changed
    /// which are in range. The arrange that follows asks for a paint of the
    /// view's area.
    layout_moved_children: bool,
}

/// Gives the height of a child from its index and its last measured height.
type ItemHeightEstimate = Box<dyn Fn(usize, Option<f32>) -> f32>;

/// What a view that estimates heights keeps in place while a pass corrects
/// them.
#[derive(Clone, Copy)]
enum HeldPlace {
    /// A point `within` a child stays at the top of the viewport.
    Item { index: usize, within: f32 },
    /// The view stays at the end of its content.
    End,
    /// No earlier layout to hold on to: the offset itself.
    Offset(f32),
}

impl VirtualScrollView {
    /// The fraction of the viewport height to keep active above and below
    /// the viewport. Defaults to 0.75. Negative or non-finite values are ignored.
    pub fn overscan_fraction(mut self, fraction: f32) -> Self {
        if fraction.is_finite() && fraction >= 0.0 {
            self.overscan_fraction = fraction;
        }
        self
    }

    pub fn new() -> Self {
        Self {
            overscan_fraction: 0.75,
            theme: WidgetTheme::default(),
            scroll_bar_colors: ScrollBarColorSource::Theme,
            name: None,
            padding: Insets::ZERO,
            spacing: 0.0,
            state: ScrollState::new(),
            offset_y: 0.0,
            last_arranged_offset_y: 0.0,
            content_height: 0.0,
            item_offsets: Rc::default(),
            visible_range: 0..0,
            focus_animation: AnimatedScalar::new(0.0),
            scroll_bars: true,
            bars: None,
            touch_scroll: None,
            touch_fling: TouchFling::default(),
            offset_change: OffsetChange::default(),
            drag_auto_scroll: DragAutoScroll::default(),
            children: WidgetChildren::new(),
            item_height_estimate: None,
            item_heights: Vec::new(),
            measured_heights: Vec::new(),
            measured_widths: Vec::new(),
            measured_now: Vec::new(),
            measured_in_pass: Vec::new(),
            layout_pass: 1,
            arranged_range: 0..0,
            stale_suspects: Vec::new(),
            arranged_viewport_height: 0.0,
            retried_range: None,
            measure_requested: false,
            measure_on_next_frame: false,
            layout_moved_children: false,
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Measures only the children near the viewport, the ones the view
    /// arranges and paints. Every other child takes the height `height`
    /// gives for it. `height` gets the child's index and the height the
    /// child had when it was last measured, or `None` before its first
    /// measure, so it can keep a measured height or overrule it. This one
    /// keeps it and takes 48 for a child not measured yet:
    ///
    /// ```text
    /// VirtualScrollView::new().estimated_item_heights(|_, measured| measured.unwrap_or(48.0))
    /// ```
    ///
    /// The view asks `height` again on each measure pass. Request one when
    /// something `height` reads has changed. A size query, such as the one a
    /// `Flex` makes before it lays the view out, gets the size a measure
    /// would give: the space given when the height and width are limited,
    /// with no child measured.
    ///
    /// Item offsets, the scroll range and the scroll bar then include
    /// estimates, and settle as children are measured. The view keeps its
    /// place while they do: the child at the top of the viewport stays where
    /// it is, a view at its top or its end stays there, and
    /// [`ScrollState::scroll_to_item`] brings the item to the top whatever
    /// was estimated above it. A child that comes back near the viewport is
    /// measured from scratch, so a change made while it was away is not
    /// missed. A view given no limit on its height measures every child, as
    /// does a size query there, and one given no limit on its width is as
    /// wide as the widest child it has measured.
    ///
    /// Without this the view measures every child on each pass and all
    /// heights are exact.
    pub fn estimated_item_heights<F>(mut self, height: F) -> Self
    where
        F: Fn(usize, Option<f32>) -> f32 + 'static,
    {
        self.item_height_estimate = Some(Box::new(height));
        self
    }

    /// Sets the theme of the view and of its built-in scroll bar.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        // A built bar is made again, from the new theme.
        self.bars = None;
        self
    }

    /// Reads the theme of the view and of its built-in scroll bar from
    /// `theme` each time it is needed.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self.bars = None;
        self
    }

    /// Sets colors of the view's built-in scroll bar. A field left unset keeps following the
    /// view's theme. See [`ScrollBarColors`].
    pub fn scroll_bar_colors(mut self, colors: ScrollBarColors) -> Self {
        self.scroll_bar_colors = ScrollBarColorSource::Fixed(colors);
        // A built bar is made again, with the new colors.
        self.bars = None;
        self
    }

    /// Makes the colors of the view's built-in scroll bar from the view's theme, and again
    /// whenever that theme changes. A field `colors` leaves unset keeps
    /// following the theme.
    pub fn scroll_bar_colors_with_theme(
        mut self,
        colors: impl Fn(&DefaultTheme) -> ScrollBarColors + 'static,
    ) -> Self {
        self.scroll_bar_colors = ScrollBarColorSource::with_theme(colors);
        self.bars = None;
        self
    }

    pub fn padding(mut self, padding: Insets) -> Self {
        self.padding = padding;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.spacing = gap.max(0.0);
        self
    }

    pub fn state(mut self, state: ScrollState) -> Self {
        self.state = state;
        self.state.sync_unmeasured_axes(ScrollAxes::Vertical);
        self.bars = None;
        self
    }

    /// Controls the built-in vertical scroll bar painted over overflowing
    /// content. Disable this when composing a standalone [`ScrollBar`] with
    /// the same [`ScrollState`].
    /// Compatibility name for `scroll_bars`. Built-in bars reserve layout space.
    pub fn overlay_scroll_bars(self, enabled: bool) -> Self {
        self.scroll_bars(enabled)
    }

    /// Whether a drag held near an edge scrolls the view. On by default.
    pub fn auto_scroll_on_drag(mut self, enabled: bool) -> Self {
        self.drag_auto_scroll.enabled = enabled;
        self
    }

    /// Called with the new offset whenever the view scrolls, whatever moved
    /// it: the wheel, a touch drag or fling, keys, a scroll bar, or code.
    /// Changes made during layout, such as a scroll bar drag or a jump to an
    /// item, arrive on the next animation frame.
    pub fn on_offset_change<F>(mut self, callback: F) -> Self
    where
        F: Fn(Vector) + 'static,
    {
        self.offset_change.callback = Some(Rc::new(callback));
        self
    }

    pub fn on_offset_change_with_ctx<F>(mut self, callback: F) -> Self
    where
        F: Fn(&mut EventCtx, Vector) + 'static,
    {
        self.offset_change.callback_with_ctx = Some(Rc::new(callback));
        self
    }

    /// Show built-in scrollbars in their own gutters when content overflows.
    pub fn scroll_bars(mut self, enabled: bool) -> Self {
        self.scroll_bars = enabled;
        if !enabled {
            self.bars = None;
        }
        self
    }

    pub fn with_child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        self.children.push(child);
    }

    pub const fn current_offset(&self) -> Vector {
        Vector::new(0.0, self.offset_y)
    }

    pub fn set_offset(&mut self, offset: Vector) {
        self.offset_y = offset.y.max(0.0);
        let _ = self.state.set_offset(Vector::new(0.0, self.offset_y));
        self.offset_y = self.state.current_offset().y;
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn ensure_scroll_bars(&mut self) {
        if self.scroll_bars && self.bars.is_none() {
            self.bars = Some(ScrollBars::themed(
                self.state.clone(),
                &self.theme,
                &self.scroll_bar_colors,
                self.name.as_deref(),
                ScrollAxes::Vertical,
            ));
        }
    }

    fn has_touch_overflow(&self) -> bool {
        self.state.max_offset().y > f32::EPSILON
    }

    fn handle_touch_pointer(&mut self, ctx: &mut EventCtx, pointer: &PointerEvent, viewport: Rect) {
        if pointer.pointer_kind != PointerKind::Touch {
            if pointer.kind == PointerEventKind::Down && ctx.bounds().contains(pointer.position) {
                self.touch_fling.stop();
            }
            return;
        }

        match pointer.kind {
            PointerEventKind::Down
                if pointer.is_primary
                    && pointer.button == Some(PointerButton::Primary)
                    && ctx.bounds().contains(pointer.position)
                    && self.has_touch_overflow() =>
            {
                self.touch_scroll = Some(TouchScrollGesture::new(pointer, ctx.current_time()));
                // A touch that catches a fling only stops it, rather than also
                // pressing whatever lies beneath.
                if self.touch_fling.stop() {
                    ctx.set_handled();
                }
            }
            PointerEventKind::Move => {
                let Some(gesture) = self.touch_scroll else {
                    return;
                };
                if !gesture.matches(pointer) || ctx.phase() == EventPhase::Capture {
                    return;
                }
                if let Some(gesture) = &mut self.touch_scroll {
                    gesture.velocity.push(ctx.current_time(), pointer.position);
                }
                if !gesture.dragging && !gesture.passed_threshold(pointer, ScrollAxes::Vertical) {
                    return;
                }

                let delta_y = -pointer.delta.y;
                if delta_y.abs() <= f32::EPSILON {
                    if gesture.dragging {
                        ctx.set_handled();
                    }
                    return;
                }

                if self.scroll_by(viewport, delta_y, ctx) {
                    if !gesture.dragging {
                        if let Some(gesture) = &mut self.touch_scroll {
                            gesture.dragging = true;
                        }
                        ctx.request_pointer_capture(pointer.pointer_id);
                    }
                    ctx.set_handled();
                } else if !gesture.dragging {
                    if let Some(gesture) = &mut self.touch_scroll {
                        gesture.dragging = true;
                    }
                    ctx.request_pointer_capture(pointer.pointer_id);
                }
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                let Some(gesture) = self.touch_scroll else {
                    return;
                };
                if !gesture.matches(pointer) {
                    return;
                }
                self.touch_scroll = None;
                if gesture.dragging && ctx.phase() != EventPhase::Capture {
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.set_handled();
                    if pointer.kind == PointerEventKind::Up {
                        let velocity =
                            gesture.release_velocity(ctx.current_time(), ScrollAxes::Vertical);
                        self.touch_fling.start(ctx, velocity);
                    }
                }
            }
            _ => {}
        }
    }

    fn viewport_rect(&self, bounds: Rect) -> Rect {
        let viewport = inset_rect(bounds, self.padding);
        let gutter = scroll_bar_gutter(
            self.scroll_bars,
            ScrollAxes::Vertical,
            viewport.size,
            Size::new(0.0, self.content_height),
            self.resolved_theme().metrics.scroll_bar_thickness,
        );
        Rect::from_origin_size(viewport.origin, scroll_viewport_size(viewport.size, gutter))
    }

    fn clamp_offset(&self, viewport_height: f32, offset_y: f32) -> f32 {
        let max_scroll = (self.content_height - viewport_height).max(0.0);
        offset_y.clamp(0.0, max_scroll)
    }

    fn overscan(&self, height: f32) -> f32 {
        if height.is_finite() {
            height * self.overscan_fraction
        } else {
            0.0
        }
    }

    fn visible_range_for_offset(&self, viewport_height: f32, offset_y: f32) -> Range<usize> {
        let overdraw = self.overscan(viewport_height);
        let visible_top = (offset_y - overdraw).max(0.0);
        let visible_bottom = offset_y + viewport_height + overdraw;
        // Both edges are inclusive, including runs of zero-height rows.
        // Only the row just before the first matching top can straddle
        // the upper edge. A gap after it does not count as part of the row.
        let mut start = self.item_offsets.partition_point(|&top| top < visible_top);
        if start > 0 && self.item_offsets[start - 1] + self.item_height(start - 1) >= visible_top {
            start -= 1;
        }
        let end = start + self.item_offsets[start..].partition_point(|&top| top <= visible_bottom);
        start..end
    }

    /// The height a child takes in the layout: the one it measured, or an
    /// estimate where the view estimates heights.
    fn item_height(&self, index: usize) -> f32 {
        if self.item_height_estimate.is_some() {
            self.item_heights.get(index).copied().unwrap_or(0.0)
        } else {
            self.children.as_slice()[index].measured_size().height
        }
    }

    /// Whether the latest measure measured every child of `range`.
    fn has_measured(&self, range: &Range<usize>) -> bool {
        range
            .clone()
            .all(|index| self.measured_now.get(index).copied().unwrap_or(false))
    }

    /// The height of each child: what `height` gives for it from its last
    /// measured height.
    fn estimate_heights(&mut self) {
        let estimate = self
            .item_height_estimate
            .as_ref()
            .expect("a view that estimates heights has an estimate");
        let heights = self
            .measured_heights
            .iter()
            .enumerate()
            .map(|(index, &measured)| {
                let height = estimate(index, measured);
                if height.is_finite() {
                    height.max(0.0)
                } else {
                    0.0
                }
            });
        self.item_heights.clear();
        self.item_heights.extend(heights);
    }

    /// The offsets, exclusive, the view can move to without bringing in a
    /// child the latest measure did not measure, for a range of children
    /// taken around a viewport `range_height` high.
    fn measure_free_offsets(&self, range_height: f32) -> (f32, f32) {
        let count = self.children.len();
        if !range_height.is_finite() {
            return (f32::NEG_INFINITY, f32::INFINITY);
        }
        let range = self.visible_range_for_offset(range_height, self.offset_y);
        if !self.has_measured(&range) {
            return (self.offset_y, self.offset_y);
        }
        let measured = |index: usize| self.measured_now.get(index).copied().unwrap_or(false);
        let mut first = range.start;
        while first > 0 && measured(first - 1) {
            first -= 1;
        }
        let mut end = range.end;
        while end < count && measured(end) {
            end += 1;
        }
        // Match the buffer on both sides used by visible_range_for_offset.
        let buffer = self.overscan(range_height);
        let low = if first == 0 {
            f32::NEG_INFINITY
        } else {
            self.item_offsets[first - 1] + self.item_heights[first - 1] + buffer
        };
        let high = if end >= count {
            f32::INFINITY
        } else {
            self.item_offsets[end] - (range_height + buffer)
        };
        (low, high)
    }

    /// Ends the layout pass of a view that estimates heights: asks for a
    /// measure on the next frame when the arranged children include some the
    /// pass did not measure, or measured from a size kept from before they
    /// left the widget graph, or when an item jump is still pending.
    fn settle_estimated_arrange(&mut self, ctx: &mut ArrangeCtx, viewport_height: f32) {
        let from_scratch =
            std::mem::take(&mut self.measure_requested) | self.state.take_view_measure_requested();
        let stale = self
            .stale_suspects
            .iter()
            .any(|index| self.visible_range.contains(index));
        self.stale_suspects.clear();
        let uncovered = !self.has_measured(&self.visible_range);
        // A parent that keeps arranging the view where its measure does not
        // reach gets one more measure for that range, not one every frame.
        let retry = uncovered && self.retried_range.as_ref() != Some(&self.visible_range);
        self.retried_range = uncovered.then(|| self.visible_range.clone());
        let pending = self.state.pending_virtual_item().is_some();
        if (stale && !from_scratch) || retry || pending {
            self.measure_on_next_frame = true;
            ctx.request_animation_frame();
        }
        self.arranged_viewport_height = viewport_height;
        self.arranged_range = self.visible_range.clone();
        self.layout_pass += 1;
    }

    /// Lays the children out one under the other at the heights the layout
    /// holds for them.
    fn place_estimated_items(&mut self, from: usize) {
        // Correcting a measured height leaves the preceding prefix intact.
        let offsets = Rc::make_mut(&mut self.item_offsets);
        let mut content_height = if from == 0 { 0.0 } else { offsets[from] };
        offsets.truncate(from);
        offsets.reserve(self.item_heights.len() - from);
        for height in &self.item_heights[from..] {
            offsets.push(content_height);
            content_height += height + self.spacing;
        }
        if !offsets.is_empty() {
            content_height -= self.spacing;
        }
        self.content_height = content_height;
    }

    /// The measure of a view that estimates heights: only the children near
    /// the viewport are measured, and the view keeps its place while their
    /// heights replace the estimates.
    fn measure_near_viewport(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        theme: &DefaultTheme,
    ) -> Size {
        self.layout_near_viewport(ctx, constraints, theme, true)
    }

    /// The size the measure of a view that estimates heights arrives at,
    /// from the sizes its children answer to a size query, with nothing
    /// kept. Under a bounded height and width that is the space given.
    fn size_near_viewport(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        theme: &DefaultTheme,
    ) -> Size {
        if constraints.max.width.is_finite() && constraints.max.height.is_finite() {
            // What a measure under limited constraints returns.
            return constraints.clamp(constraints.max);
        }
        let kept = (
            self.item_heights.clone(),
            self.item_offsets.clone(),
            self.content_height,
            self.offset_y,
            self.measured_heights.clone(),
            self.measured_widths.clone(),
            self.measured_now.clone(),
        );
        let size = self.layout_near_viewport(ctx, constraints, theme, false);
        (
            self.item_heights,
            self.item_offsets,
            self.content_height,
            self.offset_y,
            self.measured_heights,
            self.measured_widths,
            self.measured_now,
        ) = kept;
        size
    }

    /// Lays out a view that estimates heights. With `commit` it measures the
    /// children near the viewport and keeps the layout. Without, it asks the
    /// same children for their sizes and leaves the caller to put back what
    /// the layout changed.
    fn layout_near_viewport(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        theme: &DefaultTheme,
        commit: bool,
    ) -> Size {
        let count = self.children.len();
        let previous_content_height = self.content_height;
        let previous_item_offsets = std::mem::take(&mut self.item_offsets);
        let previous_visible_range = self.visible_range.clone();

        self.measured_heights.resize(count, None);
        self.measured_widths.resize(count, 0.0);
        if commit {
            self.measured_in_pass.resize(count, 0);
        }
        self.estimate_heights();

        // Where the view is, in the layout of the pass before this one.
        let offset = self.state.current_offset().y;
        let previous_max_offset =
            (previous_content_height - self.state.viewport_size().height).max(0.0);
        let place = if let Some(index) = self
            .state
            .pending_virtual_item()
            .filter(|index| *index < count)
        {
            HeldPlace::Item { index, within: 0.0 }
        } else if count == 0 || previous_item_offsets.len() != count || offset <= 0.5 {
            // A view at its top stays at its top, whatever opens above the
            // first child it shows.
            HeldPlace::Offset(if offset <= 0.5 { 0.0 } else { offset })
        } else if previous_max_offset > 0.0 && offset >= previous_max_offset - 0.5 {
            HeldPlace::End
        } else {
            let index = previous_item_offsets
                .partition_point(|top| *top <= offset)
                .saturating_sub(1);
            HeldPlace::Item {
                index,
                within: (offset - previous_item_offsets[index]).max(0.0),
            }
        };

        let padding = self.padding;
        let scroll_bars = self.scroll_bars;
        let thickness = theme.metrics.scroll_bar_thickness;
        let outer_size = |content_width: f32, content_height: f32, gutter: f32| {
            constraints.clamp(Size::new(
                if constraints.max.width.is_finite() {
                    constraints.max.width
                } else {
                    content_width + padding.left + padding.right + gutter
                },
                if constraints.max.height.is_finite() {
                    constraints.max.height
                } else {
                    content_height + padding.top + padding.bottom
                },
            ))
        };
        let gutter_for = |size: Size, content_height: f32| {
            let inner = inset_rect(Rect::from_origin_size(Point::ZERO, size), padding);
            scroll_bar_gutter(
                scroll_bars,
                ScrollAxes::Vertical,
                inner.size,
                Size::new(0.0, content_height),
                thickness,
            )
            .width
        };

        // The estimates already tell whether the content overflows, so the
        // first width the children are measured at leaves room for the bar.
        self.place_estimated_items(0);
        let mut gutter = gutter_for(
            outer_size(0.0, self.content_height, 0.0),
            self.content_height,
        );
        let mut size = constraints.min;
        let mut range_height = f32::INFINITY;
        for _ in 0..3 {
            let available_width = if constraints.max.width.is_finite() {
                (constraints.max.width - padding.left - padding.right - gutter).max(0.0)
            } else {
                f32::INFINITY
            };
            let child_constraints = Constraints::new(
                Size::new(
                    if available_width.is_finite() {
                        available_width
                    } else {
                        0.0
                    },
                    0.0,
                ),
                Size::new(available_width, f32::INFINITY),
            );
            // A view as tall as its content has every child in its viewport.
            let viewport_height = if constraints.max.height.is_finite() {
                (outer_size(0.0, 0.0, gutter).height - padding.top - padding.bottom).max(0.0)
            } else {
                f32::INFINITY
            };
            // A parent can arrange the view taller than it measured it; the
            // children it then shows are measured too.
            range_height = viewport_height.max(self.arranged_viewport_height);

            self.measured_now.clear();
            self.measured_now.resize(count, false);
            // Measuring the children in range can bring others into range,
            // which are measured in turn; each child is measured once.
            loop {
                // The end is where the arrange will put it.
                let max_offset = (self.content_height - range_height).max(0.0);
                let offset_y = match place {
                    HeldPlace::Item { index, within } => {
                        self.item_offsets[index]
                            + within.min(self.item_heights[index] + self.spacing)
                    }
                    HeldPlace::End => max_offset,
                    HeldPlace::Offset(offset) => offset,
                }
                .clamp(0.0, max_offset);
                self.offset_y = offset_y;
                let mut first_changed = None;
                for index in self.visible_range_for_offset(range_height, offset_y) {
                    if std::mem::replace(&mut self.measured_now[index], true) {
                        continue;
                    }
                    let child = &mut self.children.as_mut_slice()[index];
                    let child_size = if commit {
                        // A child measured in an earlier pass while it was
                        // out of the widget graph missed the changes made to
                        // it there, and a measure that is not from scratch
                        // returns its old size.
                        let last_pass = self.measured_in_pass[index];
                        if last_pass != 0
                            && last_pass != self.layout_pass
                            && !self.arranged_range.contains(&index)
                        {
                            self.stale_suspects.push(index);
                        }
                        self.measured_in_pass[index] = self.layout_pass;
                        child.measure(ctx, child_constraints)
                    } else {
                        child.probe_measure(ctx, child_constraints)
                    };
                    self.measured_widths[index] = child_size.width;
                    self.measured_heights[index] = Some(child_size.height);
                    if self.item_heights[index] != child_size.height {
                        self.item_heights[index] = child_size.height;
                        first_changed.get_or_insert(index);
                    }
                }
                let Some(index) = first_changed else {
                    break;
                };
                self.place_estimated_items(index);
            }

            let content_width = if constraints.max.width.is_finite() {
                0.0
            } else {
                self.measured_widths.iter().copied().fold(0.0, f32::max)
            };
            size = outer_size(content_width, self.content_height, gutter);
            let next = gutter_for(size, self.content_height);
            if next == gutter {
                break;
            }
            gutter = next;
        }
        if !commit {
            return size;
        }

        let viewport = self.viewport_rect(Rect::from_origin_size(Point::ZERO, size));
        self.publish_estimated_layout(ctx, viewport.size, range_height);
        self.update_visible_range(viewport.height());
        let max_offset = self.state.max_offset();
        if let Some(bars) = &mut self.bars {
            bars.set_visibility(ScrollAxes::Vertical, max_offset);
            bars.measure(ctx, size, thickness);
        }
        if previous_content_height != self.content_height
            || previous_item_offsets != self.item_offsets
            || previous_visible_range != self.visible_range
        {
            self.layout_moved_children = true;
        }
        size
    }

    /// Publishes the layout of a pass that estimated heights, and the offset
    /// the pass held the view at, to the shared scroll state.
    fn publish_estimated_layout(
        &mut self,
        ctx: &mut MeasureCtx,
        viewport: Size,
        range_height: f32,
    ) {
        let state = &self.state;

        state.bind_scroll_view(ctx.widget_id(), ctx.widget_id());
        state.sync_virtual_item_offsets(&self.item_offsets);
        let content_size = Size::new(viewport.width, self.content_height);
        let mut state_changed = state.sync_metrics(ScrollAxes::Vertical, viewport, content_size);
        // The pass already brought a pending item to the top of the viewport.
        let _ = state.take_pending_virtual_item();
        state_changed |= state.set_offset(Vector::new(0.0, self.offset_y));
        self.offset_y = self.clamp_offset(viewport.height, state.current_offset().y);
        let free = self.measure_free_offsets(range_height);
        self.state.set_measure_free_offsets(free);
        let state = &self.state;
        if state_changed {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                request_scroll_bar_refresh(ctx, scroll_bar_id);
            }
        }
        self.offset_change
            .defer(ctx, Vector::new(0.0, self.offset_y));
    }

    fn exposed_viewport_strip(&self, viewport: Rect, previous_offset_y: f32) -> Option<Rect> {
        let delta_y = self.offset_y - previous_offset_y;
        if delta_y.abs() <= f32::EPSILON || viewport.is_empty() {
            return None;
        }

        let strip_height = delta_y.abs().min(viewport.height());
        if strip_height <= 0.0 {
            return None;
        }

        if delta_y > 0.0 {
            Some(Rect::new(
                viewport.x(),
                viewport.max_y() - strip_height,
                viewport.width(),
                strip_height,
            ))
        } else {
            Some(Rect::new(
                viewport.x(),
                viewport.y(),
                viewport.width(),
                strip_height,
            ))
        }
    }

    fn scroll_by(&mut self, viewport: Rect, delta_y: f32, ctx: &mut EventCtx) -> bool {
        let previous_offset_y = self.offset_y;
        let next = self.clamp_offset(viewport.height(), previous_offset_y + delta_y);
        if (next - previous_offset_y).abs() > f32::EPSILON {
            self.offset_y = next;
            self.publish_state(ctx, viewport.size);
            ctx.request_arrange();
            if self.item_height_estimate.is_some()
                && self.item_offsets.len() == self.children.len()
                && !self
                    .has_measured(&self.visible_range_for_offset(viewport.height(), self.offset_y))
            {
                // The move brings in children the last pass did not measure.
                self.measure_requested = true;
                ctx.request_measure();
            }
            if let Some(exposed_strip) = self.exposed_viewport_strip(viewport, previous_offset_y) {
                ctx.request_paint_rect(exposed_strip);
            }
            for child in self.visible_children() {
                ctx.request(InvalidationRequest::new(
                    InvalidationTarget::Widget(child.id()),
                    InvalidationKind::Transform,
                ));
            }
            ctx.refresh_drag_targets();
            self.offset_change
                .notify(ctx, Vector::new(0.0, self.offset_y));
            true
        } else {
            false
        }
    }

    /// Brings the view and its shared state in line. A view that estimates
    /// heights leaves a pending item jump to its next measure, which knows
    /// the heights above the item.
    fn sync_state<C>(&mut self, ctx: &mut C, viewport: Size)
    where
        C: ScrollInvalidationCtx + ScrollWidgetCtx,
    {
        let state = &self.state;

        state.bind_scroll_view(ctx.widget_id(), ctx.widget_id());
        state.sync_virtual_item_offsets(&self.item_offsets);
        let content_size = Size::new(viewport.width, self.content_height);
        let mut state_changed = state.sync_metrics(ScrollAxes::Vertical, viewport, content_size);
        let pending = if self.item_height_estimate.is_some() {
            None
        } else {
            state.take_pending_virtual_item()
        };
        if let Some(index) = pending
            && let Some(item_offset) = self.item_offsets.get(index).copied()
        {
            let target_offset = self.clamp_offset(viewport.height, item_offset);
            state_changed |= state.set_offset(Vector::new(0.0, target_offset));
        }
        self.offset_y = self.clamp_offset(viewport.height, state.current_offset().y);
        state_changed |= state.set_offset(Vector::new(0.0, self.offset_y));
        if state_changed {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                request_scroll_bar_refresh(ctx, scroll_bar_id);
            }
        }
        self.offset_change
            .defer(ctx, Vector::new(0.0, self.offset_y));
    }

    fn publish_state(&self, ctx: &mut EventCtx, viewport: Size) {
        let state = &self.state;

        state.bind_scroll_view(ctx.widget_id(), ctx.widget_id());
        let content_size = Size::new(viewport.width, self.content_height);
        let _ = state.sync_metrics(ScrollAxes::Vertical, viewport, content_size);
        if state.set_offset(Vector::new(0.0, self.offset_y)) {
            for scroll_bar_id in state.subscribers().scroll_bar_ids {
                if scroll_bar_id != ctx.widget_id() {
                    request_scroll_bar_refresh(ctx, scroll_bar_id);
                }
            }
        }
    }

    fn update_visible_range(&mut self, viewport_height: f32) {
        // Extend the visible window by a buffer zone so small scrolls keep a
        // stable widget set and avoid unnecessary repaint churn.
        self.visible_range = self.visible_range_for_offset(viewport_height, self.offset_y);
    }

    fn visible_children(&self) -> &[WidgetPod] {
        &self.children.as_slice()[self.visible_range.clone()]
    }

    fn pending_visible_range(&self) -> Option<Range<usize>> {
        let index = self.state.pending_virtual_item()?;
        let offset_y = self.item_offsets.get(index).copied()?;
        Some(self.visible_range_for_offset(self.state.viewport_size().height, offset_y))
    }

    /// Active and pending rows in document order, each visited once.
    /// Distant jumps leave the entire intervening range unvisited.
    fn child_ranges(&self) -> [Range<usize>; 2] {
        let mut first = self.visible_range.clone();
        let Some(mut second) = self.pending_visible_range() else {
            return [first, 0..0];
        };
        if second.start < first.start {
            std::mem::swap(&mut first, &mut second);
        }
        if first.end >= second.start {
            [first.start..first.end.max(second.end), 0..0]
        } else {
            [first, second]
        }
    }
}

impl Default for VirtualScrollView {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ScrollView {
    fn supports_output_reuse(&self) -> bool {
        !self.theme.has_reader()
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let viewport = self.viewport_rect(ctx.bounds()).size;
        if let Event::Pointer(pointer) = event {
            self.handle_touch_pointer(ctx, pointer, viewport);
        }
        if matches!(event, Event::Wake(WakeEvent::AnimationFrame { .. })) {
            self.offset_change.notify(ctx, self.offset);
        }

        match event {
            Event::Pointer(pointer)
                if pointer.kind == sui_core::PointerEventKind::Scroll
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                let delta = pointer
                    .scroll_delta
                    .map(scroll_delta_to_offset)
                    .unwrap_or(pointer.delta);
                self.touch_fling.stop();
                if self.scroll_by(viewport, Vector::new(-delta.x, -delta.y), ctx) {
                    ctx.set_handled();
                }
            }
            Event::Drag(drag) if ctx.phase() != EventPhase::Capture => {
                let axes = (
                    self.overflow_x.is_scrollable(),
                    self.overflow_y.is_scrollable(),
                );
                let visible = self.viewport_rect(ctx.bounds());
                self.drag_auto_scroll.follow(ctx, drag, visible, axes);
            }
            Event::Wake(WakeEvent::AnimationFrame { delta, .. })
                if self.drag_auto_scroll.is_scrolling() =>
            {
                let step = self.drag_auto_scroll.step(*delta);
                // The first frame of a run has no time behind it yet.
                if step == Vector::ZERO || self.scroll_by(viewport, step, ctx) {
                    ctx.request_animation_frame();
                } else {
                    self.drag_auto_scroll.stop();
                }
            }
            Event::Wake(WakeEvent::AnimationFrame { delta, .. })
                if self.touch_fling.is_active() =>
            {
                let step = self.touch_fling.step(*delta);
                let before = self.offset;
                self.scroll_by(viewport, step, ctx);
                self.touch_fling.block(step, self.offset - before);
                if self.touch_fling.is_active() {
                    ctx.request_animation_frame();
                }
            }
            Event::Keyboard(key)
                if ctx.phase() != EventPhase::Capture
                    && ctx.is_focused()
                    && key.state == sui_core::KeyState::Pressed =>
            {
                self.touch_fling.stop();
                let line = 40.0;
                let page = (viewport.height * 0.85).max(line);
                let delta = match key.key.as_str() {
                    "ArrowUp" => Some(Vector::new(0.0, -line)),
                    "ArrowDown" => Some(Vector::new(0.0, line)),
                    "ArrowLeft" => Some(Vector::new(-line, 0.0)),
                    "ArrowRight" => Some(Vector::new(line, 0.0)),
                    "PageUp" => Some(Vector::new(0.0, -page)),
                    "PageDown" => Some(Vector::new(0.0, page)),
                    "Home" => Some(Vector::new(-self.offset.x, -self.offset.y)),
                    "End" => Some(Vector::new(
                        self.content_size.width - viewport.width - self.offset.x,
                        self.content_size.height - viewport.height - self.offset.y,
                    )),
                    _ => None,
                };

                if let Some(delta) = delta
                    && self.scroll_by(viewport, delta, ctx)
                {
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == sui_core::PointerEventKind::Down
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                ctx.request_focus();
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        self.ensure_scroll_bars();
        let previous_gutter = self.gutter;
        self.gutter = Size::ZERO;
        let mut outer = constraints.min;
        // Start without bars on every measure so shrinking content releases its
        // gutter. Remeasure after reserving space so wrapped text uses the real
        // viewport width; both axes can need one additional resolution pass.
        for pass in 0..3 {
            let available = scroll_viewport_size(constraints.max, self.gutter);
            let hint = Size::new(
                if available.width.is_finite() {
                    available.width
                } else {
                    constraints.min.width
                },
                if available.height.is_finite() {
                    available.height
                } else {
                    constraints.min.height
                },
            );
            let width_intrinsic = if self.overflow_x.is_scrollable()
                && self.content_width == ContentExtent::MinContent
            {
                self.child
                    .child_mut()
                    .intrinsic_size(ctx, Axis::Horizontal, hint.height)
            } else {
                IntrinsicSize::default()
            };
            let height_intrinsic = if self.overflow_y.is_scrollable()
                && self.content_height == ContentExtent::MinContent
            {
                self.child
                    .child_mut()
                    .intrinsic_size(ctx, Axis::Vertical, hint.width)
            } else {
                IntrinsicSize::default()
            };
            let mut child_constraints = Constraints::new(Size::ZERO, available);
            if self.overflow_x.is_scrollable() {
                (child_constraints.min.width, child_constraints.max.width) = self
                    .content_width
                    .resolve(hint.width, width_intrinsic.minimum);
            } else if available.width.is_finite() {
                child_constraints.min.width = available.width;
            }
            if self.overflow_y.is_scrollable() {
                (child_constraints.min.height, child_constraints.max.height) = self
                    .content_height
                    .resolve(hint.height, height_intrinsic.minimum);
            } else if available.height.is_finite() {
                child_constraints.min.height = available.height;
            }
            // Probe at full width so a shrinking child can release its gutter
            // without replacing the committed layout of every unchanged row.
            if pass == 0
                && previous_gutter.width > 0.0
                && self.scroll_axes() == ScrollAxes::Vertical
                && self.content_height == ContentExtent::Natural
                && available.width.is_finite()
                && available.height.is_finite()
                && self.child.child().clamps_probe_height()
            {
                // One representable step past the overflow threshold suffices
                // for children whose natural height is simply clamped.
                let mut probe = child_constraints;
                probe.max.height = (available.height + f32::EPSILON).next_up();
                let size = self.child.measure_size(ctx, probe);
                self.gutter = scroll_bar_gutter(
                    self.scroll_bars,
                    ScrollAxes::Vertical,
                    available,
                    size,
                    theme.metrics.scroll_bar_thickness,
                );
                if self.gutter != Size::ZERO {
                    continue;
                }
            }
            self.content_size = self.child.measure(ctx, child_constraints);
            outer = constraints.clamp(Size::new(
                if constraints.max.width.is_finite() {
                    constraints.max.width
                } else {
                    self.content_size.width + self.gutter.width
                },
                if self.shrink_height || !constraints.max.height.is_finite() {
                    self.content_size.height + self.gutter.height
                } else {
                    constraints.max.height
                },
            ));
            let next = scroll_bar_gutter(
                self.scroll_bars,
                self.scroll_axes(),
                outer,
                self.content_size,
                theme.metrics.scroll_bar_thickness,
            );
            if next == self.gutter {
                break;
            }
            self.gutter = next;
        }
        if self.gutter != previous_gutter {
            ctx.request_paint();
        }
        self.sync_state(ctx, scroll_viewport_size(outer, self.gutter));
        let axes = self.scroll_axes();
        let max_offset = self.state.max_offset();
        if let Some(bars) = &mut self.bars {
            bars.set_visibility(axes, max_offset);
            bars.measure(ctx, outer, theme.metrics.scroll_bar_thickness);
        }
        outer
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        self.gutter = scroll_bar_gutter(
            self.scroll_bars,
            self.scroll_axes(),
            bounds.size,
            self.content_size,
            theme.metrics.scroll_bar_thickness,
        );
        let viewport = self.viewport_rect(bounds);
        self.sync_state(ctx, viewport.size);
        let measured = self.child.child().measured_size();
        let child_size = Size::new(
            if self.overflow_x == Overflow::Clip {
                viewport.width()
            } else {
                measured.width
            },
            if self.overflow_y == Overflow::Clip {
                viewport.height()
            } else {
                measured.height
            },
        );
        let content = Rect::from_origin_size(
            Point::new(bounds.x() - self.offset.x, bounds.y() - self.offset.y),
            child_size,
        );
        if self.local_content {
            self.child.child_mut().arrange_scroll_content(ctx, content);
        } else {
            self.child.arrange(ctx, content);
        }
        let axes = self.scroll_axes();
        let max_offset = self.state.max_offset();
        if let Some(bars) = &mut self.bars {
            bars.set_visibility(axes, max_offset);
            bars.arrange(ctx, bounds, theme.metrics.scroll_bar_thickness);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        if self.should_clip_paint() {
            ctx.push_clip_rect(self.clip_rect(ctx.bounds()));
            self.child.paint(ctx);
            ctx.pop_clip();
        } else {
            self.child.paint(ctx);
        }
        if let Some(bars) = &self.bars {
            ctx.push_clip_rect(ctx.bounds());
            bars.paint(ctx);
            ctx.pop_clip();
        }
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: if self.scroll_axes() == ScrollAxes::None {
                LayerCompositionMode::Normal
            } else {
                LayerCompositionMode::Scroll
            },
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::ScrollView, ctx.bounds());
        node.name = self.name.clone();
        node.actions = vec![SemanticsAction::Focus];
        node.state.focused = ctx.is_focused();
        ctx.push(node);
        self.child.semantics(ctx);
        if let Some(bars) = &self.bars {
            bars.semantics(ctx);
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
        self.child.visit_children(visitor);
        if let Some(bars) = &self.bars {
            bars.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
        if let Some(bars) = &mut self.bars {
            bars.visit_children_mut(visitor);
        }
    }
}

impl Widget for VirtualScrollView {
    fn supports_output_reuse(&self) -> bool {
        !self.theme.has_reader()
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let viewport = self.viewport_rect(ctx.bounds());
        if let Event::Pointer(pointer) = event {
            self.handle_touch_pointer(ctx, pointer, viewport);
        }
        if matches!(event, Event::Wake(WakeEvent::AnimationFrame { .. })) {
            self.offset_change
                .notify(ctx, Vector::new(0.0, self.offset_y));
            if std::mem::take(&mut self.measure_on_next_frame) {
                self.measure_requested = true;
                ctx.request_measure();
            }
        }

        match event {
            Event::Pointer(pointer)
                if pointer.kind == sui_core::PointerEventKind::Scroll
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                let delta = pointer
                    .scroll_delta
                    .map(scroll_delta_to_offset)
                    .unwrap_or(pointer.delta);
                self.touch_fling.stop();
                if self.scroll_by(viewport, -delta.y, ctx) {
                    ctx.set_handled();
                }
            }
            Event::Drag(drag) if ctx.phase() != EventPhase::Capture => {
                self.drag_auto_scroll
                    .follow(ctx, drag, viewport, (false, true));
            }
            Event::Wake(WakeEvent::AnimationFrame { delta, .. })
                if self.drag_auto_scroll.is_scrolling() =>
            {
                let step = self.drag_auto_scroll.step(*delta).y;
                if step == 0.0 || self.scroll_by(viewport, step, ctx) {
                    ctx.request_animation_frame();
                } else {
                    self.drag_auto_scroll.stop();
                }
            }
            Event::Wake(WakeEvent::AnimationFrame { delta, .. })
                if self.touch_fling.is_active() =>
            {
                let step = self.touch_fling.step(*delta);
                let before = self.offset_y;
                self.scroll_by(viewport, step.y, ctx);
                self.touch_fling
                    .block(step, Vector::new(0.0, self.offset_y - before));
                if self.touch_fling.is_active() {
                    ctx.request_animation_frame();
                }
            }
            Event::Keyboard(key)
                if ctx.phase() != EventPhase::Capture
                    && ctx.is_focused()
                    && key.state == sui_core::KeyState::Pressed =>
            {
                self.touch_fling.stop();
                let line = 40.0;
                let page = (viewport.height() * 0.85).max(line);
                let delta = match key.key.as_str() {
                    "ArrowUp" => Some(-line),
                    "ArrowDown" => Some(line),
                    "PageUp" => Some(-page),
                    "PageDown" => Some(page),
                    "Home" => Some(-self.offset_y),
                    "End" => Some(self.content_height - viewport.height() - self.offset_y),
                    _ => None,
                };

                if let Some(delta) = delta
                    && self.scroll_by(viewport, delta, ctx)
                {
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == sui_core::PointerEventKind::Down
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                ctx.request_focus();
            }
            _ => {}
        }
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if self.item_height_estimate.is_none() {
            return self.measure(ctx, constraints);
        }
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        self.size_near_viewport(ctx, constraints, &theme)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        self.ensure_scroll_bars();
        if self.item_height_estimate.is_some() {
            return self.measure_near_viewport(ctx, constraints, &theme);
        }
        let previous_content_height = self.content_height;
        let previous_item_offsets = std::mem::take(&mut self.item_offsets);
        let previous_visible_range = self.visible_range.clone();
        let mut gutter = 0.0;
        let mut size = constraints.min;
        for _ in 0..3 {
            let available_width = if constraints.max.width.is_finite() {
                (constraints.max.width - self.padding.left - self.padding.right - gutter).max(0.0)
            } else {
                f32::INFINITY
            };
            let child_constraints = Constraints::new(
                Size::new(
                    if available_width.is_finite() {
                        available_width
                    } else {
                        0.0
                    },
                    0.0,
                ),
                Size::new(available_width, f32::INFINITY),
            );
            let offsets = Rc::make_mut(&mut self.item_offsets);
            offsets.clear();
            offsets.reserve(self.children.len());
            let mut content_width: f32 = 0.0;
            let mut content_height = 0.0;
            for child in self.children.as_mut_slice() {
                let child_size = child.measure(ctx, child_constraints);
                offsets.push(content_height);
                content_width = content_width.max(child_size.width);
                content_height += child_size.height + self.spacing;
            }
            if !offsets.is_empty() {
                content_height -= self.spacing;
            }
            self.content_height = content_height;
            size = constraints.clamp(Size::new(
                if constraints.max.width.is_finite() {
                    constraints.max.width
                } else {
                    content_width + self.padding.left + self.padding.right + gutter
                },
                if constraints.max.height.is_finite() {
                    constraints.max.height
                } else {
                    content_height + self.padding.top + self.padding.bottom
                },
            ));
            let inner = inset_rect(Rect::from_origin_size(Point::ZERO, size), self.padding);
            let next = scroll_bar_gutter(
                self.scroll_bars,
                ScrollAxes::Vertical,
                inner.size,
                Size::new(0.0, self.content_height),
                theme.metrics.scroll_bar_thickness,
            )
            .width;
            if next == gutter {
                break;
            }
            gutter = next;
        }
        let viewport = self.viewport_rect(Rect::from_origin_size(Point::ZERO, size));
        self.sync_state(ctx, viewport.size);
        self.update_visible_range(viewport.height());
        let max_offset = self.state.max_offset();
        if let Some(bars) = &mut self.bars {
            bars.set_visibility(ScrollAxes::Vertical, max_offset);
            bars.measure(ctx, size, theme.metrics.scroll_bar_thickness);
        }
        if previous_content_height != self.content_height
            || previous_item_offsets != self.item_offsets
            || previous_visible_range != self.visible_range
        {
            ctx.request_paint();
        }
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.theme.follow(ctx);
        let theme = self.resolved_theme();
        let viewport = self.viewport_rect(bounds);
        if std::mem::take(&mut self.layout_moved_children) {
            // A paint of the view's area keeps what the children that only
            // moved painted, where a paint of the whole view would not.
            ctx.request(
                InvalidationRequest::new(
                    InvalidationTarget::Widget(ctx.widget_id()),
                    InvalidationKind::Paint,
                )
                .with_region(bounds),
            );
        }
        self.sync_state(ctx, viewport.size);
        let previous_visible_range = self.visible_range.clone();
        let previous_arranged_offset_y = self.last_arranged_offset_y;
        self.update_visible_range(viewport.height());
        if self.visible_range != previous_visible_range
            && (self.offset_y - previous_arranged_offset_y).abs() <= f32::EPSILON
        {
            ctx.request_paint();
        }
        self.last_arranged_offset_y = self.offset_y;
        if self.item_height_estimate.is_some() {
            self.settle_estimated_arrange(ctx, viewport.height());
        }
        let viewport_width = viewport.width();
        let visible_range = self.visible_range.clone();
        let offset_y = self.offset_y;
        let item_offsets = &self.item_offsets[visible_range.clone()];
        for (relative_index, child) in self.children.as_mut_slice()[visible_range]
            .iter_mut()
            .enumerate()
        {
            let child_size = child.measured_size();
            child.arrange(
                ctx,
                Rect::from_origin_size(
                    Point::new(
                        viewport.x(),
                        viewport.y() + item_offsets[relative_index] - offset_y,
                    ),
                    Size::new(
                        if viewport_width.is_finite() {
                            viewport_width
                        } else {
                            child_size.width
                        },
                        child_size.height,
                    ),
                ),
            );
        }
        let max_offset = self.state.max_offset();
        if let Some(bars) = &mut self.bars {
            bars.set_visibility(ScrollAxes::Vertical, max_offset);
            bars.arrange(ctx, bounds, theme.metrics.scroll_bar_thickness);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let viewport = self.viewport_rect(ctx.bounds());
        ctx.push_clip_rect(viewport);
        for child in self.visible_children() {
            child.paint(ctx);
        }
        ctx.pop_clip();
        if let Some(bars) = &self.bars {
            ctx.push_clip_rect(ctx.bounds());
            bars.paint(ctx);
            ctx.pop_clip();
        }
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: LayerCompositionMode::Scroll,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::ScrollView, ctx.bounds());
        node.name = self.name.clone();
        node.actions = vec![SemanticsAction::Focus];
        node.state.focused = ctx.is_focused();
        ctx.push(node);
        for child in self.visible_children() {
            child.semantics(ctx);
        }
        if let Some(bars) = &self.bars {
            bars.semantics(ctx);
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
        for range in self.child_ranges() {
            for child in &self.children.as_slice()[range] {
                visitor.visit(child);
            }
        }
        if let Some(bars) = &self.bars {
            bars.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for range in self.child_ranges() {
            for child in &mut self.children.as_mut_slice()[range] {
                visitor.visit(child);
            }
        }
        if let Some(bars) = &mut self.bars {
            bars.visit_children_mut(visitor);
        }
    }
}

fn scroll_delta_to_offset(delta: ScrollDelta) -> Vector {
    match delta {
        ScrollDelta::Lines(delta) => Vector::new(delta.x * 40.0, delta.y * 40.0),
        ScrollDelta::Pixels(delta) => delta,
    }
}

fn axis_limited_offset(axes: ScrollAxes, offset: Vector) -> Vector {
    Vector::new(
        if axes.allows_horizontal() {
            offset.x.max(0.0)
        } else {
            0.0
        },
        if axes.allows_vertical() {
            offset.y.max(0.0)
        } else {
            0.0
        },
    )
}

fn shared_max_offset(viewport: Size, content_size: Size) -> Vector {
    Vector::new(
        (content_size.width - viewport.width).max(0.0),
        (content_size.height - viewport.height).max(0.0),
    )
}

fn clamp_shared_offset(
    axes: ScrollAxes,
    viewport: Size,
    content_size: Size,
    offset: Vector,
) -> Vector {
    let max = shared_max_offset(viewport, content_size);
    Vector::new(
        if axes.allows_horizontal() {
            offset.x.clamp(0.0, max.x)
        } else {
            0.0
        },
        if axes.allows_vertical() {
            offset.y.clamp(0.0, max.y)
        } else {
            0.0
        },
    )
}

pub(crate) trait ScrollInvalidationCtx {
    fn push_invalidation(&mut self, request: InvalidationRequest);
    fn request_animation_frame(&mut self);
}

pub(crate) trait ScrollWidgetCtx {
    fn widget_id(&self) -> WidgetId;
}

impl ScrollInvalidationCtx for EventCtx {
    fn push_invalidation(&mut self, request: InvalidationRequest) {
        self.request(request);
    }

    fn request_animation_frame(&mut self) {
        EventCtx::request_animation_frame(self);
    }
}

impl ScrollInvalidationCtx for MeasureCtx {
    fn push_invalidation(&mut self, request: InvalidationRequest) {
        self.request(request);
    }

    fn request_animation_frame(&mut self) {
        MeasureCtx::request_animation_frame(self);
    }
}

impl ScrollInvalidationCtx for ArrangeCtx {
    fn push_invalidation(&mut self, request: InvalidationRequest) {
        self.request(request);
    }

    fn request_animation_frame(&mut self) {
        ArrangeCtx::request_animation_frame(self);
    }
}

impl ScrollWidgetCtx for EventCtx {
    fn widget_id(&self) -> WidgetId {
        self.widget_id()
    }
}

impl ScrollWidgetCtx for MeasureCtx {
    fn widget_id(&self) -> WidgetId {
        self.widget_id()
    }
}

impl ScrollWidgetCtx for ArrangeCtx {
    fn widget_id(&self) -> WidgetId {
        self.widget_id()
    }
}

pub(crate) fn request_scroll_bar_refresh<C>(ctx: &mut C, widget_id: WidgetId)
where
    C: ScrollInvalidationCtx,
{
    for kind in [
        InvalidationKind::Paint,
        InvalidationKind::HitTest,
        InvalidationKind::Semantics,
    ] {
        ctx.push_invalidation(InvalidationRequest::new(
            InvalidationTarget::Widget(widget_id),
            kind,
        ));
    }
}

fn request_scroll_view_refresh<C>(ctx: &mut C, widget_id: WidgetId, content_id: Option<WidgetId>)
where
    C: ScrollInvalidationCtx,
{
    ctx.push_invalidation(InvalidationRequest::new(
        InvalidationTarget::Widget(widget_id),
        InvalidationKind::Arrange,
    ));
    if let Some(content_id) = content_id {
        ctx.push_invalidation(InvalidationRequest::new(
            InvalidationTarget::Widget(content_id),
            InvalidationKind::Transform,
        ));
    }
}

fn inset_constraints(constraints: Constraints, insets: Insets) -> Constraints {
    let horizontal = insets.left + insets.right;
    let vertical = insets.top + insets.bottom;

    Constraints::new(
        Size::new(
            (constraints.min.width - horizontal).max(0.0),
            (constraints.min.height - vertical).max(0.0),
        ),
        Size::new(
            (constraints.max.width - horizontal).max(0.0),
            (constraints.max.height - vertical).max(0.0),
        ),
    )
}

fn expand_size(size: Size, insets: Insets) -> Size {
    Size::new(
        size.width + insets.left + insets.right,
        size.height + insets.top + insets.bottom,
    )
}

fn aligned_child_constraints(
    constraints: Constraints,
    horizontal: Alignment,
    vertical: Alignment,
) -> Constraints {
    Constraints::new(
        Size::new(
            if horizontal == Alignment::Stretch && constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                0.0
            },
            if vertical == Alignment::Stretch && constraints.max.height.is_finite() {
                constraints.max.height
            } else {
                0.0
            },
        ),
        constraints.max,
    )
}

fn stretched_dimension(alignment: Alignment, max: f32, fallback: f32) -> f32 {
    if alignment == Alignment::Stretch && max.is_finite() {
        max
    } else {
        fallback
    }
}

/// A rect of `size` at the origin: the bounds a widget measured at `size`
/// is arranged in, for asking where it would place its children.
fn size_rect(size: Size) -> Rect {
    Rect::from_origin_size(Point::ZERO, size)
}

/// The first baseline of `child` arranged in `rect`, from the top of its
/// parent.
fn child_baseline(child: &SingleChild, ctx: &MeasureCtx, rect: Rect) -> Option<f32> {
    Some(rect.y() + child.first_baseline(ctx, rect.size)?)
}

fn aligned_offset(alignment: Alignment, remaining: f32) -> f32 {
    let remaining = remaining.max(0.0);
    match alignment {
        // Only a row flex aligns by baseline; elsewhere it places a child
        // at the start.
        Alignment::Start | Alignment::Stretch | Alignment::Baseline => 0.0,
        Alignment::Center => remaining * 0.5,
        Alignment::End => remaining,
    }
}

fn sized_box_constraints(
    constraints: Constraints,
    width: Option<f32>,
    height: Option<f32>,
) -> Constraints {
    Constraints::new(
        Size::new(width.unwrap_or(0.0), height.unwrap_or(0.0)),
        Size::new(
            width.unwrap_or(constraints.max.width),
            height.unwrap_or(constraints.max.height),
        ),
    )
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

fn stack_arranged_child_size(
    axis: Axis,
    alignment: Alignment,
    measured: Size,
    cross_available: f32,
) -> Size {
    let main = axis_main(axis, measured);
    let measured_cross = axis_cross(axis, measured);
    let cross = if alignment == Alignment::Stretch {
        cross_available
    } else {
        measured_cross.min(cross_available)
    };
    axis_size(axis, main, cross)
}

fn axis_point(axis: Axis, main: f32, cross: f32) -> Point {
    match axis {
        Axis::Horizontal => Point::new(main, cross),
        Axis::Vertical => Point::new(cross, main),
    }
}

fn stack_child_constraints(
    axis: Axis,
    remaining_main: f32,
    max_cross: f32,
    stretch_cross: bool,
) -> Constraints {
    let min_cross = if stretch_cross { max_cross } else { 0.0 };

    match axis {
        Axis::Horizontal => Constraints::new(
            Size::new(0.0, min_cross),
            Size::new(remaining_main, max_cross),
        ),
        Axis::Vertical => Constraints::new(
            Size::new(min_cross, 0.0),
            Size::new(max_cross, remaining_main),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use super::{
        Align, Background, ContentExtent, Dock, FixedPaneSplit, Flex, MeasuredBottomDock, Overflow,
        Padding, RebuildOnChange, RebuildOnConstraints, ScrollAxes, ScrollBar, ScrollBarColors,
        ScrollState, ScrollView, SemanticRegion, SizedBox, Stack, SwitchView, TrailingSlotRow,
        VirtualScrollView,
    };
    use crate::{DefaultTheme, SplitView};
    use sui_core::{
        Color, Event, InvalidationKind, InvalidationRequest, InvalidationTarget, Point,
        PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerKind, Rect,
        ScrollDelta, SemanticsAction, SemanticsActionRequest, SemanticsNode, SemanticsRole,
        SemanticsValue, Size, Vector, WidgetId, WindowEvent,
    };
    use sui_layout::{
        Alignment, Axis, Constraints, FlexAlignContent, FlexItem, FlexWrap, Padding as Insets,
    };
    use sui_reactive::Signal;
    use sui_runtime::{
        Application, ArrangeCtx, EventCtx, EventPhase, LayerOptions, MeasureCtx, PaintBoundaryMode,
        PaintCtx, RenderOutput, Runtime, SemanticsCtx, SingleChild, Widget, WidgetGraphSnapshot,
        WidgetNodeSnapshot, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor, WindowBuilder,
    };
    use sui_scene::{Brush, LayerCompositionMode, SceneCommand, SceneLayerDescriptor};

    #[test]
    fn flex_reads_and_replaces_each_childs_flex_item() {
        let mut flex = Flex::horizontal()
            .align_items(Alignment::Start)
            .with_child(crate::Label::new("Fixed"))
            .with_item(crate::Label::new("Fill"), FlexItem::flex(1.0));
        assert_eq!(flex.flex_items().len(), 2);
        assert_eq!(flex.flex_item(1), Some(FlexItem::flex(1.0)));
        assert!(flex.set_flex_item(0, FlexItem::fixed(40.0)));
        assert_eq!(flex.flex_item(0), Some(FlexItem::fixed(40.0)));
        assert!(!flex.set_flex_item(2, FlexItem::new()));
        assert_eq!(flex.flex_item(2), None);
    }

    #[test]
    fn retained_output_matches_full_callbacks_across_text_dpi_and_style_changes() {
        use crate::{Button, Grid, Label};
        use sui_layout::GridTrack;
        use sui_render_wgpu::WgpuRenderer;
        struct Gate {
            child: SingleChild,
            reuse: bool,
        }
        impl Widget for Gate {
            fn supports_output_reuse(&self) -> bool {
                self.reuse
            }
            fn measure(&mut self, c: &mut MeasureCtx, k: Constraints) -> Size {
                self.child.measure(c, k)
            }
            fn arrange(&mut self, c: &mut ArrangeCtx, r: Rect) {
                self.child.arrange(c, r);
            }
            fn paint(&self, c: &mut PaintCtx) {
                self.child.paint(c);
            }
            fn semantics(&self, c: &mut SemanticsCtx) {
                self.child.semantics(c);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                self.child.visit_children(v);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                self.child.visit_children_mut(v);
            }
        }
        let text = Signal::new("Initial text".to_string());
        let mut runtimes = [Runtime::new(), Runtime::new()];
        let mut renderers = [WgpuRenderer::new(), WgpuRenderer::new()];
        let windows: Vec<_> = runtimes
            .iter_mut()
            .enumerate()
            .map(|(i, runtime)| {
                let mut grid =
                    Grid::new([GridTrack::Fraction(1.0), GridTrack::Fraction(1.0)]).gap(3.0);
                for index in 0..12 {
                    let label = if index == 0 {
                        Label::new("").text_from(text.clone())
                    } else {
                        Label::new("Stable text")
                    };
                    grid.push(
                        Stack::horizontal()
                            .with_child(label)
                            .with_child(Button::new(format!("Button {index}"))),
                    );
                }
                runtime
                    .add_window(
                        WindowBuilder::new()
                            .initial_size(Size::new(640.0, 320.0))
                            .root(Gate {
                                child: SingleChild::new(grid),
                                reuse: i == 0,
                            }),
                    )
                    .unwrap()
            })
            .collect();
        for revision in 0..4 {
            text.set(
                match revision {
                    1 => "A longer line for measurement",
                    3 => "Another revision",
                    _ => "Short",
                }
                .to_string(),
            );
            let mut captures = Vec::new();
            let mut semantic_names = Vec::new();
            for ((runtime, renderer), window) in
                runtimes.iter_mut().zip(&mut renderers).zip(&windows)
            {
                if revision == 2 {
                    runtime
                        .handle_event(
                            *window,
                            Event::Window(sui_core::WindowEvent::ScaleFactorChanged {
                                scale_factor: 1.25,
                                raw_dpi: None,
                                suggested_size: Some(Size::new(640.0, 320.0)),
                            }),
                        )
                        .unwrap();
                }
                if revision == 3 {
                    sui_runtime::set_window_render_options(
                        *window,
                        sui_runtime::WindowRenderOptions::new(false, 1.0)
                            .with_optical_vertical_text_alignment_enabled(false),
                    );
                }
                let output = runtime.render(*window).unwrap();
                semantic_names.push(
                    output
                        .semantics
                        .iter()
                        .map(|n| n.name.clone())
                        .collect::<Vec<_>>(),
                );
                renderer.render(&output.frame).unwrap();
                captures.push(renderer.capture_rgba(*window).unwrap());
            }
            assert_eq!(semantic_names[0], semantic_names[1]);
            assert_eq!(
                captures[0].pixels(),
                captures[1].pixels(),
                "revision {revision}"
            );
        }
    }

    #[test]
    fn axis_flex_matches_full_probe_geometry_after_text_and_viewport_changes() {
        use crate::Label;
        use sui_layout::{FlexMeasurePhase, flex_layout, flex_layout_with_probes};
        struct ProbeMode {
            flex: Flex,
            legacy: bool,
        }
        impl Widget for ProbeMode {
            fn measure_axis(&mut self, ctx: &mut MeasureCtx, c: Constraints, axis: Axis) -> f32 {
                if !self.legacy {
                    return self.flex.measure_axis(ctx, c, axis);
                }
                let size = self.measure_size(ctx, c);
                match axis {
                    Axis::Horizontal => size.width,
                    Axis::Vertical => size.height,
                }
            }
            fn measure_size(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                if !self.legacy {
                    return self.flex.measure_size(ctx, c);
                }
                flex_layout(self.flex.style, &self.flex.items, c, |i, c| {
                    self.flex.children.as_mut_slice()[i].probe_measure(ctx, c)
                })
                .size
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                if !self.legacy {
                    return self.flex.measure(ctx, c);
                }
                flex_layout_with_probes(self.flex.style, &self.flex.items, c, |i, c, phase| {
                    let child = &mut self.flex.children.as_mut_slice()[i];
                    match phase {
                        FlexMeasurePhase::Probe => child.probe_measure(ctx, c),
                        FlexMeasurePhase::Commit => child.measure(ctx, c),
                    }
                })
                .size
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.flex.arrange(ctx, bounds);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                self.flex.visit_children(v);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                self.flex.visit_children_mut(v);
            }
        }
        fn tree(legacy: bool, depth: usize, text: Signal<String>) -> ProbeMode {
            let flex = if depth == 0 {
                Flex::vertical()
                    .align_items(Alignment::Start)
                    .gap(2.0)
                    .with_child(Label::new("").text_from(text))
                    .with_child(Label::new("A second wrapping label with several words"))
            } else {
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .gap(2.0)
                    .with_child(Label::new(format!("Depth {depth}")))
                    .with_child(Padding::all(1.0, tree(legacy, depth - 1, text)))
            };
            ProbeMode { flex, legacy }
        }
        let text = Signal::new("Wrapping text with variable width".to_string());
        let mut runtimes = [Runtime::new(), Runtime::new()];
        let windows: Vec<_> = runtimes
            .iter_mut()
            .enumerate()
            .map(|(index, runtime)| {
                runtime
                    .add_window(
                        WindowBuilder::new()
                            .initial_size(Size::new(640.0, 320.0))
                            .root(tree(index == 0, 5, text.clone())),
                    )
                    .unwrap()
            })
            .collect();
        for (width, content) in [
            (640.0, "Initial contents"),
            (347.25, "A much longer revision wrapping at a new width"),
            (720.5, "Short"),
        ] {
            text.set(content.to_string());
            let bounds: Vec<Vec<_>> = runtimes
                .iter_mut()
                .zip(&windows)
                .map(|(runtime, window)| {
                    runtime
                        .handle_event(
                            *window,
                            Event::Window(sui_core::WindowEvent::Resized(Size::new(width, 320.0))),
                        )
                        .unwrap();
                    runtime.render(*window).unwrap();
                    runtime
                        .widget_graph(*window)
                        .unwrap()
                        .nodes
                        .iter()
                        .map(|n| n.bounds)
                        .collect()
                })
                .collect();
            assert_eq!(bounds[0], bounds[1]);
        }
    }

    #[test]
    fn flex_auto_column_probes_clamping_children_once_and_commits_resolved_heights() {
        struct Record {
            probes: Rc<Cell<usize>>,
            committed: Rc<RefCell<Vec<Size>>>,
            size: Size,
        }
        impl Widget for Record {
            fn clamps_probe_height(&self) -> bool {
                true
            }
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.probes.set(self.probes.get() + 1);
                c.clamp(self.size)
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                let size = c.clamp(self.size);
                self.committed.borrow_mut().push(size);
                size
            }
        }
        let probes = Rc::new(Cell::new(0));
        let committed = Rc::new(RefCell::new(Vec::new()));
        let mut column = Flex::vertical().gap(2.0).align_items(Alignment::Start);
        for size in [Size::new(56.0, 40.0), Size::new(36.0, 20.0)] {
            column.push(Record {
                size,
                probes: probes.clone(),
                committed: committed.clone(),
            });
        }
        let mut ctx = MeasureCtx::with_layout(
            sui_core::WindowId::new(1),
            WidgetId::new(2),
            Rect::ZERO,
            sui_layout::LayoutContext::new(
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        );
        let limits = Constraints::new(Size::ZERO, Size::new(64.0, 32.0));
        let size = column.measure_size(&mut ctx, limits);
        assert_eq!(size, Size::new(56.0, 32.0));
        assert_eq!(probes.get(), 2);
        assert!(committed.borrow().is_empty());
        assert_eq!(column.measure(&mut ctx, limits), size);
        assert_eq!(
            *committed.borrow(),
            [Size::new(56.0, 20.0), Size::new(36.0, 10.0)]
        );
    }

    #[test]
    fn projected_flex_queries_match_full_probes_with_wrap_and_cross_dependent_children() {
        use std::sync::Arc;
        use sui_layout::{FlexStyle, FlexWrap, flex_layout};
        struct Responsive(usize);
        impl Widget for Responsive {
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(
                    (45.0 + self.0 as f32 * 7.0).min(c.max.height * 2.0),
                    7.0 * (120.0 / c.max.width.max(1.0)).ceil(),
                ))
            }
        }
        for axis in [Axis::Horizontal, Axis::Vertical] {
            for wrap in [FlexWrap::NoWrap, FlexWrap::Wrap] {
                for width in [31.25, 117.5, 480.0] {
                    for alignment in [Alignment::Start, Alignment::Stretch] {
                        let style = FlexStyle::new(axis)
                            .align_content(FlexAlignContent::Start)
                            .wrap(wrap)
                            .gap(3.5)
                            .align_items(alignment);
                        let items = [
                            FlexItem::new(),
                            FlexItem::flex(1.0).min_width(8.0).max_height(45.0),
                            FlexItem::new().basis_fraction(0.3),
                            FlexItem::fixed(23.0),
                        ];
                        let c = Constraints::new(Size::new(4.0, 9.0), Size::new(width, 180.0));
                        let mut ctx = MeasureCtx::with_layout(
                            sui_core::WindowId::new(1),
                            WidgetId::new(1),
                            Rect::ZERO,
                            sui_layout::LayoutContext::new(
                                sui_core::DpiInfo::default(),
                                Arc::new(sui_text::TextSystem::new()),
                                Arc::new(sui_text::FontRegistry::new()),
                                Arc::new(sui_scene::ImageRegistry::new()),
                            ),
                        );
                        let expected = flex_layout(style, &items, c, |index, c| {
                            Responsive(index).measure_size(&mut ctx, c)
                        })
                        .size;
                        let mut flex = Flex::new(axis).align_items(Alignment::Start);
                        flex.style = style;
                        for (index, item) in items.into_iter().enumerate() {
                            flex.push_item(Responsive(index), item);
                        }
                        assert_eq!(flex.measure_size(&mut ctx, c), expected);
                        assert_eq!(
                            flex.measure_axis(&mut ctx, c, Axis::Horizontal),
                            expected.width
                        );
                        assert_eq!(
                            flex.measure_axis(&mut ctx, c, Axis::Vertical),
                            expected.height
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nested_flex_probes_commit_leaf_layout_only_after_constraints_are_resolved() {
        struct Leaf(Rc<Cell<u32>>, Rc<Cell<f32>>);
        impl Widget for Leaf {
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(30.0, 12.0))
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.set(self.0.get() + 1);
                self.1.set(c.max.width);
                c.clamp(Size::new(30.0, 12.0))
            }
        }
        struct Preview {
            child: WidgetPod,
            commits: Rc<Cell<u32>>,
        }
        impl Widget for Preview {
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                let before = self.commits.get();
                let provisional = self.child.probe_measure(ctx, c);
                assert_eq!(
                    self.commits.get(),
                    before,
                    "provisional Flex traversal committed a leaf"
                );
                let size = self.child.measure(ctx, c);
                assert_eq!(size, provisional);
                assert_eq!(
                    self.commits.get(),
                    before + 1,
                    "final traversal should commit the leaf once"
                );
                size
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, r: Rect) {
                self.child.arrange(ctx, r);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                v.visit(&self.child);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                v.visit(&mut self.child);
            }
        }
        struct SizeForwarder(WidgetPod);
        impl Widget for SizeForwarder {
            fn measure_size(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.probe_measure(ctx, c)
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.measure(ctx, c)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, r: Rect) {
                self.0.arrange(ctx, r);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                v.visit(&self.0);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                v.visit(&mut self.0);
            }
        }
        let commits = Rc::new(Cell::new(0));
        let width = Rc::new(Cell::new(0.0));
        let mut child = WidgetPod::new(Leaf(commits.clone(), width.clone()));
        for _ in 0..6 {
            child = WidgetPod::new(
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .with_child(Padding::all(1.0, SizeForwarder(child))),
            );
        }
        let mut runtime = Runtime::new();
        let window = runtime
            .add_window(WindowBuilder::new().root(Preview { child, commits }))
            .unwrap();
        runtime.render(window).unwrap();
        assert!(width.get().is_finite() && width.get() > 0.0);
    }

    struct FixedBox {
        size: Size,
        color: Color,
    }

    impl FixedBox {
        fn new(size: Size, color: Color) -> Self {
            Self { size, color }
        }
    }

    impl Widget for FixedBox {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.size)
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(self.color);
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            ctx.push(SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            ));
        }
    }

    #[test]
    fn rebuild_on_change_rebuilds_child_only_when_key_changes() {
        let key = Rc::new(Cell::new(1usize));
        let builds = Rc::new(RefCell::new(Vec::new()));
        let key_reader = Rc::clone(&key);
        let build_log = Rc::clone(&builds);

        let mut host = RebuildOnChange::key_when(
            move || key_reader.get(),
            move |value| {
                build_log.borrow_mut().push(*value);
                WidgetPod::new(FixedBox::new(
                    Size::new(*value as f32, 10.0),
                    Color::srgba(0.0, 0.0, 0.0, 1.0),
                ))
            },
        );

        assert_eq!(*builds.borrow(), vec![1]);
        assert!(!host.refresh());
        assert_eq!(*builds.borrow(), vec![1]);

        key.set(2);
        assert!(host.refresh());
        assert_eq!(*builds.borrow(), vec![1, 2]);
    }

    #[test]
    fn rebuild_on_change_reports_structural_reason() -> sui_core::Result<()> {
        let key = Rc::new(Cell::new(1usize));
        let key_reader = Rc::clone(&key);
        let (mut runtime, window_id) = build_runtime(RebuildOnChange::key_when(
            move || key_reader.get(),
            |value| {
                WidgetPod::new(FixedBox::new(
                    Size::new(*value as f32 * 20.0, 20.0),
                    Color::BLACK,
                ))
            },
        ));

        runtime.render(window_id)?;
        key.set(2);
        runtime.handle_event(window_id, Event::Window(WindowEvent::RedrawRequested))?;
        let output = runtime.render(window_id)?;

        assert!(output.diagnostics.widget_rebuilds.iter().any(|sample| {
            sample
                .reason
                .contains("caller-supplied structural key changed")
        }));
        Ok(())
    }

    #[test]
    fn rebuild_on_change_observable_rebuilds_without_redraw_polling() -> sui_core::Result<()> {
        let key = Signal::named("structural_mode", 1usize);
        let (mut runtime, window_id) =
            build_runtime(RebuildOnChange::key_from(key.clone(), |value| {
                WidgetPod::new(FixedBox::new(
                    Size::new(*value as f32 * 20.0, 20.0),
                    Color::BLACK,
                ))
            }));

        let output = runtime.render(window_id)?;
        assert_eq!(output.frame.viewport, Size::new(20.0, 20.0));

        assert!(key.set(2));
        let output = runtime.render(window_id)?;
        assert_eq!(output.frame.viewport, Size::new(40.0, 20.0));
        assert!(
            output
                .diagnostics
                .widget_rebuilds
                .iter()
                .any(|sample| { sample.reason.contains("observable structural key changed") })
        );
        Ok(())
    }

    #[test]
    fn rebuild_on_constraints_rebuilds_child_when_breakpoint_changes() {
        let builds = Rc::new(RefCell::new(Vec::new()));
        let build_log = Rc::clone(&builds);
        let mut host = RebuildOnConstraints::new(
            false,
            |constraints| constraints.max.width >= 420.0,
            move |wide| {
                build_log.borrow_mut().push(*wide);
                let width = if *wide { 24.0 } else { 12.0 };
                WidgetPod::new(FixedBox::new(
                    Size::new(width, 10.0),
                    Color::srgba(0.0, 0.0, 0.0, 1.0),
                ))
            },
        );

        assert_eq!(*builds.borrow(), vec![false]);
        let constraints = Constraints::tight(Size::new(520.0, 80.0));
        assert!(host.refresh_for_constraints(constraints));
        assert_eq!(*builds.borrow(), vec![false, true]);

        let constraints = Constraints::tight(Size::new(560.0, 80.0));
        assert!(!host.refresh_for_constraints(constraints));
        assert_eq!(*builds.borrow(), vec![false, true]);
    }

    struct OverflowingBox {
        size: Size,
        color: Color,
    }

    impl OverflowingBox {
        fn new(size: Size, color: Color) -> Self {
            Self { size, color }
        }
    }

    impl Widget for OverflowingBox {
        fn measure(&mut self, _ctx: &mut MeasureCtx, _constraints: Constraints) -> Size {
            self.size
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(self.color);
        }
    }

    struct PaintCounterBox {
        size: Size,
        color: Color,
        counts: Rc<RefCell<Vec<usize>>>,
        index: usize,
    }

    impl PaintCounterBox {
        fn new(size: Size, color: Color, counts: Rc<RefCell<Vec<usize>>>, index: usize) -> Self {
            Self {
                size,
                color,
                counts,
                index,
            }
        }
    }

    impl Widget for PaintCounterBox {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.size)
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.counts.borrow_mut()[self.index] += 1;
            ctx.fill_bounds(self.color);
        }
    }

    /// A widget 80 by 15 that keeps its painted output and counts its paints.
    struct ReusedPaintCounter {
        counts: Rc<RefCell<Vec<usize>>>,
        index: usize,
    }

    impl Widget for ReusedPaintCounter {
        fn supports_output_reuse(&self) -> bool {
            true
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(80.0, 15.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.counts.borrow_mut()[self.index] += 1;
            ctx.fill_bounds(Color::rgba(0.2, 0.2, 0.8, 1.0));
        }
    }

    /// Adds `rows` rows 30 high to `view`. A row holds two counters, as rows
    /// hold more than one widget: row `n` counts at `2n` and `2n + 1`.
    fn with_counted_rows(
        view: VirtualScrollView,
        rows: usize,
        counts: &Rc<RefCell<Vec<usize>>>,
    ) -> VirtualScrollView {
        (0..rows).fold(view, |view, row| {
            let counter = |index| ReusedPaintCounter {
                counts: Rc::clone(counts),
                index,
            };
            view.with_child(Padding::new(
                Insets::ZERO,
                Stack::vertical()
                    .with_child(counter(2 * row))
                    .with_child(counter(2 * row + 1)),
            ))
        })
    }

    struct LayeredScrollPaintBox {
        size: Size,
        color: Color,
        paints: Rc<RefCell<usize>>,
    }

    impl Widget for LayeredScrollPaintBox {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if ctx.phase() == EventPhase::Target
                && matches!(event, Event::Pointer(pointer) if pointer.kind == PointerEventKind::Scroll)
            {
                ctx.request_paint();
            }
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.size)
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            *self.paints.borrow_mut() += 1;
            ctx.fill_bounds(self.color);
        }

        fn layer_options(&self) -> LayerOptions {
            LayerOptions {
                paint_boundary: PaintBoundaryMode::Explicit,
                composition_mode: LayerCompositionMode::Normal,
            }
        }
    }

    struct HitTestBox {
        size: Size,
        presses: Rc<RefCell<Vec<usize>>>,
        index: usize,
    }

    impl HitTestBox {
        fn new(size: Size, presses: Rc<RefCell<Vec<usize>>>, index: usize) -> Self {
            Self {
                size,
                presses,
                index,
            }
        }
    }

    impl Widget for HitTestBox {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if ctx.phase() == EventPhase::Target
                && matches!(
                    event,
                    Event::Pointer(pointer)
                        if pointer.kind == PointerEventKind::Down
                            && ctx.bounds().contains(pointer.position)
                )
            {
                self.presses.borrow_mut()[self.index] += 1;
                ctx.set_handled();
            }
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.size)
        }
    }

    struct ConstraintProbe {
        size: Size,
        seen: Rc<RefCell<Vec<Constraints>>>,
    }

    impl ConstraintProbe {
        fn new(size: Size, seen: Rc<RefCell<Vec<Constraints>>>) -> Self {
            Self { size, seen }
        }
    }

    impl Widget for ConstraintProbe {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.seen.borrow_mut().push(constraints);
            constraints.clamp(self.size)
        }
    }

    struct ExpandingLayerBox {
        collapsed_size: Size,
        expanded_size: Size,
        color: Color,
        counts: Rc<RefCell<Vec<usize>>>,
        index: usize,
        expanded: bool,
    }

    impl ExpandingLayerBox {
        fn new(
            collapsed_size: Size,
            expanded_size: Size,
            color: Color,
            counts: Rc<RefCell<Vec<usize>>>,
            index: usize,
        ) -> Self {
            Self {
                collapsed_size,
                expanded_size,
                color,
                counts,
                index,
                expanded: false,
            }
        }
    }

    impl Widget for ExpandingLayerBox {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if let Event::Pointer(pointer) = event
                && pointer.kind == PointerEventKind::Down
                && ctx.bounds().contains(pointer.position)
                && !self.expanded
            {
                self.expanded = true;
                ctx.request_measure();
                ctx.request_paint();
                ctx.set_handled();
            }
        }

        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(if self.expanded {
                self.expanded_size
            } else {
                self.collapsed_size
            })
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.counts.borrow_mut()[self.index] += 1;
            ctx.fill_bounds(self.color);
        }

        fn layer_options(&self) -> LayerOptions {
            LayerOptions {
                paint_boundary: PaintBoundaryMode::Explicit,
                composition_mode: LayerCompositionMode::Normal,
            }
        }
    }

    struct ScrollViewNoPaint {
        axes: ScrollAxes,
        name: Option<String>,
        offset: Vector,
        content_size: Size,
        child: SingleChild,
    }

    impl ScrollViewNoPaint {
        fn vertical<W>(child: W) -> Self
        where
            W: Widget + 'static,
        {
            Self {
                axes: ScrollAxes::Vertical,
                name: None,
                offset: Vector::ZERO,
                content_size: Size::ZERO,
                child: SingleChild::new(child),
            }
        }

        fn name(mut self, name: impl Into<String>) -> Self {
            self.name = Some(name.into());
            self
        }

        fn clamp_offset(&self, viewport: Size, offset: Vector) -> Vector {
            let max_x = (self.content_size.width - viewport.width).max(0.0);
            let max_y = (self.content_size.height - viewport.height).max(0.0);

            Vector::new(
                if self.axes.allows_horizontal() {
                    offset.x.clamp(0.0, max_x)
                } else {
                    0.0
                },
                if self.axes.allows_vertical() {
                    offset.y.clamp(0.0, max_y)
                } else {
                    0.0
                },
            )
        }
    }

    impl Widget for ScrollViewNoPaint {
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            let viewport = ctx.bounds().size;

            match event {
                Event::Pointer(pointer)
                    if pointer.kind == sui_core::PointerEventKind::Scroll
                        && ctx.phase() != EventPhase::Capture
                        && ctx.bounds().contains(pointer.position) =>
                {
                    let delta = pointer
                        .scroll_delta
                        .map(super::scroll_delta_to_offset)
                        .unwrap_or(pointer.delta);
                    let next =
                        self.clamp_offset(viewport, self.offset + Vector::new(-delta.x, -delta.y));
                    if next != self.offset {
                        self.offset = next;
                        ctx.request_arrange();
                        ctx.request(InvalidationRequest::new(
                            InvalidationTarget::Widget(self.child.child().id()),
                            InvalidationKind::Transform,
                        ));
                        ctx.request_semantics();
                        ctx.set_handled();
                    }
                }
                _ => {}
            }
        }

        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let mut child_constraints = constraints.loosen();
            if self.axes.allows_horizontal() {
                child_constraints.max.width = f32::INFINITY;
            } else if constraints.max.width.is_finite() {
                child_constraints.min.width = constraints.max.width;
                child_constraints.max.width = constraints.max.width;
            }

            if self.axes.allows_vertical() {
                child_constraints.max.height = f32::INFINITY;
            } else if constraints.max.height.is_finite() {
                child_constraints.min.height = constraints.max.height;
                child_constraints.max.height = constraints.max.height;
            }

            let child_size = self.child.measure(ctx, child_constraints);
            self.content_size = child_size;

            let viewport = constraints.clamp(Size::new(
                if constraints.max.width.is_finite() {
                    constraints.max.width
                } else {
                    child_size.width
                },
                if constraints.max.height.is_finite() {
                    constraints.max.height
                } else {
                    child_size.height
                },
            ));
            self.offset = self.clamp_offset(viewport, self.offset);

            viewport
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            self.child.arrange(
                ctx,
                Rect::from_origin_size(
                    Point::new(bounds.x() - self.offset.x, bounds.y() - self.offset.y),
                    self.child.child().measured_size(),
                ),
            );
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.push_clip_rect(ctx.bounds());
            self.child.paint(ctx);
            ctx.pop_clip();
        }

        fn layer_options(&self) -> LayerOptions {
            LayerOptions {
                paint_boundary: PaintBoundaryMode::Explicit,
                composition_mode: LayerCompositionMode::Scroll,
            }
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let mut node =
                SemanticsNode::new(ctx.widget_id(), SemanticsRole::ScrollView, ctx.bounds());
            node.name = self.name.clone();
            node.actions = vec![sui_core::SemanticsAction::Focus];
            node.state.focused = ctx.is_focused();
            ctx.push(node);
            self.child.semantics(ctx);
        }

        fn accepts_focus(&self) -> bool {
            true
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.child.visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.child.visit_children_mut(visitor);
        }
    }

    struct ScrollBarHost {
        spacing: f32,
        content: SingleChild,
        scroll_bar: SingleChild,
    }

    impl ScrollBarHost {
        fn new<W, S>(content: W, scroll_bar: S) -> Self
        where
            W: Widget + 'static,
            S: Widget + 'static,
        {
            Self {
                spacing: 0.0,
                content: SingleChild::new(content),
                scroll_bar: SingleChild::new(scroll_bar),
            }
        }
    }

    impl Widget for ScrollBarHost {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let scroll_bar_size = self.scroll_bar.measure(
                ctx,
                Constraints::new(Size::ZERO, Size::new(f32::INFINITY, constraints.max.height)),
            );
            let content_constraints = Constraints::new(
                Size::new(
                    (constraints.min.width - scroll_bar_size.width - self.spacing).max(0.0),
                    constraints.min.height,
                ),
                Size::new(
                    (constraints.max.width - scroll_bar_size.width - self.spacing).max(0.0),
                    constraints.max.height,
                ),
            );
            let content_size = self.content.measure(ctx, content_constraints);
            constraints.clamp(Size::new(
                content_size.width + scroll_bar_size.width + self.spacing,
                content_size.height.max(scroll_bar_size.height),
            ))
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            let scroll_bar_size = self.scroll_bar.child().measured_size();
            let content_width = (bounds.width() - scroll_bar_size.width - self.spacing).max(0.0);
            self.content.arrange(
                ctx,
                Rect::new(bounds.x(), bounds.y(), content_width, bounds.height()),
            );
            self.scroll_bar.arrange(
                ctx,
                Rect::new(
                    bounds.max_x() - scroll_bar_size.width,
                    bounds.y(),
                    scroll_bar_size.width,
                    bounds.height(),
                ),
            );
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.content.paint(ctx);
            self.scroll_bar.paint(ctx);
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.content.semantics(ctx);
            self.scroll_bar.semantics(ctx);
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.content.visit_children(visitor);
            self.scroll_bar.visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.content.visit_children_mut(visitor);
            self.scroll_bar.visit_children_mut(visitor);
        }
    }

    fn render_root<W>(root: W) -> (RenderOutput, WidgetGraphSnapshot)
    where
        W: Widget + 'static,
    {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Containers").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();
        (output, graph)
    }

    fn layer_descriptor_for(
        output: &RenderOutput,
        owner: WidgetId,
    ) -> Option<SceneLayerDescriptor> {
        let mut descriptor = None;
        output.frame.scene.visit_layers(&mut |layer| {
            if layer.widget_id() == owner {
                descriptor = Some(layer.descriptor.clone());
            }
        });
        descriptor
    }

    fn build_runtime<W>(root: W) -> (Runtime, sui_core::WindowId)
    where
        W: Widget + 'static,
    {
        let runtime = Application::new()
            .window(WindowBuilder::new().title("Containers").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        (runtime, window_id)
    }

    fn touch_pointer(
        kind: PointerEventKind,
        pointer_id: u64,
        position: Point,
        delta: Vector,
    ) -> PointerEvent {
        let mut pointer = PointerEvent::new(kind, position);
        pointer.pointer_id = pointer_id;
        pointer.pointer_kind = PointerKind::Touch;
        pointer.delta = delta;
        pointer.is_primary = true;
        match kind {
            PointerEventKind::Down => {
                pointer.button = Some(PointerButton::Primary);
                pointer.buttons = PointerButtons::new(1);
            }
            PointerEventKind::Move => {
                pointer.buttons = PointerButtons::new(1);
            }
            PointerEventKind::Up => {
                pointer.button = Some(PointerButton::Primary);
            }
            _ => {}
        }
        pointer
    }

    fn drag_vertical_scroll_bar(
        runtime: &mut Runtime,
        window_id: sui_core::WindowId,
        bounds: Rect,
        pointer_id: u64,
        delta_y: f32,
    ) {
        let start = Point::new(bounds.x() + bounds.width() * 0.5, bounds.y() + 8.0);
        let end = Point::new(start.x, start.y + delta_y);
        let mut down = PointerEvent::new(PointerEventKind::Down, start);
        down.pointer_id = pointer_id;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();

        let mut moved = PointerEvent::new(PointerEventKind::Move, end);
        moved.pointer_id = pointer_id;
        moved.delta = Vector::new(0.0, delta_y);
        moved.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(moved))
            .unwrap();
        runtime
            .handle_event(window_id, Event::Window(WindowEvent::RedrawRequested))
            .unwrap();
    }

    fn scroll_view_content_with_height(
        graph: &WidgetGraphSnapshot,
        content_height: f32,
    ) -> &WidgetNodeSnapshot {
        graph
            .nodes
            .iter()
            .find(|node| {
                (node.measured_size.height - content_height).abs() <= 0.5
                    && node
                        .parent
                        .and_then(|parent_id| {
                            graph.nodes.iter().find(|parent| parent.id == parent_id)
                        })
                        .is_some_and(|parent| parent.paint_boundary == PaintBoundaryMode::Explicit)
            })
            .expect("scroll content present")
    }

    fn parent_node<'a>(
        graph: &'a WidgetGraphSnapshot,
        node: &WidgetNodeSnapshot,
    ) -> &'a WidgetNodeSnapshot {
        let parent_id = node.parent.expect("node has parent");
        graph
            .nodes
            .iter()
            .find(|parent| parent.id == parent_id)
            .expect("parent node present")
    }

    fn solid_fill_colors(output: &RenderOutput) -> Vec<Color> {
        let mut colors = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::FillRect {
                    brush: Brush::Solid(color),
                    ..
                }
                | SceneCommand::FillPath {
                    brush: Brush::Solid(color),
                    ..
                } => colors.push(*color),
                _ => {}
            });
        colors
    }

    fn solid_fill_path_bounds(output: &RenderOutput) -> Vec<Rect> {
        let mut bounds = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillPath {
                path,
                brush: Brush::Solid(_),
            } = command
            {
                bounds.push(path.bounds());
            }
        });
        bounds
    }

    fn solid_stroke_colors(output: &RenderOutput) -> Vec<Color> {
        let mut colors = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::StrokeRect {
                    brush: Brush::Solid(color),
                    ..
                }
                | SceneCommand::StrokePath {
                    brush: Brush::Solid(color),
                    ..
                } => colors.push(*color),
                _ => {}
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

    fn handle_ready_events(runtime: &mut Runtime) -> usize {
        let ready = runtime.drain_ready_events();
        let count = ready.len();
        for (ready_window, event) in ready {
            runtime
                .handle_event(ready_window, event)
                .expect("ready event should be handled");
        }
        count
    }

    #[test]
    fn switch_view_only_exposes_selected_child_semantics() {
        let (output, _) = render_root(
            SwitchView::new()
                .selected(1)
                .with_child(crate::Label::new("Brush options"))
                .with_child(crate::Label::new("Pan options")),
        );

        assert!(output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Pan options")
        }));
        assert!(!output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Brush options")
        }));
    }

    #[test]
    fn switch_view_selected_when_updates_active_child() -> sui_core::Result<()> {
        let selected = Rc::new(RefCell::new(0_usize));
        let selected_reader = Rc::clone(&selected);
        let (mut runtime, window_id) = build_runtime(
            SwitchView::new()
                .selected_when(move || *selected_reader.borrow())
                .with_child(
                    SizedBox::new()
                        .size(Size::new(80.0, 24.0))
                        .child(crate::Label::new("Brush options")),
                )
                .with_child(
                    SizedBox::new()
                        .size(Size::new(120.0, 36.0))
                        .child(crate::Label::new("Fill options")),
                ),
        );

        let output = runtime.render(window_id)?;
        assert_eq!(output.frame.viewport, Size::new(80.0, 24.0));
        assert!(output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Brush options")
        }));

        *selected.borrow_mut() = 1;
        runtime.handle_event(
            window_id,
            Event::Window(sui_core::WindowEvent::Resized(Size::new(120.0, 36.0))),
        )?;
        let output = runtime.render(window_id)?;

        assert_eq!(output.frame.viewport, Size::new(120.0, 36.0));
        assert!(output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Fill options")
        }));
        assert!(!output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Brush options")
        }));
        Ok(())
    }

    #[test]
    fn switch_view_observable_selection_relayouts_retained_child() -> sui_core::Result<()> {
        let selected = Signal::named("active_panel", 0_usize);
        let (mut runtime, window_id) = build_runtime(
            SwitchView::new()
                .selected_from(selected.clone())
                .with_child(
                    SizedBox::new()
                        .size(Size::new(80.0, 24.0))
                        .child(crate::Label::new("Brush options")),
                )
                .with_child(
                    SizedBox::new()
                        .size(Size::new(120.0, 36.0))
                        .child(crate::Label::new("Fill options")),
                ),
        );

        let output = runtime.render(window_id)?;
        assert_eq!(output.frame.viewport, Size::new(80.0, 24.0));

        assert!(selected.set(1));
        let output = runtime.render(window_id)?;
        assert_eq!(output.frame.viewport, Size::new(120.0, 36.0));
        assert!(output.semantics.iter().any(|node| {
            node.role == SemanticsRole::Text && node.name.as_deref() == Some("Fill options")
        }));
        assert!(
            output
                .diagnostics
                .reactive_invalidations
                .iter()
                .any(|sample| sample.source_name == "active_panel")
        );
        Ok(())
    }

    #[test]
    fn padding_expands_child_size_and_offsets_bounds() {
        let (output, graph) = render_root(Padding::new(
            Insets {
                left: 8.0,
                top: 6.0,
                right: 4.0,
                bottom: 2.0,
            },
            FixedBox::new(Size::new(40.0, 20.0), Color::rgba(0.2, 0.3, 0.4, 1.0)),
        ));

        assert_eq!(output.frame.viewport, Size::new(52.0, 28.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(8.0, 6.0, 40.0, 20.0));
    }

    #[test]
    fn padding_horizontal_constructor_offsets_x_only() {
        let (output, graph) = render_root(Padding::horizontal(
            9.0,
            FixedBox::new(Size::new(40.0, 20.0), Color::rgba(0.2, 0.3, 0.4, 1.0)),
        ));

        assert_eq!(output.frame.viewport, Size::new(58.0, 20.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(9.0, 0.0, 40.0, 20.0));
    }

    #[test]
    fn padding_can_stretch_child_to_arranged_content_height() {
        let (_output, graph) = render_root(
            SizedBox::new().size(Size::new(100.0, 80.0)).child(
                Padding::new(
                    Insets {
                        left: 8.0,
                        top: 5.0,
                        right: 12.0,
                        bottom: 7.0,
                    },
                    FixedBox::new(Size::new(20.0, 10.0), Color::rgba(0.2, 0.3, 0.4, 1.0)),
                )
                .fill_child_height(true),
            ),
        );

        assert_eq!(graph.nodes[2].bounds, Rect::new(8.0, 5.0, 80.0, 68.0));
    }

    #[test]
    fn padding_fill_flags_turn_off_with_false() {
        let child = || FixedBox::new(Size::new(20.0, 10.0), Color::rgba(0.2, 0.3, 0.4, 1.0));
        let padding = Padding::all(4.0, child())
            .fill_child()
            .fill_child_height(false);
        assert!(padding.fill_child_width);
        assert!(!padding.fill_child_height);

        let padding = Padding::all(4.0, child())
            .fill_child_width(true)
            .fill_child_width(false);
        assert!(!padding.fill_child_width);
    }

    #[test]
    fn align_centers_child_within_available_space() {
        let (output, graph) = render_root(SizedBox::new().size(Size::new(100.0, 60.0)).child(
            Align::center(FixedBox::new(
                Size::new(20.0, 10.0),
                Color::rgba(0.4, 0.3, 0.2, 1.0),
            )),
        ));

        assert_eq!(output.frame.viewport, Size::new(100.0, 60.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(40.0, 25.0, 20.0, 10.0));
    }

    #[test]
    fn sized_box_applies_explicit_dimensions_to_child() {
        let (output, graph) = render_root(SizedBox::new().width(40.0).height(24.0).child(
            FixedBox::new(Size::new(12.0, 8.0), Color::rgba(0.1, 0.7, 0.2, 1.0)),
        ));

        assert_eq!(output.frame.viewport, Size::new(40.0, 24.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(0.0, 0.0, 40.0, 24.0));
    }

    #[test]
    fn trailing_slot_row_places_fixed_trailing_slot() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(200.0, 80.0)).child(
                TrailingSlotRow::new(
                    FixedBox::new(Size::new(120.0, 64.0), Color::rgba(0.1, 0.7, 0.2, 1.0)),
                    FixedBox::new(Size::new(40.0, 40.0), Color::rgba(0.7, 0.2, 0.2, 1.0)),
                )
                .trailing_width(50.0)
                .trailing_height(40.0)
                .gap(8.0),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(200.0, 80.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 142.0, 80.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(150.0, 20.0, 50.0, 40.0));
    }

    #[test]
    fn dock_places_fixed_top_bottom_and_fills_body() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(200.0, 120.0)).child(
                Dock::new(FixedBox::new(
                    Size::new(50.0, 50.0),
                    Color::rgba(0.1, 0.7, 0.2, 1.0),
                ))
                .top(
                    24.0,
                    FixedBox::new(Size::new(200.0, 24.0), Color::rgba(0.2, 0.2, 0.8, 1.0)),
                )
                .bottom(
                    18.0,
                    FixedBox::new(Size::new(200.0, 18.0), Color::rgba(0.8, 0.2, 0.2, 1.0)),
                ),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(200.0, 120.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 200.0, 24.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(0.0, 24.0, 200.0, 78.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(0.0, 102.0, 200.0, 18.0));
    }

    #[test]
    fn measured_bottom_dock_places_natural_bottom_at_bottom_edge() {
        let (output, graph) = render_root(SizedBox::new().size(Size::new(200.0, 120.0)).child(
            MeasuredBottomDock::new(
                FixedBox::new(Size::new(50.0, 50.0), Color::rgba(0.1, 0.7, 0.2, 1.0)),
                FixedBox::new(Size::new(60.0, 26.0), Color::rgba(0.8, 0.2, 0.2, 1.0)),
            ),
        ));

        assert_eq!(output.frame.viewport, Size::new(200.0, 120.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 200.0, 94.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(0.0, 94.0, 200.0, 26.0));
    }

    #[test]
    fn fixed_pane_split_preserves_fixed_first_and_stretches_cross_axis() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(200.0, 80.0)).child(
                FixedPaneSplit::horizontal(
                    FixedBox::new(Size::new(80.0, 12.0), Color::rgba(0.1, 0.7, 0.2, 1.0)),
                    FixedBox::new(Size::new(1.0, 80.0), Color::rgba(0.7, 0.7, 0.7, 1.0)),
                    FixedBox::new(Size::new(120.0, 12.0), Color::rgba(0.7, 0.2, 0.2, 1.0)),
                )
                .fixed_first(64.0)
                .divider_extent(1.0),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(200.0, 80.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 64.0, 80.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(64.0, 0.0, 1.0, 80.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(65.0, 0.0, 135.0, 80.0));
    }

    #[test]
    fn fixed_pane_split_preserves_fixed_second_and_shrinks_to_fit() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(90.0, 40.0)).child(
                FixedPaneSplit::horizontal(
                    FixedBox::new(Size::new(80.0, 12.0), Color::rgba(0.1, 0.7, 0.2, 1.0)),
                    FixedBox::new(Size::new(1.0, 40.0), Color::rgba(0.7, 0.7, 0.7, 1.0)),
                    FixedBox::new(Size::new(120.0, 12.0), Color::rgba(0.7, 0.2, 0.2, 1.0)),
                )
                .fixed_second(120.0)
                .divider_extent(1.0),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(90.0, 40.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 0.0, 40.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(0.0, 0.0, 1.0, 40.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(1.0, 0.0, 89.0, 40.0));
    }

    #[test]
    fn stack_positions_children_with_spacing_and_alignment() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(100.0, 40.0)).child(
                Stack::horizontal()
                    .gap(5.0)
                    .alignment(Alignment::Center)
                    .with_child(FixedBox::new(
                        Size::new(30.0, 10.0),
                        Color::rgba(0.6, 0.2, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(20.0, 20.0),
                        Color::rgba(0.2, 0.2, 0.6, 1.0),
                    )),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(100.0, 40.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 15.0, 30.0, 10.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(35.0, 10.0, 20.0, 20.0));
    }

    #[test]
    fn flex_grows_child_to_fill_available_main_axis_space() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(100.0, 20.0)).child(
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .with_child(FixedBox::new(
                        Size::new(20.0, 10.0),
                        Color::rgba(0.7, 0.2, 0.2, 1.0),
                    ))
                    .with_item(
                        FixedBox::new(Size::new(10.0, 10.0), Color::rgba(0.2, 0.2, 0.7, 1.0)),
                        FlexItem::new().grow(1.0),
                    ),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(100.0, 20.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 20.0, 10.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(20.0, 0.0, 80.0, 10.0));
    }

    #[test]
    fn flex_remeasures_wrapping_label_at_resolved_width() {
        const TEXT: &str =
            "Provider verification status and usage limits are shared across the cluster.";
        let (output, _) = render_root(
            SizedBox::new().width(240.0).child(
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .with_item(crate::Label::new(TEXT), FlexItem::flex(1.0)),
            ),
        );

        let label = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some(TEXT))
            .expect("flex label semantics present");
        assert!((label.bounds.width() - 240.0).abs() < 0.01);

        let mut shaped_width = None;
        let mut line_count = None;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(run) = command
                && let Some(layout) = run.resolve(output.frame.text_layout_registry.as_ref())
                && layout.text() == TEXT
            {
                shaped_width = Some(layout.box_size().width);
                line_count = Some(layout.lines().len());
            }
        });

        assert!(shaped_width.is_some_and(|width| width >= 239.0));
        assert!(line_count.is_some_and(|lines| (2..=4).contains(&lines)));
        assert!(output.frame.viewport.height < 100.0);
    }

    #[test]
    fn flex_sized_by_its_children_gives_a_filling_label_room_for_its_text() {
        const TEXT: &str = "Saved";
        // A column leaves the width of its rows free, so this row is as wide
        // as what it holds: the box, and the label that fills the rest.
        let (output, _) = render_root(
            SizedBox::new().size(Size::new(300.0, 60.0)).child(
                Flex::vertical().align_items(Alignment::Start).with_child(
                    Flex::horizontal()
                        .align_items(Alignment::Start)
                        .with_child(FixedBox::new(
                            Size::new(20.0, 10.0),
                            Color::rgba(0.7, 0.2, 0.2, 1.0),
                        ))
                        .with_item(crate::Label::new(TEXT), FlexItem::flex(1.0)),
                ),
            ),
        );

        let label = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Text && node.name.as_deref() == Some(TEXT))
            .expect("flex label semantics present")
            .bounds;
        assert!((label.x() - 20.0).abs() < 0.01, "{label:?}");
        assert!(
            label.width() > 20.0 && label.max_x() < 150.0,
            "the label is as wide as its text, and the row no wider: {label:?}"
        );
        assert!(label.height() < 40.0, "its text is on one line: {label:?}");
    }

    #[test]
    fn flex_shrinks_long_labels_in_proportion_to_their_text() {
        const SHORT: &str = "Provider verification status is shared.";
        const LONG: &str = "Usage limits, quotas and billing details are shared across \
            every node of the cluster and refreshed whenever a provider reports a change.";
        let label_widths = |width: f32| {
            let (output, _) = render_root(
                SizedBox::new().width(width).child(
                    Flex::horizontal()
                        .align_items(Alignment::Start)
                        .with_child(crate::Label::new(SHORT))
                        .with_child(crate::Label::new(LONG)),
                ),
            );
            [SHORT, LONG].map(|text| {
                output
                    .semantics
                    .iter()
                    .find(|node| {
                        node.role == SemanticsRole::Text && node.name.as_deref() == Some(text)
                    })
                    .expect("flex label semantics present")
                    .bounds
                    .width()
            })
        };

        // With room to spare each label is as wide as its text on one line.
        let natural = label_widths(10_000.0);
        assert!(natural[1] > 2.0 * natural[0], "{natural:?}");

        // In a row too narrow for both, each gives up room in proportion to
        // its width, so both keep the share of the row their text has.
        let shrunk = label_widths(300.0);
        let total = natural[0] + natural[1];
        for (shrunk, natural) in shrunk.into_iter().zip(natural) {
            assert!(
                (shrunk - 300.0 * natural / total).abs() < 0.5,
                "{shrunk} of 300 for a label {natural} of {total} wide"
            );
        }
    }

    #[test]
    fn flex_arranges_children_where_its_measure_put_them() {
        // One box grows from its own width and the other from nothing: they
        // share the 280 that is left over. Sharing it out a second time,
        // from the sizes the first sharing gave, would move both.
        let (_, graph) = render_root(
            SizedBox::new().size(Size::new(300.0, 10.0)).child(
                Flex::horizontal()
                    .with_item(
                        FixedBox::new(Size::new(20.0, 10.0), Color::rgba(0.7, 0.2, 0.2, 1.0)),
                        FlexItem::new().grow(1.0),
                    )
                    .with_item(
                        FixedBox::new(Size::new(20.0, 10.0), Color::rgba(0.2, 0.2, 0.7, 1.0)),
                        FlexItem::flex(1.0),
                    ),
            ),
        );

        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 160.0, 10.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(160.0, 0.0, 140.0, 10.0));
    }

    #[test]
    fn flex_children_stretch_to_the_depth_of_their_line() {
        // The column gives its row all of its width and leaves the height
        // free, so the row is as tall as its tallest box, and the other box
        // stretches to that.
        let (_, graph) = render_root(
            SizedBox::new().size(Size::new(200.0, 100.0)).child(
                Flex::vertical().with_child(
                    Flex::horizontal()
                        .with_child(FixedBox::new(
                            Size::new(20.0, 10.0),
                            Color::rgba(0.7, 0.2, 0.2, 1.0),
                        ))
                        .with_child(FixedBox::new(
                            Size::new(20.0, 30.0),
                            Color::rgba(0.2, 0.2, 0.7, 1.0),
                        )),
                ),
            ),
        );

        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 200.0, 30.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(0.0, 0.0, 20.0, 30.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(20.0, 0.0, 20.0, 30.0));
    }

    /// Where each text in `output` was painted: its text, the top of its
    /// layout, and its first baseline, in window coordinates.
    fn painted_baselines(output: &RenderOutput) -> Vec<(String, f32)> {
        let registry = output.frame.text_layout_registry.as_ref();
        let mut painted = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command
                && let Some(layout) = text.resolve(registry)
                && let Some(first) = layout.lines().first()
            {
                painted.push((layout.text().to_string(), text.origin.y + first.baseline));
            }
        });
        painted
    }

    fn painted_baseline(output: &RenderOutput, text: &str) -> f32 {
        painted_baselines(output)
            .into_iter()
            .find_map(|(painted, baseline)| (painted == text).then_some(baseline))
            .unwrap_or_else(|| panic!("{text:?} is painted: {:?}", painted_baselines(output)))
    }

    fn assert_same_baseline(output: &RenderOutput, first: &str, second: &str) {
        let (first_baseline, second_baseline) = (
            painted_baseline(output, first),
            painted_baseline(output, second),
        );
        assert!(
            (first_baseline - second_baseline).abs() < 0.01,
            "{first:?} sits on {first_baseline} and {second:?} on {second_baseline}"
        );
    }

    fn baseline_row() -> Flex {
        Flex::horizontal().align_items(Alignment::Baseline).gap(8.0)
    }

    #[test]
    fn labels_of_different_sizes_in_a_row_share_a_baseline() {
        let row = |alignment| {
            Flex::horizontal()
                .align_items(alignment)
                .with_child(crate::Label::new("Title").font_size(26.0))
                .with_child(crate::Label::new("caption").font_size(13.0))
        };
        let (output, graph) = render_root(Align::new(Alignment::Start, Alignment::Start, {
            row(Alignment::Baseline)
        }));
        assert_same_baseline(&output, "Title", "caption");
        // The caption sits lower than the title, and keeps its own height.
        let title = graph.nodes[2].bounds;
        let caption = graph.nodes[3].bounds;
        assert!(caption.y() > title.y(), "{title:?} {caption:?}");
        assert!(caption.height() < title.height(), "{title:?} {caption:?}");

        // Aligned by their tops, the two do not share a baseline.
        let (output, _) = render_root(Align::new(
            Alignment::Start,
            Alignment::Start,
            row(Alignment::Start),
        ));
        assert!(
            (painted_baseline(&output, "Title") - painted_baseline(&output, "caption")).abs() > 1.0
        );
    }

    #[test]
    fn a_label_and_a_button_in_a_row_share_a_baseline() {
        let (output, _) = render_root(Align::new(
            Alignment::Start,
            Alignment::Start,
            baseline_row()
                .with_child(crate::Label::new("Name").font_size(22.0))
                .with_child(crate::Button::new("Rename"))
                .with_child(crate::Label::new("note").font_size(11.0)),
        ));
        assert_same_baseline(&output, "Name", "Rename");
        assert_same_baseline(&output, "Name", "note");
    }

    #[test]
    fn a_padded_label_aligns_by_the_baseline_of_its_text() {
        let (output, _) = render_root(Align::new(
            Alignment::Start,
            Alignment::Start,
            baseline_row()
                .with_child(crate::Label::new("Heading").font_size(24.0))
                .with_child(Padding::new(
                    Insets {
                        left: 4.0,
                        top: 17.0,
                        right: 4.0,
                        bottom: 2.0,
                    },
                    crate::Label::new("padded").font_size(12.0),
                ))
                .with_child(SemanticRegion::new(
                    "region",
                    SizedBox::new().child(crate::Label::new("wrapped").font_size(15.0)),
                )),
        ));
        assert_same_baseline(&output, "Heading", "padded");
        assert_same_baseline(&output, "Heading", "wrapped");
    }

    #[test]
    fn a_nested_row_aligns_by_the_baseline_of_its_first_item() {
        // The nested row aligns its own items by their tops, so it takes
        // its baseline from its first item.
        let (output, _) = render_root(Align::new(
            Alignment::Start,
            Alignment::Start,
            baseline_row()
                .with_child(crate::Label::new("Outer").font_size(28.0))
                .with_child(
                    Flex::horizontal()
                        .align_items(Alignment::Start)
                        .with_child(crate::Label::new("inner").font_size(12.0))
                        .with_child(crate::Label::new("tall").font_size(40.0)),
                ),
        ));
        assert_same_baseline(&output, "Outer", "inner");

        // A nested row that aligns by baseline takes the baseline its items
        // share.
        let (output, _) = render_root(Align::new(
            Alignment::Start,
            Alignment::Start,
            baseline_row()
                .with_child(crate::Label::new("Outer").font_size(28.0))
                .with_child(
                    baseline_row()
                        .with_child(crate::Label::new("small").font_size(12.0))
                        .with_child(crate::Label::new("large").font_size(40.0)),
                ),
        ));
        assert_same_baseline(&output, "Outer", "small");
        assert_same_baseline(&output, "Outer", "large");
    }

    #[test]
    fn flex_spacer_pushes_following_children_to_remaining_edge() {
        let (_, graph) = render_root(
            SizedBox::new().size(Size::new(100.0, 10.0)).child(
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .with_child(FixedBox::new(
                        Size::new(10.0, 10.0),
                        Color::rgba(0.7, 0.2, 0.2, 1.0),
                    ))
                    .spacer()
                    .with_child(FixedBox::new(
                        Size::new(10.0, 10.0),
                        Color::rgba(0.2, 0.2, 0.7, 1.0),
                    )),
            ),
        );

        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(90.0, 0.0, 10.0, 10.0));
    }

    #[test]
    fn flex_wraps_children_and_applies_cross_gap() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(70.0, 25.0)).child(
                Flex::horizontal()
                    .align_items(Alignment::Start)
                    .align_content(FlexAlignContent::Start)
                    .wrap(FlexWrap::Wrap)
                    .main_gap(5.0)
                    .cross_gap(5.0)
                    .with_child(FixedBox::new(
                        Size::new(30.0, 10.0),
                        Color::rgba(0.7, 0.2, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(30.0, 10.0),
                        Color::rgba(0.2, 0.7, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(30.0, 10.0),
                        Color::rgba(0.2, 0.2, 0.7, 1.0),
                    )),
            ),
        );

        assert_eq!(output.frame.viewport, Size::new(70.0, 25.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 30.0, 10.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(35.0, 0.0, 30.0, 10.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(0.0, 15.0, 30.0, 10.0));
    }

    #[test]
    fn flex_stretches_children_on_cross_axis() {
        let (_, graph) = render_root(
            SizedBox::new().size(Size::new(60.0, 20.0)).child(
                Flex::horizontal()
                    .align_items(Alignment::Stretch)
                    .with_child(FixedBox::new(
                        Size::new(20.0, 8.0),
                        Color::rgba(0.4, 0.3, 0.2, 1.0),
                    )),
            ),
        );

        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 0.0, 20.0, 20.0));
    }

    #[test]
    fn background_paints_before_child_content() {
        let (output, _) = render_root(Background::new(
            Brush::Solid(Color::rgba(0.1, 0.1, 0.1, 1.0)),
            FixedBox::new(Size::new(16.0, 12.0), Color::rgba(0.9, 0.2, 0.1, 1.0)),
        ));

        assert_eq!(output.frame.scene.commands().len(), 2);
        assert_eq!(
            output.frame.scene.commands()[0],
            SceneCommand::FillRect {
                rect: Rect::new(0.0, 0.0, 16.0, 12.0),
                brush: Brush::Solid(Color::rgba(0.1, 0.1, 0.1, 1.0)),
            }
        );
        assert_eq!(
            output.frame.scene.commands()[1],
            SceneCommand::FillRect {
                rect: Rect::new(0.0, 0.0, 16.0, 12.0),
                brush: Brush::Solid(Color::rgba(0.9, 0.2, 0.1, 1.0)),
            }
        );
    }

    #[test]
    fn semantic_region_wraps_child_with_accessible_summary() {
        let description = Rc::new(RefCell::new("4 active tasks".to_string()));
        let description_reader = Rc::clone(&description);
        let (output, graph) = render_root(
            SemanticRegion::new(
                "File task strip",
                FixedBox::new(Size::new(96.0, 28.0), Color::rgba(0.2, 0.4, 0.6, 1.0)),
            )
            .role(SemanticsRole::Text)
            .description_when(move || description_reader.borrow().clone()),
        );

        let region = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Text && node.name.as_deref() == Some("File task strip")
            })
            .expect("semantic region node should exist");
        assert_eq!(region.description.as_deref(), Some("4 active tasks"));
        assert_eq!(graph.nodes[0].bounds, Rect::new(0.0, 0.0, 96.0, 28.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(0.0, 0.0, 96.0, 28.0));
    }

    #[test]
    fn only_rows_with_height_independent_children_reuse_natural_width() {
        struct Responsive;
        impl Widget for Responsive {
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                let width = if c.max.height.is_finite() {
                    25.0
                } else {
                    100.0
                };
                c.clamp(Size::new(width, 20.0))
            }
        }
        let row = Stack::horizontal()
            .with_child(crate::Label::new("Text"))
            .with_child(crate::Button::new("Go"));
        assert!(row.intrinsic_width_is_natural());
        assert!(!row.with_child(Responsive).intrinsic_width_is_natural());
        assert!(
            !Stack::vertical()
                .with_child(crate::Label::new("Text"))
                .intrinsic_width_is_natural()
        );
        assert!(!crate::Label::new("two words").intrinsic_width_is_natural());
    }

    #[test]
    fn stack_vertical_axis_is_available() {
        let (output, graph) = render_root(
            Stack::new(Axis::Vertical)
                .gap(4.0)
                .with_child(FixedBox::new(
                    Size::new(18.0, 10.0),
                    Color::rgba(0.5, 0.5, 0.1, 1.0),
                ))
                .with_child(FixedBox::new(
                    Size::new(12.0, 8.0),
                    Color::rgba(0.1, 0.5, 0.5, 1.0),
                )),
        );

        assert_eq!(output.frame.viewport, Size::new(18.0, 22.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(0.0, 0.0, 18.0, 10.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(0.0, 14.0, 12.0, 8.0));
    }

    #[test]
    fn nested_containers_preserve_global_child_bounds() {
        let (output, graph) = render_root(Padding::all(
            24.0,
            Background::new(
                Brush::Solid(Color::rgba(0.1, 0.1, 0.1, 1.0)),
                Padding::all(
                    18.0,
                    Stack::vertical()
                        .gap(10.0)
                        .with_child(FixedBox::new(
                            Size::new(50.0, 12.0),
                            Color::rgba(0.7, 0.2, 0.2, 1.0),
                        ))
                        .with_child(FixedBox::new(
                            Size::new(30.0, 8.0),
                            Color::rgba(0.2, 0.7, 0.2, 1.0),
                        )),
                ),
            ),
        ));

        assert_eq!(output.frame.viewport, Size::new(134.0, 114.0));
        assert_eq!(graph.nodes[1].bounds, Rect::new(24.0, 24.0, 86.0, 66.0));
        assert_eq!(graph.nodes[2].bounds, Rect::new(24.0, 24.0, 86.0, 66.0));
        assert_eq!(graph.nodes[3].bounds, Rect::new(42.0, 42.0, 50.0, 30.0));
        assert_eq!(graph.nodes[4].bounds, Rect::new(42.0, 42.0, 50.0, 12.0));
        assert_eq!(graph.nodes[5].bounds, Rect::new(42.0, 64.0, 30.0, 8.0));
    }

    #[test]
    fn scroll_view_updates_child_bounds_after_scroll_input() {
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(ScrollView::vertical(FixedBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))),
        );

        let _ = runtime.render(window_id).unwrap();
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        assert_eq!(graph.nodes[1].bounds, Rect::new(0.0, 0.0, 80.0, 40.0));
        let content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.width() == 80.0 - DefaultTheme::default().metrics.scroll_bar_thickness
                    && node.bounds.height() == 120.0
            })
            .expect("scroll content present");
        assert_eq!(
            content.bounds,
            Rect::new(
                0.0,
                -32.0,
                80.0 - DefaultTheme::default().metrics.scroll_bar_thickness,
                120.0
            )
        );

        let semantic_content = output
            .semantics
            .iter()
            .find(|node| node.id == content.id)
            .expect("scroll content semantics present");
        assert_eq!(semantic_content.bounds, content.bounds);

        let scroll_view = parent_node(&graph, content);
        let scroll_scene = output
            .frame
            .scene
            .layer_scene(scroll_view.id)
            .expect("scroll viewport layer present");
        assert!(scroll_scene.commands().iter().any(|command| {
            matches!(
                command,
                SceneCommand::PushClip { rect }
                    if *rect == Rect::new(0.0, 0.0, 80.0 - DefaultTheme::default().metrics.scroll_bar_thickness, 40.0)
            )
        }));
    }

    #[test]
    fn scroll_view_translates_retained_content_without_repainting() {
        let counts = Rc::new(RefCell::new(vec![0usize; 2]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(
                    Stack::vertical()
                        .with_child(PaintCounterBox::new(
                            Size::new(80.0, 60.0),
                            Color::rgba(0.8, 0.2, 0.2, 1.0),
                            Rc::clone(&counts),
                            0,
                        ))
                        .with_child(PaintCounterBox::new(
                            Size::new(80.0, 60.0),
                            Color::rgba(0.2, 0.6, 0.8, 1.0),
                            Rc::clone(&counts),
                            1,
                        )),
                )
                .retain_content_layer(),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1, 1]);
        let graph = runtime.widget_graph(window_id).unwrap();
        let content_id = scroll_view_content_with_height(&graph, 120.0).id;

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();

        assert_eq!(*counts.borrow(), vec![1, 1]);
        assert!(output.frame.layer_updates.iter().any(|update| {
            update.owner == content_id && update.kind == sui_scene::SceneLayerUpdateKind::Transform
        }));
        assert!(!output.frame.layer_updates.iter().any(|update| {
            update.owner == content_id && update.kind == sui_scene::SceneLayerUpdateKind::Content
        }));
    }

    #[test]
    fn scroll_view_keeps_retained_content_far_from_the_origin() {
        // Row heights that f32 cannot represent exactly make absolute
        // positions round differently after each scroll step.
        const ROWS: usize = 200;
        let counts = Rc::new(RefCell::new(vec![0usize; ROWS]));
        let mut stack = Stack::vertical();
        for index in 0..ROWS {
            stack.push(PaintCounterBox::new(
                Size::new(80.0, 21.792),
                Color::rgba(0.8, 0.2, 0.2, 1.0),
                Rc::clone(&counts),
                index,
            ));
        }
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 60.0))
                .child(ScrollView::vertical(stack).retain_content_layer()),
        );

        let _ = runtime.render(window_id).unwrap();
        let initial = counts.borrow().clone();
        for _ in 0..80 {
            let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
            scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -48.0)));
            runtime
                .handle_event(window_id, Event::Pointer(scroll))
                .unwrap();
            let _ = runtime.render(window_id).unwrap();
        }

        assert_eq!(*counts.borrow(), initial);
    }

    #[test]
    fn flat_scrolling_keeps_text_and_semantics_current_across_direction_changes() {
        let first = Signal::new(String::from("before"));
        let mut stack = Stack::vertical();
        stack.push(crate::Label::new("").text_from(first.clone()));
        for i in 1..260 {
            stack.push(crate::Label::new(format!("Row {i}")));
        }
        let (mut runtime, window) = build_runtime(
            SizedBox::new()
                .size(Size::new(200.0, 100.0))
                .child(ScrollView::vertical(stack)),
        );
        let initial = runtime.render(window).unwrap();
        let rows = |out: &RenderOutput| {
            let mut result = Vec::new();
            out.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::DrawShapedText(text) = command {
                    result.push(text.clone());
                }
            });
            result
        };
        let original = rows(&initial);
        assert_eq!(original.len(), 260);
        let mut scroll = |dy| {
            let mut event = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
            event.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, dy)));
            runtime.handle_event(window, Event::Pointer(event)).unwrap();
            runtime.render(window).unwrap()
        };
        let moved = scroll(-48.0);
        let shifted = rows(&moved);
        for (before, after) in original.iter().zip(&shifted) {
            assert_eq!(after.origin, before.origin + Vector::new(0.0, -48.0));
            assert_eq!(after.layout_handle, before.layout_handle);
        }
        assert_eq!(rows(&scroll(48.0)), original);
        first.set("changed".into());
        let changed = scroll(-48.0);
        let painted = rows(&changed);
        assert_ne!(painted[0].layout_handle, original[0].layout_handle);
        assert_eq!(painted[1..], shifted[1..]);
        let changed_name = changed
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("changed"))
            .unwrap();
        assert_eq!(changed_name.bounds.y(), -48.0);
        assert_eq!(rows(&initial), original);
    }

    #[test]
    fn scroll_view_repaints_content_by_default_after_scroll_input() {
        let counts = Rc::new(RefCell::new(vec![0usize; 2]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 60.0))
                .child(ScrollView::vertical(
                    Stack::vertical()
                        .with_child(PaintCounterBox::new(
                            Size::new(80.0, 60.0),
                            Color::rgba(0.8, 0.2, 0.2, 1.0),
                            Rc::clone(&counts),
                            0,
                        ))
                        .with_child(PaintCounterBox::new(
                            Size::new(80.0, 60.0),
                            Color::rgba(0.2, 0.6, 0.8, 1.0),
                            Rc::clone(&counts),
                            1,
                        )),
                )),
        );

        let _ = runtime.render(window_id).unwrap();
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();

        assert_eq!(*counts.borrow(), vec![2, 2]);
        assert!(
            output
                .frame
                .layer_updates
                .iter()
                .any(|update| { update.kind == sui_scene::SceneLayerUpdateKind::Content })
        );
    }

    #[test]
    fn retained_scroll_repaints_ancestor_when_nested_layer_is_dirty() {
        let nested_paints = Rc::new(RefCell::new(0usize));
        let sibling_paints = Rc::new(RefCell::new(vec![0usize]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(
                    Stack::vertical()
                        .with_child(LayeredScrollPaintBox {
                            size: Size::new(80.0, 60.0),
                            color: Color::rgba(0.8, 0.2, 0.2, 1.0),
                            paints: Rc::clone(&nested_paints),
                        })
                        .with_child(PaintCounterBox::new(
                            Size::new(80.0, 60.0),
                            Color::rgba(0.2, 0.6, 0.8, 1.0),
                            Rc::clone(&sibling_paints),
                            0,
                        )),
                )
                .retain_content_layer(),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        let initial_graph = runtime.widget_graph(window_id).unwrap();
        let content = scroll_view_content_with_height(&initial_graph, 120.0);
        let content_id = content.id;
        let nested_id = content.children[0];

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();
        let nested = graph
            .nodes
            .iter()
            .find(|node| node.id == nested_id)
            .expect("nested retained layer remains in the graph");
        let descriptor = layer_descriptor_for(&output, nested_id)
            .expect("nested retained layer remains in the scene");

        assert_eq!(*nested_paints.borrow(), 2);
        assert_eq!(*sibling_paints.borrow(), vec![2]);
        assert_eq!(descriptor.bounds, nested.bounds);
        assert!(output.frame.layer_updates.iter().any(|update| {
            update.owner == content_id && update.kind == sui_scene::SceneLayerUpdateKind::Content
        }));
        assert!(!output.frame.layer_updates.iter().any(|update| {
            update.owner == content_id && update.kind == sui_scene::SceneLayerUpdateKind::Transform
        }));
    }

    #[test]
    fn shared_scroll_origin_keeps_input_ink_and_semantics_aligned() {
        struct Row {
            height: Signal<f32>,
            pressed: Rc<RefCell<Vec<usize>>>,
            index: usize,
        }
        impl Widget for Row {
            fn accepts_focus(&self) -> bool {
                self.index == 0
            }
            fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
                if let Event::Pointer(p) = event
                    && p.kind == PointerEventKind::Down
                    && ctx.phase() == EventPhase::Target
                {
                    assert!(ctx.bounds().contains(p.position));
                    self.pressed.borrow_mut().push(self.index);
                    if self.accepts_focus() {
                        ctx.request_focus();
                    }
                    ctx.set_handled();
                }
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, limits: Constraints) -> Size {
                limits.clamp(Size::new(80.0, ctx.observe(&self.height)))
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                ctx.fill_bounds(Color::WHITE);
                if ctx.is_focused() {
                    ctx.set_ime_composition_rect(ctx.bounds());
                }
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                ctx.push_named(SemanticsRole::Text, &self.index.to_string(), &[]);
            }
        }
        for retained in [false, true] {
            let height = Signal::new(40.0);
            let pressed = Rc::new(RefCell::new(Vec::new()));
            let mut content = Stack::vertical();
            for index in 0..5 {
                content.push(Row {
                    height: height.clone(),
                    pressed: pressed.clone(),
                    index,
                });
            }
            let mut view = ScrollView::vertical(content).local_content_layout(true);
            if retained {
                view = view.retain_content_layer();
            }
            let (mut runtime, window) =
                build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
            let first = runtime.render(window).unwrap();
            let initial = first
                .semantics
                .iter()
                .find(|n| n.name.as_deref() == Some("1"))
                .unwrap();
            let content_id =
                scroll_view_content_with_height(&runtime.widget_graph(window).unwrap(), 200.0).id;
            let point = Point::new(12.0, 8.0);
            runtime
                .handle_event(
                    window,
                    Event::Pointer(PointerEvent::new(PointerEventKind::Down, point)),
                )
                .unwrap();
            assert_eq!(
                runtime.focused_widget(window).unwrap(),
                first
                    .semantics
                    .iter()
                    .find(|n| n.name.as_deref() == Some("0"))
                    .map(|n| n.id)
            );
            assert_eq!(
                runtime
                    .render(window)
                    .unwrap()
                    .ime_composition_rect
                    .unwrap()
                    .y(),
                0.0
            );
            for (dy, offset, row_height, index) in [
                (-40.5, 40.5, 40.0, 1),
                (-40.5, 81.0, 40.0, 2),
                (60.5, 20.5, 40.0, 0),
                (-40.0, 60.5, 32.0, 2),
            ] {
                let mut scroll = PointerEvent::new(PointerEventKind::Scroll, point);
                scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, dy)));
                runtime
                    .handle_event(window, Event::Pointer(scroll))
                    .unwrap();
                if row_height != height.get() {
                    height.set(row_height);
                }
                let output = runtime.render(window).unwrap();
                let graph = runtime.widget_graph(window).unwrap();
                let node = graph
                    .nodes
                    .iter()
                    .find(|node| node.id == initial.id)
                    .unwrap();
                let current = output
                    .semantics
                    .iter()
                    .find(|n| n.id == initial.id)
                    .unwrap();
                assert_eq!(current.bounds.y(), row_height - offset);
                assert_eq!(node.bounds, current.bounds);
                assert_eq!(node.geometry.paint_bounds, current.bounds);
                assert_eq!(output.ime_composition_rect.unwrap().y(), -offset);
                if retained && row_height == 40.0 {
                    assert!(output.frame.layer_updates.iter().any(|update| {
                        update.owner == content_id
                            && update.kind == sui_scene::SceneLayerUpdateKind::Transform
                    }));
                }
                runtime
                    .handle_event(
                        window,
                        Event::Pointer(PointerEvent::new(PointerEventKind::Down, point)),
                    )
                    .unwrap();
                assert_eq!(pressed.borrow().last(), Some(&index));
            }
            assert_eq!(initial.bounds.y(), 40.0);
        }
    }

    #[test]
    fn scroll_view_hit_testing_tracks_retained_content_translation() {
        let presses = Rc::new(RefCell::new(vec![0usize; 2]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(
                    Stack::vertical()
                        .with_child(HitTestBox::new(
                            Size::new(80.0, 40.0),
                            Rc::clone(&presses),
                            0,
                        ))
                        .with_child(HitTestBox::new(
                            Size::new(80.0, 40.0),
                            Rc::clone(&presses),
                            1,
                        )),
                )
                .retain_content_layer(),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -40.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();

        let pointer = PointerEvent::new(PointerEventKind::Down, Point::new(20.0, 20.0));
        runtime
            .handle_event(window_id, Event::Pointer(pointer))
            .unwrap();

        assert_eq!(*presses.borrow(), vec![0, 1]);
    }

    #[test]
    fn scroll_view_uses_scroll_layer_metadata() {
        let (output, _) = render_root(SizedBox::new().size(Size::new(80.0, 40.0)).child(
            ScrollView::vertical(FixedBox::new(
                Size::new(80.0, 120.0),
                Color::rgba(0.2, 0.3, 0.7, 1.0),
            )),
        ));

        let scroll_id = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("scroll view semantics present")
            .id;
        let descriptor =
            layer_descriptor_for(&output, scroll_id).expect("scroll view layer present");

        assert_eq!(descriptor.composition_mode, LayerCompositionMode::Scroll);
    }

    #[test]
    fn scrollbar_gutters_resolve_cross_axis_overflow_and_own_the_corner() {
        let thickness = DefaultTheme::default().metrics.scroll_bar_thickness;
        for content in [Size::new(96.0, 120.0), Size::new(120.0, 96.0)] {
            let state = ScrollState::new();
            let presses = Rc::new(RefCell::new(vec![0]));
            let (mut runtime, window_id) = build_runtime(
                SizedBox::new().size(Size::new(100.0, 100.0)).child(
                    ScrollView::both(HitTestBox::new(content, Rc::clone(&presses), 0))
                        .state(state.clone())
                        .name("Canvas"),
                ),
            );
            let output = runtime.render(window_id).unwrap();
            let viewport = 100.0 - thickness;
            assert_eq!(state.viewport_size(), Size::new(viewport, viewport));
            assert_eq!(
                state.max_offset(),
                Vector::new(content.width - viewport, content.height - viewport)
            );
            let bounds = |name| {
                output
                    .semantics
                    .iter()
                    .find(|node| node.name.as_deref() == Some(name))
                    .unwrap()
                    .bounds
            };
            assert_eq!(
                bounds("Canvas vertical scroll bar"),
                Rect::new(viewport, 0.0, thickness, viewport)
            );
            assert_eq!(
                bounds("Canvas horizontal scroll bar"),
                Rect::new(0.0, viewport, viewport, thickness)
            );
            for (point, expected) in [
                (Point::new(viewport + 1.0, viewport + 1.0), 0),
                (Point::new(10.0, 10.0), 1),
            ] {
                let mut down = PointerEvent::new(PointerEventKind::Down, point);
                down.button = Some(PointerButton::Primary);
                runtime
                    .handle_event(window_id, Event::Pointer(down))
                    .unwrap();
                assert_eq!(
                    presses.borrow()[0],
                    expected,
                    "gutter corner must not activate content"
                );
            }
        }
    }

    #[test]
    fn scrollbar_gutter_reflows_content_and_releases_space_after_shrinking() {
        struct ResponsiveContent {
            short: Signal<bool>,
        }
        impl Widget for ResponsiveContent {
            fn clamps_probe_height(&self) -> bool {
                true
            }

            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                // After shrinking it fits only if we check the full width.
                let short = ctx.observe(&self.short);
                let height = if constraints.max.width < 100.0 {
                    240.0
                } else if short {
                    20.0
                } else {
                    120.0
                };
                constraints.clamp(Size::new(constraints.max.width, height))
            }
        }
        let short = Signal::new(false);
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(100.0, 80.0)).child(
                ScrollView::vertical(ResponsiveContent {
                    short: short.clone(),
                })
                .state(state.clone()),
            ),
        );
        runtime.render(window_id).unwrap();
        assert_eq!(
            state.viewport_size().width,
            100.0 - DefaultTheme::default().metrics.scroll_bar_thickness
        );
        assert_eq!(
            state.content_size().height,
            240.0,
            "content must reflow inside the gutter"
        );
        state.set_offset(Vector::new(0.0, 160.0));
        short.set(true);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(state.viewport_size(), Size::new(100.0, 80.0));
        assert_eq!(state.current_offset(), Vector::ZERO);
        assert!(
            output
                .semantics
                .iter()
                .all(|node| node.role != SemanticsRole::Slider)
        );
    }

    #[test]
    fn hidden_scrollbars_keep_the_full_scroll_viewport() {
        let state = ScrollState::new();
        let (output, _) = render_root(
            SizedBox::new().size(Size::new(100.0, 80.0)).child(
                ScrollView::both(FixedBox::new(Size::new(240.0, 240.0), Color::WHITE))
                    .state(state.clone())
                    .scroll_bars(false),
            ),
        );
        assert_eq!(state.viewport_size(), Size::new(100.0, 80.0));
        assert_eq!(state.max_offset(), Vector::new(140.0, 160.0));
        assert!(
            output
                .semantics
                .iter()
                .all(|node| node.role != SemanticsRole::Slider)
        );
    }

    #[test]
    fn scroll_view_reserves_scroll_bar_space_only_when_content_overflows() {
        let theme = DefaultTheme::default();
        let (overflowing, graph) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .name("Results")
                .theme(theme),
            ),
        );

        let scroll_view = overflowing
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("scroll view semantics present");
        let scroll_bar = overflowing
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some("Results vertical scroll bar")
            })
            .expect("overflowing content should expose a scroll bar");
        assert_eq!(
            scroll_bar.bounds.width(),
            theme.metrics.scroll_bar_thickness
        );
        assert!(!scroll_bar.actions.contains(&SemanticsAction::Focus));
        assert!(scroll_bar.actions.contains(&SemanticsAction::SetValue));
        assert!(scroll_view.bounds.contains(scroll_bar.bounds.origin));
        assert!(scroll_bar.bounds.max_x() <= scroll_view.bounds.max_x());
        assert!(scroll_bar.bounds.max_y() <= scroll_view.bounds.max_y());
        let content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.height() == 120.0
                    && node.bounds.width() == 80.0 - theme.metrics.scroll_bar_thickness
            })
            .expect("scroll content leaves space for the bar");
        assert_eq!(content.bounds.max_x(), scroll_bar.bounds.x());
        assert_eq!(
            content.bounds.width() + scroll_bar.bounds.width(),
            scroll_view.bounds.width()
        );

        let (fitting, _) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(FixedBox::new(
                    Size::new(80.0, 40.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .name("Results"),
            ),
        );
        assert!(
            fitting
                .semantics
                .iter()
                .all(|node| node.role != SemanticsRole::Slider),
            "fitting content should not expose scroll-bar chrome"
        );
    }

    #[test]
    fn embedded_overlay_scroll_bar_drags_the_shared_view_state() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 180.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .name("Results")
                .state(state.clone()),
            ),
        );
        let output = runtime.render(window_id).unwrap();
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Results vertical scroll bar"))
            .expect("embedded scroll bar present");
        let point = Point::new(
            scroll_bar.bounds.x() + scroll_bar.bounds.width() * 0.5,
            scroll_bar.bounds.max_y() - 1.0,
        );
        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 41;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();

        assert!(state.current_offset().y > 0.0);
        let _ = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();
        let content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.size
                    == Size::new(
                        80.0 - DefaultTheme::default().metrics.scroll_bar_thickness,
                        180.0,
                    )
            })
            .expect("scroll content present");
        assert_eq!(content.bounds.y(), -state.current_offset().y);
    }

    #[test]
    fn overlay_scroll_bar_drag_repaints_non_retained_content_immediately() {
        let state = ScrollState::new();
        let counts = Rc::new(RefCell::new(vec![0usize]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(PaintCounterBox::new(
                    Size::new(80.0, 180.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                    Rc::clone(&counts),
                    0,
                ))
                .name("Results")
                .state(state.clone()),
            ),
        );
        let output = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1]);
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Results vertical scroll bar"))
            .expect("embedded scroll bar present");

        drag_vertical_scroll_bar(&mut runtime, window_id, scroll_bar.bounds, 42, 20.0);
        assert!(state.current_offset().y > 0.0);
        let _ = runtime.render(window_id).unwrap();

        assert_eq!(
            *counts.borrow(),
            vec![2],
            "the first frame after a scroll-bar drag must repaint moved flattened content"
        );
    }

    #[test]
    fn overlay_scroll_bar_drag_keeps_retained_content_transform_only() {
        let state = ScrollState::new();
        let counts = Rc::new(RefCell::new(vec![0usize]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(PaintCounterBox::new(
                    Size::new(80.0, 180.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                    Rc::clone(&counts),
                    0,
                ))
                .name("Retained results")
                .state(state.clone())
                .retain_content_layer(),
            ),
        );
        let output = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1]);
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Retained results vertical scroll bar"))
            .expect("embedded scroll bar present");

        drag_vertical_scroll_bar(&mut runtime, window_id, scroll_bar.bounds, 43, 20.0);
        assert!(state.current_offset().y > 0.0);
        let output = runtime.render(window_id).unwrap();

        assert_eq!(
            *counts.borrow(),
            vec![1],
            "retained content should move without rebuilding its paint commands"
        );
        assert!(
            output
                .frame
                .layer_updates
                .iter()
                .any(|update| { update.kind == sui_scene::SceneLayerUpdateKind::Transform })
        );
    }

    #[test]
    fn virtual_overlay_scroll_bar_drag_repaints_visible_content_immediately() {
        let state = ScrollState::new();
        let counts = Rc::new(RefCell::new(vec![0usize; 4]));
        let mut scroll = VirtualScrollView::new()
            .name("Virtual results")
            .state(state.clone());
        for (index, color) in [
            Color::rgba(0.8, 0.2, 0.2, 1.0),
            Color::rgba(0.2, 0.8, 0.2, 1.0),
            Color::rgba(0.2, 0.2, 0.8, 1.0),
            Color::rgba(0.8, 0.8, 0.2, 1.0),
        ]
        .into_iter()
        .enumerate()
        {
            scroll.push(PaintCounterBox::new(
                Size::new(80.0, 30.0),
                color,
                Rc::clone(&counts),
                index,
            ));
        }
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 80.0)).child(scroll));
        let output = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1, 1, 1, 1]);
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Virtual results vertical scroll bar"))
            .expect("embedded scroll bar present");

        drag_vertical_scroll_bar(&mut runtime, window_id, scroll_bar.bounds, 44, 20.0);
        assert!(state.current_offset().y > 0.0);
        let _ = runtime.render(window_id).unwrap();

        assert_eq!(
            *counts.borrow(),
            vec![2, 2, 2, 2],
            "the first frame after a virtual scroll-bar drag must repaint visible rows"
        );
    }

    #[test]
    fn both_axis_scroll_bars_reserve_space_and_share_the_corner() {
        let (output, graph) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::both(OverflowingBox::new(
                    Size::new(160.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .name("Canvas"),
            ),
        );

        let vertical = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Canvas vertical scroll bar"))
            .expect("vertical overlay scroll bar present");
        let horizontal = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Canvas horizontal scroll bar"))
            .expect("horizontal overlay scroll bar present");
        assert!(vertical.bounds.max_y() <= horizontal.bounds.y());
        assert!(horizontal.bounds.max_x() <= vertical.bounds.x());

        let content = graph
            .nodes
            .iter()
            .find(|node| node.bounds.size == Size::new(160.0, 120.0))
            .expect("two-axis content present");
        assert_eq!(content.bounds.origin, Point::ZERO);
    }

    #[test]
    fn virtual_scroll_view_overlays_a_synchronized_vertical_scroll_bar() {
        let state = ScrollState::new();
        let (output, _) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .name("Timeline")
                    .state(state.clone())
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.7, 0.3, 0.2, 1.0),
                    )),
            ),
        );

        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Timeline vertical scroll bar"))
            .expect("virtual scroll bar present");
        assert_eq!(
            scroll_bar.value,
            Some(SemanticsValue::Range {
                value: 0.0,
                min: 0.0,
                max: 40.0,
            })
        );
        assert_eq!(state.max_offset(), Vector::new(0.0, 40.0));
    }

    #[test]
    fn scroll_view_auto_overflow_uses_finite_width_and_natural_height() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (output, _) = render_root(
            SizedBox::new().size(Size::new(120.0, 60.0)).child(
                ScrollView::both(ConstraintProbe::new(
                    Size::new(90.0, 180.0),
                    Rc::clone(&seen),
                ))
                .overflow_x(Overflow::Auto)
                .overflow_y(Overflow::Auto),
            ),
        );

        let constraints = seen
            .borrow()
            .last()
            .copied()
            .expect("probe should be measured");
        assert_eq!(
            constraints.max.width,
            120.0 - DefaultTheme::default().metrics.scroll_bar_thickness
        );
        assert!(constraints.max.height.is_infinite());
        assert_eq!(output.frame.viewport, Size::new(120.0, 60.0));
    }

    #[test]
    fn scroll_view_content_extent_can_require_at_least_the_viewport() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (_, _) = render_root(
            SizedBox::new().size(Size::new(120.0, 60.0)).child(
                ScrollView::both(ConstraintProbe::new(
                    Size::new(40.0, 20.0),
                    Rc::clone(&seen),
                ))
                .content_width(ContentExtent::AtLeastViewport)
                .content_height(ContentExtent::AtLeast(100.0)),
            ),
        );

        let constraints = seen
            .borrow()
            .last()
            .copied()
            .expect("probe should be measured");
        assert_eq!(
            constraints.min,
            Size::new(
                120.0 - DefaultTheme::default().metrics.scroll_bar_thickness,
                100.0
            )
        );
        assert!(constraints.max.width.is_infinite());
        assert!(constraints.max.height.is_infinite());
    }

    #[test]
    fn content_extent_normalizes_non_finite_explicit_values() {
        assert_eq!(
            ContentExtent::AtLeast(f32::NAN).resolve(80.0, 20.0),
            (0.0, f32::INFINITY)
        );
        assert_eq!(ContentExtent::MinContent.resolve(80.0, 24.0), (24.0, 24.0));
    }

    #[test]
    fn vertical_scroll_view_clamps_cross_axis_after_split_arrange() {
        let (_, graph) = render_root(
            SizedBox::new().size(Size::new(240.0, 80.0)).child(
                SplitView::horizontal(
                    FixedBox::new(Size::new(40.0, 80.0), Color::rgba(0.1, 0.2, 0.3, 1.0)),
                    ScrollView::vertical(Padding::all(
                        8.0,
                        Stack::vertical()
                            .alignment(Alignment::Stretch)
                            .with_child(FixedBox::new(
                                Size::new(400.0, 32.0),
                                Color::rgba(0.4, 0.5, 0.6, 1.0),
                            )),
                    )),
                )
                .ratio(0.5)
                .min_first(40.0)
                .min_second(40.0)
                .divider_thickness(8.0),
            ),
        );

        let content = graph
            .nodes
            .iter()
            .find(|node| {
                (node.bounds.x() - 132.0).abs() < 0.001
                    && (node.bounds.y() - 8.0).abs() < 0.001
                    && (node.bounds.height() - 32.0).abs() < 0.001
            })
            .expect("scroll content child should be arranged inside the narrow pane");
        assert_eq!(content.bounds.width(), 100.0);
    }

    #[test]
    fn scroll_view_visible_overflow_does_not_scroll_or_use_scroll_layer() {
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .overflow(Overflow::Visible),
            ),
        );

        let output = runtime.render(window_id).unwrap();
        let scroll_id = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("scroll view semantics present")
            .id;
        let descriptor =
            layer_descriptor_for(&output, scroll_id).expect("scroll view layer present");
        assert_eq!(descriptor.composition_mode, LayerCompositionMode::Normal);

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();
        let content = graph
            .nodes
            .iter()
            .find(|node| node.bounds.width() == 80.0 && node.bounds.height() == 120.0)
            .expect("visible overflow content present");
        assert_eq!(content.bounds, Rect::new(0.0, 0.0, 80.0, 120.0));
    }

    #[test]
    fn virtual_scroll_view_uses_scroll_layer_metadata() {
        let (output, _) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.7, 0.3, 0.2, 1.0),
                    )),
            ),
        );

        let scroll_id = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("virtual scroll view semantics present")
            .id;
        let descriptor =
            layer_descriptor_for(&output, scroll_id).expect("virtual scroll view layer present");

        assert_eq!(descriptor.composition_mode, LayerCompositionMode::Scroll);
    }

    #[test]
    fn virtual_scroll_state_scroll_to_item_aligns_item_at_viewport_top() {
        let state = ScrollState::new();
        assert!(state.scroll_to_item(2));

        let (output, _) = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .state(state.clone())
                    .with_child(SemanticRegion::new(
                        "Item 0",
                        FixedBox::new(Size::new(80.0, 20.0), Color::rgba(0.8, 0.2, 0.2, 1.0)),
                    ))
                    .with_child(SemanticRegion::new(
                        "Item 1",
                        FixedBox::new(Size::new(80.0, 20.0), Color::rgba(0.2, 0.8, 0.2, 1.0)),
                    ))
                    .with_child(SemanticRegion::new(
                        "Item 2",
                        FixedBox::new(Size::new(80.0, 40.0), Color::rgba(0.2, 0.2, 0.8, 1.0)),
                    )),
            ),
        );

        let viewport = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("virtual scroll view semantics present");
        let target = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Item 2"))
            .expect("target item semantics present");

        assert_eq!(state.current_offset(), Vector::new(0.0, 40.0));
        assert_eq!(target.bounds.y(), viewport.bounds.y());
    }

    #[test]
    fn virtual_scroll_state_reports_items_at_content_offsets() {
        let state = ScrollState::new();
        assert_eq!(state.first_visible_item(), None);
        assert!(state.scroll_to_item(1));

        let _ = render_root(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .state(state.clone())
                    .gap(4.0)
                    .with_child(FixedBox::new(
                        Size::new(80.0, 20.0),
                        Color::rgba(0.8, 0.2, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.8, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.2, 0.2, 0.8, 1.0),
                    )),
            ),
        );

        assert_eq!(state.virtual_item_offset(1), Some(24.0));
        assert_eq!(state.virtual_item_offset(2), Some(58.0));
        assert_eq!(state.virtual_item_offset(3), None);
        assert_eq!(state.first_visible_item(), Some(1));
        assert_eq!(state.virtual_item_at(0.0), Some(0));
        assert_eq!(state.virtual_item_at(23.9), Some(0));
        assert_eq!(state.virtual_item_at(24.0), Some(1));
        assert_eq!(state.virtual_item_at(-10.0), Some(0));
        assert_eq!(state.virtual_item_at(500.0), Some(2));
    }

    /// A row whose height tests can change behind the widget's back, counting
    /// how often it is measured.
    struct CountedRow {
        index: usize,
        heights: Rc<RefCell<Vec<f32>>>,
        measures: Rc<RefCell<Vec<usize>>>,
    }

    impl Widget for CountedRow {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.measures.borrow_mut()[self.index] += 1;
            constraints.clamp(Size::new(80.0, self.heights.borrow()[self.index]))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::rgba(0.2, 0.4, 0.8, 1.0));
        }
    }

    /// Rows named "Row 0" and up in a view 80 by 40 that takes 20, or the
    /// estimate it is given, as the height of a row it has not measured.
    struct EstimatedRows {
        heights: Rc<RefCell<Vec<f32>>>,
        measures: Rc<RefCell<Vec<usize>>>,
        state: ScrollState,
        estimate: f32,
    }

    impl EstimatedRows {
        fn new(count: usize, height: f32) -> Self {
            Self {
                heights: Rc::new(RefCell::new(vec![height; count])),
                measures: Rc::new(RefCell::new(vec![0; count])),
                state: ScrollState::new(),
                estimate: 20.0,
            }
        }

        /// Rows that take `estimate` as the height of a row not measured.
        fn with_estimate(mut self, estimate: f32) -> Self {
            self.estimate = estimate;
            self
        }

        fn view(&self) -> VirtualScrollView {
            let estimate = self.estimate;
            (0..self.heights.borrow().len()).fold(
                VirtualScrollView::new()
                    .name("Rows")
                    .state(self.state.clone())
                    .estimated_item_heights(move |_, measured| measured.unwrap_or(estimate)),
                |view, index| {
                    view.with_child(SemanticRegion::new(
                        format!("Row {index}"),
                        CountedRow {
                            index,
                            heights: Rc::clone(&self.heights),
                            measures: Rc::clone(&self.measures),
                        },
                    ))
                },
            )
        }

        fn root(&self) -> SizedBox {
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(self.view())
        }

        fn measured(&self) -> Vec<usize> {
            self.measures.borrow().clone()
        }
    }

    fn row_bounds(output: &RenderOutput, index: usize) -> Option<Rect> {
        let name = format!("Row {index}");
        output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some(name.as_str()))
            .map(|node| node.bounds)
    }

    fn rows_viewport(output: &RenderOutput) -> Rect {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::ScrollView)
            .expect("the scroll view has a semantics node")
            .bounds
    }

    fn wheel_rows(runtime: &mut Runtime, window_id: sui_core::WindowId, delta_y: f32) {
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, delta_y)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
    }

    #[test]
    fn virtual_scroll_ranges_include_touching_edges_and_collapsed_rows() {
        let heights = [0.0, 4.25, 0.0, 0.0, 5.75, 10.0, 0.0, 20.0, 0.0];
        for gap in [0.0, 2.0] {
            let mut view = EstimatedRows::new(heights.len(), 20.0).view().gap(gap);
            view.item_heights = heights.to_vec();
            view.place_estimated_items(0);
            for overscan in [0.0, 0.25, 0.75] {
                view = view.overscan_fraction(overscan);
                for height in [0.0, 4.0, 20.0, f32::INFINITY] {
                    let buffer = view.overscan(height);
                    for step in 0..256 {
                        let y = step as f32 / 4.0;
                        let top = (y - buffer).max(0.0);
                        let bottom = y + height + buffer;
                        let expected =
                            view.item_offsets
                                .iter()
                                .enumerate()
                                .filter_map(|(i, &offset)| {
                                    (offset + heights[i] >= top && offset <= bottom).then_some(i)
                                });
                        assert!(
                            view.visible_range_for_offset(height, y).eq(expected),
                            "gap={gap} overscan={overscan} height={height} y={y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn virtual_scroll_height_corrections_leave_published_offsets_intact_until_commit() {
        let mut view = EstimatedRows::new(4, 20.0).view().gap(2.0);
        let state = view.state.clone();
        assert_eq!(state.virtual_item_at(0.0), None);
        view.item_heights = vec![20.0; 4];
        view.place_estimated_items(0);
        state.sync_virtual_item_offsets(&view.item_offsets);
        assert_eq!(state.virtual_item_offset(3), Some(66.0));
        view.item_heights[1] = 30.0;
        view.place_estimated_items(1);
        assert_eq!(view.item_offsets.as_slice(), &[0.0, 22.0, 54.0, 76.0]);
        assert_eq!(view.content_height, 96.0);
        assert_eq!(state.virtual_item_offset(3), Some(66.0));
        assert_eq!(state.virtual_item_at(66.0), Some(3));
        state.sync_virtual_item_offsets(&view.item_offsets);
        assert_eq!(state.virtual_item_at(66.0), Some(2));
        assert_eq!(state.virtual_item_offset(3), Some(76.0));
    }

    #[test]
    fn virtual_scroll_visits_pending_and_active_rows_once_in_order() {
        #[derive(Default)]
        struct Ids(Vec<WidgetId>);
        impl WidgetPodVisitor for Ids {
            fn visit(&mut self, child: &WidgetPod) {
                self.0.push(child.id());
            }
        }
        impl WidgetPodMutVisitor for Ids {
            fn visit(&mut self, child: &mut WidgetPod) {
                self.0.push(child.id());
            }
        }
        let mut view = EstimatedRows::new(128, 20.0).view().overscan_fraction(0.5);
        view.item_heights = vec![20.0; 128];
        view.place_estimated_items(0);
        view.state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, view.content_height),
        );
        view.visible_range = 40..48;
        // Pending jumps before, within and after the active range.
        for (item, pending) in [
            (1, 0..5),
            (40, 38..44),
            (43, 41..47),
            (48, 46..52),
            (120, 118..124),
            (200, 0..0),
        ] {
            view.state.scroll_to_item(item);
            let expected = view
                .children
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, _)| (40..48).contains(i) || pending.contains(i))
                .map(|(_, child)| child.id())
                .collect::<Vec<_>>();
            let mut ids = Ids::default();
            view.visit_children(&mut ids);
            assert_eq!(ids.0, expected);
            ids.0.clear();
            view.visit_children_mut(&mut ids);
            assert_eq!(ids.0, expected);
        }
    }

    #[test]
    fn virtual_scroll_view_uses_the_same_overscan_for_rows_and_measurement() {
        let rows = EstimatedRows::new(20, 20.0);
        let root = SizedBox::new()
            .size(Size::new(80.0, 40.0))
            .child(rows.view().overscan_fraction(0.25));
        let (mut runtime, id) = build_runtime(root);
        let first = runtime.render(id).unwrap();
        assert!(row_bounds(&first, 2).is_some());
        assert!(row_bounds(&first, 3).is_none());
        assert_eq!(
            rows.state.inner.borrow().measure_free_offsets,
            Some((f32::NEG_INFINITY, 10.0))
        );

        // At offset 45 the ten-pixel buffer reaches from 35 through 95.
        wheel_rows(&mut runtime, id, -45.0);
        let scrolled = runtime.render(id).unwrap();
        for index in 0..20 {
            assert_eq!(
                row_bounds(&scrolled, index).is_some(),
                (1..=4).contains(&index)
            );
        }
        assert_eq!(
            rows.state.inner.borrow().measure_free_offsets,
            Some((30.0, 50.0))
        );
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_only_children_near_the_viewport() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let output = runtime.render(window_id).unwrap();

        // The viewport and three quarters of it below reach 70 pixels down.
        // At 20 a row that takes in the first four, and at their real 30 it
        // takes in three.
        let mut expected = vec![0; 20];
        expected[..4].fill(1);
        assert_eq!(rows.measured(), expected);
        assert_eq!(row_bounds(&output, 0).unwrap().height(), 30.0);
        assert_eq!(row_bounds(&output, 2).unwrap().y(), 60.0);
        assert!(row_bounds(&output, 3).is_none());
        // Four measured rows and sixteen estimated ones.
        assert_eq!(rows.state.content_size().height, 4.0 * 30.0 + 16.0 * 20.0);
        assert_eq!(rows.state.virtual_item_offset(4), Some(120.0));
        assert_eq!(rows.state.virtual_item_offset(5), Some(140.0));

        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        assert_eq!(rows.measured(), expected);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_only_the_child_that_changed() {
        struct SignalRow(Signal<f32>);
        impl Widget for SignalRow {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                constraints.clamp(Size::new(80.0, ctx.observe(&self.0)))
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let second = Signal::new(30.0);
        let view = (0..20).fold(
            VirtualScrollView::new()
                .state(rows.state.clone())
                .estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
            |view, index| {
                if index == 1 {
                    view.with_child(SignalRow(second.clone()))
                } else {
                    view.with_child(CountedRow {
                        index,
                        heights: Rc::clone(&rows.heights),
                        measures: Rc::clone(&rows.measures),
                    })
                }
            },
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();
        let before = rows.measured();

        second.set(40.0);
        let _ = runtime.render(window_id).unwrap();

        // The view lays its children out again around the taller row, and
        // the rows that did not change keep what they measured.
        assert_eq!(rows.state.virtual_item_offset(2), Some(70.0));
        assert_eq!(rows.measured()[..4], before[..4]);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn virtual_scroll_view_takes_a_height_estimate_that_is_not_a_number_or_finite_as_zero() {
        let rows = EstimatedRows::new(40, 30.0);
        let view = (0..40).fold(
            VirtualScrollView::new()
                .state(rows.state.clone())
                .estimated_item_heights(|index, measured| {
                    if index % 2 == 0 {
                        f32::NAN
                    } else if index == 39 {
                        f32::INFINITY
                    } else {
                        measured.unwrap_or(if index < 30 { 25.0 } else { -5.0 })
                    }
                }),
            |view, index| {
                view.with_child(CountedRow {
                    index,
                    heights: Rc::clone(&rows.heights),
                    measures: Rc::clone(&rows.measures),
                })
            },
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();

        // Rows 0 to 5 are near the viewport: measured, 30 each. Past them an
        // even row's NaN counts as 0, odd rows up to 29 take 25, odd rows
        // from 31 a negative height that counts as 0, and row 39 infinity,
        // which counts as 0.
        let measured = rows.measured();
        assert!(
            measured[..6].iter().all(|count| *count == 1),
            "{measured:?}"
        );
        assert!(
            measured[6..].iter().all(|count| *count == 0),
            "{measured:?}"
        );
        assert_eq!(rows.state.virtual_item_offset(7), Some(180.0));
        assert_eq!(rows.state.virtual_item_offset(8), Some(205.0));
        assert_eq!(rows.state.virtual_item_offset(9), Some(205.0));
        assert_eq!(rows.state.virtual_item_offset(31), Some(480.0));
        assert_eq!(rows.state.virtual_item_offset(33), Some(480.0));
        assert_eq!(rows.state.virtual_item_offset(39), Some(480.0));
        assert_eq!(rows.state.content_size().height, 480.0);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn virtual_scroll_view_without_estimates_measures_every_child() {
        let rows = EstimatedRows::new(20, 30.0);
        let view = (0..20).fold(
            VirtualScrollView::new().state(rows.state.clone()),
            |view, index| {
                view.with_child(CountedRow {
                    index,
                    heights: Rc::clone(&rows.heights),
                    measures: Rc::clone(&rows.measures),
                })
            },
        );
        let _ = render_root(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));

        assert!(rows.measured().iter().all(|count| *count >= 1));
        assert_eq!(rows.state.content_size().height, 20.0 * 30.0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_children_as_scrolling_brings_them_in() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.measured()[4], 0);

        wheel_rows(&mut runtime, window_id, -60.0);
        let output = runtime.render(window_id).unwrap();

        // Row 4 came into range in the frame of the scroll, at its real height.
        assert_eq!(rows.state.current_offset(), Vector::new(0.0, 60.0));
        assert_eq!(rows.measured()[4], 1);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        let row = row_bounds(&output, 4).expect("row 4 is laid out");
        assert_eq!(row.y(), 4.0 * 30.0 - 60.0);
        assert_eq!(row.height(), 30.0);
        assert_eq!(rows.measured()[10], 0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_holds_its_place_when_heights_above_are_corrected() {
        let rows = EstimatedRows::new(20, 30.0);
        assert!(rows.state.scroll_to_item(10));
        let (mut runtime, window_id) = build_runtime(rows.root());
        let output = runtime.render(window_id).unwrap();
        let viewport = rows_viewport(&output);
        assert_eq!(row_bounds(&output, 10).unwrap().y(), viewport.y());
        assert_eq!(rows.measured()[7], 0, "row 7 is still an estimate");

        // Scrolling up brings row 7 into range, 10 pixels taller than its
        // estimate. Row 10 moves by the scroll alone.
        wheel_rows(&mut runtime, window_id, 35.0);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(rows.measured()[7], 1);
        assert_eq!(row_bounds(&output, 10).unwrap().y(), viewport.y() + 35.0);
        assert_eq!(
            rows.state.virtual_item_offset(10).unwrap() - rows.state.current_offset().y,
            35.0
        );
    }

    #[test]
    fn virtual_scroll_state_scroll_to_item_reaches_an_item_below_estimated_heights() {
        let rows = EstimatedRows::new(20, 30.0);
        assert!(rows.state.scroll_to_item(15));
        let (output, _) = render_root(rows.root());

        let viewport = rows_viewport(&output);
        let target = row_bounds(&output, 15).expect("the target is laid out");
        assert_eq!(target.y(), viewport.y());
        assert_eq!(target.height(), 30.0);
        assert_eq!(
            rows.state.virtual_item_offset(15),
            Some(rows.state.current_offset().y)
        );
        assert!(
            rows.measured()[..12].iter().all(|count| *count == 0),
            "rows far above the target stay estimates: {:?}",
            rows.measured()
        );
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_a_returning_child_from_scratch() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.measured()[0], 1);

        wheel_rows(&mut runtime, window_id, -200.0);
        let output = runtime.render(window_id).unwrap();
        assert!(row_bounds(&output, 0).is_none(), "row 0 left the range");
        // The row changes while the view leaves it out, and tells nobody.
        rows.heights.borrow_mut()[0] = 50.0;

        wheel_rows(&mut runtime, window_id, 400.0);
        let output = runtime.render(window_id).unwrap();
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        assert_eq!(rows.state.current_offset(), Vector::ZERO);
        assert_eq!(rows.measured()[0], 2);
        assert_eq!(row_bounds(&output, 0).unwrap().height(), 50.0);
        assert_eq!(row_bounds(&output, 1).unwrap().y(), 50.0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_a_child_an_unrelated_pass_brings_back() {
        struct SignalRow(Signal<f32>);
        impl Widget for SignalRow {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                constraints.clamp(Size::new(80.0, ctx.observe(&self.0)))
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let third = Signal::new(30.0);
        let view = (0..20).fold(
            VirtualScrollView::new()
                .state(rows.state.clone())
                .estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
            |view, index| {
                if index == 2 {
                    view.with_child(SignalRow(third.clone()))
                } else {
                    view.with_child(SemanticRegion::new(
                        format!("Row {index}"),
                        CountedRow {
                            index,
                            heights: Rc::clone(&rows.heights),
                            measures: Rc::clone(&rows.measures),
                        },
                    ))
                }
            },
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();
        wheel_rows(&mut runtime, window_id, -100.0);
        let output = runtime.render(window_id).unwrap();
        assert!(row_bounds(&output, 1).is_none(), "row 1 left the range");
        assert_eq!(rows.measured()[1], 1);
        // Row 1 changes while the view leaves it out, and tells nobody.
        rows.heights.borrow_mut()[1] = 50.0;

        // The third row collapses. That pass is for the third row alone, and
        // it brings row 1 back into range.
        third.set(0.0);
        let _ = runtime.render(window_id).unwrap();
        // The view measures row 1 from scratch on the next frame, and then
        // asks for nothing more.
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        let output = runtime.render(window_id).unwrap();

        assert_eq!(rows.measured()[1], 2);
        assert_eq!(row_bounds(&output, 1).unwrap().height(), 50.0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_the_children_an_offset_set_by_code_reaches() {
        /// Moves a scroll state when pressed and asks only for an arrange.
        struct MoveOnPress {
            state: ScrollState,
            child: SingleChild,
        }
        impl Widget for MoveOnPress {
            fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
                if matches!(event, Event::Pointer(pointer) if pointer.kind == PointerEventKind::Down)
                    && self.state.set_offset(Vector::new(0.0, 200.0))
                {
                    ctx.request(InvalidationRequest::new(
                        InvalidationTarget::Window(ctx.window_id()),
                        InvalidationKind::Arrange,
                    ));
                }
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.child.measure(ctx, constraints)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.child.arrange(ctx, bounds);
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

        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(MoveOnPress {
            state: rows.state.clone(),
            child: SingleChild::new(rows.root()),
        });
        let _ = runtime.render(window_id).unwrap();
        // Four measured rows of 30, then estimates of 20: row 8 starts at 200.
        assert_eq!(rows.state.virtual_item_offset(8), Some(200.0));

        let mut down = PointerEvent::new(PointerEventKind::Down, Point::new(20.0, 20.0));
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        // The arrange finds rows the view has not measured, and a pass on
        // the next frame measures them.
        let _ = runtime.render(window_id).unwrap();
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        let output = runtime.render(window_id).unwrap();

        let viewport = rows_viewport(&output);
        let row = row_bounds(&output, 8).expect("row 8 is laid out");
        assert_eq!(row.y(), viewport.y());
        assert_eq!(row.height(), 30.0);
        assert_eq!(rows.measured()[8], 1);
    }

    /// Runs frames until the window asks for nothing more, and returns how
    /// many it took. A window that never goes idle takes all 40.
    fn frames_until_idle(runtime: &mut Runtime, window_id: sui_core::WindowId) -> usize {
        let mut time = 1.0;
        for frame in 0..40 {
            time += 1.0 / 60.0;
            runtime.tick(time);
            let handled = handle_ready_events(runtime);
            let rendered = runtime.needs_render(window_id).unwrap();
            if rendered {
                let _ = runtime.render(window_id).unwrap();
            }
            if handled == 0
                && !rendered
                && !runtime.has_pending_animation_frames(window_id).unwrap()
            {
                return frame;
            }
        }
        40
    }

    #[test]
    fn virtual_scroll_view_with_estimates_goes_idle_as_a_flex_item() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                Flex::vertical()
                    .align_items(Alignment::Stretch)
                    .with_item(rows.view(), FlexItem::fill()),
            ),
        );
        let output = runtime.render(window_id).unwrap();
        assert_eq!(rows_viewport(&output).height(), 40.0);
        // The flex asks the view for its size before it measures it. That
        // costs no child a measure: the rows near the viewport are measured
        // once, the others not at all.
        let mut expected = vec![0; 20];
        expected[..4].fill(1);
        assert_eq!(rows.measured(), expected);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);

        wheel_rows(&mut runtime, window_id, -60.0);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(row_bounds(&output, 4).unwrap().height(), 30.0);
        assert!(
            frames_until_idle(&mut runtime, window_id) < 5,
            "the view keeps asking for frames"
        );
        assert_eq!(rows.measured()[10], 0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_in_a_column_as_tall_as_its_content_settles() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(ScrollView::vertical(
                    Flex::vertical()
                        .align_items(Alignment::Stretch)
                        .with_child(rows.view().scroll_bars(false))
                        .with_child(SemanticRegion::new(
                            "After",
                            FixedBox::new(Size::new(80.0, 10.0), Color::WHITE),
                        )),
                )),
        );
        let _ = runtime.render(window_id).unwrap();
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        let output = runtime.render(window_id).unwrap();

        // Nothing limits the column, so the view is as tall as its content:
        // every row, measured, and the next child below the last.
        assert!(rows.measured().iter().all(|count| *count >= 1));
        let after = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("After"))
            .expect("the child after the view is laid out")
            .bounds;
        let last = row_bounds(&output, 19).expect("the last row is laid out");
        assert_eq!(last.max_y(), 600.0 + rows_viewport(&output).y());
        assert_eq!(after.y(), last.max_y());
    }

    /// Asks its child for its size under the constraints it was given,
    /// then measures it under the same ones, and keeps both answers.
    struct QueryThenMeasure {
        child: SingleChild,
        constraints: Constraints,
        answers: Rc<RefCell<Vec<(Size, Size)>>>,
    }

    impl Widget for QueryThenMeasure {
        fn measure(&mut self, ctx: &mut MeasureCtx, _: Constraints) -> Size {
            let queried = self.child.child_mut().probe_measure(ctx, self.constraints);
            let measured = self.child.measure(ctx, self.constraints);
            self.answers.borrow_mut().push((queried, measured));
            Size::new(80.0, 40.0)
        }
        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            let size = self.child.child().measured_size();
            self.child.arrange(
                ctx,
                Rect::from_origin_size(
                    bounds.origin,
                    Size::new(size.width.min(80.0), size.height.min(40.0)),
                ),
            );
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

    #[test]
    fn virtual_scroll_view_with_estimates_answers_a_size_query_as_it_measures() {
        let cases = [
            (
                "bounded",
                Constraints::new(Size::ZERO, Size::new(80.0, 40.0)),
            ),
            (
                "unbounded height",
                Constraints::new(Size::ZERO, Size::new(80.0, f32::INFINITY)),
            ),
            (
                "unbounded width",
                Constraints::new(Size::ZERO, Size::new(f32::INFINITY, 40.0)),
            ),
            (
                "unbounded",
                Constraints::new(Size::ZERO, Size::new(f32::INFINITY, f32::INFINITY)),
            ),
            (
                "minimum above maximum",
                Constraints::new(Size::new(100.0, 100.0), Size::new(50.0, 50.0)),
            ),
            (
                "negative maximum",
                Constraints::new(Size::ZERO, Size::new(-10.0, -10.0)),
            ),
        ];
        for (name, constraints) in cases {
            // Rows 50 wide and 30 high that count as 20 high until measured.
            let rows = EstimatedRows::new(20, 30.0);
            let answers = Rc::new(RefCell::new(Vec::new()));
            let (mut runtime, window_id) = build_runtime(QueryThenMeasure {
                child: SingleChild::new(rows.view()),
                constraints,
                answers: Rc::clone(&answers),
            });
            let _ = runtime.render(window_id).unwrap();
            let (queried, measured) = answers.borrow()[0];
            assert_eq!(queried, measured, "{name}");
        }
    }

    #[test]
    fn virtual_scroll_view_with_estimates_keeps_its_layout_through_a_later_size_query() {
        /// Measures its child 80 by 40, then asks it how tall it would be
        /// with no limit, and arranges it at what it measured.
        struct MeasureThenQuery(SingleChild);
        impl Widget for MeasureThenQuery {
            fn measure(&mut self, ctx: &mut MeasureCtx, _: Constraints) -> Size {
                let size = self
                    .0
                    .measure(ctx, Constraints::tight(Size::new(80.0, 40.0)));
                let _ = self.0.child_mut().probe_measure(
                    ctx,
                    Constraints::new(Size::ZERO, Size::new(80.0, f32::INFINITY)),
                );
                size
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.0.arrange(
                    ctx,
                    Rect::from_origin_size(bounds.origin, Size::new(80.0, 40.0)),
                );
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.paint(ctx);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.0.semantics(ctx);
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                self.0.visit_children_mut(visitor);
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) =
            build_runtime(MeasureThenQuery(SingleChild::new(rows.view())));
        let _ = runtime.render(window_id).unwrap();
        // The query laid out every row. The view keeps the layout its
        // measure made: rows past the first four are still estimates.
        assert_eq!(rows.state.virtual_item_offset(5), Some(140.0));

        // So a scroll onto them measures them before they are shown.
        wheel_rows(&mut runtime, window_id, -200.0);
        let output = runtime.render(window_id).unwrap();
        let viewport = rows_viewport(&output);
        let shown: Vec<_> = (0..20)
            .filter_map(|index| row_bounds(&output, index))
            .filter(|bounds| bounds.intersection(viewport).is_some())
            .collect();
        assert!(!shown.is_empty());
        assert!(
            shown.iter().all(|bounds| bounds.height() == 30.0),
            "{shown:?}"
        );
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_answers_a_bounded_size_query_without_measuring() {
        let rows = EstimatedRows::new(20, 30.0);
        let answers = Rc::new(RefCell::new(Vec::new()));
        let (mut runtime, window_id) = build_runtime(QueryThenMeasure {
            child: SingleChild::new(rows.view()),
            constraints: Constraints::new(Size::ZERO, Size::new(80.0, 40.0)),
            answers: Rc::clone(&answers),
        });
        let _ = runtime.render(window_id).unwrap();

        // The query takes the space it is given; the measure that follows
        // measures the rows near the viewport once each.
        assert_eq!(answers.borrow()[0].0, Size::new(80.0, 40.0));
        let mut expected = vec![0; 20];
        expected[..4].fill(1);
        assert_eq!(rows.measured(), expected);
    }

    /// The view laid out in `host`, with the estimates or without them, and
    /// the bounds of the view, of its last row and of a child named "After".
    fn compare_hosts<H, W>(
        rows: usize,
        height: f32,
        estimate: f32,
        host: H,
    ) -> [(Rect, Rect, Rect); 2]
    where
        H: Fn(VirtualScrollView) -> W,
        W: Widget + 'static,
    {
        [true, false].map(|estimates| {
            let rows = EstimatedRows::new(rows, height).with_estimate(estimate);
            let view = if estimates {
                rows.view()
            } else {
                (0..rows.heights.borrow().len()).fold(
                    VirtualScrollView::new().name("Rows"),
                    |view, index| {
                        view.with_child(SemanticRegion::new(
                            format!("Row {index}"),
                            CountedRow {
                                index,
                                heights: Rc::clone(&rows.heights),
                                measures: Rc::clone(&rows.measures),
                            },
                        ))
                    },
                )
            };
            let (mut runtime, window_id) = build_runtime(host(view.scroll_bars(false)));
            let _ = runtime.render(window_id).unwrap();
            assert!(
                frames_until_idle(&mut runtime, window_id) < 5,
                "the view keeps asking for frames"
            );
            let output = runtime.render(window_id).unwrap();
            let named = |name: &str| {
                output
                    .semantics
                    .iter()
                    .find(|node| node.name.as_deref() == Some(name))
                    .map(|node| node.bounds)
                    .unwrap_or(Rect::ZERO)
            };
            let last = format!("Row {}", rows.heights.borrow().len() - 1);
            (named("Rows"), named(&last), named("After"))
        })
    }

    fn column_with_after(view: VirtualScrollView) -> Flex {
        Flex::vertical()
            .align_items(Alignment::Stretch)
            .with_child(view)
            .with_child(SemanticRegion::new(
                "After",
                FixedBox::new(Size::new(80.0, 10.0), Color::WHITE),
            ))
    }

    #[test]
    fn virtual_scroll_view_with_estimates_in_an_unbounded_column_takes_its_real_height() {
        let [estimated, exact] = compare_hosts(20, 30.0, 20.0, |view| {
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(ScrollView::vertical(column_with_after(view)).scroll_bars(false))
        });
        assert_eq!(exact.0.height(), 600.0);
        assert_eq!(estimated, exact);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_shorter_than_its_space_takes_its_real_height() {
        let [estimated, exact] = compare_hosts(3, 30.0, 60.0, |view| {
            SizedBox::new()
                .size(Size::new(80.0, 200.0))
                .child(ScrollView::vertical(column_with_after(view)).scroll_bars(false))
        });
        assert_eq!(exact.0.height(), 90.0);
        assert_eq!(estimated, exact);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_as_an_auto_item_in_a_bounded_column_settles() {
        let [estimated, exact] = compare_hosts(20, 30.0, 20.0, |view| {
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(column_with_after(view))
        });
        assert_eq!(estimated, exact);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_in_an_unbounded_row_takes_its_rows_width() {
        let [estimated, exact] = compare_hosts(20, 30.0, 20.0, |view| {
            SizedBox::new().size(Size::new(400.0, 40.0)).child(
                ScrollView::horizontal(
                    Flex::horizontal()
                        .align_items(Alignment::Stretch)
                        .with_child(view)
                        .with_child(SemanticRegion::new(
                            "After",
                            FixedBox::new(Size::new(10.0, 10.0), Color::WHITE),
                        )),
                )
                .scroll_bars(false),
            )
        });
        assert_eq!(exact.0.width(), 80.0);
        assert_eq!(estimated, exact);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_keeps_its_width_under_an_unbounded_width() {
        struct WideRow(f32);
        impl Widget for WideRow {
            fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
                constraints.clamp(Size::new(self.0, 30.0))
            }
        }
        /// Measures its child with no limit on its width.
        struct LooseWidth(SingleChild);
        impl Widget for LooseWidth {
            fn measure(&mut self, ctx: &mut MeasureCtx, _: Constraints) -> Size {
                self.0.measure(
                    ctx,
                    Constraints::new(Size::ZERO, Size::new(f32::INFINITY, 40.0)),
                )
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                let size = self.0.child().measured_size();
                self.0
                    .arrange(ctx, Rect::from_origin_size(bounds.origin, size));
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.paint(ctx);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.0.semantics(ctx);
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                self.0.visit_children_mut(visitor);
            }
        }

        let view = (0..20).fold(
            VirtualScrollView::new()
                .name("Rows")
                .estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
            |view, index| view.with_child(WideRow(if index < 4 { 200.0 } else { 80.0 })),
        );
        let (mut runtime, window_id) = build_runtime(LooseWidth(SingleChild::new(view)));
        let output = runtime.render(window_id).unwrap();
        let width = rows_viewport(&output).width();
        assert!(width >= 200.0, "{width}");

        // The wide rows leave the range; the view keeps the width they gave.
        wheel_rows(&mut runtime, window_id, -300.0);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(rows_viewport(&output).width(), width);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_what_a_taller_arrange_shows() {
        /// Measures its child 40 high and arranges it 80 high.
        struct TallArrange(SingleChild);
        impl Widget for TallArrange {
            fn measure(&mut self, ctx: &mut MeasureCtx, _: Constraints) -> Size {
                self.0
                    .measure(ctx, Constraints::tight(Size::new(80.0, 40.0)));
                Size::new(80.0, 80.0)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.0.arrange(
                    ctx,
                    Rect::from_origin_size(bounds.origin, Size::new(80.0, 80.0)),
                );
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.paint(ctx);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.0.semantics(ctx);
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                self.0.visit_children_mut(visitor);
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(TallArrange(SingleChild::new(rows.view())));
        let _ = runtime.render(window_id).unwrap();
        assert!(
            frames_until_idle(&mut runtime, window_id) < 5,
            "the view keeps asking for frames"
        );
        let output = runtime.render(window_id).unwrap();

        // 80 pixels of viewport and 60 around it: rows 0 to 4, all measured.
        for index in 0..5 {
            assert_eq!(row_bounds(&output, index).unwrap().height(), 30.0);
        }
        assert_eq!(row_bounds(&output, 4).unwrap().y(), 120.0);
    }

    #[test]
    fn virtual_scroll_view_with_estimates_arranged_taller_reaches_its_end() {
        /// Measures its child 40 high and arranges it 80 high.
        struct TallArrange(SingleChild);
        impl Widget for TallArrange {
            fn measure(&mut self, ctx: &mut MeasureCtx, _: Constraints) -> Size {
                self.0
                    .measure(ctx, Constraints::tight(Size::new(80.0, 40.0)));
                Size::new(80.0, 80.0)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.0.arrange(
                    ctx,
                    Rect::from_origin_size(bounds.origin, Size::new(80.0, 80.0)),
                );
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.paint(ctx);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.0.semantics(ctx);
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                self.0.visit_children_mut(visitor);
            }
        }

        // Estimates above the real heights: the rows above the end shrink as
        // they are measured.
        let rows = EstimatedRows::new(20, 30.0).with_estimate(45.0);
        let (mut runtime, window_id) = build_runtime(TallArrange(SingleChild::new(rows.view())));
        let _ = runtime.render(window_id).unwrap();
        assert!(frames_until_idle(&mut runtime, window_id) < 5);

        wheel_rows(&mut runtime, window_id, -100_000.0);
        let _ = runtime.render(window_id).unwrap();
        assert!(
            frames_until_idle(&mut runtime, window_id) < 5,
            "the view keeps asking for frames"
        );
        let output = runtime.render(window_id).unwrap();

        // The last row ends at the bottom of the 80 pixels the view shows,
        // and every row there is measured.
        assert_eq!(row_bounds(&output, 19).unwrap().max_y(), 80.0);
        for index in 16..20 {
            assert_eq!(row_bounds(&output, index).unwrap().height(), 30.0);
        }
    }

    #[test]
    fn virtual_scroll_state_scroll_to_item_without_a_context_reaches_an_item_near_the_end() {
        /// Asks the view for row 18 when pressed, with only an arrange.
        struct JumpOnPress {
            state: ScrollState,
            child: SingleChild,
        }
        impl Widget for JumpOnPress {
            fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
                if matches!(event, Event::Pointer(pointer) if pointer.kind == PointerEventKind::Down)
                    && self.state.scroll_to_item(18)
                {
                    ctx.request(InvalidationRequest::new(
                        InvalidationTarget::Window(ctx.window_id()),
                        InvalidationKind::Arrange,
                    ));
                }
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.child.measure(ctx, constraints)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.child.arrange(ctx, bounds);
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

        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(JumpOnPress {
            state: rows.state.clone(),
            child: SingleChild::new(rows.root()),
        });
        let _ = runtime.render(window_id).unwrap();

        let mut down = PointerEvent::new(PointerEventKind::Down, Point::new(20.0, 20.0));
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
        let output = runtime.render(window_id).unwrap();

        // Row 18 can reach the top: one more row of 30 follows it in a
        // viewport of 40. The end the estimates give must not stop it short.
        let viewport = rows_viewport(&output);
        assert_eq!(row_bounds(&output, 18).unwrap().y(), viewport.y());
        assert_eq!(
            rows.state.virtual_item_offset(18),
            Some(rows.state.current_offset().y)
        );
    }

    #[test]
    fn virtual_scroll_view_with_estimates_stays_at_the_top_when_collapsed_rows_above_reopen() {
        struct SignalRow(Signal<f32>);
        impl Widget for SignalRow {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                constraints.clamp(Size::new(80.0, ctx.observe(&self.0)))
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let leading = Signal::new(0.0);
        let view = (0..20).fold(
            VirtualScrollView::new()
                .state(rows.state.clone())
                .estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
            |view, index| {
                if index < 2 {
                    view.with_child(SignalRow(leading.clone()))
                } else {
                    view.with_child(CountedRow {
                        index,
                        heights: Rc::clone(&rows.heights),
                        measures: Rc::clone(&rows.measures),
                    })
                }
            },
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.state.virtual_item_offset(2), Some(0.0));

        // The two rows above reopen. A view at its top stays at its top and
        // shows them.
        leading.set(30.0);
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.state.current_offset(), Vector::ZERO);
        assert_eq!(rows.state.virtual_item_offset(2), Some(60.0));
    }

    #[test]
    fn virtual_scroll_view_with_estimates_stays_at_its_end_while_heights_are_corrected() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let _ = runtime.render(window_id).unwrap();

        // The end the estimates give is short of the real one.
        wheel_rows(&mut runtime, window_id, -100_000.0);
        let output = runtime.render(window_id).unwrap();

        let viewport = rows_viewport(&output);
        assert_eq!(rows.state.current_offset(), rows.state.max_offset());
        assert_eq!(row_bounds(&output, 19).unwrap().max_y(), viewport.max_y());
        assert_eq!(row_bounds(&output, 19).unwrap().height(), 30.0);
    }

    #[test]
    fn virtual_scroll_view_asks_the_estimate_on_each_pass_and_lets_it_overrule_a_measured_height() {
        let rows = EstimatedRows::new(20, 30.0);
        let squeezed = Rc::new(Cell::new(false));
        let view = (0..20).fold(
            VirtualScrollView::new()
                .state(rows.state.clone())
                .estimated_item_heights({
                    let squeezed = Rc::clone(&squeezed);
                    move |index, measured| {
                        if squeezed.get() && index == 0 {
                            5.0
                        } else {
                            measured.unwrap_or(20.0)
                        }
                    }
                }),
            |view, index| {
                view.with_child(CountedRow {
                    index,
                    heights: Rc::clone(&rows.heights),
                    measures: Rc::clone(&rows.measures),
                })
            },
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();

        // Row 0 is measured, then left out of range: it keeps its 30 pixels.
        wheel_rows(&mut runtime, window_id, -200.0);
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.state.virtual_item_offset(1), Some(30.0));

        // The next pass asks again, and the answer for row 0 is now 5.
        squeezed.set(true);
        wheel_rows(&mut runtime, window_id, -60.0);
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.state.virtual_item_offset(1), Some(5.0));

        // Back in range, the row has the height it measures.
        wheel_rows(&mut runtime, window_id, 100_000.0);
        let _ = runtime.render(window_id).unwrap();
        assert_eq!(rows.state.virtual_item_offset(1), Some(30.0));
    }

    #[test]
    fn virtual_scroll_view_with_estimates_measures_every_child_when_it_is_as_tall_as_its_content() {
        let rows = EstimatedRows::new(6, 30.0);
        let outer = ScrollState::new();
        let _ = render_root(
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(ScrollView::vertical(rows.view().scroll_bars(false)).state(outer.clone())),
        );

        assert!(
            rows.measured().iter().all(|count| *count >= 1),
            "every row is in the viewport: {:?}",
            rows.measured()
        );
        assert_eq!(outer.content_size().height, 6.0 * 30.0);
    }

    #[test]
    fn scroll_bar_drag_over_estimated_heights_measures_the_children_it_reaches() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let output = runtime.render(window_id).unwrap();
        let bar = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Slider)
            .expect("the view shows its scroll bar")
            .bounds;

        let start = Point::new(bar.x() + bar.width() * 0.5, bar.y() + 2.0);
        let end = Point::new(start.x, bar.max_y() - 2.0);
        let mut down = PointerEvent::new(PointerEventKind::Down, start);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        let mut moved = PointerEvent::new(PointerEventKind::Move, end);
        moved.buttons = PointerButtons::new(1);
        moved.delta = end - start;
        runtime
            .handle_event(window_id, Event::Pointer(moved))
            .unwrap();
        let output = runtime.render(window_id).unwrap();

        // The frame of the drag shows the rows at the end, measured.
        let viewport = rows_viewport(&output);
        let last = row_bounds(&output, 19).expect("the last row is laid out");
        assert_eq!(last.height(), 30.0);
        assert_eq!(last.max_y(), viewport.max_y());
        assert_eq!(rows.measured()[19], 1);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn scroll_bar_drag_to_the_middle_of_estimated_heights_shows_measured_rows() {
        let rows = EstimatedRows::new(40, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let output = runtime.render(window_id).unwrap();
        let bar = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Slider)
            .expect("the view shows its scroll bar")
            .bounds;

        let start = Point::new(bar.x() + bar.width() * 0.5, bar.y() + 2.0);
        let mut down = PointerEvent::new(PointerEventKind::Down, start);
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        // Down the middle of the track, a few pixels at a time.
        for y in [14.0, 18.0, 22.0] {
            let to = Point::new(start.x, bar.y() + y);
            let mut moved = PointerEvent::new(PointerEventKind::Move, to);
            moved.buttons = PointerButtons::new(1);
            runtime
                .handle_event(window_id, Event::Pointer(moved))
                .unwrap();
            let output = runtime.render(window_id).unwrap();

            // Every row on screen is measured, and they follow each other
            // without a gap or an overlap.
            let viewport = rows_viewport(&output);
            let shown: Vec<_> = (0..40)
                .filter_map(|index| row_bounds(&output, index).map(|bounds| (index, bounds)))
                .filter(|(_, bounds)| bounds.intersection(viewport).is_some())
                .collect();
            assert!(!shown.is_empty());
            for pair in shown.windows(2) {
                assert_eq!(pair[1].0, pair[0].0 + 1);
                assert_eq!(pair[1].1.y(), pair[0].1.max_y());
            }
            for (index, bounds) in &shown {
                assert_eq!(bounds.height(), 30.0, "row {index}");
            }
        }
        let offset = rows.state.current_offset().y;
        assert!(
            offset > 0.0 && offset < rows.state.max_offset().y,
            "the thumb is in the middle: {offset}"
        );
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn scroll_bar_moves_over_measured_rows_do_not_measure_the_view_again() {
        /// Counts the measures of its child, which run when the child or
        /// anything in it asked for one.
        struct CountMeasures(SingleChild, Rc<Cell<usize>>);
        impl Widget for CountMeasures {
            fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
                self.1.set(self.1.get() + 1);
                self.0.measure(ctx, constraints)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.0.arrange(ctx, bounds);
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.paint(ctx);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.0.semantics(ctx);
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                self.0.visit_children(visitor);
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                self.0.visit_children_mut(visitor);
            }
        }

        let rows = EstimatedRows::new(20, 30.0);
        let view_measures = Rc::new(Cell::new(0));
        let (mut runtime, window_id) = build_runtime(CountMeasures(
            SingleChild::new(rows.root()),
            Rc::clone(&view_measures),
        ));
        let output = runtime.render(window_id).unwrap();
        let bar = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Slider)
            .expect("the view shows its scroll bar")
            .id;
        let set = |runtime: &mut Runtime, value: f64| {
            runtime
                .handle_semantics_action(
                    window_id,
                    bar,
                    SemanticsActionRequest::SetValue(SemanticsValue::Number(value)),
                )
                .unwrap();
            runtime.render(window_id).unwrap()
        };
        let before = rows.measured();
        let measures = view_measures.get();

        // Rows 0 to 3 are measured. At 20 the range still ends at row 3, so
        // the move only arranges the view: nothing in it is measured.
        let output = set(&mut runtime, 20.0);
        assert_eq!(rows.state.current_offset(), Vector::new(0.0, 20.0));
        assert_eq!(rows.measured(), before);
        assert_eq!(view_measures.get(), measures);
        assert_eq!(row_bounds(&output, 1).unwrap().y(), 10.0);

        // At 100 the range takes in rows the view has not measured, and the
        // move measures them in its own frame.
        let output = set(&mut runtime, 100.0);
        assert_eq!(rows.state.current_offset(), Vector::new(0.0, 100.0));
        assert!(view_measures.get() > measures);
        assert_eq!(rows.measured()[5], 1);
        assert_eq!(row_bounds(&output, 5).unwrap().height(), 30.0);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn page_down_over_estimated_heights_measures_the_rows_it_brings_in() {
        let rows = EstimatedRows::new(20, 30.0);
        let (mut runtime, window_id) = build_runtime(rows.root());
        let _ = runtime.render(window_id).unwrap();
        // Row 1 grows behind its widget's back. Only a measure from scratch
        // sees it.
        rows.heights.borrow_mut()[1] = 50.0;
        let mut down = PointerEvent::new(PointerEventKind::Down, Point::new(20.0, 20.0));
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();

        for _ in 0..4 {
            runtime
                .handle_event(
                    window_id,
                    Event::Keyboard(sui_core::KeyboardEvent::new(
                        "PageDown",
                        sui_core::KeyState::Pressed,
                    )),
                )
                .unwrap();
        }
        let output = runtime.render(window_id).unwrap();

        let offset = rows.state.current_offset().y;
        assert!(offset > 100.0, "{offset}");
        let viewport = rows_viewport(&output);
        let top = (0..20)
            .find(|index| {
                row_bounds(&output, *index).is_some_and(|bounds| bounds.max_y() > viewport.y())
            })
            .expect("a row is on screen");
        // The key that brought in rows the view had not measured measured the
        // rows in range from scratch, row 1 among them.
        assert_eq!(
            rows.state.virtual_item_offset(2).unwrap() - rows.state.virtual_item_offset(1).unwrap(),
            50.0
        );
        assert_eq!(row_bounds(&output, top).unwrap().height(), 30.0);
        assert!(frames_until_idle(&mut runtime, window_id) < 5);
    }

    #[test]
    fn virtual_scroll_view_paints_only_visible_children() {
        let counts = Rc::new(RefCell::new(vec![0usize; 4]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.8, 0.2, 0.2, 1.0),
                        Rc::clone(&counts),
                        0,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.8, 0.2, 1.0),
                        Rc::clone(&counts),
                        1,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.2, 0.8, 1.0),
                        Rc::clone(&counts),
                        2,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.8, 0.8, 0.2, 1.0),
                        Rc::clone(&counts),
                        3,
                    )),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        // The visible window extends by 75% of the viewport above and below,
        // so the third item is included in the initial overdraw buffer.
        assert_eq!(*counts.borrow(), vec![1, 1, 1, 0]);

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();

        // After scrolling 32px, the overdraw buffer still includes item 0 and
        // extends far enough to bring item 3 into the painted range.
        assert_eq!(*counts.borrow(), vec![2, 2, 2, 1]);
    }

    #[test]
    fn scroll_view_emits_transform_updates_after_scroll_offset_changes() {
        let counts = Rc::new(RefCell::new(vec![0usize; 1]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(PaintCounterBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                    Rc::clone(&counts),
                    0,
                ))
                .retain_content_layer(),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1]);

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();

        assert_eq!(*counts.borrow(), vec![1]);
        assert!(
            output
                .frame
                .layer_updates
                .iter()
                .any(|update| update.kind == sui_scene::SceneLayerUpdateKind::Transform)
        );
    }

    #[test]
    fn split_view_scroll_without_paint_still_updates_runtime_scene() {
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(360.0, 220.0)).child(
                SplitView::horizontal(
                    ScrollViewNoPaint::vertical(
                        Stack::vertical()
                            .with_child(FixedBox::new(
                                Size::new(220.0, 120.0),
                                Color::rgba(0.82, 0.36, 0.18, 1.0),
                            ))
                            .with_child(FixedBox::new(
                                Size::new(220.0, 120.0),
                                Color::rgba(0.18, 0.54, 0.82, 1.0),
                            ))
                            .with_child(FixedBox::new(
                                Size::new(220.0, 120.0),
                                Color::rgba(0.24, 0.72, 0.36, 1.0),
                            )),
                    )
                    .name("NoPaint scroll"),
                    SizedBox::new().size(Size::new(120.0, 220.0)),
                )
                .ratio(0.68),
            ),
        );

        let before = runtime.render(window_id).unwrap();

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(48.0, 96.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -72.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();

        let after = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        assert!(graph.nodes.iter().any(|node| node.bounds.y() < 0.0));
        assert_ne!(before.frame.scene, after.frame.scene);
        assert!(!after.frame.layer_updates.is_empty());
    }

    #[test]
    fn virtual_scroll_view_repaints_exposed_strip_while_visible_range_is_unchanged() {
        // Use a wider viewport (80px) so the overdraw buffer (35% = 28px)
        // is large enough that a small 4px scroll does not bring new items
        // into the visible range.
        let counts = Rc::new(RefCell::new(vec![0usize; 4]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 80.0)).child(
                VirtualScrollView::new()
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.8, 0.2, 0.2, 1.0),
                        Rc::clone(&counts),
                        0,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.8, 0.2, 1.0),
                        Rc::clone(&counts),
                        1,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.2, 0.8, 1.0),
                        Rc::clone(&counts),
                        2,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.8, 0.8, 0.2, 1.0),
                        Rc::clone(&counts),
                        3,
                    )),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        // All 4 items fit within the 80px viewport + 28px overdraw = 108px.
        assert_eq!(*counts.borrow(), vec![1, 1, 1, 1]);

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -4.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();

        // A small 4px scroll should not change the visible range when
        // the overdraw buffer covers all items, but it still needs to repaint
        // the newly exposed strip so equivalent final offsets stay history-independent.
        assert_eq!(*counts.borrow(), vec![2, 2, 2, 2]);
        assert!(output.frame.layer_updates.iter().any(|update| {
            update.kind == sui_scene::SceneLayerUpdateKind::Content
                && update.damage
                    == Some(Rect::new(
                        0.0,
                        76.0,
                        80.0 - DefaultTheme::default().metrics.scroll_bar_thickness,
                        4.0,
                    ))
        }));
    }

    #[test]
    fn virtual_scroll_view_children_that_only_moved_keep_their_painted_output() {
        let tops = |output: &RenderOutput| {
            let mut tops = Vec::new();
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::FillRect { rect, .. } = command
                    && rect.height() == 15.0
                {
                    tops.push(rect.y());
                }
            });
            tops
        };
        let counts = Rc::new(RefCell::new(vec![0usize; 8]));
        // The view asks each row it moves to paint again; what the row holds
        // keeps its output.
        let view = with_counted_rows(VirtualScrollView::new(), 4, &counts);
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 80.0)).child(view));
        let before = tops(&runtime.render(window_id).unwrap());
        assert_eq!(*counts.borrow(), vec![1; 8]);

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -4.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let after = tops(&runtime.render(window_id).unwrap());

        // What the rows hold is drawn where it now stands from what it
        // painted.
        assert_eq!(*counts.borrow(), vec![1; 8]);
        assert_eq!(before, (0..8).map(|i| i as f32 * 15.0).collect::<Vec<_>>());
        assert_eq!(
            after,
            (0..8).map(|i| i as f32 * 15.0 - 4.0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn virtual_scroll_view_with_estimates_keeps_the_output_of_rows_a_scroll_only_moved() {
        let counts = Rc::new(RefCell::new(vec![0usize; 40]));
        let view = with_counted_rows(
            VirtualScrollView::new().estimated_item_heights(|_, measured| measured.unwrap_or(20.0)),
            20,
            &counts,
        );
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 80.0)).child(view));
        let _ = runtime.render(window_id).unwrap();
        let painted = |counts: &[usize]| counts.iter().filter(|count| **count > 0).count();
        let opened = painted(&counts.borrow());

        // Each step brings in rows the view has not measured: it measures
        // them, and the rows already in range move without painting again.
        for _ in 0..6 {
            wheel_rows(&mut runtime, window_id, -30.0);
            let _ = runtime.render(window_id).unwrap();
            frames_until_idle(&mut runtime, window_id);
        }
        let counts = counts.borrow();
        assert!(painted(&counts) > opened, "the scroll brought rows in");
        assert!(
            counts.iter().all(|count| *count <= 1),
            "each row painted once: {counts:?}"
        );
    }

    #[test]
    fn virtual_scroll_view_repaints_when_a_visible_layered_child_changes_height() {
        let counts = Rc::new(RefCell::new(vec![0usize; 2]));
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 80.0)).child(
                VirtualScrollView::new()
                    .with_child(ExpandingLayerBox::new(
                        Size::new(80.0, 30.0),
                        Size::new(80.0, 60.0),
                        Color::rgba(0.7, 0.3, 0.2, 1.0),
                        Rc::clone(&counts),
                        0,
                    ))
                    .with_child(PaintCounterBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.5, 0.8, 1.0),
                        Rc::clone(&counts),
                        1,
                    )),
            ),
        );

        let _ = runtime.render(window_id).unwrap();
        assert_eq!(*counts.borrow(), vec![1, 1]);

        let pointer = PointerEvent::new(PointerEventKind::Down, Point::new(20.0, 20.0));
        runtime
            .handle_event(window_id, Event::Pointer(pointer))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();

        assert_eq!(*counts.borrow(), vec![2, 2]);
    }

    #[test]
    fn nested_scroll_views_scroll_the_inner_region_first() {
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 80.0))
                .child(ScrollView::vertical(
                    Stack::vertical()
                        .gap(8.0)
                        .with_child(FixedBox::new(
                            Size::new(80.0, 32.0),
                            Color::rgba(0.8, 0.2, 0.2, 1.0),
                        ))
                        .with_child(SizedBox::new().height(40.0).child(ScrollView::vertical(
                            FixedBox::new(Size::new(80.0, 120.0), Color::rgba(0.2, 0.7, 0.3, 1.0)),
                        )))
                        .with_child(FixedBox::new(
                            Size::new(80.0, 140.0),
                            Color::rgba(0.2, 0.3, 0.8, 1.0),
                        )),
                )),
        );

        let _ = runtime.render(window_id).unwrap();
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 52.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -24.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        let outer_content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.width() == 80.0 - DefaultTheme::default().metrics.scroll_bar_thickness
                    && node.bounds.height() == 228.0
            })
            .expect("outer scroll content present");
        let inner_content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.width()
                    == 80.0 - 2.0 * DefaultTheme::default().metrics.scroll_bar_thickness
                    && node.bounds.height() == 120.0
            })
            .expect("inner scroll content present");

        assert_eq!(outer_content.bounds.y(), 0.0);
        assert_eq!(inner_content.bounds.y(), 16.0);
        assert!(!output.frame.layer_updates.is_empty());
    }

    #[test]
    fn nested_scroll_views_fall_back_to_parent_at_inner_limit() {
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 80.0))
                .child(ScrollView::vertical(
                    Stack::vertical()
                        .gap(8.0)
                        .with_child(FixedBox::new(
                            Size::new(80.0, 32.0),
                            Color::rgba(0.8, 0.2, 0.2, 1.0),
                        ))
                        .with_child(SizedBox::new().height(40.0).child(ScrollView::vertical(
                            FixedBox::new(Size::new(80.0, 120.0), Color::rgba(0.2, 0.7, 0.3, 1.0)),
                        )))
                        .with_child(FixedBox::new(
                            Size::new(80.0, 140.0),
                            Color::rgba(0.2, 0.3, 0.8, 1.0),
                        )),
                )),
        );

        let _ = runtime.render(window_id).unwrap();

        let mut first = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 52.0));
        first.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -200.0)));
        runtime
            .handle_event(window_id, Event::Pointer(first))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();

        let mut second = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 52.0));
        second.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -24.0)));
        runtime
            .handle_event(window_id, Event::Pointer(second))
            .unwrap();
        let _ = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        let outer_content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.width() == 80.0 - DefaultTheme::default().metrics.scroll_bar_thickness
                    && node.bounds.height() == 228.0
            })
            .expect("outer scroll content present");
        let inner_content = graph
            .nodes
            .iter()
            .find(|node| {
                node.bounds.width()
                    == 80.0 - 2.0 * DefaultTheme::default().metrics.scroll_bar_thickness
                    && node.bounds.height() == 120.0
            })
            .expect("inner scroll content present");

        assert_eq!(inner_content.bounds.y(), -64.0);
        assert_eq!(outer_content.bounds.y(), -24.0);
    }

    #[test]
    fn scroll_view_touch_drag_scrolls_content_after_drag_threshold() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Down,
                    7,
                    Point::new(20.0, 30.0),
                    Vector::ZERO,
                )),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Move,
                    7,
                    Point::new(20.0, 6.0),
                    Vector::new(0.0, -24.0),
                )),
            )
            .unwrap();

        assert_eq!(state.current_offset(), Vector::new(0.0, 24.0));
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Up,
                    7,
                    Point::new(20.0, 6.0),
                    Vector::ZERO,
                )),
            )
            .unwrap();
    }

    #[test]
    fn touch_move_below_threshold_or_from_another_pointer_does_not_scroll() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Down,
                    1,
                    Point::new(20.0, 20.0),
                    Vector::ZERO,
                )),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Move,
                    1,
                    Point::new(20.0, 17.0),
                    Vector::new(0.0, -3.0),
                )),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Move,
                    2,
                    Point::new(20.0, 4.0),
                    Vector::new(0.0, -16.0),
                )),
            )
            .unwrap();

        assert_eq!(state.current_offset(), Vector::ZERO);
    }

    #[test]
    fn virtual_scroll_view_supports_touch_drag_and_cancelled_gesture_recovery() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .state(state.clone())
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.7, 0.3, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.3, 0.7, 0.2, 1.0),
                    )),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                3,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                3,
                Point::new(20.0, 10.0),
                Vector::new(0.0, -20.0),
            ),
            touch_pointer(
                PointerEventKind::Cancel,
                3,
                Point::new(20.0, 10.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Down,
                4,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                4,
                Point::new(20.0, 18.0),
                Vector::new(0.0, -12.0),
            ),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }

        assert_eq!(state.current_offset(), Vector::new(0.0, 32.0));
    }

    #[test]
    fn boundary_touch_gestures_keep_capture_for_reversal_and_accept_fresh_down() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                20,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                20,
                Point::new(20.0, 18.0),
                Vector::new(0.0, -200.0),
            ),
            touch_pointer(
                PointerEventKind::Up,
                20,
                Point::new(20.0, -170.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Down,
                21,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                21,
                Point::new(20.0, 18.0),
                Vector::new(0.0, -12.0),
            ),
            touch_pointer(
                PointerEventKind::Move,
                21,
                Point::new(20.0, 30.0),
                Vector::new(0.0, 12.0),
            ),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(
            state.current_offset(),
            Vector::new(0.0, 68.0),
            "a captured pan should reverse away from a hard boundary"
        );

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                21,
                Point::new(20.0, 18.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                21,
                Point::new(20.0, 30.0),
                Vector::new(0.0, 12.0),
            ),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(state.current_offset(), Vector::new(0.0, 56.0));

        let virtual_state = ScrollState::new();
        let (mut virtual_runtime, virtual_window) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .state(virtual_state.clone())
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.7, 0.3, 0.2, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 40.0),
                        Color::rgba(0.3, 0.7, 0.2, 1.0),
                    )),
            ),
        );
        let _ = virtual_runtime.render(virtual_window).unwrap();

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                30,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                30,
                Point::new(20.0, 18.0),
                Vector::new(0.0, -200.0),
            ),
            touch_pointer(
                PointerEventKind::Up,
                30,
                Point::new(20.0, -170.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Down,
                31,
                Point::new(20.0, 30.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                31,
                Point::new(20.0, 18.0),
                Vector::new(0.0, -12.0),
            ),
            touch_pointer(
                PointerEventKind::Move,
                31,
                Point::new(20.0, 30.0),
                Vector::new(0.0, 12.0),
            ),
        ] {
            virtual_runtime
                .handle_event(virtual_window, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(virtual_state.current_offset(), Vector::new(0.0, 68.0));

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                31,
                Point::new(20.0, 18.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                31,
                Point::new(20.0, 30.0),
                Vector::new(0.0, 12.0),
            ),
        ] {
            virtual_runtime
                .handle_event(virtual_window, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(virtual_state.current_offset(), Vector::new(0.0, 56.0));
    }

    #[test]
    fn nested_touch_scroll_hands_off_from_inner_limit_to_parent() {
        let outer_state = ScrollState::new();
        let inner_state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 80.0)).child(
                ScrollView::vertical(
                    Stack::vertical()
                        .gap(8.0)
                        .with_child(FixedBox::new(
                            Size::new(80.0, 32.0),
                            Color::rgba(0.8, 0.2, 0.2, 1.0),
                        ))
                        .with_child(
                            SizedBox::new().height(40.0).child(
                                ScrollView::vertical(FixedBox::new(
                                    Size::new(80.0, 120.0),
                                    Color::rgba(0.2, 0.7, 0.3, 1.0),
                                ))
                                .state(inner_state.clone()),
                            ),
                        )
                        .with_child(FixedBox::new(
                            Size::new(80.0, 140.0),
                            Color::rgba(0.2, 0.3, 0.8, 1.0),
                        )),
                )
                .state(outer_state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                9,
                Point::new(20.0, 52.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                9,
                Point::new(20.0, 44.0),
                Vector::new(0.0, -8.0),
            ),
            touch_pointer(
                PointerEventKind::Move,
                9,
                Point::new(20.0, -56.0),
                Vector::new(0.0, -100.0),
            ),
            touch_pointer(
                PointerEventKind::Move,
                9,
                Point::new(20.0, -80.0),
                Vector::new(0.0, -24.0),
            ),
            touch_pointer(
                PointerEventKind::Up,
                9,
                Point::new(20.0, -80.0),
                Vector::ZERO,
            ),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }

        assert_eq!(inner_state.current_offset(), Vector::new(0.0, 80.0));
        assert_eq!(outer_state.current_offset(), Vector::new(0.0, 24.0));
        assert_eq!(runtime.pointer_capture_target(window_id, 9).unwrap(), None);
    }

    /// Drag touch `pointer_id` up by `step` pixels each sixtieth of a second,
    /// `moves` times, starting at `time`; returns the time of the last move.
    fn touch_swipe_up(
        runtime: &mut Runtime,
        window_id: sui_core::WindowId,
        pointer_id: u64,
        start: Point,
        step: f32,
        moves: usize,
        time: f64,
    ) -> (f64, Point) {
        runtime.tick(time);
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Down,
                    pointer_id,
                    start,
                    Vector::ZERO,
                )),
            )
            .unwrap();
        let mut time = time;
        let mut position = start;
        for _ in 0..moves {
            time += 1.0 / 60.0;
            position = Point::new(position.x, position.y - step);
            runtime.tick(time);
            runtime
                .handle_event(
                    window_id,
                    Event::Pointer(touch_pointer(
                        PointerEventKind::Move,
                        pointer_id,
                        position,
                        Vector::new(0.0, -step),
                    )),
                )
                .unwrap();
        }
        (time, position)
    }

    fn touch_up(
        runtime: &mut Runtime,
        window_id: sui_core::WindowId,
        pointer_id: u64,
        position: Point,
        time: f64,
    ) {
        runtime.tick(time);
        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Up,
                    pointer_id,
                    position,
                    Vector::ZERO,
                )),
            )
            .unwrap();
    }

    /// Run animation frames from `time` for `seconds`; returns the end time.
    fn run_frames(runtime: &mut Runtime, time: f64, seconds: f64) -> f64 {
        let mut now = time;
        while now < time + seconds {
            now += 1.0 / 120.0;
            runtime.tick(now);
            handle_ready_events(runtime);
        }
        now
    }

    #[test]
    fn touch_fling_coasts_after_release_and_slows_to_a_stop() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 4_000.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        // Six moves of 10 pixels each sixtieth of a second: 600 pixels a second.
        let (time, position) = touch_swipe_up(
            &mut runtime,
            window_id,
            5,
            Point::new(20.0, 30.0),
            10.0,
            6,
            1.0,
        );
        touch_up(&mut runtime, window_id, 5, position, time);
        assert_eq!(state.current_offset(), Vector::new(0.0, 60.0));
        assert!(runtime.has_pending_animation_frames(window_id).unwrap());

        let time = run_frames(&mut runtime, time, 0.25);
        let coasting = state.current_offset().y;
        assert!(
            coasting > 150.0,
            "fling should keep scrolling, at {coasting}"
        );

        let _ = run_frames(&mut runtime, time, 5.0);
        let settled = state.current_offset().y;
        assert!(settled > coasting);
        // Exponential friction covers at most velocity / friction.
        assert!(settled <= 60.0 + 600.0 / super::TOUCH_FLING_FRICTION + 1.0);
        assert!(!runtime.has_pending_animation_frames(window_id).unwrap());
    }

    #[test]
    fn touch_release_after_resting_does_not_fling() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 4_000.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        let (time, position) = touch_swipe_up(
            &mut runtime,
            window_id,
            5,
            Point::new(20.0, 30.0),
            10.0,
            6,
            1.0,
        );
        touch_up(&mut runtime, window_id, 5, position, time + 0.2);
        let _ = run_frames(&mut runtime, time + 0.2, 0.5);

        assert_eq!(state.current_offset(), Vector::new(0.0, 60.0));
    }

    #[test]
    fn touch_catching_a_fling_stops_it_without_pressing_content() {
        let presses = Rc::new(Cell::new(0usize));
        let mut content = Stack::vertical();
        for index in 0..100 {
            let presses = Rc::clone(&presses);
            content.push(
                crate::Button::new(format!("Row {index}"))
                    .on_press(move || presses.set(presses.get() + 1)),
            );
        }
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(100.0, 80.0))
                .child(ScrollView::vertical(content).state(state.clone())),
        );
        let _ = runtime.render(window_id).unwrap();

        let (time, position) = touch_swipe_up(
            &mut runtime,
            window_id,
            6,
            Point::new(20.0, 70.0),
            10.0,
            6,
            1.0,
        );
        touch_up(&mut runtime, window_id, 6, position, time);
        let time = run_frames(&mut runtime, time, 0.1);
        let _ = runtime.render(window_id).unwrap();
        let caught_at = state.current_offset();

        runtime.tick(time);
        for kind in [PointerEventKind::Down, PointerEventKind::Up] {
            runtime
                .handle_event(
                    window_id,
                    Event::Pointer(touch_pointer(kind, 7, Point::new(20.0, 20.0), Vector::ZERO)),
                )
                .unwrap();
        }
        let _ = run_frames(&mut runtime, time, 0.5);

        assert_eq!(state.current_offset(), caught_at);
        assert_eq!(presses.get(), 0);
    }

    #[test]
    fn virtual_scroll_view_fling_stops_at_the_end() {
        let mut view = VirtualScrollView::new();
        for _ in 0..3 {
            view.push(FixedBox::new(
                Size::new(80.0, 40.0),
                Color::rgba(0.2, 0.3, 0.7, 1.0),
            ));
        }
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(80.0, 40.0))
                .child(view.state(state.clone())),
        );
        let _ = runtime.render(window_id).unwrap();

        // 360 pixels a second coasts up to 180 pixels, past the 50 left.
        let (time, position) = touch_swipe_up(
            &mut runtime,
            window_id,
            8,
            Point::new(20.0, 35.0),
            6.0,
            5,
            1.0,
        );
        assert_eq!(state.current_offset(), Vector::new(0.0, 30.0));
        touch_up(&mut runtime, window_id, 8, position, time);
        let _ = run_frames(&mut runtime, time, 1.0);

        assert_eq!(state.current_offset(), Vector::new(0.0, 80.0));
        assert!(!runtime.has_pending_animation_frames(window_id).unwrap());
    }

    fn wheel(position: Point, delta_y: f32) -> Event {
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, position);
        wheel.delta = Vector::new(0.0, delta_y);
        Event::Pointer(wheel)
    }

    #[test]
    fn offset_change_reports_wheel_and_fling_scrolling_in_order() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let plain = Rc::clone(&seen);
        let with_ctx = Rc::clone(&seen);
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 4_000.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone())
                .on_offset_change(move |offset| plain.borrow_mut().push(("plain", offset.y)))
                .on_offset_change_with_ctx(move |_, offset| {
                    with_ctx.borrow_mut().push(("ctx", offset.y));
                }),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        runtime
            .handle_event(window_id, wheel(Point::new(20.0, 20.0), -30.0))
            .unwrap();
        assert_eq!(*seen.borrow(), vec![("plain", 30.0), ("ctx", 30.0)]);

        // A fling keeps reporting after the finger lifts, frame by frame.
        let (time, position) = touch_swipe_up(
            &mut runtime,
            window_id,
            5,
            Point::new(20.0, 30.0),
            10.0,
            6,
            1.0,
        );
        touch_up(&mut runtime, window_id, 5, position, time);
        let released = seen.borrow().len();
        let _ = run_frames(&mut runtime, time, 5.0);
        let seen = seen.borrow();
        assert!(seen.len() > released + 10);
        assert_eq!(seen.last().unwrap().1, state.current_offset().y);
        assert!(seen.windows(2).all(|pair| pair[0].1 <= pair[1].1));
    }

    #[test]
    fn offset_change_reports_layout_moves_on_the_next_frame() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_by_view = Rc::clone(&seen);
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 60.0)).child(
                ScrollView::vertical(OverflowingBox::new(
                    Size::new(80.0, 180.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .name("Results")
                .state(state.clone())
                .on_offset_change_with_ctx(move |_, offset| {
                    seen_by_view.borrow_mut().push(offset.y);
                }),
            ),
        );
        let output = runtime.render(window_id).unwrap();
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Results vertical scroll bar"))
            .expect("embedded scroll bar present");

        drag_vertical_scroll_bar(&mut runtime, window_id, scroll_bar.bounds, 42, 20.0);
        let _ = runtime.render(window_id).unwrap();
        let moved_to = state.current_offset().y;
        assert!(moved_to > 0.0);
        assert!(seen.borrow().is_empty(), "layout has no event context");

        runtime.tick(1.0);
        handle_ready_events(&mut runtime);
        assert_eq!(*seen.borrow(), vec![moved_to]);

        // Nothing new to report, so no further frames.
        runtime.tick(2.0);
        handle_ready_events(&mut runtime);
        assert_eq!(*seen.borrow(), vec![moved_to]);
    }

    #[test]
    fn virtual_scroll_view_reports_offset_changes() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_by_view = Rc::clone(&seen);
        let mut view = VirtualScrollView::new().on_offset_change(move |offset| {
            seen_by_view.borrow_mut().push(offset);
        });
        for _ in 0..3 {
            view.push(FixedBox::new(
                Size::new(80.0, 40.0),
                Color::rgba(0.2, 0.3, 0.7, 1.0),
            ));
        }
        let (mut runtime, window_id) =
            build_runtime(SizedBox::new().size(Size::new(80.0, 40.0)).child(view));
        let _ = runtime.render(window_id).unwrap();

        runtime
            .handle_event(window_id, wheel(Point::new(20.0, 20.0), -25.0))
            .unwrap();
        assert_eq!(*seen.borrow(), vec![Vector::new(0.0, 25.0)]);
    }

    #[test]
    fn touch_pan_starting_on_button_cancels_click_but_tap_still_activates() {
        let pans = Rc::new(Cell::new(0usize));
        let pan_count = Rc::clone(&pans);
        let pan_state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(100.0, 48.0)).child(
                ScrollView::vertical(
                    Stack::vertical()
                        .with_child(crate::Button::new("Open").on_press(move || {
                            pan_count.set(pan_count.get() + 1);
                        }))
                        .with_child(FixedBox::new(
                            Size::new(100.0, 120.0),
                            Color::rgba(0.2, 0.3, 0.7, 1.0),
                        )),
                )
                .state(pan_state.clone()),
            ),
        );
        let _ = runtime.render(window_id).unwrap();

        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                12,
                Point::new(20.0, 20.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Move,
                12,
                Point::new(20.0, 4.0),
                Vector::new(0.0, -16.0),
            ),
            touch_pointer(
                PointerEventKind::Up,
                12,
                Point::new(20.0, 4.0),
                Vector::ZERO,
            ),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(pans.get(), 0, "a pan must not activate the button");
        assert_eq!(pan_state.current_offset(), Vector::new(0.0, 16.0));

        let taps = Rc::new(Cell::new(0usize));
        let tap_count = Rc::clone(&taps);
        let (mut tap_runtime, tap_window) = build_runtime(
            SizedBox::new()
                .size(Size::new(100.0, 48.0))
                .child(ScrollView::vertical(
                    Stack::vertical()
                        .with_child(crate::Button::new("Open").on_press(move || {
                            tap_count.set(tap_count.get() + 1);
                        }))
                        .with_child(FixedBox::new(
                            Size::new(100.0, 120.0),
                            Color::rgba(0.2, 0.3, 0.7, 1.0),
                        )),
                )),
        );
        let _ = tap_runtime.render(tap_window).unwrap();
        for pointer in [
            touch_pointer(
                PointerEventKind::Down,
                13,
                Point::new(20.0, 20.0),
                Vector::ZERO,
            ),
            touch_pointer(
                PointerEventKind::Up,
                13,
                Point::new(20.0, 20.0),
                Vector::ZERO,
            ),
        ] {
            tap_runtime
                .handle_event(tap_window, Event::Pointer(pointer))
                .unwrap();
        }
        assert_eq!(taps.get(), 1, "a tap should still activate exactly once");
    }

    #[test]
    fn touch_pan_at_scroll_boundary_cancels_underlying_button() {
        let activations = Rc::new(Cell::new(0usize));
        let activation_count = Rc::clone(&activations);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(100.0, 48.0))
                .child(ScrollView::vertical(
                    Stack::vertical()
                        .with_child(FixedBox::new(
                            Size::new(100.0, 120.0),
                            Color::rgba(0.2, 0.3, 0.7, 1.0),
                        ))
                        .with_child(crate::Button::new("Bottom").on_press(move || {
                            activation_count.set(activation_count.get() + 1);
                        })),
                )),
        );
        let _ = runtime.render(window_id).unwrap();

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -500.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let output = runtime.render(window_id).unwrap();
        let button = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Button && node.name.as_deref() == Some("Bottom")
            })
            .expect("bottom button visible at the scroll boundary");
        let down_position = Point::new(
            button.bounds.x() + button.bounds.width() * 0.5,
            button.bounds.y() + button.bounds.height() * 0.5,
        );
        let move_position = Point::new(down_position.x, down_position.y - 12.0);

        for pointer in [
            touch_pointer(PointerEventKind::Down, 14, down_position, Vector::ZERO),
            touch_pointer(
                PointerEventKind::Move,
                14,
                move_position,
                Vector::new(0.0, -12.0),
            ),
            touch_pointer(PointerEventKind::Up, 14, move_position, Vector::ZERO),
        ] {
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }

        assert_eq!(
            activations.get(),
            0,
            "a boundary pan must cancel the pressed control even when content cannot move"
        );
    }

    #[test]
    fn shared_scroll_state_accepts_programmatic_offsets() {
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );

        assert!(state.set_offset(Vector::new(20.0, 32.0)));
        assert_eq!(state.current_offset(), Vector::new(0.0, 32.0));
        assert!(!state.set_offset(Vector::new(0.0, 32.0)));
        assert!(state.set_offset(Vector::new(0.0, 200.0)));
        assert_eq!(state.current_offset(), Vector::new(0.0, 80.0));
    }

    #[test]
    fn scroll_bar_updates_after_wheel_scrolling_bound_scroll_view() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(92.0, 40.0))
                .child(ScrollBarHost::new(
                    ScrollView::vertical(FixedBox::new(
                        Size::new(80.0, 120.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .state(state.clone())
                    .scroll_bars(false)
                    .name("Scrollable content"),
                    ScrollBar::vertical(state).name("Scroll bar"),
                )),
        );

        let _ = runtime.render(window_id).unwrap();

        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, -32.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();

        let output = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        let content = scroll_view_content_with_height(&graph, 120.0);
        let scroll_view = parent_node(&graph, content);
        assert_eq!(
            content.bounds,
            Rect::new(0.0, -32.0, scroll_view.bounds.width(), 120.0)
        );
        let scroll_bar = output
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider && node.name.as_deref() == Some("Scroll bar")
            })
            .expect("scroll bar semantics present");
        assert_eq!(
            scroll_bar.value,
            Some(SemanticsValue::Range {
                value: 32.0,
                min: 0.0,
                max: 80.0,
            })
        );
    }

    #[test]
    fn embedded_overlay_scroll_bar_applies_semantic_actions() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(FixedBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .state(state.clone())
                .name("Semantic content"),
            ),
        );
        let scroll_bar_id = runtime
            .render(window_id)
            .unwrap()
            .semantics
            .iter()
            .find(|node| {
                node.role == SemanticsRole::Slider
                    && node.name.as_deref() == Some("Semantic content vertical scroll bar")
            })
            .expect("overlay scroll bar semantics present")
            .id;

        assert!(
            runtime
                .handle_semantics_action(
                    window_id,
                    scroll_bar_id,
                    SemanticsActionRequest::Increment,
                )
                .unwrap()
        );
        assert_eq!(state.current_offset(), Vector::new(0.0, 40.0));

        assert!(
            runtime
                .handle_semantics_action(
                    window_id,
                    scroll_bar_id,
                    SemanticsActionRequest::SetValue(SemanticsValue::Range {
                        value: 72.0,
                        min: 0.0,
                        max: 80.0,
                    }),
                )
                .unwrap()
        );
        assert_eq!(state.current_offset(), Vector::new(0.0, 72.0));

        assert!(
            runtime
                .handle_semantics_action(
                    window_id,
                    scroll_bar_id,
                    SemanticsActionRequest::Decrement,
                )
                .unwrap()
        );
        assert_eq!(state.current_offset(), Vector::new(0.0, 32.0));
        assert!(
            !runtime
                .handle_semantics_action(
                    window_id,
                    scroll_bar_id,
                    SemanticsActionRequest::SetValue(SemanticsValue::Text("invalid".to_string())),
                )
                .unwrap()
        );
    }

    #[test]
    fn scroll_bar_defaults_follow_theme_density_and_width_override() {
        let compact_state = ScrollState::new();
        compact_state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let (compact, _) = render_root(
            ScrollBar::vertical(compact_state)
                .theme(DefaultTheme::compact())
                .name("Compact scroll bar"),
        );

        let touch_state = ScrollState::new();
        touch_state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let (touch, _) = render_root(
            ScrollBar::vertical(touch_state)
                .theme(DefaultTheme::touch())
                .name("Touch scroll bar"),
        );

        assert_eq!(
            compact.frame.viewport.width,
            DefaultTheme::compact().metrics.scroll_bar_thickness
        );
        assert_eq!(
            touch.frame.viewport.width,
            DefaultTheme::touch().metrics.scroll_bar_thickness
        );
        assert!(touch.frame.viewport.width > compact.frame.viewport.width);

        let override_state = ScrollState::new();
        override_state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let (overridden, _) = render_root(
            ScrollBar::vertical(override_state)
                .theme(DefaultTheme::touch())
                .width(9.0),
        );
        assert_eq!(overridden.frame.viewport.width, 9.0);
    }

    #[test]
    fn scroll_bar_theme_when_reads_current_theme() {
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let theme = Rc::new(RefCell::new(DefaultTheme::touch()));
        let theme_reader = Rc::clone(&theme);
        let (output, _) = render_root(
            ScrollBar::vertical(state)
                .theme_when(move || *theme_reader.borrow())
                .name("Themed scroll bar"),
        );

        assert_eq!(
            output.frame.viewport.width,
            DefaultTheme::touch().metrics.scroll_bar_thickness
        );
    }

    #[test]
    fn overlay_scroll_bar_expands_only_for_hover_capable_pointers() {
        let theme = DefaultTheme::default();
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let (mut runtime, window_id) = build_runtime(
            ScrollBar::vertical(state)
                .theme(theme)
                .name("Overlay scroll bar")
                .overlay(),
        );

        let idle = runtime.render(window_id).expect("render should succeed");
        let bounds = idle
            .semantics
            .iter()
            .find(|node| node.name.as_deref() == Some("Overlay scroll bar"))
            .expect("scroll bar semantics present")
            .bounds;
        let idle_width =
            super::OVERLAY_SCROLL_BAR_IDLE_THICKNESS.min(theme.metrics.scroll_bar_thickness);
        let idle_paths = solid_fill_path_bounds(&idle);
        assert_eq!(bounds.width(), theme.metrics.scroll_bar_thickness);
        assert_eq!(idle_paths.len(), 2);
        assert!(
            idle_paths
                .iter()
                .all(|path| (path.width() - idle_width).abs() <= f32::EPSILON)
        );

        let point = Point::new(bounds.x() + bounds.width() * 0.5, bounds.y() + 8.0);
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, point);
        wheel.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, 24.0)));
        runtime
            .handle_event(window_id, Event::Pointer(wheel))
            .expect("wheel event should be handled");
        let after_wheel = runtime.render(window_id).expect("render should succeed");
        assert!(
            solid_fill_path_bounds(&after_wheel)
                .iter()
                .all(|path| (path.width() - idle_width).abs() <= f32::EPSILON)
        );

        runtime
            .handle_event(
                window_id,
                Event::Pointer(touch_pointer(
                    PointerEventKind::Move,
                    7,
                    point,
                    Vector::ZERO,
                )),
            )
            .expect("touch move should be handled");
        let after_touch = runtime.render(window_id).expect("render should succeed");
        assert!(
            solid_fill_path_bounds(&after_touch)
                .iter()
                .all(|path| (path.width() - idle_width).abs() <= f32::EPSILON)
        );

        runtime
            .handle_event(
                window_id,
                Event::Pointer(PointerEvent::new(PointerEventKind::Move, point)),
            )
            .expect("mouse hover should be handled");
        runtime.tick(theme.motion.hover_duration());
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let hovered = runtime.render(window_id).expect("render should succeed");
        assert!(solid_fill_path_bounds(&hovered).iter().all(|path| {
            (path.width() - theme.metrics.scroll_bar_thickness).abs() <= f32::EPSILON
        }));
    }

    #[test]
    fn scroll_bar_hover_and_drag_use_theme_motion() {
        let theme = DefaultTheme::default();
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let point = Point::new(theme.metrics.scroll_bar_thickness * 0.5, 8.0);
        let expected_hover = theme.palette.border_strong.with_alpha(0.95);
        let expected_drag = theme.palette.text_muted.with_alpha(0.95);
        let (mut runtime, window_id) =
            build_runtime(ScrollBar::vertical(state).theme(theme).name("Scroll bar"));

        let _ = runtime.render(window_id).expect("render should succeed");
        runtime
            .handle_event(
                window_id,
                Event::Pointer(PointerEvent::new(PointerEventKind::Move, point)),
            )
            .expect("hover event should be handled");

        runtime.tick(theme.motion.hover_duration() * 0.5);
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let mid_hover = runtime.render(window_id).expect("render should succeed");
        assert!(!solid_fill_colors(&mid_hover).contains(&expected_hover));

        runtime.tick(theme.motion.hover_duration());
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let settled_hover = runtime.render(window_id).expect("render should succeed");
        assert!(solid_fill_colors(&settled_hover).contains(&expected_hover));

        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("drag event should be handled");

        runtime.tick(theme.motion.hover_duration() + theme.motion.press_duration() * 0.5);
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let mid_drag = runtime.render(window_id).expect("render should succeed");
        assert!(!solid_fill_colors(&mid_drag).contains(&expected_drag));

        runtime.tick(theme.motion.hover_duration() + theme.motion.press_duration());
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let settled_drag = runtime.render(window_id).expect("render should succeed");
        assert!(solid_fill_colors(&settled_drag).contains(&expected_drag));
    }

    #[test]
    fn scroll_bar_paints_the_colors_set_on_it_in_each_state() {
        let theme = DefaultTheme::default();
        let colors = ScrollBarColors {
            track: Some(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            thumb: Some(Color::rgba(0.0, 1.0, 0.0, 1.0)),
            thumb_hover: Some(Color::rgba(0.0, 0.0, 1.0, 1.0)),
            thumb_active: Some(Color::rgba(1.0, 1.0, 0.0, 1.0)),
            border: None,
        };
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let point = Point::new(theme.metrics.scroll_bar_thickness * 0.5, 8.0);
        let (mut runtime, window_id) = build_runtime(
            ScrollBar::vertical(state)
                .theme(theme)
                .colors(colors)
                .name("Scroll bar"),
        );

        // A bar in a gutter draws its track at 0.7 and its thumb at 0.95.
        let rest = solid_fill_colors(&runtime.render(window_id).expect("render should succeed"));
        assert!(rest.contains(&Color::rgba(1.0, 0.0, 0.0, 0.7)), "{rest:?}");
        assert!(rest.contains(&Color::rgba(0.0, 1.0, 0.0, 0.95)), "{rest:?}");
        // The roles those colors stand in for are not painted.
        assert!(!rest.contains(&theme.palette.control_active.with_alpha(0.7)));
        assert!(!rest.contains(&theme.palette.placeholder.with_alpha(0.95)));

        runtime
            .handle_event(
                window_id,
                Event::Pointer(PointerEvent::new(PointerEventKind::Move, point)),
            )
            .expect("hover event should be handled");
        runtime.tick(theme.motion.hover_duration());
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let hovered = solid_fill_colors(&runtime.render(window_id).expect("render should succeed"));
        assert!(
            hovered.contains(&Color::rgba(0.0, 0.0, 1.0, 0.95)),
            "{hovered:?}"
        );

        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("drag event should be handled");
        runtime.tick(theme.motion.hover_duration() + theme.motion.press_duration());
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let dragged = solid_fill_colors(&runtime.render(window_id).expect("render should succeed"));
        assert!(
            dragged.contains(&Color::rgba(1.0, 1.0, 0.0, 0.95)),
            "{dragged:?}"
        );
    }

    #[test]
    fn scroll_bar_color_alpha_scales_the_opacity_of_its_part() {
        let theme = DefaultTheme::default();
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let (output, _) = render_root(ScrollBar::vertical(state).theme(theme).colors(
            ScrollBarColors {
                track: Some(Color::TRANSPARENT),
                thumb: Some(Color::rgba(0.0, 1.0, 0.0, 0.5)),
                ..ScrollBarColors::default()
            },
        ));
        let fills = solid_fill_colors(&output);

        // Half of the thumb's 0.95, and nothing of the track's 0.7.
        assert!(
            fills.contains(&Color::rgba(0.0, 1.0, 0.0, 0.95 * 0.5)),
            "{fills:?}"
        );
        assert!(
            fills.iter().all(|color| (color.alpha - 0.7).abs() > 0.01),
            "a transparent track stays transparent: {fills:?}"
        );
    }

    #[test]
    fn scroll_views_hand_their_scroll_bar_colors_to_their_bars() {
        fn in_viewport(view: impl Widget + 'static) -> SizedBox {
            SizedBox::new().size(Size::new(120.0, 100.0)).child(view)
        }
        fn tall() -> SizedBox {
            SizedBox::new().width(80.0).height(2000.0)
        }
        fn rows() -> VirtualScrollView {
            (0..40).fold(VirtualScrollView::new(), |view, _| {
                view.with_child(SizedBox::new().height(40.0))
            })
        }
        let thumb = Color::rgba(0.0, 1.0, 0.0, 1.0);
        let colors = ScrollBarColors {
            thumb: Some(thumb),
            ..ScrollBarColors::default()
        };
        let paints_thumb = |root: SizedBox| {
            let (output, _) = render_root(root);
            solid_fill_colors(&output)
                .iter()
                .any(|color| color.with_alpha(1.0) == thumb)
        };

        assert!(
            !paints_thumb(in_viewport(ScrollView::vertical(tall()))),
            "no bar paints that color by itself"
        );
        assert!(paints_thumb(in_viewport(
            ScrollView::vertical(tall()).scroll_bar_colors(colors)
        )));
        assert!(paints_thumb(in_viewport(
            ScrollView::vertical(tall()).scroll_bar_colors_with_theme(move |_| colors)
        )));
        assert!(paints_thumb(in_viewport(rows().scroll_bar_colors(colors))));
        assert!(paints_thumb(in_viewport(
            rows().scroll_bar_colors_with_theme(move |_| colors)
        )));
    }

    #[test]
    fn scroll_bar_focus_stroke_uses_theme_motion() {
        let theme = DefaultTheme::default();
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Vertical,
            Size::new(80.0, 40.0),
            Size::new(80.0, 120.0),
        );
        let point = Point::new(theme.metrics.scroll_bar_thickness * 0.5, 8.0);
        let (mut runtime, window_id) =
            build_runtime(ScrollBar::vertical(state).theme(theme).name("Scroll bar"));

        let _ = runtime.render(window_id).expect("render should succeed");
        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("focus event should be handled");
        let _ = runtime.render(window_id).expect("render should succeed");

        runtime.tick(theme.motion.focus_duration() * 0.5);
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let mid_focus = runtime.render(window_id).expect("render should succeed");
        assert!(
            !contains_approx_color(&solid_stroke_colors(&mid_focus), theme.palette.focus_ring),
            "scroll bar focus stroke should not snap to the settled focus color"
        );

        runtime.tick(theme.motion.focus_duration() + 0.01);
        assert_eq!(handle_ready_events(&mut runtime), 0);
        let settled_focus = runtime.render(window_id).expect("render should succeed");
        let settled_strokes = solid_stroke_colors(&settled_focus);
        assert!(
            contains_approx_color(&settled_strokes, theme.palette.focus_ring),
            "scroll bar focus stroke should settle to the theme focus color; strokes={settled_strokes:?}"
        );
    }

    #[test]
    fn scroll_view_focus_keeps_viewport_chrome_neutral() {
        let theme = DefaultTheme::default();
        let point = Point::new(20.0, 20.0);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                ScrollView::vertical(FixedBox::new(
                    Size::new(80.0, 120.0),
                    Color::rgba(0.2, 0.3, 0.7, 1.0),
                ))
                .theme(theme),
            ),
        );

        let _ = runtime.render(window_id).expect("render should succeed");
        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("focus event should be handled");

        let focused = runtime.render(window_id).expect("render should succeed");
        let focused_strokes = solid_stroke_colors(&focused);
        assert!(
            !contains_approx_color(&focused_strokes, theme.palette.focus_ring),
            "scroll view focus should not paint an activation ring; strokes={focused_strokes:?}"
        );
    }

    #[test]
    fn virtual_scroll_view_focus_keeps_viewport_chrome_neutral() {
        let theme = DefaultTheme::default();
        let point = Point::new(20.0, 20.0);
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new().size(Size::new(80.0, 40.0)).child(
                VirtualScrollView::new()
                    .theme(theme)
                    .with_child(FixedBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.3, 0.4, 0.8, 1.0),
                    ))
                    .with_child(FixedBox::new(
                        Size::new(80.0, 30.0),
                        Color::rgba(0.4, 0.5, 0.9, 1.0),
                    )),
            ),
        );

        let _ = runtime.render(window_id).expect("render should succeed");
        let mut down = PointerEvent::new(PointerEventKind::Down, point);
        down.pointer_id = 1;
        down.button = Some(PointerButton::Primary);
        down.buttons = PointerButtons::new(1);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .expect("focus event should be handled");

        let focused = runtime.render(window_id).expect("render should succeed");
        let focused_strokes = solid_stroke_colors(&focused);
        assert!(
            !contains_approx_color(&focused_strokes, theme.palette.focus_ring),
            "virtual scroll view focus should not paint an activation ring; strokes={focused_strokes:?}"
        );
    }

    #[test]
    fn scroll_bar_pointer_input_moves_bound_scroll_view() {
        let state = ScrollState::new();
        let (mut runtime, window_id) = build_runtime(
            SizedBox::new()
                .size(Size::new(92.0, 40.0))
                .child(ScrollBarHost::new(
                    ScrollView::vertical(FixedBox::new(
                        Size::new(80.0, 120.0),
                        Color::rgba(0.2, 0.3, 0.7, 1.0),
                    ))
                    .state(state.clone())
                    .scroll_bars(false),
                    ScrollBar::vertical(state),
                )),
        );

        let _ = runtime.render(window_id).unwrap();
        let mut down = PointerEvent::new(PointerEventKind::Down, Point::new(86.0, 36.0));
        down.button = Some(PointerButton::Primary);
        runtime
            .handle_event(window_id, Event::Pointer(down))
            .unwrap();
        let mut up = PointerEvent::new(PointerEventKind::Up, Point::new(86.0, 36.0));
        up.button = Some(PointerButton::Primary);
        runtime.handle_event(window_id, Event::Pointer(up)).unwrap();

        let _ = runtime.render(window_id).unwrap();
        let graph = runtime.widget_graph(window_id).unwrap();

        let content = scroll_view_content_with_height(&graph, 120.0);
        let scroll_view = parent_node(&graph, content);
        assert_eq!(
            content.bounds,
            Rect::new(0.0, -80.0, scroll_view.bounds.width(), 120.0)
        );
    }
}

#[cfg(test)]
mod theme_scope_tests {
    use sui_core::Size;

    use sui_reactive::Signal;

    use super::{
        ScrollAxes, ScrollBar, ScrollBarColors, ScrollState, ScrollView, SizedBox,
        VirtualScrollView,
    };
    use crate::theme_scope_testing::{assert_follows_theme_scope, assert_paints_like_after};
    use crate::{DefaultTheme, ThemeScope};

    /// A scroll state whose content is three times the height and width of
    /// its viewport, so a bar bound to it paints a thumb.
    fn overflowing_state() -> ScrollState {
        let state = ScrollState::new();
        state.sync_metrics(
            ScrollAxes::Both,
            Size::new(80.0, 40.0),
            Size::new(240.0, 120.0),
        );
        state
    }

    #[test]
    fn scroll_bars_take_the_theme_of_their_scope() {
        assert_follows_theme_scope(
            || ScrollBar::vertical(overflowing_state()).name("Vertical"),
            ScrollBar::theme,
        );
        assert_follows_theme_scope(
            || ScrollBar::horizontal(overflowing_state()).name("Horizontal"),
            ScrollBar::theme,
        );
    }

    #[test]
    fn scroll_bar_colors_made_from_the_theme_follow_the_scope() {
        fn accent_thumb(theme: &DefaultTheme) -> ScrollBarColors {
            ScrollBarColors {
                thumb: Some(theme.palette.accent),
                ..ScrollBarColors::default()
            }
        }
        let dark = DefaultTheme::dark();
        let theme = Signal::new(DefaultTheme::default());
        let change = theme.clone();
        assert_paints_like_after(
            "a bar whose colors are made from the theme, after the theme changed",
            ThemeScope::new(
                theme,
                ScrollBar::vertical(overflowing_state())
                    .name("Vertical")
                    .colors_with_theme(accent_thumb),
            ),
            move || {
                change.set(dark);
            },
            ThemeScope::fixed(
                dark,
                ScrollBar::vertical(overflowing_state())
                    .name("Vertical")
                    .colors(accent_thumb(&dark)),
            ),
        );
        let theme = Signal::new(DefaultTheme::default());
        let change = theme.clone();
        assert_paints_like_after(
            "a view whose bar colors are made from the theme, after the theme changed",
            ThemeScope::new(
                theme,
                ScrollView::new(SizedBox::new().width(200.0).height(2000.0))
                    .scroll_bar_colors_with_theme(accent_thumb),
            ),
            move || {
                change.set(dark);
            },
            ThemeScope::fixed(
                dark,
                ScrollView::new(SizedBox::new().width(200.0).height(2000.0))
                    .scroll_bar_colors(accent_thumb(&dark)),
            ),
        );
    }

    #[test]
    fn scroll_views_and_their_bars_take_the_theme_of_their_scope() {
        assert_follows_theme_scope(
            || ScrollView::new(SizedBox::new().width(200.0).height(2000.0)),
            ScrollView::theme,
        );
        assert_follows_theme_scope(
            || ScrollView::both(SizedBox::new().width(2000.0).height(2000.0)),
            ScrollView::theme,
        );
    }

    #[test]
    fn virtual_scroll_views_and_their_bar_take_the_theme_of_their_scope() {
        assert_follows_theme_scope(
            || {
                (0..40).fold(VirtualScrollView::new().gap(4.0), |view, _| {
                    view.with_child(SizedBox::new().height(40.0))
                })
            },
            VirtualScrollView::theme,
        );
    }
}
