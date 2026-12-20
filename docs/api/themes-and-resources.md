# Themes and Resources

[Previous: state and events](state-events-and-async.md) · [API guide](README.md) ·
[Next: custom widgets](custom-widgets.md)

SUI separates built-in widget styling from application-owned resource data.
`DefaultTheme` is the concrete token set consumed by built-in widgets;
`ResourceRegistry` turns font and image data into stable handles before the
runtime starts.

## Built-in Themes

SUI provides a branded preset, a neutral professional preset, three branded
color schemes, a true-black alias, and three contextual control sizes:

```rust
use sui::prelude::*;

let sui = DefaultTheme::sui();
let neutral_light = DefaultTheme::neutral();
let neutral_dark = DefaultTheme::neutral_dark();
let light = DefaultTheme::light();
let dark = DefaultTheme::dark();
let high_contrast = DefaultTheme::high_contrast();
let oled = DefaultTheme::void();

let compact = dark.with_size(ControlSize::Small);
let standard = dark.with_size(ControlSize::Medium);
let touch = dark.with_size(ControlSize::Large);

assert!(compact.metrics.min_height <= standard.metrics.min_height);
assert!(standard.metrics.min_height <= touch.metrics.min_height);
```

`sui()` is the explicit name for the default branded light preset and is
equivalent to `light()`. The presets share one visual language: pure surfaces
and vibrant decoration.

| Preset | Surfaces | Primary |
| --- | --- | --- |
| `light()` | Pure white and gray | SUI azure `#1762F4` |
| `dark()` | Dark, with a faint constant blue tint | SUI azure `#1762F4` |
| `void()` | True black; panels separated by borders | SUI azure `#1762F4` |
| `neutral()` | Same as `light()` | Near-black |
| `neutral_dark()` | Untinted twin of `dark()` | Near-white |

Every preset keeps the same semantic status colors and the nine-hue
decorative palette. `void()` is the true-black/OLED alias for
`high_contrast()`. Built-in presets are derived once and cached, so calling
them repeatedly is cheap.

The older `with_density(ThemeDensity)` API remains public, but new interfaces
should prefer `with_size(ControlSize)`: it scopes control geometry and
typography without changing the independent text-size ramp.

## Source colors and derived roles

`ThemeColors` holds only source colors:

- `neutrals: NeutralRamp`: every structural tier. These are `window`,
  `subtle` (sidebars and chrome), `panel`, `overlay`, `control` (recessed
  fills and tracks), `button` (the raised neutral face), `field`, four border
  weights, and four text weights. `border_control` is the 3:1 outline of
  unselected checkboxes, radios, and switches. `text_tertiary` stays at
  4.5:1 or better on the panel.
- `primary`/`on_primary` and `secondary`/`on_secondary`: brand and live-signal
  colors.
- `info`, `success`, `warning`, and `danger` with their `on_*` content colors.
- `decorative: DecorativeColors`: nine categorical hues (red, orange, amber,
  green, teal, cyan, blue, violet, magenta) with matched OKLCH lightness and
  chroma.

Everything widgets paint is derived from these values in OKLCH, so editing
one source keeps its dependents consistent:

- **Interaction states:** light themes darken on hover and press; dark
  themes lighten on hover. Hue and chroma are preserved.
- **Soft washes and outlines:** authored as translucency and flattened onto
  the panel.
- **Legible tone text:** adjusted in lightness until it reaches 4.5:1 on its
  soft wash, or 6:1 in dark themes.
- **Keyboard focus ring:** the primary, lightened if needed to stay visible
  on the panel.
- **Glows and HDR variants:** glows, Display P3 variants, and extended-range
  HDR variants all come from the same sources.

`DefaultTheme::tone_roles(tone)` returns the complete `ToneRoles` for a
semantic tone. It covers solid, content, hover, pressed, soft, text, and
border. `theme.decorative.get(DecorativeHue::Violet)` returns the same role
set for a decorative hue, and `theme.decorative.categorical(index)` assigns
hues to data categories in a stable order.

## Color-usage hierarchy

The built-in widgets follow one hierarchy designed for dense professional
software:

1. Window chrome, panels, fields, rows, menus, and scrollbars use only neutral
   surface and ink roles. Light surfaces are achromatic.
2. Ordinary buttons, select triggers, and segmented thumbs use the neutral
   button face with a strong outline and full-strength ink. Hover and press
   step through adjacent neutral tiers.
3. Unselected choice controls show a 3:1 control outline on the field well.
   Selected choices, primary actions, slider fills, tab underlines, progress,
   and links use the primary color.
4. Selection fills stay neutral (`palette.selection`); a narrow
   `palette.selection_border` or indicator carries the primary color.
5. Keyboard focus draws a primary-colored ring
   (`palette.focus_ring`) outside a neutral `border_focus`.
6. Status colors communicate only their own semantics. Decorative hues are
   for categorical emphasis such as tags, avatars, node categories, and chart
   series, never for status.

Custom widgets should pair `palette.selection` with `selection_border`, use
`palette.button*` for neutral raised controls, `border_control` for
unselected indicators, and `focus_ring` for focus.

The demo theme editor exposes two deliberate layers. Source colors (brand,
status, surfaces, fills, borders, ink, and decorative) are listed by job, with
the WCAG contrast of each "on" color and text level shown beside it. Semantic
roles follow the sources unless explicitly overridden; overrides are reapplied
after source, spacing, radius, or typography changes, and selecting a preset
clears them. The editor does not expose widget-specific paint details as
global theme tokens. Its preview shows contrast checks, every surface tier,
the decorative palette, motion, and widget book stories in the edited theme.
"Copy as Rust" produces a function that rebuilds the theme from
`ThemeColors` with `DefaultTheme::from_colors`, and "Use as app theme" applies
it to the whole demo.

To edit theme colors in your own tools, `SimpleColorPicker` offers an OKLCH
mode. Its lightness, chroma, and hue sliders match the space themes derive
their roles in, so a lightness change looks the same across hues. Chroma
beyond the editing space's gamut is reduced to fit, and the chroma track marks
where that starts:

```rust
use sui::prelude::*;

let theme = DefaultTheme::sui();
let picker = SimpleColorPicker::from_color("Primary", theme.colors.primary)
    .mode(SimpleColorPickerMode::Oklch)
    .on_change(|color| println!("primary is now {color:?}"));
```

## Widget-owned appearance

Specialized look-and-feel belongs to the widget. Canvas and color-tool widgets
therefore expose partial appearance objects whose unset fields resolve from
the common semantic theme on every paint:

```rust
use sui::prelude::*;

let canvas = Canvas::new("Editor canvas").colors(CanvasColors {
    background: Some(Color::rgba(0.08, 0.09, 0.11, 1.0)),
    grid: Some(Color::rgba(1.0, 1.0, 1.0, 0.08)),
    ..CanvasColors::default()
});

let picker = ColorPicker::new("Paint color").colors(ColorPickerColors {
    checkerboard_dark: Some(Color::rgba(0.35, 0.35, 0.35, 1.0)),
    ..ColorPickerColors::default()
});
```

The same pattern is available through `CanvasRulerColors` and
`PixelCanvasColors`. Applications can wrap these constructors in their own
widget factory, use a different theme system entirely, or set every color
field directly. Theme values remain defaults, not a mandatory styling engine.

A scroll bar is styled the same way, on the widget that shows it.
`ScrollBarColors` names the track, the thumb at rest, under the pointer and
while it is dragged, and the thumb's outline. `ScrollBar::colors` sets them on
a bar, and `ScrollView`, `VirtualScrollView`, `VirtualList`, `Table`,
`VirtualTable`, and `FloatingWorkspace` take them with `scroll_bar_colors`.
The `_with_theme` form makes the colors from the widget's theme, so they
follow a theme change:

```rust
use sui::prelude::*;

fn log(rows: impl Widget + 'static) -> impl Widget {
    ScrollView::vertical(rows).scroll_bar_colors_with_theme(|theme| ScrollBarColors {
        track: Some(Color::TRANSPARENT),
        thumb: Some(theme.palette.border_strong),
        ..ScrollBarColors::default()
    })
}
```

A bar draws each part at the opacity of its state, fainter at rest than under
the pointer, and the alpha of a color set this way scales that opacity. A
table draws the thumb alone, so `thumb` is the field it uses.

Set a part's color on the widget rather than changing shared palette roles in
a theme given to that widget. Which roles a built-in widget reads for a part
is not part of its contract, and a theme is for a region of the interface: a
window, or the subtree under a `ThemeScope`.

## Applying a Theme

A `ThemeScope` gives a theme to every widget under it, however deep. The
built-in widgets take the theme of the nearest scope, so one scope around a
form themes the whole form:

```rust
use sui::prelude::*;

fn dark_form() -> impl Widget {
    let theme = DefaultTheme::dark().with_size(ControlSize::Medium);

    ThemeScope::fixed(
        theme,
        Surface::window(Padding::all(
            20.0,
            Stack::vertical()
                .gap(10.0)
                .with_child(Label::new("Sign in"))
                .with_child(TextInput::new("Email"))
                .with_child(PasswordInput::new("Password"))
                .with_child(Button::primary("Continue")),
        )),
    )
}
```

`Window::provide(theme)` gives a theme to a whole window, as
`WindowBuilder::provide(theme)` does for a window built with the runtime's
builder:

```rust
use sui::prelude::*;

fn main() -> Result<()> {
    App::new()
        .window(
            Window::new("Settings")
                .provide(DefaultTheme::dark())
                .root(Label::new("Ready")),
        )
        .run()
}
```

A scope inside another, or inside a themed window, gives its part of the
interface a theme of its own: a dark sidebar in a light window, or a panel of
compact controls.

```rust
use sui::prelude::*;

fn shell(sidebar: impl Widget + 'static, content: impl Widget + 'static) -> impl Widget {
    Flex::horizontal()
        .with_child(ThemeScope::fixed(
            DefaultTheme::dark(),
            Surface::new(SurfaceRole::Sidebar, sidebar),
        ))
        .with_item(Surface::window(content), FlexItem::flex(1.0))
}
```

`ThemeScope::map` makes a scope's theme from the theme above it: the theme of
the nearest scope further up, or the theme the window provides, or the default
theme. A toolbar of small controls then holds no theme of its own, and takes
its colors from wherever it is put:

```rust
use sui::prelude::*;

fn toolbar(actions: impl Widget + 'static) -> impl Widget {
    ThemeScope::map(|theme| theme.with_size(ControlSize::Small), actions)
}
```

The scope follows the theme above it. When that theme changes, the widgets
under the scope that read the theme are measured and painted again, and they
stay the widgets they were, as under any scope. The function is called again
when the theme above changes and not before, so its result should depend on
that theme alone. A mapped scope inside another is made from the theme the
outer one makes.

A built-in widget resolves its theme in this order:

1. the theme set on the widget itself with `theme(DefaultTheme)`, or the
   reader set with `theme_when`, whichever was set last;
2. the theme of the nearest `ThemeScope` above it, whichever way that scope
   comes by its theme;
3. the theme its window provides;
4. `DefaultTheme::default()`.

So `theme(DefaultTheme)` on one widget is an exception to its scope, for that
widget and the parts it builds, such as the buttons of a dialog. Widgets
passed to it as children keep taking the scope's theme.

A custom widget reads the same theme from any of its contexts with
`ctx.theme()`, or keeps a `WidgetTheme` to offer `theme` and `theme_when`
setters of its own. See
[Providing Values to a Subtree](custom-widgets.md#providing-values-to-a-subtree).

Python and JavaScript have the same container. `sui.theme_scope(child,
theme)` and `sui.themeScope(child, theme)` take a `Theme` handle, which the
widgets under the scope follow. See the
[Python](../../crates/sui-python/README.md) and
[JavaScript](../../crates/sui-js/README.md) binding guides.

## Styles and Colors From the Theme

A caption, a panel fill, and a muted icon take values that come from the
theme without being a widget's defaults. The `_with_theme` setters take a
function of the theme for them:

| Setter | What the function makes |
| --- | --- |
| `Label::text_style_with_theme` | The label's text style. |
| `Label::color_with_theme` | The color of its text. |
| `Label::text_with_theme` | Its text. |
| `Icon::color_with_theme` | The icon's color. |
| `Background::from_theme`, `Background::brush_with_theme` | The fill. |
| `Image::background_with_theme` | The color behind the image. |
| `SectionLabel::color_with_theme` | The color of the label's text. |
| `RichText::from_plain_text_with_theme` | The style of its text. |
| `RichText::document_with_theme` | Its document. |
| `ColorSwatch::from_theme`, `ColorSwatch::color_with_theme` | The color the swatch shows. |
| `BrushPreview::spec_with_theme` | The brush it previews. |
| `IconButton::size_with_theme` | The button's size. |
| `ScrollBar::colors_with_theme`, `scroll_bar_colors_with_theme` | The colors of a scroll bar. |

```rust
use sui::prelude::*;

fn sync_status() -> impl Widget {
    Background::from_theme(
        |theme| theme.palette.surface_raised,
        Padding::all(
            12.0,
            Flex::horizontal()
                .gap(8.0)
                .with_child(
                    Icon::new(IconGlyph::History)
                        .color_with_theme(|theme| theme.palette.text_muted),
                )
                .with_child(Label::new("Synced a minute ago").text_style_with_theme(
                    |theme| theme.mono_text_style(theme.palette.text_muted),
                )),
        ),
    )
}
```

The function receives the theme the widget resolves, in the order above. The
panel follows the scope it is put under, and a theme set on one of its
widgets still wins for that widget. `Background` and `RichText` have `theme`
and `theme_when` setters for this. A method of `DefaultTheme` can be passed by
name:
`Label::new("Save").text_style_with_theme(DefaultTheme::button_text_style)`.

The value depends on the theme alone. `Label` and `Background` keep what they
painted until their theme changes, and `RichText` keeps the text it laid out,
so a function that also reads other state shows a stale value until something
else invalidates the widget. For a value that follows other state, use the
`_when` setter of the same name, such as `text_style_when`, `color_when`,
`brush_when`, or `spec_when`. Its closure is read each time the widget paints,
and gets no theme.

A swatch and a brush preview report the color and the brush they show to
assistive technology, and a swatch hands its color to `on_press`. Each is the
value made from the theme.

Of `color`, `color_when`, and `color_with_theme` on one widget, the one set
last wins, and likewise for the other setters.

`TextSurface::text_style_when`, `RichDocumentView::style`, and
`Surface::shadow` take a function of the theme as well.

## Live Theme Switching

Give the scope a `Signal<DefaultTheme>` to change the theme while the
interface runs:

```rust
use sui::prelude::*;

fn theme_switcher() -> impl Widget {
    let theme = Signal::new(DefaultTheme::light());

    let toggle = Button::new("Toggle theme").on_press({
        let theme = theme.clone();
        move || {
            let next = if theme.get().colors.scheme == ThemeColorScheme::Light {
                DefaultTheme::dark()
            } else {
                DefaultTheme::light()
            };
            theme.set(next);
        }
    });

    ThemeScope::new(
        theme,
        Surface::window(Padding::all(
            20.0,
            Stack::vertical()
                .gap(10.0)
                .with_child(TextInput::new("Preview text").value("Live theme"))
                .with_child(toggle),
        )),
    )
}
```

Setting the signal measures and paints again the widgets under the scope that
read the theme, and no others. A widget whose style, fill, or color is set
with a `_with_theme` setter is one of them. The retained tree stays in place:
focus, text being edited, scroll positions, and open popups survive the
change, and no invalidation request is needed. `Window::provide_from(theme)`
and `WindowBuilder::provide_from(theme)` do the same for a whole window.

`theme_when` reads a widget's theme from a closure each time the widget lays
out or paints. Use it for a theme that only one widget follows, or one
computed from state that is not a signal. Nothing tells the runtime when the
closure's answer changes, so request the invalidation yourself:

```rust
use std::{cell::Cell, rc::Rc};
use sui::prelude::*;
use sui::{InvalidationKind, InvalidationRequest, InvalidationTarget};

fn preview_card() -> impl Widget {
    let theme = Rc::new(Cell::new(DefaultTheme::light()));

    let card_theme = Rc::clone(&theme);
    let action_theme = Rc::clone(&theme);
    Button::new("Preview the dark theme")
        .theme_when(move || card_theme.get())
        .on_press_with_ctx(move |ctx| {
            action_theme.set(DefaultTheme::dark());
            for kind in [InvalidationKind::Measure, InvalidationKind::Paint] {
                ctx.request(InvalidationRequest::new(
                    InvalidationTarget::Window(ctx.window_id()),
                    kind,
                ));
            }
        })
}
```

Keep the closure cheap; copying a `DefaultTheme` is intentional.

## Token Layers

The most frequently used `DefaultTheme` fields are:

- `colors`: source colors: the neutral ramp, brand, status, and decorative
  hues.
- `palette`: derived control-facing text, field, button, border, focus,
  selection, accent, and status roles.
- `decorative`: derived roles for the nine decorative hues.
- `surfaces`: window, panel, overlay, sidebar, canvas, and editor surfaces.
- `metrics`: control heights, padding, row sizes, icon sizes, and related
  geometry.
- `typography` and `text`: control typography and the general text scale.
- `radius`, `shadows`, `glows`, `motion`, and `interaction`: presentation and
  interaction tokens.
- `hdr`: HDR policy and material/luminance tokens.

When changing source fields such as `colors`, call `sync_derived_fields()` so
the derived palette, decorative roles, surfaces, shadows, glows, HDR variants,
and control metrics remain coherent:

```rust
use sui::prelude::*;

let mut theme = DefaultTheme::dark();
theme.colors.primary = Color::rgba(0.35, 0.65, 1.0, 1.0);
theme.sync_derived_fields();
```

For a one-off widget variation, prefer the widget's appearance, tone, color,
padding, or text-style builder instead of cloning and mutating an entire token
set.

## Shadows and glows

`theme.shadows` holds CSS-style shadow scales: `box_shadow` for elevation,
`inset`, `drop`, and `text`, each a `ThemeShadow` of up to two layers. A
layer's `blur` is the CSS blur radius. `theme.glows` holds the halos live
signals wear: `accent` for live and primary signals and `secondary` for voice.
Light themes have no glows.

Surfaces cast shadows by elevation or by token, and glow by tone. A
`ShadowBox` does the same around a child that paints its own face:

```rust,ignore
Surface::panel(content).corner_radius(12.0).shadow(|theme| theme.shadows.box_shadow.lg);
Surface::field(content).corner_radius(8.0).shadow(|theme| theme.shadows.inset.sm);
Surface::panel(content).corner_radius(12.0).glow(GlowTone::Accent);
ShadowBox::new(image).corner_radius(12.0).shadow(|theme| theme.shadows.box_shadow.md);
```

Custom widgets paint them with `paint_theme_shadow` before their fill,
`paint_theme_inset_shadow` after it, and `paint_theme_glow`. Resolve a glow for
the window's output with `theme.glow_for_output(tone, ctx.output_color_range())`:
on HDR outputs, where the theme's HDR mode allows, the halo takes the tone's HDR
color. Enabled primary buttons and busy spinners glow in themes that have
glows; `Button::glow(false)` turns a primary button's glow off.

At the lowest level, `PaintCtx::draw_shadow` takes a `ShadowParams`. Its
`placement` puts the shadow behind its box (`Behind`, as CSS `box-shadow`),
around it only (`Outside`, leaving the box clear, for glows and translucent
surfaces), or inside it (`Inside`, as CSS `inset`). The renderer draws the
Gaussian blur of the rounded box, scaled with the current transform.

## Style Values of Your Own

The theme is the style language of the built-in widgets. It is not part of the
runtime, and an application that draws with its own widgets can leave it
alone. Style values for your own widgets are types of your own, provided the
way the theme is: to a window, or to part of one with `Provide`. A widget
under it reads the nearest value of the type from its context, and is measured
or painted again when the value changes.

```rust
use sui::prelude::*;

#[derive(Debug, Clone, PartialEq)]
struct ChartColors {
    positive: Color,
    negative: Color,
}

struct Chart;

impl Widget for Chart {
    fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        constraints.clamp(Size::new(240.0, 120.0))
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        // The chart's own colors where they are provided, and colors made
        // from the theme of the built-in widgets where they are not.
        let colors = ctx.inherited::<ChartColors>().unwrap_or_else(|| {
            let theme = ctx.theme();
            ChartColors {
                positive: theme.colors.success,
                negative: theme.colors.danger,
            }
        });
        ctx.fill_bounds(colors.positive);
    }
}

fn dashboard() -> impl Widget {
    Provide::new(
        ChartColors {
            positive: Color::rgba(0.2, 0.8, 0.5, 1.0),
            negative: Color::rgba(0.95, 0.3, 0.35, 1.0),
        },
        Chart,
    )
}
```

`Provide::from_source` follows a `Signal`, `Provide::map` makes a value from
the one provided above it, and `ThemeScope::and` provides a value together
with a theme. `Window::provide` and `Window::provide_from` give a value to a
whole window. See
[Providing Values to a Subtree](custom-widgets.md#providing-values-to-a-subtree).

## Registering Resources

Register resources before `build` or `run`. The registry validates input and
returns typed `FontHandle` and `ImageHandle` values.

```rust,no_run
use sui::prelude::*;

fn main() -> Result<()> {
    let mut app = App::new();

    let (font, logo) = {
        let mut resources = app.resources();
        // Replace these repository assets with your application assets.
        let font = resources.font_bytes(include_bytes!(
            "../../crates/sui-text/assets/NotoSans-Regular.ttf"
        ))?;
        let logo = resources.svg_image(include_bytes!(
            "../../crates/sui-runtime/assets/sui-logo.svg"
        ))?;
        (font, logo)
    };

    let heading_style = TextStyle {
        font: Some(font),
        font_size: 24.0,
        line_height: 30.0,
        color: Color::BLACK,
        ..TextStyle::default()
    };

    let root = Stack::vertical()
        .gap(12.0)
        .with_child(Image::new(logo).semantic_name("Company logo"))
        .with_child(Label::new("Dashboard").text_style(heading_style));

    app.main_window("Resources", root).run()
}
```

Available registration paths include:

- `font_bytes` or `register_font` for TrueType, OpenType, WOFF, and WOFF2
  fonts; `RegisteredFont::family_name` reads a font's family name.
- `svg_image` and `svg_image_at_size` for intrinsic or explicitly rasterized
  SVG images.
- `rgba_image` or `image` for decoded raster data.
- `embedded_svg_image(s)` for compile-time resource tables.

Methods with an explicit handle support applications that require stable IDs
across generated resource catalogs. The allocating methods are simpler for
ordinary apps.

## Runtime-Generated and External Images

A custom widget can allocate a stable widget-local slot with
`PaintCtx::widget_image_handle(slot)`, register a `RegisteredImage` for that
handle during paint, and draw it in the same frame. Reuse the slot instead of
allocating a new identity every frame.

App-owned GPU textures require the `wgpu` feature and
`WgpuExternalTextureRegistry`. The app owns backend texture lifetime; the
widget registers renderer-neutral metadata and refers to the matching image
handle. Keep this path for video, game, or renderer interop. Ordinary images
should use `ResourceRegistry`.

After renderer initialization, `WgpuExternalTextureRegistry::context()` exposes
the renderer-owned device and queue together with `adapter_info()`. Persist the
adapter name, backend, vendor/device identifiers, driver, and driver info when
an external renderer needs capture or asset provenance tied to SUI's actual
WGPU device.

## Icons and Accessibility

The toolkit ships no icon art. A widget names the icon it wants, and the icon
set the application installed draws it:

```rust
let app = App::new().icon_set(sui_tabler::TablerIconSet);
```

`sinomo-ui-tabler` packs the Tabler outline icons as an icon set, painted as
native paths. The Python, Node.js and web packages install it themselves. Any
other set implements `IconSet`, which paints the icon of a given name into a
rectangle in a given color and reports whether it has one. The set belongs to
the thread it is installed on, so install it where the application is built,
before the first frame; a test that inspects icons installs one too.

`IconGlyph` is the vocabulary of names. Its named variants are the icons the
toolkit's own widgets and common applications use, and `IconGlyph::name()`
gives the name each is looked up by, such as `chevron-down`. An icon set
answers whichever of those names it has an icon for.
`IconGlyph::Named("keyboard")` asks for any other icon by the set's own name
for it. A custom widget draws an icon with `PaintCtx::paint_icon`.

Where no set is installed, or the set has no icon by a name, the icons widgets
need for their own chrome are drawn as simple shapes: plus, minus, check,
chevrons, close, search, the two overflow dots, the up arrow, and the
maximize and stop squares. Every other icon draws nothing, and its slot keeps
its size.

Use `Icon` for a decorative or labeled glyph and `IconButton` for an action. An icon-only action
must have a meaningful accessible label; its glyph name is not a substitute
for the action name.

An `IconButton` can change its icon while it is shown, so that an action
confirms itself: a copy-link button that turns into a check mark, or a play button
that becomes a pause button. `icon_when` reads the icon each time the button
is drawn, and `set_icon` replaces it on a button the code holds. Either way
the button stays the widget it was, with its focus and its hover and press
state:

```rust
use sui::prelude::*;

fn copy_button(copied: Signal<bool>) -> IconButton {
    let shown = copied.clone();
    IconButton::new(IconGlyph::Link, "Copy link")
        .icon_when(move || {
            if shown.get() {
                IconGlyph::Check
            } else {
                IconGlyph::Link
            }
        })
        .on_press(move || {
            copied.set(true);
        })
}
```
