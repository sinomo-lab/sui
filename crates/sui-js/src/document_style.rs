//! The `style` option of `richDocumentView`: a preset name, or an options
//! object that names a preset and the parts of it that differ.

use napi::bindgen_prelude::*;
use sui_bindings_core::{
    BindingRichDocumentStyle, BindingRichHeadingStyle, BindingRichSpanStyle, BindingRichTextStyle,
    BindingThemeColor,
};

use crate::{JsColor, JsFontHandle, font_style_from_js, napi_invalid_arg};
use ::sui::FontWeight;

/// Field `name` of an options object. A missing, `undefined`, or `null`
/// field reads as `None`.
fn field<V: FromNapiValue>(object: &Object<'_>, name: &str) -> Result<Option<V>> {
    object
        .get::<Option<V>>(name)
        .map(Option::flatten)
        .map_err(|error| napi_invalid_arg(format!("{name}: {}", error.reason)))
}

fn number(object: &Object<'_>, name: &str) -> Result<Option<f32>> {
    Ok(field::<f64>(object, name)?.map(|value| value as f32))
}

/// A `Color`, or the name of a theme color.
fn theme_color(object: &Object<'_>) -> Result<Option<BindingThemeColor>> {
    match field::<Either<String, ClassInstance<'_, JsColor>>>(object, "color")? {
        None => Ok(None),
        Some(Either::A(name)) => BindingThemeColor::token(&name)
            .map(Some)
            .map_err(napi_invalid_arg),
        Some(Either::B(color)) => Ok(Some(BindingThemeColor::Fixed((*color).into()))),
    }
}

fn weight(object: &Object<'_>) -> Result<Option<FontWeight>> {
    field::<u32>(object, "weight")?
        .map(|weight| {
            u16::try_from(weight)
                .map(FontWeight::new)
                .map_err(|_| napi_invalid_arg("font weight must fit in u16"))
        })
        .transpose()
}

fn font_style(object: &Object<'_>) -> Result<Option<::sui::FontStyle>> {
    field::<String>(object, "style")?
        .as_deref()
        .map(font_style_from_js)
        .transpose()
}

fn text_style(object: &Object<'_>) -> Result<BindingRichTextStyle> {
    Ok(BindingRichTextStyle {
        color: theme_color(object)?,
        font_size: number(object, "fontSize")?,
        line_height: number(object, "lineHeight")?,
        font: field::<ClassInstance<'_, JsFontHandle>>(object, "font")?.map(|font| font.inner),
        weight: weight(object)?,
        style: font_style(object)?,
    })
}

fn text_field(object: &Object<'_>, name: &str) -> Result<BindingRichTextStyle> {
    field::<Object<'_>>(object, name)?
        .map(|value| text_style(&value))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn span_field(object: &Object<'_>, name: &str) -> Result<BindingRichSpanStyle> {
    let Some(value) = field::<Object<'_>>(object, name)? else {
        return Ok(BindingRichSpanStyle::default());
    };
    Ok(BindingRichSpanStyle {
        color: theme_color(&value)?,
        weight: weight(&value)?,
        style: font_style(&value)?,
    })
}

fn headings(object: &Object<'_>) -> Result<Option<Vec<Option<BindingRichHeadingStyle>>>> {
    let Some(array) = field::<Array<'_>>(object, "headings")? else {
        return Ok(None);
    };
    (0..array.len())
        .map(|index| {
            array
                .get::<Option<Object<'_>>>(index)
                .map(Option::flatten)?
                .map(|heading| {
                    Ok(BindingRichHeadingStyle {
                        text: text_style(&heading)?,
                        space_above: number(&heading, "spaceAbove")?,
                    })
                })
                .transpose()
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

/// The `style` option of `richDocumentView`.
pub(crate) fn js_rich_document_style(
    value: Option<Either<String, Object<'_>>>,
) -> Result<Option<BindingRichDocumentStyle>> {
    let object = match value {
        None => return Ok(None),
        Some(Either::A(preset)) => {
            return BindingRichDocumentStyle::preset(&preset)
                .map(Some)
                .map_err(napi_invalid_arg);
        }
        Some(Either::B(object)) => object,
    };
    let preset = field::<String>(&object, "preset")?;
    let mut style = BindingRichDocumentStyle {
        body: text_field(&object, "body")?,
        quote: text_field(&object, "quote")?,
        code: text_field(&object, "code")?,
        list_marker: text_field(&object, "listMarker")?,
        strong: span_field(&object, "strong")?,
        emphasis: span_field(&object, "emphasis")?,
        link: span_field(&object, "link")?,
        inline_code: span_field(&object, "inlineCode")?,
        table_header: span_field(&object, "tableHeader")?,
        block_gap: number(&object, "blockGap")?,
        table_column_gap: number(&object, "tableColumnGap")?,
        table_row_inset: number(&object, "tableRowInset")?,
        ..BindingRichDocumentStyle::preset(preset.as_deref().unwrap_or("article"))
            .map_err(napi_invalid_arg)?
    };
    if let Some(headings) = headings(&object)? {
        style.set_headings(headings).map_err(napi_invalid_arg)?;
    }
    style.validate().map_err(napi_invalid_arg)?;
    Ok(Some(style))
}
