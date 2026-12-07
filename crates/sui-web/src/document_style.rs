//! The `style` option of `richDocumentView`: a preset name, or an options
//! object that names a preset and the parts of it that differ.

use crate::prelude::*;

fn number(object: &JsValue, name: &str) -> Result<Option<f32>> {
    field::<Option<f32>>(object, name)
}

/// A `Color`, or the name of a theme color.
fn theme_color(object: &JsValue) -> Result<Option<BindingThemeColor>> {
    let value = field::<JsValue>(object, "color")?;
    if value.is_undefined() || value.is_null() {
        return Ok(None);
    }
    if let Some(name) = value.as_string() {
        return BindingThemeColor::token(&name)
            .map(Some)
            .map_err(|error| invalid_arg(format!("color: {error}")));
    }
    let color = class_value::<JsColor>(&value)
        .map_err(|_| invalid_arg("color: expected a Color or the name of a theme color"))?;
    Ok(Some(BindingThemeColor::Fixed(color.into())))
}

fn weight(object: &JsValue) -> Result<Option<FontWeight>> {
    field::<Option<u32>>(object, "weight")?
        .map(|weight| {
            u16::try_from(weight)
                .map(FontWeight::new)
                .map_err(|_| invalid_arg("font weight must fit in u16"))
        })
        .transpose()
}

fn font_style(object: &JsValue) -> Result<Option<FontStyle>> {
    field::<Option<String>>(object, "style")?
        .as_deref()
        .map(font_style_from_js)
        .transpose()
}

fn is_set(value: &JsValue) -> bool {
    !(value.is_undefined() || value.is_null())
}

fn text_style(object: &JsValue) -> Result<BindingRichTextStyle> {
    Ok(BindingRichTextStyle {
        color: theme_color(object)?,
        font_size: number(object, "fontSize")?,
        line_height: number(object, "lineHeight")?,
        font: field::<Option<JsFontHandle>>(object, "font")?.map(|font| font.inner),
        weight: weight(object)?,
        style: font_style(object)?,
    })
}

fn text_field(object: &JsValue, name: &str) -> Result<BindingRichTextStyle> {
    let value = field::<JsValue>(object, name)?;
    if is_set(&value) {
        text_style(&value)
    } else {
        Ok(BindingRichTextStyle::default())
    }
}

fn span_field(object: &JsValue, name: &str) -> Result<BindingRichSpanStyle> {
    let value = field::<JsValue>(object, name)?;
    if !is_set(&value) {
        return Ok(BindingRichSpanStyle::default());
    }
    Ok(BindingRichSpanStyle {
        color: theme_color(&value)?,
        weight: weight(&value)?,
        style: font_style(&value)?,
    })
}

fn headings(object: &JsValue) -> Result<Option<Vec<Option<BindingRichHeadingStyle>>>> {
    let value = field::<JsValue>(object, "headings")?;
    if !is_set(&value) {
        return Ok(None);
    }
    let array = value
        .dyn_ref::<Array>()
        .ok_or_else(|| invalid_arg("headings: expected an array"))?;
    array
        .iter()
        .map(|heading| {
            if !is_set(&heading) {
                return Ok(None);
            }
            Ok(Some(BindingRichHeadingStyle {
                text: text_style(&heading)?,
                space_above: number(&heading, "spaceAbove")?,
            }))
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

/// The `style` option of `richDocumentView`.
pub(crate) fn js_rich_document_style(value: &JsValue) -> Result<Option<BindingRichDocumentStyle>> {
    if !is_set(value) {
        return Ok(None);
    }
    if let Some(preset) = value.as_string() {
        return BindingRichDocumentStyle::preset(&preset)
            .map(Some)
            .map_err(invalid_arg);
    }
    if !value.is_object() {
        return Err(invalid_arg(
            "style must be 'article', 'compact', or a RichDocumentStyle object",
        ));
    }
    let preset = field::<Option<String>>(value, "preset")?;
    let mut style = BindingRichDocumentStyle {
        body: text_field(value, "body")?,
        quote: text_field(value, "quote")?,
        code: text_field(value, "code")?,
        list_marker: text_field(value, "listMarker")?,
        strong: span_field(value, "strong")?,
        emphasis: span_field(value, "emphasis")?,
        link: span_field(value, "link")?,
        inline_code: span_field(value, "inlineCode")?,
        table_header: span_field(value, "tableHeader")?,
        block_gap: number(value, "blockGap")?,
        table_column_gap: number(value, "tableColumnGap")?,
        table_row_inset: number(value, "tableRowInset")?,
        ..BindingRichDocumentStyle::preset(preset.as_deref().unwrap_or("article"))
            .map_err(invalid_arg)?
    };
    if let Some(headings) = headings(value)? {
        style.set_headings(headings).map_err(invalid_arg)?;
    }
    style.validate().map_err(invalid_arg)?;
    Ok(Some(style))
}
