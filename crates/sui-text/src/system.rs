use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

use sui_core::{Error, Result, Size, WindowId};

use crate::{
    FontRegistry,
    cache::{TextLayoutCache, TextLayoutCacheLimits, TextLayoutCacheSnapshot},
    flatten::FlattenedTextDocument,
    font::{FaceCacheKey, FontContext, ResolvedSpanInput, TextSystemState},
    layout::layout_document,
    model::{
        PersistentTextLayout, TextDocument, TextLayout, TextLayoutHandle, TextLayoutRegistry,
        TextLayoutRequest, TextMeasurement, TextRun, TextStyle,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RuntimeTextTimingDiagnostics {
    /// All measured requests, including size-only requests.
    pub request_count: usize,
    pub size_only_request_count: usize,
    pub size_only_time_us: u64,
    /// Full-layout cache results; size-only requests use the preparation caches.
    pub cache_hit_count: usize,
    pub cache_miss_count: usize,
    pub total_time_us: u64,
    pub prelookup_time_us: u64,
    pub cache_lookup_time_us: u64,
    pub miss_layout_time_us: u64,
}

thread_local! {
    static TEXT_TIMING_COLLECTOR: RefCell<Option<RuntimeTextTimingDiagnostics>> =
        const { RefCell::new(None) };
}

fn text_timing_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("SUI_PROFILE_TEXT_TIMINGS").is_some())
}

pub fn begin_text_timing_collection() {
    if !text_timing_enabled() {
        return;
    }

    TEXT_TIMING_COLLECTOR.with(|collector| {
        *collector.borrow_mut() = Some(RuntimeTextTimingDiagnostics::default());
    });
}

pub fn take_text_timing_collection() -> RuntimeTextTimingDiagnostics {
    if !text_timing_enabled() {
        return RuntimeTextTimingDiagnostics::default();
    }

    TEXT_TIMING_COLLECTOR
        .with(|collector| collector.borrow_mut().take())
        .unwrap_or_default()
}

fn record_text_timing(
    total_time_us: u64,
    prelookup_time_us: u64,
    cache_lookup_time_us: u64,
    miss_layout_time_us: u64,
    cache_hit: bool,
) {
    if !text_timing_enabled() {
        return;
    }

    TEXT_TIMING_COLLECTOR.with(|collector| {
        let mut collector = collector.borrow_mut();
        let Some(diagnostics) = collector.as_mut() else {
            return;
        };
        diagnostics.request_count += 1;
        diagnostics.total_time_us += total_time_us;
        diagnostics.prelookup_time_us += prelookup_time_us;
        diagnostics.cache_lookup_time_us += cache_lookup_time_us;
        diagnostics.miss_layout_time_us += miss_layout_time_us;
        if cache_hit {
            diagnostics.cache_hit_count += 1;
        } else {
            diagnostics.cache_miss_count += 1;
        }
    });
}

fn record_size_timing(total_time_us: u64) {
    TEXT_TIMING_COLLECTOR.with(|collector| {
        if let Some(diagnostics) = collector.borrow_mut().as_mut() {
            diagnostics.request_count += 1;
            diagnostics.size_only_request_count += 1;
            diagnostics.total_time_us += total_time_us;
            diagnostics.size_only_time_us += total_time_us;
        }
    });
}

#[derive(Debug)]
pub struct TextSystem {
    state: OnceLock<std::result::Result<TextSystemState, String>>,
    font_context: Mutex<Option<CachedFontContext>>,
    #[cfg(test)]
    font_context_build_count: AtomicU64,
    layout_cache: Mutex<TextLayoutCache>,
    persistent_layouts: Mutex<Arc<TextLayoutRegistry>>,
    next_layout_handle: AtomicU64,
}

#[derive(Debug)]
struct CachedFontContext {
    revision: u64,
    registry_key: Vec<(sui_core::FontHandle, FaceCacheKey)>,
    // Constructing a cosmic-text FontSystem clones and indexes the complete
    // system font database. Keep that work outside individual layout misses.
    context: FontContext,
}

impl CachedFontContext {
    fn matches(&mut self, fonts: &FontRegistry) -> bool {
        if self.revision == fonts.revision() {
            return true;
        }
        // Independently assembled registries can still share all the same
        // font data. Pay for that check just once per change.
        if !fonts.matches_cache_key(&self.registry_key) {
            return false;
        }
        self.revision = fonts.revision();
        true
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        Self {
            state: OnceLock::new(),
            font_context: Mutex::new(None),
            #[cfg(test)]
            font_context_build_count: AtomicU64::new(0),
            layout_cache: Mutex::new(TextLayoutCache::default()),
            persistent_layouts: Mutex::new(Arc::new(TextLayoutRegistry::default())),
            next_layout_handle: AtomicU64::new(1),
        }
    }
}

fn registered_face_key(fonts: &FontRegistry, handle: sui_core::FontHandle) -> Result<FaceCacheKey> {
    let font = fonts
        .get(handle)
        .ok_or_else(|| Error::new(format!("font handle {} is not registered", handle.get())))?;
    Ok(FaceCacheKey::from_registered_font(font))
}

impl TextSystem {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn with_bundled_fonts() -> Self {
        Self {
            state: OnceLock::from(Ok(
                TextSystemState::with_bundled_fonts().expect("bundled fonts should load")
            )),
            ..Self::default()
        }
    }

    pub fn measure_text(
        &self,
        text: impl Into<String>,
        style: TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<TextMeasurement> {
        let text = text.into();
        if let Some(metrics) = self.cached_plain_measurement(&text, &style, font_registry)? {
            return Ok(metrics);
        }
        self.measure_document(TextDocument::from_plain_text(text, style), font_registry)
    }

    pub fn measure_document(
        &self,
        document: TextDocument,
        font_registry: &FontRegistry,
    ) -> Result<TextMeasurement> {
        Ok(self
            .layout_document(TextLayoutRequest::new(document), font_registry)?
            .measurement())
    }

    /// Measure advance width and natural line-box height without building SUI's
    /// glyph, caret, selection or ink-bounds geometry. Box height does not constrain
    /// the result; box width and paragraph wrapping determine the line breaks.
    pub fn measure_document_size(
        &self,
        request: TextLayoutRequest,
        font_registry: &FontRegistry,
    ) -> Result<Size> {
        let started = text_timing_enabled().then(Instant::now);
        let TextLayoutRequest { document, box_size } = request;
        let document = document.into_normalized();
        // Only a finite width constrains the measurement.
        let width = box_size
            .map(|size| size.width)
            .filter(|width| width.is_finite())
            .map(|width| width.max(0.0));
        let span_face_keys = self.resolve_span_face_keys(&document, font_registry)?;
        let result = self.with_font_context(font_registry, |font_context| {
            let sizes = &mut font_context.preparation.sizes;
            if let Some(size) = sizes.get(&document, &span_face_keys, width) {
                return Ok(size);
            }
            self.measure_uncached_size(font_context, document, &span_face_keys, box_size, width)
        });
        if let Some(started) = started {
            record_size_timing(started.elapsed().as_micros() as u64);
        }
        result
    }

    fn measure_uncached_size(
        &self,
        font_context: &mut FontContext,
        document: TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
        width: Option<f32>,
    ) -> Result<Size> {
        let slot = font_context
            .preparation
            .sizes
            .slot(&document, span_face_keys, width);
        let flattened = FlattenedTextDocument::new(document);
        let resolved_spans = self.resolve_span_inputs(&flattened, font_context)?;
        let size = crate::layout::measure_document_size(
            &flattened,
            &resolved_spans,
            box_size,
            font_context,
        )?;
        font_context.preparation.sizes.insert(slot, size);
        Ok(size)
    }

    /// Size-only measurement of unconstrained plain text. Use measure_text when
    /// ink bounds, ascent, descent or cap height are also needed.
    pub fn measure_text_size(
        &self,
        text: impl Into<String>,
        style: TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<Size> {
        self.measure_document_size(
            TextLayoutRequest::new(TextDocument::from_plain_text(text, style)),
            font_registry,
        )
    }

    /// Measure borrowed plain text without constructing a document on a
    /// single-line cache hit. Line breaks use the normal paragraph split.
    pub fn measure_text_size_ref(
        &self,
        text: &str,
        style: &TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<Size> {
        self.measure_text_size_at_width(text, style, f32::INFINITY, font_registry)
    }

    /// Measure plain text with wrapping at a finite width, without producing
    /// glyph geometry or registering a persistent layout. Nonfinite widths
    /// use the same unconstrained cache entry as `measure_text_size_ref`.
    pub fn measure_text_size_at_width(
        &self,
        text: &str,
        style: &TextStyle,
        width: f32,
        font_registry: &FontRegistry,
    ) -> Result<Size> {
        let width = width.is_finite().then(|| width.max(0.0));
        let box_size = width.map(|width| Size::new(width, f32::INFINITY));
        if text.contains('\n') {
            let document = TextDocument::from_plain_text(text, style.clone());
            return self
                .measure_document_size(TextLayoutRequest { document, box_size }, font_registry);
        }
        let started = text_timing_enabled().then(Instant::now);
        let face = match style.font {
            Some(handle) => registered_face_key(font_registry, handle)?,
            None => self.text_system_state()?.default_face_key(),
        };
        let result = self.with_font_context(font_registry, |context| {
            if let Some(size) = context
                .preparation
                .sizes
                .get_plain(text, style, face, width)
            {
                return Ok(size);
            }
            let document = TextDocument::from_plain_text(text, style.clone());
            self.measure_uncached_size(context, document, &[face], box_size, width)
        });
        if let Some(started) = started {
            record_size_timing(started.elapsed().as_micros() as u64);
        }
        result
    }

    pub fn preparation_cache_snapshot(&self) -> crate::TextPreparationCacheSnapshot {
        self.font_context
            .lock()
            .ok()
            .and_then(|cached| {
                cached
                    .as_ref()
                    .map(|cached| cached.context.preparation.snapshot())
            })
            .unwrap_or_default()
    }

    pub fn shape_text(
        &self,
        text: impl Into<String>,
        box_size: Size,
        style: TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<TextLayout> {
        self.layout_document(
            TextLayoutRequest::new(TextDocument::from_plain_text(text.into(), style))
                .with_box_size(box_size),
            font_registry,
        )
    }

    // An exact borrowed lookup lets baseline queries read the layout's
    // metrics without having to construct or retain its drawing document.
    #[inline]
    fn lookup_plain<R>(
        &self,
        text: &str,
        style: &TextStyle,
        fonts: &FontRegistry,
        query: impl FnOnce(&mut TextLayoutCache, FaceCacheKey) -> Option<R>,
    ) -> Result<Option<R>> {
        if text.contains('\n') {
            return Ok(None);
        }
        let started = text_timing_enabled().then(Instant::now);
        let face = match style.font {
            Some(handle) => registered_face_key(fonts, handle)?,
            None => self.text_system_state()?.default_face_key(),
        };
        let lookup = started.map(|_| Instant::now());
        let result = {
            let mut cache = self
                .layout_cache
                .lock()
                .map_err(|_| Error::new("text layout cache lock was poisoned"))?;
            query(&mut cache, face)
        };
        if result.is_some()
            && let (Some(start), Some(lookup)) = (started, lookup)
        {
            record_text_timing(
                start.elapsed().as_micros() as u64,
                lookup.duration_since(start).as_micros() as u64,
                lookup.elapsed().as_micros() as u64,
                0,
                true,
            );
        }
        Ok(result)
    }

    /// Measure borrowed plain text, reading metrics from the cached shape
    /// even when no widget retains its drawing document.
    pub fn measure_text_ref(
        &self,
        text: &str,
        style: &TextStyle,
        fonts: &FontRegistry,
    ) -> Result<TextMeasurement> {
        if let Some(metrics) = self.cached_plain_measurement(text, style, fonts)? {
            return Ok(metrics);
        }
        self.measure_document(TextDocument::from_plain_text(text, style.clone()), fonts)
    }

    // Keep both measurement APIs on the same lookup. A hit needs neither
    // an owned drawing document nor a new layout version for the paint color.
    #[inline]
    fn cached_plain_measurement(
        &self,
        text: &str,
        style: &TextStyle,
        fonts: &FontRegistry,
    ) -> Result<Option<TextMeasurement>> {
        self.lookup_plain(text, style, fonts, |cache, face| {
            cache.get_plain_measurement(text, style, face, fonts.revision())
        })
    }

    /// Lay out a single style without constructing an owned document
    /// when a previous frame still holds the same paragraph.
    pub fn layout_plain_text(
        &self,
        text: &str,
        style: &TextStyle,
        paragraph: crate::TextParagraphStyle,
        box_size: Option<Size>,
        fonts: &FontRegistry,
    ) -> Result<TextLayout> {
        if let Some(layout) = self.lookup_plain(text, style, fonts, |cache, face| {
            cache.get_plain(text, style, &paragraph, face, box_size, fonts.revision())
        })? {
            return Ok(layout);
        }
        let mut document = TextDocument::from_plain_text(text, style.clone());
        for p in &mut document.paragraphs {
            p.style = paragraph.clone();
        }
        self.layout_document(TextLayoutRequest { document, box_size }, fonts)
    }

    /// Keep the natural layout of an immutable label under a content handle.
    /// Recreating a widget with identical text must not invalidate the draw
    /// packets of every other widget in the same batch.
    pub fn layout_label_persistent(
        &self,
        text: &str,
        style: &TextStyle,
        fonts: &FontRegistry,
    ) -> Result<PersistentTextLayout> {
        let label = match self.lookup_plain(text, style, fonts, |cache, face| {
            cache.get_label(text, style, face, fonts.revision())
        })? {
            Some(cached) => cached,
            None => {
                let document = TextDocument::from_plain_text(text, style.clone());
                let layout = self.layout_document(TextLayoutRequest::new(document), fonts)?;
                PersistentTextLayout::new(crate::cache::label_handle(&layout), layout)
            }
        };
        self.touch_persistent_layout(&label);
        Ok(label)
    }

    pub fn layout_document(
        &self,
        request: TextLayoutRequest,
        font_registry: &FontRegistry,
    ) -> Result<TextLayout> {
        self.shape_text_internal(request, font_registry)
    }

    pub fn shape_text_persistent(
        &self,
        handle: Option<TextLayoutHandle>,
        text: impl Into<String>,
        box_size: Size,
        style: TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<PersistentTextLayout> {
        let layout = self.shape_text(text, box_size, style, font_registry)?;
        Ok(self.pin_layout(handle, layout))
    }

    /// Shape borrowed plain text into the caller's persistent layout slot.
    /// The plain layout cache may reuse an immutable document from a previous frame.
    pub fn shape_text_persistent_ref(
        &self,
        handle: Option<TextLayoutHandle>,
        text: &str,
        box_size: Size,
        style: &TextStyle,
        font_registry: &FontRegistry,
    ) -> Result<PersistentTextLayout> {
        let layout = self.layout_plain_text(
            text,
            style,
            Default::default(),
            Some(box_size),
            font_registry,
        )?;
        Ok(self.pin_layout(handle, layout))
    }

    pub fn layout_document_persistent(
        &self,
        handle: Option<TextLayoutHandle>,
        request: TextLayoutRequest,
        font_registry: &FontRegistry,
    ) -> Result<PersistentTextLayout> {
        let layout = self.layout_document(request, font_registry)?;
        Ok(self.pin_layout(handle, layout))
    }

    pub fn shape_text_run(
        &self,
        run: &TextRun,
        font_registry: &FontRegistry,
    ) -> Result<TextLayout> {
        self.shape_text(
            run.text.clone(),
            run.rect.size,
            run.style.clone(),
            font_registry,
        )
    }

    pub fn shape_text_run_persistent(
        &self,
        handle: Option<TextLayoutHandle>,
        run: &TextRun,
        font_registry: &FontRegistry,
    ) -> Result<PersistentTextLayout> {
        let layout = self.shape_text_run(run, font_registry)?;
        Ok(self.pin_layout(handle, layout))
    }

    pub fn adopt_layout(&self, layout: TextLayout) -> PersistentTextLayout {
        let handle = self.register_layout(&layout);
        PersistentTextLayout::new(handle, layout)
    }

    /// Register a borrowed layout for an immediate draw. Only a new or
    /// replaced registry entry needs its own copy of the layout.
    pub fn register_layout(&self, layout: &TextLayout) -> TextLayoutHandle {
        let handle = TextLayoutHandle::from_layout_id(layout.id());
        self.touch_layout(handle, layout);
        handle
    }

    pub fn touch_persistent_layout(&self, layout: &PersistentTextLayout) {
        self.touch_layout(layout.handle(), layout.layout());
    }

    fn touch_layout(&self, handle: TextLayoutHandle, layout: &TextLayout) {
        let mut registry = self
            .persistent_layouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Painting a measured layout normally only confirms it is still
        // registered. Keep the previous frame's snapshot shared in that case.
        // Geometry alone cannot distinguish layouts drawn in different colors.
        if let Some(current) = registry.get(handle)
            && Arc::ptr_eq(&current.data, &layout.data)
            && Arc::ptr_eq(&current.document, &layout.document)
        {
            return;
        }
        Arc::make_mut(&mut registry).insert(handle, layout.clone());
    }

    pub fn text_layout_registry(&self) -> Arc<TextLayoutRegistry> {
        match self.persistent_layouts.lock() {
            Ok(registry) => Arc::clone(&registry),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }

    pub fn retain_persistent_layouts(&self, handles: &HashSet<TextLayoutHandle>) {
        self.retain_persistent_layouts_with_hasher(handles);
    }

    /// Retain layouts referenced by a scene with its own handle set.
    /// As with `retain_persistent_layouts`, published registries remain immutable.
    pub fn retain_persistent_layouts_with_hasher<S: std::hash::BuildHasher>(
        &self,
        handles: &HashSet<TextLayoutHandle, S>,
    ) {
        match self.persistent_layouts.lock() {
            Ok(mut registry) => Arc::make_mut(&mut registry).retain_handles(handles),
            Err(poisoned) => {
                let mut registry = poisoned.into_inner();
                Arc::make_mut(&mut registry).retain_handles(handles);
            }
        }
    }

    pub fn layout_cache_snapshot(&self) -> TextLayoutCacheSnapshot {
        self.layout_cache
            .lock()
            .ok()
            .map(|cache| cache.snapshot())
            .unwrap_or_default()
    }

    /// The limits of this text system's layout cache.
    pub fn layout_cache_limits(&self) -> TextLayoutCacheLimits {
        self.layout_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .limits()
    }

    /// Sets the limits of this text system's layout cache, which other
    /// text systems do not share.
    ///
    /// Takes effect at the next insert, which is the next layout the cache
    /// does not have. Lower limits evict then.
    pub fn set_layout_cache_limits(&self, limits: TextLayoutCacheLimits) {
        self.layout_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_limits(limits);
    }

    /// Tells the text system that a window begins a frame.
    ///
    /// The layout cache counts frames to tell the layouts in use from those
    /// that changing text has left behind. Once it holds more than a few
    /// megabytes, a new frame drops unreferenced layouts that none of the
    /// last sixteen frames used, least recently used first. A widget or a
    /// retained frame can keep displaying text without measuring it again.
    /// The hard byte and entry limits always apply. Windows that draw in
    /// turn count as one frame, which ends when one of them begins its next.
    ///
    /// A text system that is never told of a frame keeps layouts up to its
    /// entry and byte limits only. Either way, a layout that a caller still
    /// holds when the cache gives it up stays findable for as long as it is
    /// held and the cache keeps its key: see
    /// [`TextLayoutCacheLimits::max_held_key_bytes`].
    pub fn begin_frame(&self, window_id: WindowId) {
        if let Ok(mut cache) = self.layout_cache.lock() {
            cache.begin_frame(window_id);
        }
    }

    /// Hint that headings and emphasized text in this family will be needed
    /// soon. Only the active font registry can be prepared.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prepare_emphasis(&self, style: &TextStyle, fonts: &FontRegistry) {
        if style.font.is_none()
            && let Ok(mut cached) = self.font_context.try_lock()
            && let Some(current) = cached.as_mut()
            && current.matches(fonts)
        {
            current.context.prepare_emphasis(style);
        }
    }

    fn shape_text_internal(
        &self,
        request: TextLayoutRequest,
        font_registry: &FontRegistry,
    ) -> Result<TextLayout> {
        let total_started = text_timing_enabled().then(Instant::now);
        let TextLayoutRequest { document, box_size } = request;
        let normalized_document = document.into_normalized();
        let span_face_keys = self.resolve_span_face_keys(&normalized_document, font_registry)?;
        let prelookup_time_us = total_started
            .as_ref()
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);

        let lookup_started = text_timing_enabled().then(Instant::now);
        if let Some(cached) = self.cached_layout(
            &normalized_document,
            &span_face_keys,
            box_size,
            font_registry.revision(),
        )? {
            let cache_lookup_time_us = lookup_started
                .as_ref()
                .map(|started| started.elapsed().as_micros() as u64)
                .unwrap_or(0);
            let total_time_us = total_started
                .as_ref()
                .map(|started| started.elapsed().as_micros() as u64)
                .unwrap_or(0);
            record_text_timing(
                total_time_us,
                prelookup_time_us,
                cache_lookup_time_us,
                0,
                true,
            );
            return Ok(TextLayout::from_data(cached, normalized_document));
        }

        let cache_lookup_time_us = lookup_started
            .as_ref()
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);

        let layout_started = text_timing_enabled().then(Instant::now);
        let flattened = FlattenedTextDocument::new(normalized_document);
        let layout_id = crate::cache::TextLayoutCacheKey::stable_layout_id(
            &flattened.document,
            &span_face_keys,
            box_size,
        );
        let layout = self.with_font_context(font_registry, |font_context| {
            let resolved_spans = self.resolve_span_inputs(&flattened, font_context)?;
            layout_document(flattened, resolved_spans, box_size, font_context, layout_id)
        })?;
        let miss_layout_time_us = layout_started
            .as_ref()
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        self.store_layout(
            &layout.document,
            &span_face_keys,
            box_size,
            &layout,
            font_registry.revision(),
        )?;
        let total_time_us = total_started
            .as_ref()
            .map(|started| started.elapsed().as_micros() as u64)
            .unwrap_or(0);
        record_text_timing(
            total_time_us,
            prelookup_time_us,
            cache_lookup_time_us,
            miss_layout_time_us,
            false,
        );
        Ok(layout)
    }

    fn pin_layout(
        &self,
        handle: Option<TextLayoutHandle>,
        layout: TextLayout,
    ) -> PersistentTextLayout {
        let handle = handle.unwrap_or_else(|| self.alloc_layout_handle());
        self.touch_layout(handle, &layout);
        PersistentTextLayout::new(handle, layout)
    }

    fn alloc_layout_handle(&self) -> TextLayoutHandle {
        TextLayoutHandle::new(
            self.next_layout_handle
                .fetch_add(1, Ordering::Relaxed)
                .max(1),
        )
    }

    fn resolve_span_inputs(
        &self,
        flattened: &FlattenedTextDocument,
        font_context: &mut FontContext,
    ) -> Result<Vec<ResolvedSpanInput>> {
        flattened
            .spans
            .iter()
            .map(|span| font_context.resolve_span(span.id.clone(), span.text.clone(), &span.style))
            .collect()
    }

    fn resolve_span_face_keys(
        &self,
        document: &TextDocument,
        font_registry: &FontRegistry,
    ) -> Result<Vec<FaceCacheKey>> {
        let state = self.text_system_state()?;
        let default_face_key = state.default_face_key();
        let total_spans = document
            .paragraphs
            .iter()
            .map(|paragraph| paragraph.spans.len())
            .sum();
        let mut keys = Vec::with_capacity(total_spans);
        let mut explicit_face_keys = HashMap::new();

        for paragraph in &document.paragraphs {
            for span in &paragraph.spans {
                let face_key = match span.style.font {
                    Some(handle) => {
                        if let Some(face_key) = explicit_face_keys.get(&handle).copied() {
                            face_key
                        } else {
                            let face_key = registered_face_key(font_registry, handle)?;
                            if total_spans > 1 {
                                explicit_face_keys.insert(handle, face_key);
                            }
                            face_key
                        }
                    }
                    None => default_face_key,
                };
                keys.push(face_key);
            }
        }

        Ok(keys)
    }

    fn cached_layout(
        &self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
        revision: u64,
    ) -> Result<Option<Arc<crate::model::TextLayoutData>>> {
        let mut cache = self
            .layout_cache
            .lock()
            .map_err(|_| Error::new("text layout cache lock was poisoned"))?;
        Ok(cache.get(document, span_face_keys, box_size, revision))
    }

    fn store_layout(
        &self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
        layout: &TextLayout,
        revision: u64,
    ) -> Result<()> {
        let mut cache = self
            .layout_cache
            .lock()
            .map_err(|_| Error::new("text layout cache lock was poisoned"))?;
        cache.insert(document, span_face_keys, box_size, layout, revision);
        Ok(())
    }

    fn text_system_state(&self) -> Result<&TextSystemState> {
        let state = self
            .state
            .get_or_init(|| TextSystemState::new().map_err(|error| error.to_string()));
        match state {
            Ok(state) => Ok(state),
            Err(message) => Err(Error::new(message.clone())),
        }
    }

    fn with_font_context<T>(
        &self,
        font_registry: &FontRegistry,
        operation: impl FnOnce(&mut FontContext) -> Result<T>,
    ) -> Result<T> {
        let mut cached = self
            .font_context
            .lock()
            .map_err(|_| Error::new("text font context cache lock was poisoned"))?;
        let rebuild = cached
            .as_mut()
            .is_none_or(|cached| !cached.matches(font_registry));
        if rebuild {
            *cached = Some(CachedFontContext {
                revision: font_registry.revision(),
                registry_key: font_registry.cache_key(),
                context: self
                    .text_system_state()?
                    .build_font_context(font_registry)?,
            });
            #[cfg(test)]
            self.font_context_build_count
                .fetch_add(1, Ordering::Relaxed);
        }

        operation(
            &mut cached
                .as_mut()
                .expect("font context was initialized")
                .context,
        )
    }

    #[cfg(test)]
    pub(crate) fn font_context_build_count(&self) -> u64 {
        self.font_context_build_count.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
#[path = "tests/preparation.rs"]
mod preparation_tests;

#[cfg(test)]
mod cache_tests {
    use super::*;

    /// Limits as the tests below name them: entries and bytes, with an
    /// eighth of the bytes for the keys of held layouts.
    fn limits(max_entries: usize, max_bytes: usize) -> TextLayoutCacheLimits {
        TextLayoutCacheLimits {
            max_entries,
            max_bytes,
            max_held_key_bytes: max_bytes / 8,
        }
    }

    #[test]
    fn touching_a_layout_preserves_snapshots_and_restores_replaced_or_pruned_handles() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        let pin = |handle, color| {
            system
                .shape_text_persistent(
                    handle,
                    "caption",
                    Size::new(100.0, 30.0),
                    TextStyle {
                        color,
                        ..Default::default()
                    },
                    &fonts,
                )
                .unwrap()
        };
        let black = pin(None, sui_core::Color::BLACK);
        let snapshot = system.text_layout_registry();
        system.touch_persistent_layout(&black);
        assert!(Arc::ptr_eq(&snapshot, &system.text_layout_registry()));

        let white = pin(Some(black.handle()), sui_core::Color::WHITE);
        assert!(black.shares_storage_with(&white));
        let replaced = system.text_layout_registry();
        system.touch_persistent_layout(&black);
        assert_eq!(replaced.get(white.handle()), Some(white.layout()));
        assert_eq!(
            system.text_layout_registry().get(black.handle()),
            Some(black.layout())
        );
        system.retain_persistent_layouts(&HashSet::new());
        system.touch_persistent_layout(&white);
        assert_eq!(
            system.text_layout_registry().get(white.handle()),
            Some(white.layout())
        );
        assert_eq!(snapshot.get(black.handle()), Some(black.layout()));
    }

    #[test]
    fn immediate_draws_reuse_the_matching_version_and_preserve_older_snapshots() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        let draw = |color| {
            let layout = system
                .layout_plain_text(
                    "fresh label",
                    &TextStyle::new(color),
                    Default::default(),
                    None,
                    &fonts,
                )
                .unwrap();
            let handle = system.register_layout(&layout);
            (layout, handle, system.text_layout_registry())
        };
        let (first, handle, old) = draw(sui_core::Color::BLACK);
        let (second, same, reused) = draw(sui_core::Color::BLACK);
        assert_eq!(same, handle);
        assert_eq!(first.version(), second.version());
        assert!(Arc::ptr_eq(&old, &reused));
        let (changed, same, current) = draw(sui_core::Color::WHITE);
        assert_eq!(same, handle);
        assert_ne!(changed.version(), first.version());
        assert_eq!(old.get(handle), Some(&first));
        assert_eq!(current.get(handle), Some(&changed));
        let (again, _, latest) = draw(sui_core::Color::WHITE);
        assert_eq!(again.version(), changed.version());
        assert!(Arc::ptr_eq(&current, &latest));
    }

    #[test]
    fn plain_metrics_reuse_unpinned_shapes_without_changing_draw_versions() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        let white = TextStyle::new(sui_core::Color::WHITE);
        let black = TextStyle::new(sui_core::Color::BLACK);
        for text in ["", "office", "אבג", "नमस्ते", "first\nsecond"] {
            let expected = system
                .measure_document(TextDocument::from_plain_text(text, white.clone()), &fonts)
                .unwrap();
            let before = system.layout_cache_snapshot();
            assert_eq!(
                system.measure_text(text, black.clone(), &fonts).unwrap(),
                expected
            );
            assert_eq!(
                system.measure_text_ref(text, &black, &fonts).unwrap(),
                expected
            );
            let after = system.layout_cache_snapshot();
            assert_eq!(after.hits, before.hits + 2);
            assert_eq!(after.misses, before.misses);
        }

        let label = |style| {
            system
                .layout_label_persistent("office", style, &fonts)
                .unwrap()
        };
        let initial = label(&white);
        let cached = label(&white);
        assert_eq!(initial.handle(), cached.handle());
        system
            .measure_text("office", black.clone(), &fonts)
            .unwrap();
        system.measure_text_ref("office", &black, &fonts).unwrap();
        assert!(Arc::ptr_eq(
            &initial.layout().document,
            &label(&white).layout().document
        ));

        // Drawing a different color through the ordinary layout path must
        // invalidate a handle memoized by a previous persistent lookup.
        let changed = system
            .layout_plain_text("office", &black, Default::default(), None, &fonts)
            .unwrap();
        let other = label(&black);
        assert_eq!(other.handle(), crate::cache::label_handle(&changed));
        assert_ne!(other.handle(), initial.handle());
        assert_eq!(label(&white).handle(), initial.handle());
        assert_eq!(
            system.text_layout_registry().get(other.handle()),
            Some(other.layout())
        );
    }

    #[test]
    fn plain_metrics_match_font_registry_features_and_fallbacks() {
        use crate::{BUNDLED_NOTO_SANS_REGULAR_FONT, FontFamilyStack, FontFeature, RegisteredFont};

        let system = TextSystem::new();
        let mut fonts = FontRegistry::new();
        let font = sui_core::FontHandle::new(1);
        fonts.insert(
            font,
            RegisteredFont::from_bytes(BUNDLED_NOTO_SANS_REGULAR_FONT),
        );
        let mut style = TextStyle {
            font: Some(font),
            font_families: Some(FontFamilyStack::new("sans-serif", &["monospace"])),
            ..TextStyle::default()
        };
        let measure = |style: &TextStyle| system.measure_text_ref("office", style, &fonts).unwrap();
        let first = measure(&style);
        assert!(
            system
                .measure_text_ref("office", &style, &FontRegistry::new())
                .is_err()
        );
        assert!(
            system
                .measure_text("office", style.clone(), &FontRegistry::new())
                .is_err()
        );
        assert_eq!(measure(&style), first);
        assert_eq!(
            system
                .measure_text("office", style.clone(), &fonts)
                .unwrap(),
            first
        );
        style.features.disable(FontFeature::STANDARD_LIGATURES);
        measure(&style);
        style.font_families = Some(FontFamilyStack::new("sans-serif", &["serif"]));
        measure(&style);
        let snapshot = system.layout_cache_snapshot();
        assert_eq!(snapshot.misses, 3);
        assert_eq!(snapshot.hits, 2);
    }

    #[test]
    fn repeated_labels_share_documents_and_handles_without_aliasing_other_colors() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        let label = |text, color| {
            system
                .layout_label_persistent(text, &TextStyle::new(color), &fonts)
                .unwrap()
        };
        let first = label("Open", sui_core::Color::WHITE);
        let registry = system.text_layout_registry();
        let second = label("Open", sui_core::Color::WHITE);
        assert_eq!(first.handle(), second.handle());
        assert!(Arc::ptr_eq(
            &first.layout().document,
            &second.layout().document
        ));
        assert!(Arc::ptr_eq(&registry, &system.text_layout_registry()));
        let other = label("Open", sui_core::Color::BLACK);
        assert_ne!(first.handle(), other.handle());
        assert!(first.shares_storage_with(&other));
        let registry = system.text_layout_registry();
        assert_eq!(registry.get(first.handle()), Some(first.layout()));
        assert_eq!(registry.get(other.handle()), Some(other.layout()));
        assert_eq!(first.style().color, sui_core::Color::WHITE);
        assert_eq!(other.style().color, sui_core::Color::BLACK);
        for text in ["", "line one\nline two", "אבג"] {
            let plain = label(text, sui_core::Color::WHITE);
            let full = system
                .layout_document(
                    TextLayoutRequest::new(TextDocument::from_plain_text(
                        text,
                        TextStyle::new(sui_core::Color::WHITE),
                    )),
                    &fonts,
                )
                .unwrap();
            assert_eq!(plain.layout(), &full);
        }
    }

    #[test]
    fn layout_cache_evicts_lru_entries_without_invalidating_pinned_layouts() {
        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(2, usize::MAX))),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let shape = |text| {
            system
                .shape_text(text, Size::new(200.0, 40.0), TextStyle::default(), &fonts)
                .unwrap()
        };
        let pinned = system.adopt_layout(shape("pinned"));
        shape("hot");
        shape("hot");
        shape("new");
        assert_eq!(system.layout_cache_snapshot().entries, 2);
        let before = system.layout_cache_snapshot();
        shape("hot");
        assert_eq!(system.layout_cache_snapshot().hits, before.hits + 1);
        // The cache gave the pinned layout up for its place, and finds it
        // for as long as it is pinned.
        assert!(shape("pinned").shares_storage_with(pinned.layout()));
        assert_eq!(system.layout_cache_snapshot().hits, before.hits + 2);
        assert_eq!(system.layout_cache_snapshot().misses, before.misses);
        // A layout that nobody holds is gone with its place.
        shape("other");
        shape("new");
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 2);
        assert_eq!(system.layout_cache_snapshot().entries, 2);
        assert_eq!(
            system.text_layout_registry().get(pinned.handle()),
            Some(pinned.layout())
        );
        assert_eq!(pinned.layout().text(), "pinned");
    }

    #[test]
    fn rebuilding_more_labels_than_the_cache_holds_reuses_live_shapes() {
        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(3, 128 * 1024))),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        let render = |color| {
            system.begin_frame(window);
            (0..5)
                .map(|n| {
                    system
                        .shape_text(
                            format!("item {n}"),
                            Size::new(120.0, 24.0),
                            TextStyle {
                                color,
                                ..TextStyle::default()
                            },
                            &fonts,
                        )
                        .unwrap()
                })
                .collect::<Vec<_>>()
        };
        let first = render(sui_core::Color::BLACK);
        let second = render(sui_core::Color::WHITE);
        let snapshot = system.layout_cache_snapshot();
        assert_eq!(snapshot.entries, 3);
        assert_eq!(snapshot.misses, 5);
        assert_eq!(snapshot.hits, 5);
        for (a, b) in first.iter().zip(&second) {
            assert!(a.shares_storage_with(b));
            assert_ne!(a.version(), b.version());
            assert_eq!(b.style().color, sui_core::Color::WHITE);
        }
        let evicted = Arc::downgrade(&first[0].data);
        drop((first, second));
        assert!(
            evicted.upgrade().is_none(),
            "the overflow index cannot pin geometry"
        );
        let _ = render(sui_core::Color::BLACK);
        assert!(system.layout_cache_snapshot().misses > snapshot.misses);
    }

    #[test]
    fn pinned_fallback_shapes_are_rechecked_when_a_registry_clone_changes() {
        use crate::RegisteredFont;
        use sui_core::FontHandle;

        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(1, usize::MAX))),
            ..TextSystem::with_bundled_fonts()
        };
        system.begin_frame(WindowId::new(1));
        let primary = FontHandle::new(1);
        let mut fonts = FontRegistry::new();
        fonts.insert(
            primary,
            RegisteredFont::from_bytes(
                include_bytes!("../assets/NotoSans-Ag-subset.woff").to_vec(),
            ),
        );
        let shape_label = |fonts: &FontRegistry| {
            system
                .shape_text(
                    "A123g",
                    Size::new(200., 40.),
                    TextStyle {
                        font: Some(primary),
                        ..TextStyle::default()
                    },
                    fonts,
                )
                .unwrap()
        };
        let original = shape_label(&fonts);
        shape(&system, &fonts, "evict");
        assert!(original.shares_storage_with(&shape_label(&fonts.clone())));
        let mut changed = fonts.clone();
        changed.insert(
            FontHandle::new(2),
            RegisteredFont::from_bytes(crate::BUNDLED_NOTO_SANS_REGULAR_FONT.to_vec()),
        );
        let refreshed = shape_label(&changed);
        assert!(!original.shares_storage_with(&refreshed));
        assert!(refreshed.shares_storage_with(&shape_label(&changed)));
        assert_eq!(original.text(), refreshed.text());
    }

    #[test]
    fn pinned_keys_last_as_long_as_their_layout_and_no_longer() {
        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(1, usize::MAX))),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);
        let pinned = system
            .shape_text("old", Size::new(200.0, 40.0), TextStyle::default(), &fonts)
            .unwrap();
        shape(&system, &fonts, "next");
        system.begin_frame(window);
        system.begin_frame(window);
        // Still held: found, however many frames did not ask for it.
        shape(&system, &fonts, "old");
        assert_eq!(system.layout_cache_snapshot().misses, 2);
        assert_eq!(pinned.text(), "old");
        // No longer held: its key goes with the next frame, and the text
        // is shaped again.
        drop(pinned);
        system.begin_frame(window);
        assert_eq!(held_keys(&system), (0, 0));
        shape(&system, &fonts, "old");
        assert_eq!(system.layout_cache_snapshot().misses, 3);
    }

    #[test]
    fn oversized_layouts_do_not_evict_small_reusable_layouts() {
        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(10, 16 * 1024))),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        system
            .measure_text("hot", TextStyle::default(), &fonts)
            .unwrap();
        assert_eq!(system.layout_cache_snapshot().entries, 1);
        system
            .measure_text(
                "large document ".repeat(1_000),
                TextStyle::default(),
                &fonts,
            )
            .unwrap();
        assert_eq!(system.layout_cache_snapshot().entries, 1);
        system
            .measure_text("hot", TextStyle::default(), &fonts)
            .unwrap();
        assert_eq!(system.layout_cache_snapshot().hits, 1);
    }

    #[test]
    fn layout_byte_budget_bounds_changing_text_before_the_entry_limit() {
        let system = TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits(100, 16 * 1024))),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        for index in 0..100 {
            system
                .measure_text(
                    format!("temporary status {index}"),
                    TextStyle::default(),
                    &fonts,
                )
                .unwrap();
        }
        let snapshot = system.layout_cache_snapshot();
        assert!(snapshot.entries > 0 && snapshot.entries < 100);
        assert_eq!(snapshot.misses, 100);
    }

    fn shape(system: &TextSystem, fonts: &FontRegistry, text: impl Into<String>) {
        system
            .shape_text(text, Size::new(200.0, 40.0), TextStyle::default(), fonts)
            .unwrap();
    }

    /// A layout that the caller keeps, as a widget keeps the one it draws.
    fn hold(system: &TextSystem, fonts: &FontRegistry, text: impl Into<String>) -> TextLayout {
        system
            .shape_text(text, Size::new(200.0, 40.0), TextStyle::default(), fonts)
            .unwrap()
    }

    /// The keys the cache remembers of layouts it gave up while they were
    /// held: how many, and their bytes.
    fn held_keys(system: &TextSystem) -> (usize, usize) {
        system.layout_cache.lock().unwrap().held_keys()
    }

    fn system_with(limits: TextLayoutCacheLimits) -> TextSystem {
        TextSystem {
            layout_cache: Mutex::new(TextLayoutCache::with_limits(limits)),
            ..TextSystem::default()
        }
    }

    #[test]
    fn held_labels_with_the_same_primary_family_keep_both_fallback_stacks() {
        use crate::FontFamilyStack;

        let system = system_with(limits(1, usize::MAX));
        let fonts = FontRegistry::new();
        let label = |fallbacks| {
            let style = TextStyle {
                font_families: Some(FontFamilyStack::new("Noto Sans", fallbacks)),
                ..TextStyle::default()
            };
            system
                .layout_plain_text("Series", &style, Default::default(), None, &fonts)
                .unwrap()
        };
        let first = label(&["Noto Serif"]);
        let second = label(&["Noto Sans Mono"]);
        assert_ne!(first.id(), second.id());
        // Force both layouts out of the cache's owned entries.
        shape(&system, &fonts, "other");
        let misses = system.layout_cache_snapshot().misses;
        assert_eq!(held_keys(&system).0, 2);
        assert!(first.shares_storage_with(&label(&["Noto Serif"])));
        assert!(second.shares_storage_with(&label(&["Noto Sans Mono"])));
        assert_eq!(system.layout_cache_snapshot().misses, misses);
    }

    #[test]
    fn a_held_layout_is_found_after_idle_frames() {
        let system = system_with(limits(1, usize::MAX));
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);
        let held = hold(&system, &fonts, "held");
        // Another layout takes the cache's one place.
        shape(&system, &fonts, "next");
        let before = system.layout_cache_snapshot();
        assert_eq!(before.entries, 1);

        // Frames in which nothing asks for it: one, then more than the idle
        // rule waits, then many.
        let mut frames = 0;
        for more in [1, 2, crate::cache::IDLE_LAYOUT_FRAMES as usize + 1, 1_000] {
            for _ in 0..more {
                system.begin_frame(window);
            }
            frames += more;
            assert!(
                hold(&system, &fonts, "held").shares_storage_with(&held),
                "after {frames} frames"
            );
        }
        let after = system.layout_cache_snapshot();
        assert_eq!(after.hits, before.hits + 4);
        assert_eq!(after.misses, before.misses);
    }

    #[test]
    fn more_held_layouts_than_entries_are_all_found() {
        let fonts = FontRegistry::new();
        let all_found = |system: &TextSystem, entries: usize, rows: usize| {
            let held: Vec<_> = (0..rows)
                .map(|row| hold(system, &fonts, format!("Row {row}")))
                .collect();
            let filled = system.layout_cache_snapshot();
            assert_eq!(filled.entries, entries);
            assert_eq!(held_keys(system).0, rows - entries);
            for (row, layout) in held.iter().enumerate() {
                assert!(
                    hold(system, &fonts, format!("Row {row}")).shares_storage_with(layout),
                    "row {row} of {rows}"
                );
            }
            let found = system.layout_cache_snapshot();
            assert_eq!(found.hits, filled.hits + rows);
            assert_eq!(found.misses, filled.misses);
        };

        // Under the default limits, in a text system that is told of no
        // frame.
        let entries = TextLayoutCacheLimits::default().max_entries;
        all_found(&TextSystem::new(), entries, entries + 200);

        // Many times more held layouts than the cache has places.
        all_found(&system_with(limits(4, usize::MAX)), 4, 64);
    }

    #[test]
    fn held_layouts_do_not_count_against_the_byte_budget() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        let limits = system.layout_cache_limits();
        let paragraph = |index: usize| {
            let words = "words that fill a paragraph of some length. ".repeat(48);
            format!("Paragraph {index}: {words}")
        };
        // Paragraphs, all held, until the cache has given one up for its
        // bytes, and a few more.
        let mut held = Vec::new();
        while system.layout_cache_snapshot().entries == held.len() {
            assert!(held.len() < limits.max_entries, "bytes run out first");
            held.push(hold(&system, &fonts, paragraph(held.len())));
        }
        for _ in 0..8 {
            held.push(hold(&system, &fonts, paragraph(held.len())));
        }
        let filled = system.layout_cache_snapshot();
        assert!(filled.entries < held.len() - 8);
        assert_eq!(held_keys(&system).0, held.len() - filled.entries);

        for (index, layout) in held.iter().enumerate() {
            assert!(
                hold(&system, &fonts, paragraph(index)).shares_storage_with(layout),
                "paragraph {index} of {}",
                held.len()
            );
        }
        let found = system.layout_cache_snapshot();
        assert_eq!(found.hits, filled.hits + held.len());
        assert_eq!(found.misses, filled.misses);
    }

    #[test]
    fn a_dropped_layout_is_freed_and_its_key_forgotten() {
        let system = system_with(limits(1, usize::MAX));
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);

        let held = hold(&system, &fonts, "held");
        shape(&system, &fonts, "next");
        assert_eq!(held_keys(&system).0, 1);
        // The cache has no reference of its own to a layout it gave up:
        // with its last holder, its glyph data is gone at once.
        let data = Arc::downgrade(&held.data);
        drop(held);
        assert!(data.upgrade().is_none());
        // Its key goes with the next frame.
        assert_eq!(held_keys(&system).0, 1);
        system.begin_frame(window);
        assert_eq!(held_keys(&system), (0, 0));

        // Asked for again, it is shaped and cached like any other layout,
        // and evicted like any other once nobody holds it.
        let before = system.layout_cache_snapshot();
        let again = hold(&system, &fonts, "held");
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 1);
        assert_eq!(system.layout_cache_snapshot().entries, 1);
        drop(again);
        shape(&system, &fonts, "other");
        assert_eq!(held_keys(&system), (0, 0));
        shape(&system, &fonts, "held");
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 3);

        // Without a frame, the key goes when the cache next takes a layout
        // in.
        let held = hold(&system, &fonts, "held once more");
        shape(&system, &fonts, "next");
        drop(held);
        assert_eq!(held_keys(&system).0, 1);
        shape(&system, &fonts, "another");
        assert_eq!(held_keys(&system), (0, 0));
    }

    #[test]
    fn an_unheld_layout_is_evicted_as_before() {
        let system = system_with(limits(2, usize::MAX));
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);
        for text in ["first", "second", "third"] {
            shape(&system, &fonts, text);
        }
        // The least recently used one is gone, and no key of it is kept.
        let filled = system.layout_cache_snapshot();
        assert_eq!(filled.entries, 2);
        assert_eq!(held_keys(&system), (0, 0));
        shape(&system, &fonts, "second");
        shape(&system, &fonts, "third");
        assert_eq!(system.layout_cache_snapshot().hits, filled.hits + 2);
        shape(&system, &fonts, "first");
        assert_eq!(system.layout_cache_snapshot().misses, filled.misses + 1);
        assert_eq!(system.layout_cache_snapshot().entries, 2);
        assert_eq!(held_keys(&system), (0, 0));

        // The same under the byte limit.
        let system = system_with(limits(100, 16 * 1024));
        system.begin_frame(window);
        for index in 0..100 {
            shape(&system, &fonts, format!("temporary status {index}"));
        }
        let filled = system.layout_cache_snapshot();
        assert!(filled.entries > 0 && filled.entries < 100);
        assert_eq!(filled.misses, 100);
        assert_eq!(held_keys(&system), (0, 0));
    }

    #[test]
    fn the_idle_rule_drops_what_nobody_holds_and_keeps_what_is_held() {
        let system = TextSystem {
            layout_cache: Mutex::new(
                TextLayoutCache::with_limits(limits(8, usize::MAX)).with_idle_limit(0),
            ),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        let idle = crate::cache::IDLE_LAYOUT_FRAMES;
        system.begin_frame(window);
        let held = hold(&system, &fonts, "held");
        shape(&system, &fonts, "left behind");
        for _ in 0..2 * idle {
            system.begin_frame(window);
        }
        // What no frame used and nobody holds is gone without a key. What is
        // held stays the cache's own.
        let swept = system.layout_cache_snapshot();
        assert_eq!(swept.entries, 1);
        assert_eq!(held_keys(&system), (0, 0));
        assert!(hold(&system, &fonts, "held").shares_storage_with(&held));
        assert_eq!(system.layout_cache_snapshot().hits, swept.hits + 1);

        // No longer held, it goes the same way.
        drop(held);
        for _ in 0..idle {
            system.begin_frame(window);
        }
        assert_eq!(system.layout_cache_snapshot().entries, 0);
        assert_eq!(held_keys(&system), (0, 0));
        shape(&system, &fonts, "left behind");
        shape(&system, &fonts, "held");
        assert_eq!(system.layout_cache_snapshot().misses, swept.misses + 2);
    }

    #[test]
    fn held_keys_beyond_their_limit_are_forgotten_least_recently_used_first() {
        let fonts = FontRegistry::new();
        // What the key of one of these rows weighs.
        let probe = system_with(limits(1, usize::MAX));
        let _rows = [hold(&probe, &fonts, "Row 0"), hold(&probe, &fonts, "Row 1")];
        let (_, key_bytes) = held_keys(&probe);
        assert!(key_bytes > 0);

        // One place in the cache, and room for the keys of three rows.
        let mut limits = limits(1, usize::MAX);
        limits.max_held_key_bytes = 3 * key_bytes;
        let system = system_with(limits);
        let rows: Vec<_> = (0..4)
            .map(|row| hold(&system, &fonts, format!("Row {row}")))
            .collect();
        assert_eq!(held_keys(&system), (3, 3 * key_bytes));

        // Row 0 is asked for, which leaves row 1 the one used least
        // recently. A fifth row then makes the keys one too many.
        assert!(hold(&system, &fonts, "Row 0").shares_storage_with(&rows[0]));
        let fifth = hold(&system, &fonts, "Row 4");
        assert_eq!(held_keys(&system), (3, 3 * key_bytes));
        let before = system.layout_cache_snapshot();
        for row in [0, 2, 3, 4] {
            let found = hold(&system, &fonts, format!("Row {row}"));
            let held = rows.get(row).unwrap_or(&fifth);
            assert!(found.shares_storage_with(held), "row {row}");
        }
        assert_eq!(system.layout_cache_snapshot().misses, before.misses);

        // The row whose key was forgotten is shaped again when asked for.
        // Nothing that is held was freed or changed.
        let shaped = hold(&system, &fonts, "Row 1");
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 1);
        assert!(!shaped.shares_storage_with(&rows[1]));
        assert_eq!(shaped, rows[1]);
        for (row, layout) in rows.iter().enumerate() {
            assert_eq!(layout.text(), format!("Row {row}"));
            assert!(layout.measurement().width > 0.0);
        }
    }

    #[test]
    fn the_keys_of_dropped_layouts_are_forgotten_before_those_of_held_ones() {
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        // What the key of one of these rows weighs.
        let probe = system_with(limits(1, usize::MAX));
        let _rows = [hold(&probe, &fonts, "Row 0"), hold(&probe, &fonts, "Row 1")];
        let (_, key_bytes) = held_keys(&probe);

        // One place in the cache, and room for the keys of four rows.
        let mut limits = limits(1, usize::MAX);
        limits.max_held_key_bytes = 4 * key_bytes;
        let system = system_with(limits);
        // Two rows that stay held have the oldest keys. Two rows whose
        // holder drops them have the keys after those.
        let kept = [
            hold(&system, &fonts, "Row 0"),
            hold(&system, &fonts, "Row 1"),
        ];
        let dropped = [
            hold(&system, &fonts, "Row 2"),
            hold(&system, &fonts, "Row 3"),
        ];
        let last = hold(&system, &fonts, "Row 4");
        assert_eq!(held_keys(&system), (4, 4 * key_bytes));
        drop(dropped);
        // A frame forgets dropped keys from the least recently used end
        // only, where the held ones stand.
        system.begin_frame(window);
        system.begin_frame(window);
        assert_eq!(held_keys(&system), (4, 4 * key_bytes));

        // One held row more is one key too many. The two dropped ones go,
        // and every held row is still found.
        let more = hold(&system, &fonts, "Row 5");
        assert_eq!(held_keys(&system), (3, 3 * key_bytes));
        let before = system.layout_cache_snapshot();
        for (text, held) in [("Row 0", &kept[0]), ("Row 1", &kept[1]), ("Row 4", &last)] {
            assert!(
                hold(&system, &fonts, text).shares_storage_with(held),
                "{text}"
            );
        }
        assert!(hold(&system, &fonts, "Row 5").shares_storage_with(&more));
        assert_eq!(system.layout_cache_snapshot().misses, before.misses);

        // A dropped row is shaped again when it is asked for.
        shape(&system, &fonts, "Row 2");
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 1);
    }

    #[test]
    fn taking_a_layout_in_does_not_look_at_every_held_key_each_time() {
        let fonts = FontRegistry::new();
        let row = |row: usize| format!("Row {row:03}");
        let probe = system_with(limits(1, usize::MAX));
        let _rows = [hold(&probe, &fonts, row(0)), hold(&probe, &fonts, row(1))];
        let (_, key_bytes) = held_keys(&probe);
        let sweeps = |system: &TextSystem| system.layout_cache.lock().unwrap().held_key_sweeps();

        // One place in the cache, and room for the keys of 64 rows, which
        // 65 held rows fill.
        let keys = 64;
        let mut limits = limits(1, usize::MAX);
        limits.max_held_key_bytes = keys * key_bytes;
        let system = system_with(limits);
        let mut held: Vec<_> = (0..=keys)
            .map(|index| hold(&system, &fonts, row(index)))
            .collect();
        assert_eq!(held_keys(&system), (keys, keys * key_bytes));
        assert_eq!(sweeps(&system), 0);

        // 32 more held rows, each one key too many. The cache looks at all
        // of its keys for a dropped layout when one key in sixteen is new,
        // not for each of them.
        let more = 32;
        for index in 0..more {
            held.push(hold(&system, &fonts, row(keys + 1 + index)));
        }
        assert_eq!(held_keys(&system), (keys, keys * key_bytes));
        let looked = sweeps(&system);
        assert!(looked >= 2, "{looked}");
        assert!(looked <= more * 16 / keys + 1, "{looked}");

        // All of them are held, so the least recently used keys went.
        let before = system.layout_cache_snapshot();
        assert!(hold(&system, &fonts, row(more)).shares_storage_with(&held[more]));
        assert_eq!(system.layout_cache_snapshot().misses, before.misses);
        shape(&system, &fonts, row(more - 1));
        assert_eq!(system.layout_cache_snapshot().misses, before.misses + 1);
    }

    #[test]
    fn the_keys_of_held_layouts_have_a_byte_limit_of_their_own() {
        let fonts = FontRegistry::new();
        // What a row weighs in the cache, and what its key weighs.
        let probe = system_with(limits(1, usize::MAX));
        let first = hold(&probe, &fonts, "Row 0");
        let entry_bytes = probe.layout_cache.lock().unwrap().owned_bytes();
        let _second = hold(&probe, &fonts, "Row 1");
        let (_, key_bytes) = held_keys(&probe);
        assert!(key_bytes > 0 && key_bytes < entry_bytes);
        drop(first);

        // Room for two rows and less than a key more. Three held rows leave
        // two in the cache and the key of one beside them: the key does not
        // take the room of a row.
        let mut limits = limits(100, 2 * entry_bytes + key_bytes / 2);
        limits.max_held_key_bytes = key_bytes;
        let system = system_with(limits);
        let rows: Vec<_> = (0..3)
            .map(|row| hold(&system, &fonts, format!("Row {row}")))
            .collect();
        assert_eq!(system.layout_cache_snapshot().entries, 2);
        assert_eq!(held_keys(&system), (1, key_bytes));
        let filled = system.layout_cache_snapshot();
        for (row, layout) in rows.iter().enumerate() {
            assert!(hold(&system, &fonts, format!("Row {row}")).shares_storage_with(layout));
        }
        assert_eq!(system.layout_cache_snapshot().misses, filled.misses);
    }

    #[test]
    fn the_default_limits_are_unchanged() {
        let limits = TextLayoutCacheLimits::default();
        assert_eq!(limits.max_entries, 4_096);
        assert_eq!(limits.max_bytes, 32 * 1024 * 1024);
        assert_eq!(limits.max_held_key_bytes, 4 * 1024 * 1024);
        assert_eq!(TextSystem::new().layout_cache_limits(), limits);
    }

    #[test]
    fn a_raised_limit_holds_more() {
        let fonts = FontRegistry::new();
        let rows = TextLayoutCacheLimits::default().max_entries + 8;
        let fill = |system: &TextSystem| {
            for row in 0..rows {
                shape(system, &fonts, format!("Row {row}"));
            }
            system.layout_cache_snapshot()
        };

        // Under the default limits the first rows are gone again.
        let system = TextSystem::new();
        let filled = fill(&system);
        assert_eq!(filled.entries, rows - 8);
        shape(&system, &fonts, "Row 0");
        assert_eq!(system.layout_cache_snapshot().misses, filled.misses + 1);

        // With room for all of them, all of them stay.
        let system = TextSystem::new();
        let mut limits = system.layout_cache_limits();
        limits.max_entries = rows;
        system.set_layout_cache_limits(limits);
        assert_eq!(system.layout_cache_limits(), limits);
        let filled = fill(&system);
        assert_eq!(filled.entries, rows);
        let found = fill(&system);
        assert_eq!(found.hits, filled.hits + rows);
        assert_eq!(found.misses, filled.misses);
    }

    #[test]
    fn a_lowered_limit_evicts_at_the_next_insert() {
        let system = TextSystem::new();
        let fonts = FontRegistry::new();
        for row in 0..8 {
            shape(&system, &fonts, format!("Row {row}"));
        }
        let mut limits = system.layout_cache_limits();
        limits.max_entries = 3;
        system.set_layout_cache_limits(limits);

        // Nothing goes until the cache takes a layout in. A layout it has
        // is no insert.
        let lowered = system.layout_cache_snapshot();
        assert_eq!(lowered.entries, 8);
        shape(&system, &fonts, "Row 0");
        assert_eq!(system.layout_cache_snapshot().entries, 8);
        assert_eq!(system.layout_cache_snapshot().hits, lowered.hits + 1);

        // The insert leaves the three that were used last.
        shape(&system, &fonts, "Row 8");
        let evicted = system.layout_cache_snapshot();
        assert_eq!(evicted.entries, 3);
        for row in [0, 7, 8] {
            shape(&system, &fonts, format!("Row {row}"));
        }
        assert_eq!(system.layout_cache_snapshot().hits, evicted.hits + 3);
        shape(&system, &fonts, "Row 1");
        assert_eq!(system.layout_cache_snapshot().misses, evicted.misses + 1);

        // So does a byte limit, here one that no layout fits in.
        limits.max_bytes = 1;
        system.set_layout_cache_limits(limits);
        assert_eq!(system.layout_cache_snapshot().entries, 3);
        shape(&system, &fonts, "Row 9");
        assert_eq!(system.layout_cache_snapshot().entries, 0);

        // And the limit of the keys of held layouts. Two rows are held
        // beyond the cache's one place, which a layout nobody holds has.
        let system = system_with(self::limits(1, usize::MAX));
        let _rows = [
            hold(&system, &fonts, "Row 0"),
            hold(&system, &fonts, "Row 1"),
        ];
        shape(&system, &fonts, "Row 2");
        let (keys, bytes) = held_keys(&system);
        assert_eq!(keys, 2);
        let mut limits = system.layout_cache_limits();
        limits.max_held_key_bytes = bytes / 2;
        system.set_layout_cache_limits(limits);
        assert_eq!(held_keys(&system), (2, bytes));
        shape(&system, &fonts, "Row 3");
        assert_eq!(held_keys(&system), (1, bytes / 2));
    }

    #[test]
    fn a_new_frame_drops_the_layouts_that_changing_text_left_behind() {
        let system = TextSystem {
            layout_cache: Mutex::new(
                TextLayoutCache::with_limits(limits(1_000, usize::MAX)).with_idle_limit(0),
            ),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        let kept = crate::cache::IDLE_LAYOUT_FRAMES as usize;
        let frames = kept + 10;
        // A number that is different in every frame, beside a label that stays.
        for frame in 0..frames {
            system.begin_frame(window);
            shape(&system, &fonts, format!("{frame} ms"));
            shape(&system, &fonts, "Frame time");
        }

        // The label, and the numbers of the last frames.
        let snapshot = system.layout_cache_snapshot();
        assert_eq!(snapshot.entries, 1 + kept);
        assert_eq!(snapshot.hits, frames - 1);
        shape(&system, &fonts, format!("{} ms", frames - kept));
        shape(&system, &fonts, format!("{} ms", frames - 1));
        assert_eq!(system.layout_cache_snapshot().hits, frames + 1);
        shape(&system, &fonts, format!("{} ms", frames - kept - 1));
        assert_eq!(system.layout_cache_snapshot().misses, snapshot.misses + 1);
    }

    #[test]
    fn retained_text_survives_idle_sweeps_until_its_last_snapshot_is_gone() {
        let system = TextSystem {
            layout_cache: Mutex::new(
                TextLayoutCache::with_limits(limits(8, usize::MAX)).with_idle_limit(0),
            ),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);
        let live = system
            .shape_text(
                "visible",
                Size::new(200.0, 40.0),
                TextStyle::default(),
                &fonts,
            )
            .unwrap();
        shape(&system, &fonts, "discard");
        for _ in 0..(2 * crate::cache::IDLE_LAYOUT_FRAMES) {
            system.begin_frame(window);
        }
        assert_eq!(system.layout_cache_snapshot().entries, 1);
        shape(&system, &fonts, "visible");
        assert_eq!(system.layout_cache_snapshot().hits, 1);
        drop(live);
        for _ in 0..crate::cache::IDLE_LAYOUT_FRAMES {
            system.begin_frame(window);
        }
        assert_eq!(system.layout_cache_snapshot().entries, 0);
    }

    #[test]
    fn layouts_within_the_idle_limit_outlast_the_frames_that_used_them() {
        let system = TextSystem::default();
        let fonts = FontRegistry::new();
        let window = WindowId::new(1);
        system.begin_frame(window);
        for index in 0..20 {
            shape(&system, &fonts, format!("Row {index}"));
        }
        for _ in 0..crate::cache::IDLE_LAYOUT_FRAMES + 10 {
            system.begin_frame(window);
        }

        let before = system.layout_cache_snapshot();
        assert_eq!(before.entries, 20);
        for index in 0..20 {
            shape(&system, &fonts, format!("Row {index}"));
        }
        let after = system.layout_cache_snapshot();
        assert_eq!(after.hits, before.hits + 20);
        assert_eq!(after.misses, before.misses);
    }

    #[test]
    fn windows_that_draw_in_turn_count_as_one_frame() {
        let system = TextSystem {
            layout_cache: Mutex::new(
                TextLayoutCache::with_limits(limits(1_000, usize::MAX)).with_idle_limit(0),
            ),
            ..TextSystem::default()
        };
        let fonts = FontRegistry::new();
        // More windows than the frames a layout may sit unused for: were
        // each window's frame the cache's own, a window would find its
        // layout dropped by the time its turn came round again.
        let windows: Vec<WindowId> = (1..=crate::cache::IDLE_LAYOUT_FRAMES + 4)
            .map(WindowId::new)
            .collect();
        // Each window lays its own text out again in each of its frames.
        for _ in 0..6 {
            for &window in &windows {
                system.begin_frame(window);
                shape(&system, &fonts, format!("Window {}", window.get()));
            }
        }

        let snapshot = system.layout_cache_snapshot();
        assert_eq!(snapshot.entries, windows.len());
        assert_eq!(snapshot.misses, windows.len());
        assert_eq!(snapshot.hits, 5 * windows.len());
    }
}
