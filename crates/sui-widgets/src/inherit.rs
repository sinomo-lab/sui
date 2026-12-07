//! Widgets that provide values, a theme among them, to everything under them.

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
    fn theme(&self) -> DefaultTheme;
}

macro_rules! impl_theme_context {
    ($($ctx:ty),* $(,)?) => {
        $(
            impl ThemeContext for $ctx {
                fn theme(&self) -> DefaultTheme {
                    self.inherited::<DefaultTheme>().unwrap_or_default()
                }
            }
        )*
    };
}

impl_theme_context!(MeasureCtx, ArrangeCtx, PaintCtx, SemanticsCtx, EventCtx);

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
    use crate::{Flex, Stack};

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
}
