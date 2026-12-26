//! Isolated child textures, the per-input raster state and its dependencies.
use super::{DrawSlot, ShaderCache, ShaderDraw};
use crate::damage::RedrawRegion;
use crate::resources::{CachedAnalyticPathGpu, FrameResources};
use crate::retained::RetainedCompositorState;
use crate::{RendererFrameStats, WgpuRenderer};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use sui_core::{ImageHandle, Rect, Result, Size, Vector, WindowId};
use sui_scene::{ImageRegistry, Scene, SceneCommand, SceneFrame, TextRenderPolicy};
use sui_text::{FontRegistry, TextLayoutHandle, TextLayoutRegistry, WeakTextLayout};

const INPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

// Each input needs its own packet space, stencil and buffer destinations.
// A nested pass can otherwise overwrite its parent's vertices before they
// are drawn. All passes share the device, pipelines, images, text atlases
// and staging belt. Copies are released together by submit_frame_encoder.
#[derive(Default)]
struct RasterState {
    resources: FrameResources,
    compositors: HashMap<WindowId, RetainedCompositorState>,
    analytic_paths: HashMap<u64, CachedAnalyticPathGpu>,
}
impl RasterState {
    fn swap(&mut self, renderer: &mut WgpuRenderer) {
        use std::mem::swap;
        swap(
            &mut self.resources.uploads,
            &mut renderer.frame_resources.uploads,
        );
        swap(&mut self.resources, &mut renderer.frame_resources);
        swap(&mut self.compositors, &mut renderer.compositors);
        swap(&mut self.analytic_paths, &mut renderer.analytic_path_cache);
    }
}

/// The parent shader and its uniforms are deliberately outside this key.
/// Registry snapshots can change because a *sibling* redrew its text or
/// registered an image. Track the subset consumed by this input.
struct InputSnapshot {
    scene: Arc<Scene>,
    rect: Rect,
    scale: f32,
    feather: f32,
    policy: Option<TextRenderPolicy>,
    text_settings: (
        crate::TextHinting,
        crate::StemDarkening,
        crate::TextCoveragePolicy,
        crate::TextCompositing,
    ),
    fonts: Option<Weak<FontRegistry>>,
    layouts: Weak<TextLayoutRegistry>,
    text: Vec<(TextLayoutHandle, WeakTextLayout)>,
    images: Weak<ImageRegistry>,
    bitmaps: Vec<(ImageHandle, sui_scene::RegisteredImage)>,
}

impl InputSnapshot {
    fn new(
        frame: &SceneFrame,
        draw: &ShaderDraw,
        scene: &Arc<Scene>,
        renderer: &WgpuRenderer,
    ) -> Option<Self> {
        let mut cacheable = true;
        let mut bitmaps = Vec::new();
        let mut text = Vec::new();
        let mut uses_fonts = false;
        let mut image = |id| {
            if let Some(bitmap) = frame.image_registry.get(id) {
                bitmaps.push((id, bitmap.clone()));
            } else {
                // A producer may rewrite an external texture with no scene
                // mutation. Its consumers must see the new pixels.
                cacheable = false;
            }
        };
        scene.visit_commands(&mut |cmd| {
            let handle = match cmd {
                SceneCommand::DrawImage { source, .. }
                | SceneCommand::DrawImageQuad { source, .. } => {
                    image(source.image);
                    return;
                }
                SceneCommand::DrawCustomShader { shader, .. } => {
                    for (_, id) in shader.textures() {
                        image(*id);
                    }
                    return;
                }
                SceneCommand::DrawText(_) | SceneCommand::Label { .. } => {
                    uses_fonts = true;
                    return;
                }
                SceneCommand::DrawShapedText(t) => t.layout_handle,
                SceneCommand::DrawShapedTextWindow(t) => t.layout_handle,
                _ => return,
            };
            uses_fonts = true;
            if let Some(layout) = frame.text_layout_registry.get(handle) {
                text.push((handle, layout.downgrade()));
            }
        });
        cacheable.then(|| Self {
            scene: scene.clone(),
            rect: draw.rect,
            scale: frame.scale_factor,
            feather: renderer.active_feather_width(),
            policy: draw.text_policy,
            text_settings: (
                renderer.active_text_hinting(),
                renderer.active_stem_darkening(),
                renderer.active_text_coverage_policy(),
                renderer.active_text_compositing(),
            ),
            fonts: uses_fonts.then(|| Arc::downgrade(&frame.font_registry)),
            layouts: Arc::downgrade(&frame.text_layout_registry),
            text,
            images: Arc::downgrade(&frame.image_registry),
            bitmaps,
        })
    }

    fn matches(
        &self,
        frame: &SceneFrame,
        draw: &ShaderDraw,
        scene: &Scene,
        renderer: &WgpuRenderer,
    ) -> bool {
        self.rect == draw.rect
            && self.scale == frame.scale_factor
            && self.feather == renderer.active_feather_width()
            && self.policy == draw.text_policy
            && (self.scene.shares_commands_with(scene) || *self.scene == *scene)
            && self.fonts.as_ref().is_none_or(|fonts| {
                fonts.as_ptr() == Arc::as_ptr(&frame.font_registry)
                    && self.text_settings
                        == (
                            renderer.active_text_hinting(),
                            renderer.active_stem_darkening(),
                            renderer.active_text_coverage_policy(),
                            renderer.active_text_compositing(),
                        )
            })
            && (self.layouts.as_ptr() == Arc::as_ptr(&frame.text_layout_registry)
                || self.text.iter().all(|(id, old)| {
                    frame
                        .text_layout_registry
                        .get(*id)
                        .is_some_and(|now| old.matches(now))
                }))
            && (self.images.as_ptr() == Arc::as_ptr(&frame.image_registry)
                || self.bitmaps.iter().all(|(id, old)| {
                    frame
                        .image_registry
                        .get(*id)
                        .is_some_and(|now| old.shares_pixels(now) && old == now)
                }))
    }
}

pub(super) struct EffectInput {
    pixels: (u32, u32),
    view: wgpu::TextureView,
    snapshot: Option<InputSnapshot>,
    raster: RasterState,
    children: Vec<DrawSlot>,
}

impl EffectInput {
    pub(super) fn for_size<'a>(
        slot: &'a mut Option<Box<Self>>,
        device: &wgpu::Device,
        pixels: (u32, u32),
    ) -> &'a mut Self {
        slot.take_if(|t| t.pixels != pixels);
        slot.get_or_insert_with(|| Box::new(Self::new(device, pixels)))
    }

    fn new(device: &wgpu::Device, pixels: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SUI shader subtree"),
            size: wgpu::Extent3d {
                width: pixels.0,
                height: pixels.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: INPUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            pixels,
            view: texture.create_view(&Default::default()),
            snapshot: None,
            raster: RasterState::default(),
            children: Vec::new(),
        }
    }

    pub(super) fn prepare(
        &mut self,
        cache: &mut ShaderCache,
        renderer: &mut WgpuRenderer,
        encoder: &mut wgpu::CommandEncoder,
        parent: &SceneFrame,
        draw: &ShaderDraw,
        scene: &Arc<Scene>,
        depth: usize,
        stats: &mut RendererFrameStats,
    ) -> Result<wgpu::TextureView> {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|old| old.matches(parent, draw, scene, renderer))
        {
            stats.shader_input_reuses += 1;
            return Ok(self.view.clone());
        }

        let mut local = scene.as_ref().clone();
        local.translate_in_parent_space(Vector::ZERO - draw.rect.origin.to_vector());
        if let Some(policy) = draw.text_policy {
            let mut scoped = Scene::new();
            scoped.push(SceneCommand::PushTextRenderPolicy { policy });
            scoped.append(local);
            scoped.push(SceneCommand::PopTextRenderPolicy);
            local = scoped;
        }
        let frame = SceneFrame {
            viewport: draw.rect.size,
            surface_size: Size::new(self.pixels.0 as f32, self.pixels.1 as f32),
            scene: local,
            ..parent.clone()
        };

        let checkpoint = renderer.frame_resources.uploads.checkpoint();
        self.raster.analytic_paths.retain(|_, entry| {
            renderer
                .frames_rendered
                .saturating_sub(entry.last_used_frame)
                <= 120
        });
        self.raster.swap(renderer);
        let result = (|| -> Result<_> {
            let mut prepared = renderer.prepare_pass(&frame, true)?;
            renderer
                .frame_resources
                .uploads
                .encode_from(encoder, checkpoint);
            if let Some(nested) = prepared.shader_inputs.take() {
                cache.prepare(
                    renderer,
                    encoder,
                    &mut prepared,
                    *nested,
                    &mut self.children,
                    depth + 1,
                )?;
            } else {
                self.children.clear();
            }
            renderer.encode_scene_region(
                &mut prepared,
                INPUT_FORMAT,
                &self.view,
                encoder,
                RedrawRegion::Full,
            )?;
            Ok(prepared.frame_stats)
        })();
        self.raster.swap(renderer);
        let inner = result?;
        stats.shader_input_renders += 1 + inner.shader_input_renders;
        stats.shader_input_reuses += inner.shader_input_reuses;
        stats.custom_shader_draws += inner.custom_shader_draws;
        stats.pass_count += inner.pass_count;
        stats.draw_count += inner.draw_count;
        stats.uploaded_vertex_bytes += inner.uploaded_vertex_bytes;
        stats.text_glyph_instance_count += inner.text_glyph_instance_count;
        stats.text_vertex_bytes += inner.text_vertex_bytes;
        stats.text_atlas_upload_bytes += inner.text_atlas_upload_bytes;
        stats.text_atlas_miss_count += inner.text_atlas_miss_count;
        stats.prepared_fragment_cache_hits += inner.prepared_fragment_cache_hits;
        stats.prepared_fragment_build_count += inner.prepared_fragment_build_count;
        self.snapshot = InputSnapshot::new(parent, draw, scene, renderer);
        Ok(self.view.clone())
    }
}
