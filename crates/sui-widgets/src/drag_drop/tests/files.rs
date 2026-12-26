use super::*;
use sui_core::{CursorIcon, FileDragEvent as Files};

fn enter(position: Point) -> Files {
    Files::Enter {
        paths: vec!["/tmp/my notes.txt".into(), "/tmp/图.png".into()],
        position,
    }
}

#[test]
fn final_position_repicks_the_target_and_delivers_the_offer_once() -> Result<()> {
    let drops = Rc::new(RefCell::new(vec![]));
    let hover = Rc::new(RefCell::new(vec![]));
    let scope = DragDropScope::new();
    let target = |name| {
        let drops = drops.clone();
        let hover = hover.clone();
        DropTarget::new(SizedBox::new().width(100.).height(80.))
            .on_file_drop(move |_, paths, local| {
                drops.borrow_mut().push((name, paths.to_vec(), local))
            })
            .on_hover_state(move |state| hover.borrow_mut().push((name, state)))
            .highlight(true)
    };
    let root = DragDropHost::new(
        scope.clone(),
        Stack::horizontal()
            .with_child(target(1))
            .with_child(target(2)),
    )
    .external_file_preview(true)
    .on_external_file_drop(|_, _| panic!("duplicate window import"));
    let (mut rt, id) = build_runtime(root);
    let a = Point::new(10., 20.);
    let b = Point::new(133., 42.);
    assert_eq!(rt.dispatch_file_drag(id, enter(a))?, DropEffect::Copy);
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Copy);
    let preview = scope.active_drag().unwrap();
    assert_eq!(preview.position, a);
    assert_eq!(preview.payload.as_files().unwrap().len(), 2);
    rt.render(id)?;
    let next = Point::new(25., 31.);
    rt.dispatch_file_drag(id, Files::Move(next))?;
    assert_eq!(scope.active_drag().unwrap().position, next);
    assert_eq!(rt.dispatch_file_drag(id, Files::Drop(b))?, DropEffect::Copy);
    assert_eq!(rt.dispatch_file_drag(id, Files::Drop(b))?, DropEffect::None);
    assert_eq!(rt.file_drag_effect(id)?, DropEffect::None);
    assert_eq!(
        *drops.borrow(),
        vec![(
            2,
            vec![
                PathBuf::from("/tmp/my notes.txt"),
                PathBuf::from("/tmp/图.png")
            ],
            Point::new(33., 42.)
        )]
    );
    assert_eq!(
        *hover.borrow(),
        vec![
            (1, DropHover::Accepting(DropEffect::Copy)),
            (1, DropHover::Idle),
            (2, DropHover::Accepting(DropEffect::Copy)),
            (2, DropHover::Idle)
        ]
    );
    assert!(scope.active_drag().is_none());
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Default);
    Ok(())
}

#[test]
fn refusing_child_blocks_window_fallback_and_never_advertises_a_move() -> Result<()> {
    let received = Rc::new(RefCell::new(vec![]));
    let copy = received.clone();
    let root = DragDropHost::new(
        DragDropScope::new(),
        Stack::horizontal()
            .with_child(
                DropTarget::new(SizedBox::new().width(100.).height(80.))
                    .external_files(true)
                    .accept(|_| DropEffect::Move)
                    .on_drop(|_, _| panic!("native moves are not allowed")),
            )
            .with_child(
                DropTarget::new(SizedBox::new().width(100.).height(80.))
                    .on_drop(|_, _| panic!("never offered files to an internal-only target")),
            ),
    )
    .on_external_file_drop(move |_, p| copy.borrow_mut().push(p));
    let (mut rt, id) = build_runtime(root);
    let refused = Point::new(10., 10.);
    let other = Point::new(128., 10.);
    rt.render(id)?;
    assert_eq!(rt.dispatch_file_drag(id, enter(refused))?, DropEffect::None);
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::NoDrop);
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Drop(refused))?,
        DropEffect::None
    );
    assert!(received.borrow().is_empty());
    rt.dispatch_file_drag(id, enter(refused))?;
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Move(other))?,
        DropEffect::Copy
    );
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Drop(other))?,
        DropEffect::Copy
    );
    assert_eq!(received.borrow().len(), 2);
    Ok(())
}

#[test]
fn exit_escape_focus_loss_and_invalid_points_cancel_dwell_and_preview() -> Result<()> {
    let scope = DragDropScope::new();
    let target = DropTarget::new(SizedBox::new().width(100.).height(80.))
        .on_file_drop(|_, _, _| panic!("cancelled session dropped"))
        .on_hover_dwell(1., |_, _| panic!("cancelled session still dwelling"));
    let (mut rt, id) =
        build_runtime(DragDropHost::new(scope.clone(), target).external_file_preview(true));
    rt.render(id)?;
    let p = Point::new(13., 14.);
    for i in 0..4 {
        assert_eq!(rt.dispatch_file_drag(id, enter(p))?, DropEffect::Copy);
        match i {
            0 => {
                rt.dispatch_file_drag(id, Files::Leave)?;
            }
            1 => rt.handle_event(id, key("Escape", KeyState::Pressed, Modifiers::NONE))?,
            2 => rt.handle_event(id, Event::Window(WindowEvent::Focused(false)))?,
            _ => {
                rt.dispatch_file_drag(id, Files::Move(Point::new(f32::NAN, 0.)))?;
            }
        }
        assert!(scope.active_drag().is_none());
        assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Default);
        assert_eq!(rt.dispatch_file_drag(id, Files::Drop(p))?, DropEffect::None);
        advance(&mut rt, (i + 1) as f64 * 2.)?;
    }
    Ok(())
}

#[test]
fn replacing_the_target_during_hover_keeps_the_host_preview_and_retargets() -> Result<()> {
    let key = sui_reactive::Signal::named("target", 0u32);
    let scope = DragDropScope::new();
    let received = Rc::new(Cell::new(None));
    let saved = received.clone();
    let child = crate::RebuildOnChange::key_from(key.clone(), move |&value| {
        let saved = saved.clone();
        WidgetPod::new(
            DropTarget::new(SizedBox::new().width(100.).height(80.))
                .on_file_drop(move |_, _, _| saved.set(Some(value))),
        )
    });
    let host = DragDropHost::new(scope.clone(), child)
        .external_file_preview(true)
        .on_external_file_hover_cancelled(|_| panic!("the pointer never left the host"));
    let (mut rt, id) = build_runtime(host);
    let point = Point::new(12., 18.);
    rt.dispatch_file_drag(id, enter(point))?;
    rt.render(id)?;
    let session = scope.active_drag().unwrap().session_id;
    for frame in 1..=3 {
        key.set(frame);
        rt.render(id)?;
        assert_eq!(
            rt.dispatch_file_drag(id, Files::Move(point))?,
            DropEffect::Copy
        );
        assert_eq!(scope.active_drag().unwrap().session_id, session);
    }
    rt.dispatch_file_drag(id, Files::Drop(point))?;
    assert_eq!(received.get(), Some(3));
    assert!(scope.active_drag().is_none());
    Ok(())
}

#[test]
fn closing_a_window_during_a_file_drag_releases_its_preview() -> Result<()> {
    let scope = DragDropScope::new();
    let host = DragDropHost::new(scope.clone(), SizedBox::new().width(100.).height(80.))
        .external_file_preview(true);
    let (mut rt, id) = build_runtime(host);
    rt.dispatch_file_drag(id, enter(Point::new(10., 10.)))?;
    assert!(scope.active_drag().is_some());
    rt.remove_window(id)?;
    assert!(scope.active_drag().is_none());
    Ok(())
}

#[test]
fn a_file_drag_scrolls_and_retargets_without_pointer_motion() -> Result<()> {
    let offset = ScrollState::new();
    let received = Rc::new(Cell::new(None));
    let saved = received.clone();
    let target = DropTarget::new(SizedBox::new().width(200.).height(40.))
        .on_file_drop(move |_, _, point| saved.set(Some(point)));
    let list = Stack::vertical()
        .with_child(SizedBox::new().width(200.).height(440.))
        .with_child(target);
    let scroll = SizedBox::new()
        .width(220.)
        .height(200.)
        .child(ScrollView::vertical(list).state(offset.clone()));
    let (mut rt, id) = build_runtime(Stack::vertical().with_child(scroll));
    rt.set_frame_pacing(id, FramePacing::Display)?;
    rt.render(id)?;
    let point = Point::new(25., 190.);
    assert_eq!(rt.dispatch_file_drag(id, enter(point))?, DropEffect::None);
    for i in 1..=120 {
        let events = rt.begin_animation_frame(id, i as f64 / 60.)?;
        if events.is_empty() {
            break;
        }
        for event in events {
            rt.handle_event(id, event)?;
        }
        rt.render(id)?;
    }
    assert_eq!(offset.current_offset().y, 280.);
    assert_eq!(rt.file_drag_effect(id)?, DropEffect::Copy);
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Copy);
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Drop(point))?,
        DropEffect::Copy
    );
    assert_eq!(received.get(), Some(Point::new(25., 30.)));
    assert!(!rt.has_pending_animation_frames(id)?);
    Ok(())
}

#[test]
fn hosts_receive_the_full_offer_once_and_only_the_nearest_host_imports() -> Result<()> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let outer = log.clone();
    let inner = log.clone();
    let cancelled = log.clone();
    let nested = DragDropHost::new(
        DragDropScope::new(),
        SizedBox::new().width(100.).height(80.),
    )
    .on_external_file_hover(move |_, files| {
        assert_eq!(files.len(), 2);
        inner.borrow_mut().push("inner hover");
    })
    .on_external_file_drop({
        let log = log.clone();
        move |_, _| log.borrow_mut().push("inner file")
    });
    let root = DragDropHost::new(DragDropScope::new(), Stack::horizontal().with_child(nested))
        .on_external_file_hover(move |_, files| {
            assert_eq!(files.len(), 2);
            outer.borrow_mut().push("outer hover");
        })
        .on_external_file_hover_cancelled(move |_| cancelled.borrow_mut().push("left"))
        .on_external_file_drop(|_, _| panic!("duplicate outer import"));
    let (mut rt, id) = build_runtime(root);
    let p = Point::new(15., 15.);
    rt.render(id)?;
    rt.dispatch_file_drag(id, enter(p))?;
    rt.dispatch_file_drag(id, Files::Move(p))?;
    assert_eq!(rt.dispatch_file_drag(id, Files::Drop(p))?, DropEffect::Copy);
    rt.dispatch_file_drag(id, enter(p))?;
    rt.dispatch_file_drag(id, Files::Leave)?;
    assert_eq!(
        *log.borrow(),
        [
            "outer hover",
            "inner hover",
            "inner file",
            "inner file",
            "outer hover",
            "inner hover",
            "left",
        ]
    );
    Ok(())
}

#[test]
fn native_drags_cannot_reach_the_host_or_siblings_behind_a_modal() -> Result<()> {
    struct Modal;
    impl Widget for Modal {
        fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(100., 80.))
        }
        fn overlay_options(&self) -> Option<OverlayOptions> {
            Some(OverlayOptions::new(OverlayKind::Dialog).modal(true))
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if let Event::Drag(drag) = event
                && drag.external_files().is_some()
                && drag.kind == DragEventKind::Over
                && drag.position.y < 32.
            {
                ctx.accept_drop(DropEffect::Copy);
            }
        }
    }
    let root = DragDropHost::new(
        DragDropScope::new(),
        Stack::horizontal().with_child(Modal).with_child(
            DropTarget::new(SizedBox::new().width(100.).height(80.))
                .on_file_drop(|_, _, _| panic!("behind the modal")),
        ),
    )
    .on_external_file_hover(|_, _| panic!("host outside the modal"))
    .on_external_file_drop(|_, _| panic!("host outside the modal"));
    let (mut rt, id) = build_runtime(root);
    rt.render(id)?;
    assert_eq!(
        rt.dispatch_file_drag(id, enter(Point::new(15., 15.)))?,
        DropEffect::Copy
    );
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Move(Point::new(15., 45.)))?,
        DropEffect::None
    );
    assert_eq!(
        rt.dispatch_file_drag(id, Files::Drop(Point::new(115., 45.)))?,
        DropEffect::None
    );
    Ok(())
}

#[test]
fn legacy_file_window_events_still_reach_a_root_that_handles_hover() -> Result<()> {
    struct Legacy(Rc<RefCell<Vec<PathBuf>>>);
    impl Widget for Legacy {
        fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(120., 80.))
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            match event {
                Event::Window(WindowEvent::ExternalFileHovered(_)) => ctx.set_handled(),
                Event::Window(WindowEvent::ExternalFileDropped(p)) => {
                    self.0.borrow_mut().push(p.clone())
                }
                _ => {}
            }
        }
    }
    let drops = Rc::new(RefCell::new(Vec::new()));
    let (mut rt, id) = build_runtime(Legacy(drops.clone()));
    let p = Point::new(15., 15.);
    assert_eq!(rt.dispatch_file_drag(id, enter(p))?, DropEffect::Copy);
    assert_eq!(rt.dispatch_file_drag(id, Files::Drop(p))?, DropEffect::Copy);
    assert_eq!(
        *drops.borrow(),
        [
            PathBuf::from("/tmp/my notes.txt"),
            PathBuf::from("/tmp/图.png")
        ]
    );
    Ok(())
}
