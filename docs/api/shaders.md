# Custom shaders and subtree effects

[API guide](README.md) · [Custom widgets](custom-widgets.md) · [CRT example](../../crates/sui/examples/crt_monitor/mod.rs)

Applications can draw a procedural rectangle or filter a live widget
subtree with the same WGSL function. SUI manages the device, texture lifetime,
clipping, draw order, and output color conversion. Rust uses the `wgpu`
feature (enabled by default) to render these commands. For `Shader.wgsl`,
see the [Python](../../crates/sui-python/README.md#custom-wgsl-and-shadereffect)
and [JavaScript](../../crates/sui-js/README.md#custom-wgsl-and-shadereffect)
examples.

## Draw a rectangle

Define a function named `shade` that takes local UV coordinates and returns a
color. For example, this widget draws a grid of vertical intensity bands.

```rust
use sui::prelude::*;

struct Grille(Shader);

impl Widget for Grille {
    fn paint(&self, ctx: &mut PaintCtx) {
        ctx.draw_custom_shader(ctx.bounds(), self.0.clone());
    }
}

fn grille() -> Grille {
    Grille(Shader::new(r#"
        fn shade(uv: vec2f) -> vec4f {
            let x = uv.x * uniforms.size.x;
            let band = 0.5 + 0.5 * cos(x * 6.283185 / uniforms.period);
            return vec4f(vec3f(band), 1.0);
        }
    "#).uniform("period", 8.0))
}
```

Direct draws use the current render pass. The origin is the top left of the
unclipped rectangle. After an ancestor clips or transforms it, each visible
point still has its original UV. Use `PaintCtx::draw_shader_rect` for the
existing built-in `WidgetShader` programs.

## Filter a live child

`ShaderEffect` arranges its child normally and filters the resulting pixels.
Here a signal changes the brightness of an editable field. Call
`gain.set(0.5)` to halve its linear intensity.

```rust
use sui::prelude::*;

fn display(gain: Signal<f32>) -> ShaderEffect {
    let shader = Shader::new(r#"
        fn shade(uv: vec2f) -> vec4f {
            let c = sample_child(uv);
            return vec4f(c.rgb * uniforms.gain, c.a);
        }
    "#);
    ShaderEffect::new(shader)
        .uniform_from("gain", gain)
        .child(TextArea::new("Terminal").bare())
}
```

A custom container can use
`ctx.with_shader_effect(rect, shader, |ctx| child.paint(ctx))` to filter
specific drawing commands. Draw the bezel and buttons outside this scope
to leave them unaffected. The child keeps its focus, selection and
accessibility nodes. By default, pointer events still use the original
layout coordinates. Color filters, glow and scanlines need no input code.

Both the input and output are confined to the effect rectangle. Put padding
**inside** the effect to leave room for glow. The outer clip applies after
filtering, so a visible pixel can sample a different part of the child.
Nested effects run from the innermost input outward. Each samples its own
subtree, without access to the backdrop, surrounding widgets, or past frames.

## Match input to a warp

If a shader moves the image, give SUI the same function you pass to
`sample_child` and its inverse. For example, mirroring is its own inverse.

```rust
use sui::prelude::*;

fn mirrored_screen() -> ShaderEffect {
    let shader = Shader::new(r#"
        fn shade(uv: vec2f) -> vec4f {
            return sample_child(vec2f(1.0 - uv.x, uv.y));
        }
    "#);
    let flip = |p: Point| Point::new(1.0 - p.x, p.y);
    ShaderEffect::new(shader)
        .coordinate_map(CoordinateMap::from_uv(flip, flip))
        .child(TextArea::new("Terminal").bare())
}
```

- The first function maps a displayed point to the source under it. SUI
  uses it for hit testing, cursor selection, pointer capture and drags.
- The second projects source points back to the display for accessibility,
  drag origins and the IME caret. `from_uv` uses a top-left origin with
  `(1, 1)` at the bottom right. Captured drags can go outside that range.
- For logical points use `CoordinateMap::new`. Each callback receives the
  arranged rectangle and a point. For a shader that already shifts the
  image 12 points right, use `.coordinate_map(Transform::translation(12., 0.))`.
  SUI calculates the inverse. Neither form moves the pixels again.
- Use `.input_region(|r| HitRegion::rounded_rect(r, 36.))` to reject the
  corners of a rounded screen before mapping. Keep the matching clip in
  paint. Transparent pixels do not automatically pass through.

For animated geometry, use `coordinate_map_with` and `ctx.observe` on the
signal driving the shader uniform. The [CRT example](../../crates/sui/examples/crt_monitor/mod.rs)
uses the central texture sample for pointer positions and solves the inverse
radial distortion for the caret. A blur can sample several locations, so
the application chooses which one should receive input.

A custom container that draws the effect itself can
[set a map on each child](custom-widgets.md#hit-testing-and-coordinate-spaces).
Nested maps compose automatically.

## Shader interface

| WGSL | Meaning |
| --- | --- |
| `fn shade(uv: vec2f) -> vec4f` | Return straight (unpremultiplied) linear sRGB and alpha. SUI applies opacity, blending and the target's color policy. |
| `uniforms.size` | Logical width and height of the rectangle, in points. |
| `uniforms.resolution` | Size at the current window pixel density, before outer presentation transforms. |
| `uniforms.name` | A named value supplied by the application. |
| `sample_child(uv)` | The rendered subtree in straight linear color, with linear filtering and clamp-to-edge sampling. A direct draw returns transparent black. |
| `sample_logo(uv)` | A registered image supplied with `.texture("logo", image_handle)`. Sampling is linear and coordinates clamp to the edge. |

Use `.uniform(name, value)` on a shader or an effect. A Rust `f32` maps to
`f32`, arrays of two to four floats map to `vec2f`, `vec3f` and `vec4f`, and
`Color` maps to a linear-sRGB `vec4f`. `Shader::set_uniform` updates a value
in place while preserving any previously emitted scene. Setting a name
again replaces its value. Changing a binding's type changes the program
layout. Keep names, types and order stable during animation.

For animation, drive `uniform_from` with a signal, or read the clock and
request animation frames from a custom widget. A shader does not schedule
ticks on its own. For images, use the same handles as
[ordinary and external images](themes-and-resources.md#runtime-generated-and-external-images).
Use `texture_from` to observe a changing handle on a widget. Each handle must
be registered for the frame. An external texture's producer
must arrange a redraw when its pixels change.

## Validation and cost

Use trusted, application-supplied WGSL. SUI provides the vertex and fragment
entry points and all resource bindings. Supply ordinary helper functions,
constants, and `shade`. WGSL validation checks syntax and types, but it cannot
bound the cost of a shader or guarantee that a loop terminates.

- `WgpuRenderer::validate_shader(&shader)?` checks the program without a GPU.
  The renderer validates new programs automatically and returns a render
  error for invalid WGSL, missing textures, or invalid bindings.
- Use up to 64 KiB of WGSL, 32 finite numeric uniforms, and four named
  textures. Binding names start with an ASCII letter and contain up to
  64 ASCII letters, digits or underscores. Reserve `size`, `resolution` and `child`.
  The input names must be valid WGSL identifiers.
- Each effect adds an RGBA16Float texture (eight bytes per pixel). Limit
  the effect area on mobile. Effects can nest up to eight levels and must
  fit the adapter's maximum 2D texture dimensions.
- A changed child adds a rendering pass before its parent in the same frame
  submission. Tuning a uniform can reuse the child texture. SUI checks the
  scene, dimensions, text and image resources before reuse. Subtrees that
  sample mutable external textures are rendered again when drawn.
- `WgpuRenderer::last_frame_stats` reports `custom_shader_draws`,
  `shader_input_renders`, and `shader_input_reuses`. Consecutive identical
  procedural quads can share a draw. A fully reused frame needs no shader
  pass.

Open **CRT monitor** in the demo app or run the
[standalone example](../../crates/sui/examples/crt.rs) with
`cargo run -p sinomo-ui --example crt --release`. The screen samples an
ordinary `TextArea` for curvature, glow, and scanlines. **SCAN** toggles the
effect, **CLEAR** empties the editor, and **RESET** restores the sample text.
The buffer is editable. The example does not run a terminal emulator.
