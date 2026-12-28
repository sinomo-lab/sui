# Custom Widgets

[Previous: themes and resources](themes-and-resources.md) · [API guide](README.md) ·
[Next: testing and accessibility](testing-and-accessibility.md)

Compose built-in widgets first. Implement `Widget` when a component needs
custom drawing, input behavior, layout, semantics, retained layers, or direct
cooperation with the scene and text systems.

## The Widget Lifecycle

`Widget` has safe defaults, so a leaf implements only the phases it needs:

| Method | Responsibility |
| --- | --- |
| `event(&mut self, EventCtx, &Event)` | Mutate interaction state and request invalidation |
| `measure(&mut self, MeasureCtx, Constraints) -> Size` | Choose a size within parent constraints and measure children |
| `arrange(&mut self, ArrangeCtx, Rect)` | Place retained children in final bounds |
| `paint(&self, PaintCtx)` | Emit renderer-neutral scene commands |
| `semantics(&self, SemanticsCtx)` | Emit accessible roles, names, values, state, and actions |
| `accepts_focus()` | Opt into keyboard focus |
| `focus_changed(...)` | Invalidate presentation or semantics after focus changes |
| `focus_within_changed(...)` | React when focus enters or leaves the widget's subtree, such as closing a surface the user has moved on from |
| `visit_children(_mut)` | Expose retained child pods to runtime traversal |

The runtime owns phase ordering and caching. Widget methods must stay
synchronous and should not call platform or `wgpu` APIs directly.

### Reusing output and skipping offscreen paint

Since 0.9, SUI can reuse a clean widget's paint and accessibility output,
move it without another `arrange` call and skip drawing it outside the
viewport. Ordinary widgets can keep these defaults. Read the current
bounds from the callback context or `WidgetPod::bounds()` when you need
them. Observe changing data or [request invalidation](state-events-and-async.md#request-the-narrowest-correct-invalidation)
when it changes.

| When the widget needs special handling | What to implement |
| --- | --- |
| Its layout or drawing depends on its absolute window position | Return `true` from `Widget::depends_on_global_position`. A move will run arrangement again and invalidate paint and semantics. |
| Only its accessibility output depends on position | Return `SemanticsReuse::Exact` from `Widget::semantics_reuse` so a move recomputes that output. |
| A shadow or other known effect extends past its bounds | Override `Widget::can_skip_paint`. Return `true` only when the entire drawing, including the effect, misses the viewport. |
| It has unbounded drawing or needs a paint callback even outside the viewport | Return `true` from `Widget::paint_when_offscreen`. Descendants still make their own decisions. |
| A getter reads data that SUI cannot observe | Call `sui::mark_output_untracked()` in the getter during paint or semantics. To disable reuse for the widget as a whole, return `false` from `Widget::supports_output_reuse`. |

Disabling reuse does not schedule a frame or require offscreen painting.
For a scene export that needs offscreen commands, use
`ctx.with_full_paint(|ctx| child.paint(ctx))`. Rendering clips still apply.

### Drawing crisp borders

In `paint`, use `ctx.snap_rect_to_pixels(rect)` to align all four edges of a
box to the nearest physical pixel. Use the same rectangle for the fill and
inside border. For a centered path stroke, inset the path by half the stroke
width. Keep the original logical bounds for layout, text, input and semantics.

- `ctx.dpi().hairline_width()` gives the logical width of one device pixel.
  `paint_hairline` and `paint_border` use this width at every display density.
- `ctx.snap_width_to_pixels(width)` rounds a positive logical width to a
  whole number of physical pixels, with a minimum of one. For example, a
  width of 1.0 becomes two device pixels at 2×.

Snapping accounts for paint translations and leaves scaled, mirrored,
rotated or skewed geometry alone. Use `WidgetPod::arrange_transformed` for
transforms that children should see. A raw `ctx.push_transform` applies to
the drawing commands in that scope. A scroll by a fraction of a device pixel
can repaint a retained layer that used the grid. Whole-pixel scrolling can
reuse its drawing. For continuous motion use the original geometry. Layer
transforms applied after painting can still move an edge between pixels.

## Tutorial: an Accessible Toggle Pill

This complete leaf widget handles mouse/touch activation, pointer capture,
keyboard activation, assistive-technology activation, focus, paint, and
semantics.

```rust
use sui::prelude::*;
use sui::{
    KeyState, PointerButton, PointerEventKind, SemanticsAction,
    SemanticsActionRequest, SemanticsNode, SemanticsRole, ToggleState,
};

struct TogglePill {
    name: String,
    on: bool,
    pressed_pointer: Option<u64>,
}

impl TogglePill {
    fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            on: false,
            pressed_pointer: None,
        }
    }

    fn toggle(&mut self, ctx: &mut EventCtx) {
        self.on = !self.on;
        ctx.request_paint();
        ctx.request_semantics();
    }
}

impl Widget for TogglePill {
    fn event(&mut self, ctx: &mut EventCtx, event: &Event) {
        match event {
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Down
                    && pointer.button == Some(PointerButton::Primary) =>
            {
                self.pressed_pointer = Some(pointer.pointer_id);
                ctx.request_pointer_capture(pointer.pointer_id);
                ctx.request_focus();
                ctx.request_paint();
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Up
                    && self.pressed_pointer == Some(pointer.pointer_id) =>
            {
                self.pressed_pointer = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                if ctx.bounds().contains(pointer.position) {
                    self.toggle(ctx);
                } else {
                    ctx.request_paint();
                }
                ctx.set_handled();
            }
            Event::Pointer(pointer)
                if pointer.kind == PointerEventKind::Cancel
                    && self.pressed_pointer == Some(pointer.pointer_id) =>
            {
                self.pressed_pointer = None;
                ctx.release_pointer_capture(pointer.pointer_id);
                ctx.request_paint();
                ctx.set_handled();
            }
            Event::Keyboard(key)
                if ctx.is_focused()
                    && key.state == KeyState::Pressed
                    && matches!(key.key.as_str(), "Enter" | " ") =>
            {
                self.toggle(ctx);
                ctx.set_handled();
            }
            Event::Semantics(action)
                if matches!(&action.action, SemanticsActionRequest::Activate) =>
            {
                self.toggle(ctx);
                ctx.set_handled();
            }
            Event::Semantics(action)
                if matches!(&action.action, SemanticsActionRequest::Focus) =>
            {
                ctx.request_focus();
                ctx.set_handled();
            }
            Event::Semantics(action)
                if matches!(&action.action, SemanticsActionRequest::Blur) =>
            {
                ctx.clear_focus();
                ctx.set_handled();
            }
            _ => {}
        }
    }

    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(152.0, 36.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let fill = if self.on {
            Color::rgba(0.18, 0.55, 0.34, 1.0)
        } else {
            Color::rgba(0.32, 0.34, 0.38, 1.0)
        };
        let face = ctx.snap_rect_to_pixels(ctx.bounds());
        ctx.fill_rrect(face, [18.0; 4], fill);
        if ctx.is_focused() {
            let width = ctx.snap_width_to_pixels(2.0);
            ctx.stroke_rect(
                face.inflate(width, width),
                Color::rgba(0.35, 0.75, 1.0, 1.0),
                StrokeStyle::new(width),
            );
        }
        ctx.label(ctx.bounds(), self.name.clone(), Color::WHITE);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let mut node = SemanticsNode::new(
            ctx.widget_id(),
            SemanticsRole::Switch,
            ctx.bounds(),
        );
        node.name = Some(self.name.clone());
        node.state.focused = ctx.is_focused();
        node.state.checked = Some(if self.on {
            ToggleState::Checked
        } else {
            ToggleState::Unchecked
        });
        node.actions = vec![SemanticsAction::Focus, SemanticsAction::Activate];
        ctx.push(node);
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn focus_changed(&mut self, ctx: &mut EventCtx, _focused: bool) {
        ctx.request_paint();
        ctx.request_semantics();
    }
}
```

Production controls may add hover tracking, animation, disabled state, and a
callback. The important contract is already present: focus has a visible
treatment, while pointer, keyboard, and semantic activation change the same
state and emit the same invalidations.

## Measurement and Arrangement

Always return a size accepted by the parent constraints:

```rust,ignore
fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
    constraints.clamp(self.preferred_size)
}
```

A parent measures each child before arranging it. A custom container should:

1. Store children as `SingleChild`, `WidgetChildren`, or explicit `WidgetPod`
   fields.
2. Call each pod's measure helper with derived child constraints.
3. Return its own clamped aggregate size.
4. Arrange every measured child inside the final bounds.

Use `arrange_transformed` on a `WidgetPod` or `SingleChild` to move a whole
subtree with a translation, scale, rotation or other affine transform.
Pass the child's stable bounds and a transform into the parent's space.
Normal `arrange` inherits the transform. SUI applies inner transforms first,
then outer transforms, to both rendering and interaction.

`MeasureCtx::layout()` exposes text, DPI, font, and image measurement services.
Cache shaped or persistent text layout during measurement when paint will
reuse it; avoid reshaping unchanged text every frame.

A widget can also keep a text layout from one measure to the next and ask
the text system for nothing while what the layout was made from is unchanged.
Besides the widget's own text, style and width, that is the registered fonts.
The text system takes no scale factor: it lays text out in logical pixels.
For the fonts, hold a `Weak` of `ctx.layout().font_registry()` beside the
layout. The runtime gives its contexts a new registry when a font is
registered, so the kept layout is out of date once the weak reference no
longer points at the context's registry:

```rust,ignore
let fonts = ctx.layout().font_registry();
let same_fonts = std::ptr::eq(self.kept_fonts.as_ptr(), Arc::as_ptr(fonts));
if !same_fonts {
    self.kept_fonts = Arc::downgrade(fonts);
    // Lay the text out again.
}
```

After a successful font registration the runtime schedules layout, paint
and accessibility updates for every window that has completed layout. Check
the registry again during measurement, even if the text is unchanged.

### Reporting a Baseline

A row `Flex` aligned by `Alignment::Baseline` lines its children up by their
first baselines. A widget that shows text reports where its first line's
baseline lies by implementing `Widget::first_baseline`. It returns the
distance from the widget's top edge to that baseline when the widget is
arranged at `size`, for the layout its last `measure` committed, so it must
agree with where `paint` puts the text in bounds of that size:

```rust,ignore
fn first_baseline(&self, _ctx: &MeasureCtx, _size: Size) -> Option<f32> {
    // Text painted from the top of the content area.
    let first = self.layout.as_ref()?.layout().lines().first()?;
    Some(self.padding.top + first.baseline)
}
```

Text centered vertically in its bounds depends on `size`. The text helpers
report the baseline they paint at: `Paragraph::first_baseline(ctx, height,
vertical)` for a paragraph painted in a rect that tall,
`text_line_baseline(ctx, height, text, &style)` for a line painted by
`paint_text_line`, and `ElidedLine::baseline(ctx, height)` for a fitted
line. Add where the text's rect starts below the widget's top edge:

```rust,ignore
fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
    // One line painted in the bounds inset by the padding.
    let height = size.height - self.padding.top - self.padding.bottom;
    Some(self.padding.top + text_line_baseline(ctx, height, &self.text, &self.style)?)
}
```

The default, `None`, reports no baseline, and a parent aligns the widget by
its bottom edge. That suits icons, images, and other content without text.

A container asks a child with `WidgetPod::first_baseline` (or the
`SingleChild` helper), after measuring it, at the size it will arrange the
child at, and reports that baseline offset by where it places the child. A
wrapper whose child fills its bounds passes the question on unchanged:

```rust,ignore
fn first_baseline(&self, ctx: &MeasureCtx, size: Size) -> Option<f32> {
    self.child.first_baseline(ctx, size)
}
```

A container that does not answer reports no baseline even when its children
have one, so a row aligns it by its bottom edge.

## Owning Children Correctly

`WidgetChildren` provides indexed measurement and arrangement plus bulk paint
and semantics delegation. A custom container must also expose its children:

```rust,ignore
fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
    self.children.visit_children(visitor);
}

fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
    self.children.visit_children_mut(visitor);
}
```

Traversal is how the runtime finds stable identities for event routing, focus,
invalidation, retained caches, and semantics. Painting a child but omitting it
from traversal creates a visually present subtree the runtime cannot fully
address.

Use `SingleChild` for a wrapper and `WidgetChildren` for a normal fixed
collection. Use `KeyedChildren<K, T>` when collection membership or ordering
changes and existing child `WidgetPod`s must retain focus, animation,
selection, or editor state across reconciliation.
Virtualized widgets may expose only the mounted subset, but their generated
semantics still need stable IDs and correct parent relationships.

## Hit testing and coordinate spaces

SUI normally tests the arranged rectangle and visits children in reverse
paint order. A custom widget can change its own target and the area that
admits its children independently. This dial lets clicks in the corners
through to the next widget behind it.

```rust
use sui::prelude::*;

struct Dial;

impl Widget for Dial {
    fn hit_test_region(&self, bounds: Rect) -> Option<HitRegion> {
        Some(HitRegion::ellipse(bounds))
    }
}
```

- Return `false` from `hit_test_self` for a wrapper that never takes a hit
  itself. Its children can still take hits.
- Override `child_hit_test_region` to mask a whole subtree or allow children
  outside the container's box. Each ancestor can restrict admission.
  A mask affects new targets. It leaves pointer capture and keyboard focus intact.
- Other shapes include `rect`, `circle`, `rounded_rect` and
  `HitRegion::custom(bounds, predicate)`. The predicate runs only inside
  its bounds. Keep it pure. SUI snapshots these regions in the input graph.
  Use `ctx.request_hit_test()` when only the shape changes.
- Painting and input have separate clips. Apply both when, for example,
  a rounded mask hides the corners of a child editor. Use
  `WidgetPod::set_inert` to disable interaction with an entire subtree.

Pointer positions use the same logical coordinates as `ctx.bounds()`.
Subtract its origin to get offsets from the widget's top left. SUI converts
each phase of the event route into the receiving widget's space, including
captured events outside the hit region. Pixel deltas use the difference
between mapped endpoints. Wheel deltas in lines keep their units.

| What moves the pixels | How to keep input aligned |
| --- | --- |
| The parent places the child at a different location | Pass the resulting rectangle to `arrange`. |
| The parent applies an affine transform | Use `arrange_transformed(ctx, bounds, transform)` and draw the child normally. |
| The compositor translates or scales an explicit layer | SUI follows `LayerProperties` for the owner and descendants, including frames that reuse all the painted content. |
| A shader or custom paint code already moves the child | Use `arrange_mapped(ctx, bounds, map)` or [`ShaderEffect::coordinate_map`](shaders.md#match-input-to-a-warp). |

If a parent uses raw `push_transform` and `pop_transform` commands around a
child, pass that same matrix to `arrange_mapped`. Raw commands alone have
no association with a particular input target. To share a single transform
across multiple children, arrange each with `arrange_transformed` and use
`PaintCtx::with_transform` around their paints. The nested paint context
recognizes the shared transform and applies it once.

`WidgetChildren` provides `arrange_child_transformed` and
`arrange_child_mapped` for individual children. Request arrangement when
changing a map. A size change may also require measurement.

After rendering, `Runtime::hit_test` finds the topmost target without
sending an event or applying capture. `window_to_widget` and
`widget_to_window` convert points without testing containment. A missing
widget or an unavailable inverse yields `None` for input. Use these
methods for nonlinear effects, which cannot be represented by the matrix
in a widget graph snapshot.

Hit testing maps the actual pointer. For a nonlinear map, SUI estimates
axis-aligned accessibility, IME and damage rectangles from the corners,
edge midpoints and center. Supply `CoordinateMap::with_output_bounds` when
a warp has other extrema or needs a more conservative enclosure.

## Providing Values to a Subtree

A widget can provide values to every widget under it, however deep, without
handing them through each constructor on the way. `Provide` does it for any
subtree:

```rust,ignore
use sui::prelude::*;

#[derive(Clone, PartialEq)]
struct EditorTokens {
    gutter_width: f32,
}

fn editor_pane(editor: impl Widget + 'static) -> impl Widget {
    Provide::new(EditorTokens { gutter_width: 48.0 }, editor)
}
```

A widget under it reads the nearest value of a type from its context:

```rust,ignore
fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
    let gutter = ctx
        .inherited::<EditorTokens>()
        .map_or(40.0, |tokens| tokens.gutter_width);
    // ...
}
```

A value is found by its type, so give each kind of value a type of its own
rather than providing a bare `f32`. A value provided nearer the reader hides
one of the same type from further up. `Window::provide` provides a value to
a whole window, as `WindowBuilder::provide` does for a window built with the
runtime's builder.

Provide a value from a `Signal`, with `Provide::from_source` or the window's
`provide_from`, to change it later. A read in measure, arrange,
paint, or semantics follows the value: when the signal changes, the runtime
runs that pass again for the widgets that read it, and for no others. A read
in an event handler gets the value as it is.

`Provide::map` provides a value made from the value of the same type provided
above it, by a widget further up or by the window, and follows that value:

```rust,ignore
fn minimap_pane(minimap: impl Widget + 'static) -> impl Widget {
    Provide::map(
        |above: Option<&EditorTokens>| EditorTokens {
            gutter_width: above.map_or(48.0, |tokens| tokens.gutter_width) * 0.5,
        },
        minimap,
    )
}
```

The function gets `None` where nothing above provides a value. It is called
again when the value above changes and not before, so its result should depend
on that value alone. `ThemeScope::map` does this for the theme.

A custom container provides values by returning them from `Widget::provides`.
Build the `InheritedValues` once and return a clone of it. The runtime tells
one set from another by identity, and measures the subtree again when a
widget returns a different one. The values a widget provides apply to the
widget itself as well as to what is under it. `InheritedValues::with_derived`
adds a value made from the one above the widget, as `Provide::map` does.

### Reading the Theme

The theme is one of the values a widget inherits. A `ThemeScope` provides it
to a subtree and `Window::provide(theme)` to a window, and a widget reads it
from any of its contexts with `ctx.theme()`:

```rust,ignore
fn paint(&self, ctx: &mut PaintCtx) {
    let theme = ctx.theme();
    ctx.fill_bounds(theme.palette.surface);
}
```

`theme()` returns `DefaultTheme::default()` where nothing provides a theme.
Read in `paint`, the theme is followed in paint only: a change of theme
paints the widget again without measuring it. Read it in `measure` as well
when the widget's size depends on it.

A widget that lets its caller set a theme, as the built-in widgets do with
`theme` and `theme_when`, keeps a `WidgetTheme`. It holds the theme or the
reader set on the widget and falls back on the inherited theme:

```rust,ignore
pub struct Gauge {
    theme: WidgetTheme,
    value: f32,
}

impl Gauge {
    /// Draws the gauge in `theme`, in place of the theme it inherits.
    pub fn theme(mut self, theme: DefaultTheme) -> Self {
        self.theme.set(theme);
        self
    }

    pub fn theme_when(mut self, theme: impl Fn() -> DefaultTheme + 'static) -> Self {
        self.theme.set_reader(theme);
        self
    }
}

impl Widget for Gauge {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        self.theme.follow(ctx);
        let height = self.theme.get().metrics.min_height;
        constraints.clamp(Size::new(120.0, height))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        self.theme.follow(ctx);
        let palette = self.theme.get().palette;
        // ...
    }
}
```

`follow` takes the theme the context inherits, unless the widget has its
own, and `get` returns the widget's theme wherever it is needed, in methods
without a context too. Call `follow` first thing in `measure` and in `paint`.

## Painting Contract

`PaintCtx` emits a renderer-neutral `Scene`. Frequently used operations are:

- `fill`, `fill_rect`, `fill_rrect`, and bordered/shadow variants.
- `stroke` and `stroke_rect` with `StrokeStyle`.
- `draw_text_layout` or persistent-layout variants.
- `draw_image`, `draw_image_source`, and image-quad variants.
- balanced clip and transform pushes/pops.
- `draw_shader_rect` for built-in shader programs.
- `draw_custom_shader` for application WGSL, and `with_shader_effect` for
  filtering an isolated group of draw commands. See
  [Custom shaders and subtree effects](shaders.md) for the shader interface,
  validation and the `ShaderEffect` container.

For text in a rect, use the `sui-widgets` helpers rather than placing layouts
by hand:

- `paint_text_line(ctx, rect, text, &style, TextAlign::Start)` paints one line
  that never wraps, centered vertically on its capital letters.
- `paint_text(ctx, rect, text, &style, placement)` wraps text to the rect's
  width. Pass a `TextAlign` to center it vertically, or a `TextPlacement` such
  as `TextPlacement::TOP_START` for running text. Several lines are placed as a
  block and each line is aligned on its own. A block taller than the rect
  starts at its top; in a rect with room for one line, the first line sits
  where it would on its own. Use `paint_text_line` for fields that show one
  line, such as values and menu rows, so their text never wraps.
- `paint_text_line_elided(ctx, rect, text, &style, TextAlign::Start)` paints
  one line like `paint_text_line`, fitted to the rect's width: text that
  doesn't fit keeps as much of its start as fits and ends in "…", rather than
  being cut at the edge mid-glyph. A rect too narrow even for "…" shows the
  first character, clipped, so the text never vanishes silently. To fit the
  line in `measure` and know whether it was cut, build an
  `ElidedLine::new(ctx, text, &style, max_width)` and call its `paint`. Give
  accessibility the full text, not `ElidedLine::text`.
- `ElidedLine::with_elision(ctx, text, &style, max_width, Elision::PATH)`
  keeps the end of a path instead of its start: "…" and the longest end that
  fits and starts at a `/` or `\`, as in "…/assets/images". Where not even
  the last part fits, it is cut at its end too, and a line with no room for a
  character of that part shows "…" alone. `Elision::before(&[':'])` takes
  separators of your own, and `Elision::END` is what `ElidedLine::new` does.
  A shortened line runs in the direction of the whole text, so leaving out
  its start does not turn the rest around.
- `Paragraph::new(ctx, text, &style, align, max_width)` lays text out once, in
  `measure`, so `paint` draws exactly the lines whose size was reported:

```rust,ignore
fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
    self.paragraph =
        Paragraph::new(ctx, &self.text, &self.style, TextAlign::Start, constraints.max.width);
    constraints.clamp(self.paragraph.size())
}

fn paint(&self, ctx: &mut PaintCtx) {
    self.paragraph.paint(ctx, ctx.bounds(), VerticalAlign::Top);
}
```

Text laid out in a box with an infinite height starts at the top and is sized
to its lines; an infinite width does not wrap.

Built-in widgets clip labels too wide for their space, as they always have.
`SegmentedControl`, `BrowserTabBar`, and `ActionTilePaint` elide them instead
with `.text_overflow(TextOverflow::Ellipsis)`; a `SegmentedControl` set that
way also gives long labels the room short ones don't need before eliding any.
A `TextInput` takes the same option for its value, and `.elision(Elision::PATH)`
to keep the end of a path, while it does not have the focus; see
[long values in a narrow field](input-and-editing.md#long-values-in-a-narrow-field).
A `Breadcrumb` leaves out whole items with
`.overflow(BreadcrumbOverflow::CollapseStart)`; see
[a trail that fits its width](widgets-and-layout.md#a-trail-that-fits-its-width).
To size an action tile or place a control in its trailing slot, build the
`ActionTileGeometry` that `paint_action_tile` paints with:

```rust,ignore
let height = ActionTileGeometry::height(&theme, true);
let geometry = ActionTileGeometry::new(&theme, tile, true, true, style);
let show = Rect::new(
    geometry.trailing_rect.max_x() - show_size.width,
    geometry.trailing_rect.y() + (geometry.trailing_rect.height() - show_size.height) * 0.5,
    show_size.width,
    show_size.height,
);
```

Use local widget bounds and logical pixels. The platform and renderer own DPI,
surface formats, color management, and presentation. Keep clip, transform, and
text-policy stacks balanced within the widget's paint call.

`paint(&self, ...)` is intentionally non-mutating. Prepare caches during
measurement or use purpose-built interior caches only when their mutation is
an implementation detail that cannot change observable widget state.

Painting describes the current frame; it cannot invalidate. Request repaints
from event handlers, ask for an animation frame from `measure` or `event`, or
observe a signal during painting so that changing it repaints the widget.

## Semantics Are Part of the Widget

Every interactive custom widget should publish:

- The closest `SemanticsRole`.
- A durable accessible name and optional description.
- Current value, checked/selected/expanded/busy state where applicable.
- Only the actions it actually implements.
- Bounds matching the actionable visual target.

Handling pointer clicks without `SemanticsActionRequest::Activate`, or
advertising `Activate` without handling it, creates an inaccessible control.
Similarly, `accepts_focus()` should agree with the advertised focus action and
the visible focus treatment.

## Invalidation and Retained Layers

Request the narrowest work that makes a mutation observable. See the
[invalidation table](state-events-and-async.md#request-the-narrowest-correct-invalidation).

Advanced widgets can override `layer_options`, `layer_properties`, and stack
host/surface options. Use these only for explicit retained paint boundaries,
compositor transforms/effects, or overlay ordering. Ordinary widgets should
keep the defaults and emit normal scene commands.

A container animating a child's layer can keep that layer updated with
`ctx.track_motion_for(child_id, until, kind)`, and state that changes only
when a motion ends, such as content that stops taking space once it has faded
out, can ask for a single invalidation then with `ctx.track_motion_end(until,
kind)`. `WidgetPod::set_inert(true)` keeps a child painted but takes its
subtree out of hit testing, focus, and semantics, for content that is on its
way out.

`LayerProperties` presents a retained layer without repainting it: opacity,
translation, and scale around an anchor (`with_scale`, `with_scale_anchor`,
the anchor as a fraction of the layer's bounds). When they animate, override
`layer_properties_at(frame_time)` and read a `Motion` that invalidates
`Transform` or `Effect`, so each frame updates only the composited layer.
