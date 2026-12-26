use crate::actions::{
    BindingAction, BindingBoolAction, BindingColorAction, BindingColorSelectAction,
    BindingIdAction, BindingNumberAction, BindingReorderAction, BindingSelectAction,
    BindingStringAction, BindingStringsAction,
};
use crate::collections::{BindingNotificationCenter, BindingVirtualListModel};
use crate::docking::{
    BindingDockCloseHandler, BindingDockPanel, BindingDockPanelBuilder, BindingDockState,
    BindingFloatingView, BindingFloatingWorkspaceState,
};
use crate::document_style::BindingRichDocumentStyle;
use crate::documents::BindingRichDocument;
use crate::drag::BindingDragScope;
use crate::errors::ForeignCallbackResult;
use crate::errors::ForeignErrorSink;
use crate::foreign_widget::ForeignWidgetCallbacks;
use crate::graphics::{
    BindingBrushPreviewSpec, BindingCanvasShape, BindingCanvasStroke, BindingCanvasViewport,
    BindingFloatingStackWindow, BindingImageFit, BindingPixelCanvasState, BindingScrollAxes,
};
use crate::handles::BindingImageHandle;
use crate::interop::{ExternalTextureDescriptor, RendererInteropTier};
use crate::layout::{
    BindingConstraintCase, BindingMasterDetailState, BindingResponsiveSidebarState,
};
use crate::scrolling::BindingFocusController;
use crate::scrolling::BindingScrollController;
use crate::state::BindingState;
use crate::tasks::BindingUiHandle;
use crate::theme::BindingTheme;
use crate::values::BindingListItem;
use crate::values::{
    BindingBool, BindingColorPaletteSwatch, BindingLayerListItem, BindingMenuItem, BindingNumber,
    BindingSegmentedControlItem, BindingStatusBarSegment, BindingTableColumn, BindingTableRow,
    BindingText, BindingTextSpan, BindingToolPaletteItem, BindingTreeItem, binding_icon_glyph_name,
};
use crate::virtual_table::{
    BindingTableModel, BindingVirtualTableColumn, BindingVirtualTableOptions,
};
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;
use sui::Alignment;
use sui::AspectRatioFit;
use sui::Axis;
use sui::ButtonAppearance;
use sui::CanvasRulerAxis;
use sui::Color;
use sui::CursorIcon;
use sui::DropEffect;
use sui::Easing;
use sui::FlexItem;
use sui::FlexJustify;
use sui::FontWeight;
use sui::GridCell;
use sui::GridTrack;
use sui::IconGlyph;
use sui::Insets;
use sui::ListAppearance;
use sui::SafeAreaEdges;
use sui::SafeAreaInsets;
use sui::SemanticTone;
use sui::SemanticsRole;
use sui::SideSheetPlacement;
use sui::SimpleColorPickerMode;
use sui::Size;
use sui::SurfaceBorder;
use sui::SurfaceElevation;
use sui::SurfaceRole;
use sui::TooltipPlacement;

/// Builds a widget subtree from a foreign callback on the UI thread.
#[derive(Clone)]
pub struct BindingWidgetBuilder {
    callback: Arc<dyn Fn() -> ForeignCallbackResult<BindingWidget> + Send + Sync + 'static>,
}

impl BindingWidgetBuilder {
    pub fn new(
        callback: impl Fn() -> ForeignCallbackResult<BindingWidget> + Send + Sync + 'static,
    ) -> Self {
        Self {
            callback: Arc::new(callback),
        }
    }

    pub fn build(&self) -> ForeignCallbackResult<BindingWidget> {
        (self.callback)()
    }
}

impl fmt::Debug for BindingWidgetBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BindingWidgetBuilder")
            .finish_non_exhaustive()
    }
}

/// Optional label typography and behavior. `None` keeps the theme's body
/// text style.
#[derive(Debug, Clone, Copy, Default)]
pub struct BindingLabelOptions {
    pub color: Option<Color>,
    pub font_size: Option<f32>,
    pub line_height: Option<f32>,
    pub weight: Option<FontWeight>,
    /// Keep the text on one line instead of wrapping it.
    pub single_line: bool,
    /// Let the user select and copy the text.
    pub selectable: bool,
}

/// Optional button presentation and semantics. `None` keeps
/// `sui::Button`'s default: a neutral tonal button with no icon.
#[derive(Debug, Clone, Default)]
pub struct BindingButtonOptions {
    pub appearance: Option<ButtonAppearance>,
    pub tone: Option<SemanticTone>,
    pub icon: Option<IconGlyph>,
    pub min_width: Option<f32>,
    pub description: Option<String>,
}

/// Optional list presentation. `None` keeps `sui::ListView`'s default: a
/// framed list.
#[derive(Debug, Clone, Copy, Default)]
pub struct BindingListViewOptions {
    pub appearance: Option<ListAppearance>,
}

/// Optional behavior shared by single- and multi-line text fields.
#[derive(Debug, Clone, Default)]
pub struct BindingTextFieldOptions {
    pub read_only: bool,
    /// Called with the text when the user submits the field, such as by
    /// pressing Enter in a single-line field.
    pub on_submit: Option<BindingStringAction>,
    pub on_focus_change: Option<BindingBoolAction>,
}

/// Optional flex container configuration. `None` keeps `sui::Flex`'s
/// default.
#[derive(Debug, Clone, Copy, Default)]
pub struct BindingFlexOptions {
    pub justify: Option<FlexJustify>,
    pub align_items: Option<Alignment>,
    pub wrap: bool,
}

/// Per-child flex sizing from host-language options. `None` keeps
/// `sui::FlexItem::new()`'s default: no growth, shrink 1, automatic basis,
/// no size limits, and the container's cross-axis alignment.
#[derive(Debug, Clone, Copy, Default)]
pub struct BindingFlexItemOptions {
    pub grow: Option<f32>,
    pub shrink: Option<f32>,
    /// Main-axis starting size in logical pixels.
    pub basis: Option<f32>,
    pub min_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
    pub align_self: Option<Alignment>,
}

impl BindingFlexItemOptions {
    pub fn to_flex_item(self) -> FlexItem {
        let mut item = FlexItem::new();
        if let Some(grow) = self.grow {
            item = item.grow(grow);
        }
        if let Some(shrink) = self.shrink {
            item = item.shrink(shrink);
        }
        if let Some(basis) = self.basis {
            item = item.basis(basis);
        }
        let min = item.min_size;
        item = item.min_size(Size::new(
            self.min_width.unwrap_or(min.width),
            self.min_height.unwrap_or(min.height),
        ));
        let max = item.max_size;
        item = item.max_size(Size::new(
            self.max_width.unwrap_or(max.width),
            self.max_height.unwrap_or(max.height),
        ));
        item.align_self = self.align_self;
        item
    }
}

/// Optional dialog configuration. Defaults match `sui::Dialog`: modal, and
/// not dismissed by a scrim click.
#[derive(Debug, Clone)]
pub struct BindingDialogOptions {
    pub description: Option<String>,
    pub modal: bool,
    pub dismiss_on_scrim: bool,
    pub max_width: Option<f32>,
    /// Footer controls placed outside the scrolling body.
    pub actions: Vec<BindingWidget>,
    /// Called after the user dismisses the dialog. A state-bound `shown`
    /// value is set to `false` first.
    pub on_dismiss: Option<BindingAction>,
}

impl Default for BindingDialogOptions {
    fn default() -> Self {
        Self {
            description: None,
            modal: true,
            dismiss_on_scrim: false,
            max_width: None,
            actions: Vec::new(),
            on_dismiss: None,
        }
    }
}

#[derive(Clone)]
pub struct BindingWidget {
    pub(crate) inner: Arc<BindingWidgetKind>,
    /// Whether an interactive control accepts input; `None` keeps the
    /// control's default. Applied by controls that support disabling.
    pub(crate) enabled: Option<BindingBool>,
    /// Accessible name overriding the one a control derives from its
    /// visible text. Applied by controls that support it.
    pub(crate) semantic_name: Option<String>,
}

#[derive(Clone)]
pub(crate) struct BindingBuildContext {
    pub(crate) errors: ForeignErrorSink,
    /// The theme the widgets being built read: that of the nearest
    /// [`BindingWidgetKind::ThemeScope`] above them, or else the app's.
    pub(crate) theme: Option<BindingTheme>,
}

impl BindingBuildContext {
    pub(crate) fn new(errors: ForeignErrorSink, theme: Option<BindingTheme>) -> Self {
        Self { errors, theme }
    }

    /// The context for the widgets under a theme scope.
    pub(crate) fn with_theme(&self, theme: BindingTheme) -> Self {
        Self {
            errors: self.errors.clone(),
            theme: Some(theme),
        }
    }
}

impl std::ops::Deref for BindingBuildContext {
    type Target = ForeignErrorSink;

    fn deref(&self) -> &Self::Target {
        &self.errors
    }
}

impl fmt::Debug for BindingWidget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.as_ref() {
            BindingWidgetKind::Label { .. } => f.debug_tuple("BindingWidget::Label").finish(),
            BindingWidgetKind::Button { .. } => f.debug_tuple("BindingWidget::Button").finish(),
            BindingWidgetKind::Icon { glyph, .. } => f
                .debug_struct("BindingWidget::Icon")
                .field("glyph", &binding_icon_glyph_name(*glyph))
                .finish(),
            BindingWidgetKind::IconButton { glyph, .. } => f
                .debug_struct("BindingWidget::IconButton")
                .field("glyph", &binding_icon_glyph_name(*glyph))
                .finish(),
            BindingWidgetKind::Link { .. } => f.debug_tuple("BindingWidget::Link").finish(),
            BindingWidgetKind::Checkbox { .. } => f.debug_tuple("BindingWidget::Checkbox").finish(),
            BindingWidgetKind::Switch { .. } => f.debug_tuple("BindingWidget::Switch").finish(),
            BindingWidgetKind::RadioButton { .. } => {
                f.debug_tuple("BindingWidget::RadioButton").finish()
            }
            BindingWidgetKind::RadioGroup { .. } => {
                f.debug_tuple("BindingWidget::RadioGroup").finish()
            }
            BindingWidgetKind::SegmentedControl { items, .. } => f
                .debug_struct("BindingWidget::SegmentedControl")
                .field("items", items)
                .finish(),
            BindingWidgetKind::Breadcrumb { items, .. } => f
                .debug_struct("BindingWidget::Breadcrumb")
                .field("items", items)
                .finish(),
            BindingWidgetKind::ListView { .. } => f.debug_tuple("BindingWidget::ListView").finish(),
            BindingWidgetKind::Table { columns, rows, .. } => f
                .debug_struct("BindingWidget::Table")
                .field("columns", columns)
                .field("rows", rows)
                .finish(),
            BindingWidgetKind::TreeView { items, .. } => f
                .debug_struct("BindingWidget::TreeView")
                .field("items", items)
                .finish(),
            BindingWidgetKind::LayerList { items, .. } => f
                .debug_struct("BindingWidget::LayerList")
                .field("items", items)
                .finish(),
            BindingWidgetKind::Menu { items, .. } => f
                .debug_struct("BindingWidget::Menu")
                .field("items", items)
                .finish(),
            BindingWidgetKind::ContextMenu { items, trigger, .. } => f
                .debug_struct("BindingWidget::ContextMenu")
                .field("items", items)
                .field("trigger", trigger)
                .finish(),
            BindingWidgetKind::TabBar { tabs, .. } => f
                .debug_struct("BindingWidget::TabBar")
                .field("tabs", tabs)
                .finish(),
            BindingWidgetKind::Tabs { tabs, .. } => f
                .debug_struct("BindingWidget::Tabs")
                .field("tabs", tabs)
                .finish(),
            BindingWidgetKind::Dialog { title, content, .. } => f
                .debug_struct("BindingWidget::Dialog")
                .field("title", title)
                .field("content", content)
                .finish(),
            BindingWidgetKind::SignalMeter { .. } => {
                f.debug_tuple("BindingWidget::SignalMeter").finish()
            }
            BindingWidgetKind::StatusBadge { tone, .. } => f
                .debug_struct("BindingWidget::StatusBadge")
                .field("tone", tone)
                .finish(),
            BindingWidgetKind::StatusBar { segments, .. } => f
                .debug_struct("BindingWidget::StatusBar")
                .field("segments", segments)
                .finish(),
            BindingWidgetKind::DetailRow { label, value, .. } => f
                .debug_struct("BindingWidget::DetailRow")
                .field("label", label)
                .field("value", value)
                .finish(),
            BindingWidgetKind::Slider { .. } => f.debug_tuple("BindingWidget::Slider").finish(),
            BindingWidgetKind::NumberInput { .. } => {
                f.debug_tuple("BindingWidget::NumberInput").finish()
            }
            BindingWidgetKind::Select { .. } => f.debug_tuple("BindingWidget::Select").finish(),
            BindingWidgetKind::ProgressBar { .. } => {
                f.debug_tuple("BindingWidget::ProgressBar").finish()
            }
            BindingWidgetKind::BusyIndicator { .. } => {
                f.debug_tuple("BindingWidget::BusyIndicator").finish()
            }
            BindingWidgetKind::TextInput { .. } => {
                f.debug_tuple("BindingWidget::TextInput").finish()
            }
            BindingWidgetKind::PasswordInput { .. } => {
                f.debug_tuple("BindingWidget::PasswordInput").finish()
            }
            BindingWidgetKind::DateTimeInput { .. } => {
                f.debug_tuple("BindingWidget::DateTimeInput").finish()
            }
            BindingWidgetKind::TextArea { .. } => f.debug_tuple("BindingWidget::TextArea").finish(),
            BindingWidgetKind::RichText { .. } => f.debug_tuple("BindingWidget::RichText").finish(),
            BindingWidgetKind::RichDocument {
                document, style, ..
            } => f
                .debug_struct("BindingWidget::RichDocument")
                .field("document", document)
                .field("style", style)
                .finish(),
            BindingWidgetKind::Image { .. } => f.debug_tuple("BindingWidget::Image").finish(),
            BindingWidgetKind::ColorSwatch { .. } => {
                f.debug_tuple("BindingWidget::ColorSwatch").finish()
            }
            BindingWidgetKind::ColorPalette { swatches, .. } => f
                .debug_struct("BindingWidget::ColorPalette")
                .field("swatches", swatches)
                .finish(),
            BindingWidgetKind::ColorPicker { .. } => {
                f.debug_tuple("BindingWidget::ColorPicker").finish()
            }
            BindingWidgetKind::SimpleColorPicker { .. } => {
                f.debug_tuple("BindingWidget::SimpleColorPicker").finish()
            }
            BindingWidgetKind::Separator { .. } => {
                f.debug_tuple("BindingWidget::Separator").finish()
            }
            BindingWidgetKind::EmptyState { title, action, .. } => f
                .debug_struct("BindingWidget::EmptyState")
                .field("title", title)
                .field("action", action)
                .finish(),
            BindingWidgetKind::ActionCard { title, .. } => f
                .debug_struct("BindingWidget::ActionCard")
                .field("title", title)
                .finish(),
            BindingWidgetKind::BrushPreview { name, spec, .. } => f
                .debug_struct("BindingWidget::BrushPreview")
                .field("name", name)
                .field("spec", spec)
                .finish(),
            BindingWidgetKind::CommandGroup {
                name,
                axis,
                children,
                ..
            } => f
                .debug_struct("BindingWidget::CommandGroup")
                .field("name", name)
                .field("axis", axis)
                .field("children", children)
                .finish(),
            BindingWidgetKind::CoverageDots { name, .. } => f
                .debug_struct("BindingWidget::CoverageDots")
                .field("name", name)
                .finish(),
            BindingWidgetKind::Dock {
                body, top, bottom, ..
            } => f
                .debug_struct("BindingWidget::Dock")
                .field("body", body)
                .field("top", top)
                .field("bottom", bottom)
                .finish(),
            BindingWidgetKind::FixedPaneSplit {
                axis,
                first,
                divider,
                second,
                ..
            } => f
                .debug_struct("BindingWidget::FixedPaneSplit")
                .field("axis", axis)
                .field("first", first)
                .field("divider", divider)
                .field("second", second)
                .finish(),
            BindingWidgetKind::FramedField { child, name, .. } => f
                .debug_struct("BindingWidget::FramedField")
                .field("name", name)
                .field("child", child)
                .finish(),
            BindingWidgetKind::MeasuredBottomDock { body, bottom, .. } => f
                .debug_struct("BindingWidget::MeasuredBottomDock")
                .field("body", body)
                .field("bottom", bottom)
                .finish(),
            BindingWidgetKind::PlacementBadge { label, .. } => f
                .debug_struct("BindingWidget::PlacementBadge")
                .field("label", label)
                .finish(),
            BindingWidgetKind::PropertyRow { label, control, .. } => f
                .debug_struct("BindingWidget::PropertyRow")
                .field("label", label)
                .field("control", control)
                .finish(),
            BindingWidgetKind::SectionLabel { label, .. } => f
                .debug_struct("BindingWidget::SectionLabel")
                .field("label", label)
                .finish(),
            BindingWidgetKind::SideSheet { title, body, .. } => f
                .debug_struct("BindingWidget::SideSheet")
                .field("title", title)
                .field("body", body)
                .finish(),
            BindingWidgetKind::SplitView {
                name,
                axis,
                first,
                second,
                ..
            } => f
                .debug_struct("BindingWidget::SplitView")
                .field("name", name)
                .field("axis", axis)
                .field("first", first)
                .field("second", second)
                .finish(),
            BindingWidgetKind::SwitchView {
                children, selected, ..
            } => f
                .debug_struct("BindingWidget::SwitchView")
                .field("children", children)
                .field("selected", selected)
                .finish(),
            BindingWidgetKind::TrailingSlotRow { body, trailing, .. } => f
                .debug_struct("BindingWidget::TrailingSlotRow")
                .field("body", body)
                .field("trailing", trailing)
                .finish(),
            BindingWidgetKind::VirtualScrollView { children, name, .. } => f
                .debug_struct("BindingWidget::VirtualScrollView")
                .field("name", name)
                .field("children", children)
                .finish(),
            BindingWidgetKind::FloatingStack { windows, name } => f
                .debug_struct("BindingWidget::FloatingStack")
                .field("name", name)
                .field("windows", windows)
                .finish(),
            BindingWidgetKind::ReorderableList { name, children, .. } => f
                .debug_struct("BindingWidget::ReorderableList")
                .field("name", name)
                .field("children", children)
                .finish(),
            BindingWidgetKind::Surface { role, child, .. } => f
                .debug_struct("BindingWidget::Surface")
                .field("role", role)
                .field("child", child)
                .finish(),
            BindingWidgetKind::ExternalSurface { tier, .. } => f
                .debug_struct("BindingWidget::ExternalSurface")
                .field("tier", tier)
                .finish(),
            BindingWidgetKind::Toolbar { axis, children, .. } => f
                .debug_struct("BindingWidget::Toolbar")
                .field("axis", axis)
                .field("children", children)
                .finish(),
            BindingWidgetKind::Grid {
                columns, children, ..
            } => f
                .debug_struct("BindingWidget::Grid")
                .field("columns", columns)
                .field("children", children)
                .finish(),
            BindingWidgetKind::GridCell { child, cell } => f
                .debug_struct("BindingWidget::GridCell")
                .field("cell", cell)
                .field("child", child)
                .finish(),
            BindingWidgetKind::AspectRatio { child, ratio, .. } => f
                .debug_struct("BindingWidget::AspectRatio")
                .field("ratio", ratio)
                .field("child", child)
                .finish(),
            BindingWidgetKind::SafeArea { child, .. } => f
                .debug_struct("BindingWidget::SafeArea")
                .field("child", child)
                .finish(),
            BindingWidgetKind::LayoutTransition {
                child, duration, ..
            } => f
                .debug_struct("BindingWidget::LayoutTransition")
                .field("duration", duration)
                .field("child", child)
                .finish(),
            BindingWidgetKind::Presence {
                child,
                shown,
                collapse,
                appear,
            } => f
                .debug_struct("BindingWidget::Presence")
                .field("shown", shown)
                .field("collapse", collapse)
                .field("appear", appear)
                .field("child", child)
                .finish(),
            BindingWidgetKind::AdaptiveView { compact, .. } => f
                .debug_struct("BindingWidget::AdaptiveView")
                .field("compact", compact)
                .finish_non_exhaustive(),
            BindingWidgetKind::ConstraintView { cases, fallback } => f
                .debug_struct("BindingWidget::ConstraintView")
                .field("cases", cases)
                .field("fallback", fallback)
                .finish(),
            BindingWidgetKind::ResponsiveSidebar {
                sidebar, content, ..
            } => f
                .debug_struct("BindingWidget::ResponsiveSidebar")
                .field("sidebar", sidebar)
                .field("content", content)
                .finish_non_exhaustive(),
            BindingWidgetKind::MasterDetail { master, detail, .. } => f
                .debug_struct("BindingWidget::MasterDetail")
                .field("master", master)
                .field("detail", detail)
                .finish_non_exhaustive(),
            BindingWidgetKind::OverlayHost { child } => f
                .debug_struct("BindingWidget::OverlayHost")
                .field("child", child)
                .finish(),
            BindingWidgetKind::NotificationHost { center, width } => f
                .debug_struct("BindingWidget::NotificationHost")
                .field("center", center)
                .field("width", width)
                .finish(),
            BindingWidgetKind::CommandPalette { name, content, .. } => f
                .debug_struct("BindingWidget::CommandPalette")
                .field("name", name)
                .field("content", content)
                .finish_non_exhaustive(),
            BindingWidgetKind::VirtualList { name, model, .. } => f
                .debug_struct("BindingWidget::VirtualList")
                .field("name", name)
                .field("model", model)
                .finish_non_exhaustive(),
            BindingWidgetKind::VirtualTable {
                name,
                columns,
                model,
                ..
            } => f
                .debug_struct("BindingWidget::VirtualTable")
                .field("name", name)
                .field("columns", columns)
                .field("model", model)
                .finish_non_exhaustive(),
            BindingWidgetKind::Canvas { name, shapes, .. } => f
                .debug_struct("BindingWidget::Canvas")
                .field("name", name)
                .field("shapes", shapes)
                .finish_non_exhaustive(),
            BindingWidgetKind::CanvasRuler { name, axis, .. } => f
                .debug_struct("BindingWidget::CanvasRuler")
                .field("name", name)
                .field("axis", axis)
                .finish_non_exhaustive(),
            BindingWidgetKind::DragDropHost { child, .. } => f
                .debug_struct("BindingWidget::DragDropHost")
                .field("child", child)
                .finish_non_exhaustive(),
            BindingWidgetKind::Draggable { child, payload, .. } => f
                .debug_struct("BindingWidget::Draggable")
                .field("child", child)
                .field("payload", payload)
                .finish_non_exhaustive(),
            BindingWidgetKind::DropTarget { child, .. } => f
                .debug_struct("BindingWidget::DropTarget")
                .field("child", child)
                .finish_non_exhaustive(),
            BindingWidgetKind::FloatingWorkspace { name, views, .. } => f
                .debug_struct("BindingWidget::FloatingWorkspace")
                .field("name", name)
                .field("views", views)
                .finish_non_exhaustive(),
            BindingWidgetKind::PixelCanvas {
                name,
                width,
                height,
                ..
            } => f
                .debug_struct("BindingWidget::PixelCanvas")
                .field("name", name)
                .field("width", width)
                .field("height", height)
                .finish_non_exhaustive(),
            BindingWidgetKind::Padding { child, insets, .. } => f
                .debug_struct("BindingWidget::Padding")
                .field("child", child)
                .field("insets", insets)
                .finish(),
            BindingWidgetKind::Align {
                child,
                horizontal,
                vertical,
            } => f
                .debug_struct("BindingWidget::Align")
                .field("child", child)
                .field("horizontal", horizontal)
                .field("vertical", vertical)
                .finish(),
            BindingWidgetKind::Background { child, .. } => f
                .debug_struct("BindingWidget::Background")
                .field("child", child)
                .finish(),
            BindingWidgetKind::ThemeScope { child, .. } => f
                .debug_struct("BindingWidget::ThemeScope")
                .field("child", child)
                .finish(),
            BindingWidgetKind::Geometry { child, .. } => f
                .debug_tuple("BindingWidget::Geometry")
                .field(child)
                .finish(),
            BindingWidgetKind::ShaderEffect { child, .. } => f
                .debug_struct("BindingWidget::ShaderEffect")
                .field("child", child)
                .finish(),
            BindingWidgetKind::CursorRegion { child, icon } => f
                .debug_struct("BindingWidget::CursorRegion")
                .field("child", child)
                .field("icon", icon)
                .finish(),
            BindingWidgetKind::SizedBox {
                child,
                width,
                height,
            } => f
                .debug_struct("BindingWidget::SizedBox")
                .field("child", child)
                .field("width", width)
                .field("height", height)
                .finish(),
            BindingWidgetKind::Stack { axis, children, .. } => f
                .debug_struct("BindingWidget::Stack")
                .field("axis", axis)
                .field("children", children)
                .finish(),
            BindingWidgetKind::SemanticRegion { name, child, .. } => f
                .debug_struct("BindingWidget::SemanticRegion")
                .field("name", name)
                .field("child", child)
                .finish(),
            BindingWidgetKind::FormRow { label, control, .. } => f
                .debug_struct("BindingWidget::FormRow")
                .field("label", label)
                .field("control", control)
                .finish(),
            BindingWidgetKind::FieldGroup { children, .. } => f
                .debug_struct("BindingWidget::FieldGroup")
                .field("children", children)
                .finish(),
            BindingWidgetKind::FormSection { title, child, .. } => f
                .debug_struct("BindingWidget::FormSection")
                .field("title", title)
                .field("child", child)
                .finish(),
            BindingWidgetKind::PanelSection { title, child, .. } => f
                .debug_struct("BindingWidget::PanelSection")
                .field("title", title)
                .field("child", child)
                .finish(),
            BindingWidgetKind::DockPanel { title, child, .. } => f
                .debug_struct("BindingWidget::DockPanel")
                .field("title", title)
                .field("child", child)
                .finish(),
            BindingWidgetKind::DockWorkspace { name, panels, .. } => f
                .debug_struct("BindingWidget::DockWorkspace")
                .field("name", name)
                .field("panels", panels)
                .finish(),
            BindingWidgetKind::StatusBarHost {
                content,
                status_bar,
            } => f
                .debug_struct("BindingWidget::StatusBarHost")
                .field("content", content)
                .field("status_bar", status_bar)
                .finish(),
            BindingWidgetKind::Tooltip { text, child, .. } => f
                .debug_struct("BindingWidget::Tooltip")
                .field("text", text)
                .field("child", child)
                .finish(),
            BindingWidgetKind::Popover {
                name,
                trigger,
                content,
                ..
            } => f
                .debug_struct("BindingWidget::Popover")
                .field("name", name)
                .field("trigger", trigger)
                .field("content", content)
                .finish(),
            BindingWidgetKind::ToolPalette { items, .. } => f
                .debug_struct("BindingWidget::ToolPalette")
                .field("items", items)
                .finish(),
            BindingWidgetKind::PresetStrip { presets, .. } => f
                .debug_struct("BindingWidget::PresetStrip")
                .field("presets", presets)
                .finish(),
            BindingWidgetKind::BrowserTabBar { tabs, .. } => f
                .debug_struct("BindingWidget::BrowserTabBar")
                .field("tabs", tabs)
                .finish(),
            BindingWidgetKind::ScrollView { axes, child, .. } => f
                .debug_struct("BindingWidget::ScrollView")
                .field("axes", axes)
                .field("child", child)
                .finish(),
            BindingWidgetKind::Flex {
                axis,
                gap,
                children,
                options,
            } => f
                .debug_struct("BindingWidget::Flex")
                .field("axis", axis)
                .field("gap", gap)
                .field("options", options)
                .field("children", children)
                .finish(),
            BindingWidgetKind::FlexItem { child, item } => f
                .debug_struct("BindingWidget::FlexItem")
                .field("item", item)
                .field("child", child)
                .finish(),
            BindingWidgetKind::Spacer => f.debug_tuple("BindingWidget::Spacer").finish(),
            BindingWidgetKind::FocusScope { child, .. } => f
                .debug_struct("BindingWidget::FocusScope")
                .field("child", child)
                .finish_non_exhaustive(),
            BindingWidgetKind::RebuildOnChange { states, .. } => f
                .debug_struct("BindingWidget::RebuildOnChange")
                .field("states", &states.len())
                .finish_non_exhaustive(),
            BindingWidgetKind::Foreign { children, .. } => f
                .debug_struct("BindingWidget::Foreign")
                .field("children", children)
                .finish(),
        }
    }
}

#[derive(Clone)]
pub(crate) enum BindingWidgetKind {
    Label {
        text: BindingText,
        options: BindingLabelOptions,
    },
    Button {
        label: BindingText,
        action: Option<BindingAction>,
        options: BindingButtonOptions,
    },
    Icon {
        glyph: IconGlyph,
        label: Option<String>,
        size: Option<f32>,
        color: Option<Color>,
    },
    IconButton {
        glyph: IconGlyph,
        label: BindingText,
        selected: BindingBool,
        enabled: BindingBool,
        size: Option<f32>,
        icon_size: Option<f32>,
        description: Option<String>,
        action: Option<BindingAction>,
    },
    Link {
        label: BindingText,
        url: BindingText,
        semantic_name: Option<String>,
        enabled: BindingBool,
        action: Option<BindingStringAction>,
    },
    Checkbox {
        label: BindingText,
        checked: BindingBool,
        action: Option<BindingBoolAction>,
    },
    Switch {
        label: BindingText,
        on: BindingBool,
        action: Option<BindingBoolAction>,
    },
    RadioButton {
        label: BindingText,
        selected: BindingBool,
        action: Option<BindingAction>,
    },
    RadioGroup {
        name: BindingText,
        options: Vec<String>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    SegmentedControl {
        name: BindingText,
        items: Vec<BindingSegmentedControlItem>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    Breadcrumb {
        name: BindingText,
        items: Vec<String>,
        current: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    ListView {
        name: BindingText,
        items: Vec<BindingListItem>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
        options: BindingListViewOptions,
    },
    Table {
        name: BindingText,
        columns: Vec<BindingTableColumn>,
        rows: Vec<BindingTableRow>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    TreeView {
        name: BindingText,
        items: Vec<BindingTreeItem>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    LayerList {
        name: BindingText,
        items: Vec<BindingLayerListItem>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    Menu {
        name: BindingText,
        items: Vec<BindingMenuItem>,
        highlighted: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    ContextMenu {
        name: String,
        trigger: BindingWidget,
        items: Vec<BindingMenuItem>,
        action: Option<BindingSelectAction>,
    },
    TabBar {
        name: BindingText,
        tabs: Vec<String>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
    },
    Tabs {
        name: BindingText,
        tabs: Vec<String>,
        selected: Option<BindingNumber>,
        /// One panel per tab, or empty to show each tab's label as its panel.
        panels: Vec<BindingWidget>,
        action: Option<BindingSelectAction>,
    },
    Dialog {
        title: BindingText,
        content: BindingWidget,
        shown: BindingBool,
        options: BindingDialogOptions,
    },
    SignalMeter {
        name: BindingText,
        active: BindingBool,
        description: Option<String>,
        bars: usize,
        size: Option<Size>,
    },
    StatusBadge {
        label: BindingText,
        tone: SemanticTone,
        icon: Option<IconGlyph>,
        min_width: Option<f32>,
    },
    StatusBar {
        segments: Vec<BindingStatusBarSegment>,
        name: Option<String>,
        description: Option<BindingText>,
        height: Option<f32>,
    },
    DetailRow {
        label: BindingText,
        value: BindingText,
        max_value_lines: Option<usize>,
    },
    Slider {
        name: BindingText,
        value: BindingNumber,
        min: f64,
        max: f64,
        step: f64,
        action: Option<BindingNumberAction>,
    },
    NumberInput {
        name: BindingText,
        value: BindingNumber,
        min: f64,
        max: f64,
        step: f64,
        precision: usize,
        action: Option<BindingNumberAction>,
    },
    Select {
        name: BindingText,
        options: Vec<String>,
        selected: Option<BindingNumber>,
        placeholder: Option<String>,
        action: Option<BindingSelectAction>,
    },
    ProgressBar {
        name: BindingText,
        value: BindingNumber,
        min: f64,
        max: f64,
        show_value: bool,
    },
    BusyIndicator {
        name: BindingText,
        label: Option<BindingText>,
        size: f32,
    },
    TextInput {
        name: BindingText,
        value: BindingText,
        placeholder: Option<String>,
        action: Option<BindingStringAction>,
        field: BindingTextFieldOptions,
    },
    PasswordInput {
        name: BindingText,
        value: BindingText,
        placeholder: Option<String>,
        action: Option<BindingStringAction>,
        field: BindingTextFieldOptions,
    },
    DateTimeInput {
        name: BindingText,
        value: BindingText,
        placeholder: Option<String>,
        action: Option<BindingStringAction>,
    },
    TextArea {
        name: BindingText,
        value: BindingText,
        placeholder: Option<String>,
        action: Option<BindingStringAction>,
        field: BindingTextFieldOptions,
    },
    RichText {
        spans: Vec<BindingTextSpan>,
        semantic_name: Option<String>,
        min_width: f32,
        min_height: f32,
    },
    RichDocument {
        document: BindingRichDocument,
        on_link: Option<BindingStringAction>,
        on_image: Option<BindingStringAction>,
        on_attachment: Option<BindingIdAction>,
        style: Option<Box<BindingRichDocumentStyle>>,
    },
    Image {
        image: BindingImageHandle,
        label: Option<String>,
        fit: BindingImageFit,
        size: Option<Size>,
    },
    ColorSwatch {
        name: String,
        color: Color,
        size: Option<Size>,
        read_only: bool,
        action: Option<BindingAction>,
    },
    ColorPalette {
        name: String,
        swatches: Vec<BindingColorPaletteSwatch>,
        selected: Option<BindingNumber>,
        action: Option<BindingColorSelectAction>,
        columns: Option<usize>,
        swatch_size: Option<f32>,
        gap: Option<f32>,
    },
    ColorPicker {
        name: String,
        color: Option<Color>,
        action: Option<BindingColorAction>,
        show_alpha: bool,
        compact: bool,
    },
    SimpleColorPicker {
        name: String,
        color: Option<Color>,
        mode: SimpleColorPickerMode,
        action: Option<BindingColorAction>,
        show_alpha: bool,
        compact: bool,
    },
    Separator {
        axis: Axis,
        name: Option<String>,
        inset: f32,
        thickness: Option<f32>,
        length: Option<f32>,
    },
    EmptyState {
        title: String,
        description: String,
        name: Option<String>,
        detail: Option<String>,
        icon: Option<IconGlyph>,
        action: Option<BindingWidget>,
        background: Option<Color>,
        transparent: bool,
    },
    ActionCard {
        title: String,
        description: String,
        icon: Option<IconGlyph>,
        tone: SemanticTone,
        enabled: BindingBool,
        action: Option<BindingAction>,
    },
    BrushPreview {
        name: String,
        kind: String,
        spec: BindingBrushPreviewSpec,
        size: Option<Size>,
    },
    CommandGroup {
        name: String,
        children: Vec<BindingWidget>,
        axis: Axis,
        padding: Option<Insets>,
        spacing: Option<f32>,
        corner_radius: Option<f32>,
        background: Option<Color>,
        border: Option<Color>,
    },
    CoverageDots {
        name: String,
        current: usize,
        target: usize,
        tone: SemanticTone,
        max_dots: usize,
        show_label: bool,
        min_width: Option<f32>,
    },
    Dock {
        body: BindingWidget,
        top: Option<(f32, BindingWidget)>,
        bottom: Option<(f32, BindingWidget)>,
        fallback_width: f32,
        fallback_body_height: f32,
    },
    FixedPaneSplit {
        axis: Axis,
        first: BindingWidget,
        divider: BindingWidget,
        second: BindingWidget,
        fixed_second: bool,
        fixed_extent: f32,
        divider_extent: f32,
        fallback_flexible_extent: f32,
    },
    FramedField {
        child: BindingWidget,
        name: Option<String>,
        description: Option<String>,
        padding: Option<Insets>,
        min_height: Option<f32>,
        fill_width: bool,
        focused: BindingBool,
        invalid: BindingBool,
    },
    MeasuredBottomDock {
        body: BindingWidget,
        bottom: BindingWidget,
        fallback_size: Size,
    },
    PlacementBadge {
        label: BindingText,
        icon: Option<IconGlyph>,
        tone: SemanticTone,
        current: Option<usize>,
        target: Option<usize>,
        min_width: Option<f32>,
    },
    PropertyRow {
        label: String,
        control: BindingWidget,
        stacked: bool,
        label_width: Option<f32>,
        control_width: Option<f32>,
        gap: Option<f32>,
    },
    SectionLabel {
        label: String,
        semantic_name: Option<String>,
        color: Option<Color>,
    },
    SideSheet {
        title: String,
        body: BindingWidget,
        description: Option<String>,
        shown: BindingBool,
        modal: bool,
        dismiss_on_scrim: bool,
        placement: SideSheetPlacement,
        width: Option<f32>,
        header_action: Option<BindingWidget>,
        actions: Vec<BindingWidget>,
        on_dismiss: Option<BindingAction>,
    },
    SplitView {
        name: Option<String>,
        axis: Axis,
        first: BindingWidget,
        second: BindingWidget,
        ratio: BindingNumber,
        min_first: f32,
        min_second: f32,
        divider_thickness: Option<f32>,
        on_change: Option<BindingNumberAction>,
    },
    SwitchView {
        children: Vec<BindingWidget>,
        selected: BindingNumber,
    },
    TrailingSlotRow {
        body: BindingWidget,
        trailing: BindingWidget,
        trailing_width: f32,
        trailing_height: f32,
        gap: f32,
    },
    VirtualScrollView {
        children: Vec<BindingWidget>,
        name: Option<String>,
        padding: Option<Insets>,
        spacing: Option<f32>,
        controller: Option<BindingScrollController>,
    },
    FloatingStack {
        windows: Vec<BindingFloatingStackWindow>,
        name: Option<String>,
    },
    ReorderableList {
        name: String,
        children: Vec<BindingWidget>,
        spacing: f32,
        drag_threshold: f32,
        preview_label: Option<String>,
        on_reorder: Option<BindingReorderAction>,
    },
    Surface {
        child: BindingWidget,
        role: SurfaceRole,
        name: Option<String>,
        border: Option<SurfaceBorder>,
        elevation: Option<SurfaceElevation>,
        radius: Option<f32>,
        padding: Option<f32>,
        fill_width: bool,
        fill_height: bool,
    },
    ExternalSurface {
        descriptor: ExternalTextureDescriptor,
        desired_size: Size,
        name: Option<String>,
        tier: RendererInteropTier,
    },
    Toolbar {
        children: Vec<BindingWidget>,
        axis: Axis,
        name: Option<String>,
        extent: Option<f32>,
        padding: Option<f32>,
        spacing: Option<f32>,
        background: Option<Color>,
        divider: bool,
    },
    Grid {
        columns: Vec<GridTrack>,
        /// Explicit row tracks; empty sizes rows to their content.
        rows: Vec<GridTrack>,
        children: Vec<BindingWidget>,
        name: Option<String>,
        column_gap: f32,
        row_gap: f32,
    },
    /// A child's explicit grid placement, applied when it is a direct child
    /// of a grid. Elsewhere only the child is built.
    GridCell {
        child: BindingWidget,
        cell: GridCell,
    },
    AspectRatio {
        child: BindingWidget,
        ratio: f32,
        fit: AspectRatioFit,
        horizontal: Alignment,
        vertical: Alignment,
    },
    SafeArea {
        child: BindingWidget,
        edges: SafeAreaEdges,
        minimum: SafeAreaInsets,
    },
    LayoutTransition {
        child: BindingWidget,
        duration: f64,
        easing: Easing,
    },
    Presence {
        child: BindingWidget,
        shown: BindingBool,
        collapse: bool,
        appear: bool,
    },
    AdaptiveView {
        compact: BindingWidget,
        medium: BindingWidget,
        expanded: BindingWidget,
        medium_breakpoint: f32,
        expanded_breakpoint: f32,
        on_class_change: Option<BindingStringAction>,
    },
    ConstraintView {
        cases: Vec<BindingConstraintCase>,
        fallback: BindingWidget,
    },
    ResponsiveSidebar {
        state: BindingResponsiveSidebarState,
        sidebar: BindingWidget,
        content: BindingWidget,
        name: Option<String>,
        medium_breakpoint: f32,
        expanded_breakpoint: f32,
        rail_width: f32,
        overlay_width: f32,
        dismiss_on_scrim: bool,
        on_mode_change: Option<BindingStringAction>,
    },
    MasterDetail {
        state: BindingMasterDetailState,
        master: BindingWidget,
        detail: BindingWidget,
        medium_breakpoint: f32,
        expanded_breakpoint: f32,
        master_width: f32,
    },
    OverlayHost {
        child: BindingWidget,
    },
    NotificationHost {
        center: BindingNotificationCenter,
        width: f32,
    },
    CommandPalette {
        name: String,
        content: BindingWidget,
        description: Option<String>,
        shown: BindingBool,
        max_width: Option<f32>,
        on_dismiss: Option<BindingAction>,
    },
    VirtualList {
        name: String,
        model: BindingVirtualListModel,
        estimated_row_height: f32,
        spacing: f32,
        padding: Option<Insets>,
        row_padding: Option<Insets>,
        overscan_viewports: f32,
        cache_capacity: usize,
        selectable: bool,
        transparent: bool,
        stick_to_end: bool,
        overlay_scroll_bars: bool,
        on_change: Option<BindingIdAction>,
        on_near_start: Option<BindingAction>,
        on_near_end: Option<BindingAction>,
    },
    VirtualTable {
        name: String,
        columns: Vec<BindingVirtualTableColumn>,
        model: BindingTableModel,
        options: BindingVirtualTableOptions,
    },
    Canvas {
        name: String,
        viewport: BindingCanvasViewport,
        shapes: Vec<BindingCanvasShape>,
        draw_stroke: BindingCanvasStroke,
        desired_size: Size,
    },
    CanvasRuler {
        axis: CanvasRulerAxis,
        name: String,
        document_size: Size,
        viewport: BindingCanvasViewport,
        viewport_size: Size,
        extent: Option<f32>,
    },
    DragDropHost {
        external_file_preview: bool,
        scope: BindingDragScope,
        child: BindingWidget,
        on_external_hover: Option<BindingStringsAction>,
        on_external_drop: Option<BindingStringAction>,
        on_external_cancel: Option<BindingAction>,
    },
    Draggable {
        scope: BindingDragScope,
        child: BindingWidget,
        payload: String,
        effect: DropEffect,
        preview_label: Option<String>,
        threshold: f32,
        on_start: Option<BindingStringAction>,
        on_end: Option<BindingStringAction>,
        /// The dock panel the drag carries instead of the text payload.
        dock_panel: Option<u64>,
    },
    DropTarget {
        on_file_drop: Option<crate::BindingFileDragAction>,
        on_file_over: Option<crate::BindingFileDragAction>,
        highlight: bool,
        scope: BindingDragScope,
        child: BindingWidget,
        effect: DropEffect,
        on_drop: Option<BindingStringAction>,
        on_hover_change: Option<BindingBoolAction>,
        on_dock_panel_drop: Option<BindingIdAction>,
        dwell_seconds: f64,
        on_dwell: Option<BindingAction>,
    },
    FloatingWorkspace {
        state: BindingFloatingWorkspaceState,
        views: Vec<BindingFloatingView>,
        name: Option<String>,
    },
    PixelCanvas {
        state: BindingPixelCanvasState,
        name: String,
        width: usize,
        height: usize,
        paper_color: Option<Color>,
        desired_size: Size,
        viewport: BindingCanvasViewport,
        fit_on_first_layout: bool,
        pixels: Vec<Color>,
    },
    Padding {
        child: BindingWidget,
        insets: Insets,
        fill_child_width: bool,
        fill_child_height: bool,
    },
    Align {
        child: BindingWidget,
        horizontal: Alignment,
        vertical: Alignment,
    },
    Background {
        child: BindingWidget,
        color: Color,
    },
    ThemeScope {
        child: BindingWidget,
        theme: BindingTheme,
    },
    Geometry {
        child: BindingWidget,
        geometry: crate::interaction::Geometry,
    },
    ShaderEffect {
        child: BindingWidget,
        shader: sui::Shader,
    },
    CursorRegion {
        child: BindingWidget,
        icon: CursorIcon,
    },
    SizedBox {
        child: Option<BindingWidget>,
        width: Option<f32>,
        height: Option<f32>,
    },
    Stack {
        children: Vec<BindingWidget>,
        axis: Axis,
        spacing: f32,
        alignment: Alignment,
    },
    SemanticRegion {
        name: BindingText,
        child: BindingWidget,
        description: Option<BindingText>,
        role: SemanticsRole,
    },
    FormRow {
        label: String,
        control: BindingWidget,
        stacked: bool,
        label_width: Option<f32>,
        control_width: Option<f32>,
        gap: Option<f32>,
    },
    FieldGroup {
        children: Vec<BindingWidget>,
        spacing: Option<f32>,
        padding: Option<f32>,
        max_width: Option<f32>,
        fill_width: bool,
    },
    FormSection {
        title: String,
        child: BindingWidget,
        description: Option<String>,
        header_action: Option<BindingWidget>,
        padding: Option<f32>,
        body_gap: Option<f32>,
        header_gap: Option<f32>,
        max_width: Option<f32>,
        fill_width: bool,
        radius: Option<f32>,
        elevation: Option<SurfaceElevation>,
    },
    PanelSection {
        title: String,
        child: BindingWidget,
        header_action: Option<BindingWidget>,
        gap: Option<f32>,
        action_gap: Option<f32>,
        collapsible: bool,
        expanded: bool,
    },
    DockPanel {
        title: String,
        child: BindingWidget,
        name: Option<String>,
        header_height: Option<f32>,
        padding: Option<f32>,
        background: Option<Color>,
        header_background: Option<Color>,
    },
    DockWorkspace {
        state: BindingDockState,
        panels: Vec<BindingDockPanel>,
        name: String,
        panel_builder: Option<BindingDockPanelBuilder>,
        on_close_request: Option<BindingDockCloseHandler>,
        lone_tab_header: bool,
        drag_scope: Option<BindingDragScope>,
        /// The UI handle bound to this widget, used to bind the states of
        /// panels built after the workspace is mounted.
        ui_handle: Arc<Mutex<Option<BindingUiHandle>>>,
    },
    StatusBarHost {
        content: BindingWidget,
        status_bar: BindingWidget,
    },
    Tooltip {
        text: String,
        child: BindingWidget,
        placement: TooltipPlacement,
    },
    Popover {
        name: String,
        trigger: BindingWidget,
        content: BindingWidget,
        open: BindingBool,
        action: Option<BindingBoolAction>,
    },
    ToolPalette {
        name: String,
        items: Vec<BindingToolPaletteItem>,
        selected: Option<BindingNumber>,
        axis: Axis,
        action: Option<BindingSelectAction>,
        extent: Option<f32>,
        padding: Option<f32>,
        spacing: Option<f32>,
        item_size: Option<f32>,
        icon_size: Option<f32>,
        background: Option<Color>,
        divider: bool,
    },
    PresetStrip {
        name: String,
        presets: Vec<String>,
        selected: Option<BindingNumber>,
        action: Option<BindingSelectAction>,
        item_width: Option<f32>,
        item_height: Option<f32>,
        gap: Option<f32>,
    },
    BrowserTabBar {
        name: String,
        tabs: Vec<String>,
        selected: Option<BindingNumber>,
        on_change: Option<BindingSelectAction>,
        on_close: Option<BindingSelectAction>,
    },
    ScrollView {
        child: BindingWidget,
        axes: BindingScrollAxes,
        name: Option<String>,
        controller: Option<BindingScrollController>,
    },
    Flex {
        axis: Axis,
        gap: f32,
        children: Vec<BindingWidget>,
        options: BindingFlexOptions,
    },
    /// A child's flex sizing, applied when it is a direct child of a flex
    /// container. Elsewhere only the child is built.
    FlexItem {
        child: BindingWidget,
        item: FlexItem,
    },
    /// Flexible empty space in a flex container.
    Spacer,
    /// A subtree whose focus a controller can move into.
    FocusScope {
        child: BindingWidget,
        controller: Option<BindingFocusController>,
    },
    /// A subtree rebuilt by a foreign callback whenever a watched state
    /// changes.
    RebuildOnChange {
        states: Vec<BindingState>,
        build: BindingWidgetBuilder,
        /// The UI handle bound to this widget, used to bind each rebuilt
        /// subtree's states.
        ui_handle: Arc<Mutex<Option<BindingUiHandle>>>,
    },
    Foreign {
        callbacks: Arc<dyn ForeignWidgetCallbacks>,
        children: Vec<BindingWidget>,
    },
}
