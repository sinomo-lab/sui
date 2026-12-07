//! `UiHandle` on a headless runtime: worker threads post through the same
//! command queue a platform host drains, and `Runtime::process_commands`
//! delivers what they posted.

use std::{cell::RefCell, rc::Rc, thread};

use sui::prelude::*;
use sui::{
    Brush, Command, Runtime, SceneCommand, SemanticsCtx, SemanticsNode, SemanticsRole,
    SemanticsValue, UiHandle,
};

static SET_COLOR: CommandKey<Color> = CommandKey::new("test.ui-handle.set-color");
static STATUS: CommandKey<String> = CommandKey::new("test.ui-handle.status");
static STEP: CommandKey<(usize, usize)> = CommandKey::new("test.ui-handle.step");

const GRAY: Color = Color::rgba(0.5, 0.5, 0.5, 1.0);
const GREEN: Color = Color::rgba(0.0, 0.8, 0.2, 1.0);

/// Paints its color and reports it in semantics; a command changes it.
struct Swatch {
    color: Color,
}

impl Widget for Swatch {
    fn command(&mut self, ctx: &mut EventCtx, command: &Command<'_>) {
        if let Some(color) = command.get(SET_COLOR) {
            self.color = *color;
            ctx.request_paint();
            ctx.request_semantics();
            ctx.set_handled();
        }
    }

    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(40.0, 40.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        ctx.fill_rect(ctx.bounds(), self.color);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Text, ctx.bounds());
        node.name = Some("swatch".to_string());
        node.value = Some(SemanticsValue::Text(format!("{:?}", self.color)));
        ctx.push(node);
    }
}

fn solid_fills(scene: &sui::Scene) -> Vec<Color> {
    let mut fills = Vec::new();
    scene.visit_commands(&mut |command| {
        if let SceneCommand::FillRect {
            brush: Brush::Solid(color),
            ..
        } = command
        {
            fills.push(*color);
        }
    });
    fills
}

fn swatch_node(semantics: &[SemanticsNode]) -> Option<&SemanticsNode> {
    semantics
        .iter()
        .find(|node| node.name.as_deref() == Some("swatch"))
}

fn swatch_value(semantics: &[SemanticsNode]) -> Option<String> {
    swatch_node(semantics).and_then(|node| match &node.value {
        Some(SemanticsValue::Text(text)) => Some(text.clone()),
        _ => None,
    })
}

fn swatch_runtime() -> Result<Runtime> {
    App::new()
        .main_window("Swatch", Swatch { color: GRAY })
        .build()
}

#[test]
fn worker_post_reaches_widget_state_and_render_after_process_commands() -> Result<()> {
    let mut runtime = swatch_runtime()?;
    let window_id = runtime.window_ids()[0];
    let before = runtime.render(window_id)?;
    assert!(solid_fills(&before.frame.scene).contains(&GRAY));
    let swatch_id = swatch_node(&before.semantics).expect("swatch semantics").id;

    let ui = UiHandle::from_runtime(&runtime);
    thread::spawn(move || {
        ui.send_widget(window_id, swatch_id, SET_COLOR, GREEN);
    })
    .join()
    .expect("worker thread");

    // Posting never runs a handler; the UI thread delivers on its next drain.
    assert!(runtime.has_pending_commands());
    assert!(!runtime.needs_render(window_id)?);

    runtime.process_commands();
    assert!(!runtime.has_pending_commands());
    assert!(runtime.needs_render(window_id)?);

    let after = runtime.render(window_id)?;
    let fills = solid_fills(&after.frame.scene);
    assert!(fills.contains(&GREEN), "the swatch paints its new color");
    assert!(!fills.contains(&GRAY));
    assert_eq!(
        swatch_value(&after.semantics),
        Some(format!("{GREEN:?}")),
        "semantics report the widget's new state"
    );
    Ok(())
}

#[test]
fn worker_post_updates_observed_signal_in_render() -> Result<()> {
    let status = Signal::named("status", "Loading".to_string());
    let status_for_command = status.clone();
    let mut runtime = App::new()
        .on_command(STATUS, move |_, message: &String| {
            status_for_command.set(message.clone());
        })
        .main_window("Status", Label::new("Loading").text_from(status.clone()))
        .build()?;
    let window_id = runtime.window_ids()[0];
    runtime.render(window_id)?;

    let ui = UiHandle::from_runtime(&runtime);
    thread::spawn(move || {
        ui.send_application(STATUS, "Loaded".to_string());
    })
    .join()
    .expect("worker thread");
    assert_eq!(status.get(), "Loading");

    runtime.process_commands();
    assert_eq!(status.get(), "Loaded");

    let output = runtime.render(window_id)?;
    assert!(
        output
            .semantics
            .iter()
            .any(|node| node.name.as_deref() == Some("Loaded")),
        "the rendered label shows the posted status"
    );
    Ok(())
}

#[test]
fn posts_from_each_thread_are_delivered_in_order() -> Result<()> {
    const WORKERS: usize = 3;
    const POSTS: usize = 200;

    let received = Rc::new(RefCell::new(Vec::new()));
    let received_by_handler = Rc::clone(&received);
    let mut runtime = App::new()
        .on_command(STEP, move |_, step: &(usize, usize)| {
            received_by_handler.borrow_mut().push(*step);
        })
        .main_window("Order", Swatch { color: GRAY })
        .build()?;
    let ui = UiHandle::from_runtime(&runtime);

    let workers: Vec<_> = (0..WORKERS)
        .map(|worker| {
            let ui = ui.clone();
            thread::spawn(move || {
                let sequences: Vec<u64> = (0..POSTS)
                    .map(|step| ui.send_application(STEP, (worker, step)))
                    .collect();
                assert!(
                    sequences.windows(2).all(|pair| pair[0] < pair[1]),
                    "one thread's sequence numbers increase"
                );
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("worker thread");
    }

    runtime.process_commands();
    let received = received.borrow();
    assert_eq!(received.len(), WORKERS * POSTS);
    for worker in 0..WORKERS {
        let steps: Vec<usize> = received
            .iter()
            .filter(|(from, _)| *from == worker)
            .map(|(_, step)| *step)
            .collect();
        assert_eq!(steps, (0..POSTS).collect::<Vec<_>>());
    }
    Ok(())
}

#[test]
fn posting_after_the_runtime_is_dropped_does_not_panic() -> Result<()> {
    let runtime = swatch_runtime()?;
    let window_id = runtime.window_ids()[0];
    let ui = UiHandle::from_runtime(&runtime);
    let worker_ui = ui.clone();
    drop(runtime);

    ui.send_application(STATUS, "late".to_string());
    ui.send_window(window_id, STATUS, "late".to_string());
    ui.wake();
    ui.request_exit();
    thread::spawn(move || {
        worker_ui.broadcast_application(STATUS, "late".to_string());
        worker_ui.wake();
    })
    .join()
    .expect("a worker posting after the runtime is gone does not panic");
    Ok(())
}
