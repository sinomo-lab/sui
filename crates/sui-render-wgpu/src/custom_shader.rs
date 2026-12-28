//! Application fragment draws and GPU-local, isolated subtree render passes.
mod input;
mod program;

use self::input::EffectInput;
use self::program::{Program, ProgramKey, uniform_data};
use crate::WgpuRenderer;
use crate::draw::{DrawOpArena, PreparedSceneSubmission};
use crate::gpu::SharedRenderer;
use lru::LruCache;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::Arc;
use sui_core::{Error, Rect, Result, WindowId};
use sui_scene::{Scene, SceneFrame, Shader, TextRenderSettings};

const MAX_EFFECT_DEPTH: usize = 8;
const PROGRAM_CAPACITY: usize = 64;

#[derive(Debug)]
pub(crate) struct ShaderDraw {
    pub rect: Rect,
    pub shader: Shader,
    pub input: Option<Arc<Scene>>,
    pub text_policy: Option<TextRenderSettings>,
}

impl DrawOpArena {
    pub(crate) fn shader_draw(
        &mut self,
        rect: Rect,
        shader: &Shader,
        input: Option<&Arc<Scene>>,
        text_policy: Option<TextRenderSettings>,
    ) -> usize {
        let draws = Arc::make_mut(self.shaders.get_or_insert_with(Default::default));
        // A procedural quad carries its own UVs and position. Consecutive
        // quads with identical inputs can share one binding and draw call.
        if input.is_none()
            && let Some(last) = draws.last()
            && last.input.is_none()
            && last.rect.size == rect.size
            && &last.shader == shader
        {
            return Arc::as_ptr(last) as usize;
        }
        let draw = Arc::new(ShaderDraw {
            rect,
            shader: shader.clone(),
            input: input.cloned(),
            text_policy,
        });
        // The arena keeps this allocation alive as long as its batches can
        // refer to it. Grouping packets clones the same Arc.
        let id = Arc::as_ptr(&draw) as usize;
        draws.push(draw);
        id
    }
}

/// Created only for frames with visible custom draws. Keep the same registry
/// snapshots as the outer frame, even for nested text and external images.
pub(crate) struct ShaderInputs {
    frame: SceneFrame,
    draws: Vec<Arc<ShaderDraw>>,
}

impl ShaderInputs {
    pub(crate) fn collect(
        pending: &mut Option<Box<Self>>,
        frame: &SceneFrame,
        draws: &[Arc<ShaderDraw>],
    ) {
        pending
            .get_or_insert_with(|| {
                Box::new(Self {
                    frame: SceneFrame {
                        window_id: frame.window_id,
                        viewport: frame.viewport,
                        surface_size: frame.surface_size,
                        scale_factor: frame.scale_factor,
                        dirty_regions: Vec::new(),
                        layer_updates: Vec::new(),
                        scene: Scene::new(),
                        font_registry: frame.font_registry.clone(),
                        image_registry: frame.image_registry.clone(),
                        text_layout_registry: frame.text_layout_registry.clone(),
                    },
                    draws: Vec::new(),
                })
            })
            .draws
            .extend_from_slice(draws);
    }
}

#[derive(Clone)]
pub(crate) struct PreparedShader {
    program: Arc<Program>,
    pub bind_group: wgpu::BindGroup,
}

impl PreparedShader {
    pub(crate) fn pipeline(
        &self,
        shared: &mut SharedRenderer,
        format: wgpu::TextureFormat,
        clipped: bool,
    ) -> wgpu::RenderPipeline {
        self.program.pipeline(shared, format, clipped)
    }
}

/// GPU allocations are reused by visible draw order. Moving or replacing a
/// widget never confers a cache hit by itself. Compare the actual inputs.
#[derive(Default)]
struct DrawSlot {
    binding: Option<Binding>,
    input: Option<Box<EffectInput>>,
}

struct Binding {
    prepared: PreparedShader,
    views: Vec<wgpu::TextureView>,
    buffer: wgpu::Buffer,
    values: Vec<[f32; 4]>,
}

impl DrawSlot {
    fn bind(
        &mut self,
        renderer: &mut WgpuRenderer,
        encoder: &mut wgpu::CommandEncoder,
        program: Arc<Program>,
        views: Vec<wgpu::TextureView>,
        values: &[[f32; 4]],
    ) -> PreparedShader {
        let shared = renderer.shared.as_ref().expect("device initialized");
        let binding = self.binding.get_or_insert_with(|| {
            let buffer = shared.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("SUI shader uniforms"),
                size: std::mem::size_of_val(values) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shared.image_linear_sampler),
                },
            ];
            entries.extend(
                views
                    .iter()
                    .enumerate()
                    .map(|(i, view)| wgpu::BindGroupEntry {
                        binding: 2 + i as u32,
                        resource: wgpu::BindingResource::TextureView(view),
                    }),
            );
            let bind_group = shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("SUI custom shader draw"),
                layout: &program.bindings,
                entries: &entries,
            });
            Binding {
                prepared: PreparedShader {
                    program,
                    bind_group,
                },
                views,
                buffer,
                values: Vec::new(),
            }
        });
        if binding.values != values {
            renderer.frame_resources.uploads.write_uniform(
                &shared.device,
                encoder,
                &binding.buffer,
                bytemuck::cast_slice(values),
            );
            binding.values.clear();
            binding.values.extend_from_slice(values);
        }
        binding.prepared.clone()
    }
}

pub(crate) struct ShaderCache {
    programs: LruCache<Arc<ProgramKey>, Arc<Program>>,
    windows: HashMap<WindowId, Vec<DrawSlot>>,
    uniforms: Vec<[f32; 4]>,
}

impl Default for ShaderCache {
    fn default() -> Self {
        Self {
            programs: LruCache::new(NonZeroUsize::new(PROGRAM_CAPACITY).unwrap()),
            windows: HashMap::new(),
            uniforms: Vec::new(),
        }
    }
}

impl ShaderCache {
    pub(crate) fn remove_window(&mut self, window: WindowId) {
        self.windows.remove(&window);
    }

    fn prepare(
        &mut self,
        renderer: &mut WgpuRenderer,
        encoder: &mut wgpu::CommandEncoder,
        submission: &mut PreparedSceneSubmission,
        inputs: ShaderInputs,
        slots: &mut Vec<DrawSlot>,
        depth: usize,
    ) -> Result<()> {
        let ShaderInputs { frame, draws } = inputs;
        let pixel_scale = [
            frame.surface_size.width / frame.viewport.width,
            frame.surface_size.height / frame.viewport.height,
        ];
        slots.resize_with(draws.len(), Default::default);
        for (slot, draw) in slots.iter_mut().zip(draws) {
            let id = Arc::as_ptr(&draw) as usize;
            let shared = renderer.shared.as_ref().expect("device initialized");
            let child = draw.input.is_some();
            let program = if let Some(binding) = &slot.binding
                && binding.prepared.program.key.matches(&draw.shader, child)
            {
                binding.prepared.program.clone()
            } else {
                let key = ProgramKey::new(&draw.shader, child)?;
                if let Some(program) = self.programs.get(&key) {
                    program.clone()
                } else {
                    let key = Arc::new(key);
                    let program = Arc::new(Program::compile(shared, key.clone())?);
                    self.programs.put(key, program.clone());
                    program
                }
            };
            let size = draw.rect.size;
            let extent = [
                (pixel_scale[0] * size.width).round().max(1.),
                (pixel_scale[1] * size.height).round().max(1.),
            ];
            let mut views = Vec::with_capacity(
                draw.shader.textures().len() + usize::from(draw.input.is_some()),
            );
            if let Some(scene) = &draw.input {
                if depth >= MAX_EFFECT_DEPTH {
                    return Err(Error::new(
                        "shader effects cannot be nested more than 8 levels deep",
                    ));
                }
                let limit = shared.device.limits().max_texture_dimension_2d;
                if extent.iter().any(|&v| v > limit as f32) {
                    return Err(Error::new(format!(
                        "shader effect exceeds the device texture limit ({limit})"
                    )));
                }
                let pixels = (extent[0] as u32, extent[1] as u32);
                let target = EffectInput::for_size(&mut slot.input, &shared.device, pixels);
                views.push(target.prepare(
                    self,
                    renderer,
                    encoder,
                    &frame,
                    &draw,
                    scene,
                    depth,
                    &mut submission.frame_stats,
                )?);
            } else {
                slot.input = None;
            }
            for (_, handle) in draw.shader.textures() {
                views.push(renderer.shader_texture(&frame.image_registry, *handle)?);
            }
            if slot
                .binding
                .as_ref()
                .is_some_and(|b| !Arc::ptr_eq(&b.prepared.program, &program) || b.views != views)
            {
                slot.binding = None;
            }
            uniform_data(
                &draw.shader,
                [size.width, size.height, extent[0], extent[1]],
                &mut self.uniforms,
            )?;
            let binding = slot.bind(renderer, encoder, program, views, &self.uniforms);
            submission.bindings.shaders.insert(id, binding);
            submission.frame_stats.custom_shader_draws += 1;
        }
        Ok(())
    }
}

impl WgpuRenderer {
    /// Check the shader schema, WGSL syntax and semantics for both direct
    /// drawing and subtree filtering without creating a device. Actual
    /// image availability is checked against the rendered frame.
    pub fn validate_shader(shader: &Shader) -> Result<()> {
        let direct = ProgramKey::new(shader, false)?;
        uniform_data(shader, [1.; 4], &mut Vec::new())?;
        // The two layouts differ by a texture. In particular, a reference
        // to the internal child texture would fail only at direct draw time.
        direct.checked_source()?;
        ProgramKey::new(shader, true)?.checked_source()?;
        Ok(())
    }

    pub(crate) fn prepare_custom_shaders(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        submission: &mut PreparedSceneSubmission,
        inputs: ShaderInputs,
    ) -> Result<()> {
        let mut cache = self.custom_shaders.take().unwrap_or_default();
        let window = inputs.frame.window_id;
        let mut slots = cache.windows.remove(&window).unwrap_or_default();
        // Discard only the unsubmitted slots on failure. Other windows can
        // keep their textures and already-compiled programs.
        let checkpoint = self.frame_resources.uploads.checkpoint();
        let result = cache.prepare(self, encoder, submission, inputs, &mut slots, 0);
        if result.is_ok() {
            cache.windows.insert(window, slots);
        } else {
            self.frame_resources.uploads.discard_after(checkpoint);
        }
        self.custom_shaders = Some(cache);
        result
    }
}
