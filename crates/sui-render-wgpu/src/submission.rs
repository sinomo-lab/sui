use crate::WgpuRenderer;
use crate::damage::{
    FragmentPlacement, FrameInputs, PixelRect, RedrawRegion, TargetContents, fragment_pixel_bounds,
    plan_redraw,
};
use crate::diagnostics::RendererFrameStats;
use crate::draw::CachedDrawBatch;
use crate::draw::CachedPassBatch;
#[cfg(test)]
use crate::draw::ClipState;
use crate::draw::DrawBindings;
use crate::draw::DrawOp;
use crate::draw::DrawOpArena;
use crate::draw::DrawOpKind;
use crate::draw::EncodablePassBatch;
use crate::draw::ImageBindGroupKey;
use crate::draw::PreparedAnalyticPathResources;
use crate::draw::PreparedClipPath;
use crate::draw::PreparedDrawBatch;
use crate::draw::PreparedDrawKind;
use crate::draw::PreparedDrawPipelineKind;
use crate::draw::PreparedFragmentSubmission;
use crate::draw::PreparedFrameBatches;
use crate::draw::PreparedPassBatch;
use crate::draw::PreparedSceneSubmission;
#[cfg(test)]
use crate::draw::PreparedVertices;
use crate::draw::ScissorRect;
use crate::draw::resolve_submission_clip_rect;
use crate::geometry::AnalyticPathCpuData;
use crate::gpu::AnalyticQuadInstance;
use crate::gpu::CompactVertex;
use crate::gpu::ExtendedQuadInstance;
use crate::gpu::NO_CLIP;
use crate::gpu::SharedRenderer;
use crate::gpu::SolidVertex;
use crate::gpu::TextAtlasInstance;
use crate::gpu::Vertex;
use crate::resources::PreparedFragmentTranslations;
use crate::retained::RetainedFrameFragment;
use crate::retained::RetainedPacketId;
use crate::surface::normalize_framebuffer_size;
use crate::text::TextFrameStats;
use crate::text_engine::TextEngine;
#[cfg(test)]
use crate::text_engine::pack_unorm16;
#[cfg(test)]
#[cfg(test)]
use crate::text_engine::unpack_unorm16;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use sui_core::Error;
use sui_core::Rect;
use sui_core::Result;
use sui_core::Size;
use sui_core::Vector;
use sui_scene::SceneFrame;
use web_time::Instant;

impl WgpuRenderer {
    pub(crate) fn prepare_scene_submission(
        &mut self,
        frame: &SceneFrame,
    ) -> Result<PreparedSceneSubmission> {
        let prepared = self.prepare_pass(frame, false)?;
        if prepared.shader_inputs.is_none()
            && let Some(cache) = self.custom_shaders.as_mut()
        {
            cache.remove_window(frame.window_id);
        }
        Ok(prepared)
    }

    pub(crate) fn prepare_pass(
        &mut self,
        frame: &SceneFrame,
        isolated: bool,
    ) -> Result<PreparedSceneSubmission> {
        // Drive completed staging-buffer map callbacks without waiting for GPU
        // work, so the upload belt can reuse its storage on this frame.
        if !isolated {
            self.shared
                .as_ref()
                .expect("renderer shared state initialized")
                .device
                .poll(wgpu::PollType::Poll)
                .map_err(|error| Error::new(format!("failed to poll frame uploads: {error}")))?;
        }
        let diagnostics_enabled = self.runtime_diagnostics_enabled;
        let feather_width = self.active_feather_width();
        let (text_render_mode, text_subpixel_order) = crate::text_policy::resolve_window_text_mode(
            self.text_render_mode(),
            self.active_text_subpixel_order(),
            self.runtime_system_text_smoothing_enabled
                .then(|| self.window_system_text_subpixel_order(frame.window_id)),
        );
        let text_hinting = self.active_text_hinting();
        let stem_darkening = self.active_stem_darkening();
        let text_coverage_policy = self.active_text_coverage_policy();
        let text_compositing = self.active_text_compositing();
        let lcd_blending_supported = !isolated
            && self
                .shared
                .as_ref()
                .expect("renderer initialized")
                .dual_source_blending_enabled
            && self
                .surfaces
                .get(&frame.window_id)
                .is_none_or(|surface| crate::output::output_allows_lcd(surface.output_strategy));
        let mut text_engine_init_time_us = 0;
        if self.text_engine.is_none() {
            let started = diagnostics_enabled.then(Instant::now);
            self.text_engine = Some(TextEngine::new()?);
            text_engine_init_time_us =
                started.map_or(0, |started| started.elapsed().as_micros() as u64);
        }
        // The multi-page atlas grows and evicts on demand, so a glyph that cannot be placed is
        // simply dropped for the frame -- there is no longer an "atlas full" error to recover
        // from, hence no retry loop.
        let (mut submission, compositor_stats, text_frame_stats) = {
            let text_engine = self
                .text_engine
                .as_mut()
                .expect("text engine initialized before draw-op construction");
            text_engine.set_text_render_mode(text_render_mode);
            text_engine.set_text_subpixel_order(text_subpixel_order);
            text_engine.set_text_hinting(text_hinting);
            text_engine.set_stem_darkening(stem_darkening);
            text_engine.set_text_coverage_policy(text_coverage_policy);
            text_engine.compositing = text_compositing;
            text_engine.lcd_blending_supported = lcd_blending_supported;
            text_engine.set_diagnostics_enabled(diagnostics_enabled);
            if isolated {
                // Keep the outer frame's atlas epoch. Parent and sibling
                // packets must stay pinned until this encoder is submitted.
                text_engine.frame_stats = TextFrameStats::default();
            } else {
                text_engine.begin_frame(frame.window_id);
            }
            let compositor = self.compositors.entry(frame.window_id).or_default();
            compositor.set_diagnostics_enabled(diagnostics_enabled);
            let submission =
                compositor.prepare_frame_submission(frame, text_engine, feather_width)?;
            let compositor_stats = compositor.last_frame_stats.clone();
            let text_frame_stats = if diagnostics_enabled {
                text_engine.frame_stats()
            } else {
                TextFrameStats::default()
            };
            (submission, compositor_stats, text_frame_stats)
        };
        let framebuffer_size = normalize_framebuffer_size(frame.surface_size).unwrap_or((1, 1));
        let mut analytic_paths = HashMap::new();
        let mut image_resources = HashSet::new();
        let mut uses_text_atlas = false;
        let resource_collection_started = diagnostics_enabled.then(Instant::now);
        for fragment in &submission.fragments {
            let draw_ops = &fragment.draw_ops;
            uses_text_atlas |=
                collect_draw_op_resources(draw_ops, &mut analytic_paths, &mut image_resources);
        }
        let resource_collection_time_us = resource_collection_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);

        let bind_group_prepare_started = diagnostics_enabled.then(Instant::now);
        let (analytic_path_resources, analytic_path_stats) =
            self.prepare_analytic_path_resources(analytic_paths, diagnostics_enabled)?;
        let analytic_path_bind_group_time_us = analytic_path_stats.total_time_us;
        let analytic_path_bind_group_miss_count = analytic_path_stats.miss_count;
        let analytic_path_bind_group_upload_bytes = analytic_path_stats.upload_bytes;

        let image_bind_group_started = diagnostics_enabled.then(Instant::now);
        let mut image_bind_groups = HashMap::new();
        for key in image_resources {
            let bind_group = if let Some(image) = frame.image_registry.get_external(key.handle) {
                self.ensure_external_image_bind_group(key.handle, key.sampling, *image)?
            } else {
                let image = frame.image_registry.get(key.handle).ok_or_else(|| {
                    Error::new(format!(
                        "image handle {} is not registered",
                        key.handle.get()
                    ))
                })?;
                self.ensure_image_bind_group(key, image)?
            };
            image_bind_groups.insert(key, bind_group);
        }
        let image_bind_group_time_us = image_bind_group_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        let mut text_atlas_bind_group_time_us = 0u64;
        let mut text_atlas_upload_copy_time_us = 0u64;
        let mut text_atlas_upload_write_time_us = 0u64;
        let mut text_atlas_upload_bytes = 0u64;
        let mut atlas_setup = crate::resources::TextAtlasBindGroupStats::default();
        let text_atlas_bind_group = if uses_text_atlas {
            let mut text_engine = self
                .text_engine
                .take()
                .expect("text engine initialized before text atlas upload");
            let (bind_group, stats) =
                self.ensure_text_atlas_bind_group(&mut text_engine, diagnostics_enabled)?;
            self.text_engine = Some(text_engine);
            atlas_setup = stats;
            text_atlas_bind_group_time_us = stats.total_time_us;
            text_atlas_upload_copy_time_us = stats.upload_copy_time_us;
            text_atlas_upload_write_time_us = stats.upload_write_time_us;
            text_atlas_upload_bytes = stats.upload_bytes;
            Some(bind_group)
        } else {
            None
        };
        let bind_group_prepare_time_us = bind_group_prepare_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        let mut prepared_fragments = Vec::new();
        let mut draw_count = 0usize;
        let upload_bytes_before = self.frame_resources.uploads.bytes_written;
        let mut needs_stencil = false;
        let mut batch_prepare_time_us = 0u64;
        let mut gpu_upload_time_us = 0u64;
        let mut prepared_fragment_cache_hits = 0;
        let mut prepared_fragment_build_count = 0;

        let buffers = self
            .frame_resources
            .fragments
            .entry(frame.window_id)
            .or_default();
        // Damage is tracked per packet: a group's bounds can span the
        // whole frame even when one small packet in it changed.
        let packet_bounds = self
            .frame_resources
            .packet_bounds
            .entry(frame.window_id)
            .or_default();
        let live: HashSet<_> = submission
            .fragments
            .iter()
            .map(|fragment| fragment.id)
            .collect();
        packet_bounds.retain(|id, _| live.contains(id));
        // Keep the placement even when no pixels are visible. Damage tracking
        // still needs the old footprint when a packet leaves the viewport.
        let mut placements = Vec::with_capacity(submission.fragments.len());
        submission.fragments.retain(|fragment| {
            let ndc_bounds = match packet_bounds.get(&fragment.id) {
                Some((source, bounds)) if Arc::ptr_eq(source, &fragment.draw_ops) => *bounds,
                _ => {
                    let bounds = draw_ops_ndc_bounds(&fragment.draw_ops);
                    packet_bounds.insert(fragment.id, (Arc::clone(&fragment.draw_ops), bounds));
                    bounds
                }
            };
            let bounds = fragment_pixel_bounds(
                ndc_bounds,
                fragment.translation,
                fragment.clip,
                frame.viewport,
                framebuffer_size,
            );
            placements.push(FragmentPlacement {
                id: fragment.id,
                source: Arc::clone(&fragment.draw_ops),
                translation: fragment.translation,
                clip: fragment.clip,
                bounds,
            });
            bounds.is_some()
        });
        let fragments = group_fragments(
            submission.fragments,
            self.frame_resources
                .fragment_groups
                .entry(frame.window_id)
                .or_default(),
        );
        let live_packets: HashSet<_> = fragments.iter().map(|fragment| fragment.id).collect();
        buffers.retain(|id, _| live_packets.contains(id));
        let mut shader_inputs = None;
        let mut shadow_budget = crate::uploads::MAX_WINDOW_VERTEX_SHADOW_BYTES;
        for fragment in fragments {
            let RetainedFrameFragment {
                id,
                draw_ops,
                translation,
                clip,
            } = fragment;
            if let Some(draws) = &draw_ops.shaders {
                crate::custom_shader::ShaderInputs::collect(&mut shader_inputs, frame, draws);
            }
            let slots = analytic_path_resources
                .as_ref()
                .map(|resources| &resources.slots);
            let buffers = self
                .frame_resources
                .fragments
                .get_mut(&frame.window_id)
                .expect("window buffers present")
                .entry(id)
                .or_default();
            if let Some(cached) = &buffers.prepared
                && cached.matches(&draw_ops, frame.viewport, framebuffer_size, slots)
            {
                if diagnostics_enabled {
                    prepared_fragment_cache_hits += 1;
                    draw_count += prepared_batch_counts(&cached.submission.passes).1;
                }
                needs_stencil |= cached
                    .submission
                    .passes
                    .iter()
                    .any(|pass| !pass.clip_paths.is_empty());
                prepared_fragments.push(place_fragment_submission(
                    &cached.submission,
                    translation,
                    clip,
                    frame.viewport,
                    framebuffer_size,
                ));
                buffers.limit_shadows(&mut shadow_budget);
                continue;
            }
            if diagnostics_enabled {
                prepared_fragment_build_count += 1;
            }
            let analytic_slots = draw_ops
                .analytic_paths
                .values()
                .filter_map(|path| {
                    slots
                        .and_then(|slots| slots.get(&path.resource_signature))
                        .map(|slot| (path.resource_signature, *slot))
                })
                .collect();
            let batch_prepare_started = diagnostics_enabled.then(Instant::now);
            let prepared = prepare_frame_batches_with_analytic_slots(
                (*draw_ops).clone(),
                frame.viewport,
                framebuffer_size,
                analytic_path_resources
                    .as_ref()
                    .map(|resources| &resources.slots),
            );
            if let Some(started) = batch_prepare_started {
                batch_prepare_time_us += started.elapsed().as_micros() as u64;
            }
            if diagnostics_enabled {
                let (_, fragment_draw_count) = prepared_batch_counts(&prepared.passes);
                draw_count += fragment_draw_count;
            }

            if prepared.passes.is_empty() {
                self.frame_resources
                    .fragments
                    .get_mut(&frame.window_id)
                    .expect("window buffers present")
                    .remove(&id);
                continue;
            }

            let shared = self
                .shared
                .as_ref()
                .expect("renderer shared state initialized");
            needs_stencil |= prepared
                .passes
                .iter()
                .any(|pass| !pass.clip_paths.is_empty());
            let gpu_upload_started = diagnostics_enabled.then(Instant::now);
            let buffers = &mut self
                .frame_resources
                .fragments
                .get_mut(&frame.window_id)
                .expect("frame buffers allocated")
                .entry(id)
                .or_default();
            let uploads = &mut self.frame_resources.uploads;
            let prepared_submission = PreparedFragmentSubmission {
                passes: prepared.passes,
                solid_buffer: buffers.solid.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment solid vertices",
                    &prepared.solid_vertices,
                ),
                scene_buffer: buffers.scene.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment scene",
                    &prepared.scene_vertices,
                ),
                analytic_buffer: buffers.analytic.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment analytic instances",
                    &prepared.analytic_vertices,
                ),
                extended_buffer: buffers.extended.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment extended vertices",
                    &prepared.extended_vertices,
                ),
                clip_buffer: buffers.clip.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment clip",
                    &prepared.clip_vertices,
                ),
                text_instance_buffer: buffers.text.upload(
                    &shared.device,
                    uploads,
                    "SUI retained fragment text instances",
                    &prepared.text_instances,
                ),
                translation: Vector::ZERO,
            };
            prepared_fragments.push(place_fragment_submission(
                &prepared_submission,
                translation,
                clip,
                frame.viewport,
                framebuffer_size,
            ));
            buffers.prepared = Some(crate::uploads::PreparedFragmentCache {
                source: draw_ops,
                viewport: frame.viewport,
                framebuffer_size,
                analytic_slots,
                submission: prepared_submission,
            });
            buffers.limit_shadows(&mut shadow_budget);
            if let Some(started) = gpu_upload_started {
                gpu_upload_time_us += started.elapsed().as_micros() as u64;
            }
        }

        if needs_stencil {
            let shared = self
                .shared
                .as_ref()
                .expect("renderer shared state initialized");
            let gpu_upload_started = diagnostics_enabled.then(Instant::now);
            self.frame_resources
                .ensure_stencil(&shared.device, framebuffer_size);
            if let Some(started) = gpu_upload_started {
                gpu_upload_time_us += started.elapsed().as_micros() as u64;
            }
        }

        let uploaded_vertex_bytes = self
            .frame_resources
            .uploads
            .bytes_written
            .wrapping_sub(upload_bytes_before);
        let fragment_translations = PreparedFragmentTranslations::prepare(
            self.shared
                .as_ref()
                .expect("renderer shared state initialized"),
            &mut self.frame_resources.fragment_translations,
            &mut self.frame_resources.uploads,
            frame.window_id,
            prepared_fragments
                .iter()
                .map(|fragment| fragment.translation),
            frame.viewport,
            framebuffer_size,
            frame.scale_factor,
        );
        let batch_prepare_started = diagnostics_enabled.then(Instant::now);
        let encodable_passes = flatten_fragment_passes(
            prepared_fragments,
            &fragment_translations,
            frame.viewport,
            framebuffer_size,
        );
        if let Some(started) = batch_prepare_started {
            batch_prepare_time_us += started.elapsed().as_micros() as u64;
        }
        let mut frame_stats = if diagnostics_enabled {
            RendererFrameStats::from_prepared_counts(0, draw_count, uploaded_vertex_bytes)
                .with_text_stats(text_frame_stats)
                .with_compositor_stats(compositor_stats)
        } else {
            RendererFrameStats::default()
        };
        frame_stats.text_engine_init_time_us = text_engine_init_time_us;
        frame_stats.resource_collection_time_us = resource_collection_time_us;
        frame_stats.bind_group_prepare_time_us = bind_group_prepare_time_us;
        frame_stats.image_bind_group_time_us = image_bind_group_time_us;
        frame_stats.analytic_path_bind_group_time_us = analytic_path_bind_group_time_us;
        frame_stats.analytic_path_bind_group_miss_count = analytic_path_bind_group_miss_count;
        frame_stats.analytic_path_bind_group_upload_bytes = analytic_path_bind_group_upload_bytes;
        frame_stats.text_atlas_bind_group_time_us = text_atlas_bind_group_time_us;
        frame_stats.text_atlas_allocate_time_us = atlas_setup.allocate_time_us;
        frame_stats.text_atlas_clear_time_us = atlas_setup.clear_time_us;
        frame_stats.text_atlas_copy_time_us = atlas_setup.copy_time_us;
        frame_stats.text_atlas_create_bind_group_time_us = atlas_setup.create_bind_group_time_us;
        frame_stats.text_atlas_upload_copy_time_us = text_atlas_upload_copy_time_us;
        frame_stats.text_atlas_upload_write_time_us = text_atlas_upload_write_time_us;
        frame_stats.text_atlas_upload_bytes = text_atlas_upload_bytes;
        frame_stats.batch_prepare_time_us = batch_prepare_time_us;
        frame_stats.gpu_upload_time_us = gpu_upload_time_us;
        frame_stats.prepared_fragment_cache_hits = prepared_fragment_cache_hits;
        frame_stats.prepared_fragment_build_count = prepared_fragment_build_count;
        let contents = TargetContents {
            target: None,
            inputs: FrameInputs {
                viewport: frame.viewport,
                framebuffer_size,
                sdr_fit: self
                    .shared
                    .as_ref()
                    .expect("renderer shared state initialized")
                    .sdr_fit,
                image_registry: Arc::clone(&frame.image_registry),
                has_external_images: frame.image_registry.iter_external().next().is_some(),
            },
            placements,
        };
        Ok(PreparedSceneSubmission {
            contents,
            framebuffer_size,
            encodable_passes,
            fragment_translations,
            bindings: DrawBindings {
                images: image_bind_groups,
                ..Default::default()
            },
            shader_inputs,
            text_atlas_bind_group,
            analytic_path_resources,
            frame_stats,
        })
    }

    pub(crate) fn frame_encoder(&self) -> wgpu::CommandEncoder {
        let mut encoder = self
            .shared
            .as_ref()
            .expect("renderer initialized")
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("SUI frame encoder"),
            });
        self.frame_resources.uploads.encode(&mut encoder);
        encoder
    }

    pub(crate) fn submit_frame_encoder(
        &mut self,
        encoder: wgpu::CommandEncoder,
        stats: &mut RendererFrameStats,
    ) {
        let started = self.runtime_diagnostics_enabled.then(Instant::now);
        self.frame_resources.uploads.finish(&encoder);
        let commands = encoder.finish();
        stats.command_finish_time_us += started
            .as_ref()
            .map_or(0, |s| s.elapsed().as_micros() as u64);
        self.shared
            .as_ref()
            .expect("renderer initialized")
            .queue
            .submit([commands]);
        stats.queue_submit_count += 1;
        stats.queue_submit_time_us += started.map_or(0, |s| s.elapsed().as_micros() as u64);
    }

    pub(crate) fn submit_prepared_scene(
        &mut self,
        prepared: PreparedSceneSubmission,
        format: wgpu::TextureFormat,
        view: &wgpu::TextureView,
    ) -> Result<RendererFrameStats> {
        let mut encoder = self.frame_encoder();
        let mut stats = self.encode_prepared_scene(prepared, format, view, &mut encoder, None)?;
        self.submit_frame_encoder(encoder, &mut stats);
        Ok(stats)
    }

    pub(crate) fn encode_prepared_scene(
        &mut self,
        mut prepared: PreparedSceneSubmission,
        target_format: wgpu::TextureFormat,
        view: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
        persistent_target: Option<(sui_core::WindowId, &wgpu::Texture)>,
    ) -> Result<RendererFrameStats> {
        let region = match persistent_target {
            Some((window, texture)) => {
                prepared.contents.target = Some(texture.clone());
                plan_redraw(
                    self.frame_resources.target_contents.get(&window),
                    &prepared.contents,
                )
            }
            None => RedrawRegion::Full,
        };
        self.encode_scene_region(&mut prepared, target_format, view, encoder, region)?;
        if let Some((window, _)) = persistent_target {
            self.frame_resources
                .target_contents
                .insert(window, prepared.contents);
        }
        Ok(prepared.frame_stats)
    }

    pub(crate) fn encode_scene_region(
        &mut self,
        prepared: &mut PreparedSceneSubmission,
        target_format: wgpu::TextureFormat,
        view: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
        region: RedrawRegion,
    ) -> Result<()> {
        let pass_encode_started = self.runtime_diagnostics_enabled.then(Instant::now);
        if region != RedrawRegion::Nothing
            && let Some(inputs) = prepared.shader_inputs.take()
        {
            self.prepare_custom_shaders(encoder, prepared, *inputs)?;
        }
        #[cfg(test)]
        LAST_REDRAW_REGION.with(|last| last.set(Some(region)));
        let pass_count = if region == RedrawRegion::Nothing {
            0
        } else if let RedrawRegion::Partial(damage) = region {
            let shared = self
                .shared
                .as_mut()
                .expect("renderer shared state initialized");
            encode_damage_clear(
                shared,
                encoder,
                view,
                target_format,
                damage,
                &prepared.fragment_translations,
            );
            let stencil_view = self
                .frame_resources
                .stencil
                .as_ref()
                .map(|target| &target.view);
            1 + encode_fragment_passes(
                shared,
                encoder,
                view,
                target_format,
                prepared.framebuffer_size,
                &prepared.encodable_passes,
                &prepared.fragment_translations.bind_group,
                stencil_view,
                &prepared.bindings,
                prepared.text_atlas_bind_group.as_ref(),
                self.text_atlas_array.as_mut(),
                prepared.analytic_path_resources.as_ref(),
                Some(damage),
            )?
        } else if prepared.encodable_passes.is_empty() {
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("SUI scene clear pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            1
        } else {
            let shared = self
                .shared
                .as_mut()
                .expect("renderer shared state initialized");
            let stencil_view = self.frame_resources.stencil.as_ref().map(|target| {
                let _ = &target.texture;
                &target.view
            });
            encode_fragment_passes(
                shared,
                encoder,
                view,
                target_format,
                prepared.framebuffer_size,
                &prepared.encodable_passes,
                &prepared.fragment_translations.bind_group,
                stencil_view,
                &prepared.bindings,
                prepared.text_atlas_bind_group.as_ref(),
                self.text_atlas_array.as_mut(),
                prepared.analytic_path_resources.as_ref(),
                None,
            )?
        };
        let pass_encode_time_us = pass_encode_started
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);

        prepared.frame_stats.pass_encode_time_us = pass_encode_time_us;
        prepared.frame_stats.pass_count += pass_count.max(1);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn prepare_frame_batches(
    draw_ops: DrawOpArena,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> PreparedFrameBatches {
    prepare_frame_batches_with_analytic_slots(draw_ops, viewport, framebuffer_size, None)
}

// A diagonal alone loses the orientation of a rotated or sheared quad.
// Store the other two components as well, keeping one instance per quad.
fn quad_extent(vertices: &[Vertex; 6]) -> [f32; 4] {
    let [x, y] = vertices[5].position;
    [x, y, vertices[2].position[0], vertices[1].position[1]]
}

pub(crate) fn prepare_frame_batches_with_analytic_slots(
    mut draw_ops: DrawOpArena,
    viewport: Size,
    framebuffer_size: (u32, u32),
    analytic_path_slots: Option<&HashMap<u64, u32>>,
) -> PreparedFrameBatches {
    let batch_analytic_paths = analytic_path_slots.is_some();
    if let Some(slots) = analytic_path_slots {
        stamp_draw_op_analytic_path_slots(&mut draw_ops, slots);
    }
    crate::text_gradient::resolve_simple_gradients(&mut draw_ops, framebuffer_size);
    reorder_draw_ops_for_batching(&mut draw_ops, batch_analytic_paths);
    let scene_clips = stamp_draw_op_clips(&mut draw_ops, viewport, framebuffer_size);
    let cached_passes = cache_draw_ops_internal(&draw_ops, batch_analytic_paths);
    let mut passes = prepare_cached_passes(
        &cached_passes,
        viewport,
        framebuffer_size,
        Vector::ZERO,
        None,
        0,
        0,
        0,
    );
    let mut solid_vertices = Vec::new();
    let mut scene_vertices = Vec::new();
    let mut analytic_vertices = Vec::new();
    let mut extended_vertices = Vec::new();
    for pass in &mut passes {
        for draw in &mut pass.draws {
            if draw.kind == PreparedDrawKind::TextAtlas {
                continue;
            }
            let source = &draw_ops.scene_vertices
                [draw.vertices.start as usize..(draw.vertices.start + draw.vertices.len) as usize];
            let clips = &scene_clips
                [draw.vertices.start as usize..(draw.vertices.start + draw.vertices.len) as usize];
            if draw.kind == PreparedDrawKind::Solid {
                draw.vertices.start = solid_vertices.len() as u32;
                solid_vertices.extend(source.iter().zip(clips).map(|(vertex, clip)| SolidVertex {
                    clip: *clip,
                    ..SolidVertex::from(*vertex)
                }));
            } else if matches!(draw.kind, PreparedDrawKind::AnalyticPath { .. }) {
                draw.vertices.start = analytic_vertices.len() as u32;
                let (quads, remainder) = source.as_chunks::<6>();
                analytic_vertices.extend(quads.iter().zip(clips.iter().step_by(6)).map(
                    |(vertices, clip)| AnalyticQuadInstance {
                        ndc_min: vertices[0].position,
                        ndc_extent: quad_extent(vertices),
                        scene_min: vertices[0].tex_coords,
                        scene_max: vertices[5].tex_coords,
                        color: vertices[0].color,
                        path_index: vertices[0].shader_params[0].round().max(0.0) as u32,
                        clip: *clip,
                    },
                ));
                assert!(
                    remainder.is_empty(),
                    "analytic batches must contain complete six-vertex quads"
                );
                draw.vertices.len /= 6;
            } else if draw.kind.uses_extended_vertices() {
                draw.vertices.start = extended_vertices.len() as u32;
                let (quads, remainder) = source.as_chunks::<6>();
                extended_vertices.extend(quads.iter().zip(clips.iter().step_by(6)).map(
                    |(vertices, clip)| ExtendedQuadInstance {
                        ndc_min: vertices[0].position,
                        ndc_extent: quad_extent(vertices),
                        local_min: vertices[0].tex_coords,
                        local_max: vertices[5].tex_coords,
                        color: vertices[0].color,
                        shader_params: vertices[0].shader_params,
                        shader_params2: vertices[0].shader_params2,
                        shader_params3: vertices[0].shader_params3,
                        shader_params4: vertices[0].shader_params4,
                        clip: *clip,
                    },
                ));
                assert!(
                    remainder.is_empty(),
                    "extended rectangle batches must contain complete six-vertex quads"
                );
                draw.vertices.len /= 6;
            } else {
                draw.vertices.start = scene_vertices.len() as u32;
                scene_vertices.extend(source.iter().zip(clips).map(|(vertex, clip)| {
                    CompactVertex {
                        clip: *clip,
                        ..CompactVertex::from(*vertex)
                    }
                }));
            }
        }
    }
    PreparedFrameBatches {
        solid_vertices,
        scene_vertices,
        analytic_vertices,
        extended_vertices,
        clip_vertices: draw_ops
            .clip_vertices
            .into_iter()
            .map(SolidVertex::from)
            .collect(),
        text_instances: draw_ops.text_instances,
        passes,
    }
}

#[cfg(test)]
pub(crate) fn batch_draw_ops(
    draw_ops: &DrawOpArena,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> Vec<PreparedPassBatch> {
    let cached_passes = cache_draw_ops(draw_ops);
    prepare_cached_passes(
        &cached_passes,
        viewport,
        framebuffer_size,
        Vector::ZERO,
        None,
        0,
        0,
        0,
    )
}

#[cfg(test)]
pub(crate) fn cache_draw_ops(draw_ops: &DrawOpArena) -> Vec<CachedPassBatch> {
    cache_draw_ops_internal(draw_ops, false)
}

#[cfg(test)]
thread_local! {
    /// The region the last encoded frame redrew, for tests.
    pub(crate) static LAST_REDRAW_REGION: std::cell::Cell<Option<RedrawRegion>> =
        const { std::cell::Cell::new(None) };
    /// Lets tests render the same frame with and without batch reordering.
    pub(crate) static BATCH_REORDER_DISABLED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Lets tests observe each packet's own GPU buffers, which grouping
    /// otherwise merges.
    pub(crate) static FRAGMENT_GROUPING_DISABLED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Move each draw's rectangular clip into its vertices or text instances as
/// framebuffer-pixel edges, so draws with different clips can share a draw
/// call, and drop draws their clip hides completely. Returns the clip of each
/// scene vertex; text instances carry theirs.
pub(crate) fn stamp_draw_op_clips(
    draw_ops: &mut DrawOpArena,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> Vec<[f32; 4]> {
    let mut scene_clips = vec![NO_CLIP; draw_ops.scene_vertices.len()];
    let DrawOpArena {
        draw_ops: ops,
        text_instances,
        ..
    } = draw_ops;
    ops.retain_mut(|op| {
        let clip = match op.clip_rect.take() {
            Some(rect) => match clip_pixels(rect, viewport, framebuffer_size) {
                Some(clip) => clip,
                None => return false,
            },
            None => NO_CLIP,
        };
        let range = op.vertices.start as usize..(op.vertices.start + op.vertices.len) as usize;
        if op.kind == DrawOpKind::TextAtlas {
            for instance in &mut text_instances[range] {
                instance.clip = clip;
            }
        } else {
            scene_clips[range].fill(clip);
        }
        true
    });
    scene_clips
}

/// The framebuffer-pixel edges of `rect`, rounded exactly as scissor edges
/// are but not limited to the framebuffer, so a clip keeps the same pixels
/// after its fragment is translated. `None` when it keeps no pixel.
fn clip_pixels(rect: Rect, viewport: Size, framebuffer_size: (u32, u32)) -> Option<[f32; 4]> {
    if rect.is_empty() || viewport.is_empty() {
        return None;
    }
    let scale_x = framebuffer_size.0.max(1) as f32 / viewport.width.max(1.0);
    let scale_y = framebuffer_size.1.max(1) as f32 / viewport.height.max(1.0);
    let clip = [
        (rect.x() * scale_x).round(),
        (rect.y() * scale_y).round(),
        (rect.max_x() * scale_x).round(),
        (rect.max_y() * scale_y).round(),
    ];
    (clip[0] < clip[2] && clip[1] < clip[3]).then_some(clip)
}

/// A batch's combined bounds soon cover most of a fragment, so when they
/// overlap a draw, its members are checked one by one, up to this many.
const BATCH_OVERLAP_CHECK_LIMIT: usize = 128;

/// How many earlier batches a draw may move past to join one of its kind.
/// Bounds the reordering cost for long fragments.
const BATCH_REORDER_WINDOW: usize = 32;

/// Reorder `draw_ops` so draws that can share a GPU draw call are adjacent.
///
/// A draw moves back to join the nearest earlier batch with the same
/// pipeline and resources, but never past a draw it overlaps, so the
/// painter's order of every overlapping pair is kept and the image does not
/// change. Draws never move across a change of stencil clip paths.
pub(crate) fn reorder_draw_ops_for_batching(
    draw_ops: &mut DrawOpArena,
    batch_analytic_paths: bool,
) {
    struct Batch {
        kind: PreparedDrawKind,
        clip_state_index: usize,
        bounds: [f32; 4],
        ops: Vec<usize>,
    }

    #[cfg(test)]
    if BATCH_REORDER_DISABLED.with(std::cell::Cell::get) {
        return;
    }
    // A run of text, optionally preceded by a single background draw,
    // cannot benefit from reordering. Avoid scanning every glyph again.
    if draw_ops.draw_ops.len() < 3
        || draw_ops.draw_ops[1..]
            .iter()
            .all(|op| op.kind == DrawOpKind::TextAtlas)
    {
        return;
    }
    let op_bounds = draw_ops
        .draw_ops
        .iter()
        .map(|op| draw_op_ndc_bounds(draw_ops, op))
        .collect::<Vec<_>>();
    let mut batches: Vec<Batch> = Vec::new();
    let mut segment_start = 0;
    let mut reordered = false;
    for (index, op) in draw_ops.draw_ops.iter().enumerate() {
        let mut kind = prepared_draw_kind(draw_ops, op);
        if batch_analytic_paths && matches!(kind, PreparedDrawKind::AnalyticPath { .. }) {
            kind = PreparedDrawKind::AnalyticPath {
                resource_signature: 0,
            };
        }
        let same_clip_paths = batches.last().is_some_and(|batch| {
            draw_ops.clip_states[batch.clip_state_index].clip_paths
                == draw_ops.clip_states[op.clip_state_index].clip_paths
        });
        if !same_clip_paths {
            segment_start = batches.len();
        }
        let bounds = op_bounds[index];
        let mut target = None;
        for (candidate_index, candidate) in batches[segment_start..]
            .iter()
            .enumerate()
            .rev()
            .take(BATCH_REORDER_WINDOW)
        {
            if candidate.kind == kind
                && draw_ops.clip_states[candidate.clip_state_index].clip_paths
                    == draw_ops.clip_states[op.clip_state_index].clip_paths
            {
                target = Some(segment_start + candidate_index);
                break;
            }
            if bounds_overlap(candidate.bounds, bounds)
                && (candidate.ops.len() > BATCH_OVERLAP_CHECK_LIMIT
                    || candidate
                        .ops
                        .iter()
                        .any(|&member| bounds_overlap(op_bounds[member], bounds)))
            {
                break;
            }
        }
        match target {
            Some(target) => {
                reordered |= target + 1 != batches.len();
                let batch = &mut batches[target];
                batch.ops.push(index);
                batch.bounds = [
                    batch.bounds[0].min(bounds[0]),
                    batch.bounds[1].min(bounds[1]),
                    batch.bounds[2].max(bounds[2]),
                    batch.bounds[3].max(bounds[3]),
                ];
            }
            None => batches.push(Batch {
                kind,
                clip_state_index: op.clip_state_index,
                bounds,
                ops: vec![index],
            }),
        }
    }
    if !reordered {
        return;
    }

    let mut ops = Vec::with_capacity(draw_ops.draw_ops.len());
    let mut scene_vertices = Vec::with_capacity(draw_ops.scene_vertices.len());
    let mut text_instances = Vec::with_capacity(draw_ops.text_instances.len());
    for batch in &batches {
        for &index in &batch.ops {
            let mut op = draw_ops.draw_ops[index].clone();
            let range = op.vertices.start as usize..(op.vertices.start + op.vertices.len) as usize;
            if op.kind == DrawOpKind::TextAtlas {
                op.vertices.start = text_instances.len() as u32;
                text_instances.extend_from_slice(&draw_ops.text_instances[range]);
            } else {
                op.vertices.start = scene_vertices.len() as u32;
                scene_vertices.extend_from_slice(&draw_ops.scene_vertices[range]);
            }
            ops.push(op);
        }
    }
    draw_ops.draw_ops = ops;
    draw_ops.scene_vertices = scene_vertices;
    draw_ops.text_instances = text_instances;
}

/// The normalized-device bounds of everything `draw_ops` draws.
pub(crate) fn draw_ops_ndc_bounds(draw_ops: &DrawOpArena) -> [f32; 4] {
    draw_ops.draw_ops.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |bounds, op| {
            let op = draw_op_ndc_bounds(draw_ops, op);
            [
                bounds[0].min(op[0]),
                bounds[1].min(op[1]),
                bounds[2].max(op[2]),
                bounds[3].max(op[3]),
            ]
        },
    )
}

/// The normalized-device-coordinate bounds `[min_x, min_y, max_x, max_y]` of
/// everything `op` can cover.
fn draw_op_ndc_bounds(draw_ops: &DrawOpArena, op: &DrawOp) -> [f32; 4] {
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut include = |x: f32, y: f32| {
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x);
        bounds[3] = bounds[3].max(y);
    };
    let range = op.vertices.start as usize..(op.vertices.start + op.vertices.len) as usize;
    if op.kind == DrawOpKind::TextAtlas {
        let instances = &draw_ops.text_instances[range];
        // Two opposite corners span the footprint of axis-aligned
        // glyphs. Check once for the whole draw so the reduction stays
        // branch-free. Rotated and sheared glyphs need all four corners.
        if instances
            .iter()
            .all(|g| g.x_axis[1] == 0.0 && g.y_axis[0] == 0.0)
        {
            for glyph in instances {
                let [x, y] = glyph.top_left;
                include(x, y);
                include(x + glyph.x_axis[0], y + glyph.y_axis[1]);
            }
            return bounds;
        }
        for instance in instances {
            let [x, y] = instance.top_left;
            let [ax, ay] = instance.x_axis;
            let [bx, by] = instance.y_axis;
            include(x, y);
            include(x + ax, y + ay);
            include(x + bx, y + by);
            include(x + ax + bx, y + ay + by);
        }
    } else {
        for vertex in &draw_ops.scene_vertices[range] {
            include(vertex.position[0], vertex.position[1]);
        }
    }
    bounds
}

fn bounds_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

pub(crate) fn cache_draw_ops_internal(
    draw_ops: &DrawOpArena,
    batch_analytic_paths: bool,
) -> Vec<CachedPassBatch> {
    let mut passes = Vec::new();

    for op in &draw_ops.draw_ops {
        // Decide once, when building the packet. Its retained instances
        // can be translated every frame without revisiting the glyphs.
        let needs_backdrop = op.kind == DrawOpKind::TextAtlas && {
            let range = op.vertices.range();
            draw_ops.text_instances[range.start as usize..range.end as usize]
                .iter()
                .any(TextAtlasInstance::needs_backdrop)
        };
        let share_pass = passes.last().is_some_and(|pass: &CachedPassBatch| {
            let op_clip = &draw_ops.clip_states[op.clip_state_index];
            // A backdrop pass can absorb ordinary glyphs too. Continue
            // until a non-text draw could change the paint under the run.
            let same_backdrop = if pass.text_backdrop.is_some() {
                op.kind == DrawOpKind::TextAtlas
            } else {
                !needs_backdrop
            };
            same_backdrop
                && pass.clip_paths.len() == op_clip.clip_paths.len()
                && pass
                    .clip_paths
                    .iter()
                    .zip(op_clip.clip_paths.iter())
                    .all(|(a, b)| a.vertices.start == b.start && a.vertices.len == b.len)
        });
        if !share_pass {
            let clip_state = &draw_ops.clip_states[op.clip_state_index];
            passes.push(CachedPassBatch {
                text_backdrop: None,
                clip_paths: clip_state
                    .clip_paths
                    .iter()
                    .copied()
                    .map(|vertices| PreparedClipPath { vertices })
                    .collect(),
                draws: Vec::new(),
            });
        }

        let pass = passes
            .last_mut()
            .expect("cached pass created before draw insertion");
        if needs_backdrop {
            let b = draw_op_ndc_bounds(draw_ops, op);
            pass.text_backdrop = Some(pass.text_backdrop.map_or(b, |a| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            }));
        }
        let mut kind = prepared_draw_kind(draw_ops, op);
        if batch_analytic_paths && matches!(kind, PreparedDrawKind::AnalyticPath { .. }) {
            kind = PreparedDrawKind::AnalyticPath {
                resource_signature: 0,
            };
        }
        let clip_rect = op.clip_rect;
        if let Some(previous) = pass.draws.last_mut() {
            let previous_end = previous.vertices.start + previous.vertices.len;
            if previous.kind == kind
                && previous.clip_rect == clip_rect
                && previous_end == op.vertices.start
            {
                previous.vertices.len += op.vertices.len;
                continue;
            }
        }

        pass.draws.push(CachedDrawBatch {
            kind,
            clip_rect,
            vertices: op.vertices,
        });
    }

    passes
}

pub(crate) fn prepare_cached_passes(
    cached_passes: &[CachedPassBatch],
    viewport: Size,
    framebuffer_size: (u32, u32),
    translation: Vector,
    external_clip_rect: Option<Rect>,
    scene_vertex_offset: u32,
    clip_vertex_offset: u32,
    text_instance_offset: u32,
) -> Vec<PreparedPassBatch> {
    cached_passes
        .iter()
        .map(|pass| PreparedPassBatch {
            text_backdrop: pass.text_backdrop,
            clip_paths: pass
                .clip_paths
                .iter()
                .copied()
                .map(|clip_path| PreparedClipPath {
                    vertices: clip_path.vertices.offset(clip_vertex_offset),
                })
                .collect(),
            draws: pass
                .draws
                .iter()
                .filter_map(|draw| {
                    let clip_rect = resolve_submission_clip_rect(
                        draw.clip_rect.map(|rect| rect.translate(translation)),
                        external_clip_rect,
                    )?;
                    let clip_rect = match clip_rect {
                        Some(rect) => {
                            if rect.is_empty() {
                                return None;
                            }
                            rect_to_scissor(rect, viewport, framebuffer_size)
                        }
                        None => None,
                    };
                    Some(PreparedDrawBatch {
                        kind: draw.kind,
                        clip_rect,
                        logical_clip: draw.clip_rect,
                        vertices: match draw.kind {
                            PreparedDrawKind::TextAtlas => {
                                draw.vertices.offset(text_instance_offset)
                            }
                            _ => draw.vertices.offset(scene_vertex_offset),
                        },
                    })
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn prepared_draw_kind(draw_ops: &DrawOpArena, op: &DrawOp) -> PreparedDrawKind {
    match op.kind {
        DrawOpKind::Solid => PreparedDrawKind::Solid,
        DrawOpKind::Image {
            handle,
            sampling,
            raster_size,
        } => PreparedDrawKind::Image {
            handle,
            sampling,
            raster_size,
        },
        DrawOpKind::TextAtlas => PreparedDrawKind::TextAtlas,
        DrawOpKind::AnalyticPath { id } => PreparedDrawKind::AnalyticPath {
            resource_signature: draw_ops.analytic_paths[&id].resource_signature,
        },
        DrawOpKind::WidgetShader => PreparedDrawKind::WidgetShader,
        DrawOpKind::CustomShader(id) => PreparedDrawKind::CustomShader(id),
        DrawOpKind::RoundedRect => PreparedDrawKind::RoundedRect,
        DrawOpKind::GradientRect => PreparedDrawKind::GradientRect,
    }
}

pub(crate) fn collect_draw_op_resources(
    draw_ops: &DrawOpArena,
    analytic_paths: &mut HashMap<u64, Arc<AnalyticPathCpuData>>,
    image_resources: &mut HashSet<ImageBindGroupKey>,
) -> bool {
    let mut uses_text_atlas = false;
    for draw in &draw_ops.draw_ops {
        match draw.kind {
            DrawOpKind::Solid => {}
            DrawOpKind::Image {
                handle,
                sampling,
                raster_size,
            } => {
                image_resources.insert(ImageBindGroupKey {
                    handle,
                    sampling,
                    raster_size,
                });
            }
            DrawOpKind::TextAtlas => {
                uses_text_atlas = true;
            }
            DrawOpKind::AnalyticPath { id } => {
                let path = &draw_ops.analytic_paths[&id];
                analytic_paths
                    .entry(path.resource_signature)
                    .or_insert_with(|| path.clone());
            }
            DrawOpKind::WidgetShader | DrawOpKind::CustomShader(_) => {}
            DrawOpKind::RoundedRect => {}
            DrawOpKind::GradientRect => {}
        }
    }
    uses_text_atlas
}

pub(crate) fn prepared_batch_counts(passes: &[PreparedPassBatch]) -> (usize, usize) {
    (
        passes.len(),
        passes
            .iter()
            .map(|pass| pass.clip_paths.len() + pass.draws.len())
            .sum(),
    )
}

pub(crate) fn stamp_draw_op_analytic_path_slots(
    draw_ops: &mut DrawOpArena,
    analytic_path_slots: &HashMap<u64, u32>,
) {
    for draw in &draw_ops.draw_ops {
        let DrawOpKind::AnalyticPath { id } = draw.kind else {
            continue;
        };
        let signature = draw_ops.analytic_paths[&id].resource_signature;
        let Some(slot) = analytic_path_slots.get(&signature).copied() else {
            continue;
        };
        let start = draw.vertices.start as usize;
        let end = start + draw.vertices.len as usize;
        for vertex in &mut draw_ops.scene_vertices[start..end] {
            vertex.shader_params[0] = slot as f32;
        }
    }
}

/// Most fragments a group merges; also aligns groups to packet indices so a
/// change rebuilds only the group around it.
const FRAGMENT_GROUP_SIZE: u32 = 16;

/// Consecutive fragments merged into one GPU fragment, and the members it
/// was built from.
pub(crate) struct FragmentGroup {
    members: Vec<(RetainedPacketId, Arc<DrawOpArena>)>,
    merged: Arc<DrawOpArena>,
}

/// Groups share a placement. The translation and window scissor are applied
/// after batching, so a whole group can move through the origin without
/// changing its identity, geometry or GPU buffers.
pub(crate) fn group_fragments(
    fragments: Vec<RetainedFrameFragment>,
    groups: &mut HashMap<RetainedPacketId, FragmentGroup>,
) -> Vec<RetainedFrameFragment> {
    let mut grouped = Vec::with_capacity(fragments.len());
    let mut live = HashSet::new();
    let mut run: Vec<RetainedFrameFragment> = Vec::new();
    let flush = |run: &mut Vec<RetainedFrameFragment>,
                 grouped: &mut Vec<RetainedFrameFragment>,
                 live: &mut HashSet<RetainedPacketId>,
                 groups: &mut HashMap<RetainedPacketId, FragmentGroup>| {
        if run.len() < 2 {
            grouped.append(run);
            return;
        }
        let first = run[0].id;
        let id = RetainedPacketId {
            container: first.container,
            segment_index: first.segment_index | 1 << 31,
        };
        live.insert(id);
        let current = groups.get(&id).is_some_and(|group| {
            group.members.len() == run.len()
                && group
                    .members
                    .iter()
                    .zip(run.iter())
                    .all(|(member, fragment)| {
                        member.0 == fragment.id && Arc::ptr_eq(&member.1, &fragment.draw_ops)
                    })
        });
        if !current {
            let mut merged = DrawOpArena::default();
            merged.text_instances.reserve_exact(
                run.iter()
                    .map(|fragment| fragment.draw_ops.text_instances.len())
                    .sum(),
            );
            for fragment in run.iter() {
                merged.append_fragment(&fragment.draw_ops);
            }
            groups.insert(
                id,
                FragmentGroup {
                    members: run
                        .iter()
                        .map(|fragment| (fragment.id, Arc::clone(&fragment.draw_ops)))
                        .collect(),
                    merged: Arc::new(merged),
                },
            );
        }
        grouped.push(RetainedFrameFragment {
            id,
            draw_ops: Arc::clone(&groups[&id].merged),
            translation: run[0].translation,
            clip: run[0].clip,
        });
        run.clear();
    };
    #[cfg(test)]
    if FRAGMENT_GROUPING_DISABLED.with(std::cell::Cell::get) {
        groups.clear();
        return fragments;
    }
    for fragment in fragments {
        if run.last().is_some_and(|last| {
            last.id.container != fragment.id.container
                || last.translation != fragment.translation
                || last.clip != fragment.clip
        }) {
            flush(&mut run, &mut grouped, &mut live, groups);
        }
        let ends_group = fragment.id.segment_index % FRAGMENT_GROUP_SIZE == FRAGMENT_GROUP_SIZE - 1;
        run.push(fragment);
        if ends_group || run.len() as u32 >= FRAGMENT_GROUP_SIZE {
            flush(&mut run, &mut grouped, &mut live, groups);
        }
    }
    flush(&mut run, &mut grouped, &mut live, groups);
    groups.retain(|id, _| live.contains(id));
    grouped
}

/// `submission` offset by `translation` and scissored to the window-space
/// `clip`. Only the per-draw scissors change; vertex buffers are shared.
pub(crate) fn place_fragment_submission(
    submission: &PreparedFragmentSubmission,
    translation: Vector,
    clip: Option<Rect>,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> PreparedFragmentSubmission {
    if translation == Vector::ZERO && clip.is_none() {
        return submission.clone();
    }
    let passes = submission
        .passes
        .iter()
        .map(|pass| PreparedPassBatch {
            text_backdrop: pass.text_backdrop,
            clip_paths: pass.clip_paths.clone(),
            draws: pass
                .draws
                .iter()
                .filter_map(|draw| {
                    let clip_rect = resolve_submission_clip_rect(
                        draw.logical_clip.map(|rect| rect.translate(translation)),
                        clip,
                    )?;
                    let clip_rect = match clip_rect {
                        // A clip outside the framebuffer leaves nothing visible.
                        Some(rect) => clip_scissor(rect, viewport, framebuffer_size)?,
                        None => None,
                    };
                    Some(PreparedDrawBatch { clip_rect, ..*draw })
                })
                .collect(),
        })
        .collect();
    PreparedFragmentSubmission {
        passes,
        solid_buffer: submission.solid_buffer.clone(),
        scene_buffer: submission.scene_buffer.clone(),
        analytic_buffer: submission.analytic_buffer.clone(),
        extended_buffer: submission.extended_buffer.clone(),
        clip_buffer: submission.clip_buffer.clone(),
        text_instance_buffer: submission.text_instance_buffer.clone(),
        translation,
    }
}

pub(crate) fn flatten_fragment_passes(
    fragments: Vec<PreparedFragmentSubmission>,
    translations: &PreparedFragmentTranslations,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> Vec<EncodablePassBatch> {
    let mut flattened = Vec::with_capacity(fragments.len());
    for fragment in fragments {
        let translation_offset = translations.offset(fragment.translation);
        for pass in fragment.passes {
            flattened.push(EncodablePassBatch {
                text_backdrop: pass.text_backdrop.and_then(|b| {
                    fragment_pixel_bounds(b, fragment.translation, None, viewport, framebuffer_size)
                }),
                pass,
                solid_buffer: fragment.solid_buffer.clone(),
                scene_buffer: fragment.scene_buffer.clone(),
                analytic_buffer: fragment.analytic_buffer.clone(),
                extended_buffer: fragment.extended_buffer.clone(),
                clip_buffer: fragment.clip_buffer.clone(),
                text_instance_buffer: fragment.text_instance_buffer.clone(),
                translation_offset,
            });
        }
    }
    flattened
}

pub(crate) fn encode_fragment_passes(
    shared: &mut SharedRenderer,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    framebuffer_size: (u32, u32),
    passes: &[EncodablePassBatch],
    translation_bind_group: &wgpu::BindGroup,
    stencil_view: Option<&wgpu::TextureView>,
    bindings: &DrawBindings,
    text_atlas_bind_group: Option<&wgpu::BindGroup>,
    atlas: Option<&mut crate::resources::CachedTextAtlasTexture>,
    analytic_path_resources: Option<&PreparedAnalyticPathResources>,
    damage: Option<PixelRect>,
) -> Result<usize> {
    // Redrawing a damaged region keeps the rest of the target.
    let mut cleared = damage.is_some();
    let mut index = 0;
    let mut render_pass_count = 0;

    let mut atlas = atlas.filter(|_| {
        view.texture()
            .usage()
            .contains(wgpu::TextureUsages::COPY_SRC)
    });
    while index < passes.len() {
        let start = index;
        let mut backdrop = passes[index].text_backdrop;
        let clipped = !passes[index].pass.clip_paths.is_empty();
        index += 1;
        if !clipped {
            // Coalesce adjacent text-only packets into one GPU copy.
            if let Some(mut bounds) = backdrop {
                while let Some(next) = passes.get(index)
                    && next.pass.clip_paths.is_empty()
                    && let Some(rect) = next.text_backdrop
                {
                    bounds = bounds.union(rect);
                    index += 1;
                }
                backdrop = Some(bounds);
            }
            // Solid paint that follows can stay in this pass. Stop before
            // another label that must see the newly drawn paint.
            while index < passes.len()
                && passes[index].pass.clip_paths.is_empty()
                && (atlas.is_none() || passes[index].text_backdrop.is_none())
            {
                index += 1;
            }
        }
        let backdrop = backdrop.and_then(|r| damage.map_or(Some(r), |d| d.intersection(r)));
        let text_atlas_bind_group = if cleared
            && let Some(rect) = backdrop
            && let Some(atlas) = atlas.as_deref_mut()
        {
            Some(atlas.copy_backdrop(shared, encoder, view.texture(), target_format, rect))
        } else {
            text_atlas_bind_group
        };
        if !clipped {
            encode_unclipped_pass_run(
                shared,
                encoder,
                view,
                target_format,
                framebuffer_size,
                &passes[start..index],
                translation_bind_group,
                bindings,
                text_atlas_bind_group,
                analytic_path_resources,
                damage,
                &mut cleared,
            )?;
            render_pass_count += 1;
        } else {
            encode_clipped_pass(
                shared,
                encoder,
                view,
                target_format,
                framebuffer_size,
                &passes[start],
                translation_bind_group,
                stencil_view,
                bindings,
                text_atlas_bind_group,
                analytic_path_resources,
                damage,
                &mut cleared,
            )?;
            render_pass_count += 1;
        }
    }

    Ok(render_pass_count)
}

pub(crate) fn encode_unclipped_pass_run(
    shared: &mut SharedRenderer,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    framebuffer_size: (u32, u32),
    passes: &[EncodablePassBatch],
    translation_bind_group: &wgpu::BindGroup,
    bindings: &DrawBindings,
    text_atlas_bind_group: Option<&wgpu::BindGroup>,
    analytic_path_resources: Option<&PreparedAnalyticPathResources>,
    damage: Option<PixelRect>,
    cleared: &mut bool,
) -> Result<()> {
    let load_op = next_pass_load_op(cleared);
    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("SUI scene unclipped batch pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: load_op,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    });
    let mut state = RenderPassState::default();
    for batch in passes {
        encode_draws_for_pass(
            &mut render_pass,
            shared,
            target_format,
            framebuffer_size,
            &batch.pass,
            batch.solid_buffer.as_ref(),
            batch.scene_buffer.as_ref(),
            batch.analytic_buffer.as_ref(),
            batch.extended_buffer.as_ref(),
            batch.text_instance_buffer.as_ref(),
            translation_bind_group,
            batch.translation_offset,
            false,
            bindings,
            text_atlas_bind_group,
            analytic_path_resources,
            damage,
            &mut state,
        )?;
    }

    Ok(())
}

pub(crate) fn encode_clipped_pass(
    shared: &mut SharedRenderer,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    framebuffer_size: (u32, u32),
    batch: &EncodablePassBatch,
    translation_bind_group: &wgpu::BindGroup,
    stencil_view: Option<&wgpu::TextureView>,
    bindings: &DrawBindings,
    text_atlas_bind_group: Option<&wgpu::BindGroup>,
    analytic_path_resources: Option<&PreparedAnalyticPathResources>,
    damage: Option<PixelRect>,
    cleared: &mut bool,
) -> Result<()> {
    let load_op = next_pass_load_op(cleared);
    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("SUI scene clipped batch pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: load_op,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: stencil_view.expect("stencil view available for path-clipped pass"),
            depth_ops: None,
            // Each path-clipped pass clears and builds its own clip masks, so
            // nothing reads the stencil afterwards. Discarding it saves
            // tile-based GPUs from writing it back to memory.
            stencil_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0),
                store: wgpu::StoreOp::Discard,
            }),
        }),
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    });

    let clip_pipeline = shared.clip_pipeline(target_format);
    render_pass.set_pipeline(clip_pipeline);
    match damage {
        Some(damage) => set_pixel_scissor(&mut render_pass, damage),
        None => render_pass.set_scissor_rect(0, 0, framebuffer_size.0, framebuffer_size.1),
    }
    // Clip paths are part of the fragment, so they move with it.
    render_pass.set_bind_group(0, translation_bind_group, &[batch.translation_offset]);
    let clip_buffer = batch
        .clip_buffer
        .as_ref()
        .expect("clip buffer available for path-clipped pass");
    render_pass.set_vertex_buffer(0, clip_buffer.slice(..));
    for (clip_index, clip_path) in batch.pass.clip_paths.iter().enumerate() {
        render_pass.set_stencil_reference(clip_index as u32);
        render_pass.draw(clip_path.vertices.range(), 0..1);
    }

    let mut state = RenderPassState::default();
    encode_draws_for_pass(
        &mut render_pass,
        shared,
        target_format,
        framebuffer_size,
        &batch.pass,
        batch.solid_buffer.as_ref(),
        batch.scene_buffer.as_ref(),
        batch.analytic_buffer.as_ref(),
        batch.extended_buffer.as_ref(),
        batch.text_instance_buffer.as_ref(),
        translation_bind_group,
        batch.translation_offset,
        true,
        bindings,
        text_atlas_bind_group,
        analytic_path_resources,
        damage,
        &mut state,
    )?;

    Ok(())
}

/// Clear `damage` to transparent black in a target that keeps its other
/// pixels; WebGPU can only clear a whole attachment.
pub(crate) fn encode_damage_clear(
    shared: &mut SharedRenderer,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    damage: PixelRect,
    translations: &PreparedFragmentTranslations,
) {
    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("SUI scene damage clear pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        occlusion_query_set: None,
        timestamp_writes: None,
        multiview_mask: None,
    });
    render_pass.set_pipeline(shared.clear_rect_pipeline(target_format));
    render_pass.set_bind_group(
        0,
        &translations.bind_group,
        &[translations.offset(Vector::ZERO)],
    );
    set_pixel_scissor(&mut render_pass, damage);
    render_pass.set_vertex_buffer(0, shared.clear_triangle_buffer.slice(..));
    render_pass.draw(0..3, 0..1);
}

fn pixel_rect_scissor(rect: PixelRect) -> ScissorRect {
    ScissorRect {
        x: rect.min_x,
        y: rect.min_y,
        width: rect.max_x - rect.min_x,
        height: rect.max_y - rect.min_y,
    }
}

fn scissor_pixel_rect(scissor: ScissorRect) -> PixelRect {
    PixelRect {
        min_x: scissor.x,
        min_y: scissor.y,
        max_x: scissor.x + scissor.width,
        max_y: scissor.y + scissor.height,
    }
}

fn set_pixel_scissor(render_pass: &mut wgpu::RenderPass<'_>, rect: PixelRect) {
    let scissor = pixel_rect_scissor(rect);
    render_pass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
}

pub(crate) fn next_pass_load_op(cleared: &mut bool) -> wgpu::LoadOp<wgpu::Color> {
    if *cleared {
        wgpu::LoadOp::Load
    } else {
        *cleared = true;
        wgpu::LoadOp::Clear(wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        })
    }
}

/// State shared by consecutive fragments in one GPU render pass. Start fresh
/// after a pass boundary or stencil setup, which changes bindings externally.
#[derive(Default)]
pub(crate) struct RenderPassState<'a> {
    kind: Option<PreparedDrawPipelineKind>,
    translation_offset: Option<u32>,
    scissor: Option<Option<ScissorRect>>,
    vertices: Option<&'a wgpu::Buffer>,
    instances: Option<&'a wgpu::Buffer>,
    shared_quad_bound: bool,
    image: Option<ImageBindGroupKey>,
}

pub(crate) fn encode_draws_for_pass<'a>(
    render_pass: &mut wgpu::RenderPass<'_>,
    shared: &mut SharedRenderer,
    target_format: wgpu::TextureFormat,
    framebuffer_size: (u32, u32),
    pass: &PreparedPassBatch,
    solid_buffer: Option<&'a wgpu::Buffer>,
    scene_buffer: Option<&'a wgpu::Buffer>,
    analytic_buffer: Option<&'a wgpu::Buffer>,
    extended_buffer: Option<&'a wgpu::Buffer>,
    text_instance_buffer: Option<&'a wgpu::Buffer>,
    translation_bind_group: &wgpu::BindGroup,
    translation_offset: u32,
    clipped: bool,
    bindings: &DrawBindings,
    text_atlas_bind_group: Option<&wgpu::BindGroup>,
    analytic_path_resources: Option<&PreparedAnalyticPathResources>,
    damage: Option<PixelRect>,
    state: &mut RenderPassState<'a>,
) -> Result<()> {
    // Every scene pipeline reads its translation from group 0, and bind
    // groups stay bound across pipeline changes within a pass.
    if state.translation_offset != Some(translation_offset) {
        render_pass.set_bind_group(0, translation_bind_group, &[translation_offset]);
        state.translation_offset = Some(translation_offset);
    }
    if clipped {
        render_pass.set_stencil_reference(pass.clip_paths.len() as u32);
    }

    for draw in &pass.draws {
        // A damaged redraw draws only inside the damage.
        let scissor = match (draw.clip_rect, damage) {
            (clip, None) => clip,
            (None, Some(damage)) => Some(pixel_rect_scissor(damage)),
            (Some(clip), Some(damage)) => match damage.intersection(scissor_pixel_rect(clip)) {
                Some(rect) => Some(pixel_rect_scissor(rect)),
                None => continue,
            },
        };
        if state.scissor != Some(scissor) {
            match scissor {
                Some(scissor) => render_pass.set_scissor_rect(
                    scissor.x,
                    scissor.y,
                    scissor.width,
                    scissor.height,
                ),
                None => render_pass.set_scissor_rect(0, 0, framebuffer_size.0, framebuffer_size.1),
            }
            state.scissor = Some(scissor);
        }

        let pipeline_kind = draw.kind.pipeline_kind();
        if state.kind != Some(pipeline_kind) {
            let custom;
            let pipeline = match (pipeline_kind, clipped) {
                (PreparedDrawPipelineKind::CustomShader(id), _) => {
                    let draw = &bindings.shaders[&id];
                    custom = draw.pipeline(shared, target_format, clipped);
                    render_pass.set_bind_group(1, &draw.bind_group, &[]);
                    &custom
                }
                (PreparedDrawPipelineKind::Solid, true) => shared.clipped_pipeline(target_format),
                (PreparedDrawPipelineKind::Solid, false) => shared.pipeline(target_format),
                (PreparedDrawPipelineKind::Image, true) => {
                    shared.clipped_image_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::Image, false) => shared.image_pipeline(target_format),
                (PreparedDrawPipelineKind::TextAtlas, true) => {
                    shared.clipped_text_atlas_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::TextAtlas, false) => {
                    shared.text_atlas_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::AnalyticPath, true) => {
                    shared.clipped_analytic_path_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::AnalyticPath, false) => {
                    shared.analytic_path_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::WidgetShader, true) => {
                    shared.clipped_widget_shader_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::WidgetShader, false) => {
                    shared.widget_shader_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::RoundedRect, true) => {
                    shared.clipped_rounded_rect_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::RoundedRect, false) => {
                    shared.rounded_rect_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::GradientRect, true) => {
                    shared.clipped_gradient_rect_pipeline(target_format)
                }
                (PreparedDrawPipelineKind::GradientRect, false) => {
                    shared.gradient_rect_pipeline(target_format)
                }
            };
            render_pass.set_pipeline(pipeline);
            // A pipeline switch can change the layout of group 1. Within
            // one pipeline the atlas and analytic bindings are constant.
            state.image = None;
            match pipeline_kind {
                PreparedDrawPipelineKind::AnalyticPath => {
                    let bind_group = &analytic_path_resources
                        .expect("analytic path resources prepared before retained render pass")
                        .bind_group;
                    render_pass.set_bind_group(1, bind_group, &[]);
                }
                PreparedDrawPipelineKind::TextAtlas => {
                    let bind_group = text_atlas_bind_group
                        .expect("text atlas bind group prepared before retained render pass");
                    render_pass.set_bind_group(1, bind_group, &[]);
                }
                _ => {}
            }
            state.kind = Some(pipeline_kind);
        }

        if let PreparedDrawKind::Image {
            handle,
            sampling,
            raster_size,
        } = draw.kind
        {
            let key = ImageBindGroupKey {
                handle,
                sampling,
                raster_size,
            };
            if state.image != Some(key) {
                let bind_group = bindings
                    .images
                    .get(&key)
                    .expect("image bind group prepared before retained render pass");
                render_pass.set_bind_group(1, bind_group, &[]);
                state.image = Some(key);
            }
        }

        // Keep the whole stream bound across draws. Draw ranges select
        // the rows within it, even when a new scissor or texture intervenes.
        let (buffer, instanced) = match draw.kind {
            PreparedDrawKind::TextAtlas => (
                text_instance_buffer.ok_or_else(|| {
                    Error::new("prepared render batch is missing a text instance buffer")
                })?,
                true,
            ),
            PreparedDrawKind::AnalyticPath { .. } => (
                analytic_buffer.ok_or_else(|| {
                    Error::new("prepared render batch is missing an analytic instance buffer")
                })?,
                true,
            ),
            PreparedDrawKind::RoundedRect | PreparedDrawKind::GradientRect => (
                extended_buffer.ok_or_else(|| {
                    Error::new("prepared render batch is missing an extended vertex buffer")
                })?,
                true,
            ),
            PreparedDrawKind::Solid => (
                solid_buffer.ok_or_else(|| {
                    Error::new("prepared render batch is missing a solid vertex buffer")
                })?,
                false,
            ),
            _ => (
                scene_buffer.ok_or_else(|| {
                    Error::new("prepared render batch is missing a scene vertex buffer")
                })?,
                false,
            ),
        };
        if instanced {
            if !state.shared_quad_bound {
                render_pass.set_vertex_buffer(0, shared.text_quad_buffer.slice(..));
                state.shared_quad_bound = true;
                state.vertices = None;
            }
            if state.instances != Some(buffer) {
                render_pass.set_vertex_buffer(1, buffer.slice(..));
                state.instances = Some(buffer);
            }
            render_pass.draw(0..6, draw.vertices.range());
        } else {
            if state.vertices != Some(buffer) {
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                state.shared_quad_bound = false;
                state.vertices = Some(buffer);
            }
            render_pass.draw(draw.vertices.range(), 0..1);
        }
    }

    Ok(())
}

#[cfg(test)]
pub(crate) const COMPACT_VERTEX_SIZE: u64 = std::mem::size_of::<CompactVertex>() as u64;
#[cfg(test)]
pub(crate) const SOLID_VERTEX_SIZE: u64 = std::mem::size_of::<SolidVertex>() as u64;
#[cfg(test)]
pub(crate) const ANALYTIC_QUAD_INSTANCE_SIZE: u64 =
    std::mem::size_of::<AnalyticQuadInstance>() as u64;
#[cfg(test)]
pub(crate) const EXTENDED_QUAD_INSTANCE_SIZE: u64 =
    std::mem::size_of::<ExtendedQuadInstance>() as u64;
pub(crate) const TEXT_ATLAS_INSTANCE_SIZE: u64 = std::mem::size_of::<TextAtlasInstance>() as u64;

pub(crate) fn rect_to_scissor(
    rect: Rect,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> Option<ScissorRect> {
    clip_scissor(rect, viewport, framebuffer_size).flatten()
}

/// The scissor for `rect`: `Some(None)` when it covers the whole
/// framebuffer, `None` when it leaves no pixel visible.
pub(crate) fn clip_scissor(
    rect: Rect,
    viewport: Size,
    framebuffer_size: (u32, u32),
) -> Option<Option<ScissorRect>> {
    if rect.is_empty() || viewport.is_empty() {
        return None;
    }

    let framebuffer_width = framebuffer_size.0.max(1);
    let framebuffer_height = framebuffer_size.1.max(1);
    let scale_x = framebuffer_width as f32 / viewport.width.max(1.0);
    let scale_y = framebuffer_height as f32 / viewport.height.max(1.0);

    let min_x = quantize_scissor_edge(rect.x().max(0.0) * scale_x, framebuffer_width);
    let min_y = quantize_scissor_edge(rect.y().max(0.0) * scale_y, framebuffer_height);
    let max_x = quantize_scissor_edge(
        (rect.x() + rect.width()).min(viewport.width) * scale_x,
        framebuffer_width,
    );
    let max_y = quantize_scissor_edge(
        (rect.y() + rect.height()).min(viewport.height) * scale_y,
        framebuffer_height,
    );

    if max_x <= min_x || max_y <= min_y {
        return None;
    }

    let scissor = ScissorRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    };
    if scissor.x == 0
        && scissor.y == 0
        && scissor.width == framebuffer_width
        && scissor.height == framebuffer_height
    {
        Some(None)
    } else {
        Some(Some(scissor))
    }
}

pub(crate) fn quantize_scissor_edge(edge: f32, limit: u32) -> u32 {
    edge.round().clamp(0.0, limit as f32) as u32
}

#[cfg(test)]
pub(crate) mod transient_vertex_tests {
    use super::*;

    #[test]
    fn text_damage_bounds_cover_reflected_and_rotated_glyphs() {
        use bytemuck::Zeroable;
        let mut draw = DrawOpArena::default();
        let mut glyph = TextAtlasInstance::zeroed();
        glyph.top_left = [2.0, 1.0];
        glyph.x_axis = [-4.0, 0.0];
        glyph.y_axis = [0.0, -2.0];
        draw.text_instances.push(glyph);
        let mut op = DrawOp {
            kind: DrawOpKind::TextAtlas,
            vertices: PreparedVertices { start: 0, len: 1 },
            clip_rect: None,
            clip_state_index: 0,
            image: None,
        };
        assert_eq!(draw_op_ndc_bounds(&draw, &op), [-2.0, -1.0, 2.0, 1.0]);
        glyph.top_left = [0.0, 2.0];
        glyph.x_axis = [3.0, -3.0];
        glyph.y_axis = [-3.0, -3.0];
        draw.text_instances.push(glyph);
        op.vertices.len = 2;
        assert_eq!(draw_op_ndc_bounds(&draw, &op), [-3.0, -4.0, 3.0, 2.0]);
    }

    #[test]
    fn prepared_batches_compact_basic_vertices_and_instance_rectangle_quads() {
        let vertex = Vertex::basic([0.0; 2], [1.0; 4], [0.0; 2], [0.0; 4]);
        let draw_ops = DrawOpArena {
            scene_vertices: vec![vertex; 18],
            clip_states: vec![ClipState {
                clip_paths: Vec::new(),
            }],
            draw_ops: vec![
                DrawOp {
                    kind: DrawOpKind::Solid,
                    vertices: PreparedVertices { start: 0, len: 6 },
                    clip_rect: None,
                    clip_state_index: 0,
                    image: None,
                },
                DrawOp {
                    kind: DrawOpKind::RoundedRect,
                    vertices: PreparedVertices { start: 6, len: 6 },
                    clip_rect: None,
                    clip_state_index: 0,
                    image: None,
                },
                DrawOp {
                    kind: DrawOpKind::GradientRect,
                    vertices: PreparedVertices { start: 12, len: 6 },
                    clip_rect: None,
                    clip_state_index: 0,
                    image: None,
                },
            ],
            ..DrawOpArena::default()
        };

        let prepared = prepare_frame_batches(draw_ops, Size::new(100.0, 100.0), (100, 100));

        assert_eq!(std::mem::size_of::<CompactVertex>(), 64);
        assert_eq!(std::mem::size_of::<SolidVertex>(), 40);
        assert_eq!(std::mem::size_of::<AnalyticQuadInstance>(), 76);
        assert_eq!(std::mem::size_of::<ExtendedQuadInstance>(), 136);
        assert_eq!(std::mem::size_of::<TextAtlasInstance>(), 76);
        assert_eq!(prepared.solid_vertices.len(), 6);
        assert_eq!(prepared.scene_vertices.len(), 0);
        assert_eq!(prepared.analytic_vertices.len(), 0);
        assert_eq!(prepared.extended_vertices.len(), 2);
        assert_eq!(prepared.passes[0].draws[0].vertices.len, 6);
        assert_eq!(prepared.passes[0].draws[1].vertices.len, 1);
        assert_eq!(prepared.passes[0].draws[2].vertices.len, 1);
    }

    #[test]
    fn packed_text_uvs_preserve_normalized_coordinates() {
        for value in [0.0_f32, 0.125, 0.5, 0.875, 1.0] {
            let unpacked = unpack_unorm16(pack_unorm16(value));
            assert!((unpacked - value).abs() <= (1.0 / u16::MAX as f32));
        }
    }
}
