import struct

import pytest

import sinomo_ui as sui


def start(root, size=(320, 200)):
    app = sui.App()
    app.window(sui.Window("Helpers", size=sui.Size(*size)).root(root))
    return app.start()


def test_queries_can_be_scoped_to_a_subtree():
    running = start(
        sui.row(
            [
                sui.semantic_region("Left", sui.button("Save")),
                sui.semantic_region("Right", sui.button("Save")),
            ]
        )
    )
    snapshot = running.render()
    assert len(snapshot.find(role="button", name="Save")) == 2
    right = snapshot.get_one(name="Right")
    save = snapshot.get_one(role="button", name="Save", within=right)
    assert save.id in [node.id for node in snapshot.find(within=right)]
    assert save.id not in [
        node.id for node in snapshot.find(within=snapshot.get_one(name="Left"))
    ]
    assert snapshot.find(within=save) == []


def test_role_queries_accept_any_spelling():
    running = start(sui.text_input("Name"))
    snapshot = running.render()
    for role in ("text_input", "text-input", "textInput"):
        assert snapshot.get_one(role=role).name == "Name"


def test_advance_time_and_settle_animations():
    running = start(sui.switch("Wi-Fi"))
    snapshot = running.render()
    assert running.frame_time == 0
    running.click(snapshot.get_one(role="switch"))
    elapsed = running.settle_animations()
    assert 0 < elapsed < 2
    assert running.frame_time >= elapsed
    assert running.settle_animations() == 0

    running.advance_time(0.5)
    assert running.frame_time == pytest.approx(elapsed + 0.5, abs=0.02)
    with pytest.raises(RuntimeError):
        running.advance_time(-1)


def test_motion_preference_off_finishes_transitions_immediately():
    sui.set_motion_preference("off")
    try:
        running = start(sui.switch("Wi-Fi"))
        running.click(running.render().get_one(role="switch"))
        assert running.settle_animations() == 0
    finally:
        sui.set_motion_preference(None)
    with pytest.raises(ValueError, match="unknown motion preference"):
        sui.set_motion_preference("slow")


def screenshot(running):
    """Capture PNG data, skipping where no GPU adapter is available."""
    try:
        return running.screenshot_png()
    except RuntimeError as error:
        if "failed to acquire wgpu adapter" in str(error):
            pytest.skip("no wgpu adapter is available on this machine")
        raise


def png_size(data):
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    return struct.unpack(">II", data[16:24])


def test_screenshots_render_the_window(tmp_path):
    running = start(sui.button("Capture"), size=(160, 90))
    data = screenshot(running)
    assert png_size(data) == (160, 90)

    path = tmp_path / "shots" / "window.png"
    running.save_screenshot(path)
    assert png_size(path.read_bytes()) == (160, 90)


def test_unsized_windows_are_captured_at_their_content_size():
    app = sui.App()
    app.window(sui.Window("No size").root(sui.button("Content")))
    width, height = png_size(screenshot(app.start()))
    assert 0 < width < 320 and 0 < height < 200


def test_wgsl_drawing_and_effect_keep_local_images_and_semantics():
    ink = sui.Shader.wgsl(
        "fn shade(uv: vec2f) -> vec4f { return sample_tile(uv) * vec4f(uniforms.tint, uniforms.alpha); }",
        uniforms={"tint": [1, 1, 1], "alpha": 1.0},
        textures={"tile": sui.ImageHandle.local(2)},
    )
    flip = sui.Shader.wgsl("fn shade(uv: vec2f) -> vec4f { return sample_child(uv).bgra; }")

    class Red:
        name = "Swatch"

        def measure(self, constraints):
            return constraints.clamp(sui.Size(32, 16))

        def paint(self, paint):
            paint.rgba_image(2, 1, 1, bytes([255, 0, 0, 255]))
            paint.draw_shader_rect(paint.bounds, ink)

        def semantics(self, semantics):
            semantics.node(role="button", name="Swatch")

    class Blue(Red):
        def paint(self, paint):
            # A textured reference has the same edge coverage as the effect.
            paint.draw_image(paint.bounds, paint.rgba_image(2, 1, 1, bytes([0, 0, 255, 255])))

    filtered = start(sui.shader_effect(sui.Widget(Red()), flip), size=(32, 16))
    assert len(filtered.render().find(role="button", name="Swatch")) == 1
    assert screenshot(filtered) == screenshot(start(sui.Widget(Blue()), size=(32, 16)))


def test_wgsl_errors_are_reported_before_rendering():
    source = "fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }"
    with pytest.raises(ValueError, match="WGSL"):
        sui.Shader.wgsl("invalid syntax")
    with pytest.raises(ValueError, match="finite"):
        sui.Shader.wgsl(source, {"gain": float("nan")})
    with pytest.raises(ValueError, match="one to four"):
        sui.Shader.wgsl(source, {"tint": [1, 2, 3, 4, 5]})
    with pytest.raises(ValueError, match="wgsl"):
        sui.shader_effect(sui.label("Test"), sui.Shader.hue_bar())
    local = sui.Shader.wgsl(source, textures={"tile": sui.ImageHandle.local(0)})
    with pytest.raises(ValueError, match="registered with the app"):
        sui.shader_effect(sui.label("Test"), local)


def test_shader_effect_keeps_child_state_bindings():
    source = sui.State("before")
    shader = sui.Shader.wgsl("fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }")
    running = start(sui.shader_effect(sui.button(source), shader))
    assert running.render().get_one(role="button").name == "before"
    source.set("after")
    running.drain()
    assert running.render().get_one(role="button").name == "after"


def test_mapped_widgets_route_hits_before_delivery_and_keep_child_coordinates():
    hits = []

    class Field:
        def __init__(self, name):
            self.name = name

        def measure(self, constraints):
            return constraints.clamp(sui.Size(100, 50))

        def semantics(self, semantics):
            semantics.node(role="button", name=self.name)

        def event(self, event):
            if event.kind == "pointer" and event.action == "down":
                hits.append((self.name, event.position.x))
                return True

    class Stack:
        def measure(self, constraints):
            return constraints.clamp(sui.Size(200, 50))

        def arrange(self, bounds, sizes):
            return [sui.Rect(0, 0, 200, 50), sui.Rect(10, 0, 40, 50)]

    front = (
        sui.Widget(Field("Front"))
        .with_hit_test(lambda r, p: p.x - r.x < 20)
        .transformed(sui.Transform.translation(50, 0))
    )
    stack = sui.Widget(Stack(), [sui.Widget(Field("Back")), front])
    mapped = stack.with_coordinate_map(
        lambda r, p: (p.x * p.x / r.width, p.y),
        lambda r, p: ((p.x * r.width) ** 0.5, p.y),
    )
    shader = sui.Shader.wgsl(
        "fn shade(uv: vec2f) -> vec4f { return sample_child(vec2f(uv.x * uv.x, uv.y)); }"
    )
    running = start(sui.shader_effect(mapped, shader), size=(200, 50))
    node = running.render().get_one(name="Front")
    assert node.bounds.x == pytest.approx((60 * 200) ** 0.5)
    for x in (120, 130):
        running.handle_event(sui.Event.pointer("down", sui.Point(x, 20), button="primary", buttons=1))
        running.handle_event(sui.Event.pointer("up", sui.Point(x, 20), button="primary"))
    assert [name for name, _ in hits] == ["Front", "Back"]
    assert [x for _, x in hits] == pytest.approx([22, 84.5])


def test_failed_geometry_callback_reports_error_without_activating_child(exceptions):
    presses = []

    class Field:
        def measure(self, constraints):
            return constraints.clamp(sui.Size(200, 50))

        def event(self, event):
            if event.kind == "pointer" and event.action == "down":
                presses.append(event.position)

    def broken_mask(bounds, point):
        raise ValueError("broken mask")

    field = sui.Widget(Field())
    for root in (
        field.with_hit_test(broken_mask),
        field.with_coordinate_map(lambda r, p: (float("nan"), 10), lambda r, p: (p.x, p.y)),
    ):
        running = start(root, size=(200, 50))
        running.render()
        running.handle_event(sui.Event.pointer("down", sui.Point(30, 20), button="primary", buttons=1))

    assert not presses
    assert len(exceptions) == 2
    assert str(exceptions[0]) == "broken mask"
    assert "finite" in str(exceptions[1])


def test_screenshots_follow_text_compositing_at_startup_and_after_changes():
    class Ink:
        name = "Paint"

        def measure(self, constraints):
            return constraints.clamp(sui.Size(144, 40))

        def paint(self, p):
            p.fill_bounds(sui.Color(0, 0, 0, 1))
            p.draw_text(p.bounds, "Swatch", sui.Color(1, 1, 1, 0.5), 25, 40)

    encoded = sui.RenderOptions(feathering=False, text_compositing="srgb")
    app = sui.App(render_options=encoded)
    app.window(sui.Window("Ink", size=sui.Size(144, 40)).root(sui.Widget(Ink())))
    running = app.start()
    initial = screenshot(running)
    window = running.window_handle(0)
    running.set_render_options(window, sui.RenderOptions(feathering=False))
    assert screenshot(running) != initial
    running.set_render_options(window, encoded)
    assert screenshot(running) == initial
