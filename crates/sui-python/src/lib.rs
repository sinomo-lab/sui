#![forbid(unsafe_code)]
#![allow(
    clippy::large_enum_variant,
    clippy::too_many_arguments,
    clippy::wrong_self_convention
)]

use std::{
    cell::RefCell,
    fs,
    sync::{Arc, Mutex},
};
use sui_crate::GridTrack;

use ::sui as sui_crate;
use callback_errors::{
    SignalPoller, raise_pending_exit, report_callback_error, set_active_loop, start_signal_poller,
};
use pyo3::{
    Bound, Py, PyAny, PyErr, PyResult, Python,
    exceptions::{PyOSError, PyRuntimeError, PyTypeError, PyValueError},
    prelude::*,
    types::{PyBytes, PyModule},
};
use sui_bindings_core::{
    BindingAction, BindingAnimatedValue, BindingAnimationClip, BindingAnimationDocument,
    BindingAnimationEditor, BindingAnimationKeyframe, BindingAnimationPlayer,
    BindingAnimationSample, BindingAnimationTimeline, BindingAnimationTrack, BindingAnimationValue,
    BindingApp, BindingBool, BindingBoolAction, BindingBrushPreviewSpec, BindingButtonOptions,
    BindingCanvasShape, BindingCanvasStroke, BindingCanvasViewport, BindingColorAction,
    BindingColorPaletteSwatch, BindingColorSelectAction, BindingCommandDispatchTrace,
    BindingConstraintCase, BindingCustomEvent, BindingDialogOptions, BindingDockCloseHandler,
    BindingDockFloatingGroup, BindingDockLayout, BindingDockNode, BindingDockPanel,
    BindingDockPanelBuilder, BindingDockPanelOptions, BindingDockPlacement, BindingDockState,
    BindingDragScope, BindingEvent, BindingEventContext, BindingEventRouteTrace,
    BindingFileDialogRequest, BindingFlexItemOptions, BindingFlexOptions,
    BindingFloatingStackWindow, BindingFloatingView, BindingFloatingViewSnapshot,
    BindingFloatingWorkspaceState, BindingFocusController, BindingFontHandle, BindingFrameTiming,
    BindingIdAction, BindingImageFit, BindingImageHandle, BindingImeEvent,
    BindingInspectorSnapshot, BindingInvalidationTrace, BindingKeyState, BindingKeyboardEvent,
    BindingLabelOptions, BindingLayerListItem, BindingListItem, BindingMasterDetailState,
    BindingMenuItem, BindingMessageAction, BindingModifiers, BindingNotificationCenter,
    BindingNumber, BindingNumberAction, BindingPaintShader, BindingPixelCanvasExport,
    BindingPixelCanvasState, BindingPointerButton, BindingPointerEvent, BindingPointerEventKind,
    BindingPointerKind, BindingRawMouseMotionEvent, BindingReactiveInvalidationTrace,
    BindingRenderOptions, BindingRenderSnapshot, BindingReorderAction,
    BindingResponsiveSidebarState, BindingRichDocument, BindingRichDocumentUpdate, BindingRuntime,
    BindingScrollAxes, BindingScrollController, BindingScrollDelta, BindingSegmentedControlItem,
    BindingSelectAction, BindingSemanticNode, BindingSemanticQuery, BindingShader, BindingSpring,
    BindingState, BindingStateSubscription, BindingStatusBarSegment, BindingStringAction,
    BindingStringsAction, BindingTableColumn, BindingTableRow, BindingText,
    BindingTextFieldOptions, BindingTextSpan, BindingTheme, BindingTimer, BindingToolPaletteItem,
    BindingTransition, BindingTreeItem, BindingUiHandle, BindingValue, BindingVirtualListItem,
    BindingVirtualListModel, BindingWidget, BindingWidgetBuilder, BindingWidgetRebuildTrace,
    BindingWidgetTiming, BindingWindow, BindingWindowEvent, BindingWindowId, ExternalBackendHandle,
    ExternalSync, ExternalTextureDescriptor, ExternalTextureFormat, ExternalTextureValidationError,
    ForeignArrangeCtx, ForeignCallbackFailure, ForeignCallbackResult, ForeignEventCtx,
    ForeignMeasureCtx, ForeignPaintCtx, ForeignSemanticsCtx, ForeignWidget, ForeignWidgetCallbacks,
    NativeGraphicsBackend, PaintCommand, PaintCommandBuilder, PaintValidationError,
    RendererInteropCapabilities, RendererInteropTier, UiTaskQueue, binding_alignment_from_name,
    binding_aspect_ratio_fit_from_name, binding_button_appearance_from_name,
    binding_clipboard_text, binding_easing_from_name, binding_file_dialog_mode_from_name,
    binding_flex_justify_from_name, binding_grid_track_from_name, binding_icon_glyph_from_name,
    binding_icon_glyph_name, binding_motion_preference_from_name, binding_open_url_unchecked,
    binding_safe_area_edges_from_name, binding_semantic_tone_from_name,
    binding_semantics_role_from_name, binding_set_clipboard_text,
    binding_simple_color_picker_mode_from_name, binding_surface_border_from_name,
    binding_surface_elevation_from_name, binding_surface_role_from_name,
    binding_table_column_alignment_from_name, binding_toggle_state_from_name,
    binding_tooltip_placement_from_name, binding_url_allowed_by_default,
    resolve_binding_image_slots,
};
use sui_bindings_core::{
    BindingAnimationMarker, BindingListViewOptions, BindingStagger, binding_cursor_icon_from_name,
    binding_list_appearance_from_name, binding_loop_mode_from_name, binding_loop_mode_name,
    binding_shadow_placement_from_name, binding_shadow_placement_name,
    binding_stagger_origin_from_name,
};
use sui_crate::{
    Axis, Color, ColorSpace, Constraints, Event, FontStretch, FontStyle, FontWeight, Path,
    PathBuilder, Point, Rect, RegisteredImage, RuntimeApplication, SemanticsNode, SemanticsRole,
    SemanticsValue, ShadowParams, Size, StrokeStyle, TextStyle, ToggleState, Transform, Vector,
    WidgetId, WindowBuilder,
};

#[pyclass(name = "Point", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyPoint {
    #[pyo3(get)]
    pub x: f32,
    #[pyo3(get)]
    pub y: f32,
}

#[pymethods]
impl PyPoint {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.x == other.x && self.y == other.y
    }

    fn __hash__(&self) -> u64 {
        hash_floats(&[self.x, self.y])
    }

    #[new]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn __repr__(&self) -> String {
        format!("Point({}, {})", self.x, self.y)
    }
}

impl From<sui_crate::Point> for PyPoint {
    fn from(value: sui_crate::Point) -> Self {
        Self::new(value.x, value.y)
    }
}

impl From<PyPoint> for sui_crate::Point {
    fn from(value: PyPoint) -> Self {
        Self::new(value.x, value.y)
    }
}

impl From<PyPoint> for Vector {
    fn from(value: PyPoint) -> Self {
        Self::new(value.x, value.y)
    }
}

#[pyclass(name = "Modifiers", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PyModifiers {
    #[pyo3(get)]
    pub shift: bool,
    #[pyo3(get)]
    pub control: bool,
    #[pyo3(get)]
    pub alt: bool,
    #[pyo3(get)]
    pub meta: bool,
}

#[pymethods]
impl PyModifiers {
    #[new]
    #[pyo3(signature = (shift=false, control=false, alt=false, meta=false))]
    pub const fn new(shift: bool, control: bool, alt: bool, meta: bool) -> Self {
        Self {
            shift,
            control,
            alt,
            meta,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "Modifiers(shift={}, control={}, alt={}, meta={})",
            self.shift, self.control, self.alt, self.meta
        )
    }
}

impl From<BindingModifiers> for PyModifiers {
    fn from(value: BindingModifiers) -> Self {
        Self {
            shift: value.shift,
            control: value.control,
            alt: value.alt,
            meta: value.meta,
        }
    }
}

impl From<PyModifiers> for BindingModifiers {
    fn from(value: PyModifiers) -> Self {
        Self {
            shift: value.shift,
            control: value.control,
            alt: value.alt,
            meta: value.meta,
        }
    }
}

#[pyclass(name = "Event", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyEvent {
    inner: BindingEvent,
}

#[pymethods]
impl PyEvent {
    #[staticmethod]
    #[pyo3(signature = (delta, modifiers=None))]
    pub fn raw_mouse_motion(delta: PyPoint, modifiers: Option<PyModifiers>) -> Self {
        Self {
            inner: BindingEvent::RawMouseMotion(BindingRawMouseMotionEvent {
                delta: Vector::new(delta.x, delta.y),
                modifiers: modifiers.unwrap_or_default().into(),
            }),
        }
    }

    #[staticmethod]
    #[pyo3(signature = (kind, position, pointer_id=0, delta=None, button=None, buttons=0, modifiers=None, pointer_kind="mouse", is_primary=true))]
    pub fn pointer(
        kind: &str,
        position: PyPoint,
        pointer_id: u64,
        delta: Option<PyPoint>,
        button: Option<String>,
        buttons: u8,
        modifiers: Option<PyModifiers>,
        pointer_kind: &str,
        is_primary: bool,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: BindingEvent::Pointer(BindingPointerEvent {
                pointer_id,
                kind: parse_pointer_event_kind(kind)?,
                position: position.into(),
                delta: delta.unwrap_or(PyPoint::new(0.0, 0.0)).into(),
                scroll_delta: None,
                button: button.as_deref().map(parse_pointer_button).transpose()?,
                buttons,
                modifiers: modifiers.unwrap_or_default().into(),
                pointer_kind: parse_pointer_kind(pointer_kind)?,
                is_primary,
            }),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (position, delta, mode="pixels", pointer_id=0, modifiers=None))]
    pub fn scroll(
        position: PyPoint,
        delta: PyPoint,
        mode: &str,
        pointer_id: u64,
        modifiers: Option<PyModifiers>,
    ) -> PyResult<Self> {
        let scroll_delta = match mode {
            "pixels" | "pixel" => BindingScrollDelta::Pixels(delta.into()),
            "lines" | "line" => BindingScrollDelta::Lines(delta.into()),
            _ => {
                return Err(PyValueError::new_err(
                    "scroll mode must be 'pixels' or 'lines'",
                ));
            }
        };
        Ok(Self {
            inner: BindingEvent::Pointer(BindingPointerEvent {
                pointer_id,
                kind: BindingPointerEventKind::Scroll,
                position: position.into(),
                delta: delta.into(),
                scroll_delta: Some(scroll_delta),
                button: None,
                buttons: 0,
                modifiers: modifiers.unwrap_or_default().into(),
                pointer_kind: BindingPointerKind::Mouse,
                is_primary: true,
            }),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (key, state="pressed", code=None, text=None, modifiers=None, repeat=false, is_composing=false))]
    pub fn keyboard(
        key: String,
        state: &str,
        code: Option<String>,
        text: Option<String>,
        modifiers: Option<PyModifiers>,
        repeat: bool,
        is_composing: bool,
    ) -> PyResult<Self> {
        let mut event = BindingKeyboardEvent::new(key, parse_key_state(state)?);
        if let Some(code) = code {
            event.code = code;
        }
        if text.is_some() {
            event.text = text;
        }
        event.modifiers = modifiers.unwrap_or_default().into();
        event.repeat = repeat;
        event.is_composing = is_composing;
        Ok(Self {
            inner: BindingEvent::Keyboard(event),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (kind, text=None, cursor_start=None, cursor_end=None))]
    pub fn ime(
        kind: &str,
        text: Option<String>,
        cursor_start: Option<usize>,
        cursor_end: Option<usize>,
    ) -> PyResult<Self> {
        let inner = match kind {
            "composition_start" | "composition-start" | "start" => {
                BindingImeEvent::CompositionStart
            }
            "composition_update" | "composition-update" | "update" => {
                BindingImeEvent::CompositionUpdate {
                    text: text.unwrap_or_default(),
                    cursor_start,
                    cursor_end,
                }
            }
            "composition_commit" | "composition-commit" | "commit" => {
                BindingImeEvent::CompositionCommit {
                    text: text.unwrap_or_default(),
                }
            }
            "composition_end" | "composition-end" | "end" => BindingImeEvent::CompositionEnd,
            _ => {
                return Err(PyValueError::new_err(
                    "IME kind must be 'composition_start', 'composition_update', 'composition_commit', or 'composition_end'",
                ));
            }
        };
        Ok(Self {
            inner: BindingEvent::Ime(inner),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (kind, value=None, size=None, scale_factor=None, raw_dpi=None, suggested_size=None, position=None))]
    pub fn window(
        kind: &str,
        value: Option<bool>,
        size: Option<PySize>,
        scale_factor: Option<f64>,
        raw_dpi: Option<f32>,
        suggested_size: Option<PySize>,
        position: Option<PyPoint>,
    ) -> PyResult<Self> {
        let inner = match kind {
            "close_requested" | "close-requested" | "close" => BindingWindowEvent::CloseRequested,
            "resized" | "resize" => BindingWindowEvent::Resized(
                size.ok_or_else(|| PyValueError::new_err("resized window events require size"))?
                    .into(),
            ),
            "moved" | "move" => BindingWindowEvent::Moved(
                position
                    .ok_or_else(|| PyValueError::new_err("moved window events require position"))?
                    .into(),
            ),
            "scale_factor_changed" | "scale-factor-changed" => {
                BindingWindowEvent::ScaleFactorChanged {
                    scale_factor: scale_factor.unwrap_or(1.0),
                    raw_dpi,
                    suggested_size: suggested_size.map(Into::into),
                }
            }
            "focused" | "focus" => BindingWindowEvent::Focused(value.unwrap_or(false)),
            "occluded" => BindingWindowEvent::Occluded(value.unwrap_or(false)),
            "redraw_requested" | "redraw-requested" | "redraw" => {
                BindingWindowEvent::RedrawRequested
            }
            _ => {
                return Err(PyValueError::new_err(
                    "window kind must be 'close_requested', 'resized', 'moved', 'scale_factor_changed', 'focused', 'occluded', or 'redraw_requested'",
                ));
            }
        };
        Ok(Self {
            inner: BindingEvent::Window(inner),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (kind, payload=None))]
    pub fn custom(kind: String, payload: Option<String>) -> Self {
        Self {
            inner: BindingEvent::Custom(BindingCustomEvent { kind, payload }),
        }
    }

    #[getter]
    pub fn kind(&self) -> String {
        self.inner.kind().to_string()
    }

    #[getter]
    pub fn action(&self) -> Option<&'static str> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(BindingPointerEventKind::name(event.kind)),
            BindingEvent::Ime(event) => Some(ime_event_kind_name(event)),
            BindingEvent::Window(event) => Some(window_event_kind_name(event)),
            BindingEvent::Custom(_)
            | BindingEvent::Keyboard(_)
            | BindingEvent::RawMouseMotion(_)
            | BindingEvent::Unsupported { .. } => None,
        }
    }

    #[getter]
    pub fn pointer_id(&self) -> Option<u64> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(event.pointer_id),
            _ => None,
        }
    }

    #[getter]
    pub fn position(&self) -> Option<PyPoint> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(event.position.into()),
            BindingEvent::Window(BindingWindowEvent::Moved(position)) => Some((*position).into()),
            _ => None,
        }
    }

    #[getter]
    pub fn delta(&self) -> Option<PyPoint> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(PyPoint::new(event.delta.x, event.delta.y)),
            BindingEvent::RawMouseMotion(event) => Some(PyPoint::new(event.delta.x, event.delta.y)),
            _ => None,
        }
    }

    #[getter]
    pub fn scroll_mode(&self) -> Option<&'static str> {
        match &self.inner {
            BindingEvent::Pointer(event) => match event.scroll_delta {
                Some(BindingScrollDelta::Lines(_)) => Some("lines"),
                Some(BindingScrollDelta::Pixels(_)) => Some("pixels"),
                None => None,
            },
            _ => None,
        }
    }

    #[getter]
    pub fn button(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Pointer(event) => event.button.map(BindingPointerButton::name),
            _ => None,
        }
    }

    #[getter]
    pub fn buttons(&self) -> Option<u8> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(event.buttons),
            _ => None,
        }
    }

    #[getter]
    pub fn modifiers(&self) -> Option<PyModifiers> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(event.modifiers.into()),
            BindingEvent::RawMouseMotion(event) => Some(event.modifiers.into()),
            BindingEvent::Keyboard(event) => Some(event.modifiers.into()),
            _ => None,
        }
    }

    #[getter]
    pub fn device_kind(&self) -> Option<&'static str> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(BindingPointerKind::name(event.pointer_kind)),
            _ => None,
        }
    }

    #[getter]
    pub fn is_primary(&self) -> Option<bool> {
        match &self.inner {
            BindingEvent::Pointer(event) => Some(event.is_primary),
            _ => None,
        }
    }

    #[getter]
    pub fn key(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Keyboard(event) => Some(event.key.clone()),
            _ => None,
        }
    }

    #[getter]
    pub fn code(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Keyboard(event) => Some(event.code.clone()),
            _ => None,
        }
    }

    #[getter]
    pub fn text(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Keyboard(event) => event.text.clone(),
            BindingEvent::Ime(BindingImeEvent::CompositionUpdate { text, .. })
            | BindingEvent::Ime(BindingImeEvent::CompositionCommit { text }) => Some(text.clone()),
            _ => None,
        }
    }

    #[getter]
    pub fn state(&self) -> Option<&'static str> {
        match &self.inner {
            BindingEvent::Keyboard(event) => Some(BindingKeyState::name(event.state)),
            _ => None,
        }
    }

    #[getter]
    pub fn repeat(&self) -> Option<bool> {
        match &self.inner {
            BindingEvent::Keyboard(event) => Some(event.repeat),
            _ => None,
        }
    }

    #[getter]
    pub fn is_composing(&self) -> Option<bool> {
        match &self.inner {
            BindingEvent::Keyboard(event) => Some(event.is_composing),
            _ => None,
        }
    }

    #[getter]
    pub fn custom_kind(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Custom(event) => Some(event.kind.clone()),
            _ => None,
        }
    }

    #[getter]
    pub fn payload(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Custom(event) => event.payload.clone(),
            _ => None,
        }
    }

    #[getter]
    pub fn file_path(&self) -> Option<String> {
        match &self.inner {
            BindingEvent::Window(BindingWindowEvent::ExternalFileHovered(path))
            | BindingEvent::Window(BindingWindowEvent::ExternalFileDropped(path)) => {
                Some(path.clone())
            }
            _ => None,
        }
    }

    fn __repr__(&self) -> String {
        format!("Event(kind='{}')", self.inner.kind())
    }
}

impl PyEvent {
    fn from_binding(inner: BindingEvent) -> Self {
        Self { inner }
    }

    fn binding_event(&self) -> BindingEvent {
        self.inner.clone()
    }
}

#[pyclass(name = "EventContext", module = "sinomo_ui")]
#[derive(Clone)]
pub struct PyEventContext {
    inner: Arc<Mutex<BindingEventContext>>,
}

#[pymethods]
impl PyEventContext {
    #[getter]
    pub fn window_id(&self) -> u64 {
        recover_lock(&self.inner).window_id
    }

    #[getter]
    pub fn widget_id(&self) -> u64 {
        recover_lock(&self.inner).widget_id
    }

    #[getter]
    pub fn bounds(&self) -> PyRect {
        recover_lock(&self.inner).bounds.into()
    }

    #[getter]
    pub fn current_time(&self) -> f64 {
        recover_lock(&self.inner).current_time
    }

    #[getter]
    pub fn phase(&self) -> &'static str {
        recover_lock(&self.inner).phase
    }

    #[getter]
    pub fn focused(&self) -> bool {
        recover_lock(&self.inner).focused
    }

    #[getter]
    pub fn clipboard_text(&self) -> Option<String> {
        recover_lock(&self.inner).clipboard_text.clone()
    }

    pub fn set_handled(&self) {
        recover_lock(&self.inner).set_handled();
    }

    pub fn request_focus(&self) {
        recover_lock(&self.inner).request_focus();
    }

    pub fn clear_focus(&self) {
        recover_lock(&self.inner).clear_focus();
    }

    pub fn request_measure(&self) {
        recover_lock(&self.inner).request_measure();
    }

    pub fn request_arrange(&self) {
        recover_lock(&self.inner).request_arrange();
    }

    #[pyo3(signature = (rect=None))]
    pub fn request_paint(&self, rect: Option<PyRect>) {
        let mut context = recover_lock(&self.inner);
        if let Some(rect) = rect {
            context.request_paint_rect(rect.into());
        } else {
            context.request_paint();
        }
    }

    pub fn request_semantics(&self) {
        recover_lock(&self.inner).request_semantics();
    }

    pub fn request_animation_frame(&self) {
        recover_lock(&self.inner).request_animation_frame();
    }

    pub fn capture_pointer(&self, pointer_id: u64) {
        recover_lock(&self.inner).capture_pointer(pointer_id);
    }

    pub fn release_pointer(&self, pointer_id: u64) {
        recover_lock(&self.inner).release_pointer(pointer_id);
    }

    pub fn set_clipboard_text(&self, text: String) {
        recover_lock(&self.inner).set_clipboard_text(text);
    }
}

impl PyEventContext {
    fn new(inner: BindingEventContext) -> Self {
        Self {
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    fn apply(&self, context: &mut ForeignEventCtx<'_>) {
        recover_lock(&self.inner).apply(context);
    }
}

#[pyclass(name = "Size", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PySize {
    #[pyo3(get)]
    pub width: f32,
    #[pyo3(get)]
    pub height: f32,
}

#[pymethods]
impl PySize {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.width == other.width && self.height == other.height
    }

    fn __hash__(&self) -> u64 {
        hash_floats(&[self.width, self.height])
    }

    #[new]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    fn __repr__(&self) -> String {
        format!("Size({}, {})", self.width, self.height)
    }
}

impl From<Size> for PySize {
    fn from(value: Size) -> Self {
        Self::new(value.width, value.height)
    }
}

impl From<PySize> for Size {
    fn from(value: PySize) -> Self {
        Self::new(value.width, value.height)
    }
}

#[pyclass(name = "Rect", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyRect {
    #[pyo3(get)]
    pub x: f32,
    #[pyo3(get)]
    pub y: f32,
    #[pyo3(get)]
    pub width: f32,
    #[pyo3(get)]
    pub height: f32,
}

#[pymethods]
impl PyRect {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.x == other.x
            && self.y == other.y
            && self.width == other.width
            && self.height == other.height
    }

    fn __hash__(&self) -> u64 {
        hash_floats(&[self.x, self.y, self.width, self.height])
    }

    #[new]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[getter]
    pub const fn origin(&self) -> PyPoint {
        PyPoint::new(self.x, self.y)
    }

    #[getter]
    pub const fn size(&self) -> PySize {
        PySize::new(self.width, self.height)
    }

    fn __repr__(&self) -> String {
        format!(
            "Rect({}, {}, {}, {})",
            self.x, self.y, self.width, self.height
        )
    }
}

impl From<Rect> for PyRect {
    fn from(value: Rect) -> Self {
        Self::new(value.x(), value.y(), value.width(), value.height())
    }
}

impl From<PyRect> for Rect {
    fn from(value: PyRect) -> Self {
        Self::new(value.x, value.y, value.width, value.height)
    }
}

#[pyclass(name = "Path", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyPath {
    inner: Path,
}

#[pymethods]
impl PyPath {
    #[new]
    pub fn new() -> Self {
        Self { inner: Path::new() }
    }

    #[staticmethod]
    pub fn rect(rect: PyRect) -> Self {
        Self {
            inner: Path::rect(rect.into()),
        }
    }

    #[staticmethod]
    pub fn circle(center: PyPoint, radius: f32) -> Self {
        Self {
            inner: Path::circle(center.into(), radius),
        }
    }

    #[staticmethod]
    pub fn rounded_rect(rect: PyRect, radius: f32) -> Self {
        Self {
            inner: Path::rounded_rect(rect.into(), radius),
        }
    }

    #[staticmethod]
    pub fn arc(center: PyPoint, radius: f32, start_angle: f32, sweep_angle: f32) -> Self {
        Self {
            inner: Path::arc(center.into(), radius, start_angle, sweep_angle),
        }
    }

    #[getter]
    pub fn bounds(&self) -> PyRect {
        self.inner.bounds().into()
    }

    #[getter]
    pub fn element_count(&self) -> usize {
        self.inner.elements().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    fn __repr__(&self) -> String {
        format!("Path(elements={})", self.inner.elements().len())
    }
}

impl Default for PyPath {
    fn default() -> Self {
        Self::new()
    }
}

#[pyclass(name = "PathBuilder", module = "sinomo_ui")]
#[derive(Debug, Clone, Default)]
pub struct PyPathBuilder {
    inner: PathBuilder,
}

#[pymethods]
impl PyPathBuilder {
    #[new]
    pub fn new() -> Self {
        Self {
            inner: PathBuilder::new(),
        }
    }

    pub fn move_to(&mut self, point: PyPoint) {
        self.inner.move_to(point.into());
    }

    pub fn line_to(&mut self, point: PyPoint) {
        self.inner.line_to(point.into());
    }

    pub fn quad_to(&mut self, ctrl: PyPoint, to: PyPoint) {
        self.inner.quad_to(ctrl.into(), to.into());
    }

    pub fn cubic_to(&mut self, ctrl1: PyPoint, ctrl2: PyPoint, to: PyPoint) {
        self.inner.cubic_to(ctrl1.into(), ctrl2.into(), to.into());
    }

    pub fn close(&mut self) {
        self.inner.close();
    }

    pub fn push_rect(&mut self, rect: PyRect) {
        self.inner.push_rect(rect.into());
    }

    pub fn push_circle(&mut self, center: PyPoint, radius: f32) {
        self.inner.push_circle(center.into(), radius);
    }

    pub fn push_rounded_rect(&mut self, rect: PyRect, radius: f32) {
        self.inner.push_rounded_rect(rect.into(), radius);
    }

    pub fn push_arc(&mut self, center: PyPoint, radius: f32, start_angle: f32, sweep_angle: f32) {
        self.inner
            .push_arc(center.into(), radius, start_angle, sweep_angle);
    }

    pub fn build(&self) -> PyPath {
        PyPath {
            inner: self.inner.clone().build(),
        }
    }
}

#[pyclass(name = "Transform", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyTransform {
    #[pyo3(get)]
    pub xx: f32,
    #[pyo3(get)]
    pub yx: f32,
    #[pyo3(get)]
    pub xy: f32,
    #[pyo3(get)]
    pub yy: f32,
    #[pyo3(get)]
    pub dx: f32,
    #[pyo3(get)]
    pub dy: f32,
}

#[pymethods]
impl PyTransform {
    #[new]
    pub const fn new(xx: f32, yx: f32, xy: f32, yy: f32, dx: f32, dy: f32) -> Self {
        Self {
            xx,
            yx,
            xy,
            yy,
            dx,
            dy,
        }
    }

    #[staticmethod]
    pub const fn identity() -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    }

    #[staticmethod]
    pub const fn translation(x: f32, y: f32) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    #[staticmethod]
    pub const fn scale(x: f32, y: f32) -> Self {
        Self::new(x, 0.0, 0.0, y, 0.0, 0.0)
    }

    #[staticmethod]
    pub fn rotation(radians: f32) -> Self {
        Transform::rotation(radians).into()
    }

    pub fn then(&self, next: PyTransform) -> Self {
        Transform::from(*self).then(next.into()).into()
    }

    fn __repr__(&self) -> String {
        format!(
            "Transform({}, {}, {}, {}, {}, {})",
            self.xx, self.yx, self.xy, self.yy, self.dx, self.dy
        )
    }
}

impl From<Transform> for PyTransform {
    fn from(value: Transform) -> Self {
        Self::new(value.xx, value.yx, value.xy, value.yy, value.dx, value.dy)
    }
}

impl From<PyTransform> for Transform {
    fn from(value: PyTransform) -> Self {
        Self::new(value.xx, value.yx, value.xy, value.yy, value.dx, value.dy)
    }
}

#[pyclass(name = "Color", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyColor {
    #[pyo3(get)]
    pub red: f32,
    #[pyo3(get)]
    pub green: f32,
    #[pyo3(get)]
    pub blue: f32,
    #[pyo3(get)]
    pub alpha: f32,
}

#[pymethods]
impl PyColor {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.red == other.red
            && self.green == other.green
            && self.blue == other.blue
            && self.alpha == other.alpha
    }

    fn __hash__(&self) -> u64 {
        hash_floats(&[self.red, self.green, self.blue, self.alpha])
    }

    #[new]
    #[pyo3(signature = (red, green, blue, alpha=1.0))]
    pub const fn new(red: f32, green: f32, blue: f32, alpha: f32) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    #[staticmethod]
    #[pyo3(signature = (red, green, blue, alpha=1.0))]
    pub const fn rgba(red: f32, green: f32, blue: f32, alpha: f32) -> Self {
        Self::new(red, green, blue, alpha)
    }

    #[staticmethod]
    pub const fn white() -> Self {
        Self::new(1.0, 1.0, 1.0, 1.0)
    }

    #[staticmethod]
    pub const fn black() -> Self {
        Self::new(0.0, 0.0, 0.0, 1.0)
    }

    fn __repr__(&self) -> String {
        format!(
            "Color({}, {}, {}, {})",
            self.red, self.green, self.blue, self.alpha
        )
    }
}

impl From<PyColor> for Color {
    fn from(value: PyColor) -> Self {
        Self::rgba(value.red, value.green, value.blue, value.alpha)
    }
}

impl From<Color> for PyColor {
    fn from(value: Color) -> Self {
        Self::new(value.red, value.green, value.blue, value.alpha)
    }
}

fn py_loop_mode(value: &str) -> PyResult<sui_crate::LoopMode> {
    binding_loop_mode_from_name(value).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown loop mode '{value}'; expected once, repeat, or ping-pong"
        ))
    })
}

fn py_stagger_origin(value: &str) -> PyResult<sui_crate::StaggerOrigin> {
    binding_stagger_origin_from_name(value).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown stagger origin '{value}'; expected first, last, center, or an item index"
        ))
    })
}

fn py_easing(value: &str) -> PyResult<sui_crate::Easing> {
    binding_easing_from_name(value).ok_or_else(|| {
        PyValueError::new_err(format!(
            "unknown easing '{value}'; expected linear, ease-in, ease-out, or ease-in-out"
        ))
    })
}

#[pyclass(name = "AnimationValue", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyAnimationValue {
    inner: BindingAnimationValue,
}

#[pymethods]
impl PyAnimationValue {
    #[staticmethod]
    pub const fn scalar(value: f32) -> Self {
        Self {
            inner: BindingAnimationValue::scalar(value),
        }
    }

    #[staticmethod]
    pub fn point(value: PyPoint) -> Self {
        Self {
            inner: BindingAnimationValue::point(value.into()),
        }
    }

    #[staticmethod]
    pub fn vector(value: PyPoint) -> Self {
        Self {
            inner: BindingAnimationValue::vector(value.into()),
        }
    }

    #[staticmethod]
    pub fn size(value: PySize) -> Self {
        Self {
            inner: BindingAnimationValue::size(value.into()),
        }
    }

    #[staticmethod]
    pub fn rect(value: PyRect) -> Self {
        Self {
            inner: BindingAnimationValue::rect(value.into()),
        }
    }

    #[staticmethod]
    pub fn color(value: PyColor) -> Self {
        Self {
            inner: BindingAnimationValue::color(value.into()),
        }
    }

    #[staticmethod]
    pub fn transform(value: PyTransform) -> Self {
        Self {
            inner: BindingAnimationValue::transform(value.into()),
        }
    }

    #[getter]
    pub fn kind(&self) -> &'static str {
        self.inner.kind()
    }

    #[getter]
    pub fn scalar_value(&self) -> Option<f32> {
        self.inner.as_scalar()
    }

    #[getter]
    pub fn point_value(&self) -> Option<PyPoint> {
        self.inner.as_point().map(Into::into)
    }

    #[getter]
    pub fn vector_value(&self) -> Option<PyPoint> {
        self.inner
            .as_vector()
            .map(|value| PyPoint::new(value.x, value.y))
    }

    #[getter]
    pub fn size_value(&self) -> Option<PySize> {
        self.inner.as_size().map(Into::into)
    }

    #[getter]
    pub fn rect_value(&self) -> Option<PyRect> {
        self.inner.as_rect().map(Into::into)
    }

    #[getter]
    pub fn color_value(&self) -> Option<PyColor> {
        self.inner.as_color().map(Into::into)
    }

    #[getter]
    pub fn transform_value(&self) -> Option<PyTransform> {
        self.inner.as_transform().map(Into::into)
    }
}

impl From<BindingAnimationValue> for PyAnimationValue {
    fn from(inner: BindingAnimationValue) -> Self {
        Self { inner }
    }
}

#[pyclass(name = "Transition", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyTransition {
    inner: BindingTransition,
}

#[pymethods]
impl PyTransition {
    fn __repr__(&self) -> String {
        format!("Transition({:?})", self.inner)
    }

    #[new]
    #[pyo3(signature = (start, end, duration, *, start_time=0.0, easing="ease-in-out"))]
    pub fn new(
        start: PyRef<'_, PyAnimationValue>,
        end: PyRef<'_, PyAnimationValue>,
        duration: f64,
        start_time: f64,
        easing: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: BindingTransition::new(
                start.inner,
                end.inner,
                start_time,
                duration,
                py_easing(easing)?,
            ),
        })
    }

    pub fn progress(&self, time: f64) -> f32 {
        self.inner.progress(time)
    }

    pub fn sample(&self, time: f64) -> PyAnimationValue {
        self.inner.sample(time).into()
    }

    pub fn is_complete(&self, time: f64) -> bool {
        self.inner.is_complete(time)
    }
}

#[pyclass(name = "Spring", module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PySpring {
    inner: BindingSpring,
}

#[pymethods]
impl PySpring {
    fn __repr__(&self) -> String {
        format!("Spring({:?})", self.inner)
    }

    #[new]
    #[pyo3(signature = (value, *, stiffness=180.0, damping=24.0))]
    pub fn new(value: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            inner: BindingSpring::new(value, stiffness, damping),
        }
    }

    pub fn step(&mut self, target: f32, delta_seconds: f64) -> f32 {
        self.inner.step(target, delta_seconds)
    }

    #[getter]
    pub fn value(&self) -> f32 {
        self.inner.value()
    }

    #[getter]
    pub fn velocity(&self) -> f32 {
        self.inner.velocity()
    }

    #[getter]
    pub fn stiffness(&self) -> f32 {
        self.inner.stiffness()
    }

    #[getter]
    pub fn damping(&self) -> f32 {
        self.inner.damping()
    }
}

#[pyclass(name = "AnimatedValue", module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyAnimatedValue {
    inner: BindingAnimatedValue,
}

#[pymethods]
impl PyAnimatedValue {
    #[new]
    #[pyo3(signature = (initial, *, duration=0.2, easing="ease-in-out"))]
    pub fn new(
        initial: PyRef<'_, PyAnimationValue>,
        duration: f32,
        easing: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: BindingAnimatedValue::new(initial.inner, duration, py_easing(easing)?),
        })
    }

    pub fn set_duration(&mut self, seconds: f32) {
        self.inner.set_duration(seconds);
    }

    pub fn set_easing(&mut self, easing: &str) -> PyResult<()> {
        self.inner.set_easing(py_easing(easing)?);
        Ok(())
    }

    pub fn set_target(&mut self, target: PyRef<'_, PyAnimationValue>) {
        self.inner.set_target(target.inner);
    }

    /// Start toward `target` after `delay` seconds of ticks.
    pub fn set_target_after(&mut self, target: PyRef<'_, PyAnimationValue>, delay: f64) {
        self.inner.set_target_after(target.inner, delay);
    }

    pub fn jump_to(&mut self, value: PyRef<'_, PyAnimationValue>) {
        self.inner.jump_to(value.inner);
    }

    pub fn tick(&mut self, delta_seconds: f32) -> bool {
        self.inner.tick(delta_seconds)
    }

    #[getter]
    pub fn value(&self) -> PyAnimationValue {
        self.inner.value().into()
    }

    #[getter]
    pub fn target(&self) -> PyAnimationValue {
        self.inner.target().into()
    }

    #[getter]
    pub fn is_animating(&self) -> bool {
        self.inner.is_animating()
    }
}

#[pyclass(name = "Keyframe", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyAnimationKeyframe {
    inner: BindingAnimationKeyframe,
}

#[pymethods]
impl PyAnimationKeyframe {
    #[new]
    #[pyo3(signature = (time, value, *, easing="linear"))]
    pub fn new(time: f64, value: PyRef<'_, PyAnimationValue>, easing: &str) -> PyResult<Self> {
        Ok(Self {
            inner: BindingAnimationKeyframe::new(time, value.inner, py_easing(easing)?),
        })
    }

    #[getter]
    pub fn time(&self) -> f64 {
        self.inner.time()
    }

    #[getter]
    pub fn value(&self) -> PyAnimationValue {
        self.inner.value().into()
    }
}

#[pyclass(name = "AnimationTrack", module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationTrack {
    inner: BindingAnimationTrack,
}

#[pymethods]
impl PyAnimationTrack {
    #[new]
    pub fn new(target: String, property: String) -> Self {
        Self {
            inner: BindingAnimationTrack::new(target, property),
        }
    }

    pub fn add_keyframe(&mut self, keyframe: PyRef<'_, PyAnimationKeyframe>) {
        self.inner.add_keyframe(keyframe.inner);
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.inner.set_enabled(enabled);
    }

    pub fn sample(&self, time: f64) -> Option<PyAnimationValue> {
        self.inner.sample(time).map(Into::into)
    }

    #[getter]
    pub fn target(&self) -> String {
        self.inner.target().to_owned()
    }

    #[getter]
    pub fn property(&self) -> String {
        self.inner.property().to_owned()
    }

    #[getter]
    pub fn keyframe_count(&self) -> usize {
        self.inner.keyframe_count()
    }
}

#[pyclass(name = "AnimationClip", module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationClip {
    inner: BindingAnimationClip,
}

#[pymethods]
impl PyAnimationClip {
    #[new]
    pub fn new(id: String, start_time: f64, duration: f64) -> Self {
        Self {
            inner: BindingAnimationClip::new(id, start_time, duration),
        }
    }

    pub fn add_track(&mut self, track: PyRef<'_, PyAnimationTrack>) {
        self.inner.add_track(track.inner.clone());
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.inner.set_enabled(enabled);
    }

    #[getter]
    pub fn id(&self) -> String {
        self.inner.id().to_owned()
    }

    #[getter]
    pub fn start_time(&self) -> f64 {
        self.inner.start_time()
    }

    #[getter]
    pub fn duration(&self) -> f64 {
        self.inner.duration()
    }

    #[getter]
    pub fn track_count(&self) -> usize {
        self.inner.track_count()
    }
}

#[pyclass(name = "AnimationSample", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationSample {
    #[pyo3(get)]
    pub clip_id: String,
    #[pyo3(get)]
    pub target: String,
    #[pyo3(get)]
    pub property: String,
    #[pyo3(get)]
    pub time: f64,
    #[pyo3(get)]
    pub value: PyAnimationValue,
}

impl From<BindingAnimationSample> for PyAnimationSample {
    fn from(value: BindingAnimationSample) -> Self {
        Self {
            clip_id: value.clip_id,
            target: value.target,
            property: value.property,
            time: value.time,
            value: value.value.into(),
        }
    }
}

#[pyclass(name = "AnimationMarker", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationMarker {
    #[pyo3(get)]
    pub name: String,
    #[pyo3(get)]
    pub time: f64,
}

impl From<BindingAnimationMarker> for PyAnimationMarker {
    fn from(value: BindingAnimationMarker) -> Self {
        Self {
            name: value.name,
            time: value.time,
        }
    }
}

#[pyclass(name = "Stagger", module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyStagger {
    inner: BindingStagger,
}

#[pymethods]
impl PyStagger {
    #[new]
    #[pyo3(signature = (interval, *, origin="first", max_delay=None))]
    pub fn new(interval: f64, origin: &str, max_delay: Option<f64>) -> PyResult<Self> {
        let mut inner = BindingStagger::new(interval);
        inner.set_origin(py_stagger_origin(origin)?);
        inner.set_max_delay(max_delay);
        Ok(Self { inner })
    }

    /// The delay in seconds for item `index` of `count`.
    pub fn delay(&self, index: usize, count: usize) -> f64 {
        self.inner.delay(index, count)
    }

    #[getter]
    pub fn interval(&self) -> f64 {
        self.inner.interval()
    }
}

#[pyclass(name = "AnimationTimeline", module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationTimeline {
    inner: BindingAnimationTimeline,
}

#[pymethods]
impl PyAnimationTimeline {
    #[new]
    pub fn new(duration: f64) -> Self {
        Self {
            inner: BindingAnimationTimeline::new(duration),
        }
    }

    pub fn add_clip(&mut self, clip: PyRef<'_, PyAnimationClip>) {
        self.inner.add_clip(clip.inner.clone());
    }

    pub fn add_marker(&mut self, name: String, time: f64) {
        self.inner.add_marker(name, time);
    }

    #[getter]
    pub fn markers(&self) -> Vec<PyAnimationMarker> {
        self.inner.markers().into_iter().map(Into::into).collect()
    }

    pub fn sample(&self, time: f64) -> Vec<PyAnimationSample> {
        self.inner
            .sample(time)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[getter]
    pub fn duration(&self) -> f64 {
        self.inner.duration()
    }

    #[getter]
    pub fn clip_count(&self) -> usize {
        self.inner.clip_count()
    }
}

#[pyclass(name = "AnimationPlayer", module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationPlayer {
    inner: BindingAnimationPlayer,
}

#[pymethods]
impl PyAnimationPlayer {
    #[new]
    pub fn new(timeline: PyRef<'_, PyAnimationTimeline>) -> Self {
        Self {
            inner: BindingAnimationPlayer::new(&timeline.inner),
        }
    }

    pub fn play(&mut self) {
        self.inner.play();
    }

    pub fn pause(&mut self) {
        self.inner.pause();
    }

    pub fn stop(&mut self) {
        self.inner.stop();
    }

    pub fn seek(&mut self, time: f64) {
        self.inner.seek(time);
    }

    pub fn set_repeat(&mut self, repeat: bool) {
        self.inner.set_repeat(repeat);
    }

    /// Play `"once"`, `"repeat"` from the start, or `"ping-pong"` back and
    /// forth.
    pub fn set_loop_mode(&mut self, mode: &str) -> PyResult<()> {
        self.inner.set_loop_mode(py_loop_mode(mode)?);
        Ok(())
    }

    #[getter]
    pub fn loop_mode(&self) -> &'static str {
        binding_loop_mode_name(self.inner.loop_mode())
    }

    pub fn set_start_delay(&mut self, seconds: f64) {
        self.inner.set_start_delay(seconds);
    }

    pub fn set_loop_delay(&mut self, seconds: f64) {
        self.inner.set_loop_delay(seconds);
    }

    pub fn set_playback_rate(&mut self, rate: f64) {
        self.inner.set_playback_rate(rate);
    }

    /// The markers the playhead passed in the last tick, in order.
    #[getter]
    pub fn passed_markers(&self) -> Vec<PyAnimationMarker> {
        self.inner
            .passed_markers()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    pub fn sample(&self) -> Vec<PyAnimationSample> {
        self.inner.sample().into_iter().map(Into::into).collect()
    }

    pub fn tick(&mut self, delta_seconds: f64) -> Vec<PyAnimationSample> {
        self.inner
            .tick(delta_seconds)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[getter]
    pub fn playhead(&self) -> f64 {
        self.inner.playhead()
    }

    #[getter]
    pub fn is_playing(&self) -> bool {
        self.inner.is_playing()
    }
}

#[pyclass(name = "AnimationDocument", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationDocument {
    inner: BindingAnimationDocument,
}

#[pymethods]
impl PyAnimationDocument {
    #[new]
    pub fn new(name: String, timeline: PyRef<'_, PyAnimationTimeline>) -> Self {
        Self {
            inner: BindingAnimationDocument::new(name, timeline.inner.clone()),
        }
    }

    #[staticmethod]
    pub fn parse(input: &str) -> PyResult<Self> {
        BindingAnimationDocument::parse(input)
            .map(|inner| Self { inner })
            .map_err(PyValueError::new_err)
    }

    #[getter]
    pub fn name(&self) -> String {
        self.inner.name().to_owned()
    }

    #[getter]
    pub fn timeline(&self) -> PyAnimationTimeline {
        PyAnimationTimeline {
            inner: self.inner.timeline(),
        }
    }

    pub fn to_document_format(&self) -> String {
        self.inner.to_document_format()
    }
}

#[pyclass(name = "AnimationEditor", module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyAnimationEditor {
    inner: BindingAnimationEditor,
}

#[pymethods]
impl PyAnimationEditor {
    #[new]
    pub fn new(document: PyRef<'_, PyAnimationDocument>) -> Self {
        Self {
            inner: BindingAnimationEditor::new(document.inner.clone()),
        }
    }

    #[getter]
    pub fn document(&self) -> PyAnimationDocument {
        PyAnimationDocument {
            inner: self.inner.document(),
        }
    }

    pub fn set_playhead(&mut self, time: f64) {
        self.inner.set_playhead(time);
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.inner.set_zoom(zoom);
    }

    pub fn set_scroll(&mut self, scroll: f32) {
        self.inner.set_scroll(scroll);
    }

    #[pyo3(signature = (enabled=true, interval=1.0 / 24.0))]
    pub fn set_snapping(&mut self, enabled: bool, interval: f64) {
        self.inner.set_snapping(enabled, interval);
    }

    pub fn add_keyframe(
        &mut self,
        clip_index: usize,
        track_index: usize,
        keyframe: PyRef<'_, PyAnimationKeyframe>,
    ) -> bool {
        self.inner
            .add_keyframe(clip_index, track_index, keyframe.inner)
    }

    #[pyo3(signature = (clip_index, track_index, keyframe_index, *, easing))]
    pub fn update_keyframe_easing(
        &mut self,
        clip_index: usize,
        track_index: usize,
        keyframe_index: usize,
        easing: &str,
    ) -> PyResult<bool> {
        Ok(self.inner.update_keyframe_easing(
            clip_index,
            track_index,
            keyframe_index,
            py_easing(easing)?,
        ))
    }

    pub fn remove_keyframe(
        &mut self,
        clip_index: usize,
        track_index: usize,
        keyframe_index: usize,
    ) -> bool {
        self.inner
            .remove_keyframe(clip_index, track_index, keyframe_index)
    }

    pub fn add_marker(&mut self, name: String, time: f64) -> bool {
        self.inner.add_marker(name, time)
    }

    pub fn move_marker(&mut self, index: usize, time: f64) -> bool {
        self.inner.move_marker(index, time)
    }

    pub fn rename_marker(&mut self, index: usize, name: String) -> bool {
        self.inner.rename_marker(index, name)
    }

    pub fn remove_marker(&mut self, index: usize) -> bool {
        self.inner.remove_marker(index)
    }

    pub fn undo(&mut self) -> bool {
        self.inner.undo()
    }

    pub fn redo(&mut self) -> bool {
        self.inner.redo()
    }

    #[getter]
    pub fn can_undo(&self) -> bool {
        self.inner.can_undo()
    }

    #[getter]
    pub fn can_redo(&self) -> bool {
        self.inner.can_redo()
    }

    #[getter]
    pub fn playhead(&self) -> f64 {
        self.inner.playhead()
    }

    #[getter]
    pub fn zoom(&self) -> f32 {
        self.inner.zoom()
    }

    #[getter]
    pub fn scroll(&self) -> f32 {
        self.inner.scroll()
    }
}

#[pyclass(name = "Shadow", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyShadow {
    #[pyo3(get)]
    pub offset_x: f32,
    #[pyo3(get)]
    pub offset_y: f32,
    #[pyo3(get)]
    pub blur: f32,
    #[pyo3(get)]
    pub spread: f32,
    #[pyo3(get)]
    pub color: PyColor,
    pub placement: sui_crate::ShadowPlacement,
}

#[pymethods]
impl PyShadow {
    /// `placement` is `"behind"`, `"outside"` for a glow that leaves the box
    /// clear, or `"inside"` for an inset shadow.
    #[new]
    #[pyo3(signature = (offset_x, offset_y, blur, spread, color, placement = "behind"))]
    pub fn new(
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        spread: f32,
        color: PyColor,
        placement: &str,
    ) -> PyResult<Self> {
        let placement = binding_shadow_placement_from_name(placement).ok_or_else(|| {
            PyValueError::new_err(format!("unknown shadow placement '{placement}'"))
        })?;
        Ok(Self {
            offset_x,
            offset_y,
            blur,
            spread,
            color,
            placement,
        })
    }

    #[getter]
    fn placement(&self) -> &'static str {
        binding_shadow_placement_name(self.placement)
    }

    fn __repr__(&self) -> String {
        format!(
            "Shadow({}, {}, {}, {}, {:?}, placement={:?})",
            self.offset_x,
            self.offset_y,
            self.blur,
            self.spread,
            self.color,
            binding_shadow_placement_name(self.placement)
        )
    }
}

impl From<PyShadow> for ShadowParams {
    fn from(value: PyShadow) -> Self {
        Self::new(
            value.offset_x,
            value.offset_y,
            value.blur,
            value.spread,
            value.color.into(),
        )
        .with_placement(value.placement)
    }
}

#[pyclass(name = "Constraints", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyConstraints {
    #[pyo3(get)]
    pub min: PySize,
    #[pyo3(get)]
    pub max: PySize,
}

#[pymethods]
impl PyConstraints {
    fn __repr__(&self) -> String {
        format!(
            "Constraints(min=Size({}, {}), max=Size({}, {}))",
            self.min.width, self.min.height, self.max.width, self.max.height
        )
    }

    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.min.width == other.min.width
            && self.min.height == other.min.height
            && self.max.width == other.max.width
            && self.max.height == other.max.height
    }

    fn __hash__(&self) -> u64 {
        hash_floats(&[
            self.min.width,
            self.min.height,
            self.max.width,
            self.max.height,
        ])
    }

    #[new]
    pub const fn new(min: PySize, max: PySize) -> Self {
        Self { min, max }
    }

    pub fn clamp(&self, size: PySize) -> PySize {
        self.to_sui().clamp(size.into()).into()
    }

    pub fn loosen(&self) -> Self {
        Self::from(self.to_sui().loosen())
    }
}

impl PyConstraints {
    fn to_sui(self) -> Constraints {
        Constraints::new(self.min.into(), self.max.into())
    }
}

impl From<Constraints> for PyConstraints {
    fn from(value: Constraints) -> Self {
        Self {
            min: value.min.into(),
            max: value.max.into(),
        }
    }
}

#[pyclass(name = "FontHandle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyFontHandle {
    inner: BindingFontHandle,
    family: Option<String>,
}

impl PyFontHandle {
    /// A handle for a font just registered with `app`.
    fn registered(app: &BindingApp, inner: BindingFontHandle) -> Self {
        Self {
            inner,
            family: app.font_family(inner),
        }
    }
}

#[pymethods]
impl PyFontHandle {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.inner == other.inner
    }

    fn __hash__(&self) -> u64 {
        hash_value(&self.inner)
    }

    #[new]
    pub const fn new(raw: u64) -> Self {
        Self {
            inner: BindingFontHandle::new(raw),
            family: None,
        }
    }

    #[getter]
    pub const fn id(&self) -> u64 {
        self.inner.get()
    }

    /// The registered font's family name, when the font names one; `None`
    /// for handles made from an id.
    #[getter]
    pub fn family(&self) -> Option<String> {
        self.family.clone()
    }

    fn __repr__(&self) -> String {
        format!("FontHandle({})", self.inner.get())
    }
}

include!("generated_widgets.rs");

mod callback_errors;
mod document_style;

#[pyclass(name = "ImageHandle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyImageHandle {
    inner: BindingImageHandle,
}

#[pymethods]
impl PyImageHandle {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.inner == other.inner
    }

    fn __hash__(&self) -> u64 {
        hash_value(&self.inner)
    }

    #[new]
    pub const fn new(raw: u64) -> Self {
        Self {
            inner: BindingImageHandle::new(raw),
        }
    }

    #[staticmethod]
    pub const fn local(slot: u64) -> Self {
        Self {
            inner: BindingImageHandle::local(slot),
        }
    }

    #[getter]
    pub const fn id(&self) -> u64 {
        self.inner.get()
    }

    #[getter]
    pub const fn local_slot(&self) -> Option<u64> {
        self.inner.local_slot()
    }

    fn __repr__(&self) -> String {
        format!("ImageHandle({})", self.inner.get())
    }
}

#[derive(Clone)]
struct PendingPaintImage {
    slot: u64,
    image: RegisteredImage,
}

#[pyclass(name = "Paint", module = "sinomo_ui")]
#[derive(Clone)]
pub struct PyPaint {
    builder: Arc<Mutex<PaintCommandBuilder>>,
    images: Arc<Mutex<Vec<PendingPaintImage>>>,
    bounds: PyRect,
}

#[pymethods]
impl PyPaint {
    #[getter]
    pub const fn bounds(&self) -> PyRect {
        self.bounds
    }

    pub fn clear(&self, color: PyColor) -> PyResult<()> {
        self.with_builder(|builder| builder.clear(color.into()).map(|_| ()))
    }

    pub fn fill_rect(&self, rect: PyRect, color: PyColor) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .fill_rect(rect.into(), Color::from(color))
                .map(|_| ())
        })
    }

    #[pyo3(signature = (rect, color, width=1.0))]
    pub fn stroke_rect(&self, rect: PyRect, color: PyColor, width: f32) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .stroke_rect(rect.into(), Color::from(color), StrokeStyle::new(width))
                .map(|_| ())
        })
    }

    pub fn fill_path(&self, path: PyRef<'_, PyPath>, color: PyColor) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .fill_path(path.inner.clone(), Color::from(color))
                .map(|_| ())
        })
    }

    #[pyo3(signature = (path, color, width=1.0))]
    pub fn stroke_path(&self, path: PyRef<'_, PyPath>, color: PyColor, width: f32) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .stroke_path(
                    path.inner.clone(),
                    Color::from(color),
                    StrokeStyle::new(width),
                )
                .map(|_| ())
        })
    }

    #[pyo3(signature = (rect, color, radii=None))]
    pub fn fill_rounded_rect(
        &self,
        rect: PyRect,
        color: PyColor,
        radii: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let radii = py_radii(radii)?;
        self.with_builder(|builder| {
            builder
                .fill_rrect(rect.into(), radii, Color::from(color))
                .map(|_| ())
        })
    }

    #[pyo3(signature = (rect, shadow, radii=None))]
    pub fn draw_shadow(
        &self,
        rect: PyRect,
        shadow: PyShadow,
        radii: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let radii = py_radii(radii)?;
        self.with_builder(|builder| {
            builder
                .draw_shadow(rect.into(), radii, shadow.into())
                .map(|_| ())
        })
    }

    #[pyo3(signature = (rect, color, shadow, radii=None))]
    pub fn fill_rounded_rect_with_shadow(
        &self,
        rect: PyRect,
        color: PyColor,
        shadow: PyShadow,
        radii: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let radii = py_radii(radii)?;
        self.with_builder(|builder| {
            builder
                .fill_rrect_with_shadow(rect.into(), radii, Color::from(color), shadow.into())
                .map(|_| ())
        })
    }

    pub fn fill_bounds(&self, color: PyColor) -> PyResult<()> {
        self.fill_rect(self.bounds, color)
    }

    #[pyo3(signature = (
        rect,
        text,
        color=None,
        font_size=None,
        line_height=None,
        font=None,
        weight=None,
        style=None,
        stretch=None
    ))]
    pub fn draw_text(
        &self,
        rect: PyRect,
        text: String,
        color: Option<PyColor>,
        font_size: Option<f32>,
        line_height: Option<f32>,
        font: Option<PyRef<'_, PyFontHandle>>,
        weight: Option<u16>,
        style: Option<&str>,
        stretch: Option<&str>,
    ) -> PyResult<()> {
        let style = py_text_style(color, font_size, line_height, font, weight, style, stretch)?;
        self.with_builder(|builder| builder.draw_text(rect.into(), text, style).map(|_| ()))
    }

    pub fn draw_shader_rect(&self, rect: PyRect, shader: PyRef<'_, PyShader>) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .draw_binding_shader_rect(rect.into(), shader.inner.clone())
                .map(|_| ())
        })
    }

    pub fn rgba_image(
        &self,
        slot: u64,
        width: u32,
        height: u32,
        pixels: &Bound<'_, PyAny>,
    ) -> PyResult<PyImageHandle> {
        let image = RegisteredImage::from_rgba8(width, height, pixels.extract::<Vec<u8>>()?)
            .map_err(py_runtime_error)?;
        recover_lock(&self.images).push(PendingPaintImage { slot, image });
        Ok(PyImageHandle {
            inner: BindingImageHandle::local(slot),
        })
    }

    pub fn draw_image(&self, rect: PyRect, image: PyRef<'_, PyImageHandle>) -> PyResult<()> {
        self.with_builder(|builder| {
            builder
                .draw_binding_image(rect.into(), image.inner)
                .map(|_| ())
        })
    }

    pub fn draw_image_quad(
        &self,
        points: &Bound<'_, PyAny>,
        image: PyRef<'_, PyImageHandle>,
    ) -> PyResult<()> {
        let points = py_four_points(points)?;
        self.with_builder(|builder| {
            builder
                .draw_binding_image_quad(points, image.inner)
                .map(|_| ())
        })
    }

    pub fn push_clip_rect(&self, rect: PyRect) -> PyResult<()> {
        self.with_builder(|builder| builder.push_clip_rect(rect.into()).map(|_| ()))
    }

    pub fn push_clip_path(&self, path: PyRef<'_, PyPath>) -> PyResult<()> {
        self.with_builder(|builder| builder.push_clip_path(path.inner.clone()).map(|_| ()))
    }

    pub fn pop_clip(&self) -> PyResult<()> {
        self.with_builder(|builder| builder.pop_clip().map(|_| ()))
    }

    pub fn push_transform(&self, transform: PyTransform) -> PyResult<()> {
        self.with_builder(|builder| builder.push_transform(transform.into()).map(|_| ()))
    }

    pub fn pop_transform(&self) -> PyResult<()> {
        self.with_builder(|builder| builder.pop_transform().map(|_| ()))
    }

    pub fn command_count(&self) -> usize {
        recover_lock(&self.builder).command_count()
    }
}

impl PyPaint {
    fn new(bounds: Rect) -> Self {
        Self {
            builder: Arc::new(Mutex::new(PaintCommandBuilder::new())),
            images: Arc::new(Mutex::new(Vec::new())),
            bounds: bounds.into(),
        }
    }

    fn with_builder(
        &self,
        f: impl FnOnce(&mut PaintCommandBuilder) -> Result<(), PaintValidationError>,
    ) -> PyResult<()> {
        f(&mut recover_lock(&self.builder)).map_err(py_value_error)
    }

    fn finish(&self) -> Result<Vec<PaintCommand>, PaintValidationError> {
        std::mem::take(&mut *recover_lock(&self.builder)).finish()
    }

    fn take_images(&self) -> Vec<PendingPaintImage> {
        std::mem::take(&mut *recover_lock(&self.images))
    }
}

#[derive(Clone)]
enum PySemanticsCommand {
    Node(SemanticsNode),
    Child(usize),
}

#[pyclass(name = "Semantics", module = "sinomo_ui")]
#[derive(Clone)]
pub struct PySemantics {
    widget_id: WidgetId,
    commands: Arc<Mutex<Vec<PySemanticsCommand>>>,
    bounds: PyRect,
    focused: bool,
    child_count: usize,
}

#[pymethods]
impl PySemantics {
    #[getter]
    pub const fn bounds(&self) -> PyRect {
        self.bounds
    }

    #[getter]
    pub const fn focused(&self) -> bool {
        self.focused
    }

    #[getter]
    pub const fn child_count(&self) -> usize {
        self.child_count
    }

    #[pyo3(signature = (
        role="generic_container",
        name=None,
        value=None,
        description=None,
        bounds=None,
        disabled=false,
        focused=None,
        hidden=false,
        hovered=false,
        checked=None,
        selected=false,
        expanded=None,
        busy=false,
        min_value=None,
        max_value=None
    ))]
    pub fn node(
        &self,
        role: &str,
        name: Option<String>,
        value: Option<&Bound<'_, PyAny>>,
        description: Option<String>,
        bounds: Option<PyRect>,
        disabled: bool,
        focused: Option<bool>,
        hidden: bool,
        hovered: bool,
        checked: Option<&Bound<'_, PyAny>>,
        selected: bool,
        expanded: Option<bool>,
        busy: bool,
        min_value: Option<f64>,
        max_value: Option<f64>,
    ) -> PyResult<()> {
        let role = binding_semantics_role_from_name(role)
            .ok_or_else(|| PyValueError::new_err(format!("unknown semantics role '{role}'")))?;
        let mut node =
            SemanticsNode::new(self.widget_id, role, bounds.unwrap_or(self.bounds).into());
        node.name = name;
        node.description = description;
        node.value = py_semantics_value(value, min_value, max_value)?;
        node.state.disabled = disabled;
        node.state.focused = focused.unwrap_or(self.focused);
        node.state.hidden = hidden;
        node.state.hovered = hovered;
        node.state.checked = py_toggle_state(checked)?;
        node.state.selected = selected;
        node.state.expanded = expanded;
        node.state.busy = busy;
        recover_lock(&self.commands).push(PySemanticsCommand::Node(node));
        Ok(())
    }

    pub fn child(&self, index: usize) -> bool {
        if index >= self.child_count {
            return false;
        }
        recover_lock(&self.commands).push(PySemanticsCommand::Child(index));
        true
    }
}

impl PySemantics {
    fn new(widget_id: WidgetId, bounds: Rect, focused: bool, child_count: usize) -> Self {
        Self {
            widget_id,
            commands: Arc::new(Mutex::new(Vec::new())),
            bounds: bounds.into(),
            focused,
            child_count,
        }
    }

    fn take_commands(&self) -> Vec<PySemanticsCommand> {
        std::mem::take(&mut *recover_lock(&self.commands))
    }
}

#[pyclass(name = "Shader", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyShader {
    inner: BindingPaintShader,
}

#[pymethods]
impl PyShader {
    #[staticmethod]
    #[pyo3(signature = (source, uniforms=None, textures=None))]
    pub fn wgsl(
        source: String,
        uniforms: Option<&Bound<'_, pyo3::types::PyDict>>,
        textures: Option<&Bound<'_, pyo3::types::PyDict>>,
    ) -> PyResult<Self> {
        let mut values = std::collections::BTreeMap::new();
        if let Some(uniforms) = uniforms {
            for (name, value) in uniforms.iter() {
                let components = if let Ok(x) = value.extract::<f32>() {
                    vec![x]
                } else {
                    value.extract::<Vec<f32>>()?
                };
                values.insert(name.extract::<String>()?, components);
            }
        }
        let mut images = std::collections::BTreeMap::new();
        if let Some(textures) = textures {
            for (name, image) in textures.iter() {
                images.insert(
                    name.extract::<String>()?,
                    image.extract::<PyRef<'_, PyImageHandle>>()?.inner,
                );
            }
        }
        BindingPaintShader::wgsl(source, values, images)
            .map(|inner| Self { inner })
            .map_err(py_value_error)
    }

    #[staticmethod]
    pub fn color_wheel() -> Self {
        Self {
            inner: BindingShader::color_wheel().into(),
        }
    }

    #[staticmethod]
    pub fn hue_bar() -> Self {
        Self {
            inner: BindingShader::hue_bar().into(),
        }
    }

    #[staticmethod]
    #[pyo3(signature = (hue, max_value=1.0, color_space="srgb"))]
    pub fn saturation_value_plane(hue: f32, max_value: f32, color_space: &str) -> PyResult<Self> {
        BindingShader::saturation_value_plane(parse_color_space(color_space)?, hue, max_value)
            .map(Self::from)
            .map_err(py_value_error)
    }

    #[staticmethod]
    #[pyo3(signature = (hue, value, color_space="srgb"))]
    pub fn saturation_bar(hue: f32, value: f32, color_space: &str) -> PyResult<Self> {
        BindingShader::saturation_bar(parse_color_space(color_space)?, hue, value)
            .map(Self::from)
            .map_err(py_value_error)
    }

    #[staticmethod]
    #[pyo3(signature = (hue, saturation, max_value=1.0, color_space="srgb"))]
    pub fn value_bar(
        hue: f32,
        saturation: f32,
        max_value: f32,
        color_space: &str,
    ) -> PyResult<Self> {
        BindingShader::value_bar(parse_color_space(color_space)?, hue, saturation, max_value)
            .map(Self::from)
            .map_err(py_value_error)
    }

    #[staticmethod]
    pub fn alpha_bar(color: PyColor) -> PyResult<Self> {
        BindingShader::alpha_bar(color.into())
            .map(Self::from)
            .map_err(py_value_error)
    }

    #[staticmethod]
    #[pyo3(signature = (color, channel, max_value=1.0))]
    pub fn rgb_channel_bar(color: PyColor, channel: u32, max_value: f32) -> PyResult<Self> {
        BindingShader::rgb_channel_bar(color.into(), channel, max_value)
            .map(Self::from)
            .map_err(py_value_error)
    }
}

impl From<BindingShader> for PyShader {
    fn from(value: BindingShader) -> Self {
        Self {
            inner: value.into(),
        }
    }
}

#[pyclass(name = "Widget", module = "sinomo_ui")]
pub struct PyWidget {
    kind: PyWidgetKind,
}

enum PyWidgetKind {
    Foreign {
        callbacks: Py<PyAny>,
        children: Vec<BindingWidget>,
    },
    Binding(BindingWidget),
}

#[pymethods]
impl PyWidget {
    pub fn transformed(&self, transform: PyTransform) -> PyResult<Self> {
        Ok(Self::from_binding(
            self.binding_widget()?.transformed(transform.into()),
        ))
    }

    pub fn with_hit_test(&self, test: Py<PyAny>) -> PyResult<Self> {
        Ok(Self::from_binding(self.binding_widget()?.with_hit_test(
            move |bounds, point| {
                Python::attach(|py| {
                    test.bind(py)
                        .call1((PyRect::from(bounds), PyPoint::from(point)))
                        .and_then(|v| v.extract::<bool>())
                        .map_err(|e| foreign_py_error(py, e))
                })
            },
        )))
    }

    pub fn with_coordinate_map(&self, to_input: Py<PyAny>, to_output: Py<PyAny>) -> PyResult<Self> {
        fn mapper(
            f: Py<PyAny>,
        ) -> impl Fn(Rect, sui_crate::Point) -> ForeignCallbackResult<sui_crate::Point> {
            move |bounds, point| {
                Python::attach(|py| {
                    let [x, y] = f
                        .bind(py)
                        .call1((PyRect::from(bounds), PyPoint::from(point)))
                        .and_then(|v| v.extract::<[f32; 2]>())
                        .and_then(|pair| {
                            if pair.iter().all(|n| n.is_finite()) {
                                Ok(pair)
                            } else {
                                Err(PyValueError::new_err(
                                    "coordinate map must return two finite numbers",
                                ))
                            }
                        })
                        .map_err(|e| foreign_py_error(py, e))?;
                    Ok(sui_crate::Point::new(x, y))
                })
            }
        }
        let child = self
            .binding_widget()?
            .with_coordinate_map(mapper(to_input), mapper(to_output));
        Ok(Self::from_binding(child))
    }
    fn __repr__(&self) -> String {
        match &self.kind {
            PyWidgetKind::Binding(widget) => {
                // `BindingWidget::Label` or `BindingWidget::Flex { .. }` -> `Label`.
                let debug = format!("{widget:?}");
                let kind = debug
                    .strip_prefix("BindingWidget::")
                    .unwrap_or(&debug)
                    .split(|c: char| !c.is_alphanumeric())
                    .next()
                    .unwrap_or("widget");
                format!("Widget({kind})")
            }
            _ => "Widget(custom)".to_owned(),
        }
    }

    #[new]
    #[pyo3(signature = (callbacks, children=None))]
    pub fn new(callbacks: Py<PyAny>, children: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        Ok(Self {
            kind: PyWidgetKind::Foreign {
                callbacks,
                children: children
                    .map(extract_binding_widgets)
                    .transpose()?
                    .unwrap_or_default(),
            },
        })
    }
}

impl PyWidget {
    fn from_binding(widget: BindingWidget) -> Self {
        Self {
            kind: PyWidgetKind::Binding(widget),
        }
    }

    /// Apply a factory's `semantic_name` argument.
    fn with_semantic_name(self, name: Option<String>) -> PyResult<Self> {
        let Some(name) = name else {
            return Ok(self);
        };
        Ok(Self::from_binding(
            self.binding_widget()?.with_semantic_name(name),
        ))
    }

    /// Apply a factory's `enabled` argument: a bool or a `State`.
    fn with_enabled(self, enabled: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let Some(enabled) = enabled else {
            return Ok(self);
        };
        let enabled = binding_bool_from_py(enabled)?;
        Ok(Self::from_binding(
            self.binding_widget()?.with_enabled(enabled),
        ))
    }

    fn binding_widget(&self) -> PyResult<BindingWidget> {
        match &self.kind {
            PyWidgetKind::Binding(widget) => Ok(widget.clone()),
            PyWidgetKind::Foreign {
                callbacks,
                children,
            } => {
                let callbacks = Python::attach(|py| callbacks.clone_ref(py));
                Ok(BindingWidget::foreign_arc_with_children(
                    Arc::new(PyWidgetCallbacks {
                        callbacks: Mutex::new(callbacks),
                        child_sizes: Mutex::new(Vec::new()),
                    }),
                    children.clone(),
                ))
            }
        }
    }

    fn into_sui_widget(&self) -> PyResult<ForeignWidget> {
        match &self.kind {
            PyWidgetKind::Foreign { callbacks, .. } => {
                let callbacks = Python::attach(|py| callbacks.clone_ref(py));
                Ok(ForeignWidget::new(PyWidgetCallbacks {
                    callbacks: Mutex::new(callbacks),
                    child_sizes: Mutex::new(Vec::new()),
                }))
            }
            PyWidgetKind::Binding(_) => Err(PyValueError::new_err(
                "binding widgets should be rendered through sui.App",
            )),
        }
    }
}

#[pyclass(name = "State", module = "sinomo_ui", from_py_object)]
#[derive(Clone)]
pub struct PyState {
    inner: BindingState,
}

#[pymethods]
impl PyState {
    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let value = binding_value_to_py(py, self.inner.get())?;
        Ok(format!("State({})", value.bind(py).repr()?))
    }

    #[new]
    pub fn new(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self {
            inner: BindingState::new(binding_value_from_py(value)?),
        })
    }

    pub fn get(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        binding_value_to_py(py, self.inner.get())
    }

    pub fn set(&self, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner.set(binding_value_from_py(value)?);
        Ok(())
    }

    pub fn select(&self, py: Python<'_>, selector: Py<PyAny>) -> PyResult<Self> {
        let initial = selector.call1(py, (self.get(py)?,))?;
        let derived = BindingState::new(binding_value_from_py(initial.bind(py))?);
        let derived_for_observer = derived.clone();
        let selector_for_observer = selector.clone_ref(py);
        let subscription = self.inner.observe(move |value| {
            Python::attach(|py| {
                let value = binding_value_to_py(py, value);
                match value.and_then(|value| selector_for_observer.call1(py, (value,))) {
                    Ok(selected) => match binding_value_from_py(selected.bind(py)) {
                        Ok(selected) => derived_for_observer.set(selected),
                        Err(error) => report_callback_error(py, error),
                    },
                    Err(error) => report_callback_error(py, error),
                }
            });
        });
        derived.retain_subscription(subscription);
        Ok(Self { inner: derived })
    }

    pub fn watch(&self, py: Python<'_>, callback: Py<PyAny>) -> PyStateSubscription {
        let callback = callback.clone_ref(py);
        PyStateSubscription {
            inner: Mutex::new(Some(self.inner.observe(move |value| {
                Python::attach(|py| {
                    if let Err(error) = binding_value_to_py(py, value)
                        .and_then(|value| callback.call1(py, (value,)))
                    {
                        report_callback_error(py, error);
                    }
                });
            }))),
        }
    }
}

#[pyclass(name = "StateSubscription", module = "sinomo_ui")]
pub struct PyStateSubscription {
    inner: Mutex<Option<BindingStateSubscription>>,
}

#[pymethods]
impl PyStateSubscription {
    fn __repr__(&self) -> String {
        format!(
            "StateSubscription(active={})",
            if recover_lock(&self.inner).is_some() {
                "True"
            } else {
                "False"
            }
        )
    }

    /// Use the subscription as a context manager; it unsubscribes on exit.
    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __exit__(
        &self,
        _exc_type: Option<&Bound<'_, PyAny>>,
        _exc_value: Option<&Bound<'_, PyAny>>,
        _traceback: Option<&Bound<'_, PyAny>>,
    ) -> bool {
        self.unsubscribe();
        false
    }

    pub fn unsubscribe(&self) -> bool {
        recover_lock(&self.inner)
            .take()
            .is_some_and(|mut subscription| subscription.unsubscribe())
    }
}

#[pyclass(name = "Theme", module = "sinomo_ui", from_py_object)]
#[derive(Clone)]
pub struct PyTheme {
    inner: BindingTheme,
}

#[pymethods]
impl PyTheme {
    #[new]
    #[pyo3(signature = (preset="light", *, accent=None, control_size=None))]
    pub fn new(
        preset: &str,
        accent: Option<PyColor>,
        control_size: Option<&str>,
    ) -> PyResult<Self> {
        let inner = BindingTheme::preset(preset).map_err(PyValueError::new_err)?;
        if let Some(accent) = accent {
            inner.set_accent(accent.into());
        }
        if let Some(control_size) = control_size {
            inner
                .set_control_size(control_size)
                .map_err(PyValueError::new_err)?;
        }
        Ok(Self { inner })
    }

    #[staticmethod]
    pub fn light() -> PyResult<Self> {
        Self::new("light", None, None)
    }

    #[staticmethod]
    pub fn dark() -> PyResult<Self> {
        Self::new("dark", None, None)
    }

    #[staticmethod]
    pub fn neutral() -> PyResult<Self> {
        Self::new("neutral", None, None)
    }

    #[staticmethod]
    pub fn neutral_dark() -> PyResult<Self> {
        Self::new("neutral-dark", None, None)
    }

    #[staticmethod]
    pub fn high_contrast() -> PyResult<Self> {
        Self::new("high-contrast", None, None)
    }

    #[staticmethod]
    pub fn oled() -> PyResult<Self> {
        Self::new("oled", None, None)
    }

    pub fn set_preset(&self, preset: &str) -> PyResult<()> {
        self.inner.set_preset(preset).map_err(PyValueError::new_err)
    }

    pub fn set_accent(&self, color: PyColor) {
        self.inner.set_accent(color.into());
    }

    pub fn set_control_size(&self, size: &str) -> PyResult<()> {
        self.inner
            .set_control_size(size)
            .map_err(PyValueError::new_err)
    }

    pub fn color(&self, name: &str) -> PyResult<PyColor> {
        self.inner
            .color(name)
            .map(PyColor::from)
            .map_err(PyValueError::new_err)
    }

    pub fn set_color(&self, name: &str, color: PyColor) -> PyResult<()> {
        self.inner
            .set_color(name, color.into())
            .map_err(PyValueError::new_err)
    }

    pub fn number(&self, name: &str) -> PyResult<f32> {
        self.inner.number(name).map_err(PyValueError::new_err)
    }

    pub fn set_number(&self, name: &str, value: f32) -> PyResult<()> {
        self.inner
            .set_number(name, value)
            .map_err(PyValueError::new_err)
    }

    #[getter]
    pub fn accent(&self) -> PyColor {
        self.inner.accent().into()
    }
}

#[pyclass(name = "Window", module = "sinomo_ui", from_py_object)]
#[derive(Clone)]
pub struct PyWindow {
    title: String,
    root: Option<BindingWidget>,
    initial_size: Option<Size>,
    initial_position: Option<Point>,
    icon_svg: Option<Vec<u8>>,
    use_default_icon: bool,
}

#[pyclass(name = "RenderOptions", frozen, module = "sinomo_ui", from_py_object)]
#[derive(Debug, Clone, Copy)]
pub struct PyRenderOptions {
    inner: BindingRenderOptions,
}

#[pymethods]
impl PyRenderOptions {
    fn __repr__(&self) -> String {
        format!("RenderOptions({:?})", self.inner)
    }

    #[new]
    #[pyo3(signature = (
        *, feathering=true, feather_width=1.0, optical_text_alignment=true,
        output_color_primaries="auto", dynamic_range="auto", tone_mapping="auto",
        color_management="auto", sdr_content_brightness_nits=203.0,
        use_system_sdr_brightness=true,
        text_coverage="linear", text_compositing="linear", use_system_text_smoothing=true
    ))]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        feathering: bool,
        feather_width: f32,
        optical_text_alignment: bool,
        output_color_primaries: &str,
        dynamic_range: &str,
        tone_mapping: &str,
        color_management: &str,
        sdr_content_brightness_nits: f32,
        use_system_sdr_brightness: bool,
        text_coverage: &str,
        text_compositing: &str,
        use_system_text_smoothing: bool,
    ) -> PyResult<Self> {
        BindingRenderOptions::new(
            feathering,
            feather_width,
            optical_text_alignment,
            output_color_primaries,
            dynamic_range,
            tone_mapping,
            color_management,
            sdr_content_brightness_nits,
            use_system_sdr_brightness,
        )
        .and_then(|options| {
            options.with_text_rendering(text_coverage, text_compositing, use_system_text_smoothing)
        })
        .map(|inner| Self { inner })
        .map_err(PyValueError::new_err)
    }

    #[staticmethod]
    pub fn hdr() -> PyResult<Self> {
        Self::new(
            true,
            1.0,
            true,
            "display-p3",
            "hdr",
            "auto",
            "prefer-hdr",
            203.0,
            true,
            "linear",
            "linear",
            true,
        )
    }

    #[staticmethod]
    pub fn wide_gamut() -> PyResult<Self> {
        Self::new(
            true,
            1.0,
            true,
            "display-p3",
            "auto",
            "auto",
            "prefer-wide-gamut",
            203.0,
            true,
            "linear",
            "linear",
            true,
        )
    }

    #[getter]
    pub fn feathering(&self) -> bool {
        self.inner.feathering_enabled()
    }

    #[getter]
    pub fn feather_width(&self) -> f32 {
        self.inner.feather_width()
    }
}

#[pymethods]
impl PyWindow {
    fn __repr__(&self) -> String {
        format!("Window({:?})", self.title)
    }

    #[new]
    #[pyo3(signature = (title, *, size=None, position=None, icon_svg=None, use_default_icon=true))]
    pub fn new(
        title: String,
        size: Option<PySize>,
        position: Option<PyPoint>,
        icon_svg: Option<Vec<u8>>,
        use_default_icon: bool,
    ) -> PyResult<Self> {
        if icon_svg.is_some() && !use_default_icon {
            return Err(PyValueError::new_err(
                "icon_svg and use_default_icon=False cannot be combined",
            ));
        }
        Ok(Self {
            title,
            root: None,
            initial_size: size.map(Into::into),
            initial_position: position.map(Into::into),
            icon_svg,
            use_default_icon,
        })
    }

    pub fn root(&self, widget: PyRef<'_, PyWidget>) -> PyResult<Self> {
        Ok(Self {
            title: self.title.clone(),
            root: Some(widget.binding_widget()?),
            initial_size: self.initial_size,
            initial_position: self.initial_position,
            icon_svg: self.icon_svg.clone(),
            use_default_icon: self.use_default_icon,
        })
    }
}

impl PyWindow {
    fn to_binding(&self) -> PyResult<BindingWindow> {
        let root = self
            .root
            .clone()
            .ok_or_else(|| PyValueError::new_err("window root has not been set"))?;
        let mut window = BindingWindow::new(self.title.clone(), root);
        if let Some(size) = self.initial_size {
            window = window.with_initial_size(size);
        }
        if let Some(position) = self.initial_position {
            window = window.with_initial_position(position);
        }
        if let Some(svg) = &self.icon_svg {
            window = window.with_icon_svg(svg.clone());
        } else if !self.use_default_icon {
            window = window.without_icon();
        }
        Ok(window)
    }
}

#[pyclass(name = "App", module = "sinomo_ui")]
pub struct PyApp {
    inner: BindingApp,
}

impl PyApp {
    /// Run the desktop event loop with the GIL released. Ctrl+C, or a
    /// callback raising `KeyboardInterrupt` or `SystemExit`, stops the loop
    /// and the exception is re-raised here.
    fn run_loop(&self, py: Python<'_>, on_ready: Option<Py<PyAny>>) -> PyResult<()> {
        // An interrupt raised by a host-driven callback that nothing consumed
        // belongs to the caller, not to the new loop.
        raise_pending_exit()?;
        let app = self.inner.clone();
        let ready_error = Arc::new(Mutex::new(None::<PyErr>));
        let ready_error_for_run = Arc::clone(&ready_error);
        let poller = Arc::new(Mutex::new(None::<SignalPoller>));
        let poller_for_run = Arc::clone(&poller);

        let result = py.detach(move || {
            app.run_with_handle(move |handle| {
                set_active_loop(Some(handle.clone()));
                *recover_lock(&poller_for_run) = Some(start_signal_poller(handle.clone()));
                let Some(on_ready) = on_ready else {
                    return;
                };
                Python::attach(|py| {
                    let call_result = Py::new(
                        py,
                        PyUiHandle {
                            inner: handle.clone(),
                        },
                    )
                    .and_then(|ui| on_ready.call1(py, (ui,)).map(|_| ()));
                    if let Err(error) = call_result {
                        *recover_lock(&ready_error_for_run) = Some(error);
                        handle.request_exit();
                    }
                });
            })
        });

        recover_lock(&poller).take();
        set_active_loop(None);
        raise_pending_exit()?;
        if let Some(error) = recover_lock(&ready_error).take() {
            return Err(error);
        }
        result.map_err(py_runtime_error)
    }
}

#[pymethods]
impl PyApp {
    fn __repr__(&self) -> String {
        format!("App(windows={})", self.inner.window_count())
    }

    #[new]
    #[pyo3(signature = (*, theme=None, render_options=None))]
    pub fn new(theme: Option<PyTheme>, render_options: Option<PyRenderOptions>) -> Self {
        // The package ships Tabler as its icon set.
        sui_tabler::install();
        let mut inner = BindingApp::new();
        if let Some(theme) = theme {
            inner.set_theme(theme.inner);
        }
        if let Some(options) = render_options {
            inner.set_render_options(options.inner);
        }
        Self { inner }
    }

    pub fn window(&mut self, window: PyRef<'_, PyWindow>) -> PyResult<()> {
        self.inner.push_window(window.to_binding()?);
        Ok(())
    }

    pub fn configure_rendering(&mut self, options: PyRenderOptions) {
        self.inner.set_render_options(options.inner);
    }

    pub fn set_theme(&mut self, theme: PyTheme) {
        self.inner.set_theme(theme.inner);
    }

    pub fn on(&mut self, name: String, callback: Py<PyAny>) {
        self.inner.on_message(
            name,
            BindingMessageAction::new(move |payload| {
                Python::attach(|py| {
                    let payload = binding_value_to_py(py, payload)
                        .map_err(|error| foreign_py_error(py, error))?;
                    callback
                        .call1(py, (payload,))
                        .map(|_| ())
                        .map_err(|error| foreign_py_error(py, error))
                })
            }),
        );
    }

    #[pyo3(signature = (index=0))]
    pub fn render(&self, index: usize) -> PyResult<PyRenderSnapshot> {
        self.inner
            .render_window(index)
            .map(PyRenderSnapshot::from)
            .map_err(py_runtime_error)
    }

    pub fn start(&self) -> PyResult<PyRunningApp> {
        self.inner
            .start()
            .map(PyRunningApp::new)
            .map_err(py_runtime_error)
    }

    pub fn rgba_image(
        &mut self,
        width: u32,
        height: u32,
        pixels: &Bound<'_, PyAny>,
    ) -> PyResult<PyImageHandle> {
        self.inner
            .register_rgba_image(width, height, pixels.extract::<Vec<u8>>()?)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn png_image(&mut self, png: &Bound<'_, PyAny>) -> PyResult<PyImageHandle> {
        self.inner
            .register_png_image(png.extract::<Vec<u8>>()?)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn png_file(&mut self, path: &str) -> PyResult<PyImageHandle> {
        let data = fs::read(path).map_err(|error| {
            PyOSError::new_err(format!("failed to read PNG file '{path}': {error}"))
        })?;
        self.inner
            .register_png_image(data)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn svg_image(&mut self, svg: &Bound<'_, PyAny>) -> PyResult<PyImageHandle> {
        self.inner
            .register_svg_image(svg.extract::<Vec<u8>>()?)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn svg_file(&mut self, path: &str) -> PyResult<PyImageHandle> {
        let data = fs::read(path).map_err(|error| {
            PyOSError::new_err(format!("failed to read SVG file '{path}': {error}"))
        })?;
        self.inner
            .register_svg_image(data)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn svg_image_at_size(
        &mut self,
        width: u32,
        height: u32,
        svg: &Bound<'_, PyAny>,
    ) -> PyResult<PyImageHandle> {
        self.inner
            .register_svg_image_at_size(width, height, svg.extract::<Vec<u8>>()?)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn svg_file_at_size(
        &mut self,
        width: u32,
        height: u32,
        path: &str,
    ) -> PyResult<PyImageHandle> {
        let data = fs::read(path).map_err(|error| {
            PyOSError::new_err(format!("failed to read SVG file '{path}': {error}"))
        })?;
        self.inner
            .register_svg_image_at_size(width, height, data)
            .map(|inner| PyImageHandle { inner })
            .map_err(py_runtime_error)
    }

    pub fn font_bytes(&mut self, data: &Bound<'_, PyAny>) -> PyResult<PyFontHandle> {
        self.inner
            .register_font_bytes(data.extract::<Vec<u8>>()?)
            .map(|inner| PyFontHandle::registered(&self.inner, inner))
            .map_err(py_runtime_error)
    }

    pub fn font_file(&mut self, path: &str) -> PyResult<PyFontHandle> {
        let data = fs::read(path).map_err(|error| {
            PyOSError::new_err(format!("failed to read font file '{path}': {error}"))
        })?;
        self.inner
            .register_font_bytes(data)
            .map(|inner| PyFontHandle::registered(&self.inner, inner))
            .map_err(py_runtime_error)
    }

    pub fn run(&self, py: Python<'_>) -> PyResult<()> {
        self.run_loop(py, None)
    }

    pub fn run_with_handle(&self, py: Python<'_>, callback: Py<PyAny>) -> PyResult<()> {
        self.run_loop(py, Some(callback))
    }

    pub fn window_count(&self) -> usize {
        self.inner.window_count()
    }

    pub fn image_resource_count(&self) -> usize {
        self.inner.image_resource_count()
    }

    pub fn font_resource_count(&self) -> usize {
        self.inner.font_resource_count()
    }
}

impl Default for PyApp {
    fn default() -> Self {
        Self::new(None, None)
    }
}

#[pyclass(name = "WindowHandle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyWindowHandle {
    inner: BindingWindowId,
}

#[pymethods]
impl PyWindowHandle {
    fn __eq__(&self, other: PyRef<'_, Self>) -> bool {
        self.inner == other.inner
    }

    fn __hash__(&self) -> u64 {
        hash_value(&self.inner)
    }

    #[new]
    pub fn new(raw: u64) -> Self {
        Self {
            inner: BindingWindowId::new(raw),
        }
    }

    #[getter]
    pub fn id(&self) -> u64 {
        self.inner.get()
    }

    fn __repr__(&self) -> String {
        format!("WindowHandle({})", self.inner.get())
    }
}

impl From<BindingWindowId> for PyWindowHandle {
    fn from(value: BindingWindowId) -> Self {
        Self { inner: value }
    }
}

/// A callback scheduled with `UiHandle.call_later` or `UiHandle.call_every`.
#[pyclass(name = "Timer", module = "sinomo_ui", frozen)]
pub struct PyTimer {
    inner: BindingTimer,
}

#[pymethods]
impl PyTimer {
    /// Stop the timer. A callback already queued for the UI thread still runs.
    pub fn cancel(&self) {
        self.inner.cancel();
    }

    /// Whether the timer can still fire.
    #[getter]
    pub fn active(&self) -> bool {
        self.inner.is_active()
    }

    fn __repr__(&self) -> String {
        format!("Timer(active={})", self.inner.is_active())
    }
}

fn timer_duration(seconds: f64, name: &str) -> PyResult<std::time::Duration> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(PyValueError::new_err(format!(
            "{name} must be a finite, non-negative number of seconds"
        )));
    }
    Ok(std::time::Duration::from_secs_f64(seconds))
}

#[pyclass(name = "UiHandle", module = "sinomo_ui")]
#[derive(Clone)]
pub struct PyUiHandle {
    inner: BindingUiHandle,
}

#[pymethods]
impl PyUiHandle {
    fn __repr__(&self) -> String {
        format!("UiHandle(pending={})", self.inner.pending_count())
    }

    /// Run `callback` on the UI thread after `delay` seconds.
    pub fn call_later(&self, delay: f64, callback: Py<PyAny>) -> PyResult<PyTimer> {
        let delay = timer_duration(delay, "delay")?;
        Ok(PyTimer {
            inner: self.inner.call_later(delay, move || {
                Python::attach(|py| {
                    if let Err(error) = callback.call0(py) {
                        report_callback_error(py, error);
                    }
                });
            }),
        })
    }

    /// Run `callback` on the UI thread every `interval` seconds until the
    /// returned timer is cancelled.
    pub fn call_every(&self, interval: f64, callback: Py<PyAny>) -> PyResult<PyTimer> {
        let interval = timer_duration(interval, "interval")?;
        if interval.is_zero() {
            return Err(PyValueError::new_err("interval must be greater than zero"));
        }
        Ok(PyTimer {
            inner: self.inner.call_every(interval, move || {
                Python::attach(|py| {
                    if let Err(error) = callback.call0(py) {
                        report_callback_error(py, error);
                    }
                });
            }),
        })
    }

    /// Show a native file dialog. `on_result` runs on the UI thread with a
    /// list of chosen paths, or `None` when the user cancels. A failure to
    /// show the dialog is reported like a callback exception.
    #[pyo3(signature = (on_result, mode="open", title=None, filters=None, directory=None, name=None))]
    pub fn show_file_dialog(
        &self,
        on_result: Py<PyAny>,
        mode: &str,
        title: Option<String>,
        filters: Option<Vec<(String, Vec<String>)>>,
        directory: Option<std::path::PathBuf>,
        name: Option<String>,
    ) -> PyResult<()> {
        let mode = binding_file_dialog_mode_from_name(mode).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown file dialog mode '{mode}'; use 'open', 'open-multiple', 'save', \
                 'folder', or 'folders'"
            ))
        })?;
        let mut request = BindingFileDialogRequest::new(mode);
        request.title = title;
        request.filters = filters.unwrap_or_default();
        request.directory = directory;
        request.suggested_name = name;
        self.inner.show_file_dialog(request, move |result| {
            Python::attach(|py| {
                let outcome = result.map_err(PyRuntimeError::new_err).and_then(|paths| {
                    let paths = paths.map(|paths| {
                        paths
                            .iter()
                            .map(|path| path.to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                    });
                    on_result.call1(py, (paths,)).map(|_| ())
                });
                if let Err(error) = outcome {
                    report_callback_error(py, error);
                }
            });
        });
        Ok(())
    }

    /// Ask the running desktop event loop to exit; `App.run` then returns.
    /// Returns `False` when no event loop is running. Safe from any thread.
    pub fn request_exit(&self) -> bool {
        self.inner.request_exit()
    }

    pub fn post(&self, callback: Py<PyAny>) {
        self.inner.post(move || {
            Python::attach(|py| {
                if let Err(error) = callback.call0(py) {
                    report_callback_error(py, error);
                }
            });
        });
    }

    pub fn pending_count(&self) -> usize {
        self.inner.pending_count()
    }

    pub fn emit(&self, name: String, payload: &Bound<'_, PyAny>) -> PyResult<bool> {
        Ok(self.inner.emit(name, binding_value_from_py(payload)?))
    }
}

impl From<BindingUiHandle> for PyUiHandle {
    fn from(value: BindingUiHandle) -> Self {
        Self { inner: value }
    }
}

#[pyclass(name = "RunningApp", module = "sinomo_ui", unsendable)]
pub struct PyRunningApp {
    inner: RefCell<BindingRuntime>,
}

#[pyclass(name = "FrameTiming", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyFrameTiming {
    #[pyo3(get)]
    pub phase: String,
    #[pyo3(get)]
    pub duration_ms: f64,
}

impl From<BindingFrameTiming> for PyFrameTiming {
    fn from(value: BindingFrameTiming) -> Self {
        Self {
            phase: value.phase,
            duration_ms: value.duration_ms,
        }
    }
}

#[pyclass(name = "WidgetTiming", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyWidgetTiming {
    #[pyo3(get)]
    pub widget_id: u64,
    #[pyo3(get)]
    pub widget_name: String,
    #[pyo3(get)]
    pub phase: String,
    #[pyo3(get)]
    pub duration_ms: f64,
    #[pyo3(get)]
    pub calls: usize,
}

impl From<BindingWidgetTiming> for PyWidgetTiming {
    fn from(value: BindingWidgetTiming) -> Self {
        Self {
            widget_id: value.widget_id,
            widget_name: value.widget_name,
            phase: value.phase,
            duration_ms: value.duration_ms,
            calls: value.calls,
        }
    }
}

#[pyclass(name = "EventRouteTrace", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyEventRouteTrace {
    #[pyo3(get)]
    pub sequence: u64,
    #[pyo3(get)]
    pub event_kind: String,
    #[pyo3(get)]
    pub target_id: u64,
    #[pyo3(get)]
    pub path: Vec<u64>,
    #[pyo3(get)]
    pub handled: bool,
}

impl From<BindingEventRouteTrace> for PyEventRouteTrace {
    fn from(value: BindingEventRouteTrace) -> Self {
        Self {
            sequence: value.sequence,
            event_kind: value.event_kind,
            target_id: value.target_id,
            path: value.path,
            handled: value.handled,
        }
    }
}

#[pyclass(name = "ReactiveInvalidationTrace", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyReactiveInvalidationTrace {
    #[pyo3(get)]
    pub widget_id: u64,
    #[pyo3(get)]
    pub source_name: String,
    #[pyo3(get)]
    pub version: u64,
    #[pyo3(get)]
    pub kind: String,
    #[pyo3(get)]
    pub delivered: bool,
}

impl From<BindingReactiveInvalidationTrace> for PyReactiveInvalidationTrace {
    fn from(value: BindingReactiveInvalidationTrace) -> Self {
        Self {
            widget_id: value.widget_id,
            source_name: value.source_name,
            version: value.version,
            kind: value.kind,
            delivered: value.delivered,
        }
    }
}

#[pyclass(name = "CommandDispatchTrace", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyCommandDispatchTrace {
    #[pyo3(get)]
    pub sequence: u64,
    #[pyo3(get)]
    pub name: String,
    #[pyo3(get)]
    pub payload_type: String,
    #[pyo3(get)]
    pub target: String,
    #[pyo3(get)]
    pub delivery: String,
    #[pyo3(get)]
    pub handlers: Vec<String>,
    #[pyo3(get)]
    pub handled: bool,
    #[pyo3(get)]
    pub delivered: bool,
}

impl From<BindingCommandDispatchTrace> for PyCommandDispatchTrace {
    fn from(value: BindingCommandDispatchTrace) -> Self {
        Self {
            sequence: value.sequence,
            name: value.name,
            payload_type: value.payload_type,
            target: value.target,
            delivery: value.delivery,
            handlers: value.handlers,
            handled: value.handled,
            delivered: value.delivered,
        }
    }
}

#[pyclass(name = "InvalidationTrace", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyInvalidationTrace {
    #[pyo3(get)]
    pub target: String,
    #[pyo3(get)]
    pub kind: String,
    #[pyo3(get)]
    pub source: String,
    #[pyo3(get)]
    pub reason: Option<String>,
}

impl From<BindingInvalidationTrace> for PyInvalidationTrace {
    fn from(value: BindingInvalidationTrace) -> Self {
        Self {
            target: value.target,
            kind: value.kind,
            source: value.source,
            reason: value.reason,
        }
    }
}

#[pyclass(name = "WidgetRebuildTrace", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyWidgetRebuildTrace {
    #[pyo3(get)]
    pub widget_id: u64,
    #[pyo3(get)]
    pub widget_name: String,
    #[pyo3(get)]
    pub reason: String,
}

impl From<BindingWidgetRebuildTrace> for PyWidgetRebuildTrace {
    fn from(value: BindingWidgetRebuildTrace) -> Self {
        Self {
            widget_id: value.widget_id,
            widget_name: value.widget_name,
            reason: value.reason,
        }
    }
}

#[pyclass(name = "InspectorSnapshot", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyInspectorSnapshot {
    #[pyo3(get)]
    pub window_id: u64,
    #[pyo3(get)]
    pub title: String,
    #[pyo3(get)]
    pub tracing_enabled: bool,
    #[pyo3(get)]
    pub focused_widget_id: Option<u64>,
    #[pyo3(get)]
    pub window_focused: bool,
    #[pyo3(get)]
    pub scheduled_phases: Vec<String>,
    #[pyo3(get)]
    pub semantics_count: usize,
    #[pyo3(get)]
    pub semantics_nodes: Vec<PySemanticNode>,
    #[pyo3(get)]
    pub widget_count: usize,
    #[pyo3(get)]
    pub stack_host_count: usize,
    #[pyo3(get)]
    pub overlay_count: usize,
    #[pyo3(get)]
    pub timer_count: usize,
    #[pyo3(get)]
    pub async_task_count: usize,
    #[pyo3(get)]
    pub requested_animation_frame_count: usize,
    #[pyo3(get)]
    pub widget_diagnostics_count: usize,
    #[pyo3(get)]
    pub event_route_count: usize,
    #[pyo3(get)]
    pub reactive_invalidation_count: usize,
    #[pyo3(get)]
    pub command_dispatch_count: usize,
    #[pyo3(get)]
    pub invalidation_count: usize,
    #[pyo3(get)]
    pub widget_rebuild_count: usize,
    #[pyo3(get)]
    pub frame_timings: Vec<PyFrameTiming>,
    #[pyo3(get)]
    pub widget_timings: Vec<PyWidgetTiming>,
    #[pyo3(get)]
    pub event_routes: Vec<PyEventRouteTrace>,
    #[pyo3(get)]
    pub reactive_invalidations: Vec<PyReactiveInvalidationTrace>,
    #[pyo3(get)]
    pub command_dispatches: Vec<PyCommandDispatchTrace>,
    #[pyo3(get)]
    pub invalidations: Vec<PyInvalidationTrace>,
    #[pyo3(get)]
    pub widget_rebuilds: Vec<PyWidgetRebuildTrace>,
}

impl From<BindingInspectorSnapshot> for PyInspectorSnapshot {
    fn from(value: BindingInspectorSnapshot) -> Self {
        Self {
            window_id: value.window_id,
            title: value.title,
            tracing_enabled: value.tracing_enabled,
            focused_widget_id: value.focused_widget_id,
            window_focused: value.window_focused,
            scheduled_phases: value.scheduled_phases,
            semantics_count: value.semantics_count,
            semantics_nodes: value.semantics_nodes.into_iter().map(Into::into).collect(),
            widget_count: value.widget_count,
            stack_host_count: value.stack_host_count,
            overlay_count: value.overlay_count,
            timer_count: value.timer_count,
            async_task_count: value.async_task_count,
            requested_animation_frame_count: value.requested_animation_frame_count,
            widget_diagnostics_count: value.widget_diagnostics_count,
            event_route_count: value.event_route_count,
            reactive_invalidation_count: value.reactive_invalidation_count,
            command_dispatch_count: value.command_dispatch_count,
            invalidation_count: value.invalidation_count,
            widget_rebuild_count: value.widget_rebuild_count,
            frame_timings: value.frame_timings.into_iter().map(Into::into).collect(),
            widget_timings: value.widget_timings.into_iter().map(Into::into).collect(),
            event_routes: value.event_routes.into_iter().map(Into::into).collect(),
            reactive_invalidations: value
                .reactive_invalidations
                .into_iter()
                .map(Into::into)
                .collect(),
            command_dispatches: value
                .command_dispatches
                .into_iter()
                .map(Into::into)
                .collect(),
            invalidations: value.invalidations.into_iter().map(Into::into).collect(),
            widget_rebuilds: value.widget_rebuilds.into_iter().map(Into::into).collect(),
        }
    }
}

#[pymethods]
impl PyRunningApp {
    pub fn ui_handle(&self) -> PyUiHandle {
        self.inner.borrow().ui_handle().into()
    }

    pub fn drain(&self) -> PyResult<usize> {
        drive(self.inner.borrow_mut().drain_ui_tasks())
    }

    /// Advance host-driven timers and animations to an absolute frame time in seconds.
    pub fn tick(&self, frame_time: f64) -> PyResult<()> {
        self.inner.borrow_mut().tick(frame_time);
        raise_pending_exit()
    }

    /// Dispatch due timer, animation-frame, and wake events and return how
    /// many were dispatched.
    pub fn drain_ready_events(&self) -> PyResult<usize> {
        drive(self.inner.borrow_mut().drain_ready_event_count())
    }

    pub fn request_redraw_all(&self) -> PyResult<()> {
        drive(self.inner.borrow_mut().request_redraw_all())
    }

    pub fn wake_window(&self, window: PyRef<'_, PyWindowHandle>) -> PyResult<()> {
        drive(self.inner.borrow_mut().wake_window(window.inner))
    }

    pub fn handle_event_for(
        &self,
        window: PyRef<'_, PyWindowHandle>,
        event: PyRef<'_, PyEvent>,
    ) -> PyResult<()> {
        drive(
            self.inner
                .borrow_mut()
                .handle_event(window.inner, event.binding_event()),
        )
    }

    pub fn set_render_options(
        &self,
        window: PyRef<'_, PyWindowHandle>,
        options: PyRenderOptions,
    ) -> PyResult<()> {
        self.inner
            .borrow_mut()
            .set_render_options(window.inner, options.inner)
            .map_err(py_runtime_error)
    }

    #[pyo3(signature = (enabled=true, index=0))]
    pub fn set_inspector_tracing(&self, enabled: bool, index: usize) -> PyResult<()> {
        let mut runtime = self.inner.borrow_mut();
        let window = runtime.window_id_at(index).map_err(py_runtime_error)?;
        runtime
            .set_inspector_tracing(window, enabled)
            .map_err(py_runtime_error)
    }

    #[pyo3(signature = (index=0))]
    pub fn inspect(&self, index: usize) -> PyResult<PyInspectorSnapshot> {
        let runtime = self.inner.borrow();
        let window = runtime.window_id_at(index).map_err(py_runtime_error)?;
        runtime
            .inspector_snapshot(window)
            .map(PyInspectorSnapshot::from)
            .map_err(py_runtime_error)
    }

    #[pyo3(signature = (index=0))]
    pub fn render(&self, index: usize) -> PyResult<PyRenderSnapshot> {
        drive(
            self.inner
                .borrow_mut()
                .render_window_at(index)
                .map(PyRenderSnapshot::from),
        )
    }

    pub fn render_window(&self, window: PyRef<'_, PyWindowHandle>) -> PyResult<PyRenderSnapshot> {
        drive(
            self.inner
                .borrow_mut()
                .render_window(window.inner)
                .map(PyRenderSnapshot::from),
        )
    }

    #[pyo3(signature = (index=0))]
    pub fn needs_render(&self, index: usize) -> PyResult<bool> {
        let runtime = self.inner.borrow();
        let window_id = runtime.window_id_at(index).map_err(py_runtime_error)?;
        runtime.needs_render(window_id).map_err(py_runtime_error)
    }

    /// The pointer cursor the window asks for, as a CSS `cursor` keyword.
    #[pyo3(signature = (index=0))]
    pub fn cursor(&self, index: usize) -> PyResult<&'static str> {
        self.inner
            .borrow()
            .cursor_at(index)
            .map_err(py_runtime_error)
    }

    #[pyo3(signature = (index=0))]
    pub fn request_redraw(&self, index: usize) -> PyResult<()> {
        let mut runtime = self.inner.borrow_mut();
        let window_id = runtime.window_id_at(index).map_err(py_runtime_error)?;
        runtime.request_redraw(window_id).map_err(py_runtime_error)
    }

    #[pyo3(signature = (event, index=0))]
    pub fn handle_event(&self, event: PyRef<'_, PyEvent>, index: usize) -> PyResult<()> {
        drive(
            self.inner
                .borrow_mut()
                .handle_event_at(index, event.binding_event()),
        )
    }

    #[pyo3(signature = (node, index=0))]
    pub fn hover(&self, node: PyRef<'_, PySemanticNode>, index: usize) -> PyResult<()> {
        drive(self.inner.borrow_mut().hover_node_at(index, &node.inner))
    }

    #[pyo3(signature = (node, index=0))]
    pub fn click(&self, node: PyRef<'_, PySemanticNode>, index: usize) -> PyResult<()> {
        drive(self.inner.borrow_mut().click_node_at(index, &node.inner))
    }

    #[pyo3(signature = (node, key, index=0))]
    pub fn press(
        &self,
        node: PyRef<'_, PySemanticNode>,
        key: String,
        index: usize,
    ) -> PyResult<()> {
        drive(
            self.inner
                .borrow_mut()
                .press_node_at(index, &node.inner, key),
        )
    }

    #[pyo3(signature = (node, text, index=0))]
    pub fn fill(
        &self,
        node: PyRef<'_, PySemanticNode>,
        text: String,
        index: usize,
    ) -> PyResult<()> {
        drive(
            self.inner
                .borrow_mut()
                .fill_node_at(index, &node.inner, text),
        )
    }

    pub fn window_count(&self) -> usize {
        self.inner.borrow().window_count()
    }

    pub fn window_ids(&self) -> Vec<u64> {
        self.inner
            .borrow()
            .window_ids()
            .into_iter()
            .map(BindingWindowId::get)
            .collect()
    }

    pub fn window_handle(&self, index: usize) -> PyResult<PyWindowHandle> {
        self.inner
            .borrow()
            .window_id_at(index)
            .map(PyWindowHandle::from)
            .map_err(py_runtime_error)
    }

    pub fn pending_count(&self) -> usize {
        self.inner.borrow().pending_ui_task_count()
    }

    /// The host-driven frame time in seconds.
    #[getter]
    pub fn frame_time(&self) -> f64 {
        self.inner.borrow().frame_time()
    }

    /// Move the frame clock forward by `seconds` and run the timers and
    /// animation frames that became due.
    pub fn advance_time(&self, seconds: f64) -> PyResult<()> {
        drive(self.inner.borrow_mut().advance_time(seconds))
    }

    /// Advance time frame by frame until every animation has finished, and
    /// return how many seconds that took. Fails after `limit` seconds.
    #[pyo3(signature = (limit=10.0))]
    pub fn settle_animations(&self, limit: f64) -> PyResult<f64> {
        drive(self.inner.borrow_mut().settle_animations(limit))
    }

    /// Render a window offscreen and return it as PNG data, at the window's
    /// `size` or, without one, its content's size.
    #[pyo3(signature = (index=0))]
    pub fn screenshot_png<'py>(
        &self,
        py: Python<'py>,
        index: usize,
    ) -> PyResult<Bound<'py, pyo3::types::PyBytes>> {
        let mut runtime = self.inner.borrow_mut();
        let window_id = runtime.window_id_at(index).map_err(py_runtime_error)?;
        let png = drive(runtime.capture_png(window_id))?;
        Ok(pyo3::types::PyBytes::new(py, &png))
    }

    /// Render a window offscreen and write it to `path` as a PNG file.
    #[pyo3(signature = (path, index=0))]
    pub fn save_screenshot(
        &self,
        py: Python<'_>,
        path: std::path::PathBuf,
        index: usize,
    ) -> PyResult<()> {
        let png = self.screenshot_png(py, index)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| {
                PyOSError::new_err(format!("failed to create '{}': {error}", parent.display()))
            })?;
        }
        fs::write(&path, png.as_bytes()).map_err(|error| {
            PyOSError::new_err(format!("failed to write '{}': {error}", path.display()))
        })
    }
}

impl PyRunningApp {
    fn new(runtime: BindingRuntime) -> Self {
        Self {
            inner: RefCell::new(runtime),
        }
    }
}

#[pyclass(name = "RendererInteropCapabilities", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyRendererInteropCapabilities {
    inner: RendererInteropCapabilities,
}

#[pymethods]
impl PyRendererInteropCapabilities {
    #[new]
    #[pyo3(signature = (backend, cpu_upload=true, shared_texture=false, shared_render_target=false))]
    pub fn new(
        backend: &str,
        cpu_upload: bool,
        shared_texture: bool,
        shared_render_target: bool,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: RendererInteropCapabilities {
                backend: parse_native_backend(backend)?,
                cpu_upload,
                shared_texture,
                shared_render_target,
            },
        })
    }

    #[staticmethod]
    pub fn cpu_only(backend: &str) -> PyResult<Self> {
        Ok(Self {
            inner: RendererInteropCapabilities::cpu_only(parse_native_backend(backend)?),
        })
    }

    pub fn supports(&self, tier: &str) -> PyResult<bool> {
        Ok(self.inner.supports(parse_interop_tier(tier)?))
    }

    #[getter]
    pub fn backend(&self) -> &'static str {
        native_backend_name(self.inner.backend)
    }

    #[getter]
    pub fn cpu_upload(&self) -> bool {
        self.inner.cpu_upload
    }

    #[getter]
    pub fn shared_texture(&self) -> bool {
        self.inner.shared_texture
    }

    #[getter]
    pub fn shared_render_target(&self) -> bool {
        self.inner.shared_render_target
    }
}

#[pyclass(name = "ExternalBackendHandle", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyExternalBackendHandle {
    inner: ExternalBackendHandle,
}

#[pymethods]
impl PyExternalBackendHandle {
    #[new]
    pub fn new(id: u64) -> Self {
        Self {
            inner: ExternalBackendHandle::new(id),
        }
    }

    #[getter]
    pub fn id(&self) -> u64 {
        self.inner.id()
    }

    #[getter]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

#[pyclass(name = "ExternalSync", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone, Copy)]
pub struct PyExternalSync {
    inner: ExternalSync,
}

#[pymethods]
impl PyExternalSync {
    #[staticmethod]
    pub fn none() -> Self {
        Self {
            inner: ExternalSync::None,
        }
    }

    #[staticmethod]
    pub fn generation(generation: u64) -> Self {
        Self {
            inner: ExternalSync::Generation(generation),
        }
    }

    #[staticmethod]
    pub fn timeline_value(handle: PyRef<'_, PyExternalBackendHandle>, value: u64) -> Self {
        Self {
            inner: ExternalSync::TimelineValue {
                handle: handle.inner,
                value,
            },
        }
    }

    #[staticmethod]
    pub fn fence(handle: PyRef<'_, PyExternalBackendHandle>) -> Self {
        Self {
            inner: ExternalSync::Fence {
                handle: handle.inner,
            },
        }
    }

    #[getter]
    pub fn kind(&self) -> &'static str {
        match self.inner {
            ExternalSync::None => "none",
            ExternalSync::Generation(_) => "generation",
            ExternalSync::TimelineValue { .. } => "timeline_value",
            ExternalSync::Fence { .. } => "fence",
        }
    }
}

#[pyclass(name = "ExternalTextureDescriptor", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyExternalTextureDescriptor {
    inner: ExternalTextureDescriptor,
}

#[pymethods]
impl PyExternalTextureDescriptor {
    #[staticmethod]
    #[pyo3(signature = (size, pixels, generation=0))]
    pub fn cpu_rgba8(size: PySize, pixels: &Bound<'_, PyAny>, generation: u64) -> PyResult<Self> {
        let pixels = pixels.extract::<Vec<u8>>().map_err(|_| {
            PyValueError::new_err("pixels must be a bytes-like object or sequence of bytes")
        })?;
        Ok(Self {
            inner: ExternalTextureDescriptor::cpu_rgba8(size.into(), pixels, generation),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (backend, size, format, handle, sync, color_space="srgb"))]
    pub fn shared_texture(
        backend: &str,
        size: PySize,
        format: &str,
        handle: PyRef<'_, PyExternalBackendHandle>,
        sync: PyRef<'_, PyExternalSync>,
        color_space: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: ExternalTextureDescriptor::SharedTexture {
                backend: parse_native_backend(backend)?,
                size: size.into(),
                format: parse_external_texture_format(format)?,
                color_space: parse_color_space(color_space)?,
                handle: handle.inner,
                sync: sync.inner,
            },
        })
    }

    #[staticmethod]
    #[pyo3(signature = (backend, size, format, handle, sync, color_space="srgb"))]
    pub fn shared_render_target(
        backend: &str,
        size: PySize,
        format: &str,
        handle: PyRef<'_, PyExternalBackendHandle>,
        sync: PyRef<'_, PyExternalSync>,
        color_space: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            inner: ExternalTextureDescriptor::SharedRenderTarget {
                backend: parse_native_backend(backend)?,
                size: size.into(),
                format: parse_external_texture_format(format)?,
                color_space: parse_color_space(color_space)?,
                handle: handle.inner,
                sync: sync.inner,
            },
        })
    }

    pub fn validate(&self) -> PyResult<()> {
        self.inner.validate().map_err(py_external_texture_error)
    }

    #[getter]
    pub fn tier(&self) -> &'static str {
        interop_tier_name(self.inner.tier())
    }

    #[getter]
    pub fn size(&self) -> PySize {
        self.inner.size().into()
    }
}

struct PyWidgetCallbacks {
    callbacks: Mutex<Py<PyAny>>,
    child_sizes: Mutex<Vec<Size>>,
}

impl ForeignWidgetCallbacks for PyWidgetCallbacks {
    fn debug_name(&self, _id: sui_bindings_core::ForeignWidgetId) -> &'static str {
        "sui_python::Widget"
    }

    fn event(
        &self,
        _id: sui_bindings_core::ForeignWidgetId,
        ctx: &mut ForeignEventCtx<'_>,
        event: &Event,
    ) -> ForeignCallbackResult<()> {
        Python::attach(|py| {
            let callbacks = recover_lock(&self.callbacks);
            let object = callbacks.bind(py);
            let py_event = Py::new(py, PyEvent::from_binding(BindingEvent::from(event)))
                .map_err(|error| foreign_py_error(py, error))?;
            let binding_context = PyEventContext::new(BindingEventContext::from_foreign(ctx));
            let result = if object
                .hasattr("event_with_context")
                .map_err(|error| foreign_py_error(py, error))?
            {
                let py_context = Py::new(py, binding_context.clone())
                    .map_err(|error| foreign_py_error(py, error))?;
                object
                    .call_method1("event_with_context", (py_event, py_context))
                    .map_err(|error| foreign_py_error(py, error))?
            } else if object
                .hasattr("event")
                .map_err(|error| foreign_py_error(py, error))?
            {
                object
                    .call_method1("event", (py_event,))
                    .map_err(|error| foreign_py_error(py, error))?
            } else {
                return Ok(());
            };
            if result.extract::<bool>().unwrap_or(false) {
                let mut context = recover_lock(&binding_context.inner);
                context.set_handled();
                context.request_paint();
            }
            binding_context.apply(ctx);
            Ok(())
        })
    }

    fn measure(
        &self,
        _id: sui_bindings_core::ForeignWidgetId,
        ctx: &mut ForeignMeasureCtx<'_>,
        constraints: Constraints,
    ) -> ForeignCallbackResult<Size> {
        let child_constraints = constraints.loosen();
        let child_sizes = (0..ctx.child_count())
            .map(|index| {
                ctx.measure_child(index, child_constraints)
                    .unwrap_or(Size::ZERO)
            })
            .collect::<Vec<_>>();
        *recover_lock(&self.child_sizes) = child_sizes.clone();
        Python::attach(|py| {
            let callbacks = recover_lock(&self.callbacks);
            let object = callbacks.bind(py);
            if object
                .hasattr("measure_with_children")
                .map_err(|error| foreign_py_error(py, error))?
            {
                let sizes = child_sizes
                    .iter()
                    .copied()
                    .map(PySize::from)
                    .collect::<Vec<_>>();
                let value = object
                    .call_method1(
                        "measure_with_children",
                        (PyConstraints::from(constraints), sizes),
                    )
                    .map_err(|error| foreign_py_error(py, error))?;
                return extract_size(&value).map_err(|error| foreign_py_error(py, error));
            }
            if !object
                .hasattr("measure")
                .map_err(|error| foreign_py_error(py, error))?
            {
                let natural = child_sizes.iter().fold(Size::ZERO, |size, child| {
                    Size::new(size.width.max(child.width), size.height + child.height)
                });
                return Ok(constraints.clamp(natural));
            }
            let value = object
                .call_method1("measure", (PyConstraints::from(constraints),))
                .map_err(|error| foreign_py_error(py, error))?;
            extract_size(&value).map_err(|error| foreign_py_error(py, error))
        })
    }

    fn arrange(
        &self,
        _id: sui_bindings_core::ForeignWidgetId,
        ctx: &mut ForeignArrangeCtx<'_>,
        bounds: Rect,
    ) -> ForeignCallbackResult<()> {
        let child_sizes = recover_lock(&self.child_sizes).clone();
        let custom_bounds = Python::attach(|py| {
            let callbacks = recover_lock(&self.callbacks);
            let object = callbacks.bind(py);
            let custom_bounds = || -> PyResult<Option<Vec<PyRect>>> {
                if !object.hasattr("arrange")? {
                    return Ok(None);
                }
                let sizes = child_sizes
                    .iter()
                    .copied()
                    .map(PySize::from)
                    .collect::<Vec<_>>();
                object
                    .call_method1("arrange", (PyRect::from(bounds), sizes))?
                    .extract::<Vec<PyRect>>()
                    .map(Some)
            };
            custom_bounds().map_err(|error| foreign_py_error(py, error))
        })?;

        if let Some(custom_bounds) = custom_bounds {
            if custom_bounds.len() != ctx.child_count() {
                return Err(foreign_contract_error(format!(
                    "arrange returned {} child bounds for {} children",
                    custom_bounds.len(),
                    ctx.child_count()
                )));
            }
            for (index, bounds) in custom_bounds.into_iter().enumerate() {
                ctx.arrange_child(index, bounds.into());
            }
        } else {
            let mut y = bounds.y();
            for index in 0..ctx.child_count() {
                let size = child_sizes.get(index).copied().unwrap_or(Size::ZERO);
                let child_bounds = Rect::new(bounds.x(), y, bounds.width(), size.height);
                ctx.arrange_child(index, child_bounds);
                y += size.height;
            }
        }
        Ok(())
    }

    fn paint(
        &self,
        _id: sui_bindings_core::ForeignWidgetId,
        ctx: &mut ForeignPaintCtx<'_>,
    ) -> ForeignCallbackResult<()> {
        Python::attach(|py| {
            let callbacks = recover_lock(&self.callbacks);
            let object = callbacks.bind(py);
            if !object
                .hasattr("paint")
                .map_err(|error| foreign_py_error(py, error))?
            {
                for index in 0..ctx.child_count() {
                    ctx.paint_child(index);
                }
                return Ok(());
            }
            let paint = PyPaint::new(ctx.bounds());
            let py_paint =
                Py::new(py, paint.clone()).map_err(|error| foreign_py_error(py, error))?;
            object
                .call_method1("paint", (py_paint.clone_ref(py),))
                .map_err(|error| foreign_py_error(py, error))?;
            let mut commands = paint
                .finish()
                .map_err(|error| foreign_py_error(py, py_value_error(error)))?;
            resolve_binding_image_slots(&mut commands, |slot| ctx.widget_image_handle(slot));
            for pending in paint.take_images() {
                ctx.register_image(ctx.widget_image_handle(pending.slot), pending.image);
            }
            ctx.apply_all(commands)
                .map_err(|error| foreign_py_error(py, py_value_error(error)))?;
            for index in 0..ctx.child_count() {
                ctx.paint_child(index);
            }
            Ok(())
        })
    }

    fn semantics(
        &self,
        _id: sui_bindings_core::ForeignWidgetId,
        ctx: &mut ForeignSemanticsCtx<'_>,
    ) -> ForeignCallbackResult<()> {
        Python::attach(|py| {
            let callbacks = recover_lock(&self.callbacks);
            let object = callbacks.bind(py);
            let mut included_children = vec![false; ctx.child_count()];
            if object
                .hasattr("semantics")
                .map_err(|error| foreign_py_error(py, error))?
            {
                let semantics = PySemantics::new(
                    ctx.widget_id(),
                    ctx.bounds(),
                    ctx.is_focused(),
                    ctx.child_count(),
                );
                let py_semantics =
                    Py::new(py, semantics.clone()).map_err(|error| foreign_py_error(py, error))?;
                object
                    .call_method1("semantics", (py_semantics,))
                    .map_err(|error| foreign_py_error(py, error))?;
                for command in semantics.take_commands() {
                    match command {
                        PySemanticsCommand::Node(node) => ctx.push(node),
                        PySemanticsCommand::Child(index) => {
                            ctx.semantics_child(index);
                            if let Some(included) = included_children.get_mut(index) {
                                *included = true;
                            }
                        }
                    }
                }
            } else {
                let name = if object
                    .hasattr("name")
                    .map_err(|error| foreign_py_error(py, error))?
                {
                    Some(
                        object
                            .getattr("name")
                            .and_then(|value| value.extract::<String>())
                            .map_err(|error| foreign_py_error(py, error))?,
                    )
                } else {
                    None
                };
                if name.is_some() {
                    let mut node = SemanticsNode::new(
                        ctx.widget_id(),
                        SemanticsRole::GenericContainer,
                        ctx.bounds(),
                    );
                    node.name = name;
                    ctx.push(node);
                }
            }
            for (index, included) in included_children.into_iter().enumerate() {
                if !included {
                    ctx.semantics_child(index);
                }
            }
            Ok(())
        })
    }
}

#[pyclass(name = "UiTaskQueue", module = "sinomo_ui")]
#[derive(Clone)]
pub struct PyUiTaskQueue {
    inner: UiTaskQueue,
}

#[pymethods]
impl PyUiTaskQueue {
    #[new]
    pub fn new() -> Self {
        Self {
            inner: UiTaskQueue::new(),
        }
    }

    pub fn post(&self, callback: Py<PyAny>) {
        self.inner.post(move || {
            Python::attach(|py| {
                if let Err(error) = callback.call0(py) {
                    report_callback_error(py, error);
                }
            });
        });
    }

    pub fn drain(&self) -> usize {
        self.inner.drain()
    }

    pub fn pending_count(&self) -> usize {
        self.inner.pending_count()
    }
}

impl Default for PyUiTaskQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[pyclass(name = "SemanticNode", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PySemanticNode {
    inner: BindingSemanticNode,
}

#[pymethods]
impl PySemanticNode {
    #[getter]
    pub fn id(&self) -> u64 {
        self.inner.id
    }
    #[getter]
    pub fn parent_id(&self) -> Option<u64> {
        self.inner.parent_id
    }
    #[getter]
    pub fn role(&self) -> String {
        self.inner.role.clone()
    }
    #[getter]
    pub fn name(&self) -> Option<String> {
        self.inner.name.clone()
    }
    #[getter]
    pub fn value(&self) -> Option<String> {
        self.inner.value.clone()
    }
    #[getter]
    pub fn description(&self) -> Option<String> {
        self.inner.description.clone()
    }
    #[getter]
    pub fn bounds(&self) -> PyRect {
        PyRect::new(
            self.inner.x,
            self.inner.y,
            self.inner.width,
            self.inner.height,
        )
    }
    #[getter]
    pub fn center(&self) -> PyPoint {
        self.inner.center().into()
    }
    #[getter]
    pub fn actions(&self) -> Vec<String> {
        self.inner.actions.clone()
    }
    #[getter]
    pub fn checked(&self) -> Option<String> {
        self.inner.checked.clone()
    }
    #[getter]
    pub fn busy(&self) -> bool {
        self.inner.busy
    }
    #[getter]
    pub fn disabled(&self) -> bool {
        self.inner.disabled
    }
    #[getter]
    pub fn focused(&self) -> bool {
        self.inner.focused
    }
    #[getter]
    pub fn hidden(&self) -> bool {
        self.inner.hidden
    }
    #[getter]
    pub fn hovered(&self) -> bool {
        self.inner.hovered
    }
    #[getter]
    pub fn selected(&self) -> bool {
        self.inner.selected
    }
    #[getter]
    pub fn expanded(&self) -> Option<bool> {
        self.inner.expanded
    }
    #[getter]
    pub fn editable(&self) -> bool {
        self.inner.editable
    }
    #[getter]
    pub fn multiline(&self) -> bool {
        self.inner.multiline
    }
    #[getter]
    pub fn visible(&self) -> bool {
        self.inner.visible()
    }
}

impl From<BindingSemanticNode> for PySemanticNode {
    fn from(inner: BindingSemanticNode) -> Self {
        Self { inner }
    }
}

#[pyclass(name = "RenderSnapshot", frozen, module = "sinomo_ui")]
#[derive(Debug, Clone)]
pub struct PyRenderSnapshot {
    #[pyo3(get)]
    pub command_count: usize,
    #[pyo3(get)]
    pub semantics_count: usize,
    #[pyo3(get)]
    pub semantics_nodes: Vec<PySemanticNode>,
    #[pyo3(get)]
    pub semantics_roles: Vec<String>,
    #[pyo3(get)]
    pub semantics_names: Vec<String>,
    #[pyo3(get)]
    pub semantics_values: Vec<String>,
    #[pyo3(get)]
    pub semantics_descriptions: Vec<String>,
    #[pyo3(get)]
    pub semantics_checked: Vec<String>,
    #[pyo3(get)]
    pub semantics_busy: Vec<bool>,
    #[pyo3(get)]
    pub semantics_editable_multiline: Vec<bool>,
    #[pyo3(get)]
    pub semantics_disabled: Vec<bool>,
    #[pyo3(get)]
    pub semantics_focused: Vec<bool>,
    #[pyo3(get)]
    pub semantics_hidden: Vec<bool>,
    #[pyo3(get)]
    pub semantics_hovered: Vec<bool>,
    #[pyo3(get)]
    pub semantics_selected: Vec<bool>,
    #[pyo3(get)]
    pub semantics_expanded: Vec<String>,
    #[pyo3(get)]
    pub fill_rect_count: usize,
    #[pyo3(get)]
    pub draw_image_count: usize,
    #[pyo3(get)]
    pub registered_font_count: usize,
    #[pyo3(get)]
    pub registered_image_count: usize,
}

#[pymethods]
impl PyRenderSnapshot {
    /// Nodes matching every given filter. `within` limits the search to a
    /// node's descendants.
    #[pyo3(signature = (*, role=None, name=None, text=None, description=None, focused=None, visible=true, within=None))]
    pub fn find(
        &self,
        role: Option<String>,
        name: Option<String>,
        text: Option<String>,
        description: Option<String>,
        focused: Option<bool>,
        visible: Option<bool>,
        within: Option<PyRef<'_, PySemanticNode>>,
    ) -> Vec<PySemanticNode> {
        self.inner_snapshot()
            .query(&BindingSemanticQuery {
                role,
                name,
                text,
                description,
                focused,
                visible,
                within: within.map(|node| node.inner.id),
            })
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The one visible node matching every given filter. Raises
    /// `ValueError` when none or several match.
    #[pyo3(signature = (*, role=None, name=None, text=None, description=None, focused=None, within=None))]
    pub fn get_one(
        &self,
        role: Option<String>,
        name: Option<String>,
        text: Option<String>,
        description: Option<String>,
        focused: Option<bool>,
        within: Option<PyRef<'_, PySemanticNode>>,
    ) -> PyResult<PySemanticNode> {
        self.inner_snapshot()
            .query_one(&BindingSemanticQuery {
                role,
                name,
                text,
                description,
                focused,
                visible: Some(true),
                within: within.map(|node| node.inner.id),
            })
            .map(Into::into)
            .map_err(PyValueError::new_err)
    }
}

impl PyRenderSnapshot {
    fn inner_snapshot(&self) -> BindingRenderSnapshot {
        BindingRenderSnapshot {
            command_count: self.command_count,
            semantics_count: self.semantics_count,
            semantics_nodes: self
                .semantics_nodes
                .iter()
                .map(|node| node.inner.clone())
                .collect(),
            semantics_roles: self.semantics_roles.clone(),
            semantics_names: self.semantics_names.clone(),
            semantics_values: self.semantics_values.clone(),
            semantics_descriptions: self.semantics_descriptions.clone(),
            semantics_checked: self.semantics_checked.clone(),
            semantics_busy: self.semantics_busy.clone(),
            semantics_editable_multiline: self.semantics_editable_multiline.clone(),
            semantics_disabled: self.semantics_disabled.clone(),
            semantics_focused: self.semantics_focused.clone(),
            semantics_hidden: self.semantics_hidden.clone(),
            semantics_hovered: self.semantics_hovered.clone(),
            semantics_selected: self.semantics_selected.clone(),
            semantics_expanded: self.semantics_expanded.clone(),
            fill_rect_count: self.fill_rect_count,
            draw_image_count: self.draw_image_count,
            registered_font_count: self.registered_font_count,
            registered_image_count: self.registered_image_count,
        }
    }
}

impl From<BindingRenderSnapshot> for PyRenderSnapshot {
    fn from(value: BindingRenderSnapshot) -> Self {
        Self {
            command_count: value.command_count,
            semantics_count: value.semantics_count,
            semantics_nodes: value.semantics_nodes.into_iter().map(Into::into).collect(),
            semantics_roles: value.semantics_roles,
            semantics_names: value.semantics_names,
            semantics_values: value.semantics_values,
            semantics_descriptions: value.semantics_descriptions,
            semantics_checked: value.semantics_checked,
            semantics_busy: value.semantics_busy,
            semantics_editable_multiline: value.semantics_editable_multiline,
            semantics_disabled: value.semantics_disabled,
            semantics_focused: value.semantics_focused,
            semantics_hidden: value.semantics_hidden,
            semantics_hovered: value.semantics_hovered,
            semantics_selected: value.semantics_selected,
            semantics_expanded: value.semantics_expanded,
            fill_rect_count: value.fill_rect_count,
            draw_image_count: value.draw_image_count,
            registered_font_count: value.registered_font_count,
            registered_image_count: value.registered_image_count,
        }
    }
}

#[pyfunction]
#[pyo3(signature = (widget, event=None))]
pub fn render_widget(
    widget: PyRef<'_, PyWidget>,
    event: Option<PyRef<'_, PyEvent>>,
) -> PyResult<PyRenderSnapshot> {
    let snapshot = render_widget_once(widget, event);
    raise_pending_exit()?;
    snapshot
}

fn render_widget_once(
    widget: PyRef<'_, PyWidget>,
    event: Option<PyRef<'_, PyEvent>>,
) -> PyResult<PyRenderSnapshot> {
    sui_tabler::install();
    if let Ok(binding) = widget.binding_widget() {
        let app = BindingApp::new().with_window(BindingWindow::new("Python widget", binding));
        if let Some(event) = event {
            let mut runtime = app.start().map_err(py_runtime_error)?;
            let window_id = runtime.window_id_at(0).map_err(py_runtime_error)?;
            let _ = runtime.render_window(window_id).map_err(py_runtime_error)?;
            runtime
                .handle_event(window_id, event.binding_event())
                .map_err(py_runtime_error)?;
            return runtime
                .render_window(window_id)
                .map(PyRenderSnapshot::from)
                .map_err(py_runtime_error);
        }
        return app
            .render_window(0)
            .map(PyRenderSnapshot::from)
            .map_err(py_runtime_error);
    }
    let mut runtime = RuntimeApplication::new()
        .window(
            WindowBuilder::new()
                .title("Python widget")
                .root(widget.into_sui_widget()?),
        )
        .build()
        .map_err(py_runtime_error)?;
    let window_id = runtime.window_ids()[0];
    let mut output = runtime.render(window_id).map_err(py_runtime_error)?;
    if let Some(event) = event {
        runtime
            .handle_event(
                window_id,
                event
                    .binding_event()
                    .into_sui_event()
                    .map_err(py_runtime_error)?,
            )
            .map_err(py_runtime_error)?;
        output = runtime.render(window_id).map_err(py_runtime_error)?;
    }
    Ok(BindingRenderSnapshot::from_render_output(&output).into())
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<PyPoint>()?;
    m.add_class::<PyModifiers>()?;
    m.add_class::<PyEvent>()?;
    m.add_class::<PyEventContext>()?;
    m.add_class::<PySize>()?;
    m.add_class::<PyRect>()?;
    m.add_class::<PyPath>()?;
    m.add_class::<PyPathBuilder>()?;
    m.add_class::<PyTransform>()?;
    m.add_class::<PyColor>()?;
    m.add_class::<PyAnimationValue>()?;
    m.add_class::<PyTransition>()?;
    m.add_class::<PySpring>()?;
    m.add_class::<PyAnimatedValue>()?;
    m.add_class::<PyAnimationKeyframe>()?;
    m.add_class::<PyAnimationTrack>()?;
    m.add_class::<PyAnimationClip>()?;
    m.add_class::<PyAnimationSample>()?;
    m.add_class::<PyAnimationMarker>()?;
    m.add_class::<PyStagger>()?;
    m.add_class::<PyAnimationTimeline>()?;
    m.add_class::<PyAnimationPlayer>()?;
    m.add_class::<PyAnimationDocument>()?;
    m.add_class::<PyAnimationEditor>()?;
    m.add_class::<PyShadow>()?;
    m.add_class::<PyConstraints>()?;
    m.add_class::<PyFontHandle>()?;
    m.add_class::<PyImageHandle>()?;
    m.add_class::<PyPaint>()?;
    m.add_class::<PySemantics>()?;
    m.add_class::<PyShader>()?;
    m.add_class::<PyWidget>()?;
    m.add_class::<PyState>()?;
    m.add_class::<PyStateSubscription>()?;
    m.add_class::<PyTheme>()?;
    m.add_class::<PyWindow>()?;
    m.add_class::<PyRenderOptions>()?;
    m.add_class::<PyApp>()?;
    m.add_class::<PyWindowHandle>()?;
    m.add_class::<PyUiHandle>()?;
    m.add_class::<PyTimer>()?;
    m.add_class::<PyRunningApp>()?;
    m.add_class::<PyFrameTiming>()?;
    m.add_class::<PyWidgetTiming>()?;
    m.add_class::<PyEventRouteTrace>()?;
    m.add_class::<PyReactiveInvalidationTrace>()?;
    m.add_class::<PyCommandDispatchTrace>()?;
    m.add_class::<PyInvalidationTrace>()?;
    m.add_class::<PyWidgetRebuildTrace>()?;
    m.add_class::<PyInspectorSnapshot>()?;
    m.add_class::<PyRendererInteropCapabilities>()?;
    m.add_class::<PyExternalBackendHandle>()?;
    m.add_class::<PyExternalSync>()?;
    m.add_class::<PyExternalTextureDescriptor>()?;
    m.add_class::<PyUiTaskQueue>()?;
    m.add_class::<PySemanticNode>()?;
    m.add_class::<PyRenderSnapshot>()?;
    register_generated_python(m)?;
    document_style::register(m)?;
    m.add_function(wrap_pyfunction!(render_widget, m)?)?;
    m.add_function(wrap_pyfunction!(callback_errors::set_exception_handler, m)?)?;
    m.add_function(wrap_pyfunction!(clipboard_text, m)?)?;
    m.add_function(wrap_pyfunction!(set_motion_preference, m)?)?;
    m.add_function(wrap_pyfunction!(set_clipboard_text, m)?)?;
    m.add_function(wrap_pyfunction!(open_url, m)?)?;
    m.add_function(wrap_pyfunction!(set_url_policy, m)?)?;
    m.add_function(wrap_pyfunction!(url_allowed_by_default, m)?)?;
    Ok(())
}

/// Override how much motion the app's animations use: `"full"`, `"reduced"`
/// (fades but no movement), or `"off"`. `None` follows the system setting.
#[pyfunction]
#[pyo3(signature = (preference))]
fn set_motion_preference(preference: Option<&str>) -> PyResult<()> {
    let preference = preference
        .map(|value| {
            binding_motion_preference_from_name(value).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "unknown motion preference '{value}'; use 'full', 'reduced', or 'off'"
                ))
            })
        })
        .transpose()?;
    sui_crate::set_app_motion_preference(preference);
    Ok(())
}

/// Text on the clipboard: the system clipboard on desktop hosts with a
/// display, otherwise process memory shared with the app's widgets.
#[pyfunction]
fn clipboard_text() -> Option<String> {
    binding_clipboard_text()
}

#[pyfunction]
fn set_clipboard_text(text: &str) {
    binding_set_clipboard_text(text);
}

static URL_POLICY: Mutex<Option<Py<PyAny>>> = Mutex::new(None);

/// Open `url` in the default browser or the app registered for its scheme,
/// returning whether a handler accepted it. Only `http`, `https`, and
/// `mailto` URLs open unless `set_url_policy` installed another policy.
#[pyfunction]
fn open_url(py: Python<'_>, url: &str) -> PyResult<bool> {
    let url = url.trim();
    let policy = recover_lock(&URL_POLICY)
        .as_ref()
        .map(|policy| policy.clone_ref(py));
    let allowed = match policy {
        Some(policy) => policy
            .call1(py, (url,))?
            .extract::<bool>(py)
            .map_err(|_| PyTypeError::new_err("the URL policy must return a bool"))?,
        None => binding_url_allowed_by_default(url),
    };
    Ok(allowed && binding_open_url_unchecked(url))
}

/// Decide which URLs `open_url` opens: `policy(url)` returns whether `url`
/// may open. Pass `None` to restore the default, which opens only `http`,
/// `https`, and `mailto` URLs. Returns the previous policy.
#[pyfunction]
#[pyo3(signature = (policy))]
fn set_url_policy(py: Python<'_>, policy: Option<Py<PyAny>>) -> PyResult<Option<Py<PyAny>>> {
    if let Some(policy) = &policy
        && !policy.bind(py).is_callable()
    {
        return Err(PyTypeError::new_err("URL policy must be callable or None"));
    }
    Ok(std::mem::replace(&mut *recover_lock(&URL_POLICY), policy))
}

/// Whether the default policy lets `url` open. Call it from a policy to
/// extend the default instead of replacing it.
#[pyfunction]
fn url_allowed_by_default(url: &str) -> bool {
    binding_url_allowed_by_default(url)
}

/// A hash of float fields that agrees with `==`, so `0.0` and `-0.0` hash
/// alike.
fn hash_floats(values: &[f32]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for value in values {
        let value = if *value == 0.0 { 0.0f32 } else { *value };
        value.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

fn hash_value(value: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn binding_value_from_py(value: &Bound<'_, PyAny>) -> PyResult<BindingValue> {
    if let Ok(value) = value.extract::<bool>() {
        return Ok(BindingValue::Bool(value));
    }
    if let Ok(value) = value.extract::<String>() {
        return Ok(BindingValue::String(value));
    }
    // `int` before `float`: extracting `f64` would also accept integers.
    if value.is_instance_of::<pyo3::types::PyInt>() {
        return value.extract::<i64>().map(BindingValue::Integer);
    }
    if let Ok(value) = value.extract::<f64>() {
        return Ok(BindingValue::Number(value));
    }
    Err(PyValueError::new_err(
        "state values must be bool, str, int, or float",
    ))
}

fn binding_value_to_py(py: Python<'_>, value: BindingValue) -> PyResult<Py<PyAny>> {
    match value {
        BindingValue::String(value) => Ok(value.into_pyobject(py)?.into_any().unbind()),
        BindingValue::Number(value) => Ok(value.into_pyobject(py)?.into_any().unbind()),
        BindingValue::Integer(value) => Ok(value.into_pyobject(py)?.into_any().unbind()),
        BindingValue::Bool(value) => Ok(value.into_pyobject(py)?.to_owned().into_any().unbind()),
    }
}

fn binding_text_from_py(value: &Bound<'_, PyAny>) -> PyResult<BindingText> {
    if let Ok(state) = value.extract::<PyRef<'_, PyState>>() {
        return Ok(BindingText::State(state.inner.clone()));
    }
    Ok(BindingText::Static(
        binding_value_from_py(value)?.as_label_text(),
    ))
}

fn binding_bool_from_py(value: &Bound<'_, PyAny>) -> PyResult<BindingBool> {
    if let Ok(state) = value.extract::<PyRef<'_, PyState>>() {
        return Ok(BindingBool::State(state.inner.clone()));
    }
    if let Ok(value) = value.extract::<bool>() {
        return Ok(BindingBool::Static(value));
    }
    Err(PyValueError::new_err(
        "toggle value must be bool or sui.State",
    ))
}

fn binding_number_from_py(value: &Bound<'_, PyAny>) -> PyResult<BindingNumber> {
    if let Ok(state) = value.extract::<PyRef<'_, PyState>>() {
        return Ok(BindingNumber::State(state.inner.clone()));
    }
    if let Ok(value) = value.extract::<f64>() {
        return Ok(BindingNumber::Static(value));
    }
    Err(PyValueError::new_err(
        "numeric value must be int, float, or sui.State",
    ))
}

fn py_image_fit(value: &str) -> PyResult<BindingImageFit> {
    match value {
        "fill" => Ok(BindingImageFit::Fill),
        "contain" => Ok(BindingImageFit::Contain),
        "cover" => Ok(BindingImageFit::Cover),
        "none" => Ok(BindingImageFit::None),
        _ => Err(PyValueError::new_err(
            "image fit must be 'fill', 'contain', 'cover', or 'none'",
        )),
    }
}

fn py_icon_glyph(value: &str) -> PyResult<sui_crate::IconGlyph> {
    binding_icon_glyph_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown icon glyph '{value}'")))
}

fn py_semantic_tone(value: &str) -> PyResult<sui_crate::SemanticTone> {
    binding_semantic_tone_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown semantic tone '{value}'")))
}

fn py_table_column_alignment(value: &str) -> PyResult<sui_crate::TableColumnAlignment> {
    binding_table_column_alignment_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown table column alignment '{value}'")))
}

fn py_surface_role(value: &str) -> PyResult<sui_crate::SurfaceRole> {
    binding_surface_role_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown surface role '{value}'")))
}

fn py_surface_border(value: &str) -> PyResult<sui_crate::SurfaceBorder> {
    binding_surface_border_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown surface border '{value}'")))
}

fn py_surface_elevation(value: &str) -> PyResult<sui_crate::SurfaceElevation> {
    binding_surface_elevation_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown surface elevation '{value}'")))
}

fn py_alignment(value: &str) -> PyResult<sui_crate::Alignment> {
    binding_alignment_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown alignment '{value}'")))
}

fn py_tooltip_placement(value: &str) -> PyResult<sui_crate::TooltipPlacement> {
    binding_tooltip_placement_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown tooltip placement '{value}'")))
}

fn py_cursor_icon(value: &str) -> PyResult<sui_crate::CursorIcon> {
    binding_cursor_icon_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown cursor '{value}'")))
}

fn py_list_appearance(value: &str) -> PyResult<sui_crate::ListAppearance> {
    binding_list_appearance_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown list appearance '{value}'")))
}

fn py_semantics_role(value: &str) -> PyResult<sui_crate::SemanticsRole> {
    binding_semantics_role_from_name(value)
        .ok_or_else(|| PyValueError::new_err(format!("unknown semantics role '{value}'")))
}

fn py_axis(value: &str) -> PyResult<Axis> {
    match value {
        "horizontal" | "x" | "row" => Ok(Axis::Horizontal),
        "vertical" | "y" | "column" => Ok(Axis::Vertical),
        _ => Err(PyValueError::new_err(
            "axis must be 'horizontal' or 'vertical'",
        )),
    }
}

fn py_scroll_axes(value: &str) -> PyResult<BindingScrollAxes> {
    match value {
        "vertical" | "y" | "column" => Ok(BindingScrollAxes::Vertical),
        "horizontal" | "x" | "row" => Ok(BindingScrollAxes::Horizontal),
        "both" | "xy" | "all" => Ok(BindingScrollAxes::Both),
        _ => Err(PyValueError::new_err(
            "scroll axes must be 'vertical', 'horizontal', or 'both'",
        )),
    }
}

fn extract_binding_widgets(children: &Bound<'_, PyAny>) -> PyResult<Vec<BindingWidget>> {
    children
        .extract::<Vec<PyRef<'_, PyWidget>>>()?
        .iter()
        .map(|widget| widget.binding_widget())
        .collect()
}

fn extract_text_spans(spans: &Bound<'_, PyAny>) -> PyResult<Vec<BindingTextSpan>> {
    Ok(spans
        .extract::<Vec<PyRef<'_, PyTextSpan>>>()?
        .iter()
        .map(|span| span.inner.clone())
        .collect())
}

fn extract_status_bar_segments(
    segments: &Bound<'_, PyAny>,
) -> PyResult<Vec<BindingStatusBarSegment>> {
    Ok(segments
        .extract::<Vec<PyRef<'_, PyStatusBarSegment>>>()?
        .iter()
        .map(|segment| segment.inner.clone())
        .collect())
}

fn extract_segmented_control_items(
    items: &Bound<'_, PyAny>,
) -> PyResult<Vec<BindingSegmentedControlItem>> {
    Ok(items
        .extract::<Vec<PyRef<'_, PySegmentedControlItem>>>()?
        .iter()
        .map(|item| item.inner.clone())
        .collect())
}

fn extract_table_columns(columns: &Bound<'_, PyAny>) -> PyResult<Vec<BindingTableColumn>> {
    Ok(columns
        .extract::<Vec<PyRef<'_, PyTableColumn>>>()?
        .iter()
        .map(|column| column.inner.clone())
        .collect())
}

fn extract_table_rows(rows: &Bound<'_, PyAny>) -> PyResult<Vec<BindingTableRow>> {
    Ok(rows
        .extract::<Vec<PyRef<'_, PyTableRow>>>()?
        .iter()
        .map(|row| row.inner.clone())
        .collect())
}

/// Grid tracks given as numbers (fixed sizes) or strings such as `"auto"`,
/// `"1fr"`, or `"minmax(120, 1fr)"`.
fn py_grid_tracks(tracks: &Bound<'_, PyAny>) -> PyResult<Vec<GridTrack>> {
    tracks
        .try_iter()?
        .map(|track| {
            let track = track?;
            if let Ok(points) = track.extract::<f32>() {
                return Ok(GridTrack::fixed(points.max(0.0)));
            }
            let name = track.extract::<String>().map_err(|_| {
                pyo3::exceptions::PyTypeError::new_err("grid tracks must be numbers or strings")
            })?;
            binding_grid_track_from_name(&name)
                .ok_or_else(|| PyValueError::new_err(format!("unknown grid track '{name}'")))
        })
        .collect()
}

/// List items given as strings or `ListItem` objects.
fn extract_list_items(items: &Bound<'_, PyAny>) -> PyResult<Vec<BindingListItem>> {
    items
        .try_iter()?
        .map(|item| {
            let item = item?;
            if let Ok(label) = item.extract::<String>() {
                return Ok(BindingListItem::new(label));
            }
            item.extract::<PyRef<'_, PyListItem>>()
                .map(|item| item.inner.clone())
                .map_err(|_| {
                    pyo3::exceptions::PyTypeError::new_err("list items must be str or ListItem")
                })
        })
        .collect()
}

fn extract_tree_items(items: &Bound<'_, PyAny>) -> PyResult<Vec<BindingTreeItem>> {
    Ok(items
        .extract::<Vec<PyRef<'_, PyTreeItem>>>()?
        .iter()
        .map(|item| item.inner.clone())
        .collect())
}

fn extract_layer_list_items(items: &Bound<'_, PyAny>) -> PyResult<Vec<BindingLayerListItem>> {
    Ok(items
        .extract::<Vec<PyRef<'_, PyLayerListItem>>>()?
        .iter()
        .map(|item| item.inner.clone())
        .collect())
}

fn extract_menu_items(items: &Bound<'_, PyAny>) -> PyResult<Vec<BindingMenuItem>> {
    Ok(items
        .extract::<Vec<PyRef<'_, PyMenuItem>>>()?
        .iter()
        .map(|item| item.inner.clone())
        .collect())
}

fn extract_tool_palette_items(items: &Bound<'_, PyAny>) -> PyResult<Vec<BindingToolPaletteItem>> {
    Ok(items
        .extract::<Vec<PyRef<'_, PyToolPaletteItem>>>()?
        .iter()
        .map(|item| item.inner.clone())
        .collect())
}

fn extract_color_palette_swatches(
    swatches: &Bound<'_, PyAny>,
) -> PyResult<Vec<BindingColorPaletteSwatch>> {
    Ok(swatches
        .extract::<Vec<PyRef<'_, PyColorPaletteSwatch>>>()?
        .iter()
        .map(|swatch| swatch.inner.clone())
        .collect())
}

fn extract_size(value: &Bound<'_, PyAny>) -> PyResult<Size> {
    if let Ok(size) = value.extract::<PyRef<'_, PySize>>() {
        return Ok(Size::new(size.width, size.height));
    }
    if let Ok((width, height)) = value.extract::<(f32, f32)>() {
        return Ok(Size::new(width, height));
    }
    Err(PyValueError::new_err(
        "measure must return sui.Size or a (width, height) tuple",
    ))
}

fn py_value_error(error: PaintValidationError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn parse_pointer_event_kind(value: &str) -> PyResult<BindingPointerEventKind> {
    BindingPointerEventKind::from_name(value).ok_or_else(|| PyValueError::new_err("pointer event kind must be 'down', 'up', 'move', 'scroll', 'enter', 'leave', or 'cancel'"))
}

fn parse_pointer_button(value: &str) -> PyResult<BindingPointerButton> {
    BindingPointerButton::from_name(value).map_err(PyValueError::new_err)
}

fn parse_pointer_kind(value: &str) -> PyResult<BindingPointerKind> {
    BindingPointerKind::from_name(value).ok_or_else(|| {
        PyValueError::new_err("pointer_kind must be 'mouse', 'touch', 'pen', or 'unknown'")
    })
}

fn parse_key_state(value: &str) -> PyResult<BindingKeyState> {
    BindingKeyState::from_name(value)
        .ok_or_else(|| PyValueError::new_err("key state must be 'pressed' or 'released'"))
}

fn ime_event_kind_name(value: &BindingImeEvent) -> &'static str {
    match value {
        BindingImeEvent::CompositionStart => "composition_start",
        BindingImeEvent::CompositionUpdate { .. } => "composition_update",
        BindingImeEvent::CompositionCommit { .. } => "composition_commit",
        BindingImeEvent::CompositionEnd => "composition_end",
    }
}

fn window_event_kind_name(value: &BindingWindowEvent) -> &'static str {
    match value {
        BindingWindowEvent::CloseRequested => "close_requested",
        BindingWindowEvent::Resized(_) => "resized",
        BindingWindowEvent::Moved(_) => "moved",
        BindingWindowEvent::ScaleFactorChanged { .. } => "scale_factor_changed",
        BindingWindowEvent::Focused(_) => "focused",
        BindingWindowEvent::Occluded(_) => "occluded",
        BindingWindowEvent::SafeAreaChanged { .. } => "safe_area_changed",
        BindingWindowEvent::ExternalFileHovered(_) => "external_file_hovered",
        BindingWindowEvent::ExternalFileHoverCancelled => "external_file_hover_cancelled",
        BindingWindowEvent::ExternalFileDropped(_) => "external_file_dropped",
        BindingWindowEvent::RedrawRequested => "redraw_requested",
    }
}

fn parse_color_space(value: &str) -> PyResult<ColorSpace> {
    match value {
        "srgb" | "sRGB" => Ok(ColorSpace::Srgb),
        "linear-srgb" | "linear_srgb" => Ok(ColorSpace::LinearSrgb),
        "display-p3" | "display_p3" => Ok(ColorSpace::DisplayP3),
        "linear-display-p3" | "linear_display_p3" => Ok(ColorSpace::LinearDisplayP3),
        _ => Err(PyValueError::new_err(
            "color_space must be 'srgb', 'linear-srgb', 'display-p3', or 'linear-display-p3'",
        )),
    }
}

fn py_radii(value: Option<&Bound<'_, PyAny>>) -> PyResult<[f32; 4]> {
    let Some(value) = value else {
        return Ok([0.0; 4]);
    };
    if value.is_none() {
        return Ok([0.0; 4]);
    }
    if let Ok(radius) = value.extract::<f32>() {
        return Ok([radius; 4]);
    }
    let radii = value.extract::<Vec<f32>>()?;
    <[f32; 4]>::try_from(radii)
        .map_err(|_| PyValueError::new_err("radii must be a number or a sequence of four numbers"))
}

fn py_four_points(value: &Bound<'_, PyAny>) -> PyResult<[sui_crate::Point; 4]> {
    let points = value.extract::<Vec<PyPoint>>()?;
    let points = <[PyPoint; 4]>::try_from(points)
        .map_err(|_| PyValueError::new_err("points must contain exactly four sui.Point values"))?;
    Ok(points.map(Into::into))
}

fn py_semantics_value(
    value: Option<&Bound<'_, PyAny>>,
    min_value: Option<f64>,
    max_value: Option<f64>,
) -> PyResult<Option<SemanticsValue>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_none() {
        return Ok(None);
    }
    if let Ok(boolean) = value.extract::<bool>() {
        return Ok(Some(SemanticsValue::Text(boolean.to_string())));
    }
    if let Ok(number) = value.extract::<f64>() {
        if let (Some(min), Some(max)) = (min_value, max_value) {
            return Ok(Some(SemanticsValue::Range {
                value: number,
                min,
                max,
            }));
        }
        return Ok(Some(SemanticsValue::Number(number)));
    }
    if let Ok(text) = value.extract::<String>() {
        return Ok(Some(SemanticsValue::Text(text)));
    }
    Err(PyValueError::new_err(
        "semantics value must be a string, number, bool, or None",
    ))
}

fn py_toggle_state(value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<ToggleState>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_none() {
        return Ok(None);
    }
    if let Ok(checked) = value.extract::<bool>() {
        return Ok(Some(if checked {
            ToggleState::Checked
        } else {
            ToggleState::Unchecked
        }));
    }
    let state = value.extract::<String>()?;
    binding_toggle_state_from_name(&state)
        .map(Some)
        .ok_or_else(|| PyValueError::new_err("checked must be 'checked', 'unchecked', or 'mixed'"))
}

fn py_text_style(
    color: Option<PyColor>,
    font_size: Option<f32>,
    line_height: Option<f32>,
    font: Option<PyRef<'_, PyFontHandle>>,
    weight: Option<u16>,
    style: Option<&str>,
    stretch: Option<&str>,
) -> PyResult<TextStyle> {
    let mut text_style = TextStyle::new(color.map(Into::into).unwrap_or(Color::WHITE));
    if let Some(font_size) = font_size {
        text_style.font_size = font_size;
    }
    if let Some(line_height) = line_height {
        text_style.line_height = line_height;
    }
    if let Some(font) = font {
        text_style.font = Some(font.inner.into_sui());
    }
    if let Some(weight) = weight {
        text_style.weight = FontWeight::new(weight);
    }
    if let Some(style) = style {
        text_style.style = parse_font_style(style)?;
    }
    if let Some(stretch) = stretch {
        text_style.stretch = parse_font_stretch(stretch)?;
    }
    Ok(text_style)
}

fn parse_font_style(value: &str) -> PyResult<FontStyle> {
    match value {
        "normal" => Ok(FontStyle::Normal),
        "italic" => Ok(FontStyle::Italic),
        "oblique" => Ok(FontStyle::Oblique),
        _ => Err(PyValueError::new_err(
            "font style must be 'normal', 'italic', or 'oblique'",
        )),
    }
}

fn parse_font_stretch(value: &str) -> PyResult<FontStretch> {
    match value {
        "ultra_condensed" | "ultra-condensed" => Ok(FontStretch::UltraCondensed),
        "extra_condensed" | "extra-condensed" => Ok(FontStretch::ExtraCondensed),
        "condensed" => Ok(FontStretch::Condensed),
        "semi_condensed" | "semi-condensed" => Ok(FontStretch::SemiCondensed),
        "normal" => Ok(FontStretch::Normal),
        "semi_expanded" | "semi-expanded" => Ok(FontStretch::SemiExpanded),
        "expanded" => Ok(FontStretch::Expanded),
        "extra_expanded" | "extra-expanded" => Ok(FontStretch::ExtraExpanded),
        "ultra_expanded" | "ultra-expanded" => Ok(FontStretch::UltraExpanded),
        _ => Err(PyValueError::new_err("invalid font stretch")),
    }
}

fn parse_native_backend(value: &str) -> PyResult<NativeGraphicsBackend> {
    match value {
        "cpu" => Ok(NativeGraphicsBackend::Cpu),
        "wgpu" => Ok(NativeGraphicsBackend::Wgpu),
        "webgpu" | "web-gpu" | "web_gpu" => Ok(NativeGraphicsBackend::WebGpu),
        "d3d12" => Ok(NativeGraphicsBackend::D3d12),
        "metal" => Ok(NativeGraphicsBackend::Metal),
        "vulkan" => Ok(NativeGraphicsBackend::Vulkan),
        "opengl" | "open-gl" | "open_gl" => Ok(NativeGraphicsBackend::OpenGl),
        "unknown" => Ok(NativeGraphicsBackend::Unknown),
        _ => Err(PyValueError::new_err(
            "backend must be 'cpu', 'wgpu', 'webgpu', 'd3d12', 'metal', 'vulkan', 'opengl', or 'unknown'",
        )),
    }
}

fn native_backend_name(value: NativeGraphicsBackend) -> &'static str {
    match value {
        NativeGraphicsBackend::Cpu => "cpu",
        NativeGraphicsBackend::Wgpu => "wgpu",
        NativeGraphicsBackend::WebGpu => "webgpu",
        NativeGraphicsBackend::D3d12 => "d3d12",
        NativeGraphicsBackend::Metal => "metal",
        NativeGraphicsBackend::Vulkan => "vulkan",
        NativeGraphicsBackend::OpenGl => "opengl",
        NativeGraphicsBackend::Unknown => "unknown",
    }
}

fn parse_interop_tier(value: &str) -> PyResult<RendererInteropTier> {
    match value {
        "cpu_upload" | "cpu-upload" => Ok(RendererInteropTier::CpuUpload),
        "shared_texture" | "shared-texture" => Ok(RendererInteropTier::SharedTexture),
        "shared_render_target" | "shared-render-target" => {
            Ok(RendererInteropTier::SharedRenderTarget)
        }
        _ => Err(PyValueError::new_err(
            "tier must be 'cpu_upload', 'shared_texture', or 'shared_render_target'",
        )),
    }
}

fn interop_tier_name(value: RendererInteropTier) -> &'static str {
    match value {
        RendererInteropTier::CpuUpload => "cpu_upload",
        RendererInteropTier::SharedTexture => "shared_texture",
        RendererInteropTier::SharedRenderTarget => "shared_render_target",
    }
}

fn parse_external_texture_format(value: &str) -> PyResult<ExternalTextureFormat> {
    match value {
        "rgba8unorm" | "rgba8_unorm" | "rgba8" => Ok(ExternalTextureFormat::Rgba8Unorm),
        "bgra8unorm" | "bgra8_unorm" | "bgra8" => Ok(ExternalTextureFormat::Bgra8Unorm),
        "rgba16float" | "rgba16_float" | "rgba16f" => Ok(ExternalTextureFormat::Rgba16Float),
        _ => Err(PyValueError::new_err(
            "format must be 'rgba8unorm', 'bgra8unorm', or 'rgba16float'",
        )),
    }
}

fn py_external_texture_error(error: ExternalTextureValidationError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

/// Finish a host-driven runtime call: a `KeyboardInterrupt` or `SystemExit`
/// raised by a callback during the call takes precedence over its result.
fn drive<T>(result: Result<T, String>) -> PyResult<T> {
    raise_pending_exit()?;
    result.map_err(py_runtime_error)
}

fn py_runtime_error(error: impl ToString) -> PyErr {
    PyRuntimeError::new_err(error.to_string())
}

/// Report a callback exception and convert it for the language-neutral core,
/// which records it and falls back to a default value.
fn foreign_py_error(py: Python<'_>, error: PyErr) -> ForeignCallbackFailure {
    let message = error.to_string();
    report_callback_error(py, error);
    ForeignCallbackFailure::new(message)
}

/// Build text-field options from the shared `read_only`, `on_submit`, and
/// `on_focus_change` factory arguments.
fn py_text_field_options(
    read_only: bool,
    on_submit: Option<Py<PyAny>>,
    on_focus_change: Option<Py<PyAny>>,
) -> BindingTextFieldOptions {
    BindingTextFieldOptions {
        read_only,
        on_submit: on_submit.map(|callback| {
            BindingStringAction::new(move |text| {
                Python::attach(|py| {
                    callback
                        .call1(py, (text,))
                        .map(|_| ())
                        .map_err(|error| foreign_py_error(py, error))
                })
            })
        }),
        on_focus_change: on_focus_change.map(|callback| {
            BindingBoolAction::new(move |focused| {
                Python::attach(|py| {
                    callback
                        .call1(py, (focused,))
                        .map(|_| ())
                        .map_err(|error| foreign_py_error(py, error))
                })
            })
        }),
    }
}

/// Report a callback that broke the widget contract, such as returning the
/// wrong number of child bounds, as a `ValueError`.
fn foreign_contract_error(message: String) -> ForeignCallbackFailure {
    Python::attach(|py| foreign_py_error(py, PyValueError::new_err(message)))
}

fn recover_lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

trait PaintCommandBuilderIntrospection {
    fn command_count(&self) -> usize;
}

impl PaintCommandBuilderIntrospection for PaintCommandBuilder {
    fn command_count(&self) -> usize {
        self.clone()
            .finish()
            .map(|commands| commands.len())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyDict, PyModule};

    #[test]
    fn python_module_links() {
        assert_eq!(
            std::any::type_name::<super::PyWidget>(),
            "sui_python::PyWidget"
        );
    }

    #[test]
    fn renders_python_custom_widget() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            let module = PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class Meter:
    name = 'CPU meter'

    def measure(self, constraints):
        return constraints.clamp(sui.Size(160.0, 28.0))

    def paint(self, paint):
        r = paint.bounds
        paint.fill_rect(r, sui.Color.rgba(0.11, 0.12, 0.14, 1.0))
        paint.fill_rect(
            sui.Rect(r.x, r.y, r.width * 0.5, r.height),
            sui.Color.rgba(0.25, 0.68, 0.46, 1.0),
        )
",
                c"meter.py",
                c"meter",
            )?;
            let callbacks = module.getattr("Meter")?.call0()?.unbind();
            let widget = Py::new(py, PyWidget::new(callbacks, None)?)?;
            let snapshot = render_widget(widget.bind(py).borrow(), None)?;

            assert!(snapshot.command_count >= 2);
            assert_eq!(snapshot.fill_rect_count, 2);
            assert_eq!(snapshot.semantics_count, 1);
            Ok(())
        })
    }

    #[test]
    fn python_custom_widget_receives_event_descriptor() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class Probe:
    def __init__(self):
        self.events = []

    def measure(self, constraints):
        return constraints.clamp(sui.Size(80, 24))

    def event(self, event):
        self.events.append((
            event.kind,
            event.action,
            event.position.x,
            event.button,
            event.modifiers.shift,
        ))
        return True

    def paint(self, paint):
        paint.fill_rect(paint.bounds, sui.Color.rgba(0.1, 0.2, 0.3, 1.0))

probe = Probe()
widget = sui.Widget(probe)
event = sui.Event.pointer(
    'down',
    sui.Point(8, 8),
    button='primary',
    buttons=1,
    modifiers=sui.Modifiers(shift=True),
)
snapshot = sui.render_widget(widget, event)

assert snapshot.command_count >= 1
assert probe.events == [('pointer', 'down', 8.0, 'primary', True)]

class ContextProbe:
    def __init__(self):
        self.context = None

    def measure(self, constraints):
        return constraints.clamp(sui.Size(80, 24))

    def event_with_context(self, event, context):
        assert isinstance(context, sui.EventContext)
        self.context = (context.window_id, context.widget_id, context.phase, context.bounds.width)
        context.set_handled()
        context.request_paint()
        context.request_semantics()
        context.capture_pointer(event.pointer_id)
        context.release_pointer(event.pointer_id)
        context.set_clipboard_text('context copied text')

context_probe = ContextProbe()
sui.render_widget(sui.Widget(context_probe), event)
assert context_probe.context[0] > 0
assert context_probe.context[1] > 0
assert context_probe.context[2] in ('capture', 'target', 'bubble')
assert context_probe.context[3] == 80.0

key = sui.Event.keyboard('Enter')
assert key.kind == 'keyboard'
assert key.key == 'Enter'
assert key.state == 'pressed'
",
                c"events.py",
                c"events",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_custom_widget_can_own_measure_arrange_paint_and_expose_children() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class Composite:
    name = 'Composite'

    def __init__(self):
        self.measured = []
        self.arranged = []

    def measure_with_children(self, constraints, child_sizes):
        self.measured = [(size.width, size.height) for size in child_sizes]
        return constraints.clamp(sui.Size(
            max(size.width for size in child_sizes),
            sum(size.height for size in child_sizes),
        ))

    def arrange(self, bounds, child_sizes):
        y = bounds.y
        result = []
        for size in child_sizes:
            result.append(sui.Rect(bounds.x, y, bounds.width, size.height))
            y += size.height
        self.arranged = result
        return result

    def paint(self, paint):
        paint.fill_rect(paint.bounds, sui.Color.rgba(0.1, 0.1, 0.1, 1))

composite = Composite()
widget = sui.Widget(composite, [
    sui.sized_box(sui.label('First child'), width=100, height=24),
    sui.sized_box(sui.label('Second child'), width=120, height=28),
])
snapshot = sui.render_widget(widget)

assert composite.measured == [(100.0, 24.0), (120.0, 28.0)]
assert len(composite.arranged) == 2
assert 'First child' in snapshot.semantics_names
assert 'Second child' in snapshot.semantics_names
assert snapshot.command_count > 1
",
                c"custom_composite.py",
                c"custom_composite",
            )?;
            Ok(())
        })
    }

    #[test]
    fn drains_python_ui_tasks() -> PyResult<()> {
        Python::attach(|py| {
            let module = PyModule::from_code(
                py,
                c"
calls = 0

def bump():
    global calls
    calls += 1
",
                c"tasks.py",
                c"tasks",
            )?;
            let queue = PyUiTaskQueue::new();
            queue.post(module.getattr("bump")?.unbind());

            assert_eq!(queue.pending_count(), 1);
            assert_eq!(queue.drain(), 1);
            assert_eq!(queue.pending_count(), 0);
            assert_eq!(module.getattr("calls")?.extract::<usize>()?, 1);
            Ok(())
        })
    }

    #[test]
    fn python_custom_widget_emits_semantics_nodes() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class Meter:
    def measure(self, constraints):
        return constraints.clamp(sui.Size(160, 28))

    def semantics(self, semantics):
        semantics.node(
            role='progress_bar',
            name='CPU meter',
            value=0.62,
            min_value=0.0,
            max_value=1.0,
            disabled=True,
            focused=True,
            hidden=True,
            hovered=True,
            selected=True,
            expanded=False,
            busy=True,
        )

snapshot = sui.render_widget(sui.Widget(Meter()))

assert 'progress_bar' in snapshot.semantics_roles
assert 'CPU meter' in snapshot.semantics_names
assert '0.62:0:1' in snapshot.semantics_values
assert True in snapshot.semantics_disabled, snapshot.semantics_disabled
assert True in snapshot.semantics_hidden, snapshot.semantics_hidden
assert True in snapshot.semantics_hovered, snapshot.semantics_hovered
assert True in snapshot.semantics_selected, snapshot.semantics_selected
assert 'collapsed' in snapshot.semantics_expanded, snapshot.semantics_expanded
assert True in snapshot.semantics_busy, snapshot.semantics_busy
",
                c"semantics.py",
                c"semantics",
            )?;
            Ok(())
        })
    }

    #[test]
    fn renders_python_shader_paint_command() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class HueWidget:
    def measure(self, constraints):
        return constraints.clamp(sui.Size(120, 20))

    def paint(self, paint):
        paint.draw_shader_rect(paint.bounds, sui.Shader.hue_bar())

widget = sui.Widget(HueWidget())
snapshot = sui.render_widget(widget)

assert snapshot.command_count >= 1

try:
    sui.Shader.rgb_channel_bar(sui.Color.rgba(1, 0, 0, 1), 4)
    raise AssertionError('invalid channel should fail')
except ValueError:
    pass
",
                c"shader_widget.py",
                c"shader_widget",
            )?;
            Ok(())
        })
    }

    #[test]
    fn renders_python_registered_image_paint_command() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class ImageWidget:
    def measure(self, constraints):
        return constraints.clamp(sui.Size(32, 16))

    def paint(self, paint):
        image = paint.rgba_image(
            0,
            2,
            1,
            bytes([
                255, 0, 0, 255,
                0, 0, 255, 255,
            ]),
        )
        assert image.local_slot == 0
        paint.draw_image(paint.bounds, image)

snapshot = sui.render_widget(sui.Widget(ImageWidget()))
assert snapshot.draw_image_count == 1
assert snapshot.registered_image_count >= 1
",
                c"image_paint.py",
                c"image_paint",
            )?;
            Ok(())
        })
    }

    #[test]
    fn renders_python_styled_text_paint_command() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class TextWidget:
    def measure(self, constraints):
        return constraints.clamp(sui.Size(160, 32))

    def paint(self, paint):
        paint.draw_text(
            paint.bounds,
            'Styled',
            sui.Color.rgba(0.9, 0.95, 1.0, 1.0),
            font_size=18,
            line_height=22,
            weight=700,
            style='italic',
            stretch='condensed',
        )

snapshot = sui.render_widget(sui.Widget(TextWidget()))
assert snapshot.command_count >= 1
",
                c"styled_text.py",
                c"styled_text",
            )?;
            Ok(())
        })
    }

    #[test]
    fn renders_python_rich_low_level_paint_commands() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class RichPaintWidget:
    def measure(self, constraints):
        return constraints.clamp(sui.Size(96, 64))

    def paint(self, paint):
        path = sui.Path.circle(sui.Point(24, 24), 14)
        builder = sui.PathBuilder()
        builder.move_to(sui.Point(8, 48))
        builder.line_to(sui.Point(36, 48))
        builder.quad_to(sui.Point(48, 56), sui.Point(60, 48))
        builder.close()
        custom_path = builder.build()

        image = paint.rgba_image(
            1,
            1,
            1,
            bytes([255, 255, 255, 255]),
        )
        shadow = sui.Shadow(2, 3, 4, 1, sui.Color.rgba(0, 0, 0, 0.35))

        paint.push_clip_path(sui.Path.rect(paint.bounds))
        paint.push_transform(sui.Transform.translation(4, 2))
        paint.fill_path(path, sui.Color.rgba(0.2, 0.5, 0.9, 1))
        paint.stroke_path(custom_path, sui.Color.white(), width=1.5)
        paint.draw_shadow(sui.Rect(8, 8, 48, 28), shadow, radii=6)
        paint.fill_rounded_rect_with_shadow(
            sui.Rect(12, 12, 40, 20),
            sui.Color.rgba(0.9, 0.4, 0.2, 1),
            shadow,
            radii=(5, 5, 3, 3),
        )
        paint.draw_image_quad(
            [
                sui.Point(56, 8),
                sui.Point(80, 12),
                sui.Point(76, 36),
                sui.Point(52, 32),
            ],
            image,
        )
        paint.pop_transform()
        paint.pop_clip()

widget = sui.Widget(RichPaintWidget())
snapshot = sui.render_widget(widget)

assert snapshot.command_count >= 8
assert snapshot.draw_image_count == 1
assert snapshot.registered_image_count >= 1
",
                c"rich_paint.py",
                c"rich_paint",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_app_level_image_resource_can_be_drawn() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

app = sui.App()
image = app.rgba_image(
    2,
    1,
    bytes([
        255, 0, 0, 255,
        0, 0, 255, 255,
    ]),
)

app.window(sui.Window('Image').root(
    sui.image(image, semantic_name='Preview', fit='contain', size=sui.Size(32, 16))
))

assert app.image_resource_count() == 1
snapshot = app.render()
assert snapshot.draw_image_count == 1
assert snapshot.registered_image_count >= 1
assert 'image' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Preview' in snapshot.semantics_names, snapshot.semantics_names
",
                c"app_image_resource.py",
                c"app_image_resource",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_app_level_font_resource_is_registered() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            install_test_font(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

app = sui.App()
font = app.font_bytes(TEST_FONT)
app.window(sui.Window('Font').root(sui.label('Text')))

assert font.id > 0
assert font.family == 'Noto Sans'
try:
    app.font_bytes(bytes([0, 1, 2, 3]))
except RuntimeError:
    pass
else:
    raise AssertionError('invalid font data was accepted')
assert app.font_resource_count() == 1
snapshot = app.render()
assert snapshot.registered_font_count == 1
",
                c"app_font_resource.py",
                c"app_font_resource",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_app_level_resources_can_be_loaded_from_files() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            install_test_font(py)?;
            PyModule::from_code(
                py,
                c"
import os
import struct
import tempfile
import zlib
import sinomo_ui as sui

svg = b'<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2\" height=\"2\"><rect width=\"2\" height=\"2\" fill=\"red\"/></svg>'

def png_rgba(width, height, pixels):
    def chunk(kind, data):
        return (
            struct.pack('>I', len(data))
            + kind
            + data
            + struct.pack('>I', zlib.crc32(kind + data) & 0xffffffff)
        )

    rows = []
    stride = width * 4
    for y in range(height):
        start = y * stride
        rows.append(bytes([0]) + pixels[start:start + stride])
    return (
        bytes([137, 80, 78, 71, 13, 10, 26, 10])
        + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 6, 0, 0, 0))
        + chunk(b'IDAT', zlib.compress(b''.join(rows)))
        + chunk(b'IEND', b'')
    )

png = png_rgba(1, 1, bytes([255, 0, 0, 255]))

with tempfile.TemporaryDirectory() as directory:
    svg_path = os.path.join(directory, 'icon.svg')
    png_path = os.path.join(directory, 'icon.png')
    font_path = os.path.join(directory, 'font.bin')
    with open(svg_path, 'wb') as file:
        file.write(svg)
    with open(png_path, 'wb') as file:
        file.write(png)
    with open(font_path, 'wb') as file:
        file.write(TEST_FONT)

    app = sui.App()
    image = app.svg_file(svg_path)
    resized = app.svg_file_at_size(16, 16, svg_path)
    png_bytes = app.png_image(png)
    png_file = app.png_file(png_path)
    font = app.font_file(font_path)

    assert image.id > 0
    assert resized.id > 0
    assert png_bytes.id > 0
    assert png_file.id > 0
    assert font.id > 0
    assert app.image_resource_count() == 4
    assert app.font_resource_count() == 1
",
                c"app_file_resources.py",
                c"app_file_resources",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_external_texture_descriptors_validate_interop_inputs() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

caps = sui.RendererInteropCapabilities('wgpu', shared_texture=True)
assert caps.backend == 'wgpu'
assert caps.supports('cpu_upload')
assert caps.supports('shared_texture')
assert not caps.supports('shared_render_target')

cpu = sui.ExternalTextureDescriptor.cpu_rgba8(sui.Size(2, 2), bytes(16), generation=7)
assert cpu.tier == 'cpu_upload'
assert cpu.size.width == 2
cpu.validate()

bad = sui.ExternalTextureDescriptor.cpu_rgba8(sui.Size(2, 2), bytes(15))
try:
    bad.validate()
    raise AssertionError('invalid CPU byte length should fail')
except ValueError:
    pass

handle = sui.ExternalBackendHandle(42)
sync = sui.ExternalSync.generation(3)
shared = sui.ExternalTextureDescriptor.shared_texture(
    'wgpu',
    sui.Size(4, 4),
    'rgba8unorm',
    handle,
    sync,
)
assert shared.tier == 'shared_texture'
shared.validate()

empty = sui.ExternalTextureDescriptor.shared_texture(
    'wgpu',
    sui.Size(4, 4),
    'rgba8unorm',
    sui.ExternalBackendHandle(0),
    sui.ExternalSync.none(),
)
try:
    empty.validate()
    raise AssertionError('empty handle should fail')
except ValueError:
    pass
",
                c"interop.py",
                c"interop",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_external_surface_draws_cpu_fallback() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

texture = sui.ExternalTextureDescriptor.cpu_rgba8(
    sui.Size(2, 1),
    bytes([
        255, 0, 0, 255,
        0, 0, 255, 255,
    ]),
    generation=1,
)
surface = sui.external_surface(texture, desired_size=sui.Size(64, 32), name='Preview')
snapshot = sui.render_widget(surface)

assert snapshot.draw_image_count == 1
assert snapshot.registered_image_count >= 1
assert snapshot.semantics_count >= 1
",
                c"external_surface.py",
                c"external_surface",
            )?;
            Ok(())
        })
    }

    #[test]
    fn renders_python_high_level_app_tree() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

state = sui.State('Ready')
app = sui.App()
root = sui.column([
    sui.label(state),
    sui.button('Apply'),
], gap=8.0)
app.window(sui.Window('Bindings').root(root))
snapshot = app.render()

assert app.window_count() == 1
assert snapshot.command_count > 0
assert snapshot.semantics_count >= 2
assert state.get() == 'Ready'
state.set('Updated')
assert state.get() == 'Updated'
",
                c"high_level.py",
                c"high_level",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_renders_cross_language_compatibility_signature() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

opacity = sui.State(0.5)
count = sui.State(3.0)
progress = sui.State(0.25)
text = sui.State('Ada')
password = sui.State('sëcret')
scheduled_for = sui.State('2026-07-15 09:30')
notes = sui.State('Line one' + chr(10) + 'Line two')
card_enabled = sui.State(True)
field_focused = sui.State(False)
field_invalid = sui.State(False)
placement = sui.State('Primary')
sheet_shown = sui.State(False)
split_ratio = sui.State(0.4)
selected_view = sui.State(1)
brush = sui.BrushPreviewSpec(
    sui.Color.rgba(0.8, 0.2, 0.3, 1.0),
    size=22,
    opacity=0.75,
    shape='round',
)
dock_state = sui.DockState(sui.DockLayout(sui.DockNode.tabs([101])))
rich_document = sui.RichDocument('# Streaming report' + chr(10) + chr(10) + 'Ready')
sidebar_state = sui.ResponsiveSidebarState()
master_detail_state = sui.MasterDetailState()
notification_center = sui.NotificationCenter()
notification_center.notify('Build complete', 'All tests passed', tone='success', icon='check')
virtual_model = sui.VirtualListModel('Virtual results', [
    sui.VirtualListItem(1, 'Virtual item one'),
    sui.VirtualListItem(2, 'Virtual item two'),
])
drag_scope = sui.DragScope()
floating_workspace_state = sui.FloatingWorkspaceState()
pixel_canvas_state = sui.PixelCanvasState()
pixel_canvas_state.brush_color = sui.Color.rgba(0.2, 0.5, 0.9, 1)
pixel_canvas_state.brush_size = 2
app = sui.App()
root = sui.column([
    sui.label('Ready'),
    sui.button('Apply'),
    sui.icon('search', semantic_name='Search icon'),
    sui.icon_button('download', 'Download', selected=True, enabled=True, size=28, icon_size=16, description='Download file'),
    sui.surface(
        sui.label('Surface content'),
        role='panel',
        name='Main surface',
        elevation='small',
        padding=6.0,
    ),
    sui.toolbar([
        sui.button('Toolbar action'),
        sui.icon('search', semantic_name='Toolbar search'),
    ], name='Main toolbar', extent=32.0, padding=4.0, gap=4.0),
    sui.link('Documentation', 'https://example.invalid/docs'),
    sui.checkbox('Enabled', True),
    sui.switch('Airplane mode', False),
    sui.radio_button('Manual', True),
    sui.radio_group('Priority', ['Low', 'Medium', 'High'], selected=1),
    sui.segmented_control('View mode', [
        sui.SegmentedControlItem('List', semantic_name='Show list view', description='Compact rows'),
        sui.SegmentedControlItem('Gallery'),
        sui.SegmentedControlItem('Map', semantic_name='Show map view', enabled=False),
    ], selected=1),
    sui.breadcrumb('Workspace path', ['D:', 'Workspace', 'sui'], current=2),
    sui.list_view('Assets', ['Brush', 'Canvas', 'Export'], selected=1),
    sui.table('Build table', [
        sui.TableColumn('Task', width=160.0),
        sui.TableColumn('Owner', width=96.0, alignment='center'),
    ], [
        sui.TableRow(['Bindings', 'IX']),
        sui.TableRow(['Renderer', 'Core']),
    ], selected=0),
    sui.signal_meter('Input signal', True, description='Live audio input', bars=8, size=sui.Size(76, 16)),
    sui.status_badge('Online', tone='success', icon='check', min_width=72.0),
    sui.status_bar([
        sui.StatusBarSegment('Ln 12'),
        sui.StatusBarSegment('Writable', tone='success', min_width=84.0),
        sui.StatusBarSegment('UTF-8', tone='info', expand=True),
    ], name='Editor status', description='All systems nominal', height=24.0),
    sui.detail_row('Build', 'Debug profile with local bindings', max_value_lines=2),
    sui.slider('Opacity', opacity, min_value=0.0, max_value=1.0, step=0.25),
    sui.number_input('Count', count, min_value=0.0, max_value=10.0, step=1.0, precision=0),
    sui.select('Mode', ['Draft', 'Final', 'Review'], selected=1, placeholder='Choose mode'),
    sui.progress_bar('Load progress', progress, min_value=0.0, max_value=1.0, show_value=True),
    sui.busy_indicator('Background work', label='Loading assets', size=20),
    sui.action_card('Create project', 'Start from a template', icon='plus', tone='accent', enabled=card_enabled),
    sui.brush_preview('Current brush', brush, kind='ink', size=sui.Size(72, 36)),
    sui.command_group('Editing commands', [
        sui.button('Cut'),
        sui.button('Copy'),
    ], axis='horizontal', padding=4, gap=2, corner_radius=5),
    sui.coverage_dots('Coverage', 3, 4, tone='success', max_dots=4, min_width=72),
    sui.text_input('Name', text, placeholder='Type a name'),
    sui.password_input('Password', password, placeholder='Enter a password'),
    sui.date_time_input('Scheduled for', scheduled_for, placeholder='YYYY-MM-DD HH:MM'),
    sui.text_area('Notes', notes, placeholder='Type notes'),
    sui.dock(
        sui.label('Dock body'),
        top=sui.label('Dock top'),
        top_height=20,
        bottom=sui.label('Dock bottom'),
        bottom_height=20,
    ),
    sui.fixed_pane_split(
        sui.label('Fixed pane'),
        sui.separator('vertical'),
        sui.label('Flexible pane'),
        fixed='first',
        fixed_extent=72,
    ),
    sui.framed_field(
        sui.text_input('Framed editor'),
        name='Framed field',
        description='Compound editor frame',
        padding=4,
        min_height=32,
        fill_width=True,
        focused=field_focused,
        invalid=field_invalid,
    ),
    sui.measured_bottom_dock(
        sui.label('Measured body'),
        sui.label('Measured footer'),
        fallback_size=sui.Size(240, 120),
    ),
    sui.placement_badge(placement, icon='brush', tone='info', current=2, target=3, min_width=96),
    sui.property_row('Property', sui.text_input('Property value'), stacked=True, gap=3),
    sui.section_label('Advanced', semantic_name='Advanced section'),
    sui.side_sheet(
        'Inspector',
        sui.label('Sheet body'),
        description='Selection details',
        open=sheet_shown,
        placement='right',
        header_action=sui.button('Close inspector'),
        actions=[sui.button('Save inspector')],
    ),
    sui.bottom_sheet(
        'Build output',
        sui.label('Bottom sheet body'),
        description='Latest build details',
        open=False,
        height=220,
    ),
    sui.command_palette(
        'Commands',
        sui.text_input('Command search'),
        description='Search application commands',
        open=False,
        max_width=560,
    ),
    sui.split_view(
        sui.label('Split first'),
        sui.label('Split second'),
        axis='horizontal',
        name='Workspace split',
        ratio=split_ratio,
        min_first=40,
        min_second=40,
        divider_thickness=4,
    ),
    sui.switch_view([
        sui.label('Inactive view'),
        sui.label('Active view'),
    ], selected=selected_view),
    sui.trailing_slot_row(
        sui.label('Trailing body'),
        sui.button('More'),
        trailing_width=56,
        trailing_height=24,
        gap=4,
    ),
    sui.floating_stack([
        sui.FloatingStackWindow(
            sui.Rect(4, 4, 120, 36),
            sui.label('Floating window'),
        ),
    ], name='Floating workspace'),
    sui.virtual_scroll_view([
        sui.label('Virtual row one'),
        sui.label('Virtual row two'),
    ], name='Virtual results', padding=4, gap=2),
    sui.reorderable_list(
        'Tasks',
        [sui.label('Task one'), sui.label('Task two')],
        gap=4,
        drag_threshold=4,
        preview_label='Move task',
    ),
    sui.scroll_view(
        sui.rich_text([
            sui.TextSpan('Warm', color=sui.Color.rgba(0.9, 0.35, 0.2, 1.0)),
            sui.TextSpan(' cool', color=sui.Color.rgba(0.25, 0.55, 0.9, 1.0)),
        ], semantic_name='Rich summary'),
        name='Scrollable content',
    ),
    sui.rich_document_view(rich_document),
    sui.color_swatch('Accent', sui.Color.rgba(0.25, 0.5, 0.75, 1.0), size=sui.Size(24, 24)),
    sui.simple_color_picker(
        'Compact accent',
        sui.Color.rgba(0.25, 0.5, 0.75, 1.0),
        mode='hsv',
        compact=True,
    ),
    sui.dock_workspace(dock_state, [
        sui.DockPanelSpec(101, 'Inspector', sui.label('Docked inspector')),
    ]),
    sui.grid([
        sui.label('Grid one'),
        sui.label('Grid two'),
    ], columns=2, name='Responsive grid', gap=4),
    sui.aspect_ratio(sui.label('Aspect content'), 16 / 9),
    sui.safe_area(sui.label('Safe content')),
    sui.layout_transition(sui.label('Animated layout')),
    sui.presence(sui.label('Presence content'), shown=True, collapse=True),
    sui.adaptive_view(
        sui.label('Compact branch'),
        sui.label('Medium branch'),
        sui.label('Expanded branch'),
    ),
    sui.constraint_view([
        sui.ConstraintCase(sui.label('Wide query'), min_width=800),
    ], sui.label('Query fallback')),
    sui.responsive_sidebar(
        sidebar_state,
        sui.label('Navigation pane'),
        sui.label('Sidebar content'),
        name='Navigation',
    ),
    sui.master_detail(
        master_detail_state,
        sui.label('Master pane'),
        sui.label('Detail pane'),
    ),
    sui.overlay_host(sui.label('Overlay host content')),
    sui.notification_host(notification_center),
    sui.virtual_list('Virtual results', virtual_model, estimated_row_height=28),
    sui.canvas(
        'Vector canvas',
        shapes=[
            sui.CanvasShape.rect(
                sui.Rect(10, 10, 80, 48),
                fill=sui.Color.rgba(0.2, 0.5, 0.9, 1),
            ),
        ],
        desired_size=sui.Size(240, 160),
    ),
    sui.canvas_ruler(
        'horizontal',
        'Canvas ruler',
        sui.Size(1024, 768),
        viewport_size=sui.Size(240, 160),
    ),
    sui.drag_drop_host(drag_scope, sui.row([
        sui.draggable(
            drag_scope,
            sui.button('Drag source'),
            'asset:brush',
            preview_label='Brush asset',
        ),
        sui.drop_target(
            drag_scope,
            sui.button('Drop target'),
            effect='copy',
        ),
    ], gap=8)),
    sui.floating_workspace(floating_workspace_state, [
        sui.FloatingView(
            'Inspector view',
            sui.Rect(12, 12, 240, 180),
            sui.label('Inspector content'),
        ),
    ], name='Editor floating workspace'),
    sui.pixel_canvas(
        pixel_canvas_state,
        'Pixel editor',
        16,
        16,
        desired_size=sui.Size(240, 180),
        fit_on_first_layout=True,
    ),
    sui.separator('horizontal', name='Section divider', length=24.0),
    sui.empty_state(
        'No projects',
        'Create a project to get started.',
        name='Projects empty',
        detail='Templates are available',
        icon='folder',
        action=sui.button('New project'),
        transparent=True,
    ),
], gap=6.0)
app.window(sui.Window('Compatibility').root(root))
snapshot = app.render()

assert snapshot.command_count > 0
assert snapshot.semantics_count >= 30

for role in ('generic_container', 'text', 'button', 'link', 'checkbox', 'switch', 'radio_button', 'radio_group', 'breadcrumb', 'list', 'list_item', 'table', 'slider', 'spin_box', 'combo_box', 'progress_bar', 'busy_indicator', 'text_input', 'image', 'scroll_view', 'color_swatch', 'separator'):
    assert role in snapshot.semantics_roles, (role, snapshot.semantics_roles)

for name in ('Ready', 'Apply', 'Search icon', 'Download', 'Main surface', 'Surface content', 'Main toolbar', 'Toolbar action', 'Toolbar search', 'Documentation', 'Enabled', 'Airplane mode', 'Manual', 'Priority', 'View mode', 'Show list view', 'Gallery', 'Show map view', 'Workspace path', 'Assets', 'Brush', 'Canvas', 'Export', 'Build table', 'Input signal', 'Online', 'Editor status', 'Ln 12', 'Writable', 'UTF-8', 'Build', 'Opacity', 'Count', 'Mode', 'Load progress', 'Background work', 'Name', 'Password', 'Scheduled for', 'Notes', 'Scrollable content', 'Rich summary', 'Accent', 'Section divider', 'Projects empty', 'New project'):
    assert name in snapshot.semantics_names, (name, snapshot.semantics_names)

for value in ('https://example.invalid/docs', '0.5:0:1', '3:0:10', 'Medium', 'Gallery', 'List', 'Map', 'sui', 'Canvas', 'Bindings', 'active', 'Online', 'All systems nominal', 'Ln 12', 'Writable', 'UTF-8', 'Debug profile with local bindings', 'Final', '0.25:0:1', 'Ada', '••••••', '2026-07-15 09:30', 'Line one' + chr(10) + 'Line two', 'Warm cool', '#4080BFFF'):
    assert value in snapshot.semantics_values, (value, snapshot.semantics_values)

assert 'Loading assets' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'Download file' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'Live audio input' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'Compact rows' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'All systems nominal' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'Create a project to get started. Templates are available' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'checked' in snapshot.semantics_checked, snapshot.semantics_checked
assert 'unchecked' in snapshot.semantics_checked, snapshot.semantics_checked
assert True in snapshot.semantics_busy, snapshot.semantics_busy
assert True in snapshot.semantics_editable_multiline, snapshot.semantics_editable_multiline
assert True in snapshot.semantics_selected, snapshot.semantics_selected
",
                c"compatibility_signature.py",
                c"compatibility_signature",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_rich_text_exposes_plain_text_semantics() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

app = sui.App()
app.window(sui.Window('Rich text').root(
    sui.rich_text([
        sui.TextSpan('Warm', color=sui.Color.rgba(0.9, 0.35, 0.2, 1.0), weight=700),
        sui.TextSpan(' cool', color=sui.Color.rgba(0.25, 0.55, 0.9, 1.0), style='italic'),
    ], semantic_name='Rich summary', min_width=80)
))
snapshot = app.render()

assert snapshot.command_count > 0
assert 'text' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Rich summary' in snapshot.semantics_names, snapshot.semantics_names
assert 'Warm cool' in snapshot.semantics_values, snapshot.semantics_values
",
                c"rich_text.py",
                c"rich_text",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_scroll_view_exposes_container_and_child_semantics() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

app = sui.App()
app.window(sui.Window('Scroll').root(
    sui.scroll_view(sui.label('Inside'), name='Scrollable content')
))
snapshot = app.render()

assert snapshot.command_count > 0
assert 'scroll_view' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Scrollable content' in snapshot.semantics_names, snapshot.semantics_names
assert 'Inside' in snapshot.semantics_names, snapshot.semantics_names
",
                c"scroll_view.py",
                c"scroll_view",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_high_level_app_accepts_custom_widget() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

class Probe:
    name = 'Probe widget'

    def __init__(self):
        self.events = []

    def measure(self, constraints):
        return constraints.clamp(sui.Size(96, 24))

    def event(self, event):
        self.events.append(event.action)
        return True

    def paint(self, paint):
        paint.fill_rect(paint.bounds, sui.Color.rgba(0.2, 0.4, 0.6, 1))

probe = Probe()
app = sui.App()
app.window(sui.Window('Custom').root(
    sui.column([
        sui.Widget(probe),
        sui.label('Tail'),
    ], gap=4)
))

snapshot = app.render()
assert snapshot.command_count > 0
assert snapshot.fill_rect_count >= 1
assert snapshot.semantics_count >= 2

running = app.start()
assert running.render().command_count > 0
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(8, 8),
    button='primary',
    buttons=1,
))
assert probe.events == ['down']
",
                c"custom_app.py",
                c"custom_app",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_high_level_controls_render_and_update_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

checked = sui.State(False)
opacity = sui.State(0.25)
selected = sui.State(False)
enabled = sui.State(True)
changes = []

app = sui.App()
app.window(sui.Window('Controls').root(
    sui.column([
        sui.checkbox('Enabled', checked, on_change=changes.append),
        sui.switch('Airplane mode', False),
        sui.slider('Opacity', opacity, min_value=0.0, max_value=1.0, step=0.05),
        sui.icon('search', semantic_name='Search icon'),
        sui.icon_button('download', 'Download', selected=selected, enabled=enabled, description='Download file'),
    ], gap=8)
))

running = app.start()
snapshot = running.render()
assert snapshot.command_count > 0
assert snapshot.semantics_count >= 5
assert 'image' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Search icon' in snapshot.semantics_names, snapshot.semantics_names
assert 'Download' in snapshot.semantics_names, snapshot.semantics_names
assert checked.get() is False

running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(32, 18),
    button='primary',
))

assert checked.get() is True
assert changes == [True]

selected.set(True)
enabled.set(False)
assert running.pending_count() == 2
assert running.drain() == 2
snapshot = running.render()
assert True in snapshot.semantics_selected, snapshot.semantics_selected
assert True in snapshot.semantics_disabled, snapshot.semantics_disabled
",
                c"controls.py",
                c"controls",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_link_and_color_swatch_callbacks_fire() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

opened = []
pressed = []
app = sui.App()
app.window(sui.Window('Callbacks').root(
    sui.column([
        sui.link('Documentation', 'https://example.invalid/docs', on_open=opened.append),
        sui.color_swatch(
            'Accent',
            sui.Color.rgba(0.25, 0.5, 0.75, 1.0),
            size=sui.Size(24, 24),
            on_press=lambda: pressed.append(True),
        ),
    ], gap=8)
))

running = app.start()
snapshot = running.render()
assert 'link' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'color_swatch' in snapshot.semantics_roles, snapshot.semantics_roles
assert '#4080BFFF' in snapshot.semantics_values, snapshot.semantics_values

running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(4, 4),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(4, 4),
    button='primary',
))

running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(12, 36),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(12, 36),
    button='primary',
))

assert opened == ['https://example.invalid/docs']
assert pressed == [True]
",
                c"link_color_swatch.py",
                c"link_color_swatch",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_select_updates_bound_state_from_keyboard() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

selected = sui.State(0)
changes = []
app = sui.App()
app.window(sui.Window('Select').root(
    sui.select(
        'Mode',
        ['Draft', 'Final', 'Review'],
        selected=selected,
        placeholder='Choose mode',
        on_change=lambda index, value: changes.append((index, value)),
    )
))

running = app.start()
snapshot = running.render()
assert 'combo_box' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Draft' in snapshot.semantics_values, snapshot.semantics_values
assert selected.get() == 0

running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(20, 20),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(20, 20),
    button='primary',
))
running.handle_event(sui.Event.keyboard('ArrowDown'))
running.handle_event(sui.Event.keyboard('Enter'))

assert selected.get() == 1
assert changes == [(1, 'Final')]
snapshot = running.render()
assert 'Final' in snapshot.semantics_values, snapshot.semantics_values
",
                c"select.py",
                c"select",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_radio_button_updates_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

selected = sui.State(False)
calls = []
app = sui.App()
app.window(sui.Window('Radio').root(
    sui.radio_button('Manual', selected, on_change=calls.append)
))

running = app.start()
snapshot = running.render()
assert 'radio_button' in snapshot.semantics_roles, snapshot.semantics_roles
assert selected.get() is False
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(32, 18),
    button='primary',
))

assert selected.get() is True
assert calls == [True]
",
                c"radio_button.py",
                c"radio_button",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_items_are_enabled_unless_enabled_is_false() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

segments = sui.render_widget(sui.segmented_control(
    'View',
    [
        sui.SegmentedControlItem('List'),
        sui.SegmentedControlItem('Grid', None, None, False),
        sui.SegmentedControlItem('Map', enabled=False),
    ],
))
disabled = {node.name: node.disabled for node in segments.semantics_nodes}
assert disabled['List'] is False, disabled
assert disabled['Grid'] is True, disabled
assert disabled['Map'] is True, disabled

tools = sui.render_widget(sui.tool_palette(
    'Tools',
    [sui.ToolPaletteItem('brush', 'Brush'), sui.ToolPaletteItem('eraser', 'Eraser', enabled=False)],
))
disabled = {node.name: node.disabled for node in tools.semantics_nodes}
assert disabled['Brush'] is False, disabled
assert disabled['Eraser'] is True, disabled
",
                c"item_enabled.py",
                c"item_enabled",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_radio_group_updates_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

selected = sui.State(0)
changes = []
app = sui.App()
app.window(sui.Window('Radio').root(
    sui.radio_group(
        'Priority',
        ['Low', 'Medium', 'High'],
        selected=selected,
        on_change=lambda index, value: changes.append((index, value)),
    )
))

running = app.start()
snapshot = running.render()
assert 'radio_group' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Low' in snapshot.semantics_values, snapshot.semantics_values
assert selected.get() == 0
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(20, 52),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(20, 52),
    button='primary',
))

assert selected.get() == 1
assert changes == [(1, 'Medium')]
snapshot = running.render()
assert 'Medium' in snapshot.semantics_values, snapshot.semantics_values
",
                c"radio_group.py",
                c"radio_group",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_list_view_updates_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

selected = sui.State(0)
changes = []
app = sui.App()
app.window(sui.Window('List').root(
    sui.list_view(
        'Assets',
        ['Brush', 'Canvas', 'Export'],
        selected=selected,
        on_change=lambda index, value: changes.append((index, value)),
    )
))

running = app.start()
snapshot = running.render()
assert 'list' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'list_item' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Brush' in snapshot.semantics_values, snapshot.semantics_values
assert selected.get() == 0
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(44, 44),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up',
    sui.Point(44, 44),
    button='primary',
))

assert selected.get() == 1
assert changes == [(1, 'Canvas')]
snapshot = running.render()
assert 'Canvas' in snapshot.semantics_values, snapshot.semantics_values
assert True in snapshot.semantics_selected, snapshot.semantics_selected
",
                c"list_view.py",
                c"list_view",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_signal_meter_reads_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

active = sui.State(True)
app = sui.App()
app.window(sui.Window('Signal').root(
    sui.signal_meter(
        'Input signal',
        active,
        description='Live audio input',
        bars=8,
        size=sui.Size(76, 16),
    )
))

running = app.start()
snapshot = running.render()
assert 'generic_container' in snapshot.semantics_roles, snapshot.semantics_roles
assert 'Input signal' in snapshot.semantics_names, snapshot.semantics_names
assert 'Live audio input' in snapshot.semantics_descriptions, snapshot.semantics_descriptions
assert 'active' in snapshot.semantics_values, snapshot.semantics_values

active.set(False)
assert running.pending_count() == 1
assert running.drain() == 1
snapshot = running.render()
assert 'idle' in snapshot.semantics_values, snapshot.semantics_values
",
                c"signal_meter.py",
                c"signal_meter",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_text_input_updates_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

text = sui.State('')
changes = []
app = sui.App()
app.window(sui.Window('Text').root(
    sui.text_input('Name', text, placeholder='Type here', on_change=changes.append)
))

running = app.start()
assert running.render().command_count > 0
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.keyboard('a'))

assert text.get() == 'a'
assert changes == ['a']
",
                c"text_input.py",
                c"text_input",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_password_and_datetime_inputs_update_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

password = sui.State('')
password_changes = []
password_app = sui.App()
password_app.window(sui.Window('Password').root(
    sui.password_input(
        'Password',
        password,
        placeholder='Enter a password',
        on_change=password_changes.append,
    )
))

password_running = password_app.start()
password_running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
password_running.handle_event(sui.Event.keyboard('s'))

assert password.get() == 's'
assert password_changes == ['s']
password_snapshot = password_running.render()
assert 's' not in password_snapshot.semantics_values
assert '•' in password_snapshot.semantics_values

scheduled_for = sui.State('')
datetime_changes = []
datetime_app = sui.App()
datetime_app.window(sui.Window('Date/time').root(
    sui.date_time_input(
        'Scheduled for',
        scheduled_for,
        placeholder='YYYY-MM-DD HH:MM',
        on_change=datetime_changes.append,
    )
))

datetime_running = datetime_app.start()
datetime_running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
datetime_running.handle_event(sui.Event.keyboard('2'))

assert scheduled_for.get() == '2'
assert datetime_changes == ['2']
datetime_snapshot = datetime_running.render()
assert '2' in datetime_snapshot.semantics_values
",
                c"password_datetime_input.py",
                c"password_datetime_input",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_reorderable_list_reports_positional_callback_arguments() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

changes = []
app = sui.App()
app.window(sui.Window('Reorder').root(
    sui.reorderable_list(
        'Tasks',
        [
            sui.sized_box(width=120, height=30),
            sui.sized_box(width=120, height=30),
            sui.sized_box(width=120, height=30),
        ],
        gap=0,
        drag_threshold=4,
        on_reorder=lambda item, from_index, to_index: changes.append(
            (item, from_index, to_index)
        ),
    )
))

running = app.start()
running.render()
running.handle_event(sui.Event.pointer(
    'down', sui.Point(10, 15), pointer_id=1, button='primary', buttons=1,
))
running.handle_event(sui.Event.pointer(
    'move', sui.Point(10, 48), pointer_id=1, button='primary', buttons=1,
))
running.handle_event(sui.Event.pointer(
    'move', sui.Point(10, 78), pointer_id=1, button='primary', buttons=1,
))
running.handle_event(sui.Event.pointer(
    'up', sui.Point(10, 78), pointer_id=1, button='primary', buttons=0,
))

assert changes == [(0, 0, 2)], changes
",
                c"reorderable_list.py",
                c"reorderable_list",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_text_area_updates_bound_state() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

text = sui.State('')
changes = []
app = sui.App()
app.window(sui.Window('Text').root(
    sui.text_area('Notes', text, placeholder='Type notes', on_change=changes.append)
))

running = app.start()
snapshot = running.render()
assert snapshot.command_count > 0
assert True in snapshot.semantics_editable_multiline, snapshot.semantics_editable_multiline
running.handle_event(sui.Event.pointer(
    'down',
    sui.Point(32, 18),
    button='primary',
    buttons=1,
))
running.handle_event(sui.Event.keyboard('a'))

assert text.get() == 'a'
assert changes == ['a']
",
                c"text_area.py",
                c"text_area",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_running_app_drains_bound_state_updates() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

state = sui.State('Ready')
app = sui.App()
app.window(sui.Window('Runtime').root(sui.label(state)))
running = app.start()
window = running.window_handle(0)

assert running.window_count() == 1
assert window.id in running.window_ids()
assert running.render_window(window).command_count > 0

state.set('Queued')
assert state.get() == 'Ready'
assert running.pending_count() == 1
assert running.drain() == 1
assert state.get() == 'Queued'
assert running.needs_render()

def update_on_ui():
    state.set('UI callback')

running.ui_handle().post(update_on_ui)
assert running.drain() == 1
assert running.pending_count() == 0
assert state.get() == 'UI callback'
assert running.render().command_count > 0
",
                c"running_app.py",
                c"running_app",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_idiomatic_factories_theme_and_host_configuration_work() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

assert sui.button.__name__ == 'button'
assert not hasattr(sui, 'Button')
assert not hasattr(sui, 'VirtualScrollView')
assert isinstance(sui.__version__, str)

source = sui.State(2)
assert type(source.get()) is int
doubled = source.select(lambda value: value * 2)
seen = []
subscription = source.watch(seen.append)
source.set(3)
assert doubled.get() == 6
assert seen == [3]
assert subscription.unsubscribe()
source.set(4)
assert doubled.get() == 8
assert seen == [3]

responsive_state = sui.ResponsiveSidebarState()
assert responsive_state.set_expanded(False)
assert responsive_state.open_overlay()
assert responsive_state.overlay_open
master_state = sui.MasterDetailState()
assert master_state.show_detail()
assert master_state.route == 'detail'
adaptive = sui.adaptive_view(
    sui.label('Compact'),
    sui.label('Medium'),
    sui.label('Expanded'),
)
assert sui.render_widget(adaptive).command_count > 0
constraint = sui.constraint_view([
    sui.ConstraintCase(sui.label('Wide'), min_width=800),
], sui.label('Fallback'))
assert sui.render_widget(constraint).command_count > 0

zero = sui.AnimationValue.scalar(0)
one = sui.AnimationValue.scalar(1)
transition = sui.Transition(zero, one, 1, easing='linear')
assert transition.sample(0.5).scalar_value == 0.5
spring = sui.Spring(0)
assert spring.step(1, 1 / 60) > 0
animated = sui.AnimatedValue(zero, duration=1, easing='linear')
animated.set_target(one)
assert animated.tick(0.5)
assert animated.value.scalar_value == 0.5
track = sui.AnimationTrack('card', 'layer.opacity')
track.add_keyframe(sui.Keyframe(0, zero, easing='linear'))
track.add_keyframe(sui.Keyframe(1, one, easing='linear'))
clip = sui.AnimationClip('fade', 0, 1)
clip.add_track(track)
timeline = sui.AnimationTimeline(1)
timeline.add_clip(clip)
assert timeline.sample(0.5)[0].value.scalar_value == 0.5
player = sui.AnimationPlayer(timeline)
player.play()
assert player.tick(0.25)[0].value.scalar_value == 0.25
animation_document = sui.AnimationDocument('Card motion', timeline)
decoded_animation = sui.AnimationDocument.parse(animation_document.to_document_format())
assert decoded_animation.name == 'Card motion'
animation_editor = sui.AnimationEditor(decoded_animation)
assert animation_editor.add_keyframe(0, 0, sui.Keyframe(0.75, one, easing='ease-out'))
assert animation_editor.can_undo
assert animation_editor.undo()

theme = sui.Theme.dark()
theme.set_control_size('small')
theme.set_accent(sui.Color.rgba(0.2, 0.5, 0.9, 1.0))
theme.set_color('success', sui.Color.rgba(0.1, 0.8, 0.3, 1.0))
assert theme.color('success').green > 0.7
theme.set_number('radius-md', 9)
assert theme.number('radius-md') == 9
options = sui.RenderOptions.hdr()
document = sui.RichDocument('# Report')
assert document.append_markdown(chr(10) + chr(10) + 'Waiting')
assert document.last_update().append_only
attachment = document.append_attachment(
    'trace.json',
    media_type='application/json',
    source='artifact:trace',
    size_bytes=128,
)
extension = document.append_extension(
    'tool-call',
    'Build',
    body='cargo test',
    status='success',
    metadata={'exit_code': '0'},
)
assert extension > attachment
app = sui.App(theme=theme, render_options=options)
messages = []
app.on('background.complete', messages.append)
clicked = []
app.window(sui.Window(
    'Configured',
    size=sui.Size(800, 600),
    position=sui.Point(40, 60),
    use_default_icon=False,
).root(sui.column([
    sui.button('Save', on_press=lambda: clicked.append('Save')),
    sui.rich_document_view(document),
])))

running = app.start()
window = running.window_handle(0)
assert running.ui_handle().emit('background.complete', 'Loaded')
assert running.drain() == 1
assert messages == ['Loaded']
running.set_inspector_tracing()
snapshot = running.render()
save = snapshot.get_one(role='button', name='Save')
assert save.visible
assert len(snapshot.find(role='button')) == 1
running.click(save)
assert clicked == ['Save']
theme.set_preset('light')
assert running.pending_count() == 1
assert running.drain() == 1
running.tick(1.0)
running.request_redraw_all()
running.wake_window(window)
running.handle_event_for(window, sui.Event.raw_mouse_motion(sui.Point(3, -2)))
running.handle_event_for(
    window,
    sui.Event.window('moved', position=sui.Point(12, 24)),
)
inspector = running.inspect()
assert inspector.tracing_enabled
assert inspector.widget_count >= 3
assert inspector.semantics_count >= 2
assert inspector.event_route_count >= 1
assert len(inspector.semantics_nodes) == inspector.semantics_count
assert len(inspector.event_routes) == inspector.event_route_count
running.set_render_options(window, sui.RenderOptions.wide_gamut())
",
                c"idiomatic_api.py",
                c"idiomatic_api",
            )?;
            Ok(())
        })
    }

    #[cfg(not(feature = "desktop"))]
    #[test]
    fn python_app_run_reports_missing_desktop_feature() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

app = sui.App()
app.window(sui.Window('Headless').root(sui.label('No desktop')))

try:
    app.run()
    raise AssertionError('run should require the desktop feature')
except RuntimeError as error:
    assert 'desktop' in str(error)
",
                c"run_feature.py",
                c"run_feature",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_state_bound_overlays_tabs_and_labels_stay_live() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

def names(snapshot, role=None):
    return [node.name for node in snapshot.find(role=role) if node.name]

dialog_open = sui.State(False)
dismissed = []
tab = sui.State(0)
tab_changes = []
popover_open = sui.State(False)
label = sui.State('Save')

app = sui.App()
app.window(sui.Window('Live').root(sui.column([
    sui.button(label),
    sui.checkbox(label),
    sui.tabs(
        'Sections',
        ['Design', 'Inspect'],
        selected=tab,
        panels=[sui.label('Design body'), sui.label('Inspect body')],
        on_change=lambda index, name: tab_changes.append((index, name)),
    ),
    sui.popover('Details', sui.button('More'), sui.label('Popover body'), open=popover_open),
    sui.dialog(
        'Confirm',
        sui.label('Dialog body'),
        open=dialog_open,
        description='Apply the change?',
        actions=[sui.button('Apply')],
        on_dismiss=lambda: dismissed.append(True),
    ),
])))
running = app.start()

snapshot = running.render()
assert not snapshot.find(role='dialog')
assert snapshot.find(text='Design body')
assert not snapshot.find(text='Popover body')

# State changes after construction reach the widgets.
popover_open.set(True)
tab.set(1)
label.set('Saved')
running.drain()
snapshot = running.render()
assert snapshot.find(text='Popover body'), 'popover should open from state'
assert snapshot.find(text='Inspect body'), 'tabs should follow selected state'
assert snapshot.find(role='tabs')[0].value == 'Inspect'
assert names(snapshot, 'button').count('Saved') == 1, names(snapshot, 'button')
assert names(snapshot, 'checkbox') == ['Saved'], names(snapshot, 'checkbox')

# Picking a tab writes the state back as an int and reports the change.
running.press(snapshot.find(role='tabs')[0], 'ArrowLeft')
running.drain()
assert tab.get() == 0 and type(tab.get()) is int, tab.get()
assert tab_changes == [(0, 'Design')], tab_changes

# The dialog opens from state, and dismissing it clears the state and
# calls on_dismiss.
popover_open.set(False)
dialog_open.set(True)
running.drain()
snapshot = running.render()
dialog = snapshot.find(role='dialog')
assert dialog, 'dialog should open from state'
assert 'Apply' in names(snapshot, 'button')
running.press(dialog[0], 'Escape')
running.drain()
assert dialog_open.get() is False
assert dismissed == [True]
assert not running.render().find(role='dialog')

try:
    sui.tabs('Bad', ['One', 'Two'], panels=[sui.label('Only one')])
except ValueError as error:
    assert 'one panel per tab' in str(error)
else:
    raise AssertionError('mismatched tab panels accepted')
",
                c"state_bound.py",
                c"state_bound",
            )?;
            Ok(())
        })
    }

    #[test]
    fn python_callback_exceptions_reach_the_handler_and_exits_propagate() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

# The handler is process-wide and other tests may raise concurrently, so
# only exceptions tagged by this test are checked.
seen = []
def handler(error):
    if 'phase1-probe' in str(error):
        seen.append(error)

previous = sui.set_exception_handler(handler)
try:
    try:
        sui.set_exception_handler(42)
    except TypeError:
        pass
    else:
        raise AssertionError('non-callable handler accepted')

    def fail():
        raise ValueError('phase1-probe press')

    def interrupt():
        raise KeyboardInterrupt

    app = sui.App()
    app.window(sui.Window('Errors').root(sui.column([
        sui.button('Fail', on_press=fail),
        sui.button('Stop', on_press=interrupt),
    ])))
    running = app.start()
    snapshot = running.render()

    running.click(snapshot.get_one(role='button', name='Fail'))
    assert len(seen) == 1 and isinstance(seen[0], ValueError), seen
    assert seen[0].__traceback__ is not None

    def failing_task():
        raise RuntimeError('phase1-probe posted')
    running.ui_handle().post(failing_task)
    running.drain()
    assert isinstance(seen[-1], RuntimeError), seen

    state = sui.State('a')
    def failing_watch(value):
        raise LookupError('phase1-probe watch')
    subscription = state.watch(failing_watch)
    state.set('b')
    assert isinstance(seen[-1], LookupError), seen
    subscription.unsubscribe()

    try:
        running.click(snapshot.get_one(role='button', name='Stop'))
    except KeyboardInterrupt:
        pass
    else:
        raise AssertionError('KeyboardInterrupt was swallowed')
    assert not running.ui_handle().request_exit()
finally:
    assert sui.set_exception_handler(previous) is handler
",
                c"callback_errors.py",
                c"callback_errors",
            )?;
            Ok(())
        })
    }

    #[test]
    fn rich_document_view_takes_a_style() -> PyResult<()> {
        Python::attach(|py| {
            install_sui_module(py)?;
            PyModule::from_code(
                py,
                c"
import sinomo_ui as sui

def document_bounds(style=None):
    document = sui.RichDocument('# Report' + chr(10) + chr(10) + 'All checks passed')
    app = sui.App()
    app.window(sui.Window('Document', size=sui.Size(640, 480)).root(
        sui.rich_document_view(document, style=style)))
    snapshot = app.start().render()
    heading = snapshot.get_one(role='heading', name='Report').bounds
    body = snapshot.get_one(role='paragraph', name='All checks passed').bounds
    return heading, body

def raises(error, message, call):
    try:
        call()
    except error as raised:
        assert message in str(raised), raised
    else:
        raise AssertionError('expected ' + error.__name__)

article = document_bounds()
assert document_bounds('article') == article
assert document_bounds(sui.RichDocumentStyle()) == article
compact = document_bounds('compact')
assert compact[0].height < article[0].height
assert document_bounds(sui.RichDocumentStyle('compact')) == compact
assert sui.RichDocumentStyle('compact').preset == 'compact'

heading, body = document_bounds(sui.RichDocumentStyle(
    'compact', headings=[sui.RichHeadingStyle(font_size=48, line_height=56)]))
assert heading.height > article[0].height
assert body.height == compact[1].height
_, gapped = document_bounds(sui.RichDocumentStyle(block_gap=40))
assert gapped.y > article[1].y + 20
_, large = document_bounds(sui.RichDocumentStyle(
    body=sui.RichTextStyle(font_size=24, line_height=32)))
assert large.height > article[1].height
assert document_bounds(sui.RichDocumentStyle(
    code=sui.RichTextStyle(color=sui.Color.rgba(0.8, 0.2, 0.1, 1.0)),
    link=sui.RichSpanStyle(color='accent', weight=400),
    strong=sui.RichSpanStyle(style='italic'),
)) == article

raises(ValueError, 'preset', lambda: sui.RichDocumentStyle('dense'))
raises(ValueError, 'preset',
       lambda: sui.rich_document_view(sui.RichDocument(), style='dense'))
raises(TypeError, 'style', lambda: sui.rich_document_view(sui.RichDocument(), style=12))
raises(ValueError, 'theme color', lambda: sui.RichSpanStyle(color='not-a-color'))
raises(ValueError, 'heading levels', lambda: sui.RichDocumentStyle(headings=[None] * 7))
raises(ValueError, 'block gap', lambda: sui.RichDocumentStyle(block_gap=-1))
raises(ValueError, 'font size',
       lambda: sui.RichDocumentStyle(code=sui.RichTextStyle(font_size=0)))
raises(TypeError, '', lambda: sui.RichTextStyle(16))
",
                c"rich_document_style.py",
                c"rich_document_style",
            )?;
            Ok(())
        })
    }

    fn install_sui_module(py: Python<'_>) -> PyResult<()> {
        let module = PyModule::new(py, "sinomo_ui")?;
        _native(&module)?;
        let sys_modules = py
            .import("sys")?
            .getattr("modules")?
            .cast_into::<PyDict>()?;
        sys_modules.set_item("sinomo_ui", module)?;
        Ok(())
    }

    /// Expose a WOFF2 subset of Noto Sans to test scripts as `TEST_FONT`.
    /// Tests replace the `sinomo_ui` module concurrently, so the bytes live
    /// in `builtins`.
    fn install_test_font(py: Python<'_>) -> PyResult<()> {
        py.import("builtins")?.setattr(
            "TEST_FONT",
            PyBytes::new(
                py,
                include_bytes!("../../sui-text/assets/NotoSans-Ag-subset.woff2"),
            ),
        )
    }
}
