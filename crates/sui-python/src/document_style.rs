//! The style of a rich document view: `RichDocumentStyle` and the text,
//! heading, and span styles it is made of.

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use sui_bindings_core::{
    BindingRichDocumentStyle, BindingRichHeadingStyle, BindingRichSpanStyle, BindingRichTextStyle,
    BindingThemeColor,
};

use crate::{PyColor, PyFontHandle, parse_font_style};
use ::sui::FontWeight;

/// A color given as a `Color` or as the name of a theme color.
fn py_theme_color(value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<BindingThemeColor>> {
    let Some(value) = value.filter(|value| !value.is_none()) else {
        return Ok(None);
    };
    if let Ok(color) = value.extract::<PyColor>() {
        return Ok(Some(BindingThemeColor::Fixed(color.into())));
    }
    if let Ok(name) = value.extract::<String>() {
        return BindingThemeColor::token(&name)
            .map(Some)
            .map_err(PyValueError::new_err);
    }
    Err(PyTypeError::new_err(
        "color must be a Color or the name of a theme color",
    ))
}

fn py_text_style_changes(
    color: Option<&Bound<'_, PyAny>>,
    font_size: Option<f32>,
    line_height: Option<f32>,
    font: Option<PyRef<'_, PyFontHandle>>,
    weight: Option<u16>,
    style: Option<&str>,
) -> PyResult<BindingRichTextStyle> {
    Ok(BindingRichTextStyle {
        color: py_theme_color(color)?,
        font_size,
        line_height,
        font: font.map(|font| font.inner),
        weight: weight.map(FontWeight::new),
        style: style.map(parse_font_style).transpose()?,
    })
}

/// Changes to the body, quote, code, or list-marker text of a document.
#[pyclass(name = "RichTextStyle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyRichTextStyle {
    inner: BindingRichTextStyle,
}

#[pymethods]
impl PyRichTextStyle {
    #[new]
    #[pyo3(signature = (*, color=None, font_size=None, line_height=None, font=None, weight=None, style=None))]
    pub fn new(
        color: Option<&Bound<'_, PyAny>>,
        font_size: Option<f32>,
        line_height: Option<f32>,
        font: Option<PyRef<'_, PyFontHandle>>,
        weight: Option<u16>,
        style: Option<&str>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: py_text_style_changes(color, font_size, line_height, font, weight, style)?,
        })
    }

    fn __repr__(&self) -> String {
        format!("RichTextStyle({:?})", self.inner)
    }
}

/// Changes to the headings of one level.
#[pyclass(name = "RichHeadingStyle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyRichHeadingStyle {
    inner: BindingRichHeadingStyle,
}

#[pymethods]
impl PyRichHeadingStyle {
    #[new]
    #[pyo3(signature = (*, color=None, font_size=None, line_height=None, font=None, weight=None, style=None, space_above=None))]
    pub fn new(
        color: Option<&Bound<'_, PyAny>>,
        font_size: Option<f32>,
        line_height: Option<f32>,
        font: Option<PyRef<'_, PyFontHandle>>,
        weight: Option<u16>,
        style: Option<&str>,
        space_above: Option<f32>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: BindingRichHeadingStyle {
                text: py_text_style_changes(color, font_size, line_height, font, weight, style)?,
                space_above,
            },
        })
    }

    fn __repr__(&self) -> String {
        format!("RichHeadingStyle({:?})", self.inner)
    }
}

/// Changes to what strong, emphasized, linked, inline-code, or table-header
/// text changes of the text around it.
#[pyclass(name = "RichSpanStyle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyRichSpanStyle {
    inner: BindingRichSpanStyle,
}

#[pymethods]
impl PyRichSpanStyle {
    #[new]
    #[pyo3(signature = (*, color=None, weight=None, style=None))]
    pub fn new(
        color: Option<&Bound<'_, PyAny>>,
        weight: Option<u16>,
        style: Option<&str>,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: BindingRichSpanStyle {
                color: py_theme_color(color)?,
                weight: weight.map(FontWeight::new),
                style: style.map(parse_font_style).transpose()?,
            },
        })
    }

    fn __repr__(&self) -> String {
        format!("RichSpanStyle({:?})", self.inner)
    }
}

/// The typography and spacing of a rich document view: a preset and the
/// parts of it that differ.
#[pyclass(name = "RichDocumentStyle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyRichDocumentStyle {
    pub(crate) inner: BindingRichDocumentStyle,
}

fn text(value: Option<PyRef<'_, PyRichTextStyle>>) -> BindingRichTextStyle {
    value.map(|value| value.inner.clone()).unwrap_or_default()
}

fn span(value: Option<PyRef<'_, PyRichSpanStyle>>) -> BindingRichSpanStyle {
    value.map(|value| value.inner.clone()).unwrap_or_default()
}

#[pymethods]
impl PyRichDocumentStyle {
    #[new]
    #[pyo3(signature = (
        preset="article",
        *,
        body=None,
        headings=None,
        quote=None,
        code=None,
        list_marker=None,
        strong=None,
        emphasis=None,
        link=None,
        inline_code=None,
        table_header=None,
        block_gap=None,
        table_column_gap=None,
        table_row_inset=None,
    ))]
    pub fn new(
        preset: &str,
        body: Option<PyRef<'_, PyRichTextStyle>>,
        headings: Option<Vec<Option<PyRef<'_, PyRichHeadingStyle>>>>,
        quote: Option<PyRef<'_, PyRichTextStyle>>,
        code: Option<PyRef<'_, PyRichTextStyle>>,
        list_marker: Option<PyRef<'_, PyRichTextStyle>>,
        strong: Option<PyRef<'_, PyRichSpanStyle>>,
        emphasis: Option<PyRef<'_, PyRichSpanStyle>>,
        link: Option<PyRef<'_, PyRichSpanStyle>>,
        inline_code: Option<PyRef<'_, PyRichSpanStyle>>,
        table_header: Option<PyRef<'_, PyRichSpanStyle>>,
        block_gap: Option<f32>,
        table_column_gap: Option<f32>,
        table_row_inset: Option<f32>,
    ) -> PyResult<Self> {
        let mut style = BindingRichDocumentStyle {
            body: text(body),
            quote: text(quote),
            code: text(code),
            list_marker: text(list_marker),
            strong: span(strong),
            emphasis: span(emphasis),
            link: span(link),
            inline_code: span(inline_code),
            table_header: span(table_header),
            block_gap,
            table_column_gap,
            table_row_inset,
            ..BindingRichDocumentStyle::preset(preset).map_err(PyValueError::new_err)?
        };
        if let Some(headings) = headings {
            style
                .set_headings(
                    headings
                        .into_iter()
                        .map(|heading| heading.map(|heading| heading.inner.clone())),
                )
                .map_err(PyValueError::new_err)?;
        }
        style.validate().map_err(PyValueError::new_err)?;
        Ok(Self { inner: style })
    }

    /// The preset the style starts from: `"article"` or `"compact"`.
    #[getter]
    pub fn preset(&self) -> &'static str {
        self.inner.preset.name()
    }

    fn __repr__(&self) -> String {
        format!("RichDocumentStyle({:?})", self.inner.preset.name())
    }
}

/// The `style` argument of `rich_document_view`: a `RichDocumentStyle` or
/// the name of a preset.
pub(crate) fn py_rich_document_style(
    value: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<BindingRichDocumentStyle>> {
    let Some(value) = value.filter(|value| !value.is_none()) else {
        return Ok(None);
    };
    if let Ok(style) = value.extract::<PyRef<'_, PyRichDocumentStyle>>() {
        return Ok(Some(style.inner.clone()));
    }
    if let Ok(preset) = value.extract::<String>() {
        return BindingRichDocumentStyle::preset(&preset)
            .map(Some)
            .map_err(PyValueError::new_err);
    }
    Err(PyTypeError::new_err(
        "style must be a RichDocumentStyle or 'article' or 'compact'",
    ))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyRichTextStyle>()?;
    m.add_class::<PyRichHeadingStyle>()?;
    m.add_class::<PyRichSpanStyle>()?;
    m.add_class::<PyRichDocumentStyle>()?;
    Ok(())
}
