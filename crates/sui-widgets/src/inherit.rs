//! Widgets that provide values, a theme among them, to everything under them.

use std::{cell::RefCell, rc::Rc};

use sui_core::{Rect, Size};
use sui_layout::{Axis, Constraints};
use sui_reactive::Observable;
use sui_runtime::{
    ArrangeCtx, EventCtx, InheritedValues, MeasureCtx, PaintCtx, SemanticsCtx, SingleChild, Widget,
    WidgetPodMutVisitor, WidgetPodVisitor,
};

use crate::DefaultTheme;

/// Provides values to its child and to every widget under it.
///
/// A widget reads the nearest value of a type from its context:
/// `ctx.inherited::<EditorTokens>()` in measure, arrange, paint, semantics or
/// an event handler. A value is found by its type, so give each kind of
/// value a type of its own.
///
/// ```ignore
/// use sui::prelude::*;
///
/// #[derive(Clone, PartialEq)]
/// struct EditorTokens {
///     gutter_width: f32,
/// }
///
/// fn editor_pane(editor: impl Widget + 'static) -> impl Widget {
///     Provide::new(EditorTokens { gutter_width: 48.0 }, editor)
/// }
/// ```
pub struct Provide {
    values: InheritedValues,
    child: SingleChild,
}

impl Provide {
    /// Provides `value`, which stays as it is.
    pub fn new<T, W>(value: T, child: W) -> Self
    where
        T: Clone + 'static,
        W: Widget + 'static,
    {
        Self::values(InheritedValues::new().with(value), child)
    }

    /// Provides a value that follows `source`, such as a `Signal<T>`. The
    /// widgets that read the value are measured or painted again when it
    /// changes, and no others.
    pub fn from_source<T, O, W>(source: O, child: W) -> Self
    where
        T: 'static,
        O: Observable<T> + 'static,
        W: Widget + 'static,
    {
        Self::values(InheritedValues::new().with_source(source), child)
    }

    /// Provides a value made from the value of the same type provided
    /// above: by a [`Provide`] further up, or by the window. `make` gets
    /// `None` where nothing above provides one.
    ///
    /// The value follows the one above it: when that changes, the widgets
    /// under this one that read the value are measured or painted again,
    /// and no others. `make` is called again then and not before, so its
    /// result should depend on the value above alone.
    ///
    /// ```ignore
    /// use sui::prelude::*;
    ///
    /// #[derive(Clone, Default)]
    /// struct EditorTokens {
    ///     gutter_width: f32,
    /// }
    ///
    /// // The tokens of the editor around the minimap, with half the gutter.
    /// fn minimap_pane(minimap: impl Widget + 'static) -> impl Widget {
    ///     Provide::map(
    ///         |above: Option<&EditorTokens>| {
    ///             let mut tokens = above.cloned().unwrap_or_default();
    ///             tokens.gutter_width *= 0.5;
    ///             tokens
    ///         },
    ///         minimap,
    ///     )
    /// }
    /// ```
    pub fn map<T, W>(make: impl Fn(Option<&T>) -> T + 'static, child: W) -> Self
    where
        T: Clone + 'static,
        W: Widget + 'static,
    {
        Self::values(InheritedValues::new().with_derived(make), child)
    }

    /// Provides a set of values built elsewhere.
    pub fn values<W>(values: InheritedValues, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            values,
            child: SingleChild::new(child),
        }
    }

    /// Provides `value` as well.
    pub fn and<T>(mut self, value: T) -> Self
    where
        T: Clone + 'static,
    {
        self.values = self.values.with(value);
        self
    }

    /// Provides a value that follows `source` as well.
    pub fn and_from<T, O>(mut self, source: O) -> Self
    where
        T: 'static,
        O: Observable<T> + 'static,
    {
        self.values = self.values.with_source(source);
        self
    }
}

impl Widget for Provide {
    fn supports_output_reuse(&self) -> bool {
        true
    }

    fn provides(&self) -> Option<InheritedValues> {
        Some(self.values.clone())
    }

    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.child.measure_axis(ctx, constraints, axis)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure_size(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.child.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.child.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.child.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.child.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.child.visit_children_mut(visitor);
    }
}

/// Gives its child, and every widget under it, a theme.
///
/// A widget reads the theme with [`ThemeContext::theme`]. The nearest scope
/// wins, so a scope inside another gives part of an interface a theme of its
/// own: a dark sidebar in a light window, or a panel of compact controls.
///
/// ```ignore
/// use sui::prelude::*;
///
/// fn shell(theme: Signal<DefaultTheme>, content: impl Widget + 'static) -> impl Widget {
///     // Everything under the scope follows the signal.
///     ThemeScope::new(theme, content)
/// }
///
/// fn sidebar(content: impl Widget + 'static) -> impl Widget {
///     ThemeScope::fixed(DefaultTheme::dark(), content)
/// }
///
/// fn inspector(content: impl Widget + 'static) -> impl Widget {
///     // The theme the inspector is put under, with small controls.
///     ThemeScope::map(|theme| theme.with_size(ControlSize::Small), content)
/// }
/// ```
pub struct ThemeScope {
    scope: Provide,
}

impl ThemeScope {
    /// A scope whose theme follows `theme`, such as a `Signal<DefaultTheme>`.
    /// The widgets that read the theme are measured or painted again when
    /// it changes.
    pub fn new<O, W>(theme: O, child: W) -> Self
    where
        O: Observable<DefaultTheme> + 'static,
        W: Widget + 'static,
    {
        Self {
            scope: Provide::from_source(theme, child),
        }
    }

    /// A scope whose theme stays as it is.
    pub fn fixed<W>(theme: DefaultTheme, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            scope: Provide::new(theme, child),
        }
    }

    /// A scope whose theme is made from the theme above it: the theme of
    /// the nearest scope further up, or the theme the window provides, or
    /// the default theme where neither is there.
    ///
    /// The scope follows the theme above it. When that changes, the widgets
    /// under the scope that read the theme are measured or painted again,
    /// and they stay the widgets they were. `make` is called again then and
    /// not before, so its result should depend on the theme above alone.
    ///
    /// ```ignore
    /// use sui::prelude::*;
    ///
    /// // Small controls in whichever theme the toolbar is put under.
    /// fn toolbar(actions: impl Widget + 'static) -> impl Widget {
    ///     ThemeScope::map(|theme| theme.with_size(ControlSize::Small), actions)
    /// }
    /// ```
    pub fn map<W>(make: impl Fn(&DefaultTheme) -> DefaultTheme + 'static, child: W) -> Self
    where
        W: Widget + 'static,
    {
        Self {
            scope: Provide::map(
                move |above: Option<&DefaultTheme>| match above {
                    Some(theme) => make(theme),
                    None => make(&DefaultTheme::default()),
                },
                child,
            ),
        }
    }

    /// Provides `value` to the widgets under the scope as well, as
    /// [`Provide`] does.
    pub fn and<T>(mut self, value: T) -> Self
    where
        T: Clone + 'static,
    {
        self.scope = self.scope.and(value);
        self
    }
}

impl Widget for ThemeScope {
    fn supports_output_reuse(&self) -> bool {
        self.scope.supports_output_reuse()
    }

    fn provides(&self) -> Option<InheritedValues> {
        self.scope.provides()
    }

    fn measure_axis(&mut self, ctx: &mut MeasureCtx, constraints: Constraints, axis: Axis) -> f32 {
        self.scope.measure_axis(ctx, constraints, axis)
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.scope.measure(ctx, constraints)
    }

    fn measure_size(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.scope.measure_size(ctx, constraints)
    }

    fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
        self.scope.first_baseline(ctx, size)
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        self.scope.arrange(ctx, bounds);
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.scope.paint(ctx);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.scope.semantics(ctx);
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.scope.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.scope.visit_children_mut(visitor);
    }
}

/// Reads the theme a widget inherits, from any of its contexts.
pub trait ThemeContext {
    /// The theme of the nearest [`ThemeScope`], or the theme the window
    /// provides, or the default theme where neither is there.
    ///
    /// Read in measure, arrange, paint or semantics, the theme is followed:
    /// the widget is measured, arranged or painted again when it changes.
    /// An event handler gets the theme as it is.
    fn theme(&self) -> DefaultTheme {
        self.inherited_theme().unwrap_or_default()
    }

    /// The theme of the nearest [`ThemeScope`], or the theme the window
    /// provides, read as [`theme`](Self::theme) reads it. `None` where
    /// neither is there.
    fn inherited_theme(&self) -> Option<DefaultTheme>;

    /// Share the theme between widgets following the same scope.
    fn shared_theme(&self) -> Option<Rc<DefaultTheme>> {
        self.inherited_theme().map(Rc::new)
    }
}

macro_rules! impl_theme_context {
    ($($ctx:ty),* $(,)?) => {
        $(
            impl ThemeContext for $ctx {
                fn inherited_theme(&self) -> Option<DefaultTheme> {
                    self.inherited::<DefaultTheme>()
                }

                fn shared_theme(&self) -> Option<Rc<DefaultTheme>> {
                    self.inherited_shared::<DefaultTheme>()
                }
            }
        )*
    };
}

impl_theme_context!(MeasureCtx, ArrangeCtx, PaintCtx, SemanticsCtx, EventCtx);

/// Where a widget takes its theme from: the theme or the reader set on it,
/// or else the theme it inherits from a [`ThemeScope`] or its window.
///
/// The stock widgets keep one each, and a custom widget that offers `theme`
/// and `theme_when` setters of its own does the same. The widget calls
/// [`follow`](Self::follow) with its context first thing in measure and in
/// paint, and [`get`](Self::get) wherever it needs the theme. A widget with
/// no such setters reads [`ThemeContext::theme`] instead.
///
/// ```ignore
/// use sui::prelude::*;
///
/// pub struct Gauge {
///     theme: WidgetTheme,
///     value: f32,
/// }
///
/// impl Gauge {
///     /// Draws the gauge in `theme`, in place of the theme it inherits.
///     pub fn theme(mut self, theme: DefaultTheme) -> Self {
///         self.theme.set(theme);
///         self
///     }
/// }
///
/// impl Widget for Gauge {
///     fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
///         self.theme.follow(ctx);
///         let height = self.theme.get().metrics.min_height;
///         constraints.clamp(Size::new(120.0, height))
///     }
///
///     fn paint(&self, ctx: &mut PaintCtx) {
///         self.theme.follow(ctx);
///         let palette = self.theme.get().palette;
///         ctx.fill_bounds(palette.control);
///         // ...
///     }
/// }
/// ```
#[derive(Clone)]
pub struct WidgetTheme {
    source: ThemeSource,
}

#[derive(Clone)]
enum ThemeSource {
    /// The theme the widget inherited when it last followed its context.
    Inherited(RefCell<Option<Rc<DefaultTheme>>>),
    Fixed(Rc<DefaultTheme>),
    Reader(Rc<dyn Fn() -> DefaultTheme>),
}

impl std::fmt::Debug for WidgetTheme {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.source {
            ThemeSource::Inherited(_) => "WidgetTheme::Inherited",
            ThemeSource::Fixed(_) => "WidgetTheme::Fixed",
            ThemeSource::Reader(_) => "WidgetTheme::Reader",
        })
    }
}

impl Default for WidgetTheme {
    /// The theme the widget inherits, and the default theme where it
    /// inherits none.
    fn default() -> Self {
        Self {
            source: ThemeSource::Inherited(RefCell::new(None)),
        }
    }
}

impl WidgetTheme {
    /// Sets the widget's own theme, as its `theme` setter does. It wins
    /// over the theme the widget inherits.
    pub fn set(&mut self, theme: DefaultTheme) {
        self.source = ThemeSource::Fixed(Rc::new(theme));
    }

    /// Reads the widget's own theme from `reader` each time it is needed,
    /// as its `theme_when` setter does.
    pub fn set_reader(&mut self, reader: impl Fn() -> DefaultTheme + 'static) {
        self.source = ThemeSource::Reader(Rc::new(reader));
    }

    /// Whether a reader supplies the theme. What such a widget paints can
    /// change with nothing telling the runtime, so its output is not reused.
    pub fn has_reader(&self) -> bool {
        matches!(self.source, ThemeSource::Reader(_))
    }

    /// Whether this widget currently uses the shared, immutable default.
    pub(crate) fn uses_default(&self) -> bool {
        matches!(&self.source, ThemeSource::Inherited(theme) if theme.borrow().is_none())
    }

    /// Takes the theme `ctx` inherits, where the widget has none of its
    /// own. Read through a measure, arrange, paint or semantics context,
    /// the theme is followed: that pass runs again when the theme changes.
    pub fn follow(&self, ctx: &impl ThemeContext) {
        if let ThemeSource::Inherited(inherited) = &self.source {
            let theme = ctx.shared_theme();
            *inherited.borrow_mut() = theme;
        }
    }

    /// Reads from the widget's theme where it is kept: the theme
    /// [`Self::get`] returns, without the copy. A theme is some nine
    /// kilobytes, so a widget that needs one of its values for every row it
    /// lays out reads the value this way.
    pub(crate) fn with<R>(&self, read: impl FnOnce(&DefaultTheme) -> R) -> R {
        match &self.source {
            ThemeSource::Inherited(inherited) => match inherited.borrow().as_deref() {
                Some(theme) => read(theme),
                None => read(DefaultTheme::default_ref()),
            },
            ThemeSource::Fixed(theme) => read(theme),
            ThemeSource::Reader(reader) => read(&reader()),
        }
    }

    /// The widget's theme: its own, or the one it inherited when it last
    /// followed a context, or the default theme.
    pub fn get(&self) -> DefaultTheme {
        match &self.source {
            ThemeSource::Inherited(inherited) => {
                inherited.borrow().as_deref().copied().unwrap_or_default()
            }
            ThemeSource::Fixed(theme) => **theme,
            ThemeSource::Reader(reader) => reader(),
        }
    }
}

/// A value set on a widget in one of the ways its setters offer: as it is
/// (`color`), read each time it is needed (`color_when`), or made from the
/// widget's theme (`color_with_theme`).
pub(crate) enum ThemedValue<T> {
    Fixed(T),
    Reader(Box<dyn Fn() -> T>),
    WithTheme(Box<dyn Fn(&DefaultTheme) -> T>),
}

impl<T: Clone> ThemedValue<T> {
    pub(crate) fn reader(reader: impl Fn() -> T + 'static) -> Self {
        Self::Reader(Box::new(reader))
    }

    pub(crate) fn with_theme(make: impl Fn(&DefaultTheme) -> T + 'static) -> Self {
        Self::WithTheme(Box::new(make))
    }

    /// Whether a reader supplies the value. What such a widget paints can
    /// change with nothing telling the runtime, so its output is not reused.
    pub(crate) fn is_reader(&self) -> bool {
        matches!(self, Self::Reader(_))
    }

    /// Whether the value is made from the widget's theme. A widget with
    /// such a value follows the theme wherever it needs the value.
    pub(crate) fn uses_theme(&self) -> bool {
        matches!(self, Self::WithTheme(_))
    }

    /// The value as it is now, made from `theme` where the theme makes it.
    pub(crate) fn get(&self, theme: &WidgetTheme) -> T {
        match self {
            Self::Fixed(value) => value.clone(),
            Self::Reader(reader) => reader(),
            Self::WithTheme(make) => theme.with(make),
        }
    }
}

/// A stock widget that a widget which builds it can hand its theme on to.
pub(crate) trait Themed: Sized {
    fn with_theme(self, theme: DefaultTheme) -> Self;

    fn with_theme_reader(self, reader: Rc<dyn Fn() -> DefaultTheme>) -> Self;

    /// Takes its theme from where `parent`, the widget that builds it, takes
    /// its own: the theme or the reader set on the parent, or else the theme
    /// the widget inherits itself, which is the one the parent inherits.
    fn theme_from(self, parent: &WidgetTheme) -> Self {
        match &parent.source {
            ThemeSource::Inherited(_) => self,
            ThemeSource::Fixed(theme) => self.with_theme(**theme),
            ThemeSource::Reader(reader) => self.with_theme_reader(Rc::clone(reader)),
        }
    }
}

macro_rules! impl_themed {
    ($($widget:ty),* $(,)?) => {
        $(
            impl Themed for $widget {
                fn with_theme(self, theme: DefaultTheme) -> Self {
                    self.theme(theme)
                }

                fn with_theme_reader(self, reader: Rc<dyn Fn() -> DefaultTheme>) -> Self {
                    self.theme_when(move || reader())
                }
            }
        )*
    };
}

impl_themed!(
    crate::ActionCard,
    crate::BottomSheet,
    crate::Breadcrumb,
    crate::BrowserTabBar,
    crate::BrushPreview,
    crate::Button,
    crate::Canvas,
    crate::CanvasRuler,
    crate::Checkbox,
    crate::ColorPalette,
    crate::ColorPicker,
    crate::ColorSwatch,
    crate::CommandGroup,
    crate::CommandPalette,
    crate::ContextMenu,
    crate::CoverageDots,
    crate::DateTimeInput,
    crate::DetailRow,
    crate::Dialog,
    crate::DockPanel,
    crate::DockWorkspace,
    crate::DragDropHost,
    crate::EmptyState,
    crate::FieldGroup,
    crate::FloatingWorkspace,
    crate::FormRow,
    crate::FormSection,
    crate::FramedField,
    crate::Icon,
    crate::IconButton,
    crate::Image,
    crate::Label,
    crate::LayerList,
    crate::Link,
    crate::ListView,
    crate::Menu,
    crate::NotificationHost,
    crate::NumberInput,
    crate::PanelSection,
    crate::PasswordInput,
    crate::PixelCanvas,
    crate::PlacementBadge,
    crate::Popover,
    crate::PresetStrip,
    crate::ProgressBar,
    crate::PropertyRow,
    crate::RadioButton,
    crate::RadioGroup,
    crate::ReorderableList,
    crate::ResponsiveSidebar,
    crate::RichDocumentView,
    crate::ScrollBar,
    crate::ScrollView,
    crate::SectionLabel,
    crate::SegmentedControl,
    crate::Select,
    crate::Separator,
    crate::ShadowBox,
    crate::SideSheet,
    crate::SignalMeter,
    crate::SimpleColorPicker,
    crate::Slider,
    crate::Spinner,
    crate::SplitView,
    crate::StatusBadge,
    crate::StatusBar,
    crate::Surface,
    crate::Switch,
    crate::TabBar,
    crate::Table,
    crate::Tabs,
    crate::TextArea,
    crate::TextInput,
    crate::TextSurface,
    crate::ToolPalette,
    crate::Toolbar,
    crate::Tooltip,
    crate::TreeView,
    crate::VirtualScrollView,
    crate::VirtualTable,
);

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use sui_core::{Color, Event, WindowEvent, WindowId};
    use sui_layout::Alignment;
    use sui_reactive::Signal;
    use sui_runtime::{Application, Runtime, WindowBuilder};

    use super::*;
    use crate::{ControlSize, Flex, Stack};

    #[derive(Debug, Clone, PartialEq)]
    struct Density(f32);

    #[derive(Default)]
    struct Seen {
        measures: usize,
        backgrounds: Vec<Color>,
        densities: Vec<Option<Density>>,
    }

    /// Paints with the theme it inherits and notes what it saw.
    struct Swatch(Rc<RefCell<Seen>>);

    impl Swatch {
        fn new() -> (Self, Rc<RefCell<Seen>>) {
            let seen = Rc::new(RefCell::new(Seen::default()));
            (Self(Rc::clone(&seen)), seen)
        }
    }

    impl Widget for Swatch {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.0.borrow_mut().measures += 1;
            constraints.clamp(Size::new(40.0, 20.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            let theme = ctx.theme();
            let mut seen = self.0.borrow_mut();
            seen.backgrounds.push(theme.palette.surface);
            seen.densities.push(ctx.inherited::<Density>());
            ctx.fill_bounds(theme.palette.surface);
        }
    }

    fn open(builder: WindowBuilder) -> (Runtime, WindowId) {
        let mut runtime = Application::new().window(builder).build().unwrap();
        let window_id = runtime.window_ids()[0];
        runtime
            .handle_event(
                window_id,
                Event::Window(WindowEvent::Resized(Size::new(320.0, 180.0))),
            )
            .unwrap();
        runtime.render(window_id).unwrap();
        (runtime, window_id)
    }

    #[test]
    fn widget_takes_the_theme_of_the_nearest_scope() {
        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        assert_ne!(light.palette.surface, dark.palette.surface);

        // No scope and no window theme: the default theme.
        let (swatch, seen) = Swatch::new();
        let _ = open(WindowBuilder::new().root(swatch));
        assert_eq!(
            seen.borrow().backgrounds,
            [DefaultTheme::default().palette.surface]
        );

        // The window's theme reaches every widget in it.
        let (swatch, seen) = Swatch::new();
        let _ = open(WindowBuilder::new().provide(light).root(swatch));
        assert_eq!(seen.borrow().backgrounds, [light.palette.surface]);

        // A scope inside another gives its part of the tree its own theme.
        let (outer, outer_seen) = Swatch::new();
        let (inner, inner_seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new().root(ThemeScope::fixed(
                light,
                Stack::vertical()
                    .with_child(outer)
                    .with_child(ThemeScope::fixed(dark, inner)),
            )),
        );
        assert_eq!(outer_seen.borrow().backgrounds, [light.palette.surface]);
        assert_eq!(inner_seen.borrow().backgrounds, [dark.palette.surface]);
    }

    #[test]
    fn widgets_under_a_scope_follow_its_theme_as_it_changes() {
        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let theme = Signal::new(light);
        let (swatch, seen) = Swatch::new();
        let (mut runtime, window_id) =
            open(WindowBuilder::new().root(ThemeScope::new(theme.clone(), swatch)));
        assert_eq!(seen.borrow().backgrounds, [light.palette.surface]);

        theme.set(dark);
        runtime.render(window_id).unwrap();
        assert_eq!(
            seen.borrow().backgrounds,
            [light.palette.surface, dark.palette.surface]
        );
        // The swatch reads the theme when it paints, so it is painted again
        // and not measured again.
        assert_eq!(seen.borrow().measures, 1);
    }

    /// Reports the baseline it inherits as a [`Density`], and notes where
    /// it is arranged.
    struct Marker(Rc<Cell<Rect>>);

    impl Marker {
        fn new() -> (Self, Rc<Cell<Rect>>) {
            let rect = Rc::new(Cell::new(Rect::ZERO));
            (Self(Rc::clone(&rect)), rect)
        }
    }

    impl Widget for Marker {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(40.0, 20.0))
        }

        fn first_baseline(&self, ctx: &MeasureCtx, _size: Size) -> Option<f32> {
            ctx.inherited::<Density>().map(|density| density.0)
        }

        fn arrange(&mut self, _ctx: &mut ArrangeCtx, bounds: Rect) {
            self.0.set(bounds);
        }
    }

    #[test]
    fn widget_asked_for_its_baseline_reads_the_values_it_inherits() {
        // Each marker's baseline is the value provided to it alone, so a row
        // that lines them up has asked each one through its own scope.
        let (high, high_rect) = Marker::new();
        let (low, low_rect) = Marker::new();
        let _ = open(
            WindowBuilder::new().root(
                Flex::horizontal()
                    .align_items(Alignment::Baseline)
                    .with_child(Provide::new(Density(5.0), high))
                    .with_child(Provide::new(Density(15.0), low)),
            ),
        );
        assert_eq!(high_rect.get().y() - low_rect.get().y(), 10.0);
    }

    #[test]
    fn labels_links_and_buttons_take_the_theme_of_their_scope() {
        use crate::{
            Button, Label, Link, SemanticTone, theme_scope_testing::assert_follows_theme_scope,
        };

        assert_follows_theme_scope(|| Label::new("Several words of text"), Label::theme);
        assert_follows_theme_scope(|| Label::new("One line").single_line(true), Label::theme);
        assert_follows_theme_scope(
            || Link::new("Read the guide", "https://example.com/guide"),
            Link::theme,
        );
        assert_follows_theme_scope(|| Button::new("Save"), Button::theme);
        assert_follows_theme_scope(
            || Button::new("Delete").tone(SemanticTone::Danger),
            Button::theme,
        );
    }

    #[test]
    fn theme_set_on_a_widget_wins_over_the_scope_and_a_reader_over_both() {
        use crate::{Label, theme_scope_testing::other_theme};

        // What a label paints, by the color of its text.
        fn text_color(root: impl Widget + 'static) -> Color {
            let (mut runtime, window_id) = open(WindowBuilder::new().root(root));
            let output = runtime.render(window_id).unwrap();
            let registry = output.frame.text_layout_registry.as_ref();
            let mut color = None;
            output.frame.scene.visit_commands(&mut |command| {
                if let sui_scene::SceneCommand::DrawShapedText(text) = command
                    && let Some(layout) = text.resolve(registry)
                {
                    color = Some(text.color_override.unwrap_or(layout.style().color));
                }
            });
            color.expect("the label paints its text")
        }

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let other = other_theme();
        let body = |theme: DefaultTheme| theme.body_text_style().color;
        assert_ne!(body(light), body(dark));

        assert_eq!(
            text_color(Label::new("Text")),
            body(DefaultTheme::default())
        );
        assert_eq!(
            text_color(ThemeScope::fixed(dark, Label::new("Text"))),
            body(dark)
        );
        assert_eq!(
            text_color(ThemeScope::fixed(dark, Label::new("Text").theme(light))),
            body(light)
        );
        assert_eq!(
            text_color(ThemeScope::fixed(
                dark,
                Label::new("Text").theme(light).theme_when(move || other)
            )),
            body(other)
        );
    }

    #[test]
    fn widget_theme_reads_in_place_the_theme_it_returns() {
        /// A context under a scope that provides `0`, or under none.
        struct Inherits(Option<DefaultTheme>);

        impl ThemeContext for Inherits {
            fn inherited_theme(&self) -> Option<DefaultTheme> {
                self.0
            }
        }

        fn read_in_place(theme: &WidgetTheme) -> DefaultTheme {
            theme.with(|theme| *theme)
        }

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let other = crate::theme_scope_testing::other_theme();
        assert_ne!(light, dark);
        assert_ne!(dark, other);

        // The default theme, where the widget has no theme and inherits none.
        let mut theme = WidgetTheme::default();
        assert!(theme.uses_default());
        assert_eq!(read_in_place(&theme), DefaultTheme::default());
        assert_eq!(read_in_place(&theme), theme.get());

        // The theme it inherits, and the default again once it inherits none.
        theme.follow(&Inherits(Some(dark)));
        assert_eq!(read_in_place(&theme), dark);
        assert!(!theme.uses_default());
        let clone = theme.clone();
        theme.follow(&Inherits(None));
        assert!(theme.uses_default());
        assert_eq!(read_in_place(&theme), DefaultTheme::default());
        assert_eq!(clone.get(), dark);

        // Its own theme over the one it inherits, and a reader's over both.
        theme.follow(&Inherits(Some(dark)));
        theme.set(other);
        assert!(!theme.uses_default());
        assert_eq!(read_in_place(&theme), other);
        theme.set_reader(move || light);
        assert!(!theme.uses_default());
        assert_eq!(read_in_place(&theme), light);
        assert_eq!(read_in_place(&theme), theme.get());
    }

    #[test]
    fn provide_gives_values_of_an_application_s_own_types() {
        let (swatch, seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new().root(Provide::new(Density(0.8), swatch).and("a second value")),
        );
        assert_eq!(seen.borrow().densities, [Some(Density(0.8))]);

        // A theme scope can carry other values along.
        let (swatch, seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new()
                .root(ThemeScope::fixed(DefaultTheme::dark(), swatch).and(Density(1.2))),
        );
        assert_eq!(seen.borrow().densities, [Some(Density(1.2))]);
        assert_eq!(
            seen.borrow().backgrounds,
            [DefaultTheme::dark().palette.surface]
        );
    }

    /// The style and the color of the first text `root` paints.
    fn painted_text_style(root: impl Widget + 'static) -> sui_text::TextStyle {
        painted_text_style_in(WindowBuilder::new().root(root))
    }

    /// The style and the color of the first text `window` paints.
    fn painted_text_style_in(window: WindowBuilder) -> sui_text::TextStyle {
        let (mut runtime, window_id) = open(window);
        let output = runtime.render(window_id).unwrap();
        let registry = output.frame.text_layout_registry.as_ref();
        let mut style = None;
        output.frame.scene.visit_commands(&mut |command| {
            if style.is_none()
                && let sui_scene::SceneCommand::DrawShapedText(text) = command
                && let Some(layout) = text.resolve(registry)
            {
                let mut painted = layout.style().clone();
                if let Some(color) = text.color_override {
                    painted.color = color;
                }
                style = Some(painted);
            }
        });
        style.expect("the widget paints text")
    }

    /// The solid colors `root` fills with, in the order it paints them.
    fn painted_fills(root: impl Widget + 'static) -> Vec<Color> {
        let (mut runtime, window_id) = open(WindowBuilder::new().root(root));
        let output = runtime.render(window_id).unwrap();
        let mut fills = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let sui_scene::SceneCommand::FillRect {
                brush: sui_scene::Brush::Solid(color),
                ..
            }
            | sui_scene::SceneCommand::FillPath {
                brush: sui_scene::Brush::Solid(color),
                ..
            } = command
            {
                fills.push(*color);
            }
        });
        fills
    }

    /// Every command `root` paints.
    fn painted_commands(root: impl Widget + 'static) -> Vec<String> {
        let (mut runtime, window_id) = open(WindowBuilder::new().root(root));
        let output = runtime.render(window_id).unwrap();
        let mut commands = Vec::new();
        output
            .frame
            .scene
            .visit_commands(&mut |command| commands.push(format!("{command:?}")));
        commands
    }

    fn block() -> crate::SizedBox {
        crate::SizedBox::new().size(Size::new(40.0, 20.0))
    }

    #[test]
    fn styles_fills_and_colors_made_from_the_theme_follow_the_scope() {
        use crate::{
            Background, Icon, IconGlyph, Image, Label,
            theme_scope_testing::assert_follows_theme_scope,
        };

        assert_follows_theme_scope(
            || {
                Label::new("Several words of text")
                    .text_style_with_theme(|theme| theme.mono_text_style(theme.palette.text_muted))
            },
            Label::theme,
        );
        assert_follows_theme_scope(
            || {
                Label::new("One line")
                    .single_line(true)
                    .text_style_with_theme(DefaultTheme::button_text_style)
            },
            Label::theme,
        );
        assert_follows_theme_scope(
            || Label::new("Muted").color_with_theme(|theme| theme.palette.text_muted),
            Label::theme,
        );
        assert_follows_theme_scope(
            || {
                Label::new("")
                    .text_with_theme(|theme| format!("Rows are {} high", theme.metrics.min_height))
            },
            Label::theme,
        );
        assert_follows_theme_scope(
            || Icon::new(IconGlyph::Search).color_with_theme(|theme| theme.palette.text_muted),
            Icon::theme,
        );
        assert_follows_theme_scope(
            || Background::from_theme(|theme| theme.palette.surface, block()),
            Background::theme,
        );
        assert_follows_theme_scope(
            || {
                Background::new(Color::TRANSPARENT, block())
                    .brush_with_theme(|theme| theme.palette.control)
            },
            Background::theme,
        );
        assert_follows_theme_scope(
            || {
                Image::new(sui_core::ImageHandle::new(1))
                    .size(Size::new(40.0, 20.0))
                    .show_border(false)
                    .background_with_theme(|theme| theme.palette.control)
            },
            Image::theme,
        );
    }

    #[test]
    fn value_made_from_the_theme_is_made_from_the_theme_the_widget_resolves() {
        use crate::{Background, Icon, IconGlyph, Image, Label, theme_scope_testing::other_theme};

        let default = DefaultTheme::default();
        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let other = other_theme();
        assert_ne!(light.palette.text_muted, dark.palette.text_muted);
        assert_ne!(default.palette.surface, dark.palette.surface);

        // A label's color: no theme anywhere, the window's, the scope's, the
        // label's own, and its own reader, each winning over the one before.
        let muted = || Label::new("Text").color_with_theme(|theme| theme.palette.text_muted);
        assert_eq!(
            painted_text_style(muted()).color,
            default.palette.text_muted
        );
        assert_eq!(
            painted_text_style_in(WindowBuilder::new().provide(light).root(muted())).color,
            light.palette.text_muted
        );
        assert_eq!(
            painted_text_style_in(
                WindowBuilder::new()
                    .provide(light)
                    .root(ThemeScope::fixed(dark, muted()))
            )
            .color,
            dark.palette.text_muted
        );
        assert_eq!(
            painted_text_style(ThemeScope::fixed(dark, muted().theme(light))).color,
            light.palette.text_muted
        );
        assert_eq!(
            painted_text_style(ThemeScope::fixed(
                dark,
                muted().theme(light).theme_when(move || other)
            ))
            .color,
            other.palette.text_muted
        );

        // A label's whole style, with what is set on the label over it.
        let style = painted_text_style(ThemeScope::fixed(
            other,
            Label::new("Text")
                .text_style_with_theme(|theme| theme.mono_text_style(theme.palette.text_muted))
                .font_size(31.0),
        ));
        let expected = other.mono_text_style(other.palette.text_muted);
        assert_eq!(style.font_families, expected.font_families);
        assert_eq!(style.color, other.palette.text_muted);
        assert_eq!(style.font_size, 31.0);

        // A label's text, which is also its name for assistive technology.
        let height = |theme: DefaultTheme| format!("{}", theme.metrics.min_height);
        assert_ne!(height(other), height(default));
        let theme = Signal::new(default);
        let (mut runtime, window_id) = open(WindowBuilder::new().root(ThemeScope::new(
            theme.clone(),
            Label::new("").text_with_theme(|theme| format!("{}", theme.metrics.min_height)),
        )));
        let output = runtime.render(window_id).unwrap();
        assert_eq!(
            output.semantics[0].name.as_deref(),
            Some(height(default).as_str())
        );
        theme.set(other);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(
            output.semantics[0].name.as_deref(),
            Some(height(other).as_str())
        );

        // An icon's color is the color of what it draws.
        let icon = Icon::new(IconGlyph::Search).color_with_theme(|theme| theme.palette.text_muted);
        assert_eq!(
            painted_commands(ThemeScope::fixed(dark, icon)),
            painted_commands(ThemeScope::fixed(
                dark,
                Icon::new(IconGlyph::Search).color(dark.palette.text_muted)
            )),
        );
        assert_ne!(
            painted_commands(Icon::new(IconGlyph::Search).color(dark.palette.text_muted)),
            painted_commands(Icon::new(IconGlyph::Search).color(default.palette.text_muted)),
        );

        // A background's fill and an image's.
        assert_eq!(
            painted_fills(ThemeScope::fixed(
                dark,
                Background::from_theme(|theme| theme.palette.surface, block())
            )),
            [dark.palette.surface]
        );
        assert_eq!(
            painted_fills(ThemeScope::fixed(
                dark,
                Background::from_theme(|theme| theme.palette.surface, block()).theme(light)
            )),
            [light.palette.surface]
        );
        assert_eq!(
            painted_fills(ThemeScope::fixed(
                dark,
                Image::new(sui_core::ImageHandle::new(1))
                    .size(Size::new(40.0, 20.0))
                    .show_border(false)
                    .corner_radius(0.0)
                    .background_with_theme(|theme| theme.palette.control)
            ))
            .first(),
            Some(&dark.palette.control)
        );
    }

    #[test]
    fn value_set_last_on_a_widget_wins() {
        use crate::{Background, Label};

        let dark = DefaultTheme::dark();
        let red = Color::rgba(1.0, 0.0, 0.0, 1.0);
        let muted = |theme: &DefaultTheme| theme.palette.text_muted;
        let color = |label: Label| painted_text_style(ThemeScope::fixed(dark, label)).color;

        assert_eq!(
            color(Label::new("Text").color(red).color_with_theme(muted)),
            dark.palette.text_muted
        );
        assert_eq!(
            color(
                Label::new("Text")
                    .color_when(move || red)
                    .color_with_theme(muted)
            ),
            dark.palette.text_muted
        );
        assert_eq!(
            color(Label::new("Text").color_with_theme(muted).color(red)),
            red
        );
        assert_eq!(
            color(
                Label::new("Text")
                    .color_with_theme(muted)
                    .color_when(move || red)
            ),
            red
        );

        let fixed = DefaultTheme::light().mono_text_style(red);
        let themed = |theme: &DefaultTheme| theme.text_style(theme.palette.text_muted);
        let read = fixed.clone();
        assert_eq!(
            color(
                Label::new("Text")
                    .text_style(fixed.clone())
                    .text_style_when(move || read.clone())
                    .text_style_with_theme(themed)
            ),
            dark.palette.text_muted
        );
        assert_eq!(
            color(
                Label::new("Text")
                    .text_style_with_theme(themed)
                    .text_style(fixed)
            ),
            red
        );

        let label = Label::new("Fixed").text_with_theme(|_| "From the theme".to_string());
        assert_eq!(painted_text_style(label).color, {
            DefaultTheme::default().body_text_style().color
        });
        let mut label = Label::new("Fixed").text_with_theme(|_| "From the theme".to_string());
        label.set_text("Set later");
        let (mut runtime, window_id) = open(WindowBuilder::new().root(label));
        let output = runtime.render(window_id).unwrap();
        assert_eq!(output.semantics[0].name.as_deref(), Some("Set later"));
        let label = Label::new("Fixed")
            .text_when(|| "Read".to_string())
            .text_with_theme(|_| "From the theme".to_string());
        let (mut runtime, window_id) = open(WindowBuilder::new().root(label));
        let output = runtime.render(window_id).unwrap();
        assert_eq!(output.semantics[0].name.as_deref(), Some("From the theme"));

        assert_eq!(
            painted_fills(ThemeScope::fixed(
                dark,
                Background::from_theme(|theme| theme.palette.surface, block())
                    .brush_when(move || red)
            )),
            [red]
        );
        assert_eq!(
            painted_fills(ThemeScope::fixed(
                dark,
                Background::new(red, block())
                    .brush_when(move || red)
                    .brush_with_theme(|theme| theme.palette.surface)
            )),
            [dark.palette.surface]
        );
    }

    #[test]
    fn value_made_from_the_theme_is_made_again_only_when_the_theme_changes() {
        use crate::{Background, Label};

        // Counts the calls of the closures that make a label's style and a
        // background's fill, next to a swatch that follows a value of its
        // own. The runtime paints a window whole when half its widgets
        // change, so the window holds enough widgets for one to be a few.
        let window = |theme: &Signal<DefaultTheme>, density: &Signal<Density>| {
            let styles = Rc::new(Cell::new(0_usize));
            let fills = Rc::new(Cell::new(0_usize));
            let (swatch, seen) = Swatch::new();
            let style_calls = Rc::clone(&styles);
            let fill_calls = Rc::clone(&fills);
            let mut stack = Stack::vertical()
                .with_child(Background::from_theme(
                    move |theme| {
                        fill_calls.set(fill_calls.get() + 1);
                        theme.palette.surface
                    },
                    Label::new("Caption").text_style_with_theme(move |theme| {
                        style_calls.set(style_calls.get() + 1);
                        theme.text_style(theme.palette.text_muted)
                    }),
                ))
                .with_child(Provide::from_source(density.clone(), swatch));
            for _ in 0..16 {
                stack = stack.with_child(block());
            }
            let (runtime, window_id) =
                open(WindowBuilder::new().root(ThemeScope::new(theme.clone(), stack)));
            (runtime, window_id, styles, fills, seen)
        };

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let theme = Signal::new(light);
        let density = Signal::new(Density(1.0));
        let (mut runtime, window_id, styles, fills, seen) = window(&theme, &density);
        assert!(styles.get() > 0);
        assert_eq!(fills.get(), 1);
        assert_eq!(seen.borrow().densities.len(), 1);

        // Another widget paints again: the label and the background keep
        // what they painted, and neither closure is called.
        let (styles_before, fills_before) = (styles.get(), fills.get());
        density.set(Density(2.0));
        runtime.render(window_id).unwrap();
        assert_eq!(seen.borrow().densities.last(), Some(&Some(Density(2.0))));
        assert_eq!(styles.get(), styles_before);
        assert_eq!(fills.get(), fills_before);

        // The theme changes: both are made again from the new theme.
        theme.set(dark);
        let output = runtime.render(window_id).unwrap();
        assert!(styles.get() > styles_before);
        assert_eq!(fills.get(), fills_before + 1);
        let mut fills_painted = Vec::new();
        output.frame.scene.visit_commands(&mut |command| {
            if let sui_scene::SceneCommand::FillRect {
                brush: sui_scene::Brush::Solid(color),
                ..
            } = command
            {
                fills_painted.push(*color);
            }
        });
        assert!(fills_painted.contains(&dark.palette.surface));

        // A reader is read on every paint, so its widget keeps nothing.
        assert!(
            Label::new("Caption")
                .text_style_with_theme(DefaultTheme::body_text_style)
                .color_with_theme(|theme| theme.palette.text_muted)
                .text_with_theme(|_| String::new())
                .supports_output_reuse()
        );
        assert!(
            !Label::new("Caption")
                .text_style_when(move || light.body_text_style())
                .supports_output_reuse()
        );
        assert!(
            !Label::new("Caption")
                .text_style_with_theme(DefaultTheme::body_text_style)
                .theme_when(move || light)
                .supports_output_reuse()
        );
        assert!(
            Background::from_theme(|theme| theme.palette.surface, block()).supports_output_reuse()
        );
        assert!(
            !Background::from_theme(|theme| theme.palette.surface, block())
                .theme_when(move || light)
                .supports_output_reuse()
        );
        assert!(
            !Background::new(Color::TRANSPARENT, block())
                .brush_when(move || light.palette.surface)
                .supports_output_reuse()
        );
    }

    #[derive(Default)]
    struct ThemesRead {
        measures: usize,
        measured: Vec<DefaultTheme>,
        painted: Vec<DefaultTheme>,
    }

    /// Notes the theme it inherits: when it paints, when it is measured as
    /// well, or never.
    #[derive(Clone, Copy, PartialEq)]
    enum Reads {
        Nothing,
        InPaint,
        InMeasureAndPaint,
    }

    struct ThemeProbe {
        reads: Reads,
        read: Rc<RefCell<ThemesRead>>,
    }

    impl ThemeProbe {
        fn new(reads: Reads) -> (Self, Rc<RefCell<ThemesRead>>) {
            let read = Rc::new(RefCell::new(ThemesRead::default()));
            let probe = Self {
                reads,
                read: Rc::clone(&read),
            };
            (probe, read)
        }
    }

    impl Widget for ThemeProbe {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            let mut read = self.read.borrow_mut();
            read.measures += 1;
            if self.reads == Reads::InMeasureAndPaint {
                read.measured.push(ctx.theme());
            }
            constraints.clamp(Size::new(40.0, 20.0))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            if self.reads != Reads::Nothing {
                self.read.borrow_mut().painted.push(ctx.theme());
            }
            ctx.fill_bounds(Color::WHITE);
        }
    }

    fn small(theme: &DefaultTheme) -> DefaultTheme {
        theme.with_size(ControlSize::Small)
    }

    /// The theme with a surface no stock theme has.
    fn tinted(theme: &DefaultTheme) -> DefaultTheme {
        let mut theme = *theme;
        theme.palette.surface = Color::rgba(1.0, 0.0, 1.0, 1.0);
        theme
    }

    #[test]
    fn mapped_scope_makes_its_theme_from_the_theme_above_it() {
        let default = DefaultTheme::default();
        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        assert_ne!(small(&dark), dark);
        assert_ne!(small(&dark), small(&light));
        assert_ne!(tinted(&dark), dark);

        // No scope and no window theme above: the default theme.
        let (probe, read) = ThemeProbe::new(Reads::InPaint);
        let _ = open(WindowBuilder::new().root(ThemeScope::map(small, probe)));
        assert_eq!(read.borrow().painted, [small(&default)]);

        // The window's theme.
        let (probe, read) = ThemeProbe::new(Reads::InPaint);
        let _ = open(
            WindowBuilder::new()
                .provide(dark)
                .root(ThemeScope::map(small, probe)),
        );
        assert_eq!(read.borrow().painted, [small(&dark)]);

        // The nearest scope's, which hides the window's. A widget beside
        // the mapped scope keeps the theme above it, and a mapped scope
        // inside another is made from the theme that one makes.
        let (beside, beside_read) = ThemeProbe::new(Reads::InPaint);
        let (under, under_read) = ThemeProbe::new(Reads::InPaint);
        let (nested, nested_read) = ThemeProbe::new(Reads::InPaint);
        let _ = open(
            WindowBuilder::new().provide(light).root(ThemeScope::fixed(
                dark,
                Stack::vertical()
                    .with_child(beside)
                    .with_child(ThemeScope::map(
                        small,
                        Stack::vertical()
                            .with_child(under)
                            .with_child(ThemeScope::map(tinted, nested)),
                    )),
            )),
        );
        assert_eq!(beside_read.borrow().painted, [dark]);
        assert_eq!(under_read.borrow().painted, [small(&dark)]);
        assert_eq!(nested_read.borrow().painted, [tinted(&small(&dark))]);

        // A scope with a theme of its own under a mapped one hides it.
        let (probe, read) = ThemeProbe::new(Reads::InPaint);
        let _ = open(
            WindowBuilder::new().root(ThemeScope::map(tinted, ThemeScope::fixed(light, probe))),
        );
        assert_eq!(read.borrow().painted, [light]);

        // A mapped scope carries other values along, as the others do.
        let (swatch, seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new()
                .provide(dark)
                .root(ThemeScope::map(tinted, swatch).and(Density(1.2))),
        );
        assert_eq!(seen.borrow().densities, [Some(Density(1.2))]);
        assert_eq!(seen.borrow().backgrounds, [tinted(&dark).palette.surface]);
    }

    #[test]
    fn mapped_scope_follows_the_theme_above_it() {
        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let theme = Signal::new(light);
        let made = Rc::new(Cell::new(0_usize));
        let calls = Rc::clone(&made);
        let (beside, beside_read) = ThemeProbe::new(Reads::InPaint);
        let (painter, painter_read) = ThemeProbe::new(Reads::InPaint);
        let (measurer, measurer_read) = ThemeProbe::new(Reads::InMeasureAndPaint);
        let (bystander, bystander_read) = ThemeProbe::new(Reads::Nothing);
        let (mut runtime, window_id) = open(
            WindowBuilder::new().root(ThemeScope::new(
                theme.clone(),
                Stack::vertical()
                    .with_child(beside)
                    .with_child(ThemeScope::map(
                        move |theme| {
                            calls.set(calls.get() + 1);
                            small(theme)
                        },
                        Stack::vertical()
                            .with_child(painter)
                            .with_child(measurer)
                            .with_child(bystander),
                    )),
            )),
        );
        assert_eq!(painter_read.borrow().painted, [small(&light)]);
        assert_eq!(measurer_read.borrow().measured, [small(&light)]);
        // Three widgets read the theme the scope makes, which is made once.
        assert_eq!(made.get(), 1);

        theme.set(dark);
        assert!(runtime.needs_render(window_id).unwrap());
        runtime.render(window_id).unwrap();
        assert_eq!(beside_read.borrow().painted, [light, dark]);
        assert_eq!(made.get(), 2);
        // Read in paint: painted again from the new theme, not measured.
        assert_eq!(painter_read.borrow().painted, [small(&light), small(&dark)]);
        assert_eq!(painter_read.borrow().measures, 1);
        // Read in measure: measured again in the same frame.
        assert_eq!(
            measurer_read.borrow().measured,
            [small(&light), small(&dark)]
        );
        assert_eq!(measurer_read.borrow().painted.last(), Some(&small(&dark)));
        // Not read: left as it was measured.
        assert_eq!(bystander_read.borrow().measures, 1);
        assert!(!runtime.needs_render(window_id).unwrap());
    }

    #[test]
    fn stock_widgets_under_a_mapped_scope_take_the_theme_it_makes() {
        use crate::{
            Button, Checkbox, Label, TextInput,
            theme_scope_testing::{assert_paints_like, assert_paints_like_after},
        };

        // A theme set on a widget wins over the scope's, so the widget with
        // the made theme set on it shows what the scope should give it.
        fn check<W: Widget + 'static>(
            build: impl Fn() -> W,
            set_theme: impl Fn(W, DefaultTheme) -> W,
        ) {
            let light = DefaultTheme::light();
            let dark = DefaultTheme::dark();
            let expected = || {
                ThemeScope::fixed(
                    dark,
                    ThemeScope::map(tinted, set_theme(build(), small(&dark))),
                )
            };
            assert_paints_like(
                "under a mapped scope",
                ThemeScope::fixed(dark, ThemeScope::map(small, build())),
                expected(),
            );
            let theme = Signal::new(light);
            assert_paints_like_after(
                "after the theme above the mapped scope changed",
                ThemeScope::new(theme.clone(), ThemeScope::map(small, build())),
                || {
                    theme.set(dark);
                },
                expected(),
            );
        }

        check(|| Label::new("Several words of text"), Label::theme);
        check(|| Button::new("Save"), Button::theme);
        check(|| Checkbox::new("Remember me"), Checkbox::theme);
        check(|| TextInput::new("Name"), TextInput::theme);
    }

    #[test]
    fn theme_set_on_a_widget_wins_over_a_mapped_scope() {
        use crate::{Label, theme_scope_testing::other_theme};

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let other = other_theme();
        let body = |theme: DefaultTheme| theme.body_text_style().color;
        let to_dark = |_: &DefaultTheme| DefaultTheme::dark();
        assert_ne!(body(light), body(dark));
        let color = |label: Label| {
            painted_text_style(ThemeScope::fixed(light, ThemeScope::map(to_dark, label))).color
        };

        assert_eq!(color(Label::new("Text")), body(dark));
        assert_eq!(color(Label::new("Text").theme(light)), body(light));
        assert_eq!(
            color(Label::new("Text").theme(light).theme_when(move || other)),
            body(other)
        );
        // A value made from the theme is made from the theme the scope makes.
        assert_eq!(
            color(Label::new("Text").color_with_theme(|theme| theme.palette.text_muted)),
            dark.palette.text_muted
        );
    }

    #[test]
    fn mapped_scope_keeps_the_widgets_under_it_when_the_theme_above_changes() {
        use sui_core::{
            KeyState, KeyboardEvent, Point, PointerButton, PointerButtons, PointerEvent,
            PointerEventKind, SemanticsRole, SemanticsValue,
        };

        use crate::TextInput;

        fn field(output: &sui_runtime::RenderOutput) -> &sui_core::SemanticsNode {
            output
                .semantics
                .iter()
                .find(|node| node.role == SemanticsRole::TextInput)
                .expect("the field is shown")
        }

        /// The color the field paints `text` in.
        fn text_color(output: &sui_runtime::RenderOutput, text: &str) -> Color {
            let registry = output.frame.text_layout_registry.as_ref();
            let mut color = None;
            output.frame.scene.visit_commands(&mut |command| {
                if let sui_scene::SceneCommand::DrawShapedText(shaped) = command
                    && let Some(layout) = shaped.resolve(registry)
                    && layout.text() == text
                {
                    color = Some(shaped.color_override.unwrap_or(layout.style().color));
                }
            });
            color.expect("the field paints its text")
        }

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        let theme = Signal::new(light);
        let (mut runtime, window_id) = open(WindowBuilder::new().root(ThemeScope::new(
            theme.clone(),
            ThemeScope::map(small, TextInput::new("Name")),
        )));

        // Focus the field and type into it.
        let output = runtime.render(window_id).unwrap();
        let bounds = field(&output).bounds;
        let at = Point::new(
            bounds.x() + bounds.width() / 2.0,
            bounds.y() + bounds.height() / 2.0,
        );
        for (kind, pressed) in [
            (PointerEventKind::Down, true),
            (PointerEventKind::Up, false),
        ] {
            let mut pointer = PointerEvent::new(kind, at);
            pointer.pointer_id = 1;
            pointer.button = Some(PointerButton::Primary);
            pointer.buttons = if pressed {
                PointerButtons::new(1)
            } else {
                PointerButtons::NONE
            };
            runtime
                .handle_event(window_id, Event::Pointer(pointer))
                .unwrap();
        }
        for key in ["A", "d", "a"] {
            runtime
                .handle_event(
                    window_id,
                    Event::Keyboard(KeyboardEvent::new(key, KeyState::Pressed)),
                )
                .unwrap();
        }
        let output = runtime.render(window_id).unwrap();
        let typed = Some(SemanticsValue::Text("Ada".to_string()));
        let id = field(&output).id;
        assert_eq!(field(&output).value, typed);
        assert_eq!(runtime.focused_widget(window_id).unwrap(), Some(id));
        let color_in_light = text_color(&output, "Ada");

        // The theme above changes. The field is the widget it was, with its
        // text and the focus, and it paints in the theme made from the new one.
        theme.set(dark);
        let output = runtime.render(window_id).unwrap();
        assert_eq!(field(&output).id, id);
        assert_eq!(field(&output).value, typed);
        assert_eq!(runtime.focused_widget(window_id).unwrap(), Some(id));
        assert_ne!(text_color(&output, "Ada"), color_in_light);
        assert_eq!(field(&output).bounds.size, bounds.size);
    }

    #[test]
    fn provide_map_makes_a_value_from_the_one_above_it() {
        let halved = |above: Option<&Density>| Density(above.map_or(1.0, |above| above.0) * 0.5);

        // Nothing above: the function is given none.
        let (swatch, seen) = Swatch::new();
        let _ = open(WindowBuilder::new().root(Provide::map(halved, swatch)));
        assert_eq!(seen.borrow().densities, [Some(Density(0.5))]);

        // The window's value, and then the nearest one above.
        let (swatch, seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new()
                .provide(Density(3.0))
                .root(Provide::map(halved, swatch)),
        );
        assert_eq!(seen.borrow().densities, [Some(Density(1.5))]);
        let (swatch, seen) = Swatch::new();
        let _ = open(
            WindowBuilder::new()
                .provide(Density(3.0))
                .root(Provide::new(Density(2.0), Provide::map(halved, swatch))),
        );
        assert_eq!(seen.borrow().densities, [Some(Density(1.0))]);

        // It follows the value above it.
        let density = Signal::new(Density(2.0));
        let (swatch, seen) = Swatch::new();
        let (mut runtime, window_id) = open(WindowBuilder::new().root(Provide::from_source(
            density.clone(),
            Provide::map(halved, swatch),
        )));
        density.set(Density(4.0));
        runtime.render(window_id).unwrap();
        assert_eq!(
            seen.borrow().densities,
            [Some(Density(1.0)), Some(Density(2.0))]
        );
        assert_eq!(seen.borrow().measures, 1);
    }
}
