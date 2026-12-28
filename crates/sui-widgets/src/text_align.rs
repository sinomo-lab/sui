//! Painting text in a rect: one line, a wrapped paragraph, or a paragraph
//! laid out during measurement.

use std::ops::Range;

use sui_core::{Color, Point, Rect, Size, WindowId};
use sui_layout::LayoutContext;
use sui_runtime::{MeasureCtx, PaintCtx, window_render_options};
use sui_text::{
    TextAlign, TextDirection, TextDocument, TextFlowDirection, TextLayout, TextLayoutRequest,
    TextMeasurement, TextStyle, TextWrap,
};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) struct AlignedTextLayout {
    pub(crate) rect: Rect,
    origin: Point,
    layout: TextLayout,
    color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HorizontalTextAlignmentMode {
    Advance,
    Optical,
}

#[derive(Debug, Clone, Copy)]
struct HorizontalPlacement {
    rect_x: f32,
    rect_width: f32,
    origin_x: f32,
}

pub(crate) fn aligned_text_rect_for_text(
    ctx: &PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    horizontal_alignment: f32,
) -> Rect {
    aligned_text_rect_for_text_with_mode(
        ctx,
        rect,
        text,
        style,
        line_height,
        horizontal_alignment,
        HorizontalTextAlignmentMode::Advance,
    )
}

pub(crate) fn aligned_text_rect_for_text_with_mode(
    ctx: &PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
) -> Rect {
    if let Some(aligned) = aligned_text_layout_for_text_with_mode(
        ctx,
        rect,
        text,
        style,
        line_height,
        horizontal_alignment,
        horizontal_mode,
    ) {
        return aligned.rect;
    }

    let fallback_measurement = || TextMeasurement {
        width: text.chars().count() as f32 * style.font_size * 0.56,
        height: style.line_height,
        bounds: Rect::ZERO,
        ascent: style.font_size,
        descent: 0.0,
        cap_height: Some(style.font_size),
    };
    let measurement = ctx
        .measure_text(text.to_string(), style.clone())
        .ok()
        .unwrap_or_else(fallback_measurement);
    let placement = horizontal_placement(rect, measurement, horizontal_alignment, horizontal_mode);
    let height = line_height.max(measurement.height).min(rect.height());
    let y = vertically_centered_text_rect_y(ctx, rect, measurement, height);

    Rect::new(placement.rect_x, y, placement.rect_width, height)
}

pub(crate) fn aligned_text_layout_for_text_with_mode(
    ctx: &PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
) -> Option<AlignedTextLayout> {
    aligned_text_layout_for_text_with_mode_and_wrap(
        ctx,
        rect,
        text,
        style,
        line_height,
        horizontal_alignment,
        horizontal_mode,
        TextWrap::Word,
    )
}

fn aligned_text_layout_for_text_with_mode_and_wrap(
    ctx: &PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
    wrap: TextWrap,
) -> Option<AlignedTextLayout> {
    let color = style.color;
    let mut layout_style = style.clone();
    layout_style.color = Color::WHITE;
    let mut document = TextDocument::from_plain_text(text.to_string(), layout_style);
    let paragraph_align = paragraph_alignment(horizontal_alignment, horizontal_mode);
    for paragraph in &mut document.paragraphs {
        paragraph.style.align = paragraph_align;
        paragraph.style.wrap = wrap;
    }
    let layout = ctx
        .layout_text_document(
            TextLayoutRequest::new(document)
                .with_box_size(Size::new(rect.width().max(1.0), rect.height().max(1.0))),
        )
        .ok()?;
    let measurement = layout.measurement();
    let placement = horizontal_placement(rect, measurement, horizontal_alignment, horizontal_mode);
    let aligned_rect = aligned_text_rect_for_layout_with_mode(
        ctx,
        rect,
        &layout,
        line_height,
        horizontal_alignment,
        horizontal_mode,
    );
    Some(AlignedTextLayout {
        origin: Point::new(placement.origin_x, aligned_rect.y()),
        rect: aligned_rect,
        layout,
        color,
    })
}

/// Where text goes vertically in the rect it is painted into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalAlign {
    /// The first line starts at the top.
    Top,
    /// A single line centers on its capital letters, or on its ascent when
    /// optical text centering is off. Several lines center their line boxes,
    /// so a rect exactly as tall as the text leaves it where it was laid out.
    #[default]
    Center,
    /// The last line ends at the bottom.
    Bottom,
}

/// Where text goes in the rect it is painted into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPlacement {
    pub horizontal: TextAlign,
    pub vertical: VerticalAlign,
}

impl TextPlacement {
    pub const fn new(horizontal: TextAlign, vertical: VerticalAlign) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }

    /// At the start, centered vertically: labels in controls.
    pub const START: Self = Self::new(TextAlign::Start, VerticalAlign::Center);
    /// Centered both ways.
    pub const CENTER: Self = Self::new(TextAlign::Center, VerticalAlign::Center);
    /// At the end, centered vertically.
    pub const END: Self = Self::new(TextAlign::End, VerticalAlign::Center);
    /// From the top start corner: running text.
    pub const TOP_START: Self = Self::new(TextAlign::Start, VerticalAlign::Top);
}

impl From<TextAlign> for TextPlacement {
    /// Centered vertically.
    fn from(horizontal: TextAlign) -> Self {
        Self::new(horizontal, VerticalAlign::Center)
    }
}

/// Where along the rect a line or block goes, from 0 (left) to 1 (right).
pub(crate) const fn alignment_fraction(align: TextAlign) -> f32 {
    match align {
        TextAlign::Start | TextAlign::Left | TextAlign::Justified => 0.0,
        TextAlign::Center => 0.5,
        TextAlign::End | TextAlign::Right => 1.0,
    }
}

/// Lays text out: implemented by the measure and paint contexts, and by
/// [`LayoutContext`].
pub trait TextShaper {
    fn shape_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout>;
}

impl TextShaper for LayoutContext {
    fn shape_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout> {
        self.layout_document(request)
    }
}

impl TextShaper for MeasureCtx {
    fn shape_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout> {
        self.layout().layout_document(request)
    }
}

impl TextShaper for PaintCtx {
    fn shape_document(&self, request: TextLayoutRequest) -> sui_core::Result<TextLayout> {
        self.layout_text_document(request)
    }
}

/// Text wrapped to a width and laid out once, to measure and then paint.
///
/// Lay a paragraph out in `measure` and keep it on the widget. `paint` draws
/// the layout that was measured, so the painted lines always fit the size the
/// widget reported.
///
/// ```ignore
/// fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
///     self.paragraph = Paragraph::new(
///         ctx,
///         &self.text,
///         &self.style,
///         TextAlign::Start,
///         constraints.max.width,
///     );
///     constraints.clamp(self.paragraph.size())
/// }
///
/// fn paint(&self, ctx: &mut PaintCtx) {
///     self.paragraph.paint(ctx, ctx.bounds(), VerticalAlign::Top);
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    text: String,
    style: TextStyle,
    align: TextAlign,
    layout: Option<TextLayout>,
    /// The width lines were aligned in.
    box_width: f32,
}

// Both retained paragraphs and immediate paint calls place a single
// line by its ink. Align wrapped lines inside the layout itself.
fn shape_paragraph(
    align: TextAlign,
    max_width: f32,
    shape: impl Fn(sui_text::TextParagraphStyle, Size) -> Option<TextLayout>,
) -> Option<TextLayout> {
    let width = if max_width.is_finite() {
        max_width.max(1.0)
    } else {
        f32::INFINITY
    };
    let request = |align| {
        shape(
            sui_text::TextParagraphStyle {
                align,
                wrap: TextWrap::Word,
                ..Default::default()
            },
            Size::new(width, f32::INFINITY),
        )
    };
    let layout = request(TextAlign::Left);
    if !matches!(align, TextAlign::Left | TextAlign::Start)
        && layout
            .as_ref()
            .is_some_and(|layout| layout.lines().len() > 1)
    {
        request(align).or(layout)
    } else {
        layout
    }
}

impl Paragraph {
    /// Lay out `text` wrapped to `max_width`, or unwrapped when it is
    /// infinite, with each line aligned by `align`.
    pub fn new(
        shaper: &(impl TextShaper + ?Sized),
        text: impl Into<String>,
        style: &TextStyle,
        align: TextAlign,
        max_width: f32,
    ) -> Self {
        let text = text.into();
        let layout = shape_paragraph(align, max_width, |paragraph, size| {
            let mut layout_style = style.clone();
            layout_style.color = Color::WHITE;
            let mut document = TextDocument::from_plain_text(text.clone(), layout_style);
            for p in &mut document.paragraphs {
                p.style = paragraph.clone();
            }
            shaper
                .shape_document(TextLayoutRequest::new(document).with_box_size(size))
                .ok()
        });
        let box_width = layout
            .as_ref()
            .map_or(0.0, |layout| layout.box_size().width);
        Self {
            text,
            style: style.clone(),
            align,
            layout,
            box_width,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The size the text takes: its widest line by the height of its lines.
    pub fn size(&self) -> Size {
        self.layout.as_ref().map_or_else(
            || Size::new(0.0, self.style.line_height),
            |layout| {
                let measurement = layout.measurement();
                Size::new(measurement.width, measurement.height)
            },
        )
    }

    pub fn line_count(&self) -> usize {
        self.layout
            .as_ref()
            .map_or(0, |layout| layout.lines().len())
    }

    /// How far below the top of a rect `height` tall the paragraph's first
    /// baseline lies where [`paint`](Self::paint) draws it with `vertical`.
    /// A widget that paints the paragraph across its bounds returns this,
    /// for the height of its size, from `Widget::first_baseline`. `None`
    /// for a paragraph without lines.
    pub fn first_baseline(
        &self,
        ctx: &MeasureCtx,
        height: f32,
        vertical: VerticalAlign,
    ) -> Option<f32> {
        paragraph_first_baseline(ctx.window_id(), height, self.layout.as_ref()?, vertical)
    }

    /// Paint into `rect`, placed vertically by `vertical` and horizontally by
    /// the alignment the paragraph was laid out with.
    pub fn paint(&self, ctx: &mut PaintCtx, rect: Rect, vertical: VerticalAlign) {
        self.paint_with_color(ctx, rect, vertical, self.style.color);
    }

    /// Paint like [`paint`](Self::paint), in `color` instead of the style's,
    /// for a color that can change without laying the text out again.
    pub fn paint_with_color(
        &self,
        ctx: &mut PaintCtx,
        rect: Rect,
        vertical: VerticalAlign,
        color: Color,
    ) {
        let Some(layout) = &self.layout else {
            if !self.text.is_empty() {
                let style = TextStyle {
                    color,
                    ..self.style.clone()
                };
                ctx.draw_text(rect, self.text.clone(), style);
            }
            return;
        };
        let origin = paragraph_origin(
            ctx,
            rect,
            layout,
            alignment_fraction(self.align),
            self.box_width,
            vertical,
        );
        ctx.draw_text_layout_with_color(origin, layout, color);
    }
}

/// Where to draw `layout` so it sits in `rect`. Lines laid out from the left
/// edge are placed by their ink, a single line centers on its capitals, and a
/// block of lines is placed by its line boxes. A block taller than `rect`
/// starts at its top, and in a rect with room for one line its first line is
/// placed like a single line.
pub(crate) fn paragraph_origin(
    ctx: &PaintCtx,
    rect: Rect,
    layout: &TextLayout,
    horizontal: f32,
    box_width: f32,
    vertical: VerticalAlign,
) -> Point {
    let measurement = layout.measurement();
    let lines = layout.lines();
    let left_aligned = lines.len() <= 1
        || layout
            .paragraphs()
            .iter()
            .all(|paragraph| matches!(paragraph.style.align, TextAlign::Left | TextAlign::Start));
    let x = if left_aligned {
        horizontal_placement(
            rect,
            measurement,
            horizontal,
            HorizontalTextAlignmentMode::Optical,
        )
        .origin_x
    } else {
        rect.x() + (rect.width() - box_width) * horizontal
    };
    let y = rect.y() + paragraph_offset(ctx.window_id(), rect.height(), layout, vertical);
    Point::new(x, y)
}

/// How far below the top of a rect `height` tall [`paragraph_origin`] draws
/// `layout`.
fn paragraph_offset(
    window_id: WindowId,
    height: f32,
    layout: &TextLayout,
    vertical: VerticalAlign,
) -> f32 {
    let measurement = layout.measurement();
    let lines = layout.lines();
    // A rect with room for one line shows the first line, placed as if it
    // were alone, so a one-line slot places text the same whether it wraps
    // or not. A rect is often a size less its padding, which can come out a
    // rounding step lower than the lines the size was measured for, so the
    // second line counts as fitting within a tolerance.
    let (text_height, lone_line) = match lines {
        [line] => (measurement.height, Some(line)),
        [first, second, ..] if height + FIT_TOLERANCE < second.rect.max_y() => {
            (first.rect.max_y(), Some(first))
        }
        _ => (measurement.height, None),
    };
    let room = (height - text_height).max(0.0);
    match vertical {
        VerticalAlign::Top => 0.0,
        VerticalAlign::Bottom => room,
        VerticalAlign::Center => match lone_line {
            Some(line) => height * 0.5 - line.baseline - visual_center_in(window_id, measurement),
            None => room * 0.5,
        },
    }
}

/// How far below the top of a rect `height` tall the first baseline of
/// `layout` lies where [`paragraph_origin`] places it, as text painted by
/// [`Paragraph::paint`] and [`paint_text`] is. `None` for a layout without
/// lines.
pub(crate) fn paragraph_first_baseline(
    window_id: WindowId,
    height: f32,
    layout: &TextLayout,
    vertical: VerticalAlign,
) -> Option<f32> {
    let first = layout.lines().first()?;
    Some(paragraph_offset(window_id, height, layout, vertical) + first.baseline)
}

/// How far below the top of a rect `height` tall the baseline of one line
/// of text measured as `measurement` lies where the single-line paths,
/// [`paint_text_line`] among them, center it.
pub(crate) fn centered_line_baseline(
    window_id: WindowId,
    height: f32,
    measurement: TextMeasurement,
) -> f32 {
    height * 0.5 - visual_center_in(window_id, measurement)
}

/// Paint `text` in `rect`, wrapped to its width and placed by `placement`.
///
/// Pass a [`TextAlign`] for text centered vertically, or a
/// [`TextPlacement`] to place it at the top or bottom. To measure text
/// before painting it, lay it out as a [`Paragraph`] instead.
pub fn paint_text(
    ctx: &mut PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    placement: impl Into<TextPlacement>,
) {
    paint_wrapped(ctx, rect, rect.width(), text, style, placement.into());
}

/// Paint a label in the slot its widget has for it: as [`paint_text`]
/// does, except that a label the slot was measured for is never broken.
///
/// A widget reports the size of its label and its padding, and at paint
/// takes the padding off the size it was given. The slot that leaves can be
/// a rounding step narrower than the label. Wrapped at exactly that width,
/// the label would lose its last word, or its last letter, to a second
/// line. So the label wraps at [`FIT_TOLERANCE`] more than the slot's
/// width, which a label too wide for the slot still exceeds.
pub(crate) fn paint_measured_label(
    ctx: &mut PaintCtx,
    slot: Rect,
    text: &str,
    style: &TextStyle,
    placement: impl Into<TextPlacement>,
) {
    paint_wrapped(
        ctx,
        slot,
        slot.width() + FIT_TOLERANCE,
        text,
        style,
        placement.into(),
    );
}

/// How far below the top of a slot of size `slot` the first baseline of a
/// label lies where [`paint_measured_label`] draws it. `None` for a label
/// that cannot be laid out.
pub(crate) fn measured_label_baseline(
    ctx: &MeasureCtx,
    slot: Size,
    text: &str,
    style: &TextStyle,
    placement: impl Into<TextPlacement>,
) -> Option<f32> {
    let placement = placement.into();
    let white = TextStyle {
        color: Color::WHITE,
        ..style.clone()
    };
    let layout = shape_paragraph(
        placement.horizontal,
        slot.width + FIT_TOLERANCE,
        |paragraph, size| {
            let mut document = TextDocument::from_plain_text(text, white.clone());
            for p in &mut document.paragraphs {
                p.style = paragraph.clone();
            }
            ctx.shape_document(TextLayoutRequest::new(document).with_box_size(size))
                .ok()
        },
    )?;
    paragraph_first_baseline(ctx.window_id(), slot.height, &layout, placement.vertical)
}

/// Paint `text` in `rect`, wrapped at `wrap_width`.
fn paint_wrapped(
    ctx: &mut PaintCtx,
    rect: Rect,
    wrap_width: f32,
    text: &str,
    style: &TextStyle,
    placement: TextPlacement,
) {
    let layout = wrapped_text_layout(ctx, wrap_width, text, style, placement.horizontal);
    if let Some(layout) = layout {
        let origin = paragraph_origin(
            ctx,
            rect,
            &layout,
            alignment_fraction(placement.horizontal),
            layout.box_size().width,
            placement.vertical,
        );
        ctx.draw_text_layout_with_color(origin, &layout, style.color);
    } else if !text.is_empty() {
        ctx.draw_text(rect, text, style.clone());
    }
}

/// The exact shape used by [`paint_text`]. Offscreen labels use its ink
/// and line bounds because arranged bounds alone can exclude visible text.
pub(crate) fn paint_text_layout(
    ctx: &PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    align: TextAlign,
) -> Option<TextLayout> {
    wrapped_text_layout(ctx, rect.width(), text, style, align)
}

fn wrapped_text_layout(
    ctx: &PaintCtx,
    wrap_width: f32,
    text: &str,
    style: &TextStyle,
    align: TextAlign,
) -> Option<TextLayout> {
    let white = TextStyle {
        color: Color::WHITE,
        ..style.clone()
    };
    shape_paragraph(align, wrap_width, |paragraph, size| {
        ctx.layout_plain_text(text, &white, paragraph, Some(size))
            .ok()
    })
}

/// How far below the top of a rect `height` tall the baseline of `text`
/// lies where [`paint_text_line`] draws it. A widget that paints one line
/// of text returns this, added to where the line's rect starts in its
/// bounds, from `Widget::first_baseline`. `None` where the text cannot be
/// measured.
pub fn text_line_baseline(
    ctx: &MeasureCtx,
    height: f32,
    text: &str,
    style: &TextStyle,
) -> Option<f32> {
    let measurement = ctx
        .layout()
        .measure_text(text.to_string(), style.clone())
        .ok()?;
    Some(centered_line_baseline(ctx.window_id(), height, measurement))
}

/// Paint `text` on one line in `rect`, never wrapping: centered vertically on
/// its capital letters and placed horizontally by `align`.
pub fn paint_text_line(
    ctx: &mut PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    align: TextAlign,
) {
    let horizontal = alignment_fraction(align);
    let horizontal_mode = HorizontalTextAlignmentMode::Optical;
    if let Some(aligned) = aligned_text_layout_for_text_with_mode_and_wrap(
        ctx,
        rect,
        text,
        style,
        style.line_height,
        horizontal,
        horizontal_mode,
        TextWrap::NoWrap,
    ) {
        ctx.draw_text_layout_with_color(aligned.origin, &aligned.layout, aligned.color);
        return;
    }

    let fallback_rect = aligned_text_rect_for_text_with_mode(
        ctx,
        rect,
        text,
        style,
        style.line_height,
        horizontal,
        horizontal_mode,
    );
    ctx.draw_text(fallback_rect, text.to_string(), style.clone());
}

/// What a widget does with a label too wide for its space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextOverflow {
    /// Paint the label as the widget always has, cut off at the edge of its
    /// space.
    #[default]
    Clip,
    /// Paint the label on one line, with "…" where text is left out, as an
    /// [`ElidedLine`] does: at its end, unless the widget takes an
    /// [`Elision`] that says otherwise.
    Ellipsis,
}

pub(crate) const ELLIPSIS: &str = "\u{2026}";

/// Where in `layout` the character at `offset` starts and which way it
/// reads: at its left edge where it reads left to right, at its right edge
/// where it reads right to left. A character inside a cluster of several,
/// such as a ligature, starts at its share of the cluster.
fn character_start(layout: &TextLayout, offset: usize) -> Option<(f32, TextFlowDirection)> {
    let cluster = layout
        .clusters()
        .iter()
        .find(|cluster| cluster.byte_range.contains(&offset))?;
    let direction = layout
        .runs()
        .get(cluster.run_range.clone())
        .and_then(|runs| runs.first())
        .or_else(|| {
            layout
                .runs()
                .iter()
                .find(|run| run.byte_range.contains(&offset))
        })
        .map(|run| run.direction)
        .or_else(|| {
            layout
                .lines()
                .get(cluster.line_index)
                .map(|line| line.direction)
        })?;
    let share = (offset - cluster.byte_range.start) as f32 / cluster.byte_range.len() as f32;
    let x = if direction == TextFlowDirection::RightToLeft {
        cluster.rect.max_x() - cluster.rect.width() * share
    } else {
        cluster.rect.x() + cluster.rect.width() * share
    };
    Some((x, direction))
}

/// How far past its width a line may measure and still count as fitting, so
/// rounding doesn't elide text that fits.
pub(crate) const FIT_TOLERANCE: f32 = 0.01;

/// Which part of a text too wide for its space is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Elision {
    /// The characters the kept end of the text may start at, or `None` to
    /// leave out the end.
    separators: Option<&'static [char]>,
}

impl Elision {
    /// "/services/web…": leave out the end. The default.
    pub const END: Self = Self { separators: None };
    /// "…/assets/images": leave out the start of a path, up to a `/` or `\`.
    pub const PATH: Self = Self::before(&['/', '\\']);

    /// Leave out the start, up to one of `separators`, and keep as many whole
    /// parts after it as fit. Neighbouring separators count as one. Text with
    /// nothing to leave out this way is cut at its end. Of text with line
    /// breaks this fits the first line, and a "…" at its end stands for the
    /// other lines, as with [`END`](Self::END).
    pub const fn before(separators: &'static [char]) -> Self {
        Self {
            separators: Some(separators),
        }
    }
}

/// One line of text fitted to a width, with "…" where text is left out: at
/// its end by default.
///
/// Text that fits is kept whole. Longer text keeps as much of its start as
/// fits, cut between characters, followed by "…", so it never ends in a
/// glyph cut in half. With an [`Elision`] such as [`Elision::PATH`] it keeps
/// its end instead, from a separator on, after a "…". A width too narrow
/// even for "…" keeps the first character, which [`paint`](Self::paint)
/// clips, so the text never disappears without a trace. Of text with line
/// breaks, the first line is shown, followed by "…".
///
/// A shortened line runs in the direction of the whole line, so leaving out
/// its start does not turn the rest around.
///
/// Fit the line in `measure` or `paint` and keep it, or fit and paint it in
/// one go with [`paint_text_line_elided`]. Give accessibility the full text,
/// not the shown one.
#[derive(Debug, Clone, Default)]
pub struct ElidedLine {
    text: String,
    style: TextStyle,
    elided: bool,
    width: f32,
    /// The shown text as the fitting laid it out. It has the direction of
    /// the whole line where the shown text alone would run the other way.
    layout: Option<TextLayout>,
    /// Whether `layout` was given the direction of the whole line.
    directed: bool,
    /// The bytes of the whole text that are shown. Where only "…" is shown,
    /// an empty range at the place it stands at: the start of the last part
    /// the elision kept nothing of, or the start of the text.
    kept: Range<usize>,
    /// How many bytes of the shown text come before the kept ones: those of
    /// a "…" for a start that is left out.
    lead: usize,
}

impl ElidedLine {
    /// Fit `text` on one line `max_width` wide. An infinite width keeps the
    /// whole first line.
    pub fn new(
        shaper: &(impl TextShaper + ?Sized),
        text: &str,
        style: &TextStyle,
        max_width: f32,
    ) -> Self {
        Self::with_elision(shaper, text, style, max_width, Elision::END)
    }

    /// Fit `text` on one line `max_width` wide, leaving out what `elision`
    /// says. [`new`](Self::new) is this with [`Elision::END`].
    pub fn with_elision(
        shaper: &(impl TextShaper + ?Sized),
        text: &str,
        style: &TextStyle,
        max_width: f32,
        elision: Elision,
    ) -> Self {
        let line_end = text.find(['\n', '\r']);
        let line = &text[..line_end.unwrap_or(text.len())];
        let more_lines = line_end.is_some();
        // A path followed by more lines ends in an ellipsis. Omit the
        // whitespace before it from both the suffix estimates and the
        // candidates. A single line keeps its trailing spaces.
        let line = if more_lines && elision.separators.is_some() {
            line.trim_end()
        } else {
            line
        };
        let Some(full) = single_line_layout(shaper, line, style, TextDirection::Auto) else {
            // Without a layout nothing can be measured, so show the line.
            return Self {
                text: line.to_string(),
                style: style.clone(),
                elided: more_lines,
                width: 0.0,
                layout: None,
                directed: false,
                kept: 0..line.len(),
                lead: 0,
            };
        };
        let full_width = full.measurement().width;
        if !more_lines && (!max_width.is_finite() || full_width <= max_width + FIT_TOLERANCE) {
            return Self {
                text: line.to_string(),
                style: style.clone(),
                elided: false,
                width: full_width,
                layout: Some(full),
                directed: false,
                kept: 0..line.len(),
                lead: 0,
            };
        }
        let fitting = LineFitting::new(shaper, style, max_width, line, more_lines, &full);
        match elision.separators {
            None => fitting.cut_end("", 0, 0),
            Some(separators) => fitting.cut_start(separators),
        }
    }

    /// The text shown: all of it, or the part kept, with "…" where text is
    /// left out.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether some of the text is not shown.
    pub fn is_elided(&self) -> bool {
        self.elided
    }

    /// The width the shown text takes.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// The shown text as the fitting laid it out, for a widget that places
    /// the line itself.
    pub(crate) fn layout(&self) -> Option<&TextLayout> {
        self.layout.as_ref()
    }

    /// The offset in the whole text of the place `x` along the shown line.
    ///
    /// `x` counts from where the line's layout starts, so by its advances
    /// and not by its ink. A place on a "…" gives the nearest end of the
    /// text shown beside it. Where only "…" is shown, that is the start of
    /// the last part the elision kept nothing of, or the start of the text.
    pub(crate) fn source_offset_at(&self, x: f32) -> usize {
        let Some(layout) = &self.layout else {
            return self.kept.start;
        };
        let y = layout
            .lines()
            .first()
            .map_or(0.0, |line| line.rect.y() + line.rect.height() * 0.5);
        let shown = layout.hit_test_point(Point::new(x, y)).utf8_offset;
        self.kept.start + shown.saturating_sub(self.lead).min(self.kept.len())
    }

    /// How far the whole text, laid out as `whole`, has to be scrolled so
    /// that it shows a character where this line shows it. Both lines count
    /// from where their layouts start, as in
    /// [`source_offset_at`](Self::source_offset_at).
    ///
    /// The character is the one at `offset`, or the last one shown where
    /// `offset` lies behind them, and the lines are lined up by the edge it
    /// starts at. A character starts at the same place whatever follows it.
    /// Its end does not: what follows the last one shown is a "…" here and
    /// another character in the whole text, and the two need not kern alike.
    /// The caret before it does not stand there either where the direction
    /// changes: it stands at the end of the character before, which can lie
    /// on the far side of the next name.
    ///
    /// A character can read the other way in the whole text, as the "/"
    /// between two Hebrew names does that this line shows after a "…". It
    /// then stands on the other side of its neighbours and cannot stay
    /// where it was. The nearest character that reads the same way in both
    /// lines takes its place, first among those after it.
    pub(crate) fn scroll_to_keep(&self, whole: &TextLayout, offset: usize) -> Option<f32> {
        let layout = self.layout.as_ref()?;
        let kept = self.text.get(self.lead..self.lead + self.kept.len())?;
        let within = offset.clamp(self.kept.start, self.kept.end) - self.kept.start;
        let starts = kept
            .grapheme_indices(true)
            .map(|(start, _)| start)
            .collect::<Vec<_>>();
        let Some(at) = starts.iter().rposition(|start| *start <= within) else {
            // Only "…" is shown. It stands where the text it stands for
            // starts.
            return Some(whole.caret_rect(self.kept.start).x() - layout.caret_rect(self.lead).x());
        };
        let mut turned = None;
        for start in starts[at..].iter().chain(starts[..at].iter().rev()) {
            let shown = character_start(layout, self.lead + start);
            let in_whole = character_start(whole, self.kept.start + start);
            let (Some((shown_x, shown_direction)), Some((whole_x, whole_direction))) =
                (shown, in_whole)
            else {
                continue;
            };
            if shown_direction == whole_direction {
                return Some(whole_x - shown_x);
            }
            turned.get_or_insert(whole_x - shown_x);
        }
        turned
    }

    /// How far below the top of a rect `height` tall the line's baseline
    /// lies where [`paint`](Self::paint) draws it, as
    /// [`text_line_baseline`] reports it.
    pub fn baseline(&self, ctx: &MeasureCtx, height: f32) -> Option<f32> {
        text_line_baseline(ctx, height, &self.text, &self.style)
    }

    /// Paint the line in `rect` as [`paint_text_line`] does, clipped to the
    /// rect's width when even the "…" didn't fit.
    pub fn paint(&self, ctx: &mut PaintCtx, rect: Rect, align: TextAlign) {
        self.paint_with_color(ctx, rect, align, self.style.color);
    }

    /// Paint like [`paint`](Self::paint), in `color` instead of the style's.
    pub fn paint_with_color(&self, ctx: &mut PaintCtx, rect: Rect, align: TextAlign, color: Color) {
        let style = TextStyle {
            color,
            ..self.style.clone()
        };
        let overflows = self.width > rect.width() + FIT_TOLERANCE;
        if overflows {
            // Clip the sides only, so tall glyphs in a tight rect keep their
            // ink.
            let slack = style.line_height.max(rect.height());
            ctx.push_clip_rect(Rect::new(
                rect.x(),
                rect.y() - slack,
                rect.width().max(0.0),
                rect.height() + slack * 2.0,
            ));
        }
        match &self.layout {
            // Laid out again on its own, this line would run the other way
            // than the whole text, so the layout that was fitted is drawn.
            Some(layout) if self.directed => {
                let origin = single_line_origin(
                    ctx,
                    rect,
                    layout,
                    style.line_height,
                    alignment_fraction(align),
                );
                ctx.draw_text_layout_with_color(origin, layout, color);
            }
            _ => paint_text_line(ctx, rect, &self.text, &style, align),
        }
        if overflows {
            ctx.pop_clip();
        }
    }
}

/// A candidate for the line an [`ElidedLine`] shows, laid out as the line
/// draws it.
struct DrawnLine {
    layout: TextLayout,
    /// Whether the layout was given the direction of the whole line.
    directed: bool,
}

/// One line being fitted to a width: what [`ElidedLine`] measures with, and
/// the ways it cuts a line that is too wide.
struct LineFitting<'a, S: TextShaper + ?Sized> {
    shaper: &'a S,
    style: &'a TextStyle,
    max_width: f32,
    /// The first line of the text.
    line: &'a str,
    /// Whether the text has more lines, which a "…" at the end stands for.
    more_lines: bool,
    /// Where each character of the line starts, and where the line ends.
    boundaries: Vec<usize>,
    /// The width of each character, from the clusters of the whole line, to
    /// guess what fits before measuring it.
    widths: Vec<f32>,
    ellipsis_width: f32,
    /// The direction the whole line runs in.
    direction: Option<TextFlowDirection>,
}

impl<'a, S: TextShaper + ?Sized> LineFitting<'a, S> {
    fn new(
        shaper: &'a S,
        style: &'a TextStyle,
        max_width: f32,
        line: &'a str,
        more_lines: bool,
        full: &TextLayout,
    ) -> Self {
        let boundaries = line
            .grapheme_indices(true)
            .map(|(start, _)| start)
            .chain([line.len()])
            .collect::<Vec<_>>();
        let mut widths = vec![0.0_f32; boundaries.len() - 1];
        for cluster in full.clusters() {
            let index = boundaries
                .partition_point(|&boundary| boundary <= cluster.byte_range.start)
                .saturating_sub(1);
            if let Some(width) = widths.get_mut(index) {
                *width += cluster.rect.width();
            }
        }
        let ellipsis_width = single_line_layout(shaper, ELLIPSIS, style, TextDirection::Auto)
            .map_or(0.0, |layout| layout.measurement().width);
        Self {
            shaper,
            style,
            max_width,
            line,
            more_lines,
            boundaries,
            widths,
            ellipsis_width,
            direction: full.lines().first().map(|line| line.direction),
        }
    }

    fn fits(&self, width: f32) -> bool {
        width <= self.max_width + FIT_TOLERANCE
    }

    /// `text` laid out as the line draws it: in the direction of the whole
    /// line where it would run the other way on its own. What is left of a
    /// line can start with other letters than the whole line does.
    ///
    /// A candidate is measured this way before it is taken, because the
    /// same text can be wider in one direction than in the other: letters
    /// that kern as neighbours are shaped apart where one of them takes the
    /// direction of the line.
    fn drawn(&self, text: &str) -> Option<DrawnLine> {
        let layout = single_line_layout(self.shaper, text, self.style, TextDirection::Auto)?;
        let whole = match self.direction {
            Some(TextFlowDirection::LeftToRight) => TextDirection::LeftToRight,
            Some(TextFlowDirection::RightToLeft) => TextDirection::RightToLeft,
            _ => TextDirection::Auto,
        };
        let turned = layout
            .lines()
            .first()
            .is_some_and(|line| Some(line.direction) != self.direction);
        let directed = (turned && whole != TextDirection::Auto)
            .then(|| single_line_layout(self.shaper, text, self.style, whole))
            .flatten();
        Some(match directed {
            Some(layout) => DrawnLine {
                layout,
                directed: true,
            },
            None => DrawnLine {
                layout,
                directed: false,
            },
        })
    }

    /// The index in `boundaries` of the character that starts at `offset`.
    fn character_at(&self, offset: usize) -> usize {
        self.boundaries
            .partition_point(|&boundary| boundary < offset)
    }

    /// The line that shows `text` in place of the whole line, drawn as
    /// `line`. After `lead` bytes of its own, `text` has the bytes `kept` of
    /// the whole line.
    fn shown(
        &self,
        text: String,
        line: Option<DrawnLine>,
        kept: Range<usize>,
        lead: usize,
    ) -> ElidedLine {
        let (layout, directed) = match line {
            Some(line) => (Some(line.layout), line.directed),
            None => (None, false),
        };
        ElidedLine {
            width: layout
                .as_ref()
                .map_or(0.0, |layout| layout.measurement().width),
            text,
            style: self.style.clone(),
            elided: true,
            layout,
            directed,
            kept,
            lead,
        }
    }

    /// Cut the line at its end: after `lead`, keep as much of the line from
    /// `from` on as fits before a "…". Unless more than `min_kept` bytes of
    /// it fit, the line shows nothing of its text.
    fn cut_end(&self, lead: &str, from: usize, min_kept: usize) -> ElidedLine {
        let first = self.character_at(from);
        let widths = &self.widths[first..];
        let lead_width = if lead.is_empty() {
            0.0
        } else {
            self.ellipsis_width
        };
        let budget = self.max_width - self.ellipsis_width - lead_width;
        let mut kept = 0;
        let mut kept_width = 0.0;
        for width in widths {
            if kept_width + width > budget + FIT_TOLERANCE {
                break;
            }
            kept_width += width;
            kept += 1;
        }
        if !lead.is_empty() {
            // The widths are those the characters have in the whole line,
            // not after `lead`, so the guess may be a character short.
            kept += 1;
        }
        // The guess adds the width of "…" to that of the characters, which
        // is more than the two take where they kern. The shortest start that
        // shows a character is tried whatever the guess says, so that a line
        // with room for it never shows "…" alone.
        if let Some(least) = least_shown_characters(&self.line[from..], min_kept) {
            kept = kept.max(least);
        }
        if !self.more_lines {
            // The whole line didn't fit, so at least its last character goes.
            kept = kept.min(widths.len().saturating_sub(1));
        }
        kept = kept.min(widths.len());

        // Kerning and shaping across the cut can make the guess too wide, so
        // measure it and give up characters until it fits.
        while kept > 0 {
            let start = self.line[from..self.boundaries[first + kept]].trim_end();
            if start.len() <= min_kept {
                break;
            }
            let shown = format!("{lead}{start}{ELLIPSIS}");
            let range = from..from + start.len();
            match self.drawn(&shown) {
                Some(line) if self.fits(line.layout.measurement().width) => {
                    return self.shown(shown, Some(line), range, lead.len());
                }
                Some(_) => kept -= 1,
                None => return self.shown(shown, None, range, lead.len()),
            }
        }
        self.ellipsis_alone(from)
    }

    /// Nothing of the line's text fits: "…" stands for all of it, at the
    /// offset `at` of the line, or the first character where not even that
    /// fits.
    fn ellipsis_alone(&self, at: usize) -> ElidedLine {
        if self.fits(self.ellipsis_width) || self.line.is_empty() {
            return self.shown(ELLIPSIS.to_string(), self.drawn(ELLIPSIS), at..at, 0);
        }
        let first = self.line.graphemes(true).next().unwrap_or(self.line);
        self.shown(first.to_string(), self.drawn(first), 0..first.len(), 0)
    }

    /// Cut the line at its start: after a "…", keep the longest end that
    /// fits and starts at one of `separators`.
    fn cut_start(&self, separators: &[char]) -> ElidedLine {
        let line = self.line;
        let is_separator = |character: char| separators.contains(&character);
        // The separators a line starts with belong to its first part, and
        // those it ends with to its last. So does white space at its end,
        // which is no name to keep a part for: a line never shows "…/…".
        let first_part = line.len() - line.trim_start_matches(is_separator).len();
        let last_part_end = line
            .trim_end_matches(|character: char| {
                is_separator(character) || character.is_whitespace()
            })
            .len();
        // Where each later part starts: at its separator, or at the first of
        // several.
        let mut cuts = Vec::new();
        let mut after_separator = false;
        for (offset, character) in line
            .get(first_part..last_part_end)
            .unwrap_or_default()
            .char_indices()
        {
            let separator = is_separator(character);
            let cut = first_part + offset;
            if separator && !after_separator && self.boundaries.binary_search(&cut).is_ok() {
                cuts.push(cut);
            }
            after_separator = separator;
        }

        // The "…" that stands for the other lines of the text.
        let tail = if self.more_lines { ELLIPSIS } else { "" };
        if self.more_lines {
            // Where the first line fits, only the other lines are left out.
            let shown = format!("{line}{ELLIPSIS}");
            if !line.is_empty()
                && let Some(drawn) = self.drawn(&shown)
                && self.fits(drawn.layout.measurement().width)
            {
                return self.shown(shown, Some(drawn), 0..line.len(), 0);
            }
        }

        // The widths the characters have in the whole line give the first
        // guess. An end that is wider than the room by more than a "…" is
        // not worth measuring.
        let mut end_width = 0.0;
        let mut end_widths = vec![0.0; self.widths.len() + 1];
        for (index, width) in self.widths.iter().enumerate().rev() {
            end_width += width;
            end_widths[index] = end_width;
        }
        let tail_width = if self.more_lines {
            self.ellipsis_width
        } else {
            0.0
        };
        let too_wide = |cut: usize| {
            let guess = self.ellipsis_width + end_widths[self.character_at(cut)] + tail_width;
            guess > self.max_width + self.ellipsis_width
        };
        for &cut in cuts.iter().skip_while(|&&cut| too_wide(cut)) {
            let end = &line[cut..];
            let shown = format!("{ELLIPSIS}{end}{tail}");
            if let Some(line) = self.drawn(&shown)
                && self.fits(line.layout.measurement().width)
            {
                return self.shown(shown, Some(line), cut..cut + end.len(), ELLIPSIS.len());
            }
        }

        match cuts.last() {
            // Not even the last part fits after the "…", so it is cut at its
            // end as well. The separators before its name are not part of
            // the name: without a character of the name, "…" says it all.
            Some(&cut) => {
                let name = line[cut..].trim_start_matches(is_separator);
                self.cut_end(ELLIPSIS, cut, line.len() - cut - name.len())
            }
            // One part has nothing before it to leave out.
            None => self.cut_end("", 0, first_part),
        }
    }
}

/// How many characters of `line` its shortest start has that shows one of
/// them before a "…": those up to the first that is not white space, after
/// `min_kept` bytes that do not count. `None` for a line with no such
/// character.
fn least_shown_characters(line: &str, min_kept: usize) -> Option<usize> {
    line.grapheme_indices(true)
        .position(|(start, character)| line[..start + character.len()].trim_end().len() > min_kept)
        .map(|index| index + 1)
}

/// The least width in which an [`ElidedLine`] shows a character of `text`
/// and not "…" alone: that of the whole line, or of its start up to the
/// first character that is not white space with "…" behind it, whichever is
/// less. It is infinite for a text that shows no character at any width: one
/// with a first line that is empty or blank and other lines after it.
///
/// A widget that gives a label less room than this has nothing of the label
/// to show there, and can use the room for something else.
pub(crate) fn least_elided_width(
    shaper: &(impl TextShaper + ?Sized),
    text: &str,
    style: &TextStyle,
) -> f32 {
    let line_end = text.find(['\n', '\r']);
    let line = &text[..line_end.unwrap_or(text.len())];
    let more_lines = line_end.is_some();
    let Some(full) = single_line_layout(shaper, line, style, TextDirection::Auto) else {
        // Without a layout nothing can be measured, and the line is shown.
        return 0.0;
    };
    // The cut start is measured the way the line draws it: in the direction
    // of the whole line. On its own "7…" reads left to right and its two
    // characters can kern. Before a Hebrew word the line reads right to
    // left, the two are shaped apart, and they take more room.
    let fitting = LineFitting::new(shaper, style, f32::INFINITY, line, more_lines, &full);
    let width_of = |text: &str| {
        fitting
            .drawn(text)
            .map_or(0.0, |drawn| drawn.layout.measurement().width)
    };
    // A line with more lines after it always ends in "…".
    let whole = (!more_lines).then(|| full.measurement().width);
    let characters = line.graphemes(true).count();
    // Cut, a line of one line has lost its last character at least.
    let most = if more_lines {
        characters
    } else {
        characters.saturating_sub(1)
    };
    let cut = least_shown_characters(line, 0)
        .filter(|least| *least <= most)
        .map(|least| {
            let end = line
                .grapheme_indices(true)
                .nth(least)
                .map_or(line.len(), |(start, _)| start);
            width_of(&format!("{}{ELLIPSIS}", &line[..end]))
        });
    match (whole, cut) {
        (Some(whole), Some(cut)) => whole.min(cut),
        (Some(width), None) | (None, Some(width)) => width,
        // No character to show: the "…" for the other lines is all there is,
        // however much room the line has.
        (None, None) => f32::INFINITY,
    }
}

/// Paint `text` on one line in `rect` as [`paint_text_line`] does, fitted to
/// the rect's width as an [`ElidedLine`]: cut text ends in "…" rather than in
/// a glyph cut in half.
pub fn paint_text_line_elided(
    ctx: &mut PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    align: TextAlign,
) {
    ElidedLine::new(ctx, text, style, rect.width()).paint(ctx, rect, align);
}

/// `text` laid out on one unwrapped line that runs in `direction`, to
/// measure.
fn single_line_layout(
    shaper: &(impl TextShaper + ?Sized),
    text: &str,
    style: &TextStyle,
    direction: TextDirection,
) -> Option<TextLayout> {
    let mut layout_style = style.clone();
    layout_style.color = Color::WHITE;
    let mut document = TextDocument::from_plain_text(text.to_string(), layout_style);
    for paragraph in &mut document.paragraphs {
        paragraph.style.align = TextAlign::Left;
        paragraph.style.wrap = TextWrap::NoWrap;
        paragraph.style.direction = direction;
    }
    shaper.shape_document(TextLayoutRequest::new(document)).ok()
}

/// Where `layout`, one unwrapped line, goes in `rect`, as
/// [`paint_text_line`] places the line it lays out.
fn single_line_origin(
    ctx: &PaintCtx,
    rect: Rect,
    layout: &TextLayout,
    line_height: f32,
    horizontal: f32,
) -> Point {
    let mode = HorizontalTextAlignmentMode::Optical;
    let placement = horizontal_placement(rect, layout.measurement(), horizontal, mode);
    let aligned =
        aligned_text_rect_for_layout_with_mode(ctx, rect, layout, line_height, horizontal, mode);
    Point::new(placement.origin_x, aligned.y())
}

pub(crate) fn paint_aligned_text_contained(
    ctx: &mut PaintCtx,
    rect: Rect,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    horizontal_alignment: f32,
) {
    let horizontal_mode = HorizontalTextAlignmentMode::Optical;
    if let Some(aligned) = aligned_text_layout_for_text_with_mode(
        ctx,
        rect,
        text,
        style,
        line_height,
        horizontal_alignment,
        horizontal_mode,
    ) {
        let painted = painted_layout_rect(aligned.origin, &aligned.layout);
        let offset = containment_offset(painted, rect);
        ctx.draw_text_layout_with_color(aligned.origin + offset, &aligned.layout, aligned.color);
        return;
    }

    let fallback_rect = aligned_text_rect_for_text_with_mode(
        ctx,
        rect,
        text,
        style,
        line_height,
        horizontal_alignment,
        horizontal_mode,
    );
    ctx.draw_text(
        fallback_rect.translate(containment_offset(fallback_rect, rect)),
        text.to_string(),
        style.clone(),
    );
}

fn painted_layout_rect(origin: Point, layout: &TextLayout) -> Rect {
    let measurement = layout.measurement();
    let bounds = measurement.bounds;
    let width = if bounds.width().is_finite() && bounds.width() > 0.0 {
        bounds.width()
    } else {
        measurement.width
    };
    Rect::new(
        origin.x + bounds.x(),
        origin.y + ((layout.box_size().height - measurement.height).max(0.0) * 0.5),
        width,
        layout.style().line_height.max(measurement.height),
    )
}

fn containment_offset(inner: Rect, outer: Rect) -> sui_core::Vector {
    fn axis_offset(inner_min: f32, inner_max: f32, outer_min: f32, outer_max: f32) -> f32 {
        let inner_size = inner_max - inner_min;
        let outer_size = outer_max - outer_min;
        if inner_size > outer_size || inner_min < outer_min {
            outer_min - inner_min
        } else if inner_max > outer_max {
            outer_max - inner_max
        } else {
            0.0
        }
    }

    sui_core::Vector::new(
        axis_offset(inner.x(), inner.max_x(), outer.x(), outer.max_x()),
        axis_offset(inner.y(), inner.max_y(), outer.y(), outer.max_y()),
    )
}

/// Paint one unwrapped line using SUI's shared optical baseline alignment path.
/// Greedy word-wrap `text` to `max_width`, using `measure` for run widths.
///
/// Explicit newlines are preserved. Words longer than `max_width` are kept on
/// their own line rather than split, which matches common UI metadata wrapping.
pub fn wrap_text_lines(
    text: &str,
    max_width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> Vec<String> {
    let mut lines = Vec::new();
    let space_width = measure(" ");

    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }

        let mut current = String::new();
        let mut current_width = 0.0_f32;
        for word in paragraph.split(' ') {
            let word_width = measure(word);
            if current.is_empty() {
                current.push_str(word);
                current_width = word_width;
            } else if current_width + space_width + word_width <= max_width {
                current.push(' ');
                current.push_str(word);
                current_width += space_width + word_width;
            } else {
                lines.push(std::mem::take(&mut current));
                current.push_str(word);
                current_width = word_width;
            }
        }
        lines.push(current);
    }

    lines
}

fn paragraph_alignment(
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
) -> TextAlign {
    if horizontal_mode == HorizontalTextAlignmentMode::Optical {
        return TextAlign::Left;
    }

    let horizontal_alignment = horizontal_alignment.clamp(0.0, 1.0);
    if horizontal_alignment <= 0.0 {
        TextAlign::Left
    } else if horizontal_alignment >= 1.0 {
        TextAlign::Right
    } else {
        TextAlign::Center
    }
}

pub(crate) fn aligned_text_rect_for_layout(
    ctx: &PaintCtx,
    rect: Rect,
    layout: &TextLayout,
    line_height: f32,
    horizontal_alignment: f32,
) -> Rect {
    aligned_text_rect_for_layout_with_mode(
        ctx,
        rect,
        layout,
        line_height,
        horizontal_alignment,
        HorizontalTextAlignmentMode::Advance,
    )
}

pub(crate) fn aligned_text_rect_for_layout_with_mode(
    ctx: &PaintCtx,
    rect: Rect,
    layout: &TextLayout,
    line_height: f32,
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
) -> Rect {
    let measurement = layout.measurement();
    let placement = horizontal_placement(rect, measurement, horizontal_alignment, horizontal_mode);
    let height = line_height.max(measurement.height).min(rect.height());
    let y = layout
        .lines()
        .first()
        .map(|line| {
            rect.y() + (rect.height() * 0.5) - line.baseline - visual_center(ctx, measurement)
        })
        .unwrap_or_else(|| vertically_centered_text_rect_y(ctx, rect, measurement, height));

    Rect::new(placement.rect_x, y, placement.rect_width, height)
}

fn horizontal_placement(
    rect: Rect,
    measurement: TextMeasurement,
    horizontal_alignment: f32,
    horizontal_mode: HorizontalTextAlignmentMode,
) -> HorizontalPlacement {
    let horizontal_alignment = horizontal_alignment.clamp(0.0, 1.0);
    let (width, origin_shift) = match horizontal_mode {
        HorizontalTextAlignmentMode::Advance => (measurement.width, 0.0),
        HorizontalTextAlignmentMode::Optical => {
            let bounds = measurement.bounds;
            if bounds.width().is_finite() && bounds.width() > 0.0 {
                (bounds.width(), -bounds.x())
            } else {
                (measurement.width, 0.0)
            }
        }
    };
    let rect_width = width.min(rect.width()).max(0.0);
    let rect_x = rect.x() + ((rect.width() - rect_width).max(0.0) * horizontal_alignment);

    HorizontalPlacement {
        rect_x,
        rect_width,
        origin_x: rect_x + origin_shift,
    }
}

pub(crate) fn vertically_centered_text_rect_y(
    ctx: &PaintCtx,
    rect: Rect,
    measurement: TextMeasurement,
    height: f32,
) -> f32 {
    let visual_center = visual_center(ctx, measurement);
    let baseline = rect.y() + (rect.height() * 0.5) - visual_center;
    let leading_above = ((height - (measurement.ascent + measurement.descent)).max(0.0)) * 0.5;

    baseline - measurement.ascent - leading_above
}

fn visual_center(ctx: &PaintCtx, measurement: TextMeasurement) -> f32 {
    visual_center_in(ctx.window_id(), measurement)
}

fn visual_center_in(window_id: WindowId, measurement: TextMeasurement) -> f32 {
    let optical_centering = window_render_options(window_id)
        .map(|options| options.optical_vertical_text_alignment_enabled)
        .unwrap_or(true);
    let top = if optical_centering {
        -measurement.cap_height.unwrap_or(measurement.ascent)
    } else {
        -measurement.ascent
    };
    let bottom = if optical_centering {
        measurement.descent * 0.5
    } else {
        measurement.descent
    };
    (top + bottom) * 0.5
}

#[cfg(test)]
mod tests {
    use super::wrap_text_lines;
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use sui_core::{Color, Point, Rect, Size};
    use sui_layout::Constraints;
    use sui_runtime::{Application, MeasureCtx, PaintCtx, Widget, WindowBuilder};
    use sui_scene::SceneCommand;
    use sui_text::{TextAlign, TextStyle};

    use super::{
        ELLIPSIS, ElidedLine, Elision, HorizontalTextAlignmentMode, Paragraph, TextPlacement,
        VerticalAlign, aligned_text_layout_for_text_with_mode, least_elided_width, paint_text,
        paint_text_line, paint_text_line_elided, text_line_baseline,
    };
    use unicode_segmentation::UnicodeSegmentation;

    type Paint = Box<dyn Fn(&mut PaintCtx)>;
    type Measure = Box<dyn Fn(&mut MeasureCtx)>;

    /// A widget that runs `measure` and `paint` callbacks in a 400 × 600 window.
    struct Probe {
        measure: Option<Measure>,
        paint: Paint,
    }

    impl Widget for Probe {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            if let Some(measure) = &self.measure {
                measure(ctx);
            }
            constraints.clamp(Size::new(400.0, 600.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            (self.paint)(ctx);
        }
    }

    /// Where each drawn text ended up: its text, its first baseline, the x of
    /// its layout origin, and its size.
    #[derive(Debug, Clone, PartialEq)]
    struct Drawn {
        text: String,
        origin: Point,
        first_baseline: f32,
        size: Size,
        line_starts: Vec<f32>,
    }

    fn render(probe: Probe) -> Vec<Drawn> {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Text").root(probe))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id).unwrap();
        let registry = output.frame.text_layout_registry.as_ref();
        let mut drawn = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command
                && let Some(layout) = text.resolve(registry)
            {
                drawn.push(Drawn {
                    text: layout.text().to_string(),
                    origin: text.origin,
                    first_baseline: text.origin.y + layout.lines()[0].baseline,
                    size: Size::new(layout.measurement().width, layout.measurement().height),
                    line_starts: layout.lines().iter().map(|line| line.rect.x()).collect(),
                });
            }
        });
        drawn
    }

    fn style() -> TextStyle {
        TextStyle::new(Color::BLACK)
    }

    const PARAGRAPH: &str = "several words that wrap onto more than one line of text here";

    #[test]
    fn a_single_line_is_placed_as_before() {
        // The previous single-line path, kept for text fields and buttons,
        // against the new one: same baseline, same optical horizontal place.
        for (align, fraction) in [
            (TextAlign::Start, 0.0),
            (TextAlign::Center, 0.5),
            (TextAlign::End, 1.0),
        ] {
            let drawn = render(Probe {
                measure: None,
                paint: Box::new(move |ctx| {
                    let rect = Rect::new(20.0, 30.0, 300.0, 44.0);
                    paint_text(ctx, rect, "Label", &style(), align);
                    let before = aligned_text_layout_for_text_with_mode(
                        ctx,
                        rect.translate(sui_core::Vector::new(0.0, 100.0)),
                        "Label",
                        &style(),
                        style().line_height,
                        fraction,
                        HorizontalTextAlignmentMode::Optical,
                    )
                    .unwrap();
                    ctx.draw_text_layout_with_color(before.origin, &before.layout, Color::BLACK);
                }),
            });
            let [now, before] = &drawn[..] else {
                panic!("two texts are drawn: {drawn:?}");
            };
            assert!(
                (now.origin.x - before.origin.x).abs() < 0.001,
                "{align:?}: {now:?} vs {before:?}"
            );
            assert!(
                (now.first_baseline + 100.0 - before.first_baseline).abs() < 0.001,
                "{align:?}: {now:?} vs {before:?}"
            );
        }
    }

    #[test]
    fn several_lines_are_placed_as_a_block() {
        let rect = Rect::new(10.0, 20.0, 160.0, 300.0);
        let placed = |vertical| {
            render(Probe {
                measure: None,
                paint: Box::new(move |ctx| {
                    paint_text(
                        ctx,
                        rect,
                        PARAGRAPH,
                        &style(),
                        TextPlacement::new(TextAlign::Start, vertical),
                    );
                }),
            })
            .remove(0)
        };

        let top = placed(VerticalAlign::Top);
        assert!(top.line_starts.len() > 2, "{top:?}");
        let height = top.size.height;
        assert!((top.origin.y - rect.y()).abs() < 0.001, "{top:?}");
        let center = placed(VerticalAlign::Center);
        assert!(
            (center.origin.y - (rect.y() + (rect.height() - height) * 0.5)).abs() < 0.001,
            "{center:?}"
        );
        let bottom = placed(VerticalAlign::Bottom);
        assert!(
            (bottom.origin.y - (rect.max_y() - height)).abs() < 0.001,
            "{bottom:?}"
        );

        // A block taller than its rect starts at the top instead of rising
        // above it.
        let shorter = Rect::new(10.0, 20.0, 160.0, height * 0.9);
        let overflowing = render(Probe {
            measure: None,
            paint: Box::new(move |ctx| {
                paint_text(ctx, shorter, PARAGRAPH, &style(), TextAlign::Start);
            }),
        })
        .remove(0);
        assert!(
            (overflowing.origin.y - shorter.y()).abs() < 0.001,
            "{overflowing:?}"
        );

        // In a rect with room for one line, the first line sits where it
        // would on its own.
        let one_line = Rect::new(10.0, 20.0, 160.0, 12.0);
        let drawn = render(Probe {
            measure: None,
            paint: Box::new(move |ctx| {
                paint_text(ctx, one_line, PARAGRAPH, &style(), TextAlign::Start);
                paint_text(ctx, one_line, "several", &style(), TextAlign::Start);
            }),
        });
        let [wrapped, alone] = &drawn[..] else {
            panic!("two texts are drawn: {drawn:?}");
        };
        assert!(wrapped.line_starts.len() > 1, "{wrapped:?}");
        assert!(
            (wrapped.first_baseline - alone.first_baseline).abs() < 0.001,
            "{wrapped:?} vs {alone:?}"
        );
    }

    #[test]
    fn reported_baselines_are_where_the_text_is_painted() {
        // A paragraph, placed each way in a rect taller than it.
        let rect = Rect::new(10.0, 20.0, 160.0, 300.0);
        for vertical in [
            VerticalAlign::Top,
            VerticalAlign::Center,
            VerticalAlign::Bottom,
        ] {
            let reported = Rc::new(RefCell::new(None));
            let seen = Rc::clone(&reported);
            let drawn = render(Probe {
                measure: Some(Box::new(move |ctx| {
                    let paragraph =
                        Paragraph::new(ctx, PARAGRAPH, &style(), TextAlign::Start, rect.width());
                    *seen.borrow_mut() = paragraph.first_baseline(ctx, rect.height(), vertical);
                })),
                paint: Box::new(move |ctx| {
                    Paragraph::new(ctx, PARAGRAPH, &style(), TextAlign::Start, rect.width())
                        .paint(ctx, rect, vertical);
                }),
            })
            .remove(0);
            let reported = reported
                .borrow()
                .expect("a paragraph with text has a baseline");
            assert!(
                (rect.y() + reported - drawn.first_baseline).abs() < 0.001,
                "{vertical:?}: reported {reported} in {rect:?}, drawn {drawn:?}"
            );
        }

        // One line, whole and fitted to a width that cuts it.
        let line = Rect::new(20.0, 30.0, 300.0, 44.0);
        let narrow = Rect::new(20.0, 130.0, 60.0, 28.0);
        let reported = Rc::new(RefCell::new((None, None)));
        let seen = Rc::clone(&reported);
        let drawn = render(Probe {
            measure: Some(Box::new(move |ctx| {
                let fitted = ElidedLine::new(ctx, PARAGRAPH, &style(), narrow.width());
                *seen.borrow_mut() = (
                    text_line_baseline(ctx, line.height(), "Label", &style()),
                    fitted.baseline(ctx, narrow.height()),
                );
            })),
            paint: Box::new(move |ctx| {
                paint_text_line(ctx, line, "Label", &style(), TextAlign::Start);
                paint_text_line_elided(ctx, narrow, PARAGRAPH, &style(), TextAlign::Start);
            }),
        });
        let [whole, fitted] = &drawn[..] else {
            panic!("two texts are drawn: {drawn:?}");
        };
        let (whole_baseline, fitted_baseline) = *reported.borrow();
        let whole_baseline = whole_baseline.expect("a line of text has a baseline");
        let fitted_baseline = fitted_baseline.expect("a fitted line has a baseline");
        assert!(fitted.text.ends_with(ELLIPSIS), "{fitted:?}");
        assert!(
            (line.y() + whole_baseline - whole.first_baseline).abs() < 0.001,
            "reported {whole_baseline} in {line:?}, drawn {whole:?}"
        );
        assert!(
            (narrow.y() + fitted_baseline - fitted.first_baseline).abs() < 0.001,
            "reported {fitted_baseline} in {narrow:?}, drawn {fitted:?}"
        );
    }

    #[test]
    fn centered_lines_are_centered_one_by_one() {
        let drawn = render(Probe {
            measure: None,
            paint: Box::new(|ctx| {
                paint_text(
                    ctx,
                    Rect::new(0.0, 0.0, 160.0, 300.0),
                    PARAGRAPH,
                    &style(),
                    TextAlign::Center,
                );
            }),
        })
        .remove(0);
        let first = drawn.line_starts[0];
        assert!(
            drawn
                .line_starts
                .iter()
                .any(|start| (start - first).abs() > 1.0),
            "lines of different widths start at different places: {drawn:?}"
        );
    }

    #[test]
    fn a_paragraph_paints_the_layout_it_measured() {
        let measured = Rc::new(RefCell::new(Paragraph::default()));
        let laid_out = Rc::clone(&measured);
        let painted = Rc::clone(&measured);
        let drawn = render(Probe {
            measure: Some(Box::new(move |ctx| {
                *laid_out.borrow_mut() =
                    Paragraph::new(ctx, PARAGRAPH, &style(), TextAlign::Start, 160.0);
            })),
            paint: Box::new(move |ctx| {
                let paragraph = painted.borrow();
                let rect = Rect::from_origin_size(Point::new(5.0, 7.0), paragraph.size());
                paragraph.paint(ctx, rect, VerticalAlign::Top);
            }),
        })
        .remove(0);

        let paragraph = measured.borrow();
        assert!(paragraph.line_count() > 2);
        assert_eq!(drawn.text, PARAGRAPH);
        assert_eq!(drawn.size, paragraph.size());
        assert!((drawn.origin.y - 7.0).abs() < 0.001, "{drawn:?}");
    }

    /// Fit each text in each width during measurement.
    fn fit(texts: &[&str], widths: &[f32]) -> Vec<(String, f32, ElidedLine)> {
        let fitted = Rc::new(RefCell::new(Vec::new()));
        let results = Rc::clone(&fitted);
        let texts = texts
            .iter()
            .map(|text| text.to_string())
            .collect::<Vec<_>>();
        let widths = widths.to_vec();
        render(Probe {
            measure: Some(Box::new(move |ctx| {
                let mut results = results.borrow_mut();
                results.clear();
                for text in &texts {
                    for &width in &widths {
                        let line = ElidedLine::new(ctx, text, &style(), width);
                        results.push((text.clone(), width, line));
                    }
                }
            })),
            paint: Box::new(|_| {}),
        });
        fitted.take()
    }

    fn full_width(text: &str) -> f32 {
        fit(&[text], &[f32::INFINITY])[0].2.width()
    }

    #[test]
    fn an_elided_line_keeps_text_that_fits() {
        let text = "Channels";
        let width = full_width(text);
        for max_width in [width, width + 40.0, f32::INFINITY] {
            let (_, _, line) = &fit(&[text], &[max_width])[0];
            assert_eq!(line.text(), text);
            assert!(!line.is_elided());
            assert!((line.width() - width).abs() < 0.001, "{line:?}");
        }
    }

    #[test]
    fn an_elided_line_cuts_between_characters_and_ends_in_an_ellipsis() {
        let texts = [
            "The user asks to reply exactly V5_OK",
            "Cafe\u{301} cre\u{300}me bru\u{302}le\u{301}e",
            "\u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467} family \u{1F44D}\u{1F3FD} ok",
            "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD} \u{5D8}\u{5D5}\u{5D1}",
            "Mixed \u{5E2}\u{5D1}\u{5E8}\u{5D9}\u{5EA} and English text",
        ];
        let ellipsis = full_width(ELLIPSIS);
        let widths = (0..=60).map(|step| step as f32 * 6.0).collect::<Vec<_>>();
        for (text, max_width, line) in fit(&texts, &widths) {
            let width = full_width(&text);
            if !line.is_elided() {
                assert!(
                    width <= max_width + 0.01,
                    "{text:?} in {max_width}: {line:?}"
                );
                assert_eq!(line.text(), text);
                continue;
            }
            assert!(width > max_width, "{text:?} in {max_width} fits: {line:?}");
            if max_width < ellipsis {
                let first = text.graphemes(true).next().unwrap();
                assert_eq!(line.text(), first, "{text:?} in {max_width}");
                continue;
            }
            assert!(
                line.width() <= max_width + 0.01,
                "{text:?} in {max_width}: {line:?}"
            );
            let start = line
                .text()
                .strip_suffix(ELLIPSIS)
                .unwrap_or_else(|| panic!("{text:?} in {max_width}: {line:?}"));
            assert!(text.starts_with(start), "{text:?} in {max_width}: {line:?}");
            assert!(
                text.grapheme_indices(true)
                    .any(|(index, _)| index == start.len())
                    || start.is_empty(),
                "{text:?} in {max_width} is cut inside a character: {line:?}"
            );
            assert_eq!(start, start.trim_end(), "{text:?} in {max_width}: {line:?}");
        }
    }

    #[test]
    fn an_elided_line_keeps_as_many_characters_as_fit() {
        let text = "abcdefghijklmnopqrstuvwxyz";
        let width = full_width(text);
        for (_, max_width, line) in fit(&[text], &[width * 0.3, width * 0.6, width - 1.0]) {
            let kept = line.text().strip_suffix(ELLIPSIS).unwrap();
            let one_more = format!("{}{ELLIPSIS}", &text[..kept.len() + 1]);
            assert!(
                full_width(&one_more) > max_width,
                "one more character would have fit in {max_width}: {line:?}"
            );
        }
    }

    #[test]
    fn an_elided_line_shows_the_first_line_of_several() {
        let (_, _, line) = &fit(&["First line\nSecond line"], &[f32::INFINITY])[0];
        assert_eq!(line.text(), "First line\u{2026}");
        assert!(line.is_elided());
    }

    #[test]
    fn a_line_too_narrow_for_an_ellipsis_shows_its_first_character_clipped() {
        let rect = Rect::new(20.0, 30.0, 2.0, 20.0);
        let clips = Rc::new(RefCell::new(Vec::new()));
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Text").root(Probe {
                measure: None,
                paint: Box::new(move |ctx| {
                    paint_text_line_elided(ctx, rect, "Channels", &style(), TextAlign::Start);
                }),
            }))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id).unwrap();
        let registry = output.frame.text_layout_registry.as_ref();
        let mut stack = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| match command {
                SceneCommand::PushClip { rect } => stack.push(*rect),
                SceneCommand::PopClip => {
                    stack.pop();
                }
                SceneCommand::DrawShapedText(text) => {
                    let layout = text.resolve(registry).unwrap();
                    clips
                        .borrow_mut()
                        .push((layout.text().to_string(), stack.last().copied()));
                }
                _ => {}
            });
        let [(text, Some(clip))] = &clips.borrow()[..] else {
            panic!("one clipped text is drawn: {:?}", clips.borrow());
        };
        assert_eq!(text, "C");
        assert_eq!((clip.x(), clip.width()), (rect.x(), rect.width()));
        assert!(
            clip.y() < rect.y() && clip.max_y() > rect.max_y(),
            "{clip:?}"
        );
    }

    /// Run `check` with a context that shapes text.
    fn with_shaper(check: impl Fn(&MeasureCtx) + 'static) {
        let ran = Rc::new(Cell::new(false));
        let seen = Rc::clone(&ran);
        render(Probe {
            measure: Some(Box::new(move |ctx| {
                check(ctx);
                seen.set(true);
            })),
            paint: Box::new(|_| {}),
        });
        assert!(ran.get(), "the check ran");
    }

    /// The width `text` takes on one line.
    fn line_width(ctx: &MeasureCtx, text: &str) -> f32 {
        ElidedLine::new(ctx, text, &style(), f32::INFINITY).width()
    }

    /// Check that `text` is shown whole in its own width, and as each of
    /// `shorter` in turn as its room gets smaller: in the least room for it,
    /// and in the most room that the one before it does not fit.
    fn assert_shortens_to(ctx: &MeasureCtx, elision: Elision, text: &str, shorter: &[&str]) {
        let fit = |room: f32| ElidedLine::with_elision(ctx, text, &style(), room, elision);
        for room in [line_width(ctx, text), f32::INFINITY] {
            let line = fit(room);
            assert_eq!(line.text(), text, "in {room}");
            assert!(!line.is_elided(), "{text:?} in {room}");
        }
        let mut wider = text;
        for short in shorter {
            for room in [line_width(ctx, short), line_width(ctx, wider) - 0.5] {
                let line = fit(room);
                assert_eq!(line.text(), *short, "{text:?} in {room}");
                assert!(line.is_elided(), "{text:?} in {room}");
                assert!(line.width() <= room + 0.01, "{text:?} in {room}: {line:?}");
            }
            wider = short;
        }
    }

    #[test]
    fn a_path_keeps_whole_parts_from_its_end() {
        with_shaper(|ctx| {
            // Each path with all it is shortened to as its room gets smaller.
            let cases: [(&str, &[&str]); 15] = [
                (
                    "/services/website/assets/images",
                    &["…/website/assets/images", "…/assets/images", "…/images"],
                ),
                (
                    "C:\\Users\\Someone\\project",
                    &[
                        "…\\Users\\Someone\\project",
                        "…\\Someone\\project",
                        "…\\project",
                    ],
                ),
                // Both separators in one path.
                (
                    "C:/work\\web/assets",
                    &["…/work\\web/assets", "…\\web/assets", "…/assets"],
                ),
                // The separators a path starts with belong to its first part.
                ("\\\\server\\share\\web", &["…\\share\\web", "…\\web"]),
                ("//server/share/web", &["…/share/web", "…/web"]),
                // And those it ends with to its last.
                ("/services/website/", &["…/website/"]),
                ("C:\\", &[]),
                // Neighbouring separators count as one.
                ("/services//website", &["…//website"]),
                (
                    "/services/my web site/two words",
                    &["…/my web site/two words", "…/two words"],
                ),
                (
                    "/B\u{fc}cher/\u{dc}bergr\u{f6}\u{df}en/\u{e7}\u{e0}",
                    &["…/\u{dc}bergr\u{f6}\u{df}en/\u{e7}\u{e0}", "…/\u{e7}\u{e0}"],
                ),
                (
                    "/\u{8cc7}\u{6599}/\u{5199}\u{771f}/\u{6771}\u{4eac}",
                    &["…/\u{5199}\u{771f}/\u{6771}\u{4eac}", "…/\u{6771}\u{4eac}"],
                ),
                ("services/website", &["…/website"]),
                // One part has nothing before it to leave out.
                ("/website", &[]),
                ("/", &[]),
                ("", &[]),
            ];
            for (path, shorter) in cases {
                assert_shortens_to(ctx, Elision::PATH, path, shorter);
            }

            // Where not even the last part fits, it is cut between characters
            // too. What stands before the name, and the name by its
            // characters: two of them are written with an accent of their own.
            let ellipsis = line_width(ctx, ELLIPSIS);
            let fit = |path: &str, room: f32| {
                ElidedLine::with_elision(ctx, path, &style(), room, Elision::PATH)
            };
            for (path, before, name) in [
                (
                    "/services/website-project",
                    "…/",
                    vec!["w", "e", "b", "s", "i", "t"],
                ),
                (
                    "C:\\Users\\website-project",
                    "…\\",
                    vec!["w", "e", "b", "s", "i", "t"],
                ),
                // The separators before a name do not count as part of it.
                ("/services//website-project", "…//", vec!["w", "e", "b"]),
                // A single part gets no "…" in front.
                ("/website-project", "/", vec!["w", "e", "b", "s", "i", "t"]),
                ("website-project", "", vec!["w", "e", "b", "s", "i", "t"]),
                (
                    "/a/e\u{301}te\u{301}-project/",
                    "…/",
                    vec!["e\u{301}", "t", "e\u{301}"],
                ),
                (
                    "/a/\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{540d}\u{524d}\u{3067}\u{3059}",
                    "…/",
                    vec!["\u{65e5}", "\u{672c}", "\u{8a9e}"],
                ),
            ] {
                for kept in 1..=name.len() {
                    let cut = format!("{before}{}{ELLIPSIS}", name[..kept].concat());
                    let line = fit(path, line_width(ctx, &cut));
                    assert_eq!(line.text(), cut, "{path:?}");
                    assert!(line.is_elided());
                }
                // With room for "…/…" and for "……" but for no character of
                // the name, one "…" says it all.
                let first = format!("{before}{}{ELLIPSIS}", name[0]);
                let room = line_width(ctx, &first) - 0.5;
                assert!(room > line_width(ctx, &format!("{before}{ELLIPSIS}")));
                assert!(!before.starts_with(ELLIPSIS) || room > ellipsis * 2.0);
                for room in [room, ellipsis] {
                    let line = fit(path, room);
                    assert_eq!(line.text(), ELLIPSIS, "{path:?} in {room}");
                    assert!(line.is_elided());
                }
                // Below the width of "…" it is the first character of the
                // whole path, which painting clips.
                let start = path.graphemes(true).next().unwrap();
                for room in [ellipsis - 0.5, 0.0] {
                    assert_eq!(fit(path, room).text(), start, "{path:?} in {room}");
                }
            }
            // Separators alone are no name to show a part of.
            for path in ["C:\\", "///"] {
                assert_eq!(fit(path, ellipsis).text(), ELLIPSIS, "{path:?}");
            }
            assert_eq!(fit("/", 1.0).text(), "/");
        });
    }

    #[test]
    fn a_path_with_line_breaks_shows_its_first_line() {
        with_shaper(|ctx| {
            let fit = |text: &str, room: f32| {
                ElidedLine::with_elision(ctx, text, &style(), room, Elision::PATH)
            };
            let width = |text: &str| line_width(ctx, text);
            for text in [
                "/alpha/beta/gamma\nsecond line",
                "/alpha/beta/gamma\r\nsecond line",
            ] {
                // A "…" behind the line stands for the other lines.
                for room in [f32::INFINITY, width("/alpha/beta/gamma…")] {
                    let line = fit(text, room);
                    assert_eq!(line.text(), "/alpha/beta/gamma…", "in {room}");
                    assert!(line.is_elided());
                }
                // And one in front for the start that is left out.
                let mut wider = "/alpha/beta/gamma…";
                for short in ["…/beta/gamma…", "…/gamma…", "…/gamm…"] {
                    for room in [width(short), width(wider) - 0.5] {
                        assert_eq!(fit(text, room).text(), short, "{text:?} in {room}");
                    }
                    wider = short;
                }
                assert_eq!(fit(text, width("…/g…") - 0.5).text(), ELLIPSIS);
            }
            // A first line without text.
            assert_eq!(fit("\nsecond line", 200.0).text(), ELLIPSIS);
            assert_eq!(fit("/\nsecond line", 200.0).text(), "/…");
        });
    }

    #[test]
    fn whitespace_before_a_line_break_does_not_displace_a_fitting_path_component() {
        with_shaper(|ctx| {
            for last in [
                "images",
                "תמונות",
                "2024 תמונות",
                "٢٠٢٤ صور",
                "ffi assets",
                "a\u{301}b",
                "files/",
                "エントリ",
            ] {
                let expected = format!("…/assets/{last}…");
                let room = line_width(ctx, &expected) + 0.5;
                let fit =
                    |path: &str| ElidedLine::with_elision(ctx, path, &style(), room, Elision::PATH);
                for root in ["folder", "תיקייה"] {
                    let path = format!("/{root}/with/enough/extra/path/content/assets/{last}");
                    let clean = fit(&format!("{path}\nmore"));
                    let padded = fit(&format!("{path}{}\r\nmore", " ".repeat(72)));
                    if root == "folder" {
                        assert_eq!(clean.text(), expected, "{path:?}");
                    }
                    assert_eq!(padded.text(), clean.text(), "{path:?}");
                    assert_eq!(padded.width(), clean.width());
                    assert_eq!(padded.kept, clean.kept);
                }
            }
        });
    }

    #[test]
    fn a_line_can_be_cut_at_other_separators() {
        assert_eq!(Elision::default(), Elision::END);
        assert_eq!(Elision::PATH, Elision::before(&['/', '\\']));
        with_shaper(|ctx| {
            let colons = Elision::before(&[':']);
            let dots = Elision::before(&['.']);
            assert_shortens_to(
                ctx,
                colons,
                "alpha::beta::gamma",
                &["…::beta::gamma", "…::gamma"],
            );
            assert_shortens_to(ctx, dots, "alpha.beta.gamma", &["….beta.gamma", "….gamma"]);

            // The last part is cut at its end where it does not fit.
            let text = "alpha::beta::gamma";
            let room = line_width(ctx, "…::ga…");
            assert_eq!(
                ElidedLine::with_elision(ctx, text, &style(), room, colons).text(),
                "…::ga…"
            );

            // Text with none of the separators is cut at its end, as it is
            // without an elision.
            for room in [line_width(ctx, "alpha::be…"), 40.0, 4.0, 0.0] {
                let plain = ElidedLine::new(ctx, text, &style(), room);
                for elision in [dots, Elision::before(&[]), Elision::PATH, Elision::END] {
                    let line = ElidedLine::with_elision(ctx, text, &style(), room, elision);
                    assert_eq!(line.text(), plain.text(), "{elision:?} in {room}");
                    assert_eq!(line.is_elided(), plain.is_elided());
                    assert_eq!(line.width(), plain.width());
                }
            }
            let room = line_width(ctx, "alpha::be…");
            assert_eq!(
                ElidedLine::with_elision(ctx, text, &style(), room, dots).text(),
                "alpha::be…"
            );
        });
    }

    #[test]
    fn an_elided_line_keeps_the_direction_of_the_whole_text() {
        const HEBREW: &str = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}";
        let rect = Rect::new(20.0, 30.0, 360.0, 24.0);
        // What a line shows of `text` in the room `fitting` takes, where it
        // is drawn, and how.
        let drawn = |text: String, fitting: String, elision: Elision| {
            let shown = Rc::new(RefCell::new(String::new()));
            let seen = Rc::clone(&shown);
            let mut runtime = Application::new()
                .window(WindowBuilder::new().title("Text").root(Probe {
                    measure: None,
                    paint: Box::new(move |ctx| {
                        let room = ElidedLine::new(ctx, &fitting, &style(), f32::INFINITY).width();
                        let line = ElidedLine::with_elision(ctx, &text, &style(), room, elision);
                        assert!(line.is_elided(), "{line:?}");
                        *seen.borrow_mut() = line.text().to_string();
                        line.paint(ctx, rect, TextAlign::Start);
                    }),
                }))
                .build()
                .unwrap();
            let window_id = runtime.window_ids()[0];
            let output = runtime.render(window_id).unwrap();
            let registry = output.frame.text_layout_registry.as_ref();
            let mut layouts = Vec::new();
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::DrawShapedText(text) = command
                    && let Some(layout) = text.resolve(registry)
                {
                    layouts.push((text.origin, layout.clone()));
                }
            });
            let [(origin, layout)] = &layouts[..] else {
                panic!("one text is drawn: {layouts:?}");
            };
            assert_eq!(layout.text(), shown.borrow().as_str());
            (origin.x, layout.clone())
        };
        // Where the character at `offset` of the shown text is drawn.
        let x_of = |layout: &sui_text::TextLayout, offset: usize| {
            layout
                .clusters()
                .iter()
                .find(|cluster| cluster.byte_range.contains(&offset))
                .unwrap_or_else(|| panic!("a character at {offset}"))
                .rect
                .x()
        };

        // Left to right, like its first letters, although what is left of it
        // starts with a Hebrew name: "…" stays in front and "images" last.
        let shown = format!("…/{HEBREW}/images");
        let (_, layout) = drawn(
            format!("/home/{HEBREW}/images"),
            shown.clone(),
            Elision::PATH,
        );
        assert_eq!(layout.text(), shown);
        let images = x_of(&layout, shown.find("images").unwrap());
        let name = x_of(&layout, shown.find(HEBREW).unwrap());
        assert!(
            x_of(&layout, 0) < name && name < images,
            "{shown:?} runs left to right"
        );

        // Right to left, like the Hebrew name it starts with, although what
        // is left of it has Latin letters only: "…" is the first thing from
        // the right.
        let shown = "…/home/images".to_string();
        let (_, layout) = drawn(
            format!("{HEBREW}/home/images"),
            shown.clone(),
            Elision::PATH,
        );
        assert_eq!(layout.text(), shown);
        assert!(
            x_of(&layout, 0) > x_of(&layout, shown.find("images").unwrap()),
            "{shown:?} runs right to left"
        );

        // A line that runs as the whole text does is painted as any line is.
        let (x, layout) = drawn(
            "/services/website/assets/images".to_string(),
            "…/assets/images".to_string(),
            Elision::PATH,
        );
        let plain = render(Probe {
            measure: None,
            paint: Box::new(move |ctx| {
                paint_text_line(ctx, rect, "…/assets/images", &style(), TextAlign::Start);
            }),
        })
        .remove(0);
        assert_eq!(plain.text, layout.text());
        assert_eq!(plain.origin.x, x);
    }

    #[test]
    fn a_place_in_an_elided_line_maps_to_the_whole_text() {
        with_shaper(|ctx| {
            const PATH: &str = "/services/website/assets/images";
            let fit = |text: &str, shown: &str, elision: Elision| {
                let line =
                    ElidedLine::with_elision(ctx, text, &style(), line_width(ctx, shown), elision);
                assert_eq!(line.text(), shown, "{text:?}");
                line
            };
            // Where the shown line has the caret before its byte `offset`.
            let x_at = |line: &ElidedLine, offset: usize| {
                line.layout()
                    .expect("a fitted line has a layout")
                    .caret_rect(offset)
                    .x()
            };
            // Every character boundary of the kept part maps to its place in
            // the whole text, and a place on a "…" to the nearest end of
            // what is kept.
            let assert_maps = |line: &ElidedLine, text: &str, kept: std::ops::Range<usize>| {
                let shown = line.text();
                let lead = shown
                    .find(&text[kept.clone()])
                    .expect("the kept part is shown");
                for (offset, _) in text[kept.clone()].char_indices() {
                    assert_eq!(
                        line.source_offset_at(x_at(line, lead + offset)),
                        kept.start + offset,
                        "{shown:?} at {offset}"
                    );
                }
                let end = x_at(line, shown.len());
                assert_eq!(
                    line.source_offset_at(x_at(line, lead + kept.len())),
                    kept.end
                );
                assert_eq!(line.source_offset_at(-40.0), kept.start, "{shown:?}");
                assert_eq!(line.source_offset_at(0.0), kept.start, "{shown:?}");
                assert_eq!(line.source_offset_at(end), kept.end, "{shown:?}");
                assert_eq!(line.source_offset_at(end + 40.0), kept.end, "{shown:?}");
                if lead > 0 {
                    // Anywhere on the "…" in front.
                    let ellipsis = x_at(line, lead);
                    for part in [0.1, 0.5, 0.9] {
                        assert_eq!(line.source_offset_at(ellipsis * part), kept.start);
                    }
                }
                if lead + kept.len() < shown.len() {
                    // Anywhere on the "…" behind.
                    let start = x_at(line, lead + kept.len());
                    for part in [0.1, 0.5, 0.9] {
                        assert_eq!(
                            line.source_offset_at(start + (end - start) * part),
                            kept.end
                        );
                    }
                }
            };

            // A line that fits maps to itself.
            let whole = fit(PATH, PATH, Elision::PATH);
            assert_maps(&whole, PATH, 0..PATH.len());
            // The end of a path, after a "…".
            let end = fit(PATH, "…/assets/images", Elision::PATH);
            assert_maps(&end, PATH, PATH.find("/assets").unwrap()..PATH.len());
            // A "…" on both sides.
            let both = fit(PATH, "…/ima…", Elision::PATH);
            let images = PATH.find("/images").unwrap();
            assert_maps(&both, PATH, images..images + "/ima".len());
            // The start of a line, before a "…".
            let start = fit(PATH, "/services/web…", Elision::END);
            assert_maps(&start, PATH, 0.."/services/web".len());
            // Characters of more than one byte.
            let accents = "/B\u{fc}cher/\u{dc}bergr\u{f6}\u{df}en/\u{e7}\u{e0}";
            let accented = fit(
                accents,
                "…/\u{dc}bergr\u{f6}\u{df}en/\u{e7}\u{e0}",
                Elision::PATH,
            );
            assert_maps(
                &accented,
                accents,
                accents.find("/\u{dc}").unwrap()..accents.len(),
            );
            // The first line of several, before the "…" for the others.
            let lines = "/alpha/beta\nsecond line";
            let first = fit(lines, "/alpha/beta…", Elision::PATH);
            assert_maps(&first, lines, 0.."/alpha/beta".len());
            let cut = fit(lines, "…/beta…", Elision::PATH);
            assert_maps(&cut, lines, "/alpha".len().."/alpha/beta".len());

            // Only "…": the start of the last part, or of the text.
            for (elision, place) in [(Elision::PATH, images), (Elision::END, 0)] {
                let nothing = fit(PATH, ELLIPSIS, elision);
                for x in [-5.0, 0.0, 3.0, 400.0] {
                    assert_eq!(nothing.source_offset_at(x), place, "{elision:?} at {x}");
                }
            }
            // Too narrow for "…": the first character, either side of it.
            let narrow = ElidedLine::with_elision(ctx, PATH, &style(), 1.0, Elision::PATH);
            assert_eq!(narrow.text(), "/");
            assert_eq!(narrow.source_offset_at(0.0), 0);
            assert_eq!(narrow.source_offset_at(400.0), 1);
        });
    }

    #[test]
    fn a_line_keeps_digits_before_hebrew_or_arabic() {
        // Digits read left to right, also in a line that reads right to left
        // because of the word after them. A line that is not wrapped used to
        // lose such a first run.
        const WORDS: &str =
            "\u{5ea}\u{5de}\u{5d5}\u{5e0}\u{5d5}\u{5ea} \u{5de}\u{5d4}\u{5e7}\u{5d9}\u{5e5}";
        let whole = format!("2024 {WORDS}");
        let arabic = "12 \u{635}\u{648}\u{631}".to_string();
        let rect = Rect::new(20.0, 30.0, 360.0, 24.0);
        let shown = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&shown);
        let texts = [whole.clone(), arabic.clone()];
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Text").root(Probe {
                measure: None,
                paint: Box::new(move |ctx| {
                    let mut seen = seen.borrow_mut();
                    seen.clear();
                    for (row, text) in texts.iter().enumerate() {
                        let rect = rect.translate(sui_core::Vector::new(0.0, row as f32 * 80.0));
                        // Whole, on a line that never wraps.
                        paint_text_line(ctx, rect, text, &style(), TextAlign::Start);
                        seen.push(text.clone());
                        // Cut at its end, to its digits and a few letters.
                        let room =
                            ElidedLine::new(ctx, text, &style(), f32::INFINITY).width() * 0.7;
                        let line = ElidedLine::new(ctx, text, &style(), room);
                        assert!(line.is_elided(), "{line:?}");
                        assert!(line.text().starts_with(&text[..2]), "{line:?}");
                        line.paint(
                            ctx,
                            rect.translate(sui_core::Vector::new(0.0, 30.0)),
                            TextAlign::Start,
                        );
                        seen.push(line.text().to_string());
                    }
                }),
            }))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        let output = runtime.render(window_id).unwrap();
        let registry = output.frame.text_layout_registry.as_ref();
        let mut drawn = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command
                && let Some(layout) = text.resolve(registry)
            {
                drawn.push(layout.clone());
            }
        });
        let shown = shown.borrow();
        assert_eq!(
            drawn.iter().map(|layout| layout.text()).collect::<Vec<_>>(),
            shown.iter().map(String::as_str).collect::<Vec<_>>()
        );
        for layout in &drawn {
            let text = layout.text();
            assert_eq!(layout.lines().len(), 1, "{text:?}");
            let mut bytes = vec![false; text.len()];
            for cluster in layout.clusters() {
                bytes[cluster.byte_range.clone()].fill(true);
            }
            assert!(
                bytes.iter().all(|drawn| *drawn),
                "{text:?} is drawn without some of it: {bytes:?}"
            );
        }
    }

    /// Run `check` with a context that shapes text and a style in the
    /// bundled Noto Sans, so that what fits does not depend on the fonts of
    /// the machine. Its letters kern with "…", which the fonts of some
    /// platforms do not.
    fn with_bundled_font(check: impl Fn(&MeasureCtx, &TextStyle) + 'static) {
        let ran = Rc::new(Cell::new(false));
        let seen = Rc::clone(&ran);
        let mut application = Application::new();
        let font = application
            .register_font_bytes(
                include_bytes!("../../sui-text/assets/NotoSans-Regular.ttf").as_slice(),
            )
            .expect("the bundled font registers");
        let style = TextStyle {
            font: Some(font),
            ..style()
        };
        let mut runtime = application
            .window(WindowBuilder::new().title("Text").root(Probe {
                measure: Some(Box::new(move |ctx| {
                    check(ctx, &style);
                    seen.set(true);
                })),
                paint: Box::new(|_| {}),
            }))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        runtime.render(window_id).unwrap();
        assert!(ran.get(), "the check ran");
    }

    #[test]
    fn a_line_with_room_for_a_character_and_an_ellipsis_shows_both() {
        with_bundled_font(|ctx, style| {
            let width = |text: &str| ElidedLine::new(ctx, text, style, f32::INFINITY).width();
            // "P" and "…" kern: together they take less room than the two
            // take apart, which is what the fitting first guesses from.
            let kerned = width("P…");
            assert!(
                kerned < width("P") + width(ELLIPSIS) - 0.5,
                "the bundled font kerns \"P\" with \"…\""
            );
            assert_eq!(ElidedLine::new(ctx, "Projects", style, kerned).text(), "P…");
            // White space at the start is no character to show on its own.
            let spaced = width(" d…");
            assert_eq!(ElidedLine::new(ctx, " drafts", style, spaced).text(), " d…");
            assert_eq!(
                ElidedLine::new(ctx, " drafts", style, spaced - 0.5).text(),
                ELLIPSIS
            );

            // The least width a text is said to show a character in is the
            // least width its line shows one in.
            for text in [
                "Projects",
                "Videos",
                "Work",
                "Vault",
                "images",
                "r",
                "a",
                "ab",
                " drafts",
                "  x y",
                " ",
                "",
                "one\ntwo",
                "P\ntwo",
                " \u{e9}t\u{e9}",
                // A first line with nothing to show, and other lines after
                // it: "…" is all such a text shows, in any width.
                "\nReport",
                "  \nReport",
            ] {
                let least = least_elided_width(ctx, text, style);
                for step in 0..=240 {
                    let room = step as f32 * 0.25;
                    if (room - least).abs() < 0.02 {
                        continue;
                    }
                    let line = ElidedLine::new(ctx, text, style, room);
                    // All of it, or some of it before a "…": not "…" alone,
                    // and not a first character that is there to be clipped.
                    let shows = !line.is_elided()
                        || (line.text() != ELLIPSIS && line.text().ends_with(ELLIPSIS));
                    assert_eq!(
                        shows,
                        room >= least,
                        "{text:?} in {room} shows {:?}, and its least width is {least}",
                        line.text()
                    );
                }
            }
        });
    }

    /// A shaper that notes which text it laid out in which direction.
    struct Noting<'a> {
        ctx: &'a MeasureCtx,
        seen: RefCell<Vec<(String, sui_text::TextDirection)>>,
    }

    impl super::TextShaper for Noting<'_> {
        fn shape_document(
            &self,
            request: sui_text::TextLayoutRequest,
        ) -> sui_core::Result<sui_text::TextLayout> {
            for paragraph in &request.document.paragraphs {
                let text = paragraph
                    .spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>();
                self.seen
                    .borrow_mut()
                    .push((text, paragraph.style.direction));
            }
            self.ctx.shape_document(request)
        }
    }

    #[test]
    fn the_least_width_of_a_line_is_measured_as_the_line_is_drawn() {
        use sui_text::TextDirection;

        with_bundled_font(|ctx, style| {
            const HEBREW: &str = "\u{5ea}\u{5de}\u{5d5}\u{5e0}\u{5d5}\u{5ea}";
            // Digits read left to right, and so does "7…" on its own, as one
            // run whose two characters a font can kern. The whole line reads
            // right to left. Cut, it is drawn that way too: the digit and
            // the "…" are shaped apart and take the room of both.
            let text = format!("7 {HEBREW}");
            let cut = format!("7{ELLIPSIS}");
            let noting = Noting {
                ctx,
                seen: RefCell::new(Vec::new()),
            };
            let least = least_elided_width(&noting, &text, style);
            let last = noting
                .seen
                .borrow()
                .iter()
                .rfind(|(text, _)| *text == cut)
                .map(|(_, direction)| *direction);
            assert_eq!(last, Some(TextDirection::RightToLeft));

            // It is the width of the line that is drawn in it.
            let line = ElidedLine::new(ctx, &text, style, least);
            assert_eq!(line.text(), cut);
            assert!(
                line.directed,
                "the cut line takes the direction of the whole"
            );
            assert!(
                (line.width() - least).abs() < 0.01,
                "{} in {least}",
                line.width()
            );

            // A line that reads the way its cut start does is measured once.
            let noting = Noting {
                ctx,
                seen: RefCell::new(Vec::new()),
            };
            least_elided_width(&noting, "Projects", style);
            let directions = noting
                .seen
                .borrow()
                .iter()
                .filter(|(text, _)| text == "P\u{2026}")
                .map(|(_, direction)| *direction)
                .collect::<Vec<_>>();
            assert_eq!(directions, [TextDirection::Auto]);
        });
    }

    #[test]
    fn a_line_turned_to_the_direction_of_the_whole_text_still_fits() {
        with_bundled_font(|ctx, style| {
            const HEBREW: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
            // What is left of each of these would run the other way than the
            // whole of it does, and is turned.
            for (text, elision) in [
                (format!("{HEBREW}/reports"), Elision::PATH),
                (format!("{HEBREW}/home/reports"), Elision::PATH),
                (format!("/home/{HEBREW} {HEBREW}"), Elision::PATH),
                (format!("12 345 {HEBREW} {HEBREW}"), Elision::END),
            ] {
                let whole = ElidedLine::new(ctx, &text, style, f32::INFINITY).width();
                let mut turned = 0;
                for step in 0..(whole * 4.0) as usize {
                    let room = step as f32 * 0.25;
                    let line = ElidedLine::with_elision(ctx, &text, style, room, elision);
                    assert!(line.is_elided(), "{text:?} in {room}: {:?}", line.text());
                    turned += usize::from(line.directed);
                    // The width a line reports is that of what it draws.
                    let layout = line.layout().expect("a fitted line has a layout");
                    assert_eq!(line.width(), layout.measurement().width);
                    // What has a "…" was measured to fit, in the direction
                    // it is drawn in. A first character alone is there to be
                    // clipped.
                    if line.text().ends_with(ELLIPSIS) || line.text().starts_with(ELLIPSIS) {
                        assert!(
                            line.width() <= room + 0.01,
                            "{:?} of {text:?} is {} wide in {room}",
                            line.text(),
                            line.width()
                        );
                    }
                }
                assert!(turned > 0, "{text:?} is turned at some width");
            }
        });
    }

    #[test]
    fn white_space_at_the_end_of_a_path_is_no_part_of_its_own() {
        // In the bundled font, because what fits beside a "…" follows from
        // the widths of the letters: "…/…" has room for "/a…" where "a" and
        // "l" are wider than "…", and for "/al…" in a font where they are
        // not.
        with_bundled_font(|ctx, style| {
            let fit = |text: &str, room: f32| {
                ElidedLine::with_elision(ctx, text, style, room, Elision::PATH)
            };
            let width = |text: &str| ElidedLine::new(ctx, text, style, f32::INFINITY).width();
            // The room that "…/…" would take, with nothing of a name in it.
            let empty = width("…/…");
            for text in [
                "/alpha/ \nsecond line",
                "/alpha/\t\r\nsecond line",
                "/alpha/ ",
                "/alpha/beta/ \nsecond line",
                "/alpha/beta//  \nsecond line",
            ] {
                let line = text.lines().next().unwrap();
                for step in 0..=(width(line) * 4.0) as usize + 80 {
                    let room = step as f32 * 0.25;
                    let shown = fit(text, room);
                    let between = shown
                        .text()
                        .strip_prefix(ELLIPSIS)
                        .and_then(|rest| rest.strip_suffix(ELLIPSIS));
                    assert!(
                        between.is_none_or(|between| {
                            between.contains(|character: char| character.is_alphanumeric())
                        }),
                        "{text:?} in {room} shows {:?}",
                        shown.text()
                    );
                }
            }
            // The white space belongs to the last part, as the separators
            // at the end of a line do. A line of one part is cut at its end.
            assert!(
                width("/a…") <= empty && width("/al…") > empty,
                "the bundled font has room for one letter in the width of \"…/…\""
            );
            for text in ["/alpha/ \nsecond line", "/alpha/ "] {
                assert_eq!(fit(text, empty).text(), "/a…", "{text:?}");
            }
            let text = "/alpha/beta/ \nsecond line";
            assert_eq!(fit(text, f32::INFINITY).text(), "/alpha/beta/…");
            assert_eq!(fit(text, width("…/beta/…")).text(), "…/beta/…");
            assert_eq!(fit(text, width("…/beta/…") - 0.5).text(), "…/beta…");
            assert_eq!(fit(text, width("…/be…")).text(), "…/be…");
        });
    }

    #[test]
    fn wrap_text_lines_preserves_newlines_and_keeps_long_words() {
        let lines = wrap_text_lines("alpha beta\nsuperlongword gamma", 10.0, |text| {
            text.chars().count() as f32
        });

        assert_eq!(
            lines,
            vec![
                "alpha beta".to_string(),
                "superlongword".to_string(),
                "gamma".to_string(),
            ]
        );
    }
}
