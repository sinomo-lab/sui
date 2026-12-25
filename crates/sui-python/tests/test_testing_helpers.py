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
