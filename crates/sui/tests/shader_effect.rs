//! Public APIs only. Filtering a subtree must preserve the original widgets.
use std::{cell::Cell, rc::Rc};

use sui::prelude::*;
use sui::{
    LayerCompositionMode, LayerOptions, PaintBoundaryMode, PointerEventKind, SceneCommand,
    SemanticsValue,
};

const TINT: &str = "fn shade(uv: vec2f) -> vec4f { return sample_child(uv) * uniforms.tint; }";

#[test]
fn effect_keeps_an_editable_child_live_and_preserves_ime_geometry() -> Result<()> {
    let text = Signal::new(String::new());
    let tint = Signal::new(Color::WHITE);
    let editor = TextArea::new("Terminal").bare().bind_value(text.clone());
    let effect = ShaderEffect::new(Shader::new(TINT))
        .uniform_from("tint", tint.clone())
        .child(editor);
    let mut app = App::new()
        .window(
            Window::new("Monitor")
                .initial_size(Size::new(400., 180.))
                .root(Padding::all(20., effect)),
        )
        .build()?;
    let id = app.window_ids()[0];
    let first = app.render(id)?;
    let editor = first
        .semantics
        .iter()
        .find(|n| n.name.as_deref() == Some("Terminal"))
        .unwrap();
    assert_eq!(editor.bounds.origin, Point::new(20., 20.));
    let mut down = PointerEvent::new(PointerEventKind::Down, Point::new(50., 45.));
    down.button = Some(PointerButton::Primary);
    app.handle_event(id, Event::Pointer(down))?;
    app.handle_event(id, Event::Ime(ImeEvent::CompositionStart))?;
    app.handle_event(
        id,
        Event::Ime(ImeEvent::CompositionCommit {
            text: "live input".into(),
        }),
    )?;
    let edited = app.render(id)?;
    assert_eq!(text.get(), "live input");
    let caret = edited
        .ime_composition_rect
        .expect("focused child publishes its caret");
    assert!(editor.bounds.contains(caret.origin));
    assert!(edited.semantics.iter().any(|n| n.id == editor.id
        && n.state.focused
        && n.value == Some(SemanticsValue::Text("live input".into()))));
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    {
        // Measure the edit itself. A subsequent blink may reuse the glyphs.
        let mut gpu = sui::WgpuRenderer::new();
        gpu.set_runtime_diagnostics_enabled(true);
        gpu.render(&edited.frame)?;
        let stats = gpu.last_frame_stats(id).unwrap();
        assert_eq!(stats.shader_input_renders, 1);
        assert!(stats.text_glyph_instance_count > 0);
    }
    tint.set(Color::BLACK);
    assert!(app.needs_render(id)?);
    let filtered = app.render(id)?;
    assert_eq!(filtered.semantics, edited.semantics);
    assert_eq!(filtered.ime_composition_rect, Some(caret));
    assert_ne!(filtered.frame.scene, edited.frame.scene);
    Ok(())
}

struct LayerChild {
    color: Signal<Color>,
    paints: Rc<Cell<usize>>,
}
impl Widget for LayerChild {
    fn layer_options(&self) -> LayerOptions {
        LayerOptions {
            paint_boundary: PaintBoundaryMode::Explicit,
            composition_mode: LayerCompositionMode::Normal,
        }
    }
    fn paint(&self, ctx: &mut PaintCtx) {
        self.paints.set(self.paints.get() + 1);
        ctx.fill_bounds(ctx.observe(&self.color));
    }
}

#[test]
fn retained_descendant_updates_cross_the_effect_and_leave_the_old_frame_immutable() -> Result<()> {
    let color = Signal::new(Color::BLACK);
    let paints = Rc::new(Cell::new(0));
    let child = LayerChild {
        color: color.clone(),
        paints: paints.clone(),
    };
    let effect = ShaderEffect::new(Shader::new(TINT))
        .uniform("tint", Color::WHITE)
        .child(child);
    let mut app = App::new().main_window("Layered", effect).build()?;
    let id = app.window_ids()[0];
    let first = app.render(id)?;
    let mut ids = Vec::new();
    first
        .frame
        .scene
        .visit_layers(&mut |layer| ids.push(layer.widget_id()));
    assert_eq!(ids.len(), 1);
    color.set(Color::WHITE);
    let second = app.render(id)?;
    assert_eq!(paints.get(), 2);
    for (frame, color) in [(first.frame, Color::BLACK), (second.frame, Color::WHITE)] {
        let scene = frame.scene.layer_scene(ids[0]).expect("child layer");
        assert!(matches!(
            scene.commands(),
            [SceneCommand::FillRect { brush, .. }] if *brush == sui::Brush::Solid(color)
        ));
    }
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn sibling_text_changes_do_not_evict_the_editors_texture() -> Result<()> {
    let gain = Signal::new(1_f32);
    let text = Signal::new("same child".to_owned());
    let label = Signal::new("first".to_owned());
    let shader = Shader::new(
        "fn shade(uv: vec2f) -> vec4f {let c = sample_child(uv); return vec4f(c.rgb * uniforms.gain,c.a);}",
    );
    let editor = TextArea::new("Console").bare().bind_value(text.clone());
    let effect = ShaderEffect::new(shader)
        .uniform_from("gain", gain.clone())
        .child(editor);
    let mut app = App::new()
        .window(
            Window::new("Effects")
                .initial_size(Size::new(340., 190.))
                .root(
                    Stack::vertical()
                        .with_child(effect)
                        .with_child(Label::new("").text_from(label.clone())),
                ),
        )
        .build()?;
    let mut gpu = sui::WgpuRenderer::new();
    let id = app.window_ids()[0];
    for step in 0..3 {
        if step == 1 {
            gain.set(0.5);
            label.set("other".into());
        } else if step == 2 {
            text.set("new input".into());
        }
        gpu.render(&app.render(id)?.frame)?;
        let stats = gpu.last_frame_stats(id).unwrap();
        assert_eq!(stats.shader_input_renders, usize::from(step != 1));
        assert_eq!(stats.shader_input_reuses, usize::from(step == 1));
        assert_eq!(stats.queue_submit_count, 1);
    }
    Ok(())
}

#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[test]
fn switching_a_texture_binding_preserves_the_input_and_program() -> Result<()> {
    let mut builder = App::new();
    let red = builder.resources().rgba_image(1, 1, [255, 0, 0, 255])?;
    let blue = builder.resources().rgba_image(1, 1, [0, 0, 255, 255])?;
    let texture = Signal::new(red);
    let shader =
        Shader::new("fn shade(uv:vec2f)->vec4f {return sample_light(uv) * sample_child(uv);}");
    let effect = ShaderEffect::new(shader)
        .texture_from("light", texture.clone())
        .child(Background::new(
            Color::WHITE,
            SizedBox::new().width(24.).height(24.),
        ));
    let mut app = builder
        .window(
            Window::new("Lights")
                .initial_size(Size::new(24., 24.))
                .root(effect),
        )
        .build()?;
    let id = app.window_ids()[0];
    let mut gpu = sui::WgpuRenderer::new();
    for (handle, want) in [(red, [255, 0, 0, 255]), (blue, [0, 0, 255, 255])] {
        texture.set(handle);
        gpu.render(&app.render(id)?.frame)?;
        let img = gpu.capture_rgba(id)?;
        let pixel = &img.pixels().as_chunks::<4>().0[12 * 24 + 12];
        assert_eq!(*pixel, want);
    }
    let stats = gpu.last_frame_stats(id).unwrap();
    assert_eq!(stats.pipeline_create_count, 0);
    assert_eq!(stats.shader_input_reuses, 1);
    Ok(())
}
