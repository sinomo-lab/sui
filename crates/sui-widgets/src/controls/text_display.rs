use super::*;
use crate::frame::stroke_border;

// A signal already shares its value and observers. A fresh label can
// keep its handle directly, with a boxed fallback for custom observables.
enum LabelSource {
    Fixed,
    Signal(Signal<String>),
    Observable(Box<dyn Observable<String>>),
    Reader(Box<dyn Fn() -> String>),
    Theme(Box<dyn Fn(&DefaultTheme) -> String>),
}

pub struct Label {
    text: String,
    single_line: bool,
    source: LabelSource,
    semantic_name: Option<String>,
    /// The theme whose body style the label falls back on, and which makes
    /// the text, style and color set with a `_with_theme` setter.
    theme: WidgetTheme,
    /// A complete style set on the label, which wins over the theme's.
    text_style: Option<ThemedValue<TextStyle>>,
    font_size_override: Option<f32>,
    line_height_override: Option<f32>,
    color: Option<ThemedValue<Color>>,
    layout: Option<PersistentTextLayout>,
    selection_scope: Option<SelectionScope>,
    clipboard_behavior: SelectionClipboardBehavior,
    selection: TextSelection,
    dragging_selection: Option<u64>,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            single_line: false,
            source: LabelSource::Fixed,
            semantic_name: None,
            theme: WidgetTheme::default(),
            text_style: None,
            font_size_override: None,
            line_height_override: None,
            color: None,
            layout: None,
            selection_scope: None,
            clipboard_behavior: SelectionClipboardBehavior::AppManaged,
            selection: TextSelection::new(TextCursor::new(0), TextCursor::new(0)),
            dragging_selection: None,
        }
    }

    /// Keep the label on one line, clipping overflow while retaining its full semantics.
    pub fn single_line(mut self, single_line: bool) -> Self {
        self.single_line = single_line;
        self
    }

    pub fn text_when<F>(mut self, reader: F) -> Self
    where
        F: Fn() -> String + 'static,
    {
        self.source = LabelSource::Reader(Box::new(reader));
        self
    }

    /// Show the text `text` makes from the label's theme: the theme set on
    /// the label, or else the one it inherits from a [`ThemeScope`] or its
    /// window.
    ///
    /// `text` is a function of the theme. The label calls it when it is
    /// measured, painted or described to assistive technology, and keeps
    /// what it painted until the theme changes. For text that follows
    /// other state, use [`Self::text_when`] or [`Self::text_from`].
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn text_with_theme<F>(mut self, text: F) -> Self
    where
        F: Fn(&DefaultTheme) -> String + 'static,
    {
        self.source = LabelSource::Theme(Box::new(text));
        self
    }

    /// Bind label text to an observable value.
    ///
    /// Changes automatically invalidate text measurement, paint, and
    /// semantics for this retained label instance.
    pub fn text_from<O>(mut self, source: O) -> Self
    where
        O: Observable<String> + 'static,
    {
        self.text = source.get();
        self.source = match (&source as &dyn std::any::Any).downcast_ref::<Signal<String>>() {
            Some(signal) => LabelSource::Signal(signal.clone()),
            None => LabelSource::Observable(Box::new(source)),
        };
        self
    }

    pub fn semantic_name(mut self, name: impl Into<String>) -> Self {
        self.semantic_name = Some(name.into());
        self
    }

    pub fn selectable(mut self, selection_scope: SelectionScope) -> Self {
        self.selection_scope = Some(selection_scope);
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

    pub fn selection_scope(&self) -> Option<&SelectionScope> {
        self.selection_scope.as_ref()
    }

    /// Take the default text style from `theme`, in place of the theme the
    /// label inherits. A style, color, font size, or line height set on the
    /// label wins over it, whichever came first.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    /// [`Self::theme`], reading the theme each time the label lays out.
    pub fn theme_when<F>(mut self, theme: F) -> Self
    where
        F: Fn() -> DefaultTheme + 'static,
    {
        self.theme.set_reader(theme);
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.source = LabelSource::Fixed;
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(ThemedValue::Fixed(color));
        self
    }

    pub fn color_when<F>(mut self, color: F) -> Self
    where
        F: Fn() -> Color + 'static,
    {
        self.color = Some(ThemedValue::reader(color));
        self
    }

    /// Draw the text in the color `color` makes from the label's theme: the
    /// theme set on the label, or else the one it inherits from a
    /// [`ThemeScope`] or its window.
    ///
    /// ```ignore
    /// Label::new("Last saved a minute ago").color_with_theme(|theme| theme.palette.text_muted)
    /// ```
    ///
    /// `color` is a function of the theme. The label calls it when it is
    /// measured or painted, and keeps what it painted until the theme
    /// changes. For a color that follows other state, use
    /// [`Self::color_when`].
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn color_with_theme<F>(mut self, color: F) -> Self
    where
        F: Fn(&DefaultTheme) -> Color + 'static,
    {
        self.color = Some(ThemedValue::with_theme(color));
        self
    }

    pub fn font_size(mut self, font_size: f32) -> Self {
        self.font_size_override = Some(font_size.max(1.0));
        self
    }

    pub fn line_height(mut self, line_height: f32) -> Self {
        self.line_height_override = Some(line_height.max(1.0));
        self
    }

    /// Draw the label in `text_style`, in place of the theme's. A color, font
    /// size, or line height set on the label still layers over it.
    pub fn text_style(mut self, text_style: TextStyle) -> Self {
        self.text_style = Some(ThemedValue::Fixed(text_style));
        self
    }

    /// [`Self::text_style`], resolving the style each time the label is
    /// measured or painted.
    pub fn text_style_when<F>(mut self, text_style: F) -> Self
    where
        F: Fn() -> TextStyle + 'static,
    {
        self.text_style = Some(ThemedValue::reader(text_style));
        self
    }

    /// Draw the label in the style `text_style` makes from the label's
    /// theme, in place of the theme's body style: the theme set on the
    /// label, or else the one it inherits from a [`ThemeScope`] or its
    /// window. A color, font size, or line height set on the label still
    /// layers over it.
    ///
    /// ```ignore
    /// Label::new("Save").text_style_with_theme(DefaultTheme::button_text_style)
    ///
    /// Label::new("Updated a minute ago")
    ///     .text_style_with_theme(|theme| theme.mono_text_style(theme.palette.text_muted))
    /// ```
    ///
    /// `text_style` is a function of the theme. The label calls it when it
    /// is measured or painted, and keeps what it painted until the theme
    /// changes. For a style that follows other state, use
    /// [`Self::text_style_when`].
    ///
    /// [`ThemeScope`]: crate::ThemeScope
    pub fn text_style_with_theme<F>(mut self, text_style: F) -> Self
    where
        F: Fn(&DefaultTheme) -> TextStyle + 'static,
    {
        self.text_style = Some(ThemedValue::with_theme(text_style));
        self
    }

    fn current_text(&self) -> String {
        match &self.source {
            LabelSource::Fixed => self.text.clone(),
            LabelSource::Signal(signal) => signal.get(),
            LabelSource::Observable(source) => source.get(),
            LabelSource::Reader(read) => read(),
            LabelSource::Theme(read) => self.theme.with(read),
        }
    }

    // Resolve user style callbacks before borrowing an observable. The
    // reader only measures text and never calls back into the widget.
    fn read_for_measure(&self, ctx: &MeasureCtx, mut read: impl FnMut(&str)) {
        match &self.source {
            LabelSource::Signal(signal) => {
                ctx.observe_ref(signal, InvalidationKind::Text, |text| read(text))
            }
            LabelSource::Observable(source) => {
                ctx.observe_ref(source.as_ref(), InvalidationKind::Text, |text| read(text))
            }
            LabelSource::Fixed => read(&self.text),
            LabelSource::Reader(_) | LabelSource::Theme(_) => read(&self.current_text()),
        }
    }

    fn measure_label(&mut self, ctx: &MeasureCtx, constraints: Constraints, commit: bool) -> Size {
        self.theme.follow(ctx);
        let style = self.resolved_style();
        let mut size = Size::ZERO;
        let mut layout = None;
        self.read_for_measure(ctx, |text| {
            let natural = measure_text_size(ctx, text, &style);
            if self.single_line {
                size = Size::new(natural.width, style.line_height);
                return;
            }

            let max_width = constraints.max.width;
            let wraps = max_width.is_finite() && natural.width > max_width;
            size = natural;
            if wraps {
                size.width = max_width.max(0.0);
            }
            if !wraps && self.selection_scope.is_none() && !Self::has_explicit_line_break(text) {
                return;
            }

            // Wrapping fixes the width, so a committed layout can supply
            // the height directly. A selectable or multiline label that
            // fits may still shrink before we commit its layout.
            let width = size.width.max(1.0);
            let measure_at_width = || {
                ctx.layout()
                    .measure_text_size_at_width(text, &style, width)
                    .unwrap_or(natural)
            };
            if !wraps {
                let measured = measure_at_width();
                size = Size::new(measured.width.min(max_width).max(0.0), measured.height);
            }
            if commit {
                layout = ctx
                    .layout()
                    .shape_text_persistent_ref(
                        self.layout.as_ref().map(|layout| layout.handle()),
                        text,
                        Size::new(size.width.max(1.0), f32::INFINITY),
                        &style,
                    )
                    .ok();
            }
            if wraps {
                size.height = layout.as_ref().map_or_else(
                    || measure_at_width().height,
                    |shaped| shaped.measurement().height,
                );
            }
        });
        if commit {
            self.layout = layout;
        }
        constraints.clamp(Size::new(size.width, size.height.max(style.line_height)))
    }

    pub(super) fn resolved_style(&self) -> TextStyle {
        let mut style = match &self.text_style {
            Some(style) => style.get(&self.theme),
            None => self.theme.with(DefaultTheme::body_text_style),
        };
        if let Some(font_size) = self.font_size_override {
            style.font_size = font_size;
        }
        if let Some(line_height) = self.line_height_override {
            style.line_height = line_height;
        }
        if let Some(color) = &self.color {
            style.color = color.get(&self.theme);
        }
        style
    }

    fn has_explicit_line_break(text: &str) -> bool {
        text.bytes().any(|byte| matches!(byte, b'\n' | b'\r'))
    }

    fn owner_id(widget_id: WidgetId) -> SelectionOwnerId {
        SelectionOwnerId::from(widget_id)
    }

    fn selected_range(&self, text_len: usize) -> std::ops::Range<usize> {
        selection_range(&self.selection, text_len)
    }

    fn active_selection_range(
        &self,
        widget_id: WidgetId,
        text_len: usize,
    ) -> Option<std::ops::Range<usize>> {
        let owner = Self::owner_id(widget_id);
        let range = self.selected_range(text_len);
        self.selection_scope
            .as_ref()
            .is_some_and(|scope| scope.has_owner_selection(owner))
            .then_some(range)
            .filter(|range| !range.is_empty())
    }

    fn sync_selection_scope(&self, ctx: &mut EventCtx, text: &str) {
        let Some(scope) = &self.selection_scope else {
            return;
        };
        let owner = Self::owner_id(ctx.widget_id());
        let range = self.selected_range(text.len());
        let selected = text.get(range.clone()).unwrap_or("").to_string();
        let change = scope.replace_text(owner, owner, range, text.len(), selected);
        request_selection_change(ctx, change);
    }

    fn label_layout_origin_for_event(&self, bounds: Rect, layout: &PersistentTextLayout) -> Point {
        let measurement = layout.measurement();
        let height = self
            .resolved_style()
            .line_height
            .max(measurement.height)
            .min(bounds.height());
        Point::new(
            bounds.x() - measurement.bounds.x(),
            bounds.y() + ((bounds.height() - height).max(0.0) * 0.5),
        )
    }

    fn hit_test_offset(&self, bounds: Rect, position: Point, text_len: usize) -> usize {
        self.layout
            .as_ref()
            .map(|layout| {
                let origin = self.label_layout_origin_for_event(bounds, layout);
                layout
                    .hit_test_point(Point::new(position.x - origin.x, position.y - origin.y))
                    .utf8_offset
                    .min(text_len)
            })
            .unwrap_or(text_len)
    }

    fn set_selection(&mut self, anchor: usize, focus: usize, text_len: usize) {
        self.selection = TextSelection::new(
            TextCursor::new(anchor.min(text_len)),
            TextCursor::new(focus.min(text_len)),
        );
    }

    fn handles_implicit_clipboard(&self) -> bool {
        self.clipboard_behavior.is_widget_managed()
    }

    fn copy_selection(&self, ctx: &mut EventCtx) -> bool {
        let text = self.current_text();
        let range = self.selected_range(text.len());
        let Some(selected) = text.get(range).filter(|selected| !selected.is_empty()) else {
            return false;
        };
        ctx.set_clipboard_text(selected);
        true
    }
}

impl Widget for Label {
    fn clamps_probe_height(&self) -> bool {
        self.supports_output_reuse()
    }
    fn prefers_natural_height_probe(&self) -> bool {
        // Wrapping depends only on width. Measuring a label always
        // computes the line height before clamping it to the available box.
        self.clamps_probe_height()
    }

    fn supports_output_reuse(&self) -> bool {
        // What a reader returns can change with nothing telling the runtime.
        // A style, a color or text made from the theme changes with the
        // theme alone, which the label follows.
        !matches!(self.source, LabelSource::Reader(_))
            && !self.theme.has_reader()
            && !self.text_style.as_ref().is_some_and(ThemedValue::is_reader)
            && !self.color.as_ref().is_some_and(ThemedValue::is_reader)
            && self.selection_scope.is_none()
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if self.selection_scope.is_none() {
            return;
        }

        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary)
                    && ctx.phase() != sui_runtime::EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                let text = self.current_text();
                let offset = self.hit_test_offset(ctx.bounds(), pointer.position, text.len());
                let anchor = if pointer.modifiers.shift {
                    self.selection.anchor.utf8_offset
                } else {
                    offset
                };
                self.set_selection(anchor, offset, text.len());
                self.dragging_selection = Some(pointer.pointer_id);
                self.sync_selection_scope(ctx, &text);
                ctx.request_focus();
                ctx.request_pointer_capture(pointer.pointer_id);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Move
                    && self.dragging_selection == Some(pointer.pointer_id)
                    && pointer.buttons.contains(PointerButton::Primary) =>
            {
                let text = self.current_text();
                let anchor = self.selection.anchor.utf8_offset;
                let focus = self.hit_test_offset(ctx.bounds(), pointer.position, text.len());
                self.set_selection(anchor, focus, text.len());
                self.sync_selection_scope(ctx, &text);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && self.dragging_selection == Some(pointer.pointer_id) =>
            {
                self.dragging_selection = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    && self.dragging_selection == Some(pointer.pointer_id) =>
            {
                self.dragging_selection = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Secondary)
                    && ctx.phase() != EventPhase::Capture
                    && ctx.bounds().contains(pointer.position) =>
            {
                // Preserve the active selection while handing the same press
                // to a wrapping ContextMenu. Its activation can route a
                // TextCommand back to this label after focus moves to the menu.
                ctx.request_focus();
                ctx.request_paint();
                ctx.request_semantics();
            }
            Event::Keyboard(key)
                if key.state == KeyState::Pressed
                    && ctx.is_focused()
                    && (key.modifiers.control || key.modifiers.meta)
                    && matches!(key.key.as_str(), "a" | "A") =>
            {
                let text = self.current_text();
                self.set_selection(0, text.len(), text.len());
                self.sync_selection_scope(ctx, &text);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Keyboard(key)
                if key.state == KeyState::Pressed
                    && ctx.is_focused()
                    && (key.modifiers.control || key.modifiers.meta)
                    && matches!(key.key.as_str(), "c" | "C")
                    && self.handles_implicit_clipboard() =>
            {
                if self.copy_selection(ctx) {
                    ctx.set_handled();
                }
            }
            Event::Keyboard(key)
                if key.state == KeyState::Pressed && ctx.is_focused() && key.key == "Escape" =>
            {
                if let Some(scope) = &self.selection_scope {
                    let change = scope.clear_owner(Self::owner_id(ctx.widget_id()));
                    request_selection_change(ctx, change);
                }
                self.set_selection(0, 0, 0);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Semantics(semantics) if semantics.target == ctx.widget_id() => {
                match &semantics.action {
                    SemanticsActionRequest::SetSelection(selection) => {
                        let text = self.current_text();
                        self.set_selection(selection.start, selection.end, text.len());
                        self.sync_selection_scope(ctx, &text);
                        ctx.request_paint();
                        ctx.request_semantics();
                        ctx.set_handled();
                    }
                    SemanticsActionRequest::Copy
                        if self.handles_implicit_clipboard() && self.copy_selection(ctx) =>
                    {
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
            TextCommand::SelectAll => {
                let text = self.current_text();
                self.set_selection(0, text.len(), text.len());
                self.sync_selection_scope(ctx, &text);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            TextCommand::Copy => {
                if self.copy_selection(ctx) {
                    ctx.set_handled();
                }
            }
            TextCommand::Cut | TextCommand::Paste => {}
        }
    }

    fn intrinsic_size(
        &mut self,
        ctx: &mut MeasureCtx,
        axis: Axis,
        available_cross: f32,
    ) -> IntrinsicSize {
        self.theme.follow(ctx);
        if axis == Axis::Horizontal {
            let style = self.resolved_style();
            let mut result = IntrinsicSize::fixed(0.0);
            self.read_for_measure(ctx, |text| {
                let natural = measure_text_size(ctx, text, &style).width;
                let minimum = text
                    .split_whitespace()
                    .map(|segment| measure_text_size(ctx, segment, &style).width)
                    .fold(0.0_f32, f32::max);
                result = IntrinsicSize::new(minimum, natural);
            });
            return result;
        }

        let width = if available_cross.is_finite() {
            available_cross.max(0.0)
        } else {
            f32::INFINITY
        };
        let size = self.measure_size(
            ctx,
            Constraints::new(Size::ZERO, Size::new(width, f32::INFINITY)),
        );
        IntrinsicSize::fixed(size.height)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_label(ctx, constraints, false)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.measure_label(ctx, constraints, true)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.theme.follow(ctx);
        // Where paint puts the first line: a laid-out paragraph as a block,
        // and a single line centered in the label's height.
        if !self.single_line
            && let Some(layout) = &self.layout
        {
            return paragraph_first_baseline(
                ctx.window_id(),
                size.height,
                layout.layout(),
                VerticalAlign::Center,
            );
        }
        let mut text = self.current_text();
        if self.single_line {
            text = text.replace(['\r', '\n'], " ");
        }
        let measurement = ctx
            .layout()
            .measure_text(text, self.resolved_style())
            .ok()?;
        Some(centered_line_baseline(
            ctx.window_id(),
            size.height,
            measurement,
        ))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        // A freshly built label can paint from borrowed text. Resolve
        // styles before borrowing a signal so user code never runs under
        // its read lock.
        if !self.single_line
            && self.layout.is_none()
            && !matches!(self.source, LabelSource::Reader(_) | LabelSource::Theme(_))
        {
            let style = self.resolved_style();
            let mut draw =
                |text: &str| paint_text(ctx, ctx.bounds(), text, &style, TextAlign::Start);
            match &self.source {
                LabelSource::Signal(signal) => signal.with(|text| draw(text)),
                LabelSource::Observable(source) => source.read(&mut |text| draw(text)),
                _ => draw(&self.text),
            }
            return;
        }
        let text = self.current_text();
        let style = self.resolved_style();
        if self.single_line {
            let text = text.replace(['\r', '\n'], " ");
            ctx.push_clip_rect(ctx.bounds());
            paint_text_line(ctx, ctx.bounds(), &text, &style, TextAlign::Start);
            ctx.pop_clip();
            return;
        }
        if let Some(layout) = &self.layout {
            let origin = paragraph_origin(
                ctx,
                ctx.bounds(),
                layout.layout(),
                0.0,
                layout.layout().box_size().width,
                VerticalAlign::Center,
            );
            if let Some(range) = self.active_selection_range(ctx.widget_id(), text.len()) {
                let selection = self.theme.with(|theme| theme.palette.selection);
                for rect in layout.selection_rects(range) {
                    ctx.fill_rect(rect.translate(origin.to_vector()), selection);
                }
            }
            ctx.draw_persistent_text_layout(origin, layout);
        } else {
            paint_text(ctx, ctx.bounds(), &text, &style, TextAlign::Start);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.semantic_name.is_none() && self.selection_scope.is_none() {
            // Copy straight into the frame's name storage. No widget or
            // theme callbacks run while the signal is borrowed.
            let mut emit = |text: &str| {
                ctx.push_named(SemanticsRole::Text, text, &[]);
            };
            match &self.source {
                LabelSource::Fixed => return emit(&self.text),
                LabelSource::Signal(source) => return source.with(|text| emit(text)),
                _ => {}
            }
        }
        let text = self.current_text();
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Text, ctx.bounds());
        if let Some(name) = &self.semantic_name {
            node.name = Some(name.clone());
            node.value = Some(SemanticsValue::Text(text));
        } else {
            node.name = Some(text);
        }
        if self.selection_scope.is_some() {
            node.actions = vec![SemanticsAction::Focus, SemanticsAction::SetSelection];
            if self.handles_implicit_clipboard() {
                node.actions.push(SemanticsAction::Copy);
            }
            node.state.focused = ctx.is_focused();
        }
        ctx.push(node);
    }

    fn accepts_focus(&self) -> bool {
        self.selection_scope.is_some()
    }

    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        // Text that can be selected shows the cursor for selecting it.
        self.selection_scope.is_some().then_some(CursorIcon::Text)
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, _focused: bool) {
        ctx.request_paint();
        ctx.request_semantics();
    }
}

pub struct Link {
    theme: WidgetTheme,
    label: String,
    label_reader: Option<Box<dyn Fn() -> String>>,
    url: String,
    url_reader: Option<Box<dyn Fn() -> String>>,
    semantic_name: Option<String>,
    text_style: Option<TextStyle>,
    enabled: bool,
    enabled_reader: Option<Box<dyn Fn() -> bool>>,
    hovered: bool,
    pressed: bool,
    measurement: Option<TextMeasurement>,
    on_open: Option<Box<dyn FnMut(&str)>>,
    on_open_with_ctx: Option<Box<dyn FnMut(&mut EventCtx, &str)>>,
}

impl Link {
    pub fn new(label: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            theme: WidgetTheme::default(),
            label: label.into(),
            label_reader: None,
            url: url.into(),
            url_reader: None,
            semantic_name: None,
            text_style: None,
            enabled: true,
            enabled_reader: None,
            hovered: false,
            pressed: false,
            measurement: None,
            on_open: None,
            on_open_with_ctx: None,
        }
    }

    /// A link labeled with its own URL.
    pub fn from_url(url: impl Into<String>) -> Self {
        let url = url.into();
        Self::new(url.clone(), url)
    }

    /// The URL the link opens.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self.url_reader = None;
        self
    }

    pub fn label_when<F>(mut self, reader: F) -> Self
    where
        F: Fn() -> String + 'static,
    {
        self.label_reader = Some(Box::new(reader));
        self
    }

    pub fn url_when<F>(mut self, reader: F) -> Self
    where
        F: Fn() -> String + 'static,
    {
        self.url_reader = Some(Box::new(reader));
        self
    }

    pub fn semantic_name(mut self, name: impl Into<String>) -> Self {
        self.semantic_name = Some(name.into());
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

    pub fn text_style(mut self, text_style: TextStyle) -> Self {
        self.text_style = Some(text_style);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self.enabled_reader = None;
        self
    }

    pub fn enabled_when<F>(mut self, enabled: F) -> Self
    where
        F: Fn() -> bool + 'static,
    {
        self.enabled_reader = Some(Box::new(enabled));
        self
    }

    pub fn on_open<F>(mut self, on_open: F) -> Self
    where
        F: FnMut(&str) + 'static,
    {
        self.on_open = Some(Box::new(on_open));
        self
    }

    pub fn on_open_with_ctx<F>(mut self, on_open: F) -> Self
    where
        F: FnMut(&mut EventCtx, &str) + 'static,
    {
        self.on_open_with_ctx = Some(Box::new(on_open));
        self
    }

    fn current_label(&self) -> String {
        single_line_text(
            self.label_reader
                .as_ref()
                .map(|reader| reader())
                .unwrap_or_else(|| self.label.clone()),
        )
    }

    fn current_url(&self) -> String {
        single_line_text(
            self.url_reader
                .as_ref()
                .map(|reader| reader())
                .unwrap_or_else(|| self.url.clone()),
        )
        .trim()
        .to_string()
    }

    fn is_enabled(&self) -> bool {
        self.enabled_reader
            .as_ref()
            .map(|enabled| enabled())
            .unwrap_or(self.enabled)
    }

    fn resolved_theme(&self) -> DefaultTheme {
        self.theme.get()
    }

    fn resolved_text_style(&self, color: Color) -> TextStyle {
        let mut style = self
            .text_style
            .clone()
            .unwrap_or_else(|| self.resolved_theme().body_text_style());
        style.color = color;
        style
    }

    fn resolved_color(&self, theme: &DefaultTheme) -> Color {
        if !self.is_enabled() {
            return theme
                .palette
                .placeholder
                .with_alpha(theme.interaction.disabled_content_opacity);
        }
        if self.pressed {
            theme.palette.accent_pressed
        } else if self.hovered {
            theme.palette.accent_hover
        } else {
            theme.palette.accent
        }
    }

    fn is_visible_parts(label: &str, url: &str) -> bool {
        !label.trim().is_empty() && !url.trim().is_empty()
    }

    fn is_visible(&self) -> bool {
        Self::is_visible_parts(&self.current_label(), &self.current_url())
    }

    fn can_activate_parts(&self, label: &str, url: &str) -> bool {
        self.is_enabled() && Self::is_visible_parts(label, url)
    }

    fn activate(&mut self, ctx: &mut EventCtx) {
        let label = self.current_label();
        let url = self.current_url();
        if !self.can_activate_parts(&label, &url) {
            return;
        }
        if let Some(on_open) = &mut self.on_open {
            on_open(&url);
        }
        if let Some(on_open) = &mut self.on_open_with_ctx {
            on_open(ctx, &url);
        }
    }

    fn set_hovered(&mut self, hovered: bool, ctx: &mut EventCtx) {
        if self.hovered != hovered {
            self.hovered = hovered;
            ctx.request_paint();
            ctx.request_semantics();
        }
    }

    fn reset_interaction(&mut self, ctx: &mut EventCtx) {
        if self.hovered || self.pressed {
            self.hovered = false;
            self.pressed = false;
            ctx.request_paint();
            ctx.request_semantics();
        }
    }
}

impl Widget for Link {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if !self.is_visible() || !self.is_enabled() {
            self.reset_interaction(ctx);
            return;
        }

        match event {
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Move => {
                self.set_hovered(ctx.bounds().contains(pointer.position), ctx);
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Enter => {
                self.set_hovered(ctx.bounds().contains(pointer.position), ctx);
            }
            Event::Pointer(_pointer) if _pointer.kind == PointerEventKind::Leave => {
                self.set_hovered(false, ctx);
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary) =>
            {
                self.pressed = true;
                self.hovered = true;
                ctx.request_pointer_capture(pointer.pointer_id);
                ctx.request_focus();
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && pointer.button == Some(PointerButton::Primary) =>
            {
                let hovered = ctx.bounds().contains(pointer.position);
                let activate = self.pressed && hovered;
                self.pressed = false;
                self.hovered = hovered;
                ctx.release_pointer_capture(pointer.pointer_id);
                if activate {
                    self.activate(ctx);
                }
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            Event::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel => {
                if self.pressed {
                    self.pressed = false;
                    self.hovered = false;
                    ctx.release_pointer_capture(pointer.pointer_id);
                    ctx.request_paint();
                    ctx.request_semantics();
                    ctx.set_handled();
                }
            }
            Event::Keyboard(key)
                if key.state == KeyState::Pressed
                    && ctx.is_focused()
                    && matches!(key.key.as_str(), "Enter" | " ") =>
            {
                self.activate(ctx);
                ctx.request_paint();
                ctx.request_semantics();
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let label = self.current_label();
        let url = self.current_url();
        if !Self::is_visible_parts(&label, &url) {
            self.measurement = None;
            return constraints.clamp(Size::ZERO);
        }

        let theme = self.resolved_theme();
        let style = self.resolved_text_style(self.resolved_color(&theme));
        let measurement = measure_text(ctx, &label, &style);
        self.measurement = Some(measurement);
        constraints.clamp(Size::new(
            measurement.width,
            measurement.height.max(style.line_height),
        ))
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        // One line, centered in the link's height as paint centers it.
        let measurement = self.measurement?;
        Some(centered_line_baseline(
            ctx.window_id(),
            size.height,
            measurement,
        ))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let label = self.current_label();
        let url = self.current_url();
        if !Self::is_visible_parts(&label, &url) {
            return;
        }

        let theme = self.resolved_theme();
        let color = self.resolved_color(&theme);
        let style = self.resolved_text_style(color);
        let bounds = ctx.bounds();
        ctx.push_clip_rect(bounds);
        paint_text_line(ctx, bounds, &label, &style, TextAlign::Start);
        ctx.pop_clip();

        let measured_width = self
            .measurement
            .map(|measurement| measurement.width)
            .unwrap_or(bounds.width())
            .min(bounds.width())
            .max(0.0);
        if measured_width > 0.0 {
            let underline_y = bounds.y() + bounds.height() - physical_pixels(ctx, 2.0);
            let mut underline = PathBuilder::new();
            underline
                .move_to(Point::new(bounds.x(), underline_y))
                .line_to(Point::new(bounds.x() + measured_width, underline_y));
            ctx.stroke(
                underline.build(),
                color,
                StrokeStyle::new(physical_pixels(ctx, 1.0)),
            );
        }

        if ctx.is_focused() && self.is_enabled() {
            stroke_border(
                ctx,
                bounds.inflate(physical_pixels(ctx, 2.0), physical_pixels(ctx, 1.0)),
                0.0,
                physical_pixels(ctx, 1.0),
                theme.palette.focus_ring,
            );
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = self.current_label();
        let url = self.current_url();
        if !Self::is_visible_parts(&label, &url) {
            return;
        }

        let enabled = self.is_enabled();
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Link, ctx.bounds());
        node.name = Some(self.semantic_name.clone().unwrap_or(label));
        node.value = Some(SemanticsValue::Text(url));
        node.state.focused = ctx.is_focused();
        node.state.hovered = self.hovered && enabled;
        node.state.disabled = !enabled;
        node.actions = if enabled {
            vec![SemanticsAction::Focus, SemanticsAction::Activate]
        } else {
            Vec::new()
        };
        ctx.push(node);
    }

    fn accepts_focus(&self) -> bool {
        self.is_enabled() && self.is_visible()
    }

    fn cursor_at(&self, _bounds: Rect, _point: Point) -> Option<CursorIcon> {
        (self.is_enabled() && self.is_visible()).then_some(CursorIcon::Pointer)
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, _focused: bool) {
        ctx.request_paint();
        ctx.request_semantics();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sui_core::WidgetId;
    use sui_text::{FontRegistry, TextSystem};
    #[test]
    fn wrapped_label_probes_preserve_the_committed_layout_and_match_final_size() {
        use std::sync::Arc;
        let system = Arc::new(TextSystem::new());
        let mut ctx = MeasureCtx::with_layout(
            sui_core::WindowId::new(1),
            WidgetId::new(1),
            Rect::ZERO,
            sui_layout::LayoutContext::new(
                sui_core::DpiInfo::default(),
                system.clone(),
                Arc::new(FontRegistry::new()),
                Arc::new(sui_scene::ImageRegistry::new()),
            ),
        );
        let text = Signal::new("several words on the first line".to_string());
        let mut label = Label::new("")
            .text_from(text.clone())
            .selectable(SelectionScope::new());
        let at = |width| Constraints::new(Size::ZERO, Size::new(width, f32::INFINITY));
        let first_size = label.measure_size(&mut ctx, at(56.0));
        assert!(system.text_layout_registry().is_empty());
        assert_eq!(first_size, label.measure(&mut ctx, at(56.0)));
        let handle = label.layout.as_ref().unwrap().handle();
        for value in [
            "first\nsecond",
            "a much longer line that wraps",
            "אבגדה office",
            "",
        ] {
            text.set(value.to_string());
            for width in [0.0, 32.25, 400.0, f32::INFINITY] {
                let snapshot = system.text_layout_registry();
                let pinned = label.layout.clone();
                let size = label.measure_size(&mut ctx, at(width));
                let intrinsic = label.intrinsic_size(&mut ctx, sui_layout::Axis::Vertical, width);
                assert_eq!(intrinsic.natural, size.height);
                assert_eq!(label.layout, pinned);
                assert!(Arc::ptr_eq(&snapshot, &system.text_layout_registry()));
                assert_eq!(label.measure(&mut ctx, at(width)), size);
                assert_eq!(label.layout.as_ref().unwrap().handle(), handle);
            }
        }
    }
}
