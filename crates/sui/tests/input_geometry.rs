//! Exercise presentation, input and accessibility through the public API.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use sui::prelude::*;
use sui::{
    DragEvent, DragEventKind, KeyState, KeyboardEvent, LayerCompositionMode, LayerOptions,
    LayerProperties, PaintBoundaryMode, PointerButtons, PointerEventKind, ScrollDelta,
    SemanticsNode, SemanticsRole, Vector, WidgetId, WidgetPodMutVisitor, WidgetPodVisitor,
    WindowId,
};

const SCREEN: Rect = Rect::new(0., 0., 200., 100.);
const CELL: Rect = Rect::new(20., 20., 40., 30.);
const RED: Color = Color::rgba(1., 0., 0., 1.);
const SHIFT: &str = r#"
    fn shade(uv: vec2f) -> vec4f {
        return sample_child(uv - vec2f(uniforms.dx / uniforms.size.x, 0.));
    }
"#;
const SQUARE: &str =
    "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(uv.x * uv.x, uv.y)); }";
const COPY: &str = "fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }";

#[derive(Default)]
struct Observed {
    pointer: RefCell<Vec<PointerEvent>>,
    drag: RefCell<Vec<DragEvent>>,
    paints: Cell<usize>,
    layer: Cell<LayerProperties>,
}

struct Probe {
    name: &'static str,
    record: Rc<Observed>,
    region: Option<HitRegion>,
    mode: Option<LayerCompositionMode>,
    drag: bool,
}
impl Probe {
    fn new(name: &'static str, record: &Rc<Observed>) -> Self {
        Self {
            name,
            record: record.clone(),
            region: None,
            mode: None,
            drag: false,
        }
    }
}

impl Widget for Probe {
    fn hit_test_region(&self, _: Rect) -> Option<HitRegion> {
        self.region.clone()
    }
    fn layer_options(&self) -> LayerOptions {
        self.mode
            .map_or_else(Default::default, |composition_mode| LayerOptions {
                paint_boundary: PaintBoundaryMode::Explicit,
                composition_mode,
            })
    }
    fn layer_properties(&self) -> LayerProperties {
        self.record.layer.get()
    }
    fn accepts_focus(&self) -> bool {
        true
    }
    fn cursor_at(&self, b: Rect, p: Point) -> Option<CursorIcon> {
        Some(if p.x < b.x() + 20. {
            CursorIcon::Text
        } else {
            CursorIcon::Crosshair
        })
    }
    fn event(&mut self, ctx: &mut EventCtx, e: &Event) {
        if ctx.phase() != EventPhase::Target {
            return;
        }
        match e {
            Event::Pointer(p) => {
                self.record.pointer.borrow_mut().push(p.clone());
                if p.kind == PointerEventKind::Down {
                    ctx.request_focus();
                    if self.drag {
                        ctx.begin_drag(
                            DragScopeId::new(1),
                            p.pointer_id,
                            p.position,
                            DragPayload::text("test"),
                            DropEffect::Copy,
                            None,
                        );
                    } else {
                        ctx.request_pointer_capture(p.pointer_id);
                    }
                    ctx.set_handled();
                }
            }
            Event::Drag(d) => self.record.drag.borrow_mut().push(d.clone()),
            Event::Keyboard(key) if key.key == "t" => ctx.request_transform(),
            Event::Keyboard(key) if key.key == "e" => ctx.request_effect(),
            Event::Keyboard(key) if key.key == "h" => {
                ctx.request_effect();
                ctx.request_hit_test();
            }
            _ => (),
        }
    }
    fn paint(&self, ctx: &mut PaintCtx) {
        self.record.paints.set(self.record.paints.get() + 1);
        ctx.fill_bounds(RED);
        if ctx.is_focused() {
            let b = ctx.bounds();
            ctx.set_ime_composition_rect(Rect::new(b.x() + 5., b.y() + 6., 2., 10.));
        }
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Button, ctx.bounds());
        node.name = Some(self.name.into());
        ctx.push(node);
    }
}

struct Host {
    children: WidgetChildren,
    bounds: Vec<Rect>,
    moves: Rc<RefCell<Vec<(EventPhase, PointerEvent)>>>,
    mask: Option<HitRegion>,
    clip: Option<Rect>,
    transform: Option<Transform>,
    layer: Option<LayerProperties>,
}
impl Host {
    fn new() -> Self {
        Self {
            children: WidgetChildren::new(),
            bounds: vec![],
            moves: Default::default(),
            mask: None,
            clip: None,
            transform: None,
            layer: None,
        }
    }
    fn add(mut self, rect: Rect, widget: impl Widget + 'static) -> Self {
        self.children.push(widget);
        self.bounds.push(rect);
        self
    }
}

impl Widget for Host {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        if let Event::Pointer(p) = event
            && p.kind == PointerEventKind::Move
        {
            self.moves.borrow_mut().push((ctx.phase(), p.clone()));
        }
    }

    fn layer_options(&self) -> LayerOptions {
        if self.layer.is_some() {
            LayerOptions {
                paint_boundary: PaintBoundaryMode::Explicit,
                composition_mode: LayerCompositionMode::Normal,
            }
        } else {
            Default::default()
        }
    }
    fn layer_properties(&self) -> LayerProperties {
        self.layer.unwrap_or_default()
    }
    fn hit_test_self(&self) -> bool {
        false
    }
    fn child_hit_test_region(&self, _: Rect) -> Option<HitRegion> {
        self.mask.clone()
    }
    fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
        for (i, b) in self.bounds.iter().enumerate() {
            self.children
                .measure_child(i, ctx, Constraints::tight(b.size));
        }
        c.clamp(SCREEN.size)
    }
    fn arrange(&mut self, ctx: &mut ArrangeCtx, _: Rect) {
        for (index, &rect) in self.bounds.iter().enumerate() {
            if let Some(t) = self.transform {
                self.children.arrange_child_transformed(index, ctx, rect, t);
            } else {
                self.children.arrange_child(index, ctx, rect);
            }
        }
    }
    fn paint(&self, ctx: &mut PaintCtx) {
        if let Some(clip) = self.clip {
            ctx.push_clip_rect(clip);
        }
        self.children.paint(ctx);
        if self.clip.is_some() {
            ctx.pop_clip();
        }
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.children.semantics(ctx)
    }
    fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
        self.children.visit_children(v)
    }
    fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
        self.children.visit_children_mut(v)
    }
}

fn app(root: impl Widget + 'static) -> Result<(sui::Runtime, WindowId)> {
    let mut rt = App::new()
        .window(Window::new("Geometry").initial_size(SCREEN.size).root(root))
        .build()?;
    let id = rt.window_ids()[0];
    rt.handle_event(id, Event::Window(sui::WindowEvent::Resized(SCREEN.size)))?;
    rt.render(id)?;
    Ok((rt, id))
}

fn down(rt: &mut sui::Runtime, id: WindowId, x: f32, y: f32) -> Result<bool> {
    let mut p = PointerEvent::new(PointerEventKind::Down, Point::new(x, y));
    p.button = Some(PointerButton::Primary);
    p.buttons = PointerButtons::new(1);
    rt.dispatch_event(id, Event::Pointer(p))
}
fn node(rt: &sui::Runtime, id: WindowId, name: &str) -> (WidgetId, Rect) {
    let n = rt
        .semantics(id)
        .unwrap()
        .iter()
        .find(|n| n.name.as_deref() == Some(name))
        .unwrap();
    (n.id, n.bounds)
}
fn close(a: Point, b: Point) {
    assert!(
        (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001,
        "{a:?} vs {b:?}"
    );
}

#[test]
fn regions_reject_corners_and_bound_predicate_calls() {
    let circle = HitRegion::circle(Point::new(30., 45.), 10.);
    assert!(circle.contains(Point::new(30., 35.)));
    assert!(!circle.contains(Point::new(21., 36.)));
    let rounded = HitRegion::rounded_rect(CELL, 100.);
    assert!(rounded.contains(Point::new(40., 20.)));
    assert!(!rounded.contains(Point::new(21., 21.)));
    let custom = HitRegion::custom(CELL, |p| {
        assert!(CELL.contains(p));
        p.x > p.y
    });
    assert!(!custom.contains(Point::new(90., 35.)));
    assert!(custom.contains(Point::new(50., 35.)));
    assert!(!custom.contains(Point::new(23., 31.)));
    assert!(!HitRegion::ellipse(Rect::ZERO).contains(Point::ZERO));
}

#[test]
fn masked_parent_and_per_widget_shapes_pass_misses_to_siblings() -> Result<()> {
    for mode in [
        None,
        Some(LayerCompositionMode::Normal),
        Some(LayerCompositionMode::Overlay),
        Some(LayerCompositionMode::Effect),
    ] {
        for (point, winner) in [
            (Point::new(21., 21.), "back"),
            (Point::new(43., 35.), "back"),
            (Point::new(31., 35.), "front"),
        ] {
            let back = Rc::new(Observed::default());
            let front = Rc::new(Observed::default());
            let mut button = Probe::new("front", &front);
            button.region = Some(HitRegion::ellipse(CELL));
            button.mode = mode;
            let mut host = Host::new().add(CELL, button);
            host.mask = Some(HitRegion::custom(CELL, |p| p.x < 40.));
            let (mut rt, id) = app(Host::new()
                .add(SCREEN, Probe::new("back", &back))
                .add(SCREEN, host))?;
            assert!(down(&mut rt, id, point.x, point.y)?);
            assert_eq!(
                rt.focused_widget(id)?,
                Some(node(&rt, id, winner).0),
                "{mode:?} {point:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn expanded_target_and_root_rejection_do_not_change_layout() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut leaf = Probe::new("wide", &state);
    leaf.region = Some(HitRegion::rect(CELL.inflate(8., 8.)));
    let (mut rt, id) = app(Host::new().add(CELL, leaf))?;
    assert!(down(&mut rt, id, 15., 15.)?);
    let (wid, bounds) = node(&rt, id, "wide");
    assert_eq!(bounds, CELL);
    let g = rt.widget_graph(id)?;
    assert_eq!(
        g.nodes
            .iter()
            .find(|n| n.id == wid)
            .unwrap()
            .geometry
            .input_bounds,
        CELL.inflate(8., 8.)
    );
    let mut root = Probe::new("round", &state);
    root.region = Some(HitRegion::ellipse(SCREEN));
    let (mut rt, id) = app(root)?;
    assert!(!down(&mut rt, id, 1., 1.)?);
    Ok(())
}

#[test]
fn changing_a_shape_alone_updates_the_next_event_without_layout_or_paint() -> Result<()> {
    struct Switch {
        left: bool,
        passes: Rc<Cell<usize>>,
    }
    impl Widget for Switch {
        fn arrange(&mut self, _: &mut ArrangeCtx, _: Rect) {
            self.passes.set(self.passes.get() + 1);
        }
        fn paint(&self, _: &mut PaintCtx) {
            self.passes.set(self.passes.get() + 1);
        }
        fn hit_test_region(&self, b: Rect) -> Option<HitRegion> {
            let x = if self.left {
                b.x()
            } else {
                b.x() + b.width() * 0.5
            };
            Some(HitRegion::rect(Rect::new(
                x,
                b.y(),
                b.width() * 0.5,
                b.height(),
            )))
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
            if matches!(event, Event::Pointer(p) if p.kind == PointerEventKind::Down) {
                self.left = !self.left;
                ctx.request_hit_test();
                ctx.set_handled();
            }
        }
    }
    let passes = Rc::new(Cell::new(0));
    let (mut rt, id) = app(Switch {
        left: true,
        passes: passes.clone(),
    })?;
    let initial = passes.get();
    assert!(down(&mut rt, id, 20., 20.)?);
    assert!(!down(&mut rt, id, 20., 20.)?);
    assert!(down(&mut rt, id, 160., 20.)?);
    rt.render(id)?;
    assert_eq!(passes.get(), initial);
    Ok(())
}

#[test]
fn moving_layer_aligns_pointer_capture_cursor_semantics_and_caret_without_repainting() -> Result<()>
{
    let state = Rc::new(Observed::default());
    let mut leaf = Probe::new("moving", &state);
    leaf.mode = Some(LayerCompositionMode::Normal);
    state.layer.set(
        LayerProperties::default()
            .with_scale(2.)
            .with_translation(Vector::new(80., 0.)),
    );
    let (mut rt, id) = app(Host::new().add(CELL, leaf))?;
    let (wid, rect) = node(&rt, id, "moving");
    assert_eq!(rect, Rect::new(80., 5., 80., 60.));
    assert_eq!(
        rt.window_to_widget(id, wid, Point::new(100., 35.))?,
        Some(Point::new(30., 35.))
    );
    assert_eq!(
        rt.widget_to_window(id, wid, Point::new(30., 35.))?,
        Some(Point::new(100., 35.))
    );
    assert!(!down(&mut rt, id, 30., 35.)?);
    assert!(down(&mut rt, id, 100., 35.)?);
    assert_eq!(
        state.pointer.borrow().last().unwrap().position,
        Point::new(30., 35.)
    );
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Text);
    let focused = rt.render(id)?;
    assert_eq!(
        focused.ime_composition_rect,
        Some(Rect::new(90., 17., 4., 20.))
    );
    let paints = state.paints.get();
    for (key, dx) in [("t", 32.), ("e", 97.), ("h", 57.), ("e", 0.)] {
        state
            .layer
            .set(LayerProperties::default().with_translation(Vector::new(dx, 0.)));
        rt.handle_event(
            id,
            Event::Keyboard(KeyboardEvent::new(key, KeyState::Pressed)),
        )?;
        let frame = rt.render(id)?;
        assert_eq!(
            node(&rt, id, "moving").1,
            CELL.translate(Vector::new(dx, 0.))
        );
        assert_eq!(
            frame.ime_composition_rect,
            Some(Rect::new(25. + dx, 26., 2., 10.))
        );
        assert_eq!(state.paints.get(), paints, "{key} {dx}");
    }
    Ok(())
}

fn square() -> CoordinateMap {
    CoordinateMap::from_uv(
        |p| Point::new(p.x * p.x.abs(), p.y),
        |p| Point::new(p.x.abs().sqrt().copysign(p.x), p.y),
    )
}

#[test]
fn nonlinear_map_handles_capture_deltas_scroll_cursor_and_child_events() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut probe = Probe::new("warped", &state);
    probe.region = Some(HitRegion::rounded_rect(CELL, 6.));
    let effect = ShaderEffect::new(Shader::new(SQUARE))
        .coordinate_map(square())
        .child(Host::new().add(CELL, probe));
    let (mut rt, id) = app(effect)?;
    let (wid, b) = node(&rt, id, "warped");
    close(b.origin, Point::new(20_f32.sqrt() * 200_f32.sqrt(), 20.));
    let displayed = rt.widget_to_window(id, wid, Point::new(32., 35.))?.unwrap();
    close(displayed, Point::new(80., 35.));
    assert!(!down(&mut rt, id, 32., 35.)?);
    assert!(down(&mut rt, id, 80., 35.)?);
    assert_eq!(rt.pointer_capture_target(id, 0)?, Some(wid));
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Text);
    let frame = rt.render(id)?;
    close(
        frame.ime_composition_rect.unwrap().origin,
        Point::new(5000_f32.sqrt(), 26.),
    );
    let mut p = PointerEvent::new(PointerEventKind::Move, Point::new(240., 30.));
    p.delta = Vector::new(160., -5.);
    p.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(10., 2.)));
    rt.handle_event(id, Event::Pointer(p))?;
    let events = state.pointer.borrow();
    let received = events.last().unwrap();
    close(received.position, Point::new(288., 30.));
    close(Point::ZERO + received.delta, Point::new(256., -5.));
    let Some(ScrollDelta::Pixels(scroll)) = received.scroll_delta else {
        panic!()
    };
    close(Point::ZERO + scroll, Point::new(24.5, 2.));
    assert_eq!(rt.window_cursor_state(id)?.icon, CursorIcon::Crosshair);
    Ok(())
}

#[test]
fn capture_and_bubble_receive_positions_in_each_ancestors_space() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut probe = Probe::new("target", &state);
    probe.mode = Some(LayerCompositionMode::Normal);
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(8., 0.)));
    let inside = Host::new().add(CELL, probe);
    let inner = inside.moves.clone();
    let effect = ShaderEffect::new(Shader::new(SQUARE))
        .coordinate_map(square())
        .child(inside);
    let outside = Host::new().add(SCREEN, effect);
    let outer = outside.moves.clone();
    let (mut rt, id) = app(outside)?;
    let mut p = PointerEvent::new(PointerEventKind::Move, Point::new(80., 35.));
    let lines = Some(ScrollDelta::Lines(Vector::new(0., -5.)));
    p.scroll_delta = lines;
    rt.handle_event(id, Event::Pointer(p))?;
    for (moves, x) in [(outer, 80.), (inner, 32.)] {
        let moves = moves.borrow();
        assert_eq!(moves.len(), 2);
        assert_eq!(moves[0].0, EventPhase::Capture);
        assert_eq!(moves[1].0, EventPhase::Bubble);
        for (_, event) in moves.iter() {
            close(event.position, Point::new(x, 35.));
            assert_eq!(event.scroll_delta, lines);
        }
    }
    close(
        state.pointer.borrow().last().unwrap().position,
        Point::new(24., 35.),
    );
    Ok(())
}

#[test]
fn drag_crosses_mapped_subtrees_and_preserves_both_endpoints() -> Result<()> {
    let source = Rc::new(Observed::default());
    let target = Rc::new(Observed::default());
    let mut drag = Probe::new("source", &source);
    drag.drag = true;
    let mut destination = Probe::new("target", &target);
    destination.mode = Some(LayerCompositionMode::Normal);
    target
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(120., 0.)));
    let effect = ShaderEffect::new(Shader::new(SQUARE))
        .coordinate_map(square())
        .child(Host::new().add(CELL, drag));
    let (mut rt, id) = app(Host::new().add(CELL, destination).add(SCREEN, effect))?;
    assert!(down(&mut rt, id, 80., 35.)?);
    let mut p = PointerEvent::new(PointerEventKind::Move, Point::new(155., 35.));
    p.buttons = PointerButtons::new(1);
    rt.handle_event(id, Event::Pointer(p))?;
    let events = target.drag.borrow();
    let over = events
        .iter()
        .find(|e| e.kind == DragEventKind::Over)
        .expect("mapped drag reached target");
    close(over.position, Point::new(35., 35.));
    close(over.start_position, Point::new(-40., 35.));
    Ok(())
}

#[test]
fn a_retained_transform_inside_a_warp_inside_an_affine_parent_composes_in_order() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut probe = Probe::new("nested", &state);
    probe.mode = Some(LayerCompositionMode::Normal);
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(20., 0.)));
    let effect = ShaderEffect::new(Shader::new(SQUARE))
        .coordinate_map(square())
        .child(Host::new().add(CELL, probe));
    let mut outer = Host::new().add(SCREEN, effect);
    outer.transform = Some(Transform::scale(0.5, 0.5).then(Transform::translation(25., 15.)));
    let (mut rt, id) = app(outer)?;
    let (wid, _) = node(&rt, id, "nested");
    let source = Point::new(30., 30.);
    // The layer moves 30 to 50. The warp moves 50 to 100. A half-scale and
    // a translation finally take the point to 75.
    let displayed = Point::new(75., 30.);
    close(rt.widget_to_window(id, wid, source)?.unwrap(), displayed);
    close(rt.window_to_widget(id, wid, displayed)?.unwrap(), source);
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    {
        let mut gpu = sui::WgpuRenderer::new();
        gpu.render(&rt.render(id)?.frame)?;
        let img = gpu.capture_rgba(id)?;
        let red = |x: usize| img.pixels().as_chunks::<4>().0[30 * img.width() as usize + x][0];
        assert!(red(75) > 220);
        assert!(red(62) < 20);
    }
    assert!(down(&mut rt, id, 75., 30.)?);
    close(state.pointer.borrow().last().unwrap().position, source);
    Ok(())
}

#[test]
fn collapsed_layers_and_invalid_maps_cannot_claim_input() -> Result<()> {
    for bad in [
        Transform::scale(0., 1.).into(),
        CoordinateMap::new(|_, _| Point::new(f32::NAN, 0.), |_, p| p),
    ] {
        let front = Rc::new(Observed::default());
        let back = Rc::new(Observed::default());
        let view = ShaderEffect::new(Shader::new(COPY))
            .coordinate_map(bad)
            .child(Probe::new("front", &front));
        let (mut rt, id) = app(Host::new()
            .add(SCREEN, Probe::new("back", &back))
            .add(SCREEN, view))?;
        assert!(down(&mut rt, id, 0., 20.)?);
        assert!(front.pointer.borrow().is_empty());
        assert_eq!(rt.focused_widget(id)?, Some(node(&rt, id, "back").0));
    }
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn shader_reuses_its_texture_while_pixels_hits_and_accessibility_move_together() -> Result<()> {
    let offset = Signal::new(0_f32);
    let geometry = offset.clone();
    let state = Rc::new(Observed::default());
    let effect = ShaderEffect::new(Shader::new(SHIFT))
        .uniform_from("dx", offset.clone())
        .coordinate_map_with(move |ctx| Transform::translation(ctx.observe(&geometry), 0.).into())
        .input_region(|b| HitRegion::rounded_rect(b, 20.))
        .child(Host::new().add(CELL, Probe::new("sample", &state)));
    let (mut rt, id) = app(effect)?;
    let mut gpu = sui::WgpuRenderer::new();
    gpu.render(&rt.render(id)?.frame)?;
    for dx in [80., 0., 80.] {
        offset.set(dx);
        let out = rt.render(id)?;
        gpu.render(&out.frame)?;
        let image = gpu.capture_rgba(id)?;
        let red = |x: usize| image.pixels().as_chunks::<4>().0[35 * image.width() as usize + x][0];
        assert!(red(30 + dx as usize) > 200);
        assert!(red(110 - dx as usize) < 20);
        assert_eq!(
            node(&rt, id, "sample").1,
            CELL.translate(Vector::new(dx, 0.))
        );
        assert_eq!(gpu.last_frame_stats(id).unwrap().shader_input_reuses, 1);
    }
    assert!(!down(&mut rt, id, 30., 35.)?);
    assert!(down(&mut rt, id, 110., 35.)?);
    close(
        state.pointer.borrow().last().unwrap().position,
        Point::new(30., 35.),
    );
    Ok(())
}

#[test]
fn a_warp_maps_the_pointer_once_for_many_siblings_without_using_approximate_bounds() -> Result<()> {
    let state = Rc::new(Observed::default());
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let mut host = Host::new().add(CELL, Probe::new("first", &state));
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(8., 0.)));
    for i in 0..512 {
        let mut other = Probe::new("other", &state);
        if i % 2 == 0 {
            other.mode = Some(LayerCompositionMode::Normal);
        }
        host = host.add(Rect::new(120., 30., 30., 20.), other);
    }
    let map = CoordinateMap::new(
        move |_, point| {
            count.set(count.get() + 1);
            point
        },
        |_, point| point,
    );
    let (mut rt, id) = app(ShaderEffect::new(Shader::new(COPY))
        .coordinate_map(map)
        .child(host))?;
    let first = node(&rt, id, "first").0;
    calls.set(0);
    assert_eq!(rt.hit_test(id, Point::new(30., 35.))?, Some(first));
    assert_eq!(calls.get(), 1);
    assert!(state.pointer.borrow().is_empty());
    Ok(())
}

#[test]
fn rebuilding_drops_old_targets_and_mapping_state() -> Result<()> {
    let key = Signal::new(0);
    let last = Rc::new(RefCell::new(std::rc::Weak::new()));
    let current = last.clone();
    let rebuild = RebuildOnChange::key_from(key.clone(), move |n| {
        let mut probe = Probe::new("fresh", &Rc::new(Observed::default()));
        let shape = Rc::new(CELL);
        *current.borrow_mut() = Rc::downgrade(&shape);
        probe.region = Some(HitRegion::custom(CELL, move |p| shape.contains(p)));
        let dx = if n % 2 == 0 { 80. } else { 0. };
        WidgetPod::new(
            ShaderEffect::new(Shader::new(SHIFT))
                .uniform("dx", dx)
                .coordinate_map(Transform::translation(dx, 0.))
                .child(Host::new().add(CELL, probe)),
        )
    });
    let (mut rt, id) = app(rebuild)?;
    for n in 1..10 {
        let old = node(&rt, id, "fresh").0;
        let outgoing = last.borrow().clone();
        assert!(outgoing.upgrade().is_some());
        key.set(n);
        rt.render(id)?;
        assert!(outgoing.upgrade().is_none());
        let fresh = node(&rt, id, "fresh").0;
        assert_ne!(old, fresh);
        assert_eq!(rt.window_to_widget(id, old, Point::ZERO)?, None);
        let x = if n % 2 == 0 { 110. } else { 30. };
        assert_eq!(rt.hit_test(id, Point::new(x, 35.))?, Some(fresh));
        assert_ne!(rt.hit_test(id, Point::new(140. - x, 35.))?, Some(fresh));
    }
    Ok(())
}

#[test]
fn explicit_layer_at_the_root_projects_its_bounds_and_rejects_a_singular_scale() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut probe = Probe::new("root", &state);
    probe.mode = Some(LayerCompositionMode::Normal);
    state.layer.set(LayerProperties::default().with_scale(0.5));
    let (mut rt, id) = app(probe)?;
    let (wid, b) = node(&rt, id, "root");
    assert_eq!(b, Rect::new(50., 25., 100., 50.));
    assert_eq!(rt.hit_test(id, Point::new(40., 25.))?, None);
    assert_eq!(rt.hit_test(id, Point::new(80., 35.))?, Some(wid));
    assert!(down(&mut rt, id, 80., 35.)?);
    state.layer.set(LayerProperties::default().with_scale(0.));
    rt.handle_event(
        id,
        Event::Keyboard(KeyboardEvent::new("t", KeyState::Pressed)),
    )?;
    rt.render(id)?;
    assert_eq!(rt.window_to_widget(id, wid, Point::new(100., 50.))?, None);
    assert_eq!(rt.hit_test(id, Point::new(100., 50.))?, None);
    Ok(())
}

#[test]
fn explicit_output_bounds_project_virtual_accessibility_children() -> Result<()> {
    struct Virtual;
    impl Widget for Virtual {
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let mut label =
                SemanticsNode::new(WidgetId::new(u64::MAX - 1), SemanticsRole::Text, CELL);
            label.name = Some("virtual".into());
            label.parent = Some(ctx.widget_id());
            ctx.push(label);
            ctx.push(SemanticsNode::new(
                ctx.widget_id(),
                SemanticsRole::GenericContainer,
                ctx.bounds(),
            ));
        }
    }
    let map = CoordinateMap::new(|_, p| p, |_, p| p).with_output_bounds(|_, r| r.inflate(2., 1.));
    let (rt, id) = app(ShaderEffect::new(Shader::new(COPY))
        .coordinate_map(map)
        .child(Virtual))?;
    assert_eq!(node(&rt, id, "virtual").1, CELL.inflate(2., 1.));
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn retained_layers_on_both_sides_of_an_arrangement_match_the_window_pixels() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut probe = Probe::new("nested layer", &state);
    probe.mode = Some(LayerCompositionMode::Normal);
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(20., 0.)));
    let mut container = Host::new().add(CELL, probe);
    container.transform = Some(Transform::scale(0.5, 0.5));
    container.layer = Some(LayerProperties::default().with_translation(Vector::new(80., 0.)));
    let (mut rt, id) = app(Host::new().add(SCREEN, container))?;
    let (wid, b) = node(&rt, id, "nested layer");
    assert_eq!(b, Rect::new(100., 10., 20., 15.));
    assert_eq!(rt.hit_test(id, Point::new(110., 17.))?, Some(wid));
    let mut gpu = sui::WgpuRenderer::new();
    gpu.render(&rt.render(id)?.frame)?;
    let img = gpu.capture_rgba(id)?;
    let red = |x: usize| img.pixels().as_chunks::<4>().0[17 * img.width() as usize + x][0];
    assert!(
        red(110) > 220 && red(70) < 20,
        "actual red range {:?}",
        (0..200).filter(|&x| red(x) > 127).collect::<Vec<_>>()
    );
    assert!(down(&mut rt, id, 110., 17.)?);
    gpu.render(&rt.render(id)?.frame)?;
    let paints = state.paints.get();
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(60., 0.)));
    rt.handle_event(
        id,
        Event::Keyboard(KeyboardEvent::new("e", KeyState::Pressed)),
    )?;
    let moved = rt.render(id)?;
    assert_eq!(state.paints.get(), paints);
    assert_eq!(
        node(&rt, id, "nested layer").1,
        Rect::new(120., 10., 20., 15.)
    );
    assert_eq!(rt.hit_test(id, Point::new(130., 17.))?, Some(wid));
    assert_ne!(rt.hit_test(id, Point::new(110., 17.))?, Some(wid));
    gpu.render(&moved.frame)?;
    let img = gpu.capture_rgba(id)?;
    let red = |x: usize| img.pixels().as_chunks::<4>().0[17 * img.width() as usize + x][0];
    assert!(
        red(130) > 220 && red(110) < 20,
        "moved red range {:?}",
        (0..200).filter(|&x| red(x) > 127).collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn mapped_overlay_moves_and_declines_transparent_points() -> Result<()> {
    let state = Rc::new(Observed::default());
    let mut front = Probe::new("popup", &state);
    front.mode = Some(LayerCompositionMode::Overlay);
    front.region = Some(HitRegion::ellipse(CELL));
    state
        .layer
        .set(LayerProperties::default().with_translation(Vector::new(80., 0.)));
    let mut back = Probe::new("lower", &Rc::new(Observed::default()));
    back.mode = Some(LayerCompositionMode::Overlay);
    let (mut rt, id) = app(Host::new().add(SCREEN, back).add(CELL, front))?;
    for (x, y, name) in [
        (120., 35., "popup"),
        (101., 21., "lower"),
        (40., 35., "lower"),
    ] {
        let expected = node(&rt, id, name).0;
        assert_eq!(rt.hit_test(id, Point::new(x, y))?, Some(expected));
    }
    Ok(())
}

#[test]
fn a_nonmonotonic_edge_can_be_hit_beyond_the_estimated_accessible_bounds() -> Result<()> {
    // All nine sample points miss the quarter-width peak.
    let wave = |p: Point| (std::f32::consts::TAU * (p.x - CELL.x()) / CELL.width()).sin() * 30.;
    let warp = CoordinateMap::new(
        move |_, p| Point::new(p.x, p.y - wave(p)),
        move |_, p| Point::new(p.x, p.y + wave(p)),
    );
    let source = Host::new().add(CELL, Probe::new("wave", &Rc::new(Observed::default())));
    let effect = ShaderEffect::new(Shader::new(COPY))
        .coordinate_map(warp)
        .child(source);
    let (mut rt, id) = app(effect)?;
    let (wid, estimated) = node(&rt, id, "wave");
    let p = Point::new(30., 65.);
    assert!(!estimated.contains(p));
    assert_eq!(rt.hit_test(id, p)?, Some(wid));
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn nested_affine_paint_and_the_inverse_agree_even_at_a_nonzero_layer_origin() -> Result<()> {
    let mut gpu = sui::WgpuRenderer::new();
    for retained in [false, true] {
        let mut inner = Host::new().add(CELL, Probe::new("target", &Rc::new(Observed::default())));
        inner.transform = Some(Transform::translation(50., 0.));
        let mut outer = Host::new().add(SCREEN, inner);
        outer.transform = Some(Transform::scale(0.5, 0.5));
        if retained {
            outer.layer = Some(LayerProperties::default());
        }
        let container = Host::new().add(Rect::new(10., 2., 170., 88.), outer);
        let (mut rt, id) = app(container)?;
        let (wid, display) = node(&rt, id, "target");
        assert_eq!(display, Rect::new(35., 10., 20., 15.));
        assert_eq!(rt.hit_test(id, Point::new(45., 16.))?, Some(wid));
        gpu.render(&rt.render(id)?.frame)?;
        let img = gpu.capture_rgba(id)?;
        let red = |x: usize| img.pixels().as_chunks::<4>().0[16 * img.width() as usize + x][0];
        assert!(
            red(37) > 200 && red(53) > 200 && red(56) < 20,
            "retained={retained}, red range {:?}",
            (0..200).filter(|&x| red(x) > 127).collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn a_moving_layer_projects_its_child_clip_too() -> Result<()> {
    let mut gpu = sui::WgpuRenderer::new();
    let mut front = Probe::new("inner", &Rc::new(Observed::default()));
    front.mode = Some(LayerCompositionMode::Normal);
    let mut outer = Host::new().add(CELL, front);
    outer.clip = Some(Rect::new(20., 20., 20., 30.));
    outer.mask = outer.clip.map(HitRegion::rect);
    outer.layer = Some(LayerProperties::default().with_translation(Vector::new(80., 0.)));
    let (mut rt, id) = app(Host::new().add(SCREEN, outer))?;
    let (wid, _) = node(&rt, id, "inner");
    assert_eq!(rt.hit_test(id, Point::new(110., 30.))?, Some(wid));
    assert_ne!(rt.hit_test(id, Point::new(130., 30.))?, Some(wid));
    gpu.render(&rt.render(id)?.frame)?;
    let img = gpu.capture_rgba(id)?;
    let red = |x: usize| img.pixels().as_chunks::<4>().0[30 * img.width() as usize + x][0];
    assert!(
        red(110) > 220 && red(130) < 20,
        "red range {:?}",
        (0..200).filter(|&x| red(x) > 127).collect::<Vec<_>>()
    );
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn rotated_and_sheared_shapes_match_their_hit_regions_with_and_without_a_layer() -> Result<()> {
    const CLIP: Rect = Rect::new(26., 25., 27., 17.);
    struct Swatch {
        layer: bool,
        gradient: bool,
    }
    impl Widget for Swatch {
        fn hit_test_region(&self, _: Rect) -> Option<HitRegion> {
            Some(HitRegion::rect(CLIP))
        }
        fn layer_options(&self) -> LayerOptions {
            LayerOptions {
                paint_boundary: if self.layer {
                    PaintBoundaryMode::Explicit
                } else {
                    PaintBoundaryMode::Flat
                },
                ..Default::default()
            }
        }
        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.push_clip_rect(CLIP);
            if self.gradient {
                ctx.fill_bounds(Brush::LinearGradient {
                    start: CLIP.origin,
                    end: Point::new(CLIP.max_x(), CLIP.max_y()),
                    stops: vec![
                        sui::GradientStop {
                            offset: 0.,
                            color: RED,
                        },
                        sui::GradientStop {
                            offset: 1.,
                            color: Color::WHITE,
                        },
                    ],
                });
            } else {
                ctx.fill(sui::Path::rect(ctx.bounds()), RED);
            }
            ctx.pop_clip();
        }
    }
    let mut gpu = sui::WgpuRenderer::new();
    for t in [
        Transform::rotation(0.75),
        Transform::new(1., 0.5, 0.25, 1., 0., 0.),
    ] {
        for (layer, gradient) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut host = Host::new().add(CELL, Swatch { layer, gradient });
            host.transform = Some(
                Transform::translation(-40., -35.)
                    .then(t)
                    .then(Transform::translation(100., 50.)),
            );
            let (mut rt, id) = app(host)?;
            let child = rt.widget_graph(id)?.nodes[1].id;
            gpu.render(&rt.render(id)?.frame)?;
            let pixels = gpu.capture_rgba(id)?;
            for y in (15..85).step_by(2) {
                for x in (60..140).step_by(2) {
                    let p = Point::new(x as f32 + 0.5, y as f32 + 0.5);
                    let local = rt.window_to_widget(id, child, p)?.unwrap();
                    // Coverage varies at antialiased edges.
                    if CLIP.inflate(2., 2.).contains(local)
                        && !CLIP.inflate(-2., -2.).contains(local)
                    {
                        continue;
                    }
                    let hit = rt.hit_test(id, p)? == Some(child);
                    let red =
                        pixels.pixels().as_chunks::<4>().0[y * pixels.width() as usize + x][0];
                    assert_eq!(
                        hit,
                        red > 127,
                        "{p:?}, {t:?}, layer={layer}, gradient={gradient}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn mirroring_with_unchanged_bounds_repaints_the_placement() -> Result<()> {
    struct Reflect {
        child: SingleChild,
        flipped: Signal<bool>,
    }
    impl Widget for Reflect {
        fn measure(&mut self, ctx: &mut MeasureCtx, c: Constraints) -> Size {
            self.child.measure(ctx, c)
        }
        fn arrange(&mut self, ctx: &mut ArrangeCtx, b: Rect) {
            let flip = ctx.observe_with(&self.flipped, sui::InvalidationKind::Transform);
            let t = if flip {
                Transform::scale(-1., 1.).then(Transform::translation(b.width(), 0.))
            } else {
                Transform::IDENTITY
            };
            self.child.arrange_transformed(ctx, b, t);
        }
        fn paint(&self, ctx: &mut PaintCtx) {
            self.child.paint(ctx)
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.child.semantics(ctx)
        }
        fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
            self.child.visit_children(v)
        }
        fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
            self.child.visit_children_mut(v)
        }
    }
    struct Left;
    impl Widget for Left {
        fn paint(&self, ctx: &mut PaintCtx) {
            ctx.fill_rect(CELL, RED);
        }
        fn hit_test_region(&self, _: Rect) -> Option<HitRegion> {
            Some(HitRegion::rect(CELL))
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let mut n = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Button, CELL);
            n.name = Some("left".to_string());
            ctx.push(n);
        }
    }
    let flipped = Signal::new(false);
    let (mut rt, id) = app(Reflect {
        child: SingleChild::new(Left),
        flipped: flipped.clone(),
    })?;
    let mut gpu = sui::WgpuRenderer::new();
    for flip in [false, true, false] {
        flipped.set(flip);
        let out = rt.render(id)?;
        gpu.render(&out.frame)?;
        let (wid, b) = node(&rt, id, "left");
        let x = if flip { 160 } else { 40 };
        assert!(b.contains(Point::new(x as f32, 30.)));
        assert_eq!(rt.hit_test(id, Point::new(x as f32, 30.))?, Some(wid));
        let img = gpu.capture_rgba(id)?;
        assert!(img.pixels().as_chunks::<4>().0[30 * img.width() as usize + x][0] > 200);
    }
    Ok(())
}

#[test]
fn native_files_follow_hit_masks_and_report_target_local_coordinates() -> Result<()> {
    let dropped = Rc::new(Cell::new(None));
    let saved = dropped.clone();
    let target = DropTarget::new(Label::new("target")).on_file_drop(move |_, paths, p| {
        assert_eq!(paths, &[std::path::PathBuf::from("/tmp/report.pdf")]);
        saved.set(Some(p));
    });
    let mut host = Host::new().add(CELL, target);
    host.mask = Some(HitRegion::ellipse(CELL));
    let effect = ShaderEffect::new(Shader::new(SQUARE))
        .coordinate_map(square())
        .child(host);
    let (mut rt, id) = app(effect)?;
    let position = Point::new(80., 35.);
    let enter = |position| FileDragEvent::Enter {
        paths: vec!["/tmp/report.pdf".into()],
        position,
    };
    assert_eq!(
        rt.dispatch_file_drag(id, enter(Point::new(64., 20.1)))?,
        DropEffect::None
    );
    assert_eq!(
        rt.dispatch_file_drag(id, FileDragEvent::Move(position))?,
        DropEffect::Copy
    );
    assert_eq!(
        rt.dispatch_file_drag(id, FileDragEvent::Drop(position))?,
        DropEffect::Copy
    );
    // The warp maps 80 to 32. The child's arranged origin is (20, 20).
    close(dropped.get().unwrap(), Point::new(12., 15.));
    Ok(())
}

#[test]
fn hairlines_track_fractional_scrolling_without_quantizing_input() -> Result<()> {
    struct RuledPage(Rc<Cell<usize>>);
    const RULE: Rect = Rect::new(20.25, 38.25, 80.5, 20.);
    impl Widget for RuledPage {
        fn hit_test_region(&self, bounds: Rect) -> Option<HitRegion> {
            Some(HitRegion::rect(RULE.translate(bounds.origin.to_vector())))
        }

        fn measure(&mut self, _: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(200., 240.))
        }

        fn paint(&self, ctx: &mut PaintCtx) {
            self.0.set(self.0.get() + 1);
            ctx.fill_bounds(Color::WHITE);
            let rect = RULE.translate(ctx.bounds().origin.to_vector());
            sui::paint_hairline(ctx, rect, sui::HairlineEdge::Top, RED);
        }

        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let rect = RULE.translate(ctx.bounds().origin.to_vector());
            let mut n = SemanticsNode::new(ctx.widget_id(), SemanticsRole::Button, rect);
            n.name = Some("Rule".into());
            ctx.push(n);
        }
    }

    for (retain, local) in [(false, true), (true, true), (true, false)] {
        let state = ScrollState::new();
        let paints = Rc::new(Cell::new(0));
        // The snapped child is below the layer that moves on a scroll.
        let content = Stack::vertical().with_child(RuledPage(paints.clone()));
        let scroll = ScrollView::vertical(content)
            .local_content_layout(local)
            .scroll_bars(false)
            .state(state.clone());
        let (mut rt, id) = app(if retain {
            scroll.retain_content_layer()
        } else {
            scroll
        })?;
        let mut gpu = sui::WgpuRenderer::new();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            rt.handle_event(
                id,
                Event::Window(sui::WindowEvent::ScaleFactorChanged {
                    scale_factor: f64::from(scale),
                    raw_dpi: None,
                    suggested_size: Some(SCREEN.size),
                }),
            )?;
            rt.render(id)?;
            for at in [0., 1., 0.25, 1.25, 0.75, 1.0, 1.75, 3., 5.5, 1.75, 0.] {
                let y = at / scale;
                let delta = state.current_offset().y - y;
                let count = paints.get();
                let mut p = PointerEvent::new(PointerEventKind::Scroll, Point::new(41., 40.));
                p.scroll_delta = Some(ScrollDelta::Pixels(Vector::new(0., delta)));
                rt.handle_event(id, Event::Pointer(p))?;
                let output = rt.render(id)?;
                assert!((state.current_offset().y - y).abs() < 0.001);
                if retain && ((delta * scale).abs() - 1.).abs() < 0.001 {
                    assert_eq!(paints.get(), count, "whole pixel move repainted");
                }
                let (widget, logical) = node(&rt, id, "Rule");
                close(logical.origin, RULE.origin + Vector::new(0., -y));
                let at_edge = |dy| Point::new(40., logical.y() + dy);
                assert_eq!(rt.hit_test(id, at_edge(0.01))?, Some(widget));
                assert_ne!(rt.hit_test(id, at_edge(-0.01))?, Some(widget));
                gpu.render(&output.frame)?;
                let image = gpu.capture_rgba(id)?;
                let row = ((RULE.y() - y) * scale).round() as usize;
                for r in row - 1..=row + 1 {
                    let index = r * image.width() as usize + (40. * scale) as usize;
                    let pixel = image.pixels().as_chunks::<4>().0[index];
                    let expected = if r == row { [255, 0, 0, 255] } else { [255; 4] };
                    assert_eq!(
                        pixel, expected,
                        "scale={scale} offset={at} row={r} expected={row} retain={retain}"
                    );
                }
            }
        }
    }
    Ok(())
}
