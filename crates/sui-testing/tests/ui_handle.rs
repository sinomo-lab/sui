//! `TestApp::ui_handle`: a worker thread posts to the app under test, and the
//! harness delivers what it posted when it next processes queued work.

use std::thread;

use sui::prelude::*;
use sui_testing::prelude::*;

static STATUS: CommandKey<String> = CommandKey::new("test.testing.ui-handle.status");

fn status_app(status: Signal<String>) -> impl FnOnce() -> Result<sui::Runtime> + Send + 'static {
    move || {
        let status_for_command = status.clone();
        App::new()
            .on_command(STATUS, move |_, message: &String| {
                status_for_command.set(message.clone());
            })
            .main_window("Status", Label::new("Loading").text_from(status))
            .build()
    }
}

#[test]
fn worker_post_is_delivered_when_the_test_app_runs_until_idle() -> Result<()> {
    let status = Signal::named("status", "Loading".to_string());
    let app = TestApp::new(status_app(status.clone()))?;
    let window = app.main_window()?;
    window.get_by_text("Loading").expect().to_be_visible()?;
    let before = window.capture_screenshot()?;

    let ui = app.ui_handle()?;
    thread::spawn(move || {
        ui.send_application(STATUS, "Loaded".to_string());
    })
    .join()
    .expect("worker thread");
    assert_eq!(status.get(), "Loading", "posting does not run the handler");

    app.run_until_idle()?;
    assert_eq!(status.get(), "Loaded");
    window.get_by_text("Loaded").expect().to_be_visible()?;
    let after = window.capture_screenshot()?;
    assert_ne!(
        before.pixels(),
        after.pixels(),
        "the headless render shows the posted status"
    );
    Ok(())
}

#[test]
fn posts_keep_their_order_through_the_test_app() -> Result<()> {
    let status = Signal::named("status", "Loading".to_string());
    let history = Signal::named("history", Vec::<String>::new());
    let history_for_app = history.clone();
    let app = TestApp::new(move || {
        let status_for_command = status.clone();
        App::new()
            .on_command(STATUS, move |_, message: &String| {
                status_for_command.set(message.clone());
                let mut seen = history_for_app.get();
                seen.push(message.clone());
                history_for_app.set(seen);
            })
            .main_window("Status", Label::new("Loading").text_from(status))
            .build()
    })?;

    let ui = app.ui_handle()?;
    thread::spawn(move || {
        for step in 0..5 {
            ui.send_application(STATUS, format!("step {step}"));
        }
    })
    .join()
    .expect("worker thread");
    app.run_until_idle()?;

    assert_eq!(
        history.get(),
        (0..5)
            .map(|step| format!("step {step}"))
            .collect::<Vec<_>>()
    );
    app.main_window()?
        .get_by_text("step 4")
        .expect()
        .to_be_visible()?;
    Ok(())
}

#[test]
fn posting_after_the_test_app_is_dropped_does_not_panic() -> Result<()> {
    let status = Signal::named("status", "Loading".to_string());
    let app = TestApp::new(status_app(status))?;
    let ui = app.ui_handle()?;
    drop(app);

    thread::spawn(move || {
        ui.send_application(STATUS, "late".to_string());
        ui.wake();
        ui.request_exit();
    })
    .join()
    .expect("a worker posting after the app is gone does not panic");
    Ok(())
}
