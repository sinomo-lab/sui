use std::{
    collections::hash_map::DefaultHasher,
    hash::{BuildHasher, Hash, Hasher},
    sync::{Arc, Weak},
};

// Buckets are confirmed by comparing whole keys, so the bucket hash only needs
// to be fast; every label paint looks its layout up.
use rustc_hash::FxBuildHasher;

use sui_core::{FontHandle, Size, WindowId};

use crate::{
    font::FaceCacheKey,
    model::{
        FontFamilyStack, PersistentTextLayout, TextDocument, TextLayout, TextLayoutData,
        TextLayoutHandle, TextLayoutId, TextLayoutVersion, TextMeasurement, TextParagraphStyle,
        TextStyle,
    },
    style::{FontFeatures, FontStretch, FontStyle},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SizeCacheKey {
    width_bits: u32,
    height_bits: u32,
}

impl From<Size> for SizeCacheKey {
    fn from(value: Size) -> Self {
        Self {
            width_bits: value.width.to_bits(),
            height_bits: value.height.to_bits(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FamilyKey(FontFamilyStack);

impl PartialEq for FamilyKey {
    fn eq(&self, other: &Self) -> bool {
        // Themed labels normally share both static slices. Other callers
        // can store the same names separately, so still compare by value.
        (std::ptr::eq(self.0.primary, other.0.primary)
            && std::ptr::eq(self.0.fallbacks, other.0.fallbacks))
            || self.0 == other.0
    }
}

impl Eq for FamilyKey {}

impl Hash for FamilyKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TextStyleCacheKey {
    font_handle: Option<u64>,
    font_families: Option<FamilyKey>,
    font_size_bits: u32,
    line_height_bits: u32,
    weight: u16,
    style: FontStyle,
    stretch: FontStretch,
    // Features are hashed into a u64 so the key stays `Copy` and cheap to compare; layouts with
    // different OpenType features must not share a cache entry.
    features_hash: u64,
}

impl TextStyleCacheKey {
    fn new(style: &TextStyle) -> Self {
        Self {
            font_handle: style.font.map(FontHandle::get),
            font_families: style.font_families.map(FamilyKey),
            font_size_bits: style.font_size.to_bits(),
            line_height_bits: style.line_height.to_bits(),
            weight: style.weight.value(),
            style: style.style,
            stretch: style.stretch,
            features_hash: hash_features(&style.features),
        }
    }
}

fn hash_features(features: &FontFeatures) -> u64 {
    if features.is_empty() {
        // Keep the existing key and layout ID, but hash the common empty
        // feature list only once across all text probes.
        static EMPTY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        *EMPTY.get_or_init(|| hash_value(features))
    } else {
        hash_value(features)
    }
}

fn hash_value(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// A borrowed single-span request. Size and shape lookups share the
/// same bucket index as the equivalent owned document.
struct PlainKey<'a> {
    text: &'a str,
    style: TextStyleCacheKey,
    paragraph: &'a TextParagraphStyle,
    face: FaceCacheKey,
    size: Option<SizeCacheKey>,
}

fn same_color(a: sui_core::Color, b: sui_core::Color) -> bool {
    a.space == b.space
        && a.red.to_bits() == b.red.to_bits()
        && a.green.to_bits() == b.green.to_bits()
        && a.blue.to_bits() == b.blue.to_bits()
        && a.alpha.to_bits() == b.alpha.to_bits()
}

impl PlainKey<'_> {
    fn hash(&self) -> u64 {
        // Repeated theme labels share a long fallback list. Its primary
        // name suffices to pick a bucket. matches() still checks the full
        // family stack and style. Stable layout IDs hash every field.
        let style = &self.style;
        FxBuildHasher.hash_one((
            self.text,
            style.font_handle,
            style.font_families.map(|stack| stack.0.primary),
            style.font_size_bits,
            style.line_height_bits,
            style.weight,
            style.style,
            style.stretch,
            style.features_hash,
            self.paragraph,
            self.face,
            self.size,
        ))
    }

    #[inline]
    fn matches(&self, key: &TextLayoutCacheKey) -> bool {
        let CachedText::Plain { paragraph, span } = &key.text else {
            return false;
        };
        key.box_size == self.size
            && paragraph == self.paragraph
            && span.text == self.text
            && span.style == self.style
            && span.face == self.face
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextSpanCacheKey {
    text: String,
    style: TextStyleCacheKey,
    face: FaceCacheKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextParagraphCacheKey {
    style: TextParagraphStyle,
    spans: Vec<TextSpanCacheKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CachedText {
    // Keep the common label in the entry itself. A rebuilt tree looks up
    // every label, even if none of its widgets survives the previous frame.
    Plain {
        paragraph: TextParagraphStyle,
        span: TextSpanCacheKey,
    },
    Document(Vec<TextParagraphCacheKey>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TextLayoutCacheKey {
    text: CachedText,
    box_size: Option<SizeCacheKey>,
}

impl TextLayoutCacheKey {
    // Only scan glyphs when the set of available fonts actually changes.
    // A plain label supplied entirely by its explicit face is independent
    // of other registrations. Family matches and fallback must be resolved
    // again, even if the primary font and text stay the same.
    fn check_explicit_face(&self, data: &TextLayoutData) -> Option<()> {
        let CachedText::Plain { span, .. } = &self.text else {
            return None;
        };
        span.style.font_handle?;
        (data
            .runs
            .iter()
            .all(|run| FaceCacheKey::new(&data.faces[run.face_index]) == span.face)
            && data.glyphs.iter().all(|g| g.glyph_id != 0))
        .then_some(())
    }

    fn allocation_bytes(&self) -> usize {
        let paragraphs = match &self.text {
            CachedText::Plain { span, .. } => return span.text.capacity(),
            CachedText::Document(paragraphs) => paragraphs,
        };
        allocation_bytes(paragraphs)
            + paragraphs
                .iter()
                .map(|paragraph| {
                    allocation_bytes(&paragraph.spans)
                        + paragraph
                            .spans
                            .iter()
                            .map(|span| span.text.capacity())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }

    pub(crate) fn stable_layout_id(
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
    ) -> TextLayoutId {
        let mut state = DefaultHasher::new();
        Self::hash_document_into(&mut state, document, span_face_keys, box_size);
        TextLayoutId::new(state.finish())
    }

    pub(crate) fn new(
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
    ) -> Self {
        let box_size = box_size.map(SizeCacheKey::from);
        if let [paragraph] = document.paragraphs.as_slice()
            && let [span] = paragraph.spans.as_slice()
            && let [face] = span_face_keys
        {
            return Self {
                box_size,
                text: CachedText::Plain {
                    paragraph: paragraph.style.clone(),
                    span: TextSpanCacheKey {
                        text: span.text.clone(),
                        style: TextStyleCacheKey::new(&span.style),
                        face: *face,
                    },
                },
            };
        }
        let mut span_index = 0;
        let paragraphs = document
            .paragraphs
            .iter()
            .map(|paragraph| TextParagraphCacheKey {
                style: paragraph.style.clone(),
                spans: paragraph
                    .spans
                    .iter()
                    .map(|span| {
                        let face = span_face_keys[span_index];
                        span_index += 1;
                        TextSpanCacheKey {
                            text: span.text.clone(),
                            style: TextStyleCacheKey::new(&span.style),
                            face,
                        }
                    })
                    .collect(),
            })
            .collect();
        debug_assert_eq!(span_index, span_face_keys.len());

        Self {
            text: CachedText::Document(paragraphs),
            box_size,
        }
    }

    fn bucket_hash(
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
    ) -> u64 {
        if let [paragraph] = document.paragraphs.as_slice()
            && let [span] = paragraph.spans.as_slice()
            && let [face] = span_face_keys
        {
            return PlainKey {
                text: &span.text,
                style: TextStyleCacheKey::new(&span.style),
                paragraph: &paragraph.style,
                face: *face,
                size: box_size.map(SizeCacheKey::from),
            }
            .hash();
        }
        let mut state = FxBuildHasher.build_hasher();
        Self::hash_document_into(&mut state, document, span_face_keys, box_size);
        state.finish()
    }

    fn hash_document_into<H: Hasher>(
        state: &mut H,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
    ) {
        document.paragraphs.len().hash(state);
        let mut span_index = 0;
        for paragraph in &document.paragraphs {
            paragraph.style.hash(state);
            paragraph.spans.len().hash(state);
            for span in &paragraph.spans {
                span.text.hash(state);
                TextStyleCacheKey::new(&span.style).hash(state);
                span_face_keys[span_index].hash(state);
                span_index += 1;
            }
        }
        debug_assert_eq!(span_index, span_face_keys.len());
        box_size.map(SizeCacheKey::from).hash(state);
    }

    fn matches_document(
        &self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
    ) -> bool {
        if self.box_size != box_size.map(SizeCacheKey::from) {
            return false;
        }
        let paragraphs = match &self.text {
            CachedText::Plain { .. } => {
                let [paragraph] = document.paragraphs.as_slice() else {
                    return false;
                };
                let [span] = paragraph.spans.as_slice() else {
                    return false;
                };
                let [face] = span_face_keys else {
                    return false;
                };
                return PlainKey {
                    text: &span.text,
                    style: TextStyleCacheKey::new(&span.style),
                    paragraph: &paragraph.style,
                    face: *face,
                    size: self.box_size,
                }
                .matches(self);
            }
            CachedText::Document(paragraphs) => paragraphs,
        };
        if paragraphs.len() != document.paragraphs.len() {
            return false;
        }

        let mut span_index = 0;
        for (cached_paragraph, paragraph) in paragraphs.iter().zip(&document.paragraphs) {
            if cached_paragraph.style != paragraph.style {
                return false;
            }
            if cached_paragraph.spans.len() != paragraph.spans.len() {
                return false;
            }

            for (cached_span, span) in cached_paragraph.spans.iter().zip(&paragraph.spans) {
                if cached_span.text != span.text
                    || cached_span.style != TextStyleCacheKey::new(&span.style)
                    || cached_span.face != span_face_keys[span_index]
                {
                    return false;
                }
                span_index += 1;
            }
        }

        span_index == span_face_keys.len()
    }
}

// Cache-owned references are bounded independently of layouts pinned by widgets
// or immutable scene frames. Large one-off documents bypass this cache.
const MAX_LAYOUT_ENTRIES: usize = 4_096;
const MAX_LAYOUT_BYTES: usize = 32 * 1024 * 1024;
// The keys of layouts that the cache gave up while a caller still held them.
// They are an eighth of the byte budget on top of it.
const MAX_HELD_KEY_BYTES: usize = MAX_LAYOUT_BYTES / 8;
// When those keys are over their limit, the keys of layouts that are gone are
// forgotten before any other. Finding them takes a look at every key, which
// the cache takes only once this share of its keys is new since the last
// look: one key in sixteen. So it looks at no more than sixteen keys for each
// key it adds, however many it has.
const HELD_KEY_SWEEP_SHARE: usize = 16;

/// The limits of a text system's layout cache.
///
/// Start from the default and change what should differ:
///
/// ```
/// use sui_text::{TextLayoutCacheLimits, TextSystem};
///
/// let system = TextSystem::new();
/// let mut limits = TextLayoutCacheLimits::default();
/// limits.max_bytes = 64 * 1024 * 1024;
/// system.set_layout_cache_limits(limits);
/// assert_eq!(system.layout_cache_limits(), limits);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextLayoutCacheLimits {
    /// Layouts the cache keeps alive on its own. 4,096 by default.
    pub max_entries: usize,
    /// Bytes of layouts the cache keeps alive on its own. 32 MiB by
    /// default. A layout that is larger than this on its own is not cached.
    pub max_bytes: usize,
    /// Bytes of keys of layouts that callers hold. 4 MiB by default, on top
    /// of `max_bytes`.
    ///
    /// A layout that the cache gives up for the two limits above while a
    /// widget or a frame still holds it stays findable: the cache keeps its
    /// key and no reference of its own, so the layout's memory is its
    /// holders' alone. Once these keys take more than this, the cache
    /// forgets keys: first those of layouts that their holders have
    /// dropped, then the least recently used ones. A layout whose key was
    /// forgotten is shaped again when it is asked for.
    ///
    /// The cache looks through all of its keys for dropped layouts only
    /// when at least one key in sixteen is new since it last did, so that
    /// taking a layout in never costs a pass over every key. In between,
    /// the least recently used keys go, whether their layouts are held or
    /// not.
    pub max_held_key_bytes: usize,
}

impl Default for TextLayoutCacheLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_LAYOUT_ENTRIES,
            max_bytes: MAX_LAYOUT_BYTES,
            max_held_key_bytes: MAX_HELD_KEY_BYTES,
        }
    }
}

// Text that changes from frame to frame, as a counter, a reflowing column or
// a field being typed into does, leaves a layout behind each time that
// nothing asks for again. Left to the limits above, those fill the cache.
// Once the cache holds more than `MAX_IDLE_LAYOUT_BYTES`, a new frame drops
// the layouts that none of the last `IDLE_LAYOUT_FRAMES` frames used, least
// recently used first. What those frames used stays whatever it adds up to:
// a frame never loses a layout it is working with, and text that moves back
// and forth, as a column does around a shape that drifts past it, finds the
// layouts of a moment ago.
const MAX_IDLE_LAYOUT_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const IDLE_LAYOUT_FRAMES: u64 = 16;

#[derive(Debug)]
pub(crate) struct TextLayoutCache {
    entries: lru::LruCache<u64, TextLayoutCacheBucket, FxBuildHasher>,
    // Layouts beyond the limits that a widget or a frame still holds when
    // the cache gives them up. They are indexed weakly, so that whoever
    // asks for one again finds it for as long as it is held, and the cache
    // keeps none of them alive. Their keys have a byte limit of their own.
    pinned: lru::LruCache<TextLayoutId, PinnedShape, FxBuildHasher>,
    pinned_bytes: usize,
    // Keys added since every key was last looked at for a dropped layout.
    pinned_unswept: usize,
    #[cfg(test)]
    pinned_sweeps: usize,
    entry_count: usize,
    retained_bytes: usize,
    limits: TextLayoutCacheLimits,
    max_idle_bytes: usize,
    frame: u64,
    // The windows that have begun a frame since the cache's frame began.
    frame_windows: Vec<WindowId>,
    hits: usize,
    misses: usize,
}

/// The layouts whose keys share a hash. Looking one up or storing one makes
/// the bucket the most recently used, so the order of the buckets is also
/// the order of the frames that used them last.
#[derive(Debug, Default)]
struct TextLayoutCacheBucket {
    last_used_frame: u64,
    entries: Vec<TextLayoutCacheEntry>,
}

#[derive(Debug, Clone)]
struct TextLayoutCacheEntry {
    font_revision: u64,
    key: TextLayoutCacheKey,
    data: Arc<TextLayoutData>,
    document: CachedDocument,
    // Valid only for the document version below and included in the
    // existing per-entry byte charge.
    label_handle: Option<TextLayoutHandle>,
    version: TextLayoutVersion,
    retained_bytes: usize,
}

// Published documents are borrowed. When a short plain label repeatedly
// outlives its drawing document (e.g. an offscreen measurement), keep the
// internally reconstructed copy within the geometry cache's byte budget.
#[derive(Debug, Clone)]
enum CachedDocument {
    Borrowed(Weak<TextDocument>),
    Reconstructed(Arc<TextDocument>),
}

// The layout ID covers shaping. Include the drawn version so labels
// with different colors can coexist in the same immutable frame.
pub(crate) fn label_handle(layout: &TextLayout) -> TextLayoutHandle {
    TextLayoutHandle::new(hash_value(&(layout.id(), layout.version())))
}

impl TextLayoutCacheEntry {
    fn check_fonts(&mut self, revision: u64) -> Option<()> {
        if self.font_revision != revision {
            self.key.check_explicit_face(&self.data)?;
            self.font_revision = revision;
        }
        Some(())
    }

    #[inline]
    fn layout(
        &mut self,
        text: &str,
        style: &TextStyle,
        paragraph: &TextParagraphStyle,
        available: usize,
    ) -> (TextLayout, usize) {
        let data = Arc::clone(&self.data);
        let doc = match &self.document {
            CachedDocument::Borrowed(document) => document.upgrade(),
            CachedDocument::Reconstructed(document) => Some(Arc::clone(document)),
        };
        // The shape key excludes color. Resolve draw versions from the
        // requested colors even when only a signed zero differs.
        if let Some(doc) = doc
            && same_color(doc.paragraphs[0].spans[0].style.color, style.color)
        {
            (
                TextLayout {
                    version: self.version,
                    document: doc,
                    data,
                },
                0,
            )
        } else {
            let mut doc = TextDocument::from_plain_text(text, style.clone());
            doc.paragraphs[0].style = paragraph.clone();
            let layout = TextLayout::from_data(data, doc);
            let mut added = 0;
            self.document = match &self.document {
                // Only the color changed. The key fixes text, paragraph
                // and shape style, so the replacement has the same charge.
                CachedDocument::Reconstructed(_) => {
                    CachedDocument::Reconstructed(Arc::clone(&layout.document))
                }
                CachedDocument::Borrowed(old)
                    if old.strong_count() == 0
                        && text.len() <= 256
                        && style.features.is_empty() =>
                {
                    let paragraphs = &layout.document.paragraphs;
                    let spans = &paragraphs[0].spans;
                    let bytes = allocation_bytes(paragraphs)
                        + allocation_bytes(spans)
                        + spans[0].text.capacity()
                        + 128;
                    if bytes <= available {
                        added = bytes;
                        self.retained_bytes += bytes;
                        CachedDocument::Reconstructed(Arc::clone(&layout.document))
                    } else {
                        CachedDocument::Borrowed(Arc::downgrade(&layout.document))
                    }
                }
                _ => CachedDocument::Borrowed(Arc::downgrade(&layout.document)),
            };
            self.version = layout.version();
            self.label_handle = None;
            (layout, added)
        }
    }
}

#[derive(Debug)]
struct PinnedShape {
    font_revision: u64,
    key: TextLayoutCacheKey,
    data: Weak<TextLayoutData>,
    bytes: usize,
}

impl Default for TextLayoutCache {
    fn default() -> Self {
        Self::with_limits(TextLayoutCacheLimits::default())
    }
}

fn allocation_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity().saturating_mul(size_of::<T>())
}

fn layout_entry_bytes(key: &TextLayoutCacheKey, layout: &TextLayout) -> usize {
    // Shared font bytes belong to the font registry; count layout-owned arrays
    // and strings, conservatively charging shared layout data to each entry.
    let data = &layout.data;
    size_of::<TextLayoutCacheEntry>()
        + size_of::<TextLayoutData>()
        + size_of::<TextDocument>()
        + key.allocation_bytes()
        + data.text.capacity()
        + allocation_bytes(&data.faces)
        + allocation_bytes(&data.paragraphs)
        + allocation_bytes(&data.lines)
        + data
            .lines
            .iter()
            .map(|line| allocation_bytes(&line.clusters))
            .sum::<usize>()
        + allocation_bytes(&data.runs)
        + allocation_bytes(&data.clusters)
        + allocation_bytes(&data.glyphs)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextLayoutCacheSnapshot {
    pub entries: usize,
    pub hits: usize,
    pub misses: usize,
}

impl TextLayoutCacheSnapshot {
    pub const fn requests(self) -> usize {
        self.hits + self.misses
    }

    pub fn hit_rate(self) -> f64 {
        let requests = self.requests();
        if requests == 0 {
            0.0
        } else {
            self.hits as f64 / requests as f64
        }
    }
}

impl TextLayoutCache {
    pub(crate) fn with_limits(limits: TextLayoutCacheLimits) -> Self {
        Self {
            entries: lru::LruCache::unbounded_with_hasher(FxBuildHasher),
            pinned: lru::LruCache::unbounded_with_hasher(FxBuildHasher),
            pinned_bytes: 0,
            pinned_unswept: 0,
            #[cfg(test)]
            pinned_sweeps: 0,
            entry_count: 0,
            retained_bytes: 0,
            limits,
            max_idle_bytes: MAX_IDLE_LAYOUT_BYTES,
            frame: 0,
            frame_windows: Vec::new(),
            hits: 0,
            misses: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_idle_limit(mut self, max_idle_bytes: usize) -> Self {
        self.max_idle_bytes = max_idle_bytes;
        self
    }

    pub(crate) fn limits(&self) -> TextLayoutCacheLimits {
        self.limits
    }

    /// The keys of held layouts that the cache remembers beyond its limits:
    /// how many, and their bytes.
    #[cfg(test)]
    pub(crate) fn held_keys(&self) -> (usize, usize) {
        (self.pinned.len(), self.pinned_bytes)
    }

    /// The bytes of the layouts the cache keeps alive on its own.
    #[cfg(test)]
    pub(crate) fn owned_bytes(&self) -> usize {
        self.retained_bytes
    }

    /// How often the cache has looked at every key of a held layout.
    #[cfg(test)]
    pub(crate) fn held_key_sweeps(&self) -> usize {
        self.pinned_sweeps
    }

    /// Lower limits evict at the next insert.
    pub(crate) fn set_limits(&mut self, limits: TextLayoutCacheLimits) {
        self.limits = limits;
    }

    /// A window begins a frame. The cache's own frame ends when a window
    /// begins its second frame within it, so that windows drawing in turn
    /// count as one frame and none of them ages what another is using.
    pub(crate) fn begin_frame(&mut self, window_id: WindowId) {
        self.forget_dropped_pinned();
        if self.frame_windows.contains(&window_id) {
            self.frame_windows.clear();
            self.frame += 1;
            while self.retained_bytes > self.max_idle_bytes
                && self.entries.peek_lru().is_some_and(|(_, bucket)| {
                    self.frame - bucket.last_used_frame >= IDLE_LAYOUT_FRAMES
                })
            {
                // A retained paint fragment can display a label for many
                // frames without another shape request. Its live geometry
                // is already paid for by the widget or frame. Renew only
                // at the idle boundary, never during hard-limit eviction.
                let live = self.entries.peek_lru().and_then(|(&hash, bucket)| {
                    bucket
                        .entries
                        .iter()
                        .any(|entry| Arc::strong_count(&entry.data) > 1)
                        .then_some(hash)
                });
                if let Some(hash) = live {
                    self.entries
                        .get_mut(&hash)
                        .expect("LRU entry")
                        .last_used_frame = self.frame;
                } else {
                    self.evict_lru();
                }
            }
        }
        self.frame_windows.push(window_id);
    }

    fn forget_pinned_lru(&mut self) {
        if let Some((_, entry)) = self.pinned.pop_lru() {
            self.pinned_bytes -= entry.bytes;
        }
    }

    /// Forgets the keys of layouts that their last holder has dropped,
    /// from the least recently used one up to the first that is still held.
    fn forget_dropped_pinned(&mut self) {
        while self
            .pinned
            .peek_lru()
            .is_some_and(|(_, entry)| entry.data.strong_count() == 0)
        {
            self.forget_pinned_lru();
        }
    }

    /// Forgets every key whose layout its last holder has dropped, wherever
    /// it stands among the keys.
    fn sweep_dropped_pinned(&mut self) {
        let mut dropped_bytes = 0;
        self.pinned.retain(|_, entry| {
            let held = entry.data.strong_count() > 0;
            if !held {
                dropped_bytes += entry.bytes;
            }
            held
        });
        self.pinned_bytes -= dropped_bytes;
        self.pinned_unswept = 0;
        #[cfg(test)]
        {
            self.pinned_sweeps += 1;
        }
    }

    fn evict_lru(&mut self) -> bool {
        let Some((_, bucket)) = self.entries.pop_lru() else {
            return false;
        };
        self.entry_count -= bucket.entries.len();
        for entry in bucket.entries {
            self.retained_bytes -= entry.retained_bytes;
            // A layout that nobody else holds goes with its entry.
            if Arc::strong_count(&entry.data) == 1 {
                continue;
            }
            // A weak reference keeps the Arc allocation, but none of its arrays.
            let bytes = size_of::<PinnedShape>()
                + size_of::<TextLayoutData>()
                + entry.key.allocation_bytes();
            let limit = self.limits.max_held_key_bytes;
            if bytes > limit {
                continue;
            }
            let pinned = PinnedShape {
                font_revision: entry.font_revision,
                key: entry.key,
                data: Arc::downgrade(&entry.data),
                bytes,
            };
            // The fast bucket hash omits fallback families. Each held layout
            // needs its own LRU position even if it shared a bucket.
            if let Some(old) = self.pinned.put(entry.data.metadata.id, pinned) {
                self.pinned_bytes -= old.bytes;
            }
            self.pinned_bytes += bytes;
            self.pinned_unswept += 1;
        }
        true
    }

    /// What is left of the byte budget. Limits that were lowered are below
    /// what the cache holds until the next insert.
    fn available_bytes(&self) -> usize {
        self.limits.max_bytes.saturating_sub(self.retained_bytes)
    }

    /// Evicts least recently used layouts, and forgets the keys of held
    /// ones, until the cache is within its limits.
    fn evict_to_limits(&mut self) {
        self.forget_dropped_pinned();
        while self.entry_count > self.limits.max_entries
            || self.retained_bytes > self.limits.max_bytes
        {
            if !self.evict_lru() {
                break;
            }
        }
        // Neither their number nor their age forgets the keys of held
        // layouts, only their bytes. The keys of layouts that are gone go
        // first, when enough keys are new for a look at all of them, and
        // then the least recently used ones.
        while self.pinned_bytes > self.limits.max_held_key_bytes {
            let sweep = self.pinned_unswept > 0
                && self.pinned_unswept.saturating_mul(HELD_KEY_SWEEP_SHARE) >= self.pinned.len();
            if sweep {
                self.sweep_dropped_pinned();
            } else {
                self.forget_pinned_lru();
            }
        }
    }

    pub(crate) fn snapshot(&self) -> TextLayoutCacheSnapshot {
        TextLayoutCacheSnapshot {
            entries: self.entry_count,
            hits: self.hits,
            misses: self.misses,
        }
    }

    #[inline]
    fn plain_entry(
        &mut self,
        text: &str,
        style: &TextStyle,
        paragraph: &TextParagraphStyle,
        face: FaceCacheKey,
        box_size: Option<Size>,
        revision: u64,
    ) -> Option<&mut TextLayoutCacheEntry> {
        let key = PlainKey {
            text,
            style: TextStyleCacheKey::new(style),
            paragraph,
            face,
            size: box_size.map(SizeCacheKey::from),
        };
        let bucket = self.entries.get_mut(&key.hash())?;
        bucket.last_used_frame = self.frame;
        let entry = bucket
            .entries
            .iter_mut()
            .find(|entry| key.matches(&entry.key))?;
        entry.check_fonts(revision)?;
        self.hits += 1;
        Some(entry)
    }

    pub(crate) fn get_plain_measurement(
        &mut self,
        text: &str,
        style: &TextStyle,
        face: FaceCacheKey,
        revision: u64,
    ) -> Option<TextMeasurement> {
        let entry = self.plain_entry(
            text,
            style,
            &TextParagraphStyle::default(),
            face,
            None,
            revision,
        )?;
        Some(entry.data.measurement)
    }

    /// Fast path for a repeated plain label. The caller falls back to
    /// normal document layout on a miss, including the overflow index.
    pub(crate) fn get_plain(
        &mut self,
        text: &str,
        style: &TextStyle,
        paragraph: &TextParagraphStyle,
        face: FaceCacheKey,
        box_size: Option<Size>,
        revision: u64,
    ) -> Option<TextLayout> {
        let available = self.available_bytes();
        let entry = self.plain_entry(text, style, paragraph, face, box_size, revision)?;
        let (layout, added) = entry.layout(text, style, paragraph, available);
        self.retained_bytes += added;
        Some(layout)
    }

    pub(crate) fn get_label(
        &mut self,
        text: &str,
        style: &TextStyle,
        face: FaceCacheKey,
        revision: u64,
    ) -> Option<PersistentTextLayout> {
        let paragraph = TextParagraphStyle::default();
        let available = self.available_bytes();
        let entry = self.plain_entry(text, style, &paragraph, face, None, revision)?;
        let (layout, added) = entry.layout(text, style, &paragraph, available);
        let handle = *entry
            .label_handle
            .get_or_insert_with(|| label_handle(&layout));
        self.retained_bytes += added;
        Some(PersistentTextLayout::new(handle, layout))
    }

    pub(crate) fn get(
        &mut self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
        revision: u64,
    ) -> Option<Arc<TextLayoutData>> {
        let hash = TextLayoutCacheKey::bucket_hash(document, span_face_keys, box_size);
        let frame = self.frame;
        let cached = self
            .entries
            .get_mut(&hash)
            .and_then(|bucket| {
                bucket.last_used_frame = frame;
                let entry = bucket.entries.iter_mut().find(|entry| {
                    entry
                        .key
                        .matches_document(document, span_face_keys, box_size)
                })?;
                entry.check_fonts(revision)?;
                Some(Arc::clone(&entry.data))
            })
            .or_else(|| {
                if self.pinned.is_empty() {
                    return None;
                }
                // Hash the full stack only on the slow path. As in the owned
                // cache, a hash match still requires the complete key.
                let id = TextLayoutCacheKey::stable_layout_id(document, span_face_keys, box_size);
                let pinned = self.pinned.get_mut(&id)?;
                if !pinned
                    .key
                    .matches_document(document, span_face_keys, box_size)
                {
                    return None;
                }
                let Some(data) = pinned.data.upgrade() else {
                    // The last holder dropped this layout. Reclaim its key.
                    if let Some(dropped) = self.pinned.pop(&id) {
                        self.pinned_bytes -= dropped.bytes;
                    }
                    return None;
                };
                if pinned.font_revision != revision {
                    pinned.key.check_explicit_face(&data)?;
                    pinned.font_revision = revision;
                }
                Some(data)
            });
        if cached.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        cached
    }

    pub(crate) fn insert(
        &mut self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        box_size: Option<Size>,
        layout: &TextLayout,
        revision: u64,
    ) {
        let hash = TextLayoutCacheKey::bucket_hash(document, span_face_keys, box_size);
        let key = TextLayoutCacheKey::new(document, span_face_keys, box_size);
        let retained_bytes = layout_entry_bytes(&key, layout);
        if retained_bytes > self.limits.max_bytes || self.limits.max_entries == 0 {
            // Not cached, but limits that were lowered still take effect.
            self.evict_to_limits();
            return;
        }
        if let Some(old) = self.pinned.pop(&layout.id()) {
            self.pinned_bytes -= old.bytes;
        }
        let bucket = self
            .entries
            .get_or_insert_mut(hash, || TextLayoutCacheBucket {
                // A second entry requires a hash collision.
                entries: Vec::with_capacity(1),
                ..Default::default()
            });
        bucket.last_used_frame = self.frame;
        if let Some(existing) = bucket.entries.iter_mut().find(|entry| entry.key == key) {
            self.retained_bytes -= existing.retained_bytes;
            existing.font_revision = revision;
            existing.data = Arc::clone(&layout.data);
            existing.document = CachedDocument::Borrowed(Arc::downgrade(&layout.document));
            existing.version = layout.version();
            existing.label_handle = None;
            existing.retained_bytes = retained_bytes;
        } else {
            bucket.entries.push(TextLayoutCacheEntry {
                font_revision: revision,
                key,
                data: Arc::clone(&layout.data),
                document: CachedDocument::Borrowed(Arc::downgrade(&layout.document)),
                label_handle: None,
                version: layout.version(),
                retained_bytes,
            });
            self.entry_count += 1;
        }
        self.retained_bytes += retained_bytes;
        self.evict_to_limits();
    }
}

// Size-only results are a few bytes each; their keys carry the measured text.
const MAX_SIZE_ENTRIES: usize = 16_384;
const MAX_SIZE_BYTES: usize = 4 * 1024 * 1024;

/// Measured sizes by document and wrapping width. Box height never affects a
/// size-only measurement, so it is not part of the key.
#[derive(Debug)]
pub(crate) struct TextSizeCache {
    entries: lru::LruCache<u64, Vec<TextSizeCacheEntry>, FxBuildHasher>,
    entry_count: usize,
    retained_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

#[derive(Debug)]
struct TextSizeCacheEntry {
    key: TextLayoutCacheKey,
    size: Size,
    retained_bytes: usize,
}

/// A key prepared before the document is consumed by measurement.
pub(crate) struct TextSizeCacheSlot {
    hash: u64,
    key: TextLayoutCacheKey,
}

impl Default for TextSizeCache {
    fn default() -> Self {
        Self::with_limits(MAX_SIZE_ENTRIES, MAX_SIZE_BYTES)
    }
}

fn width_box(width: Option<f32>) -> Option<Size> {
    width.map(|width| Size::new(width, 0.0))
}

impl TextSizeCache {
    pub(crate) fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: lru::LruCache::unbounded_with_hasher(FxBuildHasher),
            entry_count: 0,
            retained_bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entry_count
    }

    pub(crate) fn get(
        &mut self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        width: Option<f32>,
    ) -> Option<Size> {
        let box_size = width_box(width);
        let hash = TextLayoutCacheKey::bucket_hash(document, span_face_keys, box_size);
        self.entries.get(&hash).and_then(|bucket| {
            bucket
                .iter()
                .find(|entry| {
                    entry
                        .key
                        .matches_document(document, span_face_keys, box_size)
                })
                .map(|entry| entry.size)
        })
    }

    /// Look up a plain paragraph before allocating the document and its span.
    /// Use the same normalized width key as the document path.
    pub(crate) fn get_plain(
        &mut self,
        text: &str,
        style: &TextStyle,
        face: FaceCacheKey,
        width: Option<f32>,
    ) -> Option<Size> {
        let key = PlainKey {
            text,
            style: TextStyleCacheKey::new(style),
            paragraph: &TextParagraphStyle::default(),
            face,
            size: width_box(width).map(SizeCacheKey::from),
        };
        self.entries
            .get(&key.hash())?
            .iter()
            .find(|entry| key.matches(&entry.key))
            .map(|entry| entry.size)
    }

    pub(crate) fn slot(
        &self,
        document: &TextDocument,
        span_face_keys: &[FaceCacheKey],
        width: Option<f32>,
    ) -> TextSizeCacheSlot {
        let box_size = width_box(width);
        TextSizeCacheSlot {
            hash: TextLayoutCacheKey::bucket_hash(document, span_face_keys, box_size),
            key: TextLayoutCacheKey::new(document, span_face_keys, box_size),
        }
    }

    pub(crate) fn insert(&mut self, slot: TextSizeCacheSlot, size: Size) {
        let TextSizeCacheSlot { hash, key } = slot;
        let retained_bytes =
            size_of::<TextSizeCacheEntry>() + size_of::<[usize; 4]>() + key.allocation_bytes();
        if retained_bytes > self.max_bytes || self.max_entries == 0 {
            return;
        }
        let bucket = self
            .entries
            .get_or_insert_mut(hash, || Vec::with_capacity(1));
        if let Some(existing) = bucket.iter_mut().find(|entry| entry.key == key) {
            existing.size = size;
            return;
        }
        bucket.push(TextSizeCacheEntry {
            key,
            size,
            retained_bytes,
        });
        self.entry_count += 1;
        self.retained_bytes += retained_bytes;
        while self.entry_count > self.max_entries || self.retained_bytes > self.max_bytes {
            let Some((_, bucket)) = self.entries.pop_lru() else {
                break;
            };
            self.entry_count -= bucket.len();
            self.retained_bytes -= bucket
                .iter()
                .map(|entry| entry.retained_bytes)
                .sum::<usize>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RegisteredFont;

    #[test]
    fn only_reconstructed_plain_documents_use_the_remaining_cache_budget() {
        let face = FaceCacheKey::from_registered_font(&RegisteredFont::from_bytes(
            crate::BUNDLED_NOTO_SANS_REGULAR_FONT.to_vec(),
        ));
        let system = crate::TextSystem::new();
        let fonts = crate::FontRegistry::new();
        let style = TextStyle::new(sui_core::Color::WHITE);
        for (text, short) in [("row".to_string(), true), ("x".repeat(257), false)] {
            let layout = system
                .layout_plain_text(&text, &style, Default::default(), None, &fonts)
                .unwrap();
            let mut cache = TextLayoutCache::default();
            cache.insert(layout.document(), &[face], None, &layout, 0);
            let initial = Arc::downgrade(&layout.document);
            let base = cache.retained_bytes;
            drop(layout);
            assert!(initial.upgrade().is_none());

            cache.limits.max_bytes = base;
            let label = cache.get_label(&text, &style, face, 0).unwrap();
            let handle = label.handle();
            let unowned = Arc::downgrade(&label.layout().document);
            drop(label);
            assert!(unowned.upgrade().is_none());
            assert_eq!(cache.retained_bytes, base);

            cache.limits.max_bytes += 2048;
            let read = |cache: &mut TextLayoutCache| {
                cache
                    .get_plain(&text, &style, &Default::default(), face, None, 0)
                    .unwrap()
            };
            let doc = Arc::downgrade(&read(&mut cache).document);
            assert_eq!(doc.upgrade().is_some(), short);
            let charged = cache.retained_bytes;
            assert_eq!(charged > base, short);
            assert!(charged <= cache.limits.max_bytes);
            let old = cache.get_label(&text, &style, face, 0).unwrap();
            assert_eq!(handle, old.handle());
            if short {
                assert!(Arc::ptr_eq(&doc.upgrade().unwrap(), &old.layout().document));
            }
            let black = TextStyle::new(sui_core::Color::BLACK);
            let updated = cache.get_label(&text, &black, face, 0).unwrap();
            assert_ne!(old.handle(), updated.handle());
            assert_eq!(old.style().color, style.color);
            assert_eq!(updated.style().color, black.color);
            assert_eq!(cache.retained_bytes, charged);
            let last = Arc::downgrade(&updated.layout().document);
            drop(updated);
            cache.evict_lru();
            assert!(last.upgrade().is_none());
            assert_eq!(cache.retained_bytes, 0);
        }
    }

    #[test]
    fn identical_primary_families_in_one_bucket_still_resolve_distinct_fallbacks() {
        let face = FaceCacheKey::from_registered_font(&RegisteredFont::from_bytes(
            crate::BUNDLED_NOTO_SANS_REGULAR_FONT.to_vec(),
        ));
        let style = |fallbacks| TextStyle {
            font_families: Some(FontFamilyStack::new("sans-serif", fallbacks)),
            ..TextStyle::default()
        };
        let a = style(&["monospace"]);
        let b = style(&["serif"]);
        let first = TextDocument::from_plain_text("test", a.clone());
        let second = TextDocument::from_plain_text("test", b.clone());
        let mut cache = TextSizeCache::default();
        let first_slot = cache.slot(&first, &[face], None);
        let second_slot = cache.slot(&second, &[face], None);
        assert_eq!(first_slot.hash, second_slot.hash);
        assert_ne!(
            TextLayoutCacheKey::stable_layout_id(&first, &[face], None),
            TextLayoutCacheKey::stable_layout_id(&second, &[face], None)
        );
        let small = Size::new(1.0, 2.0);
        let large = Size::new(3.0, 4.0);
        cache.insert(first_slot, small);
        assert_eq!(cache.get_plain("test", &b, face, None), None);
        cache.insert(second_slot, large);
        assert_eq!(cache.get_plain("test", &a, face, None), Some(small));
        assert_eq!(cache.get_plain("test", &b, face, None), Some(large));
        assert_eq!(cache.get(&first, &[face], None), Some(small));
    }
}
