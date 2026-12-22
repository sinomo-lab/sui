//! The scrolling page: an intro, then one header per category followed by
//! that category's story blocks. Items keep fixed positions in the scroll
//! view so navigation can jump by index; filtering collapses items in place.
//! An item is built and measured when it first comes near the viewport, and
//! takes an estimated height until then.

use std::{cell::RefCell, rc::Rc};

use sui::prelude::*;
use sui::{Rect, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor};

use super::registry::{Category, Story, StoryCtx, stories, stories_in};
use super::specimen::{Caption, ColorDot, Section, Stage};
use super::{BookState, GALLERY_SCROLL_NAME};
use crate::app::DemoTextRole;
use crate::demo_support::{
    CenteredContentWidth, DemoTextColor, MaximumWidth, NamedSection, demo_label, demo_mono_label,
};

/// Widest the page content grows before centering in wide windows.
const PAGE_MAX_WIDTH: f32 = 1120.0;
const TEXT_MAX_WIDTH: f32 = 720.0;
const PAGE_PADDING: Insets = Insets {
    left: 32.0,
    top: 28.0,
    right: 32.0,
    bottom: 48.0,
};

/// One entry in the page's scroll view.
#[derive(Clone, Copy)]
pub(crate) enum PageItem {
    Intro,
    Category(Category),
    Story(&'static Story),
    NoResults,
}

impl PageItem {
    /// Whether the filter `query` leaves the item on the page.
    fn shown(self, query: &str) -> bool {
        match self {
            Self::Intro => true,
            Self::Category(category) => category_has_matches(category, query),
            Self::Story(story) => story.matches(query),
            Self::NoResults => matching_story_count(query) == 0,
        }
    }

    /// The space the item leaves below itself.
    const fn trailing_gap(self) -> f32 {
        match self {
            Self::Intro => 32.0,
            Self::Category(_) => 20.0,
            Self::Story(_) => 44.0,
            Self::NoResults => 0.0,
        }
    }

    /// The height the page takes for the item, trailing gap included, until
    /// the item has been measured. The story height is close to the mean
    /// over the book, which keeps the scroll bar near where measuring puts
    /// it.
    const fn estimated_height(self) -> f32 {
        match self {
            Self::Intro => 140.0,
            Self::Category(_) => 124.0,
            Self::Story(_) => 438.0,
            Self::NoResults => 56.0,
        }
    }

    fn build(self) -> WidgetPod {
        #[cfg(test)]
        BUILT_ITEMS.with(|built| built.set(built.get() + 1));
        match self {
            Self::Intro => WidgetPod::new(centered(intro())),
            Self::Category(category) => WidgetPod::new(centered(category_header(category))),
            Self::Story(story) => WidgetPod::new(centered(story_block(story))),
            Self::NoResults => WidgetPod::new(centered(no_results())),
        }
    }
}

/// Every page item in scroll order. Indices into this list are the scroll
/// view's item indices.
pub(crate) fn page_items() -> Vec<PageItem> {
    let mut items = vec![PageItem::Intro];
    for category in Category::ALL {
        items.push(PageItem::Category(category));
        items.extend(stories_in(category).map(PageItem::Story));
    }
    items.push(PageItem::NoResults);
    items
}

pub(crate) fn category_item_index(category: Category) -> usize {
    page_items()
        .iter()
        .position(|item| matches!(item, PageItem::Category(candidate) if *candidate == category))
        .expect("every category has a page item")
}

pub(crate) fn story_item_index(id: &str) -> Option<usize> {
    page_items()
        .iter()
        .position(|item| matches!(item, PageItem::Story(story) if story.id == id))
}

pub(crate) fn category_has_matches(category: Category, query: &str) -> bool {
    stories_in(category).any(|story| story.matches(query))
}

pub(crate) fn matching_story_count(query: &str) -> usize {
    stories()
        .iter()
        .filter(|story| story.matches(query))
        .count()
}

/// The page. Every item takes its theme from the book's scope. The scroll
/// view measures only the items near the viewport, and an item builds its
/// widgets when it is first measured, so opening the book costs the items on
/// screen and not all of them.
pub(crate) fn build_page(
    state: Rc<RefCell<BookState>>,
    scroll_state: ScrollState,
) -> VirtualScrollView {
    let items = page_items();
    // A story can contain hundreds of widgets. Keep one quarter of a
    // viewport on either side ready for the next scroll.
    let page = VirtualScrollView::new()
        .overscan_fraction(0.25)
        .name(GALLERY_SCROLL_NAME)
        .state(scroll_state)
        .padding(PAGE_PADDING)
        // Items own their trailing gaps so filtered items collapse completely.
        .gap(0.0)
        .estimated_item_heights({
            let state = Rc::clone(&state);
            let items = items.clone();
            move |index, measured| {
                let Some(item) = items.get(index).copied() else {
                    return 0.0;
                };
                if !item.shown(&state.borrow().query) {
                    return 0.0;
                }
                // An item measured while the filter hid it measured as
                // nothing, which says nothing of its height when shown.
                measured
                    .filter(|height| *height > 0.0)
                    .unwrap_or(item.estimated_height())
            }
        });
    items.into_iter().fold(page, |page, item| {
        let state = Rc::clone(&state);
        page.with_child(Filtered::new(
            move || item.shown(&state.borrow().query),
            item.trailing_gap(),
            Deferred::new(move || item.build()),
        ))
    })
}

fn centered<W>(child: W) -> CenteredContentWidth
where
    W: Widget + 'static,
{
    CenteredContentWidth::new(PAGE_MAX_WIDTH, child)
}

fn intro() -> impl Widget {
    let components = stories().len();
    let categories = Category::ALL.len();
    Stack::vertical()
        .gap(6.0)
        .alignment(Alignment::Start)
        .with_child(demo_label(
            "Widget Book",
            DemoTextRole::PageTitle,
            DemoTextColor::Text,
        ))
        .with_child(MaximumWidth::new(
            TEXT_MAX_WIDTH,
            demo_label(
                "Every SUI component and its variations on one page. Jump from the sidebar, filter by name, and switch themes to compare.",
                DemoTextRole::Body,
                DemoTextColor::Muted,
            ),
        ))
        .with_child(demo_label(
            format!("{components} components in {categories} categories"),
            DemoTextRole::Metadata,
            DemoTextColor::Muted,
        ))
}

fn no_results() -> impl Widget {
    Stack::vertical()
        .gap(6.0)
        .alignment(Alignment::Start)
        .with_child(demo_label(
            "No components match your filter",
            DemoTextRole::Emphasis,
            DemoTextColor::Text,
        ))
        .with_child(demo_label(
            "Try a component name like Button, or a concept like progress or color.",
            DemoTextRole::Supporting,
            DemoTextColor::Muted,
        ))
}

pub(crate) fn category_region_name(category: Category) -> String {
    format!("{} category", category.title())
}

fn category_header(category: Category) -> impl Widget {
    let count = stories_in(category).count();
    let count_label = if count == 1 {
        "1 component".to_string()
    } else {
        format!("{count} components")
    };
    NamedSection::new(
        category_region_name(category),
        Stack::vertical()
            .gap(8.0)
            .alignment(Alignment::Stretch)
            .with_child(
                Stack::horizontal()
                    .gap(10.0)
                    .alignment(Alignment::Center)
                    .with_child(ColorDot::new(10.0, move |theme| {
                        theme.decorative.get(category.hue()).solid
                    }))
                    .with_child(demo_label(
                        category.title(),
                        DemoTextRole::SectionTitle,
                        DemoTextColor::Text,
                    ))
                    .with_child(demo_label(
                        count_label,
                        DemoTextRole::Metadata,
                        DemoTextColor::Muted,
                    )),
            )
            .with_child(demo_label(
                category.summary(),
                DemoTextRole::Supporting,
                DemoTextColor::Muted,
            ))
            .with_child(Separator::horizontal()),
    )
}

/// A story's block, in the theme of the scope it is shown under.
pub(crate) fn story_block(story: &'static Story) -> impl Widget {
    let sections = (story.build)(&StoryCtx);
    NamedSection::new(
        story.region_name(),
        Stack::vertical()
            .gap(8.0)
            .alignment(Alignment::Stretch)
            .with_child(
                Flex::horizontal()
                    .align_content(FlexAlignContent::Start)
                    .gap(12.0)
                    .wrap(FlexWrap::Wrap)
                    .align_items(Alignment::Center)
                    .with_child(demo_label(
                        story.title,
                        DemoTextRole::Emphasis,
                        DemoTextColor::Text,
                    ))
                    .with_child(demo_mono_label(
                        story.api,
                        DemoTextRole::Metadata,
                        |theme| theme.palette.text_muted,
                    )),
            )
            .with_child(MaximumWidth::new(
                TEXT_MAX_WIDTH,
                demo_label(
                    story.summary,
                    DemoTextRole::Supporting,
                    DemoTextColor::Muted,
                ),
            ))
            .with_child(SizedBox::new().height(4.0))
            .with_child(Stage::new(section_stack(sections))),
    )
}

fn section_stack(sections: Vec<Section>) -> Stack {
    sections.into_iter().fold(
        Stack::vertical().gap(24.0).alignment(Alignment::Start),
        |stack, section| {
            let mut column = Stack::vertical().gap(12.0).alignment(Alignment::Start);
            if let Some(caption) = section.caption {
                let caption = match caption {
                    Caption::Text(text) => {
                        demo_label(text, DemoTextRole::CardTitle, DemoTextColor::Text)
                    }
                    Caption::FromTheme(text) => {
                        demo_label("", DemoTextRole::CardTitle, DemoTextColor::Text)
                            .text_with_theme(text)
                    }
                };
                column = column.with_child(caption);
            }
            stack.with_child(column.with_child(BoxedChild::new(section.content)))
        },
    )
}

/// Hosts a type-erased specimen without adding layout behavior.
struct BoxedChild {
    child: SingleChild,
}

impl BoxedChild {
    fn new(child: Box<dyn Widget>) -> Self {
        Self {
            child: SingleChild::from_pod(WidgetPod::new_boxed(child)),
        }
    }
}

impl Widget for BoxedChild {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.child.measure(ctx, constraints)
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

/// Builds its child the first time it is measured, so a page item costs
/// nothing until the page shows it.
pub(crate) struct Deferred {
    build: Option<Box<dyn FnOnce() -> WidgetPod>>,
    child: Option<SingleChild>,
}

impl Deferred {
    pub(crate) fn new<F>(build: F) -> Self
    where
        F: FnOnce() -> WidgetPod + 'static,
    {
        Self {
            build: Some(Box::new(build)),
            child: None,
        }
    }
}

impl Widget for Deferred {
    // It paints only the child it built, and building the child changes the
    // widget graph.
    fn supports_output_reuse(&self) -> bool {
        true
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        if let Some(build) = self.build.take() {
            self.child = Some(SingleChild::from_pod(build()));
        }
        self.child
            .as_mut()
            .map_or(constraints.min, |child| child.measure(ctx, constraints))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if let Some(child) = &mut self.child {
            child.arrange(ctx, bounds);
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if let Some(child) = &self.child {
            child.paint(ctx);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(child) = &self.child {
            child.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if let Some(child) = &self.child {
            child.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if let Some(child) = &mut self.child {
            child.visit_children_mut(visitor);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many page items this thread has built, for tests of what opening
    /// and scrolling the book build.
    pub(crate) static BUILT_ITEMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Collapses to zero height when its predicate fails and otherwise adds a
/// trailing gap, so hidden page items leave no space behind.
pub(crate) struct Filtered {
    visible: Box<dyn Fn() -> bool>,
    trailing_gap: f32,
    shown: bool,
    child: SingleChild,
}

impl Filtered {
    pub(crate) fn new<F, W>(visible: F, trailing_gap: f32, child: W) -> Self
    where
        F: Fn() -> bool + 'static,
        W: Widget + 'static,
    {
        Self {
            visible: Box::new(visible),
            trailing_gap,
            shown: true,
            child: SingleChild::new(child),
        }
    }
}

impl Widget for Filtered {
    // What it paints follows `shown`, which measure sets. The book asks
    // for the whole window to be measured and painted when a filter changes.
    fn supports_output_reuse(&self) -> bool {
        true
    }

    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.shown = (self.visible)();
        if !self.shown {
            let width = if constraints.max.width.is_finite() {
                constraints.max.width
            } else {
                constraints.min.width
            };
            return constraints.clamp(Size::new(width, 0.0));
        }
        let child = self.child.measure(ctx, constraints);
        constraints.clamp(Size::new(child.width, child.height + self.trailing_gap))
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, bounds: Rect) {
        if self.shown {
            let height = self
                .child
                .child()
                .measured_size()
                .height
                .min(bounds.height());
            self.child.arrange(
                ctx,
                Rect::new(bounds.x(), bounds.y(), bounds.width(), height),
            );
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        if self.shown {
            self.child.paint(ctx);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if self.shown {
            self.child.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        if self.shown {
            self.child.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        if self.shown {
            self.child.visit_children_mut(visitor);
        }
    }
}
