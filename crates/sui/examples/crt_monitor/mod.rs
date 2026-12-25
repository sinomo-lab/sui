//! A procedural grille and a post-processed, editable SUI text area.
//! Shared by the standalone example and the demo app's CRT monitor tab.

use sui::prelude::*;
use sui::{FontFamilyStack, Vector, WidgetPodMutVisitor, WidgetPodVisitor};

// Draw directly into the panel. No input texture or per-slot geometry.
const GRILLE: &str = r#"
fn shade(uv: vec2f) -> vec4f {
    let p = uv * uniforms.size;
    let x = fract(p.x / 10.0) * 10.0 - 5.0;
    let y = max(0.0, abs(p.y - uniforms.size.y * 0.5) - uniforms.size.y * 0.5 + 3.0);
    let edge = length(vec2f(x, y));
    return vec4f(mix(vec3f(0.024), vec3f(0.12), uv.y), 1.0 - smoothstep(2.0, 3.0, edge));
}
"#;

// Sample the whole editor, including selection highlights and its blinking caret.
const CURVATURE: f32 = 0.009;
const GLASS_RADIUS: f32 = 36.;
const CRT: &str = r#"
fn shade(uv: vec2f) -> vec4f {
    let p = uv * 2.0 - 1.0;
    let r2 = dot(p, p);
    let q = uv + p * r2 * uniforms.curvature * uniforms.strength;
    let center = sample_child(q);
    let dx = vec2f(2.5 / uniforms.size.x, 0.0);
    let dy = vec2f(0.0, 2.5 / uniforms.size.y);
    let glow = sample_child(q - dx) + sample_child(q + dx)
             + sample_child(q - dy) + sample_child(q + dy);
    let line = 0.81 + 0.19 * cos(2.0943951 * uv.y * uniforms.resolution.y);
    let vignette = 1.0 - 0.74 * smoothstep(0.35, 1.9, r2);
    let phosphor = (center.rgb + 0.068 * glow.rgb) * line * vignette;
    return vec4f(mix(center.rgb, phosphor, uniforms.strength), center.a);
}
"#;

fn crt_map(strength: f32) -> CoordinateMap {
    let k = CURVATURE * strength;
    if k == 0. {
        return Transform::IDENTITY.into();
    }
    CoordinateMap::from_uv(
        // Match the center texture sample in shade, including its direction.
        move |uv| {
            let x = 2. * uv.x - 1.;
            let y = 2. * uv.y - 1.;
            let offset = k * (x * x + y * y);
            Point::new(uv.x + offset * x, uv.y + offset * y)
        },
        // For the caret and accessibility, solve the reverse radial map
        // s + 2k|p|²s³ = 1 with Newton's method.
        move |uv| {
            let x = 2. * uv.x - 1.;
            let y = 2. * uv.y - 1.;
            let a = 2. * k * (x * x + y * y);
            let mut s = 1.;
            for _ in 0..3 {
                let t = a * s * s;
                s -= (s * (1. + t) - 1.) / (1. + 3. * t);
            }
            Point::new(0.5 + 0.5 * s * x, 0.5 + 0.5 * s * y)
        },
    )
}

const TEXT: &str = r#"VECTOR SYSTEMS   /   MONITOR 80                 REV  1.2
--------------------------------------------------------

> LIST
  10  FOR I = 1 TO 4
  20  PRINT TAB(I * 4); "HELLO, SUI!"
  30  NEXT I

> RUN
    HELLO, SUI!
        HELLO, SUI!
            HELLO, SUI!
                HELLO, SUI!

READY.
> "#;

fn mono(size: f32, color: Color) -> TextStyle {
    TextStyle {
        font_families: Some(FontFamilyStack::new(
            "IBM Plex Mono",
            &["DejaVu Sans Mono", "ui-monospace"],
        )),
        font_size: size,
        line_height: size * 1.32,
        weight: FontWeight::MEDIUM,
        ..TextStyle::new(color)
    }
}

pub(crate) fn build_monitor(font_size: f32, padding: f32) -> impl Widget {
    let strength = Signal::new(1.0_f32);
    let text = Signal::new(TEXT.to_owned());
    let editor = TextArea::new("Terminal buffer")
        .bare()
        .theme(DefaultTheme::dark())
        .padding(Insets::all(padding))
        .text_style(mono(font_size, Color::rgba(0.52, 0.98, 0.68, 1.)))
        .bind_value(text.clone());

    let distortion = strength.clone();
    let screen = ShaderEffect::new(Shader::new(CRT))
        .uniform("curvature", CURVATURE)
        .uniform_from("strength", strength.clone())
        .coordinate_map_with(move |ctx| crt_map(ctx.observe(&distortion)))
        .input_region(|bounds| HitRegion::rounded_rect(bounds, GLASS_RADIUS))
        .child(Background::new(Color::rgba(0.04, 0.15, 0.11, 1.), editor));

    let keys = ["SCAN", "CLEAR", "RESET"].map(|label| {
        let text = text.clone();
        let strength = strength.clone();
        SingleChild::new(
            Button::new(label)
                .appearance(ButtonAppearance::Ghost)
                .text_style(mono(15., Color::BLACK))
                .padding(Insets::all(2.))
                .on_press(move || match label {
                    "SCAN" => {
                        strength.update(|s| *s = 1. - *s);
                    }
                    "CLEAR" => {
                        text.set(String::new());
                    }
                    _ => {
                        text.set(TEXT.to_owned());
                    }
                }),
        )
    });

    Monitor {
        screen: SingleChild::new(screen),
        keys,
        strength,
        grille: Shader::new(GRILLE),
    }
}

pub(crate) const SIZE: Size = Size::new(1024., 768.);
struct Monitor {
    screen: SingleChild,
    keys: [SingleChild; 3],
    strength: Signal<f32>,
    grille: Shader,
}

// The demo tab can be smaller than the standalone window. Leave more
// room for the editor in a short tab, and bound its texture on big screens.
struct Face {
    shell: Rect,
    glass: Rect,
    bezel: f32,
}

impl Face {
    fn new(bounds: Rect) -> Self {
        let width = bounds.width().min(SIZE.width);
        let height = bounds.height().min(SIZE.height);
        let frame = Rect::new(
            bounds.x() + ((bounds.width() - width) * 0.5).round(),
            bounds.y() + ((bounds.height() - height) * 0.5).round(),
            width,
            height,
        );
        let inset = |r: Rect, sides: f32, top: f32, bottom: f32| {
            Rect::new(
                r.x() + sides,
                r.y() + top,
                (r.width() - 2. * sides).max(0.),
                (r.height() - top - bottom).max(0.),
            )
        };
        if width < 900. || height < 660. {
            let shell = inset(frame, 12., 12., 24.);
            Self {
                shell,
                glass: inset(shell, 28., 28., 84.),
                bezel: 14.,
            }
        } else {
            let shell = inset(frame, 41., 24., 56.);
            Self {
                shell,
                glass: inset(shell, 55., 48., 120.),
                bezel: 24.,
            }
        }
    }

    fn key(&self, index: usize) -> Rect {
        let spacing = (self.glass.width() / 3.).min(92.);
        Rect::new(
            self.glass.max_x() - (3 - index) as f32 * spacing + 10.,
            self.glass.max_y() + self.bezel * 2.,
            (spacing - 12.).max(0.),
            36.,
        )
    }
}

impl Widget for Monitor {
    fn measure(&mut self, ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
        let size = constraints.clamp(SIZE);
        let face = Face::new(Rect::from_origin_size(Point::ZERO, size));
        self.screen
            .measure(ctx, Constraints::tight(face.glass.size));
        for (i, button) in self.keys.iter_mut().enumerate() {
            button.measure(ctx, Constraints::tight(face.key(i).size));
        }
        size
    }

    fn arrange(&mut self, ctx: &mut ArrangeCtx, r: Rect) {
        let face = Face::new(r);
        self.screen.arrange(ctx, face.glass);
        for (i, button) in self.keys.iter_mut().enumerate() {
            button.arrange(ctx, face.key(i));
        }
    }

    fn paint(&self, ctx: &mut PaintCtx) {
        let face = Face::new(ctx.bounds());
        let shell = face.shell;
        let tube = face.glass;
        let plastic = Color::rgba(0.82, 0.80, 0.73, 1.);
        let ink = Color::rgba(0.18, 0.19, 0.16, 1.);
        ctx.fill_bounds(Color::rgba(0.11, 0.15, 0.15, 1.));
        ctx.fill_rrect(
            shell.translate(Vector::new(0., 12.)),
            [36.; 4],
            Color::rgba(0.43, 0.41, 0.36, 1.),
        );
        ctx.fill_rrect(shell, [36.; 4], plastic);
        ctx.fill_rrect(tube.inflate(face.bezel, face.bezel), [52.; 4], ink);
        ctx.fill_rrect(
            tube.inflate(9., 9.),
            [43.; 4],
            Color::rgba(0.04, 0.06, 0.05, 1.),
        );
        ctx.push_clip(Path::rounded_rect(tube, GLASS_RADIUS));
        self.screen.paint(ctx);
        ctx.pop_clip();

        let first = face.key(0);
        if tube.width() > 520. {
            ctx.fill_rrect(
                Rect::new(tube.x(), first.y() + 4., 30., 28.),
                [2.; 4],
                Color::rgba(0.89, 0.32, 0.08, 1.),
            );
            ctx.draw_text(
                Rect::new(tube.x() + 44., first.y() + 1., 170., 34.),
                "VECTOR/80",
                mono(25., ink),
            );
            let led = Rect::new(first.x() - 52., first.y() + 11., 14., 14.);
            ctx.fill_rrect(led.inflate(3., 3.), [10.; 4], ink);
            if ctx.observe(&self.strength) > 0. {
                ctx.fill_rrect(led, [7.; 4], Color::rgba(0.52, 1., 0.35, 1.));
            }
        }
        if tube.width() > 660. {
            ctx.draw_custom_shader(
                Rect::new(
                    tube.x() + 232.,
                    first.y(),
                    (tube.width() - 600.).min(200.),
                    36.,
                ),
                self.grille.clone(),
            );
        }
        for (i, button) in self.keys.iter().enumerate() {
            let k = face.key(i);
            ctx.fill_rrect(k.inflate(3., 4.), [7.; 4], ink);
            ctx.fill_rrect(k, [5.; 4], Color::rgba(0.93, 0.90, 0.81, 1.));
            button.paint(ctx);
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.screen.semantics(ctx);
        for child in &self.keys {
            child.semantics(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn WidgetPodVisitor) {
        self.screen.visit_children(visitor);
        for child in &self.keys {
            child.visit_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn WidgetPodMutVisitor) {
        self.screen.visit_children_mut(visitor);
        for child in &mut self.keys {
            child.visit_children_mut(visitor);
        }
    }
}
