use crate::TextCompositing;
use crate::WgpuRenderer;
use crate::device::default_wgpu_instance;
use crate::diagnostics::RendererFrameStats;
use crate::interop::WgpuExternalTextureRegistry;
use crate::output::ColorManagementMode;
use crate::output::DisplayCapabilities;
use crate::output::OutputStrategy;
use crate::output::RendererCapabilities;
use crate::resources::FrameResources;
use crate::resources::{IMAGE_CACHE_BUDGET_BYTES, IMAGE_CACHE_IDLE};
use crate::surface::normalize_framebuffer_size;
use crate::text::RendererTextCacheSnapshot;
use crate::text_engine::TextEngine;
use crate::text_policy::FeatheringOptions;
use crate::text_policy::StemDarkening;
use crate::text_policy::TextCoveragePolicy;
use crate::text_policy::TextHinting;
use crate::text_policy::TextRenderMode;
use std::collections::HashMap;
use std::fmt;
use sui_core::Result;
use sui_core::WindowId;
use sui_scene::SceneFrame;
pub use sui_scene::TextSubpixelOrder;

/// The image textures to release: those unused for `idle`, then the least
/// recently used until the rest fit `budget` bytes. Textures used by frame
/// `drawn` are kept even over budget, since the screen still shows them.
pub(crate) fn image_textures_to_evict<K: Copy>(
    entries: impl Iterator<Item = (K, usize, web_time::Instant, u64)>,
    drawn: usize,
    now: web_time::Instant,
    idle: std::time::Duration,
    budget: u64,
) -> Vec<K> {
    let mut evicted = Vec::new();
    let mut kept = Vec::new();
    let mut total = 0;
    for (key, last_used_frame, last_used_at, bytes) in entries {
        let used = last_used_frame >= drawn;
        if used || now.duration_since(last_used_at) <= idle {
            total += bytes;
            if !used {
                kept.push((last_used_at, bytes, key));
            }
        } else {
            evicted.push(key);
        }
    }
    kept.sort_by_key(|(last_used_at, _, _)| *last_used_at);
    for (_, bytes, key) in kept {
        if total <= budget {
            break;
        }
        evicted.push(key);
        total -= bytes;
    }
    evicted
}

/// How much memory [`WgpuRenderer::trim_memory`] gives up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryTrimLevel {
    /// The app is in the background: free what is quick to recreate and
    /// keep the retained scene, so returning to the app stays fast.
    Background,
    /// The system is short of memory: free everything that can be rebuilt.
    Critical,
}

impl WgpuRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_feathering(mut self, feathering: FeatheringOptions) -> Self {
        self.set_feathering(feathering);
        self
    }

    pub fn with_feathering_enabled(mut self, enabled: bool) -> Self {
        self.set_feathering_enabled(enabled);
        self
    }

    pub fn with_text_coverage_policy(mut self, policy: TextCoveragePolicy) -> Self {
        self.set_text_coverage_policy(policy);
        self
    }

    pub fn with_text_compositing(mut self, compositing: TextCompositing) -> Self {
        self.set_text_compositing(compositing);
        self
    }

    /// Match grayscale browser text on opaque SDR backgrounds.
    pub fn with_browser_text(mut self) -> Self {
        self.set_text_render_mode(TextRenderMode::Grayscale);
        self.set_runtime_system_text_smoothing_enabled(false);
        self.with_text_coverage_policy(TextCoveragePolicy::Perceptual)
            .with_text_compositing(TextCompositing::Srgb)
    }

    pub fn with_text_render_mode(mut self, mode: TextRenderMode) -> Self {
        self.set_text_render_mode(mode);
        self
    }

    pub fn with_text_subpixel_order(mut self, order: TextSubpixelOrder) -> Self {
        self.set_text_subpixel_order(order);
        self
    }

    pub fn with_text_hinting(mut self, hinting: TextHinting) -> Self {
        self.set_text_hinting(hinting);
        self
    }

    pub fn with_stem_darkening(mut self, darkening: StemDarkening) -> Self {
        self.set_stem_darkening(darkening);
        self
    }

    pub fn with_feather_width(mut self, feather_width: f32) -> Self {
        self.set_feather_width(feather_width);
        self
    }

    pub fn with_vsync_enabled(mut self, enabled: bool) -> Self {
        self.set_vsync_enabled(enabled);
        self
    }

    pub fn with_external_texture_registry(mut self, registry: WgpuExternalTextureRegistry) -> Self {
        self.set_external_texture_registry(registry);
        self
    }

    pub fn feathering(&self) -> FeatheringOptions {
        FeatheringOptions::new(self.feathering_enabled, self.feather_width)
    }

    pub fn feathering_enabled(&self) -> bool {
        self.feathering_enabled
    }

    pub fn feather_width(&self) -> f32 {
        self.feather_width
    }

    pub fn vsync_enabled(&self) -> bool {
        self.vsync_enabled
    }

    pub fn external_texture_registry(&self) -> Option<&WgpuExternalTextureRegistry> {
        self.external_texture_registry.as_ref()
    }

    pub fn set_external_texture_registry(&mut self, registry: WgpuExternalTextureRegistry) {
        if let Some(shared) = &self.shared {
            registry.attach(
                shared.device.clone(),
                shared.queue.clone(),
                shared.adapter.get_info(),
            );
        }
        self.external_texture_registry = Some(registry);
        self.external_image_cache.clear();
    }

    pub fn text_coverage_policy(&self) -> TextCoveragePolicy {
        self.text_coverage_policy
    }

    pub fn text_compositing(&self) -> TextCompositing {
        self.text_compositing
    }

    pub fn text_render_mode(&self) -> TextRenderMode {
        self.text_render_mode
    }

    pub fn text_subpixel_order(&self) -> TextSubpixelOrder {
        self.text_subpixel_order
    }

    pub fn text_hinting(&self) -> TextHinting {
        self.text_hinting
    }

    pub fn stem_darkening(&self) -> StemDarkening {
        self.stem_darkening
    }

    pub fn set_feathering(&mut self, feathering: FeatheringOptions) {
        let feathering = feathering.clamped();
        self.feathering_enabled = feathering.enabled;
        self.feather_width = feathering.width;
    }

    pub fn set_feathering_enabled(&mut self, enabled: bool) {
        self.feathering_enabled = enabled;
    }

    pub fn set_text_coverage_policy(&mut self, policy: TextCoveragePolicy) {
        let policy = policy.normalized();
        if self.text_coverage_policy == policy {
            return;
        }

        self.text_coverage_policy = policy;
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_text_coverage_policy(policy);
        }
    }

    /// Changes only the way glyphs are painted. Coverage and compositing
    /// enter the retained packet key and share the raw glyph atlas.
    pub fn set_text_compositing(&mut self, compositing: TextCompositing) {
        self.text_compositing = compositing;
        if let Some(engine) = self.text_engine.as_mut() {
            engine.compositing = compositing;
        }
    }

    pub fn set_text_render_mode(&mut self, mode: TextRenderMode) {
        if self.text_render_mode == mode {
            return;
        }

        self.text_render_mode = mode;
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_text_render_mode(mode);
        }
        self.invalidate_text_render_state();
    }

    pub fn set_text_subpixel_order(&mut self, order: TextSubpixelOrder) {
        if self.text_subpixel_order == order {
            return;
        }

        self.text_subpixel_order = order;
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_text_subpixel_order(order);
        }
        self.invalidate_text_render_state();
    }

    pub fn set_text_hinting(&mut self, hinting: TextHinting) {
        let hinting = hinting.normalized();
        if self.text_hinting == hinting {
            return;
        }

        self.text_hinting = hinting;
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_text_hinting(hinting);
        }
    }

    pub fn set_stem_darkening(&mut self, darkening: StemDarkening) {
        let darkening = darkening.normalized();
        if self.stem_darkening == darkening {
            return;
        }

        self.stem_darkening = darkening;
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_stem_darkening(darkening);
        }
    }

    pub fn set_feather_width(&mut self, feather_width: f32) {
        self.feather_width = feather_width.max(0.0);
    }

    pub fn set_vsync_enabled(&mut self, enabled: bool) {
        self.vsync_enabled = enabled;
    }

    pub fn set_window_display_capabilities(
        &mut self,
        window_id: WindowId,
        capabilities: DisplayCapabilities,
    ) -> Result<()> {
        let Some(surface) = self.surfaces.get_mut(&window_id) else {
            // Offscreen windows render as if presenting to this display.
            self.offscreen_outputs
                .entry(window_id)
                .or_default()
                .display_capabilities = capabilities;
            return Ok(());
        };
        if surface.display_capabilities == capabilities {
            return Ok(());
        }
        surface.display_capabilities = capabilities;
        self.configure_existing_surface(window_id)
    }

    /// The subpixel order the system antialiases text for on the window's
    /// display, without cloning its whole capability profile.
    pub(crate) fn window_system_text_subpixel_order(
        &self,
        window_id: WindowId,
    ) -> TextSubpixelOrder {
        self.surfaces
            .get(&window_id)
            .map(|surface| surface.display_capabilities.text_subpixel_order)
            .or_else(|| {
                self.offscreen_outputs
                    .get(&window_id)
                    .map(|output| output.display_capabilities.text_subpixel_order)
            })
            .unwrap_or_default()
    }

    pub fn window_display_capabilities(&self, window_id: WindowId) -> Option<DisplayCapabilities> {
        self.surfaces
            .get(&window_id)
            .map(|surface| surface.display_capabilities.clone())
            .or_else(|| {
                self.offscreen_outputs
                    .get(&window_id)
                    .map(|output| output.display_capabilities.clone())
            })
    }

    pub fn set_window_color_management(
        &mut self,
        window_id: WindowId,
        color_management: ColorManagementMode,
    ) -> Result<()> {
        let Some(surface) = self.surfaces.get_mut(&window_id) else {
            // Offscreen windows fit and capture with it too.
            self.offscreen_outputs
                .entry(window_id)
                .or_default()
                .color_management = color_management;
            return Ok(());
        };
        if surface.color_management == color_management {
            return Ok(());
        }
        surface.color_management = color_management;
        self.configure_existing_surface(window_id)
    }

    /// The color management `window_id` renders with.
    pub fn window_color_management(&self, window_id: WindowId) -> ColorManagementMode {
        self.surfaces
            .get(&window_id)
            .map(|surface| surface.color_management)
            .or_else(|| {
                self.offscreen_outputs
                    .get(&window_id)
                    .map(|output| output.color_management)
            })
            .unwrap_or_default()
    }

    /// The strategy `window_id` presents with. A window without a surface
    /// reports the strategy it would use on the display it was given.
    pub fn window_output_strategy(&self, window_id: WindowId) -> Option<OutputStrategy> {
        self.surfaces
            .get(&window_id)
            .map(|surface| surface.output_strategy)
            .or_else(|| {
                self.offscreen_outputs
                    .get(&window_id)
                    .map(crate::output::OffscreenOutput::output_strategy)
            })
    }

    pub fn window_surface_formats(&self, window_id: WindowId) -> Option<Vec<wgpu::TextureFormat>> {
        self.surfaces
            .get(&window_id)
            .map(|surface| surface.available_surface_formats.clone())
    }

    pub fn set_runtime_feathering_override(&mut self, feathering: Option<FeatheringOptions>) {
        self.runtime_feathering_override = feathering.map(FeatheringOptions::clamped);
    }

    pub fn set_runtime_text_subpixel_order_override(&mut self, order: Option<TextSubpixelOrder>) {
        self.runtime_text_subpixel_order_override = order;
    }

    /// Whether the window being rendered follows the system's text smoothing:
    /// LCD text in the order its display capabilities report
    /// ([`DisplayCapabilities::text_subpixel_order`]). On by default.
    pub fn set_runtime_system_text_smoothing_enabled(&mut self, enabled: bool) {
        self.runtime_system_text_smoothing_enabled = enabled;
    }

    pub fn set_runtime_text_hinting_override(&mut self, hinting: Option<TextHinting>) {
        self.runtime_text_hinting_override = hinting.map(TextHinting::normalized);
    }

    pub fn set_runtime_stem_darkening_override(&mut self, darkening: Option<StemDarkening>) {
        self.runtime_stem_darkening_override = darkening.map(StemDarkening::normalized);
    }

    pub fn set_runtime_text_coverage_policy_override(
        &mut self,
        policy: Option<TextCoveragePolicy>,
    ) {
        self.runtime_text_coverage_policy_override = policy.map(TextCoveragePolicy::normalized);
    }

    pub fn set_runtime_text_compositing_override(&mut self, compositing: Option<TextCompositing>) {
        self.runtime_text_compositing_override = compositing;
    }

    pub fn set_runtime_diagnostics_enabled(&mut self, enabled: bool) {
        self.runtime_diagnostics_enabled = enabled;
        if let Some(shared) = &mut self.shared {
            shared.collect_pipeline_timings = enabled;
        }
        if let Some(text_engine) = self.text_engine.as_mut() {
            text_engine.set_diagnostics_enabled(enabled);
        }
        for compositor in self.compositors.values_mut() {
            compositor.set_diagnostics_enabled(enabled);
        }
    }

    pub(crate) fn active_feather_width(&self) -> f32 {
        self.runtime_feathering_override
            .unwrap_or_else(|| self.feathering())
            .effective_width()
    }

    pub(crate) fn active_text_hinting(&self) -> TextHinting {
        self.runtime_text_hinting_override
            .unwrap_or(self.text_hinting)
            .normalized()
    }

    pub(crate) fn active_text_subpixel_order(&self) -> TextSubpixelOrder {
        self.runtime_text_subpixel_order_override
            .unwrap_or(self.text_subpixel_order)
    }

    pub(crate) fn active_stem_darkening(&self) -> StemDarkening {
        self.runtime_stem_darkening_override
            .unwrap_or(self.stem_darkening)
            .normalized()
    }

    pub(crate) fn active_text_coverage_policy(&self) -> TextCoveragePolicy {
        self.runtime_text_coverage_policy_override
            .unwrap_or(self.text_coverage_policy)
            .normalized()
    }

    pub(crate) fn active_text_compositing(&self) -> TextCompositing {
        self.runtime_text_compositing_override
            .unwrap_or(self.text_compositing)
    }

    pub(crate) fn invalidate_text_render_state(&mut self) {
        self.custom_shaders = None;
        self.text_engine = None;
        self.text_atlas_array = None;
        self.compositors.clear();
        self.last_frames.clear();
        self.last_frame_stats.clear();
    }

    /// Give up retained memory the renderer can rebuild.
    ///
    /// [`MemoryTrimLevel::Background`] keeps what makes the next frame
    /// cheap, the retained scene and its GPU geometry, and frees textures
    /// and staging memory that are quick to recreate. Call it when the app
    /// is backgrounded. [`MemoryTrimLevel::Critical`] frees everything that
    /// can be rebuilt, at the cost of rebuilding it on the next frame. Call
    /// it when the system reports memory pressure.
    pub fn trim_memory(&mut self, level: MemoryTrimLevel) {
        self.custom_shaders = None;
        self.image_cache.clear();
        self.frame_resources.uploads.release();
        self.frame_resources.stencil = None;
        // Frames of windows without a surface are not being shown.
        let dropped = self
            .offscreen_targets
            .keys()
            .chain(self.intermediate_targets.keys())
            .chain(self.swapchain_frames.keys())
            .copied()
            .filter(|window_id| {
                level == MemoryTrimLevel::Critical || !self.surfaces.contains_key(window_id)
            })
            .collect::<Vec<_>>();
        for window_id in dropped {
            self.offscreen_targets.remove(&window_id);
            self.intermediate_targets.remove(&window_id);
            self.swapchain_frames.remove(&window_id);
            // A recreated target shows nothing yet.
            self.frame_resources.target_contents.remove(&window_id);
        }
        if level == MemoryTrimLevel::Critical {
            self.text_engine = None;
            self.text_atlas_array = None;
            self.compositors.clear();
            self.analytic_path_cache.clear();
            self.frame_resources.analytic_path_arena = Default::default();
            self.frame_resources.fragments.clear();
            self.frame_resources.fragment_groups.clear();
            self.frame_resources.packet_bounds.clear();
            self.frame_resources.target_contents.clear();
        }
    }

    /// Release image textures unused for [`IMAGE_CACHE_IDLE`], then the least
    /// recently used ones until the cache fits [`IMAGE_CACHE_BUDGET_BYTES`].
    /// Textures the frame just drawn used are always kept.
    fn evict_image_textures(&mut self) {
        let evicted = image_textures_to_evict(
            self.image_cache
                .iter()
                .map(|(key, entry)| (*key, entry.last_used_frame, entry.last_used_at, entry.bytes)),
            self.frames_rendered.saturating_sub(1),
            web_time::Instant::now(),
            IMAGE_CACHE_IDLE,
            IMAGE_CACHE_BUDGET_BYTES,
        );
        for key in evicted {
            self.image_cache.remove(&key);
        }
    }

    /// Release only `window_id`'s surface, as a mobile host must when the
    /// app is backgrounded. Everything retained for the window stays, so the
    /// first frame after [`register_window`](Self::register_window) reuses
    /// it instead of rebuilding the whole scene.
    pub fn suspend_window(&mut self, window_id: WindowId) {
        self.prepared_surfaces.remove(&window_id);
        self.surfaces.remove(&window_id);
    }

    pub fn remove_window(&mut self, window_id: WindowId) {
        if let Some(cache) = self.custom_shaders.as_mut() {
            cache.remove_window(window_id);
        }
        self.prepared_surfaces.remove(&window_id);
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        if self
            .device_preparation
            .as_ref()
            .is_some_and(|pending| pending.window == Some(window_id))
        {
            self.device_preparation = None;
        }
        self.frame_resources.fragments.remove(&window_id);
        self.frame_resources.output_transforms.remove(&window_id);
        self.frame_resources
            .fragment_translations
            .remove(&window_id);
        self.frame_resources.fragment_groups.remove(&window_id);
        self.frame_resources.target_contents.remove(&window_id);
        self.frame_resources.packet_bounds.remove(&window_id);
        self.surfaces.remove(&window_id);
        self.offscreen_outputs.remove(&window_id);
        self.offscreen_targets.remove(&window_id);
        self.intermediate_targets.remove(&window_id);
        self.swapchain_frames.remove(&window_id);
        self.last_frames.remove(&window_id);
        self.last_frame_stats.remove(&window_id);
        self.compositors.remove(&window_id);
        self.debug_captures_in_flight
            .retain(|capture| capture.window_id != window_id);
    }

    pub fn render(&mut self, frame: &SceneFrame) -> Result<()> {
        let pipeline_before = self.shared.as_ref().map_or((0, 0), |shared| {
            (shared.pipeline_create_time_us, shared.pipeline_create_count)
        });
        let viewport = normalize_framebuffer_size(frame.surface_size);
        let mut frame_stats = RendererFrameStats::default();

        if let Some(size) = viewport {
            if self.surfaces.contains_key(&frame.window_id) {
                frame_stats = self.render_surface(frame, size)?;
            } else {
                frame_stats = self.render_offscreen(frame, size)?;
            }
        }

        frame_stats.device_prepare_time_us =
            std::mem::take(&mut self.pending_device_prepare_time_us);
        frame_stats.device_prepare_wait_time_us =
            std::mem::take(&mut self.pending_device_wait_time_us);
        if let Some(shared) = &self.shared {
            frame_stats.pipeline_create_time_us =
                shared.pipeline_create_time_us - pipeline_before.0;
            frame_stats.pipeline_create_count = shared.pipeline_create_count - pipeline_before.1;
        }
        self.frames_rendered += 1;
        self.last_frames.insert(frame.window_id, frame.clone());
        self.last_frame_stats.insert(frame.window_id, frame_stats);
        self.analytic_path_cache
            .retain(|_, entry| self.frames_rendered.saturating_sub(entry.last_used_frame) <= 120);
        self.evict_image_textures();
        Ok(())
    }

    pub fn capabilities(&self) -> RendererCapabilities {
        self.capabilities
    }

    /// Adapter metadata after initialization, without requiring an interop registry.
    pub fn adapter_info(&self) -> Option<wgpu::AdapterInfo> {
        self.shared.as_ref().map(|shared| shared.adapter.get_info())
    }

    pub fn frames_rendered(&self) -> usize {
        self.frames_rendered
    }

    pub fn last_frame(&self, window_id: WindowId) -> Option<&SceneFrame> {
        self.last_frames.get(&window_id)
    }

    pub fn last_frame_stats(&self, window_id: WindowId) -> Option<RendererFrameStats> {
        self.last_frame_stats.get(&window_id).cloned()
    }

    pub fn text_cache_snapshot(&self, window_id: WindowId) -> RendererTextCacheSnapshot {
        let mut snapshot = self
            .text_engine
            .as_ref()
            .map(TextEngine::cache_snapshot)
            .unwrap_or_default();
        snapshot.path = self
            .compositors
            .get(&window_id)
            .map(|compositor| compositor.path_cache.snapshot())
            .unwrap_or_default();
        snapshot
    }
}

impl Default for WgpuRenderer {
    fn default() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            pipeline_workers: Default::default(),
            instance: default_wgpu_instance(),
            feathering_enabled: FeatheringOptions::default().enabled,
            feather_width: FeatheringOptions::default().width,
            text_render_mode: TextRenderMode::default(),
            text_subpixel_order: TextSubpixelOrder::default(),
            text_hinting: TextHinting::default(),
            stem_darkening: StemDarkening::default(),
            text_coverage_policy: TextCoveragePolicy::default(),
            text_compositing: TextCompositing::default(),
            vsync_enabled: true,
            runtime_feathering_override: None,
            runtime_text_subpixel_order_override: None,
            runtime_system_text_smoothing_enabled: true,
            runtime_text_hinting_override: None,
            runtime_stem_darkening_override: None,
            runtime_text_coverage_policy_override: None,
            runtime_text_compositing_override: None,
            runtime_diagnostics_enabled: true,
            pending_device_prepare_time_us: 0,
            pending_device_wait_time_us: 0,
            #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
            device_preparation: None,
            prepared_surfaces: HashMap::new(),
            frames_rendered: 0,
            capabilities: RendererCapabilities::default(),
            last_frames: HashMap::new(),
            last_frame_stats: HashMap::new(),
            shared: None,
            text_engine: None,
            image_cache: HashMap::new(),
            external_texture_registry: None,
            external_image_cache: HashMap::new(),
            text_atlas_array: None,
            analytic_path_cache: HashMap::new(),
            compositors: HashMap::new(),
            surfaces: HashMap::new(),
            offscreen_targets: HashMap::new(),
            intermediate_targets: HashMap::new(),
            swapchain_frames: HashMap::new(),
            offscreen_outputs: HashMap::new(),
            frame_resources: FrameResources::default(),
            custom_shaders: None,
            debug_captures_in_flight: Vec::new(),
            next_debug_capture_id: 1,
        }
    }
}

impl fmt::Debug for WgpuRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WgpuRenderer")
            .field("feathering_enabled", &self.feathering_enabled)
            .field("feather_width", &self.feather_width)
            .field("text_coverage_policy", &self.text_coverage_policy)
            .field("text_compositing", &self.text_compositing)
            .field("frames_rendered", &self.frames_rendered)
            .field("capabilities", &self.capabilities)
            .field("last_frame_count", &self.last_frames.len())
            .field("last_frame_stats_count", &self.last_frame_stats.len())
            .field("has_device", &self.shared.is_some())
            .field("surface_count", &self.surfaces.len())
            .finish()
    }
}
