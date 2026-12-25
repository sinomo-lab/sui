//! `Widget`: custom widgets with JavaScript callbacks, and the descriptors
//! that factories return.

use crate::prelude::*;

fn point_callback(f: Function) -> impl Fn(Rect, Point) -> ForeignCallbackResult<Point> {
    let f = Local(f);
    move |bounds, point| {
        let value = call_js(
            &f,
            &[JsRect::from(bounds).into(), JsPoint::from(point).into()],
        )?;
        let coords = Vec::<f32>::from_js(&value).map_err(callback_failure)?;
        let [x, y] = coords.as_slice() else {
            return Err(ForeignCallbackFailure::new(
                "coordinate map must return [x, y]",
            ));
        };
        Ok(Point::new(*x, *y))
    }
}

#[wasm_bindgen(js_name = Widget)]
pub struct JsWidget {
    pub(crate) kind: JsWidgetKind,
}

js_class!(JsWidget => "Widget");

pub(crate) enum JsWidgetKind {
    Foreign {
        callbacks: Mutex<Option<JsObjectCallbacks>>,
        children: Vec<BindingWidget>,
    },
    Binding(BindingWidget),
}

#[wasm_bindgen(js_class = Widget)]
impl JsWidget {
    #[wasm_bindgen]
    pub fn transformed(&self, transform: &JsTransform) -> Result<Self> {
        Ok(Self::from_binding(
            self.binding_widget()?.transformed((*transform).into()),
        ))
    }

    #[wasm_bindgen(js_name = withHitTest)]
    pub fn with_hit_test(&self, test: Function) -> Result<Self> {
        let test = Local(test);
        Ok(Self::from_binding(self.binding_widget()?.with_hit_test(
            move |bounds, point| {
                let value = call_js(
                    &test,
                    &[JsRect::from(bounds).into(), JsPoint::from(point).into()],
                )?;
                bool::from_js(&value).map_err(callback_failure)
            },
        )))
    }

    #[wasm_bindgen(js_name = withCoordinateMap)]
    pub fn with_coordinate_map(&self, to_input: Function, to_output: Function) -> Result<Self> {
        let child = self
            .binding_widget()?
            .with_coordinate_map(point_callback(to_input), point_callback(to_output));
        Ok(Self::from_binding(child))
    }
    #[wasm_bindgen(constructor)]
    pub fn new(callbacks: Object, children: Option<Array>) -> Result<Self> {
        Ok(Self {
            kind: JsWidgetKind::Foreign {
                callbacks: Mutex::new(Some(JsObjectCallbacks::new(callbacks)?)),
                children: extract_js_widget_children(children.as_ref())?,
            },
        })
    }
}

impl JsWidget {
    pub(crate) fn from_binding(widget: BindingWidget) -> Self {
        Self {
            kind: JsWidgetKind::Binding(widget),
        }
    }

    /// Apply a factory's `semanticName` argument.
    pub(crate) fn with_semantic_name(self, name: Option<String>) -> Result<Self> {
        let Some(name) = name else {
            return Ok(self);
        };
        Ok(Self::from_binding(
            self.binding_widget()?.with_semantic_name(name),
        ))
    }

    /// Apply a factory's `enabled` argument: a boolean or a `State`.
    pub(crate) fn with_enabled(self, enabled: Option<JsBindingBoolArg>) -> Result<Self> {
        let Some(enabled) = enabled else {
            return Ok(self);
        };
        Ok(Self::from_binding(
            self.binding_widget()?
                .with_enabled(binding_bool_from_js(enabled)?),
        ))
    }

    pub(crate) fn binding_widget(&self) -> Result<BindingWidget> {
        match &self.kind {
            JsWidgetKind::Binding(widget) => Ok(widget.clone()),
            JsWidgetKind::Foreign {
                callbacks,
                children,
            } => {
                let callbacks = recover_lock(callbacks)
                    .as_ref()
                    .ok_or_else(|| runtime_error("JavaScript widget callbacks were released"))?
                    .clone_ref()?;
                Ok(BindingWidget::foreign_arc_with_children(
                    Arc::new(JsWidgetCallbacks {
                        callbacks: Mutex::new(Some(callbacks)),
                        child_sizes: Mutex::new(Vec::new()),
                    }),
                    children.clone(),
                ))
            }
        }
    }

    pub(crate) fn into_sui_widget(&self) -> Result<ForeignWidget> {
        match &self.kind {
            JsWidgetKind::Foreign { callbacks, .. } => {
                let callbacks = recover_lock(callbacks)
                    .as_ref()
                    .ok_or_else(|| runtime_error("JavaScript widget callbacks were released"))?
                    .clone_ref()?;
                Ok(ForeignWidget::new(JsWidgetCallbacks {
                    callbacks: Mutex::new(Some(callbacks)),
                    child_sizes: Mutex::new(Vec::new()),
                }))
            }
            JsWidgetKind::Binding(_) => Err(invalid_arg(
                "declarative JavaScript widgets are rendered through BindingApp",
            )),
        }
    }
}

pub(crate) fn extract_js_widget_children(children: Option<&Array>) -> Result<Vec<BindingWidget>> {
    children.map_or_else(|| Ok(Vec::new()), extract_binding_widgets)
}
