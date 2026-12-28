use std::{
    collections::hash_map::DefaultHasher,
    collections::{BTreeMap, HashMap},
    hash::{Hash, Hasher},
    ops::Range,
    sync::Arc,
};

use cosmic_text::{Align, AttrsOwned, Buffer, Ellipsize, Hinting, LayoutGlyph, Wrap};
use sui_core::{Error, Rect, Result, Size, Vector};

use crate::{
    flatten::{FlattenedParagraph, FlattenedTextDocument},
    font::{FontContext, ResolvedSpanInput, ResolvedTextFace},
    model::{
        ShapedGlyph, TextCluster, TextClusterGeometry, TextDirection, TextFlowDirection,
        TextLayout, TextLayoutData, TextLayoutId, TextLayoutMetadata, TextLayoutRun,
        TextLayoutVersion, TextLine, TextMeasurement, TextParagraphLayout, TextStyle, TextWrap,
    },
    prepared::{
        PreparedLineLayoutKey, PreparedParagraphKey, PreparedParagraphState, PreparedSpanKey,
    },
};

const DIRECTION_SENTINEL_METADATA: usize = usize::MAX;

fn with_prepared_paragraph<T>(
    paragraph: &FlattenedParagraph,
    resolved_spans: &[ResolvedSpanInput],
    font_context: &mut FontContext,
    consume: impl FnOnce(&mut PreparedParagraphState, &mut FontContext) -> Result<T>,
) -> Result<T> {
    let spans = &resolved_spans[paragraph.span_range.clone()];
    let primary = spans
        .first()
        .map(|span| span.style.clone())
        .unwrap_or_default();
    let defaults = default_attrs_for_style(
        &primary,
        spans.first().and_then(|span| span.family_name.as_deref()),
        DIRECTION_SENTINEL_METADATA,
    );
    let key = PreparedParagraphKey {
        direction: paragraph.style.direction,
        writing_mode: paragraph.style.writing_mode,
        defaults: AttrsOwned::new(&defaults),
        spans: spans
            .iter()
            .enumerate()
            .map(|(index, span)| PreparedSpanKey {
                text: span.text.clone(),
                attrs: AttrsOwned::new(&FontContext::attrs_for_span(span, index)),
            })
            .collect(),
    };
    let mut prepared = if let Some(prepared) = font_context.preparation.paragraphs.take(&key) {
        prepared
    } else {
        let metrics = crate::font::cosmic_metrics(primary.font_size, primary.line_height);
        let mut buffer = Buffer::new_empty(metrics);
        let prefix = direction_prefix(paragraph.style.direction);
        let suffix = if prefix.is_empty() { "" } else { "\u{202C}" };
        let rich_spans = (!prefix.is_empty())
            .then_some((prefix, defaults.clone()))
            .into_iter()
            .chain(
                key.spans
                    .iter()
                    .map(|span| (span.text.as_str(), span.attrs.as_attrs())),
            )
            .chain((!suffix.is_empty()).then_some((suffix, defaults.clone())));
        buffer.set_rich_text(rich_spans, &defaults, cosmic_text::Shaping::Advanced, None);
        // Shape through Buffer so its rich-text normalization, tabs and direction
        // handling stay identical to the materialized path. Retain only the shape:
        // its allocations are inspectable and independent of a wrapping width.
        let shape = buffer
            .line_shape(font_context.shaping_fonts(spans), 0)
            .ok_or_else(|| Error::new("cosmic-text paragraph buffer did not contain a line"))?
            .clone();
        PreparedParagraphState {
            shape,
            metrics,
            lines: Vec::new(),
            layout_key: None,
        }
    };
    let result = consume(&mut prepared, font_context);
    let bytes = key
        .allocated_bytes()
        .saturating_add(prepared.allocated_bytes());
    font_context
        .preparation
        .paragraphs
        .insert(key, prepared, bytes);
    result
}

fn layout_prepared_paragraph(
    prepared: &mut PreparedParagraphState,
    style: &crate::model::TextParagraphStyle,
    width: Option<f32>,
) {
    let width = width.map(|value| value.max(0.0));
    let key = PreparedLineLayoutKey {
        width: width.map(f32::to_bits),
        align: style.align,
        wrap: style.wrap,
    };
    if prepared.layout_key == Some(key) {
        return;
    }
    // The same Cosmic line breaker is used for size-only and materialized output.
    // Preserve its last line arrays so a measure/paint pass at this width reuses them.
    // Cosmic's scratch owns private spare vectors. Keep it transient rather than
    // retaining unaccountable allocations outside the prepared-cache byte budget.
    let mut scratch = cosmic_text::ShapeBuffer::default();
    let mut break_lines = |prepared: &mut PreparedParagraphState, width: Option<f32>, wrap| {
        prepared.shape.layout_to_buffer(
            &mut scratch,
            prepared.metrics.font_size,
            width,
            wrap,
            Ellipsize::None,
            map_align(style.align, style.direction),
            &mut prepared.lines,
            None,
            Hinting::Disabled,
        );
    };
    if style.wrap == TextWrap::NoWrap && starts_against_its_direction(&prepared.shape) {
        // Cosmic's unwrapped line gives a first run that reads against the
        // paragraph an empty range, and so leaves it out: the digits of
        // "2024" before a Hebrew word. Its line breaker keeps the run. With
        // no width to break at it breaks nothing, where a width taken from a
        // measured line can be a rounding step less than the breaker's own
        // sum. So the line is laid out without a width and then moved to
        // where cosmic puts an unwrapped line in the box.
        break_lines(prepared, None, Wrap::WordOrGlyph);
        if let Some(box_width) = width {
            let rtl = prepared.shape.rtl;
            let align = map_align(style.align, style.direction).unwrap_or(if rtl {
                Align::Right
            } else {
                Align::Left
            });
            // Without a width a line starts at the edge of the widest one.
            let widest = prepared.lines.iter().map(|line| line.w).fold(0.0, f32::max);
            for line in &mut prepared.lines {
                // A line wider than its box starts at the edge of the box and
                // leaves it on the far side.
                let spare = (box_width - line.w).max(0.0);
                let inset = match (align, rtl) {
                    (Align::Left, true) | (Align::Right, false) | (Align::End, _) => spare,
                    (Align::Center, _) => spare / 2.0,
                    (Align::Left, false) | (Align::Right, true) | (Align::Justified, _) => 0.0,
                };
                let shift = if rtl {
                    box_width - inset - widest
                } else {
                    inset
                };
                for glyph in &mut line.glyphs {
                    glyph.x += shift;
                }
            }
        }
    } else {
        break_lines(prepared, width, map_wrap(style.wrap));
    }
    prepared.layout_key = Some(key);
}

/// Whether the paragraph starts with a run that reads against it, as digits
/// do before the Hebrew or Arabic letters that make it read right to left.
fn starts_against_its_direction(shape: &cosmic_text::ShapeLine) -> bool {
    shape
        .spans
        .first()
        .is_some_and(|span| span.level.is_rtl() != shape.rtl)
}

/// A box dimension that constrains layout. Non-finite dimensions leave the
/// text unconstrained: an infinite width does not wrap, and an infinite height
/// sizes the box to the text instead of centering the lines in it.
fn constraint(dimension: f32) -> Option<f32> {
    dimension.is_finite().then_some(dimension)
}

pub(crate) fn measure_document_size(
    flattened: &FlattenedTextDocument,
    resolved_spans: &[ResolvedSpanInput],
    box_size: Option<Size>,
    font_context: &mut FontContext,
) -> Result<Size> {
    let mut width = 0.0_f32;
    let mut height = 0.0_f32;
    let mut ascent = 0.0_f32;
    let mut descent = 0.0_f32;
    for paragraph in &flattened.paragraphs {
        with_prepared_paragraph(
            paragraph,
            resolved_spans,
            font_context,
            |prepared, _font_context| {
                let indent = paragraph.style.applied_indent();
                layout_prepared_paragraph(
                    prepared,
                    &paragraph.style,
                    wrap_width(box_size.and_then(|size| constraint(size.width)), indent),
                );
                let paragraph_top = height;
                let mut line_top = 0.0_f32;
                for line in &prepared.lines {
                    let line_height = line.line_height_opt.unwrap_or(prepared.metrics.line_height);
                    width = width.max(line.w + indent);
                    // Match materialization's translated line rectangles and arithmetic order.
                    height = height.max((line_top + paragraph_top) + line_height);
                    ascent = ascent.max(line.max_ascent);
                    descent = descent.max(line.max_descent);
                    line_top += line_height;
                }
                Ok(())
            },
        )?;
    }
    Ok(Size::new(width, height.max(ascent + descent)))
}

#[derive(Debug, Clone)]
struct PreparedGlyph {
    glyph_id: u16,
    cluster_start: usize,
    span_metadata: usize,
    origin_x: f32,
    origin_y: f32,
    advance: Vector,
    scale: f32,
    bounds: Option<Rect>,
    face_index: usize,
    direction: TextFlowDirection,
}

#[derive(Debug, Clone)]
struct PreparedRunSegment {
    span_metadata: usize,
    byte_range: Range<usize>,
    face_index: usize,
    direction: TextFlowDirection,
    glyph_range: Range<usize>,
    rect: Rect,
}

#[derive(Debug, Clone)]
struct PreparedLine {
    paragraph_index: usize,
    byte_range: Range<usize>,
    rect: Rect,
    baseline: f32,
    ascent: f32,
    descent: f32,
    width: f32,
    direction: TextFlowDirection,
    clusters: Vec<TextClusterGeometry>,
    glyphs: Vec<PreparedGlyph>,
    runs: Vec<PreparedRunSegment>,
}

#[derive(Debug, Clone)]
struct PreparedParagraph {
    paragraph_index: usize,
    byte_range: Range<usize>,
    style: crate::model::TextParagraphStyle,
    rect: Rect,
    line_range: Range<usize>,
}

#[derive(Debug)]
struct PreparedParagraphResult {
    paragraph_rect: Rect,
    lines: Vec<PreparedLine>,
}

struct GlyphPreparationContext<'a> {
    paragraph_start: usize,
    baseline: f32,
    font_context: &'a mut FontContext,
    span_start: usize,
    faces: &'a mut Vec<ResolvedTextFace>,
    face_slots: &'a mut HashMap<cosmic_text::fontdb::ID, usize>,
    max_cap_height: &'a mut Option<f32>,
}

struct LayoutVersionInputs<'a> {
    box_size: Size,
    faces: &'a [ResolvedTextFace],
    measurement: TextMeasurement,
    paragraphs: &'a [TextParagraphLayout],
    lines: &'a [TextLine],
    runs: &'a [TextLayoutRun],
    clusters: &'a [TextCluster],
    glyphs: &'a [ShapedGlyph],
}

pub(crate) fn layout_document(
    flattened: FlattenedTextDocument,
    resolved_spans: Vec<ResolvedSpanInput>,
    box_size: Option<Size>,
    font_context: &mut FontContext,
    layout_id: TextLayoutId,
) -> Result<TextLayout> {
    let box_width = box_size.and_then(|size| constraint(size.width));
    let box_height = box_size.and_then(|size| constraint(size.height));
    let mut faces = vec![font_context.default_face().clone()];
    let mut face_slots: HashMap<cosmic_text::fontdb::ID, usize> = HashMap::new();

    let mut paragraphs = Vec::with_capacity(flattened.paragraphs.len());
    let mut lines = Vec::new();
    let mut measured_width = 0.0_f32;
    let mut block_height = 0.0_f32;
    let mut max_ascent = 0.0_f32;
    let mut max_descent = 0.0_f32;
    let mut max_cap_height: Option<f32> = None;

    for paragraph in &flattened.paragraphs {
        // An indented paragraph wraps within what its indent leaves, then
        // moves in by it. A right-to-left one keeps its lines where they
        // are: the room it gave up is the indent on its right.
        let indent = paragraph.style.applied_indent();
        let prepared = prepare_paragraph(
            paragraph,
            &resolved_spans,
            wrap_width(box_width, indent),
            font_context,
            &mut faces,
            &mut face_slots,
            &mut max_cap_height,
        )?;

        let paragraph_top = block_height;
        let mut prepared = prepared;
        let right_to_left = prepared
            .lines
            .first()
            .is_some_and(|line| line.direction == TextFlowDirection::RightToLeft);
        let shift = if right_to_left { 0.0 } else { indent };
        translate_prepared_paragraph(&mut prepared, Vector::new(shift, paragraph_top));

        for line in &prepared.lines {
            measured_width = measured_width.max(line.width + indent);
            block_height = block_height.max(line.rect.max_y());
            max_ascent = max_ascent.max(line.ascent);
            max_descent = max_descent.max(line.descent);
        }

        paragraphs.push(PreparedParagraph {
            paragraph_index: paragraph.index,
            byte_range: paragraph.byte_range.clone(),
            style: paragraph.style.clone(),
            rect: prepared.paragraph_rect,
            line_range: lines.len()..(lines.len() + prepared.lines.len()),
        });
        lines.extend(prepared.lines);
    }

    if lines.is_empty() {
        let default_style = resolved_spans
            .first()
            .map(|span| span.style.clone())
            .unwrap_or_default();
        lines.push(PreparedLine {
            paragraph_index: 0,
            byte_range: 0..0,
            rect: Rect::new(0.0, 0.0, 0.0, default_style.line_height),
            baseline: default_style.font_size,
            ascent: default_style.font_size,
            descent: 0.0,
            width: 0.0,
            direction: TextFlowDirection::LeftToRight,
            clusters: Vec::new(),
            glyphs: Vec::new(),
            runs: Vec::new(),
        });
        paragraphs.push(PreparedParagraph {
            paragraph_index: 0,
            byte_range: 0..0,
            style: flattened
                .document
                .paragraphs
                .first()
                .map(|paragraph| paragraph.style.clone())
                .unwrap_or_default(),
            rect: lines[0].rect,
            line_range: 0..1,
        });
    }

    let natural_height = block_height.max(max_ascent + max_descent);
    let final_box_size = Size::new(
        box_width.unwrap_or(measured_width),
        box_height.unwrap_or(natural_height),
    );
    let block_top = ((final_box_size.height - block_height).max(0.0)) * 0.5;

    // Prepared lines already give exact counts. Spare capacity here stays
    // resident with every cached label and can evict other live layouts.
    let mut shaped_glyphs = Vec::with_capacity(lines.iter().map(|l| l.glyphs.len()).sum());
    let mut layout_lines = Vec::with_capacity(lines.len());
    let mut layout_runs = Vec::with_capacity(lines.iter().map(|l| l.runs.len()).sum());
    let mut layout_clusters = Vec::with_capacity(lines.iter().map(|l| l.clusters.len()).sum());
    let mut measured_bounds: Option<Rect> = None;

    for prepared_line in lines {
        let line_index = layout_lines.len();
        let glyph_start = shaped_glyphs.len();
        let run_start = layout_runs.len();
        let cluster_start = layout_clusters.len();

        for glyph in prepared_line.glyphs {
            let translated_bounds = glyph
                .bounds
                .map(|bounds| bounds.translate(Vector::new(0.0, block_top)));
            if let Some(bounds) = translated_bounds {
                measured_bounds = Some(match measured_bounds {
                    Some(current) => current.union(bounds),
                    None => bounds,
                });
            }

            shaped_glyphs.push(ShapedGlyph {
                glyph_id: glyph.glyph_id,
                cluster: glyph.cluster_start,
                span_id: resolved_spans[glyph.span_metadata].id.clone(),
                run_index: 0,
                line_index,
                face_index: glyph.face_index,
                origin_x: glyph.origin_x,
                origin_y: glyph.origin_y + block_top,
                advance: glyph.advance,
                scale: glyph.scale,
                bounds: translated_bounds,
            });
        }

        for run in prepared_line.runs {
            let run_index = layout_runs.len();
            for glyph in &mut shaped_glyphs
                [(glyph_start + run.glyph_range.start)..(glyph_start + run.glyph_range.end)]
            {
                glyph.run_index = run_index;
            }

            layout_runs.push(TextLayoutRun {
                paragraph_index: prepared_line.paragraph_index,
                line_index,
                span_id: resolved_spans[run.span_metadata].id.clone(),
                byte_range: run.byte_range,
                glyph_range: (glyph_start + run.glyph_range.start)
                    ..(glyph_start + run.glyph_range.end),
                cluster_range: cluster_start..cluster_start,
                rect: run.rect.translate(Vector::new(0.0, block_top)),
                baseline: prepared_line.baseline + block_top,
                face_index: run.face_index,
                direction: run.direction,
            });
        }

        for cluster in &prepared_line.clusters {
            let byte_range = cluster.range.clone();
            let glyph_range =
                (glyph_start + cluster.glyph_range.start)..(glyph_start + cluster.glyph_range.end);
            let run_range =
                overlapping_run_range(&layout_runs[run_start..], line_index, &byte_range)
                    .map(|range| (run_start + range.start)..(run_start + range.end))
                    .unwrap_or(run_start..run_start);
            layout_clusters.push(TextCluster {
                paragraph_index: prepared_line.paragraph_index,
                line_index,
                byte_range: byte_range.clone(),
                glyph_range,
                run_range,
                rect: Rect::new(
                    cluster.x_start.min(cluster.x_end),
                    prepared_line.rect.y() + block_top,
                    (cluster.x_end - cluster.x_start).abs(),
                    prepared_line.rect.height(),
                ),
            });
        }

        for run in &mut layout_runs[run_start..] {
            let cluster_range = overlapping_cluster_range(
                &layout_clusters[cluster_start..],
                run.line_index,
                &run.byte_range,
            )
            .map(|range| (cluster_start + range.start)..(cluster_start + range.end))
            .unwrap_or(cluster_start..cluster_start);
            run.cluster_range = cluster_range;
        }

        layout_lines.push(TextLine {
            paragraph_index: prepared_line.paragraph_index,
            byte_range: prepared_line.byte_range,
            run_range: run_start..layout_runs.len(),
            cluster_range: cluster_start..layout_clusters.len(),
            glyph_range: glyph_start..shaped_glyphs.len(),
            rect: prepared_line.rect.translate(Vector::new(0.0, block_top)),
            baseline: prepared_line.baseline + block_top,
            ascent: prepared_line.ascent,
            descent: prepared_line.descent,
            width: prepared_line.width,
            direction: prepared_line.direction,
            clusters: prepared_line.clusters,
        });
    }

    let paragraph_layouts = paragraphs
        .into_iter()
        .map(|paragraph| {
            let (run_range, cluster_range, glyph_range) =
                collapse_line_component_ranges(&layout_lines[paragraph.line_range.clone()]);
            TextParagraphLayout {
                paragraph_index: paragraph.paragraph_index,
                byte_range: paragraph.byte_range,
                line_range: paragraph.line_range,
                run_range,
                cluster_range,
                glyph_range,
                rect: paragraph.rect.translate(Vector::new(0.0, block_top)),
                style: paragraph.style,
            }
        })
        .collect::<Vec<_>>();

    let bounds = measured_bounds
        .unwrap_or_else(|| Rect::new(0.0, block_top, measured_width, natural_height));
    let measurement = TextMeasurement {
        width: measured_width,
        height: natural_height,
        bounds,
        ascent: max_ascent,
        descent: max_descent,
        cap_height: max_cap_height,
    };
    let version = compute_layout_version(LayoutVersionInputs {
        box_size: final_box_size,
        faces: &faces,
        measurement,
        paragraphs: &paragraph_layouts,
        lines: &layout_lines,
        runs: &layout_runs,
        clusters: &layout_clusters,
        glyphs: &shaped_glyphs,
    });

    Ok(TextLayout::from_data(
        Arc::new(TextLayoutData {
            metadata: TextLayoutMetadata {
                id: layout_id,
                version,
            },
            text: flattened.text,
            box_size: final_box_size,
            faces,
            measurement,
            paragraphs: paragraph_layouts,
            lines: layout_lines,
            runs: layout_runs,
            clusters: layout_clusters,
            glyphs: shaped_glyphs,
        }),
        flattened.document,
    ))
}

/// The width a paragraph's lines wrap within once its indent is kept clear.
fn wrap_width(box_width: Option<f32>, indent: f32) -> Option<f32> {
    box_width.map(|width| (width - indent).max(0.0))
}

fn translate_prepared_paragraph(prepared: &mut PreparedParagraphResult, delta: Vector) {
    if delta.x == 0.0 && delta.y == 0.0 {
        return;
    }

    prepared.paragraph_rect = prepared.paragraph_rect.translate(delta);
    for line in &mut prepared.lines {
        line.rect = line.rect.translate(delta);
        line.baseline += delta.y;
        for cluster in &mut line.clusters {
            cluster.x_start += delta.x;
            cluster.x_end += delta.x;
        }
        for glyph in &mut line.glyphs {
            glyph.origin_x += delta.x;
            glyph.origin_y += delta.y;
            glyph.bounds = glyph.bounds.map(|bounds| bounds.translate(delta));
        }
        for run in &mut line.runs {
            run.rect = run.rect.translate(delta);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_paragraph(
    paragraph: &FlattenedParagraph,
    resolved_spans: &[ResolvedSpanInput],
    box_width: Option<f32>,
    font_context: &mut FontContext,
    faces: &mut Vec<ResolvedTextFace>,
    face_slots: &mut HashMap<cosmic_text::fontdb::ID, usize>,
    max_cap_height: &mut Option<f32>,
) -> Result<PreparedParagraphResult> {
    with_prepared_paragraph(
        paragraph,
        resolved_spans,
        font_context,
        |prepared, font_context| {
            layout_prepared_paragraph(prepared, &paragraph.style, box_width);
            let metrics = prepared.metrics;
            let prefix_len = direction_prefix(paragraph.style.direction).len();
            let paragraph_len = paragraph
                .byte_range
                .end
                .saturating_sub(paragraph.byte_range.start);
            let paragraph_rtl = prepared.shape.rtl;
            let layout_lines = &prepared.lines;

            let mut prepared_lines = Vec::with_capacity(layout_lines.len());
            let mut line_top = 0.0_f32;
            let mut paragraph_rect: Option<Rect> = None;

            for layout_line in layout_lines {
                let line_height = layout_line.line_height_opt.unwrap_or(metrics.line_height);
                let baseline = line_top
                    + TextLine::baseline_offset(
                        layout_line.max_ascent,
                        layout_line.max_descent,
                        line_height,
                    );

                let visible_glyphs = layout_line
                    .glyphs
                    .iter()
                    .filter_map(|glyph| {
                        if glyph.metadata == DIRECTION_SENTINEL_METADATA {
                            return None;
                        }
                        let adjusted =
                            adjust_working_range(glyph.start, glyph.end, prefix_len, paragraph_len);
                        if adjusted.start >= adjusted.end {
                            return None;
                        }
                        Some((glyph, adjusted))
                    })
                    .collect::<Vec<_>>();

                let line_byte_range =
                    visible_line_byte_range(&visible_glyphs, paragraph.byte_range.start);
                let line_direction = if paragraph_rtl {
                    TextFlowDirection::RightToLeft
                } else {
                    TextFlowDirection::LeftToRight
                };
                let line_left = visible_glyphs
                    .iter()
                    .map(|(glyph, _)| glyph.x)
                    .reduce(f32::min)
                    .unwrap_or_else(|| {
                        line_origin_x(
                            paragraph.style.align,
                            line_direction,
                            box_width.unwrap_or(layout_line.w),
                            layout_line.w,
                        )
                    });
                let line_rect = Rect::new(line_left, line_top, layout_line.w.max(0.0), line_height);
                paragraph_rect = Some(match paragraph_rect {
                    Some(rect) => rect.union(line_rect),
                    None => line_rect,
                });

                let clusters = build_cluster_geometries(
                    &visible_glyphs,
                    paragraph.byte_range.start,
                    line_byte_range.clone(),
                );
                let prepared_glyphs = build_prepared_glyphs(
                    &visible_glyphs,
                    GlyphPreparationContext {
                        paragraph_start: paragraph.byte_range.start,
                        baseline,
                        font_context,
                        span_start: paragraph.span_range.start,
                        faces,
                        face_slots,
                        max_cap_height,
                    },
                )?;
                let runs = build_run_segments(
                    &visible_glyphs,
                    &prepared_glyphs,
                    paragraph.byte_range.start,
                    line_top,
                    line_height,
                );

                prepared_lines.push(PreparedLine {
                    paragraph_index: paragraph.index,
                    byte_range: line_byte_range,
                    rect: line_rect,
                    baseline,
                    ascent: layout_line.max_ascent,
                    descent: layout_line.max_descent,
                    width: layout_line.w,
                    direction: line_direction,
                    clusters,
                    glyphs: prepared_glyphs,
                    runs,
                });

                line_top += line_height;
            }

            Ok(PreparedParagraphResult {
                paragraph_rect: paragraph_rect
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, 0.0, metrics.line_height)),
                lines: prepared_lines,
            })
        },
    )
}

fn build_prepared_glyphs(
    visible_glyphs: &[(&LayoutGlyph, Range<usize>)],
    context: GlyphPreparationContext<'_>,
) -> Result<Vec<PreparedGlyph>> {
    let GlyphPreparationContext {
        paragraph_start,
        baseline,
        font_context,
        span_start,
        faces,
        face_slots,
        max_cap_height,
    } = context;
    let mut prepared = Vec::with_capacity(visible_glyphs.len());

    for (glyph, adjusted_range) in visible_glyphs {
        let face_index = font_context.resolve_face_index(face_slots, faces, glyph.font_id)?;
        let metrics =
            font_context.glyph_metrics(glyph.font_id, glyph.glyph_id, &faces[face_index])?;
        let scale = glyph.font_size / metrics.units_per_em;
        let origin_x = glyph.x + (glyph.font_size * glyph.x_offset);
        let origin_y = baseline - (glyph.font_size * glyph.y_offset);
        let bounds = metrics.bounds.map(|bbox| {
            let min_x = origin_x + f32::from(bbox.x_min) * scale;
            let max_x = origin_x + f32::from(bbox.x_max) * scale;
            let min_y = origin_y - f32::from(bbox.y_max) * scale;
            let max_y = origin_y - f32::from(bbox.y_min) * scale;
            Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
        });
        if let Some(cap_height) = metrics.cap_height.map(|value| value * scale) {
            *max_cap_height =
                Some(max_cap_height.map_or(cap_height, |current| current.max(cap_height)));
        }

        prepared.push(PreparedGlyph {
            glyph_id: glyph.glyph_id,
            cluster_start: paragraph_start + adjusted_range.start,
            span_metadata: span_start + glyph.metadata,
            origin_x,
            origin_y,
            advance: Vector::new(glyph.w, 0.0),
            scale,
            bounds,
            face_index,
            direction: if glyph.level.is_rtl() {
                TextFlowDirection::RightToLeft
            } else {
                TextFlowDirection::LeftToRight
            },
        });
    }

    Ok(prepared)
}

fn build_run_segments(
    visible_glyphs: &[(&LayoutGlyph, Range<usize>)],
    prepared_glyphs: &[PreparedGlyph],
    paragraph_start: usize,
    line_top: f32,
    line_height: f32,
) -> Vec<PreparedRunSegment> {
    if visible_glyphs.is_empty() {
        return Vec::new();
    }

    let mut runs = Vec::new();
    let mut run_start = 0_usize;

    while run_start < visible_glyphs.len() {
        let first = visible_glyphs[run_start].0;
        let first_prepared = &prepared_glyphs[run_start];
        let mut run_end = run_start + 1;
        while run_end < visible_glyphs.len() {
            let next = visible_glyphs[run_end].0;
            let next_prepared = &prepared_glyphs[run_end];
            if next.metadata != first.metadata
                || next.font_id != first.font_id
                || next_prepared.direction != first_prepared.direction
            {
                break;
            }
            run_end += 1;
        }

        let local_range = visible_glyphs[run_start..run_end]
            .iter()
            .map(|(_, range)| range.clone())
            .fold(None, |current: Option<Range<usize>>, range| {
                Some(match current {
                    Some(existing) => existing.start.min(range.start)..existing.end.max(range.end),
                    None => range,
                })
            })
            .unwrap_or(0..0);
        let rect = visible_glyphs[run_start..run_end]
            .iter()
            .map(|(glyph, _)| Rect::new(glyph.x, line_top, glyph.w, line_height))
            .reduce(|bounds, rect| bounds.union(rect))
            .unwrap_or_else(|| Rect::new(0.0, line_top, 0.0, line_height));

        runs.push(PreparedRunSegment {
            span_metadata: first_prepared.span_metadata,
            byte_range: (paragraph_start + local_range.start)..(paragraph_start + local_range.end),
            face_index: first_prepared.face_index,
            direction: first_prepared.direction,
            glyph_range: run_start..run_end,
            rect,
        });

        run_start = run_end;
    }

    runs
}

fn build_cluster_geometries(
    visible_glyphs: &[(&LayoutGlyph, Range<usize>)],
    paragraph_start: usize,
    line_byte_range: Range<usize>,
) -> Vec<TextClusterGeometry> {
    if visible_glyphs.is_empty() {
        if line_byte_range.is_empty() {
            return Vec::new();
        }
        return vec![TextClusterGeometry {
            range: line_byte_range,
            x_start: 0.0,
            x_end: 0.0,
            glyph_range: 0..0,
        }];
    }

    let mut clusters = BTreeMap::<usize, (Range<usize>, f32, f32, bool, Range<usize>)>::new();
    for (glyph_index, (glyph, adjusted_range)) in visible_glyphs.iter().enumerate() {
        let range =
            (paragraph_start + adjusted_range.start)..(paragraph_start + adjusted_range.end);
        let key = range.start;
        let left = glyph.x;
        let right = glyph.x + glyph.w;
        let rtl = glyph.level.is_rtl();
        match clusters.get_mut(&key) {
            Some((stored_range, cluster_left, cluster_right, _, glyph_range)) => {
                stored_range.end = stored_range.end.max(range.end);
                *cluster_left = cluster_left.min(left);
                *cluster_right = cluster_right.max(right);
                glyph_range.end = glyph_index + 1;
            }
            None => {
                clusters.insert(
                    key,
                    (range, left, right, rtl, glyph_index..(glyph_index + 1)),
                );
            }
        }
    }

    let mut geometries = Vec::with_capacity(clusters.len() + 2);
    let mut previous_end = line_byte_range.start;
    let mut previous_x = clusters
        .values()
        .next()
        .map(|(_, left, right, rtl, _)| if *rtl { *right } else { *left })
        .unwrap_or(0.0);
    let mut previous_glyph_end = 0_usize;

    for (_, (range, left, right, rtl, glyph_range)) in clusters {
        if range.start > previous_end {
            geometries.push(TextClusterGeometry {
                range: previous_end..range.start,
                x_start: previous_x,
                x_end: previous_x,
                glyph_range: previous_glyph_end..previous_glyph_end,
            });
        }
        let (x_start, x_end) = if rtl { (right, left) } else { (left, right) };
        geometries.push(TextClusterGeometry {
            range: range.clone(),
            x_start,
            x_end,
            glyph_range: glyph_range.clone(),
        });
        previous_end = range.end;
        previous_x = x_end;
        previous_glyph_end = glyph_range.end;
    }

    if previous_end < line_byte_range.end {
        geometries.push(TextClusterGeometry {
            range: previous_end..line_byte_range.end,
            x_start: previous_x,
            x_end: previous_x,
            glyph_range: previous_glyph_end..previous_glyph_end,
        });
    }

    geometries
}

fn collapse_line_component_ranges(
    lines: &[TextLine],
) -> (Range<usize>, Range<usize>, Range<usize>) {
    let run_range = collapse_range(lines.iter().map(|line| line.run_range.clone())).unwrap_or(0..0);
    let cluster_range =
        collapse_range(lines.iter().map(|line| line.cluster_range.clone())).unwrap_or(0..0);
    let glyph_range =
        collapse_range(lines.iter().map(|line| line.glyph_range.clone())).unwrap_or(0..0);
    (run_range, cluster_range, glyph_range)
}

fn collapse_range(ranges: impl Iterator<Item = Range<usize>>) -> Option<Range<usize>> {
    ranges.fold(None, |current: Option<Range<usize>>, range| {
        Some(match current {
            Some(existing) => existing.start.min(range.start)..existing.end.max(range.end),
            None => range,
        })
    })
}

fn compute_layout_version(inputs: LayoutVersionInputs<'_>) -> TextLayoutVersion {
    let mut state = DefaultHasher::new();
    hash_size(&mut state, inputs.box_size);
    hash_measurement(&mut state, inputs.measurement);
    hash_faces(&mut state, inputs.faces);
    hash_paragraphs(&mut state, inputs.paragraphs);
    hash_lines(&mut state, inputs.lines);
    hash_runs(&mut state, inputs.runs);
    hash_clusters(&mut state, inputs.clusters);
    hash_glyphs(&mut state, inputs.glyphs);
    TextLayoutVersion::new(state.finish())
}

fn hash_faces(state: &mut DefaultHasher, faces: &[ResolvedTextFace]) {
    faces.len().hash(state);
    for face in faces {
        face.data_ptr().hash(state);
        face.data_len().hash(state);
        face.face_index().hash(state);
    }
}

fn hash_paragraphs(state: &mut DefaultHasher, paragraphs: &[TextParagraphLayout]) {
    paragraphs.len().hash(state);
    for paragraph in paragraphs {
        paragraph.paragraph_index.hash(state);
        paragraph.byte_range.hash(state);
        paragraph.line_range.hash(state);
        paragraph.run_range.hash(state);
        paragraph.cluster_range.hash(state);
        paragraph.glyph_range.hash(state);
        paragraph.style.hash(state);
        hash_rect(state, paragraph.rect);
    }
}

fn hash_lines(state: &mut DefaultHasher, lines: &[TextLine]) {
    lines.len().hash(state);
    for line in lines {
        line.paragraph_index.hash(state);
        line.byte_range.hash(state);
        line.run_range.hash(state);
        line.cluster_range.hash(state);
        line.glyph_range.hash(state);
        hash_rect(state, line.rect);
        hash_f32(state, line.baseline);
        hash_f32(state, line.ascent);
        hash_f32(state, line.descent);
        hash_f32(state, line.width);
        line.direction.hash(state);
        line.clusters.len().hash(state);
        for cluster in &line.clusters {
            cluster.range.hash(state);
            cluster.glyph_range.hash(state);
            hash_f32(state, cluster.x_start);
            hash_f32(state, cluster.x_end);
        }
    }
}

fn hash_runs(state: &mut DefaultHasher, runs: &[TextLayoutRun]) {
    runs.len().hash(state);
    for run in runs {
        run.paragraph_index.hash(state);
        run.line_index.hash(state);
        run.span_id.hash(state);
        run.byte_range.hash(state);
        run.glyph_range.hash(state);
        run.cluster_range.hash(state);
        hash_rect(state, run.rect);
        hash_f32(state, run.baseline);
        run.face_index.hash(state);
        run.direction.hash(state);
    }
}

fn hash_clusters(state: &mut DefaultHasher, clusters: &[TextCluster]) {
    clusters.len().hash(state);
    for cluster in clusters {
        cluster.paragraph_index.hash(state);
        cluster.line_index.hash(state);
        cluster.byte_range.hash(state);
        cluster.glyph_range.hash(state);
        cluster.run_range.hash(state);
        hash_rect(state, cluster.rect);
    }
}

fn hash_glyphs(state: &mut DefaultHasher, glyphs: &[ShapedGlyph]) {
    glyphs.len().hash(state);
    for glyph in glyphs {
        glyph.glyph_id.hash(state);
        glyph.cluster.hash(state);
        glyph.span_id.hash(state);
        glyph.run_index.hash(state);
        glyph.line_index.hash(state);
        glyph.face_index.hash(state);
        hash_f32(state, glyph.origin_x);
        hash_f32(state, glyph.origin_y);
        hash_vector(state, glyph.advance);
        hash_f32(state, glyph.scale);
        match glyph.bounds {
            Some(bounds) => {
                true.hash(state);
                hash_rect(state, bounds);
            }
            None => false.hash(state),
        }
    }
}

fn hash_measurement(state: &mut DefaultHasher, measurement: TextMeasurement) {
    hash_f32(state, measurement.width);
    hash_f32(state, measurement.height);
    hash_rect(state, measurement.bounds);
    hash_f32(state, measurement.ascent);
    hash_f32(state, measurement.descent);
    match measurement.cap_height {
        Some(cap_height) => {
            true.hash(state);
            hash_f32(state, cap_height);
        }
        None => false.hash(state),
    }
}

fn hash_rect(state: &mut DefaultHasher, rect: Rect) {
    hash_f32(state, rect.x());
    hash_f32(state, rect.y());
    hash_f32(state, rect.width());
    hash_f32(state, rect.height());
}

fn hash_size(state: &mut DefaultHasher, size: Size) {
    hash_f32(state, size.width);
    hash_f32(state, size.height);
}

fn hash_vector(state: &mut DefaultHasher, vector: Vector) {
    hash_f32(state, vector.x);
    hash_f32(state, vector.y);
}

fn hash_f32(state: &mut DefaultHasher, value: f32) {
    value.to_bits().hash(state);
}

fn overlapping_run_range(
    runs: &[TextLayoutRun],
    line_index: usize,
    cluster_byte_range: &Range<usize>,
) -> Option<Range<usize>> {
    contiguous_overlap_range(runs.iter().enumerate().filter_map(|(index, run)| {
        if run.line_index == line_index && byte_ranges_overlap(cluster_byte_range, &run.byte_range)
        {
            Some(index)
        } else {
            None
        }
    }))
}

fn overlapping_cluster_range(
    clusters: &[TextCluster],
    line_index: usize,
    run_byte_range: &Range<usize>,
) -> Option<Range<usize>> {
    contiguous_overlap_range(clusters.iter().enumerate().filter_map(|(index, cluster)| {
        if cluster.line_index == line_index
            && byte_ranges_overlap(&cluster.byte_range, run_byte_range)
        {
            Some(index)
        } else {
            None
        }
    }))
}

fn contiguous_overlap_range(indices: impl Iterator<Item = usize>) -> Option<Range<usize>> {
    let mut indices = indices.peekable();
    let start = *indices.peek()?;
    let end = indices.last().map(|index| index + 1).unwrap_or(start + 1);
    Some(start..end)
}

fn byte_ranges_overlap(left: &Range<usize>, right: &Range<usize>) -> bool {
    if left.is_empty() {
        return right.start <= left.start && left.start <= right.end;
    }
    if right.is_empty() {
        return left.start <= right.start && right.start <= left.end;
    }
    left.start < right.end && right.start < left.end
}

fn visible_line_byte_range(
    visible_glyphs: &[(&LayoutGlyph, Range<usize>)],
    paragraph_start: usize,
) -> Range<usize> {
    visible_glyphs
        .iter()
        .map(|(_, range)| (paragraph_start + range.start)..(paragraph_start + range.end))
        .fold(None, |current: Option<Range<usize>>, range| {
            Some(match current {
                Some(existing) => existing.start.min(range.start)..existing.end.max(range.end),
                None => range,
            })
        })
        .unwrap_or(paragraph_start..paragraph_start)
}

fn adjust_working_range(
    start: usize,
    end: usize,
    prefix_len: usize,
    paragraph_len: usize,
) -> Range<usize> {
    let adjusted_start = start.saturating_sub(prefix_len).min(paragraph_len);
    let adjusted_end = end.saturating_sub(prefix_len).min(paragraph_len);
    adjusted_start..adjusted_end
}

fn direction_prefix(direction: TextDirection) -> &'static str {
    match direction {
        TextDirection::LeftToRight => "\u{202A}",
        TextDirection::RightToLeft => "\u{202B}",
        TextDirection::Auto => "",
    }
}

fn map_wrap(wrap: TextWrap) -> Wrap {
    match wrap {
        TextWrap::NoWrap => Wrap::None,
        TextWrap::Word => Wrap::WordOrGlyph,
        TextWrap::Character => Wrap::Glyph,
    }
}

/// Cosmic's `Start` and `End` follow the direction it detects from the
/// text, so a paragraph given a direction is aligned by its edges instead.
fn map_align(align: crate::model::TextAlign, direction: TextDirection) -> Option<Align> {
    match align {
        crate::model::TextAlign::Start => match direction {
            TextDirection::LeftToRight => Some(Align::Left),
            TextDirection::RightToLeft => Some(Align::Right),
            TextDirection::Auto => None,
        },
        crate::model::TextAlign::End => match direction {
            TextDirection::LeftToRight => Some(Align::Right),
            TextDirection::RightToLeft => Some(Align::Left),
            TextDirection::Auto => Some(Align::End),
        },
        crate::model::TextAlign::Left => Some(Align::Left),
        crate::model::TextAlign::Right => Some(Align::Right),
        crate::model::TextAlign::Center => Some(Align::Center),
        crate::model::TextAlign::Justified => Some(Align::Justified),
    }
}

fn line_origin_x(
    align: crate::model::TextAlign,
    direction: TextFlowDirection,
    box_width: f32,
    line_width: f32,
) -> f32 {
    match align {
        crate::model::TextAlign::Center => (box_width - line_width) * 0.5,
        crate::model::TextAlign::End => match direction {
            TextFlowDirection::RightToLeft => 0.0,
            _ => box_width - line_width,
        },
        crate::model::TextAlign::Left => 0.0,
        crate::model::TextAlign::Right => box_width - line_width,
        crate::model::TextAlign::Start | crate::model::TextAlign::Justified => match direction {
            TextFlowDirection::RightToLeft => box_width - line_width,
            _ => 0.0,
        },
    }
}

fn default_attrs_for_style<'a>(
    style: &TextStyle,
    family_name: Option<&'a str>,
    metadata: usize,
) -> cosmic_text::Attrs<'a> {
    let mut attrs = cosmic_text::Attrs::new()
        .metrics(crate::font::cosmic_metrics(
            style.font_size,
            style.line_height,
        ))
        .metadata(metadata)
        .weight(crate::font::to_cosmic_weight(style.weight))
        .style(crate::font::to_cosmic_style(style.style))
        .stretch(crate::font::to_cosmic_stretch(style.stretch));
    if !style.features.is_empty() {
        attrs = attrs.font_features(crate::font::to_cosmic_features(&style.features));
    }
    match family_name {
        Some(name) => attrs.family(cosmic_text::Family::Name(name)),
        None => attrs,
    }
}
