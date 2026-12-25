//! Reusable destination buffers and staging storage for frame uploads.
use bytemuck::Pod;

const STAGING_CHUNK_BYTES: usize = 256 * 1024;

struct PendingCopy {
    source: wgpu::Buffer,
    source_offset: u64,
    target: wgpu::Buffer,
    target_offset: u64,
    size: u64,
}

#[derive(Default)]
pub(crate) struct GpuUploads {
    belt: Option<wgpu::util::StagingBelt>,
    // The bytes live in the belt. Keep the copy descriptions until submit
    // so a skipped surface or failed draw can retry with a new encoder.
    pending: Vec<PendingCopy>,
    pub(crate) bytes_written: u64,
}

impl GpuUploads {
    /// Free the staging memory between frames; it is recreated on demand.
    pub(crate) fn release(&mut self) {
        if self.pending.is_empty() {
            self.pending = Vec::new();
            self.belt = None;
        }
    }

    pub(crate) fn write_buffer(
        &mut self,
        device: &wgpu::Device,
        target: &wgpu::Buffer,
        offset: u64,
        bytes: &[u8],
    ) {
        if bytes.is_empty() {
            return;
        }
        self.bytes_written = self.bytes_written.wrapping_add(bytes.len() as u64);
        let belt = self.belt.get_or_insert_with(|| {
            wgpu::util::StagingBelt::new(device.clone(), STAGING_CHUNK_BYTES as u64)
        });
        // The belt allocates oversized writes at their exact length. A text
        // stream growing a few glyphs each frame would strand a succession
        // of slightly smaller buffers. Keep every piece reusable.
        for (index, chunk) in bytes.chunks(STAGING_CHUNK_BYTES).enumerate() {
            let start = offset + (index * STAGING_CHUNK_BYTES) as u64;
            let size = wgpu::BufferSize::new(chunk.len() as u64).expect("nonempty chunk");
            let source = belt.allocate(
                size,
                const { wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT).unwrap() },
            );
            source
                .get_mapped_range_mut()
                .expect("staging buffer mapped")
                .copy_from_slice(chunk);
            self.pending.push(PendingCopy {
                source: source.buffer().clone(),
                source_offset: source.offset(),
                target: target.clone(),
                target_offset: start,
                size: size.get(),
            });
        }
    }

    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        self.encode_from(encoder, 0);
    }

    /// A subtree can prepare new uploads after the parent's copies were
    /// encoded. Record only those copies before drawing the subtree.
    pub(crate) fn checkpoint(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn discard_after(&mut self, checkpoint: usize) {
        self.pending.truncate(checkpoint);
    }

    pub(crate) fn encode_from(&self, encoder: &mut wgpu::CommandEncoder, start: usize) {
        for copy in &self.pending[start..] {
            encoder.copy_buffer_to_buffer(
                &copy.source,
                copy.source_offset,
                &copy.target,
                copy.target_offset,
                copy.size,
            );
        }
    }

    /// The output transform can change its uniform after scene encoding.
    /// Place just that copy ahead of the pass that reads it.
    pub(crate) fn write_uniform(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Buffer,
        bytes: &[u8],
    ) {
        let start = self.pending.len();
        self.write_buffer(device, target, 0, bytes);
        self.encode_from(encoder, start);
    }

    pub(crate) fn finish(&mut self, encoder: &wgpu::CommandEncoder) {
        if self.pending.is_empty() {
            return;
        }
        self.belt
            .as_mut()
            .expect("upload belt initialized")
            .finish_and_recall_on_submit(encoder);
        self.pending.clear();
    }
}

// Bound CPU copies independently of GPU buffer capacity. Oversized streams
// keep the full-upload fallback, and shadows follow their window/fragment lifetime.
const MAX_VERTEX_SHADOW_BYTES: usize = 4 * 1024 * 1024;
// Packet-local allocations must not multiply the old six-stream shadow budget.
pub(crate) const MAX_WINDOW_VERTEX_SHADOW_BYTES: usize = 6 * MAX_VERTEX_SHADOW_BYTES;

#[derive(Default)]
pub(crate) struct VertexBuffer {
    pub(crate) buffer: Option<wgpu::Buffer>,
    shadow: Vec<u8>,
}

impl VertexBuffer {
    pub(crate) fn upload<T: Pod>(
        &mut self,
        device: &wgpu::Device,
        uploads: &mut GpuUploads,
        label: &str,
        vertices: &[T],
    ) -> Option<wgpu::Buffer> {
        let bytes = bytemuck::cast_slice(vertices);
        if bytes.is_empty() {
            return None;
        }
        let size = bytes.len() as u64;
        let allocated = self
            .buffer
            .as_ref()
            .is_none_or(|buffer| buffer.size() < size);
        if allocated {
            self.buffer = Some(
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size
                        .next_power_of_two()
                        .min(device.limits().max_buffer_size),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            );
        }
        let buffer = self.buffer.as_ref().expect("vertex buffer allocated");
        let range = if allocated || bytes.len() > MAX_VERTEX_SHADOW_BYTES {
            0..bytes.len()
        } else {
            changed_vertex_range(&self.shadow, bytes)
        };
        if !range.is_empty() {
            uploads.write_buffer(device, buffer, range.start as u64, &bytes[range.clone()]);
        }
        if bytes.len() <= MAX_VERTEX_SHADOW_BYTES {
            if self.shadow.capacity() < bytes.len() {
                // Grow with the vertex buffer rather than reallocating the
                // shadow on every small increase in the glyph count.
                let capacity = bytes.len().next_power_of_two().min(MAX_VERTEX_SHADOW_BYTES);
                self.shadow.reserve_exact(capacity - self.shadow.len());
            }
            self.shadow.resize(bytes.len(), 0);
            self.shadow[range.clone()].copy_from_slice(&bytes[range]);
        } else {
            self.shadow = Vec::new();
        }
        Some(buffer.clone())
    }
}

#[derive(Default)]
pub(crate) struct FragmentBuffers {
    pub(crate) solid: VertexBuffer,
    pub(crate) scene: VertexBuffer,
    pub(crate) analytic: VertexBuffer,
    pub(crate) extended: VertexBuffer,
    pub(crate) clip: VertexBuffer,
    pub(crate) text: VertexBuffer,
    pub(crate) prepared: Option<PreparedFragmentCache>,
}

pub(crate) struct PreparedFragmentCache {
    pub(crate) source: std::sync::Arc<crate::draw::DrawOpArena>,
    pub(crate) viewport: sui_core::Size,
    pub(crate) framebuffer_size: (u32, u32),
    // Arena compaction may move a path without changing its geometry. Check
    // only the slots referenced by this fragment before reusing GPU instances.
    pub(crate) analytic_slots: Vec<(u64, u32)>,
    pub(crate) submission: crate::draw::PreparedFragmentSubmission,
}

impl PreparedFragmentCache {
    pub(crate) fn matches(
        &self,
        source: &std::sync::Arc<crate::draw::DrawOpArena>,
        viewport: sui_core::Size,
        framebuffer_size: (u32, u32),
        slots: Option<&std::collections::HashMap<u64, u32>>,
    ) -> bool {
        std::sync::Arc::ptr_eq(&self.source, source)
            && self.viewport == viewport
            && self.framebuffer_size == framebuffer_size
            && self
                .analytic_slots
                .iter()
                .all(|(signature, slot)| slots.and_then(|slots| slots.get(signature)) == Some(slot))
    }
}

impl FragmentBuffers {
    pub(crate) fn limit_shadows(&mut self, remaining: &mut usize) {
        for stream in [
            &mut self.solid,
            &mut self.scene,
            &mut self.analytic,
            &mut self.extended,
            &mut self.clip,
            &mut self.text,
        ] {
            let bytes = stream.shadow.capacity();
            if bytes <= *remaining {
                *remaining -= bytes;
            } else {
                stream.shadow = Vec::new();
            }
        }
    }
}

/// Compare aligned chunks, then tighten the changed interval to copy alignment.
/// Suffix comparisons use the same offsets even when a stream grows or shrinks.
fn changed_vertex_range(previous: &[u8], next: &[u8]) -> std::ops::Range<usize> {
    const CHUNK: usize = 64;
    const ALIGN: usize = wgpu::COPY_BUFFER_ALIGNMENT as usize;
    debug_assert_eq!(next.len() % ALIGN, 0);
    let common = previous.len().min(next.len());
    let mut first = 0;
    while first + CHUNK <= common && previous[first..first + CHUNK] == next[first..first + CHUNK] {
        first += CHUNK;
    }
    while first < common && previous[first] == next[first] {
        first += 1;
    }
    if first == next.len() {
        return first..first;
    }
    let mut last = next.len();
    if next.len() <= previous.len() {
        while last >= first + CHUNK && previous[last - CHUNK..last] == next[last - CHUNK..last] {
            last -= CHUNK;
        }
        while last > first && previous[last - 1] == next[last - 1] {
            last -= 1;
        }
    }
    first / ALIGN * ALIGN..last.div_ceil(ALIGN) * ALIGN
}

#[cfg(test)]
mod tests {
    use super::changed_vertex_range;

    #[test]
    fn packet_shadows_share_a_window_budget_charged_by_capacity() {
        let mut first = super::FragmentBuffers::default();
        let mut second = super::FragmentBuffers::default();
        first.solid.shadow = vec![0; 16];
        second.text.shadow = vec![0; 16];
        let mut remaining = 24;
        first.limit_shadows(&mut remaining);
        second.limit_shadows(&mut remaining);
        assert_eq!(remaining, 8);
        assert_eq!(first.solid.shadow.capacity(), 16);
        assert_eq!(second.text.shadow.capacity(), 0);
    }

    #[test]
    fn dirty_range_handles_alignment_growth_shrink_and_multiple_edits() {
        let previous = vec![7; 256];
        assert_eq!(changed_vertex_range(&previous, &previous), 256..256);
        assert_eq!(changed_vertex_range(&previous, &previous[..128]), 128..128);
        assert_eq!(changed_vertex_range(&previous[..128], &previous), 128..256);
        let mut changed = previous.clone();
        changed[69] = 8;
        assert_eq!(changed_vertex_range(&previous, &changed), 68..72);
        changed[200] = 8;
        assert_eq!(changed_vertex_range(&previous, &changed), 68..204);
        assert_eq!(changed_vertex_range(&previous, &changed[..128]), 68..72);
        assert_eq!(changed_vertex_range(&[], &previous), 0..256);
        assert_eq!(changed_vertex_range(&previous, &[]), 0..0);
    }

    #[test]
    fn chunked_upload_preserves_nonzero_offsets_and_the_short_last_piece() {
        let mut renderer = crate::WgpuRenderer::new();
        renderer.ensure_shared(None).unwrap();
        let shared = renderer.shared.as_ref().unwrap();
        let chunk = super::STAGING_CHUNK_BYTES;
        let mut data = vec![1u8; 2 * chunk + 12];
        data[chunk..].fill(2);
        data[2 * chunk..].fill(3);
        let target = shared.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("chunked upload readback"),
            size: data.len() as u64 + 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut uploads = super::GpuUploads::default();
        uploads.write_buffer(&shared.device, &target, 8, &data);
        assert_eq!(uploads.bytes_written, data.len() as u64);
        let mut encoder = shared.device.create_command_encoder(&Default::default());
        uploads.encode(&mut encoder);
        uploads.finish(&encoder);
        shared.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = target.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        shared
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        rx.recv().unwrap().unwrap();
        let copied = slice.get_mapped_range().unwrap();
        assert_eq!(&copied[..8], &[0; 8]);
        assert_eq!(&copied[8..8 + data.len()], data.as_slice());
        assert_eq!(&copied[8 + data.len()..], &[0; 8]);
    }

    #[test]
    fn large_streams_drop_the_cpu_shadow_and_small_streams_resume_delta_uploads() {
        use super::{GpuUploads, MAX_VERTEX_SHADOW_BYTES, VertexBuffer};
        let mut renderer = crate::WgpuRenderer::new();
        renderer
            .render(&sui_scene::SceneFrame::new(
                sui_core::WindowId::new(8958),
                sui_core::Size::new(1.0, 1.0),
            ))
            .unwrap();
        let shared = renderer.shared.as_ref().unwrap();
        let mut uploads = GpuUploads::default();
        let mut buffer = VertexBuffer::default();
        let large = vec![1u32; MAX_VERTEX_SHADOW_BYTES / 4 + 1];
        buffer.upload(&shared.device, &mut uploads, "oversized stream", &large);
        assert_eq!(buffer.shadow.capacity(), 0);
        let small = [3u32; 64];
        buffer.upload(&shared.device, &mut uploads, "small stream", &small);
        assert!(buffer.shadow.capacity() <= MAX_VERTEX_SHADOW_BYTES);
        let written = uploads.bytes_written;
        buffer.upload(&shared.device, &mut uploads, "unchanged stream", &small);
        assert_eq!(uploads.bytes_written, written);
        let mut encoder = shared.device.create_command_encoder(&Default::default());
        uploads.encode(&mut encoder);
        uploads.finish(&encoder);
        shared.queue.submit([encoder.finish()]);
    }
}
