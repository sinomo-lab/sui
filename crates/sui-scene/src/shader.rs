//! Renderer-independent data for a user-supplied fragment program.
use std::sync::Arc;
use sui_core::{Color, ImageHandle};

/// A named WGSL uniform. Colors are converted to straight linear sRGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShaderUniform {
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
}

impl From<f32> for ShaderUniform {
    fn from(value: f32) -> Self {
        Self::Float(value)
    }
}
impl From<[f32; 2]> for ShaderUniform {
    fn from(value: [f32; 2]) -> Self {
        Self::Vec2(value)
    }
}
impl From<[f32; 3]> for ShaderUniform {
    fn from(value: [f32; 3]) -> Self {
        Self::Vec3(value)
    }
}
impl From<[f32; 4]> for ShaderUniform {
    fn from(value: [f32; 4]) -> Self {
        Self::Vec4(value)
    }
}
impl From<Color> for ShaderUniform {
    fn from(value: Color) -> Self {
        Self::Vec4(value.to_linear_srgb().to_array())
    }
}

/// A trusted application WGSL program and its current inputs.
///
/// Define `fn shade(uv: vec2f) -> vec4f` returning straight linear sRGB and
/// alpha. UV runs from the top left (0, 0) to the bottom right (1, 1).
/// `uniforms.size` is the logical rectangle size and `uniforms.resolution`
/// is the raster size. `sample_child(uv)` reads the isolated subtree, or
/// transparent black for a standalone draw.
///
/// Cloning is cheap. The WGPU renderer validates and caches the program on
/// first use. Use its `validate_shader` method to preflight a shader earlier.
/// Supply only trusted code. Validation cannot bound GPU execution time.
#[derive(Debug, Clone, PartialEq)]
pub struct Shader(Arc<Inputs>);

#[derive(Debug, Clone, PartialEq)]
struct Inputs {
    source: Arc<str>,
    uniforms: Vec<(Arc<str>, ShaderUniform)>,
    textures: Vec<(Arc<str>, ImageHandle)>,
}

impl Shader {
    /// Store the application functions. The renderer validates the program
    /// with its bindings on first draw, after builder calls have finished.
    pub fn new(wgsl: impl Into<Arc<str>>) -> Self {
        Self(Arc::new(Inputs {
            source: wgsl.into(),
            uniforms: Vec::new(),
            textures: Vec::new(),
        }))
    }

    /// Set or replace a float, vector, or color read as `uniforms.name`.
    /// Changing a value without changing its type reuses the shader program.
    #[must_use]
    pub fn uniform(mut self, name: impl AsRef<str>, value: impl Into<ShaderUniform>) -> Self {
        self.set_uniform(name, value);
        self
    }

    /// Update a value in place using copy-on-write if a scene shares it.
    pub fn set_uniform(&mut self, name: impl AsRef<str>, value: impl Into<ShaderUniform>) {
        upsert(
            &mut Arc::make_mut(&mut self.0).uniforms,
            name.as_ref(),
            value.into(),
        );
    }

    /// Add a registered image or external texture. A binding named `noise`
    /// supplies the WGSL function `sample_noise(uv)` with linear filtering.
    #[must_use]
    pub fn texture(mut self, name: impl AsRef<str>, image: ImageHandle) -> Self {
        self.set_texture(name, image);
        self
    }

    /// Change the image used by a binding while preserving earlier snapshots.
    pub fn set_texture(&mut self, name: impl AsRef<str>, image: ImageHandle) {
        upsert(
            &mut Arc::make_mut(&mut self.0).textures,
            name.as_ref(),
            image,
        );
    }

    /// The application WGSL, without the renderer's bindings and entry points.
    pub fn source(&self) -> &Arc<str> {
        &self.0.source
    }

    /// Ordered application uniforms, excluding built-in size information.
    pub fn uniforms(&self) -> &[(Arc<str>, ShaderUniform)] {
        &self.0.uniforms
    }

    /// Ordered image bindings, excluding the optional subtree input.
    pub fn textures(&self) -> &[(Arc<str>, ImageHandle)] {
        &self.0.textures
    }
}

fn upsert<T>(bindings: &mut Vec<(Arc<str>, T)>, name: &str, value: T) {
    if let Some((_, old)) = bindings.iter_mut().find(|(n, _)| n.as_ref() == name) {
        *old = value;
    } else {
        bindings.push((name.into(), value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scene, SceneCommand, SceneLayer, SceneLayerDescriptor, SceneLayerId};
    use sui_core::{Rect, Vector, WidgetId};

    #[test]
    fn bindings_are_copy_on_write_and_names_keep_their_order() {
        let original = Shader::new("fn shade(uv: vec2f) -> vec4f {return uniforms.color;}")
            .uniform("color", Color::WHITE)
            .uniform("amount", 0.25)
            .texture("pattern", ImageHandle::new(1));
        let mut next = original.clone();
        next.set_uniform("color", [0., 0., 0., 1.]);
        next.set_texture("pattern", ImageHandle::new(2));
        assert_eq!(original.uniforms()[0].1, ShaderUniform::Vec4([1.; 4]));
        assert_eq!(original.textures()[0].1, ImageHandle::new(1));
        assert_eq!(next.uniforms()[0].1, ShaderUniform::Vec4([0., 0., 0., 1.]));
        assert_eq!(next.uniforms()[1].1, ShaderUniform::Float(0.25));
        assert_eq!(next.textures(), &[("pattern".into(), ImageHandle::new(2))]);
        assert!(Arc::ptr_eq(original.source(), next.source()));
    }

    #[test]
    fn layer_traversal_and_translation_enter_the_effect_without_expanding_its_bounds() {
        let id = WidgetId::new(7);
        let outer = Rect::new(5., 9., 100., 60.);
        let inner = Rect::new(-10., 12., 160., 10.);
        let content: Scene = [SceneCommand::FillRect {
            rect: inner,
            brush: Color::WHITE.into(),
        }]
        .into_iter()
        .collect();
        let nested: Scene = [SceneCommand::Layer(SceneLayer::new(id, inner, content))]
            .into_iter()
            .collect();
        let mut scene: Scene = [SceneCommand::DrawCustomShader {
            rect: outer,
            shader: Shader::new("unused"),
            input: Some(Arc::new(nested)),
        }]
        .into_iter()
        .collect();
        let previous = scene.clone();
        assert!(scene.has_layers());
        assert_eq!(scene.paint_bounds(), Some(outer));
        let d = Vector::new(4., 6.);
        assert!(scene.translate_layer(id, d));
        assert_eq!(
            scene.layer_scene(id).unwrap().paint_bounds(),
            Some(inner.translate(d))
        );
        assert_eq!(
            previous.layer_scene(id).unwrap().paint_bounds(),
            Some(inner)
        );
        let descriptor =
            SceneLayerDescriptor::new(SceneLayerId::from_widget(id), id, inner).with_opacity(0.25);
        assert!(scene.replace_layer_descriptor(id, descriptor));
        scene.visit_layers_mut(&mut |l| l.descriptor.properties.opacity *= 2.);
        let mut opacities = Vec::new();
        scene.visit_layers(&mut |l| opacities.push(l.descriptor.properties.opacity));
        assert_eq!(opacities, [0.5]);
        scene.translate(d);
        assert_eq!(scene.paint_bounds(), Some(outer.translate(d)));
        let mut commands = Vec::new();
        scene.visit_commands(&mut |c| commands.push(c.diagnostic_name()));
        assert_eq!(commands, ["DrawCustomShader", "Layer", "FillRect"]);
    }
}
