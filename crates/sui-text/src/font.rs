use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use cosmic_text::{
    Attrs, Fallback, Family, FeatureTag, FontSystem, Metrics, PlatformFallback, Stretch, Style,
    Weight, fontdb,
};
use sui_core::{Error, FontHandle, Result};

use crate::model::{FontFamilyStack, TextSpanId, TextStyle};
use crate::prepared::{GlyphMetricsKey, IntrinsicGlyphMetrics, PreparationCaches};
use crate::style::{FontFeatures, FontStretch, FontStyle, FontWeight};

/// Map sui-text's `FontWeight` to cosmic-text's `Weight` (drives bold-face selection and, for
/// variable fonts, the `wght` shaping instance).
pub(crate) fn to_cosmic_weight(weight: FontWeight) -> Weight {
    Weight(weight.value())
}

pub(crate) fn to_cosmic_style(style: FontStyle) -> Style {
    match style {
        FontStyle::Normal => Style::Normal,
        FontStyle::Italic => Style::Italic,
        FontStyle::Oblique => Style::Oblique,
    }
}

pub(crate) fn to_cosmic_stretch(stretch: FontStretch) -> Stretch {
    match stretch {
        FontStretch::UltraCondensed => Stretch::UltraCondensed,
        FontStretch::ExtraCondensed => Stretch::ExtraCondensed,
        FontStretch::Condensed => Stretch::Condensed,
        FontStretch::SemiCondensed => Stretch::SemiCondensed,
        FontStretch::Normal => Stretch::Normal,
        FontStretch::SemiExpanded => Stretch::SemiExpanded,
        FontStretch::Expanded => Stretch::Expanded,
        FontStretch::ExtraExpanded => Stretch::ExtraExpanded,
        FontStretch::UltraExpanded => Stretch::UltraExpanded,
    }
}

pub(crate) fn to_cosmic_features(features: &FontFeatures) -> cosmic_text::FontFeatures {
    let mut out = cosmic_text::FontFeatures::new();
    for feature in features.iter() {
        out.set(FeatureTag::new(&feature.tag), feature.value);
    }
    out
}

#[cfg(test)]
mod attrs_mapping_tests {
    use super::*;
    use crate::style::FontFeature;

    #[test]
    fn weight_maps_to_cosmic_weight() {
        assert_eq!(to_cosmic_weight(FontWeight::NORMAL), Weight(400));
        assert_eq!(to_cosmic_weight(FontWeight::BOLD), Weight(700));
        assert_eq!(to_cosmic_weight(FontWeight::new(550)), Weight(550));
    }

    #[test]
    fn style_maps_to_cosmic_style() {
        assert_eq!(to_cosmic_style(FontStyle::Normal), Style::Normal);
        assert_eq!(to_cosmic_style(FontStyle::Italic), Style::Italic);
        assert_eq!(to_cosmic_style(FontStyle::Oblique), Style::Oblique);
    }

    #[test]
    fn stretch_maps_to_cosmic_stretch() {
        assert_eq!(to_cosmic_stretch(FontStretch::Normal), Stretch::Normal);
        assert_eq!(
            to_cosmic_stretch(FontStretch::Condensed),
            Stretch::Condensed
        );
        assert_eq!(
            to_cosmic_stretch(FontStretch::UltraExpanded),
            Stretch::UltraExpanded
        );
    }

    #[test]
    fn features_map_to_cosmic_features_preserving_tag_value_and_order() {
        let mut features = FontFeatures::new();
        features
            .disable(FontFeature::STANDARD_LIGATURES)
            .enable(FontFeature::SMALL_CAPS);

        let mut expected = cosmic_text::FontFeatures::new();
        expected.set(FeatureTag::new(b"liga"), 0);
        expected.set(FeatureTag::new(b"smcp"), 1);

        assert_eq!(to_cosmic_features(&features), expected);
        assert_eq!(
            to_cosmic_features(&FontFeatures::new()),
            cosmic_text::FontFeatures::new()
        );
    }
}

/// The bytes of a font, shared by the registered font, the faces resolved
/// from it, and the font database.
///
/// It holds the buffer the bytes arrived in. Copying a `Vec` into a slice
/// of its own would have a font in memory twice while it is registered, and
/// a WebAssembly module never gives back the memory that takes.
///
/// Shaping and drawing read the bytes for every glyph, so the two kinds of
/// buffer are told apart here rather than behind a trait object.
#[derive(Clone)]
enum FontData {
    Buffer(Arc<Vec<u8>>),
    Slice(Arc<[u8]>),
}

impl FontData {
    #[inline]
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Buffer(data) => data,
            Self::Slice(data) => data,
        }
    }

    /// The bytes as a source for the font database, which shares them.
    fn source(&self) -> fontdb::Source {
        match self {
            Self::Buffer(data) => fontdb::Source::Binary(Arc::clone(data) as _),
            Self::Slice(data) => fontdb::Source::Binary(Arc::new(Arc::clone(data))),
        }
    }
}

impl From<Vec<u8>> for FontData {
    fn from(data: Vec<u8>) -> Self {
        Self::Buffer(Arc::new(data))
    }
}

impl From<Arc<[u8]>> for FontData {
    fn from(data: Arc<[u8]>) -> Self {
        Self::Slice(data)
    }
}

impl PartialEq for FontData {
    fn eq(&self, other: &Self) -> bool {
        let (left, right) = (self.bytes(), other.bytes());
        std::ptr::eq(left, right) || left == right
    }
}

impl Eq for FontData {}

impl std::fmt::Debug for FontData {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FontData")
            .field("len", &self.bytes().len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredFont {
    data: FontData,
    face_index: u32,
}

impl RegisteredFont {
    /// Font data: a TrueType or OpenType font or collection, or one
    /// compressed as WOFF or WOFF2, which is decoded. Data is not checked
    /// here; data that is not a font, or that fails to decode, fails when the
    /// font is used. [`try_from_bytes`](Self::try_from_bytes) checks it.
    pub fn from_bytes(data: impl Into<Vec<u8>>) -> Self {
        let data = data.into();
        let data = match decode_web_font(&data) {
            Some(Ok(decoded)) => decoded,
            _ => data,
        };
        Self {
            data: FontData::from(data),
            face_index: 0,
        }
    }

    /// Like [`from_bytes`](Self::from_bytes), but fails when the data is not
    /// a font or a WOFF or WOFF2 file does not decode.
    pub fn try_from_bytes(data: impl Into<Vec<u8>>) -> Result<Self> {
        let data = data.into();
        let data = match decode_web_font(&data) {
            Some(decoded) => decoded?,
            None => data,
        };
        if ttf_parser::fonts_in_collection(&data).is_none()
            && ttf_parser::Face::parse(&data, 0).is_err()
        {
            return Err(Error::new(
                "font data is not a TrueType, OpenType, WOFF, or WOFF2 font",
            ));
        }
        Ok(Self {
            data: FontData::from(data),
            face_index: 0,
        })
    }

    /// The font's family name, preferring its typographic family, when the
    /// font names one.
    pub fn family_name(&self) -> Option<String> {
        face_family_name(self.bytes(), self.face_index)
    }

    pub const fn with_face_index(mut self, face_index: u32) -> Self {
        self.face_index = face_index;
        self
    }

    pub fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    /// A copy of the font's bytes.
    #[deprecated(
        since = "0.8.0",
        note = "copies the font; borrow it with `bytes`, or clone the `RegisteredFont`, which shares it"
    )]
    pub fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::from(self.bytes())
    }

    pub fn data_ptr(&self) -> usize {
        self.bytes().as_ptr() as usize
    }

    pub fn data_len(&self) -> usize {
        self.bytes().len()
    }

    pub const fn face_index(&self) -> u32 {
        self.face_index
    }

    /// A face of this font, sharing its bytes.
    fn face(&self, face_index: u32) -> ResolvedTextFace {
        ResolvedTextFace {
            data: self.data.clone(),
            face_index,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FontRegistry {
    fonts: HashMap<FontHandle, RegisteredFont>,
    // Clones share a revision until a font changes. Independent registries
    // can have the same handles and size but different fallback faces.
    revision: u64,
}

impl PartialEq for FontRegistry {
    fn eq(&self, other: &Self) -> bool {
        self.fonts == other.fonts
    }
}

impl Eq for FontRegistry {}

impl FontRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, handle: FontHandle, font: RegisteredFont) -> Option<RegisteredFont> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);
        if self.fonts.get(&handle).is_none_or(|old| {
            FaceCacheKey::from_registered_font(old) != FaceCacheKey::from_registered_font(&font)
        }) {
            self.revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
        }
        self.fonts.insert(handle, font)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub fn get(&self, handle: FontHandle) -> Option<&RegisteredFont> {
        self.fonts.get(&handle)
    }

    pub fn contains(&self, handle: FontHandle) -> bool {
        self.fonts.contains_key(&handle)
    }

    pub fn len(&self) -> usize {
        self.fonts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    pub(crate) fn cache_key(&self) -> Vec<(FontHandle, FaceCacheKey)> {
        // The context retains every registered font's Arc-backed bytes, so their
        // allocation identities cannot be reused while this key is cached.
        let mut key = self
            .fonts
            .iter()
            .map(|(handle, font)| (*handle, FaceCacheKey::from_registered_font(font)))
            .collect::<Vec<_>>();
        key.sort_unstable_by_key(|(handle, _)| *handle);
        key
    }

    /// Whether `key`, from [`Self::cache_key`], still describes these fonts.
    pub(crate) fn matches_cache_key(&self, key: &[(FontHandle, FaceCacheKey)]) -> bool {
        key.len() == self.fonts.len()
            && self.fonts.iter().all(|(handle, font)| {
                key.binary_search_by_key(handle, |(handle, _)| *handle)
                    .is_ok_and(|index| key[index].1 == FaceCacheKey::from_registered_font(font))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTextFace {
    data: FontData,
    face_index: u32,
}

impl ResolvedTextFace {
    pub fn from_bytes(data: Arc<[u8]>, face_index: u32) -> Self {
        Self {
            data: FontData::from(data),
            face_index,
        }
    }

    /// A face of a font the font database holds, with a copy of its bytes.
    fn from_database(font_data: &[u8], face_index: u32) -> Self {
        Self {
            data: FontData::from(font_data.to_vec()),
            face_index,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    pub fn data_ptr(&self) -> usize {
        self.bytes().as_ptr() as usize
    }

    pub fn data_len(&self) -> usize {
        self.bytes().len()
    }

    /// A copy of the face's bytes.
    #[deprecated(
        since = "0.8.0",
        note = "copies the font; borrow it with `bytes`, or clone the `ResolvedTextFace`, which shares it"
    )]
    pub fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::from(self.bytes())
    }

    pub const fn face_index(&self) -> u32 {
        self.face_index
    }

    /// The font's family name, preferring its typographic family, when the
    /// font names one.
    pub fn family_name(&self) -> Option<String> {
        face_family_name(self.bytes(), self.face_index)
    }
}

/// The family name of a face, preferring its typographic family.
fn face_family_name(data: &[u8], face_index: u32) -> Option<String> {
    let face = ttf_parser::Face::parse(data, face_index).ok()?;
    let names = face.names();
    let named = |id| {
        names
            .into_iter()
            .filter(|name| name.name_id == id && name.is_unicode())
            .find_map(|name| name.to_string())
    };
    named(ttf_parser::name_id::TYPOGRAPHIC_FAMILY).or_else(|| named(ttf_parser::name_id::FAMILY))
}

/// Decode WOFF or WOFF2 data to an OpenType font; `None` when the data is
/// neither.
fn decode_web_font(data: &[u8]) -> Option<Result<Vec<u8>>> {
    let decoded = match data.get(..4)? {
        b"wOFF" => wuff::decompress_woff1(data),
        b"wOF2" => wuff::decompress_woff2(data),
        _ => return None,
    };
    Some(decoded.map_err(|_| Error::new("failed to decode WOFF or WOFF2 font data")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FaceCacheKey {
    data_ptr: usize,
    data_len: usize,
    face_index: u32,
}

impl FaceCacheKey {
    pub(crate) fn new(face: &ResolvedTextFace) -> Self {
        Self {
            data_ptr: face.data_ptr(),
            data_len: face.data_len(),
            face_index: face.face_index(),
        }
    }

    pub(crate) fn from_registered_font(font: &RegisteredFont) -> Self {
        Self {
            data_ptr: font.data_ptr(),
            data_len: font.data_len(),
            face_index: font.face_index(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedSpanInput {
    pub id: TextSpanId,
    pub text: String,
    pub style: TextStyle,
    pub family_name: Option<String>,
}

#[derive(Debug, Clone)]
struct ExplicitFontSpec {
    family_name: String,
    // Cosmic skips the requested family if none of its faces match the
    // requested weight. A handle selects one particular face.
    weights: std::ops::RangeInclusive<u16>,
}

impl ExplicitFontSpec {
    fn register(
        db: &mut fontdb::Database,
        mut face: fontdb::FaceInfo,
        font: &RegisteredFont,
        handle: FontHandle,
    ) -> (fontdb::ID, Self) {
        // Give the selected collection member a private name. A separate
        // metadata record shares its bytes and leaves the original family
        // available for named queries and fallback from a subset.
        let family_name = format!("\0sui-font-{}", handle.get());
        face.families.clear();
        face.families
            .push((family_name.clone(), fontdb::Language::English_UnitedStates));
        let weights = ttf_parser::Face::parse(font.bytes(), face.index)
            .ok()
            .and_then(|face| {
                face.variation_axes()
                    .into_iter()
                    .find(|axis| axis.tag == ttf_parser::Tag::from_bytes(b"wght"))
            })
            .map(|axis| axis.min_value.ceil() as u16..=axis.max_value.floor() as u16)
            .filter(|range| !range.is_empty())
            .unwrap_or(face.weight.0..=face.weight.0);
        let id = db.push_face_info(face);
        (
            id,
            Self {
                family_name,
                weights,
            },
        )
    }
}

/// On targets without platform fallback lists, Cosmic's last-resort scan
/// considers emoji fonts before text fonts, even for ordinary digits.
/// Try UI text families first while retaining script-specific preferences.
struct TextFallback;

impl Fallback for TextFallback {
    fn common_fallback(&self) -> &[&'static str] {
        let families = PlatformFallback.common_fallback();
        if families.is_empty() {
            PLATFORM_SANS_FAMILIES
        } else {
            families
        }
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        PlatformFallback.script_fallback(script, locale)
    }
}

fn shaping_system(locale: String, db: fontdb::Database) -> FontSystem {
    FontSystem::new_with_locale_and_db_and_fallback(locale, db, TextFallback)
}

/// A theme family stack and the face attributes it was resolved for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FamilyQueryKey {
    stack: FontFamilyStack,
    weight: u16,
    style: FontStyle,
    stretch: FontStretch,
}

/// Distinct stacks are static, so this bound is only a backstop.
const MAX_RESOLVED_FAMILY_NAMES: usize = 1_024;

#[derive(Debug)]
pub(crate) struct FontContext {
    pub font_system: FontSystem,
    #[cfg(not(target_arch = "wasm32"))]
    emphasis: EmphasisFonts,
    pub preparation: PreparationCaches,
    default_face: ResolvedTextFace,
    explicit_fonts: HashMap<FontHandle, ExplicitFontSpec>,
    explicit_faces: HashMap<fontdb::ID, ResolvedTextFace>,
    shared_faces: Arc<Mutex<HashMap<fontdb::ID, ResolvedTextFace>>>,
    // A database query scans every installed face, and nearly every themed
    // text request names a stack. The database is fixed for this context.
    family_names: HashMap<FamilyQueryKey, Option<String>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
enum EmphasisFonts {
    #[default]
    Idle,
    Preparing(std::thread::JoinHandle<FontSystem>),
    Ready(Box<FontSystem>),
    Unavailable,
}

impl FontContext {
    /// Matching a new weight can inspect the variable axes of every installed
    /// face. Prepare a matcher for rich paragraphs, including regular spans
    /// next to emphasis, without holding the shared layout lock.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prepare_emphasis(&mut self, style: &TextStyle) {
        if !matches!(self.emphasis, EmphasisFonts::Idle) {
            return;
        }
        let db = self.font_system.db().clone();
        let locale = self.font_system.locale().to_owned();
        let faces = self.shared_faces.clone();
        let explicit = self.explicit_faces.clone();
        let style = style.clone();
        self.emphasis =
            match std::thread::Builder::new()
                .name("sui-fonts".into())
                .spawn(move || {
                    let mut fonts = shaping_system(locale, db);
                    for weight in [FontWeight::BOLD, FontWeight::SEMIBOLD, FontWeight::NORMAL] {
                        let style = TextStyle {
                            weight,
                            ..style.clone()
                        };
                        let family = style
                            .font_families
                            .and_then(|stack| resolve_font_family_name(fonts.db(), stack, &style));
                        let mut attrs = Attrs::new()
                            .weight(to_cosmic_weight(weight))
                            .style(to_cosmic_style(style.style))
                            .stretch(to_cosmic_stretch(style.stretch));
                        if let Some(name) = family.as_deref() {
                            attrs = attrs.family(Family::Name(name));
                        }
                        let mut buffer = cosmic_text::Buffer::new_empty(cosmic_metrics(
                            style.font_size,
                            style.line_height,
                        ));
                        let sample = if weight == FontWeight::SEMIBOLD {
                            "Aa ▸ ▾"
                        } else {
                            "Aa"
                        };
                        buffer.set_text(sample, &attrs, cosmic_text::Shaping::Advanced, None);
                        if let Some(line) = buffer.line_shape(&mut fonts, 0) {
                            for glyph in line
                                .spans
                                .iter()
                                .flat_map(|s| &s.words)
                                .flat_map(|w| &w.glyphs)
                            {
                                let id = glyph.font_id;
                                if explicit.contains_key(&id)
                                    || faces.lock().is_ok_and(|f| f.contains_key(&id))
                                {
                                    continue;
                                }
                                // Resolve fallback bytes off the UI thread too. Never
                                // hold the face cache lock during a file read.
                                if let Some(face) = fonts
                                    .db()
                                    .with_face_data(id, ResolvedTextFace::from_database)
                                    && let Ok(mut cache) = faces.lock()
                                {
                                    cache.entry(id).or_insert(face);
                                }
                            }
                        }
                    }
                    fonts
                }) {
                Ok(job) => EmphasisFonts::Preparing(job),
                Err(_) => EmphasisFonts::Unavailable,
            };
    }

    pub(crate) fn shaping_fonts(&mut self, _spans: &[ResolvedSpanInput]) -> &mut FontSystem {
        #[cfg(not(target_arch = "wasm32"))]
        if !matches!(
            self.emphasis,
            EmphasisFonts::Idle | EmphasisFonts::Unavailable
        ) && _spans
            .iter()
            .any(|s| matches!(s.style.weight, FontWeight::BOLD | FontWeight::SEMIBOLD))
        {
            // Both matchers use a clone of the same immutable database. Face
            // IDs and the paragraph and glyph caches therefore stay valid.
            if matches!(&self.emphasis, EmphasisFonts::Preparing(job) if job.is_finished())
                && let EmphasisFonts::Preparing(job) = std::mem::take(&mut self.emphasis)
            {
                self.emphasis = match job.join() {
                    Ok(fonts) => EmphasisFonts::Ready(Box::new(fonts)),
                    Err(_) => EmphasisFonts::Unavailable,
                };
            }
            if let EmphasisFonts::Ready(fonts) = &mut self.emphasis {
                return fonts;
            }
        }
        &mut self.font_system
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn finish_preparation_for_test(&mut self) {
        let EmphasisFonts::Preparing(job) = std::mem::take(&mut self.emphasis) else {
            panic!("expected an emphasis matcher to be preparing");
        };
        self.emphasis = EmphasisFonts::Ready(Box::new(job.join().unwrap()));
    }

    pub(crate) fn glyph_metrics(
        &mut self,
        font: fontdb::ID,
        glyph: u16,
        face: &ResolvedTextFace,
    ) -> Result<IntrinsicGlyphMetrics> {
        let key = GlyphMetricsKey { font, glyph };
        if let Some(metrics) = self.preparation.glyphs.get(&key) {
            return Ok(*metrics);
        }
        let parsed = ttf_parser::Face::parse(face.bytes(), face.face_index())
            .map_err(|_| Error::new("failed to parse text face metrics"))?;
        let units_per_em = parsed.units_per_em();
        if units_per_em == 0 {
            return Err(Error::new(
                "text face reported an invalid units-per-em value",
            ));
        }
        let metrics = IntrinsicGlyphMetrics {
            units_per_em: f32::from(units_per_em),
            cap_height: parsed.capital_height().map(f32::from),
            bounds: parsed.glyph_bounding_box(ttf_parser::GlyphId(glyph)),
        };
        self.preparation.glyphs.insert(key, metrics, 0);
        Ok(metrics)
    }

    pub(crate) fn resolve_span(
        &mut self,
        span_id: TextSpanId,
        text: String,
        style: &TextStyle,
    ) -> Result<ResolvedSpanInput> {
        let mut shape_style = style.clone();
        let family_name = if let Some(handle) = style.font {
            let spec = self.explicit_fonts.get(&handle).ok_or_else(|| {
                Error::new(format!("font handle {} is not registered", handle.get()))
            })?;
            // Adjust only the shaper's copy. The document retains the
            // requested weight for painting and layout metadata.
            shape_style.weight = FontWeight::new(
                style
                    .weight
                    .value()
                    .clamp(*spec.weights.start(), *spec.weights.end()),
            );
            Some(spec.family_name.clone())
        } else if let Some(families) = style.font_families {
            self.resolve_family_name(families, style)
        } else {
            None
        };

        Ok(ResolvedSpanInput {
            id: span_id,
            text,
            style: shape_style,
            family_name,
        })
    }

    fn resolve_family_name(&mut self, stack: FontFamilyStack, style: &TextStyle) -> Option<String> {
        let key = FamilyQueryKey {
            stack,
            weight: style.weight.value(),
            style: style.style,
            stretch: style.stretch,
        };
        if let Some(name) = self.family_names.get(&key) {
            return name.clone();
        }
        let name = resolve_font_family_name(self.font_system.db(), stack, style);
        if self.family_names.len() >= MAX_RESOLVED_FAMILY_NAMES {
            self.family_names.clear();
        }
        self.family_names.insert(key, name.clone());
        name
    }

    pub(crate) fn attrs_for_span<'a>(span: &'a ResolvedSpanInput, metadata: usize) -> Attrs<'a> {
        let text_style = &span.style;
        let mut attrs = Attrs::new()
            .metrics(cosmic_metrics(text_style.font_size, text_style.line_height))
            .metadata(metadata)
            .weight(to_cosmic_weight(text_style.weight))
            .style(to_cosmic_style(text_style.style))
            .stretch(to_cosmic_stretch(text_style.stretch));
        if !text_style.features.is_empty() {
            attrs = attrs.font_features(to_cosmic_features(&text_style.features));
        }

        match span.family_name.as_deref() {
            Some(name) => attrs.family(Family::Name(name)),
            None => attrs,
        }
    }

    pub(crate) fn resolve_face_index(
        &self,
        face_slots: &mut HashMap<fontdb::ID, usize>,
        faces: &mut Vec<ResolvedTextFace>,
        font_id: fontdb::ID,
    ) -> Result<usize> {
        if let Some(index) = face_slots.get(&font_id) {
            return Ok(*index);
        }

        let face = self.resolve_face(font_id)?;
        let index = faces.len();
        faces.push(face);
        face_slots.insert(font_id, index);
        Ok(index)
    }

    pub(crate) fn resolve_face(&self, font_id: fontdb::ID) -> Result<ResolvedTextFace> {
        if let Some(face) = self.explicit_faces.get(&font_id).cloned() {
            return Ok(face);
        }

        if let Some(face) = self
            .shared_faces
            .lock()
            .map_err(|_| Error::new("shared text face cache lock was poisoned"))?
            .get(&font_id)
            .cloned()
        {
            return Ok(face);
        }

        let face = self
            .font_system
            .db()
            .with_face_data(font_id, ResolvedTextFace::from_database)
            .ok_or_else(|| {
                Error::new("failed to access font face data from cosmic-text database")
            })?;

        self.shared_faces
            .lock()
            .map_err(|_| Error::new("shared text face cache lock was poisoned"))?
            .insert(font_id, face.clone());

        Ok(face)
    }

    pub(crate) fn default_face(&self) -> &ResolvedTextFace {
        &self.default_face
    }
}

#[derive(Debug)]
pub(crate) struct TextSystemState {
    locale: String,
    font_db: fontdb::Database,
    default_face: ResolvedTextFace,
    default_face_key: FaceCacheKey,
    shared_faces: Arc<Mutex<HashMap<fontdb::ID, ResolvedTextFace>>>,
}

impl TextSystemState {
    pub(crate) fn new() -> Result<Self> {
        let mut font_db = fontdb::Database::new();
        font_db.load_system_fonts();
        // fontdb's system loader has no Android branch. Include native fonts
        // before portable fallbacks so system-ui and script fallback can use
        // the device's own families (including Roboto and color emoji).
        #[cfg(target_os = "android")]
        load_android_font_dirs(&mut font_db, &["/system/fonts", "/product/fonts"]);
        load_bundled_fallback_fonts(&mut font_db);
        Self::from_font_database(font_db)
    }

    #[cfg(test)]
    pub(crate) fn with_bundled_fonts() -> Result<Self> {
        let mut font_db = fontdb::Database::new();
        load_bundled_portable_fallback_fonts(&mut font_db);
        Self::from_font_database(font_db)
    }

    fn from_font_database(mut font_db: fontdb::Database) -> Result<Self> {
        let locale = String::from("en-US");
        configure_platform_generic_families(&mut font_db);

        let families = [fontdb::Family::SansSerif];
        let default_font = font_db
            .query(&fontdb::Query {
                families: &families,
                weight: fontdb::Weight::NORMAL,
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })
            .or_else(|| font_db.faces().next().map(|face| face.id))
            .ok_or_else(|| Error::new("failed to locate a font for text rendering"))?;

        let default_face = font_db
            .with_face_data(default_font, ResolvedTextFace::from_database)
            .ok_or_else(|| Error::new("failed to access fallback system font data"))?;
        let mut shared_faces = HashMap::new();
        shared_faces.insert(default_font, default_face.clone());

        Ok(Self {
            locale,
            font_db,
            default_face_key: FaceCacheKey::new(&default_face),
            default_face,
            shared_faces: Arc::new(Mutex::new(shared_faces)),
        })
    }

    pub(crate) fn default_face_key(&self) -> FaceCacheKey {
        self.default_face_key
    }

    pub(crate) fn build_font_context(&self, font_registry: &FontRegistry) -> Result<FontContext> {
        let mut font_db = self.font_db.clone();
        let mut explicit_fonts = HashMap::new();
        let mut explicit_faces = HashMap::new();

        for (handle, font) in &font_registry.fonts {
            let ids = font_db.load_font_source(font.data.source());
            let mut selected = None;
            for id in ids {
                let info = font_db.face(id).ok_or_else(|| {
                    Error::new("failed to register custom font face in text database")
                })?;
                let index = info.index;
                explicit_faces.insert(id, font.face(index));
                if index == font.face_index() {
                    let info = info.clone();
                    let (id, spec) = ExplicitFontSpec::register(&mut font_db, info, font, *handle);
                    selected = Some(spec);
                    explicit_faces.insert(id, font.face(index));
                }
            }

            let spec = selected.ok_or_else(|| {
                Error::new("failed to register custom font face in text database")
            })?;
            explicit_fonts.insert(*handle, spec);
        }

        let font_system = shaping_system(self.locale.clone(), font_db);
        Ok(FontContext {
            font_system,
            #[cfg(not(target_arch = "wasm32"))]
            emphasis: EmphasisFonts::default(),
            preparation: PreparationCaches::default(),
            default_face: self.default_face.clone(),
            explicit_fonts,
            explicit_faces,
            shared_faces: Arc::clone(&self.shared_faces),
            family_names: HashMap::new(),
        })
    }
}

fn resolve_font_family_name(
    font_db: &fontdb::Database,
    stack: FontFamilyStack,
    style: &TextStyle,
) -> Option<String> {
    let families = stack.iter().map(fontdb_family).collect::<Vec<_>>();
    let font_id = font_db.query(&fontdb::Query {
        families: &families,
        weight: Weight(style.weight.value()),
        stretch: to_cosmic_stretch(style.stretch),
        style: to_cosmic_style(style.style),
    })?;
    let face = font_db.face(font_id)?;
    face.families
        .first()
        .map(|(name, _language)| name.clone())
        .or_else(|| (!face.post_script_name.is_empty()).then(|| face.post_script_name.clone()))
}

fn fontdb_family(name: &str) -> Family<'_> {
    if name.eq_ignore_ascii_case("ui-sans-serif")
        || name.eq_ignore_ascii_case("system-ui")
        || name.eq_ignore_ascii_case("-apple-system")
        || name.eq_ignore_ascii_case("BlinkMacSystemFont")
        || name.eq_ignore_ascii_case("sans-serif")
    {
        Family::SansSerif
    } else if name.eq_ignore_ascii_case("ui-serif") || name.eq_ignore_ascii_case("serif") {
        Family::Serif
    } else if name.eq_ignore_ascii_case("ui-monospace") || name.eq_ignore_ascii_case("monospace") {
        Family::Monospace
    } else if name.eq_ignore_ascii_case("cursive") {
        Family::Cursive
    } else if name.eq_ignore_ascii_case("fantasy") {
        Family::Fantasy
    } else {
        Family::Name(name)
    }
}

#[cfg(target_os = "windows")]
const PLATFORM_SANS_FAMILIES: &[&str] = &["Segoe UI Variable Text", "Segoe UI", "Arial"];
#[cfg(target_os = "windows")]
const PLATFORM_SERIF_FAMILIES: &[&str] = &["Cambria", "Georgia", "Times New Roman"];
#[cfg(target_os = "windows")]
const PLATFORM_MONO_FAMILIES: &[&str] =
    &["Cascadia Mono", "Cascadia Code", "Consolas", "Courier New"];

#[cfg(target_os = "macos")]
const PLATFORM_SANS_FAMILIES: &[&str] =
    &["SF Pro Text", "SF Pro Display", "Helvetica Neue", "Arial"];
#[cfg(target_os = "macos")]
const PLATFORM_SERIF_FAMILIES: &[&str] = &["New York", "Times New Roman", "Georgia"];
#[cfg(target_os = "macos")]
const PLATFORM_MONO_FAMILIES: &[&str] = &["SFMono-Regular", "SF Mono", "Menlo", "Monaco"];

#[cfg(target_os = "android")]
const PLATFORM_SANS_FAMILIES: &[&str] = &["Roboto", "Noto Sans", "Droid Sans"];
#[cfg(target_os = "android")]
const PLATFORM_SERIF_FAMILIES: &[&str] = &["Noto Serif", "Droid Serif"];
#[cfg(target_os = "android")]
const PLATFORM_MONO_FAMILIES: &[&str] = &["Droid Sans Mono", "Noto Sans Mono"];

#[cfg(all(
    target_arch = "wasm32",
    not(any(target_os = "windows", target_os = "macos"))
))]
const PLATFORM_SANS_FAMILIES: &[&str] = &["Noto Sans"];
#[cfg(all(
    target_arch = "wasm32",
    not(any(target_os = "windows", target_os = "macos"))
))]
const PLATFORM_SERIF_FAMILIES: &[&str] = &["Noto Serif"];
#[cfg(all(
    target_arch = "wasm32",
    not(any(target_os = "windows", target_os = "macos"))
))]
const PLATFORM_MONO_FAMILIES: &[&str] = &["Noto Sans Mono"];

#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "windows", target_os = "macos", target_os = "android"))
))]
const PLATFORM_SANS_FAMILIES: &[&str] = &["Noto Sans", "Inter", "DejaVu Sans", "Liberation Sans"];
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "windows", target_os = "macos", target_os = "android"))
))]
const PLATFORM_SERIF_FAMILIES: &[&str] = &["Noto Serif", "DejaVu Serif", "Liberation Serif"];
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "windows", target_os = "macos", target_os = "android"))
))]
const PLATFORM_MONO_FAMILIES: &[&str] = &["Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono"];

#[cfg(any(target_os = "android", test))]
fn load_android_font_dirs(font_db: &mut fontdb::Database, directories: &[&str]) {
    for directory in directories {
        font_db.load_fonts_dir(directory);
    }
}

fn configure_platform_generic_families(font_db: &mut fontdb::Database) {
    if let Some(family) = first_installed_family(font_db, PLATFORM_SANS_FAMILIES) {
        font_db.set_sans_serif_family(family);
    }
    if let Some(family) = first_installed_family(font_db, PLATFORM_SERIF_FAMILIES) {
        font_db.set_serif_family(family);
    }
    if let Some(family) = first_installed_family(font_db, PLATFORM_MONO_FAMILIES) {
        font_db.set_monospace_family(family);
    }
}

fn first_installed_family(font_db: &fontdb::Database, candidates: &[&str]) -> Option<String> {
    candidates.iter().find_map(|candidate| {
        font_db.faces().find_map(|face| {
            face.families.iter().find_map(|(family, _language)| {
                family
                    .eq_ignore_ascii_case(candidate)
                    .then(|| family.clone())
            })
        })
    })
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn load_bundled_fallback_fonts(font_db: &mut fontdb::Database) {
    load_bundled_portable_fallback_fonts(font_db);
}

#[cfg(any(target_arch = "wasm32", target_os = "android", test))]
fn load_bundled_portable_fallback_fonts(font_db: &mut fontdb::Database) {
    // Share the embedded bytes instead of copying them into the heap; wasm
    // linear memory never shrinks, so a copy would cost megabytes for good.
    fn load_static(font_db: &mut fontdb::Database, bytes: &'static [u8]) -> Vec<fontdb::ID> {
        font_db
            .load_font_source(fontdb::Source::Binary(Arc::new(bytes)))
            .into_iter()
            .collect()
    }

    let sans_ids = load_static(font_db, include_bytes!("../assets/NotoSans-Regular.ttf"));
    let _ = set_sans_serif_family_from_loaded_faces(font_db, &sans_ids);

    let serif_ids = load_static(font_db, include_bytes!("../assets/NotoSerif-Variable.ttf"));
    let _ = set_serif_family_from_loaded_faces(font_db, &serif_ids);

    let mono_ids = load_static(
        font_db,
        include_bytes!("../assets/NotoSansMono-Variable.ttf"),
    );
    let _ = set_monospace_family_from_loaded_faces(font_db, &mono_ids);

    // Keep complete script fonts available without browser downloads or system fonts.
    for bytes in [
        include_bytes!("../assets/NotoSansArabic-Regular.ttf").as_slice(),
        include_bytes!("../assets/NotoSansHebrew-Regular.ttf").as_slice(),
    ] {
        load_static(font_db, bytes);
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn load_bundled_fallback_fonts(_font_db: &mut fontdb::Database) {}

#[cfg(any(target_arch = "wasm32", target_os = "android", test))]
fn set_sans_serif_family_from_loaded_faces(
    font_db: &mut fontdb::Database,
    ids: &[fontdb::ID],
) -> Option<String> {
    let name = preferred_family_from_loaded_faces(font_db, ids, "Noto Sans")?;
    font_db.set_sans_serif_family(name.clone());
    Some(name)
}

#[cfg(any(target_arch = "wasm32", target_os = "android", test))]
fn set_serif_family_from_loaded_faces(
    font_db: &mut fontdb::Database,
    ids: &[fontdb::ID],
) -> Option<String> {
    let name = preferred_family_from_loaded_faces(font_db, ids, "Noto Serif")?;
    font_db.set_serif_family(name.clone());
    Some(name)
}

#[cfg(any(target_arch = "wasm32", target_os = "android", test))]
fn set_monospace_family_from_loaded_faces(
    font_db: &mut fontdb::Database,
    ids: &[fontdb::ID],
) -> Option<String> {
    let name = preferred_family_from_loaded_faces(font_db, ids, "Noto Sans Mono")?;
    font_db.set_monospace_family(name.clone());
    Some(name)
}

#[cfg(any(target_arch = "wasm32", target_os = "android", test))]
fn preferred_family_from_loaded_faces(
    font_db: &fontdb::Database,
    ids: &[fontdb::ID],
    preferred: &str,
) -> Option<String> {
    let mut fallback = None;
    for id in ids {
        let Some(face_info) = font_db.face(*id) else {
            continue;
        };
        for (name, _language) in &face_info.families {
            if name.eq_ignore_ascii_case(preferred) {
                return Some(name.clone());
            }
            fallback.get_or_insert_with(|| name.clone());
        }
        if fallback.is_none() && !face_info.post_script_name.is_empty() {
            fallback = Some(face_info.post_script_name.clone());
        }
    }

    fallback
}

/// The shaping metrics for a font size and line height. The shaper can't take
/// a size or height of zero, so a zero, negative, or non-finite value becomes
/// [`MIN_TEXT_METRIC`]: text set that small takes no visible space, and an
/// app with a bad style token keeps running.
pub(crate) fn cosmic_metrics(font_size: f32, line_height: f32) -> Metrics {
    let usable = |value: f32| {
        if value.is_finite() && value > 0.0 {
            value
        } else {
            MIN_TEXT_METRIC
        }
    };
    Metrics::new(usable(font_size), usable(line_height))
}

/// The smallest font size and line height the shaper is given, a sixty-fourth
/// of a pixel.
pub(crate) const MIN_TEXT_METRIC: f32 = 1.0 / 64.0;

#[cfg(test)]
mod font_database_tests {
    use super::*;

    #[test]
    fn bundled_web_sans_font_becomes_generic_sans_serif() {
        let mut font_db = fontdb::Database::new();
        let ids = font_db.load_font_source(fontdb::Source::Binary(Arc::new(
            include_bytes!("../assets/NotoSans-Regular.ttf").to_vec(),
        )));

        let family_name = set_sans_serif_family_from_loaded_faces(&mut font_db, &ids)
            .expect("bundled sans font should expose a family name");

        assert_eq!(family_name, "Noto Sans");
        assert_eq!(font_db.family_name(&fontdb::Family::SansSerif), "Noto Sans");

        let families = [fontdb::Family::SansSerif];
        let font_id = font_db
            .query(&fontdb::Query {
                families: &families,
                weight: fontdb::Weight::NORMAL,
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })
            .expect("generic sans-serif should resolve to bundled font");
        let face = font_db
            .face(font_id)
            .expect("resolved bundled font face should still be registered");
        assert!(face.families.iter().any(|(name, _)| name == "Noto Sans"));
    }

    #[test]
    fn bundled_portable_fonts_resolve_all_theme_generic_stacks_on_native_tests() {
        let mut font_db = fontdb::Database::new();
        load_bundled_portable_fallback_fonts(&mut font_db);
        configure_platform_generic_families(&mut font_db);

        assert_eq!(font_db.family_name(&fontdb::Family::SansSerif), "Noto Sans");
        assert_eq!(font_db.family_name(&fontdb::Family::Serif), "Noto Serif");
        assert_eq!(
            font_db.family_name(&fontdb::Family::Monospace),
            "Noto Sans Mono"
        );

        let cases = [
            (
                FontFamilyStack::new("ui-sans-serif", &["system-ui", "sans-serif"]),
                "Noto Sans",
            ),
            (
                FontFamilyStack::new("ui-serif", &["Georgia", "serif"]),
                "Noto Serif",
            ),
            (
                FontFamilyStack::new("ui-monospace", &["Consolas", "monospace"]),
                "Noto Sans Mono",
            ),
        ];

        for (stack, expected) in cases {
            let style = TextStyle {
                font_families: Some(stack),
                ..TextStyle::default()
            };
            let resolved = resolve_font_family_name(&font_db, stack, &style);
            assert_eq!(resolved.as_deref(), Some(expected));

            let font_id = font_db
                .query(&fontdb::Query {
                    families: &[fontdb_family(stack.primary)],
                    weight: fontdb::Weight::NORMAL,
                    stretch: fontdb::Stretch::Normal,
                    style: fontdb::Style::Normal,
                })
                .expect("bundled generic family should resolve to an actual face");
            let face = font_db
                .face(font_id)
                .expect("resolved bundled face should remain registered");
            assert!(face.families.iter().any(|(name, _)| name == expected));
            assert!(
                font_db
                    .with_face_data(font_id, |data, _index| !data.is_empty())
                    .unwrap_or(false),
                "resolved {expected} face should expose font bytes"
            );
        }
    }

    #[test]
    fn theme_family_stack_resolves_generic_alias_after_missing_family() {
        let mut font_db = fontdb::Database::new();
        let ids = font_db.load_font_source(fontdb::Source::Binary(Arc::new(
            include_bytes!("../assets/NotoSans-Regular.ttf").to_vec(),
        )));
        set_sans_serif_family_from_loaded_faces(&mut font_db, &ids)
            .expect("bundled sans font should expose a family name");
        let style = TextStyle {
            font_families: Some(FontFamilyStack::new(
                "Missing UI Family",
                &["system-ui", "sans-serif"],
            )),
            ..TextStyle::default()
        };

        assert_eq!(
            resolve_font_family_name(
                &font_db,
                style.font_families.expect("test family stack"),
                &style,
            )
            .as_deref(),
            Some("Noto Sans")
        );
    }

    #[test]
    fn platform_family_preference_uses_first_installed_candidate() {
        let mut font_db = fontdb::Database::new();
        font_db.load_font_source(fontdb::Source::Binary(Arc::new(
            include_bytes!("../assets/NotoSans-Regular.ttf").to_vec(),
        )));

        assert_eq!(
            first_installed_family(&font_db, &["Missing UI Family", "Noto Sans"]).as_deref(),
            Some("Noto Sans")
        );
    }

    #[test]
    fn android_font_discovery_loads_device_fonts_and_keeps_portable_fallbacks() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("device.ttf"),
            include_bytes!("../assets/NotoSans-Regular.ttf"),
        )
        .unwrap();
        std::fs::write(directory.path().join("invalid.ttf"), b"not a font").unwrap();
        let missing = directory.path().join("missing");
        let mut font_db = fontdb::Database::new();
        load_android_font_dirs(
            &mut font_db,
            &[
                missing.to_str().unwrap(),
                directory.path().to_str().unwrap(),
            ],
        );
        assert_eq!(
            first_installed_family(&font_db, &["Noto Sans"]).as_deref(),
            Some("Noto Sans")
        );
        load_bundled_portable_fallback_fonts(&mut font_db);
        configure_platform_generic_families(&mut font_db);
        for family in [
            fontdb::Family::SansSerif,
            fontdb::Family::Serif,
            fontdb::Family::Monospace,
        ] {
            assert!(
                font_db
                    .query(&fontdb::Query {
                        families: &[family],
                        ..fontdb::Query::default()
                    })
                    .is_some(),
                "native discovery must retain portable generics"
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_generic_sans_prefers_the_first_installed_ui_family() {
        let mut font_db = fontdb::Database::new();
        font_db.load_system_fonts();
        let expected = first_installed_family(&font_db, PLATFORM_SANS_FAMILIES)
            .expect("Windows should provide at least one supported UI font");

        configure_platform_generic_families(&mut font_db);

        assert_eq!(font_db.family_name(&fontdb::Family::SansSerif), expected);
    }
}
