//! Reuse the horizontal placement and atlas data of a vertically moving label.
//! A reflow can move every later line by a different fraction of a pixel,
//! invalidating entire packets even when the individual layouts are unchanged.
use std::num::NonZeroUsize;

use crate::draw::SceneRasterState;
use crate::gpu::TextAtlasInstance;
use crate::primitives::to_ndc;
use crate::text::{
    CachedGlyphAtlas, GLYPH_SUBPIXEL_VARIANTS_Y, TEXT_ATLAS_PAGE_SLOTS, TextAtlases,
};
use crate::text_engine::{
    ResolvedTextRenderPolicy, glyph_intersects_clip, physical_pixel_phase, text_cull_padding,
};
use crate::text_policy::TextRenderMode;
use sui_core::{Color, Point, Size, Vector};
use sui_text::{TextLayout, TextLayoutId, WeakTextLayout};

// Bound the instance storage independently of document size. Long documents
// and line windows use the ordinary streaming path.
// A few glyphs cost less to rebuild than to cache. At the upper limits
// the cache holds at most 32,768 instances and no layout payloads.
const MIN_GLYPHS: usize = 16;
const MAX_LABELS: usize = 256;
const MAX_GLYPHS: usize = 128;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Placement {
    x: f32,
    viewport: Size,
    scale: f32,
    policy: ResolvedTextRenderPolicy,
    background: Option<Color>,
    override_color: Option<[u32; 5]>,
    culled: u128,
}

impl Placement {
    pub(super) fn for_label(
        layout: &TextLayout,
        state: &SceneRasterState,
        origin: Point,
        viewport: Size,
        scale: f32,
        policy: ResolvedTextRenderPolicy,
        color: Option<Color>,
    ) -> Option<Self> {
        if !(MIN_GLYPHS..=MAX_GLYPHS).contains(&layout.glyphs().len())
            || GLYPH_SUBPIXEL_VARIANTS_Y != 1
            || !state.current_transform.is_identity()
            || !state.text_raster_transform.is_identity()
            || state.pixel_snap_offset != Vector::ZERO
            || policy.render_mode != TextRenderMode::Grayscale
            || scale <= 0.0
            || !scale.is_finite()
            || !origin.x.is_finite()
            || !origin.y.is_finite()
        {
            return None;
        }
        // The clip is applied to the draw. Its only effect on the instances
        // is the subset culled before rasterization. Record that subset so
        // crossing an edge cannot reuse a partially visible label.
        const { assert!(MAX_GLYPHS <= u128::BITS as usize) };
        let mut culled = 0;
        if let Some(clip) = state.current_clip_bounds() {
            let padding = text_cull_padding(scale);
            for (index, glyph) in layout.glyphs().iter().enumerate() {
                let bounds = glyph
                    .bounds
                    .unwrap_or(layout.lines()[glyph.line_index].rect);
                if !glyph_intersects_clip(bounds, origin, padding, state.current_transform, clip) {
                    culled |= 1u128 << index;
                }
            }
        }
        // A fixed backdrop may intersect only part of a scrolling packet.
        // Grayscale text samples it per glyph. Only reuse a run if every
        // glyph with ink bounds sees the same background at this position.
        let background = match state.text_background.uniform_color() {
            Some(color) => color,
            None => {
                let mut colors =
                    layout
                        .glyphs()
                        .iter()
                        .filter_map(|glyph| glyph.bounds)
                        .map(|bounds| {
                            state
                                .text_background
                                .color_under(bounds.translate(origin.to_vector()))
                        });
                let first = colors.next()?;
                if !colors.all(|color| color == first) {
                    return None;
                }
                first
            }
        };
        Some(Self {
            x: origin.x,
            viewport,
            scale,
            policy,
            background,
            culled,
            override_color: color.map(|c| {
                [
                    c.space as u32,
                    c.red.to_bits(),
                    c.green.to_bits(),
                    c.blue.to_bits(),
                    c.alpha.to_bits(),
                ]
            }),
        })
    }
}

struct Glyph {
    instance: TextAtlasInstance,
    origin_y: f32,
    offset_y: f32,
    height: f32,
}

pub(super) struct LabelInstances {
    layout: WeakTextLayout,
    placement: Placement,
    pages: [Option<u64>; TEXT_ATLAS_PAGE_SLOTS],
    glyphs: Vec<Glyph>,
}

impl LabelInstances {
    pub(super) fn new(layout: &TextLayout, placement: Placement) -> Self {
        Self {
            layout: layout.downgrade(),
            placement,
            pages: [None; TEXT_ATLAS_PAGE_SLOTS],
            glyphs: Vec::with_capacity(layout.glyphs().len()),
        }
    }

    pub(super) fn record(
        &mut self,
        instance: TextAtlasInstance,
        origin_y: f32,
        scale: f32,
        atlas: &CachedGlyphAtlas,
        pages: &TextAtlases,
    ) {
        let slot = instance.atlas_page_slot();
        self.pages[slot] = pages.slot_generation(slot);
        let residual = scale / atlas.scale.max(f32::EPSILON);
        self.glyphs.push(Glyph {
            instance,
            origin_y,
            offset_y: atlas.offset.y * residual,
            height: atlas.size.height * residual,
        });
    }

    pub(super) fn append(&self, out: &mut Vec<TextAtlasInstance>, y: f32) -> usize {
        let Placement {
            viewport, scale, ..
        } = self.placement;
        out.extend(self.glyphs.iter().map(|glyph| {
            // Preserve the order of operations in GlyphPlacement::quad,
            // including the rounding of the far edge before snapping.
            let origin = glyph.origin_y + y;
            let snapped =
                physical_pixel_phase(origin * scale, GLYPH_SUBPIXEL_VARIANTS_Y).integer / scale;
            let top = origin + glyph.offset_y;
            let height = (top + glyph.height) - top;
            let top = snapped + (top - origin);
            let mut instance = glyph.instance;
            let ndc = to_ndc(0.0, top, viewport)[1];
            instance.top_left[1] = ndc;
            instance.y_axis[1] = to_ndc(0.0, top + height, viewport)[1] - ndc;
            instance
        }));
        self.glyphs.len()
    }
}

pub(super) struct LabelCache(
    lru::LruCache<TextLayoutId, LabelInstances, rustc_hash::FxBuildHasher>,
);

impl Default for LabelCache {
    fn default() -> Self {
        Self(lru::LruCache::with_hasher(
            NonZeroUsize::new(MAX_LABELS).unwrap(),
            rustc_hash::FxBuildHasher,
        ))
    }
}

impl LabelCache {
    pub(super) fn get(
        &mut self,
        layout: &TextLayout,
        placement: Placement,
        atlas: &mut TextAtlases,
        frame: u64,
    ) -> Option<&LabelInstances> {
        if let Some(cached) = self.0.get(&layout.id())
            && cached.placement == placement
            && cached.layout.matches(layout)
            && cached.pages.iter().enumerate().all(|(slot, generation)| {
                generation.is_none() || atlas.slot_generation(slot) == *generation
            })
        {
            for (slot, generation) in cached.pages.iter().enumerate() {
                if generation.is_some() {
                    atlas.touch_slot(slot, frame);
                }
            }
            return Some(cached);
        }
        None
    }

    pub(super) fn insert(&mut self, layout: &TextLayout, instances: LabelInstances) {
        if !instances.glyphs.is_empty() {
            self.0.put(layout.id(), instances);
        }
    }
}
