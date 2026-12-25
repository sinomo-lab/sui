use super::*;
use sui_runtime::HitRegion;

#[test]
fn custom_widget_shape_rejects_a_corner_before_graph_selection() -> sui_core::Result<()> {
    struct Circle;
    impl Widget for Circle {
        fn hit_test_region(&self, bounds: Rect) -> Option<sui_runtime::HitRegion> {
            Some(sui_runtime::HitRegion::ellipse(bounds))
        }
    }
    let state = NodeGraphState::<(), ()>::new(
        vec![
            Node::new("dot", Point::new(50., 50.), ())
                .kind("circle")
                .size(Size::new(100., 100.)),
        ],
        vec![],
    )
    .unwrap();
    let graph = NodeGraph::new("Graph", state.clone()).node_type("circle", |_, _| Circle);
    let (mut runtime, window) = build_runtime_with_graph(graph);
    runtime.render(window)?;
    let corner = Point::new(51., 51.);
    let center = Point::new(100., 100.);
    let root = runtime.widget_graph(window)?.root;
    assert_eq!(runtime.hit_test(window, corner)?, Some(root));
    assert_ne!(runtime.hit_test(window, center)?, Some(root));
    for p in [corner, center] {
        runtime.handle_event(window, primary_pointer(PointerEventKind::Down, p, true))?;
        runtime.handle_event(window, primary_pointer(PointerEventKind::Up, p, false))?;
        assert_eq!(
            state.node(&NodeId::from("dot")).unwrap().selected,
            p == center
        );
    }
    Ok(())
}

#[test]
fn screen_space_node_can_be_dragged_from_outside_its_model_bounds() -> sui_core::Result<()> {
    let state = NodeGraphState::<(), ()>::new(
        vec![
            Node::new("fixed", Point::new(50., 50.), ())
                .kind("fixed")
                .size(Size::new(100., 100.)),
        ],
        vec![],
    )
    .unwrap();
    state.set_viewport(Viewport::new(0., 0., 0.5));
    let graph = NodeGraph::new("Graph", state.clone())
        .node_type("fixed", |_, node| RetainedTestNode { node })
        .node_zoom_behavior("fixed", CanvasZoomBehavior::ScreenSpace);
    let (mut runtime, window) = build_runtime_with_graph(graph);
    runtime.render(window)?;
    let from = Point::new(95., 75.);
    let to = from + Vector::new(20., 10.);
    runtime.handle_event(window, primary_pointer(PointerEventKind::Down, from, true))?;
    runtime.handle_event(window, primary_pointer(PointerEventKind::Move, to, true))?;
    runtime.handle_event(window, primary_pointer(PointerEventKind::Up, to, false))?;
    assert_eq!(
        state.node(&NodeId::from("fixed")).unwrap().position,
        Point::new(90., 70.)
    );
    Ok(())
}

#[test]
fn masked_retained_controls_use_paint_order_and_pass_through_corners() -> sui_core::Result<()> {
    // Deliberately insert the front node first.
    let nodes = vec![
        Node::new("top", Point::new(60., 60.), ())
            .size(Size::new(120., 120.))
            .kind("round")
            .z_index(2),
        Node::new("bottom", Point::new(60., 60.), ())
            .size(Size::new(120., 120.))
            .kind("back"),
    ];
    let state = NodeGraphState::<(), ()>::new(nodes, vec![]).unwrap();
    let top = Rc::new(Cell::new(0));
    let bottom = Rc::new(Cell::new(0));
    let a = top.clone();
    let b = bottom.clone();
    let graph = NodeGraph::new("Graph", state.clone())
        .node_type("round", move |_, _| InteractiveTestNode {
            presses: a.clone(),
        })
        .node_hit_region("round", |_, r| HitRegion::ellipse(r))
        .node_type("back", move |_, _| InteractiveTestNode {
            presses: b.clone(),
        });
    let center = Point::new(120., 120.);
    let corner = Point::new(63., 63.);
    let bounds = Rect::new(0., 0., 640., 480.);
    assert_eq!(
        graph.hit_test(bounds, center),
        NodeGraphHit::Node(NodeId::new("top"))
    );
    assert_eq!(
        graph.hit_test(bounds, corner),
        NodeGraphHit::Node(NodeId::new("bottom"))
    );
    let (mut rt, id) = build_runtime_with_graph(graph);
    rt.render(id)?;
    for point in [center, corner] {
        rt.handle_event(id, primary_pointer(PointerEventKind::Down, point, true))?;
        rt.handle_event(id, primary_pointer(PointerEventKind::Up, point, false))?;
    }
    assert_eq!((top.get(), bottom.get()), (1, 1));
    assert!(state.graph().selected_node_ids().is_empty());
    Ok(())
}

fn fixed_graph(state: &NodeGraphState<(), ()>) -> NodeGraph<(), ()> {
    NodeGraph::new("Graph", state.clone())
        .node_type("fixed", |_, node| RetainedTestNode { node })
        .node_zoom_behavior("fixed", CanvasZoomBehavior::ScreenSpace)
}

fn fixed_state(nodes: Vec<Node<()>>, edges: Vec<Edge<()>>) -> NodeGraphState<(), ()> {
    let state = NodeGraphState::new(nodes, edges).unwrap();
    state.set_viewport(Viewport::new(0., 0., 0.5));
    state
}

fn fixed(id: &str, x: f32) -> Node<()> {
    Node::new(id, Point::new(x, 100.), ())
        .size(Size::new(100., 100.))
        .kind("fixed")
}

#[test]
fn fixed_nodes_pick_paint_and_announce_the_same_ports_and_edge() -> sui_core::Result<()> {
    let state = fixed_state(
        vec![
            fixed("a", 100.).handles([Handle::source("out", HandlePosition::Right)]),
            fixed("b", 600.).handles([Handle::target("in", HandlePosition::Left)]),
        ],
        vec![Edge::new("ab", "a", "b", ()).kind(EdgeKind::Straight)],
    );
    let source = Point::new(150., 100.);
    let target = Point::new(300., 100.);
    let midpoint = Point::new(225., 100.);
    let bounds = Rect::new(0., 0., 800., 600.);
    let drawn = Rc::new(Cell::new(None));
    let output = drawn.clone();
    let surface = fixed_graph(&state)
        .edge_painter(move |_, _, edge| {
            output.set(Some((edge.source, edge.target, edge.midpoint)));
        })
        .into_surface();
    assert_eq!(
        surface.hit_test(bounds, source),
        NodeGraphHit::Handle {
            node: NodeId::new("a"),
            handle: HandleId::new("out"),
            kind: HandleKind::Source
        }
    );
    assert_eq!(
        surface.hit_test(bounds, midpoint),
        NodeGraphHit::Edge(EdgeId::new("ab"))
    );
    assert_eq!(
        surface.hit_test(bounds, Point::new(225., 75.)),
        NodeGraphHit::Pane
    );
    let (mut rt, id) = build_runtime_with_widget(surface);
    let frame = rt.render(id)?;
    assert_eq!(drawn.get(), Some((source, target, midpoint)));
    for (name, p) in [("out", source), ("in", target)] {
        let handle = frame
            .semantics
            .iter()
            .find(|n| n.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(center(handle.bounds), p);
    }
    let owner = frame
        .semantics
        .iter()
        .find(|n| n.role == SemanticsRole::GenericContainer && n.name.as_deref() == Some("a"))
        .unwrap();
    assert_eq!(owner.bounds, Rect::new(50., 50., 100., 100.));
    Ok(())
}

#[test]
fn connection_snaps_to_the_displayed_port_and_respects_body_masks() -> sui_core::Result<()> {
    let start = Point::new(150., 100.);
    let end = Point::new(300., 100.);
    for masked in [true, false] {
        let state = fixed_state(
            vec![
                fixed("a", 100.),
                fixed("b", 600.),
                Node::new("cover", Point::new(590., 190.), ())
                    .size(Size::new(100., 100.))
                    .kind("cover")
                    .handles([])
                    .z_index(5),
            ],
            vec![],
        );
        let graph = if masked {
            fixed_graph(&state).node_hit_region("cover", |_, b| HitRegion::ellipse(b))
        } else {
            fixed_graph(&state)
        };
        let hit = graph.hit_test(Rect::new(0., 0., 800., 600.), end);
        assert_eq!(matches!(hit, NodeGraphHit::Handle { .. }), masked);
        let (mut rt, id) = build_runtime_with_graph(graph);
        rt.render(id)?;
        drag(&mut rt, id, start, end)?;
        assert_eq!(state.graph().edges.len(), usize::from(masked));
    }
    Ok(())
}

#[test]
fn fixed_node_resize_keeps_the_opposite_grip_still() -> sui_core::Result<()> {
    for (start_x, expected_left, expected_width) in [(50., 60., 90.), (150., 50., 110.)] {
        let mut node = fixed("a", 100.).resizable(true);
        node.selected = true;
        let state = fixed_state(vec![node], vec![]);
        let (mut rt, id) = build_runtime_with_graph(fixed_graph(&state));
        rt.render(id)?;
        drag(
            &mut rt,
            id,
            Point::new(start_x, 100.),
            Point::new(start_x + 10., 100.),
        )?;
        let frame = rt.render(id)?;
        let owner = frame
            .semantics
            .iter()
            .find(|n| n.role == SemanticsRole::GenericContainer && n.name.as_deref() == Some("a"))
            .unwrap();
        assert_eq!(
            owner.bounds,
            Rect::new(expected_left, 50., expected_width, 100.)
        );
    }
    Ok(())
}

#[test]
fn transformed_nodes_are_culled_and_picked_in_their_displayed_location() -> sui_core::Result<()> {
    let state = NodeGraphState::<(), ()>::new(
        vec![
            Node::new("tilted", Point::new(5000., 100.), ())
                .size(Size::new(120., 80.))
                .kind("tilted")
                .handles([]),
        ],
        vec![],
    )
    .unwrap();
    let transform = sui_core::Transform::new(1., 0., 0.5, 1., -4910., 20.);
    let graph = NodeGraph::new("Graph", state)
        .node_type("tilted", |_, node| RetainedTestNode { node })
        .node_zoom_behavior("tilted", CanvasZoomBehavior::custom(move |_| transform));
    let bounds = Rect::new(0., 0., 800., 600.);
    let inside = transform.transform_point(Point::new(5060., 140.));
    let corner = Point::new(141., 199.);
    assert_eq!(
        graph.hit_test(bounds, inside),
        NodeGraphHit::Node(NodeId::new("tilted"))
    );
    assert_eq!(graph.hit_test(bounds, corner), NodeGraphHit::Pane);
    let (mut rt, id) = build_runtime_with_graph(graph);
    let frame = rt.render(id)?;
    let rect = Rect::new(140., 120., 160., 80.);
    assert!(rect.contains(corner));
    let displayed = |nodes: &[SemanticsNode]| {
        nodes
            .iter()
            .filter(|n| n.name.as_deref() == Some("tilted"))
            .map(|n| n.bounds)
            .collect::<Vec<_>>()
    };
    assert_eq!(displayed(&frame.semantics), [rect; 2]);
    let root = rt.widget_graph(id)?.root;
    assert_ne!(rt.hit_test(id, inside)?, Some(root));
    assert_eq!(rt.hit_test(id, corner)?, Some(root));
    let delta = Vector::new(40., 20.);
    drag(&mut rt, id, inside, inside + delta)?;
    assert_eq!(
        displayed(&rt.render(id)?.semantics),
        [rect.translate(delta); 2]
    );
    Ok(())
}

#[test]
fn hover_context_menu_and_selection_update_with_the_view_and_shape() -> sui_core::Result<()> {
    let state = fixed_state(vec![fixed("a", 100.).handles([])], vec![]);
    let events = Rc::new(RefCell::new(Vec::new()));
    let menus = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let menu = menus.clone();
    let graph = fixed_graph(&state)
        .node_hit_region("fixed", |node, r| {
            if node.label == "square" {
                HitRegion::rect(r)
            } else {
                HitRegion::ellipse(r)
            }
        })
        .on_change(move |event| log.borrow_mut().push(event))
        .on_context_menu(move |_, hit, point| menu.borrow_mut().push((hit, point)));
    let (mut rt, id) = build_runtime_with_graph(graph);
    rt.render(id)?;
    let middle = Point::new(130., 100.);
    rt.handle_event(id, primary_pointer(PointerEventKind::Move, middle, false))?;
    let node = NodeId::new("a");
    assert!(
        events
            .borrow()
            .contains(&NodeGraphEvent::NodeEntered(node.clone()))
    );
    state.set_viewport(Viewport::new(160., 30., 2.));
    rt.render(id)?;
    rt.handle_event(id, primary_pointer(PointerEventKind::Move, middle, false))?;
    assert!(
        events
            .borrow()
            .contains(&NodeGraphEvent::NodeLeft(node.clone()))
    );
    let corner = Point::new(363., 233.);
    let root = rt.widget_graph(id)?.root;
    assert_eq!(rt.hit_test(id, corner)?, Some(root));
    state
        .update_node(&node, |n| n.label = "square".into())
        .unwrap();
    rt.render(id)?;
    assert_ne!(rt.hit_test(id, corner)?, Some(root));
    rt.handle_event(id, secondary_pointer(PointerEventKind::Down, corner, true))?;
    rt.handle_event(id, secondary_pointer(PointerEventKind::Up, corner, false))?;
    assert_eq!(
        menus.borrow().as_slice(),
        [(NodeGraphHit::Node(node.clone()), corner)]
    );
    assert!(state.node(&node).unwrap().selected);
    Ok(())
}

#[test]
fn model_only_picker_and_per_view_region_stay_independent() {
    let state = NodeGraphState::<(), ()>::new(vec![fixed("a", 100.).handles([])], vec![]).unwrap();
    let graph = NodeGraph::new("Graph", state.clone()).node_types(
        NodeWidgetRegistry::new().with_hit_region("fixed", |_, r| {
            HitRegion::custom(r.inflate(20., 20.), move |point| point.x < r.x() + 20.)
        }),
    );
    let b = Rect::new(40., 30., 400., 300.);
    let model = Point::new(190., 180.);
    let outside = Point::new(124., 180.);
    assert_eq!(graph.hit_test(b, model), NodeGraphHit::Pane);
    assert_eq!(
        graph.hit_test(b, outside),
        NodeGraphHit::Node(NodeId::new("a"))
    );
    assert_eq!(
        node_graph_hit_test(&state.snapshot(), b, model),
        NodeGraphHit::Node(NodeId::new("a"))
    );
    assert_eq!(
        node_graph_hit_test(&state.snapshot(), b, outside),
        NodeGraphHit::Pane
    );
}

#[test]
fn marquee_selects_the_displayed_size_of_a_fixed_node() -> sui_core::Result<()> {
    let state = fixed_state(vec![fixed("a", 100.).handles([])], vec![]);
    let graph = fixed_graph(&state).config(NodeGraphConfig {
        selection_on_drag: true,
        selection_mode: SelectionMode::Partial,
        ..Default::default()
    });
    let (mut rt, id) = build_runtime_with_graph(graph);
    rt.render(id)?;
    drag(&mut rt, id, Point::new(170., 150.), Point::new(135., 130.))?;
    assert!(state.node(&NodeId::new("a")).unwrap().selected);
    Ok(())
}

#[test]
fn repeated_surface_queries_resolve_shapes_once_per_view() {
    let state = fixed_state(vec![fixed("a", 100.).handles([])], vec![]);
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let graph = fixed_graph(&state)
        .node_hit_region("fixed", move |_, r| {
            count.set(count.get() + 1);
            HitRegion::ellipse(r)
        })
        .into_surface();
    let b = Rect::new(0., 0., 800., 600.);
    let p = Point::new(100., 100.);
    for _ in 0..20 {
        assert_eq!(graph.hit_test(b, p), NodeGraphHit::Node(NodeId::new("a")));
    }
    assert_eq!(calls.get(), 1);
    state.set_viewport(Viewport::new(150., 0., 1.));
    assert_eq!(graph.hit_test(b, p), NodeGraphHit::Pane);
    assert_eq!(calls.get(), 2);
    let moved = b.translate(Vector::new(15., 0.));
    let corner = Point::new(266., 101.);
    assert_eq!(graph.hit_test(moved, corner), NodeGraphHit::Pane);
    assert_eq!(calls.get(), 3);
    let square = graph.node_hit_region("fixed", |_, r| HitRegion::rect(r));
    assert_eq!(
        square.hit_test(moved, corner),
        NodeGraphHit::Node(NodeId::new("a"))
    );
}

#[test]
fn mounted_widget_can_extend_the_node_target_beyond_its_body() -> sui_core::Result<()> {
    struct Padded;
    impl Widget for Padded {
        fn hit_test_region(&self, bounds: Rect) -> Option<HitRegion> {
            Some(HitRegion::rect(bounds.inflate(30., 30.)))
        }
    }
    let state =
        NodeGraphState::<(), ()>::new(vec![fixed("touch", 100.).handles([])], vec![]).unwrap();
    let graph = NodeGraph::new("Graph", state.clone()).node_type("fixed", |_, _| Padded);
    let (mut rt, id) = build_runtime_with_graph(graph);
    rt.render(id)?;
    let point = Point::new(78., 150.);
    assert_ne!(rt.hit_test(id, point)?, Some(rt.widget_graph(id)?.root));
    rt.handle_event(id, primary_pointer(PointerEventKind::Down, point, true))?;
    assert!(state.node(&NodeId::new("touch")).unwrap().selected);
    rt.handle_event(id, primary_pointer(PointerEventKind::Up, point, false))?;
    // The culled widget has zero layout bounds. Inflating those must not
    // leave a phantom touch target at the graph origin.
    state.set_viewport(Viewport::new(-5000., 0., 1.));
    rt.render(id)?;
    let root = rt.widget_graph(id)?.root;
    assert_eq!(rt.hit_test(id, Point::new(12., 12.))?, Some(root));
    state.set_viewport(Viewport::default());
    rt.render(id)?;
    assert_ne!(rt.hit_test(id, point)?, Some(root));
    Ok(())
}

#[test]
fn moving_the_graph_keeps_the_owner_and_control_in_the_same_space() -> sui_core::Result<()> {
    struct MovingGraph {
        graph: sui_runtime::SingleChild,
        x: sui_reactive::Signal<f32>,
    }
    impl Widget for MovingGraph {
        fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            self.graph
                .measure(ctx, Constraints::tight(Size::new(400., 300.)));
            constraints.clamp(Size::new(720., 480.))
        }
        fn arrange(&mut self, ctx: &mut ArrangeCtx, _: Rect) {
            let x = ctx.observe_with(&self.x, InvalidationKind::Arrange);
            self.graph.arrange(ctx, Rect::new(x, 40., 400., 300.));
        }
        fn paint(&self, ctx: &mut PaintCtx) {
            self.graph.paint(ctx)
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            self.graph.semantics(ctx)
        }
        fn visit_children(&self, v: &mut dyn WidgetPodVisitor) {
            self.graph.visit_children(v)
        }
        fn visit_children_mut(&mut self, v: &mut dyn WidgetPodMutVisitor) {
            self.graph.visit_children_mut(v)
        }
    }
    let state = fixed_state(vec![fixed("a", 100.).handles([])], vec![]);
    let x = sui_reactive::Signal::new(20.);
    let (mut rt, id) = build_runtime_with_widget(MovingGraph {
        graph: sui_runtime::SingleChild::new(fixed_graph(&state)),
        x: x.clone(),
    });
    rt.render(id)?;
    x.set(170.);
    let after = rt.render(id)?;
    let positions = after
        .semantics
        .iter()
        .filter(|n| n.name.as_deref() == Some("a"))
        .map(|n| n.bounds)
        .collect::<Vec<_>>();
    assert_eq!(positions, [Rect::new(220., 90., 100., 100.); 2]);
    let p = Point::new(290., 120.);
    rt.handle_event(id, primary_pointer(PointerEventKind::Down, p, true))?;
    assert!(state.node(&NodeId::new("a")).unwrap().selected);
    Ok(())
}
