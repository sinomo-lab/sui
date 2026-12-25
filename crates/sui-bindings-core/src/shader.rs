use crate::paint::{PaintValidationResult, validate_widget_shader};
use sui::Color;
use sui::ColorSpace;
use sui::WidgetShader;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BindingShader {
    pub(crate) shader: WidgetShader,
}

impl BindingShader {
    pub const fn from_widget_shader(shader: WidgetShader) -> Self {
        Self { shader }
    }

    pub const fn color_wheel() -> Self {
        Self::from_widget_shader(WidgetShader::ColorWheel)
    }

    pub const fn hue_bar() -> Self {
        Self::from_widget_shader(WidgetShader::ColorPickerHueBar)
    }

    pub fn saturation_value_plane(
        color_space: ColorSpace,
        hue: f32,
        max_value: f32,
    ) -> PaintValidationResult<Self> {
        Self::new_validated(WidgetShader::ColorPickerSaturationValuePlane {
            color_space,
            hue,
            max_value,
        })
    }

    pub fn saturation_bar(
        color_space: ColorSpace,
        hue: f32,
        value: f32,
    ) -> PaintValidationResult<Self> {
        Self::new_validated(WidgetShader::ColorPickerSaturationBar {
            color_space,
            hue,
            value,
        })
    }

    pub fn value_bar(
        color_space: ColorSpace,
        hue: f32,
        saturation: f32,
        max_value: f32,
    ) -> PaintValidationResult<Self> {
        Self::new_validated(WidgetShader::ColorPickerValueBar {
            color_space,
            hue,
            saturation,
            max_value,
        })
    }

    pub fn alpha_bar(color: Color) -> PaintValidationResult<Self> {
        Self::new_validated(WidgetShader::ColorPickerAlphaBar { color })
    }

    pub fn rgb_channel_bar(
        color: Color,
        channel: u32,
        max_value: f32,
    ) -> PaintValidationResult<Self> {
        Self::new_validated(WidgetShader::ColorPickerRgbChannelBar {
            color,
            channel,
            max_value,
        })
    }

    pub const fn widget_shader(self) -> WidgetShader {
        self.shader
    }

    pub(crate) fn new_validated(shader: WidgetShader) -> PaintValidationResult<Self> {
        validate_widget_shader(shader)?;
        Ok(Self::from_widget_shader(shader))
    }
}

impl From<BindingShader> for WidgetShader {
    fn from(value: BindingShader) -> Self {
        value.widget_shader()
    }
}

/// The language bindings keep their built-in descriptors and validated WGSL
/// in one class. The Rust built-in descriptor remains a small Copy value.
#[derive(Debug, Clone, PartialEq)]
pub enum BindingPaintShader {
    BuiltIn(BindingShader),
    Wgsl(BindingCustomShader),
}

/// Validated once at construction, including for paints recorded by a host.
#[derive(Debug, Clone, PartialEq)]
pub struct BindingCustomShader(pub(crate) sui::Shader);

impl From<BindingShader> for BindingPaintShader {
    fn from(value: BindingShader) -> Self {
        Self::BuiltIn(value)
    }
}

impl BindingPaintShader {
    /// Use ordered maps so equivalent Python and JavaScript inputs produce
    /// the same WGSL layout, regardless of property enumeration order.
    pub fn wgsl(
        source: String,
        uniforms: std::collections::BTreeMap<String, Vec<f32>>,
        textures: std::collections::BTreeMap<String, crate::BindingImageHandle>,
    ) -> PaintValidationResult<Self> {
        let mut shader = sui::Shader::new(source);
        for (name, values) in uniforms {
            match values.as_slice() {
                [x] => shader.set_uniform(name, *x),
                [x, y] => shader.set_uniform(name, [*x, *y]),
                [x, y, z] => shader.set_uniform(name, [*x, *y, *z]),
                [x, y, z, w] => shader.set_uniform(name, [*x, *y, *z, *w]),
                _ => {
                    return Err(invalid_shader(format!(
                        "uniform {name:?} needs one to four numbers"
                    )));
                }
            }
        }
        for (name, image) in textures {
            shader.set_texture(name, image.into_sui());
        }
        #[cfg(any(feature = "desktop", feature = "web"))]
        {
            sui::WgpuRenderer::validate_shader(&shader)
                .map_err(|e| invalid_shader(e.to_string()))?;
            Ok(Self::Wgsl(BindingCustomShader(shader)))
        }
        #[cfg(not(any(feature = "desktop", feature = "web")))]
        Err(invalid_shader("custom shaders require a WGPU host"))
    }

    pub(crate) fn effect(&self) -> PaintValidationResult<sui::Shader> {
        match self {
            Self::BuiltIn(_) => Err(invalid_shader(
                "ShaderEffect requires a Shader.wgsl program",
            )),
            Self::Wgsl(program) => {
                if program
                    .0
                    .textures()
                    .iter()
                    .any(|(_, id)| crate::handles::binding_local_image_slot(*id).is_some())
                {
                    return Err(invalid_shader(
                        "ShaderEffect textures must be registered with the app",
                    ));
                }
                Ok(program.0.clone())
            }
        }
    }
}

fn invalid_shader(message: impl Into<String>) -> crate::PaintValidationError {
    crate::PaintValidationError::new(crate::PaintValidationErrorKind::InvalidShader, message)
}

#[cfg(all(test, not(any(feature = "desktop", feature = "web"))))]
#[test]
fn custom_shader_creation_reports_an_unsupported_host() {
    let result = BindingPaintShader::wgsl(
        "fn shade(uv: vec2f) -> vec4f { return sample_child(uv); }".to_owned(),
        Default::default(),
        Default::default(),
    );
    let error = result.unwrap_err();
    assert_eq!(error.kind, crate::PaintValidationErrorKind::InvalidShader);
    assert!(error.message.contains("WGPU host"));
}
