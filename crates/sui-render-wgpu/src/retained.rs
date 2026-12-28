use crate::diagnostics::PacketRebuildReason;
use crate::diagnostics::RetainedPacketRebuildStats;
use crate::draw::DrawOpArena;
use crate::geometry::hash_path;
#[cfg(test)]
use crate::geometry::hash_point;
use crate::geometry::hash_rect;
#[cfg(test)]
use crate::geometry::hash_transform;
use crate::geometry::transform_scene_path;
use crate::path_cache::PathMeshCache;
#[cfg(test)]
use crate::resources::DEFAULT_FEATHER_WIDTH;
use crate::scene::DirectPacketBuildDiagnostics;
use crate::scene::build_direct_packet_with_diagnostics;
use crate::text_engine::ResolvedTextRenderPolicy;
use crate::text_engine::TextEngine;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::{Arc, Weak};
#[cfg(test)]
use sui_core::Color;
#[cfg(test)]
use sui_core::ColorSpace;
use sui_core::Path as ScenePath;
use sui_core::Point;
use sui_core::Rect;
use sui_core::Result;
use sui_core::Size;
use sui_core::Transform;
use sui_core::Vector;
#[cfg(test)]
use sui_scene::Brush;
use sui_scene::LayerProperties;
use sui_scene::Scene;
use sui_scene::SceneCommand;
use sui_scene::SceneFrame;
use sui_scene::SceneLayer;
use sui_scene::SceneLayerId;
use sui_scene::SceneLayerUpdateKind;
use sui_scene::{TextCompositing, TextRenderSettings};
#[cfg(test)]
use sui_text::TextStyle;
use web_time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CompositionContainerId {
    Root,
    Layer(SceneLayerId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RetainedPacketId {
    pub(crate) container: CompositionContainerId,
    pub(crate) segment_index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TransformNodeId(pub(crate) u64);

impl TransformNodeId {
    const ROOT: Self = Self(0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ClipNodeId(pub(crate) u64);

impl ClipNodeId {
    const ROOT: Self = Self(0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct EffectNodeId(pub(crate) u64);

impl EffectNodeId {
    const ROOT: Self = Self(0);
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const MAX_ANALYTIC_PATH_CONTOURS: usize = 32;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const MAX_ANALYTIC_PATH_POINTS: usize = 512;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct RetainedCompositorFrameStats {
    pub(crate) visible_layers: usize,
    pub(crate) direct_packets: usize,
    pub(crate) state_update_time_ms: f64,
    pub(crate) composition_time_ms: f64,
    pub(crate) scene_traversal_time_ms: f64,
    pub(crate) snapshot_commands_replayed: usize,
    pub(crate) snapshot_commands_reused: usize,
    pub(crate) packet_build_count: usize,
    pub(crate) packet_build_time_ms: f64,
    pub(crate) packet_rebuilds: RetainedPacketRebuildStats,
    pub(crate) packet_normalize_time_ms: f64,
    pub(crate) packet_signature_time_ms: f64,
    pub(crate) packet_raster_state_init_time_ms: f64,
    pub(crate) packet_scene_build_time_ms: f64,
    pub(crate) packet_command_count: usize,
    pub(crate) packet_text_command_count: usize,
    pub(crate) packet_path_command_count: usize,
    pub(crate) packet_clip_path_command_count: usize,
    pub(crate) packet_image_command_count: usize,
    pub(crate) packet_rect_command_count: usize,
    pub(crate) packet_text_command_time_ms: f64,
    pub(crate) packet_path_command_time_ms: f64,
    pub(crate) packet_clip_path_command_time_ms: f64,
    pub(crate) packet_image_command_time_ms: f64,
    pub(crate) packet_rect_command_time_ms: f64,
    pub(crate) slowest_packet_build: Option<RetainedPacketBuildHotspot>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RetainedPacketBuildHotspot {
    pub(crate) container_layer_id: Option<u64>,
    pub(crate) owner_widget_id: Option<u64>,
    pub(crate) segment_index: u32,
    pub(crate) total_time_ms: f64,
    pub(crate) scene_build_time_ms: f64,
    pub(crate) command_count: usize,
    pub(crate) text_command_count: usize,
    pub(crate) path_command_count: usize,
    pub(crate) rect_command_count: usize,
    pub(crate) text_command_time_ms: f64,
    pub(crate) path_command_time_ms: f64,
    pub(crate) rect_command_time_ms: f64,
    pub(crate) text_sample: Option<String>,
}

impl RetainedCompositorFrameStats {
    pub(crate) fn record_packet_rebuild(&mut self, reason: PacketRebuildReason) {
        self.packet_rebuilds.record_reason(reason);
    }

    pub(crate) fn record_packet_build_diagnostics(
        &mut self,
        diagnostics: DirectPacketBuildDiagnostics,
        normalize_time_ms: f64,
        signature_time_ms: f64,
    ) {
        self.packet_normalize_time_ms += normalize_time_ms;
        self.packet_signature_time_ms += signature_time_ms;
        self.packet_raster_state_init_time_ms += diagnostics.raster_state_init_time_ms;
        self.packet_scene_build_time_ms += diagnostics.scene_build_time_ms;
        self.packet_command_count += diagnostics.command_count;
        self.packet_text_command_count += diagnostics.text_command_count;
        self.packet_path_command_count += diagnostics.path_command_count;
        self.packet_clip_path_command_count += diagnostics.clip_path_command_count;
        self.packet_image_command_count += diagnostics.image_command_count;
        self.packet_rect_command_count += diagnostics.rect_command_count;
        self.packet_text_command_time_ms += diagnostics.text_command_time_ms;
        self.packet_path_command_time_ms += diagnostics.path_command_time_ms;
        self.packet_clip_path_command_time_ms += diagnostics.clip_path_command_time_ms;
        self.packet_image_command_time_ms += diagnostics.image_command_time_ms;
        self.packet_rect_command_time_ms += diagnostics.rect_command_time_ms;
    }

    pub(crate) fn consider_packet_build_hotspot(&mut self, hotspot: RetainedPacketBuildHotspot) {
        let should_replace = self
            .slowest_packet_build
            .as_ref()
            .map(|current| hotspot.total_time_ms > current.total_time_ms)
            .unwrap_or(true);
        if should_replace {
            self.slowest_packet_build = Some(hotspot);
        }
    }
}

#[derive(Debug)]
pub(crate) struct RetainedFrameSubmission {
    pub(crate) fragments: Vec<RetainedFrameFragment>,
}

#[derive(Debug)]
pub(crate) struct RetainedFrameFragment {
    pub(crate) id: RetainedPacketId,
    pub(crate) draw_ops: Arc<DrawOpArena>,
    /// Logical offset the GPU applies to `draw_ops`, so a layer that only
    /// moved can reuse its composed geometry and vertex buffers.
    pub(crate) translation: Vector,
    /// Window-space clip applied as a scissor at submission. It does not
    /// move with `translation`.
    pub(crate) clip: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
struct CompositionKey {
    transform: Transform,
    clips: Vec<ResolvedClipPrimitive>,
    opacity: f32,
    viewport: Size,
    surface_size: Size,
}

#[derive(Debug, Clone)]
struct ComposedPacket {
    key: CompositionKey,
    draw_ops: Arc<DrawOpArena>,
    /// Whether composition snapped an image to physical pixels, which only a
    /// whole-pixel translation preserves.
    snaps_images: bool,
}

impl ComposedPacket {
    fn compose(source: &Arc<DrawOpArena>, key: CompositionKey) -> Result<Self> {
        let mut current =
            if key.transform.is_identity() && key.clips.is_empty() && key.opacity == 1.0 {
                Arc::clone(source)
            } else {
                let mut current = DrawOpArena::default();
                current.append_transformed_fragment(
                    source,
                    key.transform,
                    key.opacity,
                    &key.clips,
                    key.viewport,
                )?;
                Arc::new(current)
            };
        let snaps_images = current.draw_ops.iter().any(|op| {
            op.image
                .as_ref()
                .is_some_and(|image| image.pixel_snap == sui_scene::ImagePixelSnap::Physical)
        });
        if current.draw_ops.iter().any(|op| op.image.is_some()) {
            Arc::make_mut(&mut current).finalize_image_draws(key.viewport, key.surface_size);
        }
        Ok(Self {
            key,
            draw_ops: current,
            snaps_images,
        })
    }

    /// The translation that turns this composition into one for `key`, when
    /// the two differ only in where the packet is placed.
    fn translation_to(&self, key: &CompositionKey) -> Option<Vector> {
        let base = &self.key;
        if !base.clips.is_empty()
            || !key.clips.is_empty()
            || base.opacity != key.opacity
            || base.viewport != key.viewport
            || base.surface_size != key.surface_size
            || base.transform.xx != key.transform.xx
            || base.transform.yx != key.transform.yx
            || base.transform.xy != key.transform.xy
            || base.transform.yy != key.transform.yy
        {
            return None;
        }
        let delta = Vector::new(
            key.transform.dx - base.transform.dx,
            key.transform.dy - base.transform.dy,
        );
        if self.snaps_images && delta != Vector::ZERO {
            let scale_x = key.surface_size.width / key.viewport.width.max(1.0);
            let scale_y = key.surface_size.height / key.viewport.height.max(1.0);
            let whole = |value: f32| (value - value.round()).abs() <= 1.0e-3;
            if !whole(delta.x * scale_x) || !whole(delta.y * scale_y) {
                return None;
            }
        }
        Some(delta)
    }
}

/// The window-space rectangle all `clips` leave visible: `Some(None)` without
/// clips, `None` when a path clip needs the stencil.
fn rectangular_clip(clips: &[ResolvedClipPrimitive]) -> Option<Option<Rect>> {
    clips
        .iter()
        .try_fold(None::<Rect>, |current, clip| match clip {
            ResolvedClipPrimitive::Rect(rect) => Some(Some(match current {
                Some(current) => current.intersection(*rect).unwrap_or(Rect::ZERO),
                None => *rect,
            })),
            ResolvedClipPrimitive::Path { .. } => None,
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompositionItem {
    Packet(RetainedPacketId),
    Layer(SceneLayerId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompositionPhase {
    Normal,
    Overlay,
    Effect,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct TransformNode {
    pub(crate) id: TransformNodeId,
    pub(crate) parent: Option<TransformNodeId>,
    pub(crate) local: Transform,
    pub(crate) world: Transform,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResolvedClipPrimitive {
    Rect(Rect),
    Path {
        path: ScenePath,
        bounds: Rect,
        signature: u64,
    },
}

#[allow(dead_code)]
impl ResolvedClipPrimitive {
    fn rect(rect: Rect, transform: Transform) -> Self {
        if transform.xy != 0. || transform.yx != 0. {
            Self::path(&ScenePath::rect(rect), transform)
        } else {
            Self::Rect(transform.transform_rect_bbox(rect))
        }
    }

    fn path(path: &ScenePath, transform: Transform) -> Self {
        let path = transform_scene_path(path, transform);
        Self::Path {
            signature: hash_path(&path, Transform::IDENTITY),
            bounds: path.bounds(),
            path,
        }
    }

    pub(crate) fn bounds(&self) -> Rect {
        match self {
            Self::Rect(rect) => *rect,
            Self::Path { bounds, .. } => *bounds,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct ClipNode {
    pub(crate) id: ClipNodeId,
    pub(crate) parent: Option<ClipNodeId>,
    pub(crate) primitive: Option<ResolvedClipPrimitive>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct EffectNode {
    pub(crate) id: EffectNodeId,
    pub(crate) parent: Option<EffectNodeId>,
    pub(crate) composition_mode: sui_scene::LayerCompositionMode,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResolvedRasterState {
    pub(crate) current_transform: Transform,
    // Linear part of the inherited layer transform. Geometry stays layer-local,
    // but glyph resolution and pixel phase must be chosen in display space.
    pub(crate) text_raster_transform: Transform,
    // A rectangular scissor cannot rotate with its layer. The stencil is
    // reusable across rotations because the vertices stay layer-local.
    pub(crate) stencil_rect_clips: bool,
    pub(crate) text_background: crate::text_background::TextBackground,
    pub(crate) text_lcd_allowed: bool,
    pub(crate) transform_stack: Vec<Transform>,
    pub(crate) text_render_policy: Option<TextRenderSettings>,
    pub(crate) text_render_policy_stack: Vec<Option<TextRenderSettings>>,
    pub(crate) pixel_snap_offset: Vector,
    pub(crate) clip_stack: Vec<ResolvedClipPrimitive>,
    pub(crate) transform_node: TransformNodeId,
    pub(crate) clip_node: ClipNodeId,
    pub(crate) effect_node: EffectNodeId,
}

impl ResolvedRasterState {
    #[cfg(test)]
    pub(crate) fn signature(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        hash_transform(&mut hasher, self.current_transform);
        hash_transform(&mut hasher, self.text_raster_transform);
        self.stencil_rect_clips.hash(&mut hasher);
        self.text_background.fingerprint(&mut hasher);
        self.text_lcd_allowed.hash(&mut hasher);
        self.transform_stack.len().hash(&mut hasher);
        for transform in &self.transform_stack {
            hash_transform(&mut hasher, *transform);
        }
        self.text_render_policy_stack.len().hash(&mut hasher);
        for policy in
            std::iter::once(&self.text_render_policy).chain(&self.text_render_policy_stack)
        {
            policy.is_some().hash(&mut hasher);
            if let Some(policy) = policy {
                policy.compositing.hash(&mut hasher);
                hash_text_render_policy(policy.policy, &mut hasher);
            }
        }
        self.pixel_snap_offset.x.to_bits().hash(&mut hasher);
        self.pixel_snap_offset.y.to_bits().hash(&mut hasher);
        self.transform_node.hash(&mut hasher);
        self.clip_node.hash(&mut hasher);
        self.effect_node.hash(&mut hasher);
        for clip in &self.clip_stack {
            match clip {
                ResolvedClipPrimitive::Rect(rect) => {
                    0u8.hash(&mut hasher);
                    hash_rect(&mut hasher, *rect);
                }
                ResolvedClipPrimitive::Path {
                    bounds, signature, ..
                } => {
                    1u8.hash(&mut hasher);
                    hash_rect(&mut hasher, *bounds);
                    signature.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }
}

pub(crate) fn clip_stack_signature(clips: &[ResolvedClipPrimitive]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for clip in clips {
        match clip {
            ResolvedClipPrimitive::Rect(rect) => {
                0u8.hash(&mut hasher);
                hash_rect(&mut hasher, *rect);
            }
            ResolvedClipPrimitive::Path {
                bounds, signature, ..
            } => {
                1u8.hash(&mut hasher);
                hash_rect(&mut hasher, *bounds);
                signature.hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

/// A layer's presentation composed with its ancestors': opacity, and a
/// per-axis scale followed by an offset that maps window points to where
/// they are presented. Scale-and-offset maps stay closed under composition,
/// so nested layers compose exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ComposedLayer {
    pub(crate) opacity: f32,
    pub(crate) scale: Vector,
    pub(crate) offset: Vector,
}

impl Default for ComposedLayer {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale: LayerProperties::IDENTITY_SCALE,
            offset: Vector::ZERO,
        }
    }
}

impl ComposedLayer {
    /// This presentation followed by a child layer's own properties, for a
    /// child laid out at `bounds`.
    pub(crate) fn then_layer(self, local: &LayerProperties, bounds: Rect) -> Self {
        let own_offset = local.map_point(bounds, Point::ZERO).to_vector();
        Self {
            opacity: self.opacity * local.opacity,
            scale: Vector::new(self.scale.x * local.scale.x, self.scale.y * local.scale.y),
            offset: Vector::new(
                self.scale.x * own_offset.x + self.offset.x,
                self.scale.y * own_offset.y + self.offset.y,
            ),
        }
    }

    pub(crate) fn is_scaled(&self) -> bool {
        self.scale != LayerProperties::IDENTITY_SCALE
    }

    pub(crate) fn transform(&self) -> Transform {
        Transform::new(
            self.scale.x,
            0.0,
            0.0,
            self.scale.y,
            self.offset.x,
            self.offset.y,
        )
    }

    pub(crate) fn map_point(&self, point: Point) -> Point {
        Point::new(
            point.x * self.scale.x + self.offset.x,
            point.y * self.scale.y + self.offset.y,
        )
    }

    pub(crate) fn map_rect(&self, rect: Rect) -> Rect {
        if !self.is_scaled() {
            return rect.translate(self.offset);
        }
        self.transform().transform_rect_bbox(rect)
    }
}

/// A signature of the clips around a layer's content, in the layer's own
/// unpresented coordinates, so moving or scaling the layer leaves it alone.
/// `presentation` maps layer-local points (relative to the layer's origin)
/// to window coordinates.
pub(crate) fn normalized_clip_stack_signature(
    clips: &[ResolvedClipPrimitive],
    presentation: Transform,
) -> u64 {
    if presentation.is_identity() {
        return clip_stack_signature(clips);
    }
    let Some(to_local) = presentation.inverse() else {
        return clip_stack_signature(clips);
    };
    let normalized = clips
        .iter()
        .cloned()
        .map(|clip| transform_resolved_clip_primitive(clip, to_local))
        .collect::<Vec<_>>();
    clip_stack_signature(&normalized)
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct RetainedDirectPacket {
    pub(crate) id: RetainedPacketId,
    pub(crate) scene: Scene,
    pub(crate) initial_state: ResolvedRasterState,
    raster_context: RasterContext,
    pub(crate) coordinate_space: PacketCoordinateSpace,
    pub(crate) draw_ops: Arc<DrawOpArena>,
    // Replacing a raster packet also replaces its composition cache. The Arc
    // identity of the immutable result acts as a generation for GPU preparation.
    composed: std::cell::RefCell<Option<ComposedPacket>>,
    /// Atlas page slots (see `TextAtlasKind::page_slot`) its glyphs sample.
    pub(crate) text_pages: u8,
    pub(crate) atlas_versions: [u64; crate::text::TEXT_ATLAS_PAGE_SLOTS],
    /// How far what the packet draws now stands from where its draw ops
    /// were built, in the packet's coordinate space. Content that only
    /// moved, as it does under a scroll, is drawn from the same draw ops.
    pub(crate) content_offset: Vector,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RasterContext {
    viewport: Size,
    surface_size: Size,
    // Glyph placement and stroke tessellation use the exact scale. Two
    // distinct scales can round to the same physical surface dimensions.
    scale_factor_bits: u32,
    feather_width_bits: u32,
    /// The window's text policy outside any scene-scoped override. Packets
    /// bake it into their glyphs, so a window whose options change (or that
    /// starts following the system's ClearType setting) rebuilds its text.
    text_policy: ResolvedTextRenderPolicy,
    lcd_blending_supported: bool,
}

impl RasterContext {
    fn new(frame: &SceneFrame, feather_width: f32, engine: &TextEngine) -> Self {
        Self {
            viewport: frame.viewport,
            surface_size: frame.surface_size,
            scale_factor_bits: frame.scale_factor.to_bits(),
            feather_width_bits: feather_width.to_bits(),
            text_policy: engine.resolved_text_render_policy(None),
            lcd_blending_supported: engine.lcd_blending_supported,
        }
    }
}

impl RetainedDirectPacket {
    fn atlas_is_current(&self, engine: &TextEngine) -> bool {
        (0..crate::text::TEXT_ATLAS_PAGE_SLOTS).all(|slot| {
            self.text_pages & (1 << slot) == 0
                || engine.atlas.slot_generation(slot) == Some(self.atlas_versions[slot])
        })
    }

    /// Resolve a retained packet once, before any new glyphs can evict
    /// the atlas pages that this frame will still use.
    fn reuse(
        &mut self,
        snapshot: &PacketSnapshot,
        space: PacketCoordinateSpace,
        context: RasterContext,
        engine: &mut TextEngine,
        scale_factor: f32,
    ) -> std::result::Result<(), PacketRebuildReason> {
        if self.coordinate_space != space {
            return Err(PacketRebuildReason::CoordinateSpace);
        }
        if self.raster_context != context || !self.atlas_is_current(engine) {
            return Err(PacketRebuildReason::State);
        }
        let same_scene =
            self.scene.shares_commands_with(&snapshot.scene) || self.scene == snapshot.scene;
        self.content_offset = if same_scene && self.initial_state == snapshot.initial_state {
            Vector::ZERO
        } else {
            crate::packet_move::moved_offset(self, snapshot, scale_factor).ok_or(if same_scene {
                PacketRebuildReason::State
            } else {
                PacketRebuildReason::Scene
            })?
        };
        let mut pages = self.text_pages;
        while pages != 0 {
            engine
                .atlas
                .touch_slot(pages.trailing_zeros() as usize, engine.frame_counter);
            pages &= pages - 1;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PacketCoordinateSpace {
    World,
    LayerLocal,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RetainedRootNode {
    pub(crate) items: Vec<CompositionItem>,
    pub(crate) packet_ids: Vec<RetainedPacketId>,
    pub(crate) structure_version: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct RetainedLayer {
    pub(crate) descriptor: sui_scene::SceneLayerDescriptor,
    pub(crate) composed_properties: ComposedLayer,
    pub(crate) parent: Option<SceneLayerId>,
    pub(crate) children: Vec<SceneLayerId>,
    pub(crate) items: Vec<CompositionItem>,
    pub(crate) packet_ids: Vec<RetainedPacketId>,
    pub(crate) transform_node: TransformNodeId,
    pub(crate) clip_node: ClipNodeId,
    pub(crate) clip_signature: u64,
    pub(crate) effect_node: EffectNodeId,
    pub(crate) content_version: u64,
    pub(crate) structure_version: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct PacketSnapshot {
    pub(crate) id: RetainedPacketId,
    pub(crate) scene: Scene,
    pub(crate) initial_state: ResolvedRasterState,
    pub(crate) inherited_clip_count: usize,
    // A translated text layer can reuse local commands before its inherited
    // raster state has been normalized for this placement.
    commands_are_local: bool,
    /// Set by the atlas protection pass for packets requiring new draw ops.
    rebuild: Option<(PacketRebuildReason, f64)>,
}

#[derive(Debug, Clone)]
pub(crate) struct LayerSnapshot {
    pub(crate) descriptor: sui_scene::SceneLayerDescriptor,
    pub(crate) composed_properties: ComposedLayer,
    pub(crate) parent: Option<SceneLayerId>,
    pub(crate) children: Vec<SceneLayerId>,
    pub(crate) items: Vec<CompositionItem>,
    pub(crate) packet_ids: Vec<RetainedPacketId>,
    pub(crate) packets: Vec<PacketSnapshot>,
    pub(crate) transform_node: TransformNodeId,
    pub(crate) clip_node: ClipNodeId,
    pub(crate) clip_signature: u64,
    pub(crate) effect_node: EffectNodeId,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RootSnapshot {
    pub(crate) items: Vec<CompositionItem>,
    pub(crate) packet_ids: Vec<RetainedPacketId>,
    pub(crate) packets: Vec<PacketSnapshot>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CompositorSnapshot {
    pub(crate) root: RootSnapshot,
    pub(crate) layers: FxHashMap<SceneLayerId, LayerSnapshot>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CompositionTraversalState {
    pub(crate) current_transform: Transform,
    pub(crate) text_background: crate::text_background::TextBackground,
    pub(crate) text_lcd_allowed: bool,
    pub(crate) transform_node: TransformNodeId,
    pub(crate) transform_stack: Vec<(Transform, TransformNodeId, ComposedLayer)>,
    pub(crate) text_render_policy: Option<TextRenderSettings>,
    pub(crate) text_render_policy_stack: Vec<Option<TextRenderSettings>>,
    pub(crate) clip_stack: Vec<(ResolvedClipPrimitive, ClipNodeId)>,
    pub(crate) effect_node: EffectNodeId,
    pub(crate) composed_layer_properties: ComposedLayer,
}

#[derive(Debug, Clone, PartialEq)]
struct SnapshotSpanInput {
    root_viewport: Option<Rect>,
    state: CompositionTraversalState,
    scopes: [usize; 3],
    local_clips: Vec<bool>,
    next_transform: u64,
    next_clip: u64,
    packet_start: usize,
    packet_draw_limit: usize,
    inherited_clip_count: usize,
}

/// A flat scene can share its command storage directly. Cache only
/// the direct slice in a layered scene to avoid retaining unrelated
/// child layers.
#[derive(Debug)]
enum SpanCommands {
    Flat(Box<Scene>),
    Slice {
        commands: Arc<[SceneCommand]>,
        compositing: Box<[(usize, TextCompositing)]>,
    },
}

impl SpanCommands {
    fn matches(&self, scene: &Scene, start: usize, commands: &[SceneCommand]) -> bool {
        match self {
            Self::Flat(old) => old.shares_commands_with(scene) || old.as_ref() == scene,
            Self::Slice {
                commands: old,
                compositing,
            } => {
                old.as_ref() == commands
                    && compositing.as_ref()
                        == span_compositing(scene, start, start + commands.len())
            }
        }
    }
}

fn span_compositing(scene: &Scene, start: usize, end: usize) -> &[(usize, TextCompositing)] {
    let overrides = scene.text_compositing_overrides();
    &overrides[overrides.partition_point(|&(i, _)| i < start)
        ..overrides.partition_point(|&(i, _)| i < end)]
}

/// A run of direct commands between child layers. Property-node allocation
/// checkpoints are part of the input: replayed nodes can only occupy the same
/// IDs with the same inherited state. A structural/context mismatch uses the
/// normal traversal and refreshes the candidate; child layers remain independent.
#[derive(Debug)]
struct CachedSnapshotSpan {
    commands: SpanCommands,
    input: SnapshotSpanInput,
    // A clipped-out label is absent from the packets, so a registry
    // change must recheck its handle before reusing this span.
    culled_text: Option<(f32, std::sync::Weak<sui_text::TextLayoutRegistry>)>,
    end_state: CompositionTraversalState,
    end_scopes: [usize; 3],
    end_local_clips: Vec<bool>,
    transforms: Vec<TransformNode>,
    clips: Vec<ClipNode>,
    packets: Vec<PacketSnapshot>,
    last_used_snapshot: u64,
    misses: u8,
}

impl Default for CompositionTraversalState {
    fn default() -> Self {
        Self {
            current_transform: Transform::IDENTITY,
            text_background: Default::default(),
            text_lcd_allowed: true,
            transform_node: TransformNodeId::ROOT,
            transform_stack: Vec::new(),
            text_render_policy: None,
            text_render_policy_stack: Vec::new(),
            clip_stack: Vec::new(),
            effect_node: EffectNodeId::ROOT,
            composed_layer_properties: ComposedLayer::default(),
        }
    }
}

impl CompositionTraversalState {
    pub(crate) fn resolved_state(&self) -> ResolvedRasterState {
        ResolvedRasterState {
            current_transform: self.current_transform,
            text_raster_transform: Transform::IDENTITY,
            stencil_rect_clips: false,
            text_background: self.text_background.clone(),
            text_lcd_allowed: self.text_lcd_allowed
                && self.composed_layer_properties.opacity >= 1.0,
            transform_stack: self
                .transform_stack
                .iter()
                .map(|(transform, ..)| *transform)
                .collect(),
            text_render_policy: self.text_render_policy,
            text_render_policy_stack: self.text_render_policy_stack.clone(),
            pixel_snap_offset: Vector::ZERO,
            clip_stack: self
                .clip_stack
                .iter()
                .map(|(primitive, _)| primitive.clone())
                .collect(),
            transform_node: self.transform_node,
            clip_node: self
                .clip_stack
                .last()
                .map(|(_, node_id)| *node_id)
                .unwrap_or(ClipNodeId::ROOT),
            effect_node: self.effect_node,
        }
    }
}

/// Only direct root commands have a fixed relationship to the viewport.
/// Retained layers can move into view without rebuilding their contents.
#[derive(Clone, Copy)]
pub(crate) struct RootViewport<'a> {
    bounds: Rect,
    layouts: &'a Arc<sui_text::TextLayoutRegistry>,
    margin: f32,
}

impl<'a> RootViewport<'a> {
    fn new(frame: &'a SceneFrame, feather_width: f32) -> Self {
        // Cover analytic edge feathering, pixel snapping and glyph fringes.
        let margin = crate::scene::analytic_coverage_outset(feather_width)
            + 2.0 / (frame.scale_factor).max(f32::EPSILON);
        Self {
            bounds: Rect::from_origin_size(Point::ZERO, frame.viewport).inflate(margin, margin),
            layouts: &frame.text_layout_registry,
            margin,
        }
    }

    fn skip(
        &self,
        command: &SceneCommand,
        remaining: &mut std::slice::Iter<'_, SceneCommand>,
    ) -> bool {
        let outside = |r: Rect| {
            r.max_y() < self.bounds.y()
                || r.y() > self.bounds.max_y()
                || r.max_x() < self.bounds.x()
                || r.x() > self.bounds.max_x()
        };
        match command {
            // A visible sibling can keep the whole packet alive. Cull the
            // effect itself before allocating or rasterizing its input.
            // A partial intersection still needs the entire child texture.
            SceneCommand::DrawCustomShader { rect, .. } => outside(*rect),
            // Leave inexpensive rectangle batches intact. Their stable
            // packet boundaries allow moving lists to reuse the whole batch.
            SceneCommand::FillPath { path, .. } => outside(path.bounds()),
            SceneCommand::StrokePath { path, stroke, .. } if stroke.width.is_finite() => {
                // Leave enough room for square caps and the tessellator's
                // default miter limit as well as the viewport's AA margin.
                let reach = 4.0 * stroke.width.abs();
                outside(path.bounds().inflate(reach, reach))
            }
            SceneCommand::DrawShapedText(text) => {
                // Ink may overhang the line box and some bitmap glyphs
                // have no ink bounds. Keep a command if either is visible.
                let hidden = |text: &sui_text::ShapedText| {
                    outside(text.translated_bounds())
                        && text.resolve(self.layouts).is_some_and(|layout| {
                            layout
                                .lines()
                                .iter()
                                .all(|line| outside(line.rect.translate(text.origin.to_vector())))
                        })
                };
                if !hidden(text) {
                    return false;
                }
                // Plain labels don't affect traversal state. Keep the
                // same clip while skipping adjacent hidden rows, stopping
                // before the first visible or unresolved command.
                while let Some(SceneCommand::DrawShapedText(next)) = remaining.as_slice().first() {
                    if !hidden(next) {
                        break;
                    }
                    remaining.next();
                }
                true
            }
            SceneCommand::PushClip { rect } if outside(*rect) => {
                // A balanced run of clipped text has no effect on later
                // transforms, backgrounds or clip state. Keep invalid handles
                // on the ordinary path so the renderer still reports them.
                let mut scan = remaining.clone();
                for next in scan.by_ref() {
                    match next {
                        SceneCommand::DrawShapedText(text)
                            if text.resolve(self.layouts).is_some() => {}
                        SceneCommand::PopClip => {
                            *remaining = scan;
                            return true;
                        }
                        _ => break,
                    }
                }
                false
            }
            _ => false,
        }
    }
}

#[derive(Debug)]
pub(crate) struct RetainedCompositorState {
    pub(crate) root: RetainedRootNode,
    pub(crate) layers: FxHashMap<SceneLayerId, RetainedLayer>,
    pub(crate) packets: FxHashMap<RetainedPacketId, RetainedDirectPacket>,
    // Weak so that a retained packet cannot prolong the lifetime of fonts.
    // Empty registries are interchangeable, including across fresh frames.
    fonts: Option<Weak<sui_text::FontRegistry>>,
    pub(crate) transforms: FxHashMap<TransformNodeId, TransformNode>,
    pub(crate) clips: FxHashMap<ClipNodeId, ClipNode>,
    pub(crate) effects: FxHashMap<EffectNodeId, EffectNode>,
    pub(crate) next_transform_node: u64,
    pub(crate) next_clip_node: u64,
    pub(crate) next_effect_node: u64,
    pub(crate) viewport: Size,
    pub(crate) surface_size: Size,
    pub(crate) feather_width_bits: u32,
    pub(crate) frame_index: u64,
    pub(crate) last_frame_stats: RetainedCompositorFrameStats,
    pub(crate) diagnostics_enabled: bool,
    pub(crate) path_cache: PathMeshCache,
    // Small packets are retained only while present in the current snapshot.
    // Checkpoints carry clips and text policy across chunk boundaries. World
    // packets also carry transform stacks; layer-local transforms stay balanced
    // so normalization can remove the inherited transform without inversion.
    pub(crate) packet_draw_limit: usize,
    snapshot_spans: FxHashMap<(CompositionContainerId, usize), CachedSnapshotSpan>,
    snapshot_epoch: u64,
    pub(crate) snapshot_commands_replayed: usize,
    pub(crate) snapshot_commands_reused: usize,
    #[cfg(test)]
    pub(crate) snapshot_cache_enabled: bool,
}

impl Default for RetainedCompositorState {
    fn default() -> Self {
        Self {
            root: RetainedRootNode::default(),
            layers: FxHashMap::default(),
            packets: FxHashMap::default(),
            fonts: None,
            transforms: FxHashMap::default(),
            clips: FxHashMap::default(),
            effects: FxHashMap::default(),
            next_transform_node: 0,
            next_clip_node: 0,
            next_effect_node: 0,
            viewport: Size::ZERO,
            surface_size: Size::ZERO,
            feather_width_bits: 0,
            frame_index: 0,
            last_frame_stats: RetainedCompositorFrameStats::default(),
            diagnostics_enabled: true,
            path_cache: PathMeshCache::default(),
            packet_draw_limit: 16,
            snapshot_spans: FxHashMap::default(),
            snapshot_epoch: 0,
            snapshot_commands_replayed: 0,
            snapshot_commands_reused: 0,
            #[cfg(test)]
            snapshot_cache_enabled: true,
        }
    }
}

impl RetainedCompositorState {
    #[cfg(test)]
    pub(crate) fn snapshot_cache_len(&self) -> usize {
        self.snapshot_spans.len()
    }

    pub(crate) fn set_diagnostics_enabled(&mut self, enabled: bool) {
        self.diagnostics_enabled = enabled;
        self.path_cache.set_diagnostics_enabled(enabled);
        if !enabled {
            self.last_frame_stats = RetainedCompositorFrameStats::default();
        }
    }

    #[cfg(test)]
    pub(crate) fn prepare_frame(
        &mut self,
        frame: &SceneFrame,
        text_engine: &mut TextEngine,
        feather_width: f32,
    ) -> Result<DrawOpArena> {
        let mut frame_stats = self.refresh_frame_state(frame, text_engine, feather_width)?;
        let composition_started = self.diagnostics_enabled.then(Instant::now);
        let mut draw_ops = self.compose_draw_ops(frame.viewport, &mut frame_stats)?;
        draw_ops.finalize_image_draws(frame.viewport, frame.surface_size);
        self.finish_frame(
            frame.viewport,
            frame.surface_size,
            feather_width,
            &mut frame_stats,
            composition_started,
        );
        Ok(draw_ops)
    }

    pub(crate) fn prepare_frame_submission(
        &mut self,
        frame: &SceneFrame,
        text_engine: &mut TextEngine,
        feather_width: f32,
    ) -> Result<RetainedFrameSubmission> {
        let mut frame_stats = self.refresh_frame_state(frame, text_engine, feather_width)?;
        let composition_started = self.diagnostics_enabled.then(Instant::now);
        let submission =
            self.compose_submission(frame.viewport, frame.surface_size, &mut frame_stats)?;
        self.finish_frame(
            frame.viewport,
            frame.surface_size,
            feather_width,
            &mut frame_stats,
            composition_started,
        );
        Ok(submission)
    }

    pub(crate) fn refresh_frame_state(
        &mut self,
        frame: &SceneFrame,
        text_engine: &mut TextEngine,
        feather_width: f32,
    ) -> Result<RetainedCompositorFrameStats> {
        self.frame_index = self.frame_index.wrapping_add(1);
        self.path_cache.begin_frame(self.frame_index);
        // Raw text resolves its faces while building a packet. A new
        // registry can change those choices even with identical commands.
        // Inspect packets only on a change. Shaped text already identifies
        // its resolved layout and stays reusable along with other geometry.
        let fonts = (!frame.font_registry.is_empty()).then_some(&frame.font_registry);
        if self.fonts.as_ref().map(Weak::as_ptr) != fonts.map(Arc::as_ptr) {
            self.packets.retain(|_, packet| {
                !packet.scene.commands().iter().any(|command| {
                    matches!(
                        command,
                        SceneCommand::DrawText(_) | SceneCommand::Label { .. }
                    )
                })
            });
            self.fonts = fonts.map(Arc::downgrade);
        }
        let mut frame_stats = RetainedCompositorFrameStats::default();
        let scene_traversal_started = self.diagnostics_enabled.then(Instant::now);
        let snapshot =
            self.build_snapshot(frame, feather_width, text_engine.lcd_blending_supported)?;
        frame_stats.snapshot_commands_replayed = self.snapshot_commands_replayed;
        frame_stats.snapshot_commands_reused = self.snapshot_commands_reused;
        if let Some(started) = scene_traversal_started {
            frame_stats.scene_traversal_time_ms = started.elapsed().as_secs_f64() * 1000.0;
        }
        let state_update_started = self.diagnostics_enabled.then(Instant::now);
        self.apply_snapshot(
            frame,
            snapshot,
            RasterContext::new(frame, feather_width, text_engine),
            text_engine,
            feather_width,
            &mut frame_stats,
        )?;
        if let Some(started) = state_update_started {
            frame_stats.state_update_time_ms = started.elapsed().as_secs_f64() * 1000.0;
        }
        Ok(frame_stats)
    }

    pub(crate) fn finish_frame(
        &mut self,
        viewport: Size,
        surface_size: Size,
        feather_width: f32,
        frame_stats: &mut RetainedCompositorFrameStats,
        composition_started: Option<Instant>,
    ) {
        if let Some(started) = composition_started {
            frame_stats.composition_time_ms = started.elapsed().as_secs_f64() * 1000.0;
            self.last_frame_stats = frame_stats.clone();
        } else {
            self.last_frame_stats = RetainedCompositorFrameStats::default();
        }
        self.viewport = viewport;
        self.surface_size = surface_size;
        self.feather_width_bits = feather_width.to_bits();
    }

    pub(crate) fn build_snapshot(
        &mut self,
        frame: &SceneFrame,
        feather_width: f32,
        lcd_blending_supported: bool,
    ) -> Result<CompositorSnapshot> {
        self.reset_property_trees();
        self.snapshot_epoch = self.snapshot_epoch.wrapping_add(1);
        self.snapshot_commands_replayed = 0;
        self.snapshot_commands_reused = 0;
        let mut snapshot = CompositorSnapshot::default();
        snapshot.root = self.build_container_snapshot(
            CompositionContainerId::Root,
            &frame.scene,
            RootViewport::new(frame, feather_width),
            CompositionTraversalState {
                text_lcd_allowed: lcd_blending_supported,
                ..CompositionTraversalState::default()
            },
            &mut snapshot,
            None,
            0,
        )?;
        self.snapshot_spans
            .retain(|_, span| span.last_used_snapshot == self.snapshot_epoch);
        Ok(snapshot)
    }

    pub(crate) fn build_container_snapshot(
        &mut self,
        container: CompositionContainerId,
        scene: &Scene,
        viewport: RootViewport<'_>,
        mut state: CompositionTraversalState,
        snapshot: &mut CompositorSnapshot,
        parent_layer: Option<SceneLayerId>,
        inherited_clip_count: usize,
    ) -> Result<RootSnapshot> {
        let root = (container == CompositionContainerId::Root).then_some(viewport);
        let layer_is_untransformed = root.is_none()
            && state.current_transform.is_identity()
            && state.composed_layer_properties.transform().is_identity();
        let mut result = RootSnapshot::default();
        let mut normal_items = Vec::new();
        let mut overlay_items = Vec::new();
        let mut effect_items = Vec::new();
        let mut segment = PacketSegment::default();
        let mut segment_start = None::<ResolvedRasterState>;
        let mut draws = 0usize;
        let mut scopes = [0usize; 3]; // transform, clip, text render policy
        // A transformed clip's world-space bounding box cannot be converted
        // back to layer-local geometry losslessly. Keep that scope intact.
        let mut local_clips_untransformed = Vec::new();

        // Keep the union outside traversal state, so consecutive disjoint
        // children (such as rows in a list) never copy the parent's paint
        // metadata or invalidate one another's cached packets.
        let mut sibling_paint: Option<Rect> = None;
        let commands = scene.commands();
        let mut cursor = 0;
        while cursor < commands.len() {
            if let SceneCommand::Layer(layer) = &commands[cursor] {
                self.snapshot_commands_replayed += 1;
                let mut child_state = state.clone();
                if !layer.descriptor.clip_to_ancestors {
                    child_state.clip_stack.clear();
                }
                child_state.effect_node = self
                    .push_effect_node(Some(state.effect_node), layer.descriptor.composition_mode);
                let layer_clip = if layer.descriptor.composition_mode
                    == sui_scene::LayerCompositionMode::Scroll
                {
                    Some(
                        state
                            .composed_layer_properties
                            .map_rect(layer.descriptor.presented_bounds()),
                    )
                } else if layer.descriptor.is_stack_surface {
                    Some(
                        state
                            .composed_layer_properties
                            .map_rect(layer.descriptor.presented_paint_bounds()),
                    )
                } else {
                    None
                };
                if let Some(clip_rect) = layer_clip {
                    let clip = ResolvedClipPrimitive::rect(clip_rect, state.current_transform);
                    let parent = child_state
                        .clip_stack
                        .last()
                        .map(|(_, node_id)| *node_id)
                        .unwrap_or(ClipNodeId::ROOT);
                    let node_id = self.push_clip_node(Some(parent), clip.clone());
                    child_state.clip_stack.push((clip, node_id));
                }
                let phase = composition_phase_for_mode(layer.descriptor.composition_mode);
                let painted = state.current_transform.transform_rect_bbox(
                    state
                        .composed_layer_properties
                        .map_rect(layer.descriptor.presented_paint_bounds()),
                );
                if phase != CompositionPhase::Normal {
                    // These phases are drawn after normal paint, including
                    // siblings we have not visited yet.
                    child_state.text_background = Default::default();
                } else if !painted.is_empty() && layer.descriptor.properties.opacity > 0. {
                    if let Some(overlap) = sibling_paint.and_then(|r| r.intersection(painted)) {
                        child_state.text_background.occlude(overlap);
                    }
                    sibling_paint = Some(sibling_paint.map_or(painted, |r| r.union(painted)));
                }
                let layer_snapshot = self.build_layer_snapshot(
                    layer,
                    parent_layer,
                    child_state,
                    snapshot,
                    viewport,
                )?;
                push_composition_item(
                    phase,
                    CompositionItem::Layer(layer.layer_id()),
                    &mut normal_items,
                    &mut overlay_items,
                    &mut effect_items,
                );
                snapshot.layers.insert(layer.layer_id(), layer_snapshot);
                cursor += 1;
            } else {
                if let Some(bounds) = sibling_paint.take() {
                    state.text_background.occlude(bounds);
                }
                let start = cursor;
                while cursor < commands.len() && !matches!(commands[cursor], SceneCommand::Layer(_))
                {
                    cursor += 1;
                }
                let span_commands = &commands[start..cursor];
                let cache_id = (container, start);
                let cache_enabled = {
                    #[cfg(test)]
                    {
                        self.snapshot_cache_enabled
                    }
                    #[cfg(not(test))]
                    {
                        true
                    }
                };
                if cache_enabled
                    && let Some(cached) = self.snapshot_spans.get_mut(&cache_id)
                    && cached.input.root_viewport == root.map(|view| view.bounds)
                    && cached.input.scopes == scopes
                    && cached.input.next_transform == self.next_transform_node
                    && cached.input.next_clip == self.next_clip_node
                    && cached.input.packet_start == result.packets.len()
                    && cached.input.packet_draw_limit == self.packet_draw_limit
                    && cached.input.inherited_clip_count == inherited_clip_count
                    && cached.input.local_clips == local_clips_untransformed
                    && cached.input.state == state
                    && cached.culled_text.as_ref().is_none_or(|(margin, layouts)| {
                        *margin == viewport.margin
                            && layouts.as_ptr() == Arc::as_ptr(viewport.layouts)
                    })
                    && cached.commands.matches(scene, start, span_commands)
                {
                    for node in &cached.transforms {
                        self.transforms.insert(node.id, node.clone());
                    }
                    for node in &cached.clips {
                        self.clips.insert(node.id, node.clone());
                    }
                    self.next_transform_node += cached.transforms.len() as u64;
                    self.next_clip_node += cached.clips.len() as u64;
                    state = cached.end_state.clone();
                    scopes = cached.end_scopes;
                    local_clips_untransformed = cached.end_local_clips.clone();
                    for packet in &cached.packets {
                        normal_items.push(CompositionItem::Packet(packet.id));
                        result.packet_ids.push(packet.id);
                        result.packets.push(packet.clone());
                    }
                    cached.last_used_snapshot = self.snapshot_epoch;
                    cached.misses = 0;
                    self.snapshot_commands_reused += span_commands.len();
                    draws = 0;
                    continue;
                }
                // Frequently changing large spans (for example a scrolling list)
                // should not pay to save a new snapshot on every miss. Always
                // render current commands; refresh the reuse candidate at most
                // once per eight misses, or immediately for a new/small span.
                let save_snapshot = if cache_enabled {
                    if let Some(cached) = self.snapshot_spans.get_mut(&cache_id) {
                        cached.last_used_snapshot = self.snapshot_epoch;
                        cached.misses = cached.misses.saturating_add(1);
                        span_commands.len() < 32 || cached.misses >= 8
                    } else {
                        true
                    }
                } else {
                    false
                };
                // Copy traversal stacks only when keeping a new candidate.
                let input = save_snapshot.then(|| SnapshotSpanInput {
                    root_viewport: root.map(|view| view.bounds),
                    state: state.clone(),
                    scopes,
                    local_clips: local_clips_untransformed.clone(),
                    next_transform: self.next_transform_node,
                    next_clip: self.next_clip_node,
                    packet_start: result.packets.len(),
                    packet_draw_limit: self.packet_draw_limit,
                    inherited_clip_count,
                });
                self.snapshot_commands_replayed += span_commands.len();
                let mut culled_text = false;
                let mut remaining = span_commands.iter();
                while let Some(command) = remaining.next() {
                    let index = cursor - remaining.len() - 1;
                    if let Some(view) = root
                        && state.current_transform.is_identity()
                        && view.skip(command, &mut remaining)
                    {
                        // A skipped text command, even inside a skipped
                        // clip, still depends on a valid layout handle.
                        culled_text |= matches!(
                            command,
                            SceneCommand::DrawShapedText(_) | SceneCommand::PushClip { .. }
                        );
                        continue;
                    }
                    // A layer can move into view, but a clip pushed inside
                    // that layer moves with the text. Never use an inherited
                    // clip or the root viewport to discard a layer's content.
                    // A document often clips each paragraph again. Test
                    // that clip against the enclosing local clip before it
                    // becomes the innermost one. Only a balanced run of
                    // resolved text can be skipped as a unit.
                    if layer_is_untransformed
                        && matches!(
                            command,
                            SceneCommand::DrawShapedText(_) | SceneCommand::PushClip { .. }
                        )
                        && state.clip_stack.len() > inherited_clip_count
                        && state.current_transform.is_identity()
                        && local_clips_untransformed.last() == Some(&true)
                        && let Some((ResolvedClipPrimitive::Rect(clip), _)) =
                            state.clip_stack.last()
                    {
                        let local = RootViewport {
                            bounds: clip.inflate(viewport.margin, viewport.margin),
                            ..viewport
                        };
                        if local.skip(command, &mut remaining) {
                            culled_text = true;
                            continue;
                        }
                    }
                    if segment_start.is_none() {
                        segment_start = Some(state.resolved_state());
                    }
                    let settings = if matches!(command, SceneCommand::PushTextRenderPolicy { .. }) {
                        scene.text_render_settings(index)
                    } else {
                        None
                    };
                    if let Some(space) = settings.and_then(|settings| settings.compositing) {
                        // Culling and packet boundaries change command indices.
                        segment.compositing.push((segment.commands.len(), space));
                    }
                    segment.commands.push(command);
                    if !matches!(command, SceneCommand::DrawShapedText(_)) {
                        let clip = state
                            .clip_stack
                            .iter()
                            .map(|(clip, _)| match clip {
                                ResolvedClipPrimitive::Rect(rect) => *rect,
                                ResolvedClipPrimitive::Path { bounds, .. } => *bounds,
                            })
                            .reduce(|a, b| a.intersection(b).unwrap_or(Rect::ZERO));
                        let rectangular_clip = state
                            .clip_stack
                            .iter()
                            .all(|(clip, _)| matches!(clip, ResolvedClipPrimitive::Rect(_)));
                        state.text_background.observe(
                            command,
                            state
                                .composed_layer_properties
                                .transform()
                                .then(state.current_transform),
                            clip,
                            rectangular_clip,
                        );
                        self.apply_command_to_traversal_state(command, settings, &mut state);
                    }
                    match command {
                        SceneCommand::PushTransform { .. } => scopes[0] += 1,
                        SceneCommand::PopTransform => scopes[0] = scopes[0].saturating_sub(1),
                        SceneCommand::PushClip { .. } | SceneCommand::PushClipPath { .. } => {
                            scopes[1] += 1;
                            local_clips_untransformed.push(state.current_transform.is_identity());
                        }
                        SceneCommand::PopClip => {
                            scopes[1] = scopes[1].saturating_sub(1);
                            local_clips_untransformed.pop();
                        }
                        SceneCommand::PushTextRenderPolicy { .. } => scopes[2] += 1,
                        SceneCommand::PopTextRenderPolicy => {
                            scopes[2] = scopes[2].saturating_sub(1)
                        }
                        _ => draws += usize::from(command_has_draw_content(command)),
                    }
                    if draws >= self.packet_draw_limit
                        && (container == CompositionContainerId::Root
                            || (scopes[0] == 0
                                && local_clips_untransformed.iter().all(|safe| *safe)))
                    {
                        flush_container_segment(
                            &self.packets,
                            container,
                            &mut result,
                            &mut normal_items,
                            &mut segment,
                            &mut segment_start,
                            inherited_clip_count,
                        );
                        draws = 0;
                    }
                }

                flush_container_segment(
                    &self.packets,
                    container,
                    &mut result,
                    &mut normal_items,
                    &mut segment,
                    &mut segment_start,
                    inherited_clip_count,
                );
                draws = 0;
                if let Some(input) = input {
                    let transforms = (input.next_transform..self.next_transform_node)
                        .map(|id| self.transforms[&TransformNodeId(id)].clone())
                        .collect();
                    let clips = (input.next_clip..self.next_clip_node)
                        .map(|id| self.clips[&ClipNodeId(id)].clone())
                        .collect();
                    let packets = result.packets[input.packet_start..].to_vec();
                    self.snapshot_spans.insert(
                        cache_id,
                        CachedSnapshotSpan {
                            commands: if span_commands.len() == commands.len() {
                                SpanCommands::Flat(Box::new(scene.clone()))
                            } else {
                                SpanCommands::Slice {
                                    commands: Arc::from(span_commands),
                                    compositing: span_compositing(scene, start, cursor).into(),
                                }
                            },
                            culled_text: culled_text
                                .then(|| (viewport.margin, Arc::downgrade(viewport.layouts))),
                            input,
                            end_state: state.clone(),
                            end_scopes: scopes,
                            end_local_clips: local_clips_untransformed.clone(),
                            transforms,
                            clips,
                            packets,
                            last_used_snapshot: self.snapshot_epoch,
                            misses: 0,
                        },
                    );
                }
            }
        }

        result.items = normal_items;
        result.items.extend(overlay_items);
        result.items.extend(effect_items);
        Ok(result)
    }

    // Shaped text does not change traversal state. When a list moves,
    // compare its commands in layer coordinates and keep the packet scenes
    // instead of cloning, bounding and translating them all over again.
    // Recompute the inherited state even on a hit: a fixed backdrop or a
    // fractional pixel shift can still require different glyphs.
    fn translated_text_packets(
        &self,
        layer: &SceneLayer,
        state: &ResolvedRasterState,
    ) -> Option<RootSnapshot> {
        #[cfg(test)]
        if !self.snapshot_cache_enabled {
            return None;
        }
        let previous = self.layers.get(&layer.layer_id())?;
        let origin = layer.descriptor.bounds.origin;
        let commands = layer.scene.commands();
        if previous.descriptor.bounds.origin == origin
            || !matches!(commands.first(), Some(SceneCommand::DrawShapedText(_)))
        {
            return None;
        }
        let chunks = commands.chunks(self.packet_draw_limit.max(1));
        let mut result = RootSnapshot {
            items: Vec::with_capacity(chunks.len()),
            packet_ids: Vec::with_capacity(chunks.len()),
            packets: Vec::with_capacity(chunks.len()),
        };
        for (index, chunk) in chunks.enumerate() {
            let id = RetainedPacketId {
                container: CompositionContainerId::Layer(layer.layer_id()),
                segment_index: index as u32,
            };
            let packet = self.packets.get(&id)?;
            let local = packet.scene.commands();
            if local.len() != chunk.len()
                || !chunk.iter().zip(local).all(|(now, old)| {
                    let (SceneCommand::DrawShapedText(now), SceneCommand::DrawShapedText(old)) =
                        (now, old)
                    else {
                        return false;
                    };
                    let mut text = now.clone();
                    text.origin += Vector::new(-origin.x, -origin.y);
                    text == *old
                })
            {
                return None;
            }
            result.packet_ids.push(id);
            result.items.push(CompositionItem::Packet(id));
            result.packets.push(PacketSnapshot {
                id,
                scene: packet.scene.clone(),
                initial_state: state.clone(),
                inherited_clip_count: state.clip_stack.len(),
                commands_are_local: true,
                rebuild: None,
            });
        }
        Some(result)
    }

    pub(crate) fn build_layer_snapshot(
        &mut self,
        layer: &SceneLayer,
        parent_layer: Option<SceneLayerId>,
        mut state: CompositionTraversalState,
        snapshot: &mut CompositorSnapshot,
        viewport: RootViewport<'_>,
    ) -> Result<LayerSnapshot> {
        let composed_properties = state
            .composed_layer_properties
            .then_layer(&layer.descriptor.properties, layer.descriptor.bounds);
        state.composed_layer_properties = composed_properties;
        state.text_lcd_allowed &=
            layer.descriptor.composition_mode != sui_scene::LayerCompositionMode::Effect;
        let inherited_state = state.resolved_state();
        let container = if let Some(reused) = self.translated_text_packets(layer, &inherited_state)
        {
            self.snapshot_commands_reused += layer.scene.commands().len();
            reused
        } else {
            self.build_container_snapshot(
                CompositionContainerId::Layer(layer.layer_id()),
                &layer.scene,
                viewport,
                state,
                snapshot,
                Some(layer.layer_id()),
                inherited_state.clip_stack.len(),
            )?
        };
        let clip_signature = normalized_clip_stack_signature(
            &inherited_state.clip_stack,
            Transform::translation_vector(layer.descriptor.bounds.origin.to_vector())
                .then(composed_properties.transform())
                .then(inherited_state.current_transform),
        );
        let children = container
            .items
            .iter()
            .filter_map(|item| match item {
                CompositionItem::Layer(layer_id) => Some(*layer_id),
                CompositionItem::Packet(_) => None,
            })
            .collect();

        Ok(LayerSnapshot {
            descriptor: layer.descriptor.clone(),
            composed_properties,
            parent: parent_layer,
            children,
            items: container.items,
            packet_ids: container.packet_ids,
            packets: container.packets,
            transform_node: inherited_state.transform_node,
            clip_node: inherited_state.clip_node,
            clip_signature,
            effect_node: inherited_state.effect_node,
        })
    }

    pub(crate) fn apply_command_to_traversal_state(
        &mut self,
        command: &SceneCommand,
        settings: Option<TextRenderSettings>,
        state: &mut CompositionTraversalState,
    ) {
        match command {
            SceneCommand::PushTransform { transform } => {
                let parent_world = state.current_transform;
                let parent_node = state.transform_node;
                // A new local coordinate system starts inside every layer
                // above it. Fold the inherited scale and translation into
                // world now, before any inner layer adds its own placement.
                let layer = state.composed_layer_properties;
                state
                    .transform_stack
                    .push((parent_world, parent_node, layer));
                let world = transform.then(layer.transform()).then(parent_world);
                state.composed_layer_properties = ComposedLayer {
                    opacity: layer.opacity,
                    ..Default::default()
                };
                state.current_transform = world;
                state.transform_node =
                    self.push_transform_node(Some(parent_node), *transform, world);
            }
            SceneCommand::PopTransform => {
                if let Some((world, node_id, layer)) = state.transform_stack.pop() {
                    state.current_transform = world;
                    state.transform_node = node_id;
                    state.composed_layer_properties = layer;
                }
            }
            SceneCommand::PushClip { .. } | SceneCommand::PushClipPath { .. } => {
                let resolve = |transform| match command {
                    SceneCommand::PushClip { rect } => {
                        ResolvedClipPrimitive::rect(*rect, transform)
                    }
                    SceneCommand::PushClipPath { path } => {
                        ResolvedClipPrimitive::path(path, transform)
                    }
                    _ => unreachable!(),
                };
                // A packet replays its own clips before composition. The
                // clip inherited by a nested layer is in window coordinates.
                let clip = resolve(state.current_transform);
                let layer = state.composed_layer_properties;
                let inherited = if layer.offset == Vector::ZERO && !layer.is_scaled() {
                    clip.clone()
                } else {
                    resolve(layer.transform().then(state.current_transform))
                };
                let parent = state
                    .clip_stack
                    .last()
                    .map(|(_, node_id)| *node_id)
                    .unwrap_or(ClipNodeId::ROOT);
                let node_id = self.push_clip_node(Some(parent), inherited);
                state.clip_stack.push((clip, node_id));
            }
            SceneCommand::PopClip => {
                let _ = state.clip_stack.pop();
            }
            SceneCommand::PushTextRenderPolicy { .. } => {
                state
                    .text_render_policy_stack
                    .push(state.text_render_policy);
                state.text_render_policy = Some(crate::text_policy::scoped_text_policy(
                    state.text_render_policy,
                    settings.expect("text scope"),
                ));
            }
            SceneCommand::PopTextRenderPolicy => {
                state.text_render_policy = state.text_render_policy_stack.pop().unwrap_or(None);
            }
            SceneCommand::Clear(_)
            | SceneCommand::FillRect { .. }
            | SceneCommand::StrokeRect { .. }
            | SceneCommand::FillPath { .. }
            | SceneCommand::StrokePath { .. }
            | SceneCommand::DrawText(_)
            | SceneCommand::DrawShapedText(_)
            | SceneCommand::DrawShapedTextWindow(_)
            | SceneCommand::DrawImage { .. }
            | SceneCommand::DrawImageQuad { .. }
            | SceneCommand::DrawShaderRect { .. }
            | SceneCommand::DrawCustomShader { .. }
            | SceneCommand::Layer(_)
            | SceneCommand::FillRoundedRect { .. }
            | SceneCommand::Label { .. } => {}
        }
    }

    fn apply_snapshot(
        &mut self,
        frame: &SceneFrame,
        mut snapshot: CompositorSnapshot,
        context: RasterContext,
        text_engine: &mut TextEngine,
        feather_width: f32,
        frame_stats: &mut RetainedCompositorFrameStats,
    ) -> Result<()> {
        // All reusable glyph pages must be marked live before rebuilding
        // even the first packet. Normalize and decide while walking them,
        // so the build pass has no second scene or atlas comparison.
        self.prepare_packets(
            &mut snapshot.root.packets,
            PacketCoordinateSpace::World,
            Vector::ZERO,
            Vector::ZERO,
            frame.scale_factor,
            context,
            text_engine,
        );
        for layer in snapshot.layers.values_mut() {
            let (origin, pixel_origin) = self.layer_packet_origins(layer);
            self.prepare_packets(
                &mut layer.packets,
                PacketCoordinateSpace::LayerLocal,
                origin,
                pixel_origin,
                frame.scale_factor,
                context,
                text_engine,
            );
        }
        let layer_translation_deltas = snapshot
            .layers
            .iter()
            .filter_map(|(layer_id, layer_snapshot)| {
                self.layers.get(layer_id).and_then(|previous| {
                    descriptor_translation_delta(&previous.descriptor, &layer_snapshot.descriptor)
                        .map(|delta| (*layer_id, delta))
                })
            })
            .collect::<FxHashMap<_, _>>();
        let mut packet_dirty_layers = FxHashSet::default();

        for update in &frame.layer_updates {
            if !snapshot.layers.contains_key(&update.layer_id) {
                continue;
            }

            match update.kind {
                SceneLayerUpdateKind::Content | SceneLayerUpdateKind::Resources => {
                    packet_dirty_layers.insert(update.layer_id);
                }
                SceneLayerUpdateKind::Transform
                    if !layer_translation_deltas.contains_key(&update.layer_id) =>
                {
                    packet_dirty_layers.insert(update.layer_id);
                }
                SceneLayerUpdateKind::Ordering
                | SceneLayerUpdateKind::Clip
                | SceneLayerUpdateKind::Effect
                | SceneLayerUpdateKind::Visibility
                | SceneLayerUpdateKind::Transform => {}
            }
        }

        if self.root.items != snapshot.root.items
            || self.root.packet_ids != snapshot.root.packet_ids
        {
            self.root.structure_version = self.root.structure_version.wrapping_add(1);
        }
        self.root.items = snapshot.root.items;
        self.root.packet_ids = snapshot.root.packet_ids;

        for packet in snapshot.root.packets {
            self.upsert_packet(
                frame,
                packet,
                PacketCoordinateSpace::World,
                context,
                text_engine,
                feather_width,
                frame_stats,
            )?;
        }

        self.layers
            .retain(|layer_id, _| snapshot.layers.contains_key(layer_id));

        for (layer_id, layer_snapshot) in snapshot.layers {
            let translation_delta = layer_translation_deltas.get(&layer_id).copied();
            let translated_only = translation_delta.is_some();
            let structure_changed = self.layers.get(&layer_id).is_none_or(|previous| {
                previous.parent != layer_snapshot.parent
                    || previous.children != layer_snapshot.children
                    || previous.items != layer_snapshot.items
                    || previous.packet_ids != layer_snapshot.packet_ids
                    || previous.transform_node != layer_snapshot.transform_node
                    || previous.clip_signature != layer_snapshot.clip_signature
                    || previous.effect_node != layer_snapshot.effect_node
                    || (!translated_only && previous.descriptor != layer_snapshot.descriptor)
            });

            let content_changed = packet_dirty_layers.contains(&layer_id)
                || self.layers.get(&layer_id).is_none_or(|previous| {
                    !translated_only
                        && previous.descriptor.bounds != layer_snapshot.descriptor.bounds
                });

            let previous = self.layers.get(&layer_id);
            let structure_version = previous
                .map_or(0, |old| old.structure_version)
                .wrapping_add(u64::from(structure_changed));
            let content_version = previous
                .map_or(0, |old| old.content_version)
                .wrapping_add(u64::from(content_changed));
            self.layers.insert(
                layer_id,
                RetainedLayer {
                    descriptor: layer_snapshot.descriptor,
                    composed_properties: layer_snapshot.composed_properties,
                    parent: layer_snapshot.parent,
                    children: layer_snapshot.children,
                    items: layer_snapshot.items,
                    packet_ids: layer_snapshot.packet_ids,
                    transform_node: layer_snapshot.transform_node,
                    clip_node: layer_snapshot.clip_node,
                    clip_signature: layer_snapshot.clip_signature,
                    effect_node: layer_snapshot.effect_node,
                    content_version,
                    structure_version,
                },
            );

            for packet in layer_snapshot.packets {
                self.upsert_packet(
                    frame,
                    packet,
                    PacketCoordinateSpace::LayerLocal,
                    context,
                    text_engine,
                    feather_width,
                    frame_stats,
                )?;
            }
        }

        // Packet IDs are dense per container. At this point all new
        // packets are installed, so only a surplus can contain stale IDs.
        let count = self.root.packet_ids.len()
            + self
                .layers
                .values()
                .map(|layer| layer.packet_ids.len())
                .sum::<usize>();
        if self.packets.len() != count {
            self.packets.retain(|id, _| {
                let ids = match id.container {
                    CompositionContainerId::Root => &self.root.packet_ids,
                    CompositionContainerId::Layer(layer) => {
                        let Some(layer) = self.layers.get(&layer) else {
                            return false;
                        };
                        &layer.packet_ids
                    }
                };
                ids.get(id.segment_index as usize) == Some(id)
            });
        }
        Ok(())
    }

    fn layer_packet_origins(&self, layer: &LayerSnapshot) -> (Vector, Vector) {
        let origin = layer.descriptor.bounds.origin.to_vector();
        let local_origin = layer
            .composed_properties
            .map_point(layer.descriptor.bounds.origin);
        let transform = self
            .transforms
            .get(&layer.transform_node)
            .map_or(Transform::IDENTITY, |node| node.world);
        (origin, transform.transform_point(local_origin).to_vector())
    }

    fn prepare_packets(
        &mut self,
        packets: &mut [PacketSnapshot],
        coordinate_space: PacketCoordinateSpace,
        origin: Vector,
        pixel_origin: Vector,
        scale: f32,
        context: RasterContext,
        engine: &mut TextEngine,
    ) {
        for packet in packets {
            let started = self.diagnostics_enabled.then(Instant::now);
            normalize_packet_snapshot_in_place(
                packet,
                coordinate_space,
                origin,
                pixel_origin,
                scale,
            );
            let ms = started.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
            let reason = match self.packets.get_mut(&packet.id) {
                Some(old) => old
                    .reuse(packet, coordinate_space, context, engine, scale)
                    .err(),
                None => Some(PacketRebuildReason::NewPacket),
            };
            packet.rebuild = reason.map(|reason| (reason, ms));
        }
    }

    fn upsert_packet(
        &mut self,
        frame: &SceneFrame,
        snapshot: PacketSnapshot,
        coordinate_space: PacketCoordinateSpace,
        raster_context: RasterContext,
        text_engine: &mut TextEngine,
        feather_width: f32,
        stats: &mut RetainedCompositorFrameStats,
    ) -> Result<()> {
        if let Some((reason, normalize_time_ms)) = snapshot.rebuild {
            let packet_build_started = self.diagnostics_enabled.then(Instant::now);
            let (draw_ops, diagnostics) = build_direct_packet_with_diagnostics(
                frame,
                &snapshot.scene,
                &snapshot.initial_state,
                text_engine,
                &mut self.path_cache,
                feather_width,
                self.diagnostics_enabled,
            )?;
            stats.record_packet_rebuild(reason);
            stats.record_packet_build_diagnostics(diagnostics, normalize_time_ms, 0.0);
            if let Some(started) = packet_build_started {
                let total_time_ms = started.elapsed().as_secs_f64() * 1000.0;
                stats.packet_build_count += 1;
                stats.packet_build_time_ms += total_time_ms;
                let (container_layer_id, owner_widget_id) = match snapshot.id.container {
                    CompositionContainerId::Root => (None, None),
                    CompositionContainerId::Layer(layer_id) => (
                        Some(layer_id.get()),
                        self.layers
                            .get(&layer_id)
                            .map(|layer| layer.descriptor.owner.get()),
                    ),
                };
                stats.consider_packet_build_hotspot(RetainedPacketBuildHotspot {
                    container_layer_id,
                    owner_widget_id,
                    segment_index: snapshot.id.segment_index,
                    total_time_ms,
                    scene_build_time_ms: diagnostics.scene_build_time_ms,
                    command_count: diagnostics.command_count,
                    text_command_count: diagnostics.text_command_count,
                    path_command_count: diagnostics.path_command_count,
                    rect_command_count: diagnostics.rect_command_count,
                    text_command_time_ms: diagnostics.text_command_time_ms,
                    path_command_time_ms: diagnostics.path_command_time_ms,
                    rect_command_time_ms: diagnostics.rect_command_time_ms,
                    text_sample: packet_text_sample(&snapshot.scene),
                });
            }
            self.packets.insert(
                snapshot.id,
                RetainedDirectPacket {
                    id: snapshot.id,
                    scene: snapshot.scene,
                    initial_state: snapshot.initial_state,
                    raster_context,
                    coordinate_space,
                    text_pages: draw_ops
                        .text_instances
                        .iter()
                        .fold(0, |mask, glyph| mask | (1 << glyph.atlas_page_slot())),
                    atlas_versions: std::array::from_fn(|slot| {
                        text_engine.atlas.slot_generation(slot).unwrap_or(0)
                    }),
                    draw_ops: Arc::new(draw_ops),
                    composed: Default::default(),
                    content_offset: Vector::ZERO,
                },
            );
        }

        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn compose_draw_ops(
        &self,
        viewport: Size,
        stats: &mut RetainedCompositorFrameStats,
    ) -> Result<DrawOpArena> {
        let mut draw_ops = DrawOpArena::default();
        for phase in [
            CompositionPhase::Normal,
            CompositionPhase::Overlay,
            CompositionPhase::Effect,
        ] {
            self.append_items_for_phase(&self.root.items, phase, &mut draw_ops, viewport, stats)?;
        }
        Ok(draw_ops)
    }

    pub(crate) fn compose_submission(
        &self,
        viewport: Size,
        surface_size: Size,
        stats: &mut RetainedCompositorFrameStats,
    ) -> Result<RetainedFrameSubmission> {
        let mut submission = RetainedFrameSubmission {
            fragments: Vec::new(),
        };
        for phase in [
            CompositionPhase::Normal,
            CompositionPhase::Overlay,
            CompositionPhase::Effect,
        ] {
            self.append_items_to_submission_for_phase(
                &self.root.items,
                phase,
                &mut submission,
                viewport,
                surface_size,
                stats,
            )?;
        }
        Ok(submission)
    }

    #[cfg(test)]
    pub(crate) fn append_items_for_phase(
        &self,
        items: &[CompositionItem],
        phase: CompositionPhase,
        draw_ops: &mut DrawOpArena,
        viewport: Size,
        stats: &mut RetainedCompositorFrameStats,
    ) -> Result<()> {
        for item in items {
            match item {
                CompositionItem::Packet(packet_id) => {
                    if let Some(packet) = self.packets.get(packet_id) {
                        if composition_phase_for_effect_node(
                            packet.initial_state.effect_node,
                            &self.effects,
                        ) != phase
                        {
                            continue;
                        }
                        let moved = Transform::translation_vector(packet.content_offset);
                        match packet.coordinate_space {
                            PacketCoordinateSpace::World
                                if packet.content_offset == Vector::ZERO =>
                            {
                                draw_ops.append_fragment(&packet.draw_ops);
                            }
                            PacketCoordinateSpace::World => {
                                draw_ops.append_transformed_fragment(
                                    &packet.draw_ops,
                                    moved,
                                    1.0,
                                    &[],
                                    viewport,
                                )?;
                            }
                            PacketCoordinateSpace::LayerLocal => {
                                let (transform, clip_stack, opacity) = match packet.id.container {
                                    CompositionContainerId::Root => {
                                        (Transform::IDENTITY, Vec::new(), 1.0)
                                    }
                                    CompositionContainerId::Layer(layer_id) => self
                                        .layers
                                        .get(&layer_id)
                                        .map(|layer| {
                                            let origin = layer.descriptor.bounds.origin.to_vector();
                                            let world = self
                                                .transforms
                                                .get(&layer.transform_node)
                                                .map_or(Transform::IDENTITY, |node| node.world);
                                            (
                                                Transform::translation_vector(origin)
                                                    .then(layer.composed_properties.transform())
                                                    .then(world),
                                                resolved_clip_primitives(
                                                    layer.clip_node,
                                                    &self.clips,
                                                ),
                                                layer.composed_properties.opacity,
                                            )
                                        })
                                        .unwrap_or((Transform::IDENTITY, Vec::new(), 1.0)),
                                };
                                draw_ops.append_transformed_fragment(
                                    &packet.draw_ops,
                                    moved.then(transform),
                                    opacity,
                                    &clip_stack,
                                    viewport,
                                )?;
                            }
                        }
                        stats.direct_packets += 1;
                    }
                }
                CompositionItem::Layer(layer_id) => {
                    if let Some(layer) = self.layers.get(layer_id) {
                        stats.visible_layers += 1;
                        self.append_items_for_phase(
                            &layer.items,
                            phase,
                            draw_ops,
                            viewport,
                            stats,
                        )?;
                    }
                }
            }
        }

        Ok(())
    }

    pub(crate) fn append_items_to_submission_for_phase(
        &self,
        items: &[CompositionItem],
        phase: CompositionPhase,
        submission: &mut RetainedFrameSubmission,
        viewport: Size,
        surface_size: Size,
        stats: &mut RetainedCompositorFrameStats,
    ) -> Result<()> {
        for item in items {
            match item {
                CompositionItem::Packet(packet_id) => {
                    if let Some(packet) = self.packets.get(packet_id) {
                        if composition_phase_for_effect_node(
                            packet.initial_state.effect_node,
                            &self.effects,
                        ) != phase
                        {
                            continue;
                        }
                        let (transform, clips, opacity) = match packet.coordinate_space {
                            PacketCoordinateSpace::World => (Transform::IDENTITY, Vec::new(), 1.0),
                            PacketCoordinateSpace::LayerLocal => match packet.id.container {
                                CompositionContainerId::Root => {
                                    (Transform::IDENTITY, Vec::new(), 1.0)
                                }
                                CompositionContainerId::Layer(layer_id) => self
                                    .layers
                                    .get(&layer_id)
                                    .map(|layer| {
                                        let origin = layer.descriptor.bounds.origin.to_vector();
                                        let world = self
                                            .transforms
                                            .get(&layer.transform_node)
                                            .map_or(Transform::IDENTITY, |node| node.world);
                                        (
                                            Transform::translation_vector(origin)
                                                .then(layer.composed_properties.transform())
                                                .then(world),
                                            resolved_clip_primitives(layer.clip_node, &self.clips),
                                            layer.composed_properties.opacity,
                                        )
                                    })
                                    .unwrap_or((Transform::IDENTITY, Vec::new(), 1.0)),
                            },
                        };
                        // Content that moved since the packet was built is
                        // drawn from where it now stands.
                        let transform = if packet.content_offset == Vector::ZERO {
                            transform
                        } else {
                            Transform::translation_vector(packet.content_offset).then(transform)
                        };
                        // Rectangular clips stay out of the composed geometry and
                        // become scissors at submission. A packet whose layer or
                        // content only moved then keeps its geometry and GPU
                        // buffers and is offset by the GPU instead of recomposed.
                        let rect_clip = rectangular_clip(&clips);
                        let key = CompositionKey {
                            transform,
                            clips: if rect_clip.is_some() {
                                Vec::new()
                            } else {
                                clips
                            },
                            opacity,
                            viewport,
                            surface_size,
                        };
                        let mut cached = packet.composed.borrow_mut();
                        let reuse = cached.as_ref().and_then(|cached| {
                            if cached.key == key {
                                Some(Vector::ZERO)
                            } else {
                                cached.translation_to(&key)
                            }
                        });
                        let translation = match reuse {
                            Some(translation) => translation,
                            None => {
                                *cached = Some(ComposedPacket::compose(&packet.draw_ops, key)?);
                                Vector::ZERO
                            }
                        };
                        let current = &cached.as_ref().expect("composed packet cached").draw_ops;
                        if !current.draw_ops.is_empty() {
                            submission.fragments.push(RetainedFrameFragment {
                                id: packet.id,
                                draw_ops: Arc::clone(current),
                                translation,
                                clip: rect_clip.flatten(),
                            });
                        }
                        stats.direct_packets += 1;
                    }
                }
                CompositionItem::Layer(layer_id) => {
                    if let Some(layer) = self.layers.get(layer_id) {
                        stats.visible_layers += 1;
                        self.append_items_to_submission_for_phase(
                            &layer.items,
                            phase,
                            submission,
                            viewport,
                            surface_size,
                            stats,
                        )?;
                    }
                }
            }
        }

        Ok(())
    }
}

pub(crate) fn push_composition_item(
    phase: CompositionPhase,
    item: CompositionItem,
    normal_items: &mut Vec<CompositionItem>,
    overlay_items: &mut Vec<CompositionItem>,
    effect_items: &mut Vec<CompositionItem>,
) {
    match phase {
        CompositionPhase::Normal => normal_items.push(item),
        CompositionPhase::Overlay => overlay_items.push(item),
        CompositionPhase::Effect => effect_items.push(item),
    }
}

#[derive(Default)]
struct PacketSegment<'a> {
    commands: Vec<&'a SceneCommand>,
    compositing: Vec<(usize, TextCompositing)>,
}

impl PacketSegment<'_> {
    fn clear(&mut self) {
        self.commands.clear();
        self.compositing.clear();
    }

    fn to_scene(&self) -> Scene {
        if self.compositing.is_empty() {
            return self.commands.iter().copied().cloned().collect();
        }
        let mut scene = Scene::new();
        let mut start = 0;
        for &(index, space) in &self.compositing {
            scene.extend(self.commands[start..index].iter().copied().cloned());
            let SceneCommand::PushTextRenderPolicy { policy } = self.commands[index] else {
                unreachable!("compositing belongs to a text scope");
            };
            scene.push_text_render_settings(policy.with_compositing(space));
            start = index + 1;
        }
        scene.extend(self.commands[start..].iter().copied().cloned());
        scene
    }
}

fn flush_container_segment(
    previous: &FxHashMap<RetainedPacketId, RetainedDirectPacket>,
    container: CompositionContainerId,
    result: &mut RootSnapshot,
    normal_items: &mut Vec<CompositionItem>,
    segment: &mut PacketSegment<'_>,
    segment_start: &mut Option<ResolvedRasterState>,
    inherited_clip_count: usize,
) {
    if !segment
        .commands
        .iter()
        .any(|command| command_has_draw_content(command))
    {
        segment.clear();
        *segment_start = None;
        return;
    }

    let initial_state = segment_start
        .take()
        .expect("segment state available before flush");
    let id = RetainedPacketId {
        container,
        segment_index: result.packets.len() as u32,
    };
    // A changing span often contains many identical packets. Compare the
    // selected commands before cloning paths or computing bounds. Only the
    // command storage is shared; the new raster state is always evaluated.
    let scene = match previous.get(&id) {
        Some(packet)
            if packet.scene.text_compositing_overrides() == segment.compositing
                && packet
                    .scene
                    .commands()
                    .iter()
                    .eq(segment.commands.iter().copied()) =>
        {
            packet.scene.clone()
        }
        _ => segment.to_scene(),
    };
    segment.clear();
    // Direct content is in the local normal phase. Its effect-node chain
    // still determines the global phase at submission.
    normal_items.push(CompositionItem::Packet(id));
    result.packet_ids.push(id);
    result.packets.push(PacketSnapshot {
        id,
        scene,
        initial_state,
        inherited_clip_count,
        commands_are_local: false,
        rebuild: None,
    });
}

pub(crate) fn composition_phase_for_effect_node(
    mut effect_node: EffectNodeId,
    effects: &FxHashMap<EffectNodeId, EffectNode>,
) -> CompositionPhase {
    let mut phase = CompositionPhase::Normal;

    while let Some(node) = effects.get(&effect_node) {
        phase = match (phase, node.composition_mode) {
            (CompositionPhase::Effect, _) | (_, sui_scene::LayerCompositionMode::Effect) => {
                CompositionPhase::Effect
            }
            (CompositionPhase::Overlay, _) | (_, sui_scene::LayerCompositionMode::Overlay) => {
                CompositionPhase::Overlay
            }
            _ => phase,
        };

        let Some(parent) = node.parent else {
            break;
        };
        effect_node = parent;
    }

    phase
}

pub(crate) fn composition_phase_for_mode(
    mode: sui_scene::LayerCompositionMode,
) -> CompositionPhase {
    match mode {
        sui_scene::LayerCompositionMode::Normal | sui_scene::LayerCompositionMode::Scroll => {
            CompositionPhase::Normal
        }
        sui_scene::LayerCompositionMode::Overlay => CompositionPhase::Overlay,
        sui_scene::LayerCompositionMode::Effect => CompositionPhase::Effect,
    }
}

pub(crate) fn resolved_clip_primitives(
    mut clip_node: ClipNodeId,
    clips: &FxHashMap<ClipNodeId, ClipNode>,
) -> Vec<ResolvedClipPrimitive> {
    let mut primitives = Vec::new();
    while clip_node != ClipNodeId::ROOT {
        let Some(node) = clips.get(&clip_node) else {
            break;
        };
        if let Some(primitive) = &node.primitive {
            primitives.push(primitive.clone());
        }
        clip_node = node.parent.unwrap_or(ClipNodeId::ROOT);
    }
    primitives.reverse();
    primitives
}

impl RetainedCompositorState {
    pub(crate) fn reset_property_trees(&mut self) {
        self.transforms.clear();
        self.clips.clear();
        self.effects.clear();
        self.transforms.insert(
            TransformNodeId::ROOT,
            TransformNode {
                id: TransformNodeId::ROOT,
                parent: None,
                local: Transform::IDENTITY,
                world: Transform::IDENTITY,
            },
        );
        self.clips.insert(
            ClipNodeId::ROOT,
            ClipNode {
                id: ClipNodeId::ROOT,
                parent: None,
                primitive: None,
            },
        );
        self.effects.insert(
            EffectNodeId::ROOT,
            EffectNode {
                id: EffectNodeId::ROOT,
                parent: None,
                composition_mode: sui_scene::LayerCompositionMode::Normal,
            },
        );
        self.next_transform_node = 1;
        self.next_clip_node = 1;
        self.next_effect_node = 1;
    }

    pub(crate) fn push_transform_node(
        &mut self,
        parent: Option<TransformNodeId>,
        local: Transform,
        world: Transform,
    ) -> TransformNodeId {
        let id = TransformNodeId(self.next_transform_node);
        self.next_transform_node += 1;
        self.transforms.insert(
            id,
            TransformNode {
                id,
                parent,
                local,
                world,
            },
        );
        id
    }

    pub(crate) fn push_clip_node(
        &mut self,
        parent: Option<ClipNodeId>,
        primitive: ResolvedClipPrimitive,
    ) -> ClipNodeId {
        let id = ClipNodeId(self.next_clip_node);
        self.next_clip_node += 1;
        self.clips.insert(
            id,
            ClipNode {
                id,
                parent,
                primitive: Some(primitive),
            },
        );
        id
    }

    pub(crate) fn push_effect_node(
        &mut self,
        parent: Option<EffectNodeId>,
        composition_mode: sui_scene::LayerCompositionMode,
    ) -> EffectNodeId {
        let id = EffectNodeId(self.next_effect_node);
        self.next_effect_node += 1;
        self.effects.insert(
            id,
            EffectNode {
                id,
                parent,
                composition_mode,
            },
        );
        id
    }
}

fn command_has_draw_content(command: &SceneCommand) -> bool {
    matches!(
        command,
        SceneCommand::Clear(_)
            | SceneCommand::FillRect { .. }
            | SceneCommand::StrokeRect { .. }
            | SceneCommand::FillPath { .. }
            | SceneCommand::StrokePath { .. }
            | SceneCommand::DrawText(_)
            | SceneCommand::DrawShapedText(_)
            | SceneCommand::DrawShapedTextWindow(_)
            | SceneCommand::DrawImage { .. }
            | SceneCommand::DrawImageQuad { .. }
            | SceneCommand::DrawShaderRect { .. }
            | SceneCommand::DrawCustomShader { .. }
            | SceneCommand::FillRoundedRect { .. }
            | SceneCommand::Label { .. }
    )
}

pub(crate) fn normalize_packet_snapshot_in_place(
    snapshot: &mut PacketSnapshot,
    coordinate_space: PacketCoordinateSpace,
    normalization_origin: Vector,
    pixel_snap_origin: Vector,
    raster_scale_factor: f32,
) {
    let has_text = snapshot.scene.commands().iter().any(|command| {
        matches!(
            command,
            SceneCommand::DrawText(_)
                | SceneCommand::DrawShapedText(_)
                | SceneCommand::DrawShapedTextWindow(_)
                | SceneCommand::Label { .. }
        )
    });
    if !has_text {
        // Discard unused backdrop metadata before a transform can copy its
        // shared region list; geometry-only packets never sample it.
        snapshot.initial_state.text_background = Default::default();
    }
    if has_text && coordinate_space == PacketCoordinateSpace::LayerLocal {
        let inverse = snapshot
            .initial_state
            .current_transform
            .inverse()
            .unwrap_or(Transform::IDENTITY);
        let presented_origin = inverse.transform_point(sui_core::Point::new(
            pixel_snap_origin.x,
            pixel_snap_origin.y,
        ));
        snapshot
            .initial_state
            .text_background
            .transform(inverse.then(Transform::translation(
                -presented_origin.x,
                -presented_origin.y,
            )));
    }
    if coordinate_space == PacketCoordinateSpace::LayerLocal {
        // Inherited clips are applied when composing the layer. Remove
        // them before translating local clips, avoiding a state clone.
        let clips = &mut snapshot.initial_state.clip_stack;
        clips.drain(0..snapshot.inherited_clip_count.min(clips.len()));
        if normalization_origin != Vector::ZERO {
            let delta = Vector::new(-normalization_origin.x, -normalization_origin.y);
            if !snapshot.commands_are_local {
                snapshot.scene.translate_in_parent_space(delta);
            }
            if !clips.is_empty() {
                *clips = std::mem::take(clips)
                    .into_iter()
                    .map(|clip| translate_resolved_clip_primitive(clip, delta))
                    .collect();
            }
        }
        snapshot.initial_state.clip_node = ClipNodeId::ROOT;
        let inherited = snapshot.initial_state.current_transform;
        snapshot.initial_state.stencil_rect_clips = (inherited.xy != 0. || inherited.yx != 0.)
            && snapshot
                .scene
                .commands()
                .iter()
                .any(|c| matches!(c, SceneCommand::PushClip { .. }));
        snapshot.initial_state.text_raster_transform = Transform::new(
            inherited.xx,
            inherited.yx,
            inherited.xy,
            inherited.yy,
            0.0,
            0.0,
        );
        snapshot.initial_state.current_transform = Transform::IDENTITY;
        snapshot.initial_state.transform_stack.clear();
        snapshot.initial_state.transform_node = TransformNodeId::ROOT;
        snapshot.initial_state.pixel_snap_offset =
            physical_pixel_phase(pixel_snap_origin, raster_scale_factor);
    }
    if has_text && let Some(bounds) = snapshot.scene.paint_bounds() {
        // Text only samples the backdrop under itself; a stationary backdrop
        // must not invalidate a packet that moves across it.
        snapshot
            .initial_state
            .text_background
            .restrict_to(bounds.inflate(1.0, 1.0));
    }
    if !has_text {
        // Text metadata must not invalidate retained geometry-only packets.
        snapshot.initial_state.text_background = Default::default();
        snapshot.initial_state.text_lcd_allowed = true;
        snapshot.initial_state.text_raster_transform = Transform::IDENTITY;
        snapshot.initial_state.pixel_snap_offset = Vector::ZERO;
    }
}

pub(crate) fn physical_pixel_phase(origin: Vector, raster_scale_factor: f32) -> Vector {
    if !raster_scale_factor.is_finite() || raster_scale_factor <= 0.0 {
        return Vector::ZERO;
    }

    let phase = |value: f32| {
        if value.is_finite() {
            value - ((value * raster_scale_factor).floor() / raster_scale_factor)
        } else {
            0.0
        }
    };
    Vector::new(phase(origin.x), phase(origin.y))
}

pub(crate) fn packet_text_sample(scene: &Scene) -> Option<String> {
    for command in scene.commands() {
        let text = match command {
            SceneCommand::Label { text, .. } => Some(text.as_str()),
            SceneCommand::DrawText(run) => Some(run.text.as_str()),
            _ => None,
        };
        if let Some(text) = text {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let mut excerpt = trimmed.chars().take(64).collect::<String>();
                if trimmed.chars().count() > 64 {
                    excerpt.push_str("...");
                }
                return Some(excerpt);
            }
        }
    }
    None
}

/// Map a clip into another layer's coordinate space.
pub(crate) fn transform_resolved_clip_primitive(
    primitive: ResolvedClipPrimitive,
    transform: Transform,
) -> ResolvedClipPrimitive {
    match primitive {
        ResolvedClipPrimitive::Rect(rect) => ResolvedClipPrimitive::rect(rect, transform),
        ResolvedClipPrimitive::Path { path, .. } => ResolvedClipPrimitive::path(&path, transform),
    }
}

pub(crate) fn translate_resolved_clip_primitive(
    primitive: ResolvedClipPrimitive,
    delta: Vector,
) -> ResolvedClipPrimitive {
    match primitive {
        ResolvedClipPrimitive::Rect(rect) => ResolvedClipPrimitive::Rect(rect.translate(delta)),
        ResolvedClipPrimitive::Path { path, bounds, .. } => {
            let translated_path = transform_scene_path(&path, Transform::translation_vector(delta));
            let translated_bounds = bounds.translate(delta);
            ResolvedClipPrimitive::Path {
                signature: hash_path(&translated_path, Transform::IDENTITY),
                path: translated_path,
                bounds: translated_bounds,
            }
        }
    }
}

pub(crate) fn descriptor_translation_delta(
    previous: &sui_scene::SceneLayerDescriptor,
    current: &sui_scene::SceneLayerDescriptor,
) -> Option<Vector> {
    if previous.id != current.id
        || previous.owner != current.owner
        || previous.composition_mode != current.composition_mode
        || previous.bounds.size != current.bounds.size
        || previous.content_bounds.size != current.content_bounds.size
        || previous.paint_bounds.size != current.paint_bounds.size
    {
        return None;
    }

    let bounds_delta = current.bounds.origin - previous.bounds.origin;
    let content_delta = current.content_bounds.origin - previous.content_bounds.origin;
    let paint_delta = current.paint_bounds.origin - previous.paint_bounds.origin;
    if bounds_delta != content_delta || bounds_delta != paint_delta {
        return None;
    }

    Some(bounds_delta + (current.properties.translation - previous.properties.translation))
}

#[cfg(test)]
pub(crate) fn packet_signature(
    scene: &Scene,
    initial_state: &ResolvedRasterState,
    viewport: Size,
    surface_size: Size,
    feather_width: f32,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    scene.commands().len().hash(&mut hasher);
    hash_scene(scene, &mut hasher);
    initial_state.signature().hash(&mut hasher);
    viewport.width.to_bits().hash(&mut hasher);
    viewport.height.to_bits().hash(&mut hasher);
    surface_size.width.to_bits().hash(&mut hasher);
    surface_size.height.to_bits().hash(&mut hasher);
    feather_width.to_bits().hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
pub(crate) fn hash_scene(scene: &Scene, hasher: &mut DefaultHasher) {
    scene.text_compositing_overrides().hash(hasher);
    for command in scene.commands() {
        hash_scene_command(command, hasher);
    }
}

#[cfg(test)]
pub(crate) fn hash_scene_command(command: &SceneCommand, hasher: &mut DefaultHasher) {
    match command {
        SceneCommand::Clear(color) => {
            0u8.hash(hasher);
            hash_color(*color, hasher);
        }
        SceneCommand::FillRect { rect, brush } => {
            1u8.hash(hasher);
            hash_rect(hasher, *rect);
            hash_brush(brush, hasher);
        }
        SceneCommand::StrokeRect {
            rect,
            brush,
            stroke,
        } => {
            2u8.hash(hasher);
            hash_rect(hasher, *rect);
            hash_brush(brush, hasher);
            stroke.width.to_bits().hash(hasher);
            stroke.cap.hash(hasher);
            stroke.join.hash(hasher);
        }
        SceneCommand::FillPath { path, brush } => {
            3u8.hash(hasher);
            hash_path(path, Transform::IDENTITY).hash(hasher);
            hash_brush(brush, hasher);
        }
        SceneCommand::StrokePath {
            path,
            brush,
            stroke,
        } => {
            4u8.hash(hasher);
            hash_path(path, Transform::IDENTITY).hash(hasher);
            hash_brush(brush, hasher);
            stroke.width.to_bits().hash(hasher);
            stroke.cap.hash(hasher);
            stroke.join.hash(hasher);
        }
        SceneCommand::DrawText(text) => {
            5u8.hash(hasher);
            hash_rect(hasher, text.rect);
            text.text.hash(hasher);
            hash_text_style(&text.style, hasher);
        }
        SceneCommand::DrawShapedText(text) => {
            6u8.hash(hasher);
            hash_point(hasher, text.origin);
            text.layout_handle.get().hash(hasher);
            text.layout_version.get().hash(hasher);
            hash_rect(hasher, text.bounds);
            hash_optional_color(text.color_override, hasher);
        }
        SceneCommand::DrawShapedTextWindow(text) => {
            15u8.hash(hasher);
            hash_point(hasher, text.origin);
            text.layout_handle.get().hash(hasher);
            text.layout_version.get().hash(hasher);
            text.line_range.start.hash(hasher);
            text.line_range.end.hash(hasher);
            hash_rect(hasher, text.bounds);
            hash_optional_color(text.color_override, hasher);
        }
        SceneCommand::DrawImage { rect, source } => {
            7u8.hash(hasher);
            hash_rect(hasher, *rect);
            source.image.get().hash(hasher);
            source.sampling.hash(hasher);
            source.pixel_snap.hash(hasher);
            source
                .source_rect
                .map(|rect| {
                    1u8.hash(hasher);
                    hash_rect(hasher, rect);
                })
                .unwrap_or_else(|| 0u8.hash(hasher));
            source
                .tint
                .map(|color| {
                    1u8.hash(hasher);
                    hash_color(color, hasher);
                })
                .unwrap_or_else(|| 0u8.hash(hasher));
        }
        SceneCommand::DrawImageQuad { points, source } => {
            17u8.hash(hasher);
            for point in points {
                hash_point(hasher, *point);
            }
            source.image.get().hash(hasher);
            source.sampling.hash(hasher);
            source.pixel_snap.hash(hasher);
            source
                .source_rect
                .map(|rect| {
                    1u8.hash(hasher);
                    hash_rect(hasher, rect);
                })
                .unwrap_or_else(|| 0u8.hash(hasher));
            source
                .tint
                .map(|color| {
                    1u8.hash(hasher);
                    hash_color(color, hasher);
                })
                .unwrap_or_else(|| 0u8.hash(hasher));
        }
        SceneCommand::DrawCustomShader {
            rect,
            shader,
            input,
        } => {
            21u8.hash(hasher);
            hash_rect(hasher, *rect);
            shader.source().hash(hasher);
            for (name, value) in shader.uniforms() {
                use sui_scene::ShaderUniform::*;
                name.hash(hasher);
                std::mem::discriminant(value).hash(hasher);
                let values: &[f32] = match value {
                    Float(x) => std::slice::from_ref(x),
                    Vec2(v) => v,
                    Vec3(v) => v,
                    Vec4(v) => v,
                };
                for x in values {
                    x.to_bits().hash(hasher);
                }
            }
            shader.textures().hash(hasher);
            if let Some(scene) = input {
                hash_scene(scene, hasher);
            }
        }
        SceneCommand::DrawShaderRect { rect, shader } => {
            16u8.hash(hasher);
            hash_rect(hasher, *rect);
            hash_widget_shader(shader, hasher);
        }
        SceneCommand::PushClip { rect } => {
            8u8.hash(hasher);
            hash_rect(hasher, *rect);
        }
        SceneCommand::PushClipPath { path } => {
            9u8.hash(hasher);
            hash_path(path, Transform::IDENTITY).hash(hasher);
        }
        SceneCommand::PopClip => {
            10u8.hash(hasher);
        }
        SceneCommand::PushTransform { transform } => {
            11u8.hash(hasher);
            hash_transform(hasher, *transform);
        }
        SceneCommand::PopTransform => {
            12u8.hash(hasher);
        }
        SceneCommand::PushTextRenderPolicy { policy } => {
            19u8.hash(hasher);
            hash_text_render_policy(*policy, hasher);
        }
        SceneCommand::PopTextRenderPolicy => {
            20u8.hash(hasher);
        }
        SceneCommand::Layer(layer) => {
            13u8.hash(hasher);
            layer.layer_id().get().hash(hasher);
        }
        SceneCommand::Label { rect, text, color } => {
            14u8.hash(hasher);
            hash_rect(hasher, *rect);
            text.hash(hasher);
            hash_color(*color, hasher);
        }
        SceneCommand::FillRoundedRect {
            rect,
            radii,
            brush,
            border,
            shadow,
        } => {
            18u8.hash(hasher);
            hash_rect(hasher, *rect);
            for radius in radii {
                radius.to_bits().hash(hasher);
            }
            hash_brush(brush, hasher);
            match border {
                Some(border) => {
                    1u8.hash(hasher);
                    border.width.to_bits().hash(hasher);
                    hash_color(border.color, hasher);
                }
                None => 0u8.hash(hasher),
            }
            match shadow {
                Some(shadow) => {
                    1u8.hash(hasher);
                    shadow.offset_x.to_bits().hash(hasher);
                    shadow.offset_y.to_bits().hash(hasher);
                    shadow.blur.to_bits().hash(hasher);
                    shadow.spread.to_bits().hash(hasher);
                    hash_color(shadow.color, hasher);
                    shadow.placement.hash(hasher);
                }
                None => 0u8.hash(hasher),
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn hash_widget_shader(shader: &sui_scene::WidgetShader, hasher: &mut DefaultHasher) {
    match shader {
        sui_scene::WidgetShader::DotGrid {
            origin,
            axis,
            radius,
            color,
        } => {
            7u8.hash(hasher);
            for component in [origin.x, origin.y, axis.x, axis.y, *radius] {
                component.to_bits().hash(hasher);
            }
            hash_color(*color, hasher);
            hash_color_space(color.space, hasher);
        }
        sui_scene::WidgetShader::ColorWheel => {
            0u8.hash(hasher);
        }
        sui_scene::WidgetShader::ColorPickerHueBar => {
            1u8.hash(hasher);
        }
        sui_scene::WidgetShader::ColorPickerSaturationValuePlane {
            color_space,
            hue,
            max_value,
        } => {
            2u8.hash(hasher);
            hash_color_space(*color_space, hasher);
            hue.to_bits().hash(hasher);
            max_value.to_bits().hash(hasher);
        }
        sui_scene::WidgetShader::ColorPickerSaturationBar {
            color_space,
            hue,
            value,
        } => {
            3u8.hash(hasher);
            hash_color_space(*color_space, hasher);
            hue.to_bits().hash(hasher);
            value.to_bits().hash(hasher);
        }
        sui_scene::WidgetShader::ColorPickerValueBar {
            color_space,
            hue,
            saturation,
            max_value,
        } => {
            4u8.hash(hasher);
            hash_color_space(*color_space, hasher);
            hue.to_bits().hash(hasher);
            saturation.to_bits().hash(hasher);
            max_value.to_bits().hash(hasher);
        }
        sui_scene::WidgetShader::ColorPickerAlphaBar { color } => {
            5u8.hash(hasher);
            hash_color(*color, hasher);
            hash_color_space(color.space, hasher);
        }
        sui_scene::WidgetShader::ColorPickerRgbChannelBar {
            color,
            channel,
            max_value,
        } => {
            6u8.hash(hasher);
            hash_color(*color, hasher);
            hash_color_space(color.space, hasher);
            channel.hash(hasher);
            max_value.to_bits().hash(hasher);
        }
    }
}

#[cfg(test)]
pub(crate) fn hash_text_render_policy(
    policy: sui_scene::TextRenderPolicy,
    hasher: &mut DefaultHasher,
) {
    match policy.render_mode {
        Some(sui_scene::TextRenderMode::Grayscale) => {
            1u8.hash(hasher);
        }
        Some(sui_scene::TextRenderMode::LcdSubpixel) => {
            2u8.hash(hasher);
        }
        None => 0u8.hash(hasher),
    }

    match policy.subpixel_order {
        Some(sui_scene::TextSubpixelOrder::None) => {
            1u8.hash(hasher);
        }
        Some(sui_scene::TextSubpixelOrder::Rgb) => {
            2u8.hash(hasher);
        }
        Some(sui_scene::TextSubpixelOrder::Bgr) => {
            3u8.hash(hasher);
        }
        None => 0u8.hash(hasher),
    }

    match policy.hinting {
        Some(sui_scene::TextRenderHinting::None) => {
            1u8.hash(hasher);
        }
        Some(sui_scene::TextRenderHinting::Slight { max_ppem }) => {
            2u8.hash(hasher);
            max_ppem.to_bits().hash(hasher);
        }
        None => 0u8.hash(hasher),
    }

    match policy.stem_darkening {
        Some(sui_scene::TextRenderStemDarkening::None) => {
            1u8.hash(hasher);
        }
        Some(sui_scene::TextRenderStemDarkening::Enabled { max_ppem, amount }) => {
            2u8.hash(hasher);
            max_ppem.to_bits().hash(hasher);
            amount.to_bits().hash(hasher);
        }
        None => 0u8.hash(hasher),
    }

    match policy.coverage_policy {
        Some(sui_scene::TextRenderCoveragePolicy::Perceptual) => {
            1u8.hash(hasher);
        }
        Some(sui_scene::TextRenderCoveragePolicy::Linear) => {
            2u8.hash(hasher);
        }
        Some(sui_scene::TextRenderCoveragePolicy::Gamma(gamma)) => {
            3u8.hash(hasher);
            gamma.to_bits().hash(hasher);
        }
        Some(sui_scene::TextRenderCoveragePolicy::CoverageBoost(amount)) => {
            4u8.hash(hasher);
            amount.to_bits().hash(hasher);
        }
        Some(sui_scene::TextRenderCoveragePolicy::TwoCoverageMinusCoverageSq) => {
            5u8.hash(hasher);
        }
        None => 0u8.hash(hasher),
    }
}

#[cfg(test)]
pub(crate) fn hash_brush(brush: &Brush, hasher: &mut DefaultHasher) {
    match brush {
        Brush::Solid(color) => {
            0u8.hash(hasher);
            hash_color(*color, hasher);
        }
        Brush::LinearGradient { start, end, stops } => {
            1u8.hash(hasher);
            start.x.to_bits().hash(hasher);
            start.y.to_bits().hash(hasher);
            end.x.to_bits().hash(hasher);
            end.y.to_bits().hash(hasher);
            (stops.len() as u32).hash(hasher);
            for stop in stops {
                stop.offset.to_bits().hash(hasher);
                hash_color(stop.color, hasher);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn hash_color(color: Color, hasher: &mut DefaultHasher) {
    color.red.to_bits().hash(hasher);
    color.green.to_bits().hash(hasher);
    color.blue.to_bits().hash(hasher);
    color.alpha.to_bits().hash(hasher);
}

#[cfg(test)]
pub(crate) fn hash_optional_color(color: Option<Color>, hasher: &mut DefaultHasher) {
    match color {
        Some(color) => {
            1u8.hash(hasher);
            hash_color(color, hasher);
            hash_color_space(color.space, hasher);
        }
        None => 0u8.hash(hasher),
    }
}

#[cfg(test)]
pub(crate) fn hash_color_space(space: ColorSpace, hasher: &mut DefaultHasher) {
    (match space {
        ColorSpace::Srgb => 0u8,
        ColorSpace::LinearSrgb => 1u8,
        ColorSpace::DisplayP3 => 2u8,
        ColorSpace::LinearDisplayP3 => 3u8,
    })
    .hash(hasher);
}

#[cfg(test)]
pub(crate) fn hash_text_style(style: &TextStyle, hasher: &mut DefaultHasher) {
    style.font.map(|font| font.get()).hash(hasher);
    style.font_size.to_bits().hash(hasher);
    style.line_height.to_bits().hash(hasher);
    hash_color(style.color, hasher);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;

    use sui_core::{Rect, Size, Vector, WidgetId, WindowId};
    use sui_scene::{
        ImageRegistry, LayerCompositionMode, SceneFrame, SceneLayerUpdate, SceneLayerUpdateKind,
    };
    use sui_text::{FontRegistry, TextLayoutRegistry};

    #[test]
    fn changed_span_reuses_only_matching_packets_from_a_fresh_scene() {
        let make = |last: Color| {
            let mut frame = SceneFrame::new(WindowId::new(27), Size::new(100.0, 100.0));
            for (i, color) in [Color::BLACK, Color::WHITE, last].into_iter().enumerate() {
                frame.scene.push(SceneCommand::FillRect {
                    rect: Rect::new(1.0, i as f32 * 10.0, 20.0, 8.0),
                    brush: color.into(),
                });
            }
            frame
        };
        let mut compositor = RetainedCompositorState {
            packet_draw_limit: 2,
            ..Default::default()
        };
        let mut text = TextEngine::new().unwrap();
        compositor
            .prepare_frame(&make(Color::BLACK), &mut text, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let snapshot = compositor
            .build_snapshot(&make(Color::WHITE), DEFAULT_FEATHER_WIDTH, false)
            .unwrap();
        let packets = &snapshot.root.packets;
        assert_eq!(packets.len(), 2);
        let shares = |packet: &PacketSnapshot| {
            packet
                .scene
                .shares_commands_with(&compositor.packets[&packet.id].scene)
        };
        assert!(shares(&packets[0]));
        assert!(!shares(&packets[1]));
        assert_eq!(
            packets[1].scene.paint_bounds(),
            Some(Rect::new(1.0, 20.0, 20.0, 8.0))
        );
    }

    #[test]
    fn hidden_label_runs_stop_before_visible_and_unresolved_commands() {
        use sui_text::{ShapedText, TextSystem};
        let system = TextSystem::new();
        let layout = system
            .layout_label_persistent("moving row", &TextStyle::default(), &FontRegistry::new())
            .unwrap();
        let mut frame = SceneFrame::new(WindowId::new(94), Size::new(120.0, 50.0));
        frame.text_layout_registry = system.text_layout_registry();
        let label = |y| SceneCommand::DrawShapedText(ShapedText::new(Point::new(0.0, y), &layout));
        frame
            .scene
            .extend([label(-80.0), label(-100.0), label(2.0), label(90.0)]);
        let mut compositor = RetainedCompositorState::default();
        for _ in 0..2 {
            let snapshot = compositor
                .build_snapshot(&frame, DEFAULT_FEATHER_WIDTH, false)
                .unwrap();
            assert_eq!(snapshot.root.packets.len(), 1);
            assert_eq!(snapshot.root.packets[0].scene.commands(), &[label(2.0)]);
        }
        assert_eq!(compositor.snapshot_commands_reused, 4);
        let mut missing = ShapedText::new(Point::new(0.0, 200.0), &layout);
        missing.layout_handle = sui_text::TextLayoutHandle::new(missing.layout_handle.get() ^ 1);
        frame.scene.push(SceneCommand::DrawShapedText(missing));
        let mut engine = TextEngine::new().unwrap();
        let error = compositor
            .prepare_frame(&frame, &mut engine, DEFAULT_FEATHER_WIDTH)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("is not available in the frame registry")
        );
    }

    #[test]
    fn hidden_nested_text_respects_the_local_viewport_and_the_live_registry() {
        use sui_text::{ShapedText, TextSystem};
        let text = TextSystem::new();
        let layout = text
            .layout_label_persistent(
                "a clipped paragraph",
                &TextStyle::default(),
                &FontRegistry::new(),
            )
            .unwrap();
        let bounds = Rect::new(0.0, 0.0, 200.0, 80.0);
        let paragraph = Rect::new(0.0, 240.0, 180.0, 40.0);
        for layered in [false, true] {
            let mut frame = SceneFrame::new(WindowId::new(95), bounds.size);
            frame.text_layout_registry = text.text_layout_registry();
            let mut content = Scene::new();
            content.push(SceneCommand::PushClip { rect: bounds });
            content.push(SceneCommand::PushClip { rect: paragraph });
            content.push(SceneCommand::DrawShapedText(ShapedText::new(
                paragraph.origin,
                &layout,
            )));
            content.push(SceneCommand::PopClip);
            content.push(SceneCommand::PopClip);
            if layered {
                frame.scene.push(SceneCommand::Layer(SceneLayer::new(
                    WidgetId::new(8),
                    bounds,
                    content,
                )));
            } else {
                frame.scene = content;
            }
            let mut compositor = RetainedCompositorState::default();
            let mut count = |frame: &SceneFrame| {
                let snapshot = compositor
                    .build_snapshot(frame, DEFAULT_FEATHER_WIDTH, false)
                    .unwrap();
                snapshot.root.packets.len()
                    + snapshot
                        .layers
                        .values()
                        .map(|layer| layer.packets.len())
                        .sum::<usize>()
            };
            assert_eq!(count(&frame), 0);
            assert_eq!(count(&frame), 0);
            // Missing handles must reach ordinary validation, even on a
            // hit in the snapshot cache for otherwise identical commands.
            frame.text_layout_registry = Arc::default();
            assert_eq!(count(&frame), 1);
        }
    }

    #[test]
    fn packet_pruning_follows_container_membership_across_replacements() {
        let mut compositor = RetainedCompositorState {
            packet_draw_limit: 1,
            ..Default::default()
        };
        let mut engine = TextEngine::new().unwrap();
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        for (root_count, layer_count, owner) in
            [(3, 1, 4), (1, 3, 4), (1, 3, 5), (0, 0, 5), (2, 0, 5)]
        {
            let mut frame = SceneFrame::new(WindowId::new(92), bounds.size);
            let mut layer = Scene::new();
            for (target, count) in [(&mut frame.scene, root_count), (&mut layer, layer_count)] {
                for _ in 0..count {
                    target.push(SceneCommand::FillRect {
                        rect: bounds,
                        brush: Color::BLACK.into(),
                    });
                }
            }
            if layer_count > 0 {
                frame.scene.push(SceneCommand::Layer(SceneLayer::new(
                    WidgetId::new(owner),
                    bounds,
                    layer,
                )));
            }
            compositor
                .prepare_frame(&frame, &mut engine, DEFAULT_FEATHER_WIDTH)
                .unwrap();
            assert_eq!(compositor.packets.len(), root_count + layer_count);
            for id in compositor.root.packet_ids.iter().chain(
                compositor
                    .layers
                    .values()
                    .flat_map(|layer| &layer.packet_ids),
            ) {
                assert!(compositor.packets.contains_key(id));
            }
        }
    }

    #[test]
    fn layer_text_culling_respects_local_clips_and_registry_changes() {
        use sui_text::{ShapedText, TextSystem};
        let text = TextSystem::new();
        let layout = text
            .layout_label_persistent("moving text", &TextStyle::default(), &FontRegistry::new())
            .unwrap();
        let viewport = Rect::new(0.0, 0.0, 180.0, 60.0);
        let make = |local: bool, transformed: bool, y: f32| {
            let mut frame = SceneFrame::new(WindowId::new(90), viewport.size);
            frame.text_layout_registry = text.text_layout_registry();
            frame.scene.push(SceneCommand::PushClip { rect: viewport });
            let mut layer = Scene::new();
            if local {
                layer.push(SceneCommand::PushClip { rect: viewport });
            }
            if transformed {
                layer.push(SceneCommand::PushTransform {
                    transform: Transform::translation(0.0, -y),
                });
            }
            layer.push(SceneCommand::DrawShapedText(ShapedText::new(
                Point::new(0.0, y),
                &layout,
            )));
            if transformed {
                layer.push(SceneCommand::PopTransform);
            }
            if local {
                layer.push(SceneCommand::PopClip);
            }
            frame.scene.push(SceneCommand::Layer(SceneLayer::new(
                WidgetId::new(42),
                viewport,
                layer,
            )));
            frame.scene.push(SceneCommand::PopClip);
            frame
        };
        let mut compositor = RetainedCompositorState::default();
        let mut packets = |frame: &SceneFrame| {
            let snapshot = compositor
                .build_snapshot(frame, DEFAULT_FEATHER_WIDTH, false)
                .unwrap();
            snapshot.layers.values().next().unwrap().packets.len()
        };
        let mut clipped = make(true, false, 150.0);
        assert_eq!(packets(&clipped), 0);
        assert_eq!(packets(&clipped), 0);
        // An invalid handle must reach normal renderer validation even
        // when the preceding snapshot culled the same command.
        clipped.text_layout_registry = Arc::default();
        assert_eq!(packets(&clipped), 1);
        assert_eq!(packets(&make(true, false, 10.0)), 1);
        assert_eq!(packets(&make(false, false, 150.0)), 1);
        assert_eq!(packets(&make(true, true, 150.0)), 1);
    }

    #[test]
    fn root_visibility_tracks_resizes_and_keeps_transformed_and_layer_content() {
        let mut frame = SceneFrame::new(WindowId::new(28), Size::new(80.0, 60.0));
        let outside = Rect::new(4.0, 128.0, 30.0, 20.0);
        let fill = || SceneCommand::FillPath {
            path: ScenePath::rounded_rect(outside, 4.0),
            brush: Color::WHITE.into(),
        };
        frame.scene.push(fill());
        let mut compositor = RetainedCompositorState::default();
        let snapshot = compositor
            .build_snapshot(&frame, DEFAULT_FEATHER_WIDTH, false)
            .unwrap();
        assert!(snapshot.root.packets.is_empty());
        frame.viewport.height = 160.0;
        frame.surface_size = frame.viewport;
        let snapshot = compositor
            .build_snapshot(&frame, DEFAULT_FEATHER_WIDTH, false)
            .unwrap();
        assert_eq!(snapshot.root.packets.len(), 1);
        frame.viewport.height = 60.0;
        frame.surface_size = frame.viewport;
        frame.scene.push(SceneCommand::PushTransform {
            transform: Transform::translation(0.0, -120.0),
        });
        frame.scene.push(fill());
        frame.scene.push(SceneCommand::PopTransform);
        let mut layer = Scene::new();
        layer.push(fill());
        frame.scene.push(SceneCommand::Layer(SceneLayer::new(
            WidgetId::new(123),
            outside,
            layer,
        )));
        let snapshot = compositor
            .build_snapshot(&frame, DEFAULT_FEATHER_WIDTH, false)
            .unwrap();
        assert_eq!(snapshot.root.packets.len(), 1);
        assert_eq!(snapshot.root.packets[0].scene.commands().len(), 3);
        assert_eq!(snapshot.layers.values().next().unwrap().packets.len(), 1);
    }

    fn build_layer_frame(
        descriptor: sui_scene::SceneLayerDescriptor,
        update_kind: SceneLayerUpdateKind,
    ) -> SceneFrame {
        let bounds = descriptor.bounds;
        let mut layer_scene = Scene::new();
        layer_scene.push(SceneCommand::FillRect {
            rect: bounds,
            brush: Color::rgba(0.82, 0.36, 0.18, 1.0).into(),
        });

        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            descriptor.clone(),
            layer_scene,
        )));

        SceneFrame {
            window_id: WindowId::new(24),
            viewport: Size::new(160.0, 80.0),
            surface_size: Size::new(160.0, 80.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![SceneLayerUpdate::from_descriptor(update_kind, descriptor)],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        }
    }

    fn build_nested_layer_frame(
        parent_descriptor: sui_scene::SceneLayerDescriptor,
        child_descriptor: sui_scene::SceneLayerDescriptor,
        layer_updates: Vec<SceneLayerUpdate>,
    ) -> SceneFrame {
        let mut child_scene = Scene::new();
        child_scene.push(SceneCommand::FillRect {
            rect: child_descriptor.bounds,
            brush: Color::rgba(0.82, 0.36, 0.18, 1.0).into(),
        });

        let mut parent_scene = Scene::new();
        parent_scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            child_descriptor,
            child_scene,
        )));

        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            parent_descriptor,
            parent_scene,
        )));

        SceneFrame {
            window_id: WindowId::new(25),
            viewport: Size::new(160.0, 80.0),
            surface_size: Size::new(160.0, 80.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates,
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        }
    }

    fn layer_packet_signature(compositor: &RetainedCompositorState, layer_id: WidgetId) -> u64 {
        let container = CompositionContainerId::Layer(SceneLayerId::from_widget(layer_id));
        let packet = compositor
            .packets
            .values()
            .find(|packet| packet.id.container == container)
            .expect("retained packet for layer");
        packet_signature(
            &packet.scene,
            &packet.initial_state,
            compositor.viewport,
            compositor.surface_size,
            f32::from_bits(compositor.feather_width_bits),
        )
    }

    fn layer_clip_rects(compositor: &RetainedCompositorState, layer_id: WidgetId) -> Vec<Rect> {
        let layer = compositor
            .layers
            .get(&SceneLayerId::from_widget(layer_id))
            .expect("retained layer present");
        resolved_clip_primitives(layer.clip_node, &compositor.clips)
            .into_iter()
            .filter_map(|clip| match clip {
                ResolvedClipPrimitive::Rect(rect) => Some(rect),
                ResolvedClipPrimitive::Path { .. } => None,
            })
            .collect()
    }

    #[test]
    fn layer_local_packets_preserve_internal_clips_after_child_layer_split() {
        let scroll_id = WidgetId::new(62);
        let child_id = WidgetId::new(63);
        let scroll_bounds = Rect::new(0.0, 0.0, 200.0, 160.0);
        let internal_clip = Rect::new(20.0, 24.0, 120.0, 80.0);
        let scroll_descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(scroll_id),
            scroll_id,
            scroll_bounds,
        )
        .with_content_bounds(scroll_bounds)
        .with_paint_bounds(scroll_bounds)
        .with_composition_mode(LayerCompositionMode::Scroll);
        let child_descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(child_id),
            child_id,
            Rect::new(32.0, 36.0, 48.0, 36.0),
        )
        .with_content_bounds(Rect::new(32.0, 36.0, 48.0, 36.0))
        .with_paint_bounds(Rect::new(32.0, 36.0, 48.0, 36.0));

        let mut child_scene = Scene::new();
        child_scene.push(SceneCommand::FillRect {
            rect: Rect::new(32.0, 36.0, 48.0, 36.0),
            brush: Color::rgba(0.18, 0.54, 0.82, 1.0).into(),
        });

        let mut scroll_scene = Scene::new();
        scroll_scene.push(SceneCommand::PushClip {
            rect: internal_clip,
        });
        scroll_scene.push(SceneCommand::FillRect {
            rect: Rect::new(28.0, 36.0, 52.0, 20.0),
            brush: Color::rgba(0.86, 0.92, 0.98, 1.0).into(),
        });
        scroll_scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            child_descriptor.clone(),
            child_scene,
        )));
        scroll_scene.push(SceneCommand::FillRect {
            rect: Rect::new(28.0, 12.0, 96.0, 40.0),
            brush: Color::rgba(0.17, 0.21, 0.29, 1.0).into(),
        });
        scroll_scene.push(SceneCommand::PopClip);

        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            scroll_descriptor.clone(),
            scroll_scene,
        )));

        let frame = SceneFrame {
            window_id: WindowId::new(26),
            viewport: Size::new(200.0, 160.0),
            surface_size: Size::new(200.0, 160.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![
                SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Content, scroll_descriptor),
                SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Content, child_descriptor),
            ],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        };

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let _ = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();

        let packet_id = RetainedPacketId {
            container: CompositionContainerId::Layer(SceneLayerId::from_widget(scroll_id)),
            segment_index: 1,
        };
        let packet = compositor
            .packets
            .get(&packet_id)
            .expect("post-child layer packet should be retained");

        assert_eq!(
            packet.initial_state.clip_stack,
            vec![ResolvedClipPrimitive::Rect(internal_clip)],
            "layer-local packets should strip only inherited layer clips"
        );
        assert!(
            packet
                .draw_ops
                .draw_ops
                .iter()
                .any(|op| op.clip_rect == Some(internal_clip)),
            "post-child draw op should keep the internal scroll viewport clip"
        );
    }

    #[test]
    fn stack_surface_layers_clip_to_presented_paint_bounds() {
        let layer_id = WidgetId::new(61);
        let bounds = Rect::new(40.0, 30.0, 32.0, 20.0);
        let paint_bounds = Rect::new(32.0, 8.0, 48.0, 54.0);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            bounds,
        )
        .with_content_bounds(paint_bounds)
        .with_paint_bounds(paint_bounds)
        .with_is_stack_surface(true)
        .with_composition_mode(LayerCompositionMode::Overlay);

        let mut layer_scene = Scene::new();
        layer_scene.push(SceneCommand::FillRect {
            rect: paint_bounds,
            brush: Color::rgba(0.82, 0.36, 0.18, 1.0).into(),
        });

        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            descriptor.clone(),
            layer_scene,
        )));

        let frame = SceneFrame {
            window_id: WindowId::new(25),
            viewport: Size::new(120.0, 90.0),
            surface_size: Size::new(120.0, 90.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![SceneLayerUpdate::from_descriptor(
                SceneLayerUpdateKind::Content,
                descriptor,
            )],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        };

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let _ = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let clips = layer_clip_rects(&compositor, layer_id);

        assert!(
            clips.contains(&paint_bounds),
            "stack surfaces should keep overhanging popover paint visible; clips={clips:?}"
        );
        assert!(
            !clips.contains(&bounds),
            "stack surfaces should not clip popovers to layout bounds; clips={clips:?}"
        );
    }

    #[test]
    fn overlay_layers_escape_ancestor_clips_but_keep_their_own_paint_clip() {
        let layer_id = WidgetId::new(64);
        let ancestor_clip = Rect::new(20.0, 20.0, 48.0, 36.0);
        let paint_bounds = Rect::new(8.0, 8.0, 112.0, 72.0);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            Rect::new(28.0, 28.0, 40.0, 24.0),
        )
        .with_content_bounds(paint_bounds)
        .with_paint_bounds(paint_bounds)
        .with_is_stack_surface(true)
        .with_clip_to_ancestors(false)
        .with_composition_mode(LayerCompositionMode::Overlay);

        let mut layer_scene = Scene::new();
        layer_scene.push(SceneCommand::FillRect {
            rect: paint_bounds,
            brush: Color::rgba(0.28, 0.64, 0.88, 1.0).into(),
        });
        let mut scene = Scene::new();
        scene.push(SceneCommand::PushClip {
            rect: ancestor_clip,
        });
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            descriptor.clone(),
            layer_scene,
        )));
        scene.push(SceneCommand::PopClip);

        let frame = SceneFrame {
            window_id: WindowId::new(27),
            viewport: Size::new(128.0, 88.0),
            surface_size: Size::new(128.0, 88.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![SceneLayerUpdate::from_descriptor(
                SceneLayerUpdateKind::Content,
                descriptor,
            )],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        };

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let _ = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let clips = layer_clip_rects(&compositor, layer_id);

        assert!(
            clips.contains(&paint_bounds),
            "overlay paint clip missing: {clips:?}"
        );
        assert!(
            !clips.contains(&ancestor_clip),
            "overlay should not inherit ancestor clip: {clips:?}"
        );
    }

    fn build_affine_layer_frame(
        descriptor: sui_scene::SceneLayerDescriptor,
        transform: Transform,
        update_kind: SceneLayerUpdateKind,
    ) -> SceneFrame {
        let bounds = descriptor.bounds;
        let mut layer_scene = Scene::new();
        layer_scene.push(SceneCommand::FillPath {
            path: ScenePath::rounded_rect(bounds, 6.0),
            brush: Color::rgba(0.82, 0.36, 0.18, 1.0).into(),
        });

        let mut scene = Scene::new();
        scene.push(SceneCommand::PushTransform { transform });
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            descriptor.clone(),
            layer_scene,
        )));
        scene.push(SceneCommand::PopTransform);

        SceneFrame {
            window_id: WindowId::new(25),
            viewport: Size::new(320.0, 180.0),
            surface_size: Size::new(320.0, 180.0),
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![SceneLayerUpdate::from_descriptor(update_kind, descriptor)],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        }
    }

    #[test]
    fn nested_overlay_is_locally_above_later_effect_content() {
        let first_dialog_id = WidgetId::new(65);
        let popup_id = WidgetId::new(66);
        let second_dialog_id = WidgetId::new(67);
        let bounds = Rect::new(0.0, 0.0, 120.0, 80.0);
        let first_dialog = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(first_dialog_id),
            first_dialog_id,
            bounds,
        )
        .with_content_bounds(bounds)
        .with_paint_bounds(bounds)
        .with_is_stack_surface(true)
        .with_stack_order(0)
        .with_composition_mode(LayerCompositionMode::Effect);
        let popup = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(popup_id),
            popup_id,
            bounds,
        )
        .with_content_bounds(bounds)
        .with_paint_bounds(bounds)
        .with_is_stack_surface(true)
        .with_stack_order(1)
        .with_composition_mode(LayerCompositionMode::Overlay);
        let second_dialog = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(second_dialog_id),
            second_dialog_id,
            bounds,
        )
        .with_content_bounds(bounds)
        .with_paint_bounds(bounds)
        .with_is_stack_surface(true)
        .with_stack_order(2)
        .with_composition_mode(LayerCompositionMode::Effect);

        let mut popup_scene = Scene::new();
        popup_scene.push(SceneCommand::FillRect {
            rect: bounds,
            brush: Color::rgba(0.9, 0.1, 0.2, 1.0).into(),
        });
        let mut first_dialog_scene = Scene::new();
        first_dialog_scene.push(SceneCommand::FillRect {
            rect: bounds,
            brush: Color::rgba(0.1, 0.2, 0.3, 1.0).into(),
        });
        first_dialog_scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            popup.clone(),
            popup_scene,
        )));
        first_dialog_scene.push(SceneCommand::FillRect {
            rect: bounds,
            brush: Color::rgba(0.1, 0.8, 0.2, 1.0).into(),
        });
        let mut second_dialog_scene = Scene::new();
        second_dialog_scene.push(SceneCommand::FillRect {
            rect: bounds,
            brush: Color::rgba(0.1, 0.2, 0.9, 1.0).into(),
        });
        let mut scene = Scene::new();
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            first_dialog.clone(),
            first_dialog_scene,
        )));
        scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
            second_dialog.clone(),
            second_dialog_scene,
        )));

        let frame = SceneFrame {
            window_id: WindowId::new(28),
            viewport: bounds.size,
            surface_size: bounds.size,
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates: vec![
                SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Content, first_dialog),
                SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Content, popup),
                SceneLayerUpdate::from_descriptor(SceneLayerUpdateKind::Content, second_dialog),
            ],
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        };

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let _ = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();

        let first_dialog_layer = compositor
            .layers
            .get(&SceneLayerId::from_widget(first_dialog_id))
            .expect("first dialog retained layer");
        assert_eq!(
            first_dialog_layer.items,
            vec![
                CompositionItem::Packet(RetainedPacketId {
                    container: CompositionContainerId::Layer(SceneLayerId::from_widget(
                        first_dialog_id,
                    )),
                    segment_index: 0,
                }),
                CompositionItem::Packet(RetainedPacketId {
                    container: CompositionContainerId::Layer(SceneLayerId::from_widget(
                        first_dialog_id,
                    )),
                    segment_index: 1,
                }),
                CompositionItem::Layer(SceneLayerId::from_widget(popup_id)),
            ],
            "the popup must paint after all ordinary content in its owner surface"
        );
        assert_eq!(
            compositor.root.items,
            vec![
                CompositionItem::Layer(SceneLayerId::from_widget(first_dialog_id)),
                CompositionItem::Layer(SceneLayerId::from_widget(second_dialog_id)),
            ],
            "a popup in an older modal must remain below a newer modal"
        );
    }

    #[test]
    fn translation_only_layer_updates_reuse_retained_content() {
        let layer_id = WidgetId::new(53);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            Rect::new(8.0, 10.0, 80.0, 36.0),
        )
        .with_content_bounds(Rect::new(8.0, 10.0, 80.0, 36.0))
        .with_paint_bounds(Rect::new(8.0, 10.0, 80.0, 36.0));
        let mut frame = build_layer_frame(descriptor.clone(), SceneLayerUpdateKind::Content);

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let first = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let first_signature = layer_packet_signature(&compositor, layer_id);
        let first_content_version =
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version;

        let translated = descriptor.with_translation(Vector::new(36.0, 0.0));
        frame = build_layer_frame(translated, SceneLayerUpdateKind::Transform);
        let second = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let second_signature = layer_packet_signature(&compositor, layer_id);
        let second_content_version =
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version;

        assert_eq!(first_signature, second_signature);
        assert_eq!(first_content_version, second_content_version);
        assert_eq!(compositor.last_frame_stats.packet_build_count, 0);
        assert_eq!(compositor.last_frame_stats.direct_packets, 1);
        assert_ne!(first.scene_vertices, second.scene_vertices);
        assert_eq!(
            compositor.layers[&SceneLayerId::from_widget(layer_id)]
                .descriptor
                .properties
                .translation,
            Vector::new(36.0, 0.0)
        );
    }

    /// A window of `height` showing eighty rows, ten apart, scrolled up by
    /// `offset`: in a layer that clips them to the window, as a scroll view
    /// paints, or straight in the window's own scene.
    fn build_scrolled_rows_frame(offset: f32, height: f32, layered: bool) -> SceneFrame {
        let viewport = Size::new(160.0, height);
        let window = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let mut rows = Scene::new();
        if layered {
            rows.push(SceneCommand::PushClip { rect: window });
        }
        for row in 0..80 {
            rows.push(SceneCommand::FillRect {
                rect: Rect::new(8.0, row as f32 * 10.0 - offset, 100.0, 8.0),
                brush: Color::rgba(0.1, 0.2 + row as f32 * 0.005, 0.4, 1.0).into(),
            });
        }
        if layered {
            rows.push(SceneCommand::PopClip);
        }
        let layer_id = WidgetId::new(71);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            window,
        )
        .with_content_bounds(window)
        .with_paint_bounds(window);
        let (scene, layer_updates) = if layered {
            let mut scene = Scene::new();
            scene.push(SceneCommand::Layer(SceneLayer::from_descriptor(
                descriptor.clone(),
                rows,
            )));
            (
                scene,
                vec![SceneLayerUpdate::from_descriptor(
                    SceneLayerUpdateKind::Content,
                    descriptor,
                )],
            )
        } else {
            (rows, Vec::new())
        };
        SceneFrame {
            window_id: WindowId::new(26),
            viewport,
            surface_size: viewport,
            scale_factor: 1.0,
            dirty_regions: Vec::new(),
            layer_updates,
            scene,
            font_registry: Arc::new(FontRegistry::new()),
            image_registry: Arc::new(ImageRegistry::new()),
            text_layout_registry: Arc::new(TextLayoutRegistry::default()),
        }
    }

    /// Scrolls the rows through `offsets` in one compositor. Returns how
    /// many packets the last frame built, and checks that frame against one
    /// built from nothing.
    fn packets_built_after_scrolling(offsets: &[f32], height: f32, layered: bool) -> usize {
        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let mut scrolled = DrawOpArena::default();
        for offset in offsets {
            let frame = build_scrolled_rows_frame(*offset, height, layered);
            scrolled = compositor
                .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
                .unwrap();
        }
        let last = build_scrolled_rows_frame(*offsets.last().unwrap(), height, layered);
        let fresh = RetainedCompositorState::default()
            .prepare_frame(&last, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        assert_eq!(scrolled.scene_vertices.len(), fresh.scene_vertices.len());
        for (moved, built) in scrolled.scene_vertices.iter().zip(&fresh.scene_vertices) {
            assert_eq!(moved.color, built.color);
            for axis in 0..2 {
                assert!(
                    (moved.position[axis] - built.position[axis]).abs() <= 1.0e-5,
                    "a reused packet draws where a built one would: {:?} and {:?}",
                    moved.position,
                    built.position
                );
            }
        }
        compositor.last_frame_stats.packet_build_count
    }

    #[test]
    fn packets_whose_content_only_moved_are_drawn_again_at_an_offset() {
        // Eighty rows make five packets of sixteen. In the window's own
        // scene nothing holds them in place, and all five move.
        assert_eq!(packets_built_after_scrolling(&[0.0], 400.0, false), 5);
        assert_eq!(packets_built_after_scrolling(&[0.0, 10.0], 400.0, false), 0);
        // Each frame is compared with what the packet was built from, so
        // moves do not add up their rounding, and moving back is no move.
        assert_eq!(
            packets_built_after_scrolling(&[0.0, 10.0, 30.0, 20.0], 400.0, false),
            0
        );
        assert_eq!(
            packets_built_after_scrolling(&[0.0, 10.0, 0.0], 400.0, false),
            0
        );

        // Under a clip that stays in place, the first packet holds the clip
        // itself and the third crosses its lower edge: both are built again.
        // The second stays whole and the last two stay hidden.
        assert_eq!(packets_built_after_scrolling(&[0.0, 10.0], 400.0, true), 2);
        // Scrolled far enough, the second packet reaches the upper edge.
        assert_eq!(packets_built_after_scrolling(&[0.0, 140.0], 400.0, true), 4);
    }

    #[test]
    fn packets_moved_by_part_of_a_pixel_are_built_again() {
        assert_eq!(packets_built_after_scrolling(&[0.0, 10.5], 400.0, false), 5);
        assert_eq!(packets_built_after_scrolling(&[0.0, 10.5], 400.0, true), 5);
        // However small the part: where a glyph or an edge lands on the pixel
        // grid would depend on where the packet was built.
        assert_eq!(
            packets_built_after_scrolling(&[0.0, 10.0 + 1.0 / 4096.0], 400.0, false),
            5
        );
    }

    #[test]
    fn scale_only_layer_updates_reuse_retained_content() {
        let layer_id = WidgetId::new(54);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            Rect::new(8.0, 10.0, 80.0, 36.0),
        )
        .with_content_bounds(Rect::new(8.0, 10.0, 80.0, 36.0))
        .with_paint_bounds(Rect::new(8.0, 10.0, 80.0, 36.0));
        let mut frame = build_layer_frame(descriptor.clone(), SceneLayerUpdateKind::Content);
        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let first = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let first_content_version =
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version;

        let scaled = descriptor.with_properties(LayerProperties::default().with_scale(0.5));
        frame = build_layer_frame(scaled, SceneLayerUpdateKind::Transform);
        let second = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();

        assert_eq!(compositor.last_frame_stats.packet_build_count, 0);
        assert_eq!(
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version,
            first_content_version
        );
        let span = |vertices: &[_]| {
            let xs = vertices
                .iter()
                .map(|vertex: &crate::gpu::Vertex| vertex.position[0])
                .collect::<Vec<_>>();
            let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
            let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            (min, max)
        };
        let (first_min, first_max) = span(&first.scene_vertices);
        let (second_min, second_max) = span(&second.scene_vertices);
        let ratio = (second_max - second_min) / (first_max - first_min);
        assert!((ratio - 0.5).abs() < 0.02, "scaled to half: {ratio}");
        let first_center = (first_min + first_max) * 0.5;
        let second_center = (second_min + second_max) * 0.5;
        assert!(
            (first_center - second_center).abs() < 1e-3,
            "scaling keeps the center"
        );
    }

    #[test]
    fn affine_parent_transform_reuses_layer_local_packet() {
        let layer_id = WidgetId::new(153);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            Rect::new(8.0, 10.0, 80.0, 36.0),
        )
        .with_content_bounds(Rect::new(8.0, 10.0, 80.0, 36.0))
        .with_paint_bounds(Rect::new(8.0, 10.0, 80.0, 36.0));
        let mut frame = build_affine_layer_frame(
            descriptor.clone(),
            Transform::scale(0.5, 0.5).then(Transform::translation(20.0, 14.0)),
            SceneLayerUpdateKind::Content,
        );

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let first = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let first_signature = layer_packet_signature(&compositor, layer_id);

        frame = build_affine_layer_frame(
            descriptor,
            Transform::scale(0.85, 0.85).then(Transform::translation(44.0, 28.0)),
            SceneLayerUpdateKind::Transform,
        );
        let second = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let second_signature = layer_packet_signature(&compositor, layer_id);

        assert_eq!(first_signature, second_signature);
        assert_eq!(compositor.last_frame_stats.packet_build_count, 0);
        assert_ne!(first.scene_vertices, second.scene_vertices);
    }

    #[test]
    fn opacity_only_layer_updates_reuse_retained_content() {
        let layer_id = WidgetId::new(54);
        let descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(layer_id),
            layer_id,
            Rect::new(8.0, 10.0, 80.0, 36.0),
        )
        .with_content_bounds(Rect::new(8.0, 10.0, 80.0, 36.0))
        .with_paint_bounds(Rect::new(8.0, 10.0, 80.0, 36.0));
        let mut frame = build_layer_frame(descriptor.clone(), SceneLayerUpdateKind::Content);

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let first = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let first_signature = layer_packet_signature(&compositor, layer_id);
        let first_content_version =
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version;
        let first_alpha = first.scene_vertices[0].color[3];

        let faded = descriptor.with_opacity(0.5);
        frame = build_layer_frame(faded, SceneLayerUpdateKind::Effect);
        let second = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let second_signature = layer_packet_signature(&compositor, layer_id);
        let second_content_version =
            compositor.layers[&SceneLayerId::from_widget(layer_id)].content_version;
        let second_alpha = second.scene_vertices[0].color[3];

        assert_eq!(first_signature, second_signature);
        assert_eq!(first_content_version, second_content_version);
        assert_eq!(compositor.last_frame_stats.packet_build_count, 0);
        assert_eq!(compositor.last_frame_stats.direct_packets, 1);
        assert!(second_alpha < first_alpha);
        assert_eq!(second_alpha, first_alpha * 0.5);
        assert_eq!(
            compositor.layers[&SceneLayerId::from_widget(layer_id)]
                .descriptor
                .properties
                .opacity,
            0.5
        );
    }

    #[test]
    fn nested_layers_inherit_ancestor_opacity_and_translation() {
        let parent_id = WidgetId::new(55);
        let child_id = WidgetId::new(56);
        let parent_descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(parent_id),
            parent_id,
            Rect::new(8.0, 8.0, 112.0, 56.0),
        )
        .with_content_bounds(Rect::new(8.0, 8.0, 112.0, 56.0))
        .with_paint_bounds(Rect::new(8.0, 8.0, 112.0, 56.0))
        .with_is_stack_surface(true)
        .with_composition_mode(LayerCompositionMode::Overlay);
        let child_descriptor = sui_scene::SceneLayerDescriptor::new(
            SceneLayerId::from_widget(child_id),
            child_id,
            Rect::new(32.0, 20.0, 48.0, 24.0),
        )
        .with_content_bounds(Rect::new(32.0, 20.0, 48.0, 24.0))
        .with_paint_bounds(Rect::new(32.0, 20.0, 48.0, 24.0))
        .with_opacity(0.5)
        .with_translation(Vector::new(2.0, 0.0))
        .with_composition_mode(LayerCompositionMode::Scroll);
        let initial_updates = vec![
            SceneLayerUpdate::from_descriptor(
                SceneLayerUpdateKind::Content,
                parent_descriptor.clone(),
            ),
            SceneLayerUpdate::from_descriptor(
                SceneLayerUpdateKind::Content,
                child_descriptor.clone(),
            ),
        ];
        let mut frame = build_nested_layer_frame(
            parent_descriptor.clone(),
            child_descriptor.clone(),
            initial_updates,
        );

        let mut text_engine = TextEngine::new().unwrap();
        let mut compositor = RetainedCompositorState::default();
        let first = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let first_signature = layer_packet_signature(&compositor, child_id);
        let first_content_version =
            compositor.layers[&SceneLayerId::from_widget(child_id)].content_version;
        let first_alpha = first.scene_vertices[0].color[3];
        let first_min_x = first
            .scene_vertices
            .iter()
            .map(|vertex| vertex.position[0])
            .fold(f32::INFINITY, f32::min);

        let transitioned_parent = parent_descriptor
            .with_opacity(0.4)
            .with_translation(Vector::new(10.0, 6.0));
        frame = build_nested_layer_frame(
            transitioned_parent.clone(),
            child_descriptor.clone(),
            vec![
                SceneLayerUpdate::from_descriptor(
                    SceneLayerUpdateKind::Transform,
                    transitioned_parent.clone(),
                ),
                SceneLayerUpdate::from_descriptor(
                    SceneLayerUpdateKind::Effect,
                    transitioned_parent.clone(),
                ),
            ],
        );
        let second = compositor
            .prepare_frame(&frame, &mut text_engine, DEFAULT_FEATHER_WIDTH)
            .unwrap();
        let second_signature = layer_packet_signature(&compositor, child_id);
        let second_content_version =
            compositor.layers[&SceneLayerId::from_widget(child_id)].content_version;
        let second_alpha = second.scene_vertices[0].color[3];
        let second_min_x = second
            .scene_vertices
            .iter()
            .map(|vertex| vertex.position[0])
            .fold(f32::INFINITY, f32::min);
        let child_layer = &compositor.layers[&SceneLayerId::from_widget(child_id)];
        let child_clips = layer_clip_rects(&compositor, child_id);

        assert_eq!(first_signature, second_signature);
        assert_eq!(first_content_version, second_content_version);
        assert_eq!(compositor.last_frame_stats.packet_build_count, 0);
        assert!((second_alpha - (first_alpha * 0.4)).abs() < f32::EPSILON);
        let expected_ndc_delta_x = (10.0 / frame.viewport.width) * 2.0;
        assert!(
            (second_min_x - first_min_x - expected_ndc_delta_x).abs() < f32::EPSILON,
            "expected nested child vertices to move by {expected_ndc_delta_x}, got {}",
            second_min_x - first_min_x
        );
        assert_eq!(
            child_layer.composed_properties,
            ComposedLayer {
                opacity: 0.2,
                scale: LayerProperties::IDENTITY_SCALE,
                offset: Vector::new(12.0, 6.0),
            }
        );
        assert!(
            child_clips.contains(&transitioned_parent.presented_paint_bounds()),
            "nested child lost its translated stack-surface clip: {child_clips:?}"
        );
        assert!(
            child_clips.contains(
                &child_descriptor
                    .presented_bounds()
                    .translate(transitioned_parent.properties.translation)
            ),
            "nested scroll clip did not follow the ancestor translation: {child_clips:?}"
        );
    }
}
