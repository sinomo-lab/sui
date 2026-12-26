use crate::WgpuRenderer;
use crate::draw::ImageBindGroupKey;
use crate::draw::ImageRasterSize;
use crate::draw::PreparedAnalyticPathResources;
use crate::geometry::AnalyticContourGpu;
use crate::geometry::AnalyticPathCpuData;
use crate::geometry::AnalyticPathMetaGpu;
use crate::geometry::AnalyticPointGpu;
use crate::gpu::SharedRenderer;
use crate::gpu::analytic_path_buffer_size;
use crate::gpu::grow_analytic_path_capacity;
use crate::text::TEXT_ATLAS_MAX_PAGES;
use crate::text::TextAtlasKind;
use crate::text_engine::TextEngine;
use crate::uploads::{FragmentBuffers, GpuUploads};
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use sui_core::Error;
use sui_core::ImageHandle;
use sui_core::Result;
use sui_scene::ImageSampling;
use sui_scene::RegisteredExternalImage;
use sui_scene::RegisteredImage;
use sui_scene::RegisteredImageFormat;
use web_time::Instant;

#[derive(Default)]
pub(crate) struct FrameResources {
    pub(crate) stencil: Option<StencilTarget>,
    pub(crate) analytic_path_arena: AnalyticPathArena,
    pub(crate) uploads: GpuUploads,
    pub(crate) fragments:
        HashMap<sui_core::WindowId, HashMap<crate::retained::RetainedPacketId, FragmentBuffers>>,
    pub(crate) output_transforms: HashMap<sui_core::WindowId, crate::output::CachedOutputTransform>,
    pub(crate) fragment_translations: HashMap<sui_core::WindowId, FragmentTranslationBuffer>,
    /// What each window drew last and whether its pixels can be reused.
    pub(crate) target_contents: HashMap<sui_core::WindowId, crate::damage::TargetContents>,
    /// Each packet's normalized-device bounds, kept until its geometry
    /// changes.
    pub(crate) packet_bounds: HashMap<sui_core::WindowId, PacketBounds>,
    pub(crate) fragment_groups: HashMap<
        sui_core::WindowId,
        HashMap<crate::retained::RetainedPacketId, crate::submission::FragmentGroup>,
    >,
}

/// A window's packets' normalized-device bounds, each with the geometry it
/// was measured from.
pub(crate) type PacketBounds = rustc_hash::FxHashMap<
    crate::retained::RetainedPacketId,
    (Arc<crate::draw::DrawOpArena>, [f32; 4]),
>;

/// NDC and framebuffer offsets, text projection correction and WGSL padding.
pub(crate) const FRAGMENT_TRANSLATION_SIZE: u64 = 32;

/// A window's fragment translations, one uniform slot per distinct offset in
/// a frame. Each window keeps its own buffer, so preparing one window cannot
/// overwrite offsets another window has not submitted yet.
pub(crate) struct FragmentTranslationBuffer {
    // Last staged bytes, including uniform alignment padding. Slots beyond
    // the current draw list remain valid until this buffer is replaced.
    contents: Vec<u8>,
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    capacity: usize,
}

/// The translations of one prepared frame: the bind group and each distinct
/// translation's dynamic offset into it.
#[derive(Clone)]
pub(crate) struct PreparedFragmentTranslations {
    pub(crate) bind_group: wgpu::BindGroup,
    slots: Vec<(sui_core::Vector, u32)>,
}

impl PreparedFragmentTranslations {
    /// The dynamic offset of `translation`, which `prepare` recorded.
    pub(crate) fn offset(&self, translation: sui_core::Vector) -> u32 {
        if translation == sui_core::Vector::ZERO {
            return 0;
        }
        self.slots
            .iter()
            .find(|(slot, _)| *slot == translation)
            .map_or(0, |(_, offset)| *offset)
    }

    /// Write `translations` (in logical pixels) into `window`'s uniform
    /// buffer. Slot 0 always holds no translation.
    pub(crate) fn prepare(
        shared: &SharedRenderer,
        buffers: &mut HashMap<sui_core::WindowId, FragmentTranslationBuffer>,
        uploads: &mut GpuUploads,
        window: sui_core::WindowId,
        translations: impl IntoIterator<Item = sui_core::Vector>,
        viewport: sui_core::Size,
        framebuffer_size: (u32, u32),
        scale_factor: f32,
    ) -> Self {
        let stride = (shared.device.limits().min_uniform_buffer_offset_alignment as u64)
            .max(FRAGMENT_TRANSLATION_SIZE);
        // Most frames only use slot zero. Keep it implicit so they need
        // neither a slot allocation nor a queue write.
        let mut slots = Vec::new();
        for translation in translations {
            if translation != sui_core::Vector::ZERO
                && slots.iter().all(|(slot, _)| *slot != translation)
            {
                slots.push((translation, ((slots.len() as u64 + 1) * stride) as u32));
            }
        }
        let required = slots.len() + 1;
        if buffers
            .get(&window)
            .is_none_or(|buffer| buffer.capacity < required)
        {
            let capacity = required.next_power_of_two().max(4);
            let buffer = shared.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("SUI fragment translations"),
                size: capacity as u64 * stride,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("SUI fragment translations"),
                layout: &shared.fragment_translation_bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(FRAGMENT_TRANSLATION_SIZE),
                    }),
                }],
            });
            buffers.insert(
                window,
                FragmentTranslationBuffer {
                    contents: Vec::new(),
                    buffer,
                    bind_group,
                    capacity,
                },
            );
        }
        let buffer = buffers
            .get_mut(&window)
            .expect("translation buffer allocated");
        let old_len = buffer.contents.len();
        let needed = slots.len() * stride as usize + FRAGMENT_TRANSLATION_SIZE as usize;
        let mut first = old_len;
        let mut end = 0;
        if needed > old_len {
            buffer.contents.resize(needed, 0);
            end = needed;
        }
        // Pixel-snapped glyphs are rasterized at the requested DPI. Avoid
        // stretching them to fill a fractionally rounded framebuffer. Keep
        // intentional scaling to a different target size intact.
        let correction = |logical: f32, pixels: u32| {
            let exact = logical * scale_factor;
            let delta = exact - pixels as f32;
            if pixels != 0 && delta.abs() <= 0.5 {
                delta / pixels as f32
            } else {
                0.
            }
        };
        let dx = correction(viewport.width, framebuffer_size.0);
        let dy = correction(viewport.height, framebuffer_size.1);
        for (translation, offset) in std::iter::once(&(sui_core::Vector::ZERO, 0)).chain(&slots) {
            // NDC offset for geometry, framebuffer pixels for clip rectangles.
            let ndc = [
                translation.x * 2.0 / viewport.width.max(1.0),
                -translation.y * 2.0 / viewport.height.max(1.0),
                translation.x * framebuffer_size.0.max(1) as f32 / viewport.width.max(1.0),
                translation.y * framebuffer_size.1.max(1) as f32 / viewport.height.max(1.0),
                dx,
                dy,
                0.,
                0.,
            ];
            let start = *offset as usize;
            let bytes = bytemuck::bytes_of(&ndc);
            let slot = &mut buffer.contents[start..start + bytes.len()];
            if slot != bytes {
                slot.copy_from_slice(bytes);
                first = first.min(start);
                end = end.max(start + bytes.len());
            }
        }
        if first < end {
            uploads.write_buffer(
                &shared.device,
                &buffer.buffer,
                first as u64,
                &buffer.contents[first..end],
            );
        }
        Self {
            bind_group: buffer.bind_group.clone(),
            slots,
        }
    }
}

#[derive(Default)]
pub(crate) struct AnalyticPathArena {
    pub(crate) bind_group: Option<wgpu::BindGroup>,
    pub(crate) meta_buffer: Option<wgpu::Buffer>,
    pub(crate) contour_buffer: Option<wgpu::Buffer>,
    pub(crate) point_buffer: Option<wgpu::Buffer>,
    pub(crate) meta_capacity: usize,
    pub(crate) contour_capacity: usize,
    pub(crate) point_capacity: usize,
    pub(crate) used_slots: usize,
    pub(crate) used_contours: usize,
    pub(crate) used_points: usize,
}

pub(crate) struct StencilTarget {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) size: (u32, u32),
}

/// Path clips only need a stencil; no pass tests depth. A stencil-only
/// format halves the attachment on GPUs that store it separately.
pub(crate) const STENCIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Stencil8;
pub(crate) const DEFAULT_FEATHER_WIDTH: f32 = 0.0;

pub(crate) struct ImageMipLevel {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) fn image_mip_level_count(width: u32, height: u32) -> u32 {
    width.max(height).max(1).ilog2() + 1
}

pub(crate) fn image_mip_chain(image: &RegisteredImage, mipmapped: bool) -> Vec<ImageMipLevel> {
    let mut levels = vec![ImageMipLevel {
        width: image.width(),
        height: image.height(),
        pixels: image.bytes().to_vec(),
    }];
    if !mipmapped {
        return levels;
    }

    while let Some(previous) = levels.last() {
        if previous.width == 1 && previous.height == 1 {
            break;
        }
        levels.push(downsample_rgba8_srgb(previous));
    }
    levels
}

pub(crate) fn downsample_rgba8_srgb(source: &ImageMipLevel) -> ImageMipLevel {
    let width = (source.width / 2).max(1);
    let height = (source.height / 2).max(1);
    let mut pixels = vec![0; width as usize * height as usize * 4];

    for y in 0..height {
        for x in 0..width {
            let mut premultiplied = [0.0f32; 3];
            let mut alpha_sum = 0.0f32;
            let mut sample_count = 0.0f32;
            let source_y_start = y * source.height / height;
            let source_y_end = ((y + 1) * source.height / height).max(source_y_start + 1);
            let source_x_start = x * source.width / width;
            let source_x_end = ((x + 1) * source.width / width).max(source_x_start + 1);
            for source_y in source_y_start..source_y_end {
                for source_x in source_x_start..source_x_end {
                    let offset = ((source_y * source.width + source_x) * 4) as usize;
                    let alpha = source.pixels[offset + 3] as f32 / 255.0;
                    for (channel, premultiplied_channel) in premultiplied.iter_mut().enumerate() {
                        *premultiplied_channel +=
                            srgb_u8_to_linear(source.pixels[offset + channel]) * alpha;
                    }
                    alpha_sum += alpha;
                    sample_count += 1.0;
                }
            }

            let output = ((y * width + x) * 4) as usize;
            let alpha = alpha_sum / sample_count.max(1.0);
            if alpha_sum > f32::EPSILON {
                for (channel, premultiplied_channel) in premultiplied.iter().enumerate() {
                    pixels[output + channel] =
                        linear_to_srgb_u8(*premultiplied_channel / alpha_sum);
                }
            }
            pixels[output + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    ImageMipLevel {
        width,
        height,
        pixels,
    }
}

pub(crate) fn srgb_u8_to_linear(value: u8) -> f32 {
    let value = value as f32 / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb_u8(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Bind group layout for the multi-page glyph atlases: a filtering sampler plus two
/// `texture_2d_array`s, the single-channel mask atlas and the RGBA color/LCD atlas (one layer
/// per atlas page). Distinct from the image layout, which is `D2`.
pub(crate) fn create_text_atlas_array_bind_group_layout(
    device: &wgpu::Device,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("SUI text atlas array bind group layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            text_atlas_texture_layout_entry(1),
            text_atlas_texture_layout_entry(2),
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(8 * 256),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

fn text_atlas_texture_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}
impl WgpuRenderer {
    pub(crate) fn registered_image_data_identity_eq(
        left: &RegisteredImage,
        right: &RegisteredImage,
    ) -> bool {
        left.width() == right.width()
            && left.height() == right.height()
            && left.format() == right.format()
            && left.shares_pixels(right)
    }

    pub(crate) fn write_registered_image_texture(
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        image: &RegisteredImage,
        mipmapped: bool,
        previous: Option<&RegisteredImage>,
    ) {
        if !mipmapped {
            let (x, y, width, height, pixels) =
                match previous.and_then(|p| image.rgba8_update_since(p)) {
                    Some(patch) => (
                        patch.x,
                        patch.y,
                        patch.width,
                        patch.height,
                        patch.pixels.as_slice(),
                    ),
                    None => (0, 0, image.width(), image.height(), image.bytes()),
                };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            return;
        }

        let mip_chain = image_mip_chain(image, mipmapped);
        for (mip_level, level) in mip_chain.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: mip_level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &level.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(level.width * 4),
                    rows_per_image: Some(level.height),
                },
                wgpu::Extent3d {
                    width: level.width,
                    height: level.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub(crate) fn ensure_image_bind_group(
        &mut self,
        key: ImageBindGroupKey,
        image: &RegisteredImage,
    ) -> Result<wgpu::BindGroup> {
        let texture_key = ImageTextureCacheKey::new(key, image);
        let mipmapped = texture_key.mipmapped;
        if let Some(cached) = self.image_cache.get_mut(&texture_key) {
            cached.last_used_frame = self.frames_rendered;
            cached.last_used_at = Instant::now();
            if Self::registered_image_data_identity_eq(&cached.image, image) {
                return Ok(Self::image_bind_group_for_sampling(cached, key.sampling));
            }
        }

        let rasterized;
        let upload_image = if image.is_svg() {
            rasterized = image
                .rasterize_svg_at_size(key.raster_size.width, key.raster_size.height)?
                .ok_or_else(|| Error::new("registered SVG lost its retained vector source"))?;
            &rasterized
        } else {
            image
        };

        if let Some(cached) = self.image_cache.get_mut(&texture_key)
            && cached.texture.width() == upload_image.width()
            && cached.texture.height() == upload_image.height()
            && cached.image.format() == image.format()
        {
            let shared = self
                .shared
                .as_ref()
                .expect("renderer shared state initialized");
            Self::write_registered_image_texture(
                &shared.queue,
                &cached.texture,
                upload_image,
                mipmapped,
                Some(&cached.image),
            );
            cached.image = image.clone();
            return Ok(Self::image_bind_group_for_sampling(cached, key.sampling));
        }

        let shared = self
            .shared
            .as_ref()
            .expect("renderer shared state initialized");
        let texture_format = match upload_image.format() {
            RegisteredImageFormat::Rgba8 => wgpu::TextureFormat::Rgba8UnormSrgb,
        };
        let mip_level_count = if mipmapped {
            image_mip_level_count(upload_image.width(), upload_image.height())
        } else {
            1
        };
        let texture = shared.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SUI image texture"),
            size: wgpu::Extent3d {
                width: upload_image.width(),
                height: upload_image.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: texture_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self::write_registered_image_texture(
            &shared.queue,
            &texture,
            upload_image,
            mipmapped,
            None,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let linear_bind_group =
            Self::create_image_bind_group(shared, &view, &shared.image_linear_sampler);
        let nearest_bind_group =
            Self::create_image_bind_group(shared, &view, &shared.image_nearest_sampler);
        let bind_group = match key.sampling {
            ImageSampling::Nearest => nearest_bind_group.clone(),
            ImageSampling::Linear => linear_bind_group.clone(),
        };

        self.image_cache.insert(
            texture_key,
            CachedImageTexture {
                bytes: texture_bytes(&texture),
                texture,
                view,
                linear_bind_group,
                nearest_bind_group,
                image: image.clone(),
                last_used_frame: self.frames_rendered,
                last_used_at: Instant::now(),
            },
        );

        Ok(bind_group)
    }

    /// Resolve through the same registry and upload path as a DrawImage.
    pub(crate) fn shader_texture(
        &mut self,
        registry: &sui_scene::ImageRegistry,
        handle: ImageHandle,
    ) -> Result<wgpu::TextureView> {
        if let Some(descriptor) = registry.get_external(handle) {
            return Ok(self.resolve_external_image(handle, *descriptor)?.view);
        }
        let image = registry.get(handle).ok_or_else(|| {
            Error::new(format!(
                "shader image handle {} is not registered",
                handle.get()
            ))
        })?;
        let key = ImageBindGroupKey {
            handle,
            sampling: ImageSampling::Linear,
            raster_size: crate::draw::ImageRasterSize {
                width: image.width(),
                height: image.height(),
            },
        };
        self.ensure_image_bind_group(key, image)?;
        Ok(self.image_cache[&ImageTextureCacheKey::new(key, image)]
            .view
            .clone())
    }

    fn resolve_external_image(
        &self,
        handle: ImageHandle,
        descriptor: RegisteredExternalImage,
    ) -> Result<crate::interop::WgpuExternalTextureEntry> {
        let entry = self
            .external_texture_registry
            .as_ref()
            .and_then(|registry| registry.resolve(handle))
            .ok_or_else(|| {
                Error::new(format!(
                    "external image handle {} has no WGPU texture registered",
                    handle.get()
                ))
            })?;
        if entry.descriptor != descriptor {
            return Err(Error::new(format!(
                "external image handle {} scene dimensions {}x{} do not match registered texture dimensions {}x{}",
                handle.get(),
                descriptor.width(),
                descriptor.height(),
                entry.descriptor.width(),
                entry.descriptor.height()
            )));
        }
        Ok(entry)
    }

    pub(crate) fn ensure_external_image_bind_group(
        &mut self,
        handle: ImageHandle,
        sampling: ImageSampling,
        descriptor: RegisteredExternalImage,
    ) -> Result<wgpu::BindGroup> {
        let entry = self.resolve_external_image(handle, descriptor)?;
        if let Some(cached) = self.external_image_cache.get(&handle)
            && cached.binding_revision == entry.binding_revision
        {
            return Ok(Self::external_image_bind_group_for_sampling(
                cached, sampling,
            ));
        }

        let shared = self
            .shared
            .as_ref()
            .expect("renderer shared state initialized");
        let linear_bind_group =
            Self::create_image_bind_group(shared, &entry.view, &shared.image_linear_sampler);
        let nearest_bind_group =
            Self::create_image_bind_group(shared, &entry.view, &shared.image_nearest_sampler);
        let bind_group = match sampling {
            ImageSampling::Nearest => nearest_bind_group.clone(),
            ImageSampling::Linear => linear_bind_group.clone(),
        };
        self.external_image_cache.insert(
            handle,
            CachedExternalTextureBindGroup {
                binding_revision: entry.binding_revision,
                linear_bind_group,
                nearest_bind_group,
            },
        );
        Ok(bind_group)
    }

    pub(crate) fn image_bind_group_for_sampling(
        cached: &CachedImageTexture,
        sampling: ImageSampling,
    ) -> wgpu::BindGroup {
        match sampling {
            ImageSampling::Nearest => cached.nearest_bind_group.clone(),
            ImageSampling::Linear => cached.linear_bind_group.clone(),
        }
    }

    pub(crate) fn external_image_bind_group_for_sampling(
        cached: &CachedExternalTextureBindGroup,
        sampling: ImageSampling,
    ) -> wgpu::BindGroup {
        match sampling {
            ImageSampling::Nearest => cached.nearest_bind_group.clone(),
            ImageSampling::Linear => cached.linear_bind_group.clone(),
        }
    }

    pub(crate) fn create_image_bind_group(
        shared: &SharedRenderer,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SUI image bind group"),
            layout: &shared.image_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
            ],
        })
    }

    pub(crate) fn ensure_text_atlas_bind_group(
        &mut self,
        text_engine: &mut TextEngine,
        collect_stats: bool,
    ) -> Result<(wgpu::BindGroup, TextAtlasBindGroupStats)> {
        let total_started = collect_stats.then(Instant::now);
        let upload_copy_started = collect_stats.then(Instant::now);
        let uploads = text_engine.take_atlas_uploads();
        let extents = TextAtlasKind::ALL.map(|kind| {
            let pages = text_engine.atlas.get(kind);
            TextAtlasArrayExtent::for_pages(pages.page_size(), pages.page_count())
        });
        let mut stats = TextAtlasBindGroupStats {
            upload_copy_time_us: upload_copy_started
                .map(|started| started.elapsed().as_micros() as u64)
                .unwrap_or(0),
            upload_bytes: if collect_stats {
                uploads
                    .iter()
                    .map(|(_, _, upload)| upload.byte_len() as u64)
                    .sum()
            } else {
                0
            },
            ..TextAtlasBindGroupStats::default()
        };

        // One persistent texture array per atlas; each atlas page is a layer. Glyph strips are
        // written directly to their layer -- no ring rotation, no full-texture forward-copy.
        let setup = self.ensure_text_atlas_arrays(extents)?;
        stats.allocate_time_us = setup.allocate_time_us;
        stats.clear_time_us = setup.clear_time_us;
        stats.copy_time_us = setup.copy_time_us;
        stats.create_bind_group_time_us = setup.create_bind_group_time_us;

        if !uploads.is_empty() {
            let shared = self
                .shared
                .as_ref()
                .expect("renderer shared state initialized");
            let cached = self
                .text_atlas_array
                .as_ref()
                .expect("text atlas arrays created above");
            let upload_write_started = collect_stats.then(Instant::now);
            // Clears are submitted before the writes below, which the queue runs first on
            // the next submission, so a recycled page is cleared before its new glyphs land.
            for kind in TextAtlasKind::ALL {
                let mut cleared = uploads
                    .iter()
                    .filter(|(upload_kind, _, upload)| *upload_kind == kind && upload.clear_texture)
                    .map(|(_, page, _)| *page as u32)
                    .peekable();
                if cleared.peek().is_some() {
                    let clear_started = collect_stats.then(Instant::now);
                    clear_text_atlas_pages(
                        &shared.device,
                        &shared.queue,
                        &cached.array(kind).texture,
                        cleared,
                    );
                    stats.clear_time_us +=
                        clear_started.map_or(0, |s| s.elapsed().as_micros() as u64);
                }
            }
            for (kind, page_index, upload) in &uploads {
                let texture = &cached.array(*kind).texture;
                for write in &upload.writes {
                    shared.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: write.offset.0,
                                y: write.offset.1,
                                z: *page_index as u32,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &write.pixels,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(write.extent.0 * kind.bytes_per_pixel() as u32),
                            rows_per_image: Some(write.extent.1),
                        },
                        wgpu::Extent3d {
                            width: write.extent.0,
                            height: write.extent.1,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            stats.upload_write_time_us = upload_write_started
                .map(|started| started.elapsed().as_micros() as u64)
                .unwrap_or(0);
        }

        let bind_group = self
            .text_atlas_array
            .as_ref()
            .map(|cached| cached.bind_group.clone())
            .ok_or_else(|| Error::new("text atlas bind group requested before any atlas upload"))?;
        stats.total_time_us = total_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        Ok((bind_group, stats))
    }

    /// Make sure the mask and color texture arrays have at least the given layers, recreating
    /// whichever has outgrown its texture and rebuilding the bind group that samples both.
    pub(crate) fn ensure_text_atlas_arrays(
        &mut self,
        extents: [TextAtlasArrayExtent; 2],
    ) -> Result<TextAtlasBindGroupStats> {
        let fits = |cached: &CachedTextAtlasTexture| {
            TextAtlasKind::ALL
                .into_iter()
                .zip(extents)
                .all(|(kind, extent)| cached.array(kind).holds(extent))
        };
        if self.text_atlas_array.as_ref().is_some_and(fits) {
            return Ok(TextAtlasBindGroupStats::default());
        }

        let shared = self
            .shared
            .as_ref()
            .expect("renderer shared state initialized before text atlas texture setup");
        let mut stats = TextAtlasBindGroupStats::default();
        let (old_mask, old_color) = match self.text_atlas_array.take() {
            Some(cached) => (Some(cached.mask), Some(cached.color)),
            None => (None, None),
        };
        let diagnostics = self.runtime_diagnostics_enabled;
        let mask = reuse_or_create_text_atlas_array(
            shared,
            TextAtlasKind::Mask,
            extents[0],
            old_mask,
            diagnostics,
            &mut stats,
        );
        let color = reuse_or_create_text_atlas_array(
            shared,
            TextAtlasKind::Color,
            extents[1],
            old_color,
            diagnostics,
            &mut stats,
        );

        let started = self.runtime_diagnostics_enabled.then(Instant::now);
        // A transparent texel when no destination copy is available.
        let bind_group =
            TextBackdrop::new(shared, &mask, &color, wgpu::TextureFormat::Rgba8Unorm, 1, 1).group;
        stats.create_bind_group_time_us = started.map_or(0, |s| s.elapsed().as_micros() as u64);

        self.text_atlas_array = Some(CachedTextAtlasTexture {
            backdrop: None,
            mask,
            color,
            bind_group,
        });
        Ok(stats)
    }

    pub(crate) fn prepare_analytic_path_resources(
        &mut self,
        analytic_paths: HashMap<u64, Arc<AnalyticPathCpuData>>,
        collect_stats: bool,
    ) -> Result<(
        Option<PreparedAnalyticPathResources>,
        AnalyticPathBindGroupStats,
    )> {
        if analytic_paths.is_empty() {
            return Ok((None, AnalyticPathBindGroupStats::default()));
        }

        let total_started = collect_stats.then(Instant::now);
        let shared = self
            .shared
            .as_ref()
            .expect("renderer shared state initialized");
        let mut slots = HashMap::with_capacity(analytic_paths.len());
        let mut pending = Vec::new();
        let mut visible_signatures = Vec::with_capacity(analytic_paths.len());
        let mut sorted_paths: Vec<_> = analytic_paths.into_iter().collect();
        sorted_paths.sort_unstable_by_key(|(signature, _)| *signature);

        for (signature, path) in sorted_paths {
            visible_signatures.push(signature);
            if let Some(cached) = self.analytic_path_cache.get_mut(&signature) {
                cached.last_used_frame = self.frames_rendered;
                slots.insert(signature, cached.slot);
            } else {
                pending.push((signature, path));
            }
        }

        let mut stats = AnalyticPathBindGroupStats {
            miss_count: if collect_stats { pending.len() } else { 0 },
            ..AnalyticPathBindGroupStats::default()
        };
        let needs_rebuild = if self
            .frame_resources
            .analytic_path_arena
            .bind_group
            .is_none()
        {
            true
        } else if pending.is_empty() {
            false
        } else {
            let required_slots =
                self.frame_resources.analytic_path_arena.used_slots + pending.len();
            let required_contours = self.frame_resources.analytic_path_arena.used_contours
                + pending
                    .iter()
                    .map(|(_, path)| path.contours.len())
                    .sum::<usize>();
            let required_points = self.frame_resources.analytic_path_arena.used_points
                + pending
                    .iter()
                    .map(|(_, path)| path.points.len())
                    .sum::<usize>();
            !self.frame_resources.analytic_path_arena.has_capacity(
                required_slots,
                required_contours,
                required_points,
            )
        };

        if needs_rebuild {
            let mut cached_entries: Vec<_> = self
                .analytic_path_cache
                .iter()
                .map(|(signature, entry)| {
                    (
                        *signature,
                        entry.slot,
                        entry.last_used_frame,
                        entry.data.clone(),
                    )
                })
                .collect();
            cached_entries.sort_unstable_by_key(|(_, slot, _, _)| *slot);

            let total_slots = cached_entries.len() + pending.len();
            let total_contours = cached_entries
                .iter()
                .map(|(_, _, _, data)| data.contours.len())
                .sum::<usize>()
                + pending
                    .iter()
                    .map(|(_, data)| data.contours.len())
                    .sum::<usize>();
            let total_points = cached_entries
                .iter()
                .map(|(_, _, _, data)| data.points.len())
                .sum::<usize>()
                + pending
                    .iter()
                    .map(|(_, data)| data.points.len())
                    .sum::<usize>();

            self.frame_resources.analytic_path_arena.ensure_capacity(
                &shared.device,
                &shared.analytic_path_bind_group_layout,
                total_slots,
                total_contours,
                total_points,
            );

            let mut meta_data = Vec::with_capacity(total_slots);
            let mut contour_data = Vec::with_capacity(total_contours);
            let mut point_data = Vec::with_capacity(total_points);
            let mut rebuilt_cache = HashMap::with_capacity(total_slots);

            for (signature, _, last_used_frame, data) in cached_entries {
                let slot = meta_data.len() as u32;
                let contour_start = contour_data.len() as u32;
                let point_start = point_data.len() as u32;
                meta_data.push(data.meta(contour_start, point_start));
                contour_data.extend_from_slice(&data.contours);
                point_data.extend_from_slice(&data.points);
                rebuilt_cache.insert(
                    signature,
                    CachedAnalyticPathGpu {
                        data,
                        slot,
                        last_used_frame,
                    },
                );
            }

            for (signature, data) in pending {
                let slot = meta_data.len() as u32;
                let contour_start = contour_data.len() as u32;
                let point_start = point_data.len() as u32;
                meta_data.push(data.meta(contour_start, point_start));
                contour_data.extend_from_slice(&data.contours);
                point_data.extend_from_slice(&data.points);
                rebuilt_cache.insert(
                    signature,
                    CachedAnalyticPathGpu {
                        data,
                        slot,
                        last_used_frame: self.frames_rendered,
                    },
                );
            }

            let meta_buffer = self
                .frame_resources
                .analytic_path_arena
                .meta_buffer
                .as_ref()
                .expect("analytic path arena metadata buffer initialized");
            let contour_buffer = self
                .frame_resources
                .analytic_path_arena
                .contour_buffer
                .as_ref()
                .expect("analytic path arena contour buffer initialized");
            let point_buffer = self
                .frame_resources
                .analytic_path_arena
                .point_buffer
                .as_ref()
                .expect("analytic path arena point buffer initialized");
            if !meta_data.is_empty() {
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    meta_buffer,
                    0,
                    bytemuck::cast_slice(&meta_data),
                );
            }
            if !contour_data.is_empty() {
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    contour_buffer,
                    0,
                    bytemuck::cast_slice(&contour_data),
                );
            }
            if !point_data.is_empty() {
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    point_buffer,
                    0,
                    bytemuck::cast_slice(&point_data),
                );
            }

            if collect_stats {
                stats.upload_bytes = (meta_data.len() * std::mem::size_of::<AnalyticPathMetaGpu>()
                    + contour_data.len() * std::mem::size_of::<AnalyticContourGpu>()
                    + point_data.len() * std::mem::size_of::<AnalyticPointGpu>())
                    as u64;
            }

            self.analytic_path_cache = rebuilt_cache;
            self.frame_resources.analytic_path_arena.used_slots = meta_data.len();
            self.frame_resources.analytic_path_arena.used_contours = contour_data.len();
            self.frame_resources.analytic_path_arena.used_points = point_data.len();

            for signature in visible_signatures {
                let slot = self
                    .analytic_path_cache
                    .get(&signature)
                    .expect("visible analytic path cached after arena rebuild")
                    .slot;
                slots.insert(signature, slot);
            }
        } else if !pending.is_empty() {
            let meta_buffer = self
                .frame_resources
                .analytic_path_arena
                .meta_buffer
                .as_ref()
                .expect("analytic path arena metadata buffer initialized");
            let contour_buffer = self
                .frame_resources
                .analytic_path_arena
                .contour_buffer
                .as_ref()
                .expect("analytic path arena contour buffer initialized");
            let point_buffer = self
                .frame_resources
                .analytic_path_arena
                .point_buffer
                .as_ref()
                .expect("analytic path arena point buffer initialized");
            let base_slot = self.frame_resources.analytic_path_arena.used_slots as u32;
            let base_contour = self.frame_resources.analytic_path_arena.used_contours as u32;
            let base_point = self.frame_resources.analytic_path_arena.used_points as u32;
            let total_contours = pending
                .iter()
                .map(|(_, data)| data.contours.len())
                .sum::<usize>();
            let total_points = pending
                .iter()
                .map(|(_, data)| data.points.len())
                .sum::<usize>();
            let mut meta_data = Vec::with_capacity(pending.len());
            let mut contour_data = Vec::with_capacity(total_contours);
            let mut point_data = Vec::with_capacity(total_points);

            for (signature, data) in pending {
                let slot = base_slot + meta_data.len() as u32;
                let contour_start = base_contour + contour_data.len() as u32;
                let point_start = base_point + point_data.len() as u32;
                meta_data.push(data.meta(contour_start, point_start));
                contour_data.extend_from_slice(&data.contours);
                point_data.extend_from_slice(&data.points);
                if collect_stats {
                    stats.upload_bytes += data.byte_size() as u64;
                }
                slots.insert(signature, slot);
                self.analytic_path_cache.insert(
                    signature,
                    CachedAnalyticPathGpu {
                        data,
                        slot,
                        last_used_frame: self.frames_rendered,
                    },
                );
            }

            if !meta_data.is_empty() {
                let meta_offset =
                    base_slot as u64 * std::mem::size_of::<AnalyticPathMetaGpu>() as u64;
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    meta_buffer,
                    meta_offset,
                    bytemuck::cast_slice(&meta_data),
                );
            }
            if !contour_data.is_empty() {
                let contour_offset =
                    base_contour as u64 * std::mem::size_of::<AnalyticContourGpu>() as u64;
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    contour_buffer,
                    contour_offset,
                    bytemuck::cast_slice(&contour_data),
                );
            }
            if !point_data.is_empty() {
                let point_offset =
                    base_point as u64 * std::mem::size_of::<AnalyticPointGpu>() as u64;
                self.frame_resources.uploads.write_buffer(
                    &shared.device,
                    point_buffer,
                    point_offset,
                    bytemuck::cast_slice(&point_data),
                );
            }

            self.frame_resources.analytic_path_arena.used_slots += meta_data.len();
            self.frame_resources.analytic_path_arena.used_contours += contour_data.len();
            self.frame_resources.analytic_path_arena.used_points += point_data.len();
        }

        let bind_group = self
            .frame_resources
            .analytic_path_arena
            .bind_group
            .as_ref()
            .expect("analytic path arena bind group initialized")
            .clone();
        stats.total_time_us = total_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        Ok((
            Some(PreparedAnalyticPathResources { bind_group, slots }),
            stats,
        ))
    }
}

impl FrameResources {
    pub(crate) fn ensure_stencil(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        let needs_recreate = self
            .stencil
            .as_ref()
            .is_none_or(|target| target.size != size);
        if !needs_recreate {
            return;
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SUI scene stencil"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: STENCIL_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.stencil = Some(StencilTarget {
            texture,
            view,
            size,
        });
    }
}

impl AnalyticPathArena {
    pub(crate) fn has_capacity(
        &self,
        meta_count: usize,
        contour_count: usize,
        point_count: usize,
    ) -> bool {
        self.bind_group.is_some()
            && self.meta_capacity >= meta_count
            && self.contour_capacity >= contour_count
            && self.point_capacity >= point_count
    }

    pub(crate) fn ensure_capacity(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        meta_count: usize,
        contour_count: usize,
        point_count: usize,
    ) {
        if self.has_capacity(meta_count, contour_count, point_count) {
            return;
        }

        let meta_capacity = grow_analytic_path_capacity(self.meta_capacity, meta_count);
        let contour_capacity = grow_analytic_path_capacity(self.contour_capacity, contour_count);
        let point_capacity = grow_analytic_path_capacity(self.point_capacity, point_count);

        let meta_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SUI analytic path metadata arena"),
            size: analytic_path_buffer_size::<AnalyticPathMetaGpu>(meta_capacity),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let contour_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SUI analytic path contour arena"),
            size: analytic_path_buffer_size::<AnalyticContourGpu>(contour_capacity),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let point_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SUI analytic path point arena"),
            size: analytic_path_buffer_size::<AnalyticPointGpu>(point_capacity),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SUI analytic path arena bind group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: meta_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: contour_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: point_buffer.as_entire_binding(),
                },
            ],
        });

        self.bind_group = Some(bind_group);
        self.meta_buffer = Some(meta_buffer);
        self.contour_buffer = Some(contour_buffer);
        self.point_buffer = Some(point_buffer);
        self.meta_capacity = meta_capacity;
        self.contour_capacity = contour_capacity;
        self.point_capacity = point_capacity;
    }
}

pub(crate) struct CachedImageTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) linear_bind_group: wgpu::BindGroup,
    pub(crate) nearest_bind_group: wgpu::BindGroup,
    pub(crate) image: sui_scene::RegisteredImage,
    pub(crate) last_used_frame: usize,
    pub(crate) last_used_at: Instant,
    /// GPU memory the texture and its mip levels take.
    pub(crate) bytes: u64,
}

/// Image textures unused for this long are released, however many frames
/// were drawn meanwhile.
pub(crate) const IMAGE_CACHE_IDLE: std::time::Duration = std::time::Duration::from_secs(2);

/// Image texture memory kept beyond what the current frame uses. Mobile
/// devices share a smaller memory budget with every other app.
pub(crate) const IMAGE_CACHE_BUDGET_BYTES: u64 =
    if cfg!(any(target_os = "android", target_os = "ios")) {
        64 * 1024 * 1024
    } else {
        256 * 1024 * 1024
    };

/// The GPU memory `texture` and all its mip levels take.
pub(crate) fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let bytes_per_texel = u64::from(texture.format().block_copy_size(None).unwrap_or(4));
    let size = texture.size();
    (0..texture.mip_level_count())
        .map(|level| {
            let width = u64::from((size.width >> level).max(1));
            let height = u64::from((size.height >> level).max(1));
            width * height * bytes_per_texel
        })
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ImageTextureCacheKey {
    pub(crate) handle: sui_core::ImageHandle,
    pub(crate) raster_size: Option<ImageRasterSize>,
    pub(crate) mipmapped: bool,
}

impl ImageTextureCacheKey {
    fn new(key: ImageBindGroupKey, image: &RegisteredImage) -> Self {
        Self {
            handle: key.handle,
            raster_size: image.is_svg().then_some(key.raster_size),
            mipmapped: !image.is_svg() && image.mipmaps_enabled(),
        }
    }
}

pub(crate) struct CachedExternalTextureBindGroup {
    pub(crate) binding_revision: u64,
    pub(crate) linear_bind_group: wgpu::BindGroup,
    pub(crate) nearest_bind_group: wgpu::BindGroup,
}

/// The GPU side of the glyph atlases: one texture array per atlas, sampled by one bind group.
pub(crate) struct CachedTextAtlasTexture {
    backdrop: Option<TextBackdrop>,
    pub(crate) mask: TextAtlasArray,
    pub(crate) color: TextAtlasArray,
    pub(crate) bind_group: wgpu::BindGroup,
}

impl CachedTextAtlasTexture {
    pub(crate) fn array(&self, kind: TextAtlasKind) -> &TextAtlasArray {
        match kind {
            TextAtlasKind::Mask => &self.mask,
            TextAtlasKind::Color => &self.color,
        }
    }
}

/// One reusable texture for text over nonuniform paint. A screen position
/// (x, y) maps to (x % width, y % height). This keeps the allocation local
/// to the affected text, even far down a large display, without an extra
/// uniform update when a retained label moves.
struct TextBackdrop {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
}

impl TextBackdrop {
    fn new(
        shared: &SharedRenderer,
        mask: &TextAtlasArray,
        color: &TextAtlasArray,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let texture = shared.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SUI text backdrop"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: wgpu::TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let group = shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SUI text atlas array bind group"),
            layout: &shared.text_atlas_array_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Sampler(&shared.text_atlas_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&mask.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&color.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: shared.text_mask_table.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        Self { texture, group }
    }

    fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        rect: crate::damage::PixelRect,
    ) {
        // Each axis crosses at most one wrap boundary. Each piece maps
        // to contiguous texels in both images.
        let spans = |start: u32, end: u32, size: u32| {
            let to = start % size;
            let first = (end - start).min(size - to);
            [(start, to, first), (start + first, 0, end - start - first)]
        };
        for (x, dx, width) in spans(rect.min_x, rect.max_x, self.texture.width()) {
            for (y, dy, height) in spans(rect.min_y, rect.max_y, self.texture.height()) {
                if width != 0 && height != 0 {
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            origin: wgpu::Origin3d { x, y, z: 0 },
                            ..source.as_image_copy()
                        },
                        wgpu::TexelCopyTextureInfo {
                            origin: wgpu::Origin3d { x: dx, y: dy, z: 0 },
                            ..self.texture.as_image_copy()
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
        }
    }
}

impl CachedTextAtlasTexture {
    pub(crate) fn copy_backdrop(
        &mut self,
        shared: &SharedRenderer,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        format: wgpu::TextureFormat,
        rect: crate::damage::PixelRect,
    ) -> &wgpu::BindGroup {
        let width = rect.max_x - rect.min_x;
        let height = rect.max_y - rect.min_y;
        let old = self.backdrop.as_ref().map(|b| &b.texture);
        if old.is_none_or(|t| t.format() != format || t.width() < width || t.height() < height) {
            let extent = |required: u32, current: u32, limit: u32| {
                required.next_power_of_two().max(current).min(limit)
            };
            self.backdrop = Some(TextBackdrop::new(
                shared,
                &self.mask,
                &self.color,
                format,
                extent(width, old.map_or(0, wgpu::Texture::width), source.width()),
                extent(
                    height,
                    old.map_or(0, wgpu::Texture::height),
                    source.height(),
                ),
            ));
        }
        let backdrop = self.backdrop.as_ref().unwrap();
        backdrop.copy(encoder, source, rect);
        &backdrop.group
    }
}

pub(crate) struct TextAtlasArray {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) extent: TextAtlasArrayExtent,
}

impl TextAtlasArray {
    fn holds(&self, extent: TextAtlasArrayExtent) -> bool {
        self.extent.size == extent.size && self.extent.layers >= extent.layers
    }
}

/// Page size and layer count a texture array needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextAtlasArrayExtent {
    pub(crate) size: (u32, u32),
    /// Number of array layers (grows on demand up to the page budget).
    pub(crate) layers: u32,
}

impl TextAtlasArrayExtent {
    /// An atlas with no pages still needs something to bind; a single texel stands in until
    /// its first glyph, so an app that never draws emoji or LCD text never pays for a page.
    pub(crate) fn for_pages(page_size: (u32, u32), page_count: usize) -> Self {
        if page_count == 0 {
            return Self {
                size: (1, 1),
                layers: 1,
            };
        }
        Self {
            size: page_size,
            layers: (page_count as u32).clamp(1, TEXT_ATLAS_MAX_PAGES as u32),
        }
    }
}

fn text_atlas_format(kind: TextAtlasKind) -> wgpu::TextureFormat {
    match kind {
        TextAtlasKind::Mask => wgpu::TextureFormat::R8Unorm,
        TextAtlasKind::Color => wgpu::TextureFormat::Rgba8Unorm,
    }
}

fn reuse_or_create_text_atlas_array(
    shared: &SharedRenderer,
    kind: TextAtlasKind,
    extent: TextAtlasArrayExtent,
    previous: Option<TextAtlasArray>,
    diagnostics: bool,
    stats: &mut TextAtlasBindGroupStats,
) -> TextAtlasArray {
    let previous = match previous {
        Some(array) if array.holds(extent) => return array,
        previous => previous,
    };

    let started = diagnostics.then(Instant::now);
    let texture = shared.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(match kind {
            TextAtlasKind::Mask => "SUI text mask atlas array texture",
            TextAtlasKind::Color => "SUI text color atlas array texture",
        }),
        size: wgpu::Extent3d {
            width: extent.size.0,
            height: extent.size.1,
            depth_or_array_layers: extent.layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: text_atlas_format(kind),
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
    });
    stats.allocate_time_us += started.map_or(0, |s| s.elapsed().as_micros() as u64);
    // Fresh texture subresources are initialized by WGPU before partial
    // writes/reads. Do not submit a separate render-pass clear here. Recycled
    // pages still require explicit clearing in ensure_text_atlas_bind_group.
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });

    // Growing an existing array of the same page size: copy the already-populated layers
    // forward so their glyphs survive. Pixels live only on the GPU.
    if let Some(old) = previous.as_ref()
        && old.extent.size == extent.size
    {
        let started = diagnostics.then(Instant::now);
        let mut encoder = shared
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("SUI text atlas array grow copy"),
            });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &old.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: extent.size.0,
                height: extent.size.1,
                depth_or_array_layers: old.extent.layers.min(extent.layers),
            },
        );
        shared.queue.submit([encoder.finish()]);
        stats.copy_time_us += started.map_or(0, |s| s.elapsed().as_micros() as u64);
    }

    TextAtlasArray {
        texture,
        view,
        extent,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TextAtlasBindGroupStats {
    pub(crate) allocate_time_us: u64,
    pub(crate) clear_time_us: u64,
    pub(crate) copy_time_us: u64,
    pub(crate) create_bind_group_time_us: u64,
    pub(crate) total_time_us: u64,
    pub(crate) upload_copy_time_us: u64,
    pub(crate) upload_write_time_us: u64,
    pub(crate) upload_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AnalyticPathBindGroupStats {
    pub(crate) total_time_us: u64,
    pub(crate) upload_bytes: u64,
    pub(crate) miss_count: usize,
}

pub(crate) struct CachedAnalyticPathGpu {
    pub(crate) data: Arc<AnalyticPathCpuData>,
    pub(crate) slot: u32,
    pub(crate) last_used_frame: usize,
}

pub(crate) struct OffscreenTarget {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) size: (u32, u32),
}

/// Initialize fresh/recycled pages on the GPU, avoiding a full CPU zero-image copy.
fn clear_text_atlas_pages(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    pages: impl Iterator<Item = u32>,
) {
    let mut pages = pages.peekable();
    if pages.peek().is_none() {
        return;
    }
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("SUI clear text atlas pages"),
    });
    for page in pages {
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: page,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("SUI clear text atlas page"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }
    queue.submit([encoder.finish()]);
}
