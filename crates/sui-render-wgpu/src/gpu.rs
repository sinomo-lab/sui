use crate::output::{SdrFit, target_keeps_extended_range};
use crate::resources::STENCIL_FORMAT;
use crate::shaders::ANALYTIC_PATH_SHADER_SOURCE;
use crate::shaders::GRADIENT_RECT_SHADER_SOURCE;
use crate::shaders::OUTPUT_TRANSFORM_SHADER_SOURCE;
use crate::shaders::ROUNDED_RECT_SHADER_SOURCE;
use crate::shaders::SHADER_SOURCE;
use crate::shaders::TEXT_ATLAS_DUAL_SOURCE_SHADER_SOURCE;
use crate::shaders::TEXT_ATLAS_SHADER_SOURCE;
use crate::shaders::TEXTURED_SHADER_SOURCE;
use crate::shaders::WIDGET_SHADER_SOURCE;
use bytemuck::Pod;
use bytemuck::Zeroable;
use lyon_tessellation::FillVertex;
use lyon_tessellation::FillVertexConstructor;
use lyon_tessellation::StrokeVertex;
use lyon_tessellation::StrokeVertexConstructor;
use std::collections::HashMap;
use std::hash::Hash;

pub(crate) fn grow_analytic_path_capacity(current: usize, required: usize) -> usize {
    if required == 0 {
        return current;
    }

    let target = required.max(16);
    if current >= target {
        current
    } else {
        target.checked_next_power_of_two().unwrap_or(target)
    }
}

pub(crate) fn analytic_path_buffer_size<T>(capacity: usize) -> u64 {
    capacity.max(1) as u64 * std::mem::size_of::<T>() as u64
}

/// Pipeline compilation may still be running when a native host exits after
/// its first frame. A detached worker could then unload the graphics driver
/// while process shutdown is running the driver's exit callbacks.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct PipelineWorkers(Vec<std::thread::JoinHandle<()>>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PipelineWorkers {
    fn drop(&mut self) {
        for worker in self.0.drain(..) {
            // A failed warm-up must not cause a second panic on teardown.
            let _ = worker.join();
        }
    }
}

#[derive(Clone)]
pub(crate) struct SharedRenderer {
    /// Whether this is the device renderers without a window share; see
    /// `crate::device::OFFSCREEN`.
    pub(crate) offscreen: bool,
    pub(crate) collect_pipeline_timings: bool,
    pub(crate) pipeline_create_time_us: u64,
    pub(crate) pipeline_create_count: usize,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) preparing:
        HashMap<PipelineKey, std::sync::Arc<std::sync::OnceLock<wgpu::RenderPipeline>>>,
    /// How scene pipelines fit colors when drawing straight into an SDR
    /// target; set for each window's frame from its tone mapping.
    pub(crate) sdr_fit: SdrFit,
    pub(crate) image_bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) text_atlas_array_bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) analytic_path_bind_group_layout: wgpu::BindGroupLayout,
    /// Group 0 of every scene pipeline: the drawn fragment's translation.
    pub(crate) fragment_translation_bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) output_transform_bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) image_linear_sampler: wgpu::Sampler,
    pub(crate) image_nearest_sampler: wgpu::Sampler,
    pub(crate) text_atlas_sampler: wgpu::Sampler,
    pub(crate) text_mask_table: wgpu::Buffer,
    pub(crate) text_quad_buffer: wgpu::Buffer,
    /// One transparent triangle covering the whole target, drawn by the
    /// damage clear pipeline under a scissor.
    pub(crate) clear_triangle_buffer: wgpu::Buffer,
    pub(crate) dual_source_blending_enabled: bool,
}

pub(crate) fn clipped_depth_stencil() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: STENCIL_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
        stencil: wgpu::StencilState {
            front: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Keep,
            },
            back: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op: wgpu::StencilOperation::Keep,
            },
            read_mask: u32::MAX,
            write_mask: 0,
        },
        bias: wgpu::DepthBiasState::default(),
    }
}

impl SharedRenderer {
    pub(crate) fn pipeline(&mut self, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::Solid)
    }

    pub(crate) fn clipped_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::Clipped)
    }

    pub(crate) fn clip_pipeline(&mut self, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::ClipMask)
    }

    /// Writes transparent black over its scissor, for clearing a damaged
    /// region of a target that keeps its other pixels.
    pub(crate) fn clear_rect_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::ClearRect)
    }

    pub(crate) fn image_pipeline(&mut self, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::Textured)
    }

    pub(crate) fn clipped_image_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::TexturedClipped)
    }

    pub(crate) fn text_atlas_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::TextAtlas)
    }

    pub(crate) fn clipped_text_atlas_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::TextAtlasClipped)
    }

    pub(crate) fn analytic_path_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::AnalyticPath)
    }

    pub(crate) fn clipped_analytic_path_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::AnalyticPathClipped)
    }

    pub(crate) fn widget_shader_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::WidgetShader)
    }

    pub(crate) fn clipped_widget_shader_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::WidgetShaderClipped)
    }

    pub(crate) fn rounded_rect_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::RoundedRect)
    }

    pub(crate) fn clipped_rounded_rect_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::RoundedRectClipped)
    }

    pub(crate) fn gradient_rect_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::GradientRect)
    }

    pub(crate) fn clipped_gradient_rect_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::GradientRectClipped)
    }

    pub(crate) fn output_transform_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipeline_for(format, PipelineKind::OutputTransform)
    }

    fn pipeline_key(&self, format: wgpu::TextureFormat, kind: PipelineKind) -> PipelineKey {
        let fit = if kind == PipelineKind::OutputTransform
            || kind == PipelineKind::ClipMask
            || kind == PipelineKind::ClearRect
            || target_keeps_extended_range(format)
        {
            SdrFit::None
        } else {
            self.sdr_fit
        };
        // Text pipelines compile differently with dual-source blending, and
        // offscreen renderers share pipelines, so the variant is part of the
        // key: a single-source text pipeline must never serve LCD text.
        let dual_source = matches!(
            kind,
            PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped
        ) && self.dual_source_blending_enabled;
        (format, kind, fit, dual_source)
    }

    /// Warm the expensive, less commonly used pipelines after presenting the
    /// first frame. The worker owns clones of this device and its layouts.
    /// Each key has its own cell, so a gradient never waits for the picker.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prepare_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        workers: &mut PipelineWorkers,
    ) {
        self.prepare_pipeline_group(
            workers,
            format,
            // The first partial redraw can arrive long after startup.
            // Compile its clear pass off the submitting thread as well.
            &[
                PipelineKind::ClearRect,
                PipelineKind::WidgetShader,
                PipelineKind::GradientRect,
            ],
        );
    }

    /// Compile the common Android first-frame pipelines concurrently with
    /// layout. Each worker owns only GPU resources, never the native surface.
    #[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
    pub(crate) fn prepare_initial_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        workers: &mut PipelineWorkers,
    ) {
        for kind in [
            PipelineKind::RoundedRect,
            PipelineKind::TextAtlas,
            PipelineKind::AnalyticPath,
        ] {
            self.prepare_pipeline_group(workers, format, &[kind]);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_pipeline_group(
        &mut self,
        workers: &mut PipelineWorkers,
        format: wgpu::TextureFormat,
        kinds: &[PipelineKind],
    ) {
        let mut jobs = Vec::new();
        for &kind in kinds {
            let key = self.pipeline_key(format, kind);
            if !self.pipelines.contains_key(&key) && !self.preparing.contains_key(&key) {
                let ready = std::sync::Arc::new(std::sync::OnceLock::new());
                self.preparing.insert(key, ready.clone());
                jobs.push((key, ready));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let mut worker = self.clone();
        worker.preparing.clear();
        worker.collect_pipeline_timings = false;
        // If spawning fails, first use initializes the same cells inline.
        if let Ok(thread) = std::thread::Builder::new()
            .name("sui-pipelines".into())
            .spawn(move || {
                for (key, ready) in jobs {
                    ready.get_or_init(|| worker.pipeline_sync(key).clone());
                }
            })
        {
            workers.0.retain(|worker| !worker.is_finished());
            workers.0.push(thread);
        }
    }

    pub(crate) fn pipeline_for(
        &mut self,
        format: wgpu::TextureFormat,
        kind: PipelineKind,
    ) -> &wgpu::RenderPipeline {
        let key = self.pipeline_key(format, kind);
        #[cfg(not(target_arch = "wasm32"))]
        if !self.preparing.is_empty()
            && let Some(ready) = self.preparing.remove(&key)
        {
            // Only wait if this exact variant is already being built. An
            // unstarted job can instead be claimed by the rendering thread.
            let started = (self.collect_pipeline_timings && ready.get().is_none())
                .then(web_time::Instant::now);
            let mut built_here = false;
            let pipeline = ready.get_or_init(|| {
                built_here = true;
                self.pipeline_sync(key).clone()
            });
            if !built_here && let Some(started) = started {
                self.pipeline_create_time_us += started.elapsed().as_micros() as u64;
            }
            return self
                .pipelines
                .entry(key)
                .or_insert_with(|| pipeline.clone());
        }
        self.pipeline_sync(key)
    }

    fn pipeline_sync(&mut self, key: PipelineKey) -> &wgpu::RenderPipeline {
        let (format, kind, fit, _) = key;
        let offscreen = self.offscreen;
        let created = !self.pipelines.contains_key(&key);
        let pipeline = self.pipelines.entry(key).or_insert_with(|| {
            let fit_constants = [("SDR_FIT", f64::from(fit.shader_value()))];
            let started = self.collect_pipeline_timings.then(web_time::Instant::now);
            let shader_label = match kind {
                PipelineKind::Solid
                | PipelineKind::Clipped
                | PipelineKind::ClipMask
                | PipelineKind::ClearRect => "SUI solid scene shader",
                PipelineKind::Textured | PipelineKind::TexturedClipped => {
                    "SUI textured scene shader"
                }
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped => "SUI text atlas shader",
                PipelineKind::AnalyticPath | PipelineKind::AnalyticPathClipped => {
                    "SUI analytic path shader"
                }
                PipelineKind::WidgetShader | PipelineKind::WidgetShaderClipped => {
                    "SUI widget shader"
                }
                PipelineKind::RoundedRect | PipelineKind::RoundedRectClipped => {
                    "SUI rounded rect shader"
                }
                PipelineKind::GradientRect | PipelineKind::GradientRectClipped => {
                    "SUI gradient rect shader"
                }
                PipelineKind::OutputTransform => "SUI output transform shader",
            };
            let shader_source = match kind {
                PipelineKind::Solid
                | PipelineKind::Clipped
                | PipelineKind::ClipMask
                | PipelineKind::ClearRect => SHADER_SOURCE,
                PipelineKind::Textured | PipelineKind::TexturedClipped => TEXTURED_SHADER_SOURCE,
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped
                    if self.dual_source_blending_enabled =>
                {
                    TEXT_ATLAS_DUAL_SOURCE_SHADER_SOURCE
                }
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped => {
                    TEXT_ATLAS_SHADER_SOURCE
                }
                PipelineKind::AnalyticPath | PipelineKind::AnalyticPathClipped => {
                    ANALYTIC_PATH_SHADER_SOURCE
                }
                PipelineKind::WidgetShader | PipelineKind::WidgetShaderClipped => {
                    WIDGET_SHADER_SOURCE
                }
                PipelineKind::RoundedRect | PipelineKind::RoundedRectClipped => {
                    ROUNDED_RECT_SHADER_SOURCE
                }
                PipelineKind::GradientRect | PipelineKind::GradientRectClipped => {
                    GRADIENT_RECT_SHADER_SOURCE
                }
                PipelineKind::OutputTransform => OUTPUT_TRANSFORM_SHADER_SOURCE,
            };
            let shader = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(shader_label),
                    source: wgpu::ShaderSource::Wgsl(shader_source.into()),
                });

            let depth_stencil = match kind {
                PipelineKind::Solid
                | PipelineKind::Textured
                | PipelineKind::TextAtlas
                | PipelineKind::AnalyticPath
                | PipelineKind::WidgetShader
                | PipelineKind::RoundedRect
                | PipelineKind::GradientRect
                | PipelineKind::ClearRect
                | PipelineKind::OutputTransform => None,
                PipelineKind::Clipped
                | PipelineKind::TexturedClipped
                | PipelineKind::TextAtlasClipped
                | PipelineKind::AnalyticPathClipped
                | PipelineKind::WidgetShaderClipped
                | PipelineKind::RoundedRectClipped
                | PipelineKind::GradientRectClipped => Some(clipped_depth_stencil()),
                PipelineKind::ClipMask => Some(wgpu::DepthStencilState {
                    format: STENCIL_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState {
                        front: wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Equal,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: wgpu::StencilOperation::IncrementClamp,
                        },
                        back: wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Equal,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: wgpu::StencilOperation::IncrementClamp,
                        },
                        read_mask: u32::MAX,
                        write_mask: u32::MAX,
                    },
                    bias: wgpu::DepthBiasState::default(),
                }),
            };
            let blend = match kind {
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped
                    if self.dual_source_blending_enabled =>
                {
                    wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Src1,
                            dst_factor: wgpu::BlendFactor::OneMinusSrc1,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }
                }
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped => wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                },
                PipelineKind::OutputTransform | PipelineKind::ClearRect => {
                    wgpu::BlendState::REPLACE
                }
                PipelineKind::Solid
                | PipelineKind::Clipped
                | PipelineKind::Textured
                | PipelineKind::TexturedClipped
                | PipelineKind::AnalyticPath
                | PipelineKind::AnalyticPathClipped
                | PipelineKind::WidgetShader
                | PipelineKind::WidgetShaderClipped
                | PipelineKind::RoundedRect
                | PipelineKind::RoundedRectClipped
                | PipelineKind::GradientRect
                | PipelineKind::GradientRectClipped
                | PipelineKind::ClipMask => wgpu::BlendState::ALPHA_BLENDING,
            };
            let fragment_targets = [Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: if kind == PipelineKind::ClipMask {
                    wgpu::ColorWrites::empty()
                } else {
                    wgpu::ColorWrites::ALL
                },
            })];
            let layout = match kind {
                PipelineKind::Textured
                | PipelineKind::TexturedClipped
                | PipelineKind::TextAtlas
                | PipelineKind::TextAtlasClipped => {
                    let is_text = matches!(
                        kind,
                        PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped
                    );
                    // Text samples a texture_2d_array (one layer per atlas page); images use a
                    // plain texture_2d. They therefore need different bind group layouts.
                    let bind_group_layout = if is_text {
                        &self.text_atlas_array_bind_group_layout
                    } else {
                        &self.image_bind_group_layout
                    };
                    Some(
                        self.device
                            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                label: Some(if is_text {
                                    "SUI text atlas pipeline layout"
                                } else {
                                    "SUI textured scene pipeline layout"
                                }),
                                bind_group_layouts: &[
                                    Some(&self.fragment_translation_bind_group_layout),
                                    Some(bind_group_layout),
                                ],
                                immediate_size: 0,
                            }),
                    )
                }
                PipelineKind::AnalyticPath | PipelineKind::AnalyticPathClipped => Some(
                    self.device
                        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                            label: Some("SUI analytic path pipeline layout"),
                            bind_group_layouts: &[
                                Some(&self.fragment_translation_bind_group_layout),
                                Some(&self.analytic_path_bind_group_layout),
                            ],
                            immediate_size: 0,
                        }),
                ),
                PipelineKind::OutputTransform => Some(self.device.create_pipeline_layout(
                    &wgpu::PipelineLayoutDescriptor {
                        label: Some("SUI output transform pipeline layout"),
                        bind_group_layouts: &[Some(&self.output_transform_bind_group_layout)],
                        immediate_size: 0,
                    },
                )),
                PipelineKind::Solid
                | PipelineKind::Clipped
                | PipelineKind::WidgetShader
                | PipelineKind::WidgetShaderClipped
                | PipelineKind::RoundedRect
                | PipelineKind::RoundedRectClipped
                | PipelineKind::GradientRect
                | PipelineKind::GradientRectClipped
                | PipelineKind::ClipMask
                | PipelineKind::ClearRect => Some(self.device.create_pipeline_layout(
                    &wgpu::PipelineLayoutDescriptor {
                        label: Some("SUI scene pipeline layout"),
                        bind_group_layouts: &[Some(&self.fragment_translation_bind_group_layout)],
                        immediate_size: 0,
                    },
                )),
            };
            let compact_vertex_layouts = [Some(CompactVertex::layout())];
            let solid_vertex_layouts = [Some(SolidVertex::layout())];
            let extended_vertex_layouts = [
                Some(TextAtlasQuadVertex::layout()),
                Some(ExtendedQuadInstance::layout()),
            ];
            let analytic_vertex_layouts = [
                Some(TextAtlasQuadVertex::layout()),
                Some(AnalyticQuadInstance::layout()),
            ];
            let text_vertex_layouts = [
                Some(TextAtlasQuadVertex::layout()),
                Some(TextAtlasInstance::layout()),
            ];
            let vertex_buffers = match kind {
                PipelineKind::TextAtlas | PipelineKind::TextAtlasClipped => {
                    &text_vertex_layouts[..]
                }
                PipelineKind::OutputTransform => &[][..],
                PipelineKind::Solid
                | PipelineKind::Clipped
                | PipelineKind::ClipMask
                | PipelineKind::ClearRect => &solid_vertex_layouts[..],
                PipelineKind::AnalyticPath | PipelineKind::AnalyticPathClipped => {
                    &analytic_vertex_layouts[..]
                }
                PipelineKind::RoundedRect
                | PipelineKind::RoundedRectClipped
                | PipelineKind::GradientRect
                | PipelineKind::GradientRectClipped => &extended_vertex_layouts[..],
                _ => &compact_vertex_layouts[..],
            };

            let pipeline = self
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(match kind {
                        PipelineKind::Solid => "SUI solid scene pipeline",
                        PipelineKind::Clipped => "SUI clipped scene pipeline",
                        PipelineKind::Textured => "SUI textured scene pipeline",
                        PipelineKind::TexturedClipped => "SUI clipped textured scene pipeline",
                        PipelineKind::TextAtlas => "SUI text atlas pipeline",
                        PipelineKind::TextAtlasClipped => "SUI clipped text atlas pipeline",
                        PipelineKind::AnalyticPath => "SUI analytic path pipeline",
                        PipelineKind::AnalyticPathClipped => "SUI clipped analytic path pipeline",
                        PipelineKind::WidgetShader => "SUI widget shader pipeline",
                        PipelineKind::WidgetShaderClipped => "SUI clipped widget shader pipeline",
                        PipelineKind::RoundedRect => "SUI rounded rect pipeline",
                        PipelineKind::RoundedRectClipped => "SUI clipped rounded rect pipeline",
                        PipelineKind::GradientRect => "SUI gradient rect pipeline",
                        PipelineKind::GradientRectClipped => "SUI clipped gradient rect pipeline",
                        PipelineKind::ClipMask => "SUI clip mask pipeline",
                        PipelineKind::ClearRect => "SUI damage clear pipeline",
                        PipelineKind::OutputTransform => "SUI output transform pipeline",
                    }),
                    layout: layout.as_ref(),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        buffers: vertex_buffers,
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: match kind {
                        PipelineKind::Solid
                        | PipelineKind::Clipped
                        | PipelineKind::Textured
                        | PipelineKind::TexturedClipped
                        | PipelineKind::TextAtlas
                        | PipelineKind::TextAtlasClipped
                        | PipelineKind::AnalyticPath
                        | PipelineKind::AnalyticPathClipped
                        | PipelineKind::WidgetShader
                        | PipelineKind::WidgetShaderClipped
                        | PipelineKind::RoundedRect
                        | PipelineKind::RoundedRectClipped
                        | PipelineKind::GradientRect
                        | PipelineKind::GradientRectClipped
                        | PipelineKind::ClipMask
                        | PipelineKind::ClearRect
                        | PipelineKind::OutputTransform => Some(wgpu::FragmentState {
                            module: &shader,
                            entry_point: Some("fs_main"),
                            targets: &fragment_targets,
                            compilation_options: wgpu::PipelineCompilationOptions {
                                constants: if fit == SdrFit::None {
                                    &[]
                                } else {
                                    &fit_constants
                                },
                                ..wgpu::PipelineCompilationOptions::default()
                            },
                        }),
                    },
                    multiview_mask: None,
                    cache: None,
                });
            if let Some(started) = started {
                self.pipeline_create_time_us += started.elapsed().as_micros() as u64;
                self.pipeline_create_count += 1;
            }
            pipeline
        });
        if created && offscreen {
            crate::device::share_offscreen_pipeline(key, pipeline);
        }
        pipeline
    }
}

/// A compiled pipeline's target format, kind, color fit, and whether it is
/// the dual-source variant of a text pipeline.
pub(crate) type PipelineKey = (wgpu::TextureFormat, PipelineKind, SdrFit, bool);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PipelineKind {
    Solid,
    Clipped,
    Textured,
    TexturedClipped,
    TextAtlas,
    TextAtlasClipped,
    AnalyticPath,
    AnalyticPathClipped,
    WidgetShader,
    WidgetShaderClipped,
    RoundedRect,
    RoundedRectClipped,
    GradientRect,
    GradientRectClipped,
    ClipMask,
    ClearRect,
    OutputTransform,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub(crate) position: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) tex_coords: [f32; 2],
    pub(crate) shader_params: [f32; 4],
    pub(crate) shader_params2: [f32; 4], // radii [tl, tr, br, bl]
    pub(crate) shader_params3: [f32; 4], // [border_w, shadow_sigma, shadow_dx_local, shadow_dy_local]
    pub(crate) shader_params4: [f32; 4], // border_color rgba (linear)
}

/// A rectangular clip that keeps every pixel: framebuffer-pixel edges
/// `(min_x, min_y, max_x, max_y)` as the scene shaders read them.
pub(crate) const NO_CLIP: [f32; 4] = [-1.0e30, -1.0e30, 1.0e30, 1.0e30];

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct CompactVertex {
    pub(crate) position: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) tex_coords: [f32; 2],
    pub(crate) shader_params: [f32; 4],
    pub(crate) clip: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct SolidVertex {
    pub(crate) position: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) clip: [f32; 4],
}

impl From<Vertex> for SolidVertex {
    fn from(vertex: Vertex) -> Self {
        Self {
            position: vertex.position,
            color: vertex.color,
            clip: NO_CLIP,
        }
    }
}

impl SolidVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4, 2 => Float32x4];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct ExtendedQuadInstance {
    pub(crate) ndc_min: [f32; 2],
    // Opposite corner and the two cross-axis components of the quad.
    pub(crate) ndc_extent: [f32; 4],
    pub(crate) local_min: [f32; 2],
    pub(crate) local_max: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) shader_params: [f32; 4],
    pub(crate) shader_params2: [f32; 4],
    pub(crate) shader_params3: [f32; 4],
    pub(crate) shader_params4: [f32; 4],
    pub(crate) clip: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct AnalyticQuadInstance {
    pub(crate) ndc_min: [f32; 2],
    // Opposite corner and the two cross-axis components of the quad.
    pub(crate) ndc_extent: [f32; 4],
    pub(crate) scene_min: [f32; 2],
    pub(crate) scene_max: [f32; 2],
    pub(crate) color: [f32; 4],
    pub(crate) path_index: u32,
    pub(crate) clip: [f32; 4],
}

impl AnalyticQuadInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        1 => Float32x2,
        2 => Float32x4,
        3 => Float32x2,
        4 => Float32x2,
        5 => Float32x4,
        6 => Uint32,
        7 => Float32x4,
    ];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

impl ExtendedQuadInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
        1 => Float32x2,
        2 => Float32x4,
        3 => Float32x2,
        4 => Float32x2,
        5 => Float32x4,
        6 => Float32x4,
        7 => Float32x4,
        8 => Float32x4,
        9 => Float32x4,
        10 => Float32x4,
    ];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

impl From<Vertex> for CompactVertex {
    fn from(vertex: Vertex) -> Self {
        Self {
            position: vertex.position,
            color: vertex.color,
            tex_coords: vertex.tex_coords,
            shader_params: vertex.shader_params,
            clip: NO_CLIP,
        }
    }
}

impl CompactVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x4,
        2 => Float32x2,
        3 => Float32x4,
        4 => Float32x4,
    ];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

impl Vertex {
    pub(crate) fn basic(
        position: [f32; 2],
        color: [f32; 4],
        tex_coords: [f32; 2],
        shader_params: [f32; 4],
    ) -> Self {
        Self {
            position,
            color,
            tex_coords,
            shader_params,
            shader_params2: [0.0; 4],
            shader_params3: [0.0; 4],
            shader_params4: [0.0; 4],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct TextAtlasQuadVertex {
    pub(crate) local_pos: [f32; 2],
}

impl TextAtlasQuadVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x2];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }

    pub(crate) fn unit_quad() -> [Self; 6] {
        [
            Self {
                local_pos: [0.0, 0.0],
            },
            Self {
                local_pos: [1.0, 0.0],
            },
            Self {
                local_pos: [0.0, 1.0],
            },
            Self {
                local_pos: [0.0, 1.0],
            },
            Self {
                local_pos: [1.0, 0.0],
            },
            Self {
                local_pos: [1.0, 1.0],
            },
        ]
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct TextAtlasInstance {
    pub(crate) top_left: [f32; 2],
    pub(crate) x_axis: [f32; 2],
    pub(crate) y_axis: [f32; 2],
    pub(crate) uv_min: [u16; 2],
    pub(crate) uv_max: [u16; 2],
    pub(crate) color: [f32; 4],
    // LCD enabled, LCD mask, coverage policy plus A8 table row, atlas kind.
    // See text_atlas.wgsl for the per-instance encoding.
    pub(crate) coverage_flags: [u8; 4],
    pub(crate) coverage_parameter: f32,
    /// The low byte selects the atlas page. Encoded compositing stores
    /// RGB8 paper or the gradient slope in the remaining bits.
    pub(crate) layer: u32,
    /// The draw's rectangular clip; see `NO_CLIP`.
    pub(crate) clip: [f32; 4],
}

// The remaining three bytes of the page word can carry an sRGB background.
const _: () = assert!(crate::text::TEXT_ATLAS_MAX_PAGES <= 256);

impl TextAtlasInstance {
    pub(crate) fn needs_backdrop(&self) -> bool {
        self.coverage_flags[2] & crate::text_engine::SAMPLE_BACKDROP != 0
    }

    /// This glyph's page across both atlases (see `TextAtlasKind::page_slot`).
    pub(crate) fn atlas_page_slot(&self) -> usize {
        use crate::text::TextAtlasKind;
        let kind = if self.coverage_flags[3] == TextAtlasKind::Color.shader_index() {
            TextAtlasKind::Color
        } else {
            TextAtlasKind::Mask
        };
        kind.page_slot((self.layer & 0xff) as usize)
    }

    const ATTRIBUTES: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
        1 => Float32x2,
        2 => Float32x2,
        3 => Float32x2,
        4 => Unorm16x2,
        5 => Unorm16x2,
        6 => Float32x4,
        7 => Uint8x4,
        8 => Float32,
        9 => Uint32,
        10 => Float32x4
    ];

    pub(crate) fn layout<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TessellatedPoint;

impl FillVertexConstructor<[f32; 2]> for TessellatedPoint {
    fn new_vertex(&mut self, vertex: FillVertex<'_>) -> [f32; 2] {
        let position = vertex.position();
        [position.x, position.y]
    }
}

impl StrokeVertexConstructor<[f32; 2]> for TessellatedPoint {
    fn new_vertex(&mut self, vertex: StrokeVertex<'_, '_>) -> [f32; 2] {
        let position = vertex.position();
        [position.x, position.y]
    }
}
