//! Only SUI declares entry points, resource bindings and vertex attributes.
//! The application supplies ordinary WGSL functions, including `shade`.
use crate::gpu::{CompactVertex, SharedRenderer, clipped_depth_stencil};
use crate::output::{SdrFit, target_keeps_extended_range};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{Arc, Mutex};
use sui_core::{Error, Result};
use sui_scene::{Shader, ShaderUniform};

const MAX_SOURCE_BYTES: usize = 64 * 1024;
const MAX_UNIFORMS: usize = 32;
const MAX_TEXTURES: usize = 4;

const PRELUDE: &str = concat!(
    include_str!("../shaders/sdr_fit.wgsl"),
    include_str!("../shaders/sdr_target.wgsl"),
    include_str!("../shaders/fragment_translation.wgsl"),
    include_str!("../shaders/uv_vertex.wgsl")
);

const FRAGMENT: &str = r#"
@fragment
fn fs_main(in: VsOut) -> @location(0) vec4f {
    if !clip_contains(in.position, in.clip) { discard; }
    let result: vec4f = shade(in.tex_coords);
    return fit_straight(result * in.color);
}
"#;

fn binding_name(name: &str) -> Result<()> {
    if name.len() > 64
        || !name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || matches!(name, "size" | "resolution" | "child")
    {
        return Err(Error::new(format!(
            "invalid or reserved shader binding name {name:?}"
        )));
    }
    Ok(())
}

/// The layout is one 16-byte header and one slot per user value. Padding
/// scalars and vec2/vec3 here matches the @size declarations in WGSL.
pub(super) fn uniform_data(
    shader: &Shader,
    header: [f32; 4],
    values: &mut Vec<[f32; 4]>,
) -> Result<()> {
    values.clear();
    values.push(header);
    for (name, value) in shader.uniforms() {
        let slot = match *value {
            ShaderUniform::Float(x) => [x, 0., 0., 0.],
            ShaderUniform::Vec2([x, y]) => [x, y, 0., 0.],
            ShaderUniform::Vec3([x, y, z]) => [x, y, z, 0.],
            ShaderUniform::Vec4(v) => v,
        };
        if !slot.iter().all(|v| v.is_finite()) {
            return Err(Error::new(format!(
                "shader uniform {name:?} must be finite"
            )));
        }
        values.push(slot);
    }
    Ok(())
}

fn uniform_kind(value: &ShaderUniform) -> &'static str {
    match value {
        ShaderUniform::Float(_) => "f32",
        ShaderUniform::Vec2(_) => "vec2f",
        ShaderUniform::Vec3(_) => "vec3f",
        ShaderUniform::Vec4(_) => "vec4f",
    }
}

/// Source and binding *types* identify a program. Neither uniform values nor
/// image handles are part of the pipeline key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ProgramKey {
    source: Arc<str>,
    fields: Vec<(Arc<str>, &'static str)>,
    images: Vec<Arc<str>>,
    child: bool,
}

impl ProgramKey {
    pub(super) fn new(shader: &Shader, child: bool) -> Result<Self> {
        if shader.source().len() > MAX_SOURCE_BYTES
            || shader.uniforms().len() > MAX_UNIFORMS
            || shader.textures().len() > MAX_TEXTURES
        {
            return Err(Error::new(format!(
                "shader limit exceeded (up to {MAX_SOURCE_BYTES} WGSL bytes, {MAX_UNIFORMS} uniforms and {MAX_TEXTURES} textures)"
            )));
        }
        Ok(Self {
            source: shader.source().clone(),
            fields: shader
                .uniforms()
                .iter()
                .map(|(n, v)| (n.clone(), uniform_kind(v)))
                .collect(),
            images: shader.textures().iter().map(|(n, _)| n.clone()).collect(),
            child,
        })
    }

    pub(super) fn matches(&self, shader: &Shader, child: bool) -> bool {
        self.child == child
            && (Arc::ptr_eq(&self.source, shader.source()) || &self.source == shader.source())
            && self.fields.len() == shader.uniforms().len()
            && self.images.len() == shader.textures().len()
            && self
                .fields
                .iter()
                .zip(shader.uniforms())
                .all(|((name, kind), (n, v))| name == n && *kind == uniform_kind(v))
            && self
                .images
                .iter()
                .zip(shader.textures())
                .all(|(name, (n, _))| name == n)
    }

    fn texture_count(&self) -> usize {
        self.images.len() + usize::from(self.child)
    }

    pub(super) fn checked_source(&self) -> Result<String> {
        let mut code = String::from(PRELUDE);
        code.push_str("\nstruct SuiUniforms { size: vec2f, resolution: vec2f,\n");
        for (name, kind) in &self.fields {
            binding_name(name)?;
            writeln!(code, "    @align(16) @size(16) {name}: {kind},").unwrap();
        }
        code.push_str("}\n@group(1) @binding(0) var<uniform> uniforms: SuiUniforms;\n@group(1) @binding(1) var sui_sampler: sampler;\n");
        if self.child {
            // Blending into transparent black stores premultiplied color.
            // Filter before unpremultiplying to avoid dark edges.
            code.push_str(
                r#"
@group(1) @binding(2) var sui_child: texture_2d<f32>;
fn sample_child(uv: vec2f) -> vec4f {
    let c = textureSampleLevel(sui_child, sui_sampler, uv, 0.0);
    if c.a <= 0.0 { return vec4f(0.0); }
    return vec4f(c.rgb / c.a, c.a);
}
"#,
            );
        } else {
            code.push_str("fn sample_child(uv: vec2f) -> vec4f { return vec4f(0.0); }\n");
        }
        for (i, name) in self.images.iter().enumerate() {
            binding_name(name)?;
            if self.fields.iter().any(|(field, _)| field == name) {
                return Err(Error::new(format!(
                    "shader binding {name:?} is both a texture and a uniform"
                )));
            }
            let binding = 2 + usize::from(self.child) + i;
            writeln!(
                code,
                "@group(1) @binding({binding}) var sui_image_{name}: texture_2d<f32>;"
            )
            .unwrap();
            writeln!(code, "fn sample_{name}(uv: vec2f) -> vec4f {{ return textureSampleLevel(sui_image_{name}, sui_sampler, uv, 0.0); }}").unwrap();
        }
        code.push_str(&self.source);
        code.push_str(FRAGMENT);
        let module = naga::front::wgsl::parse_str(&code).map_err(|e| {
            Error::new(format!(
                "invalid custom shader WGSL: {}",
                e.emit_to_string(&code)
            ))
        })?;
        // The fragment translation, uniforms and sampler are the only
        // non-texture globals. Reject extra resources even when unused.
        if module.entry_points.len() != 2
            || module.global_variables.len() != 3 + self.texture_count()
            || module.overrides.len() != 1
        {
            return Err(Error::new(
                "custom shaders cannot declare entry points, global variables, resource bindings or overrides",
            ));
        }
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|e| {
            Error::new(format!(
                "invalid custom shader: {}",
                e.emit_to_string(&code)
            ))
        })?;
        // The shared group-0 offsets are visible to vertex shaders only.
        // Naga validates WGSL independently of the actual pipeline layout.
        let fragment = module
            .entry_points
            .iter()
            .position(|ep| ep.stage == naga::ShaderStage::Fragment)
            .ok_or_else(|| Error::new("custom shader has no fragment entry point"))?;
        for (handle, var) in module.global_variables.iter() {
            if var.binding.is_some_and(|b| b.group == 0)
                && !info.get_entry_point(fragment)[handle].is_empty()
            {
                return Err(Error::new(
                    "custom shaders cannot access the vertex translation binding",
                ));
            }
        }
        Ok(code)
    }
}

type PipelineKey = (wgpu::TextureFormat, bool, SdrFit);

pub(super) struct Program {
    pub(super) key: Arc<ProgramKey>,
    module: wgpu::ShaderModule,
    pub(super) bindings: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    pipelines: Mutex<HashMap<PipelineKey, wgpu::RenderPipeline>>,
}

impl Program {
    pub(super) fn compile(shared: &SharedRenderer, key: Arc<ProgramKey>) -> Result<Self> {
        let source = key.checked_source()?;
        let device = &shared.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SUI custom shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let mut entries = vec![
            binding(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(((key.fields.len() + 1) * 16) as u64),
                },
            ),
            binding(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ];
        for i in 0..key.texture_count() {
            entries.push(binding(
                2 + i as u32,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ));
        }
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("SUI custom shader bindings"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("SUI custom shader pipeline layout"),
            bind_group_layouts: &[
                Some(&shared.fragment_translation_bind_group_layout),
                Some(&bindings),
            ],
            immediate_size: 0,
        });
        Ok(Self {
            key,
            module,
            bindings,
            layout,
            pipelines: Mutex::default(),
        })
    }

    pub(super) fn pipeline(
        &self,
        shared: &mut SharedRenderer,
        format: wgpu::TextureFormat,
        clipped: bool,
    ) -> wgpu::RenderPipeline {
        let fit = if target_keeps_extended_range(format) {
            SdrFit::None
        } else {
            shared.sdr_fit
        };
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|p| p.into_inner());
        pipelines
            .entry((format, clipped, fit))
            .or_insert_with(|| {
                let start = shared.collect_pipeline_timings.then(web_time::Instant::now);
                let pipeline =
                    shared
                        .device
                        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some("SUI custom shader pipeline"),
                            layout: Some(&self.layout),
                            vertex: wgpu::VertexState {
                                module: &self.module,
                                entry_point: Some("vs_main"),
                                buffers: &[Some(CompactVertex::layout())],
                                compilation_options: Default::default(),
                            },
                            primitive: Default::default(),
                            depth_stencil: clipped.then(clipped_depth_stencil),
                            multisample: Default::default(),
                            fragment: Some(wgpu::FragmentState {
                                module: &self.module,
                                entry_point: Some("fs_main"),
                                targets: &[Some(wgpu::ColorTargetState {
                                    format,
                                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                                    write_mask: wgpu::ColorWrites::ALL,
                                })],
                                compilation_options: wgpu::PipelineCompilationOptions {
                                    constants: &[("SDR_FIT", f64::from(fit.shader_value()))],
                                    ..Default::default()
                                },
                            }),
                            multiview_mask: None,
                            cache: None,
                        });
                if let Some(start) = start {
                    shared.pipeline_create_count += 1;
                    shared.pipeline_create_time_us += start.elapsed().as_micros() as u64;
                }
                pipeline
            })
            .clone()
    }
}
