use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use sui_core::{
    CursorIcon, Event, ImageHandle, InvalidationKind, InvalidationRequest, InvalidationTarget,
    KeyState, Path, Point, PointerButton, PointerEvent, PointerEventKind, PointerKind, Rect,
    ScrollDelta, SemanticsAction, SemanticsActionRequest, SemanticsNode, SemanticsRole,
    SemanticsValue, Size, TimerToken, Vector, WakeEvent, WidgetId,
};
use sui_layout::Constraints;
use sui_reactive::Signal;
use sui_runtime::{
    ArrangeCtx, Command, EventCtx, EventPhase, MeasureCtx, PaintCtx, SemanticsCtx, Widget,
    WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor,
};
use sui_text::{
    FontRegistry, FontStyle, FontWeight, PersistentTextLayout, TextAlign, TextDocument,
    TextLayoutRequest, TextParagraph, TextSpan, TextStyle,
};

use super::style::{RichDocumentStyle, text_style_for_token};
use super::{
    BasicSyntaxHighlighter, RichBlockId, RichDocumentBlock, RichDocumentBlockKind,
    RichDocumentModel, RichDocumentSpan, RichDocumentStatus, RichInlineImage, RichInlineKind,
    RichListItem, RichSyntaxHighlighter, RichSyntaxSpan, RichSyntaxTokenKind, RichTable,
    RichTableAlignment, RichTableCell,
};
use crate::containers::TOUCH_SCROLL_DRAG_THRESHOLD;
use crate::frame::{draw_control_shape, stroke_border};
use crate::{DefaultTheme, TextCommand, WidgetTheme};

const TEXT_INSET: f32 = 2.0;
const QUOTE_INSET: f32 = 14.0;
const CODE_INSET: f32 = 10.0;
const CODE_HEADER_HEIGHT: f32 = 30.0;
/// Space between a list item's marker and its text.
const LIST_MARKER_GAP: f32 = 8.0;
/// How many body-text sizes wide a column stays however little room there
/// is. A table whose columns cannot all be that wide is wider than its block
/// and scrolls sideways.
const TABLE_COLUMN_FLOOR_EMS: f32 = 6.0;
/// The copy control in a code block's header.
const CODE_COPY_WIDTH: f32 = 60.0;
const CODE_COPY_INSET: f32 = 4.0;
/// How long the copy control says that it copied.
const CODE_COPIED_SECONDS: f64 = 1.6;
const STRUCTURED_INSET: f32 = 10.0;
const SYNTHETIC_RICH_DOCUMENT_TAG: u64 = 0x2d << 46;
static NEXT_SYNTHETIC_ID: AtomicU64 = AtomicU64::new(1);

type Renderer = Rc<dyn Fn(RichDocumentRenderContext) -> WidgetPod>;
// Shared with block views, which pass their event context on.
type StringAction = Rc<RefCell<Box<dyn FnMut(&mut EventCtx, &str)>>>;
type BlockAction = Rc<RefCell<Box<dyn FnMut(&mut EventCtx, RichBlockId)>>>;
type ImageResolver = Rc<dyn Fn(&RichInlineImage) -> Option<ImageHandle>>;
type StyleSource = Rc<dyn Fn(DefaultTheme) -> RichDocumentStyle>;
// A restyled view keeps its mounted blocks and their selection and scroll state.
type SharedHighlighter = Rc<RefCell<Rc<dyn RichSyntaxHighlighter>>>;

/// Context passed to an application-defined rich-document block renderer.
///
/// The `block` signal preserves the renderer widget's identity while the
/// structured payload changes. Observe it with the relevant widget context
/// (`ctx.observe` or `ctx.observe_with`) to declare invalidation dependencies.
#[derive(Clone)]
pub struct RichDocumentRenderContext {
    pub block: Signal<RichDocumentBlock>,
    pub state: RichDocumentViewState,
    pub theme: DefaultTheme,
    /// The typography and spacing of the document the block is part of, for
    /// a renderer that sets text to match the blocks around it.
    pub style: RichDocumentStyle,
}

/// Registry of block renderers keyed by architecture-neutral names.
///
/// Markdown blocks use built-in renderers. Applications typically register
/// extension keys such as `extension:tool-call`, `extension:diff`, or
/// `extension:operation-log` without coupling SUI to a chat schema.
#[derive(Clone, Default)]
pub struct RichDocumentRendererRegistry {
    renderers: Rc<RefCell<HashMap<String, Renderer>>>,
}

impl RichDocumentRendererRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F, W>(&self, key: impl Into<String>, renderer: F)
    where
        F: Fn(RichDocumentRenderContext) -> W + 'static,
        W: Widget + 'static,
    {
        self.renderers.borrow_mut().insert(
            key.into(),
            Rc::new(move |context| WidgetPod::new(renderer(context))),
        );
    }

    pub fn unregister(&self, key: &str) -> bool {
        self.renderers.borrow_mut().remove(key).is_some()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.renderers.borrow().contains_key(key)
    }

    fn renderer(&self, key: &str) -> Option<Renderer> {
        self.renderers.borrow().get(key).cloned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DocumentPoint {
    block: RichBlockId,
    offset: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PressedInline {
    Link(String),
    Image(String),
}

#[derive(Debug, Default)]
struct DocumentSelection {
    anchor: Option<DocumentPoint>,
    focus: Option<DocumentPoint>,
    positions: HashMap<RichBlockId, usize>,
    selected_text: String,
}

#[derive(Default)]
struct ViewStateInner {
    selection: DocumentSelection,
    expanded: HashMap<RichBlockId, bool>,
}

/// Shareable retained state for a [`RichDocumentView`].
///
/// The state owns document-spanning selection and expansion state separately
/// from Markdown content, so structural streaming updates do not reset either.
#[derive(Clone)]
pub struct RichDocumentViewState {
    inner: Rc<RefCell<ViewStateInner>>,
    revision: Signal<u64>,
}

impl RichDocumentViewState {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(ViewStateInner::default())),
            revision: Signal::named("RichDocumentViewState", 0),
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let text = self.inner.borrow().selection.selected_text.clone();
        (!text.is_empty()).then_some(text)
    }

    pub fn clear_selection(&self) -> bool {
        let changed = {
            let mut inner = self.inner.borrow_mut();
            let changed = inner.selection.anchor.is_some()
                || inner.selection.focus.is_some()
                || !inner.selection.selected_text.is_empty();
            inner.selection.anchor = None;
            inner.selection.focus = None;
            inner.selection.selected_text.clear();
            changed
        };
        if changed {
            self.bump_revision();
        }
        changed
    }

    pub fn is_expanded(&self, block: RichBlockId) -> bool {
        self.inner
            .borrow()
            .expanded
            .get(&block)
            .copied()
            .unwrap_or(false)
    }

    pub fn set_expanded(&self, block: RichBlockId, expanded: bool) -> bool {
        let changed = self.inner.borrow_mut().expanded.insert(block, expanded) != Some(expanded);
        if changed {
            self.bump_revision();
        }
        changed
    }

    pub fn toggle_expanded(&self, block: RichBlockId) -> bool {
        let expanded = !self.is_expanded(block);
        self.set_expanded(block, expanded);
        expanded
    }

    fn bump_revision(&self) {
        let next = self.revision.get().wrapping_add(1);
        let _ = self.revision.set(next);
    }

    fn set_order(&self, blocks: &[RetainedBlock]) {
        let mut inner = self.inner.borrow_mut();
        // Index the order once so painting a selection never has to scan
        // every block for each of its endpoints.
        let positions: HashMap<_, _> = blocks
            .iter()
            .enumerate()
            .map(|(i, block)| (block.id, i))
            .collect();
        inner.expanded.retain(|id, _| positions.contains_key(id));
        let selection = &mut inner.selection;
        if [selection.anchor, selection.focus]
            .into_iter()
            .flatten()
            .any(|point| !positions.contains_key(&point.block))
        {
            selection.anchor = None;
            selection.focus = None;
            selection.selected_text.clear();
        }
        selection.positions = positions;
    }

    fn endpoints(&self) -> (Option<DocumentPoint>, Option<DocumentPoint>) {
        let inner = self.inner.borrow();
        (inner.selection.anchor, inner.selection.focus)
    }

    fn set_selection(&self, anchor: DocumentPoint, focus: DocumentPoint, text: String) {
        let mut inner = self.inner.borrow_mut();
        if inner.selection.anchor == Some(anchor)
            && inner.selection.focus == Some(focus)
            && inner.selection.selected_text == text
        {
            return;
        }
        inner.selection.anchor = Some(anchor);
        inner.selection.focus = Some(focus);
        inner.selection.selected_text = text;
        drop(inner);
        self.bump_revision();
    }
}

impl Default for RichDocumentViewState {
    fn default() -> Self {
        Self::new()
    }
}

/// A part of a block's text that has a layout of its own: a table has one
/// for each cell. Every other block has its whole text in one layout.
#[derive(Clone)]
struct TextPiece {
    /// The part of the block's text that the piece holds.
    range: Range<usize>,
    /// The area the piece answers the pointer for and where its layout
    /// starts, both measured from where the block's text starts.
    area: Rect,
    origin: Point,
    layout: PersistentTextLayout,
}

impl TextPiece {
    /// How far `point` is from the piece, up or down before sideways, so
    /// that a point beside a row of pieces belongs to that row.
    fn distance(&self, point: Point) -> (f32, f32) {
        let outside = |value: f32, start: f32, end: f32| (start - value).max(value - end).max(0.0);
        (
            outside(point.y, self.area.y(), self.area.max_y()),
            outside(point.x, self.area.x(), self.area.max_x()),
        )
    }
}

#[derive(Clone)]
struct BlockTextHandle {
    block: RichBlockId,
    /// Hit geometry is local to the block. Scrolling can move its pod
    /// without running the block's arrange callback again.
    bounds: Rect,
    /// Where the text starts before it scrolls sideways.
    origin: Point,
    layout: Option<PersistentTextLayout>,
    /// The layouts of a table's cells, which stand in for `layout`.
    pieces: Vec<TextPiece>,
    text: String,
    /// What a list draws beside its text instead of in it: each item's
    /// marker, with where the item starts in `text`.
    prefixes: Vec<(usize, String)>,
    /// How far a code block's text has scrolled sideways, shared so the
    /// document's touch pans and hit tests see what the block draws.
    horizontal_offset: f32,
    max_horizontal_offset: f32,
    /// The revision the highlighter had when a code block last asked it,
    /// shared so the view can tell that the highlighter has a newer one.
    highlighted: Option<u64>,
}

impl BlockTextHandle {
    fn new(block: RichBlockId) -> Self {
        Self {
            block,
            bounds: Rect::ZERO,
            origin: Point::ZERO,
            layout: None,
            pieces: Vec::new(),
            text: String::new(),
            prefixes: Vec::new(),
            horizontal_offset: 0.0,
            max_horizontal_offset: 0.0,
            highlighted: None,
        }
    }

    /// The text of `range` as a selection copies it. A selection that
    /// reaches past one list item gives each item it enters at its start
    /// that item's marker; one inside a single item is the item's own text.
    /// `from_above` tells that the selection began in an earlier block.
    fn selected_text(&self, range: Range<usize>, from_above: bool) -> Option<String> {
        let part = self.text.get(range.clone())?;
        let crosses_items = from_above
            || range == (0..self.text.len())
            || self
                .prefixes
                .iter()
                .any(|(offset, _)| *offset > range.start && *offset < range.end);
        if !crosses_items {
            return Some(part.to_string());
        }
        let mut text = String::with_capacity(part.len());
        let mut cursor = range.start;
        for (offset, prefix) in &self.prefixes {
            if *offset < range.start || *offset >= range.end {
                continue;
            }
            text.push_str(self.text.get(cursor..*offset)?);
            text.push_str(prefix);
            cursor = *offset;
        }
        text.push_str(self.text.get(cursor..range.end)?);
        Some(text)
    }

    fn point(&self, point: Point, strict: bool) -> Option<DocumentPoint> {
        if strict && !self.bounds.contains(point) {
            return None;
        }
        let local = Point::new(
            point.x - self.origin.x + self.horizontal_offset,
            point.y - self.origin.y,
        );
        if !self.pieces.is_empty() {
            // The piece under the point, or the one nearest to it.
            let piece = self.pieces.iter().min_by(|a, b| {
                a.distance(local)
                    .partial_cmp(&b.distance(local))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?;
            let cursor = piece.layout.hit_test_point(Point::new(
                local.x - piece.origin.x,
                local.y - piece.origin.y,
            ));
            return Some(DocumentPoint {
                block: self.block,
                offset: piece.range.start + cursor.utf8_offset.min(piece.range.len()),
            });
        }
        let layout = self.layout.as_ref()?;
        let cursor = layout.hit_test_point(local);
        Some(DocumentPoint {
            block: self.block,
            offset: cursor.utf8_offset.min(self.text.len()),
        })
    }

    /// Whether the block has text a pointer can land in.
    fn has_text(&self) -> bool {
        self.layout.is_some() || !self.pieces.is_empty()
    }

    /// Scrolls the text sideways by `delta`, as far as it overflows,
    /// reporting whether it moved.
    fn scroll_horizontally(&mut self, delta: f32) -> bool {
        let next = (self.horizontal_offset + delta).clamp(0.0, self.max_horizontal_offset);
        if (next - self.horizontal_offset).abs() <= f32::EPSILON {
            return false;
        }
        self.horizontal_offset = next;
        true
    }
}

/// A touch that went down on a code block whose text overflows sideways.
/// Once it moves mostly sideways it pans the code; moving any other way
/// leaves it to select text or scroll an enclosing view, as before.
#[derive(Clone, Copy)]
struct CodePan {
    pointer_id: u64,
    block: RichBlockId,
    start: Point,
    /// Where the touch was at its last move, once it pans.
    last: Option<Point>,
}

struct BlockInput {
    id: RichBlockId,
    key: String,
    heading: Option<u8>,
    bounded_paint: bool,
    signal: Signal<RichDocumentBlock>,
}

// These built-in renderers clip their text, images, selection and
// decorations to the block. Lists and code headers, for example, can
// draw labels outside that clip. Image resolvers can run application code.
fn bounded_paint(kind: &RichDocumentBlockKind, resolves_images: bool) -> bool {
    match kind {
        RichDocumentBlockKind::Paragraph { spans }
        | RichDocumentBlockKind::Heading { spans, .. }
        | RichDocumentBlockKind::BlockQuote { spans, .. } => {
            !resolves_images
                || !spans
                    .iter()
                    .any(|s| matches!(s.kind, RichInlineKind::Image(_)))
        }
        RichDocumentBlockKind::Table(_) => !resolves_images,
        RichDocumentBlockKind::ThematicBreak => true,
        _ => false,
    }
}

struct RetainedBlock {
    id: RichBlockId,
    gap_before: f32,
    measured_height: f32,
    custom: bool,
    /// Whether the block is code that the view's highlighter colours.
    highlighted: bool,
    key: String,
    value: Signal<RichDocumentBlock>,
    pod: WidgetPod,
    text: Rc<RefCell<BlockTextHandle>>,
}

impl RetainedBlock {
    fn matches(&self, input: &BlockInput) -> bool {
        // A removed block may return with its old ID and a new observable.
        self.id == input.id
            && self.key == input.key
            && self.value.source_id() == input.signal.source_id()
    }

    fn local_point(&self, point: Point) -> Point {
        Point::ZERO + (point - self.pod.bounds().origin)
    }
}

/// Retained, selectable, incrementally updating rich-document widget.
pub struct RichDocumentView {
    model: RichDocumentModel,
    state: RichDocumentViewState,
    registry: RichDocumentRendererRegistry,
    theme: WidgetTheme,
    /// The theme the blocks were built with. They share it: a theme is
    /// several kilobytes, and a document can have thousands of blocks.
    block_theme: Rc<DefaultTheme>,
    /// What makes the document's style from its theme, and the style made.
    style_source: Option<StyleSource>,
    style: Rc<RichDocumentStyle>,
    highlighter: SharedHighlighter,
    // Every traversal uses document order. Only a structural edit needs
    // to look up retained blocks by ID while reconciling the changed tail.
    blocks: Vec<RetainedBlock>,
    synced_revision: Option<u64>,
    viewport_paint: bool,
    ordered_bounds: bool,
    /// Sorted indices of blocks that must paint even outside the viewport.
    always_paint: Vec<usize>,
    dragging: bool,
    drag_anchor: Option<DocumentPoint>,
    pressed_inline: Option<(RichBlockId, PressedInline)>,
    code_pan: Option<CodePan>,
    on_link: Option<StringAction>,
    on_image: Option<StringAction>,
    image_resolver: Option<ImageResolver>,
    on_attachment: Option<BlockAction>,
}

impl RichDocumentView {
    pub fn new(model: RichDocumentModel) -> Self {
        Self {
            model,
            state: RichDocumentViewState::new(),
            registry: RichDocumentRendererRegistry::new(),
            theme: WidgetTheme::default(),
            block_theme: Rc::new(DefaultTheme::default()),
            style_source: None,
            style: Rc::new(RichDocumentStyle::article(DefaultTheme::default())),
            highlighter: Rc::new(RefCell::new(Rc::new(BasicSyntaxHighlighter))),
            blocks: Vec::new(),
            synced_revision: None,
            viewport_paint: true,
            ordered_bounds: false,
            always_paint: Vec::new(),
            dragging: false,
            drag_anchor: None,
            pressed_inline: None,
            code_pan: None,
            on_link: None,
            on_image: None,
            image_resolver: None,
            on_attachment: None,
        }
    }

    pub fn state(mut self, state: RichDocumentViewState) -> Self {
        self.state = state;
        self
    }

    pub fn renderer_registry(mut self, registry: RichDocumentRendererRegistry) -> Self {
        self.registry = registry;
        self
    }

    /// Omit block draws outside the window viewport or a tighter clip
    /// supplied by an enclosing widget such as a `ScrollView`. Enabled by
    /// default. Pass false to keep all offscreen commands in the scene.
    ///
    /// Layout, text selection and accessibility still cover the complete
    /// document. Custom renderers and image resolvers continue to run.
    pub fn viewport_paint(mut self, enabled: bool) -> Self {
        if self.viewport_paint != enabled {
            self.viewport_paint = enabled;
            self.synced_revision = None;
            self.ordered_bounds = false;
        }
        self
    }

    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    /// Set the document's typography and spacing, made from the view's
    /// theme. The view asks for the style whenever it lays the document
    /// out, so the style follows a theme that changes.
    ///
    /// Pass a preset such as [`RichDocumentStyle::compact`], or a closure
    /// that starts from one and changes what should differ. A view that is
    /// given no style sets its document as [`RichDocumentStyle::article`].
    pub fn style<F>(mut self, style: F) -> Self
    where
        F: Fn(DefaultTheme) -> RichDocumentStyle + 'static,
    {
        self.style_source = Some(Rc::new(style));
        self
    }

    /// Set the highlighter for code blocks, including code already on screen.
    /// A retained view uses the replacement the next time it is measured.
    pub fn syntax_highlighter<H>(self, highlighter: H) -> Self
    where
        H: RichSyntaxHighlighter + 'static,
    {
        self.highlighter.replace(Rc::new(highlighter));
        // Revisions are local to one highlighter. Even two revisions of zero
        // can produce different spans when the highlighter itself changes.
        for block in &self.blocks {
            if block.highlighted {
                block.text.borrow_mut().highlighted = None;
            }
        }
        self
    }

    pub fn on_link<F>(mut self, mut callback: F) -> Self
    where
        F: FnMut(&str) + 'static,
    {
        self.on_link = Some(Rc::new(RefCell::new(Box::new(
            move |_: &mut EventCtx, value: &str| callback(value),
        ))));
        self
    }

    /// [`Self::on_link`], with the event context first. Setting either
    /// replaces the other.
    pub fn on_link_with_ctx<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut EventCtx, &str) + 'static,
    {
        self.on_link = Some(Rc::new(RefCell::new(Box::new(callback))));
        self
    }

    pub fn on_image<F>(mut self, mut callback: F) -> Self
    where
        F: FnMut(&str) + 'static,
    {
        self.on_image = Some(Rc::new(RefCell::new(Box::new(
            move |_: &mut EventCtx, value: &str| callback(value),
        ))));
        self
    }

    /// [`Self::on_image`], with the event context first. Setting either
    /// replaces the other.
    pub fn on_image_with_ctx<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut EventCtx, &str) + 'static,
    {
        self.on_image = Some(Rc::new(RefCell::new(Box::new(callback))));
        self
    }

    /// Resolve Markdown image sources to images registered with the runtime.
    ///
    /// Until a source resolves, the default renderer keeps the image's alt
    /// text as an inline placeholder with full image semantics.
    pub fn image_resolver<F>(mut self, resolver: F) -> Self
    where
        F: Fn(&RichInlineImage) -> Option<ImageHandle> + 'static,
    {
        self.image_resolver = Some(Rc::new(resolver));
        self
    }

    pub fn on_attachment<F>(mut self, mut callback: F) -> Self
    where
        F: FnMut(RichBlockId) + 'static,
    {
        self.on_attachment = Some(Rc::new(RefCell::new(Box::new(
            move |_: &mut EventCtx, value: RichBlockId| callback(value),
        ))));
        self
    }

    /// [`Self::on_attachment`], with the event context first. Setting either
    /// replaces the other.
    pub fn on_attachment_with_ctx<F>(mut self, callback: F) -> Self
    where
        F: FnMut(&mut EventCtx, RichBlockId) + 'static,
    {
        self.on_attachment = Some(Rc::new(RefCell::new(Box::new(callback))));
        self
    }

    pub fn model(&self) -> &RichDocumentModel {
        &self.model
    }

    pub fn view_state(&self) -> &RichDocumentViewState {
        &self.state
    }

    // Snapshot order and signal identities together. The lock must be released
    // before calling any application-defined renderer.
    fn block_inputs(&self) -> Option<(u64, usize, Vec<BlockInput>)> {
        let inner = self.model.lock_inner();
        if self.synced_revision == Some(inner.revision) {
            return None;
        }
        // A view that skipped revisions cannot rely on the latest edit's prefix.
        let prefix = if inner.last_update.append_only
            && self.synced_revision == Some(inner.revision.wrapping_sub(1))
        {
            inner.last_update.reused_prefix_blocks
        } else {
            0
        };
        let blocks = inner
            .segments
            .iter()
            .flat_map(super::RichDocumentSegment::blocks)
            .skip(prefix)
            .map(|block| BlockInput {
                id: block.id,
                key: block.renderer_key(),
                heading: match &block.kind {
                    RichDocumentBlockKind::Heading { level, .. } => Some(*level),
                    _ => None,
                },
                bounded_paint: self.viewport_paint
                    && bounded_paint(&block.kind, self.image_resolver.is_some()),
                signal: inner.block_signals[&block.id].clone(),
            })
            .collect();
        Some((inner.revision, prefix, blocks))
    }

    fn sync_blocks(&mut self) {
        let theme = self.theme.get();
        let style = match &self.style_source {
            Some(source) => source(theme),
            None => RichDocumentStyle::article(theme),
        };
        if theme != *self.block_theme || style != *self.style {
            // Blocks are built for one theme and style: start them over.
            self.block_theme = Rc::new(theme);
            self.style = Rc::new(style);
            self.blocks.clear();
            self.synced_revision = None;
        }
        let Some((revision, prefix, blocks)) = self.block_inputs() else {
            return;
        };
        let new_len = prefix + blocks.len();
        let order_changed = self.synced_revision.is_none()
            || self.blocks[prefix..]
                .iter()
                .map(|block| block.id)
                .ne(blocks.iter().map(|block| block.id));
        self.blocks
            .reserve(new_len.saturating_sub(self.blocks.len()));
        self.always_paint
            .truncate(self.always_paint.partition_point(|&i| i < prefix));
        // Appending normally updates the last block in place. Only detach
        // the old suffix once an identity or renderer actually changes.
        let mut detached = HashMap::new();
        for (index, input) in (prefix..).zip(blocks) {
            let bounded = input.bounded_paint;
            let gap = if index == 0 {
                0.0
            } else {
                self.style.block_gap.max(0.0)
                    + input
                        .heading
                        .map_or(0.0, |level| self.style.heading(level).space_above.max(0.0))
            };
            if index < self.blocks.len() && !self.blocks[index].matches(&input) {
                detached.extend(self.blocks.drain(index..).map(|block| (block.id, block)));
            }
            if index == self.blocks.len() {
                let block = detached
                    .remove(&input.id)
                    .filter(|block| block.matches(&input))
                    .unwrap_or_else(|| self.build_block(input));
                self.blocks.push(block);
            }
            self.blocks[index].gap_before = gap;
            if self.viewport_paint && (!bounded || self.blocks[index].custom) {
                self.always_paint.push(index);
            }
        }
        self.blocks.truncate(new_len);
        if order_changed {
            self.state.set_order(&self.blocks);
        }
        self.synced_revision = Some(revision);
    }

    fn build_block(&self, input: BlockInput) -> RetainedBlock {
        let BlockInput {
            id, key, signal, ..
        } = input;
        let text = Rc::new(RefCell::new(BlockTextHandle::new(id)));
        let renderer = self.registry.renderer(&key);
        let custom = renderer.is_some();
        let highlighted = !custom && key == "code-block";
        let pod = if let Some(renderer) = renderer {
            renderer(RichDocumentRenderContext {
                block: signal.clone(),
                state: self.state.clone(),
                theme: *self.block_theme,
                style: (*self.style).clone(),
            })
        } else {
            WidgetPod::new(DefaultBlockView::new(
                signal.clone(),
                self.state.clone(),
                Rc::clone(&text),
                Rc::clone(&self.block_theme),
                Rc::clone(&self.style),
                Rc::clone(&self.highlighter),
                self.on_link.clone(),
                self.on_image.clone(),
                self.image_resolver.clone(),
                self.on_attachment.clone(),
            ))
        };
        RetainedBlock {
            id,
            gap_before: 0.0,
            measured_height: 0.0,
            custom,
            highlighted,
            key,
            value: signal,
            pod,
            text,
        }
    }

    fn measure_blocks(
        &mut self,
        ctx: &mut MeasureCtx,
        constraints: Constraints,
        probe: bool,
    ) -> Size {
        self.theme.follow(ctx);
        let _ = ctx.observe_structure(self.model.structure_observable());
        self.sync_blocks();
        // Each retained block observes its own signal. A change to the
        // document's order alone does not invalidate its siblings' sizes.
        // A highlighter is no signal: when it has another revision than
        // the one a code block was highlighted under, a measure of the
        // view measures its blocks again, and the code blocks lay out.
        if !self.highlighting_is_stale() {
            ctx.retain_child_measurements();
        }
        let child_constraints =
            Constraints::new(Size::ZERO, Size::new(constraints.max.width, f32::INFINITY));
        let mut width = 0.0_f32;
        let mut height = 0.0_f32;
        for block in &mut self.blocks {
            let size = if probe {
                block.pod.probe_measure(ctx, child_constraints)
            } else {
                let size = block.pod.measure(ctx, child_constraints);
                block.measured_height = size.height;
                size
            };
            width = width.max(size.width);
            height += block.gap_before + size.height;
            // With a fixed width and the height limit reached, later blocks
            // cannot change the clamped size. Always commit the full document.
            if probe
                && constraints.min.width == constraints.max.width
                && height >= constraints.max.height
            {
                break;
            }
        }
        constraints.clamp(Size::new(width, height))
    }

    /// Whether the highlighter has another revision than the one that
    /// some code block was last highlighted under.
    fn highlighting_is_stale(&self) -> bool {
        let revision = self.highlighter.borrow().revision();
        self.blocks
            .iter()
            .any(|block| block.highlighted && block.text.borrow().highlighted != Some(revision))
    }

    fn index_of(&self, id: RichBlockId) -> Option<usize> {
        // The state may be shared by views showing different revisions.
        let index = self
            .state
            .inner
            .borrow()
            .selection
            .positions
            .get(&id)
            .copied();
        index
            .filter(|&i| self.blocks.get(i).is_some_and(|block| block.id == id))
            .or_else(|| self.blocks.iter().position(|block| block.id == id))
    }

    fn point_at(&self, point: Point, strict: bool) -> Option<DocumentPoint> {
        if strict {
            return self
                .blocks
                .iter()
                .find_map(|block| block.text.borrow().point(block.local_point(point), true));
        }
        let mut nearest: Option<(f32, &RetainedBlock)> = None;
        for block in &self.blocks {
            let handle = block.text.borrow();
            if !handle.has_text() {
                continue;
            }
            let local = block.local_point(point);
            if handle.bounds.contains(local) {
                return handle.point(local, false);
            }
            let distance = if local.y < handle.bounds.y() {
                handle.bounds.y() - local.y
            } else {
                local.y - handle.bounds.max_y()
            };
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, block));
            }
        }
        nearest.and_then(|(_, block)| block.text.borrow().point(block.local_point(point), false))
    }

    fn selection_text(&self, anchor: DocumentPoint, focus: DocumentPoint) -> String {
        let Some(anchor_index) = self.index_of(anchor.block) else {
            return String::new();
        };
        let Some(focus_index) = self.index_of(focus.block) else {
            return String::new();
        };
        let (start, end, start_index, end_index) =
            if (anchor_index, anchor.offset) <= (focus_index, focus.offset) {
                (anchor, focus, anchor_index, focus_index)
            } else {
                (focus, anchor, focus_index, anchor_index)
            };
        let mut parts = Vec::new();
        for block in &self.blocks[start_index..=end_index] {
            let handle = block.text.borrow();
            let text = handle.text.as_str();
            let range = if block.id == start.block && block.id == end.block {
                clamp_boundary(text, start.offset)..clamp_boundary(text, end.offset)
            } else if block.id == start.block {
                clamp_boundary(text, start.offset)..text.len()
            } else if block.id == end.block {
                0..clamp_boundary(text, end.offset)
            } else {
                0..text.len()
            };
            if let Some(part) = handle.selected_text(range, block.id != start.block) {
                parts.push(part);
            }
        }
        parts.join("\n\n")
    }

    fn update_selection(&self, anchor: DocumentPoint, focus: DocumentPoint) {
        let text = self.selection_text(anchor, focus);
        self.state.set_selection(anchor, focus, text);
    }

    fn inline_at(&self, point: DocumentPoint) -> Option<PressedInline> {
        let block = self.blocks[self.index_of(point.block)?].value.get();
        inline_targets(&block.kind)
            .into_iter()
            .find_map(|target| match target {
                InlineTarget::Link {
                    range, destination, ..
                } if range.contains(&point.offset) => Some(PressedInline::Link(destination)),
                InlineTarget::Image { range, image } if range.contains(&point.offset) => {
                    Some(PressedInline::Image(image.source))
                }
                _ => None,
            })
    }

    fn copy_selection(&self, ctx: &mut EventCtx) -> bool {
        let Some(text) = self.state.selected_text() else {
            return false;
        };
        ctx.set_clipboard_text(text);
        true
    }

    fn select_all(&self) -> bool {
        let first = self.blocks.iter().find_map(|block| {
            (!block.text.borrow().text.is_empty()).then_some(DocumentPoint {
                block: block.id,
                offset: 0,
            })
        });
        let last = self.blocks.iter().rev().find_map(|block| {
            let handle = block.text.borrow();
            (!handle.text.is_empty()).then_some(DocumentPoint {
                block: block.id,
                offset: handle.text.len(),
            })
        });
        if let (Some(first), Some(last)) = (first, last) {
            self.update_selection(first, last);
            true
        } else {
            false
        }
    }

    /// The pan a touch going down at `pointer` may start, when it lands on
    /// a code block whose text overflows sideways.
    fn code_pan_at(&self, pointer: &PointerEvent) -> Option<CodePan> {
        if pointer.pointer_kind != PointerKind::Touch {
            return None;
        }
        self.blocks.iter().find_map(|block| {
            (block.pod.bounds().contains(pointer.position)
                && block.text.borrow().max_horizontal_offset > 0.0)
                .then_some(CodePan {
                    pointer_id: pointer.pointer_id,
                    block: block.id,
                    start: pointer.position,
                    last: None,
                })
        })
    }

    /// Follows the touch of a code pan, reporting whether the pan took
    /// `pointer`, which then neither selects nor reaches enclosing views.
    fn follow_code_pan(&mut self, ctx: &mut EventCtx, pointer: &PointerEvent) -> bool {
        let Some(mut pan) = self
            .code_pan
            .filter(|pan| pan.pointer_id == pointer.pointer_id)
        else {
            return false;
        };
        match pointer.kind {
            PointerEventKind::Move => {
                let from = match pan.last {
                    Some(last) => last,
                    None => {
                        let moved = pointer.position - pan.start;
                        if moved.x.hypot(moved.y) < TOUCH_SCROLL_DRAG_THRESHOLD {
                            // Too short to tell a pan from a selection yet:
                            // hold any selection where the touch went down.
                            if self.dragging {
                                ctx.set_handled();
                            }
                            return self.dragging;
                        }
                        if moved.x.abs() <= moved.y.abs() {
                            self.code_pan = None;
                            return false;
                        }
                        self.dragging = false;
                        self.drag_anchor = None;
                        self.pressed_inline = None;
                        ctx.request_pointer_capture(pointer.pointer_id);
                        // The code follows the touch from where it went down.
                        pan.start
                    }
                };
                pan.last = Some(pointer.position);
                self.code_pan = Some(pan);
                self.scroll_code_block(ctx, pan.block, from.x - pointer.position.x);
                ctx.set_handled();
                true
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                self.code_pan = None;
                if pan.last.is_none() {
                    return false;
                }
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
                true
            }
            _ => false,
        }
    }

    fn scroll_code_block(&self, ctx: &mut EventCtx, block: RichBlockId, delta: f32) {
        let Some(index) = self.index_of(block) else {
            return;
        };
        let block = &self.blocks[index];
        if block.text.borrow_mut().scroll_horizontally(delta) {
            ctx.request(InvalidationRequest::new(
                InvalidationTarget::Widget(block.pod.id()),
                InvalidationKind::Paint,
            ));
        }
    }
}

impl Widget for RichDocumentView {
    fn supports_output_reuse(&self) -> bool {
        // Selection and image callbacks are resolved by the document.
        false
    }

    fn can_skip_paint(&self, _: Rect, _: Rect, _: &PaintCtx) -> bool {
        self.viewport_paint && self.ordered_bounds && self.always_paint.is_empty()
    }

    fn semantics_reuse(&self) -> sui_runtime::SemanticsReuse {
        // Each built-in block observes its own input. Opaque custom
        // renderers still run and prevent reuse of the enclosing document.
        sui_runtime::SemanticsReuse::Exact
    }

    fn cursor_at(&self, _bounds: Rect, point: Point) -> Option<CursorIcon> {
        // A selection that is being dragged keeps its cursor past the text.
        if self.dragging {
            return Some(CursorIcon::Text);
        }
        let over = self.point_at(point, true)?;
        Some(match self.inline_at(over) {
            Some(PressedInline::Link(_)) if self.on_link.is_some() => CursorIcon::Pointer,
            Some(PressedInline::Image(_)) if self.on_image.is_some() => CursorIcon::Pointer,
            _ => CursorIcon::Text,
        })
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Pointer(pointer) = event
            && ctx.phase() != EventPhase::Bubble
        {
            if self.follow_code_pan(ctx, pointer) {
                return;
            }
            match pointer.kind {
                PointerEventKind::Down if pointer.button == Some(PointerButton::Primary) => {
                    // A new primary touch ends any pan whose release went
                    // elsewhere.
                    if pointer.is_primary {
                        self.code_pan = self.code_pan_at(pointer);
                    }
                    if let Some(point) = self.point_at(pointer.position, true) {
                        let anchor = if pointer.modifiers.shift {
                            self.state.endpoints().0.unwrap_or(point)
                        } else {
                            point
                        };
                        self.dragging = true;
                        self.drag_anchor = Some(anchor);
                        self.pressed_inline =
                            self.inline_at(point).map(|action| (point.block, action));
                        self.update_selection(anchor, point);
                        ctx.request_focus();
                        ctx.request_pointer_capture(pointer.pointer_id);
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                    }
                }
                PointerEventKind::Move
                    if self.dragging && pointer.buttons.contains(PointerButton::Primary) =>
                {
                    if let (Some(anchor), Some(focus)) =
                        (self.drag_anchor, self.point_at(pointer.position, false))
                    {
                        if focus != anchor {
                            self.pressed_inline = None;
                        }
                        self.update_selection(anchor, focus);
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                    }
                }
                PointerEventKind::Up
                    if self.dragging && pointer.button == Some(PointerButton::Primary) =>
                {
                    let focus = self.point_at(pointer.position, false);
                    let activate = self.pressed_inline.take().and_then(|(block, action)| {
                        focus
                            .filter(|point| point.block == block)
                            .filter(|point| self.inline_at(*point).as_ref() == Some(&action))
                            .map(|_| action)
                    });
                    self.dragging = false;
                    self.drag_anchor = None;
                    ctx.release_pointer_capture(pointer.pointer_id);
                    match activate {
                        Some(PressedInline::Link(destination)) => {
                            if let Some(callback) = &self.on_link {
                                (callback.borrow_mut())(ctx, &destination);
                            }
                        }
                        Some(PressedInline::Image(source)) => {
                            if let Some(callback) = &self.on_image {
                                (callback.borrow_mut())(ctx, &source);
                            }
                        }
                        None => {}
                    }
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
                PointerEventKind::Cancel if self.dragging => {
                    self.dragging = false;
                    self.drag_anchor = None;
                    self.pressed_inline = None;
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.set_handled();
                }
                _ => {}
            }
            return;
        }

        match event {
            Event::Keyboard(key) if ctx.is_focused() && key.state == KeyState::Pressed => {
                let command = key.modifiers.control || key.modifiers.meta;
                match key.key.as_str() {
                    "a" | "A" if command => {
                        if self.select_all() {
                            ctx.request_paint();
                            ctx.request_semantics();
                            ctx.set_handled();
                        }
                    }
                    "c" | "C" if command => {
                        if self.copy_selection(ctx) {
                            ctx.set_handled();
                        }
                    }
                    "Escape" if self.state.clear_selection() => {
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                    }
                    _ => {}
                }
            }
            Event::Semantics(semantics)
                if semantics.target == ctx.widget_id()
                    && semantics.action == SemanticsActionRequest::Copy
                    && self.copy_selection(ctx) =>
            {
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn command(&mut self, ctx: &mut EventCtx, command: &Command<'_>) {
        let Some(command) = TextCommand::from_command(command) else {
            return;
        };
        match command {
            TextCommand::Copy => {
                if self.copy_selection(ctx) {
                    ctx.set_handled();
                }
            }
            TextCommand::SelectAll => {
                if self.select_all() {
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            TextCommand::Cut | TextCommand::Paste => {}
        }
    }

    fn clamps_probe_height(&self) -> bool {
        // Blocks always receive unbounded height. Only the document is clamped.
        true
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_blocks(ctx, constraints, true)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let size = self.measure_blocks(ctx, constraints, false);
        if let (Some(anchor), Some(focus)) = self.state.endpoints() {
            self.update_selection(anchor, focus);
        }
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let mut y = bounds.y();
        self.ordered_bounds = y.is_finite();
        for block in &mut self.blocks {
            y += block.gap_before;
            block.pod.arrange(
                ctx,
                Rect::new(bounds.x(), y, bounds.width(), block.measured_height),
            );
            y += block.measured_height;
            self.ordered_bounds &= y.is_finite() && block.measured_height >= 0.0;
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if self.viewport_paint
            && self.ordered_bounds
            && let Some(clip) = ctx.paint_viewport()
        {
            // Keep one physical pixel at each edge for snapping. Search
            // actual pod positions, which can change on a cached arrange.
            let padding = ctx.dpi().physical_pixels_to_logical(1.0);
            let start = self
                .blocks
                .partition_point(|block| block.pod.bounds().max_y() < clip.y() - padding);
            let end = start
                + self.blocks[start..]
                    .partition_point(|block| block.pod.bounds().y() <= clip.max_y() + padding);
            // This range already accounts for the block-specific ink and
            // callback contracts, including overhangs and custom renderers.
            ctx.with_full_paint(|ctx| {
                for &i in self.always_paint.iter().take_while(|&&i| i < start) {
                    self.blocks[i].pod.paint(ctx);
                }
                for block in &self.blocks[start..end] {
                    block.pod.paint(ctx);
                }
                let tail = self.always_paint.partition_point(|&i| i < end);
                for &i in &self.always_paint[tail..] {
                    self.blocks[i].pod.paint(ctx);
                }
            });
            return;
        }
        ctx.with_full_paint(|ctx| {
            for block in &self.blocks {
                block.pod.paint(ctx);
            }
        });
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut document =
            SemanticsNode::new(ctx.widget_id(), SemanticsRole::Document, ctx.bounds());
        document.name = Some("Rich document".to_string());
        if !self.state.inner.borrow().selection.selected_text.is_empty() {
            document.actions.push(SemanticsAction::Copy);
        }
        ctx.push(document);
        for block in &self.blocks {
            block.pod.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        for block in &self.blocks {
            visitor.visit(&block.pod);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        for block in &mut self.blocks {
            visitor.visit(&mut block.pod);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SemanticPart {
    Copy,
    Link(usize),
    Image(usize),
    ListItem(usize),
}

#[derive(Clone)]
enum InlineTarget {
    Link {
        range: Range<usize>,
        destination: String,
        label: String,
    },
    Image {
        range: Range<usize>,
        image: RichInlineImage,
    },
}

struct DefaultBlockView {
    block: Signal<RichDocumentBlock>,
    state: RichDocumentViewState,
    text_handle: Rc<RefCell<BlockTextHandle>>,
    theme: Rc<DefaultTheme>,
    style: Rc<RichDocumentStyle>,
    highlighter: SharedHighlighter,
    layout: Option<PersistentTextLayout>,
    /// A table's cells, which each have a layout in place of `layout`.
    table: Option<TableLayout>,
    /// What the text above was laid out from, while that still stands.
    kept: Option<KeptLayout>,
    /// A list's markers, and the width of the column they are drawn in.
    list_markers: Vec<ListMarker>,
    list_column: f32,
    /// A code block's copy control: whether the pointer is over it, the
    /// pointer pressing it, and the timer that ends its "Copied" answer.
    copy_hovered: bool,
    copy_pressed: Option<u64>,
    copied_timer: Option<TimerToken>,
    semantic_ids: HashMap<SemanticPart, WidgetId>,
    on_link: Option<StringAction>,
    on_image: Option<StringAction>,
    image_resolver: Option<ImageResolver>,
    on_attachment: Option<BlockAction>,
}

/// What a block's text was laid out from, and what it came to.
///
/// A block that is measured again while all of this holds keeps its layout:
/// it asks the text system for nothing and does not call the highlighter.
/// A list's markers and their column follow from the block, the style and
/// the fonts, so they hold while this does.
struct KeptLayout {
    /// The version of the block's signal, read before the block was. The
    /// block is the same for as long as its signal is not written to.
    version: u64,
    /// The width the text was set in. Code keeps its lines whole and is
    /// laid out without one.
    width: Option<f32>,
    /// The scale factor of the window. The text system takes none, so the
    /// layout does not depend on it. A change of it lays the block out
    /// again all the same.
    scale_factor: f32,
    /// The fonts of the layout context. While this refers to them, the
    /// runtime moves to a new registry when a font is registered.
    fonts: Weak<FontRegistry>,
    style: Rc<RichDocumentStyle>,
    theme: Rc<DefaultTheme>,
    /// A code block's highlighter and the revision it had.
    highlighter: Option<(Rc<dyn RichSyntaxHighlighter>, u64)>,
    /// An extension block: its ID, whether it starts unfolded, and
    /// whether it was unfolded.
    unfolded: Option<(RichBlockId, bool, bool)>,
    geometry: TextGeometry,
}

impl KeptLayout {
    /// Whether the fonts, the style and the theme that all of a document's
    /// text is laid out with are as they were, and the window's scale
    /// factor, for which a block lays out again as well.
    fn surroundings_hold(&self, block: &DefaultBlockView, ctx: &MeasureCtx) -> bool {
        self.scale_factor.to_bits() == ctx.dpi().scale_factor.to_bits()
            && std::ptr::eq(
                self.fonts.as_ptr(),
                Arc::as_ptr(ctx.layout().font_registry()),
            )
            && Rc::ptr_eq(&self.style, &block.style)
            && (Rc::ptr_eq(&self.theme, &block.theme) || *self.theme == *block.theme)
    }
}

/// What a block's size follows from once its text is laid out.
#[derive(Clone, Copy)]
struct TextGeometry {
    /// The room the block keeps around its text: left, top, right, bottom.
    insets: (f32, f32, f32, f32),
    /// How wide and how deep the text came out.
    text: Size,
    /// Whether text wider than the block scrolls sideways.
    sideways: bool,
}

impl TextGeometry {
    /// The width the block has for its text.
    fn available_width(&self, constraints: Constraints) -> f32 {
        let (left, _, right, _) = self.insets;
        (constraints.max.width - left - right).max(1.0)
    }
}

/// A table as it is laid out: a text layout for each cell, in columns as
/// wide as their cells need and rows as deep as their deepest cell.
struct TableLayout {
    cells: Vec<TableCellLayout>,
    /// Where each row starts, and where the last one ends.
    row_edges: Vec<f32>,
    width: f32,
}

struct TableCellLayout {
    row: usize,
    column: usize,
    piece: TextPiece,
    /// What the layout was made from and for, to tell when it still holds.
    source: RichTableCell,
    align: RichTableAlignment,
    natural_width: f32,
    width: f32,
}

/// A list item's marker. It is drawn in a column of its own beside the
/// item's text, so the lines an item wraps to start under its first.
#[derive(Clone, Debug, PartialEq)]
struct ListMarker {
    text: String,
    /// Where the item starts in the list's text.
    offset: usize,
    /// The paragraph of the list's text layout that the item starts.
    paragraph: usize,
    /// How deep the item is nested; each level moves it in by one column.
    depth: usize,
    width: f32,
}

impl DefaultBlockView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        block: Signal<RichDocumentBlock>,
        state: RichDocumentViewState,
        text_handle: Rc<RefCell<BlockTextHandle>>,
        theme: Rc<DefaultTheme>,
        style: Rc<RichDocumentStyle>,
        highlighter: SharedHighlighter,
        on_link: Option<StringAction>,
        on_image: Option<StringAction>,
        image_resolver: Option<ImageResolver>,
        on_attachment: Option<BlockAction>,
    ) -> Self {
        Self {
            block,
            state,
            text_handle,
            theme,
            style,
            highlighter,
            layout: None,
            table: None,
            kept: None,
            list_markers: Vec::new(),
            list_column: 0.0,
            copy_hovered: false,
            copy_pressed: None,
            copied_timer: None,
            semantic_ids: HashMap::new(),
            on_link,
            on_image,
            image_resolver,
            on_attachment,
        }
    }

    fn semantic_id(&mut self, part: SemanticPart) -> WidgetId {
        *self
            .semantic_ids
            .entry(part)
            .or_insert_with(next_semantic_id)
    }

    fn sync_semantic_ids(&mut self, block: &RichDocumentBlock) {
        let mut live = HashSet::new();
        for (index, target) in inline_targets(&block.kind).into_iter().enumerate() {
            let part = match target {
                InlineTarget::Link { .. } => SemanticPart::Link(index),
                InlineTarget::Image { .. } => SemanticPart::Image(index),
            };
            live.insert(part.clone());
            self.semantic_id(part);
        }
        if let RichDocumentBlockKind::List { items, .. } = &block.kind {
            for index in 0..items.len() {
                let part = SemanticPart::ListItem(index);
                live.insert(part.clone());
                self.semantic_id(part);
            }
        }
        if matches!(block.kind, RichDocumentBlockKind::CodeBlock { .. }) {
            live.insert(SemanticPart::Copy);
            self.semantic_id(SemanticPart::Copy);
        }
        self.semantic_ids.retain(|part, _| live.contains(part));
    }

    fn text_insets(&self, kind: &RichDocumentBlockKind) -> (f32, f32, f32, f32) {
        match kind {
            RichDocumentBlockKind::BlockQuote { .. } => {
                (QUOTE_INSET, TEXT_INSET, TEXT_INSET, TEXT_INSET)
            }
            RichDocumentBlockKind::CodeBlock { .. } => (
                CODE_INSET,
                CODE_HEADER_HEIGHT + CODE_INSET,
                CODE_INSET,
                CODE_INSET,
            ),
            RichDocumentBlockKind::Attachment(_) => (
                STRUCTURED_INSET,
                STRUCTURED_INSET,
                STRUCTURED_INSET,
                STRUCTURED_INSET,
            ),
            RichDocumentBlockKind::Extension(_) => (
                STRUCTURED_INSET + 20.0,
                STRUCTURED_INSET,
                STRUCTURED_INSET,
                STRUCTURED_INSET,
            ),
            RichDocumentBlockKind::ThematicBreak => (0.0, 0.0, 0.0, 0.0),
            // The inset holds the markers of the list's own items. A nested
            // item moves its text in by a column more for each level.
            RichDocumentBlockKind::List { .. } => (
                TEXT_INSET + self.list_column,
                TEXT_INSET,
                TEXT_INSET,
                TEXT_INSET,
            ),
            _ => (TEXT_INSET, TEXT_INSET, TEXT_INSET, TEXT_INSET),
        }
    }

    /// Copies a code block's code and has its copy control say so for a
    /// moment.
    fn copy_code(&mut self, ctx: &mut EventCtx, code: &str) {
        ctx.set_clipboard_text(code);
        self.copied_timer = Some(ctx.schedule_timer_after(CODE_COPIED_SECONDS));
        ctx.request_paint();
        ctx.request_semantics();
    }

    /// Measures the markers of `block`'s list items and the column that
    /// holds them, which is as wide as the widest marker and its gap.
    fn sync_list_markers(&mut self, ctx: &MeasureCtx, block: &RichDocumentBlock) {
        let RichDocumentBlockKind::List { start, items } = &block.kind else {
            self.list_markers.clear();
            self.list_column = 0.0;
            return;
        };
        let style = self.style.list_marker.clone();
        let mut widths = HashMap::<String, f32>::new();
        let mut offset = 0;
        let mut paragraph = 0;
        self.list_markers = list_marker_texts(*start, items)
            .into_iter()
            .zip(items)
            .map(|(text, item)| {
                let width = *widths.entry(text.clone()).or_insert_with(|| {
                    ctx.layout()
                        .measure_text_size(text.clone(), style.clone())
                        .map_or(0.0, |size| size.width)
                });
                let marker = ListMarker {
                    text,
                    offset,
                    paragraph,
                    depth: item.depth,
                    width,
                };
                // Items are joined by one line break, and a break inside
                // an item starts a paragraph of its own.
                let item_text = item.plain_text();
                offset += item_text.len() + 1;
                paragraph += item_text.matches('\n').count() + 1;
                marker
            })
            .collect();
        self.list_column = self
            .list_markers
            .iter()
            .map(|marker| marker.width)
            .fold(0.0_f32, f32::max)
            .ceil()
            + LIST_MARKER_GAP;
    }

    /// Lays out a table in `available_width`: its columns first, from what
    /// their cells need and what the block has room for, then each cell's
    /// text within its column. Returns how wide and deep the table came
    /// out, and whether every cell has its layout.
    fn lay_out_table(
        &mut self,
        ctx: &mut MeasureCtx,
        available_width: f32,
        table: &RichTable,
    ) -> (Size, bool) {
        struct Pending<'a> {
            row: usize,
            column: usize,
            range: Range<usize>,
            source: &'a RichTableCell,
            align: RichTableAlignment,
            document: TextDocument,
            natural_width: f32,
            /// The cell's last layout, and whether its text is unchanged.
            kept: Option<TableCellLayout>,
            unchanged: bool,
        }

        let column_gap = self.style.table_column_gap.max(0.0);
        let row_inset = self.style.table_row_inset.max(0.0);
        let (text, ranges) = table_text(table);
        let mut previous = self
            .table
            .take()
            .map(|table| table.cells)
            .unwrap_or_default()
            .into_iter()
            .map(|cell| ((cell.row, cell.column), cell))
            .collect::<HashMap<_, _>>();

        // What each cell needs when nothing makes it wrap. A cell whose text
        // has not changed keeps what it measured before.
        let columns = table
            .all_rows()
            .map(<[RichTableCell]>::len)
            .max()
            .unwrap_or(0);
        let mut natural = vec![0.0_f32; columns];
        let mut pending = Vec::new();
        for (row, (cells, cell_ranges)) in table.all_rows().zip(ranges).enumerate() {
            for (column, (source, range)) in cells.iter().zip(cell_ranges).enumerate() {
                let align = table.alignments.get(column).copied().unwrap_or_default();
                let document =
                    table_cell_document(source, row == 0, align, &self.style, *self.theme);
                let kept = previous.remove(&(row, column));
                let unchanged = kept
                    .as_ref()
                    .is_some_and(|kept| kept.source == *source && kept.align == align);
                let natural_width = match &kept {
                    Some(kept) if unchanged => kept.natural_width,
                    _ => ctx
                        .layout()
                        .measure_document_size(TextLayoutRequest::new(document.clone()))
                        .map_or(0.0, |size| size.width.ceil()),
                };
                natural[column] = natural[column].max(natural_width);
                pending.push(Pending {
                    row,
                    column,
                    range,
                    source,
                    align,
                    document,
                    natural_width,
                    kept,
                    unchanged,
                });
            }
        }

        let floor = (self.style.body.font_size * TABLE_COLUMN_FLOOR_EMS).ceil();
        let widths = table_column_widths(&natural, available_width, column_gap, floor);
        let mut column_starts = Vec::with_capacity(columns);
        let mut table_width = 0.0_f32;
        for (column, width) in widths.iter().enumerate() {
            if column > 0 {
                table_width += column_gap;
            }
            column_starts.push(table_width);
            table_width += width;
        }

        // A row is as deep as its deepest cell, and never shallower than a
        // line of text.
        let rows = table.rows.len() + 1;
        let mut row_heights = vec![self.style.body.line_height; rows];
        let cell_count = pending.len();
        let mut cells = Vec::with_capacity(cell_count);
        for cell in pending {
            let width = widths[cell.column];
            let layout = match cell.kept {
                Some(kept) if cell.unchanged && (kept.width - width).abs() <= f32::EPSILON => {
                    Some(kept.piece.layout)
                }
                kept => ctx
                    .layout()
                    .layout_document_persistent(
                        kept.map(|kept| kept.piece.layout.handle()),
                        TextLayoutRequest::new(cell.document).with_box_size(Size::new(width, 1.0)),
                    )
                    .ok(),
            };
            let Some(layout) = layout else {
                continue;
            };
            row_heights[cell.row] = row_heights[cell.row].max(layout.measurement().height);
            cells.push(TableCellLayout {
                row: cell.row,
                column: cell.column,
                piece: TextPiece {
                    range: cell.range,
                    area: Rect::ZERO,
                    origin: Point::ZERO,
                    layout,
                },
                source: cell.source.clone(),
                align: cell.align,
                natural_width: cell.natural_width,
                width,
            });
        }
        let mut row_edges = Vec::with_capacity(rows + 1);
        let mut table_height = 0.0_f32;
        for height in row_heights {
            row_edges.push(table_height);
            table_height += height + row_inset * 2.0;
        }
        row_edges.push(table_height);
        for cell in &mut cells {
            let x = column_starts[cell.column];
            let y = row_edges[cell.row];
            cell.piece.origin = Point::new(x, y + row_inset);
            cell.piece.area = Rect::new(x, y, cell.width, row_edges[cell.row + 1] - y);
        }

        let mut shared = self.text_handle.borrow_mut();
        shared.text = text;
        shared.prefixes.clear();
        shared.layout = None;
        shared.pieces = cells.iter().map(|cell| cell.piece.clone()).collect();
        self.layout = None;
        let complete = cells.len() == cell_count;
        self.table = Some(TableLayout {
            cells,
            row_edges,
            width: table_width,
        });
        (Size::new(table_width, table_height), complete)
    }

    /// Whether an extension block is unfolded.
    fn is_unfolded(&self, block: RichBlockId, initially: bool) -> bool {
        self.state
            .inner
            .borrow()
            .expanded
            .get(&block)
            .copied()
            .unwrap_or(initially)
    }

    /// What the kept layout came to, when everything it was laid out from
    /// is as it was. `version` is the version of the block's signal.
    fn kept_geometry(
        &self,
        ctx: &MeasureCtx,
        version: u64,
        constraints: Constraints,
    ) -> Option<TextGeometry> {
        let kept = self.kept.as_ref()?;
        let available_width = kept.geometry.available_width(constraints);
        let holds = kept.version == version
            && kept
                .width
                .is_none_or(|width| width.to_bits() == available_width.to_bits())
            && kept.surroundings_hold(self, ctx)
            && kept
                .highlighter
                .as_ref()
                .is_none_or(|(highlighter, revision)| {
                    let current = self.highlighter.borrow();
                    Rc::ptr_eq(highlighter, &current) && *revision == current.revision()
                })
            && kept.unfolded.is_none_or(|(block, initially, unfolded)| {
                self.is_unfolded(block, initially) == unfolded
            });
        holds.then_some(kept.geometry)
    }

    /// The size of the block within `constraints` once its text is laid
    /// out, and how far that text scrolls sideways there.
    fn settle(&self, constraints: Constraints, geometry: TextGeometry) -> Size {
        let (left, top, right, bottom) = geometry.insets;
        let mut shared = self.text_handle.borrow_mut();
        shared.max_horizontal_offset = if geometry.sideways {
            (geometry.text.width - geometry.available_width(constraints)).max(0.0)
        } else {
            0.0
        };
        shared.horizontal_offset = shared.horizontal_offset.min(shared.max_horizontal_offset);
        let width = if constraints.max.width.is_finite() {
            constraints.max.width
        } else {
            geometry.text.width + left + right
        };
        constraints.clamp(Size::new(width, geometry.text.height + top + bottom))
    }

    /// Lays the block's text out, and keeps what it was laid out from.
    fn lay_out(
        &mut self,
        ctx: &mut MeasureCtx,
        block: &RichDocumentBlock,
        version: u64,
        constraints: Constraints,
    ) -> Size {
        // A table whose cells are laid out again keeps the layouts of those
        // that are as they were, unless what they were laid out with is not.
        let kept = self.kept.take();
        if !kept.is_some_and(|kept| kept.surroundings_hold(self, ctx)) {
            self.table = None;
        }
        self.sync_semantic_ids(block);
        if matches!(block.kind, RichDocumentBlockKind::ThematicBreak) {
            self.layout = None;
            self.table = None;
            let size = constraints.clamp(Size::new(constraints.max.width, 9.0));
            let mut handle = self.text_handle.borrow_mut();
            handle.text.clear();
            handle.prefixes.clear();
            handle.layout = None;
            handle.pieces.clear();
            return size;
        }
        let unfolded = match &block.kind {
            RichDocumentBlockKind::Extension(extension) => Some((
                block.id,
                extension.initially_expanded,
                self.is_unfolded(block.id, extension.initially_expanded),
            )),
            _ => None,
        };
        // Code alone is highlighted. The revision is read before the code
        // is, so a highlighter that changes meanwhile is asked once more.
        let code = matches!(block.kind, RichDocumentBlockKind::CodeBlock { .. });
        let current = Rc::clone(&self.highlighter.borrow());
        let highlighter = code.then(|| (Rc::clone(&current), current.revision()));
        self.text_handle.borrow_mut().highlighted =
            highlighter.as_ref().map(|(_, revision)| *revision);
        let sideways = scrolls_sideways(&block.kind);
        let (geometry, complete) = if let RichDocumentBlockKind::Table(table) = &block.kind {
            self.list_markers.clear();
            self.list_column = 0.0;
            let mut geometry = TextGeometry {
                insets: self.text_insets(&block.kind),
                text: Size::ZERO,
                sideways,
            };
            let (text, complete) =
                self.lay_out_table(ctx, geometry.available_width(constraints), table);
            geometry.text = text;
            (geometry, complete)
        } else {
            self.table = None;
            self.sync_list_markers(ctx, block);
            let document = block_document(
                &block.kind,
                *self.theme,
                &self.style,
                current.as_ref(),
                unfolded.is_some_and(|(.., unfolded)| unfolded),
                self.list_column,
            );
            let text = document.plain_text();
            let mut geometry = TextGeometry {
                insets: self.text_insets(&block.kind),
                text: Size::ZERO,
                sideways,
            };
            let request = if sideways {
                TextLayoutRequest::new(document)
            } else {
                TextLayoutRequest::new(document)
                    .with_box_size(Size::new(geometry.available_width(constraints), 1.0))
            };
            let handle = self.layout.as_ref().map(PersistentTextLayout::handle);
            self.layout = ctx
                .layout()
                .layout_document_persistent(handle, request)
                .ok();
            if let Some(layout) = &self.layout {
                let measurement = layout.measurement();
                geometry.text = Size::new(measurement.width, measurement.height);
            }
            let mut shared = self.text_handle.borrow_mut();
            shared.text = text;
            shared.prefixes = self
                .list_markers
                .iter()
                .map(|marker| (marker.offset, format!("{} ", marker.text)))
                .collect();
            shared.layout = self.layout.clone();
            shared.pieces.clear();
            (geometry, self.layout.is_some())
        };
        // A layout the text system could not make is asked for again.
        if complete {
            self.kept = Some(KeptLayout {
                version,
                width: (!code).then_some(geometry.available_width(constraints)),
                scale_factor: ctx.dpi().scale_factor,
                fonts: Arc::downgrade(ctx.layout().font_registry()),
                style: Rc::clone(&self.style),
                theme: Rc::clone(&self.theme),
                highlighter,
                unfolded,
                geometry,
            });
        }
        self.settle(constraints, geometry)
    }

    /// Where the text layout starts in `bounds`, before it scrolls sideways.
    fn layout_origin(&self, bounds: Rect, kind: &RichDocumentBlockKind) -> Point {
        let (left, top, _, _) = self.text_insets(kind);
        let layout_x = self
            .layout
            .as_ref()
            .map(|layout| layout.measurement().bounds.x())
            .unwrap_or(0.0);
        Point::new(bounds.x() + left - layout_x, bounds.y() + top)
    }

    fn text_bounds(&self, bounds: Rect, kind: &RichDocumentBlockKind) -> Rect {
        let (left, top, right, bottom) = self.text_insets(kind);
        Rect::new(
            bounds.x() + left,
            bounds.y() + top,
            (bounds.width() - left - right).max(0.0),
            (bounds.height() - top - bottom).max(0.0),
        )
    }

    fn selection_range(&self, block: RichBlockId, text_len: usize) -> Range<usize> {
        selection_range_for(&self.state.inner.borrow().selection, block, text_len)
    }

    fn status_colors(&self, status: RichDocumentStatus) -> (sui_core::Color, sui_core::Color) {
        match status {
            RichDocumentStatus::Neutral => (self.theme.palette.control, self.theme.palette.text),
            RichDocumentStatus::Pending => (
                self.theme.palette.control_hover,
                self.theme.palette.text_muted,
            ),
            RichDocumentStatus::Running => (
                self.theme.palette.info_soft,
                self.theme.palette.info_soft_text,
            ),
            RichDocumentStatus::Success => (
                self.theme.palette.success_soft,
                self.theme.palette.success_soft_text,
            ),
            RichDocumentStatus::Warning => (
                self.theme.palette.warning_soft,
                self.theme.palette.warning_soft_text,
            ),
            RichDocumentStatus::Error => (
                self.theme.palette.danger_soft,
                self.theme.palette.danger_soft_text,
            ),
        }
    }

    fn invoke_semantic_target(
        &mut self,
        target: WidgetId,
        action: &SemanticsActionRequest,
        ctx: &mut EventCtx,
    ) -> bool {
        let block = self.block.get();
        if self.semantic_ids.get(&SemanticPart::Copy) == Some(&target)
            && *action == SemanticsActionRequest::Copy
            && let RichDocumentBlockKind::CodeBlock { code, .. } = &block.kind
        {
            self.copy_code(ctx, code);
            return true;
        }
        for (index, inline) in inline_targets(&block.kind).into_iter().enumerate() {
            let part = match inline {
                InlineTarget::Link { .. } => SemanticPart::Link(index),
                InlineTarget::Image { .. } => SemanticPart::Image(index),
            };
            if self.semantic_ids.get(&part) != Some(&target)
                || *action != SemanticsActionRequest::Activate
            {
                continue;
            }
            match inline {
                InlineTarget::Link { destination, .. } => {
                    if let Some(callback) = &self.on_link {
                        (callback.borrow_mut())(ctx, &destination);
                    }
                }
                InlineTarget::Image {
                    image: inline_image,
                    ..
                } => {
                    if let Some(callback) = &self.on_image {
                        (callback.borrow_mut())(ctx, &inline_image.source);
                    }
                }
            }
            return true;
        }
        false
    }
}

impl Widget for DefaultBlockView {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if ctx.phase() == EventPhase::Capture {
            return;
        }
        let block = self.block.get();
        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Scroll
                    && ctx.bounds().contains(pointer.position)
                    && scrolls_sideways(&block.kind) =>
            {
                let delta = pointer
                    .scroll_delta
                    .map(scroll_delta_to_offset)
                    .unwrap_or(pointer.delta);
                let axis = if delta.x.abs() > f32::EPSILON {
                    delta.x
                } else if pointer.modifiers.shift {
                    delta.y
                } else {
                    0.0
                };
                if self.text_handle.borrow_mut().scroll_horizontally(-axis) {
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if matches!(
                    pointer.kind,
                    PointerEventKind::Move | PointerEventKind::Enter
                ) && matches!(block.kind, RichDocumentBlockKind::CodeBlock { .. }) =>
            {
                let hovered = code_copy_rect(ctx.bounds()).contains(pointer.position);
                if self.copy_hovered != hovered {
                    self.copy_hovered = hovered;
                    ctx.request_paint();
                    ctx.request_semantics();
                }
            }
            Event::Pointer(pointer)
                if matches!(
                    pointer.kind,
                    PointerEventKind::Leave | PointerEventKind::Cancel
                ) && (self.copy_hovered || self.copy_pressed.is_some()) =>
            {
                self.copy_hovered = false;
                if pointer.kind == PointerEventKind::Cancel
                    && let Some(pointer_id) = self.copy_pressed.take()
                {
                    ctx.release_pointer_capture(pointer_id);
                }
                ctx.request_paint();
                ctx.request_semantics();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && matches!(block.kind, RichDocumentBlockKind::CodeBlock { .. })
                    && code_copy_rect(ctx.bounds()).contains(pointer.position) =>
            {
                // The control takes the press, and copies when it is let go
                // of while still over the control.
                self.copy_pressed = Some(pointer.pointer_id);
                self.copy_hovered = true;
                ctx.request_pointer_capture(pointer.pointer_id);
                ctx.request_paint();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && self.copy_pressed == Some(pointer.pointer_id) =>
            {
                self.copy_pressed = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                self.copy_hovered = code_copy_rect(ctx.bounds()).contains(pointer.position);
                if self.copy_hovered
                    && let RichDocumentBlockKind::CodeBlock { code, .. } = &block.kind
                {
                    self.copy_code(ctx, code);
                }
                ctx.request_paint();
                ctx.set_handled();
            }
            Event::Wake(WakeEvent::Timer { token, .. }) if self.copied_timer == Some(*token) => {
                self.copied_timer = None;
                ctx.request_paint();
                ctx.request_semantics();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && matches!(block.kind, RichDocumentBlockKind::Attachment(_))
                    && ctx.bounds().contains(pointer.position) =>
            {
                if let Some(callback) = &self.on_attachment {
                    (callback.borrow_mut())(ctx, block.id);
                }
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && matches!(block.kind, RichDocumentBlockKind::Extension(_))
                    && ctx.bounds().contains(pointer.position) =>
            {
                if let RichDocumentBlockKind::Extension(extension) = &block.kind {
                    let current = self
                        .state
                        .inner
                        .borrow()
                        .expanded
                        .get(&block.id)
                        .copied()
                        .unwrap_or(extension.initially_expanded);
                    self.state.set_expanded(block.id, !current);
                }
                ctx.request_measure();
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Semantics(semantics) => {
                let handled = if semantics.target == ctx.widget_id() {
                    match (&block.kind, &semantics.action) {
                        (
                            RichDocumentBlockKind::Attachment(_),
                            SemanticsActionRequest::Activate,
                        ) => {
                            if let Some(callback) = &self.on_attachment {
                                (callback.borrow_mut())(ctx, block.id);
                            }
                            true
                        }
                        (RichDocumentBlockKind::Extension(_), SemanticsActionRequest::Expand) => {
                            self.state.set_expanded(block.id, true);
                            true
                        }
                        (RichDocumentBlockKind::Extension(_), SemanticsActionRequest::Collapse) => {
                            self.state.set_expanded(block.id, false);
                            true
                        }
                        _ => false,
                    }
                } else {
                    self.invoke_semantic_target(semantics.target, &semantics.action, ctx)
                };
                if handled {
                    ctx.request_measure();
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        // The version is read before the block. A block that is written to
        // in between is laid out under the older version, and once more
        // when its signal tells of the write.
        let version = self.block.version();
        let _ = ctx.observe(&self.state.revision);
        let kept = self.kept_geometry(ctx, version, constraints);
        // The block is observed either way, and copied only to be laid out.
        let mut changed = None;
        ctx.observe_ref(
            &self.block,
            InvalidationKind::Measure,
            |block: &RichDocumentBlock| {
                if kept.is_none() {
                    changed = Some(block.clone());
                }
            },
        );
        let Some(geometry) = kept else {
            let block = changed.unwrap_or_else(|| self.block.get());
            return self.lay_out(ctx, &block, version, constraints);
        };
        self.settle(constraints, geometry)
    }

    fn arrange(&mut self, _ctx: &mut ArrangeCtx, bounds: Rect) {
        self.block.with(|block| {
            let mut shared = self.text_handle.borrow_mut();
            let local = Rect::from_origin_size(Point::ZERO, bounds.size);
            shared.bounds = self.text_bounds(local, &block.kind);
            shared.origin = self.layout_origin(local, &block.kind);
        });
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        // Image resolution can run application code. Never hold the block's
        // read lock while invoking it.
        if self.image_resolver.is_some() {
            self.paint_block(ctx, &self.block.get());
        } else {
            self.block.with(|block| self.paint_block(ctx, block));
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.block.with(|block| self.describe_block(ctx, block));
    }
}

impl DefaultBlockView {
    fn paint_block(&self, ctx: &mut PaintCtx, block: &RichDocumentBlock) {
        let _ = self.state.revision.get();
        let bounds = ctx.bounds();
        match &block.kind {
            RichDocumentBlockKind::BlockQuote { .. } => {
                ctx.fill_rect(
                    Rect::new(bounds.x() + 2.0, bounds.y(), 3.0, bounds.height()),
                    self.theme.palette.accent,
                );
            }
            RichDocumentBlockKind::CodeBlock { language, .. } => {
                // One quiet surface: the header's labels sit on the same
                // fill as the code they name.
                draw_control_shape(
                    ctx,
                    bounds,
                    self.theme.radius.md,
                    1.0,
                    self.theme.surfaces.window_subtle,
                    self.theme.surfaces.border_subtle,
                );
                let label = code_header_language_text_style(*self.theme);
                ctx.draw_text(
                    Rect::new(
                        bounds.x() + CODE_INSET,
                        bounds.y() + 7.0,
                        (bounds.width() - 80.0).max(1.0),
                        label.line_height,
                    ),
                    language.as_deref().unwrap_or("plain text"),
                    label,
                );
                // The copy control answers the pointer the way a quiet button
                // does, and says "Copied" for a moment after it copies.
                let control = code_copy_rect(bounds);
                if self.copy_pressed.is_some() || self.copy_hovered {
                    let fill = if self.copy_pressed.is_some() && self.copy_hovered {
                        self.theme.palette.control_active
                    } else {
                        self.theme.palette.control_hover
                    };
                    ctx.fill(
                        Path::rounded_rect(ctx.snap_rect_to_pixels(control), self.theme.radius.sm),
                        fill,
                    );
                }
                let mut action = code_header_action_text_style(*self.theme);
                let label = if self.copied_timer.is_some() {
                    action.color = self.theme.palette.success_soft_text;
                    "Copied"
                } else {
                    "Copy"
                };
                let label_width = ctx
                    .measure_text(label, action.clone())
                    .map_or(0.0, |measurement| measurement.width);
                ctx.draw_text(
                    Rect::new(
                        control.x() + ((control.width() - label_width) * 0.5).max(0.0),
                        control.y() + ((control.height() - action.line_height) * 0.5).max(0.0),
                        label_width + 1.0,
                        action.line_height,
                    ),
                    label,
                    action,
                );
            }
            RichDocumentBlockKind::Attachment(_) => {
                let frame = ctx.snap_rect_to_pixels(bounds);
                ctx.fill_rect(frame, self.theme.palette.control);
                stroke_border(ctx, frame, 0.0, 1.0, self.theme.palette.border);
            }
            RichDocumentBlockKind::Extension(extension) => {
                let (background, _) = self.status_colors(extension.status);
                let frame = ctx.snap_rect_to_pixels(bounds);
                ctx.fill_rect(frame, background);
                stroke_border(ctx, frame, 0.0, 1.0, self.theme.palette.border);
                let expanded = self
                    .state
                    .inner
                    .borrow()
                    .expanded
                    .get(&block.id)
                    .copied()
                    .unwrap_or(extension.initially_expanded);
                let mut disclosure = self.theme.text_style(self.theme.palette.text_muted);
                disclosure.weight = FontWeight::SEMIBOLD;
                ctx.draw_text(
                    Rect::new(
                        bounds.x() + STRUCTURED_INSET,
                        bounds.y() + STRUCTURED_INSET,
                        16.0,
                        disclosure.line_height,
                    ),
                    if expanded { "▾" } else { "▸" },
                    disclosure,
                );
            }
            RichDocumentBlockKind::ThematicBreak => {
                ctx.fill_rect(
                    Rect::new(bounds.x(), bounds.y() + 4.0, bounds.width(), 1.0),
                    self.theme.palette.border,
                );
            }
            _ => {}
        }

        let text_bounds = self.text_bounds(bounds, &block.kind);
        let horizontal_offset = self.text_handle.borrow().horizontal_offset;
        let origin = self.layout_origin(bounds, &block.kind) + Vector::new(-horizontal_offset, 0.0);
        // The block's text is one layout, or a table's one for each cell.
        let single;
        let cells;
        let pieces: &[(Range<usize>, Point, &PersistentTextLayout)] =
            match (&self.table, &self.layout) {
                (Some(table), _) => {
                    cells = table
                        .cells
                        .iter()
                        .map(|cell| {
                            (
                                cell.piece.range.clone(),
                                origin + cell.piece.origin.to_vector(),
                                &cell.piece.layout,
                            )
                        })
                        .collect::<Vec<_>>();
                    &cells
                }
                (None, Some(layout)) => {
                    single = [(0..layout.text().len(), origin, layout)];
                    &single
                }
                (None, None) => return,
            };
        let text_len = pieces
            .iter()
            .map(|(range, ..)| range.end)
            .max()
            .unwrap_or(0);
        // Where a part of the block's text is drawn.
        let rects = |range: Range<usize>| {
            let mut rects = Vec::new();
            for (piece, origin, layout) in pieces {
                let start = range.start.max(piece.start);
                let end = range.end.min(piece.end);
                if start < end {
                    rects.extend(
                        layout
                            .selection_rects(start - piece.start..end - piece.start)
                            .into_iter()
                            .map(|rect| rect.translate(origin.to_vector())),
                    );
                }
            }
            rects
        };
        if let Some(layout) = &self.layout
            && !self.list_markers.is_empty()
        {
            // Each marker ends one gap before the text, on the first line
            // of its item.
            let style = self.style.list_marker.clone();
            let mut markers = self.list_markers.iter().peekable();
            let mut paragraph = None;
            for line in layout.lines() {
                if paragraph == Some(line.paragraph_index) {
                    continue;
                }
                paragraph = Some(line.paragraph_index);
                while let Some(marker) =
                    markers.next_if(|marker| marker.paragraph <= line.paragraph_index)
                {
                    if marker.paragraph < line.paragraph_index {
                        continue;
                    }
                    let column_end =
                        text_bounds.x() + self.list_column * marker.depth as f32 - LIST_MARKER_GAP;
                    ctx.draw_text(
                        Rect::new(
                            column_end - marker.width,
                            origin.y + line.rect.y(),
                            marker.width + LIST_MARKER_GAP,
                            line.rect.height(),
                        ),
                        marker.text.clone(),
                        style.clone(),
                    );
                }
            }
        }
        ctx.push_clip_rect(text_bounds);
        let selection = self.selection_range(block.id, text_len);
        if !selection.is_empty() {
            for rect in rects(selection) {
                ctx.fill_rect(rect, self.theme.palette.selection);
            }
        }
        for (_, origin, layout) in pieces {
            ctx.draw_persistent_text_layout(*origin, layout);
        }
        for range in struck_ranges(&block.kind) {
            // A line through the middle of each piece of struck text.
            for piece in rects(range) {
                let thickness = ctx.snap_width_to_pixels((piece.height() / 18.0).max(1.0));
                ctx.fill_rect(
                    ctx.snap_rect_to_pixels(Rect::new(
                        piece.x(),
                        piece.y() + piece.height() * 0.56 - thickness * 0.5,
                        piece.width(),
                        thickness,
                    )),
                    self.theme.palette.text,
                );
            }
        }
        if let Some(table) = &self.table {
            // A rule sets the header row off from the rows under it, and a
            // fainter one parts each of those from the next.
            let thickness = ctx.snap_width_to_pixels(1.0);
            let rules = table.row_edges.len().saturating_sub(2);
            for (row, edge) in table.row_edges.iter().enumerate().skip(1).take(rules) {
                let color = if row == 1 {
                    self.theme.palette.border
                } else {
                    self.theme.surfaces.border_subtle
                };
                ctx.fill_rect(
                    ctx.snap_rect_to_pixels(Rect::new(
                        origin.x,
                        origin.y + edge - thickness * 0.5,
                        table.width,
                        thickness,
                    )),
                    color,
                );
            }
        }
        if let Some(resolver) = &self.image_resolver {
            for target in inline_targets(&block.kind) {
                let InlineTarget::Image { range, image } = target else {
                    continue;
                };
                let Some(handle) = resolver(&image) else {
                    continue;
                };
                for rect in rects(range) {
                    ctx.fill_rect(rect, self.theme.palette.surface);
                    ctx.draw_image(rect, handle);
                }
            }
        }
        ctx.pop_clip();
    }

    fn describe_block(&self, ctx: &mut SemanticsCtx, block: &RichDocumentBlock) {
        let _ = self.state.revision.get();
        let role = match block.kind {
            RichDocumentBlockKind::Paragraph { .. } => SemanticsRole::Paragraph,
            RichDocumentBlockKind::Heading { .. } => SemanticsRole::Heading,
            RichDocumentBlockKind::BlockQuote { .. } => SemanticsRole::GenericContainer,
            RichDocumentBlockKind::List { .. } => SemanticsRole::List,
            RichDocumentBlockKind::CodeBlock { .. } => SemanticsRole::Code,
            RichDocumentBlockKind::Table(_) => SemanticsRole::Table,
            RichDocumentBlockKind::ThematicBreak => SemanticsRole::Separator,
            RichDocumentBlockKind::Attachment(_) => SemanticsRole::Attachment,
            RichDocumentBlockKind::Extension(_) => SemanticsRole::Status,
        };
        let node = match &block.kind {
            RichDocumentBlockKind::Paragraph { spans }
            | RichDocumentBlockKind::Heading { spans, .. }
            | RichDocumentBlockKind::BlockQuote { spans, .. } => {
                let node = ctx.push_named(role, "", &[]);
                let name = node.name.get_or_insert_default();
                name.extend(spans.iter().map(|span| span.text.as_str()));
                node
            }
            RichDocumentBlockKind::Extension(extension) => {
                ctx.push_named(role, &extension.title, &[])
            }
            _ => {
                let node = ctx.push_named(role, "", &[]);
                node.name = Some(block.plain_text());
                node
            }
        };
        match &block.kind {
            RichDocumentBlockKind::Heading { level, .. } => {
                node.description = Some(format!("Heading level {level}"));
            }
            RichDocumentBlockKind::CodeBlock { language, .. } => {
                node.description = Some(format!(
                    "{} code block",
                    language.as_deref().unwrap_or("Plain text")
                ));
            }
            RichDocumentBlockKind::Attachment(attachment) => {
                node.actions.push(SemanticsAction::Activate);
                node.description = attachment.description.clone().or_else(|| {
                    attachment
                        .media_type
                        .as_ref()
                        .map(|media_type| format!("Attachment, {media_type}"))
                });
            }
            RichDocumentBlockKind::Extension(extension) => {
                let expanded = self
                    .state
                    .inner
                    .borrow()
                    .expanded
                    .get(&block.id)
                    .copied()
                    .unwrap_or(extension.initially_expanded);
                if expanded && !extension.body.is_empty() {
                    node.value = Some(SemanticsValue::Text(extension.body.clone()));
                }
                node.state.expanded = Some(expanded);
                node.state.busy = matches!(
                    extension.status,
                    RichDocumentStatus::Pending | RichDocumentStatus::Running
                );
                node.actions.push(if expanded {
                    SemanticsAction::Collapse
                } else {
                    SemanticsAction::Expand
                });
                node.description = extension.summary.clone();
            }
            _ => {}
        }

        if let RichDocumentBlockKind::List { items, .. } = &block.kind {
            for (index, item) in items.iter().enumerate() {
                let Some(id) = self
                    .semantic_ids
                    .get(&SemanticPart::ListItem(index))
                    .copied()
                else {
                    continue;
                };
                let mut child = SemanticsNode::new(id, SemanticsRole::ListItem, ctx.bounds());
                child.parent = Some(ctx.widget_id());
                child.name = Some(item.plain_text());
                child.state.checked = item.checked.map(|checked| {
                    if checked {
                        sui_core::ToggleState::Checked
                    } else {
                        sui_core::ToggleState::Unchecked
                    }
                });
                ctx.push(child);
            }
        }

        for (index, target) in inline_targets(&block.kind).into_iter().enumerate() {
            match target {
                InlineTarget::Link {
                    destination, label, ..
                } => {
                    let Some(id) = self.semantic_ids.get(&SemanticPart::Link(index)).copied()
                    else {
                        continue;
                    };
                    let mut link = SemanticsNode::new(id, SemanticsRole::Link, ctx.bounds());
                    link.parent = Some(ctx.widget_id());
                    link.name = Some(label);
                    link.value = Some(SemanticsValue::Text(destination));
                    link.actions.push(SemanticsAction::Activate);
                    ctx.push(link);
                }
                InlineTarget::Image {
                    image: inline_image,
                    ..
                } => {
                    let Some(id) = self.semantic_ids.get(&SemanticPart::Image(index)).copied()
                    else {
                        continue;
                    };
                    let mut image = SemanticsNode::new(id, SemanticsRole::Image, ctx.bounds());
                    image.parent = Some(ctx.widget_id());
                    image.name = Some(inline_image.alt);
                    image.value = Some(SemanticsValue::Text(inline_image.source));
                    image.actions.push(SemanticsAction::Activate);
                    ctx.push(image);
                }
            }
        }

        if let RichDocumentBlockKind::CodeBlock { .. } = block.kind
            && let Some(id) = self.semantic_ids.get(&SemanticPart::Copy).copied()
        {
            let mut copy =
                SemanticsNode::new(id, SemanticsRole::Button, code_copy_rect(ctx.bounds()));
            copy.parent = Some(ctx.widget_id());
            copy.name = Some("Copy code".to_string());
            copy.description = self.copied_timer.map(|_| "Copied".to_string());
            copy.state.hovered = self.copy_hovered;
            copy.actions.push(SemanticsAction::Copy);
            ctx.push(copy);
        }
    }
}

/// Where a code block's copy control sits: at the end of the header.
fn code_copy_rect(bounds: Rect) -> Rect {
    Rect::new(
        bounds.max_x() - CODE_COPY_WIDTH - CODE_COPY_INSET,
        bounds.y() + CODE_COPY_INSET,
        CODE_COPY_WIDTH,
        CODE_HEADER_HEIGHT - CODE_COPY_INSET * 2.0,
    )
}

fn code_header_language_text_style(theme: DefaultTheme) -> TextStyle {
    text_style_for_token(
        theme.mono_text_style(theme.palette.text_muted),
        theme.text.sm,
    )
}

fn code_header_action_text_style(theme: DefaultTheme) -> TextStyle {
    text_style_for_token(
        theme.text_style(theme.palette.accent_soft_text),
        theme.text.sm,
    )
}

/// The text a block lays out, set in `style`. `list_indent` is how far each
/// level of a nested list moves its items in.
fn block_document(
    kind: &RichDocumentBlockKind,
    theme: DefaultTheme,
    style: &RichDocumentStyle,
    highlighter: &dyn RichSyntaxHighlighter,
    expanded: bool,
    list_indent: f32,
) -> TextDocument {
    let muted = || TextStyle {
        color: theme.palette.text_muted,
        ..style.body.clone()
    };
    let title = || TextStyle {
        weight: FontWeight::SEMIBOLD,
        ..style.body.clone()
    };
    match kind {
        RichDocumentBlockKind::Paragraph { spans } => {
            document_from_spans(spans, style.body.clone(), style, theme)
        }
        RichDocumentBlockKind::Heading { level, spans } => {
            document_from_spans(spans, style.heading(*level).text.clone(), style, theme)
        }
        RichDocumentBlockKind::BlockQuote { spans, .. } => {
            document_from_spans(spans, style.quote.clone(), style, theme)
        }
        RichDocumentBlockKind::List { items, .. } => {
            // The markers are drawn beside this text, not in it. Each item
            // is its own paragraphs, moved in by its level.
            let mut paragraphs = Vec::new();
            for item in items {
                let mut spans = styled_spans(&item.spans, style.body.clone(), style, theme);
                if spans.is_empty() {
                    spans.push(TextSpan::new("", style.body.clone()));
                }
                let mut item_paragraphs = document_from_text_spans(spans).paragraphs;
                for paragraph in &mut item_paragraphs {
                    paragraph.style.indent = list_indent * item.depth as f32;
                }
                paragraphs.append(&mut item_paragraphs);
            }
            if paragraphs.is_empty() {
                return document_from_text_spans(Vec::new());
            }
            TextDocument { paragraphs }
        }
        // A table lays each cell out on its own. This is its text whole, as
        // a selection copies it.
        RichDocumentBlockKind::Table(table) => {
            document_from_text_spans(vec![TextSpan::new(table_text(table).0, style.body.clone())])
        }
        RichDocumentBlockKind::CodeBlock { language, code } => {
            // The line break that ends the last line is not a line of its own.
            let code = code.strip_suffix('\n').unwrap_or(code);
            let highlights = highlighter.highlight(language.as_deref(), code);
            document_from_text_spans(syntax_spans(code, &highlights, style.code.clone(), theme))
        }
        RichDocumentBlockKind::ThematicBreak => TextDocument::new(),
        RichDocumentBlockKind::Attachment(attachment) => {
            let mut spans = vec![TextSpan::new(format!("📎 {}", attachment.name), title())];
            if let Some(description) = &attachment.description {
                spans.push(TextSpan::new(format!("\n{description}"), muted()));
            }
            document_from_text_spans(spans)
        }
        RichDocumentBlockKind::Extension(extension) => {
            let mut spans = vec![TextSpan::new(extension.title.clone(), title())];
            if let Some(summary) = &extension.summary {
                spans.push(TextSpan::new(format!("\n{summary}"), muted()));
            }
            if expanded && !extension.body.is_empty() {
                spans.push(TextSpan::new(
                    format!("\n\n{}", extension.body),
                    style.code.clone(),
                ));
            }
            document_from_text_spans(spans)
        }
    }
}

/// The marker of each item of a list: its checkbox, its number, or a bullet
/// that tells its level.
fn list_marker_texts(start: Option<u64>, items: &[RichListItem]) -> Vec<String> {
    let mut next = start.unwrap_or(1);
    items
        .iter()
        .map(|item| match (item.checked, item.number) {
            (Some(true), _) => "☑".to_string(),
            (Some(false), _) => "☐".to_string(),
            (None, Some(number)) => format!("{number}."),
            // A list built by hand, without numbers on its items, numbers
            // them in order.
            (None, None) if start.is_some() && item.depth == 0 => {
                let marker = format!("{next}.");
                next = next.saturating_add(1);
                marker
            }
            (None, None) => match item.depth {
                0 => "•",
                1 => "◦",
                _ => "▪",
            }
            .to_string(),
        })
        .collect()
}

/// Whether a block scrolls sideways when what it holds is wider than it:
/// code keeps its lines whole, and a table's columns only narrow so far.
fn scrolls_sideways(kind: &RichDocumentBlockKind) -> bool {
    matches!(
        kind,
        RichDocumentBlockKind::CodeBlock { .. } | RichDocumentBlockKind::Table(_)
    )
}

/// A table's text as a selection copies it, with the part of it that each
/// cell is: cells are a tab apart and rows a line apart, header row first.
fn table_text(table: &RichTable) -> (String, Vec<Vec<Range<usize>>>) {
    let mut text = String::new();
    let mut ranges = Vec::new();
    for (row, cells) in table.all_rows().enumerate() {
        if row > 0 {
            text.push('\n');
        }
        let mut row_ranges = Vec::with_capacity(cells.len());
        for (column, cell) in cells.iter().enumerate() {
            if column > 0 {
                text.push('\t');
            }
            let start = text.len();
            for span in &cell.spans {
                text.push_str(&span.text);
            }
            row_ranges.push(start..text.len());
        }
        ranges.push(row_ranges);
    }
    (text, ranges)
}

/// The text of one table cell: body text, changed as the style has it in
/// the header row, set to the side of its column that the column's
/// alignment names.
fn table_cell_document(
    cell: &RichTableCell,
    header: bool,
    align: RichTableAlignment,
    style: &RichDocumentStyle,
    theme: DefaultTheme,
) -> TextDocument {
    let mut base = style.body.clone();
    if header {
        style.table_header.apply(&mut base);
    }
    let mut spans = styled_spans(&cell.spans, base.clone(), style, theme);
    if spans.is_empty() {
        spans.push(TextSpan::new("", base));
    }
    let mut document = document_from_text_spans(spans);
    let align = match align {
        RichTableAlignment::Start => TextAlign::Start,
        RichTableAlignment::Center => TextAlign::Center,
        RichTableAlignment::End => TextAlign::End,
    };
    for paragraph in &mut document.paragraphs {
        paragraph.style.align = align;
    }
    document
}

/// How wide the text of each column of a table is, given what each needs
/// to keep its cells on one line and the `gap` between columns. The columns
/// take that while it fits in `available`. When it does not, those wider
/// than `floor` give up the
/// difference in proportion to how far past it they reach, and their cells
/// wrap. None goes below `floor`, so a table of many columns is wider than
/// `available` instead.
fn table_column_widths(natural: &[f32], available: f32, gap: f32, floor: f32) -> Vec<f32> {
    let gaps = gap * natural.len().saturating_sub(1) as f32;
    let available = (available - gaps).max(0.0);
    let total = natural.iter().sum::<f32>();
    if total <= available {
        return natural.to_vec();
    }
    let floors = natural
        .iter()
        .map(|width| width.min(floor))
        .collect::<Vec<_>>();
    let floor_total = floors.iter().sum::<f32>();
    let spare = (available - floor_total).max(0.0);
    let excess = total - floor_total;
    natural
        .iter()
        .zip(floors)
        .map(|(width, floor)| {
            if excess > 0.0 {
                (floor + spare * (width - floor) / excess)
                    .floor()
                    .max(floor)
            } else {
                floor
            }
        })
        .collect()
}

fn document_from_spans(
    spans: &[RichDocumentSpan],
    base: TextStyle,
    style: &RichDocumentStyle,
    theme: DefaultTheme,
) -> TextDocument {
    document_from_text_spans(styled_spans(spans, base, style, theme))
}

fn document_from_text_spans(spans: Vec<TextSpan>) -> TextDocument {
    let mut paragraphs = Vec::new();
    let mut current = Vec::new();
    let mut empty_line_style = spans
        .first()
        .map(|span| span.style.clone())
        .unwrap_or_default();

    for span in spans {
        empty_line_style = span.style.clone();
        let mut remainder = span.text.as_str();
        while let Some(newline) = remainder.find('\n') {
            if newline > 0 {
                current.push(TextSpan::new(&remainder[..newline], span.style.clone()));
            }
            if current.is_empty() {
                current.push(TextSpan::new("", span.style.clone()));
            }
            paragraphs.push(TextParagraph::from_spans(std::mem::take(&mut current)));
            remainder = &remainder[newline + 1..];
        }
        if !remainder.is_empty() {
            current.push(TextSpan::new(remainder, span.style));
        }
    }

    if current.is_empty() {
        current.push(TextSpan::new("", empty_line_style));
    }
    paragraphs.push(TextParagraph::from_spans(current));
    TextDocument { paragraphs }
}

/// The spans of a block as text: each is `base`, changed as `style` has
/// it for what the span is.
fn styled_spans(
    spans: &[RichDocumentSpan],
    base: TextStyle,
    style: &RichDocumentStyle,
    theme: DefaultTheme,
) -> Vec<TextSpan> {
    spans
        .iter()
        .map(|span| {
            let mut text = base.clone();
            if span.style.strong {
                style.strong.apply(&mut text);
            }
            if span.style.emphasis {
                style.emphasis.apply(&mut text);
            }
            match &span.kind {
                RichInlineKind::Code => style.inline_code.apply(&mut text),
                RichInlineKind::Link(_) => style.link.apply(&mut text),
                RichInlineKind::Image(_) => {
                    text.color = theme.palette.text_muted;
                    text.style = FontStyle::Italic;
                }
                RichInlineKind::Text => {}
            }
            TextSpan::new(span.text.clone(), text)
        })
        .collect()
}

fn syntax_spans(
    source: &str,
    highlights: &[RichSyntaxSpan],
    base: TextStyle,
    theme: DefaultTheme,
) -> Vec<TextSpan> {
    let mut highlights = highlights
        .iter()
        .filter_map(|span| {
            let start = clamp_boundary(source, span.range.start);
            let end = clamp_boundary(source, span.range.end).max(start);
            (start < end).then_some((start..end, span.kind))
        })
        .collect::<Vec<_>>();
    highlights.sort_by_key(|(range, _)| range.start);
    let mut output = Vec::new();
    let mut cursor = 0;
    for (range, kind) in highlights {
        if range.start < cursor {
            continue;
        }
        if cursor < range.start {
            output.push(TextSpan::new(&source[cursor..range.start], base.clone()));
        }
        let mut style = base.clone();
        style.color = syntax_color(theme, kind);
        output.push(TextSpan::new(&source[range.clone()], style));
        cursor = range.end;
    }
    if cursor < source.len() {
        output.push(TextSpan::new(&source[cursor..], base.clone()));
    }
    if output.is_empty() {
        output.push(TextSpan::new(source, base));
    }
    output
}

fn syntax_color(theme: DefaultTheme, kind: RichSyntaxTokenKind) -> sui_core::Color {
    match kind {
        RichSyntaxTokenKind::Keyword | RichSyntaxTokenKind::Header => {
            theme.palette.accent_soft_text
        }
        RichSyntaxTokenKind::String | RichSyntaxTokenKind::Added => theme.palette.success_soft_text,
        RichSyntaxTokenKind::Number | RichSyntaxTokenKind::Property => theme.palette.info_soft_text,
        RichSyntaxTokenKind::Comment => theme.palette.text_muted,
        RichSyntaxTokenKind::Type | RichSyntaxTokenKind::Function => {
            theme.palette.warning_soft_text
        }
        RichSyntaxTokenKind::Removed => theme.palette.danger_soft_text,
    }
}

/// The parts of a block's text that are struck through.
fn struck_ranges(kind: &RichDocumentBlockKind) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    visit_spans(kind, |span, range| {
        if span.style.strikethrough && !range.is_empty() {
            ranges.push(range);
        }
    });
    ranges
}

fn inline_targets(kind: &RichDocumentBlockKind) -> Vec<InlineTarget> {
    let mut targets = Vec::new();
    visit_spans(kind, |span, range| match &span.kind {
        RichInlineKind::Link(link) => targets.push(InlineTarget::Link {
            range,
            destination: link.destination.clone(),
            label: span.text.clone(),
        }),
        RichInlineKind::Image(image) => targets.push(InlineTarget::Image {
            range,
            image: image.clone(),
        }),
        RichInlineKind::Text | RichInlineKind::Code => {}
    });
    targets
}

/// Visit inline spans at their byte offsets in the laid-out text. Produce
/// ranges on demand, even for fresh blocks with no links or decoration.
fn visit_spans(
    kind: &RichDocumentBlockKind,
    mut visit: impl FnMut(&RichDocumentSpan, Range<usize>),
) {
    let mut offset = 0;
    let mut group = |spans: &[RichDocumentSpan], separator: bool| {
        offset += usize::from(separator);
        for span in spans {
            let start = offset;
            offset += span.text.len();
            visit(span, start..offset);
        }
    };
    match kind {
        RichDocumentBlockKind::Paragraph { spans }
        | RichDocumentBlockKind::Heading { spans, .. }
        | RichDocumentBlockKind::BlockQuote { spans, .. } => group(spans, false),
        RichDocumentBlockKind::List { items, .. } => {
            for (index, item) in items.iter().enumerate() {
                group(&item.spans, index > 0);
            }
        }
        RichDocumentBlockKind::Table(table) => {
            // Match table_text, including empty rows and cells.
            for (row, cells) in table.all_rows().enumerate() {
                if row > 0 {
                    group(&[], true);
                }
                for (column, cell) in cells.iter().enumerate() {
                    group(&cell.spans, column > 0);
                }
            }
        }
        _ => {}
    }
}

fn selection_range_for(
    selection: &DocumentSelection,
    block: RichBlockId,
    text_len: usize,
) -> Range<usize> {
    let (Some(anchor), Some(focus)) = (selection.anchor, selection.focus) else {
        return 0..0;
    };
    let Some(&anchor_index) = selection.positions.get(&anchor.block) else {
        return 0..0;
    };
    let Some(&focus_index) = selection.positions.get(&focus.block) else {
        return 0..0;
    };
    let Some(&block_index) = selection.positions.get(&block) else {
        return 0..0;
    };
    let ((start_index, start_offset), (end_index, end_offset)) =
        if (anchor_index, anchor.offset) <= (focus_index, focus.offset) {
            ((anchor_index, anchor.offset), (focus_index, focus.offset))
        } else {
            ((focus_index, focus.offset), (anchor_index, anchor.offset))
        };
    if block_index < start_index || block_index > end_index {
        return 0..0;
    }
    let start = if block_index == start_index {
        start_offset.min(text_len)
    } else {
        0
    };
    let end = if block_index == end_index {
        end_offset.min(text_len)
    } else {
        text_len
    };
    start.min(end)..end.max(start)
}

fn clamp_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset = offset.saturating_sub(1);
    }
    offset
}

fn scroll_delta_to_offset(delta: ScrollDelta) -> Vector {
    match delta {
        ScrollDelta::Lines(delta) => Vector::new(delta.x * 40.0, delta.y * 40.0),
        ScrollDelta::Pixels(delta) => delta,
    }
}

fn next_semantic_id() -> WidgetId {
    WidgetId::new(SYNTHETIC_RICH_DOCUMENT_TAG | NEXT_SYNTHETIC_ID.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, cell::RefCell, rc::Rc};

    use sui_core::{
        Event, ImageHandle, Point, PointerButton, PointerButtons, PointerEvent, PointerEventKind,
        PointerKind, Rect, ScrollDelta, SemanticsAction, SemanticsActionRequest, SemanticsNode,
        SemanticsRole, SemanticsValue, Size, Vector, WindowEvent, WindowId,
    };
    use sui_layout::Constraints;
    use sui_reactive::Signal;
    use sui_runtime::{
        Application, CommandDelivery, CommandTarget, MeasureCtx, RenderOutput, Runtime,
        SemanticsCtx, Widget, WindowBuilder,
    };
    use sui_scene::{Brush, RegisteredImage, SceneCommand};

    use super::{
        BlockTextHandle, CODE_COPIED_SECONDS, CODE_HEADER_HEIGHT, CODE_INSET, InlineTarget,
        LIST_MARKER_GAP, RichBlockId, RichDocumentBlock, RichDocumentBlockKind, RichDocumentModel,
        RichDocumentRenderContext, RichDocumentRendererRegistry, RichDocumentStyle,
        RichDocumentView, RichDocumentViewState, TEXT_INSET, block_document,
        code_header_action_text_style, code_header_language_text_style, inline_targets,
        list_marker_texts, struck_ranges, syntax_color, table_cell_document, table_column_widths,
        table_text,
    };
    use crate::BasicSyntaxHighlighter;
    use crate::RichSyntaxTokenKind;
    use crate::{
        DefaultTheme, RichAttachment, RichExtensionBlock, ScrollState, ScrollView, SizedBox,
        TEXT_COMMAND, TextCommand, ThemeTextToken,
    };
    use sui_text::{FontWeight, TextAlign};

    fn runtime<W>(root: W) -> (Runtime, sui_core::WindowId)
    where
        W: Widget + 'static,
    {
        let runtime = Application::new()
            .window(WindowBuilder::new().title("Rich document").root(root))
            .build()
            .expect("rich document runtime should build");
        let window_id = runtime.window_ids()[0];
        (runtime, window_id)
    }

    fn node<'a>(nodes: &'a [SemanticsNode], role: SemanticsRole, name: &str) -> &'a SemanticsNode {
        nodes
            .iter()
            .find(|node| node.role == role && node.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing {role:?} semantics named {name:?}"))
    }

    fn primary_pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
        let mut pointer = PointerEvent::new(kind, position);
        pointer.pointer_id = 7;
        pointer.button = Some(PointerButton::Primary);
        pointer.buttons = if pressed {
            PointerButtons::new(1)
        } else {
            PointerButtons::NONE
        };
        Event::Pointer(pointer)
    }

    #[test]
    fn code_header_text_styles_use_complete_small_token_pair() {
        let mut theme = DefaultTheme::default();
        theme.text.sm = ThemeTextToken {
            size: 11.0,
            line_height: 16.0,
        };

        let language = code_header_language_text_style(theme);
        let action = code_header_action_text_style(theme);

        assert_eq!(language.font_size, theme.text.sm.size);
        assert_eq!(language.line_height, theme.text.sm.line_height);
        assert_eq!(language.color, theme.palette.text_muted);
        assert_eq!(
            language.font_families,
            theme
                .mono_text_style(theme.palette.text_muted)
                .font_families
        );
        assert_eq!(action.font_size, theme.text.sm.size);
        assert_eq!(action.line_height, theme.text.sm.line_height);
        assert_eq!(action.color, theme.palette.accent_soft_text);
        assert_eq!(
            action.font_families,
            theme
                .text_style(theme.palette.accent_soft_text)
                .font_families
        );
    }

    #[test]
    fn code_block_syntax_colors_use_on_surface_status_text() {
        for theme in [
            DefaultTheme::default(),
            DefaultTheme::dark(),
            DefaultTheme::high_contrast(),
        ] {
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::String),
                theme.palette.success_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Added),
                theme.palette.success_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Number),
                theme.palette.info_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Property),
                theme.palette.info_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Type),
                theme.palette.warning_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Function),
                theme.palette.warning_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Removed),
                theme.palette.danger_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Keyword),
                theme.palette.accent_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Header),
                theme.palette.accent_soft_text
            );
            assert_eq!(
                syntax_color(theme, RichSyntaxTokenKind::Comment),
                theme.palette.text_muted
            );
        }
    }

    #[test]
    fn streaming_append_retains_completed_block_widget_identity() {
        let model = RichDocumentModel::from_markdown("# Stable\n\nStreaming");
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model.clone()));
        let first = runtime.render(window_id).unwrap();
        let heading_id = node(&first.semantics, SemanticsRole::Heading, "Stable").id;
        let paragraph_id = node(&first.semantics, SemanticsRole::Paragraph, "Streaming").id;

        model.append_markdown(" text\n\n- next");
        let second = runtime.render(window_id).unwrap();
        assert_eq!(
            node(&second.semantics, SemanticsRole::Heading, "Stable").id,
            heading_id
        );
        assert_eq!(
            node(
                &second.semantics,
                SemanticsRole::Paragraph,
                "Streaming text"
            )
            .id,
            paragraph_id
        );
        assert!(
            second
                .semantics
                .iter()
                .any(|node| node.role == SemanticsRole::List)
        );
    }

    #[test]
    fn document_semantics_expose_links_images_code_status_and_attachments() {
        let model = RichDocumentModel::from_markdown(
            "# Report\n\nRead [docs](https://example.test) and ![plot](plot.png).\n\n- one\n- [x] two\n\n```rust\nlet n = 42;\n```",
        );
        model.append_attachment(RichAttachment::new("results.csv"));
        let mut extension = RichExtensionBlock::new("tool-call", "Search");
        extension.summary = Some("3 results".to_string());
        extension.body = "structured payload".to_string();
        model.append_extension(extension);

        let opened = Rc::new(RefCell::new(Vec::new()));
        let opened_link = Rc::clone(&opened);
        let images = Rc::new(RefCell::new(Vec::new()));
        let opened_image = Rc::clone(&images);
        let (mut runtime, window_id) = runtime(
            RichDocumentView::new(model)
                .on_link(move |destination| opened_link.borrow_mut().push(destination.to_string()))
                .on_image(move |source| opened_image.borrow_mut().push(source.to_string())),
        );
        let first = runtime.render(window_id).unwrap();
        assert!(
            first
                .semantics
                .iter()
                .any(|node| node.role == SemanticsRole::Document)
        );
        assert!(
            first
                .semantics
                .iter()
                .any(|node| node.role == SemanticsRole::ListItem && node.state.checked.is_some())
        );
        assert!(
            first
                .semantics
                .iter()
                .any(|node| node.role == SemanticsRole::Attachment)
        );

        let link = node(&first.semantics, SemanticsRole::Link, "docs");
        assert_eq!(
            link.value,
            Some(SemanticsValue::Text("https://example.test".to_string()))
        );
        let link_id = link.id;
        let image_id = node(&first.semantics, SemanticsRole::Image, "plot").id;
        let copy = node(&first.semantics, SemanticsRole::Button, "Copy code");
        assert!(copy.actions.contains(&SemanticsAction::Copy));
        let copy_id = copy.id;
        let status = node(&first.semantics, SemanticsRole::Status, "Search");
        assert_eq!(status.state.expanded, Some(false));
        let status_id = status.id;

        assert!(
            runtime
                .handle_semantics_action(window_id, link_id, SemanticsActionRequest::Activate)
                .unwrap()
        );
        assert!(
            runtime
                .handle_semantics_action(window_id, image_id, SemanticsActionRequest::Activate)
                .unwrap()
        );
        assert_eq!(opened.borrow().as_slice(), &["https://example.test"]);
        assert_eq!(images.borrow().as_slice(), &["plot.png"]);

        assert!(
            runtime
                .handle_semantics_action(window_id, copy_id, SemanticsActionRequest::Copy)
                .unwrap()
        );
        assert_eq!(runtime.clipboard().text().as_deref(), Some("let n = 42;\n"));

        assert!(
            runtime
                .handle_semantics_action(window_id, status_id, SemanticsActionRequest::Expand)
                .unwrap()
        );
        let expanded = runtime.render(window_id).unwrap();
        let status = node(&expanded.semantics, SemanticsRole::Status, "Search");
        assert_eq!(status.id, status_id);
        assert_eq!(status.state.expanded, Some(true));
        assert_eq!(
            status.value,
            Some(SemanticsValue::Text("structured payload".to_string()))
        );
    }

    #[test]
    fn overflowing_code_block_scrolls_horizontally() {
        let model = RichDocumentModel::from_markdown(
            "```rust\nfn answer() -> u32 {\n    let diagnostic_context = \"a deliberately long code line that must overflow a narrow rich document viewport\";\n    42\n}\n```",
        );
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model));
        runtime
            .handle_event(
                window_id,
                Event::Window(WindowEvent::Resized(Size::new(320.0, 240.0))),
            )
            .unwrap();
        let first = runtime.render(window_id).unwrap();
        let code = first
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Code)
            .expect("code semantics");
        assert!(
            code.bounds.height() > 100.0,
            "multiline code should retain every visual line, bounds={:?}",
            code.bounds
        );
        let first_origin = first
            .frame
            .scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                SceneCommand::DrawShapedText(text) => Some(text),
                _ => None,
            })
            .max_by(|left, right| left.bounds.width().total_cmp(&right.bounds.width()))
            .map(|text| text.origin)
            .expect("code text draw");

        let code_center = Point::new(
            code.bounds.x() + code.bounds.width() * 0.5,
            code.bounds.y() + code.bounds.height() * 0.5,
        );
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, code_center);
        scroll.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(-180.0, 0.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let second = runtime.render(window_id).unwrap();
        let second_origin = second
            .frame
            .scene
            .commands()
            .iter()
            .filter_map(|command| match command {
                SceneCommand::DrawShapedText(text) => Some(text),
                _ => None,
            })
            .max_by(|left, right| left.bounds.width().total_cmp(&right.bounds.width()))
            .map(|text| text.origin)
            .expect("scrolled code text draw");

        assert!(
            second_origin.x < first_origin.x,
            "expected code origin to move left, before={first_origin:?}, after={second_origin:?}"
        );
    }

    /// A one-line code block far wider than the 320-pixel windows below.
    const LONG_CODE: &str = "```text\nlet diagnostic_context = \"a deliberately long code line that overflows a narrow rich document\";\n```";

    fn touch_pointer(kind: PointerEventKind, position: Point, delta: Vector) -> Event {
        let mut pointer = PointerEvent::new(kind, position);
        pointer.pointer_id = 11;
        pointer.pointer_kind = PointerKind::Touch;
        pointer.delta = delta;
        match kind {
            PointerEventKind::Down => {
                pointer.button = Some(PointerButton::Primary);
                pointer.buttons = PointerButtons::new(1);
            }
            PointerEventKind::Move => pointer.buttons = PointerButtons::new(1),
            PointerEventKind::Up => pointer.button = Some(PointerButton::Primary),
            _ => {}
        }
        Event::Pointer(pointer)
    }

    /// Touches `from`, drags halfway and then on to `to`, and lifts.
    fn touch_drag(runtime: &mut Runtime, window_id: WindowId, from: Point, to: Point) {
        let halfway = Point::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
        runtime
            .handle_event(
                window_id,
                touch_pointer(PointerEventKind::Down, from, Vector::ZERO),
            )
            .unwrap();
        for (previous, next) in [(from, halfway), (halfway, to)] {
            runtime
                .handle_event(
                    window_id,
                    touch_pointer(PointerEventKind::Move, next, next - previous),
                )
                .unwrap();
        }
        runtime
            .handle_event(
                window_id,
                touch_pointer(PointerEventKind::Up, to, Vector::ZERO),
            )
            .unwrap();
    }

    fn sized_runtime<W>(root: W) -> (Runtime, WindowId)
    where
        W: Widget + 'static,
    {
        let (mut runtime, window_id) = runtime(root);
        runtime
            .handle_event(
                window_id,
                Event::Window(WindowEvent::Resized(Size::new(320.0, 240.0))),
            )
            .unwrap();
        (runtime, window_id)
    }

    fn code_bounds(output: &RenderOutput) -> Rect {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Code)
            .expect("code semantics")
            .bounds
    }

    /// Where the code block's line sits, mid-height in its text area.
    fn code_line_y(code: Rect) -> f32 {
        let top = code.y() + CODE_HEADER_HEIGHT + CODE_INSET;
        (top + code.max_y() - CODE_INSET) * 0.5
    }

    fn code_text_origin(output: &RenderOutput) -> Point {
        let mut widest: Option<(f32, Point)> = None;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command
                && widest.is_none_or(|(width, _)| text.bounds.width() > width)
            {
                widest = Some((text.bounds.width(), text.origin));
            }
        });
        widest.expect("code text draw").1
    }

    fn selection_rects(output: &RenderOutput) -> Vec<Rect> {
        let selection = DefaultTheme::default().palette.selection;
        let mut rects = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRect {
                rect,
                brush: Brush::Solid(fill),
            } = command
                && *fill == selection
            {
                rects.push(*rect);
            }
        });
        rects
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.01,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn touch_drag_pans_an_overflowing_code_block_sideways() {
        let state = RichDocumentViewState::new();
        let (mut runtime, window_id) = sized_runtime(
            RichDocumentView::new(RichDocumentModel::from_markdown(LONG_CODE)).state(state.clone()),
        );
        let first = runtime.render(window_id).unwrap();
        let code = code_bounds(&first);
        let start = code_text_origin(&first);
        let from = Point::new(code.x() + code.width() * 0.75, code_line_y(code));

        // Mostly sideways, as a finger drags.
        touch_drag(
            &mut runtime,
            window_id,
            from,
            Point::new(from.x - 120.0, from.y + 10.0),
        );
        let panned = code_text_origin(&runtime.render(window_id).unwrap());
        assert_close(panned.x, start.x - 120.0);
        assert_close(panned.y, start.y);
        assert_eq!(state.selected_text(), None, "a pan selects nothing");

        // Back past the start, where the code stops.
        touch_drag(
            &mut runtime,
            window_id,
            from,
            Point::new(from.x + 200.0, from.y),
        );
        let back = code_text_origin(&runtime.render(window_id).unwrap());
        assert_close(back.x, start.x);
    }

    #[test]
    fn scrolled_code_block_selects_the_text_it_shows() {
        let (mut runtime, window_id) = sized_runtime(RichDocumentView::new(
            RichDocumentModel::from_markdown(LONG_CODE),
        ));
        let first = runtime.render(window_id).unwrap();
        let code = code_bounds(&first);
        let start = code_text_origin(&first);
        let y = code_line_y(code);
        let mut wheel = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(code.x() + code.width() * 0.5, y),
        );
        wheel.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(-60.0, 0.0)));
        let touch = Point::new(code.x() + code.width() * 0.75, y);

        for (scroll, offset) in [
            (Some(Event::Pointer(wheel)), 60.0),
            // A pan scrolls on from where the wheel left the code.
            (None, 140.0),
        ] {
            match scroll {
                Some(event) => runtime.handle_event(window_id, event).unwrap(),
                None => touch_drag(
                    &mut runtime,
                    window_id,
                    touch,
                    Point::new(touch.x - 80.0, y),
                ),
            }
            let scrolled = runtime.render(window_id).unwrap();
            assert_close(code_text_origin(&scrolled).x, start.x - offset);

            let from = Point::new(code.x() + 60.0, y);
            let to = Point::new(code.x() + 180.0, y);
            for (kind, position, pressed) in [
                (PointerEventKind::Down, from, true),
                (PointerEventKind::Move, to, true),
                (PointerEventKind::Up, to, false),
            ] {
                runtime
                    .handle_event(window_id, primary_pointer(kind, position, pressed))
                    .unwrap();
            }
            let selected = selection_rects(&runtime.render(window_id).unwrap());
            assert_eq!(selected.len(), 1, "{selected:?}");
            // Within half a glyph of where the drag went.
            assert!(
                (selected[0].x() - from.x).abs() < 6.0 && (selected[0].max_x() - to.x).abs() < 6.0,
                "selected {:?} for a drag from {} to {} scrolled by {offset}",
                selected[0],
                from.x,
                to.x
            );
        }
    }

    #[test]
    fn upright_touch_drag_on_a_code_block_selects_instead_of_panning() {
        let state = RichDocumentViewState::new();
        let (mut runtime, window_id) = sized_runtime(
            RichDocumentView::new(RichDocumentModel::from_markdown(format!(
                "{LONG_CODE}\n\nAfter the code."
            )))
            .state(state.clone()),
        );
        let first = runtime.render(window_id).unwrap();
        let code = code_bounds(&first);
        let start = code_text_origin(&first);
        let paragraph = node(
            &first.semantics,
            SemanticsRole::Paragraph,
            "After the code.",
        );
        let from = Point::new(code.x() + 120.0, code_line_y(code));

        touch_drag(
            &mut runtime,
            window_id,
            from,
            Point::new(from.x - 20.0, paragraph.bounds.y() + 10.0),
        );

        let output = runtime.render(window_id).unwrap();
        assert_close(code_text_origin(&output).x, start.x);
        let selected = state.selected_text().expect("an upright drag selects");
        assert!(selected.contains("After"), "selected {selected:?}");
    }

    #[test]
    fn code_block_pans_inside_a_scroll_view_that_scrolls_upright_drags() {
        let markdown = std::iter::once(LONG_CODE.to_string())
            .chain((1..=12).map(|index| format!("Paragraph {index}")))
            .collect::<Vec<_>>()
            .join("\n\n");
        let scroll = ScrollState::new();
        let (mut runtime, window_id) = sized_runtime(
            SizedBox::new().size(Size::new(320.0, 200.0)).child(
                ScrollView::vertical(RichDocumentView::new(RichDocumentModel::from_markdown(
                    markdown,
                )))
                .state(scroll.clone()),
            ),
        );
        let first = runtime.render(window_id).unwrap();
        let code = code_bounds(&first);
        let start = code_text_origin(&first);
        // In the code block's margin, below its text.
        let from = Point::new(code.x() + code.width() * 0.75, code.max_y() - 4.0);

        touch_drag(
            &mut runtime,
            window_id,
            from,
            Point::new(from.x - 100.0, from.y),
        );
        let panned = code_text_origin(&runtime.render(window_id).unwrap());
        assert_close(panned.x, start.x - 100.0);
        assert_eq!(scroll.current_offset(), Vector::ZERO);

        touch_drag(
            &mut runtime,
            window_id,
            from,
            Point::new(from.x, from.y - 60.0),
        );
        assert_eq!(scroll.current_offset(), Vector::new(0.0, 60.0));
        let output = runtime.render(window_id).unwrap();
        assert_close(code_text_origin(&output).x, panned.x);
    }

    #[test]
    fn inline_image_resolver_paints_registered_image() {
        let handle = ImageHandle::new(71);
        let model = RichDocumentModel::from_markdown("![plot](asset:plot)");
        let mut application = Application::new();
        application
            .register_image(
                handle,
                RegisteredImage::from_rgba8(8, 8, vec![255; 8 * 8 * 4]).unwrap(),
            )
            .unwrap();
        let mut runtime =
            application
                .window(WindowBuilder::new().title("Inline image").root(
                    RichDocumentView::new(model).image_resolver(move |image| {
                        (image.source == "asset:plot").then_some(handle)
                    }),
                ))
                .build()
                .unwrap();
        let output = runtime.render(runtime.window_ids()[0]).unwrap();
        let mut draws = 0;
        output.frame.scene.visit_commands(&mut |command| {
            if matches!(command, SceneCommand::DrawImage { source, .. } if source.image == handle) {
                draws += 1;
            }
        });
        assert_eq!(draws, 1);
    }

    #[test]
    fn pointer_drag_selects_text_across_multiple_blocks() {
        let model = RichDocumentModel::from_markdown("# First block\n\nSecond block");
        let state = RichDocumentViewState::new();
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model).state(state.clone()));
        let first = runtime.render(window_id).unwrap();
        let heading = node(&first.semantics, SemanticsRole::Heading, "First block");
        let paragraph = node(&first.semantics, SemanticsRole::Paragraph, "Second block");
        let start = Point::new(heading.bounds.x() + 4.0, heading.bounds.y() + 4.0);
        let end = Point::new(
            paragraph.bounds.max_x() - 4.0,
            paragraph.bounds.y() + paragraph.bounds.height() * 0.5,
        );

        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Down, start, true),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Move, end, true),
            )
            .unwrap();
        runtime
            .handle_event(window_id, primary_pointer(PointerEventKind::Up, end, false))
            .unwrap();

        let selected = state.selected_text().expect("cross-block selection");
        assert!(selected.contains("First block"), "selected {selected:?}");
        assert!(selected.contains("Second block"), "selected {selected:?}");

        runtime.handle_command(
            CommandTarget::FocusedWidget(window_id),
            CommandDelivery::Directed,
            TEXT_COMMAND,
            TextCommand::Copy,
        );
        assert_eq!(
            runtime.clipboard().text().as_deref(),
            Some(selected.as_str())
        );
    }

    /// Where each text of a frame is drawn, with the width of its ink.
    fn text_draws(output: &RenderOutput) -> Vec<(Point, f32)> {
        let mut draws = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command {
                draws.push((text.origin, text.bounds.width()));
            }
        });
        draws
    }

    fn list_kind(markdown: &str) -> RichDocumentBlockKind {
        RichDocumentModel::from_markdown(markdown)
            .blocks()
            .into_iter()
            .map(|block| block.kind)
            .find(|kind| matches!(kind, RichDocumentBlockKind::List { .. }))
            .expect("a list block")
    }

    #[test]
    fn list_items_wrap_under_their_text_beside_a_marker_column() {
        let model = RichDocumentModel::from_markdown(
            "9. A first item that is long enough to wrap onto more lines of a narrow document\n\
             10. Second",
        );
        let (mut runtime, window_id) = runtime(
            SizedBox::new()
                .width(260.0)
                .child(RichDocumentView::new(model)),
        );
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let list = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::List)
            .expect("list semantics")
            .bounds;
        let mut draws = text_draws(&output);
        assert_eq!(draws.len(), 3, "the items' text and one marker each");
        draws.sort_by(|left, right| right.1.total_cmp(&left.1));
        let (text, text_width) = draws[0];
        let mut markers = draws[1..].to_vec();
        markers.sort_by(|left, right| left.0.y.total_cmp(&right.0.y));
        let (nine, nine_width) = markers[0];
        let (ten, ten_width) = markers[1];

        // Every line of the list is one text laid out from the same edge, so
        // a wrapped line starts under its item's first, clear of the markers.
        let column = text.x - list.x() - TEXT_INSET;
        assert!(
            column >= ten_width + LIST_MARKER_GAP - 0.5,
            "the column holds the wider marker and the gap: {column} for {ten_width}"
        );
        assert!(text_width <= list.width() - column - TEXT_INSET * 2.0 + 0.5);
        assert!(
            ten.x >= list.x() + TEXT_INSET - 0.5
                && ten.x + ten_width <= text.x - LIST_MARKER_GAP + 0.5,
            "the wider marker fills the column up to the gap: {ten:?} before {text:?}"
        );
        assert!(
            ten_width > nine_width && nine.x > ten.x,
            "markers end at the same edge, so the narrower one starts further in"
        );
        assert_close(nine.y, text.y);
        let line_height = DefaultTheme::default().body_text_style().line_height;
        assert!(
            ten.y >= nine.y + line_height * 2.0 - 0.5,
            "the second marker follows the first item's wrapped lines: {nine:?} {ten:?}"
        );
    }

    #[test]
    fn list_text_leaves_markers_to_the_column_and_keeps_link_offsets() {
        let kind = list_kind("- plain\n- see [docs](https://example.com/docs)\n- [x] done");
        let RichDocumentBlockKind::List { start, items } = &kind else {
            unreachable!("list_kind returns a list");
        };
        assert_eq!(list_marker_texts(*start, items), ["•", "•", "☑"]);
        let ordered = list_kind("3. three\n4. four");
        let RichDocumentBlockKind::List { start, items } = &ordered else {
            unreachable!("list_kind returns a list");
        };
        assert_eq!(list_marker_texts(*start, items), ["3.", "4."]);

        let text = block_document(
            &kind,
            DefaultTheme::default(),
            &RichDocumentStyle::article(DefaultTheme::default()),
            &BasicSyntaxHighlighter,
            false,
            0.0,
        )
        .plain_text();
        assert_eq!(text, "plain\nsee docs\ndone");
        let links = inline_targets(&kind)
            .into_iter()
            .filter_map(|target| match target {
                InlineTarget::Link { range, .. } => Some(range),
                InlineTarget::Image { .. } => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links.len(), 1);
        assert_eq!(&text[links[0].clone()], "docs");
    }

    #[test]
    fn nested_list_items_move_in_by_a_column_per_level() {
        let markdown =
            "- outer\n  - an inner item that is long enough to wrap onto another line\n- last";
        let kind = list_kind(markdown);
        let RichDocumentBlockKind::List { start, items } = &kind else {
            unreachable!("list_kind returns a list");
        };
        assert_eq!(list_marker_texts(*start, items), ["•", "◦", "•"]);
        let document = block_document(
            &kind,
            DefaultTheme::default(),
            &RichDocumentStyle::article(DefaultTheme::default()),
            &BasicSyntaxHighlighter,
            false,
            20.0,
        );
        assert_eq!(
            document
                .paragraphs
                .iter()
                .map(|paragraph| paragraph.style.indent)
                .collect::<Vec<_>>(),
            [0.0, 20.0, 0.0],
            "each level moves its text in by one column"
        );

        let (mut runtime, window_id) = runtime(SizedBox::new().width(260.0).child(
            RichDocumentView::new(RichDocumentModel::from_markdown(markdown)),
        ));
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let list = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::List)
            .expect("list semantics")
            .bounds;
        let mut draws = text_draws(&output);
        assert_eq!(draws.len(), 4, "the items' text and one marker each");
        draws.sort_by(|left, right| right.1.total_cmp(&left.1));
        let text = draws[0].0;
        let mut markers = draws[1..].to_vec();
        markers.sort_by(|left, right| left.0.y.total_cmp(&right.0.y));
        let (outer, inner, last) = (markers[0].0, markers[1].0, markers[2].0);
        let column = text.x - list.x() - TEXT_INSET;
        assert_close(last.x, outer.x);
        assert!(
            (inner.x - outer.x - column).abs() < 4.0,
            "the inner marker sits one column in: {outer:?} {inner:?} with column {column}"
        );
        let line_height = DefaultTheme::default().body_text_style().line_height;
        assert!(
            last.y >= inner.y + line_height * 2.0 - 0.5,
            "the inner item wraps inside its indent: {inner:?} {last:?}"
        );
    }

    fn table_kind(markdown: &str) -> RichDocumentBlockKind {
        RichDocumentModel::from_markdown(markdown)
            .blocks()
            .into_iter()
            .map(|block| block.kind)
            .find(|kind| matches!(kind, RichDocumentBlockKind::Table(_)))
            .expect("a table block")
    }

    /// Where the ink of each piece of shaped text is drawn, in drawing order.
    fn text_ink(output: &RenderOutput) -> Vec<Rect> {
        let mut ink = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command {
                ink.push(text.translated_bounds());
            }
        });
        ink
    }

    fn fills(output: &RenderOutput, color: sui_core::Color) -> Vec<Rect> {
        let mut rects = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::FillRect {
                rect,
                brush: Brush::Solid(fill),
            } = command
                && *fill == color
            {
                rects.push(*rect);
            }
        });
        rects
    }

    fn table_bounds(output: &RenderOutput) -> Rect {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Table)
            .expect("table semantics")
            .bounds
    }

    fn middle(rect: Rect) -> f32 {
        rect.y() + rect.height() * 0.5
    }

    fn drag(runtime: &mut Runtime, window_id: WindowId, from: Point, to: Point) {
        for event in [
            primary_pointer(PointerEventKind::Down, from, true),
            primary_pointer(PointerEventKind::Move, to, true),
            primary_pointer(PointerEventKind::Up, to, false),
        ] {
            runtime.handle_event(window_id, event).unwrap();
        }
    }

    #[test]
    fn table_columns_take_what_their_cells_need_and_share_what_is_short() {
        let gap = 20.0;
        // With room for both, each column is as wide as its widest cell.
        assert_eq!(
            table_column_widths(&[40.0, 60.0], 400.0, gap, 84.0),
            [40.0, 60.0]
        );
        // With too little, the wide column gives way and the narrow one
        // keeps what it needs.
        assert_eq!(
            table_column_widths(&[40.0, 900.0], 300.0 + gap, gap, 84.0),
            [40.0, 260.0]
        );
        // Two wide columns give way in proportion and fill the room.
        let widths = table_column_widths(&[300.0, 900.0], 600.0 + gap, gap, 84.0);
        assert!(widths[0] > 84.0 && widths[0] < widths[1], "{widths:?}");
        let total = widths.iter().sum::<f32>();
        assert!(total <= 600.0 && total > 598.0, "{widths:?}");
        // No column goes below the floor: the table is wider than its room.
        assert_eq!(
            table_column_widths(&[200.0; 6], 300.0, gap, 84.0),
            [84.0; 6]
        );
    }

    #[test]
    fn table_text_keeps_cells_a_tab_apart_and_its_link_and_strike_offsets() {
        let kind = table_kind(
            "| Tool | Guide |\n|--|--:|\n| sui | [docs](https://example.com) |\n| ~~old~~ | gone |",
        );
        let RichDocumentBlockKind::Table(table) = &kind else {
            unreachable!("table_kind finds a table");
        };
        let (text, ranges) = table_text(table);
        assert_eq!(text, "Tool\tGuide\nsui\tdocs\nold\tgone");
        assert_eq!(text, kind.plain_text(), "the view and the model agree");
        assert_eq!(&text[ranges[1][1].clone()], "docs");

        let links = inline_targets(&kind)
            .into_iter()
            .filter_map(|target| match target {
                InlineTarget::Link { range, .. } => Some(range),
                InlineTarget::Image { .. } => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links.len(), 1);
        assert_eq!(&text[links[0].clone()], "docs");
        let struck = struck_ranges(&kind);
        assert_eq!(struck.len(), 1);
        assert_eq!(&text[struck[0].clone()], "old");

        // A cell is body text, heavier in the header row, set to the side
        // its column names.
        let theme = DefaultTheme::default();
        let style = RichDocumentStyle::article(theme);
        let align = table.alignments[1];
        let header = table_cell_document(&table.header[1], true, align, &style, theme);
        let body = table_cell_document(&table.rows[1][1], false, align, &style, theme);
        assert_eq!(
            header.paragraphs[0].spans[0].style.weight,
            FontWeight::SEMIBOLD
        );
        assert_eq!(body.paragraphs[0].spans[0].style, theme.body_text_style());
        assert_eq!(header.paragraphs[0].style.align, TextAlign::End);
        assert_eq!(body.paragraphs[0].style.align, TextAlign::End);
    }

    #[test]
    fn table_cells_wrap_in_columns_that_fit_the_block() {
        let model = RichDocumentModel::from_markdown(
            "| Setting | What it does |\n|--|--|\n\
             | placement | Chooses the nodes that hold each replica of a file |\n\
             | quorum | Sets how many must agree |",
        );
        let (mut runtime, window_id) = runtime(
            SizedBox::new()
                .width(260.0)
                .child(RichDocumentView::new(model)),
        );
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let table = table_bounds(&output);
        let theme = DefaultTheme::default();
        let line_height = theme.body_text_style().line_height;
        let row = line_height + RichDocumentStyle::article(theme).table_row_inset * 2.0;

        // Six cells, drawn row by row, all within the block.
        let ink = text_ink(&output);
        assert_eq!(ink.len(), 6);
        for cell in &ink {
            assert!(
                cell.x() >= table.x() && cell.max_x() <= table.max_x() + 0.5,
                "{cell:?} is outside {table:?}"
            );
        }
        // The long cell wraps under itself, in its own column.
        assert!(ink[3].height() > line_height, "{:?}", ink[3]);
        assert!((ink[3].x() - ink[1].x()).abs() < 1.5);
        assert!((ink[5].x() - ink[1].x()).abs() < 1.5);
        assert!(ink[1].x() > ink[0].max_x() && ink[3].x() > ink[2].max_x());

        // A rule under the header row, and a fainter one between the rows
        // under it, which the wrapped cell pushes down.
        let header_rule = fills(&output, theme.palette.border);
        assert_eq!(header_rule.len(), 1);
        assert!((header_rule[0].y() - (table.y() + TEXT_INSET + row)).abs() <= 1.0);
        let row_rule = fills(&output, theme.surfaces.border_subtle);
        assert_eq!(row_rule.len(), 1);
        assert!(row_rule[0].y() >= header_rule[0].y() + row + line_height - 1.0);
        assert!(table.max_y() >= row_rule[0].y() + row + TEXT_INSET - 1.0);

        // Everything fits, so there is nothing to pan.
        let mut scroll = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(table.x() + 20.0, table.y() + 10.0),
        );
        scroll.scroll_delta = Some(sui_core::ScrollDelta::Pixels(Vector::new(-60.0, 0.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        assert_eq!(text_ink(&runtime.render(window_id).unwrap()), ink);
    }

    #[test]
    fn table_columns_set_their_cells_to_the_side_they_name() {
        let model = RichDocumentModel::from_markdown(
            "| Name | Qty | State |\n|:--|--:|:-:|\n| Bolt | 12 | in stock |\n| Hex nut | 7 | low |",
        );
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model));
        runtime.render(window_id).unwrap();
        let ink = text_ink(&runtime.render(window_id).unwrap());
        assert_eq!(ink.len(), 9);
        let column = |index: usize| [ink[index], ink[index + 3], ink[index + 6]];
        for cell in column(0) {
            assert!((cell.x() - ink[0].x()).abs() < 1.5, "starts line up");
        }
        for cell in column(1) {
            assert!((cell.max_x() - ink[1].max_x()).abs() < 1.5, "ends line up");
        }
        let center = |rect: Rect| rect.x() + rect.width() * 0.5;
        for cell in column(2) {
            assert!(
                (center(cell) - center(ink[2])).abs() < 1.5,
                "middles line up"
            );
        }
    }

    #[test]
    fn table_selection_reads_its_cells_in_order() {
        let model = RichDocumentModel::from_markdown(
            "| Name | Qty |\n|:--|--:|\n| Bolt | 12 |\n| Hex nut | 7 |",
        );
        let state = RichDocumentViewState::new();
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model).state(state.clone()));
        runtime.render(window_id).unwrap();
        let ink = text_ink(&runtime.render(window_id).unwrap());

        // From the first cell to past the end of the last one.
        drag(
            &mut runtime,
            window_id,
            Point::new(ink[0].x(), middle(ink[0])),
            Point::new(ink[5].max_x() + 3.0, middle(ink[5])),
        );
        assert_eq!(
            state.selected_text().as_deref(),
            Some("Name\tQty\nBolt\t12\nHex nut\t7")
        );
        let selection = DefaultTheme::default().palette.selection;
        assert_eq!(
            fills(&runtime.render(window_id).unwrap(), selection).len(),
            6,
            "each cell marks its own text"
        );

        // Within one cell, and no further than it.
        drag(
            &mut runtime,
            window_id,
            Point::new(ink[4].x(), middle(ink[4])),
            Point::new(ink[4].max_x() + 3.0, middle(ink[4])),
        );
        assert_eq!(state.selected_text().as_deref(), Some("Hex nut"));
        assert_eq!(
            fills(&runtime.render(window_id).unwrap(), selection).len(),
            1
        );

        // From the middle of one row into the next.
        drag(
            &mut runtime,
            window_id,
            Point::new(ink[3].x() - 1.0, middle(ink[3])),
            Point::new(ink[4].max_x() + 3.0, middle(ink[4])),
        );
        assert_eq!(state.selected_text().as_deref(), Some("12\nHex nut"));
    }

    #[test]
    fn table_link_opens_from_its_cell() {
        let model = RichDocumentModel::from_markdown(
            "| Tool | Guide |\n|--|--|\n| sui | [docs](https://example.com) |",
        );
        let opened = Rc::new(RefCell::new(Vec::new()));
        let opened_link = Rc::clone(&opened);
        let (mut runtime, window_id) =
            runtime(RichDocumentView::new(model).on_link(move |destination| {
                opened_link.borrow_mut().push(destination.to_string())
            }));
        runtime.render(window_id).unwrap();
        let ink = text_ink(&runtime.render(window_id).unwrap());
        let link = Point::new(ink[3].x() + ink[3].width() * 0.5, middle(ink[3]));
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Down, link, true),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Up, link, false),
            )
            .unwrap();
        assert_eq!(*opened.borrow(), ["https://example.com"]);
    }

    #[test]
    fn document_shows_the_text_cursor_over_text_and_the_pointer_over_a_link_that_opens() {
        use sui_core::CursorIcon;
        let source = "| Tool | Guide |\n|--|--|\n| sui | [docs](https://example.com) |";
        let cursors = |view: RichDocumentView| {
            let (mut runtime, window_id) = runtime(view);
            runtime.render(window_id).unwrap();
            let ink = text_ink(&runtime.render(window_id).unwrap());
            let mut hover = |point| {
                runtime
                    .handle_event(
                        window_id,
                        primary_pointer(PointerEventKind::Move, point, false),
                    )
                    .unwrap();
                runtime.window_cursor_state(window_id).unwrap().icon
            };
            let text = hover(Point::new(
                ink[2].x() + ink[2].width() * 0.5,
                middle(ink[2]),
            ));
            let link = hover(Point::new(
                ink[3].x() + ink[3].width() * 0.5,
                middle(ink[3]),
            ));
            let past = hover(Point::new(ink[3].max_x() + 200.0, middle(ink[3]) + 200.0));
            (text, link, past)
        };

        let opens = RichDocumentView::new(RichDocumentModel::from_markdown(source)).on_link(|_| {});
        assert_eq!(
            cursors(opens),
            (CursorIcon::Text, CursorIcon::Pointer, CursorIcon::Default)
        );
        // A link that nothing opens is text like the rest.
        let plain = RichDocumentView::new(RichDocumentModel::from_markdown(source));
        assert_eq!(
            cursors(plain),
            (CursorIcon::Text, CursorIcon::Text, CursorIcon::Default)
        );
    }

    #[test]
    fn table_of_more_columns_than_fit_scrolls_sideways() {
        let model = RichDocumentModel::from_markdown(
            "| First column | Second column | Third column | Fourth column | Fifth column |\n\
             |--|--|--|--|--|\n\
             | first value | second value | third value | fourth value | fifth value |",
        );
        let (mut runtime, window_id) = runtime(
            SizedBox::new()
                .width(220.0)
                .child(RichDocumentView::new(model)),
        );
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let table = table_bounds(&output);
        let before = text_ink(&output);
        assert_eq!(before.len(), 10);
        assert!(
            before[4].x() > table.max_x(),
            "the last column starts past the block: {:?}",
            before[4]
        );

        // The columns stay wide enough to read, so a wheel pans the table.
        let mut scroll = PointerEvent::new(
            PointerEventKind::Scroll,
            Point::new(table.x() + 20.0, table.y() + 10.0),
        );
        scroll.scroll_delta = Some(sui_core::ScrollDelta::Pixels(Vector::new(-60.0, 0.0)));
        runtime
            .handle_event(window_id, Event::Pointer(scroll))
            .unwrap();
        let after = text_ink(&runtime.render(window_id).unwrap());
        assert!(
            (before[0].x() - after[0].x() - 60.0).abs() < 0.5,
            "the table moved from {:?} to {:?}",
            before[0],
            after[0]
        );
    }

    #[test]
    fn table_takes_rows_as_they_stream_in() {
        let model = RichDocumentModel::from_markdown("| Name | Qty |\n|--|--:|\n| Bolt | 12 |");
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model.clone()));
        runtime.render(window_id).unwrap();
        let first = runtime.render(window_id).unwrap();
        let before = text_ink(&first);
        assert_eq!(before.len(), 4);

        // A longer cell arrives: the first column widens for it, and the
        // cells already there stay where their rows are.
        assert!(model.append_markdown("\n| Hexagonal nut | 7 |"));
        runtime.render(window_id).unwrap();
        let second = runtime.render(window_id).unwrap();
        let after = text_ink(&second);
        assert_eq!(after.len(), 6);
        assert!(table_bounds(&second).height() > table_bounds(&first).height());
        assert!((after[0].x() - before[0].x()).abs() < 0.5);
        assert!((after[2].y() - before[2].y()).abs() < 0.5);
        assert!(
            after[1].max_x() > before[1].max_x() + 10.0,
            "the second column moved over: {:?} then {:?}",
            before[1],
            after[1]
        );
        assert!((after[5].max_x() - after[1].max_x()).abs() < 1.5);
    }

    #[test]
    fn selected_list_text_names_the_items_it_spans() {
        let mut handle = BlockTextHandle::new(RichBlockId(1));
        handle.text = "alpha\nbeta\ngamma".to_string();
        handle.prefixes = vec![
            (0, "1. ".to_string()),
            (6, "2. ".to_string()),
            (11, "3. ".to_string()),
        ];
        let all = 0..handle.text.len();
        assert_eq!(
            handle.selected_text(all, false).as_deref(),
            Some("1. alpha\n2. beta\n3. gamma")
        );
        assert_eq!(
            handle.selected_text(0..5, false).as_deref(),
            Some("alpha"),
            "a selection inside one item is the item's own text"
        );
        assert_eq!(
            handle.selected_text(2..10, false).as_deref(),
            Some("pha\n2. beta"),
            "an item entered midway has no marker; the next one does"
        );
        assert_eq!(
            handle.selected_text(0..3, true).as_deref(),
            Some("1. alp"),
            "a selection arriving from an earlier block enters the first item at its start"
        );
        assert_eq!(handle.selected_text(0..99, false), None);
    }

    #[test]
    fn selecting_a_whole_document_copies_list_markers() {
        let model = RichDocumentModel::from_markdown("Steps:\n\n1. Build\n2. Ship");
        let state = RichDocumentViewState::new();
        let (mut runtime, window_id) = runtime(RichDocumentView::new(model).state(state.clone()));
        let first = runtime.render(window_id).unwrap();
        let paragraph = node(&first.semantics, SemanticsRole::Paragraph, "Steps:");
        let list = first
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::List)
            .expect("list semantics")
            .bounds;
        let start = Point::new(paragraph.bounds.x() + 2.0, paragraph.bounds.y() + 4.0);
        let end = Point::new(list.max_x() - 4.0, list.max_y() - 4.0);
        for (kind, position, pressed) in [
            (PointerEventKind::Down, start, true),
            (PointerEventKind::Move, end, true),
            (PointerEventKind::Up, end, false),
        ] {
            runtime
                .handle_event(window_id, primary_pointer(kind, position, pressed))
                .unwrap();
        }
        assert_eq!(
            state.selected_text().as_deref(),
            Some("Steps:\n\n1. Build\n2. Ship")
        );
    }

    #[test]
    fn code_block_ends_on_its_last_line() {
        let kind = RichDocumentModel::from_markdown("```text\none\ntwo\n```")
            .blocks()
            .into_iter()
            .map(|block| block.kind)
            .find(|kind| matches!(kind, RichDocumentBlockKind::CodeBlock { .. }))
            .expect("a code block");
        let RichDocumentBlockKind::CodeBlock { code, .. } = &kind else {
            unreachable!("filtered to a code block");
        };
        assert_eq!(code, "one\ntwo\n", "the model keeps the code as written");
        let document = block_document(
            &kind,
            DefaultTheme::default(),
            &RichDocumentStyle::article(DefaultTheme::default()),
            &BasicSyntaxHighlighter,
            false,
            0.0,
        );
        assert_eq!(document.plain_text(), "one\ntwo");
        assert_eq!(
            document.paragraphs.len(),
            2,
            "no empty line follows the last"
        );

        let (mut runtime, window_id) = runtime(RichDocumentView::new(
            RichDocumentModel::from_markdown("```text\none\ntwo\n```"),
        ));
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let line_height = DefaultTheme::default()
            .mono_text_style(DefaultTheme::default().palette.text)
            .line_height;
        assert_close(
            code_bounds(&output).height(),
            CODE_HEADER_HEIGHT + CODE_INSET * 2.0 + line_height * 2.0,
        );
    }

    #[test]
    fn struck_text_is_drawn_with_a_line_through_it() {
        let kind = RichDocumentModel::from_markdown("keep ~~gone~~ stay")
            .blocks()
            .remove(0)
            .kind;
        let text = block_document(
            &kind,
            DefaultTheme::default(),
            &RichDocumentStyle::article(DefaultTheme::default()),
            &BasicSyntaxHighlighter,
            false,
            0.0,
        )
        .plain_text();
        let ranges = struck_ranges(&kind);
        assert_eq!(ranges.len(), 1);
        assert_eq!(&text[ranges[0].clone()], "gone");

        let lines = |markdown: &str| {
            let (mut runtime, window_id) = runtime(SizedBox::new().width(320.0).child(
                RichDocumentView::new(RichDocumentModel::from_markdown(markdown)),
            ));
            runtime.render(window_id).unwrap();
            let output = runtime.render(window_id).unwrap();
            let paragraph = output
                .semantics
                .iter()
                .find(|node| node.role == SemanticsRole::Paragraph)
                .expect("paragraph semantics")
                .bounds;
            let ink = DefaultTheme::default().palette.text;
            let mut lines = Vec::new();
            output.frame.scene.visit_commands(&mut |command| {
                if let SceneCommand::FillRect {
                    rect,
                    brush: Brush::Solid(fill),
                } = command
                    && *fill == ink
                    && rect.height() <= 2.0
                {
                    lines.push(*rect);
                }
            });
            (paragraph, lines)
        };
        let (paragraph, struck) = lines("keep ~~gone~~ stay");
        assert_eq!(struck.len(), 1, "one line through the struck word");
        let line = struck[0];
        assert!(
            line.x() > paragraph.x() + 10.0 && line.max_x() < paragraph.max_x(),
            "the line covers the struck word, not the words around it: {line:?}"
        );
        assert!(line.y() > paragraph.y() && line.max_y() < paragraph.max_y());
        assert!(lines("keep gone stay").1.is_empty());
    }

    #[test]
    fn code_copy_control_presses_like_a_button_and_says_it_copied() {
        let (mut runtime, window_id) = runtime(RichDocumentView::new(
            RichDocumentModel::from_markdown("```text\none\n```"),
        ));
        runtime.render(window_id).unwrap();
        let output = runtime.render(window_id).unwrap();
        let control = node(&output.semantics, SemanticsRole::Button, "Copy code").bounds;
        let code = code_bounds(&output);
        assert!(
            control.y() >= code.y()
                && control.max_y() <= code.y() + CODE_HEADER_HEIGHT
                && control.max_x() <= code.max_x(),
            "the control sits in the header: {control:?} in {code:?}"
        );
        let over = Point::new(
            control.x() + control.width() * 0.5,
            control.y() + control.height() * 0.5,
        );
        let copy_node = |runtime: &mut Runtime| {
            let output = runtime.render(window_id).unwrap();
            node(&output.semantics, SemanticsRole::Button, "Copy code").clone()
        };

        runtime
            .handle_event(
                window_id,
                Event::Pointer(PointerEvent::new(PointerEventKind::Move, over)),
            )
            .unwrap();
        assert!(copy_node(&mut runtime).state.hovered);

        // A press that leaves the control before it is let go copies nothing.
        let away = Point::new(code.x() + 20.0, code.max_y() + 40.0);
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Down, over, true),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Up, away, false),
            )
            .unwrap();
        assert_eq!(copy_node(&mut runtime).description, None);

        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Down, over, true),
            )
            .unwrap();
        runtime
            .handle_event(
                window_id,
                primary_pointer(PointerEventKind::Up, over, false),
            )
            .unwrap();
        assert_eq!(runtime.clipboard().text().as_deref(), Some("one\n"));
        assert_eq!(
            copy_node(&mut runtime).description.as_deref(),
            Some("Copied")
        );

        runtime.tick(CODE_COPIED_SECONDS + 0.1);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event).unwrap();
        }
        assert_eq!(
            copy_node(&mut runtime).description,
            None,
            "the answer gives way to the control again"
        );
    }

    #[test]
    fn document_style_sets_heading_sizes_and_the_space_between_blocks() {
        let markdown = "# Title\n\nBody\n\n## Section\n\nMore";
        let blocks = |view: RichDocumentView| {
            let (mut runtime, window_id) = runtime(view);
            runtime.render(window_id).unwrap();
            let output = runtime.render(window_id).unwrap();
            let bounds = |role, name: &str| node(&output.semantics, role, name).bounds;
            (
                bounds(SemanticsRole::Heading, "Title"),
                bounds(SemanticsRole::Paragraph, "Body"),
                bounds(SemanticsRole::Heading, "Section"),
            )
        };
        let theme = DefaultTheme::default();
        let article = RichDocumentStyle::article(theme);
        let compact = RichDocumentStyle::compact(theme);

        // A view that is given no style sets its document as an article.
        let (title, body, section) = blocks(RichDocumentView::new(
            RichDocumentModel::from_markdown(markdown),
        ));
        assert_close(title.y(), 0.0);
        // A line of large type can be a little deeper than its line height.
        let article_title = title.height();
        let line = article.headings[0].text.line_height + TEXT_INSET * 2.0;
        assert!(
            (line..line + 1.5).contains(&article_title),
            "{article_title}"
        );
        assert_close(body.y() - title.max_y(), article.block_gap);
        assert_close(section.y() - body.max_y(), article.block_gap);

        // Compact headings are smaller, and one that is not the first block
        // has its space above.
        let (title, body, section) = blocks(
            RichDocumentView::new(RichDocumentModel::from_markdown(markdown))
                .style(RichDocumentStyle::compact),
        );
        assert_close(title.y(), 0.0);
        let line = compact.headings[0].text.line_height + TEXT_INSET * 2.0;
        assert!(
            (line..line + 1.5).contains(&title.height()),
            "{}",
            title.height()
        );
        assert!(title.height() < article_title - 4.0);
        assert_close(body.y() - title.max_y(), compact.block_gap);
        assert_close(
            section.y() - body.max_y(),
            compact.block_gap + compact.headings[1].space_above,
        );
    }

    #[test]
    fn document_style_says_what_spans_change_of_their_text() {
        let theme = DefaultTheme::default();
        let mut style = RichDocumentStyle::article(theme);
        style.strong.weight = Some(FontWeight::SEMIBOLD);
        style.link.color = Some(theme.palette.danger_soft_text);
        style.link.weight = None;
        style.inline_code.color = None;
        let kind = |markdown: &str| {
            RichDocumentModel::from_markdown(markdown)
                .blocks()
                .remove(0)
                .kind
        };
        let document = |markdown: &str| {
            block_document(
                &kind(markdown),
                theme,
                &style,
                &BasicSyntaxHighlighter,
                false,
                0.0,
            )
        };

        let paragraph = document("plain **strong** [link](https://example.com) `code`");
        let span = |text: &str| {
            paragraph.paragraphs[0]
                .spans
                .iter()
                .find(|span| span.text == text)
                .unwrap_or_else(|| panic!("no span {text:?}"))
                .style
                .clone()
        };
        assert_eq!(span("plain "), style.body);
        assert_eq!(span("strong").weight, FontWeight::SEMIBOLD);
        assert_eq!(span("link").color, theme.palette.danger_soft_text);
        assert_eq!(span("link").weight, style.body.weight);
        assert_eq!(span("code").color, style.body.color);
        assert_eq!(span("code").font_families, Some(theme.fonts.mono.into()));

        // A span in a heading keeps the heading's size.
        let heading = document("# A [linked](https://example.com) title");
        for span in &heading.paragraphs[0].spans {
            assert_eq!(span.style.font_size, style.headings[0].text.font_size);
        }
    }

    #[test]
    fn document_style_spaces_the_columns_and_rows_of_a_table() {
        let ink = |view: RichDocumentView| {
            let (mut runtime, window_id) = runtime(view);
            runtime.render(window_id).unwrap();
            text_ink(&runtime.render(window_id).unwrap())
        };
        let model = || RichDocumentModel::from_markdown("| Name | Qty |\n|--|--|\n| Bolt | 12 |");
        let article = RichDocumentStyle::article(DefaultTheme::default());
        let plain = ink(RichDocumentView::new(model()));
        let spaced = ink(
            RichDocumentView::new(model()).style(|theme| RichDocumentStyle {
                table_column_gap: 60.0,
                table_row_inset: 15.0,
                ..RichDocumentStyle::article(theme)
            }),
        );
        let wider = 60.0 - article.table_column_gap;
        let deeper = 15.0 - article.table_row_inset;
        assert_close(spaced[1].x() - plain[1].x(), wider);
        assert_close(spaced[0].y() - plain[0].y(), deeper);
        assert_close(spaced[2].y() - plain[2].y(), deeper * 3.0);
    }

    #[test]
    fn document_style_follows_the_theme_and_reaches_block_renderers() {
        let theme = Rc::new(Cell::new(DefaultTheme::default()));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let registry = RichDocumentRendererRegistry::new();
        registry.register("paragraph", {
            let seen = Rc::clone(&seen);
            move |context: RichDocumentRenderContext| {
                seen.borrow_mut().push(context.style.clone());
                SizedBox::new()
            }
        });
        let mut view = RichDocumentView::new(RichDocumentModel::from_markdown("# Title\n\nBody"))
            .renderer_registry(registry)
            .theme_when({
                let theme = Rc::clone(&theme);
                move || theme.get()
            })
            .style(RichDocumentStyle::compact);
        view.sync_blocks();
        let compact = RichDocumentStyle::compact(theme.get());
        assert_eq!(*view.style, compact);
        assert_eq!(*seen.borrow(), [compact]);

        // The theme's ramp grows: the style is made again from it, and the
        // blocks are built again for the new style.
        let mut larger = theme.get();
        larger.text.xl = ThemeTextToken {
            size: 30.0,
            line_height: 40.0,
        };
        theme.set(larger);
        view.sync_blocks();
        assert_eq!(view.style.headings[0].text.font_size, 30.0);
        assert_eq!(seen.borrow().len(), 2);
        assert_eq!(seen.borrow()[1], RichDocumentStyle::compact(larger));

        // Nothing changed: the blocks stay as they are.
        view.sync_blocks();
        assert_eq!(seen.borrow().len(), 2);
    }

    struct ExtensionProbe {
        block: Signal<RichDocumentBlock>,
        measures: Option<Rc<Cell<usize>>>,
    }

    impl Widget for ExtensionProbe {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let _ = ctx.observe(&self.block);
            if let Some(measures) = &self.measures {
                measures.set(measures.get() + 1);
            }
            constraints.clamp(Size::new(160.0, 32.0))
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let block = self.block.get();
            let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Status, ctx.bounds());
            node.name = Some(format!("Custom: {}", block.plain_text()));
            ctx.push(node);
        }
    }

    #[test]
    fn extension_registry_updates_payload_without_replacing_renderer_widget() {
        let registry = RichDocumentRendererRegistry::new();
        registry.register(
            "extension:tool-call",
            |context: RichDocumentRenderContext| ExtensionProbe {
                block: context.block,
                measures: None,
            },
        );
        let model = RichDocumentModel::new();
        let id = model.append_extension(RichExtensionBlock::new("tool-call", "Pending"));
        let (mut runtime, window_id) =
            runtime(RichDocumentView::new(model.clone()).renderer_registry(registry));
        let first = runtime.render(window_id).unwrap();
        let widget_id = node(&first.semantics, SemanticsRole::Status, "Custom: Pending").id;

        let mut completed = RichExtensionBlock::new("tool-call", "Complete");
        completed.body = "42".to_string();
        assert!(model.update_structured(id, RichDocumentBlockKind::Extension(completed)));
        let second = runtime.render(window_id).unwrap();
        assert_eq!(
            node(
                &second.semantics,
                SemanticsRole::Status,
                "Custom: Complete\n42"
            )
            .id,
            widget_id
        );
    }

    fn scroll_to(runtime: &mut Runtime, window: WindowId, state: &ScrollState, y: f32) {
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
        wheel.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(
            0.0,
            state.current_offset().y - y,
        )));
        runtime.handle_event(window, Event::Pointer(wheel)).unwrap();
    }

    #[test]
    fn viewport_paint_matches_full_document_across_scroll_and_streaming() {
        use sui_render_wgpu::WgpuRenderer;
        let source = (0..256)
            .map(|i| format!("Paragraph {i} **bold** and ~~struck~~"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let model = RichDocumentModel::from_markdown(source);
        let mut views = [false, true].map(|enabled| {
            let scroll = ScrollState::new();
            let (runtime, window) = sized_runtime(
                SizedBox::new().size(Size::new(280.0, 180.0)).child(
                    ScrollView::vertical(
                        RichDocumentView::new(model.clone()).viewport_paint(enabled),
                    )
                    .state(scroll.clone()),
                ),
            );
            (runtime, window, scroll, WgpuRenderer::new())
        });
        for (step, offset) in [0.0, 81.5, 3200.0, 0.0, 1e6].into_iter().enumerate() {
            if step == 3 {
                model.append_markdown(" more\n\nLast paragraph");
            }
            let mut frames = Vec::new();
            for (runtime, window, scroll, renderer) in &mut views {
                if step > 0 {
                    scroll_to(runtime, *window, scroll, offset);
                }
                let output = runtime.render(*window).unwrap();
                assert_close(scroll.current_offset().y, offset.min(scroll.max_offset().y));
                if matches!(step, 1 | 2) {
                    let owner = output
                        .semantics
                        .iter()
                        .find(|n| n.role == SemanticsRole::ScrollView)
                        .unwrap()
                        .id;
                    assert!(output.frame.layer_updates.iter().any(|update| {
                        update.owner == owner
                            && update.kind == sui_scene::SceneLayerUpdateKind::Content
                    }));
                }
                renderer.render(&output.frame).unwrap();
                let pixels = renderer.capture_rgba(*window).unwrap();
                frames.push((
                    output,
                    pixels,
                    scroll.content_size(),
                    scroll.current_offset(),
                ));
            }
            let (full, full_pixels, full_size, full_offset) = &frames[0];
            let (visible, pixels, size, offset) = &frames[1];
            assert_eq!(full_size, size);
            assert_eq!(full_offset, offset);
            assert_eq!(full_pixels.pixels(), pixels.pixels(), "step {step}");
            assert!(text_draws(full).len() >= 256);
            assert!((1..20).contains(&text_draws(visible).len()));
            let ids: std::collections::HashMap<_, _> = visible
                .semantics
                .iter()
                .zip(&full.semantics)
                .map(|(actual, expected)| (actual.id, expected.id))
                .collect();
            assert_eq!(visible.semantics.len(), full.semantics.len());
            for (actual, expected) in visible.semantics.iter().zip(&full.semantics) {
                let mut actual = actual.clone();
                actual.id = ids[&actual.id];
                actual.parent = actual.parent.map(|id| ids[&id]);
                assert_eq!(&actual, expected, "step {step}");
            }
        }
    }

    #[test]
    fn viewport_paint_keeps_all_blocks_in_a_separately_moving_layer() {
        let model = RichDocumentModel::from_markdown("body\n\n".repeat(64));
        let scroll = ScrollState::new();
        let (mut runtime, window) = sized_runtime(
            SizedBox::new().size(Size::new(240.0, 100.0)).child(
                ScrollView::vertical(RichDocumentView::new(model))
                    .retain_content_layer()
                    .state(scroll.clone()),
            ),
        );
        let first = runtime.render(window).unwrap();
        assert_eq!(text_draws(&first).len(), 64);
        scroll_to(&mut runtime, window, &scroll, 300.0);
        let next = runtime.render(window).unwrap();
        assert_eq!(text_draws(&next).len(), 64);
        assert!(
            next.frame
                .layer_updates
                .iter()
                .any(|u| u.kind == sui_scene::SceneLayerUpdateKind::Transform)
        );
    }

    #[test]
    fn viewport_paint_keeps_scrolled_links_and_document_wide_selection() {
        let source = (0..128)
            .map(|i| format!("[Link {i}](https://example.test/{i})"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let scroll = ScrollState::new();
        let state = RichDocumentViewState::new();
        let opened = Rc::new(RefCell::new(Vec::new()));
        let doc = RichDocumentView::new(RichDocumentModel::from_markdown(source))
            .state(state.clone())
            .on_link({
                let opened = Rc::clone(&opened);
                move |destination| opened.borrow_mut().push(destination.to_owned())
            });
        let (mut runtime, window) = sized_runtime(ScrollView::vertical(doc).state(scroll.clone()));
        let initial = runtime.render(window).unwrap();
        let link = node(&initial.semantics, SemanticsRole::Link, "Link 90");
        scroll_to(&mut runtime, window, &scroll, link.bounds.y() - 14.0);
        let scrolled = runtime.render(window).unwrap();
        let moved = node(&scrolled.semantics, SemanticsRole::Link, "Link 90");
        assert_eq!(link.id, moved.id);
        assert_close(moved.bounds.y(), 14.0);
        let point = Point::new(12.0, middle(moved.bounds));
        for (kind, pressed) in [
            (PointerEventKind::Down, true),
            (PointerEventKind::Up, false),
        ] {
            runtime
                .handle_event(window, primary_pointer(kind, point, pressed))
                .unwrap();
        }
        assert_eq!(*opened.borrow(), ["https://example.test/90"]);
        runtime.handle_command(
            CommandTarget::FocusedWidget(window),
            CommandDelivery::Directed,
            TEXT_COMMAND,
            TextCommand::SelectAll,
        );
        assert_eq!(
            state.selected_text().unwrap(),
            (0..128)
                .map(|i| format!("Link {i}"))
                .collect::<Vec<_>>()
                .join("\n\n")
        );
    }

    #[test]
    fn viewport_paint_keeps_offscreen_custom_renderers_and_image_callbacks() {
        struct Custom(Rc<Cell<usize>>);
        impl Widget for Custom {
            fn measure(&mut self, _: &mut MeasureCtx, _: Constraints) -> Size {
                Size::new(40.0, 40.0)
            }

            fn paint(&self, _: &mut sui_runtime::PaintCtx) {
                self.0.set(self.0.get() + 1);
            }
        }
        let model = RichDocumentModel::from_markdown("body\n\n".repeat(100));
        model.append_extension(RichExtensionBlock::new("probe", "offscreen"));
        model.append_markdown("![plot](asset:plot)");
        let paints = Rc::new(Cell::new(0));
        let images = Rc::new(Cell::new(0));
        let registry = RichDocumentRendererRegistry::new();
        registry.register("extension:probe", {
            let paints = Rc::clone(&paints);
            move |_| Custom(Rc::clone(&paints))
        });
        let view = RichDocumentView::new(model)
            .renderer_registry(registry)
            .image_resolver({
                let images = Rc::clone(&images);
                move |_| {
                    images.set(images.get() + 1);
                    None
                }
            });
        let (mut runtime, window) = sized_runtime(ScrollView::vertical(view));
        let frame = runtime.render(window).unwrap();
        assert!(text_draws(&frame).len() < 20);
        assert_eq!(paints.get(), 1);
        assert_eq!(images.get(), 1);
    }

    #[test]
    fn shrinking_document_releases_its_gutter_and_scroll_offset() {
        let model = RichDocumentModel::from_markdown("long line ".repeat(100));
        let state = ScrollState::new();
        let (mut runtime, window_id) = runtime(SizedBox::new().size(Size::new(240.0, 80.0)).child(
            ScrollView::vertical(RichDocumentView::new(model.clone())).state(state.clone()),
        ));
        runtime.render(window_id).unwrap();
        model.append_markdown("more");
        runtime.render(window_id).unwrap();
        assert!(state.viewport_size().width < 240.0);
        state.set_offset(Vector::new(0.0, 60.0));
        model.set_markdown("short");
        runtime.render(window_id).unwrap();
        assert_eq!(state.viewport_size(), Size::new(240.0, 80.0));
        assert_eq!(state.current_offset(), Vector::ZERO);
    }

    #[test]
    fn scrolling_document_reuses_prefix_measurements_when_the_tail_changes() {
        let registry = RichDocumentRendererRegistry::new();
        let measures = Rc::new(Cell::new(0));
        let renderer_measures = Rc::clone(&measures);
        registry.register(
            "extension:tool-call",
            move |context: RichDocumentRenderContext| ExtensionProbe {
                block: context.block,
                measures: Some(Rc::clone(&renderer_measures)),
            },
        );
        let model = RichDocumentModel::new();
        for _ in 0..32 {
            model.append_extension(RichExtensionBlock::new("tool-call", "Stable prefix"));
        }
        model.append_markdown("Streaming");
        let state = ScrollState::new();
        let view = RichDocumentView::new(model.clone()).renderer_registry(registry);
        let (mut runtime, window_id) = runtime(
            SizedBox::new()
                .size(Size::new(240.0, 80.0))
                .child(ScrollView::vertical(view).state(state.clone())),
        );
        runtime.render(window_id).unwrap();
        assert!(state.viewport_size().width < 240.0);
        let height = state.content_size().height;
        measures.set(0);
        model.append_markdown(" more");
        runtime.render(window_id).unwrap();
        assert!(
            measures.get() < 32,
            "the overflow probe must stop at the viewport"
        );
        measures.set(0);
        model.append_markdown(&" words that wrap onto several lines".repeat(8));
        runtime.render(window_id).unwrap();
        assert_eq!(measures.get(), 0);
        assert!(state.content_size().height > height);

        let height = state.content_size().height;
        model.append_markdown("\n\nNew paragraph");
        runtime.render(window_id).unwrap();
        assert_eq!(measures.get(), 0, "adding a sibling keeps the prefix clean");
        assert!(state.content_size().height > height);
    }

    #[test]
    fn coalesced_block_change_and_append_remeasure_only_the_changed_renderer() {
        let registry = RichDocumentRendererRegistry::new();
        let measures = Rc::new(Cell::new(0));
        registry.register("extension:tool-call", {
            let measures = Rc::clone(&measures);
            move |context: RichDocumentRenderContext| ExtensionProbe {
                block: context.block,
                measures: Some(Rc::clone(&measures)),
            }
        });
        let model = RichDocumentModel::new();
        let changed = model.append_extension(RichExtensionBlock::new("tool-call", "Pending"));
        model.append_extension(RichExtensionBlock::new("tool-call", "Stable"));
        let (mut runtime, window) =
            runtime(RichDocumentView::new(model.clone()).renderer_registry(registry));
        let first = runtime.render(window).unwrap();
        let id = node(&first.semantics, SemanticsRole::Status, "Custom: Pending").id;
        measures.set(0);
        model.update_structured(
            changed,
            RichDocumentBlockKind::Extension(RichExtensionBlock::new("tool-call", "Ready")),
        );
        model.append_markdown("Next");
        let next = runtime.render(window).unwrap();
        assert_eq!(measures.get(), 1);
        assert_eq!(
            node(&next.semantics, SemanticsRole::Status, "Custom: Ready").id,
            id
        );
    }

    #[test]
    fn skipped_revisions_reconnect_a_recreated_block_with_the_same_origin() {
        let model = RichDocumentModel::from_markdown("First\n\nOld");
        let mut view = RichDocumentView::new(model.clone());
        view.sync_blocks();
        let ids: Vec<_> = view.blocks.iter().map(|b| b.id).collect();
        let first_pod = view.blocks[0].pod.id();
        let old_signal = view.blocks[1].value.source_id();
        model.set_markdown("First");
        model.append_markdown("\n\nNew");
        view.sync_blocks();
        assert!(view.blocks.iter().map(|b| b.id).eq(ids));
        assert_eq!(view.blocks[0].pod.id(), first_pod);
        assert_ne!(view.blocks[1].value.source_id(), old_signal);
        model.append_markdown(" text");
        assert_eq!(view.blocks[1].value.get().plain_text(), "New text");
    }

    #[test]
    fn tail_update_does_not_remeasure_retained_prefix_renderer() {
        let registry = RichDocumentRendererRegistry::new();
        let measures = Rc::new(Cell::new(0));
        let renderer_measures = Rc::clone(&measures);
        registry.register(
            "extension:tool-call",
            move |context: RichDocumentRenderContext| ExtensionProbe {
                block: context.block,
                measures: Some(Rc::clone(&renderer_measures)),
            },
        );
        let model = RichDocumentModel::new();
        model.append_extension(RichExtensionBlock::new("tool-call", "Stable prefix"));
        model.append_markdown("Streaming");
        let (mut runtime, window_id) =
            runtime(RichDocumentView::new(model.clone()).renderer_registry(registry));
        runtime.render(window_id).unwrap();
        let initial_measures = measures.get();

        model.append_markdown(" tail");
        runtime.render(window_id).unwrap();
        assert_eq!(measures.get(), initial_measures);
    }
}

#[cfg(test)]
#[path = "layout_reuse_tests.rs"]
mod layout_reuse_tests;

#[cfg(test)]
mod theme_scope_tests {
    use super::*;
    use crate::theme_scope_testing::assert_follows_theme_scope;

    const DOCUMENT: &str = "# Title

Some *text* with a [link](https://example.com).

```rust
fn main() {}
```

> A quote
";

    #[test]
    fn rich_documents_take_the_theme_of_their_scope() {
        assert_follows_theme_scope(
            || RichDocumentView::new(RichDocumentModel::from_markdown(DOCUMENT)),
            RichDocumentView::theme,
        );
        // A style made from the theme is made from the theme the view
        // inherits.
        assert_follows_theme_scope(
            || {
                RichDocumentView::new(RichDocumentModel::from_markdown(DOCUMENT))
                    .style(RichDocumentStyle::compact)
            },
            RichDocumentView::theme,
        );
    }
}
