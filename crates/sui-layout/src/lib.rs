#![forbid(unsafe_code)]

mod grid;

pub use grid::{
    GridItem, GridItemLayout, GridLayout, GridPlacement, GridStyle, GridTrack, GridTrackMax,
    MAX_GRID_TRACKS, grid_cell_widths, grid_layout,
};

use std::sync::Arc;

use sui_core::{DpiInfo, ImageHandle, Point, Rect, Size};
use sui_scene::ImageRegistry;
use sui_text::{
    FontRegistry, PersistentTextLayout, TextDocument, TextLayout, TextLayoutHandle,
    TextLayoutRequest, TextMeasurement, TextStyle, TextSystem,
};

const FLEX_EPSILON: f32 = 0.001;
/// The longest max-content size a flex item is taken at: 2^24, past which
/// f32 no longer holds whole pixels. A longer one is a stand-in reported by
/// a child that fills the room it is offered.
const MAX_CONTENT_MAIN: f32 = 16_777_216.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Minimum and preferred content extents reported by a widget along one axis.
///
/// The minimum is the smallest readable/unbreakable extent. The natural value
/// is the extent the widget prefers when it is not asked to wrap or shrink.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IntrinsicSize {
    pub minimum: f32,
    pub natural: f32,
}

impl IntrinsicSize {
    pub fn new(minimum: f32, natural: f32) -> Self {
        let minimum = finite_non_negative(minimum);
        Self {
            minimum,
            natural: finite_non_negative(natural).max(minimum),
        }
    }

    pub fn fixed(extent: f32) -> Self {
        Self::new(extent, extent)
    }
}

/// Where a child sits across the room its container gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Start,
    Center,
    End,
    Stretch,
    /// Along the first baselines of the items it applies to, as CSS
    /// `align-items: baseline` aligns them. Only the lines of a row flex
    /// align by baseline: see [`FlexStyle::align_items`]. Everywhere else,
    /// down the cross axis of a column and in containers that do not align
    /// by baseline, it places a child as [`Alignment::Start`] does.
    Baseline,
}

/// What measuring a flex item came to: its size, and where its first
/// baseline lies below its top edge when it is that size.
///
/// The measure callbacks of [`flex_layout`] and [`flex_layout_with_probes`]
/// and the sizes given to [`arrange_flex`] may be plain [`Size`]s, which
/// report no baseline. Only items aligned by [`Alignment::Baseline`] use
/// the baseline; one without a baseline is aligned by its bottom edge.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FlexItemMeasure {
    pub size: Size,
    pub baseline: Option<f32>,
}

impl FlexItemMeasure {
    /// A size with no baseline.
    pub const fn new(size: Size) -> Self {
        Self {
            size,
            baseline: None,
        }
    }

    /// The first baseline, `baseline` below the item's top edge. A value
    /// that is not finite reports no baseline.
    pub fn baseline(mut self, baseline: Option<f32>) -> Self {
        self.baseline = baseline.filter(|baseline| baseline.is_finite());
        self
    }
}

impl From<Size> for FlexItemMeasure {
    fn from(size: Size) -> Self {
        Self::new(size)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexWrap {
    NoWrap,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexJustify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// How a wrapping flex places its lines across the room they leave. A flex
/// that does not wrap has one line that fills it, so this does not apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexAlignContent {
    Start,
    Center,
    End,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlexBasis {
    Auto,
    Points(f32),
    Fraction(f32),
    GapAwareFraction(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlexStyle {
    pub axis: Axis,
    pub wrap: FlexWrap,
    pub main_gap: f32,
    pub cross_gap: f32,
    pub justify: FlexJustify,
    pub align_items: Alignment,
    pub align_content: FlexAlignContent,
}

impl FlexStyle {
    /// A flex along `axis` that starts as a CSS flex container does: one
    /// line with no gaps, items packed at its start and stretched across it.
    pub const fn new(axis: Axis) -> Self {
        Self {
            axis,
            wrap: FlexWrap::NoWrap,
            main_gap: 0.0,
            cross_gap: 0.0,
            justify: FlexJustify::Start,
            align_items: Alignment::Stretch,
            align_content: FlexAlignContent::Stretch,
        }
    }

    pub const fn horizontal() -> Self {
        Self::new(Axis::Horizontal)
    }

    pub const fn vertical() -> Self {
        Self::new(Axis::Vertical)
    }

    pub fn wrap(mut self, wrap: FlexWrap) -> Self {
        self.wrap = wrap;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        let gap = finite_non_negative(gap);
        self.main_gap = gap;
        self.cross_gap = gap;
        self
    }

    pub fn main_gap(mut self, gap: f32) -> Self {
        self.main_gap = finite_non_negative(gap);
        self
    }

    pub fn cross_gap(mut self, gap: f32) -> Self {
        self.cross_gap = finite_non_negative(gap);
        self
    }

    pub fn justify(mut self, justify: FlexJustify) -> Self {
        self.justify = justify;
        self
    }

    /// Where items sit across their line. Unless this is set they stretch:
    /// each is as deep as its line, which is as deep as its deepest item.
    /// `Start`, `Center` and `End` leave each item as deep as its content.
    ///
    /// In a flex that does not wrap the line is the whole flex. Where the
    /// flex has a set depth, items stretch to that depth, and `Center`
    /// centers an item in a flex that is deeper than its content.
    ///
    /// `Baseline` lines up the first baselines of the items of a row line
    /// that ask for it, as CSS `align-items: baseline` does. They form a
    /// group at the top of the line, which is as deep as the most any of
    /// them reaches above the shared baseline plus the most any reaches
    /// below it, or as deep as an item that does not align by baseline,
    /// whichever is deeper. An item that reports no baseline is aligned by
    /// its bottom edge. Down a column, `Baseline` places items as `Start`.
    pub fn align_items(mut self, alignment: Alignment) -> Self {
        self.align_items = alignment;
        self
    }

    /// Where the lines of a wrapping flex sit across the room they leave.
    /// Unless this is set they stretch: the lines share that room, each
    /// growing deeper by an equal part of it.
    pub fn align_content(mut self, alignment: FlexAlignContent) -> Self {
        self.align_content = alignment;
        self
    }
}

impl Default for FlexStyle {
    fn default() -> Self {
        Self::horizontal()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlexItem {
    pub grow: f32,
    pub shrink: f32,
    pub basis: FlexBasis,
    pub min_size: Size,
    pub max_size: Size,
    pub align_self: Option<Alignment>,
}

impl FlexItem {
    pub const fn new() -> Self {
        Self {
            grow: 0.0,
            shrink: 1.0,
            basis: FlexBasis::Auto,
            min_size: Size::ZERO,
            max_size: Size::new(f32::INFINITY, f32::INFINITY),
            align_self: None,
        }
    }

    pub const fn fill() -> Self {
        Self {
            grow: 1.0,
            shrink: 1.0,
            basis: FlexBasis::Points(0.0),
            min_size: Size::ZERO,
            max_size: Size::new(f32::INFINITY, f32::INFINITY),
            align_self: None,
        }
    }

    pub fn flex(grow: f32) -> Self {
        Self::fill().grow(grow)
    }

    pub fn fixed(basis: f32) -> Self {
        Self::new().basis(basis).no_shrink()
    }

    pub fn grow(mut self, grow: f32) -> Self {
        self.grow = finite_non_negative(grow);
        self
    }

    pub fn shrink(mut self, shrink: f32) -> Self {
        self.shrink = finite_non_negative(shrink);
        self
    }

    pub fn no_shrink(mut self) -> Self {
        self.shrink = 0.0;
        self
    }

    pub fn basis(mut self, basis: f32) -> Self {
        self.basis = FlexBasis::Points(finite_non_negative(basis));
        self
    }

    pub fn basis_fraction(mut self, fraction: f32) -> Self {
        self.basis = FlexBasis::Fraction(finite_non_negative(fraction));
        self
    }

    pub fn basis_gap_aware_fraction(mut self, fraction: f32) -> Self {
        self.basis = FlexBasis::GapAwareFraction(finite_non_negative(fraction));
        self
    }

    pub fn auto_basis(mut self) -> Self {
        self.basis = FlexBasis::Auto;
        self
    }

    pub fn min_size(mut self, min_size: Size) -> Self {
        self.min_size = Size::new(
            finite_non_negative(min_size.width),
            finite_non_negative(min_size.height),
        );
        self
    }

    pub fn min_width(mut self, min_width: f32) -> Self {
        self.min_size.width = finite_non_negative(min_width);
        self
    }

    pub fn min_height(mut self, min_height: f32) -> Self {
        self.min_size.height = finite_non_negative(min_height);
        self
    }

    pub fn max_size(mut self, max_size: Size) -> Self {
        self.max_size = Size::new(
            non_negative_or_infinity(max_size.width),
            non_negative_or_infinity(max_size.height),
        );
        self
    }

    pub fn max_width(mut self, max_width: f32) -> Self {
        self.max_size.width = non_negative_or_infinity(max_width);
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_size.height = non_negative_or_infinity(max_height);
        self
    }

    pub fn align_self(mut self, alignment: Alignment) -> Self {
        self.align_self = Some(alignment);
        self
    }

    pub fn inherit_alignment(mut self) -> Self {
        self.align_self = None;
        self
    }
}

impl Default for FlexItem {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlexLayout {
    pub size: Size,
    pub items: Vec<FlexItemLayout>,
    pub lines: Vec<FlexLineLayout>,
}

impl FlexLayout {
    pub fn empty(size: Size) -> Self {
        Self {
            size,
            items: Vec::new(),
            lines: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlexItemLayout {
    pub rect: Rect,
    pub measured_size: Size,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlexLineLayout {
    pub item_start: usize,
    pub item_end: usize,
    pub rect: Rect,
    /// The baseline the items of the line aligned by
    /// [`Alignment::Baseline`] share, from the top of the flex. `None` where
    /// no item of the line aligns by baseline, and down a column.
    ///
    /// As in CSS, a row's own first baseline is that of its first line
    /// where this is set, and otherwise that of its first item.
    pub baseline: Option<f32>,
}

/// Lay out a flex, measuring each item with `measure_child`.
///
/// The callback returns a [`Size`], or a [`FlexItemMeasure`] that also
/// reports the item's first baseline for [`Alignment::Baseline`].
pub fn flex_layout<F, M>(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    mut measure_child: F,
) -> FlexLayout
where
    F: FnMut(usize, Constraints) -> M,
    M: Into<FlexItemMeasure>,
{
    flex_layout_impl(style, items, constraints, false, |index, constraints, _| {
        measure_child(index, constraints).into()
    })
}

/// The initial flex-basis query only needs a size. The resolved query commits
/// each child's layout, even when its constraints equal those of the probe.
/// An item that stretches to a line deeper than its content asks for gets a
/// second resolved query, at the size it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexMeasurePhase {
    Probe,
    Commit,
}

/// Lay out a flex as [`flex_layout`] does, telling `measure_child` whether
/// each query is a probe or commits the item's layout. The layout uses the
/// baselines only of committed measures.
pub fn flex_layout_with_probes<F, M>(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    mut measure_child: F,
) -> FlexLayout
where
    F: FnMut(usize, Constraints, FlexMeasurePhase) -> M,
    M: Into<FlexItemMeasure>,
{
    flex_layout_impl(
        style,
        items,
        constraints,
        true,
        |index, constraints, phase| measure_child(index, constraints, phase).into(),
    )
}

/// Measure the main extent of a flex without laying out its children.
/// The callback only needs to return the child's extent along the main axis.
/// The resolved item sizes, any baselines and cross-axis alignment cannot
/// affect the length the container asks for.
pub fn flex_main_size(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    mut measure_child: impl FnMut(usize, Constraints) -> f32,
) -> f32 {
    let axis = style.axis;
    if items.is_empty() {
        return axis_main(axis, constraints.clamp(Size::ZERO));
    }
    let line_depth = initial_line_depth(style, constraints);
    let (resolved, lines) = resolve_flex_lines(style, items, constraints, |index| {
        let (_, probe) = probe_flex_item(style, items[index], constraints, line_depth, |c| {
            FlexItemMeasure::new(axis_size(axis, measure_child(index, c), 0.0))
        });
        probe.size
    });
    natural_flex_main(style, items, constraints, &resolved, &lines)
}

fn initial_line_depth(style: FlexStyle, constraints: Constraints) -> Option<f32> {
    // A flex that does not wrap is one line, as deep as the flex. Where that
    // depth is set, an item that stretches is that deep from the start.
    match style.wrap {
        FlexWrap::NoWrap => set_cross_size(style.axis, constraints),
        FlexWrap::Wrap => None,
    }
}

fn probe_flex_item(
    style: FlexStyle,
    item: FlexItem,
    constraints: Constraints,
    line_depth: Option<f32>,
    mut measure_child: impl FnMut(Constraints) -> FlexItemMeasure,
) -> (Constraints, FlexItemMeasure) {
    let axis = style.axis;
    // A flex whose main size is free takes it from its items. It asks an
    // item that grows from a set basis what its content needs, not what fits
    // in the basis, so that it can make room for that content.
    let sized_by_items = axis_main(axis, constraints.min) < axis_main(axis, constraints.max);
    let child_constraints =
        flex_probe_constraints(style, item, constraints, sized_by_items, line_depth);
    let measure = measure_child(child_constraints);
    // An item sized by its content that reaches the length of the
    // flex may need more. Its basis is its max-content size, as in
    // CSS, so it is asked again with no limit on its length.
    let limit = axis_main(axis, child_constraints.max);
    if !(probes_content(item, sized_by_items)
        && limit.is_finite()
        && axis_main(axis, measure.size) >= limit - FLEX_EPSILON)
    {
        return (child_constraints, measure);
    }
    let unbounded = with_main_max(axis, child_constraints, f32::INFINITY);
    let max_content = measure_child(unbounded);
    // A child that takes all the room it is offered has no size of
    // its own to ask for: unbounded, it reports no length, a stand-in
    // length, or one past what f32 holds to the pixel. Its basis
    // stays the room the flex may take, which is what it fills.
    let main = axis_main(axis, max_content.size);
    if main.is_finite() && main <= MAX_CONTENT_MAIN && main > axis_main(axis, measure.size) {
        (unbounded, max_content)
    } else {
        (child_constraints, measure)
    }
}

fn flex_layout_impl<F>(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    commit_unchanged: bool,
    mut measure_child: F,
) -> FlexLayout
where
    F: FnMut(usize, Constraints, FlexMeasurePhase) -> FlexItemMeasure,
{
    if items.is_empty() {
        return FlexLayout::empty(constraints.clamp(Size::ZERO));
    }
    let axis = style.axis;
    let line_depth = initial_line_depth(style, constraints);
    let mut measured: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            probe_flex_item(style, *item, constraints, line_depth, |c| {
                measure_child(index, c, FlexMeasurePhase::Probe)
            })
        })
        .collect();
    let main_layout = resolve_flex_main(style, items, constraints, |i| measured[i].1.size);

    // Flex basis and grow/shrink resolution can assign a child a very different
    // main-axis extent from the one used for its intrinsic measurement. Text is
    // the important example: `FlexItem::flex(1.0)` has a zero-point basis, so an
    // initial width of zero produces a one-glyph-per-line layout even though the
    // item is then grown across the row. Measure again at the resolved allocation
    // so width-dependent children can rebuild wrapping and report the resulting
    // cross-axis size before the lines are placed.
    // The resolved measures replace the provisional ones in place.
    for (index, item) in items.iter().enumerate() {
        let child_constraints = flex_item_constraints(
            style,
            *item,
            constraints,
            main_layout.item_mains[index],
            line_depth,
        );
        let (probe_constraints, probe_measure) = measured[index];
        let measure = if !commit_unchanged && child_constraints == probe_constraints {
            probe_measure
        } else {
            measure_child(index, child_constraints, FlexMeasurePhase::Commit)
        };
        measured[index] = (child_constraints, measure);
    }
    let mut layout = place_flex(style, items, constraints, &main_layout, |i| measured[i].1);

    // An item that stretches was measured at the depth its content asks for
    // where the depth of its line was not yet known. Where the line turned
    // out deeper, the item is measured again at the size it is given, so
    // that it lays its content out to fill that size.
    for (index, item) in items.iter().enumerate() {
        if item.align_self.unwrap_or(style.align_items) != Alignment::Stretch {
            continue;
        }
        let given = layout.items[index].rect.size;
        let asked = layout.items[index].measured_size;
        let stretched = Constraints::tight(given);
        if stretched == measured[index].0
            || (axis_cross(axis, given) - axis_cross(axis, asked)).abs() <= FLEX_EPSILON
        {
            continue;
        }
        let size = measure_child(index, stretched, FlexMeasurePhase::Commit).size;
        layout.items[index].measured_size = clamp_item_size(*item, size);
    }

    layout
}

/// Lay out a flex of `container_size` from the sizes its items were already
/// measured at, without measuring them again.
///
/// `measured` holds a [`Size`] for each item, or a [`FlexItemMeasure`] that
/// also reports the item's first baseline for [`Alignment::Baseline`].
pub fn arrange_flex<M>(
    style: FlexStyle,
    items: &[FlexItem],
    container_size: Size,
    measured: &[M],
) -> FlexLayout
where
    M: Into<FlexItemMeasure> + Copy,
{
    let measures = measured
        .iter()
        .map(|measure| (*measure).into())
        .collect::<Vec<_>>();
    flex_layout_from_measured(
        style,
        items,
        Constraints::tight(Size::new(
            finite_non_negative(container_size.width),
            finite_non_negative(container_size.height),
        )),
        &measures,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Padding {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Padding {
    pub const ZERO: Self = Self::all(0.0);

    pub const fn all(value: f32) -> Self {
        Self {
            left: value,
            top: value,
            right: value,
            bottom: value,
        }
    }

    pub fn inset(self, size: Size) -> Size {
        Size::new(
            (size.width - (self.left + self.right)).max(0.0),
            (size.height - (self.top + self.bottom)).max(0.0),
        )
    }

    pub const fn offset(self) -> Point {
        Point::new(self.left, self.top)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constraints {
    pub min: Size,
    pub max: Size,
}

impl Constraints {
    pub const UNBOUNDED: Self = Self {
        min: Size::ZERO,
        max: Size::new(f32::INFINITY, f32::INFINITY),
    };

    pub const fn new(min: Size, max: Size) -> Self {
        Self { min, max }
    }

    pub const fn tight(size: Size) -> Self {
        Self {
            min: size,
            max: size,
        }
    }

    pub fn loosen(self) -> Self {
        Self {
            min: Size::ZERO,
            max: self.max,
        }
    }

    /// `size` within these constraints, as [`Size::clamp`] describes:
    /// constraints that cannot hold a size don't panic.
    pub fn clamp(self, size: Size) -> Size {
        size.clamp(self.min, self.max)
    }
}

#[derive(Debug, Clone)]
pub struct LayoutContext {
    dpi_info: DpiInfo,
    resources: Arc<LayoutResources>,
}

// Every measure probe and committed child context uses the same registries.
#[derive(Debug)]
struct LayoutResources {
    text_system: Arc<TextSystem>,
    font_registry: Arc<FontRegistry>,
    image_registry: Arc<ImageRegistry>,
}

impl LayoutContext {
    pub fn new(
        dpi_info: DpiInfo,
        text_system: Arc<TextSystem>,
        font_registry: Arc<FontRegistry>,
        image_registry: Arc<ImageRegistry>,
    ) -> Self {
        Self {
            dpi_info,
            resources: Arc::new(LayoutResources {
                text_system,
                font_registry,
                image_registry,
            }),
        }
    }

    pub const fn dpi(&self) -> DpiInfo {
        self.dpi_info
    }

    /// The fonts this context lays text out with.
    ///
    /// A widget that keeps a text layout from one measure to the next can
    /// hold a [`Weak`](std::sync::Weak) of this registry beside it. The
    /// runtime gives its contexts a new registry when a font is registered
    /// while anything, a weak reference included, still refers to the old
    /// one. Once the weak reference no longer points at this registry, a
    /// font was registered and the kept layout may be out of date.
    pub fn font_registry(&self) -> &Arc<FontRegistry> {
        &self.resources.font_registry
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

    /// Natural ink bounds and baseline metrics for borrowed plain text.
    pub fn measure_text_ref(
        &self,
        text: &str,
        style: &TextStyle,
    ) -> sui_core::Result<TextMeasurement> {
        self.resources
            .text_system
            .measure_text_ref(text, style, &self.resources.font_registry)
    }

    pub fn measure_document(&self, document: TextDocument) -> sui_core::Result<TextMeasurement> {
        self.resources
            .text_system
            .measure_document(document, self.resources.font_registry.as_ref())
    }

    /// Start matching common heading weights after the first text has been
    /// measured. Repeated hints for the same font context are inexpensive.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prepare_emphasis(&self, style: &TextStyle) {
        self.resources
            .text_system
            .prepare_emphasis(style, &self.resources.font_registry);
    }

    /// Advance width and natural line-box height, without materializing text geometry.
    pub fn measure_text_size(
        &self,
        text: impl Into<String>,
        style: TextStyle,
    ) -> sui_core::Result<Size> {
        self.resources.text_system.measure_text_size(
            text,
            style,
            self.resources.font_registry.as_ref(),
        )
    }

    /// Measure a borrowed label, allocating its text and style only on a
    /// cache miss or when it contains paragraph breaks.
    pub fn measure_text_size_ref(&self, text: &str, style: &TextStyle) -> sui_core::Result<Size> {
        self.resources.text_system.measure_text_size_ref(
            text,
            style,
            self.resources.font_registry.as_ref(),
        )
    }

    /// Measure borrowed plain text, wrapping at a finite width.
    pub fn measure_text_size_at_width(
        &self,
        text: &str,
        style: &TextStyle,
        width: f32,
    ) -> sui_core::Result<Size> {
        self.resources.text_system.measure_text_size_at_width(
            text,
            style,
            width,
            &self.resources.font_registry,
        )
    }

    /// Size-only document layout using the same line breaker as layout_document.
    pub fn measure_document_size(&self, request: TextLayoutRequest) -> sui_core::Result<Size> {
        self.resources
            .text_system
            .measure_document_size(request, self.resources.font_registry.as_ref())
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

    pub fn shape_text_persistent(
        &self,
        handle: Option<TextLayoutHandle>,
        text: impl Into<String>,
        box_size: Size,
        style: TextStyle,
    ) -> sui_core::Result<PersistentTextLayout> {
        self.resources.text_system.shape_text_persistent(
            handle,
            text,
            box_size,
            style,
            self.resources.font_registry.as_ref(),
        )
    }

    /// Shape borrowed plain text and retain the result for drawing.
    pub fn shape_text_persistent_ref(
        &self,
        handle: Option<TextLayoutHandle>,
        text: &str,
        box_size: Size,
        style: &TextStyle,
    ) -> sui_core::Result<PersistentTextLayout> {
        self.resources.text_system.shape_text_persistent_ref(
            handle,
            text,
            box_size,
            style,
            &self.resources.font_registry,
        )
    }

    pub fn layout_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout> {
        self.resources
            .text_system
            .layout_document(request, self.resources.font_registry.as_ref())
    }

    /// Measure and register a label, reusing its document on a cache hit.
    pub fn layout_label_persistent(
        &self,
        text: &str,
        style: &TextStyle,
    ) -> sui_core::Result<PersistentTextLayout> {
        self.resources.text_system.layout_label_persistent(
            text,
            style,
            &self.resources.font_registry,
        )
    }

    pub fn layout_document_persistent(
        &self,
        handle: Option<TextLayoutHandle>,
        request: TextLayoutRequest,
    ) -> sui_core::Result<PersistentTextLayout> {
        self.resources.text_system.layout_document_persistent(
            handle,
            request,
            self.resources.font_registry.as_ref(),
        )
    }

    pub fn image_size(&self, image: ImageHandle) -> Option<Size> {
        self.resources
            .image_registry
            .dimensions(image)
            .map(|(width, height)| Size::new(width as f32, height as f32))
    }
}

impl Default for Constraints {
    fn default() -> Self {
        Self::UNBOUNDED
    }
}

#[derive(Debug, Clone, Copy)]
struct ResolvedFlexItem {
    /// The size the item was measured at, within its own limits.
    measured_size: Size,
    /// The main size the item flexes from: what its basis comes to, before
    /// its minimum and maximum apply.
    base_main: f32,
    /// The base main size within the item's minimum and maximum: the room
    /// the item takes up before it flexes.
    hypothetical_main: f32,
}

#[derive(Debug, Clone, Copy)]
struct FlexLine {
    start: usize,
    end: usize,
}

/// The main-axis half of a flex layout: how long the flex is, where its lines
/// break, and the main size of each item.
#[derive(Debug, Clone)]
struct FlexMainLayout {
    main: f32,
    lines: Vec<FlexLine>,
    item_mains: Vec<f32>,
}

fn flex_layout_from_measured(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    measures: &[FlexItemMeasure],
) -> FlexLayout {
    if items.is_empty() {
        return FlexLayout::empty(constraints.clamp(Size::ZERO));
    }

    let main_layout = resolve_flex_main(style, items, constraints, |i| {
        measures.get(i).map_or(Size::ZERO, |m| m.size)
    });
    place_flex(style, items, constraints, &main_layout, |i| {
        measures.get(i).copied().unwrap_or_default()
    })
}

fn natural_flex_main(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    asked: &[ResolvedFlexItem],
    asked_lines: &[FlexLine],
) -> f32 {
    let axis = style.axis;
    let natural = asked_lines
        .iter()
        .map(|line| {
            line_natural_main(
                style,
                &items[line.start..line.end],
                &asked[line.start..line.end],
            )
        })
        .fold(0.0_f32, f32::max);
    axis_main(axis, constraints.clamp(axis_size(axis, natural, 0.0)))
}

fn resolve_flex_main(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    mut measured_size: impl FnMut(usize) -> Size,
) -> FlexMainLayout {
    let axis = style.axis;
    // First in the room the flex may take, to find how long it asks to be.
    let (asked, asked_lines) = resolve_flex_lines(style, items, constraints, &mut measured_size);
    let main = natural_flex_main(style, items, constraints, &asked, &asked_lines);

    // Then at that length, which is what line breaks and bases that are a
    // share of the flex go by.
    let set = match axis {
        Axis::Horizontal => Constraints::new(
            Size::new(main, constraints.min.height),
            Size::new(main, constraints.max.height),
        ),
        Axis::Vertical => Constraints::new(
            Size::new(constraints.min.width, main),
            Size::new(constraints.max.width, main),
        ),
    };
    // With a fixed line length or a single line and no relative bases
    // the inputs to line breaking and flexing are already resolved.
    let (resolved, lines) = if main == axis_main(axis, constraints.max)
        || (style.wrap == FlexWrap::NoWrap
            && items
                .iter()
                .all(|item| matches!(item.basis, FlexBasis::Auto | FlexBasis::Points(_))))
    {
        (asked, asked_lines)
    } else {
        resolve_flex_lines(style, items, set, measured_size)
    };
    let mut item_mains: Vec<_> = resolved.iter().map(|r| r.hypothetical_main).collect();
    for line in &lines {
        flex_line_main_sizes(
            axis,
            &items[line.start..line.end],
            &resolved[line.start..line.end],
            main,
            style.main_gap,
            &mut item_mains[line.start..line.end],
        );
    }

    FlexMainLayout {
        main,
        lines,
        item_mains,
    }
}

fn resolve_flex_lines(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    mut measured_size: impl FnMut(usize) -> Size,
) -> (Vec<ResolvedFlexItem>, Vec<FlexLine>) {
    let main_gap = finite_non_negative(style.main_gap);
    let available_main = axis_main(style.axis, constraints.max);
    let wrap_limit = if available_main.is_finite() {
        available_main.max(0.0)
    } else {
        f32::INFINITY
    };

    let resolved = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let measured = measured_size(index);
            resolve_flex_item(style.axis, style.main_gap, *item, constraints, measured)
        })
        .collect::<Vec<_>>();

    if style.wrap == FlexWrap::NoWrap {
        return (
            resolved,
            vec![FlexLine {
                start: 0,
                end: items.len(),
            }],
        );
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut main = 0.0f32;

    for (index, item) in resolved.iter().enumerate() {
        let item_main = item.hypothetical_main;
        let spacing_before = if index == start { 0.0 } else { main_gap };

        if index > start && main + spacing_before + item_main > wrap_limit + FLEX_EPSILON {
            lines.push(FlexLine { start, end: index });
            start = index;
            main = item_main;
        } else {
            main += spacing_before + item_main;
        }
    }

    lines.push(FlexLine {
        start,
        end: resolved.len(),
    });

    (resolved, lines)
}

fn resolve_flex_item(
    axis: Axis,
    main_gap: f32,
    item: FlexItem,
    constraints: Constraints,
    measured_size: Size,
) -> ResolvedFlexItem {
    // The basis is taken before the item's limits apply, as CSS takes the
    // flex base size: a minimum is a floor under the size the item flexes
    // to and a maximum a ceiling over it, and neither is a head start.
    let base_main =
        basis_main_size(axis, main_gap, item.basis, constraints, measured_size).max(0.0);

    ResolvedFlexItem {
        measured_size: clamp_item_size(item, measured_size),
        base_main,
        hypothetical_main: base_main.clamp(item_min_main(axis, item), item_max_main(axis, item)),
    }
}

/// Whether an item grows from a basis other than its content, as
/// [`FlexItem::fill`] and [`FlexItem::flex`] items do.
fn grows_from_set_basis(item: FlexItem) -> bool {
    finite_non_negative(item.grow) > 0.0 && matches!(item.basis, FlexBasis::Points(_))
}

/// The main size a line asks for when its flex is sized by its items: the
/// room they take up before they flex and the gaps between them, with room
/// for the content of the items that grow. As CSS sizes a flex container to
/// its content, the growing item that needs the most room for each unit of
/// its grow factor decides how far all of them grow, so that sharing the
/// room out by grow factor gives each at least what its content needs.
fn line_natural_main(style: FlexStyle, items: &[FlexItem], line_items: &[ResolvedFlexItem]) -> f32 {
    let axis = style.axis;
    let mut fraction = 0.0_f32;
    for (item, resolved) in items.iter().zip(line_items) {
        let grow = finite_non_negative(item.grow);
        if grow <= 0.0 {
            continue;
        }
        // An item that is already as long as its content needs, as one that
        // its minimum holds up is, asks the others to grow no further.
        let needed = axis_main(axis, resolved.measured_size);
        if needed > resolved.hypothetical_main {
            fraction = fraction.max((needed - resolved.base_main) / grow);
        }
    }
    let gaps = finite_non_negative(style.main_gap) * items.len().saturating_sub(1) as f32;
    let sizes = items.iter().zip(line_items).map(|(item, resolved)| {
        let grown = resolved.base_main + finite_non_negative(item.grow) * fraction;
        grown.clamp(item_min_main(axis, *item), item_max_main(axis, *item))
    });
    gaps + sizes.sum::<f32>()
}

/// Places the lines across the flex and the items within their lines, given
/// the main sizes already resolved and the sizes the items were measured at.
fn place_flex(
    style: FlexStyle,
    items: &[FlexItem],
    constraints: Constraints,
    main_layout: &FlexMainLayout,
    measure: impl Fn(usize) -> FlexItemMeasure,
) -> FlexLayout {
    let axis = style.axis;
    let main_gap = finite_non_negative(style.main_gap);
    let cross_gap = finite_non_negative(style.cross_gap);
    let measured = items
        .iter()
        .enumerate()
        .map(|(index, item)| clamp_item_size(*item, measure(index).size))
        .collect::<Vec<_>>();
    // Where the first baseline of each item aligned by baseline lies below
    // its top. One that reports none has one synthesized at its bottom
    // edge, as CSS synthesizes it from the item's box. Only the lines of a
    // row align by baseline.
    let baselines = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            (axis == Axis::Horizontal
                && item.align_self.unwrap_or(style.align_items) == Alignment::Baseline)
                .then(|| {
                    measure(index)
                        .baseline
                        .filter(|baseline| baseline.is_finite())
                        .unwrap_or(axis_cross(axis, measured[index]))
                })
        })
        .collect::<Vec<_>>();
    let lines = &main_layout.lines;
    // How far the items of each line that align by baseline reach above
    // and below the baseline they share.
    let baseline_groups = lines
        .iter()
        .map(|line| {
            (line.start..line.end)
                .filter_map(|index| {
                    let baseline = baselines[index]?;
                    Some((baseline, axis_cross(axis, measured[index]) - baseline))
                })
                .reduce(|(above, below), (item_above, item_below)| {
                    (above.max(item_above), below.max(item_below))
                })
        })
        .collect::<Vec<_>>();
    // A line is as deep as its deepest item, or as its baseline group
    // reaches, whichever is deeper.
    let depths = lines
        .iter()
        .zip(&baseline_groups)
        .map(|(line, group)| {
            let deepest = (line.start..line.end)
                .filter(|index| baselines[*index].is_none())
                .map(|index| axis_cross(axis, measured[index]))
                .fold(0.0_f32, f32::max);
            group.map_or(deepest, |(above, below)| deepest.max(above + below))
        })
        .collect::<Vec<_>>();
    let natural_cross =
        depths.iter().sum::<f32>() + cross_gap * lines.len().saturating_sub(1) as f32;
    let size = constraints.clamp(axis_size(axis, main_layout.main, natural_cross));
    let container_main = axis_main(axis, size);
    let container_cross = axis_cross(axis, size);
    let extra_cross = (container_cross - natural_cross).max(0.0);
    let (cross_start, arranged_cross_gap, stretch_cross) = if style.wrap == FlexWrap::NoWrap {
        // A flex that does not wrap is one line, and that line is as deep as
        // the flex: its items align within the whole of it. Only a wrapping
        // flex has lines for `align_content` to place.
        (0.0, cross_gap, extra_cross)
    } else {
        cross_distribution(style.align_content, lines.len(), cross_gap, extra_cross)
    };

    let mut item_layouts = Vec::with_capacity(items.len());
    let mut line_layouts = Vec::with_capacity(lines.len());
    let mut cross_cursor = cross_start;

    for (line_index, line) in lines.iter().enumerate() {
        let count = line.end - line.start;
        let line_cross = depths[line_index] + stretch_cross;
        let target_mains = &main_layout.item_mains[line.start..line.end];
        let used_main = target_mains.iter().sum::<f32>();
        let gap_total = main_gap * count.saturating_sub(1) as f32;
        let leftover_main = (container_main - used_main - gap_total).max(0.0);
        let (main_start, arranged_main_gap) =
            main_distribution(style.justify, count, main_gap, leftover_main);
        let mut main_cursor = main_start;

        for (offset, target_main) in target_mains.iter().copied().enumerate() {
            let index = line.start + offset;
            let item = items[index];
            let alignment = item.align_self.unwrap_or(style.align_items);
            let item_cross =
                arranged_cross_size(axis, item, alignment, measured[index], line_cross);
            // An item aligned by baseline sits as far below the top of its
            // line as its baseline is above the line's.
            let cross_offset = match (baselines[index], baseline_groups[line_index]) {
                (Some(baseline), Some((above, _))) => above - baseline,
                _ => aligned_offset(alignment, line_cross - item_cross),
            };
            let rect = axis_rect(
                axis,
                main_cursor,
                cross_cursor + cross_offset,
                target_main,
                item_cross,
            );

            item_layouts.push(FlexItemLayout {
                rect,
                measured_size: measured[index],
                line: line_index,
            });
            main_cursor += target_main + arranged_main_gap;
        }

        line_layouts.push(FlexLineLayout {
            item_start: line.start,
            item_end: line.end,
            rect: axis_rect(axis, 0.0, cross_cursor, container_main, line_cross),
            baseline: baseline_groups[line_index].map(|(above, _)| cross_cursor + above),
        });
        cross_cursor += line_cross + arranged_cross_gap;
    }

    FlexLayout {
        size,
        items: item_layouts,
        lines: line_layouts,
    }
}

/// The main size of each item of a line, resolved as CSS resolves flexible
/// lengths. The items grow where the room they take up before they flex
/// leaves some over, and shrink where it is more than there is. Free space
/// goes to the items that grow, in proportion to their grow factors. A
/// shortfall comes off the items that shrink, in proportion to their shrink
/// factors times their base sizes. Each flexes from its base size, with its
/// minimum as a floor and its maximum as a ceiling: an item that reaches
/// either stays there, and what it could not take is shared out again among
/// the rest.
///
/// Unlike CSS, factors that add up to less than one still share out all of
/// the space. Callers that have only the sizes items were measured at, as
/// [`arrange_flex`] has, resolve these sizes a second time from them, and a
/// part-share would then be taken twice.
fn flex_line_main_sizes(
    axis: Axis,
    items: &[FlexItem],
    line_items: &[ResolvedFlexItem],
    container_main: f32,
    main_gap: f32,
    sizes: &mut [f32],
) {
    if !container_main.is_finite() {
        return;
    }
    let count = sizes.len();
    let gap_total = finite_non_negative(main_gap) * count.saturating_sub(1) as f32;
    let available = (container_main - gap_total).max(0.0);
    let growing = sizes.iter().sum::<f32>() < available;
    let base = |index: usize| line_items[index].base_main;
    let factor = |index: usize| {
        let item = &items[index];
        finite_non_negative(if growing { item.grow } else { item.shrink })
    };
    // Growing shares by factor alone. Shrinking takes more from a larger
    // item, so that items reach zero together.
    let weight = |index: usize| {
        if growing {
            factor(index)
        } else {
            factor(index) * base(index)
        }
    };

    // An item that does not flex this way keeps the room it takes up. So does
    // one that a limit already holds past where flexing would start: at a
    // maximum below its base when the line grows, or at a minimum above it
    // when the line shrinks.
    // One work slot per item stores the last clamp adjustment, or None
    // for a frozen item. Keep it across rounds of redistribution.
    let mut moves = (0..count)
        .map(|index| {
            let restricted = if growing {
                base(index) > sizes[index]
            } else {
                base(index) < sizes[index]
            };
            (factor(index) > 0.0 && !restricted).then_some(0.0)
        })
        .collect::<Vec<_>>();
    loop {
        let mut factor_sum = 0.0;
        let mut weight_sum = 0.0;
        let mut taken = 0.0;
        for (index, slot) in moves.iter().enumerate() {
            if slot.is_some() {
                factor_sum += factor(index);
                weight_sum += weight(index);
                taken += base(index);
            } else {
                taken += sizes[index];
            }
        }
        if factor_sum <= FLEX_EPSILON || weight_sum <= FLEX_EPSILON {
            break;
        }
        let free = available - taken;
        let mut violation = 0.0_f32;
        for (index, slot) in moves.iter_mut().enumerate() {
            let Some(moved) = slot else { continue };
            let target = base(index) + free * weight(index) / weight_sum;
            let clamped = target.clamp(
                item_min_main(axis, items[index]),
                item_max_main(axis, items[index]),
            );
            sizes[index] = clamped;
            *moved = clamped - target;
            violation += *moved;
        }
        if violation.abs() <= FLEX_EPSILON {
            break;
        }
        // The items held at a minimum took more than their share, and those
        // held at a maximum less. Whichever outweighs the other stays put,
        // and the rest are shared out again.
        let mut any_frozen = false;
        for slot in &mut moves {
            if slot.is_some_and(|moved| {
                (violation > 0.0 && moved > 0.0) || (violation < 0.0 && moved < 0.0)
            }) {
                *slot = None;
                any_frozen = true;
            }
        }
        if !any_frozen {
            break;
        }
    }
}

/// The depth of a flex whose constraints leave it no choice of one.
fn set_cross_size(axis: Axis, constraints: Constraints) -> Option<f32> {
    let min = axis_cross(axis, constraints.min);
    let max = axis_cross(axis, constraints.max);
    (min.is_finite() && max.is_finite() && min >= max).then_some(min.max(0.0))
}

/// The constraints an item is first measured under, to find what its basis
/// comes to.
fn flex_probe_constraints(
    style: FlexStyle,
    item: FlexItem,
    constraints: Constraints,
    sized_by_items: bool,
    line_depth: Option<f32>,
) -> Constraints {
    let axis = style.axis;
    let basis = if probes_content(item, sized_by_items) {
        FlexBasis::Auto
    } else {
        item.basis
    };
    let (min_main, max_main) = match basis {
        // What the content asks for is the base size the item flexes from,
        // and the item's own limits apply only after that.
        FlexBasis::Auto => (0.0, axis_main(axis, constraints.max).max(0.0)),
        FlexBasis::Points(points) => item_main_range(axis, item, finite_non_negative(points)),
        FlexBasis::Fraction(fraction) => item_main_range(
            axis,
            item,
            flex_fraction_constraint_main_size(axis, constraints, finite_non_negative(fraction)),
        ),
        FlexBasis::GapAwareFraction(fraction) => item_main_range(
            axis,
            item,
            flex_gap_aware_fraction_constraint_main_size(
                axis,
                constraints,
                style.main_gap,
                finite_non_negative(fraction),
            ),
        ),
    };
    let (min_cross, max_cross) = flex_cross_range(style, item, constraints, line_depth);

    axis_constraints(axis, min_main, max_main, min_cross, max_cross)
}

/// Whether an item is first measured for what its content asks for: one sized
/// by its content, or one that grows from a set basis in a flex sized by its
/// items, which makes room for that content.
fn probes_content(item: FlexItem, sized_by_items: bool) -> bool {
    matches!(item.basis, FlexBasis::Auto) || (sized_by_items && grows_from_set_basis(item))
}

/// `constraints` with their main-axis maximum set to `max_main`.
fn with_main_max(axis: Axis, constraints: Constraints, max_main: f32) -> Constraints {
    let mut constraints = constraints;
    match axis {
        Axis::Horizontal => constraints.max.width = max_main,
        Axis::Vertical => constraints.max.height = max_main,
    }
    constraints
}

/// From the item's minimum up to `limit`, within the item's own limits.
fn item_main_range(axis: Axis, item: FlexItem, limit: f32) -> (f32, f32) {
    let min_main = item_min_main(axis, item);
    (min_main, limit.min(item_max_main(axis, item)).max(min_main))
}

/// The constraints an item is measured under once its main size is resolved.
fn flex_item_constraints(
    style: FlexStyle,
    item: FlexItem,
    constraints: Constraints,
    resolved_main: f32,
    line_depth: Option<f32>,
) -> Constraints {
    let (min_cross, max_cross) = flex_cross_range(style, item, constraints, line_depth);
    let resolved_main = finite_non_negative(resolved_main).clamp(
        item_min_main(style.axis, item),
        item_max_main(style.axis, item),
    );

    axis_constraints(
        style.axis,
        resolved_main,
        resolved_main,
        min_cross,
        max_cross,
    )
}

/// How deep an item may be when it is measured. An item that stretches is
/// as deep as its line where that depth is known. Otherwise the item is as
/// deep as its content asks, up to the depth the flex may have, and the
/// depth of its line follows from that.
fn flex_cross_range(
    style: FlexStyle,
    item: FlexItem,
    constraints: Constraints,
    line_depth: Option<f32>,
) -> (f32, f32) {
    let min_cross = item_min_cross(style.axis, item);
    let max_cross = item_max_cross(style.axis, item);
    let alignment = item.align_self.unwrap_or(style.align_items);
    if let Some(depth) = line_depth
        && alignment == Alignment::Stretch
    {
        let depth = depth.clamp(min_cross, max_cross);
        return (depth, depth);
    }
    let available = axis_cross(style.axis, constraints.max)
        .min(max_cross)
        .max(0.0);
    (min_cross.min(available), available)
}

fn arranged_cross_size(
    axis: Axis,
    item: FlexItem,
    alignment: Alignment,
    measured_size: Size,
    line_cross: f32,
) -> f32 {
    let min = item_min_cross(axis, item);
    let max = item_max_cross(axis, item);
    if alignment == Alignment::Stretch {
        line_cross.clamp(min, max)
    } else {
        axis_cross(axis, measured_size)
            .min(line_cross)
            .clamp(min, max)
    }
}

fn basis_main_size(
    axis: Axis,
    main_gap: f32,
    basis: FlexBasis,
    constraints: Constraints,
    measured_size: Size,
) -> f32 {
    match basis {
        FlexBasis::Auto => axis_main(axis, measured_size),
        FlexBasis::Points(points) => finite_non_negative(points),
        FlexBasis::Fraction(fraction) => {
            let available = axis_main(axis, constraints.max);
            if available.is_finite() {
                available.max(0.0) * finite_non_negative(fraction)
            } else {
                axis_main(axis, measured_size)
            }
        }
        FlexBasis::GapAwareFraction(fraction) => {
            let available = axis_main(axis, constraints.max);
            if available.is_finite() {
                gap_aware_fraction_basis(
                    available.max(0.0),
                    main_gap,
                    finite_non_negative(fraction),
                )
            } else {
                axis_main(axis, measured_size)
            }
        }
    }
}

fn flex_fraction_constraint_main_size(axis: Axis, constraints: Constraints, fraction: f32) -> f32 {
    let available = axis_main(axis, constraints.max);
    if available.is_finite() {
        available.max(0.0) * fraction
    } else {
        available
    }
}

fn flex_gap_aware_fraction_constraint_main_size(
    axis: Axis,
    constraints: Constraints,
    main_gap: f32,
    fraction: f32,
) -> f32 {
    let available = axis_main(axis, constraints.max);
    if available.is_finite() {
        gap_aware_fraction_basis(available.max(0.0), main_gap, fraction)
    } else {
        available
    }
}

fn gap_aware_fraction_basis(available: f32, gap: f32, fraction: f32) -> f32 {
    let gap_share = (1.0 - fraction).max(0.0);
    (available * fraction - finite_non_negative(gap) * gap_share).max(0.0)
}

fn cross_distribution(
    alignment: FlexAlignContent,
    count: usize,
    gap: f32,
    extra: f32,
) -> (f32, f32, f32) {
    if count == 0 || extra <= 0.0 {
        return (0.0, gap, 0.0);
    }

    match alignment {
        FlexAlignContent::Start => (0.0, gap, 0.0),
        FlexAlignContent::Center => (extra * 0.5, gap, 0.0),
        FlexAlignContent::End => (extra, gap, 0.0),
        FlexAlignContent::Stretch => (0.0, gap, extra / count as f32),
        FlexAlignContent::SpaceBetween if count > 1 => {
            (0.0, gap + (extra / (count - 1) as f32), 0.0)
        }
        FlexAlignContent::SpaceAround => {
            let distributed = extra / count as f32;
            (distributed * 0.5, gap + distributed, 0.0)
        }
        FlexAlignContent::SpaceEvenly => {
            let distributed = extra / (count + 1) as f32;
            (distributed, gap + distributed, 0.0)
        }
        FlexAlignContent::SpaceBetween => (0.0, gap, 0.0),
    }
}

fn main_distribution(justify: FlexJustify, count: usize, gap: f32, leftover: f32) -> (f32, f32) {
    if count == 0 || leftover <= 0.0 {
        return (0.0, gap);
    }

    match justify {
        FlexJustify::Start => (0.0, gap),
        FlexJustify::Center => (leftover * 0.5, gap),
        FlexJustify::End => (leftover, gap),
        FlexJustify::SpaceBetween if count > 1 => (0.0, gap + (leftover / (count - 1) as f32)),
        FlexJustify::SpaceAround => {
            let distributed = leftover / count as f32;
            (distributed * 0.5, gap + distributed)
        }
        FlexJustify::SpaceEvenly => {
            let distributed = leftover / (count + 1) as f32;
            (distributed, gap + distributed)
        }
        FlexJustify::SpaceBetween => (0.0, gap),
    }
}

fn clamp_item_size(item: FlexItem, size: Size) -> Size {
    Size::new(
        size.width.clamp(
            finite_non_negative(item.min_size.width),
            item_max_width(item),
        ),
        size.height.clamp(
            finite_non_negative(item.min_size.height),
            item_max_height(item),
        ),
    )
}

fn axis_constraints(
    axis: Axis,
    min_main: f32,
    max_main: f32,
    min_cross: f32,
    max_cross: f32,
) -> Constraints {
    match axis {
        Axis::Horizontal => Constraints::new(
            Size::new(min_main, min_cross),
            Size::new(max_main, max_cross),
        ),
        Axis::Vertical => Constraints::new(
            Size::new(min_cross, min_main),
            Size::new(max_cross, max_main),
        ),
    }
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

fn axis_rect(axis: Axis, main: f32, cross: f32, main_size: f32, cross_size: f32) -> Rect {
    match axis {
        Axis::Horizontal => Rect::new(main, cross, main_size, cross_size),
        Axis::Vertical => Rect::new(cross, main, cross_size, main_size),
    }
}

fn aligned_offset(alignment: Alignment, remaining: f32) -> f32 {
    let remaining = remaining.max(0.0);
    match alignment {
        Alignment::Start | Alignment::Stretch | Alignment::Baseline => 0.0,
        Alignment::Center => remaining * 0.5,
        Alignment::End => remaining,
    }
}

fn item_min_main(axis: Axis, item: FlexItem) -> f32 {
    axis_main(axis, item.min_size).max(0.0)
}

fn item_max_main(axis: Axis, item: FlexItem) -> f32 {
    axis_main(axis, Size::new(item_max_width(item), item_max_height(item)))
        .max(item_min_main(axis, item))
}

fn item_min_cross(axis: Axis, item: FlexItem) -> f32 {
    axis_cross(axis, item.min_size).max(0.0)
}

fn item_max_cross(axis: Axis, item: FlexItem) -> f32 {
    axis_cross(axis, Size::new(item_max_width(item), item_max_height(item)))
        .max(item_min_cross(axis, item))
}

fn item_max_width(item: FlexItem) -> f32 {
    non_negative_or_infinity(item.max_size.width).max(finite_non_negative(item.min_size.width))
}

fn item_max_height(item: FlexItem) -> f32 {
    non_negative_or_infinity(item.max_size.height).max(finite_non_negative(item.min_size.height))
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn non_negative_or_infinity(value: f32) -> f32 {
    if value.is_nan() || value < 0.0 {
        0.0
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{
        Alignment, Constraints, FlexAlignContent, FlexItem, FlexItemMeasure, FlexJustify,
        FlexStyle, FlexWrap, LayoutContext, arrange_flex, flex_layout,
    };
    use sui_core::{Color, DpiInfo, ImageHandle, Rect, Size};
    use sui_scene::{ImageRegistry, RegisteredImage};
    use sui_text::{FontRegistry, TextStyle, TextSystem};

    fn assert_rect_approx_eq(actual: Rect, expected: Rect) {
        assert!((actual.x() - expected.x()).abs() < 0.001);
        assert!((actual.y() - expected.y()).abs() < 0.001);
        assert!((actual.width() - expected.width()).abs() < 0.001);
        assert!((actual.height() - expected.height()).abs() < 0.001);
    }

    #[test]
    fn layout_context_hands_out_the_font_registry_it_lays_text_out_with() {
        let fonts = Arc::new(FontRegistry::new());
        let layout = LayoutContext::new(
            DpiInfo::new(1.0, None, Size::ZERO, Size::ZERO),
            Arc::new(TextSystem::new()),
            Arc::clone(&fonts),
            Arc::new(ImageRegistry::new()),
        );
        assert!(Arc::ptr_eq(layout.font_registry(), &fonts));
        // A context for a child widget is a clone, with the same fonts.
        assert!(Arc::ptr_eq(layout.clone().font_registry(), &fonts));
    }

    #[test]
    fn layout_context_measures_text_and_images_without_runtime_widget_state() {
        let mut images = ImageRegistry::new();
        images.insert(
            ImageHandle::new(7),
            RegisteredImage::from_rgba8(4, 2, vec![255; 4 * 2 * 4]).unwrap(),
        );

        let layout = LayoutContext::new(
            DpiInfo::new(
                2.0,
                Some(192.0),
                Size::new(320.0, 180.0),
                Size::new(640.0, 360.0),
            ),
            Arc::new(TextSystem::new()),
            Arc::new(FontRegistry::new()),
            Arc::new(images),
        );

        let measurement = layout
            .measure_text("hello", TextStyle::new(Color::WHITE))
            .unwrap();

        assert!(measurement.width > 0.0);
        assert_eq!(layout.dpi().effective_dpi(), 192.0);
        assert_eq!(
            layout.image_size(ImageHandle::new(7)),
            Some(Size::new(4.0, 2.0))
        );
    }

    #[test]
    fn main_axis_query_stops_after_the_basis_and_overflow_probes() {
        let items = [FlexItem::new(), FlexItem::new()];
        let limits = Constraints::new(Size::ZERO, Size::new(80.0, 40.0));
        let mut calls = Vec::new();
        let main = super::flex_main_size(FlexStyle::horizontal(), &items, limits, |i, c| {
            calls.push((i, c.max.width));
            c.clamp(Size::new([20.0, 120.0][i], 10.0)).width
        });
        assert_eq!(main, 80.0);
        assert_eq!(calls, [(0, 80.0), (1, 80.0), (1, f32::INFINITY)]);
    }

    #[test]
    fn phased_flex_commits_even_when_probe_constraints_are_unchanged() {
        use super::{FlexMeasurePhase, flex_layout_with_probes};
        let items = [FlexItem::fill()];
        let constraints = Constraints::tight(Size::ZERO);
        let mut phases = Vec::new();
        let layout = flex_layout_with_probes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            constraints,
            |_, c, phase| {
                phases.push((phase, c));
                Size::ZERO
            },
        );
        assert_eq!(phases.len(), 2);
        assert_eq!(phases[0].0, FlexMeasurePhase::Probe);
        assert_eq!(phases[1].0, FlexMeasurePhase::Commit);
        assert_eq!(phases[0].1, phases[1].1);
        assert_eq!(
            layout,
            flex_layout(
                FlexStyle::horizontal().align_items(Alignment::Start),
                &items,
                constraints,
                |_, _| { Size::ZERO }
            )
        );
    }

    #[test]
    fn flex_layout_distributes_grow_space() {
        let items = [
            FlexItem::new(),
            FlexItem::new().grow(1.0),
            FlexItem::new().grow(2.0),
        ];
        let measured = [
            Size::new(20.0, 10.0),
            Size::new(10.0, 10.0),
            Size::new(10.0, 10.0),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::tight(Size::new(100.0, 20.0)),
            |index, _| measured[index],
        );

        assert_eq!(layout.size, Size::new(100.0, 20.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(20.0, 0.0, 30.0, 10.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(50.0, 0.0, 50.0, 10.0));
    }

    #[test]
    fn flex_layout_keeps_going_under_constraints_that_cannot_hold_a_size() {
        let items = [FlexItem::default(), FlexItem::fill()];
        for constraints in [
            Constraints::new(Size::new(80.0, 30.0), Size::new(40.0, 10.0)),
            Constraints::new(Size::new(f32::NAN, 0.0), Size::new(100.0, f32::NAN)),
        ] {
            let layout = flex_layout(
                FlexStyle::horizontal().align_items(Alignment::Start),
                &items,
                constraints,
                |_, _| Size::new(f32::NAN, 12.0),
            );
            assert!(!layout.size.width.is_nan() && !layout.size.height.is_nan());
        }
    }

    #[test]
    fn flex_item_fill_creates_equal_columns() {
        let items = [FlexItem::fill(), FlexItem::fill()];
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::tight(Size::new(100.0, 12.0)),
            |_, _| Size::new(20.0, 10.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 50.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(50.0, 0.0, 50.0, 10.0));
    }

    #[test]
    fn flex_layout_remeasures_grown_children_at_their_resolved_main_size() {
        let items = [FlexItem::flex(1.0)];
        let mut seen = Vec::new();
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::new(Size::new(240.0, 0.0), Size::new(240.0, 200.0)),
            |_, constraints| {
                seen.push(constraints);
                if constraints.max.width <= 1.0 {
                    Size::new(constraints.max.width, 160.0)
                } else {
                    Size::new(constraints.max.width, 20.0)
                }
            },
        );

        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].max.width, 0.0);
        assert_eq!(seen[1].min.width, 240.0);
        assert_eq!(seen[1].max.width, 240.0);
        assert_eq!(layout.size, Size::new(240.0, 20.0));
        assert_eq!(layout.items[0].measured_size, Size::new(240.0, 20.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 240.0, 20.0));
    }

    #[test]
    fn flex_layout_supports_fraction_basis() {
        let items = [
            FlexItem::new().basis_fraction(0.25),
            FlexItem::new().basis_fraction(0.75),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::tight(Size::new(200.0, 12.0)),
            |_, _| Size::new(10.0, 10.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 50.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(50.0, 0.0, 150.0, 10.0));
    }

    #[test]
    fn flex_layout_supports_gap_aware_fraction_basis() {
        let items = [
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_items(Alignment::Start)
                .gap(10.0),
            &items,
            Constraints::tight(Size::new(320.0, 12.0)),
            |_, _| Size::new(10.0, 10.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 100.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(110.0, 0.0, 100.0, 10.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(220.0, 0.0, 100.0, 10.0));
    }

    #[test]
    fn flex_layout_wraps_gap_aware_fraction_lines_after_full_rows() {
        let items = [
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
            FlexItem::new().basis_gap_aware_fraction(1.0 / 3.0),
            FlexItem::new().basis_gap_aware_fraction(0.5),
            FlexItem::new().basis_gap_aware_fraction(0.5),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_items(Alignment::Start)
                .align_content(FlexAlignContent::Start)
                .wrap(FlexWrap::Wrap)
                .gap(10.0),
            &items,
            Constraints::tight(Size::new(320.0, 100.0)),
            |_, _| Size::new(10.0, 10.0),
        );

        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.items[0].line, 0);
        assert_eq!(layout.items[2].line, 0);
        assert_eq!(layout.items[3].line, 1);
        assert_eq!(layout.items[4].line, 1);
        assert_rect_approx_eq(layout.items[3].rect, Rect::new(0.0, 20.0, 155.0, 10.0));
        assert_rect_approx_eq(layout.items[4].rect, Rect::new(165.0, 20.0, 155.0, 10.0));
    }

    #[test]
    fn flex_layout_redistributes_grow_space_after_max_clamp() {
        let items = [FlexItem::fill().max_width(20.0), FlexItem::fill()];
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::tight(Size::new(100.0, 12.0)),
            |_, _| Size::new(0.0, 10.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(20.0, 0.0, 80.0, 10.0));
    }

    #[test]
    fn flex_layout_shrinks_items_when_space_is_tight() {
        let items = [
            FlexItem::new().min_width(20.0),
            FlexItem::new().min_width(20.0),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Constraints::tight(Size::new(100.0, 12.0)),
            |index, _| {
                if index == 0 {
                    Size::new(80.0, 10.0)
                } else {
                    Size::new(40.0, 10.0)
                }
            },
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 66.666664, 10.0));
        assert_rect_approx_eq(
            layout.items[1].rect,
            Rect::new(66.666664, 0.0, 33.333332, 10.0),
        );
    }

    /// Lays out children that want `natural` sizes and take whatever their
    /// constraints allow, the way a box of a preferred size does.
    fn layout_boxes(
        style: FlexStyle,
        items: &[FlexItem],
        constraints: Constraints,
        natural: &[Size],
    ) -> super::FlexLayout {
        flex_layout(style, items, constraints, |index, child| {
            child.clamp(natural[index])
        })
    }

    fn assert_approx_eq(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.01,
            "expected {expected}, got {actual}"
        );
    }

    fn widths(layout: &super::FlexLayout) -> Vec<f32> {
        layout.items.iter().map(|item| item.rect.width()).collect()
    }

    #[test]
    fn flex_layout_shares_out_again_what_an_item_at_its_minimum_cannot_give() {
        let wide = Size::new(100.0, 10.0);
        // Both would give up 40, but the first stops at 90: the second
        // gives up the rest, and the line fits.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new().min_width(90.0), FlexItem::new()],
            Constraints::tight(Size::new(120.0, 20.0)),
            &[wide, wide],
        );
        assert_eq!(widths(&layout), [90.0, 30.0]);

        // The same with one item of three held at its minimum.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[
                FlexItem::new(),
                FlexItem::new().min_width(80.0),
                FlexItem::new(),
            ],
            Constraints::tight(Size::new(180.0, 20.0)),
            &[wide, wide, wide],
        );
        assert_eq!(widths(&layout), [50.0, 80.0, 50.0]);

        // Items that cannot all fit at their minimums stay at them.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[
                FlexItem::new().min_width(90.0),
                FlexItem::new().min_width(70.0),
            ],
            Constraints::tight(Size::new(120.0, 20.0)),
            &[wide, wide],
        );
        assert_eq!(widths(&layout), [90.0, 70.0]);
    }

    #[test]
    fn flex_layout_shares_out_again_what_an_item_at_its_maximum_cannot_take() {
        let narrow = Size::new(20.0, 10.0);
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[
                FlexItem::new().grow(1.0).max_width(40.0),
                FlexItem::new().grow(1.0),
                FlexItem::new(),
            ],
            Constraints::tight(Size::new(200.0, 20.0)),
            &[narrow, narrow, narrow],
        );
        assert_eq!(widths(&layout), [40.0, 140.0, 20.0]);
    }

    #[test]
    fn flex_factors_share_out_all_the_space_whatever_they_add_up_to() {
        // CSS would share out half of the 80 that is free.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new().grow(0.5)],
            Constraints::tight(Size::new(100.0, 20.0)),
            &[Size::new(20.0, 10.0)],
        );
        assert_eq!(widths(&layout), [100.0]);

        // Laid out again from the sizes it gave, as when a flex is
        // arranged, the line stays as it is.
        let again = arrange_flex(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new().grow(0.5)],
            Size::new(100.0, 20.0),
            &[Size::new(100.0, 10.0)],
        );
        assert_eq!(widths(&again), [100.0]);
    }

    #[test]
    fn flex_sized_by_its_items_makes_room_for_what_growing_items_hold() {
        let free = |width: f32| Constraints::new(Size::ZERO, Size::new(width, 60.0));
        let boxed = |width: f32| Size::new(width, 10.0);

        // A filling item is as wide as what it holds, where before it was
        // given no room.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new(), FlexItem::fill()],
            free(200.0),
            &[boxed(40.0), boxed(40.0)],
        );
        assert_approx_eq(layout.size.width, 80.0);
        assert_eq!(widths(&layout), [40.0, 40.0]);

        // Items that share the room equally are each as wide as the widest
        // needs, with the gap between them.
        let layout = layout_boxes(
            FlexStyle::horizontal()
                .align_items(Alignment::Start)
                .gap(10.0),
            &[FlexItem::flex(1.0), FlexItem::flex(1.0)],
            free(400.0),
            &[boxed(40.0), boxed(100.0)],
        );
        assert_approx_eq(layout.size.width, 210.0);
        assert_eq!(widths(&layout), [100.0, 100.0]);

        // An item with twice the share needs half the room for each unit.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::flex(1.0), FlexItem::flex(2.0)],
            free(400.0),
            &[boxed(30.0), boxed(100.0)],
        );
        assert_approx_eq(layout.size.width, 150.0);
        assert_eq!(widths(&layout), [50.0, 100.0]);

        // The flex is still no longer than it may be.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new(), FlexItem::fill()],
            free(120.0),
            &[boxed(40.0), boxed(100.0)],
        );
        assert_approx_eq(layout.size.width, 120.0);
        assert_eq!(widths(&layout), [40.0, 80.0]);

        // A spacer holds nothing and asks for nothing.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new(), FlexItem::fill(), FlexItem::new()],
            free(200.0),
            &[boxed(40.0), boxed(0.0), boxed(30.0)],
        );
        assert_approx_eq(layout.size.width, 70.0);
        assert_eq!(widths(&layout), [40.0, 0.0, 30.0]);

        // Down a column the same holds for depth.
        let layout = layout_boxes(
            FlexStyle::vertical().align_items(Alignment::Start),
            &[FlexItem::new(), FlexItem::fill()],
            Constraints::new(Size::ZERO, Size::new(60.0, 200.0)),
            &[Size::new(20.0, 10.0), Size::new(20.0, 30.0)],
        );
        assert_approx_eq(layout.size.height, 40.0);
    }

    #[test]
    fn flex_of_a_set_size_gives_filling_items_the_room_that_is_left() {
        // The size is set: what a filling item holds does not change it.
        let layout = layout_boxes(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new(), FlexItem::fill()],
            Constraints::tight(Size::new(200.0, 20.0)),
            &[Size::new(40.0, 10.0), Size::new(300.0, 10.0)],
        );
        assert_approx_eq(layout.size.width, 200.0);
        assert_eq!(widths(&layout), [40.0, 160.0]);
    }

    #[test]
    fn flex_layout_wraps_lines_with_cross_gap() {
        let items = [FlexItem::new(), FlexItem::new(), FlexItem::new()];
        let measured = [
            Size::new(30.0, 10.0),
            Size::new(30.0, 10.0),
            Size::new(30.0, 10.0),
        ];
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_items(Alignment::Start)
                .align_content(FlexAlignContent::Start)
                .wrap(FlexWrap::Wrap)
                .gap(5.0),
            &items,
            Constraints::tight(Size::new(50.0, 40.0)),
            |index, _| measured[index],
        );

        assert_eq!(layout.lines.len(), 3);
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 30.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(0.0, 15.0, 30.0, 10.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(0.0, 30.0, 30.0, 10.0));
    }

    #[test]
    fn flex_layout_justifies_remaining_space_between_items() {
        let items = [FlexItem::new(), FlexItem::new(), FlexItem::new()];
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_items(Alignment::Start)
                .justify(FlexJustify::SpaceBetween),
            &items,
            Constraints::tight(Size::new(100.0, 10.0)),
            |_, _| Size::new(10.0, 10.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(45.0, 0.0, 10.0, 10.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(90.0, 0.0, 10.0, 10.0));
    }

    #[test]
    fn flex_layout_stretches_items_and_lines_on_cross_axis() {
        let items = [FlexItem::new(), FlexItem::new()];
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_items(Alignment::Stretch)
                .align_content(FlexAlignContent::Stretch),
            &items,
            Constraints::tight(Size::new(60.0, 20.0)),
            |_, _| Size::new(20.0, 8.0),
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 20.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(20.0, 0.0, 20.0, 20.0));
    }

    #[test]
    fn flex_that_does_not_wrap_aligns_items_within_its_whole_depth() {
        let items = [
            FlexItem::new(),
            FlexItem::new().align_self(Alignment::End),
            FlexItem::new().align_self(Alignment::Stretch),
            FlexItem::new().align_self(Alignment::Start),
        ];
        // A row deeper than its content, as when a parent stretches it.
        let layout = arrange_flex(
            FlexStyle::horizontal().align_items(Alignment::Center),
            &items,
            Size::new(80.0, 30.0),
            &[Size::new(10.0, 8.0); 4],
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 11.0, 10.0, 8.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(10.0, 22.0, 10.0, 8.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(20.0, 0.0, 10.0, 30.0));
        assert_rect_approx_eq(layout.items[3].rect, Rect::new(30.0, 0.0, 10.0, 8.0));
        assert_rect_approx_eq(layout.lines[0].rect, Rect::new(0.0, 0.0, 80.0, 30.0));

        // The same holds down a column that is wider than its content.
        let layout = flex_layout(
            FlexStyle::vertical().align_items(Alignment::Center),
            &[FlexItem::new()],
            Constraints::tight(Size::new(40.0, 20.0)),
            |_, _| Size::new(10.0, 8.0),
        );
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(15.0, 0.0, 10.0, 8.0));
    }

    #[test]
    fn flex_that_does_not_wrap_has_no_lines_for_align_content_to_place() {
        for align_content in [
            FlexAlignContent::Start,
            FlexAlignContent::Center,
            FlexAlignContent::End,
            FlexAlignContent::SpaceAround,
        ] {
            let layout = arrange_flex(
                FlexStyle::horizontal()
                    .align_items(Alignment::Center)
                    .align_content(align_content),
                &[FlexItem::new()],
                Size::new(40.0, 30.0),
                &[Size::new(10.0, 8.0)],
            );
            assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 11.0, 10.0, 8.0));
        }
    }

    #[test]
    fn wrapping_flex_aligns_items_within_their_own_line() {
        // Two lines of 10 and 20 deep in a flex 50 deep: each item is
        // centered in its line, and the lines start at the top.
        let layout = flex_layout(
            FlexStyle::horizontal()
                .align_content(FlexAlignContent::Start)
                .wrap(FlexWrap::Wrap)
                .align_items(Alignment::Center),
            &[FlexItem::new(), FlexItem::new(), FlexItem::new()],
            Constraints::tight(Size::new(50.0, 50.0)),
            |index, _| {
                [
                    Size::new(30.0, 10.0),
                    Size::new(30.0, 20.0),
                    Size::new(10.0, 8.0),
                ][index]
            },
        );
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 30.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(0.0, 10.0, 30.0, 20.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(30.0, 16.0, 10.0, 8.0));
    }

    #[test]
    fn flex_style_starts_as_a_css_flex_container_does() {
        for style in [FlexStyle::horizontal(), FlexStyle::vertical()] {
            assert_eq!(style.wrap, FlexWrap::NoWrap);
            assert_eq!(style.justify, FlexJustify::Start);
            assert_eq!(style.align_items, Alignment::Stretch);
            assert_eq!(style.align_content, FlexAlignContent::Stretch);
        }
    }

    #[test]
    fn stretched_items_are_as_deep_as_their_line_where_the_depth_is_free() {
        // A row that may be up to 300 deep is as deep as its deepest item,
        // and the other item stretches to that.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(200.0, 300.0)),
            &[Size::new(40.0, 10.0), Size::new(40.0, 30.0)],
        );
        assert_eq!(layout.size, Size::new(80.0, 30.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 40.0, 30.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(40.0, 0.0, 40.0, 30.0));

        // Across a column the same holds for width.
        let layout = layout_boxes(
            FlexStyle::vertical(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(300.0, 200.0)),
            &[Size::new(60.0, 10.0), Size::new(90.0, 10.0)],
        );
        assert_eq!(layout.size, Size::new(90.0, 20.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 90.0, 10.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(0.0, 10.0, 90.0, 10.0));
    }

    #[test]
    fn stretched_items_fill_a_flex_of_a_set_depth_within_their_own_limits() {
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[
                FlexItem::new(),
                FlexItem::new().max_height(15.0),
                FlexItem::new().align_self(Alignment::Center),
            ],
            Constraints::tight(Size::new(200.0, 40.0)),
            &[Size::new(40.0, 10.0); 3],
        );
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 40.0, 40.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(40.0, 0.0, 40.0, 15.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(80.0, 15.0, 40.0, 10.0));
    }

    #[test]
    fn an_item_that_stretches_is_measured_again_at_the_depth_of_its_line() {
        use super::{FlexMeasurePhase, flex_layout_with_probes};
        let natural = [Size::new(40.0, 10.0), Size::new(40.0, 30.0)];
        let mut asked = [Vec::new(), Vec::new()];
        let layout = flex_layout_with_probes(
            FlexStyle::horizontal(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(200.0, 300.0)),
            |index, constraints, phase| {
                if phase == FlexMeasurePhase::Commit {
                    asked[index].push(constraints);
                }
                constraints.clamp(natural[index])
            },
        );
        // The shallow item is first asked how deep its content is, and then
        // to fill its line.
        assert_eq!(
            asked[0],
            [
                Constraints::new(Size::new(40.0, 0.0), Size::new(40.0, 300.0)),
                Constraints::tight(Size::new(40.0, 30.0)),
            ]
        );
        // The deepest item is as deep as the line already.
        assert_eq!(asked[1].len(), 1);
        assert_eq!(layout.items[0].measured_size, Size::new(40.0, 30.0));

        // Where the depth of the flex is set, an item is asked once, at
        // that depth.
        let mut asked = Vec::new();
        flex_layout_with_probes(
            FlexStyle::horizontal(),
            &[FlexItem::new()],
            Constraints::tight(Size::new(100.0, 40.0)),
            |_, constraints, phase| {
                if phase == FlexMeasurePhase::Commit {
                    asked.push(constraints);
                }
                constraints.clamp(Size::new(40.0, 10.0))
            },
        );
        assert_eq!(asked, [Constraints::tight(Size::new(40.0, 40.0))]);
    }

    #[test]
    fn lines_of_a_wrapping_flex_share_the_depth_it_has_to_spare() {
        // Two lines of 10 and 20 deep in a flex 50 deep: each takes half of
        // the 20 to spare, and the item in it stretches to fill it.
        let layout = layout_boxes(
            FlexStyle::horizontal().wrap(FlexWrap::Wrap),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::tight(Size::new(50.0, 50.0)),
            &[Size::new(30.0, 10.0), Size::new(30.0, 20.0)],
        );
        assert_rect_approx_eq(layout.lines[0].rect, Rect::new(0.0, 0.0, 50.0, 20.0));
        assert_rect_approx_eq(layout.lines[1].rect, Rect::new(0.0, 20.0, 50.0, 30.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 30.0, 20.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(0.0, 20.0, 30.0, 30.0));

        // Where the depth is free there is none to spare, and each line is
        // as deep as its deepest item.
        let layout = layout_boxes(
            FlexStyle::horizontal().wrap(FlexWrap::Wrap),
            &[FlexItem::new(), FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(50.0, 200.0)),
            &[
                Size::new(20.0, 10.0),
                Size::new(20.0, 16.0),
                Size::new(30.0, 20.0),
            ],
        );
        assert_eq!(layout.size, Size::new(40.0, 36.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 16.0));
        assert_rect_approx_eq(layout.items[2].rect, Rect::new(0.0, 16.0, 30.0, 20.0));
    }

    #[test]
    fn an_item_minimum_is_a_floor_and_not_a_head_start() {
        let empty = Size::new(0.0, 10.0);
        let row = Constraints::tight(Size::new(900.0, 20.0));
        // Equal shares of 900 are 300 each, which is above the minimum, so
        // the minimum changes nothing.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[
                FlexItem::flex(1.0).min_width(200.0),
                FlexItem::flex(1.0),
                FlexItem::flex(1.0),
            ],
            row,
            &[empty, empty, empty],
        );
        assert_eq!(widths(&layout), [300.0, 300.0, 300.0]);

        // A minimum above the equal share holds its item there, and the
        // others share what is left.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[
                FlexItem::flex(1.0).min_width(400.0),
                FlexItem::flex(1.0),
                FlexItem::flex(1.0),
            ],
            row,
            &[empty, empty, empty],
        );
        assert_eq!(widths(&layout), [400.0, 250.0, 250.0]);

        // An item sized by its content grows from what the content asks
        // for, not from its minimum.
        let small = Size::new(50.0, 10.0);
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[
                FlexItem::new().grow(1.0).min_width(200.0),
                FlexItem::new().grow(1.0),
            ],
            row,
            &[small, small],
        );
        assert_eq!(widths(&layout), [450.0, 450.0]);
    }

    #[test]
    fn an_item_maximum_is_a_ceiling_over_the_size_it_shrinks_from() {
        // Both ask for 300 in a row of 300 and shrink from that alike, until
        // the first is held at its maximum. The second then gives up only
        // what is still missing.
        let wide = Size::new(300.0, 10.0);
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::new().max_width(100.0), FlexItem::new()],
            Constraints::tight(Size::new(300.0, 20.0)),
            &[wide, wide],
        );
        assert_eq!(widths(&layout), [100.0, 200.0]);
    }

    #[test]
    fn a_minimum_does_not_stretch_a_flex_sized_by_its_items() {
        // The first item's minimum is more than its content needs, which
        // asks nothing of the second.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::flex(1.0).min_width(200.0), FlexItem::flex(1.0)],
            Constraints::new(Size::ZERO, Size::new(800.0, 60.0)),
            &[Size::new(50.0, 10.0), Size::new(100.0, 10.0)],
        );
        assert_approx_eq(layout.size.width, 300.0);
        assert_eq!(widths(&layout), [200.0, 100.0]);
    }

    /// Lay out items of `natural` size whose first baselines lie `baselines`
    /// below their tops, or that report none.
    fn layout_with_baselines(
        style: FlexStyle,
        items: &[FlexItem],
        constraints: Constraints,
        natural: &[(Size, Option<f32>)],
    ) -> super::FlexLayout {
        flex_layout(style, items, constraints, |index, child| {
            let (size, baseline) = natural[index];
            FlexItemMeasure::new(child.clamp(size)).baseline(baseline)
        })
    }

    fn tops(layout: &super::FlexLayout) -> Vec<f32> {
        layout.items.iter().map(|item| item.rect.y()).collect()
    }

    #[test]
    fn items_aligned_by_baseline_share_the_first_baseline_of_their_line() {
        // A 30-deep title with its baseline 24 down, a 16-deep caption with
        // its baseline 12 down, and a 20-deep item with its baseline 4 down.
        let natural = [
            (Size::new(40.0, 30.0), Some(24.0)),
            (Size::new(40.0, 16.0), Some(12.0)),
            (Size::new(20.0, 20.0), Some(4.0)),
        ];
        let items = [FlexItem::new(); 3];
        let style = FlexStyle::horizontal().align_items(Alignment::Baseline);
        let layout = layout_with_baselines(
            style,
            &items,
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &natural,
        );
        // Each item's baseline is 24 down the line, which reaches 24 above
        // it and 16 below it, and items keep the depth their content asks.
        assert_eq!(tops(&layout), [0.0, 12.0, 20.0]);
        assert_eq!(layout.size, Size::new(100.0, 40.0));
        assert_eq!(layout.items[2].rect.height(), 20.0);
        assert_eq!(layout.lines[0].baseline, Some(24.0));

        // Arranged from the measures alone, the items land in the same place.
        let measures =
            natural.map(|(size, baseline)| FlexItemMeasure::new(size).baseline(baseline));
        let arranged = arrange_flex(style, &items, layout.size, &measures);
        assert_eq!(arranged.items, layout.items);
        assert_eq!(arranged.lines, layout.lines);
    }

    #[test]
    fn an_item_with_no_baseline_is_aligned_by_its_bottom_edge() {
        let layout = layout_with_baselines(
            FlexStyle::horizontal().align_items(Alignment::Baseline),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &[
                (Size::new(40.0, 30.0), Some(24.0)),
                (Size::new(20.0, 10.0), None),
            ],
        );
        // The box sits on the title's baseline.
        assert_eq!(tops(&layout), [0.0, 14.0]);
        assert_eq!(layout.size.height, 30.0);

        // Sizes alone report no baselines, so every item sits on its bottom
        // edge.
        let layout = arrange_flex(
            FlexStyle::horizontal().align_items(Alignment::Baseline),
            &[FlexItem::new(), FlexItem::new()],
            Size::new(100.0, 30.0),
            &[Size::new(40.0, 30.0), Size::new(20.0, 10.0)],
        );
        assert_eq!(tops(&layout), [0.0, 20.0]);
        assert_eq!(layout.lines[0].baseline, Some(30.0));
    }

    #[test]
    fn each_line_of_a_wrapping_flex_aligns_its_own_baselines() {
        let layout = layout_with_baselines(
            FlexStyle::horizontal()
                .wrap(FlexWrap::Wrap)
                .align_items(Alignment::Baseline),
            &[FlexItem::new(); 4],
            Constraints::new(Size::ZERO, Size::new(90.0, 200.0)),
            &[
                (Size::new(40.0, 30.0), Some(24.0)),
                (Size::new(40.0, 16.0), Some(12.0)),
                (Size::new(40.0, 20.0), Some(8.0)),
                (Size::new(40.0, 10.0), Some(9.0)),
            ],
        );
        // The first line reaches 24 above its baseline and 6 below; the
        // second 9 above and 12 below, and starts where the first ends.
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(tops(&layout), [0.0, 12.0, 31.0, 30.0]);
        assert_rect_approx_eq(layout.lines[0].rect, Rect::new(0.0, 0.0, 80.0, 30.0));
        assert_rect_approx_eq(layout.lines[1].rect, Rect::new(0.0, 30.0, 80.0, 21.0));
        assert_eq!(layout.lines[0].baseline, Some(24.0));
        assert_eq!(layout.lines[1].baseline, Some(39.0));
        assert_eq!(layout.size.height, 51.0);
    }

    #[test]
    fn only_items_that_ask_for_it_align_by_baseline() {
        let natural = [
            (Size::new(40.0, 30.0), Some(24.0)),
            (Size::new(40.0, 16.0), Some(12.0)),
            (Size::new(20.0, 50.0), Some(40.0)),
        ];
        // Two items ask for baseline alignment in a flex that aligns its
        // items at the start; the third, 50 deep, sets the depth of the
        // line and stays at its top.
        let layout = layout_with_baselines(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[
                FlexItem::new().align_self(Alignment::Baseline),
                FlexItem::new().align_self(Alignment::Baseline),
                FlexItem::new(),
            ],
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &natural,
        );
        assert_eq!(tops(&layout), [0.0, 12.0, 0.0]);
        assert_eq!(layout.size.height, 50.0);
        assert_eq!(layout.lines[0].baseline, Some(24.0));

        // In a flex that aligns by baseline, an item can opt out.
        let layout = layout_with_baselines(
            FlexStyle::horizontal().align_items(Alignment::Baseline),
            &[
                FlexItem::new(),
                FlexItem::new(),
                FlexItem::new().align_self(Alignment::End),
            ],
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &natural,
        );
        assert_eq!(tops(&layout), [0.0, 12.0, 0.0]);
        assert_eq!(layout.size.height, 50.0);

        // Where no item aligns by baseline, the line has no baseline.
        let layout = layout_with_baselines(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &[FlexItem::new(); 3],
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &natural,
        );
        assert_eq!(layout.lines[0].baseline, None);
    }

    #[test]
    fn a_column_aligned_by_baseline_places_its_items_at_the_start() {
        let layout = layout_with_baselines(
            FlexStyle::vertical().align_items(Alignment::Baseline),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(200.0, 200.0)),
            &[
                (Size::new(20.0, 30.0), Some(24.0)),
                (Size::new(40.0, 16.0), Some(4.0)),
            ],
        );
        assert_eq!(layout.size, Size::new(40.0, 46.0));
        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 30.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(0.0, 30.0, 40.0, 16.0));
        assert_eq!(layout.lines[0].baseline, None);
    }

    #[test]
    fn items_sized_by_their_content_shrink_in_proportion_to_it() {
        // Each is asked what its content needs with no limit, not what fits
        // in the row: 1000 and 3000 give up the 3600 that is missing in
        // proportion, as CSS shares a shortfall by base size.
        let long = [Size::new(1000.0, 10.0), Size::new(3000.0, 10.0)];
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::tight(Size::new(400.0, 20.0)),
            &long,
        );
        assert_eq!(widths(&layout), [100.0, 300.0]);

        // Down a column the same holds for depth.
        let layout = layout_boxes(
            FlexStyle::vertical(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::tight(Size::new(20.0, 400.0)),
            &[Size::new(10.0, 1000.0), Size::new(10.0, 3000.0)],
        );
        let heights = layout
            .items
            .iter()
            .map(|item| item.rect.height())
            .collect::<Vec<_>>();
        assert_eq!(heights, [100.0, 300.0]);
    }

    #[test]
    fn a_flex_sized_by_its_items_is_no_longer_than_it_may_be() {
        // The items ask for 4000 together. The flex hugs them only up to the
        // 400 it may take, and they shrink in proportion to fit in that.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(400.0, 60.0)),
            &[Size::new(1000.0, 10.0), Size::new(3000.0, 10.0)],
        );
        assert_approx_eq(layout.size.width, 400.0);
        assert_eq!(widths(&layout), [100.0, 300.0]);

        // Items that need less than that still set its length.
        let layout = layout_boxes(
            FlexStyle::horizontal(),
            &[FlexItem::new(), FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(400.0, 60.0)),
            &[Size::new(100.0, 10.0), Size::new(50.0, 10.0)],
        );
        assert_approx_eq(layout.size.width, 150.0);
    }

    #[test]
    fn an_item_longer_than_a_wrapping_flex_has_a_line_of_its_own() {
        // The long item is still too long for any line, so the breaks fall
        // where they did, and it shrinks to the length of its own line.
        let layout = layout_boxes(
            FlexStyle::horizontal()
                .wrap(FlexWrap::Wrap)
                .align_content(FlexAlignContent::Start),
            &[FlexItem::new(), FlexItem::new(), FlexItem::new()],
            Constraints::tight(Size::new(50.0, 60.0)),
            &[
                Size::new(30.0, 10.0),
                Size::new(3000.0, 10.0),
                Size::new(10.0, 10.0),
            ],
        );
        assert_eq!(layout.lines.len(), 3);
        assert_eq!(
            layout
                .items
                .iter()
                .map(|item| item.line)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(widths(&layout), [30.0, 50.0, 10.0]);
    }

    #[test]
    fn an_item_that_fills_what_it_is_offered_fills_the_flex() {
        use super::{FlexMeasurePhase, flex_layout_with_probes};
        // The first item takes all the room it is offered, so it has no
        // size of its own to ask for: with no limit it reports no length, a
        // stand-in, or one too long to be content. Its basis stays the room
        // the flex may take, and it shrinks from that alongside the second.
        let fill = |constraints: Constraints| Size::new(constraints.max.width, 10.0);
        let stand_in = |constraints: Constraints| {
            let width = constraints.max.width;
            Size::new(if width.is_finite() { width } else { 120.0 }, 10.0)
        };
        let too_long = |constraints: Constraints| {
            let width = constraints.max.width;
            Size::new(
                if width.is_finite() {
                    width
                } else {
                    f32::MAX / 4.0
                },
                10.0,
            )
        };
        for filler in [&fill as &dyn Fn(Constraints) -> Size, &stand_in, &too_long] {
            let mut probes = Vec::new();
            let layout = flex_layout_with_probes(
                FlexStyle::horizontal(),
                &[FlexItem::new(), FlexItem::new()],
                Constraints::tight(Size::new(400.0, 20.0)),
                |index, constraints, phase| {
                    if index == 0 && phase == FlexMeasurePhase::Probe {
                        probes.push(constraints.max.width);
                    }
                    if index == 0 {
                        filler(constraints)
                    } else {
                        constraints.clamp(Size::new(200.0, 10.0))
                    }
                },
            );
            assert_eq!(probes, [400.0, f32::INFINITY]);
            assert_approx_eq(layout.size.width, 400.0);
            let shared = widths(&layout);
            assert_approx_eq(shared[0], 266.67);
            assert_approx_eq(shared[1], 133.33);
        }

        // A flex sized by its items takes all the room it may.
        let layout = flex_layout(
            FlexStyle::horizontal(),
            &[FlexItem::new()],
            Constraints::new(Size::ZERO, Size::new(400.0, 60.0)),
            |_, constraints| fill(constraints),
        );
        assert_eq!(layout.size, Size::new(400.0, 10.0));
        assert_eq!(widths(&layout), [400.0]);
    }

    #[test]
    fn arrange_flex_uses_existing_measured_sizes() {
        let items = [FlexItem::new(), FlexItem::new().grow(1.0)];
        let layout = arrange_flex(
            FlexStyle::horizontal().align_items(Alignment::Start),
            &items,
            Size::new(80.0, 12.0),
            &[Size::new(20.0, 8.0), Size::new(10.0, 8.0)],
        );

        assert_rect_approx_eq(layout.items[0].rect, Rect::new(0.0, 0.0, 20.0, 8.0));
        assert_rect_approx_eq(layout.items[1].rect, Rect::new(20.0, 0.0, 60.0, 8.0));
    }
}
