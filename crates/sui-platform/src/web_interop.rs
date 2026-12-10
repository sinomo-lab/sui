use std::hash::{Hash, Hasher};

use sui_core::{
    EditableTextSemantics, Rect, SemanticsAction, SemanticsNode, SemanticsRole, SemanticsState,
    SemanticsValue, ToggleState, WindowId,
};
use sui_runtime::WindowPerformanceSnapshot;

#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, collections::HashMap};

#[cfg(target_arch = "wasm32")]
use js_sys::{Array, Function, Reflect};
#[cfg(target_arch = "wasm32")]
use sui_core::{ClipboardBackend, UrlOpenerBackend, WidgetId};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{JsCast, JsValue};

#[derive(Debug, Clone, PartialEq)]
#[cfg(target_arch = "wasm32")]
pub(crate) enum WebInteropCommand {
    Click {
        target: WebInteropTarget,
    },
    Scroll {
        target: WebInteropTarget,
        delta_x: f32,
        delta_y: f32,
    },
    Key {
        target: WebInteropTarget,
        key: String,
    },
    Text {
        target: WebInteropTarget,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
#[cfg(target_arch = "wasm32")]
pub(crate) struct WebInteropTarget {
    pub widget_id: Option<WidgetId>,
    pub role: Option<String>,
    pub name: Option<String>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static NODE_PUBLICATIONS: RefCell<HashMap<u64, NodePublication>> =
        RefCell::new(HashMap::new());
}

/// What the page has of one window's node list, and what waits for it.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Default)]
struct NodePublication {
    /// The hash of the node list the page last received.
    published: Option<u64>,
    /// When the page received it, in milliseconds.
    published_at: f64,
    /// The newest node list, kept back until the page takes one again.
    held: Option<HeldNodes>,
}

/// A frame's node list that the page has not received yet. Only the
/// browser build sends one, and so reads all of it.
#[cfg(any(test, target_arch = "wasm32"))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct HeldNodes {
    window_id: WindowId,
    frame_index: u64,
    scale_factor: f64,
    viewport: sui_core::Size,
    hash: u64,
    nodes: Vec<SemanticsNode>,
}

/// What a frame's node list does to the page's copy.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
enum NodeDecision {
    /// The page has this list.
    Unchanged,
    /// The page receives the list with this frame.
    Publish,
    /// The page received a list less than its interval ago: this one is
    /// kept, and goes to the page after `wait_ms` unless a newer one does.
    Hold { wait_ms: f64 },
}

#[cfg(any(test, target_arch = "wasm32"))]
impl NodePublication {
    /// Decides what a node list with `hash` does at `now_ms`, for a page
    /// that asks for at most one list per `interval_ms`. A page that asks
    /// for no interval, with zero, receives every list that differs.
    fn decide(&mut self, hash: u64, now_ms: f64, interval_ms: f64) -> NodeDecision {
        if self.published == Some(hash) {
            self.held = None;
            return NodeDecision::Unchanged;
        }
        let since = now_ms - self.published_at;
        if self.published.is_some() && since >= 0.0 && since < interval_ms {
            return NodeDecision::Hold {
                wait_ms: interval_ms - since,
            };
        }
        self.published = Some(hash);
        self.published_at = now_ms;
        self.held = None;
        NodeDecision::Publish
    }

    /// Takes the list that was kept back, as the list the page now has.
    fn take_held(&mut self, now_ms: f64) -> Option<HeldNodes> {
        let held = self.held.take()?;
        self.published = Some(held.hash);
        self.published_at = now_ms;
        Some(held)
    }
}

/// Browser clipboard bridge used by the WebAssembly platform runner.
///
/// Reads remain synchronous and deterministic through the local mirror while
/// writes are also forwarded to the browser's asynchronous Clipboard API.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub(crate) struct WebClipboardBackend {
    text: Option<String>,
}

#[cfg(target_arch = "wasm32")]
impl ClipboardBackend for WebClipboardBackend {
    fn text(&mut self) -> Option<String> {
        self.text.clone()
    }

    fn set_text(&mut self, text: &str) {
        self.text = Some(text.to_string());
        write_browser_clipboard(text);
    }
}

#[cfg(target_arch = "wasm32")]
fn write_browser_clipboard(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(navigator) = Reflect::get(&window, &JsValue::from_str("navigator")) else {
        return;
    };
    let Ok(clipboard) = Reflect::get(&navigator, &JsValue::from_str("clipboard")) else {
        return;
    };
    let Ok(write_text) = Reflect::get(&clipboard, &JsValue::from_str("writeText")) else {
        return;
    };
    let Some(write_text) = write_text.dyn_ref::<Function>() else {
        return;
    };
    let _ = write_text.call1(&clipboard, &JsValue::from_str(text));
}

/// Opens URLs in a new browser tab, used by the WebAssembly platform runner.
///
/// The tab opens without a reference back to the app. Browsers block tabs
/// opened outside a user gesture, so open URLs while handling the click or
/// key press that asked for them.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default, Clone, Copy)]
pub struct WebUrlOpenerBackend;

#[cfg(target_arch = "wasm32")]
impl UrlOpenerBackend for WebUrlOpenerBackend {
    fn open(&mut self, url: &str) -> bool {
        web_sys::window().is_some_and(|window| {
            window
                .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
                .is_ok()
        })
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn publish_snapshot(
    window_id: WindowId,
    frame_index: u64,
    scale_factor: f64,
    viewport: sui_core::Size,
    nodes: &[SemanticsNode],
    performance: Option<&WindowPerformanceSnapshot>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(publish) = snapshot_publisher(&window) else {
        return;
    };

    let semantics_hash = semantics_hash(nodes);
    let interval_ms = snapshot_node_interval_ms(&window);
    let (decision, wait_ms) = NODE_PUBLICATIONS.with(|publications| {
        let mut publications = publications.borrow_mut();
        let publication = publications.entry(window_id.get()).or_default();
        let decision = publication.decide(semantics_hash, js_sys::Date::now(), interval_ms);
        let mut wait = None;
        if let NodeDecision::Hold { wait_ms } = decision {
            // One timer takes whatever list is the newest when it fires.
            if publication.held.is_none() {
                wait = Some(wait_ms);
            }
            publication.held = Some(HeldNodes {
                window_id,
                frame_index,
                scale_factor,
                viewport,
                hash: semantics_hash,
                nodes: nodes.to_vec(),
            });
        }
        (decision, wait)
    });
    if let Some(wait_ms) = wait_ms {
        let key = window_id.get();
        let callback =
            wasm_bindgen::closure::Closure::once_into_js(move || publish_held_nodes(key));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.unchecked_ref(),
            wait_ms.ceil() as i32,
        );
    }
    let snapshot = serialize_snapshot(
        window_id,
        frame_index,
        scale_factor,
        viewport,
        (decision == NodeDecision::Publish).then_some(nodes),
        performance,
        semantics_hash,
    );
    let _ = publish.call1(&window, &JsValue::from_str(&snapshot));
}

/// The page's function that receives snapshots, if it has one.
#[cfg(target_arch = "wasm32")]
fn snapshot_publisher(window: &web_sys::Window) -> Option<Function> {
    Reflect::get(window, &JsValue::from_str("__suiPublishSnapshot"))
        .ok()?
        .dyn_into::<Function>()
        .ok()
}

/// The shortest time the page asks for between two node lists, from its
/// `__suiSnapshotNodeIntervalMs`. Serializing a node list and reading it
/// costs the page time on every frame in which the nodes change, which is
/// every frame of a scroll or an animation. A page that sets an interval
/// receives the first list at once, and later ones no closer together than
/// the interval; the newest list always follows within that time. Zero,
/// where the page sets none, sends every list that differs from the last.
#[cfg(target_arch = "wasm32")]
fn snapshot_node_interval_ms(window: &web_sys::Window) -> f64 {
    Reflect::get(window, &JsValue::from_str("__suiSnapshotNodeIntervalMs"))
        .ok()
        .and_then(|value| value.as_f64())
        .filter(|interval| interval.is_finite() && *interval > 0.0)
        .unwrap_or(0.0)
}

/// Sends the page the node list that was kept back for a window.
#[cfg(target_arch = "wasm32")]
fn publish_held_nodes(window_key: u64) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(publish) = snapshot_publisher(&window) else {
        return;
    };
    let held = NODE_PUBLICATIONS.with(|publications| {
        publications
            .borrow_mut()
            .get_mut(&window_key)?
            .take_held(js_sys::Date::now())
    });
    let Some(held) = held else {
        return;
    };
    let snapshot = serialize_snapshot(
        held.window_id,
        held.frame_index,
        held.scale_factor,
        held.viewport,
        Some(&held.nodes),
        None,
        held.hash,
    );
    let _ = publish.call1(&window, &JsValue::from_str(&snapshot));
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn drain_commands() -> Vec<WebInteropCommand> {
    let Some(window) = web_sys::window() else {
        return Vec::new();
    };
    let Ok(drain) = Reflect::get(&window, &JsValue::from_str("__suiDrainCommands")) else {
        return Vec::new();
    };
    let Some(drain) = drain.dyn_ref::<Function>() else {
        return Vec::new();
    };
    let Ok(value) = drain.call0(&window) else {
        return Vec::new();
    };

    Array::from(&value)
        .iter()
        .filter_map(parse_command)
        .collect()
}

#[cfg(target_arch = "wasm32")]
fn parse_command(value: JsValue) -> Option<WebInteropCommand> {
    let kind = get_string(&value, "type")?;
    let target = WebInteropTarget {
        widget_id: get_widget_id(&value, "id"),
        role: get_string(&value, "role"),
        name: get_string(&value, "name"),
    };
    match kind.as_str() {
        "click" => Some(WebInteropCommand::Click { target }),
        "scroll" => Some(WebInteropCommand::Scroll {
            target,
            delta_x: get_number(&value, "deltaX").unwrap_or(0.0) as f32,
            delta_y: get_number(&value, "deltaY").unwrap_or(0.0) as f32,
        }),
        "key" => Some(WebInteropCommand::Key {
            target,
            key: get_string(&value, "key")?,
        }),
        "text" => Some(WebInteropCommand::Text {
            target,
            text: get_string(&value, "text")?,
        }),
        _ => None,
    }
}

#[cfg(target_arch = "wasm32")]
fn get_string(value: &JsValue, property: &str) -> Option<String> {
    Reflect::get(value, &JsValue::from_str(property))
        .ok()
        .and_then(|value| value.as_string())
}

#[cfg(target_arch = "wasm32")]
fn get_number(value: &JsValue, property: &str) -> Option<f64> {
    Reflect::get(value, &JsValue::from_str(property))
        .ok()
        .and_then(|value| value.as_f64())
        .filter(|value| value.is_finite())
}

#[cfg(target_arch = "wasm32")]
fn get_widget_id(value: &JsValue, property: &str) -> Option<WidgetId> {
    get_string(value, property)
        .and_then(|id| id.parse::<u64>().ok())
        .or_else(|| {
            get_number(value, property)
                .filter(|id| *id >= 0.0 && id.fract() == 0.0)
                .map(|id| id as u64)
        })
        .map(WidgetId::new)
}

fn serialize_snapshot(
    window_id: WindowId,
    frame_index: u64,
    scale_factor: f64,
    viewport: sui_core::Size,
    nodes: Option<&[SemanticsNode]>,
    performance: Option<&WindowPerformanceSnapshot>,
    semantics_hash: u64,
) -> String {
    let mut json = String::new();
    json.push('{');
    push_json_number_field(&mut json, "windowId", window_id.get() as f64);
    json.push(',');
    push_json_number_field(&mut json, "frameIndex", frame_index as f64);
    json.push(',');
    push_json_number_field(&mut json, "devicePixelRatio", scale_factor);
    json.push(',');
    push_json_string_field(
        &mut json,
        "semanticsHash",
        &format!("{semantics_hash:016x}"),
    );
    json.push(',');
    push_json_bool_field(&mut json, "nodesChanged", nodes.is_some());
    json.push(',');
    json.push_str("\"viewport\":{");
    push_json_number_field(&mut json, "width", viewport.width as f64);
    json.push(',');
    push_json_number_field(&mut json, "height", viewport.height as f64);
    json.push('}');
    json.push(',');
    json.push_str("\"performance\":");
    if let Some(performance) = performance {
        serialize_performance(&mut json, performance);
    } else {
        json.push_str("null");
    }
    json.push(',');
    json.push_str("\"nodes\":");
    if let Some(nodes) = nodes {
        json.push('[');
        for (index, node) in nodes.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            serialize_node(&mut json, node);
        }
        json.push(']');
    } else {
        json.push_str("null");
    }
    json.push('}');
    json
}

fn semantics_hash(nodes: &[SemanticsNode]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    nodes.len().hash(&mut hasher);
    for node in nodes {
        hash_node(&mut hasher, node);
    }
    hasher.finish()
}

fn hash_node(hasher: &mut impl Hasher, node: &SemanticsNode) {
    node.id.get().hash(hasher);
    node.parent.map(|id| id.get()).hash(hasher);
    semantic_role_name(&node.role).hash(hasher);
    node.name.hash(hasher);
    node.description.hash(hasher);
    hash_value(hasher, node.value.as_ref());
    hash_state(hasher, &node.state);
    node.actions.len().hash(hasher);
    for action in &node.actions {
        semantic_action_name(action).hash(hasher);
    }
    hash_editable_text(hasher, node.editable_text.as_ref());
    hash_rect(hasher, node.bounds);
}

fn hash_value(hasher: &mut impl Hasher, value: Option<&SemanticsValue>) {
    match value {
        Some(SemanticsValue::Text(text)) => {
            1_u8.hash(hasher);
            text.hash(hasher);
        }
        Some(SemanticsValue::Number(number)) => {
            2_u8.hash(hasher);
            number.to_bits().hash(hasher);
        }
        Some(SemanticsValue::Range { value, min, max }) => {
            3_u8.hash(hasher);
            value.to_bits().hash(hasher);
            min.to_bits().hash(hasher);
            max.to_bits().hash(hasher);
        }
        None => 0_u8.hash(hasher),
    }
}

fn hash_state(hasher: &mut impl Hasher, state: &SemanticsState) {
    state.disabled.hash(hasher);
    state.focused.hash(hasher);
    state.hidden.hash(hasher);
    state.hovered.hash(hasher);
    match state.checked {
        Some(ToggleState::Unchecked) => 1_u8.hash(hasher),
        Some(ToggleState::Checked) => 2_u8.hash(hasher),
        Some(ToggleState::Mixed) => 3_u8.hash(hasher),
        None => 0_u8.hash(hasher),
    }
    state.selected.hash(hasher);
    state.expanded.hash(hasher);
    state.busy.hash(hasher);
}

fn hash_editable_text(hasher: &mut impl Hasher, editable: Option<&EditableTextSemantics>) {
    let Some(editable) = editable else {
        0_u8.hash(hasher);
        return;
    };
    1_u8.hash(hasher);
    editable.caret_offset.hash(hasher);
    editable.selection.start.hash(hasher);
    editable.selection.end.hash(hasher);
    editable.multiline.hash(hasher);
    editable.password.hash(hasher);
    editable.readonly.hash(hasher);
    editable.scroll_x.to_bits().hash(hasher);
    editable.scroll_y.to_bits().hash(hasher);
}

fn hash_rect(hasher: &mut impl Hasher, rect: Rect) {
    rect.x().to_bits().hash(hasher);
    rect.y().to_bits().hash(hasher);
    rect.width().to_bits().hash(hasher);
    rect.height().to_bits().hash(hasher);
}

fn serialize_performance(json: &mut String, performance: &WindowPerformanceSnapshot) {
    json.push('{');
    push_json_number_field(json, "frameIndex", performance.frame_index as f64);
    json.push(',');
    push_json_number_field(json, "totalTimeMs", performance.total_time_ms);
    json.push(',');
    if let Some(interval) = performance.frame_interval_ms {
        push_json_number_field(json, "frameIntervalMs", interval);
    } else {
        json.push_str("\"frameIntervalMs\":null");
    }
    json.push(',');
    push_json_number_field(
        json,
        "drawCount",
        performance.renderer_submission.draw_count as f64,
    );
    json.push(',');
    push_json_number_field(
        json,
        "visibleLayerCount",
        performance.renderer_submission.visible_layer_count as f64,
    );
    json.push(',');
    push_json_number_field(json, "commandCount", performance.scene.command_count as f64);
    json.push('}');
}

fn serialize_node(json: &mut String, node: &SemanticsNode) {
    json.push('{');
    push_json_string_field(json, "id", &node.id.get().to_string());
    json.push(',');
    json.push_str("\"parent\":");
    match node.parent {
        Some(parent) => push_json_string(json, &parent.get().to_string()),
        None => json.push_str("null"),
    }
    json.push(',');
    push_json_string_field(json, "role", semantic_role_name(&node.role));
    json.push(',');
    json.push_str("\"dom\":");
    serialize_dom_descriptor(json, node);
    json.push(',');
    push_json_optional_string_field(json, "name", node.name.as_deref());
    json.push(',');
    push_json_optional_string_field(json, "description", node.description.as_deref());
    json.push(',');
    json.push_str("\"value\":");
    serialize_value(json, node.value.as_ref());
    json.push(',');
    json.push_str("\"state\":");
    serialize_state(json, &node.state);
    json.push(',');
    json.push_str("\"actions\":[");
    for (index, action) in node.actions.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        push_json_string(json, semantic_action_name(action));
    }
    json.push(']');
    json.push(',');
    json.push_str("\"editableText\":");
    serialize_editable_text(json, node.editable_text.as_ref());
    json.push(',');
    json.push_str("\"bounds\":");
    serialize_rect(json, node.bounds);
    json.push('}');
}

fn serialize_dom_descriptor(json: &mut String, node: &SemanticsNode) {
    let tag = dom_tag_name(node);
    json.push('{');
    push_json_string_field(json, "tag", tag);
    json.push(',');
    json.push_str("\"role\":");
    if let Some(role) = dom_aria_role(node, tag) {
        push_json_string(json, role);
    } else {
        json.push_str("null");
    }
    json.push(',');
    push_json_bool_field(json, "interactive", interactive_node(node));
    if node
        .editable_text
        .as_ref()
        .is_some_and(|editable| editable.password)
    {
        json.push(',');
        push_json_string_field(json, "inputType", "password");
    }
    json.push('}');
}

fn dom_tag_name(node: &SemanticsNode) -> &'static str {
    match node.role {
        SemanticsRole::Button => "button",
        SemanticsRole::Link => "a",
        SemanticsRole::TextInput => {
            if node
                .editable_text
                .as_ref()
                .is_some_and(|editable| editable.multiline)
            {
                "textarea"
            } else {
                "input"
            }
        }
        SemanticsRole::CheckBox | SemanticsRole::RadioButton | SemanticsRole::Slider => "input",
        SemanticsRole::Switch => "button",
        SemanticsRole::Document => "article",
        SemanticsRole::Paragraph => "p",
        SemanticsRole::Heading => "h2",
        SemanticsRole::Code => "pre",
        SemanticsRole::Text => "span",
        _ => "div",
    }
}

fn dom_aria_role(node: &SemanticsNode, tag: &str) -> Option<&'static str> {
    if matches!(
        (&node.role, tag),
        (SemanticsRole::Button, "button")
            | (SemanticsRole::Link, "a")
            | (SemanticsRole::TextInput, _)
            | (SemanticsRole::CheckBox, "input")
            | (SemanticsRole::RadioButton, "input")
            | (SemanticsRole::Slider, "input")
    ) {
        return None;
    }

    match node.role {
        SemanticsRole::Window => Some("main"),
        SemanticsRole::Root => Some("group"),
        SemanticsRole::GenericContainer => Some("group"),
        SemanticsRole::Separator => Some("separator"),
        SemanticsRole::List => Some("list"),
        SemanticsRole::ListItem => Some("listitem"),
        SemanticsRole::Tree => Some("tree"),
        SemanticsRole::Table => Some("table"),
        SemanticsRole::Splitter => Some("separator"),
        SemanticsRole::Breadcrumb => Some("navigation"),
        SemanticsRole::TabBar => Some("tablist"),
        SemanticsRole::Tabs => Some("group"),
        SemanticsRole::Switch => Some("switch"),
        SemanticsRole::RadioGroup => Some("radiogroup"),
        SemanticsRole::Menu => Some("menu"),
        SemanticsRole::MenuItem => Some("menuitem"),
        SemanticsRole::ContextMenu => Some("menu"),
        SemanticsRole::Tooltip => Some("tooltip"),
        SemanticsRole::Dialog | SemanticsRole::Popover => Some("dialog"),
        SemanticsRole::ProgressBar => Some("progressbar"),
        SemanticsRole::BusyIndicator => Some("status"),
        SemanticsRole::Document => Some("document"),
        SemanticsRole::Paragraph => Some("paragraph"),
        SemanticsRole::Heading => Some("heading"),
        SemanticsRole::Code => Some("code"),
        SemanticsRole::Status => Some("status"),
        SemanticsRole::Attachment => Some("group"),
        SemanticsRole::Image | SemanticsRole::ColorSwatch | SemanticsRole::Canvas => Some("img"),
        SemanticsRole::ColorPicker => Some("button"),
        SemanticsRole::ScrollView => Some("region"),
        SemanticsRole::ComboBox => Some("combobox"),
        SemanticsRole::SpinBox => Some("spinbutton"),
        SemanticsRole::Button
        | SemanticsRole::Link
        | SemanticsRole::CheckBox
        | SemanticsRole::RadioButton
        | SemanticsRole::Slider
        | SemanticsRole::Text
        | SemanticsRole::TextInput => None,
    }
}

fn interactive_node(node: &SemanticsNode) -> bool {
    interactive_role(&node.role)
        || node.actions.iter().any(|action| {
            matches!(
                action,
                SemanticsAction::Activate
                    | SemanticsAction::Expand
                    | SemanticsAction::Collapse
                    | SemanticsAction::SetValue
                    | SemanticsAction::SetSelection
                    | SemanticsAction::Increment
                    | SemanticsAction::Decrement
                    | SemanticsAction::InsertText
                    | SemanticsAction::Copy
                    | SemanticsAction::Custom(_)
            )
        })
}

fn interactive_role(role: &SemanticsRole) -> bool {
    matches!(
        role,
        SemanticsRole::Button
            | SemanticsRole::Link
            | SemanticsRole::CheckBox
            | SemanticsRole::Switch
            | SemanticsRole::RadioButton
            | SemanticsRole::MenuItem
            | SemanticsRole::Slider
            | SemanticsRole::TextInput
            | SemanticsRole::SpinBox
            | SemanticsRole::ComboBox
            | SemanticsRole::ColorPicker
            | SemanticsRole::ScrollView
    )
}

fn serialize_value(json: &mut String, value: Option<&SemanticsValue>) {
    match value {
        Some(SemanticsValue::Text(text)) => {
            json.push_str("{\"kind\":\"text\",\"text\":");
            push_json_string(json, text);
            json.push('}');
        }
        Some(SemanticsValue::Number(number)) => {
            json.push_str("{\"kind\":\"number\",\"number\":");
            json.push_str(&json_number(*number));
            json.push('}');
        }
        Some(SemanticsValue::Range { value, min, max }) => {
            json.push_str("{\"kind\":\"range\",");
            push_json_number_field(json, "value", *value);
            json.push(',');
            push_json_number_field(json, "min", *min);
            json.push(',');
            push_json_number_field(json, "max", *max);
            json.push('}');
        }
        None => json.push_str("null"),
    }
}

fn serialize_state(json: &mut String, state: &SemanticsState) {
    json.push('{');
    push_json_bool_field(json, "disabled", state.disabled);
    json.push(',');
    push_json_bool_field(json, "focused", state.focused);
    json.push(',');
    push_json_bool_field(json, "hidden", state.hidden);
    json.push(',');
    push_json_bool_field(json, "hovered", state.hovered);
    json.push(',');
    json.push_str("\"checked\":");
    match state.checked {
        Some(ToggleState::Unchecked) => push_json_string(json, "unchecked"),
        Some(ToggleState::Checked) => push_json_string(json, "checked"),
        Some(ToggleState::Mixed) => push_json_string(json, "mixed"),
        None => json.push_str("null"),
    }
    json.push(',');
    push_json_bool_field(json, "selected", state.selected);
    json.push(',');
    json.push_str("\"expanded\":");
    match state.expanded {
        Some(expanded) => json.push_str(if expanded { "true" } else { "false" }),
        None => json.push_str("null"),
    }
    json.push(',');
    push_json_bool_field(json, "busy", state.busy);
    json.push('}');
}

fn serialize_editable_text(json: &mut String, editable: Option<&EditableTextSemantics>) {
    let Some(editable) = editable else {
        json.push_str("null");
        return;
    };
    json.push('{');
    push_json_number_field(json, "caretOffset", editable.caret_offset as f64);
    json.push(',');
    push_json_number_field(json, "selectionStart", editable.selection.start as f64);
    json.push(',');
    push_json_number_field(json, "selectionEnd", editable.selection.end as f64);
    json.push(',');
    push_json_bool_field(json, "multiline", editable.multiline);
    json.push(',');
    push_json_bool_field(json, "password", editable.password);
    json.push(',');
    push_json_bool_field(json, "readonly", editable.readonly);
    json.push(',');
    push_json_number_field(json, "scrollX", editable.scroll_x as f64);
    json.push(',');
    push_json_number_field(json, "scrollY", editable.scroll_y as f64);
    json.push('}');
}

fn serialize_rect(json: &mut String, rect: Rect) {
    json.push('{');
    push_json_number_field(json, "x", rect.x() as f64);
    json.push(',');
    push_json_number_field(json, "y", rect.y() as f64);
    json.push(',');
    push_json_number_field(json, "width", rect.width() as f64);
    json.push(',');
    push_json_number_field(json, "height", rect.height() as f64);
    json.push('}');
}

fn push_json_string_field(json: &mut String, field: &str, value: &str) {
    push_json_string(json, field);
    json.push(':');
    push_json_string(json, value);
}

fn push_json_optional_string_field(json: &mut String, field: &str, value: Option<&str>) {
    push_json_string(json, field);
    json.push(':');
    if let Some(value) = value {
        push_json_string(json, value);
    } else {
        json.push_str("null");
    }
}

fn push_json_number_field(json: &mut String, field: &str, value: f64) {
    push_json_string(json, field);
    json.push(':');
    json.push_str(&json_number(value));
}

fn push_json_bool_field(json: &mut String, field: &str, value: bool) {
    push_json_string(json, field);
    json.push(':');
    json.push_str(if value { "true" } else { "false" });
}

fn push_json_string(json: &mut String, value: &str) {
    json.push('"');
    for ch in value.chars() {
        match ch {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            '\u{08}' => json.push_str("\\b"),
            '\u{0c}' => json.push_str("\\f"),
            ch if ch.is_control() => {
                json.push_str("\\u");
                json.push_str(&format!("{:04x}", ch as u32));
            }
            ch => json.push(ch),
        }
    }
    json.push('"');
}

fn json_number(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "0".to_string()
    }
}

fn semantic_role_name(role: &SemanticsRole) -> &'static str {
    match role {
        SemanticsRole::Window => "Window",
        SemanticsRole::Root => "Root",
        SemanticsRole::GenericContainer => "GenericContainer",
        SemanticsRole::Separator => "Separator",
        SemanticsRole::List => "List",
        SemanticsRole::ListItem => "ListItem",
        SemanticsRole::Tree => "Tree",
        SemanticsRole::Table => "Table",
        SemanticsRole::Splitter => "Splitter",
        SemanticsRole::Breadcrumb => "Breadcrumb",
        SemanticsRole::TabBar => "TabBar",
        SemanticsRole::Tabs => "Tabs",
        SemanticsRole::Button => "Button",
        SemanticsRole::Link => "Link",
        SemanticsRole::CheckBox => "CheckBox",
        SemanticsRole::Switch => "Switch",
        SemanticsRole::RadioButton => "RadioButton",
        SemanticsRole::RadioGroup => "RadioGroup",
        SemanticsRole::Menu => "Menu",
        SemanticsRole::MenuItem => "MenuItem",
        SemanticsRole::ContextMenu => "ContextMenu",
        SemanticsRole::Tooltip => "Tooltip",
        SemanticsRole::Dialog => "Dialog",
        SemanticsRole::Popover => "Popover",
        SemanticsRole::Slider => "Slider",
        SemanticsRole::ProgressBar => "ProgressBar",
        SemanticsRole::BusyIndicator => "BusyIndicator",
        SemanticsRole::Document => "Document",
        SemanticsRole::Paragraph => "Paragraph",
        SemanticsRole::Heading => "Heading",
        SemanticsRole::Code => "Code",
        SemanticsRole::Status => "Status",
        SemanticsRole::Attachment => "Attachment",
        SemanticsRole::Text => "Text",
        SemanticsRole::TextInput => "TextInput",
        SemanticsRole::SpinBox => "SpinBox",
        SemanticsRole::ComboBox => "ComboBox",
        SemanticsRole::Image => "Image",
        SemanticsRole::ColorSwatch => "ColorSwatch",
        SemanticsRole::ColorPicker => "ColorPicker",
        SemanticsRole::Canvas => "Canvas",
        SemanticsRole::ScrollView => "ScrollView",
    }
}

fn semantic_action_name(action: &SemanticsAction) -> &str {
    match action {
        SemanticsAction::Focus => "Focus",
        SemanticsAction::Blur => "Blur",
        SemanticsAction::Activate => "Activate",
        SemanticsAction::Expand => "Expand",
        SemanticsAction::Collapse => "Collapse",
        SemanticsAction::Increment => "Increment",
        SemanticsAction::Decrement => "Decrement",
        SemanticsAction::SetValue => "SetValue",
        SemanticsAction::SetSelection => "SetSelection",
        SemanticsAction::InsertText => "InsertText",
        SemanticsAction::DeleteBackward => "DeleteBackward",
        SemanticsAction::DeleteForward => "DeleteForward",
        SemanticsAction::Copy => "Copy",
        SemanticsAction::Cut => "Cut",
        SemanticsAction::Paste => "Paste",
        SemanticsAction::Undo => "Undo",
        SemanticsAction::Redo => "Redo",
        SemanticsAction::Custom(name) => name.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::{HeldNodes, NodeDecision, NodePublication, semantics_hash, serialize_snapshot};
    use sui_core::{
        EditableTextSemantics, Rect, SemanticsAction, SemanticsNode, SemanticsRole,
        SemanticsTextRange, SemanticsValue, Size, WidgetId, WindowId,
    };

    #[test]
    fn serializes_button_node_for_dom_mirror() {
        let mut node = SemanticsNode::new(
            WidgetId::new(7),
            SemanticsRole::Button,
            Rect::new(10.0, 20.0, 120.0, 32.0),
        );
        node.parent = Some(WidgetId::new(1));
        node.name = Some("Run \"demo\"".to_string());
        node.description = Some("Starts the selected demo\nnow".to_string());
        node.actions.push(SemanticsAction::Activate);
        node.state.focused = true;
        let nodes = [node];

        let json = serialize_snapshot(
            WindowId::new(3),
            42,
            2.0,
            Size::new(800.0, 600.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"windowId\":3"));
        assert!(json.contains("\"frameIndex\":42"));
        assert!(json.contains("\"devicePixelRatio\":2"));
        assert!(json.contains("\"semanticsHash\":"));
        assert!(json.contains("\"nodesChanged\":true"));
        assert!(json.contains("\"role\":\"Button\""));
        assert!(json.contains("\"dom\":{\"tag\":\"button\",\"role\":null,\"interactive\":true}"));
        assert!(json.contains("\"id\":\"7\""));
        assert!(json.contains("\"parent\":\"1\""));
        assert!(json.contains("\"name\":\"Run \\\"demo\\\"\""));
        assert!(json.contains("\"description\":\"Starts the selected demo\\nnow\""));
        assert!(json.contains("\"actions\":[\"Activate\"]"));
        assert!(json.contains("\"focused\":true"));
        assert!(json.contains("\"bounds\":{\"x\":10,\"y\":20,\"width\":120,\"height\":32}"));
    }

    #[test]
    fn serializes_editable_multiline_text_for_textarea_mapping() {
        let mut node = SemanticsNode::new(
            WidgetId::new(8),
            SemanticsRole::TextInput,
            Rect::new(2.0, 4.0, 240.0, 80.0),
        );
        node.name = Some("Notes".to_string());
        node.value = Some(SemanticsValue::Text("hello".to_string()));
        node.editable_text = Some(EditableTextSemantics {
            caret_offset: 5,
            selection: SemanticsTextRange::new(1, 5),
            multiline: true,
            password: false,
            readonly: false,
            scroll_x: 0.0,
            scroll_y: 12.0,
        });
        node.actions.push(SemanticsAction::InsertText);
        let nodes = [node];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"role\":\"TextInput\""));
        assert!(json.contains("\"dom\":{\"tag\":\"textarea\",\"role\":null,\"interactive\":true}"));
        assert!(json.contains("\"value\":{\"kind\":\"text\",\"text\":\"hello\"}"));
        assert!(json.contains("\"editableText\":{\"caretOffset\":5"));
        assert!(json.contains("\"selectionStart\":1"));
        assert!(json.contains("\"selectionEnd\":5"));
        assert!(json.contains("\"multiline\":true"));
        assert!(json.contains("\"password\":false"));
        assert!(json.contains("\"scrollY\":12"));
        assert!(json.contains("\"actions\":[\"InsertText\"]"));
    }

    #[test]
    fn serializes_password_editable_text_for_secure_dom_mapping() {
        let mut node = SemanticsNode::new(
            WidgetId::new(11),
            SemanticsRole::TextInput,
            Rect::new(2.0, 4.0, 240.0, 32.0),
        );
        node.name = Some("Password".to_string());
        node.value = Some(SemanticsValue::Text("secret".to_string()));
        node.editable_text = Some(EditableTextSemantics {
            caret_offset: 6,
            selection: SemanticsTextRange::new(6, 6),
            multiline: false,
            password: true,
            readonly: false,
            scroll_x: 0.0,
            scroll_y: 0.0,
        });
        let nodes = [node];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"inputType\":\"password\""));
        assert!(json.contains("\"password\":true"));
    }

    #[test]
    fn serializes_link_and_switch_dom_mappings() {
        let mut link = SemanticsNode::new(
            WidgetId::new(9),
            SemanticsRole::Link,
            Rect::new(0.0, 0.0, 100.0, 20.0),
        );
        link.name = Some("Docs".to_string());

        let mut switch = SemanticsNode::new(
            WidgetId::new(10),
            SemanticsRole::Switch,
            Rect::new(0.0, 24.0, 48.0, 24.0),
        );
        switch.name = Some("Power".to_string());
        let nodes = [link, switch];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"role\":\"Link\""));
        assert!(json.contains("\"dom\":{\"tag\":\"a\",\"role\":null,\"interactive\":true}"));
        assert!(json.contains("\"role\":\"Switch\""));
        assert!(
            json.contains("\"dom\":{\"tag\":\"button\",\"role\":\"switch\",\"interactive\":true}")
        );
    }

    #[test]
    fn serializes_list_item_dom_mapping_and_action_interactivity() {
        let mut row = SemanticsNode::new(
            WidgetId::new(11),
            SemanticsRole::ListItem,
            Rect::new(8.0, 12.0, 160.0, 32.0),
        );
        row.parent = Some(WidgetId::new(3));
        row.name = Some("Paint".to_string());
        row.description = Some("Normal / 100%".to_string());
        row.value = Some(SemanticsValue::Text("Normal / 100%".to_string()));
        row.state.selected = true;
        row.actions.push(SemanticsAction::Activate);
        let nodes = [row];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"role\":\"ListItem\""));
        assert!(
            json.contains("\"dom\":{\"tag\":\"div\",\"role\":\"listitem\",\"interactive\":true}")
        );
        assert!(json.contains("\"description\":\"Normal / 100%\""));
        assert!(json.contains("\"selected\":true"));
        assert!(json.contains("\"actions\":[\"Activate\"]"));
    }

    #[test]
    fn serializes_expandable_status_as_interactive() {
        let mut node = SemanticsNode::new(
            WidgetId::new(12),
            SemanticsRole::Status,
            Rect::new(8.0, 12.0, 200.0, 40.0),
        );
        node.name = Some("Operation details".to_string());
        node.state.expanded = Some(false);
        node.actions.push(SemanticsAction::Expand);
        let nodes = [node];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains("\"role\":\"Status\""));
        assert!(
            json.contains("\"dom\":{\"tag\":\"div\",\"role\":\"status\",\"interactive\":true}")
        );
        assert!(json.contains("\"expanded\":false"));
        assert!(json.contains("\"actions\":[\"Expand\"]"));
    }

    #[test]
    fn serializes_reused_nodes_as_lightweight_frame_update() {
        let json = serialize_snapshot(
            WindowId::new(1),
            2,
            1.0,
            Size::new(320.0, 240.0),
            None,
            None,
            0x1234,
        );

        assert!(json.contains("\"semanticsHash\":\"0000000000001234\""));
        assert!(json.contains("\"nodesChanged\":false"));
        assert!(json.contains("\"nodes\":null"));
    }

    #[test]
    fn serializes_large_semantic_ids_without_javascript_precision_loss() {
        let first_id = 0x6000_0000_0000_0001;
        let second_id = 0x6000_0000_0000_0002;
        let mut first = SemanticsNode::new(
            WidgetId::new(first_id),
            SemanticsRole::ListItem,
            Rect::new(0.0, 0.0, 100.0, 24.0),
        );
        first.parent = Some(WidgetId::new(9));
        let second = SemanticsNode::new(
            WidgetId::new(second_id),
            SemanticsRole::ListItem,
            Rect::new(0.0, 24.0, 100.0, 24.0),
        );
        let nodes = [first, second];

        let json = serialize_snapshot(
            WindowId::new(1),
            1,
            1.0,
            Size::new(320.0, 240.0),
            Some(&nodes),
            None,
            semantics_hash(&nodes),
        );

        assert!(json.contains(&format!("\"id\":\"{first_id}\"")));
        assert!(json.contains(&format!("\"id\":\"{second_id}\"")));
        assert!(json.contains("\"parent\":\"9\""));
    }

    fn held(hash: u64, frame_index: u64) -> HeldNodes {
        HeldNodes {
            window_id: WindowId::new(1),
            frame_index,
            scale_factor: 1.0,
            viewport: Size::new(800.0, 600.0),
            hash,
            nodes: Vec::new(),
        }
    }

    #[test]
    fn page_without_an_interval_receives_every_node_list_that_differs() {
        let mut publication = NodePublication::default();
        assert_eq!(publication.decide(1, 1000.0, 0.0), NodeDecision::Publish);
        assert_eq!(publication.decide(1, 1001.0, 0.0), NodeDecision::Unchanged);
        assert_eq!(publication.decide(2, 1002.0, 0.0), NodeDecision::Publish);
        assert_eq!(publication.decide(3, 1002.0, 0.0), NodeDecision::Publish);
    }

    #[test]
    fn node_lists_closer_together_than_the_interval_are_held() {
        let mut publication = NodePublication::default();
        // The first list goes at once, whatever the interval.
        assert_eq!(publication.decide(1, 1000.0, 100.0), NodeDecision::Publish);
        assert_eq!(
            publication.decide(2, 1016.0, 100.0),
            NodeDecision::Hold { wait_ms: 84.0 }
        );
        publication.held = Some(held(2, 7));
        assert_eq!(
            publication.decide(3, 1033.0, 100.0),
            NodeDecision::Hold { wait_ms: 67.0 }
        );
        publication.held = Some(held(3, 8));

        // The timer takes the newest list, which the page then has.
        let taken = publication.take_held(1100.0).expect("a list was held");
        assert_eq!((taken.hash, taken.frame_index), (3, 8));
        assert!(publication.take_held(1100.0).is_none());
        assert_eq!(
            publication.decide(3, 1116.0, 100.0),
            NodeDecision::Unchanged
        );
        assert_eq!(
            publication.decide(4, 1150.0, 100.0),
            NodeDecision::Hold { wait_ms: 50.0 }
        );

        // Once the interval has passed, a list goes with its frame.
        assert_eq!(publication.decide(4, 1200.0, 100.0), NodeDecision::Publish);
    }

    #[test]
    fn held_node_list_is_dropped_when_the_nodes_return_to_what_the_page_has() {
        let mut publication = NodePublication::default();
        assert_eq!(publication.decide(1, 1000.0, 100.0), NodeDecision::Publish);
        assert!(matches!(
            publication.decide(2, 1010.0, 100.0),
            NodeDecision::Hold { .. }
        ));
        publication.held = Some(held(2, 3));
        assert_eq!(
            publication.decide(1, 1020.0, 100.0),
            NodeDecision::Unchanged
        );
        assert!(publication.take_held(1100.0).is_none());
    }

    #[test]
    fn node_list_is_published_when_the_clock_runs_backwards() {
        let mut publication = NodePublication::default();
        assert_eq!(publication.decide(1, 1000.0, 100.0), NodeDecision::Publish);
        assert_eq!(publication.decide(2, 900.0, 100.0), NodeDecision::Publish);
    }
}
