use std::{collections::HashSet, time::Instant};

use sui::{
    App, DefaultTheme, Event, Point, PointerButton, PointerButtons, PointerEvent, PointerEventKind,
    Rect, RenderOutput, Result, Runtime, SemanticsActionRequest, SemanticsNode, SemanticsRole,
    SemanticsValue, Signal, Size, SizedBox, ThemeScope, Vector, Window, WindowEvent, WindowId,
};
use sui_testing::prelude::*;

use super::page::{BUILT_ITEMS, Deferred, Filtered, PageItem, page_items, story_block};
use super::registry::{Category, StoryCtx, stories, story};
use super::shell::RAIL_SCROLL_NAME;
use super::{
    GALLERY_SCROLL_BAR_NAME, GALLERY_SCROLL_NAME, WIDGET_BOOK_NAV_NAME, WIDGET_BOOK_SEARCH_NAME,
    WIDGET_BOOK_THEME_SWITCH_NAME, WINDOW_TITLE, build_widget_book_application,
    build_widget_book_gallery, build_widget_book_gallery_with_theme, register_widget_book_images,
};
use crate::app::DemoTextRole;
use crate::test_support::*;

/// Themes every story must build and render in.
fn builtin_themes() -> [(&'static str, DefaultTheme); 5] {
    [
        ("light", DefaultTheme::sui()),
        ("dark", DefaultTheme::dark()),
        ("neutral", DefaultTheme::neutral()),
        ("neutral dark", DefaultTheme::neutral_dark()),
        ("void", DefaultTheme::high_contrast()),
    ]
}

fn open_book(size: Size) -> Result<TestApp> {
    let app = TestApp::new(|| build_widget_book_application().build())?;
    let window = app.main_window()?;
    window
        .root()
        .dispatch_event(Event::Window(WindowEvent::Resized(size)))?;
    window.run_until_idle()?;
    Ok(app)
}

fn node<'a>(
    nodes: &'a [SemanticsNode],
    role: SemanticsRole,
    name: &str,
) -> Option<&'a SemanticsNode> {
    nodes
        .iter()
        .find(|node| node.role == role && node.name.as_deref() == Some(name))
}

fn named<'a>(nodes: &'a [SemanticsNode], name: &str) -> Option<&'a SemanticsNode> {
    nodes.iter().find(|node| node.name.as_deref() == Some(name))
}

fn selected_rail_links(nodes: &[SemanticsNode]) -> Vec<String> {
    nodes
        .iter()
        .filter(|node| node.role == SemanticsRole::Link && node.state.selected)
        .filter_map(|node| node.name.clone())
        .collect()
}

fn gallery_bounds(nodes: &[SemanticsNode]) -> Rect {
    node(nodes, SemanticsRole::ScrollView, GALLERY_SCROLL_NAME)
        .expect("widget book gallery is present")
        .bounds
}

fn build_runtime<W>(size: Size, root: W) -> Result<(Runtime, WindowId)>
where
    W: sui::Widget + 'static,
{
    let runtime = App::new()
        .with_resources(|resources| {
            register_widget_book_images(resources);
            Ok(())
        })?
        .window(Window::new(WINDOW_TITLE).root(SizedBox::new().size(size).child(root)))
        .build()?;
    let window_id = runtime.window_ids()[0];
    Ok((runtime, window_id))
}

fn click(runtime: &mut Runtime, window_id: WindowId, point: Point) -> Result<()> {
    let mut down = PointerEvent::new(PointerEventKind::Down, point);
    down.button = Some(PointerButton::Primary);
    down.buttons = PointerButtons::new(1);
    runtime.handle_event(window_id, Event::Pointer(down))?;
    let mut up = PointerEvent::new(PointerEventKind::Up, point);
    up.button = Some(PointerButton::Primary);
    runtime.handle_event(window_id, Event::Pointer(up))
}

fn center(rect: Rect) -> Point {
    Point::new(
        rect.x() + rect.width() * 0.5,
        rect.y() + rect.height() * 0.5,
    )
}

fn theme_segment(output: &RenderOutput, label: &str) -> Rect {
    let switch = node(
        &output.semantics,
        SemanticsRole::RadioGroup,
        WIDGET_BOOK_THEME_SWITCH_NAME,
    )
    .expect("theme switch present")
    .bounds;
    output
        .semantics
        .iter()
        .find(|node| {
            node.role == SemanticsRole::RadioButton
                && node.name.as_deref() == Some(label)
                && node.bounds.intersection(switch).is_some()
        })
        .unwrap_or_else(|| panic!("theme segment {label} present"))
        .bounds
}

fn story_and_category_titles() -> Vec<&'static str> {
    page_items()
        .iter()
        .filter_map(|item| match item {
            PageItem::Category(category) => Some(category.title()),
            PageItem::Story(story) => Some(story.title),
            PageItem::Intro | PageItem::NoResults => None,
        })
        .collect()
}

#[test]
fn registry_groups_stories_by_category_in_page_order() {
    let mut seen_ids = HashSet::new();
    let mut seen_titles = HashSet::new();
    let mut last_category = 0;
    for story in stories() {
        assert!(seen_ids.insert(story.id), "duplicate story id {}", story.id);
        assert!(
            seen_titles.insert(story.title),
            "duplicate story title {}",
            story.title
        );
        assert!(
            story
                .id
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'),
            "story id {} should be kebab case",
            story.id
        );
        assert!(!story.summary.is_empty() && story.summary.ends_with('.'));
        let category = Category::ALL
            .iter()
            .position(|category| *category == story.category)
            .expect("story category is registered");
        assert!(
            category >= last_category,
            "{} breaks category order",
            story.title
        );
        last_category = category;
    }
    for category in Category::ALL {
        assert!(
            stories().iter().any(|story| story.category == category),
            "{} has no stories",
            category.title()
        );
    }
    assert_eq!(story("button").map(|story| story.title), Some("Button"));
}

#[test]
fn page_items_follow_the_registry() {
    let items = page_items();
    assert!(matches!(items.first(), Some(PageItem::Intro)));
    assert!(matches!(items.last(), Some(PageItem::NoResults)));
    let mut expected = Vec::new();
    for category in Category::ALL {
        expected.push(category.title());
        expected.extend(
            stories()
                .iter()
                .filter(|story| story.category == category)
                .map(|story| story.title),
        );
    }
    assert_eq!(story_and_category_titles(), expected);
}

#[test]
fn dock_workspace_story_adds_closes_and_restores_panels() -> Result<()> {
    let story = story("dock-workspace").expect("the dock workspace story is registered");
    let (mut runtime, window_id) = build_runtime(Size::new(1120.0, 1400.0), story_block(story))?;
    let press = |runtime: &mut Runtime, name: &str| -> Result<RenderOutput> {
        let output = runtime.render(window_id)?;
        let target = node(&output.semantics, SemanticsRole::Button, name)
            .unwrap_or_else(|| panic!("{name} is present"))
            .bounds;
        click(runtime, window_id, center(target))?;
        runtime.render(window_id)
    };
    let has_tab = |output: &RenderOutput, name: &str| {
        node(&output.semantics, SemanticsRole::Button, name).is_some()
    };

    let output = runtime.render(window_id)?;
    assert!(has_tab(&output, "Palette"), "the floating group is shown");
    assert!(has_tab(&output, "untitled-1") && !has_tab(&output, "untitled-2"));

    let output = press(&mut runtime, "New document")?;
    assert!(has_tab(&output, "untitled-2"));
    assert!(
        named(&output.semantics, "Built by the workspace's panel builder.").is_some(),
        "the added document shows the panel builder's content"
    );

    let output = press(&mut runtime, "Close untitled-2")?;
    assert!(!has_tab(&output, "untitled-2"));
    // A removed document's number is not reused.
    let output = press(&mut runtime, "New document")?;
    assert!(has_tab(&output, "untitled-3") && !has_tab(&output, "untitled-2"));

    let output = press(&mut runtime, "Close Console")?;
    assert!(!has_tab(&output, "Console"));
    let output = press(&mut runtime, "Show console")?;
    assert!(has_tab(&output, "Console"));
    Ok(())
}

/// Every story renders a block in the theme named `theme_name`. A test per
/// theme, so the themes render in parallel.
fn every_story_renders_in(theme_name: &str) -> Result<()> {
    let theme = builtin_themes()
        .into_iter()
        .find(|(name, _)| *name == theme_name)
        .map(|(_, theme)| theme)
        .expect("a built-in theme");
    for story in stories() {
        let sections = (story.build)(&StoryCtx);
        assert!(!sections.is_empty(), "{} has no specimens", story.title);
        let (mut runtime, window_id) = build_runtime(
            Size::new(1120.0, 1400.0),
            ThemeScope::fixed(theme, story_block(story)),
        )?;
        let output = runtime.render(window_id)?;
        let region = named(&output.semantics, &story.region_name())
            .unwrap_or_else(|| panic!("{} renders its block in {theme_name}", story.title));
        assert!(
            region.bounds.width() > 0.0 && region.bounds.height() > 80.0,
            "{} block is empty in {theme_name}: {:?}",
            story.title,
            region.bounds
        );
        // Stories show overlays in place. One in the window's overlay stack
        // would float over the page and stay behind when the page scrolls.
        let overlays = runtime.overlay_snapshot(window_id)?.overlays;
        assert!(
            overlays.is_empty(),
            "{} floats an overlay over the page in {theme_name}: {overlays:?}",
            story.title
        );
    }
    Ok(())
}

#[test]
fn every_story_renders_in_light() -> Result<()> {
    every_story_renders_in("light")
}

#[test]
fn every_story_renders_in_dark() -> Result<()> {
    every_story_renders_in("dark")
}

#[test]
fn every_story_renders_in_neutral() -> Result<()> {
    every_story_renders_in("neutral")
}

#[test]
fn every_story_renders_in_neutral_dark() -> Result<()> {
    every_story_renders_in("neutral dark")
}

#[test]
fn every_story_renders_in_void() -> Result<()> {
    every_story_renders_in("void")
}

#[test]
fn rail_lists_every_category_and_story_in_page_order() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 800.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    assert!(named(&output.semantics, WIDGET_BOOK_NAV_NAME).is_some());
    let expected = story_and_category_titles();
    let links: Vec<&str> = output
        .semantics
        .iter()
        .filter(|node| node.role == SemanticsRole::Link)
        .filter_map(|node| node.name.as_deref())
        .filter(|name| expected.contains(name))
        .collect();
    assert_eq!(links, expected);
    Ok(())
}

#[test]
fn rail_link_jumps_to_its_story_and_marks_it_current() -> Result<()> {
    let app = open_book(Size::new(1280.0, 900.0))?;
    let window = app.main_window()?;
    window
        .get_by_role(SemanticsRole::Link)
        .with_name("Switch")
        .click()?;
    window.run_until_idle()?;

    let nodes = window.snapshot()?.accessibility.nodes;
    let gallery = gallery_bounds(&nodes);
    let region = named(&nodes, "Switch story").expect("the switch story is laid out");
    assert!(
        region.bounds.y() >= gallery.y() - 1.0 && region.bounds.y() <= gallery.y() + 48.0,
        "the story should land at the top of the page: story={:?} gallery={gallery:?}",
        region.bounds
    );
    assert_eq!(selected_rail_links(&nodes), vec!["Switch".to_string()]);
    Ok(())
}

/// The stories between the page's position and a jump target have not been
/// shown, so their heights are estimates. The target still lands at the top.
#[cfg(feature = "artifacts")]
#[test]
fn rail_links_land_far_stories_at_the_top_over_stories_not_yet_measured() -> Result<()> {
    BUILT_ITEMS.with(|built| built.set(0));
    let app = open_book(Size::new(1280.0, 900.0))?;
    let window = app.main_window()?;
    let all = stories();
    // Down two thirds of the book, then back up over stories the first jump
    // skipped.
    for (jump, story) in [&all[all.len() * 2 / 3], &all[all.len() / 3]]
        .into_iter()
        .enumerate()
    {
        super::visual_artifacts::jump_to_story(&window, story)?;
        if jump == 0 {
            let built = BUILT_ITEMS.with(|built| built.get());
            assert!(
                built < page_items().len() / 3,
                "a jump builds the stories it shows, not the {built} it passes"
            );
        }
        let nodes = window.snapshot()?.accessibility.nodes;
        let gallery = gallery_bounds(&nodes);
        let region = named(&nodes, &story.region_name())
            .unwrap_or_else(|| panic!("{} is laid out", story.title));
        let page_top = gallery.y() + 28.0;
        assert!(
            (region.bounds.y() - page_top).abs() <= 1.0,
            "{} should land at the top of the page: story={:?} gallery={gallery:?}",
            story.title,
            region.bounds
        );
        assert_eq!(selected_rail_links(&nodes), vec![story.title.to_string()]);
    }

    // The page ends before the last story can reach the top. It is on
    // screen and stays the current entry all the same.
    let last = all.last().expect("the book has stories");
    super::visual_artifacts::jump_to_story(&window, last)?;
    let nodes = window.snapshot()?.accessibility.nodes;
    let region = named(&nodes, &last.region_name()).expect("the last story is laid out");
    assert!(
        region.bounds.intersection(gallery_bounds(&nodes)).is_some(),
        "the last story is on screen"
    );
    assert_eq!(selected_rail_links(&nodes), vec![last.title.to_string()]);
    Ok(())
}

/// The page reports a move it made in layout on the next animation frame. A
/// rail link clicked while such a report is still due lands the page on its
/// story, and the rail marks that story.
#[test]
fn rail_link_clicked_while_a_scroll_report_is_due_marks_its_story() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 900.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    let bar = node(
        &output.semantics,
        SemanticsRole::Slider,
        GALLERY_SCROLL_BAR_NAME,
    )
    .expect("the page shows its scroll bar")
    .bounds;

    // Drag the page's thumb a little. The page moves in layout and reports
    // the move on the next frame, which does not come yet.
    let start = Point::new(bar.x() + bar.width() * 0.5, bar.y() + 20.0);
    let end = Point::new(start.x, start.y + 120.0);
    let mut down = PointerEvent::new(PointerEventKind::Down, start);
    down.pointer_id = 41;
    down.button = Some(PointerButton::Primary);
    down.buttons = PointerButtons::new(1);
    runtime.handle_event(window_id, Event::Pointer(down))?;
    let mut moved = PointerEvent::new(PointerEventKind::Move, end);
    moved.pointer_id = 41;
    moved.buttons = PointerButtons::new(1);
    moved.delta = end - start;
    runtime.handle_event(window_id, Event::Pointer(moved))?;
    let mut up = PointerEvent::new(PointerEventKind::Up, end);
    up.pointer_id = 41;
    up.button = Some(PointerButton::Primary);
    runtime.handle_event(window_id, Event::Pointer(up))?;
    let output = runtime.render(window_id)?;
    assert!(
        runtime.has_pending_animation_frames(window_id)?,
        "the page has a scroll report due on the next frame"
    );

    // A story above where the drag took the page, with its link on screen.
    let story = &stories()[2];
    let link = node(&output.semantics, SemanticsRole::Link, story.title)
        .expect("the rail lists the story")
        .bounds;
    assert!(link.max_y() < 900.0, "the link is on screen: {link:?}");
    assert!(
        named(&output.semantics, &story.region_name()).is_none(),
        "the drag took the page away from the story"
    );
    click(&mut runtime, window_id, center(link))?;
    // Frames before the next render, as a browser delivers them.
    let mut time = 1.0;
    let mut output = runtime.render(window_id)?;
    for _ in 0..60 {
        time += 1.0 / 60.0;
        runtime.tick(time);
        let ready = runtime.drain_ready_events();
        let idle = ready.is_empty() && !runtime.needs_render(window_id)?;
        for (ready_window, event) in ready {
            runtime.handle_event(ready_window, event)?;
        }
        output = runtime.render(window_id)?;
        if idle {
            break;
        }
    }

    let region = named(&output.semantics, &story.region_name()).expect("the story is laid out");
    let gallery = gallery_bounds(&output.semantics);
    assert!(
        (region.bounds.y() - (gallery.y() + 28.0)).abs() <= 1.0,
        "the story lands at the top: story={:?} gallery={gallery:?}",
        region.bounds
    );
    assert_eq!(
        selected_rail_links(&output.semantics),
        vec![story.title.to_string()]
    );
    Ok(())
}

/// Runs ten frames, as a browser delivers them, and renders after each.
fn run_frames(runtime: &mut Runtime, window_id: WindowId, time: &mut f64) -> Result<RenderOutput> {
    let mut output = runtime.render(window_id)?;
    for _ in 0..10 {
        *time += 1.0 / 60.0;
        runtime.tick(*time);
        for (ready_window, event) in runtime.drain_ready_events() {
            runtime.handle_event(ready_window, event)?;
        }
        output = runtime.render(window_id)?;
    }
    Ok(output)
}

/// The rail title and block name of each category and story, in page order.
fn rail_items() -> Vec<(String, String)> {
    page_items()
        .into_iter()
        .filter_map(|item| match item {
            PageItem::Category(category) => Some((
                category.title().to_string(),
                super::page::category_region_name(category),
            )),
            PageItem::Story(story) => Some((story.title.to_string(), story.region_name())),
            PageItem::Intro | PageItem::NoResults => None,
        })
        .collect()
}

/// Where the rail looks on the page: 24 pixels below the top of its content.
fn scroll_spy_y(nodes: &[SemanticsNode]) -> f32 {
    gallery_bounds(nodes).y() + 28.0 + 24.0
}

/// The rail title of the last item whose block starts at or above the point
/// the rail follows. The space below a block belongs to its item.
fn item_under_scroll_spy(nodes: &[SemanticsNode]) -> Option<String> {
    let spy = scroll_spy_y(nodes);
    rail_items()
        .into_iter()
        .filter(|(_, region)| named(nodes, region).is_some_and(|node| node.bounds.y() <= spy))
        .map(|(title, _)| title)
        .next_back()
}

/// A rail jump takes its landing from the page, whose heights above the
/// story may be estimates. After every jump, from near and far, the next
/// scroll moves the current entry to the item the page then shows.
#[test]
fn after_every_rail_jump_the_next_scroll_moves_the_current_entry() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 900.0), build_widget_book_gallery())?;
    let mut time = 1.0;
    let mut output = run_frames(&mut runtime, window_id, &mut time)?;
    let all = stories();
    let mut checked = 0;
    // Every story once, in an order that jumps both ways and far.
    for step in 0..all.len() {
        let story = &all[(step * 23) % all.len()];
        let link = node(&output.semantics, SemanticsRole::Link, story.title)
            .expect("the rail lists every story")
            .id;
        runtime.handle_semantics_action(window_id, link, SemanticsActionRequest::Activate)?;
        output = run_frames(&mut runtime, window_id, &mut time)?;
        assert_eq!(
            selected_rail_links(&output.semantics),
            vec![story.title.to_string()],
            "a jump marks its story"
        );

        // Scroll until the item after the story reaches the top.
        assert!(
            named(&output.semantics, &story.region_name()).is_some(),
            "the story is laid out"
        );
        let items = rail_items();
        let at = items
            .iter()
            .position(|(title, _)| title == story.title)
            .expect("the story is a rail item");
        let Some(next) = items
            .get(at + 1)
            .and_then(|(_, next)| named(&output.semantics, next))
        else {
            continue;
        };
        let delta = next.bounds.y() - scroll_spy_y(&output.semantics) + 2.0;
        let mut scroll = PointerEvent::new(
            PointerEventKind::Scroll,
            center(gallery_bounds(&output.semantics)),
        );
        scroll.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(0.0, -delta)));
        runtime.handle_event(window_id, Event::Pointer(scroll))?;
        output = run_frames(&mut runtime, window_id, &mut time)?;
        let at_end = match node(
            &output.semantics,
            SemanticsRole::Slider,
            GALLERY_SCROLL_BAR_NAME,
        )
        .and_then(|bar| bar.value.clone())
        {
            Some(SemanticsValue::Range { value, max, .. }) => value >= max - 0.5,
            _ => false,
        };
        if at_end {
            // The next item cannot reach the top at the end of the page.
            continue;
        }
        let expected = item_under_scroll_spy(&output.semantics).expect("an item is at the top");
        assert_ne!(expected, story.title, "the scroll left {}", story.title);
        assert_eq!(
            selected_rail_links(&output.semantics),
            vec![expected],
            "the first scroll after the jump to {} moves the current entry",
            story.title
        );
        checked += 1;
    }
    // Only the stories at the end of the page, which cannot reach its top,
    // are left out.
    assert!(
        checked + 6 >= all.len(),
        "checked {checked} of {}",
        all.len()
    );
    Ok(())
}

#[test]
fn scrolling_keeps_the_hosted_button_aligned_with_the_zoomed_canvas() -> Result<()> {
    let (mut runtime, id) = build_runtime(Size::new(1600.0, 930.0), build_widget_book_gallery())?;
    let mut time = 1.0;
    let first = run_frames(&mut runtime, id, &mut time)?;
    let link =
        node(&first.semantics, SemanticsRole::Link, "Canvas and ruler").expect("canvas story link");
    runtime.handle_semantics_action(id, link.id, SemanticsActionRequest::Activate)?;
    let mut output = run_frames(&mut runtime, id, &mut time)?;
    let gallery = gallery_bounds(&output.semantics);
    // Scroll in the page margin so the canvas itself does not zoom.
    let position = Point::new(gallery.x() + 8.0, center(gallery).y);
    let mut last_y = named(&output.semantics, "Vector canvas")
        .expect("canvas")
        .bounds
        .y();
    for dy in [96.0, 96.0, -96.0, -96.0] {
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, position);
        wheel.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(0.0, dy)));
        runtime.handle_event(id, Event::Pointer(wheel))?;
        output = run_frames(&mut runtime, id, &mut time)?;
        let canvas = named(&output.semantics, "Vector canvas").expect("canvas");
        let button = named(&output.semantics, "Hosted widget").expect("canvas button");
        assert!((canvas.bounds.y() - last_y) * dy > 0.0);
        last_y = canvas.bounds.y();
        // The story centers (256, 146) at 0.9x and places the button at (100, 96).
        let origin = center(canvas.bounds) + Vector::new(-156.0 * 0.9, -50.0 * 0.9);
        assert!((button.bounds.x() - origin.x).abs() < 0.01);
        assert!((button.bounds.y() - origin.y).abs() < 0.01);
    }
    let button = named(&output.semantics, "Hosted widget").expect("canvas button");
    click(&mut runtime, id, center(button.bounds))?;
    let clicked = runtime.render(id)?;
    assert!(
        named(&clicked.semantics, "Hosted widget")
            .unwrap()
            .state
            .focused
    );
    Ok(())
}

#[test]
fn opening_the_book_builds_only_the_items_near_the_viewport() -> Result<()> {
    BUILT_ITEMS.with(|built| built.set(0));
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 900.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    assert!(named(&output.semantics, "Button story").is_some());
    let opened = BUILT_ITEMS.with(|built| built.get());
    assert!(
        (3..=8).contains(&opened),
        "opening builds the intro, a category and the first stories, not {opened} items"
    );

    // Scrolling through the page builds the rest as it reaches them.
    let position = center(gallery_bounds(&output.semantics));
    for _ in 0..80 {
        let mut scroll = PointerEvent::new(PointerEventKind::Scroll, position);
        scroll.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(0.0, -600.0)));
        runtime.handle_event(window_id, Event::Pointer(scroll))?;
        runtime.render(window_id)?;
    }
    // Every item but the one shown when the filter matches nothing.
    assert_eq!(
        BUILT_ITEMS.with(|built| built.get()),
        page_items().len() - 1
    );
    Ok(())
}

#[test]
fn scrolling_the_page_moves_the_current_rail_entry_and_keeps_it_visible() -> Result<()> {
    let app = open_book(Size::new(1280.0, 720.0))?;
    let window = app.main_window()?;
    let gallery = window
        .get_by_role(SemanticsRole::ScrollView)
        .with_name(GALLERY_SCROLL_NAME);
    assert!(selected_rail_links(&window.snapshot()?.accessibility.nodes).is_empty());

    for _ in 0..60 {
        gallery.scroll_pixels(Vector::new(0.0, -600.0))?;
    }
    window.run_until_idle()?;

    let nodes = window.snapshot()?.accessibility.nodes;
    let current = selected_rail_links(&nodes);
    assert_eq!(
        current.len(),
        1,
        "exactly one rail entry is current: {current:?}"
    );
    let current_story = stories()
        .iter()
        .find(|story| story.title == current[0])
        .expect("the current entry is a story near the end of the page");
    let region =
        named(&nodes, &current_story.region_name()).expect("the current story is laid out");
    let viewport = gallery_bounds(&nodes);
    assert!(
        region.bounds.intersection(viewport).is_some(),
        "the current story is on screen"
    );
    let link = node(&nodes, SemanticsRole::Link, &current[0]).expect("current rail link");
    let rail = node(&nodes, SemanticsRole::ScrollView, RAIL_SCROLL_NAME).expect("rail present");
    assert!(
        link.bounds.y() >= rail.bounds.y() && link.bounds.max_y() <= rail.bounds.max_y(),
        "the rail scrolls to keep the current entry visible: link={:?} rail={:?}",
        link.bounds,
        rail.bounds
    );
    Ok(())
}

#[test]
fn a_scroll_that_changes_the_current_entry_repaints_the_rail_alone() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 800.0), build_widget_book_gallery())?;
    let mut output = runtime.render(window_id)?;
    let bounds = gallery_bounds(&output.semantics);
    let rail = node(
        &output.semantics,
        SemanticsRole::ScrollView,
        RAIL_SCROLL_NAME,
    )
    .expect("rail present")
    .id;
    let first_link = |output: &RenderOutput| {
        output
            .semantics
            .iter()
            .find(|node| node.role == SemanticsRole::Link)
            .map(|link| link.bounds.y())
    };

    // Wheel down until the current entry changes while the rail stays put.
    let mut repainted = None;
    for _ in 0..40 {
        let mut wheel = PointerEvent::new(PointerEventKind::Scroll, center(bounds));
        wheel.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(0.0, -120.0)));
        runtime.handle_event(window_id, Event::Pointer(wheel))?;
        let before = (selected_rail_links(&output.semantics), first_link(&output));
        output = runtime.render(window_id)?;
        if selected_rail_links(&output.semantics) != before.0 && first_link(&output) == before.1 {
            repainted = Some(output.frame.layer_updates.clone());
            break;
        }
    }
    let layer_updates =
        repainted.expect("a scroll changed the current entry without moving the rail");
    // A repaint of the whole window updates no layer of its own.
    let updated = layer_updates
        .iter()
        .map(|update| update.owner)
        .collect::<Vec<_>>();
    assert!(
        updated.contains(&rail),
        "the rail's own layer is painted again: {updated:?}"
    );
    Ok(())
}

/// The page wraps each item it holds; what an item painted moves with it
/// while the page scrolls, through those wrappers.
#[test]
fn page_items_that_only_moved_keep_what_they_painted() -> Result<()> {
    struct Painted(std::rc::Rc<std::cell::Cell<usize>>);
    impl sui::Widget for Painted {
        fn supports_output_reuse(&self) -> bool {
            true
        }
        fn measure(&mut self, _: &mut sui::MeasureCtx, constraints: sui::Constraints) -> Size {
            constraints.clamp(Size::new(200.0, 15.0))
        }
        fn paint(&self, ctx: &mut sui::PaintCtx) {
            self.0.set(self.0.get() + 1);
            ctx.fill_bounds(sui::Color::BLACK);
        }
    }
    let paints = std::rc::Rc::new(std::cell::Cell::new(0));
    // An item holds more than one widget, as the book's items do.
    let page = (0..4).fold(
        sui::VirtualScrollView::new()
            .estimated_item_heights(|_, measured| measured.unwrap_or(30.0)),
        |page, _| {
            let paints = std::rc::Rc::clone(&paints);
            page.with_child(Filtered::new(
                || true,
                0.0,
                Deferred::new(move || {
                    sui::WidgetPod::new(
                        sui::Stack::vertical()
                            .with_child(Painted(std::rc::Rc::clone(&paints)))
                            .with_child(Painted(paints)),
                    )
                }),
            ))
        },
    );
    let (mut runtime, window_id) = build_runtime(Size::new(200.0, 80.0), page)?;
    runtime.render(window_id)?;
    let painted = paints.get();
    assert_eq!(painted, 8, "every item is near the viewport");

    let mut wheel = PointerEvent::new(PointerEventKind::Scroll, Point::new(20.0, 20.0));
    wheel.scroll_delta = Some(sui::ScrollDelta::Pixels(Vector::new(0.0, -4.0)));
    runtime.handle_event(window_id, Event::Pointer(wheel))?;
    runtime.render(window_id)?;
    assert_eq!(paints.get(), painted, "no item painted again");
    Ok(())
}

/// A frame of a scroll draws again much of what the frame before it drew:
/// what widgets painted and what the renderer built, moved to where it now
/// stands. However the page came to an offset, it must draw the same there.
#[test]
fn a_page_scrolled_in_steps_draws_what_one_scrolled_there_at_once_draws() -> Result<()> {
    let scrolled = |steps: &[f32]| -> Result<sui_testing::Screenshot> {
        let app = open_book(Size::new(1280.0, 720.0))?;
        let window = app.main_window()?;
        let gallery = window
            .get_by_role(SemanticsRole::ScrollView)
            .with_name(GALLERY_SCROLL_NAME);
        let mut screenshot = window.capture_screenshot()?;
        for step in steps {
            gallery.scroll_pixels(Vector::new(0.0, -*step))?;
            // Every step is drawn, so each frame has the one before to reuse.
            screenshot = window.capture_screenshot()?;
        }
        Ok(screenshot)
    };
    let differing = |expected: &sui_testing::Screenshot, actual: &sui_testing::Screenshot| {
        assert_eq!(
            (expected.width(), expected.height()),
            (actual.width(), actual.height())
        );
        expected
            .pixels()
            .iter()
            .zip(actual.pixels())
            .filter(|(expected, actual)| expected.abs_diff(**actual) > 1)
            .count()
    };

    let at_once = scrolled(&[1080.0])?;
    assert_ne!(differing(&scrolled(&[])?, &at_once), 0, "the page scrolled");
    let in_steps = scrolled(&[120.0; 9])?;
    assert_eq!(differing(&at_once, &in_steps), 0, "scrolled in wheel steps");
    let there_and_back = scrolled(&[240.0, 1800.0, -600.0, -360.0])?;
    assert_eq!(
        differing(&at_once, &there_and_back),
        0,
        "scrolled past and back"
    );
    Ok(())
}

#[test]
fn rail_follows_the_page_while_a_fling_coasts() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 800.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    let bounds = gallery_bounds(&output.semantics);
    let touch = |kind, position: Point, delta: Vector| {
        let mut pointer = PointerEvent::new(kind, position);
        pointer.pointer_id = 3;
        pointer.pointer_kind = sui::PointerKind::Touch;
        pointer.delta = delta;
        pointer.is_primary = true;
        if kind != PointerEventKind::Up {
            pointer.buttons = PointerButtons::new(1);
        }
        if kind != PointerEventKind::Move {
            pointer.button = Some(PointerButton::Primary);
        }
        Event::Pointer(pointer)
    };

    // A fast flick: six moves of 100 pixels a sixtieth of a second apart.
    let x = bounds.x() + 40.0;
    let mut y = bounds.max_y() - 20.0;
    let mut time = 1.0;
    runtime.tick(time);
    runtime.handle_event(
        window_id,
        touch(PointerEventKind::Down, Point::new(x, y), Vector::ZERO),
    )?;
    for _ in 0..6 {
        time += 1.0 / 60.0;
        y -= 100.0;
        runtime.tick(time);
        runtime.handle_event(
            window_id,
            touch(
                PointerEventKind::Move,
                Point::new(x, y),
                Vector::new(0.0, -100.0),
            ),
        )?;
    }
    runtime.handle_event(
        window_id,
        touch(PointerEventKind::Up, Point::new(x, y), Vector::ZERO),
    )?;
    let at_release = selected_rail_links(&runtime.render(window_id)?.semantics);

    // Only animation frames from here: no input passes through the page.
    let mut output = runtime.render(window_id)?;
    for _ in 0..600 {
        time += 1.0 / 120.0;
        runtime.tick(time);
        let ready = runtime.drain_ready_events();
        if ready.is_empty() {
            break;
        }
        for (ready_window, event) in ready {
            runtime.handle_event(ready_window, event)?;
        }
        output = runtime.render(window_id)?;
    }

    let current = selected_rail_links(&output.semantics);
    assert_eq!(current.len(), 1, "one rail entry is current: {current:?}");
    assert_ne!(
        current, at_release,
        "the fling carried the page to another story"
    );
    let region = stories()
        .iter()
        .find(|story| story.title == current[0])
        .and_then(|story| named(&output.semantics, &story.region_name()))
        .expect("the current story is laid out");
    assert!(
        region
            .bounds
            .intersection(gallery_bounds(&output.semantics))
            .is_some(),
        "the current story is on screen"
    );
    Ok(())
}

#[test]
fn filter_collapses_non_matching_stories_and_categories() -> Result<()> {
    let app = open_book(Size::new(1280.0, 900.0))?;
    let window = app.main_window()?;
    let search = window
        .get_by_role(SemanticsRole::TextInput)
        .with_name(WIDGET_BOOK_SEARCH_NAME);
    search.fill("progress")?;
    window.run_until_idle()?;

    let nodes = window.snapshot()?.accessibility.nodes;
    assert!(named(&nodes, "Progress bar story").is_some());
    assert!(named(&nodes, "Button story").is_none());
    assert!(node(&nodes, SemanticsRole::Link, "Progress bar").is_some());
    assert!(node(&nodes, SemanticsRole::Link, "Feedback and status").is_some());
    assert!(node(&nodes, SemanticsRole::Link, "Button").is_none());
    assert!(node(&nodes, SemanticsRole::Link, "Actions").is_none());

    search.fill("zzzz-no-such-widget")?;
    window.run_until_idle()?;
    let nodes = window.snapshot()?.accessibility.nodes;
    assert!(named(&nodes, "No components match your filter").is_some());
    let titles = story_and_category_titles();
    assert!(
        !nodes.iter().any(|node| node.role == SemanticsRole::Link
            && node
                .name
                .as_deref()
                .is_some_and(|name| titles.contains(&name))),
        "no rail links remain for an unmatched filter"
    );
    Ok(())
}

/// The page's scroll range, from its scroll bar.
fn gallery_scroll_range(nodes: &[SemanticsNode]) -> f64 {
    match node(nodes, SemanticsRole::Slider, GALLERY_SCROLL_BAR_NAME)
        .and_then(|bar| bar.value.clone())
    {
        Some(SemanticsValue::Range { max, .. }) => max,
        _ => 0.0,
    }
}

#[test]
fn filter_takes_hidden_stories_out_of_the_scroll_range() -> Result<()> {
    let app = open_book(Size::new(1280.0, 900.0))?;
    let window = app.main_window()?;
    let whole = gallery_scroll_range(&window.snapshot()?.accessibility.nodes);
    assert!(
        whole > 15_000.0,
        "the whole book is many screens long, measured or estimated: {whole}"
    );

    let search = window
        .get_by_role(SemanticsRole::TextInput)
        .with_name(WIDGET_BOOK_SEARCH_NAME);
    // The matches are near the top of the book. Most of the stories the
    // filter hides are far below them and have never been measured.
    search.fill("button")?;
    window.run_until_idle()?;
    let filtered = gallery_scroll_range(&window.snapshot()?.accessibility.nodes);
    assert!(
        filtered < 5_000.0,
        "stories the filter hides take no room, on screen or far from it: {filtered}"
    );

    for _ in "button".chars() {
        search.press("Backspace")?;
    }
    window.run_until_idle()?;
    // Stories the shorter filters brought on screen are measured by now, so
    // the range is the whole book again without being the same number.
    let restored = gallery_scroll_range(&window.snapshot()?.accessibility.nodes);
    assert!(
        restored > 15_000.0,
        "clearing the filter restores the book: {restored} against {whole}"
    );
    Ok(())
}

#[test]
fn theme_switch_restyles_stories_with_the_selected_theme() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 800.0), build_widget_book_gallery())?;
    let light = runtime.render(window_id)?;
    let dark = DefaultTheme::dark();
    assert!(solid_fill_colors(&light).contains(&DefaultTheme::sui().colors.neutrals.window));
    assert!(!solid_fill_colors(&light).contains(&dark.colors.neutrals.window));

    click(
        &mut runtime,
        window_id,
        center(theme_segment(&light, "Dark")),
    )?;
    runtime.handle_event(window_id, Event::Window(WindowEvent::RedrawRequested))?;
    let output = runtime.render(window_id)?;
    let fills = solid_fill_colors(&output);
    assert!(
        fills.contains(&dark.colors.neutrals.window),
        "the page follows the dark theme"
    );
    assert!(
        fills.contains(&dark.colors.neutrals.subtle),
        "story stages follow the dark theme"
    );
    assert!(
        fills.contains(&dark.palette.accent),
        "specimens paint with the dark accent"
    );
    let switch = node(
        &output.semantics,
        SemanticsRole::RadioGroup,
        WIDGET_BOOK_THEME_SWITCH_NAME,
    )
    .expect("theme switch present");
    assert_eq!(switch.value, Some(SemanticsValue::Text("Dark".to_string())));
    Ok(())
}

/// A story is built once and takes its theme from the book's scope, so what
/// was typed into it is still there after the theme is switched.
#[test]
fn theme_switch_keeps_the_state_of_a_story() -> Result<()> {
    const FIELD: &str = "Light scope server";
    let app = open_book(Size::new(1280.0, 900.0))?;
    let window = app.main_window()?;
    window
        .get_by_role(SemanticsRole::TextInput)
        .with_name(WIDGET_BOOK_SEARCH_NAME)
        .fill("theme scope")?;
    window.run_until_idle()?;
    let field = window
        .get_by_role(SemanticsRole::TextInput)
        .with_name(FIELD);
    field.fill("build.example")?;
    window.run_until_idle()?;
    let typed = |window: &TestWindow| -> Result<Option<SemanticsValue>> {
        let nodes = window.snapshot()?.accessibility.nodes;
        Ok(node(&nodes, SemanticsRole::TextInput, FIELD)
            .expect("the story's field is shown")
            .value
            .clone())
    };
    let value = Some(SemanticsValue::Text("build.example".to_string()));
    assert_eq!(typed(&window)?, value);

    window
        .get_by_role(SemanticsRole::RadioButton)
        .with_name("Dark")
        .click()?;
    window.run_until_idle()?;
    let output = window.snapshot()?;
    assert_eq!(
        node(
            &output.accessibility.nodes,
            SemanticsRole::RadioGroup,
            WIDGET_BOOK_THEME_SWITCH_NAME
        )
        .expect("theme switch present")
        .value,
        Some(SemanticsValue::Text("Dark".to_string())),
        "the book switched to the dark theme"
    );
    assert_eq!(
        typed(&window)?,
        value,
        "the theme switch left the story as it was"
    );
    Ok(())
}

#[test]
fn embedded_book_follows_the_application_theme_by_default() -> Result<()> {
    let theme = Signal::new(DefaultTheme::dark());
    let (mut runtime, window_id) = build_runtime(
        Size::new(1280.0, 800.0),
        build_widget_book_gallery_with_theme(theme.clone()),
    )?;
    let output = runtime.render(window_id)?;
    let switch = node(
        &output.semantics,
        SemanticsRole::RadioGroup,
        WIDGET_BOOK_THEME_SWITCH_NAME,
    )
    // The extra App choice may need the compact control with wider system fonts.
    .or_else(|| {
        node(
            &output.semantics,
            SemanticsRole::ComboBox,
            WIDGET_BOOK_THEME_SWITCH_NAME,
        )
    })
    .expect("theme switch present");
    assert_eq!(switch.value, Some(SemanticsValue::Text("App".to_string())));
    assert!(solid_fill_colors(&output).contains(&DefaultTheme::dark().colors.neutrals.window));

    // The book's scope follows the host's theme, with no request from it.
    theme.set(DefaultTheme::neutral());
    let output = runtime.render(window_id)?;
    assert!(
        solid_fill_colors(&output).contains(&DefaultTheme::neutral().colors.neutrals.window),
        "the App choice tracks application theme changes"
    );
    Ok(())
}

#[test]
fn embedded_book_repaints_when_the_application_theme_changes() -> Result<()> {
    let theme = Signal::new(DefaultTheme::default());
    let (mut runtime, window_id) = build_runtime(
        Size::new(1280.0, 760.0),
        build_widget_book_gallery_with_theme(theme.clone()),
    )?;
    let light = runtime.render(window_id)?;

    theme.set(DefaultTheme::dark());
    let dark = runtime.render(window_id)?;

    assert_ne!(
        light.frame.scene, dark.frame.scene,
        "the embedded book should repaint when the application theme changes"
    );
    Ok(())
}

#[test]
fn keyboard_scroll_reaches_both_ends_of_the_narrow_book() -> Result<()> {
    let (mut runtime, id) = build_runtime(Size::new(720.0, 540.0), build_widget_book_gallery())?;
    let mut time = 1.0;
    let first = run_frames(&mut runtime, id, &mut time)?;
    let gallery = gallery_bounds(&first.semantics);
    click(
        &mut runtime,
        id,
        Point::new(gallery.x() + 8.0, center(gallery).y),
    )?;
    let all = stories();
    for (key, story) in [("End", all.last().unwrap()), ("Home", &all[0])] {
        runtime.handle_event(
            id,
            Event::Keyboard(sui::KeyboardEvent::new(key, sui::KeyState::Pressed)),
        )?;
        let output = run_frames(&mut runtime, id, &mut time)?;
        let region = named(&output.semantics, &story.region_name()).expect("story is laid out");
        assert!(
            region.bounds.intersection(gallery).is_some(),
            "{key} should show {}",
            story.title
        );
    }
    Ok(())
}

#[test]
fn narrow_windows_hide_the_rail() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(720.0, 800.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    assert!(named(&output.semantics, WIDGET_BOOK_NAV_NAME).is_none());
    let gallery = gallery_bounds(&output.semantics);
    assert!(gallery.x() <= 1.0 && gallery.width() >= 719.0);
    let search = node(
        &output.semantics,
        SemanticsRole::TextInput,
        WIDGET_BOOK_SEARCH_NAME,
    )
    .expect("the filter stays available");
    let switch = node(
        &output.semantics,
        SemanticsRole::ComboBox,
        WIDGET_BOOK_THEME_SWITCH_NAME,
    )
    .expect("the theme switch collapses to a select when the segments do not fit");
    assert!(search.bounds.max_x() <= switch.bounds.x());
    assert!(switch.bounds.max_x() <= 720.0);
    assert_eq!(
        switch.value,
        Some(SemanticsValue::Text("Light".to_string()))
    );
    Ok(())
}

#[test]
fn widget_book_demo_text_roles_use_semantic_theme_weights() {
    let theme = DefaultTheme::default();
    assert_eq!(
        DemoTextRole::PageTitle.weight(theme).value(),
        theme.font_weights.semibold
    );
    assert_eq!(
        DemoTextRole::SectionTitle.weight(theme).value(),
        theme.font_weights.semibold
    );
    assert_eq!(
        DemoTextRole::CardTitle.weight(theme).value(),
        theme.font_weights.medium
    );
    assert_eq!(
        DemoTextRole::Body.weight(theme).value(),
        theme.font_weights.normal
    );
}

#[test]
fn widget_book_gallery_wheel_scroll_updates_screenshot() -> Result<()> {
    let app = open_book(Size::new(1280.0, 720.0))?;
    let window = app.main_window()?;
    let gallery = window
        .get_by_role(SemanticsRole::ScrollView)
        .with_name(GALLERY_SCROLL_NAME);

    let before = gallery.capture_screenshot()?;
    gallery.scroll_pixels(Vector::new(0.0, -12.0))?;
    let small = gallery.capture_screenshot()?;
    gallery.scroll_pixels(Vector::new(0.0, -360.0))?;
    let large = gallery.capture_screenshot()?;

    assert_ne!(before, small);
    assert_ne!(small, large);
    Ok(())
}

#[test]
fn widget_book_gallery_scroll_bar_drag_repaints_content_immediately() -> Result<()> {
    let app = open_book(Size::new(1280.0, 720.0))?;
    let window = app.main_window()?;
    let gallery = window
        .get_by_role(SemanticsRole::ScrollView)
        .with_name(GALLERY_SCROLL_NAME);
    let snapshot = window.snapshot()?;
    let scroll_bar = node(
        &snapshot.accessibility.nodes,
        SemanticsRole::Slider,
        GALLERY_SCROLL_BAR_NAME,
    )
    .expect("widget book gallery scroll bar should be present");
    let before_value = scroll_bar.value.clone();
    let start = Point::new(
        scroll_bar.bounds.x() + scroll_bar.bounds.width() * 0.5,
        scroll_bar.bounds.y() + 24.0,
    );
    let end = Point::new(
        start.x,
        (start.y + 300.0).min(scroll_bar.bounds.max_y() - 24.0),
    );

    let root = window.root();
    let mut down = PointerEvent::new(PointerEventKind::Down, start);
    down.pointer_id = 73;
    down.button = Some(PointerButton::Primary);
    down.buttons = PointerButtons::new(1);
    root.dispatch_event(Event::Pointer(down))?;

    let before = gallery.capture_screenshot()?;
    let content_crop = Rect::new(
        16.0,
        16.0,
        (before.width() as f32 - 64.0).max(1.0),
        (before.height() as f32 - 32.0).max(1.0),
    );
    let before_content = before.crop(content_crop)?;

    let mut moved = PointerEvent::new(PointerEventKind::Move, end);
    moved.pointer_id = 73;
    moved.buttons = PointerButtons::new(1);
    moved.delta = end - start;
    root.dispatch_event(Event::Pointer(moved))?;

    let after_value = node(
        &window.snapshot()?.accessibility.nodes,
        SemanticsRole::Slider,
        GALLERY_SCROLL_BAR_NAME,
    )
    .and_then(|node| node.value.clone());
    let after_content = gallery.capture_screenshot()?.crop(content_crop)?;

    assert_ne!(before_value, after_value, "the drag should move the thumb");
    assert_ne!(
        before_content, after_content,
        "one captured mouse move must redraw gallery content, not only the thumb"
    );
    Ok(())
}

#[test]
fn widget_book_gallery_exposes_visible_scroll_bar() -> Result<()> {
    let (mut runtime, window_id) =
        build_runtime(Size::new(1280.0, 720.0), build_widget_book_gallery())?;
    let output = runtime.render(window_id)?;
    let gallery = gallery_bounds(&output.semantics);
    let scroll_bar = node(
        &output.semantics,
        SemanticsRole::Slider,
        GALLERY_SCROLL_BAR_NAME,
    )
    .expect("widget book gallery scroll bar should be present");

    assert!(scroll_bar.bounds.x() >= gallery.x());
    assert!(scroll_bar.bounds.max_x() <= gallery.max_x());
    assert!(scroll_bar.bounds.y() >= gallery.y());
    assert!(scroll_bar.bounds.max_y() <= gallery.max_y());
    assert!(scroll_bar.bounds.height() >= gallery.height() - 8.0);
    Ok(())
}

#[test]
fn widget_book_gallery_scroll_bar_uses_themed_metrics() {
    let theme = DefaultTheme::touch();
    let output = render_widget_with_size(
        WINDOW_TITLE,
        Size::new(1280.0, 420.0),
        build_widget_book_gallery_with_theme(Signal::new(theme)),
    );
    let scroll_bar = node(
        &output.semantics,
        SemanticsRole::Slider,
        GALLERY_SCROLL_BAR_NAME,
    )
    .expect("widget book gallery scroll bar should be present");

    assert_eq!(
        scroll_bar.bounds.width(),
        theme.metrics.scroll_bar_thickness
    );
}

#[cfg(feature = "artifacts")]
#[test]
#[ignore = "slow; run `cargo run -p sinomo-ui-demo --bin sui-demo-artifacts` to generate artifacts"]
fn widget_book_generates_visual_artifacts() -> Result<()> {
    let root = unique_visual_artifact_test_dir("all");
    super::visual_artifacts::write_visual_artifacts_to(&root)?;
    for story in stories() {
        for theme in super::visual_artifacts::CAPTURE_THEMES {
            let path = root
                .join("stories")
                .join(story.id)
                .join(format!("{}.png", theme.to_lowercase()));
            assert!(path.exists(), "missing {}", path.display());
        }
    }
    assert!(root.join("overview-light").join("window.png").exists());
    assert!(
        root.join("hdr-validation")
            .join("hdr-intermediate.exr")
            .exists()
    );
    std::fs::remove_dir_all(&root).ok();
    Ok(())
}

#[cfg(feature = "artifacts")]
#[test]
#[ignore = "diagnostic benchmark for current headless widget-book scroll status"]
fn widget_book_headless_scroll_current_status_benchmark() -> Result<()> {
    let _guard = headless_benchmark_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let app = TestApp::from_runtime(build_widget_book_application().build()?)?;
    let window = app.main_window()?;
    set_detailed_scene_statistics_mode(&window)?;
    let samples = collect_headless_scroll_benchmark_samples(&window, GALLERY_SCROLL_NAME, 24)?;
    print_headless_benchmark_summary("Widget Book Headless Scroll Benchmark", &samples);
    Ok(())
}

#[test]
#[ignore = "diagnostic benchmark for widget-book tree construction and destruction"]
fn widget_book_tree_creation_current_status_benchmark() {
    let mut creation_ms = Vec::with_capacity(7);
    let mut destruction_ms = Vec::with_capacity(7);
    for _ in 0..7 {
        let started = Instant::now();
        let gallery = std::hint::black_box(build_widget_book_gallery());
        creation_ms.push(started.elapsed().as_secs_f64() * 1_000.0);

        let started = Instant::now();
        drop(gallery);
        destruction_ms.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    creation_ms.sort_by(f64::total_cmp);
    destruction_ms.sort_by(f64::total_cmp);
    println!(
        "widget-book tree creation: median={:.3} ms min={:.3} ms max={:.3} ms",
        creation_ms[creation_ms.len() / 2],
        creation_ms[0],
        creation_ms[creation_ms.len() - 1]
    );
    println!(
        "widget-book tree destruction: median={:.3} ms min={:.3} ms max={:.3} ms",
        destruction_ms[destruction_ms.len() / 2],
        destruction_ms[0],
        destruction_ms[destruction_ms.len() - 1]
    );
}
