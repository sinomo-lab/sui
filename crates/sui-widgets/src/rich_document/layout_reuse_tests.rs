//! A block keeps its text layout while what it was laid out from is
//! unchanged, and lays its text out again when any of it changes.
//!
//! Each test lays a document out through a runtime. The window's root does
//! not paint what it holds unless a test asks it to, so what a frame asks
//! the text system's layout cache for is what measuring asks. A counting
//! highlighter tells how often code was highlighted.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use sui_core::{
    CustomEvent, Event, InvalidationKind, InvalidationRequest, InvalidationTarget, Point,
    PointerButton, PointerButtons, PointerEvent, PointerEventKind, Rect, SemanticsNode,
    SemanticsRole, Size, WindowEvent, WindowId,
};
use sui_layout::Constraints;
use sui_reactive::Signal;
use sui_runtime::{
    Application, ArrangeCtx, EventCtx, MeasureCtx, PaintCtx, RenderOutput, Runtime,
    SceneStatisticsDetailMode, SemanticsCtx, Widget, WidgetPod, WidgetPodMutVisitor,
    WidgetPodVisitor, WindowBuilder, set_window_scene_statistics_detail_mode,
};
use sui_scene::{Brush, SceneCommand};
use sui_text::{BUNDLED_NOTO_SANS_REGULAR_FONT, PersistentTextLayout, TextFlowDirection, TextLine};

use super::{
    BlockTextHandle, CODE_INSET, DefaultBlockView, RichBlockId, RichDocumentBlock,
    RichDocumentBlockKind, RichDocumentModel, RichDocumentRendererRegistry, RichDocumentStyle,
    RichDocumentView, RichDocumentViewState, RichSyntaxHighlighter, RichSyntaxSpan,
};
use crate::{
    BasicSyntaxHighlighter, DefaultTheme, RichAttachment, RichExtensionBlock, RichSyntaxTokenKind,
    ThemeTextToken,
};

/// What a frame asked the layout cache for: every layout it asked for, and
/// those the cache did not have, which were shaped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    layouts: usize,
    shaped: usize,
}

const NOTHING: Asked = Asked {
    layouts: 0,
    shaped: 0,
};

/// A paragraph, and a table of four cells.
const PARAGRAPH_AND_TABLE: &str = "A paragraph\n\n| Name | Qty |\n|--|--:|\n| Bolt | 12 |";

/// The size of the test windows.
const WINDOW: Size = Size::new(320.0, 240.0);
/// A root that gets this event asks for a measure of its whole window.
const MEASURE_WINDOW: &str = "layout-reuse.measure-window";
/// A root that gets this event asks for a measure of the view it holds,
/// and of nothing above it.
const MEASURE_VIEW: &str = "layout-reuse.measure-view";

type BlockEdit = Box<dyn FnOnce(&mut DefaultBlockView)>;

/// What a test tells the root of its window, and what the root tells back.
#[derive(Clone)]
struct Controls {
    /// Set to a new value to have the root measured again. The runtime then
    /// measures everything below the root again, changed or not.
    changed: Signal<u64>,
    /// The room the root gives what it holds, where not the window's.
    width: Rc<Cell<Option<f32>>>,
    height: Rc<Cell<Option<f32>>>,
    /// Heights at which the root asks what it holds for its size before it
    /// measures it, the way a flex column does.
    probes: Rc<RefCell<Vec<f32>>>,
    /// Changes made to a block in place before it is next measured.
    edits: Rc<RefCell<Vec<BlockEdit>>>,
    /// The size the last measure came to.
    measured: Rc<Cell<Size>>,
}

impl Controls {
    fn new() -> Self {
        Self {
            changed: Signal::new(0),
            width: Rc::new(Cell::new(None)),
            height: Rc::new(Cell::new(None)),
            probes: Rc::new(RefCell::new(Vec::new())),
            edits: Rc::new(RefCell::new(Vec::new())),
            measured: Rc::new(Cell::new(Size::ZERO)),
        }
    }

    fn edit(&self, edit: impl FnOnce(&mut DefaultBlockView) + 'static) {
        self.edits.borrow_mut().push(Box::new(edit));
    }
}

/// What a test window shows: a document, or one block that the test can
/// reach into.
enum Subject {
    View(WidgetPod),
    Block(Box<DefaultBlockView>),
}

struct Stage {
    subject: Subject,
    controls: Controls,
    painted: bool,
    size: Size,
}

impl Widget for Stage {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        let Event::Custom(custom) = event else {
            return;
        };
        let target = match (custom.kind.as_str(), &self.subject) {
            (MEASURE_WINDOW, _) => InvalidationTarget::Window(ctx.window_id()),
            (MEASURE_VIEW, Subject::View(view)) => InvalidationTarget::Widget(view.id()),
            _ => return,
        };
        ctx.request(InvalidationRequest::new(target, InvalidationKind::Measure));
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let _ = ctx.observe(&self.controls.changed);
        let max = Size::new(
            self.controls.width.get().unwrap_or(constraints.max.width),
            self.controls.height.get().unwrap_or(constraints.max.height),
        );
        let room = Constraints::new(Size::ZERO, max);
        self.size = match &mut self.subject {
            Subject::View(view) => {
                for height in self.controls.probes.borrow().iter() {
                    let probe = Constraints::new(Size::ZERO, Size::new(max.width, *height));
                    view.probe_measure(ctx, probe);
                }
                view.measure(ctx, room)
            }
            Subject::Block(block) => {
                for edit in self.controls.edits.borrow_mut().drain(..) {
                    edit(block);
                }
                block.measure(ctx, room)
            }
        };
        self.controls.measured.set(self.size);
        constraints.max
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        let bounds = Rect::from_origin_size(bounds.origin, self.size);
        match &mut self.subject {
            Subject::View(view) => view.arrange(ctx, bounds),
            Subject::Block(block) => block.arrange(ctx, bounds),
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if !self.painted {
            return;
        }
        match &self.subject {
            Subject::View(view) => view.paint(ctx),
            Subject::Block(block) => block.paint(ctx),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        match &self.subject {
            Subject::View(view) => view.semantics(ctx),
            Subject::Block(block) => block.semantics(ctx),
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if let Subject::View(view) = &self.subject {
            visitor.visit(view);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if let Subject::View(view) = &mut self.subject {
            visitor.visit(view);
        }
    }
}

struct Frame {
    output: RenderOutput,
    asked: Asked,
}

struct Window {
    runtime: Runtime,
    id: WindowId,
    controls: Controls,
    /// The cache's hits and misses at the last frame.
    counted: (usize, usize),
}

impl Window {
    /// A window that shows `view`, and its first frame.
    fn view(view: RichDocumentView) -> (Self, Frame) {
        Self::open(Subject::View(WidgetPod::new(view)), false, Controls::new())
    }

    /// The same, with what the view draws in the frame.
    fn painted(view: RichDocumentView) -> (Self, Frame) {
        Self::open(Subject::View(WidgetPod::new(view)), true, Controls::new())
    }

    /// A window that shows one block, and its first frame.
    fn block(block: TestBlock) -> (Self, Frame) {
        Self::block_with(block, Controls::new())
    }

    fn block_with(block: TestBlock, controls: Controls) -> (Self, Frame) {
        Self::open(Subject::Block(Box::new(block.view)), false, controls)
    }

    fn open(subject: Subject, painted: bool, controls: Controls) -> (Self, Frame) {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Layout reuse").root(Stage {
                subject,
                controls: controls.clone(),
                painted,
                size: Size::ZERO,
            }))
            .build()
            .expect("runtime should build");
        let id = runtime.window_ids()[0];
        // The frames of a window report the layout cache's counters only
        // in this mode.
        set_window_scene_statistics_detail_mode(id, SceneStatisticsDetailMode::Detailed);
        runtime
            .handle_event(id, Event::Window(WindowEvent::Resized(WINDOW)))
            .unwrap();
        let mut window = Self {
            runtime,
            id,
            controls,
            counted: (0, 0),
        };
        let first = window.frame();
        (window, first)
    }

    /// Draws a frame and tells what the text system was asked for since
    /// the frame before.
    fn frame(&mut self) -> Frame {
        let output = self.runtime.render(self.id).unwrap();
        let cache = output.diagnostics.text_caches.runtime_layout;
        let (hits, misses) = self.counted;
        self.counted = (cache.hits, cache.misses);
        Frame {
            asked: Asked {
                layouts: cache.hits + cache.misses - hits - misses,
                shaped: cache.misses - misses,
            },
            output,
        }
    }

    /// A frame in which everything is measured again, with nothing else
    /// changed than what the test changed before.
    fn measured_again(&mut self) -> Frame {
        self.controls.changed.set(self.controls.changed.get() + 1);
        self.frame()
    }

    fn send(&mut self, event: Event) {
        self.runtime.handle_event(self.id, event).unwrap();
    }
}

/// A highlighter that counts its calls and answers by its revision.
#[derive(Clone, Default)]
struct CountingHighlighter {
    calls: Rc<Cell<usize>>,
    revision: Rc<Cell<u64>>,
}

impl RichSyntaxHighlighter for CountingHighlighter {
    fn highlight(&self, language: Option<&str>, source: &str) -> Vec<RichSyntaxSpan> {
        self.calls.set(self.calls.get() + 1);
        if self.revision.get() == 0 {
            return BasicSyntaxHighlighter.highlight(language, source);
        }
        // As a grammar that finished loading would: the same code, told
        // apart differently.
        vec![RichSyntaxSpan {
            range: 0..source.len().min(1),
            kind: RichSyntaxTokenKind::Comment,
        }]
    }

    fn revision(&self) -> u64 {
        self.revision.get()
    }
}

/// One block of a document as the view builds it, with what the view keeps
/// of it.
struct TestBlock {
    view: DefaultBlockView,
    signal: Signal<RichDocumentBlock>,
    handle: Rc<RefCell<BlockTextHandle>>,
}

impl TestBlock {
    /// The first block of `markdown`.
    fn new(markdown: &str) -> Self {
        Self::with_highlighter(markdown, Rc::new(BasicSyntaxHighlighter))
    }

    fn with_highlighter(markdown: &str, highlighter: Rc<dyn RichSyntaxHighlighter>) -> Self {
        Self::of(first_block(markdown), highlighter)
    }

    fn of(block: RichDocumentBlock, highlighter: Rc<dyn RichSyntaxHighlighter>) -> Self {
        let theme = DefaultTheme::default();
        let signal = Signal::new(block.clone());
        let handle = Rc::new(RefCell::new(BlockTextHandle::new(block.id)));
        let view = DefaultBlockView::new(
            signal.clone(),
            RichDocumentViewState::new(),
            Rc::clone(&handle),
            Rc::new(theme),
            Rc::new(RichDocumentStyle::article(theme)),
            Rc::new(RefCell::new(highlighter)),
            None,
            None,
            None,
            None,
        );
        Self {
            view,
            signal,
            handle,
        }
    }
}

fn first_block(markdown: &str) -> RichDocumentBlock {
    RichDocumentModel::from_markdown(markdown)
        .blocks()
        .remove(0)
}

/// A document with a block of every kind the view lays text out for.
fn every_kind() -> (RichDocumentModel, RichBlockId) {
    let model = RichDocumentModel::from_markdown(
        "# Title\n\nA paragraph with *emphasis* and a [link](https://example.test) that is \
         long enough to wrap in a narrow window.\n\n> A quote\n\n- first\n- second\n  - nested\n\n\
         ```rust\nfn main() {}\n```\n\n| Name | Qty |\n|--|--:|\n| Bolt | 12 |\n\n---",
    );
    model.append_attachment(RichAttachment::new("results.csv"));
    let mut extension = RichExtensionBlock::new("tool-call", "Search");
    extension.summary = Some("3 results".to_string());
    extension.body = "first\nsecond\nthird".to_string();
    let extension = model.append_extension(extension);
    (model, extension)
}

/// Where every block of a frame is, by what it is and says.
fn blocks(output: &RenderOutput) -> Vec<(SemanticsRole, Option<String>, Rect)> {
    output
        .semantics
        .iter()
        .filter(|node| node.role != SemanticsRole::Document)
        .map(|node| (node.role.clone(), node.name.clone(), node.bounds))
        .collect()
}

fn block_node<'a>(output: &'a RenderOutput, role: &SemanticsRole) -> &'a SemanticsNode {
    output
        .semantics
        .iter()
        .find(|node| node.role == *role)
        .unwrap_or_else(|| panic!("no {role:?} in the frame"))
}

fn pointer(kind: PointerEventKind, position: Point, pressed: bool) -> Event {
    let mut pointer = PointerEvent::new(kind, position);
    pointer.pointer_id = 3;
    pointer.button = Some(PointerButton::Primary);
    pointer.buttons = if pressed {
        PointerButtons::new(1)
    } else {
        PointerButtons::NONE
    };
    Event::Pointer(pointer)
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

/// Where a frame draws text, and how wide.
fn text_draws(output: &RenderOutput) -> Vec<(Point, f32)> {
    let mut draws = Vec::new();
    output.frame.scene.visit_commands(&mut |command| {
        if let SceneCommand::DrawShapedText(text) = command {
            draws.push((text.origin, text.bounds.width()));
        }
    });
    draws
}

/// What selection, copy and hit tests read of a block.
#[derive(Debug, PartialEq)]
struct HandleText {
    text: String,
    prefixes: Vec<(usize, String)>,
    layout: Option<LaidOut>,
    pieces: Vec<(std::ops::Range<usize>, Rect, Point, LaidOut)>,
    bounds: Rect,
    origin: Point,
    max_horizontal_offset: f32,
    copied: Option<String>,
}

/// A layout by what it holds. Its ID names the fonts of its text system,
/// so layouts of two windows are never equal as a whole.
type LaidOut = (String, Size, Vec<TextLine>);

fn laid_out(layout: &PersistentTextLayout) -> LaidOut {
    let measurement = layout.measurement();
    (
        layout.text().to_string(),
        Size::new(measurement.width, measurement.height),
        layout.lines().to_vec(),
    )
}

fn handle_text(handle: &Rc<RefCell<BlockTextHandle>>) -> HandleText {
    let handle = handle.borrow();
    HandleText {
        text: handle.text.clone(),
        prefixes: handle.prefixes.clone(),
        layout: handle.layout.as_ref().map(laid_out),
        pieces: handle
            .pieces
            .iter()
            .map(|piece| {
                (
                    piece.range.clone(),
                    piece.area,
                    piece.origin,
                    laid_out(&piece.layout),
                )
            })
            .collect(),
        bounds: handle.bounds,
        origin: handle.origin,
        max_horizontal_offset: handle.max_horizontal_offset,
        copied: handle.selected_text(0..handle.text.len(), false),
    }
}

// A block measured again with nothing changed asks for nothing, calls the
// highlighter not at all and comes to the size it had.
#[test]
fn an_unchanged_block_asks_the_text_system_for_nothing() {
    let highlighter = CountingHighlighter::default();
    let (model, _) = every_kind();
    let (mut window, first) =
        Window::view(RichDocumentView::new(model).syntax_highlighter(highlighter.clone()));
    assert!(first.asked.shaped > 0, "{:?}", first.asked);
    let highlighted = highlighter.calls.get();
    assert!(highlighted > 0);
    let size = window.controls.measured.get();

    let again = window.measured_again();
    assert_eq!(again.asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert_eq!(window.controls.measured.get(), size);
    assert_eq!(blocks(&again.output), blocks(&first.output));
}

// The same when the whole window is measured again.
#[test]
fn a_forced_pass_keeps_unchanged_layouts() {
    let highlighter = CountingHighlighter::default();
    let (model, _) = every_kind();
    let (mut window, first) =
        Window::view(RichDocumentView::new(model).syntax_highlighter(highlighter.clone()));
    let highlighted = highlighter.calls.get();
    let size = window.controls.measured.get();
    // A measure of the whole window, asked for three times over.
    for _ in 0..3 {
        window.send(Event::Custom(CustomEvent::new(MEASURE_WINDOW)));
        let forced = window.frame();
        assert_eq!(forced.asked, NOTHING);
        assert_eq!(highlighter.calls.get(), highlighted);
        assert_eq!(window.controls.measured.get(), size);
        assert_eq!(blocks(&forced.output), blocks(&first.output));
    }
}

// The same while a container asks for the size of the document.
#[test]
fn a_probe_keeps_unchanged_layouts() {
    let highlighter = CountingHighlighter::default();
    let (model, _) = every_kind();
    let (mut window, first) =
        Window::view(RichDocumentView::new(model).syntax_highlighter(highlighter.clone()));
    let highlighted = highlighter.calls.get();
    // Asked for its size at no height twice and at another height, then
    // measured, as a column that shares its room out does.
    window.controls.probes.replace(vec![0.0, 0.0, 120.0]);
    let probed = window.measured_again();
    assert_eq!(probed.asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert_eq!(blocks(&probed.output), blocks(&first.output));
}

// The same when only the height it is given changed.
#[test]
fn another_height_keeps_the_layout() {
    // The document is given another height.
    let (model, _) = every_kind();
    let (mut window, first) = Window::view(RichDocumentView::new(model));
    window.controls.height.set(Some(90.0));
    let shorter = window.measured_again();
    assert_eq!(shorter.asked, NOTHING);
    assert_eq!(window.controls.measured.get().height, 90.0);
    assert_eq!(blocks(&shorter.output), blocks(&first.output));

    // A block is given another height itself, and answers with the size a
    // block that was never measured before comes to.
    let paragraph = "A paragraph of several words that wraps onto more than one line here.";
    let (mut window, _) = Window::block(TestBlock::new(paragraph));
    let natural = window.controls.measured.get();
    assert!(natural.height > 30.0, "{natural:?}");
    window.controls.height.set(Some(10.0));
    assert_eq!(window.measured_again().asked, NOTHING);
    let fresh = Controls::new();
    fresh.height.set(Some(10.0));
    Window::block_with(TestBlock::new(paragraph), fresh.clone());
    assert_eq!(window.controls.measured.get(), fresh.measured.get());
    assert_eq!(fresh.measured.get(), Size::new(WINDOW.width, 10.0));
    window.controls.height.set(None);
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(window.controls.measured.get(), natural);
}

// A change of a block's text lays the block out again.
#[test]
fn changed_text_lays_out_again() {
    let model = RichDocumentModel::from_markdown("First paragraph\n\nSecond paragraph");
    let (mut window, _) = Window::view(RichDocumentView::new(model.clone()));
    assert_eq!(window.measured_again().asked, NOTHING);

    model.append_markdown(" grows");
    let changed = window.frame();
    // The block whose text changed, and its new text is shaped.
    assert_eq!(
        changed.asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert!(
        changed
            .output
            .semantics
            .iter()
            .any(|node| node.name.as_deref() == Some("Second paragraph grows"))
    );
    assert_eq!(window.measured_again().asked, NOTHING);
}

// So does a change of the block that leaves its text as it was.
#[test]
fn a_changed_attribute_lays_out_again() {
    for (role, before, after) in [
        // Emphasis.
        (SemanticsRole::Paragraph, "plain words", "plain *words*"),
        // A link's destination.
        (
            SemanticsRole::Paragraph,
            "[docs](https://one.test)",
            "[docs](https://two.test)",
        ),
        // The language of a code block.
        (
            SemanticsRole::Code,
            "```rust\nlet n = 1;\n```",
            "```python\nlet n = 1;\n```",
        ),
        // The level of a heading.
        (SemanticsRole::Heading, "# Title", "## Title"),
        // A table's alignment.
        (
            SemanticsRole::Table,
            "| A | B |\n|--|--|\n| 1 | 2 |",
            "| A | B |\n|--|--:|\n| 1 | 2 |",
        ),
    ] {
        let model = RichDocumentModel::from_markdown(before);
        let (mut window, first) = Window::view(RichDocumentView::new(model.clone()));
        let block = block_node(&first.output, &role).id;
        assert_eq!(window.measured_again().asked, NOTHING, "{before:?}");

        assert!(model.set_markdown(after));
        let changed = window.frame();
        assert!(changed.asked.layouts > 0, "{after:?}: {:?}", changed.asked);
        // The same block, with the same text.
        assert_eq!(block_node(&changed.output, &role).id, block, "{after:?}");
        assert_eq!(
            block_node(&changed.output, &role).name,
            block_node(&first.output, &role).name
        );
        assert_eq!(window.measured_again().asked, NOTHING, "{after:?}");
    }
}

// A change of the width lays a block that wraps out again.
#[test]
fn a_changed_width_lays_out_again() {
    let model = RichDocumentModel::from_markdown(
        "A paragraph of several words that wraps onto more than one line when it is narrow.",
    );
    let (mut window, first) = Window::view(RichDocumentView::new(model));
    let wide = block_node(&first.output, &SemanticsRole::Paragraph).bounds;
    assert_eq!(window.measured_again().asked, NOTHING);

    window.controls.width.set(Some(160.0));
    let narrow = window.measured_again();
    assert_eq!(
        narrow.asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    let bounds = block_node(&narrow.output, &SemanticsRole::Paragraph).bounds;
    assert_eq!(bounds.width(), 160.0);
    assert!(bounds.height() > wide.height(), "{bounds:?} {wide:?}");
    assert_eq!(window.measured_again().asked, NOTHING);
}

// Code is laid out without a width and keeps its layout at any width.
#[test]
fn a_sideways_scrolling_block_ignores_the_width() {
    let code = "```text\nlet diagnostic_context = \"a deliberately long code line that \
                overflows a narrow rich document\";\n```";
    let highlighter = CountingHighlighter::default();
    let block = TestBlock::with_highlighter(code, Rc::new(highlighter.clone()));
    let handle = Rc::clone(&block.handle);
    let (mut window, _) = Window::block(block);
    let highlighted = highlighter.calls.get();
    let size = window.controls.measured.get();
    let overflow = handle.borrow().max_horizontal_offset;
    assert!(overflow > 0.0);
    let text_width = overflow + WINDOW.width - CODE_INSET * 2.0;

    // Narrower: the block is as wide as it is told and as tall as before,
    // and its code overflows by as much more.
    window.controls.width.set(Some(200.0));
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert_eq!(
        window.controls.measured.get(),
        Size::new(200.0, size.height)
    );
    let narrower = handle.borrow().max_horizontal_offset;
    assert!(
        (narrower - (overflow + WINDOW.width - 200.0)).abs() < 0.01,
        "{narrower} {overflow}"
    );

    // Wide enough for its code: nothing is left to scroll to.
    assert!(handle.borrow_mut().scroll_horizontally(40.0));
    let room = text_width + CODE_INSET * 2.0 + 50.0;
    window.controls.width.set(Some(room));
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert_eq!(handle.borrow().max_horizontal_offset, 0.0);
    assert_eq!(handle.borrow().horizontal_offset, 0.0);
}

// A change of the document's style lays its blocks out again.
#[test]
fn a_changed_style_lays_out_again() {
    let compact = Rc::new(Cell::new(false));
    let view = RichDocumentView::new(RichDocumentModel::from_markdown("# Title\n\nBody")).style({
        let compact = Rc::clone(&compact);
        move |theme| {
            if compact.get() {
                RichDocumentStyle::compact(theme)
            } else {
                RichDocumentStyle::article(theme)
            }
        }
    });
    let (mut window, first) = Window::view(view);
    let title = block_node(&first.output, &SemanticsRole::Heading).bounds;
    assert_eq!(window.measured_again().asked, NOTHING);

    compact.set(true);
    let restyled = window.measured_again();
    assert!(restyled.asked.layouts >= 2, "{:?}", restyled.asked);
    assert!(restyled.asked.shaped >= 1, "{:?}", restyled.asked);
    assert!(
        block_node(&restyled.output, &SemanticsRole::Heading)
            .bounds
            .height()
            < title.height()
    );
    assert_eq!(window.measured_again().asked, NOTHING);
}

// The view above builds its blocks anew for another style. A block that is
// given one in place lays out again by itself.
#[test]
fn a_block_given_another_style_lays_out_again() {
    let (mut window, _) = Window::block(TestBlock::new("# Title"));
    let article = window.controls.measured.get();
    assert_eq!(window.measured_again().asked, NOTHING);

    window.controls.edit(|block| {
        block.style = Rc::new(RichDocumentStyle::compact(*block.theme));
    });
    assert_eq!(
        window.measured_again().asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert!(window.controls.measured.get().height < article.height);
    assert_eq!(window.measured_again().asked, NOTHING);
}

// A change of the theme lays the blocks out again.
#[test]
fn a_changed_theme_lays_out_again() {
    let theme = Rc::new(Cell::new(DefaultTheme::default()));
    let view = RichDocumentView::new(RichDocumentModel::from_markdown("# Title\n\nBody"))
        .theme_when({
            let theme = Rc::clone(&theme);
            move || theme.get()
        });
    let (mut window, first) = Window::view(view);
    assert_eq!(window.measured_again().asked, NOTHING);

    theme.set(DefaultTheme::dark());
    let themed = window.measured_again();
    assert!(themed.asked.layouts >= 2, "{:?}", themed.asked);
    // Only the colors differ: the text is where it was.
    assert_eq!(blocks(&themed.output), blocks(&first.output));
    assert_eq!(window.measured_again().asked, NOTHING);
}

// The view above builds its blocks anew for another theme. A block that is
// given one in place lays out again by itself.
#[test]
fn a_block_given_another_theme_lays_out_again() {
    let (mut window, _) = Window::block(TestBlock::new("A paragraph"));
    assert_eq!(window.measured_again().asked, NOTHING);

    // The theme is compared by what it holds: the same theme again is no
    // other theme.
    window
        .controls
        .edit(|block| block.theme = Rc::new(*block.theme));
    assert_eq!(window.measured_again().asked, NOTHING);

    window
        .controls
        .edit(|block| block.theme = Rc::new(DefaultTheme::dark()));
    assert_eq!(window.measured_again().asked.layouts, 1);
    assert_eq!(window.measured_again().asked, NOTHING);
}

// A change of the text size, through the theme or through the style, lays
// the blocks out again.
#[test]
fn a_changed_text_size_lays_out_again() {
    // Through the theme: an article's first heading is set in `text._3xl`.
    let theme = Rc::new(Cell::new(DefaultTheme::default()));
    let view = RichDocumentView::new(RichDocumentModel::from_markdown("# Title\n\nBody"))
        .theme_when({
            let theme = Rc::clone(&theme);
            move || theme.get()
        });
    let (mut window, first) = Window::view(view);
    let title = block_node(&first.output, &SemanticsRole::Heading).bounds;
    assert_eq!(window.measured_again().asked, NOTHING);
    let mut larger = theme.get();
    larger.text._3xl = ThemeTextToken {
        size: larger.text._3xl.size + 12.0,
        line_height: larger.text._3xl.line_height + 16.0,
    };
    theme.set(larger);
    let resized = window.measured_again();
    assert!(resized.asked.shaped >= 1, "{:?}", resized.asked);
    assert!(
        block_node(&resized.output, &SemanticsRole::Heading)
            .bounds
            .height()
            > title.height()
    );
    assert_eq!(window.measured_again().asked, NOTHING);

    // Through the style.
    let size = Rc::new(Cell::new(14.0_f32));
    let view = RichDocumentView::new(RichDocumentModel::from_markdown("Body")).style({
        let size = Rc::clone(&size);
        move |theme| {
            let mut style = RichDocumentStyle::article(theme);
            style.body.font_size = size.get();
            style.body.line_height = size.get() * 1.5;
            style
        }
    });
    let (mut window, first) = Window::view(view);
    let body = block_node(&first.output, &SemanticsRole::Paragraph).bounds;
    assert_eq!(window.measured_again().asked, NOTHING);
    size.set(28.0);
    let resized = window.measured_again();
    assert_eq!(
        resized.asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert!(
        block_node(&resized.output, &SemanticsRole::Paragraph)
            .bounds
            .height()
            > body.height()
    );
}

// The same for a block that is given another text size in place.
#[test]
fn a_block_given_another_text_size_lays_out_again() {
    let (mut window, _) = Window::block(TestBlock::new("A paragraph"));
    let size = window.controls.measured.get();
    assert_eq!(window.measured_again().asked, NOTHING);

    window.controls.edit(|block| {
        let mut style = (*block.style).clone();
        style.body.font_size *= 2.0;
        style.body.line_height *= 2.0;
        block.style = Rc::new(style);
    });
    assert_eq!(
        window.measured_again().asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert!(window.controls.measured.get().height > size.height);
}

// A change of the window's scale factor lays the blocks out again.
#[test]
fn a_changed_scale_factor_lays_out_again() {
    let model = RichDocumentModel::from_markdown(PARAGRAPH_AND_TABLE);
    let (mut window, first) = Window::view(RichDocumentView::new(model));
    assert_eq!(window.measured_again().asked, NOTHING);

    window.send(Event::Window(WindowEvent::ScaleFactorChanged {
        scale_factor: 2.0,
        raw_dpi: None,
        suggested_size: Some(WINDOW),
    }));
    let scaled = window.frame();
    assert_eq!(scaled.output.frame.scale_factor, 2.0);
    // The paragraph asks again, and the table for each of its four cells.
    // The window is as wide as it was.
    assert_eq!(scaled.asked.layouts, 5);
    assert_eq!(blocks(&scaled.output), blocks(&first.output));
    assert_eq!(window.measured_again().asked, NOTHING);
}

// A font that is registered lays the blocks out again.
#[test]
fn a_registered_font_lays_out_again() {
    let model = RichDocumentModel::from_markdown(PARAGRAPH_AND_TABLE);
    let (mut window, _) = Window::view(RichDocumentView::new(model));
    assert_eq!(window.measured_again().asked, NOTHING);

    window
        .runtime
        .register_font_bytes(BUNDLED_NOTO_SANS_REGULAR_FONT)
        .unwrap();
    // Registration schedules the next measure. The paragraph and all four
    // table cells must resolve their fonts before that frame is drawn.
    assert!(window.runtime.needs_render(window.id).unwrap());
    assert_eq!(window.frame().asked.layouts, 5);
    assert_eq!(window.measured_again().asked, NOTHING);
}

#[test]
fn replacing_the_views_highlighter_updates_retained_code_at_the_same_revision() {
    struct Restyle {
        view: Option<RichDocumentView>,
        next: Rc<RefCell<Option<CountingHighlighter>>>,
    }

    impl Widget for Restyle {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            if let Some(next) = self.next.take() {
                self.view = Some(self.view.take().unwrap().syntax_highlighter(next));
            }
            self.view.as_mut().unwrap().measure(ctx, constraints)
        }

        fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
            self.view.as_mut().unwrap().arrange(ctx, bounds);
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.view.as_ref().unwrap().semantics(ctx);
        }

        fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
            self.view.as_ref().unwrap().visit_children(visitor);
        }

        fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
            self.view.as_mut().unwrap().visit_children_mut(visitor);
        }
    }

    let first = CountingHighlighter::default();
    let next = Rc::new(RefCell::new(None));
    let model = RichDocumentModel::from_markdown(
        "A paragraph\n\n```rust\nlet n = 1;\n```\n\n```rust\nlet m = 2;\n```",
    );
    let subject = Restyle {
        view: Some(RichDocumentView::new(model).syntax_highlighter(first.clone())),
        next: Rc::clone(&next),
    };
    let (mut window, original) = Window::open(
        Subject::View(WidgetPod::new(subject)),
        false,
        Controls::new(),
    );
    assert_eq!(first.calls.get(), 2);
    assert_eq!(window.measured_again().asked, NOTHING);
    let second = CountingHighlighter::default();
    next.replace(Some(second.clone()));
    window.send(Event::Custom(CustomEvent::new(MEASURE_VIEW)));
    let changed = window.frame();
    assert_eq!(second.calls.get(), 2);
    assert_eq!(first.calls.get(), 2);
    assert_eq!(changed.asked.layouts, 2, "the paragraph keeps its layout");
    assert_eq!(changed.output.semantics, original.output.semantics);
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(second.calls.get(), 2);
}

// A block checks the identity as well as the highlighter's own revision.
#[test]
fn a_replaced_highlighter_lays_out_again() {
    let first = CountingHighlighter::default();
    let (mut window, _) = Window::block(TestBlock::with_highlighter(
        "```rust\nlet n = 1;\n```",
        Rc::new(first.clone()),
    ));
    let highlighted = first.calls.get();
    assert_eq!(window.measured_again().asked, NOTHING);

    let second = CountingHighlighter::default();
    window.controls.edit({
        let second = second.clone();
        move |block| *block.highlighter.borrow_mut() = Rc::new(second)
    });
    assert_eq!(window.measured_again().asked.layouts, 1);
    assert_eq!(first.calls.get(), highlighted);
    assert_eq!(second.calls.get(), 1);
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(second.calls.get(), 1);

    // Only code is highlighted: a paragraph keeps its layout.
    let (mut window, _) = Window::block(TestBlock::new("A paragraph"));
    window
        .controls
        .edit(|block| *block.highlighter.borrow_mut() = Rc::new(CountingHighlighter::default()));
    assert_eq!(window.measured_again().asked, NOTHING);
}

// So does a new revision of the same highlighter.
#[test]
fn a_highlighter_revision_lays_out_again() {
    let highlighter = CountingHighlighter::default();
    let model = RichDocumentModel::from_markdown("A paragraph\n\n```rust\nlet n = 1;\n```");
    let (mut window, _) =
        Window::view(RichDocumentView::new(model).syntax_highlighter(highlighter.clone()));
    let highlighted = highlighter.calls.get();
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);

    highlighter.revision.set(1);
    // The code block alone asks again, and the highlighter with it.
    assert_eq!(window.measured_again().asked.layouts, 1);
    assert_eq!(highlighter.calls.get(), highlighted + 1);
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted + 1);
}

// A measure that is asked of the view alone reads a new revision too. The
// view keeps the measurements of its blocks, so its blocks are not measured
// for it otherwise.
#[test]
fn a_highlighter_revision_is_read_when_the_view_is_measured() {
    // A block of the application's own, which counts how often it is
    // measured.
    struct Counted(Rc<Cell<usize>>);
    impl Widget for Counted {
        fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.0.set(self.0.get() + 1);
            constraints.clamp(Size::new(40.0, 20.0))
        }
    }
    let measures = Rc::new(Cell::new(0));
    let registry = RichDocumentRendererRegistry::new();
    registry.register("extension:counted", {
        let measures = Rc::clone(&measures);
        move |_| Counted(Rc::clone(&measures))
    });
    let highlighter = CountingHighlighter::default();
    let model = RichDocumentModel::new();
    model.append_extension(RichExtensionBlock::new("counted", "Counted"));
    model.append_markdown("```rust\nlet n = 1;\n```\n\nA paragraph");
    let view = RichDocumentView::new(model.clone())
        .renderer_registry(registry)
        .syntax_highlighter(highlighter.clone());
    let (mut window, _) = Window::view(view);
    let highlighted = highlighter.calls.get();
    let measured = measures.get();

    // With the revision it had, the view keeps its blocks: none of them
    // is measured.
    window.send(Event::Custom(CustomEvent::new(MEASURE_VIEW)));
    assert_eq!(window.frame().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert_eq!(measures.get(), measured);

    // A new revision asks for no layout by itself, and a block that changes
    // has the view measured without its other blocks.
    highlighter.revision.set(1);
    assert_eq!(window.frame().asked, NOTHING);
    model.append_markdown(" grows");
    assert_eq!(
        window.frame().asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert_eq!(highlighter.calls.get(), highlighted);

    // The view is asked to measure: the code block is highlighted again,
    // and it alone asks the text system.
    window.send(Event::Custom(CustomEvent::new(MEASURE_VIEW)));
    assert_eq!(window.frame().asked.layouts, 1);
    assert_eq!(highlighter.calls.get(), highlighted + 1);
    assert!(measures.get() > measured);

    // From then on the view keeps its blocks again.
    let measured = measures.get();
    window.send(Event::Custom(CustomEvent::new(MEASURE_VIEW)));
    assert_eq!(window.frame().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted + 1);
    assert_eq!(measures.get(), measured);
}

// A change of the selection shapes nothing and calls the highlighter not at
// all. The block is painted again.
#[test]
fn a_selection_change_shapes_nothing() {
    let highlighter = CountingHighlighter::default();
    let markdown = "A paragraph to select\n\n```rust\nlet n = 1;\n```";
    let select = |window: &mut Window, bounds: Rect| {
        let y = bounds.y() + bounds.height() * 0.5;
        let (from, to) = (Point::new(8.0, y), Point::new(120.0, y));
        window.send(pointer(PointerEventKind::Down, from, true));
        window.send(pointer(PointerEventKind::Move, to, true));
        window.send(pointer(PointerEventKind::Up, to, false));
    };

    // What measuring asks for: nothing.
    let model = RichDocumentModel::from_markdown(markdown);
    let state = RichDocumentViewState::new();
    let view = RichDocumentView::new(model)
        .state(state.clone())
        .syntax_highlighter(highlighter.clone());
    let (mut window, first) = Window::view(view);
    let highlighted = highlighter.calls.get();
    let paragraph = block_node(&first.output, &SemanticsRole::Paragraph).bounds;
    select(&mut window, paragraph);
    assert_eq!(window.frame().asked, NOTHING);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert!(state.selected_text().is_some_and(|text| !text.is_empty()));

    // And the block is painted again, with its selection.
    let view = RichDocumentView::new(RichDocumentModel::from_markdown(markdown))
        .syntax_highlighter(highlighter.clone());
    let (mut window, first) = Window::painted(view);
    let highlighted = highlighter.calls.get();
    assert!(selection_rects(&first.output).is_empty());
    select(&mut window, paragraph);
    let selected = window.frame();
    assert_eq!(selected.asked.shaped, 0);
    assert_eq!(highlighter.calls.get(), highlighted);
    assert!(!selection_rects(&selected.output).is_empty());
}

// A change of a paragraph's direction lays it out again.
#[test]
fn a_changed_direction_lays_out_again() {
    let block = TestBlock::new("Left to right");
    let (signal, handle) = (block.signal.clone(), Rc::clone(&block.handle));
    let (mut window, _) = Window::block(block);
    let direction = |handle: &Rc<RefCell<BlockTextHandle>>| {
        handle.borrow().layout.as_ref().unwrap().lines()[0].direction
    };
    assert_eq!(direction(&handle), TextFlowDirection::LeftToRight);
    assert_eq!(window.measured_again().asked, NOTHING);

    // A paragraph takes its direction from its text.
    let mut hebrew = first_block("שלום עולם");
    hebrew.id = signal.get().id;
    assert!(signal.set(hebrew));
    assert_eq!(
        window.frame().asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert_eq!(direction(&handle), TextFlowDirection::RightToLeft);
    assert_eq!(window.measured_again().asked, NOTHING);
}

// Unfolding or folding an extension block lays it out again.
#[test]
fn an_unfolded_block_lays_out_again() {
    let model = RichDocumentModel::from_markdown("A paragraph");
    let mut extension = RichExtensionBlock::new("tool-call", "Search");
    extension.body = "first\nsecond\nthird".to_string();
    let id = model.append_extension(extension);
    let state = RichDocumentViewState::new();
    let (mut window, first) = Window::view(RichDocumentView::new(model).state(state.clone()));
    let folded = block_node(&first.output, &SemanticsRole::Status).bounds;
    assert_eq!(window.measured_again().asked, NOTHING);

    // Unfolded: the block alone asks again, for a text it had not shown.
    assert!(state.set_expanded(id, true));
    let unfolded = window.frame();
    assert_eq!(
        unfolded.asked,
        Asked {
            layouts: 1,
            shaped: 1
        }
    );
    assert!(
        block_node(&unfolded.output, &SemanticsRole::Status)
            .bounds
            .height()
            > folded.height()
    );
    assert_eq!(window.measured_again().asked, NOTHING);

    // Folded again: it asks again, for the text it showed before.
    assert!(state.set_expanded(id, false));
    let refolded = window.frame();
    assert_eq!(refolded.asked.layouts, 1);
    assert_eq!(
        block_node(&refolded.output, &SemanticsRole::Status).bounds,
        folded
    );
}

// A change of a list's markers, or of the width of their column, lays the
// list out again.
#[test]
fn changed_list_markers_lay_out_again() {
    for (before, after) in [
        // Bullets become numbers.
        ("- alpha\n- beta", "1. alpha\n2. beta"),
        // A task is ticked.
        ("- [ ] alpha\n- [ ] beta", "- [x] alpha\n- [ ] beta"),
        // The numbers grow wider, and their column with them.
        ("1. alpha\n2. beta", "98. alpha\n99. beta"),
    ] {
        let block = TestBlock::new(before);
        let (signal, handle) = (block.signal.clone(), Rc::clone(&block.handle));
        let (mut window, _) = Window::block(block);
        let text = handle_text(&handle);
        assert_eq!(window.measured_again().asked, NOTHING, "{before:?}");

        let mut list = first_block(after);
        list.id = signal.get().id;
        assert!(signal.set(list));
        let changed = window.frame();
        assert_eq!(changed.asked.layouts, 1, "{after:?}");
        let marked = handle_text(&handle);
        // The items read as before. What changed is beside them.
        assert_eq!(marked.text, text.text, "{after:?}");
        assert_ne!(marked.prefixes, text.prefixes, "{after:?}");
        assert_eq!(window.measured_again().asked, NOTHING, "{after:?}");
    }
}

// A table keeps the layouts of its cells as a paragraph keeps its one.
#[test]
fn an_unchanged_table_keeps_its_cells() {
    let table =
        "| Name | Note |\n|--|--:|\n| Bolt | 12 |\n| Washer | A note that takes most of the row |";
    let model = RichDocumentModel::from_markdown(table);
    let (mut window, first) = Window::view(RichDocumentView::new(model.clone()));
    // Six cells, each a layout of its own.
    assert_eq!(first.asked.layouts, 6);
    let bounds = block_node(&first.output, &SemanticsRole::Table).bounds;

    // Measured again, probed, and given another height.
    assert_eq!(window.measured_again().asked, NOTHING);
    window.controls.probes.replace(vec![0.0, 0.0]);
    window.controls.height.set(Some(40.0));
    let kept = window.measured_again();
    assert_eq!(kept.asked, NOTHING);
    assert_eq!(
        block_node(&kept.output, &SemanticsRole::Table).bounds,
        bounds
    );
    window.controls.probes.borrow_mut().clear();
    window.controls.height.set(None);

    // A cell changes: the table lays out again, and asks for that cell.
    assert!(model.set_markdown(table.replace("12", "13")));
    let changed = window.frame();
    assert!(
        (1..=6).contains(&changed.asked.layouts),
        "{:?}",
        changed.asked
    );
    assert!(changed.asked.shaped >= 1);
    assert_eq!(window.measured_again().asked, NOTHING);

    // Too narrow for its columns: the wide one narrows and its cells wrap.
    window.controls.width.set(Some(200.0));
    let narrow = window.measured_again();
    assert!(
        (1..=6).contains(&narrow.asked.layouts),
        "{:?}",
        narrow.asked
    );
    assert!(
        block_node(&narrow.output, &SemanticsRole::Table)
            .bounds
            .height()
            > bounds.height()
    );
    assert_eq!(window.measured_again().asked, NOTHING);

    // Given another style or another theme, every cell is laid out again.
    let (mut window, first) =
        Window::block(TestBlock::new("| Name | Qty |\n|--|--:|\n| Bolt | 12 |"));
    assert_eq!(first.asked.layouts, 4);
    let size = window.controls.measured.get();
    assert_eq!(window.measured_again().asked, NOTHING);
    window.controls.edit(|block| {
        let mut style = (*block.style).clone();
        style.body.font_size *= 2.0;
        style.body.line_height *= 2.0;
        block.style = Rc::new(style);
    });
    assert_eq!(
        window.measured_again().asked,
        Asked {
            layouts: 4,
            shaped: 4
        }
    );
    assert!(window.controls.measured.get().height > size.height);
    window
        .controls
        .edit(|block| block.theme = Rc::new(DefaultTheme::dark()));
    assert_eq!(window.measured_again().asked.layouts, 4);
    assert_eq!(window.measured_again().asked, NOTHING);
}

// What selection, copy and hit tests read of a block that kept its layout
// is what they read of one that was laid out afresh.
#[test]
fn the_text_handle_matches_a_full_measure() {
    for markdown in [
        "A paragraph with a [link](https://example.test) that wraps onto more than one line.",
        "1. first item\n2. second item\n   - nested item\n3. third item",
        "```rust\nfn answer() -> u32 { 42 } // a line of code wider than a narrow block\n```",
        "| Name | Qty |\n|--|--:|\n| Bolt | 12 |\n| Washer | 240 |",
        "> A quote",
    ] {
        let block = TestBlock::new(markdown);
        let handle = Rc::clone(&block.handle);
        let (mut window, _) = Window::block(block);
        let first = handle_text(&handle);
        assert!(!first.text.is_empty(), "{markdown:?}");
        // Kept through a measure with nothing changed and one at another
        // height.
        window.measured_again();
        window.controls.height.set(Some(20.0));
        assert_eq!(window.measured_again().asked, NOTHING, "{markdown:?}");
        window.controls.height.set(None);
        window.measured_again();
        assert_eq!(handle_text(&handle), first, "{markdown:?}");

        // At another width, kept or not, it reads as a block that was only
        // ever measured at that width.
        window.controls.width.set(Some(180.0));
        window.measured_again();
        window.measured_again();
        let fresh = TestBlock::new(markdown);
        let fresh_handle = Rc::clone(&fresh.handle);
        let narrow = Controls::new();
        narrow.width.set(Some(180.0));
        Window::block_with(fresh, narrow.clone());
        assert_eq!(
            handle_text(&handle),
            handle_text(&fresh_handle),
            "{markdown:?}"
        );
        assert_eq!(
            window.controls.measured.get(),
            narrow.measured.get(),
            "{markdown:?}"
        );
    }
}

// A block is known to be unchanged by the version of its signal alone. A
// signal that is told it changed while it holds an equal block makes the
// block lay out again, and the block comes to the same.
#[test]
fn an_equal_block_under_a_new_version_draws_the_same() {
    let model = RichDocumentModel::from_markdown(
        "A paragraph that is long enough to wrap in a narrow window, with a second line.",
    );
    let id = model.blocks()[0].id;
    let signal = model.lock_inner().block_signals[&id].clone();
    let (mut window, first) = Window::painted(RichDocumentView::new(model));
    let size = window.controls.measured.get();
    assert_eq!(window.measured_again().asked, NOTHING);

    let block = signal.get();
    let version = signal.version();
    signal.mark_changed();
    assert_eq!(signal.version(), version + 1);
    assert_eq!(signal.get(), block);
    let again = window.frame();
    // It asks, and the cache has what it asks for.
    assert_eq!(
        again.asked,
        Asked {
            layouts: 1,
            shaped: 0
        }
    );
    assert_eq!(window.controls.measured.get(), size);
    assert_eq!(blocks(&again.output), blocks(&first.output));
    assert_eq!(text_draws(&again.output), text_draws(&first.output));
    assert!(!text_draws(&again.output).is_empty());
    assert_eq!(window.measured_again().asked, NOTHING);
}

// A thematic break has no text, and is as it was however it is measured.
#[test]
fn a_thematic_break_asks_for_nothing() {
    let block = RichDocumentBlock {
        id: RichBlockId::new(1),
        source_range: 0..3,
        kind: RichDocumentBlockKind::ThematicBreak,
    };
    let (mut window, first) = Window::block(TestBlock::of(block, Rc::new(BasicSyntaxHighlighter)));
    assert_eq!(first.asked, NOTHING);
    let size = window.controls.measured.get();
    window.controls.width.set(Some(200.0));
    assert_eq!(window.measured_again().asked, NOTHING);
    assert_eq!(
        window.controls.measured.get(),
        Size::new(200.0, size.height)
    );
}
