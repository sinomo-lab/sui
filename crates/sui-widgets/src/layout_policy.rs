use sui_animation::{AnimationSpec, Easing};
use sui_core::{
    InvalidationKind, Point, Rect, SafeAreaInsets, SemanticsNode, SemanticsRole, Size, Vector,
};
use sui_layout::{
    Alignment, Axis, Constraints, GridItem, GridLayout, GridPlacement, GridStyle, GridTrack,
    Padding, grid_cell_widths, grid_layout,
};
use sui_runtime::{
    ArrangeCtx, LayerOptions, MeasureCtx, Motion, PaintBoundaryMode, PaintCtx, SemanticsCtx,
    SingleChild, Widget, WidgetChildren, WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_scene::{LayerCompositionMode, LayerProperties};

use crate::containers::paint_children;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridCell {
    pub placement: GridPlacement,
    pub horizontal_alignment: Alignment,
    pub vertical_alignment: Alignment,
}

impl GridCell {
    pub const fn new(row: usize, column: usize) -> Self {
        Self {
            placement: GridPlacement::new(row, column),
            horizontal_alignment: Alignment::Stretch,
            vertical_alignment: Alignment::Stretch,
        }
    }

    pub const fn span(mut self, rows: usize, columns: usize) -> Self {
        self.placement = self.placement.span(rows, columns);
        self
    }

    pub const fn align(mut self, horizontal: Alignment, vertical: Alignment) -> Self {
        self.horizontal_alignment = horizontal;
        self.vertical_alignment = vertical;
        self
    }
}

/// Retained explicit grid container backed by the renderer-independent
/// `sui-layout` track solver.
pub struct Grid {
    style: GridStyle,
    cells: Vec<GridCell>,
    children: WidgetChildren,
    layout: GridLayout,
    name: Option<String>,
    natural_cell_widths: bool,
    viewport_paint: bool,
}

impl Grid {
    pub fn new(columns: impl IntoIterator<Item = GridTrack>) -> Self {
        Self {
            style: GridStyle::new(columns),
            cells: Vec::new(),
            children: WidgetChildren::new(),
            layout: grid_layout(&GridStyle::default(), &[], Constraints::default()),
            name: None,
            natural_cell_widths: false,
            viewport_paint: true,
        }
    }

    /// Measure each cell once at its natural width, without reflowing
    /// children to the resolved columns. Useful for unbreakable content
    /// such as horizontal groups of controls. A fixed or capped column
    /// narrower than its content may overflow. Leave this off for text
    /// that should wrap to the available width.
    pub fn natural_cell_widths(mut self, enabled: bool) -> Self {
        self.natural_cell_widths = enabled;
        self
    }

    /// Skip offscreen paint by default. Pass false to keep offscreen
    /// commands for this entire subtree. Layout, input and accessibility
    /// always cover the full set of children.
    pub fn viewport_paint(mut self, enabled: bool) -> Self {
        self.viewport_paint = enabled;
        self
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = GridTrack>) -> Self {
        self.style = self.style.rows(rows);
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.style = self.style.gap(gap);
        self
    }

    pub fn column_gap(mut self, gap: f32) -> Self {
        self.style = self.style.column_gap(gap);
        self
    }

    pub fn row_gap(mut self, gap: f32) -> Self {
        self.style = self.style.row_gap(gap);
        self
    }

    pub fn with_child<W>(mut self, child: W) -> Self
    where
        W: Widget + 'static,
    {
        let columns = self.style.columns.len().max(1);
        let index = self.children.len();
        self.children.push(child);
        self.cells
            .push(GridCell::new(index / columns, index % columns));
        self
    }

    pub fn with_cell<W>(mut self, cell: GridCell, child: W) -> Self
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.cells.push(cell);
        self
    }

    pub fn push<W>(&mut self, child: W)
    where
        W: Widget + 'static,
    {
        let columns = self.style.columns.len().max(1);
        let index = self.children.len();
        self.children.push(child);
        self.cells
            .push(GridCell::new(index / columns, index % columns));
    }

    pub fn push_cell<W>(&mut self, cell: GridCell, child: W)
    where
        W: Widget + 'static,
    {
        self.children.push(child);
        self.cells.push(cell);
    }

    pub fn layout(&self) -> &GridLayout {
        &self.layout
    }

    fn measure_layout(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        size_only: bool,
    ) -> GridLayout {
        let children = self.children.as_mut_slice();
        let mut items = Vec::with_capacity(children.len());
        let mut resolve_widths = false;
        for (cell, child) in self.cells.iter().zip(children.iter_mut()) {
            let known_width = if self.natural_cell_widths {
                Some(f32::INFINITY)
            } else {
                self.style.fixed_cell_width(cell.placement)
            };
            if let Some(width) = known_width {
                let available = Constraints::new(Size::ZERO, Size::new(width, f32::INFINITY));
                let size = if size_only {
                    child.probe_measure(ctx, available)
                } else {
                    child.measure(ctx, available)
                };
                items.push(
                    GridItem::new(cell.placement, size)
                        .align(cell.horizontal_alignment, cell.vertical_alignment),
                );
                continue;
            }
            resolve_widths = true;
            let natural = child.probe_measure(ctx, Constraints::UNBOUNDED);
            let intrinsic = child.intrinsic_size(ctx, Axis::Horizontal, natural.height);
            items.push(
                GridItem::new(cell.placement, natural)
                    .minimum_size(Size::new(intrinsic.minimum, natural.height))
                    .align(cell.horizontal_alignment, cell.vertical_alignment),
            );
        }

        if !resolve_widths {
            return grid_layout(&self.style, &items, constraints);
        }
        let widths = grid_cell_widths(&self.style, &items, constraints);
        for ((child, item), width) in children.iter_mut().zip(&mut items).zip(widths) {
            if self.style.fixed_cell_width(item.placement).is_some() {
                continue;
            }
            let resolved = Constraints::new(Size::ZERO, Size::new(width, f32::INFINITY));
            let size = if size_only {
                child.probe_measure(ctx, resolved)
            } else {
                child.measure(ctx, resolved)
            };
            *item = GridItem::new(item.placement, size)
                .minimum_size(Size::new(item.minimum_size.width, size.height))
                .align(item.horizontal_alignment, item.vertical_alignment);
        }
        grid_layout(&self.style, &items, constraints)
    }
}

impl Widget for Grid {
    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_layout(ctx, constraints, true).size
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.layout = self.measure_layout(ctx, constraints, false);
        self.layout.size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let translation = bounds.origin.to_vector();
        for (index, item) in self.layout.items.iter().enumerate() {
            self.children
                .arrange_child(index, ctx, item.rect.translate(translation));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        paint_children(&self.children, ctx, self.viewport_paint);
    }

    fn can_skip_paint(&self, _: Rect, _: Rect, _: &PaintCtx) -> bool {
        self.viewport_paint
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(name) = &self.name {
            let mut node = SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            );
            node.name = Some(name.clone());
            ctx.push(node);
        }
        self.children.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.children.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.children.visit_children_mut(visitor);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AspectRatioFit {
    #[default]
    Contain,
    Cover,
}

/// Constrains one retained child to an aspect ratio without specializing it as
/// an image or media widget.
pub struct AspectRatio {
    ratio: f32,
    fit: AspectRatioFit,
    alignment: (Alignment, Alignment),
    child: SingleChild,
}

impl AspectRatio {
    pub fn new<W>(ratio: f32, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            ratio: normalize_ratio(ratio),
            fit: AspectRatioFit::Contain,
            alignment: (Alignment::Center, Alignment::Center),
            child: SingleChild::new(child),
        }
    }

    pub fn fit(mut self, fit: AspectRatioFit) -> Self {
        self.fit = fit;
        self
    }

    pub fn align(mut self, horizontal: Alignment, vertical: Alignment) -> Self {
        self.alignment = (horizontal, vertical);
        self
    }

    pub fn ratio(mut self, ratio: f32) -> Self {
        self.ratio = normalize_ratio(ratio);
        self
    }

    fn child_rect(&self, bounds: Rect) -> Rect {
        let size = aspect_size(bounds.size, self.ratio, self.fit);
        let x = aligned_start(self.alignment.0, bounds.x(), bounds.width(), size.width);
        let y = aligned_start(self.alignment.1, bounds.y(), bounds.height(), size.height);
        Rect::new(x, y, size.width, size.height)
    }
}

impl Widget for AspectRatio {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let natural = self.child.measure(ctx, constraints.loosen());
        let desired = if natural.width > 0.0 || natural.height > 0.0 {
            aspect_size(natural, self.ratio, AspectRatioFit::Contain)
        } else {
            Size::ZERO
        };
        constraints.clamp(desired)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, self.child_rect(bounds));
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if self.fit == AspectRatioFit::Cover {
            ctx.push_clip_rect(ctx.bounds());
            self.child.paint(ctx);
            ctx.pop_clip();
        } else {
            self.child.paint(ctx);
        }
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

fn normalize_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.max(0.01)
    } else {
        1.0
    }
}

fn aspect_size(available: Size, ratio: f32, fit: AspectRatioFit) -> Size {
    let width = available.width.max(0.0);
    let height = available.height.max(0.0);
    if width == 0.0 || height == 0.0 {
        return if width > 0.0 {
            Size::new(width, width / ratio)
        } else if height > 0.0 {
            Size::new(height * ratio, height)
        } else {
            Size::ZERO
        };
    }
    let available_ratio = width / height;
    let use_width = match fit {
        AspectRatioFit::Contain => available_ratio <= ratio,
        AspectRatioFit::Cover => available_ratio >= ratio,
    };
    if use_width {
        Size::new(width, width / ratio)
    } else {
        Size::new(height * ratio, height)
    }
}

/// Selects which edges of [`SafeArea`] consume the platform-provided insets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeAreaEdges(u8);

impl SafeAreaEdges {
    pub const NONE: Self = Self(0);
    pub const LEFT: Self = Self(1 << 0);
    pub const TOP: Self = Self(1 << 1);
    pub const RIGHT: Self = Self(1 << 2);
    pub const BOTTOM: Self = Self(1 << 3);
    pub const HORIZONTAL: Self = Self(Self::LEFT.0 | Self::RIGHT.0);
    pub const VERTICAL: Self = Self(Self::TOP.0 | Self::BOTTOM.0);
    pub const ALL: Self = Self(Self::HORIZONTAL.0 | Self::VERTICAL.0);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, edge: Self) -> bool {
        self.0 & edge.0 == edge.0
    }
}

impl Default for SafeAreaEdges {
    fn default() -> Self {
        Self::ALL
    }
}

/// Insets one retained child by the current window's safe area.
///
/// Insets enter through `DpiInfo`, so a platform adapter can update them with
/// `WindowEvent::SafeAreaChanged` without rebuilding the widget tree.
pub struct SafeArea {
    edges: SafeAreaEdges,
    minimum: SafeAreaInsets,
    child: SingleChild,
}

impl SafeArea {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            edges: SafeAreaEdges::ALL,
            minimum: SafeAreaInsets::ZERO,
            child: SingleChild::new(child),
        }
    }

    pub fn edges(mut self, edges: SafeAreaEdges) -> Self {
        self.edges = edges;
        self
    }

    /// Guarantee at least these logical insets, even when the platform reports
    /// smaller values or no safe area.
    pub fn minimum(mut self, minimum: SafeAreaInsets) -> Self {
        self.minimum = minimum.normalized();
        self
    }

    fn resolved_insets(&self, platform: SafeAreaInsets) -> Padding {
        let platform = platform.normalized();
        Padding {
            left: if self.edges.contains(SafeAreaEdges::LEFT) {
                platform.left.max(self.minimum.left)
            } else {
                0.0
            },
            top: if self.edges.contains(SafeAreaEdges::TOP) {
                platform.top.max(self.minimum.top)
            } else {
                0.0
            },
            right: if self.edges.contains(SafeAreaEdges::RIGHT) {
                platform.right.max(self.minimum.right)
            } else {
                0.0
            },
            bottom: if self.edges.contains(SafeAreaEdges::BOTTOM) {
                platform.bottom.max(self.minimum.bottom)
            } else {
                0.0
            },
        }
    }
}

impl Widget for SafeArea {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let insets = self.resolved_insets(ctx.dpi().safe_area);
        let child_size = self.child.measure(
            ctx,
            Constraints::new(insets.inset(constraints.min), insets.inset(constraints.max)),
        );
        constraints.clamp(Size::new(
            child_size.width + insets.left + insets.right,
            child_size.height + insets.top + insets.bottom,
        ))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let insets = self.resolved_insets(ctx.dpi().safe_area);
        self.child.arrange(
            ctx,
            Rect::from_origin_size(
                bounds.origin + insets.offset().to_vector(),
                insets.inset(bounds.size),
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

/// Animates a retained subtree from its previous arranged origin to its new
/// origin while layout itself immediately settles at the destination.
///
/// Because the child pod is retained, focus, scroll position, editor state,
/// and keyed reconciliation identity survive the structural layout update.
pub struct LayoutTransition {
    child: SingleChild,
    duration: f64,
    easing: Easing,
    destination: Option<Point>,
    /// How far the child is presented from where it was last arranged; it
    /// glides to zero after each move.
    offset: Motion<Vector>,
}

impl LayoutTransition {
    pub fn new<W>(child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            child: SingleChild::new(child),
            duration: 0.18,
            easing: Easing::EaseOut,
            destination: None,
            offset: Motion::new(Vector::ZERO)
                .invalidating(InvalidationKind::Transform)
                .movement(),
        }
    }

    pub fn duration(mut self, duration: f64) -> Self {
        self.duration = duration.max(0.0);
        self
    }

    pub fn easing(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }
}

impl Widget for LayoutTransition {
    fn depends_on_global_position(&self) -> bool {
        // A new destination starts the compositor animation.
        true
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if let Some(previous_destination) = self.destination
            && previous_destination != bounds.origin
        {
            // Keep the child where it is on screen, then glide it into its
            // new place. The runtime moves the layer; nothing repaints.
            let visual_origin = previous_destination + self.offset.get(ctx);
            self.offset.jump_to(visual_origin - bounds.origin);
            ctx.animate(
                &mut self.offset,
                Vector::ZERO,
                AnimationSpec::tween(self.duration, self.easing),
            );
            ctx.request_transform();
        }
        self.destination = Some(bounds.origin);
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: LayerCompositionMode::Normal,
        }
    }

    fn layer_properties_at(&self, frame_time: f64) -> LayerProperties {
        LayerProperties::default().with_translation(self.offset.at(frame_time))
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

fn aligned_start(alignment: Alignment, start: f32, available: f32, child: f32) -> f32 {
    match alignment {
        Alignment::Start | Alignment::Stretch | Alignment::Baseline => start,
        Alignment::Center => start + (available - child) * 0.5,
        Alignment::End => start + available - child,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sui_core::{Color, DpiInfo, Event, WindowEvent, WindowId};
    use sui_reactive::Signal;
    use sui_runtime::{Application, WidgetPod, WindowBuilder};

    struct Fixed(Size);

    impl Widget for Fixed {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(self.0)
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_bounds(Color::WHITE);
        }

        fn intrinsic_size(
            &mut self,
            _ctx: &mut MeasureCtx,
            axis: Axis,
            _available_cross: f32,
        ) -> sui_layout::IntrinsicSize {
            let natural = match axis {
                Axis::Horizontal => self.0.width,
                Axis::Vertical => self.0.height,
            };
            sui_layout::IntrinsicSize::new(0.0, natural)
        }
    }

    fn viewport_runtime(
        size: Size,
        root: impl Widget + 'static,
    ) -> (sui_runtime::Runtime, WindowId) {
        let mut rt = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let id = rt.window_ids()[0];
        rt.handle_event(id, Event::Window(WindowEvent::Resized(size)))
            .unwrap();
        (rt, id)
    }

    fn painted_labels(output: &sui_runtime::RenderOutput) -> Vec<String> {
        let mut labels = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let sui_scene::SceneCommand::DrawShapedText(run) = command {
                let layout = run.resolve(&output.frame.text_layout_registry).unwrap();
                labels.push(layout.text().to_string());
            }
        });
        labels
    }

    #[test]
    fn viewport_paint_skips_whole_groups_but_keeps_signals_and_semantics() {
        use crate::{Button, Label, Stack};
        let value = Signal::new(String::from("old"));
        let root = Grid::new([GridTrack::Fixed(160.0), GridTrack::Fixed(220.0)])
            .with_child(Label::new("first"))
            .with_child(
                Stack::horizontal()
                    .with_child(Label::new("").text_from(value.clone()))
                    .with_child(Button::new("action")),
            );
        let (mut rt, id) = viewport_runtime(Size::new(90.0, 80.0), root);
        let first = rt.render(id).unwrap();
        assert_eq!(painted_labels(&first), ["first"]);
        value.set("new".into());
        assert!(rt.needs_render(id).unwrap());
        let updated = rt.render(id).unwrap();
        assert_eq!(painted_labels(&updated), ["first"]);
        let hidden = updated
            .semantics
            .iter()
            .find(|n| n.name.as_deref() == Some("new"))
            .unwrap();
        assert!(hidden.bounds.x() >= 160.0);
        rt.handle_event(
            id,
            Event::Window(WindowEvent::Resized(Size::new(380.0, 80.0))),
        )
        .unwrap();
        let wide = rt.render(id).unwrap();
        assert_eq!(painted_labels(&wide), ["first", "new", "action"]);
        assert!(wide.semantics.iter().any(|n| n.id == hidden.id));
    }

    #[test]
    fn viewport_paint_keeps_callbacks_and_overhanging_controls() {
        use crate::{Button, Label};
        let root = Grid::new([GridTrack::Fixed(160.0); 2])
            .with_child(Label::new("visible"))
            .with_child(Button::new("overflow").padding(Padding {
                left: -280.0,
                ..Padding::ZERO
            }))
            .with_cell(
                GridCell::new(1, 1),
                Label::new("read").text_when(|| "callback".into()),
            )
            .with_cell(GridCell::new(2, 1), Button::primary("glow"));
        let (mut rt, id) = viewport_runtime(Size::new(120.0, 140.0), root);
        assert_eq!(
            painted_labels(&rt.render(id).unwrap()),
            ["visible", "overflow", "callback", "glow"]
        );
    }

    #[test]
    fn viewport_paint_preserves_text_ink_above_a_short_cell() {
        use crate::Label;
        for text in ["M", "M שלום مرحبا 01"] {
            let root = Grid::new([GridTrack::Fixed(900.0)])
                .rows([GridTrack::Fixed(56.0), GridTrack::Fixed(12.0)])
                .with_cell(
                    GridCell::new(1, 0),
                    Label::new(text).font_size(96.0).line_height(12.0),
                );
            let (mut rt, id) = viewport_runtime(Size::new(900.0, 50.0), root);
            let output = rt.render(id).unwrap();
            let label = output
                .semantics
                .iter()
                .find(|node| node.name.as_deref() == Some(text))
                .unwrap();
            assert_eq!(label.bounds.y(), 56.0);
            assert!(output.frame.scene.commands().iter().any(|cmd| {
                matches!(cmd, sui_scene::SceneCommand::DrawShapedText(t) if t.translated_bounds().y() < 50.0)
            }));
        }
    }

    #[test]
    fn viewport_paint_is_automatic_and_keeps_independent_layers() {
        use sui_runtime::PaintBoundaryMode;
        struct Tile(bool);
        impl Widget for Tile {
            fn measure(&mut self, _: &mut MeasureCtx, limits: Constraints) -> Size {
                limits.clamp(Size::new(64.0, 32.0))
            }
            fn layer_options(&self) -> LayerOptions {
                if self.0 {
                    LayerOptions {
                        paint_boundary: PaintBoundaryMode::Explicit,
                        ..Default::default()
                    }
                } else {
                    LayerOptions::default()
                }
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                ctx.fill_bounds(Color::WHITE);
            }
        }
        for cull in [false, true] {
            let mut grid = Grid::new([GridTrack::Fixed(80.0); 4])
                .with_child(Tile(false))
                .with_child(Tile(false))
                .with_child(Tile(true))
                .with_child(Fixed(Size::new(64.0, 32.0)));
            if !cull {
                grid = grid.viewport_paint(false);
            }
            let (mut rt, id) = viewport_runtime(Size::new(64.0, 40.0), grid);
            let output = rt.render(id).unwrap();
            let mut fills = Vec::new();
            output.frame.scene.visit_commands(&mut |cmd| {
                if let sui_scene::SceneCommand::FillRect { rect, .. } = cmd {
                    fills.push(rect.x());
                }
            });
            if cull {
                // Keep only the visible tile and the independently movable layer.
                assert_eq!(fills, [0.0, 160.0]);
            } else {
                assert_eq!(fills, [0.0, 80.0, 160.0, 240.0]);
            }
        }
    }

    #[test]
    fn full_paint_is_inherited_by_independently_repainted_scroll_layers() {
        use crate::{Label, ScrollView, Stack};
        use sui_core::{PointerEvent, PointerEventKind, ScrollDelta};
        let rows = Stack::vertical()
            .gap(120.)
            .with_child(Label::new("first"))
            .with_child(Label::new("last"));
        let root = Stack::vertical().viewport_paint(false).with_child(
            crate::SizedBox::new()
                .size(Size::new(120., 40.))
                .child(ScrollView::vertical(rows).scroll_bars(false)),
        );
        let (mut runtime, w) = viewport_runtime(Size::new(120., 40.), root);
        let before = runtime.render(w).unwrap();
        assert_eq!(painted_labels(&before), ["first", "last"]);
        let mut event = PointerEvent::new(PointerEventKind::Scroll, Point::new(12., 12.));
        event.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0., -1000.)));
        runtime.handle_event(w, Event::Pointer(event)).unwrap();
        let after = runtime.render(w).unwrap();
        assert!(
            after
                .semantics
                .iter()
                .any(|n| n.name.as_deref() == Some("first") && n.bounds.max_y() < 0.)
        );
        assert_eq!(painted_labels(&after), ["first", "last"]);
    }

    #[test]
    fn a_live_reader_under_an_ordinary_parent_is_not_frozen_by_sibling_reuse() {
        use crate::{Label, SemanticRegion, Stack};
        use std::{cell::Cell, rc::Rc};
        let name = Rc::new(Cell::new("old"));
        let observed = Signal::new(String::from("one"));
        let dynamic = SemanticRegion::new("", Label::new("inside")).name_when({
            let name = name.clone();
            move || name.get().to_owned()
        });
        let root = Stack::vertical()
            .with_child(Stack::horizontal().with_child(dynamic))
            .with_child(Label::new("").text_from(observed.clone()))
            .with_child(Label::new("a"))
            .with_child(Label::new("b"));
        let (mut runtime, w) = viewport_runtime(Size::new(200., 180.), root);
        let initial = runtime.render(w).unwrap();
        let id = initial
            .semantics
            .iter()
            .find(|n| n.name.as_deref() == Some("old"))
            .unwrap()
            .id;
        name.set("new");
        observed.set("two".to_owned());
        let changed = runtime.render(w).unwrap();
        assert!(
            changed
                .semantics
                .iter()
                .any(|n| n.id == id && n.name.as_deref() == Some("new"))
        );
    }

    #[test]
    fn viewport_paint_respects_flat_scroll_clips_and_moving_layers() {
        use crate::{Flex, Label, ScrollView, Stack};
        use sui_core::{PointerEvent, PointerEventKind, ScrollDelta};
        fn exercise(root: impl Widget + 'static, retained: bool) {
            let view = ScrollView::vertical(root).scroll_bars(false);
            let view = if retained {
                view.retain_content_layer()
            } else {
                view
            };
            let (mut rt, id) = viewport_runtime(Size::new(120.0, 40.0), view);
            for step in [0.0, -1000.0, 1000.0] {
                if step != 0.0 {
                    let mut scroll =
                        PointerEvent::new(PointerEventKind::Scroll, Point::new(10.0, 10.0));
                    scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, step)));
                    rt.handle_event(id, Event::Pointer(scroll)).unwrap();
                }
                let output = rt.render(id).unwrap();
                if retained {
                    assert_eq!(painted_labels(&output), ["first", "last"]);
                } else {
                    assert_eq!(
                        painted_labels(&output),
                        [if step < 0.0 { "last" } else { "first" }]
                    );
                }
                for name in ["first", "last"] {
                    assert!(
                        output
                            .semantics
                            .iter()
                            .any(|node| node.name.as_deref() == Some(name))
                    );
                }
            }
        }
        for retained in [false, true] {
            exercise(
                Stack::vertical()
                    .gap(100.0)
                    .with_child(Label::new("first"))
                    .with_child(Label::new("last")),
                retained,
            );
            exercise(
                Flex::vertical()
                    .gap(100.0)
                    .with_child(Label::new("first"))
                    .with_child(Label::new("last")),
                retained,
            );
        }
    }

    #[test]
    fn grid_known_widths_do_not_probe_or_skip_the_committed_measure() {
        use std::{cell::RefCell, rc::Rc};
        struct Record(Rc<RefCell<Vec<(bool, f32)>>>);
        impl Widget for Record {
            fn measure_size(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.borrow_mut().push((false, c.max.width));
                c.clamp(Size::new(80.0, 12.0))
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                self.0.borrow_mut().push((true, c.max.width));
                c.clamp(Size::new(80.0, 12.0))
            }
            fn intrinsic_size(
                &mut self,
                _: &mut MeasureCtx,
                _: Axis,
                _: f32,
            ) -> sui_layout::IntrinsicSize {
                panic!("a known-width cell has no intrinsic width query")
            }
        }
        for natural in [false, true] {
            let calls = Rc::new(RefCell::new(Vec::new()));
            let mut grid = Grid::new([
                GridTrack::Fixed(32.0),
                GridTrack::Fixed(40.0),
                GridTrack::Fraction(1.0),
            ])
            .natural_cell_widths(natural)
            .column_gap(2.0)
            .with_cell(GridCell::new(0, 0).span(1, 2), Record(calls.clone()))
            .with_cell(GridCell::new(0, 2), Fixed(Size::new(20.0, 10.0)));
            let mut ctx = MeasureCtx::with_layout(
                WindowId::new(12),
                sui_core::WidgetId::new(1),
                Rect::ZERO,
                sui_layout::LayoutContext::new(
                    DpiInfo::default(),
                    Default::default(),
                    Default::default(),
                    Default::default(),
                ),
            );
            let bounds = Constraints::tight(Size::new(120.0, 20.0));
            let probe = grid.measure_size(&mut ctx, bounds);
            assert_eq!(probe, grid.measure(&mut ctx, bounds));
            let width = if natural { f32::INFINITY } else { 74.0 };
            assert_eq!(*calls.borrow(), [(false, width), (true, width)]);
            assert_eq!(grid.layout().items[0].cell.width(), 74.0);
        }
    }

    #[test]
    fn grid_wraps_children_against_resolved_fraction_tracks() {
        let root = Grid::new([GridTrack::Fixed(80.0), GridTrack::Fraction(1.0)])
            .gap(8.0)
            .with_child(Fixed(Size::new(80.0, 20.0)))
            .with_child(Fixed(Size::new(220.0, 30.0)));
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        runtime
            .handle_event(
                window,
                sui_core::Event::Window(sui_core::WindowEvent::Resized(Size::new(240.0, 80.0))),
            )
            .unwrap();
        let output = runtime.render(window).unwrap();
        let graph = runtime.widget_graph(window).unwrap();
        assert_eq!(output.frame.viewport, Size::new(240.0, 80.0));
        assert_eq!(graph.nodes[1].bounds.width(), 80.0);
        assert_eq!(graph.nodes[2].bounds.x(), 88.0);
        assert_eq!(graph.nodes[2].bounds.width(), 152.0);
    }

    #[test]
    fn aspect_ratio_contains_child_inside_tight_bounds() {
        let mut pod = WidgetPod::new(AspectRatio::new(16.0 / 9.0, Fixed(Size::new(10.0, 10.0))));
        let mut measure = sui_runtime::MeasureCtx::with_layout(
            WindowId::new(1),
            pod.id(),
            Rect::ZERO,
            sui_layout::LayoutContext::new(
                DpiInfo::default(),
                std::sync::Arc::new(sui_text::TextSystem::new()),
                std::sync::Arc::new(sui_text::FontRegistry::new()),
                std::sync::Arc::new(sui_scene::ImageRegistry::new()),
            ),
        );
        assert_eq!(
            pod.measure(&mut measure, Constraints::tight(Size::new(160.0, 120.0))),
            Size::new(160.0, 120.0)
        );
    }

    #[test]
    fn safe_area_tracks_window_insets_and_selected_edges() {
        let root = SafeArea::new(Fixed(Size::new(20.0, 20.0)))
            .edges(SafeAreaEdges::LEFT.union(SafeAreaEdges::TOP));
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        runtime
            .handle_event(
                window,
                Event::Window(WindowEvent::SafeAreaChanged(SafeAreaInsets::new(
                    10.0, 12.0, 14.0, 16.0,
                ))),
            )
            .unwrap();
        runtime
            .handle_event(
                window,
                Event::Window(WindowEvent::Resized(Size::new(100.0, 80.0))),
            )
            .unwrap();
        runtime.render(window).unwrap();

        let graph = runtime.widget_graph(window).unwrap();
        assert_eq!(graph.nodes[1].bounds, Rect::new(10.0, 12.0, 90.0, 68.0));
    }

    struct MovingHost {
        moved: Signal<bool>,
        child: SingleChild,
    }

    impl Widget for MovingHost {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let _ = self
                .child
                .measure(ctx, Constraints::tight(Size::new(20.0, 20.0)));
            constraints.clamp(Size::new(100.0, 20.0))
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            let x = if ctx.observe(&self.moved) { 60.0 } else { 0.0 };
            self.child
                .arrange(ctx, Rect::new(bounds.x() + x, bounds.y(), 20.0, 20.0));
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.child.paint(ctx);
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.child.visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.child.visit_children_mut(visitor);
        }
    }

    #[test]
    fn layout_transition_schedules_compositor_animation_after_rearrange() {
        let moved = Signal::new(false);
        let root = MovingHost {
            moved: moved.clone(),
            child: SingleChild::new(LayoutTransition::new(Fixed(Size::new(20.0, 20.0)))),
        };
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        runtime
            .handle_event(
                window,
                Event::Window(WindowEvent::Resized(Size::new(100.0, 20.0))),
            )
            .unwrap();
        runtime.render(window).unwrap();

        moved.set(true);
        runtime.render(window).unwrap();
        let graph = runtime.widget_graph(window).unwrap();
        assert_eq!(graph.nodes[1].bounds.x(), 60.0);
        assert_eq!(runtime.next_wakeup_time(window).unwrap(), Some(0.0));

        // Midway, the child is presented between its old and new place by
        // moving its layer.
        runtime.tick(0.0);
        let _ = runtime.drain_ready_events();
        runtime.render(window).unwrap();
        runtime.tick(0.09);
        assert!(
            runtime.drain_ready_events().is_empty(),
            "no frame events needed"
        );
        let midway = runtime.render(window).unwrap();
        let mut offsets = Vec::new();
        midway.frame.scene.visit_layers(&mut |layer| {
            offsets.push(layer.descriptor.properties.translation.x);
        });
        assert!(
            offsets.iter().any(|x| *x < -1.0 && *x > -59.0),
            "the layer glides toward its new place: {offsets:?}"
        );

        runtime.tick(0.2);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        runtime.render(window).unwrap();
        assert_eq!(runtime.next_wakeup_time(window).unwrap(), None);
    }
}
