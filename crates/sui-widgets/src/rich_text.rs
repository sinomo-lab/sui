use std::ops::Range;

use sui_core::{
    Color, CursorIcon, Event, KeyState, Point, PointerButton, PointerEventKind, Rect,
    SemanticsNode, SemanticsRole, SemanticsValue, Size,
};
use sui_layout::{Constraints, Padding as Insets};
use sui_runtime::{Command, EventCtx, EventPhase, MeasureCtx, PaintCtx, SemanticsCtx, Widget};
use sui_text::{
    PersistentTextLayout, TextCursor, TextDocument, TextLayoutRequest, TextParagraph,
    TextSelection, TextSpan, TextStyle,
};

use crate::{
    DefaultTheme, SelectionClipboardBehavior, SelectionScope, TextCommand, ThemedValue, WidgetTheme,
};

/// Maps byte ranges in rendered rich text back to the original source.
///
/// A span has a visible `display_range`, the source bytes that produced the
/// visible content (`content_source_range`), and a wider `source_range` that
/// may include invisible syntax such as Markdown emphasis markers or code
/// fences. Copying a complete visible span includes that surrounding syntax;
/// copying part of it maps into the content bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichTextSourceSpan {
    pub display_range: Range<usize>,
    pub source_range: Range<usize>,
    pub content_source_range: Range<usize>,
}

impl RichTextSourceSpan {
    pub fn new(
        display_range: Range<usize>,
        source_range: Range<usize>,
        content_source_range: Range<usize>,
    ) -> Self {
        Self {
            display_range,
            source_range,
            content_source_range,
        }
    }
}

/// Original source plus the mapping needed to copy source-preserving rich-text
/// selections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichTextSourceMap {
    source: String,
    rendered: String,
    spans: Vec<RichTextSourceSpan>,
}

impl RichTextSourceMap {
    pub fn new(
        source: impl Into<String>,
        rendered: impl Into<String>,
        mut spans: Vec<RichTextSourceSpan>,
    ) -> Self {
        spans.sort_by_key(|span| (span.display_range.start, span.display_range.end));
        Self {
            source: source.into(),
            rendered: rendered.into(),
            spans,
        }
    }

    pub fn identity(text: impl Into<String>) -> Self {
        let text = text.into();
        let len = text.len();
        Self::new(
            text.clone(),
            text,
            vec![RichTextSourceSpan::new(0..len, 0..len, 0..len)],
        )
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn rendered(&self) -> &str {
        &self.rendered
    }

    pub fn spans(&self) -> &[RichTextSourceSpan] {
        &self.spans
    }

    /// Return the original source represented by a rendered byte range.
    pub fn copy_range(&self, range: Range<usize>) -> String {
        let range = normalized_range(range, self.rendered.len());
        if range.is_empty() {
            return String::new();
        }

        let Some(first) = self
            .spans
            .iter()
            .find(|span| ranges_overlap(&span.display_range, &range))
        else {
            return self.rendered.get(range).unwrap_or_default().to_string();
        };
        let last = self
            .spans
            .iter()
            .rev()
            .find(|span| ranges_overlap(&span.display_range, &range))
            .unwrap_or(first);

        let start = self.source_boundary(first, range.start, false);
        let end = self.source_boundary(last, range.end, true);
        self.source
            .get(start.min(end)..end.max(start))
            .unwrap_or_default()
            .to_string()
    }

    fn source_boundary(&self, span: &RichTextSourceSpan, offset: usize, end: bool) -> usize {
        let display = clamp_range(&span.display_range, self.rendered.len());
        let source = clamp_range(&span.source_range, self.source.len());
        let content = clamp_range(&span.content_source_range, self.source.len());
        if offset <= display.start {
            return if end { content.start } else { source.start };
        }
        if offset >= display.end {
            return if end { source.end } else { content.end };
        }

        let display_text = self.rendered.get(display.clone()).unwrap_or_default();
        let content_text = self.source.get(content.clone()).unwrap_or_default();
        let relative = offset.saturating_sub(display.start).min(display.len());
        let char_index = display_text
            .get(..relative)
            .map(str::chars)
            .map(Iterator::count)
            .unwrap_or(0);
        content.start + nth_char_boundary(content_text, char_index)
    }
}

fn normalized_range(range: Range<usize>, len: usize) -> Range<usize> {
    let start = range.start.min(len);
    let end = range.end.min(len);
    start.min(end)..start.max(end)
}

fn clamp_range(range: &Range<usize>, len: usize) -> Range<usize> {
    normalized_range(range.clone(), len)
}

fn ranges_overlap(left: &Range<usize>, right: &Range<usize>) -> bool {
    left.start < right.end && right.start < left.end
}

fn nth_char_boundary(text: &str, index: usize) -> usize {
    text.char_indices()
        .map(|(offset, _)| offset)
        .nth(index)
        .unwrap_or(text.len())
}

pub struct RichText {
    /// The theme a document set with [`RichText::document_with_theme`] is
    /// made from, and whose selection color the selection is drawn in.
    theme: WidgetTheme,
    document: TextDocument,
    /// What supplies the document in place of `document`: a reader, or a
    /// function of the theme.
    document_source: Option<ThemedValue<TextDocument>>,
    semantic_name: Option<String>,
    padding: Insets,
    min_width: f32,
    min_height: f32,
    layout: Option<PersistentTextLayout>,
    selection_scope: Option<SelectionScope>,
    clipboard_behavior: SelectionClipboardBehavior,
    source_map: Option<RichTextSourceMap>,
    selection: TextSelection,
    /// A selection color set on the widget, which wins over the theme's.
    selection_color: Option<Color>,
    dragging_selection: bool,
}

impl RichText {
    pub fn new(document: TextDocument) -> Self {
        Self {
            theme: WidgetTheme::default(),
            document,
            document_source: None,
            semantic_name: None,
            padding: Insets::ZERO,
            min_width: 0.0,
            min_height: 0.0,
            layout: None,
            selection_scope: None,
            clipboard_behavior: SelectionClipboardBehavior::AppManaged,
            source_map: None,
            selection: TextSelection::new(TextCursor::default(), TextCursor::default()),
            selection_color: None,
            dragging_selection: false,
        }
    }

    /// Plain text in the body style of the widget's theme: the theme set on
    /// it, or else the one it inherits from a [`ThemeScope`] or its window.
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn plain(text: impl Into<String>) -> Self {
        Self::from_plain_text_with_theme(text, DefaultTheme::body_text_style)
    }

    pub fn from_plain_text(text: impl Into<String>, style: TextStyle) -> Self {
        Self::new(TextDocument::from_plain_text(text, style))
    }

    /// Plain text in the style `style` makes from the widget's theme: the
    /// theme set on it, or else the one it inherits from a [`ThemeScope`]
    /// or its window.
    ///
    /// ```ignore
    /// RichText::from_plain_text_with_theme("No results", DefaultTheme::placeholder_text_style)
    ///
    /// RichText::from_plain_text_with_theme("Updated a minute ago", |theme| {
    ///     theme.mono_text_style(theme.palette.text_muted)
    /// })
    /// ```
    ///
    /// `style` is a function of the theme, as the function given to
    /// [`Self::document_with_theme`] is. [`Self::document`] returns the text
    /// in the style the default theme makes.
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn from_plain_text_with_theme<F>(text: impl Into<String>, style: F) -> Self
    where
        F: Fn(&DefaultTheme) -> TextStyle + 'static,
    {
        let text = text.into();
        Self::from_plain_text(text.clone(), style(&DefaultTheme::default())).document_with_theme(
            move |theme| TextDocument::from_plain_text(text.clone(), style(theme)),
        )
    }

    pub fn from_spans(spans: Vec<TextSpan>) -> Self {
        Self::new(TextDocument {
            paragraphs: vec![TextParagraph::from_spans(spans)],
        })
    }

    pub fn document(&self) -> &TextDocument {
        &self.document
    }

    pub fn set_document(&mut self, document: TextDocument) {
        self.document = document;
        self.document_source = None;
        self.layout = None;
        self.source_map = None;
        self.selection = TextSelection::new(TextCursor::default(), TextCursor::default());
        self.dragging_selection = false;
    }

    pub fn document_when<F>(mut self, reader: F) -> Self
    where
        F: Fn() -> TextDocument + 'static,
    {
        self.document_source = Some(ThemedValue::reader(reader));
        self
    }

    /// Show the document `document` makes from the widget's theme: the theme
    /// set on it, or else the one it inherits from a [`ThemeScope`] or its
    /// window.
    ///
    /// ```ignore
    /// RichText::default().document_with_theme(|theme| TextDocument {
    ///     paragraphs: vec![TextParagraph::from_spans(vec![
    ///         TextSpan::new("Build ", theme.body_text_style()),
    ///         TextSpan::new("passed", theme.text_style(theme.palette.accent)),
    ///     ])],
    /// })
    /// ```
    ///
    /// `document` is a function of the theme. The widget calls it when it
    /// is measured, and is measured again when the theme changes. For a
    /// document that follows other state, use [`Self::document_when`]. Of
    /// the two, the one set last wins, and [`Self::set_document`] replaces
    /// both. [`Self::document`] keeps returning the document the widget was
    /// built with.
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn document_with_theme<F>(mut self, document: F) -> Self
    where
        F: Fn(&DefaultTheme) -> TextDocument + 'static,
    {
        self.document_source = Some(ThemedValue::with_theme(document));
        self
    }

    /// Make a document set with [`Self::document_with_theme`] from `theme`
    /// and draw the selection in its selection color, in place of the theme
    /// the widget inherits.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    /// [`Self::theme`], reading the theme each time the widget is measured
    /// or paints a selection.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    pub fn semantic_name(mut self, name: impl Into<String>) -> Self {
        self.semantic_name = Some(name.into());
        self
    }

    pub fn padding(mut self, padding: Insets) -> Self {
        self.padding = padding;
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width.max(0.0);
        self
    }

    pub fn min_height(mut self, height: f32) -> Self {
        self.min_height = height.max(0.0);
        self
    }

    /// Enable character-level selection and publish it through `scope`.
    pub fn selectable(mut self, scope: SelectionScope) -> Self {
        self.selection_scope = Some(scope);
        self
    }

    pub fn clipboard_behavior(mut self, behavior: SelectionClipboardBehavior) -> Self {
        self.clipboard_behavior = behavior;
        self
    }

    pub fn copy_to_clipboard(self, enabled: bool) -> Self {
        self.clipboard_behavior(if enabled {
            SelectionClipboardBehavior::WidgetManaged
        } else {
            SelectionClipboardBehavior::AppManaged
        })
    }

    /// Map copied rendered text back to an original source representation.
    pub fn source_map(mut self, source_map: RichTextSourceMap) -> Self {
        self.source_map = Some(source_map);
        self
    }

    /// Draw the selection in `color`, in place of the selection color of
    /// the widget's theme.
    pub fn selection_color(mut self, color: Color) -> Self {
        self.selection_color = Some(color);
        self
    }

    fn current_document(&self) -> TextDocument {
        self.document_source
            .as_ref()
            .map(|source| source.get(&self.theme))
            .unwrap_or_else(|| self.document.clone())
    }

    /// Whether the document is made from the theme. Only then is the widget
    /// measured again when the theme changes.
    fn document_uses_theme(&self) -> bool {
        self.document_source
            .as_ref()
            .is_some_and(ThemedValue::uses_theme)
    }

    fn content_constraints(&self, constraints: Constraints) -> Constraints {
        Constraints::new(
            self.padding.inset(constraints.min),
            self.padding.inset(constraints.max),
        )
    }

    fn layout_request(
        &self,
        document: TextDocument,
        content_constraints: Constraints,
    ) -> TextLayoutRequest {
        let max_width = content_constraints.max.width;
        if max_width.is_finite() {
            TextLayoutRequest::new(document).with_box_size(Size::new(max_width.max(1.0), 1.0))
        } else {
            TextLayoutRequest::new(document)
        }
    }

    fn content_rect(&self, bounds: Rect) -> Rect {
        Rect::new(
            bounds.x() + self.padding.left,
            bounds.y() + self.padding.top,
            (bounds.width() - (self.padding.left + self.padding.right)).max(0.0),
            (bounds.height() - (self.padding.top + self.padding.bottom)).max(0.0),
        )
    }

    fn padded_size(&self, content_size: Size) -> Size {
        Size::new(
            (content_size.width + self.padding.left + self.padding.right).max(self.min_width),
            (content_size.height + self.padding.top + self.padding.bottom).max(self.min_height),
        )
    }

    fn text(&self) -> String {
        self.current_document().plain_text()
    }

    fn selection_range(&self, text_len: usize) -> Range<usize> {
        normalized_range(
            self.selection.anchor.utf8_offset..self.selection.focus.utf8_offset,
            text_len,
        )
    }

    fn selected_text(&self, text: &str) -> String {
        let range = self.selection_range(text.len());
        if range.is_empty() {
            return String::new();
        }
        self.source_map
            .as_ref()
            .map(|map| map.copy_range(range.clone()))
            .unwrap_or_else(|| text.get(range).unwrap_or_default().to_string())
    }

    fn layout_origin(&self, bounds: Rect) -> Option<Point> {
        let layout = self.layout.as_ref()?;
        let content = self.content_rect(bounds);
        let layout_bounds = layout.measurement().bounds;
        Some(Point::new(content.x() - layout_bounds.x(), content.y()))
    }

    fn point_to_cursor(&self, bounds: Rect, point: Point) -> Option<TextCursor> {
        let layout = self.layout.as_ref()?;
        let origin = self.layout_origin(bounds)?;
        Some(layout.hit_test_point(Point::new(point.x - origin.x, point.y - origin.y)))
    }

    fn publish_selection(&self, ctx: &mut EventCtx, text: &str) {
        let Some(scope) = &self.selection_scope else {
            return;
        };
        let owner = ctx.widget_id();
        let range = self.selection_range(text.len());
        let selected = self.selected_text(text);
        if range.is_empty() || selected.is_empty() {
            scope.clear_owner(owner);
        } else {
            scope.replace_text(owner, owner, range, text.len(), selected);
        }
        ctx.request_semantics();
    }

    fn set_selection(&mut self, ctx: &mut EventCtx, anchor: usize, focus: usize) {
        let text = self.text();
        let anchor = anchor.min(text.len());
        let focus = focus.min(text.len());
        let next = TextSelection::new(TextCursor::new(anchor), TextCursor::new(focus));
        if self.selection == next {
            return;
        }
        self.selection = next;
        self.publish_selection(ctx, &text);
        ctx.request_paint();
    }

    fn copy_selection(&self, ctx: &mut EventCtx) -> bool {
        let selected = self.selected_text(&self.text());
        if selected.is_empty() {
            return false;
        }
        ctx.set_clipboard_text(selected);
        true
    }

    fn handles_implicit_clipboard(&self) -> bool {
        self.clipboard_behavior.is_widget_managed()
    }
}

impl Default for RichText {
    fn default() -> Self {
        Self::plain("")
    }
}

impl Widget for RichText {
    fn can_skip_paint(&self, _: Rect, _: Rect, _: &PaintCtx) -> bool {
        false
    }

    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        // Text that can be selected shows the cursor for selecting it.
        self.selection_scope.is_some().then_some(CursorIcon::Text)
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if self.selection_scope.is_none() {
            return;
        }
        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                if let Some(cursor) = self.point_to_cursor(ctx.bounds(), pointer.position) {
                    let anchor = if pointer.modifiers.shift {
                        self.selection.anchor.utf8_offset
                    } else {
                        cursor.utf8_offset
                    };
                    self.set_selection(ctx, anchor, cursor.utf8_offset);
                    self.dragging_selection = true;
                    ctx.request_focus();
                    ctx.request_pointer_capture(pointer.pointer_id);
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Move
                    && self.dragging_selection
                    && ctx.phase() != EventPhase::Capture
                    && pointer.buttons.contains(PointerButton::Primary) =>
            {
                if let Some(cursor) = self.point_to_cursor(ctx.bounds(), pointer.position) {
                    self.set_selection(ctx, self.selection.anchor.utf8_offset, cursor.utf8_offset);
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && pointer.button == Some(PointerButton::Primary)
                    && self.dragging_selection =>
            {
                self.dragging_selection = false;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel => {
                if self.dragging_selection {
                    self.dragging_selection = false;
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.set_handled();
                }
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Secondary)
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                ctx.request_focus();
            }
            Event::Keyboard(key) if ctx.is_focused() && key.state == KeyState::Pressed => {
                let command = key.modifiers.control || key.modifiers.meta;
                match key.key.as_str() {
                    "a" | "A" if command => {
                        let len = self.text().len();
                        self.set_selection(ctx, 0, len);
                        ctx.set_handled();
                    }
                    "c" | "C" if command && self.handles_implicit_clipboard() => {
                        if self.copy_selection(ctx) {
                            ctx.set_handled();
                        }
                    }
                    "Escape" => {
                        self.set_selection(ctx, 0, 0);
                        ctx.set_handled();
                    }
                    _ => {}
                }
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
                let len = self.text().len();
                self.set_selection(ctx, 0, len);
                ctx.set_handled();
            }
            TextCommand::Cut | TextCommand::Paste => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if self.document_uses_theme() {
            self.theme.follow(ctx);
        }
        let document = self.current_document();
        let content_constraints = self.content_constraints(constraints);
        let request = self.layout_request(document, content_constraints);
        let handle = self.layout.as_ref().map(|layout| layout.handle());
        self.layout = ctx
            .layout()
            .layout_document_persistent(handle, request)
            .ok();

        let content_size = self
            .layout
            .as_ref()
            .map(|layout| {
                let measurement = layout.measurement();
                Size::new(measurement.width.max(0.0), measurement.height.max(0.0))
            })
            .unwrap_or(Size::ZERO);

        constraints.clamp(self.padded_size(content_size))
    }

    fn first_baseline(&self, _ctx: &MeasureCtx, _size: Size) -> Option<f32> {
        // The text starts at the top of the content area.
        let first = self.layout.as_ref()?.layout().lines().first()?;
        Some(self.padding.top + first.baseline)
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let Some(layout) = &self.layout else {
            return;
        };
        let Some(origin) = self.layout_origin(ctx.bounds()) else {
            return;
        };
        let text_len = layout.text().len();
        let selection = self.selection_range(text_len);
        if !selection.is_empty() {
            let color = self.selection_color.unwrap_or_else(|| {
                // The theme supplies the color, so the selection is painted
                // again when the theme changes.
                self.theme.follow(ctx);
                self.theme.get().palette.selection
            });
            for rect in layout.selection_rects(selection) {
                ctx.fill_rect(
                    Rect::new(
                        origin.x + rect.x(),
                        origin.y + rect.y(),
                        rect.width(),
                        rect.height(),
                    ),
                    color,
                );
            }
        }
        ctx.draw_persistent_text_layout(origin, layout);
    }

    fn accepts_focus(&self) -> bool {
        self.selection_scope.is_some()
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let text = self.current_document().plain_text();
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Text, ctx.bounds());
        node.name = Some(self.semantic_name.clone().unwrap_or_else(|| text.clone()));
        if self.semantic_name.is_some() {
            node.value = Some(SemanticsValue::Text(text));
        }
        ctx.push(node);
    }
}

#[cfg(test)]
mod tests {
    use super::{RichText, RichTextSourceMap, RichTextSourceSpan};
    use crate::SizedBox;
    use sui_core::{Color, SemanticsRole, SemanticsValue};
    use sui_runtime::{Application, RenderOutput, Widget, WindowBuilder};
    use sui_scene::SceneCommand;
    use sui_text::{FontStyle, FontWeight, TextDocument, TextParagraph, TextSpan, TextStyle};

    fn render<W>(root: W) -> RenderOutput
    where
        W: Widget + 'static,
    {
        let mut runtime = Application::new()
            .window(WindowBuilder::new().title("Rich text").root(root))
            .build()
            .unwrap();
        let window_id = runtime.window_ids()[0];
        runtime.render(window_id).unwrap()
    }

    fn two_span_document() -> TextDocument {
        let mut strong = TextStyle::new(Color::rgba(0.84, 0.16, 0.18, 1.0));
        strong.weight = FontWeight::BOLD;
        let mut emphasis = TextStyle::new(Color::rgba(0.10, 0.38, 0.82, 1.0));
        emphasis.style = FontStyle::Italic;
        TextDocument {
            paragraphs: vec![TextParagraph::from_spans(vec![
                TextSpan::new("Warm", strong),
                TextSpan::new(" cool", emphasis),
            ])],
        }
    }

    #[test]
    fn rich_text_paints_document_spans_without_color_override() {
        let output = render(RichText::new(two_span_document()));
        let mut shaped = None;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command {
                shaped = Some(text.clone());
            }
        });
        let shaped = shaped.expect("rich text should emit shaped text");
        assert_eq!(shaped.color_override, None);

        let layout = shaped
            .resolve(output.frame.text_layout_registry.as_ref())
            .expect("rich text layout should resolve");
        assert_eq!(layout.text(), "Warm cool");
        assert_eq!(layout.runs().len(), 2);
        assert_eq!(layout.run_style(0).weight, FontWeight::BOLD);
        assert_eq!(layout.run_style(1).style, FontStyle::Italic);
        assert_ne!(layout.run_style(0).color, layout.run_style(1).color);
    }

    #[test]
    fn rich_text_exposes_plain_text_semantics_for_named_document() {
        let document = TextDocument {
            paragraphs: vec![
                TextParagraph::new("First", TextStyle::new(Color::WHITE)),
                TextParagraph::new("Second", TextStyle::new(Color::WHITE)),
            ],
        };
        let output = render(RichText::new(document).semantic_name("Summary"));
        let node = output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Text)
            .expect("rich text should expose text semantics");

        assert_eq!(node.name.as_deref(), Some("Summary"));
        assert_eq!(
            node.value,
            Some(SemanticsValue::Text("First\nSecond".to_string()))
        );
    }

    #[test]
    fn rich_text_wraps_to_parent_constraints() {
        let output = render(SizedBox::new().width(96.0).child(RichText::from_plain_text(
            "alpha beta gamma delta epsilon",
            TextStyle::new(Color::WHITE),
        )));
        let mut line_count = 0;
        output.frame.scene.visit_commands(&mut |command| {
            if let SceneCommand::DrawShapedText(text) = command
                && let Some(layout) = text.resolve(output.frame.text_layout_registry.as_ref())
            {
                line_count = layout.lines().len();
            }
        });

        assert!(line_count > 1, "expected constrained rich text to wrap");
    }

    #[test]
    fn source_map_copies_complete_markdown_syntax_and_partial_content() {
        let source = "Use **strong** and `code`.";
        let rendered = "Use strong and code.";
        let map = RichTextSourceMap::new(
            source,
            rendered,
            vec![
                RichTextSourceSpan::new(0..4, 0..4, 0..4),
                RichTextSourceSpan::new(4..10, 4..14, 6..12),
                RichTextSourceSpan::new(10..15, 14..19, 14..19),
                RichTextSourceSpan::new(15..19, 19..25, 20..24),
                RichTextSourceSpan::new(19..20, 25..26, 25..26),
            ],
        );

        assert_eq!(map.copy_range(4..10), "**strong**");
        assert_eq!(map.copy_range(6..9), "ron");
        assert_eq!(map.copy_range(15..19), "`code`");
        assert_eq!(map.copy_range(4..19), "**strong** and `code`");
    }
}
