//! Window-owned, byte-charged reuse of provisional paint and semantics output.
//! Unaccounted scene payloads and callbacks with side effects use the full path.
use lru::LruCache;
use rustc_hash::{FxBuildHasher, FxHashSet};
use std::{cell::RefCell, mem::size_of, rc::Rc, sync::Arc};
use sui_core::{
    DpiInfo, Rect, SemanticsAction, SemanticsNode, SemanticsValue, Transform, Vector, WidgetId,
};
use sui_scene::{Brush, ImageRegistry, Scene, SceneCommand};
use sui_text::{FontRegistry, ShapedText, TextSystem};

const MAX_FRAGMENT_BYTES: usize = 32 * 1024;

pub(crate) type SharedOutputCache = Rc<RefCell<OutputCache>>;

/// A cloned drawing context cannot read or repopulate a later frame's cache.
#[derive(Clone, Debug)]
pub(crate) struct OutputScope {
    cache: SharedOutputCache,
    generation: u64,
}

impl OutputScope {
    fn current<T>(&self, f: impl FnOnce(&mut OutputCache) -> T) -> Option<T> {
        let mut cache = self.cache.borrow_mut();
        (cache.active && cache.generation == self.generation).then(|| f(&mut cache))
    }
    /// What the widget painted last, and how far to move it: the widget may
    /// stand elsewhere than where it painted it.
    pub fn paint(
        &self,
        id: WidgetId,
        key: GeometryKey,
        text: &TextSystem,
    ) -> Option<(CachedPaint, Vector)> {
        self.current(|cache| cache.paint(id, key, text)).flatten()
    }
    pub fn put_paint(
        &self,
        id: WidgetId,
        key: GeometryKey,
        scene: &Scene,
        bounds: &[(WidgetId, Rect)],
        ime: Option<Rect>,
    ) {
        self.current(|cache| cache.put_paint(id, key, scene, bounds, ime));
    }
    pub fn semantics_for(
        &self,
        id: WidgetId,
        key: GeometryKey,
        moves_with_widget: bool,
    ) -> Option<(SemanticFragment, bool)> {
        self.current(|cache| {
            let (stored, fragment) = cache.semantics.lookup(id)?;
            if stored == key {
                return Some((fragment.clone(), false));
            }
            if moves_with_widget
                && stored.transform == key.transform
                && stored.bounds.size == key.bounds.size
                && fragment.anchored(id, stored.bounds)
            {
                return Some((fragment.clone(), true));
            }
            cache.semantics.remove(id);
            None
        })
        .flatten()
    }
    pub fn put_semantics(
        &self,
        id: WidgetId,
        key: GeometryKey,
        nodes: &[SemanticsNode],
        anchored: bool,
    ) {
        self.current(|cache| cache.put_semantics(id, key, nodes, anchored));
    }

    /// Walk a continuous run of already validated flat children under a
    /// single cache borrow. Nothing in this loop calls widget code.
    pub fn replay_names(
        &self,
        children: &[crate::WidgetPod],
        mut emit: impl FnMut(WidgetId, Rect, sui_core::SemanticsRole, &str),
    ) -> usize {
        self.current(|cache| {
            for (i, child) in children.iter().enumerate() {
                let id = child.id();
                let Some((key, SemanticFragment::Named(role, name), _)) =
                    cache.semantics.lru.peek(&id)
                else {
                    return i;
                };
                let bounds = child.bounds();
                if key.bounds.size != bounds.size || !key.transform.is_identity() {
                    return i;
                }
                emit(id, bounds, role.clone(), name);
            }
            children.len()
        })
        .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GeometryKey {
    pub bounds: Rect,
    pub transform: Transform,
}

#[derive(Clone, Debug)]
pub(crate) struct PaintFragment {
    pub scene: Scene,
    pub bounds: Vec<(WidgetId, Rect)>,
    pub ime: Option<Rect>,
    /// Whether moving every command moves what is drawn the same way. Under
    /// a transform a command moves in that transform's space instead.
    movable: bool,
}

/// A move by a whole number of device pixels, within this much, keeps
/// everything a widget snapped to the pixel grid on the grid. The slack is
/// for the rounding of the two positions the move is measured between.
const WHOLE_PIXEL_SLACK: f32 = 1.0 / 512.0;

/// How far output painted for `from` moves to stand for `to`, when the two
/// differ by nothing but a move by whole device pixels.
fn whole_pixel_move(from: &GeometryKey, to: &GeometryKey, scale_factor: f32) -> Option<Vector> {
    if from.transform != to.transform
        || !to.transform.is_identity()
        || from.bounds.size != to.bounds.size
    {
        return None;
    }
    let delta = to.bounds.origin - from.bounds.origin;
    whole_pixel_delta(delta, scale_factor).then_some(delta)
}

pub(crate) fn whole_pixel_delta(delta: Vector, scale_factor: f32) -> bool {
    let whole = |distance: f32| {
        let pixels = distance * scale_factor;
        pixels.is_finite() && (pixels - pixels.round()).abs() <= WHOLE_PIXEL_SLACK
    };
    whole(delta.x) && whole(delta.y)
}

impl PaintFragment {
    /// The fragment as it is `delta` away from where it was painted.
    pub fn moved(&self, delta: Vector) -> (Scene, Vec<(WidgetId, Rect)>, Option<Rect>) {
        let mut scene = self.scene.clone();
        scene.translate(delta);
        let bounds = self
            .bounds
            .iter()
            .map(|(id, bounds)| (*id, bounds.translate(delta)))
            .collect();
        (scene, bounds, self.ime.map(|ime| ime.translate(delta)))
    }

    pub fn charge(scene: &Scene, bounds: &[(WidgetId, Rect)]) -> Option<usize> {
        // A small widget can reuse a large sibling's command vector. Its
        // cached snapshot keeps that whole allocation alive.
        let commands =
            (2 * std::mem::size_of_val(scene.commands())).max(scene.command_storage_bytes());
        let mut bytes = 512 + commands + bounds.len() * 64;
        if bytes > MAX_FRAGMENT_BYTES {
            return None;
        }
        for command in scene.commands() {
            let brush = match command {
                SceneCommand::FillRect { brush, .. }
                | SceneCommand::StrokeRect { brush, .. }
                | SceneCommand::FillRoundedRect { brush, .. } => Some(brush),
                SceneCommand::FillPath { path, brush }
                | SceneCommand::StrokePath { path, brush, .. } => {
                    bytes += 2 * std::mem::size_of_val(path.elements());
                    Some(brush)
                }
                SceneCommand::PushClipPath { path } => {
                    bytes += 2 * std::mem::size_of_val(path.elements());
                    None
                }
                // Isolated subtrees retain their own child fragments. A
                // procedural draw can share its immutable inputs directly.
                SceneCommand::DrawCustomShader {
                    shader,
                    input: None,
                    ..
                } => {
                    bytes += shader.source().len()
                        + 2 * std::mem::size_of_val(shader.uniforms())
                        + 2 * std::mem::size_of_val(shader.textures())
                        + shader
                            .uniforms()
                            .iter()
                            .map(|(name, _)| name.len())
                            .sum::<usize>()
                        + shader
                            .textures()
                            .iter()
                            .map(|(name, _)| name.len())
                            .sum::<usize>();
                    None
                }
                SceneCommand::Clear(_)
                | SceneCommand::DrawShapedText(_)
                | SceneCommand::DrawShapedTextWindow(_)
                | SceneCommand::DrawImage { .. }
                | SceneCommand::DrawImageQuad { .. }
                | SceneCommand::PushClip { .. }
                | SceneCommand::PopClip
                | SceneCommand::PushTransform { .. }
                | SceneCommand::PopTransform
                | SceneCommand::PushTextRenderPolicy { .. }
                | SceneCommand::PopTextRenderPolicy => None,
                // Unknown heap payloads, nested scene layers and raw text retain
                // the normal callback path. Check before cloning any payload.
                _ => return None,
            };
            if let Some(Brush::LinearGradient { stops, .. }) = brush {
                bytes += 2 * std::mem::size_of_val(stops.as_slice());
            }
        }
        Some(bytes)
    }
    fn text_is_current(&self, text: &TextSystem) -> bool {
        // Take a fresh snapshot only on a hit containing text. An earlier
        // widget in this same paint may have updated a layout handle.
        let registry = std::cell::OnceCell::new();
        let layouts = || registry.get_or_init(|| text.text_layout_registry());
        self.scene.commands().iter().all(|c| match c {
            SceneCommand::DrawShapedText(t) => t.resolve(layouts()).is_some(),
            SceneCommand::DrawShapedTextWindow(t) => t.resolve(layouts()).is_some(),
            _ => true,
        })
    }
}

/// Labels and prose are common in large scrolling subtrees. A name and
/// role are enough to reproduce the node at its current bounds. Other
/// widgets keep their complete immutable subtree.
#[derive(Debug, Clone)]
pub(crate) enum SemanticFragment {
    Named(sui_core::SemanticsRole, Rc<str>),
    Nodes(Rc<[SemanticsNode]>),
}

impl SemanticFragment {
    fn anchored(&self, id: WidgetId, bounds: Rect) -> bool {
        match self {
            Self::Named(..) => true,
            Self::Nodes(nodes) => matches!(&**nodes, [n] if n.id==id && n.bounds==bounds),
        }
    }

    fn plain_name(node: &SemanticsNode, id: WidgetId, bounds: Rect) -> Option<&str> {
        let name = node.name.as_deref()?;
        if node.id != id
            || node.bounds != bounds
            || node.parent.is_some()
            || node.description.is_some()
            || node.value.is_some()
            || node.numeric_step.is_some()
            || !node.actions.is_empty()
            || node.editable_text.is_some()
            || node.relations != Default::default()
            || node.state != Default::default()
            || node.popup.is_some()
            || node.live_region.is_some()
        {
            return None;
        }
        Some(name)
    }
}

pub(crate) fn semantics_charge(nodes: &[SemanticsNode]) -> usize {
    let mut bytes = 512 + std::mem::size_of_val(nodes);
    for n in nodes {
        bytes += n.name.as_ref().map_or(0, String::capacity)
            + n.description.as_ref().map_or(0, String::capacity);
        if let Some(SemanticsValue::Text(s)) = &n.value {
            bytes += s.capacity();
        }
        bytes += n.actions.capacity() * size_of::<SemanticsAction>();
        for a in &n.actions {
            if let SemanticsAction::Custom(s) = a {
                bytes += s.capacity();
            }
        }
        bytes += (n.relations.controls.capacity()
            + n.relations.labelled_by.capacity()
            + n.relations.described_by.capacity()
            + n.relations.owns.capacity())
            * size_of::<WidgetId>();
    }
    // Conservative allocation/bucket overhead and Vec growth allowance.
    bytes.saturating_mul(2)
}

#[derive(Debug)]
struct Entries<T, K: Eq + std::hash::Hash = WidgetId> {
    lru: LruCache<K, (GeometryKey, T, usize), FxBuildHasher>,
    bytes: usize,
    budget: usize,
}
impl<T: Clone, K: Copy + Eq + std::hash::Hash> Entries<T, K> {
    fn new(budget: usize) -> Self {
        Self {
            lru: LruCache::unbounded_with_hasher(FxBuildHasher),
            bytes: 0,
            budget,
        }
    }
    fn remove(&mut self, id: K) -> Option<(T, usize)> {
        let (_, entry, bytes) = self.lru.pop(&id)?;
        self.bytes -= bytes;
        Some((entry, bytes))
    }
    fn lookup(&mut self, id: K) -> Option<(GeometryKey, &T)> {
        self.lru.get(&id).map(|(key, value, _)| (*key, value))
    }
    #[cfg(test)]
    fn get(&mut self, id: K, key: GeometryKey) -> Option<T> {
        let (stored, value) = self.lookup(id)?;
        if stored != key {
            self.remove(id);
            return None;
        }
        Some(value.clone())
    }
    fn put(&mut self, id: K, key: GeometryKey, value: T, bytes: usize) {
        self.remove(id);
        if bytes > self.budget.min(MAX_FRAGMENT_BYTES) {
            return;
        }
        while self.bytes + bytes > self.budget {
            let Some((_, (_, _, old))) = self.lru.pop_lru() else {
                break;
            };
            self.bytes -= old;
        }
        self.bytes += bytes;
        self.lru.put(id, (key, value, bytes));
    }
    fn retain(&mut self, keep: impl Fn(K) -> bool, mut recycle: impl FnMut(T, usize)) {
        let removed: Vec<_> = self
            .lru
            .iter()
            .filter_map(|(id, _)| (!keep(*id)).then_some(*id))
            .collect();
        for id in removed {
            if let Some((entry, bytes)) = self.remove(id) {
                recycle(entry, bytes);
            }
        }
    }
    fn clear(&mut self) {
        self.lru.clear();
        self.bytes = 0;
    }
}

// A long run of shaped labels can cross the per-fragment limit. Keep
// independently evictable, byte-charged blocks, all invalidated with their
// owner. Each block contains only fixed-size commands and paint bounds.
const TEXT_BLOCK: usize = 128;
const TEXT_ROW_BYTES: usize = 2 * (size_of::<ShapedText>() + size_of::<(WidgetId, Rect)>());
const BLOCK_OVERHEAD: usize = 512;
const _: () = assert!(BLOCK_OVERHEAD + TEXT_ROW_BYTES * TEXT_BLOCK <= MAX_FRAGMENT_BYTES);

#[derive(Debug, Clone)]
enum PaintEntry {
    Scene(Rc<PaintFragment>),
    Text(Rc<TextBlock>),
}

pub(crate) enum CachedPaint {
    Scene(Rc<PaintFragment>),
    Text {
        paint_bounds: Rect,
        blocks: Vec<Rc<TextBlock>>,
    },
}

impl CachedPaint {
    /// A complete fragment remains usable when a clip cuts through a
    /// child. Revisit the group if a descendant can now be omitted entirely.
    pub fn children_intersect(&self, clip: Rect, delta: Vector) -> bool {
        let visible = |&(_, bounds): &(WidgetId, Rect)| {
            bounds.max_y() + delta.y >= clip.y()
                && bounds.y() + delta.y <= clip.max_y()
                && bounds.max_x() + delta.x >= clip.x()
                && bounds.x() + delta.x <= clip.max_x()
        };
        match self {
            Self::Scene(fragment) => fragment.bounds.iter().all(visible),
            Self::Text { blocks, .. } => {
                blocks.iter().all(|block| block.bounds.iter().all(visible))
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct TextBlock {
    count: usize,
    paint_bounds: Rect,
    pub labels: Box<[ShapedText]>,
    pub bounds: Box<[(WidgetId, Rect)]>,
}

#[derive(Debug)]
struct Context {
    dpi: DpiInfo,
    options: Option<crate::WindowRenderSettings>,
    focused: Option<WidgetId>,
    fonts: Arc<FontRegistry>,
    images: Arc<ImageRegistry>,
}
#[derive(Debug)]
pub(crate) struct OutputCache {
    pub active: bool,
    paint_active: bool,
    semantics_active: bool,
    moving: bool,
    generation: u64,
    paints: Entries<PaintEntry, (WidgetId, usize)>,
    semantics: Entries<SemanticFragment>,
    grouped: FxHashSet<WidgetId>,
    // Removed groups supply storage for replacements in this traversal.
    // Their old IDs are no longer addressable. Charge their capacity until
    // the buffers have been reused or released.
    spare_nodes: Vec<(Rc<[SemanticsNode]>, usize)>,
    spare_bytes: usize,
    context: Option<Context>,
}
impl Default for OutputCache {
    fn default() -> Self {
        Self {
            active: true,
            paint_active: true,
            semantics_active: true,
            moving: false,
            generation: 0,
            paints: Entries::new(8 * 1024 * 1024),
            semantics: Entries::new(4 * 1024 * 1024),
            grouped: FxHashSet::default(),
            spare_nodes: Vec::new(),
            spare_bytes: 0,
            context: None,
        }
    }
}
impl OutputCache {
    pub fn next_frame(&mut self) {
        self.grouped.clear();
        self.release_spares();
        self.generation = self.generation.wrapping_add(1);
        self.active = true;
        self.paint_active = true;
        self.semantics_active = true;
        self.moving = false;
    }

    /// A large translation would immediately invalidate any new fragment
    /// that depends on its old position. Still allow matching cache hits.
    pub fn keep_movable_semantics(&mut self) {
        self.moving = true;
    }
    pub fn group_new_descendants(&mut self, descendants: impl Iterator<Item = WidgetId>) {
        self.grouped.extend(descendants);
    }
    pub fn paint_scope(cache: &SharedOutputCache) -> Option<OutputScope> {
        Self::scope(cache, |current| current.paint_active)
    }

    pub fn semantics_scope(cache: &SharedOutputCache) -> Option<OutputScope> {
        Self::scope(cache, |current| current.semantics_active)
    }

    fn scope(
        cache: &SharedOutputCache,
        enabled: impl FnOnce(&Self) -> bool,
    ) -> Option<OutputScope> {
        let current = cache.borrow();
        (current.active && enabled(&current)).then(|| OutputScope {
            cache: cache.clone(),
            generation: current.generation,
        })
    }
    pub fn close(&mut self) {
        self.next_frame();
        self.active = false;
        self.clear();
        self.context = None;
    }

    pub fn shared() -> SharedOutputCache {
        Rc::new(RefCell::new(Self::default()))
    }
    pub fn context(
        &mut self,
        dpi: DpiInfo,
        focused: Option<WidgetId>,
        fonts: Arc<FontRegistry>,
        images: Arc<ImageRegistry>,
        options: Option<crate::WindowRenderSettings>,
    ) {
        if self.context.as_ref().is_none_or(|old| {
            old.options != options
                || old.dpi != dpi
                || old.focused != focused
                || !Arc::ptr_eq(&old.fonts, &fonts)
                || !Arc::ptr_eq(&old.images, &images)
        }) {
            self.clear();
            self.context = Some(Context {
                dpi,
                options,
                focused,
                fonts,
                images,
            });
        }
    }
    pub fn clear(&mut self) {
        self.release_spares();
        self.paints.clear();
        self.semantics.clear();
    }
    pub fn disable_paint(&mut self) {
        self.paint_active = false;
        self.active = self.semantics_active;
        self.paints.clear();
    }
    pub fn disable_semantics(&mut self) {
        self.semantics_active = false;
        self.active = self.paint_active;
        self.release_spares();
        self.semantics.clear();
    }
    pub fn release_spares(&mut self) {
        self.spare_nodes.clear();
        self.spare_bytes = 0;
    }
    /// No IDs entered or left the graph. Drop just the dirty fragments
    /// instead of visiting both complete caches on every scroll.
    pub fn invalidate_known(
        &mut self,
        paint: &FxHashSet<WidgetId>,
        semantics: &FxHashSet<WidgetId>,
    ) {
        for &id in paint {
            // Replay requires block zero. Subsequent blocks may already
            // have been evicted independently under memory pressure.
            if let Some((PaintEntry::Text(first), _)) = self.paints.remove((id, 0)) {
                for block in 1..first.count.div_ceil(TEXT_BLOCK) {
                    self.paints.remove((id, block));
                }
            }
        }
        for &id in semantics {
            self.semantics.remove(id);
        }
    }
    pub fn retain(
        &mut self,
        paint: impl Fn(WidgetId) -> bool,
        semantics: impl Fn(WidgetId) -> bool,
    ) {
        self.paints.retain(|(id, _)| paint(id), |_, _| {});
        self.semantics.retain(semantics, |nodes, bytes| {
            if !self.grouped.is_empty()
                && let SemanticFragment::Nodes(nodes) = nodes
            {
                self.spare_nodes.push((nodes, bytes));
                self.spare_bytes += bytes;
            }
        });
    }
    pub fn paint(
        &mut self,
        id: WidgetId,
        key: GeometryKey,
        text: &TextSystem,
    ) -> Option<(CachedPaint, Vector)> {
        if !self.paint_active {
            return None;
        }
        let (stored, entry) = self.paints.lookup((id, 0))?;
        let movable = match entry {
            PaintEntry::Scene(fragment) => fragment.movable,
            PaintEntry::Text(_) => true,
        };
        // A widget that only moved, as when what holds it scrolls, would
        // paint what it painted before at its new place. The entry keeps the
        // output as painted, so moves never add up their rounding.
        let delta = if stored == key {
            Some(Vector::ZERO)
        } else if movable {
            self.context
                .as_ref()
                .and_then(|context| whole_pixel_move(&stored, &key, context.dpi.scale_factor))
        } else {
            None
        };
        let Some(delta) = delta else {
            self.paints.remove((id, 0));
            return None;
        };
        match entry {
            PaintEntry::Scene(fragment) if fragment.text_is_current(text) => {
                Some((CachedPaint::Scene(Rc::clone(fragment)), delta))
            }
            PaintEntry::Text(first) => {
                let count = first.count;
                let result = self.text_run(id, stored, count, text);
                if result.is_none() {
                    self.paints.remove((id, 0));
                }
                result.map(|fragment| (fragment, delta))
            }
            _ => {
                self.paints.remove((id, 0));
                None
            }
        }
    }

    // Validate the entire run before emitting anything. An evicted block
    // or a replaced text handle falls back to normal child painting.
    fn text_run(
        &mut self,
        id: WidgetId,
        key: GeometryKey,
        count: usize,
        text: &TextSystem,
    ) -> Option<CachedPaint> {
        let layouts = text.text_layout_registry();
        let mut blocks = Vec::with_capacity(count.div_ceil(TEXT_BLOCK));
        for i in 0..count.div_ceil(TEXT_BLOCK) {
            let (stored, PaintEntry::Text(block)) = self.paints.lookup((id, i))? else {
                return None;
            };
            if stored != key
                || block.count != count
                || !block
                    .labels
                    .iter()
                    .all(|label| label.resolve(&layouts).is_some())
            {
                return None;
            }
            blocks.push(Rc::clone(block));
        }
        Some(CachedPaint::Text {
            paint_bounds: blocks.first()?.paint_bounds,
            blocks,
        })
    }

    fn put_text_run(
        &mut self,
        id: WidgetId,
        key: GeometryKey,
        scene: &Scene,
        bounds: &[(WidgetId, Rect)],
    ) {
        let commands = scene.commands();
        let count = commands.len();
        // Only compact long, flat runs. Include block overhead and leave
        // most of the window budget available for independently dirty rows.
        let bytes = count
            .saturating_mul(TEXT_ROW_BYTES)
            .saturating_add(count.div_ceil(TEXT_BLOCK).saturating_mul(BLOCK_OVERHEAD));
        if count < TEXT_BLOCK
            || !key.transform.is_identity()
            || count != bounds.len()
            || bytes > self.paints.budget / 4
            || !commands
                .iter()
                .all(|c| matches!(c, SceneCommand::DrawShapedText(_)))
        {
            return;
        }
        let Some(paint_bounds) = scene.paint_bounds() else {
            return;
        };
        for (i, (chunk, rects)) in commands
            .chunks(TEXT_BLOCK)
            .zip(bounds.chunks(TEXT_BLOCK))
            .enumerate()
        {
            let labels = chunk
                .iter()
                .map(|command| match command {
                    SceneCommand::DrawShapedText(label) => label.clone(),
                    _ => unreachable!(),
                })
                .collect();
            let bytes = BLOCK_OVERHEAD + TEXT_ROW_BYTES * chunk.len();
            let block = TextBlock {
                count,
                paint_bounds,
                labels,
                bounds: rects.into(),
            };
            self.paints
                .put((id, i), key, PaintEntry::Text(Rc::new(block)), bytes);
        }
    }
    pub fn put_paint(
        &mut self,
        id: WidgetId,
        key: GeometryKey,
        scene: &Scene,
        bounds: &[(WidgetId, Rect)],
        ime: Option<Rect>,
    ) {
        if self.grouped.contains(&id) {
            return;
        }
        if self.paint_active
            && let Some(bytes) = PaintFragment::charge(scene, bounds)
            && bytes <= self.paints.budget.min(MAX_FRAGMENT_BYTES)
        {
            let fragment = PaintFragment {
                scene: scene.clone(),
                bounds: bounds.to_vec(),
                ime,
                movable: !scene
                    .commands()
                    .iter()
                    .any(|command| matches!(command, SceneCommand::PushTransform { .. })),
            };
            self.paints
                .put((id, 0), key, PaintEntry::Scene(Rc::new(fragment)), bytes);
        } else if self.paint_active && ime.is_none() {
            self.put_text_run(id, key, scene, bounds);
        }
    }
    #[cfg(test)]
    fn semantics(&mut self, id: WidgetId, key: GeometryKey) -> Option<Rc<[SemanticsNode]>> {
        match self.semantics.get(id, key)? {
            SemanticFragment::Nodes(nodes) => Some(nodes),
            SemanticFragment::Named(..) => unreachable!(),
        }
    }
    fn put_semantics(
        &mut self,
        id: WidgetId,
        key: GeometryKey,
        nodes: &[SemanticsNode],
        anchored: bool,
    ) {
        if !self.semantics_active || self.grouped.contains(&id) {
            return;
        }
        if self.moving
            && !(anchored && matches!(nodes, [n] if n.id == id && n.bounds == key.bounds))
        {
            return;
        }
        let limit = self.semantics.budget.min(MAX_FRAGMENT_BYTES);
        if anchored
            && let [node] = nodes
            && let Some(name) = SemanticFragment::plain_name(node, id, key.bounds)
        {
            // Allow for the LRU node, index bucket, Rc and allocation
            // overhead. The compact form owns only the name and role.
            let bytes = 256 + 2 * name.len();
            // Traversal is in document order. Once full, admitting every
            // subsequent row would evict the next frame's entire prefix.
            // Leave one fragment of headroom for other widgets.
            let reserve = MAX_FRAGMENT_BYTES.min(self.semantics.budget / 8);
            if bytes <= limit && self.semantics.bytes + bytes + reserve <= self.semantics.budget {
                if self.spare_bytes + self.semantics.bytes + bytes > self.semantics.budget {
                    self.release_spares();
                }
                self.semantics.put(
                    id,
                    key,
                    SemanticFragment::Named(node.role.clone(), name.into()),
                    bytes,
                );
            }
            return;
        }
        if std::mem::size_of_val(nodes) > limit / 2 {
            return;
        }
        let mut bytes = semantics_charge(nodes);
        if bytes > limit || (self.moving && self.semantics.bytes + bytes > self.semantics.budget) {
            return;
        }
        let stored = if let Some((mut slot, old_bytes)) = self.spare_nodes.pop() {
            self.spare_bytes -= old_bytes;
            if slot.len() == nodes.len()
                && let Some(dst) = Rc::get_mut(&mut slot)
            {
                dst.clone_from_slice(nodes);
                // Strings and action vectors may have kept larger capacities.
                bytes = semantics_charge(dst);
                if bytes > limit {
                    return;
                }
                SemanticFragment::Nodes(slot)
            } else {
                SemanticFragment::Nodes(Rc::from(nodes))
            }
        } else {
            SemanticFragment::Nodes(Rc::from(nodes))
        };
        if self.spare_bytes + self.semantics.bytes + bytes > self.semantics.budget {
            self.release_spares();
        }
        self.semantics.put(id, key, stored, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_phase_skips_cache_scopes_independently() {
        let shared = OutputCache::shared();
        shared.borrow_mut().disable_paint();
        assert!(OutputCache::paint_scope(&shared).is_none());
        assert!(OutputCache::semantics_scope(&shared).is_some());
        shared.borrow_mut().next_frame();
        shared.borrow_mut().disable_semantics();
        assert!(OutputCache::paint_scope(&shared).is_some());
        assert!(OutputCache::semantics_scope(&shared).is_none());
    }

    #[test]
    fn stale_contexts_cannot_repopulate_and_close_releases_retained_data() {
        let shared = OutputCache::shared();
        let old = OutputCache::semantics_scope(&shared).unwrap();
        let id = WidgetId::new(41);
        let key = GeometryKey {
            bounds: Rect::ZERO,
            transform: Transform::IDENTITY,
        };
        old.put_semantics(id, key, &[], false);
        shared.borrow_mut().next_frame();
        assert!(old.semantics_for(id, key, false).is_none());
        shared.borrow_mut().clear();
        old.put_semantics(id, key, &[], false);
        assert_eq!(shared.borrow().semantics.bytes, 0);
        let current = OutputCache::semantics_scope(&shared).unwrap();
        current.put_semantics(id, key, &[], false);
        assert!(shared.borrow().semantics.bytes > 0);
        shared.borrow_mut().close();
        current.put_semantics(id, key, &[], false);
        assert_eq!(shared.borrow().semantics.bytes, 0);
    }

    #[test]
    fn text_runs_require_all_blocks_and_current_layouts_before_replay() {
        use sui_core::Point;
        let text = TextSystem::new();
        let fonts = Arc::new(FontRegistry::new());
        let layout = text
            .layout_label_persistent("first", &Default::default(), &fonts)
            .unwrap();
        let last = text
            .layout_label_persistent("last", &Default::default(), &fonts)
            .unwrap();
        let mut cache = OutputCache::default();
        cache.context(DpiInfo::default(), None, fonts, Arc::default(), None);
        let id = WidgetId::new(77);
        let key = GeometryKey {
            bounds: Rect::new(0.0, 0.0, 200.0, 6000.0),
            transform: Transform::IDENTITY,
        };
        let mut scene = Scene::new();
        let mut bounds = Vec::new();
        for i in 0..=2 * TEXT_BLOCK {
            let row = if i == 2 * TEXT_BLOCK { &last } else { &layout };
            let label = ShapedText::new(Point::new(0.0, i as f32 * 20.0), row);
            bounds.push((WidgetId::new(100 + i as u64), label.translated_bounds()));
            scene.push(SceneCommand::DrawShapedText(label));
        }
        let moved = |y| GeometryKey {
            bounds: key.bounds.translate(Vector::new(0.0, y)),
            ..key
        };
        cache.put_paint(id, key, &scene, &bounds, None);
        assert_eq!(cache.paints.lru.len(), 3);
        assert!(cache.paints.bytes <= cache.paints.budget);
        for y in [-48.0, -96.0, 0.0] {
            let (
                CachedPaint::Text {
                    blocks,
                    paint_bounds,
                },
                delta,
            ) = cache.paint(id, moved(y), &text).unwrap()
            else {
                panic!("expected text blocks");
            };
            assert_eq!(delta, Vector::new(0.0, y));
            assert_eq!(Some(paint_bounds), scene.paint_bounds());
            assert!(blocks.iter().flat_map(|b| b.bounds.iter()).eq(&bounds));
        }
        cache.paints.remove((id, 1));
        assert!(cache.paint(id, key, &text).is_none());
        cache.put_paint(id, key, &scene, &bounds, None);
        assert!(cache.paint(id, moved(-0.5), &text).is_none());
        cache.put_paint(id, key, &scene, &bounds, None);
        text.retain_persistent_layouts(&[layout.handle()].into_iter().collect());
        assert!(cache.paint(id, key, &text).is_none());
        cache.retain(|_| false, |_| false);
        assert_eq!(cache.paints.bytes, 0);
        cache.put_paint(id, key, &scene, &bounds, Some(Rect::ZERO));
        assert_eq!(cache.paints.bytes, 0);
        scene.push(SceneCommand::PopClip);
        bounds.push((id, Rect::ZERO));
        cache.put_paint(id, key, &scene, &bounds, None);
        assert_eq!(cache.paints.bytes, 0);
    }

    #[test]
    fn small_fragment_in_an_oversized_recycled_buffer_stays_out_of_the_cache() {
        let mut large = Scene::new();
        while large.command_storage_bytes() <= MAX_FRAGMENT_BYTES {
            large.push(SceneCommand::Clear(sui_core::Color::WHITE));
        }
        let mut parent = Scene::new();
        parent.push(SceneCommand::Clear(sui_core::Color::BLACK));
        let mut spare = parent.append_recycling(large).unwrap();
        spare.push(SceneCommand::Clear(sui_core::Color::WHITE));
        assert_eq!(spare.commands().len(), 1);
        let mut cache = OutputCache::default();
        let key = GeometryKey {
            bounds: Rect::ZERO,
            transform: Transform::IDENTITY,
        };
        cache.put_paint(WidgetId::new(1), key, &spare, &[], None);
        assert_eq!(cache.paints.bytes, 0);
    }

    #[test]
    fn broad_translation_avoids_reinserting_fixed_rows_and_eviction_cycles() {
        let shared = OutputCache::shared();
        let key = GeometryKey {
            bounds: Rect::new(0., 0., 50., 12.),
            transform: Transform::IDENTITY,
        };
        let fixed = WidgetId::new(53);
        let row = |id| {
            let mut node = SemanticsNode::new(id, sui_core::SemanticsRole::Button, key.bounds);
            node.actions.push(SemanticsAction::Activate);
            node
        };
        let mut cache = shared.borrow_mut();
        cache.semantics.budget = 2 * semantics_charge(&[row(fixed)]);
        cache.keep_movable_semantics();
        cache.put_semantics(fixed, key, &[row(fixed)], false);
        assert_eq!(cache.semantics.bytes, 0);
        for i in 1..=32 {
            let id = WidgetId::new(i);
            cache.put_semantics(id, key, &[row(id)], true);
        }
        assert_eq!(cache.semantics.lru.len(), 2);
        assert!(cache.semantics.lru.contains(&WidgetId::new(1)));
        assert!(cache.semantics.lru.contains(&WidgetId::new(2)));
        cache.next_frame();
        cache.put_semantics(fixed, key, &[row(fixed)], false);
        assert!(cache.semantics(fixed, key).is_some());
    }

    #[test]
    fn an_oversized_list_keeps_its_cached_prefix_across_scans() {
        let scope = OutputCache::shared();
        scope.borrow_mut().semantics.budget = 4096;
        let geometry = GeometryKey {
            bounds: Rect::new(0., 0., 50., 12.),
            transform: Transform::IDENTITY,
        };
        let mut previous = 0;
        for pass in 0..3 {
            scope.borrow_mut().next_frame();
            let cache = OutputCache::semantics_scope(&scope).unwrap();
            let mut hits = 0;
            for i in 1..=48 {
                let id = WidgetId::new(i);
                if let Some((SemanticFragment::Named(_, name), _)) =
                    cache.semantics_for(id, geometry, true)
                {
                    assert_eq!(&*name, i.to_string());
                    hits += 1;
                    continue;
                }
                let mut node =
                    SemanticsNode::new(id, sui_core::SemanticsRole::Text, geometry.bounds);
                node.name = Some(i.to_string());
                cache.put_semantics(id, geometry, &[node], true);
            }
            let current = scope.borrow();
            assert!(current.semantics.bytes <= current.semantics.budget);
            let count = current.semantics.lru.len();
            assert!((8..48).contains(&count));
            assert!(current.semantics.lru.contains(&WidgetId::new(1)));
            if pass > 0 {
                assert_eq!(hits, previous);
            }
            previous = count;
        }
    }

    #[test]
    fn replacement_groups_recycle_only_exclusive_nodes_and_recharge_capacity() {
        let mut cache = OutputCache::default();
        let key = GeometryKey {
            bounds: Rect::ZERO,
            transform: Transform::IDENTITY,
        };
        let make = |id, text: &str| {
            let mut node = SemanticsNode::new(id, sui_core::SemanticsRole::Text, Rect::ZERO);
            node.name = Some(text.into());
            node
        };
        let [old, new, child] = [1, 2, 3].map(WidgetId::new);
        cache.put_semantics(old, key, &[make(old, &"x".repeat(512))], false);
        let original = cache.semantics(old, key).unwrap().as_ptr();
        let charge = cache.semantics.bytes;
        cache.group_new_descendants([child].into_iter());
        cache.retain(|_| false, |_| false);
        assert_eq!(cache.spare_bytes, charge);
        assert!(cache.semantics(old, key).is_none());
        cache.put_semantics(child, key, &[make(child, "leaf")], false);
        assert!(cache.semantics(child, key).is_none());
        cache.put_semantics(new, key, &[make(new, "new")], false);
        let held = cache.semantics(new, key).unwrap();
        assert_eq!(held.as_ptr(), original);
        assert_eq!(cache.spare_bytes, 0);
        assert_eq!(cache.semantics.bytes, semantics_charge(&held));
        cache.retain(|_| false, |_| false);
        cache.put_semantics(old, key, &[make(old, "another")], false);
        assert_eq!(&*held, &[make(new, "new")]);
        cache.retain(|_| false, |_| false);
        cache.next_frame();
        assert_eq!(cache.spare_bytes, 0);
        cache.put_semantics(child, key, &[make(child, "leaf")], false);
        assert!(cache.semantics(child, key).is_some());
    }

    #[test]
    fn byte_budget_evicts_and_geometry_changes_discard_old_results() {
        let mut cache = Entries::new(100);
        let key = GeometryKey {
            bounds: Rect::ZERO,
            transform: Transform::IDENTITY,
        };
        cache.put(WidgetId::new(1), key, 1, 40);
        cache.put(WidgetId::new(2), key, 2, 40);
        cache.get(WidgetId::new(1), key);
        cache.put(WidgetId::new(3), key, 3, 40);
        assert_eq!(cache.get(WidgetId::new(2), key), None);
        assert_eq!(cache.bytes, 80);
        let changed = GeometryKey {
            bounds: Rect::new(0.0, 0.0, 5.0, 5.0),
            ..key
        };
        assert_eq!(cache.get(WidgetId::new(1), changed), None);
        assert_eq!(cache.get(WidgetId::new(1), key), None);
        cache.put(WidgetId::new(4), key, 4, 101);
        assert_eq!(cache.bytes, 40);
        cache.retain(|_| false, |_, _| {});
        assert_eq!(cache.bytes, 0);
    }
    #[test]
    fn incremental_output_preserves_dependencies_and_opaque_subtrees() {
        use crate::{
            Application, ArrangeCtx, MeasureCtx, PaintCtx, SemanticsCtx, Widget, WidgetPod,
            WidgetPodMutVisitor, WidgetPodVisitor, WindowBuilder,
        };
        use std::cell::Cell;
        use sui_core::{Color, Event, SemanticsRole, Size, WindowEvent};
        use sui_layout::Constraints;
        use sui_reactive::Signal;
        struct Leaf {
            value: Signal<usize>,
            paints: Rc<Cell<usize>>,
            semantics: Rc<Cell<usize>>,
            reusable: bool,
        }
        impl Widget for Leaf {
            fn supports_output_reuse(&self) -> bool {
                self.reusable
            }
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(50.0, 20.0))
            }
            fn paint(&self, c: &mut PaintCtx) {
                self.paints.set(self.paints.get() + 1);
                let v = c.observe(&self.value);
                c.fill_bounds(if v.is_multiple_of(2) {
                    Color::WHITE
                } else {
                    Color::BLACK
                });
            }
            fn semantics(&self, c: &mut SemanticsCtx) {
                self.semantics.set(self.semantics.get() + 1);
                let v = c.observe(&self.value);
                let mut n = SemanticsNode::new(c.widget_id(), SemanticsRole::Text, c.bounds());
                n.name = Some(v.to_string());
                c.push(n);
            }
        }
        struct Group(Vec<WidgetPod>);
        impl Widget for Group {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn measure(&mut self, c: &mut MeasureCtx, k: Constraints) -> Size {
                for p in &mut self.0 {
                    p.measure(c, k);
                }
                k.clamp(Size::new(200.0, 20.0))
            }
            fn arrange(&mut self, c: &mut ArrangeCtx, r: Rect) {
                for (i, p) in self.0.iter_mut().enumerate() {
                    p.arrange(c, Rect::new(r.x() + i as f32 * 50.0, r.y(), 50.0, 20.0));
                }
            }
            fn paint(&self, c: &mut PaintCtx) {
                for p in &self.0 {
                    p.paint(c);
                }
            }
            fn semantics(&self, c: &mut SemanticsCtx) {
                for p in &self.0 {
                    p.semantics(c);
                }
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                for p in &self.0 {
                    v.visit(p);
                }
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                for p in &mut self.0 {
                    v.visit(p);
                }
            }
        }
        let values: Vec<_> = (0..3).map(|_| Signal::new(0usize)).collect();
        let paints: Vec<_> = (0..3).map(|_| Rc::new(Cell::new(0))).collect();
        let semantics: Vec<_> = (0..3).map(|_| Rc::new(Cell::new(0))).collect();
        let children = values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                WidgetPod::new(Group(vec![WidgetPod::new(Leaf {
                    value: value.clone(),
                    paints: paints[i].clone(),
                    semantics: semantics[i].clone(),
                    reusable: i < 2,
                })]))
            })
            .collect();
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(Group(children)))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        runtime.render(window).unwrap();
        values[0].set(1);
        let out = runtime.render(window).unwrap();
        assert!(out.semantics.iter().any(|n| n.name.as_deref() == Some("1")));
        assert_eq!(
            paints.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [2, 1, 2]
        );
        assert_eq!(
            semantics.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [2, 1, 2]
        );
        // A cached sibling's subscriptions must still trigger its next update.
        values[1].set(2);
        let out = runtime.render(window).unwrap();
        assert!(out.semantics.iter().any(|n| n.name.as_deref() == Some("2")));
        assert_eq!(
            paints.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [2, 2, 3]
        );
        // Explicit viewport invalidation forces all callbacks, including cache hits.
        runtime
            .handle_event(
                window,
                Event::Window(WindowEvent::Resized(Size::new(250.0, 40.0))),
            )
            .unwrap();
        runtime.render(window).unwrap();
        assert_eq!(
            paints.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [3, 3, 4]
        );
        assert_eq!(
            semantics.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [3, 3, 4]
        );

        // Mix cached and freshly emitted children as the host alternates
        // buffers. A cached sibling replaces only its slots in this frame.
        for (index, value) in [(0, 3), (1, 4), (0, 5), (1, 6)] {
            values[index].set(value);
            let output = runtime.render_shared(window).unwrap();
            let names = output
                .semantics
                .iter()
                .map(|node| node.name.clone())
                .collect::<Vec<_>>();
            assert_eq!(
                names,
                values
                    .iter()
                    .map(|value| Some(value.get().to_string()))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn widgets_that_any_container_only_moved_keep_their_painted_output() {
        use crate::{
            Application, ArrangeCtx, EventCtx, EventPhase, LayerOptions, MeasureCtx,
            PaintBoundaryMode, PaintCtx, Widget, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor,
            WindowBuilder,
        };
        use std::cell::Cell;
        use sui_core::{
            Color, Event, Point, PointerEvent, PointerEventKind, ScrollDelta, Size, Vector,
        };
        use sui_layout::Constraints;
        use sui_scene::{LayerCompositionMode, SceneCommand};

        struct Row {
            paints: Rc<Cell<usize>>,
            transformed: bool,
        }
        impl Widget for Row {
            fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
                c.clamp(Size::new(100.0, 20.0))
            }
            fn paint(&self, c: &mut PaintCtx) {
                self.paints.set(self.paints.get() + 1);
                if self.transformed {
                    c.push_transform(Transform::scale(1.0, 1.0));
                    c.fill_bounds(Color::BLACK);
                    c.pop_transform();
                } else {
                    c.fill_bounds(Color::WHITE);
                }
            }
        }
        /// Moves its rows up by the wheel's distance and arranges again.
        struct Scroller {
            rows: Vec<WidgetPod>,
            offset: f32,
            scrolls: bool,
        }
        impl Widget for Scroller {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn layer_options(&self) -> LayerOptions {
                LayerOptions {
                    paint_boundary: PaintBoundaryMode::Explicit,
                    composition_mode: if self.scrolls {
                        LayerCompositionMode::Scroll
                    } else {
                        LayerCompositionMode::Normal
                    },
                }
            }
            fn event(&mut self, c: &mut EventCtx, event: &Event) {
                if let Event::Pointer(pointer) = event
                    && let Some(ScrollDelta::Pixels(delta)) = pointer.scroll_delta
                    && c.phase() != EventPhase::Capture
                {
                    self.offset += delta.y;
                    c.request_arrange();
                }
            }
            fn measure(&mut self, c: &mut MeasureCtx, k: Constraints) -> Size {
                for row in &mut self.rows {
                    row.measure(c, k);
                }
                k.clamp(Size::new(100.0, 60.0))
            }
            fn arrange(&mut self, c: &mut ArrangeCtx, r: Rect) {
                for (i, row) in self.rows.iter_mut().enumerate() {
                    let y = r.y() + i as f32 * 20.0 - self.offset;
                    row.arrange(c, Rect::new(r.x(), y, 100.0, 20.0));
                }
            }
            fn paint(&self, c: &mut PaintCtx) {
                c.push_clip_rect(c.bounds());
                for row in &self.rows {
                    row.paint(c);
                }
                c.pop_clip();
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                for row in &self.rows {
                    v.visit(row);
                }
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                for row in &mut self.rows {
                    v.visit(row);
                }
            }
        }
        struct Root(WidgetPod);
        impl Widget for Root {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn measure(&mut self, c: &mut MeasureCtx, k: Constraints) -> Size {
                self.0.measure(c, k)
            }
            fn arrange(&mut self, c: &mut ArrangeCtx, r: Rect) {
                self.0.arrange(c, r);
            }
            fn paint(&self, c: &mut PaintCtx) {
                self.0.paint(c);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                v.visit(&self.0);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                v.visit(&mut self.0);
            }
        }

        let scroll_by = |scrolls: bool, distances: &[f32]| {
            let paints: Vec<_> = (0..3).map(|_| Rc::new(Cell::new(0))).collect();
            let rows = paints
                .iter()
                .enumerate()
                .map(|(i, paints)| {
                    WidgetPod::new(Row {
                        paints: paints.clone(),
                        // The last row draws under a transform.
                        transformed: i == 2,
                    })
                })
                .collect();
            let mut runtime = Application::new()
                .window(WindowBuilder::new().root(Root(WidgetPod::new(Scroller {
                    rows,
                    offset: 0.0,
                    scrolls,
                }))))
                .build()
                .unwrap();
            let window = runtime.window_ids()[0];
            let mut output = runtime.render(window).unwrap();
            for distance in distances {
                let mut wheel = PointerEvent::new(PointerEventKind::Scroll, Point::new(10.0, 10.0));
                wheel.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0.0, *distance)));
                runtime.handle_event(window, Event::Pointer(wheel)).unwrap();
                output = runtime.render(window).unwrap();
            }
            let mut tops = Vec::new();
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::FillRect { rect, .. } = command {
                    tops.push(rect.y());
                }
            });
            (paints.iter().map(|c| c.get()).collect::<Vec<_>>(), tops)
        };

        // Rows moved by whole pixels are drawn where they now stand without
        // painting again. A row that draws under a transform paints again.
        let (paints, tops) = scroll_by(true, &[8.0]);
        assert_eq!(paints, [1, 1, 2]);
        assert_eq!(tops, [-8.0, 12.0, 32.0]);
        // Each move starts from what the row painted, however often it moves.
        let (paints, tops) = scroll_by(true, &[8.0, 8.0, -4.0]);
        assert_eq!(paints, [1, 1, 4]);
        assert_eq!(tops, [-12.0, 8.0, 28.0]);
        // A move by part of a pixel paints again: a row may have snapped
        // what it drew to the pixel grid.
        let (paints, tops) = scroll_by(true, &[8.5]);
        assert_eq!(paints, [2, 2, 2]);
        assert_eq!(tops, [-8.5, 11.5, 31.5]);
        // Ordinary containers get the same translation reuse as scroll views.
        let (paints, tops) = scroll_by(false, &[8.0]);
        assert_eq!(paints, [1, 1, 2]);
        assert_eq!(tops, [-8.0, 12.0, 32.0]);
    }

    #[test]
    fn output_moves_by_whole_device_pixels_only() {
        let at = |x: f32, y: f32, width: f32| GeometryKey {
            bounds: Rect::new(x, y, width, 20.0),
            transform: Transform::IDENTITY,
        };
        let from = at(10.0, 30.0, 80.0);
        assert_eq!(
            whole_pixel_move(&from, &at(10.0, -90.0, 80.0), 1.0),
            Some(Vector::new(0.0, -120.0))
        );
        // Half a point is a whole pixel on a display that doubles them.
        assert_eq!(whole_pixel_move(&from, &at(10.0, 30.5, 80.0), 1.0), None);
        assert_eq!(
            whole_pixel_move(&from, &at(10.0, 30.5, 80.0), 2.0),
            Some(Vector::new(0.0, 0.5))
        );
        // A resize, or a transform, is more than a move.
        assert_eq!(whole_pixel_move(&from, &at(10.0, 40.0, 81.0), 1.0), None);
        let scaled = GeometryKey {
            transform: Transform::scale(2.0, 2.0),
            ..from
        };
        assert_eq!(whole_pixel_move(&scaled, &scaled, 1.0), None);
    }

    #[test]
    fn context_changes_and_missing_text_handles_cannot_reuse_output() {
        use sui_core::{Color, Point};
        use sui_text::{
            ShapedText, TextDocument, TextLayoutHandle, TextLayoutRequest, TextStyle, TextSystem,
        };
        let mut cache = OutputCache::default();
        let fonts = Arc::new(FontRegistry::new());
        let images = Arc::new(ImageRegistry::new());
        let key = GeometryKey {
            bounds: Rect::ZERO,
            transform: Transform::IDENTITY,
        };
        let id = WidgetId::new(99);
        cache.context(
            DpiInfo::default(),
            None,
            fonts.clone(),
            images.clone(),
            Some(crate::WindowRenderOptions::new(false, 1.0).into()),
        );
        let system = TextSystem::new();
        let layout = system
            .layout_document(
                TextLayoutRequest::new(TextDocument::from_plain_text(
                    "Cache",
                    TextStyle::new(Color::WHITE),
                )),
                &fonts,
            )
            .unwrap();
        let mut scene = Scene::new();
        scene.push(SceneCommand::DrawShapedText(ShapedText::from_layout(
            Point::ZERO,
            TextLayoutHandle::new(99),
            &layout,
        )));
        cache.put_paint(id, key, &scene, &[], None);
        assert!(cache.paint(id, key, &system).is_none());
        cache.put_semantics(
            id,
            key,
            &[SemanticsNode::new(
                id,
                sui_core::SemanticsRole::Text,
                Rect::ZERO,
            )],
            false,
        );
        assert!(cache.semantics(id, key).is_some());
        cache.context(
            DpiInfo::default(),
            Some(id),
            fonts.clone(),
            images.clone(),
            Some(crate::WindowRenderOptions::new(false, 1.0).into()),
        );
        assert!(cache.semantics(id, key).is_none());
        cache.put_semantics(id, key, &[], false);
        cache.context(
            DpiInfo::default(),
            Some(id),
            Arc::new(FontRegistry::new()),
            images,
            Some(crate::WindowRenderOptions::new(false, 1.0).into()),
        );
        assert_eq!(cache.semantics.bytes, 0);
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use crate::{
        Application, ArrangeCtx, MeasureCtx, PaintCtx, SemanticsCtx, Widget, WidgetPod,
        WidgetPodMutVisitor, WidgetPodVisitor, WindowBuilder,
    };
    use std::cell::Cell;
    use sui_core::{
        Color, InvalidationKind, InvalidationRequest, InvalidationTarget, SemanticsRole, Size,
    };
    use sui_layout::Constraints;
    use sui_reactive::Signal;

    #[derive(Default)]
    struct Calls {
        paint: Cell<usize>,
        semantics: Cell<usize>,
    }
    struct Leaf {
        value: Signal<usize>,
        calls: Rc<Calls>,
    }
    impl Widget for Leaf {
        fn measure(&mut self, _: &mut MeasureCtx, c: Constraints) -> Size {
            c.clamp(Size::new(30.0, 20.0))
        }
        fn paint(&self, c: &mut PaintCtx) {
            self.calls.paint.set(self.calls.paint.get() + 1);
            let value = c.observe(&self.value);
            c.fill_bounds(if value == 0 {
                Color::BLACK
            } else {
                Color::WHITE
            });
        }
        fn semantics(&self, c: &mut SemanticsCtx) {
            self.calls.semantics.set(self.calls.semantics.get() + 1);
            assert!(
                c.nodes().is_empty(),
                "a sibling's nodes leaked into this callback"
            );
            let mut node = SemanticsNode::new(c.widget_id(), SemanticsRole::Text, c.bounds());
            node.name = Some(c.observe(&self.value).to_string());
            c.push(node);
            assert_eq!(c.nodes().len(), 1);
        }
    }
    struct Parent {
        color: Signal<Color>,
        caption: Signal<usize>,
        calls: Rc<Calls>,
        children: Vec<WidgetPod>,
        observe_in_measure: bool,
    }
    impl Widget for Parent {
        fn measure(&mut self, c: &mut MeasureCtx, constraints: Constraints) -> Size {
            if self.observe_in_measure {
                c.observe_with(&self.color, InvalidationKind::Paint);
            }
            for child in &mut self.children {
                child.measure(c, Constraints::tight(Size::new(30.0, 20.0)));
            }
            constraints.clamp(Size::new(200.0, 40.0))
        }
        fn arrange(&mut self, c: &mut ArrangeCtx, bounds: Rect) {
            for (i, child) in self.children.iter_mut().enumerate() {
                child.arrange(
                    c,
                    Rect::new(bounds.x() + i as f32 * 35.0, bounds.y(), 30.0, 20.0),
                );
            }
        }
        fn paint(&self, c: &mut PaintCtx) {
            self.calls.paint.set(self.calls.paint.get() + 1);
            let color = c.observe(&self.color);
            c.fill_bounds(color);
            for child in &self.children {
                child.paint(c);
            }
        }
        fn semantics(&self, c: &mut SemanticsCtx) {
            self.calls.semantics.set(self.calls.semantics.get() + 1);
            let mut node =
                SemanticsNode::new(c.widget_id(), SemanticsRole::GenericContainer, c.bounds());
            node.name = Some(format!("parent {}", c.observe(&self.caption)));
            c.push(node);
            for child in &self.children {
                child.semantics(c);
            }
        }
        fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
            for child in &self.children {
                v.visit(child);
            }
        }
        fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
            for child in &mut self.children {
                v.visit(child);
            }
        }
    }

    struct MovingContainer {
        offset: Signal<f32>,
        content: crate::SingleChild,
        shared_origin: bool,
    }

    impl Widget for MovingContainer {
        fn measure(&mut self, ctx: &mut MeasureCtx, limits: Constraints) -> Size {
            self.content
                .measure(ctx, Constraints::tight(Size::new(200., 20.)));
            limits.clamp(Size::new(200., 80.))
        }
        fn arrange(&mut self, ctx: &mut ArrangeCtx, _: Rect) {
            let bounds = Rect::new(0., ctx.observe(&self.offset), 200., 20.);
            if self.shared_origin {
                self.content.child_mut().arrange_scroll_content(ctx, bounds);
            } else {
                self.content.arrange(ctx, bounds);
            }
        }
        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.push_clip_rect(Rect::new(0., 0., 200., 80.));
            self.content.paint(ctx);
            ctx.pop_clip();
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.content.semantics(ctx);
        }
        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.content.visit_children(visitor);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.content.visit_children_mut(visitor);
        }
    }

    fn group(children: Vec<WidgetPod>) -> Parent {
        Parent {
            color: Signal::new(Color::BLACK),
            caption: Signal::new(0),
            calls: Rc::default(),
            children,
            observe_in_measure: false,
        }
    }

    #[test]
    fn an_ordinary_widget_moves_without_an_opt_in() {
        let offset = Signal::new(0.);
        let calls = Rc::new(Calls::default());
        let mut app = Application::new()
            .window(WindowBuilder::new().root(MovingContainer {
                offset: offset.clone(),
                content: crate::SingleChild::new(Leaf {
                    value: Signal::new(1),
                    calls: calls.clone(),
                }),
                shared_origin: false,
            }))
            .build()
            .unwrap();
        let window = app.window_ids()[0];
        for (y, paints) in [(0., 1), (15., 1), (8., 1), (8.5, 2)] {
            offset.set(y);
            let frame = app.render(window).unwrap();
            assert_eq!(frame.semantics[0].bounds.y(), y);
            assert_eq!(calls.semantics.get(), 1);
            assert_eq!(calls.paint.get(), paints);
            let mut tops = Vec::new();
            frame.frame.scene.visit_commands(&mut |cmd| {
                if let SceneCommand::FillRect { rect, .. } = cmd {
                    tops.push(rect.y());
                }
            });
            assert_eq!(tops, [y]);
        }
    }

    #[test]
    fn untracked_getters_exclude_the_enclosing_output_only() {
        struct Reader(Rc<Cell<usize>>);
        impl Widget for Reader {
            fn paint(&self, ctx: &mut PaintCtx) {
                crate::mark_output_untracked();
                ctx.fill_rect(Rect::new(0., 0., self.0.get() as f32, 3.), Color::WHITE);
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                crate::mark_output_untracked();
                ctx.push_named(SemanticsRole::Text, &self.0.get().to_string(), &[]);
            }
        }
        let trigger = Signal::new(0);
        let read = Rc::new(Cell::new(1));
        let clean = Rc::new(Calls::default());
        let children = vec![
            WidgetPod::new(group(vec![WidgetPod::new(Reader(read.clone()))])),
            WidgetPod::new(Leaf {
                value: trigger.clone(),
                calls: Rc::default(),
            }),
            WidgetPod::new(Leaf {
                value: Signal::new(9),
                calls: clean.clone(),
            }),
        ];
        let mut app = Application::new()
            .window(WindowBuilder::new().root(group(children)))
            .build()
            .unwrap();
        let window = app.window_ids()[0];
        for n in 1..=3 {
            read.set(n);
            trigger.set(10 + n);
            let out = app.render(window).unwrap();
            assert!(
                out.semantics
                    .iter()
                    .any(|node| node.name == Some(n.to_string()))
            );
            let mut widths = Vec::new();
            out.frame.scene.visit_commands(&mut |cmd| {
                if let SceneCommand::FillRect { rect, .. } = cmd
                    && rect.height() == 3.
                {
                    widths.push(rect.width());
                }
            });
            assert_eq!(widths, [n as f32]);
            assert_eq!((clean.paint.get(), clean.semantics.get()), (1, 1));
        }
    }

    #[test]
    fn changing_a_clip_culls_cached_descendants_and_restores_their_current_output() {
        struct Clipper {
            width: Signal<f32>,
            child: WidgetPod,
        }
        impl Widget for Clipper {
            fn measure(&mut self, c: &mut MeasureCtx, limits: Constraints) -> Size {
                self.child.measure(c, limits)
            }
            fn arrange(&mut self, c: &mut ArrangeCtx, bounds: Rect) {
                self.child.arrange(c, bounds);
            }
            fn paint(&self, c: &mut PaintCtx) {
                let width = c.observe(&self.width);
                c.push_clip_rect(Rect::new(0., 0., width, 40.));
                self.child.paint(c);
                c.pop_clip();
            }
            fn semantics(&self, c: &mut SemanticsCtx) {
                self.child.semantics(c);
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                v.visit(&self.child);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                v.visit(&mut self.child);
            }
        }
        let last = Signal::new(1);
        let width = Signal::new(200.);
        let children = (0..4)
            .map(|i| {
                WidgetPod::new(Leaf {
                    calls: Rc::default(),
                    value: if i == 3 { last.clone() } else { Signal::new(0) },
                })
            })
            .collect();
        let group = group(children);
        let group_calls = group.calls.clone();
        let root = Clipper {
            width: width.clone(),
            child: WidgetPod::new(group),
        };
        let mut app = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let w = app.window_ids()[0];
        for (clip, value, count) in [
            (200., 1, 4),
            (118., 1, 4),
            (31., 1, 1),
            (31., 0, 1),
            (200., 0, 4),
        ] {
            if width.get() != clip {
                width.set(clip);
            }
            if last.get() != value {
                last.set(value);
            }
            let frame = app.render(w).unwrap();
            assert_eq!(
                frame.semantics.last().unwrap().name,
                Some(value.to_string())
            );
            let mut inks = Vec::new();
            frame.frame.scene.visit_commands(&mut |cmd| {
                if let SceneCommand::FillRect { rect, brush } = cmd
                    && rect.width() == 30.
                {
                    inks.push(brush.clone());
                }
            });
            assert_eq!(inks.len(), count);
            if clip == 118. {
                // The final child is clipped but still intersects. Keep
                // the entire group without invoking its callback again.
                assert_eq!(group_calls.paint.get(), 1);
            }
            if count == 4 {
                assert_eq!(
                    inks[3],
                    Brush::from(if value == 0 {
                        Color::BLACK
                    } else {
                        Color::WHITE
                    })
                );
            }
        }
    }

    #[test]
    fn position_dependent_descendant_updates_through_wrappers_and_layers() {
        struct Position {
            arranged: Rc<Cell<f32>>,
            calls: Rc<Calls>,
        }
        impl Widget for Position {
            fn depends_on_global_position(&self) -> bool {
                true
            }
            fn arrange(&mut self, _: &mut ArrangeCtx, bounds: Rect) {
                self.arranged.set(bounds.y());
            }
            fn paint(&self, c: &mut PaintCtx) {
                self.calls.paint.set(self.calls.paint.get() + 1);
                assert_eq!(c.bounds().y(), self.arranged.get());
                c.fill_rect(Rect::new(1., c.bounds().y() * 2., 7., 7.), Color::WHITE);
            }
            fn semantics(&self, c: &mut SemanticsCtx) {
                self.calls.semantics.set(self.calls.semantics.get() + 1);
                c.push_named(SemanticsRole::Text, &format!("at {}", c.bounds().y()), &[]);
            }
        }
        for (shared_origin, layered) in [(false, false), (true, false), (true, true)] {
            let y = Signal::new(0.);
            let arranged = Rc::new(Cell::new(-1.));
            let calls = Rc::new(Calls::default());
            let dependent = WidgetPod::new(Position {
                arranged: arranged.clone(),
                calls: calls.clone(),
            });
            let id = dependent.id();
            let content =
                crate::SingleChild::new(group(vec![WidgetPod::new(group(vec![dependent]))]));
            let root = MovingContainer {
                shared_origin,
                content: if layered {
                    content.with_paint_boundary()
                } else {
                    content
                },
                offset: y.clone(),
            };
            let mut app = Application::new()
                .window(WindowBuilder::new().root(root))
                .build()
                .unwrap();
            let w = app.window_ids()[0];
            for (i, offset) in [0., 10., 17.5, 3.].into_iter().enumerate() {
                y.set(offset);
                let frame = app.render(w).unwrap();
                let mut ink = Vec::new();
                frame.frame.scene.visit_commands(&mut |command| {
                    if let SceneCommand::FillRect { rect, .. } = command
                        && rect.width() == 7.
                    {
                        ink.push(rect.y());
                    }
                });
                assert_eq!(ink, [offset * 2.]);
                assert_eq!(arranged.get(), offset);
                let node = frame.semantics.iter().find(|n| n.id == id).unwrap();
                assert_eq!(node.name, Some(format!("at {offset}")));
                assert_eq!(node.bounds.y(), offset);
                assert_eq!((calls.paint.get(), calls.semantics.get()), (i + 1, i + 1));
            }
        }
    }

    #[test]
    fn offscreen_opt_out_reaches_nested_leaf_and_hidden_sibling_can_return() {
        struct Always(Rc<Cell<usize>>);
        impl Widget for Always {
            fn paint_when_offscreen(&self) -> bool {
                true
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                self.0.set(self.0.get() + 1);
                ctx.fill_rect(Rect::new(5., 5., 5., 5.), Color::WHITE);
            }
        }
        let y = Signal::new(200.);
        let value = Signal::new(1);
        let calls = Rc::new(Calls::default());
        let always = Rc::new(Cell::new(0));
        let leaf = WidgetPod::new(Leaf {
            value: value.clone(),
            calls: calls.clone(),
        });
        let id = leaf.id();
        let group = group(vec![
            leaf,
            WidgetPod::new(group(vec![WidgetPod::new(Always(always.clone()))])),
        ]);
        let mut app = Application::new()
            .window(WindowBuilder::new().root(MovingContainer {
                shared_origin: true,
                content: crate::SingleChild::new(group),
                offset: y.clone(),
            }))
            .build()
            .unwrap();
        let w = app.window_ids()[0];
        for (i, offset) in [200., 220., 0., 200., 0.].into_iter().enumerate() {
            y.set(offset);
            if i == 3 {
                value.set(2);
            }
            let frame = app.render(w).unwrap();
            let node = frame.semantics.iter().find(|n| n.id == id).unwrap();
            assert_eq!(node.bounds.y(), offset);
            assert_eq!(node.name.as_deref(), Some(if i >= 3 { "2" } else { "1" }));
            assert_eq!(always.get(), i + 1);
            assert_eq!(calls.paint.get(), [0, 0, 1, 1, 2][i]);
        }
    }

    #[test]
    fn named_children_replay_stops_at_a_miss_and_keeps_per_row_bounds() {
        struct Name(usize, Rc<Cell<usize>>);
        impl Widget for Name {
            fn semantics(&self, c: &mut SemanticsCtx) {
                self.1.set(self.1.get() + 1);
                c.push_named(SemanticsRole::Text, &self.0.to_string(), &[]);
            }
        }
        let count = Rc::new(Cell::new(0));
        let mut children = crate::WidgetChildren::new();
        for i in 0..32 {
            children.push(Name(i, count.clone()));
        }
        let cache = OutputCache::shared();
        let owner = WidgetId::new(2);
        let emit = |children: &crate::WidgetChildren| {
            let mut ctx =
                SemanticsCtx::new(sui_core::WindowId::new(791), owner, owner, Rect::ZERO, None);
            ctx.output_cache = OutputCache::semantics_scope(&cache);
            children.semantics(&mut ctx);
            ctx.into_nodes()
        };
        for (i, child) in children.as_mut_slice().iter_mut().enumerate() {
            child.set_bounds(Rect::new(0., i as f32 * 12., 100., 12.));
        }
        let first = emit(&children);
        assert_eq!(count.get(), 32);
        cache.borrow_mut().next_frame();
        cache
            .borrow_mut()
            .invalidate_known(&FxHashSet::default(), &[first[19].id].into_iter().collect());
        for (i, child) in children.as_mut_slice().iter_mut().enumerate() {
            child.set_bounds(Rect::new(
                0.,
                i as f32 * 12. - 1.25,
                if i == 25 { 110. } else { 100. },
                12.,
            ));
        }
        let moved = emit(&children);
        assert_eq!(count.get(), 34);
        for ((old, current), child) in first.iter().zip(&moved).zip(children.as_slice()) {
            assert_eq!(old.name, current.name);
            assert_eq!(current.bounds, child.bounds());
        }
        children.as_mut_slice()[17].set_inert(true);
        let next = emit(&children);
        assert_eq!(next.len(), 31);
        assert!(!next.iter().any(|n| n.id == first[17].id));
    }

    #[test]
    fn scroll_replays_only_anchored_nodes_and_preserves_live_invalidations() {
        use crate::{LayerOptions, SemanticsReuse};
        struct Row {
            index: usize,
            calls: Rc<Cell<usize>>,
            value: Signal<usize>,
        }
        impl Widget for Row {
            fn semantics_reuse(&self) -> SemanticsReuse {
                if self.index == 2 {
                    SemanticsReuse::Exact
                } else {
                    SemanticsReuse::WidgetBounds
                }
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                self.calls.set(self.calls.get() + 1);
                let bounds = ctx.bounds();
                let name = match self.index {
                    0 => ctx.observe(&self.value).to_string(),
                    2 => format!("y={}", bounds.y()),
                    _ => self.index.to_string(),
                };
                let node = ctx.push_named(SemanticsRole::Text, &name, &[]);
                if self.index == 1 {
                    node.state.disabled = true;
                    node.actions.push(SemanticsAction::Copy);
                }
                if self.index == 3 {
                    node.bounds = bounds.translate(Vector::new(1., 0.));
                }
            }
        }
        struct View {
            rows: Vec<WidgetPod>,
            offset: Signal<f32>,
            explicit: Rc<Cell<bool>>,
        }
        impl Widget for View {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn layer_options(&self) -> LayerOptions {
                LayerOptions {
                    composition_mode: sui_scene::LayerCompositionMode::Scroll,
                    ..Default::default()
                }
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, _: Rect) {
                let offset = ctx.observe(&self.offset);
                for (i, row) in self.rows.iter_mut().enumerate() {
                    row.arrange(ctx, Rect::new(0., i as f32 * 10. - offset, 30., 10.));
                }
                if self.explicit.get() {
                    ctx.request_semantics();
                }
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                for row in &self.rows {
                    row.semantics(ctx);
                }
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                for row in &self.rows {
                    v.visit(row);
                }
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                for row in &mut self.rows {
                    v.visit(row);
                }
            }
        }
        let offset = Signal::new(0.0);
        let value = Signal::new(0);
        let explicit = Rc::new(Cell::new(false));
        let calls: Vec<_> = (0..8).map(|_| Rc::new(Cell::new(0))).collect();
        let view = View {
            rows: calls
                .iter()
                .enumerate()
                .map(|(index, calls)| {
                    WidgetPod::new(Row {
                        index,
                        calls: calls.clone(),
                        value: value.clone(),
                    })
                })
                .collect(),
            offset: offset.clone(),
            explicit: explicit.clone(),
        };
        let mut rt = Application::new()
            .window(WindowBuilder::new().root(view))
            .build()
            .unwrap();
        let w = rt.window_ids()[0];
        let held = rt.render_shared(w).unwrap();
        for y in [2.25, -4.5, 1.125] {
            offset.set(y);
            let updated = rt.render_shared(w).unwrap();
            for (i, n) in updated.semantics.iter().enumerate() {
                assert_eq!(n.bounds.y(), i as f32 * 10. - y);
            }
            assert_eq!(updated.semantics[2].name, Some(format!("y={}", 20. - y)));
            assert_eq!(updated.semantics[3].bounds.x(), 1.);
            assert!(updated.semantics[1].state.disabled);
            assert_eq!(updated.semantics[1].actions, [SemanticsAction::Copy]);
        }
        assert_eq!(
            calls.iter().map(|c| c.get()).collect::<Vec<_>>(),
            [1, 1, 4, 4, 1, 1, 1, 1]
        );
        value.set(42);
        offset.set(2.0);
        let changed = rt.render_shared(w).unwrap();
        assert_eq!(changed.semantics[0].name.as_deref(), Some("42"));
        assert_eq!(calls[0].get(), 2);
        assert_eq!(calls[1].get(), 1);
        explicit.set(true);
        offset.set(3.0);
        rt.render_shared(w).unwrap();
        assert_eq!(calls[0].get(), 3);
        assert_eq!(calls[1].get(), 2);
        assert_eq!(held.semantics[0].name.as_deref(), Some("0"));
        assert_eq!(held.semantics[0].bounds.y(), 0.);
    }

    #[test]
    fn clipped_layer_repaint_forgets_hidden_ink_and_restores_visible_bounds() {
        struct Ink;
        const INK: Rect = Rect::new(2.0, 3.0, 7.0, 8.0);
        impl Widget for Ink {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                ctx.fill_rect(INK, Color::WHITE);
            }
        }
        struct View {
            clip: Signal<Rect>,
            child: WidgetPod,
        }
        impl Widget for View {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn layer_options(&self) -> crate::LayerOptions {
                crate::LayerOptions {
                    paint_boundary: crate::PaintBoundaryMode::Explicit,
                    ..Default::default()
                }
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, limits: Constraints) -> Size {
                self.child.measure(ctx, limits)
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
                self.child.arrange(ctx, bounds);
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                let clip = ctx.observe(&self.clip);
                ctx.push_clip_rect(clip);
                if ctx
                    .paint_viewport()
                    .unwrap()
                    .intersection(self.child.bounds())
                    .is_some()
                {
                    self.child.paint(ctx);
                }
                ctx.pop_clip();
            }
            fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
                v.visit(&self.child);
            }
            fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
                v.visit(&mut self.child);
            }
        }
        let bounds = Rect::new(0.0, 0.0, 30.0, 20.0);
        let clip = Signal::new(bounds);
        let child = WidgetPod::new(Ink);
        let id = child.id();
        let calls = Rc::new(Calls::default());
        let root = Parent {
            color: Signal::new(Color::BLACK),
            caption: Signal::new(0),
            calls: calls.clone(),
            children: vec![WidgetPod::new(View {
                clip: clip.clone(),
                child,
            })],
            observe_in_measure: false,
        };
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(root))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        for (visible, expected) in [(true, INK), (false, bounds), (true, INK)] {
            clip.set(if visible {
                bounds
            } else {
                Rect::new(50.0, 40.0, 5.0, 5.0)
            });
            runtime.render(window).unwrap();
            let graph = runtime.widget_graph(window).unwrap();
            let node = graph.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!(node.geometry.paint_bounds, expected);
            assert_eq!(
                calls.paint.get(),
                1,
                "only the clipped layer should repaint"
            );
        }
    }

    #[test]
    fn structural_updates_keep_siblings_unless_a_subtree_request_also_arrives() {
        struct List {
            revision: Signal<usize>,
            ordinary: bool,
            rows: Vec<WidgetPod>,
            version: usize,
        }
        impl Widget for List {
            fn supports_output_reuse(&self) -> bool {
                true
            }
            fn measure(&mut self, ctx: &mut MeasureCtx, limits: Constraints) -> Size {
                let revision = ctx.observe_structure(&self.revision);
                if self.ordinary {
                    ctx.observe(&self.revision);
                }
                if self.version != revision {
                    self.rows[0] = WidgetPod::new(Leaf {
                        value: Signal::new(revision),
                        calls: Rc::default(),
                    });
                    self.version = revision;
                }
                for row in &mut self.rows {
                    row.measure(ctx, limits);
                }
                limits.clamp(Size::new(100.0, 100.0))
            }
            fn arrange(&mut self, ctx: &mut ArrangeCtx, _: Rect) {
                for (i, row) in self.rows.iter_mut().enumerate() {
                    row.arrange(ctx, Rect::new(0.0, i as f32 * 20.0, 30.0, 20.0));
                }
            }
            fn paint(&self, ctx: &mut PaintCtx) {
                for row in &self.rows {
                    row.paint(ctx);
                }
            }
            fn semantics(&self, ctx: &mut SemanticsCtx) {
                for row in &self.rows {
                    row.semantics(ctx);
                }
            }
            fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
                for row in &self.rows {
                    visitor.visit(row);
                }
            }
            fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
                for row in &mut self.rows {
                    visitor.visit(row);
                }
            }
        }
        for ordinary in [false, true] {
            let revision = Signal::new(0);
            let value = Signal::new(0);
            let calls = Rc::new(Calls::default());
            let mut runtime = Application::new()
                .window(
                    WindowBuilder::new().root(List {
                        revision: revision.clone(),
                        version: 0,
                        ordinary,
                        rows: (0..5)
                            .map(|_| {
                                WidgetPod::new(Leaf {
                                    value: value.clone(),
                                    calls: calls.clone(),
                                })
                            })
                            .collect(),
                    }),
                )
                .build()
                .unwrap();
            let window = runtime.window_ids()[0];
            let first = runtime.render(window).unwrap();
            revision.set(1);
            let next = runtime.render(window).unwrap();
            assert_ne!(first.semantics[0].id, next.semantics[0].id);
            assert_eq!(next.semantics[0].name.as_deref(), Some("1"));
            assert_eq!(next.semantics[1..], first.semantics[1..]);
            let count = if ordinary { 9 } else { 5 };
            assert_eq!((calls.paint.get(), calls.semantics.get()), (count, count));

            // A simultaneous content edit must still reach retained rows.
            revision.set(2);
            value.set(3);
            let edited = runtime.render(window).unwrap();
            assert!(
                edited.semantics[1..]
                    .iter()
                    .all(|n| n.name.as_deref() == Some("3"))
            );
            assert_eq!(
                (calls.paint.get(), calls.semantics.get()),
                (count + 4, count + 4)
            );
        }
    }

    #[test]
    fn parent_output_changes_preserve_children_and_independent_phases() {
        let color = Signal::new(Color::BLACK);
        let caption = Signal::new(0usize);
        let value = Signal::new(0usize);
        let calls = Rc::new(Calls::default());
        let child_calls: Vec<_> = (0..5).map(|_| Rc::new(Calls::default())).collect();
        let children = child_calls
            .iter()
            .map(|calls| {
                WidgetPod::new(Leaf {
                    value: value.clone(),
                    calls: calls.clone(),
                })
            })
            .collect();
        let mut runtime = Application::new()
            .window(WindowBuilder::new().root(Parent {
                color: color.clone(),
                caption: caption.clone(),
                calls: calls.clone(),
                children,
                observe_in_measure: false,
            }))
            .build()
            .unwrap();
        let window = runtime.window_ids()[0];
        runtime.render(window).unwrap();
        color.set(Color::WHITE);
        runtime.render(window).unwrap();
        assert_eq!((calls.paint.get(), calls.semantics.get()), (2, 1));
        assert!(
            child_calls
                .iter()
                .all(|calls| calls.paint.get() == 1 && calls.semantics.get() == 1)
        );
        caption.set(1);
        let partial = runtime.render(window).unwrap();
        assert_eq!(partial.semantics.len(), 1 + child_calls.len());
        assert!(partial.semantics[1..].iter().all(|child| {
            child.parent == Some(partial.semantics[0].id) && child.name.as_deref() == Some("0")
        }));
        assert!(
            partial
                .semantics
                .iter()
                .any(|n| n.name.as_deref() == Some("parent 1"))
        );
        assert_eq!((calls.paint.get(), calls.semantics.get()), (2, 2));
        assert!(
            child_calls
                .iter()
                .all(|calls| calls.paint.get() == 1 && calls.semantics.get() == 1)
        );
        // Retained descendants keep their own subscriptions alive.
        value.set(1);
        let updated = runtime.render(window).unwrap();
        assert!(
            child_calls
                .iter()
                .all(|calls| calls.paint.get() == 2 && calls.semantics.get() == 2)
        );
        let state = runtime.window_mut(window).unwrap();
        for kind in [InvalidationKind::Paint, InvalidationKind::Semantics] {
            state.pending_invalidations.push(InvalidationRequest::new(
                InvalidationTarget::Widget(state.root.id()),
                kind,
            ));
            state.schedule.mark(kind);
        }
        let full = runtime.render(window).unwrap();
        assert_eq!(updated.frame.scene, full.frame.scene);
        assert_eq!(updated.semantics, full.semantics);
        assert!(
            child_calls
                .iter()
                .all(|calls| calls.paint.get() == 3 && calls.semantics.get() == 3)
        );
        // Older returned frames remain immutable after replacement/reuse.
        assert!(
            partial
                .semantics
                .iter()
                .any(|n| n.name.as_deref() == Some("0"))
        );
    }

    #[test]
    fn explicit_requests_and_cross_phase_observers_keep_subtree_behavior() {
        for observe_in_measure in [false, true] {
            let color = Signal::new(Color::BLACK);
            let child_calls = Rc::new(Calls::default());
            let children = (0..5)
                .map(|_| {
                    WidgetPod::new(Leaf {
                        value: Signal::new(0),
                        calls: child_calls.clone(),
                    })
                })
                .collect();
            let mut runtime = Application::new()
                .window(WindowBuilder::new().root(Parent {
                    color: color.clone(),
                    caption: Signal::new(0),
                    calls: Rc::new(Calls::default()),
                    children,
                    observe_in_measure,
                }))
                .build()
                .unwrap();
            let window = runtime.window_ids()[0];
            runtime.render(window).unwrap();
            color.set(Color::WHITE);
            if !observe_in_measure {
                let state = runtime.window_mut(window).unwrap();
                state.pending_invalidations.push(InvalidationRequest::new(
                    InvalidationTarget::Widget(state.root.id()),
                    InvalidationKind::Paint,
                ));
                state.schedule.mark(InvalidationKind::Paint);
            }
            runtime.render(window).unwrap();
            assert_eq!(child_calls.paint.get(), 10);
            assert_eq!(child_calls.semantics.get(), 5);
        }
    }
}
