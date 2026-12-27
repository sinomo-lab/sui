#![forbid(unsafe_code)]
// Widgets naturally combine callback trait objects and parameter-rich paint helpers.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]

// Bound the storage retained by a full rebuild to 512 boxes of each
// common type per UI thread. The empty values own no application data.
#[allow(clippy::vec_box)]
mod storage {
    use std::cell::RefCell;
    pub(super) const CAPACITY: usize = 512;
    thread_local! {
        pub(super) static LABELS: RefCell<Vec<Box<super::Label>>> = const { RefCell::new(Vec::new()) };
        pub(super) static BUTTONS: RefCell<Vec<Box<super::Button>>> = const { RefCell::new(Vec::new()) };
        pub(super) static STACKS: RefCell<Vec<Box<super::Stack>>> = const { RefCell::new(Vec::new()) };
    }

    #[test]
    fn recycled_boxes_drop_application_state_before_reuse() {
        use crate::{Button, Label, Stack};
        use std::{cell::Cell, rc::Rc};
        use sui_runtime::WidgetPod;

        struct Reenter(Rc<Cell<usize>>);
        impl Drop for Reenter {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
                drop(WidgetPod::new(Button::new("during drop")));
            }
        }
        let drops = Rc::new(Cell::new(0));
        let owned = Reenter(drops.clone());
        let text = Rc::new("previous".to_owned());
        let weak = Rc::downgrade(&text);
        let row = Stack::horizontal()
            .with_child(Label::new("").text_when(move || (*text).clone()))
            .with_child(Button::new("old").on_press(move || {
                let _ = &owned;
            }));
        let id = row.children()[0].id();
        let first = WidgetPod::new(row);
        assert!(weak.upgrade().is_some());
        drop(first);
        assert!(weak.upgrade().is_none());
        assert_eq!(drops.get(), 1);
        let (count, slot) = LABELS
            .with_borrow(|labels| (labels.len(), std::ptr::from_ref(&**labels.last().unwrap())));
        let next = WidgetPod::new(Label::new("new"));
        LABELS.with_borrow(|labels| assert_eq!(labels.len() + 1, count));
        assert_ne!(id, next.id());
        drop(next);
        LABELS.with_borrow(|labels| {
            let empty = labels.last().unwrap();
            assert_eq!(std::ptr::from_ref(&**empty), slot);
            assert_eq!(empty.text(), "");
        });
        let items: Vec<_> = (0..CAPACITY + 3)
            .map(|_| WidgetPod::new(Button::new("test")))
            .collect();
        drop(items);
        BUTTONS.with_borrow(|buttons| assert_eq!(buttons.len(), CAPACITY));
    }
}

macro_rules! reuse_widget_boxes {
    ($pool:ident, $empty:expr) => {
        fn __sui_box(self) -> Box<dyn sui_runtime::Widget> {
            if let Ok(Some(mut slot)) =
                crate::storage::$pool.try_with(|slots| slots.borrow_mut().pop())
            {
                *slot = self;
                slot
            } else {
                Box::new(self)
            }
        }

        fn __sui_release(mut self: Box<Self>) {
            // Drop every resource before borrowing the pool. A callback's
            // destructor may build more widgets or drop a sibling.
            *self = $empty;
            let _ = crate::storage::$pool.try_with(|slots| {
                let mut slots = slots.borrow_mut();
                if slots.len() < crate::storage::CAPACITY {
                    slots.push(self);
                }
            });
        }
    };
}

pub mod animation;
mod binding;
pub mod canvas;
pub mod collection;
pub mod composites;
pub mod containers;
pub mod controls;
#[cfg(test)]
mod cursor_tests;
pub mod data;
pub mod docking;
pub mod drag_drop;
mod draw;
mod editable_text;
mod editor;
mod frame;
pub mod hdr_theme;
mod inherit;
pub mod layout_policy;
pub mod media;
pub mod overlay;
pub mod panes;
pub mod presence;
pub mod reorderable;
pub mod rich_document;
pub mod rich_text;
pub mod selection;
mod shader_effect;
mod text_align;
pub mod text_command;
pub mod text_surface;
pub mod theme;
#[cfg(test)]
mod theme_made_tests;
#[cfg(test)]
mod theme_scope_testing;
pub mod workspace;

pub use animation::{
    ANIMATION_DOCUMENT_VERSION, AnimatedValue, AnimationBinding, AnimationBindingInvalidation,
    AnimationDocument, AnimationDocumentFormatError, AnimationEditorCommand, AnimationEditorState,
    AnimationPlayer, AnimationProperty, AnimationPropertyPath, AnimationSelection, AnimationSpec,
    AnimationTargetId, AnimationTick, AnimationValue, AnimationValueKind, Blink, Clip,
    CompiledClip, CompiledTimeline, CompiledTrack, Easing, Interpolate, Keyframe,
    KeyframeSelection, LoopMode, MIN_ANIMATION_DOCUMENT_VERSION, MotionScalar, MotionValue,
    PlaybackSpan, PlaybackState, Progress, Pulse, SampleBatch, SampleBuffer, SampledAnimationValue,
    SharedCompiledTimeline, SpringF32, SpringSpec, Stagger, StaggerOrigin, Timeline,
    TimelineBindingSink, TimelineMarker, TimelinePlayer, TimelineSnap, TimelineTick, Track,
    Transition, invalidation_for_animation_property,
};
pub use canvas::{
    Canvas, CanvasColors, CanvasGridStyle, CanvasItemId, CanvasPath, CanvasPlacement,
    CanvasResizeHandle, CanvasRuler, CanvasRulerAxis, CanvasRulerColors, CanvasShape,
    CanvasSpatialIndex, CanvasStroke, CanvasSurface, CanvasViewport, CanvasZoomBehavior,
    CanvasZoomContext, PixelCanvas, PixelCanvasBlendMode, PixelCanvasBrushShape, PixelCanvasColors,
    PixelCanvasExportSnapshot, PixelCanvasState, PixelCanvasTool, paint_canvas_grid,
};
pub use collection::{
    CollectionAnchor, CollectionAnchorGravity, CollectionChange, CollectionDelta,
    CollectionExtentIndex, CollectionModelError, CollectionSync, CollectionWindow, ScrollAlignment,
    VirtualCollectionModel, VirtualCollectionSource, VirtualList, VirtualListChrome,
    VirtualListSelectionMode, VirtualListState, VirtualViewportSnapshot,
};
pub use composites::{
    ActionCard, ActionTileGeometry, ActionTilePaint, BottomSheet, BrowserTabBar, CalloutPaint,
    CodePanelPaint, CodeTextLine, CodeTextPaint, CodeTextSpan, CommandButtonFill,
    CommandButtonPaint, CommandGroup, CommandPalette, ContextMenu, ContextMenuHandle, CoverageDots,
    CoverageDotsConfig, DetailRow, Dialog, DisclosureButtonPaint, DockPanel, EmptyState,
    EmptyStatePaint, FieldGroup, FormRow, FormSection, FramedField, HairlineEdge, Menu, MenuItem,
    PanelSection, PlacementBadge, PlacementBadgePaint, Popover, PopoverAlignment, PresetStrip,
    ProgressBar, PropertyRow, PropertyRowLayout, SectionLabel, SectionLabelPaint,
    SectionPanelGeometry, SectionPanelPaint, SegmentedControl, SegmentedControlItem, ShadowBox,
    SheetState, SideSheet, SideSheetPlacement, Spinner, StatusBadge, StatusBar, StatusBarHost,
    StatusBarSegment, Surface, SurfaceAppearance, SurfaceBorder, SurfaceElevation, SurfaceRole,
    TabBar, TabBarItem, Tabs, ToolPalette, ToolPaletteItem, Toolbar, Tooltip, TooltipAlignment,
    TooltipPlacement, detail_row_height_for_value, paint_action_tile, paint_border, paint_callout,
    paint_code_lines, paint_code_panel, paint_command_button, paint_coverage_dots,
    paint_coverage_dots_with_config, paint_detail_row_at, paint_disclosure_button,
    paint_empty_state, paint_hairline, paint_placement_badge, paint_placement_badge_with,
    paint_progress_bar, paint_rounded_panel, paint_rounded_rect, paint_section_label,
    paint_section_label_detail, paint_section_panel, paint_status_badge,
};
pub use containers::{
    Align, Background, ContentExtent, CursorRegion, Dock, FixedPaneSplit, Flex, MeasuredBottomDock,
    Overflow, Padding, RebuildOnChange, RebuildOnConstraints, ScrollAxes, ScrollBar,
    ScrollBarColors, ScrollState, ScrollView, SemanticRegion, SizedBox, Stack, SwitchView,
    TrailingSlotRow, VirtualScrollView,
};
pub use controls::{
    BUILTIN_ICON_GLYPHS, Button, ButtonAppearance, Checkbox, CheckboxIndicatorState,
    ChoiceAppearance, DateTimeInput, FieldAppearance, Icon, IconButton, IconButtonPaint, IconGlyph,
    InteractionPreview, Label, Link, NumberInput, PasswordInput, RadioButton, RadioGroup, Select,
    Separator, Slider, Switch, TextArea, TextInput, draw_glyph, paint_checkbox_indicator,
    paint_icon_button,
};
pub use data::{
    Breadcrumb, BreadcrumbItem, BreadcrumbOverflow, LayerList, LayerListItem,
    LayerListReorderChange, LeadingLabelCellPaint, ListAppearance, ListItem, ListView, Table,
    TableColumn, TableColumnAlignment, TableRow, TextBlockPaint, TextCellPaint, TreeItem, TreeView,
    VirtualTable, VirtualTableColumn, VirtualTableRowActivationKind, VirtualTableRowContext,
    VirtualTableSortDirection, VirtualTableState, paint_leading_label_cell, paint_text_block,
    paint_text_cell,
};
pub use docking::{
    DOCK_PANEL_DRAG_KIND, DockCloseAction, DockFloatingGroup, DockLayoutError, DockNode,
    DockPanelId, DockPanelOptions, DockPlacement, DockWorkspace, DockWorkspaceSnapshot,
    DockWorkspaceState, DockZone,
};
pub use drag_drop::{DragDropHost, Draggable, DropHover, DropTarget};
pub use hdr_theme::{
    EffectToken, HdrColorRoles, HdrEffectTokens, HdrLuminanceTokens, HdrMaterialTokens,
    HdrPolicyTokens, HdrThemeMode, HdrThemeTokens, MaterialToken, ResolvedEffectStyle,
    ResolvedHdrStyle, ResolvedMaterialStyle, SemanticColorToken, WidgetColorRole, WidgetEffectRole,
    WidgetLuminanceRole, WidgetMaterialRole, resolve_effect_role, resolve_luminance_role,
    resolve_material_role, resolve_semantic_color, resolve_widget_hdr_style,
};
pub use inherit::{Provide, ThemeContext, ThemeScope, WidgetTheme};
pub(crate) use inherit::{Themed, ThemedValue};
pub use layout_policy::{
    AspectRatio, AspectRatioFit, Grid, GridCell, LayoutTransition, SafeArea, SafeAreaEdges,
};
pub use media::{
    BrushPreview, BrushPreviewShape, BrushPreviewSpec, ColorPalette, ColorPaletteSwatch,
    ColorPicker, ColorPickerColors, ColorSwatch, Image, ImageFit, SignalMeter, SimpleColorPicker,
    SimpleColorPickerMode,
};
pub use overlay::{
    NotificationCenter, NotificationHost, NotificationId, NotificationUrgency, OverlayAlignment,
    OverlayCollisionPolicy, OverlayHost, OverlayPlacement, OverlayPlacementRequest,
    OverlayPlacementResult, OverlaySide, TransientNotification, place_overlay,
};
pub use panes::{
    FloatingStack, FloatingViewConfig, FloatingViewSnapshot, FloatingWorkspace,
    FloatingWorkspaceState, SplitExtent, SplitPaneSide, SplitState, SplitStateSnapshot, SplitView,
};
pub use presence::{KeyedStack, Presence, PresenceTransition};
pub use reorderable::{ReorderableList, ReorderableListChange};
pub use rich_document::{
    BasicSyntaxHighlighter, RichAttachment, RichBlockId, RichDocumentBlock, RichDocumentBlockKind,
    RichDocumentModel, RichDocumentRenderContext, RichDocumentRendererRegistry,
    RichDocumentSnapshot, RichDocumentSpan, RichDocumentStatus, RichDocumentStyle,
    RichDocumentUpdate, RichDocumentView, RichDocumentViewState, RichExtensionBlock,
    RichHeadingStyle, RichInlineImage, RichInlineKind, RichInlineStyle, RichLink, RichListItem,
    RichSpanStyle, RichSyntaxHighlighter, RichSyntaxSpan, RichSyntaxTokenKind, RichTable,
    RichTableAlignment, RichTableCell,
};
pub use rich_text::{RichText, RichTextSourceMap, RichTextSourceSpan};
pub use selection::{
    SelectionChange, SelectionClipboardBehavior, SelectionEntry, SelectionIntent, SelectionOrder,
    SelectionOwnerId, SelectionPayload, SelectionPoint, SelectionScope, TextSelectionInfo,
};
pub use shader_effect::ShaderEffect;
pub use text_align::{
    ElidedLine, Elision, Paragraph, TextOverflow, TextPlacement, TextShaper, VerticalAlign,
    paint_text, paint_text_line, paint_text_line_elided, text_line_baseline, wrap_text_lines,
};
pub use text_command::{TEXT_COMMAND, TextCommand};
pub use text_surface::{
    TextSurface, TextSurfaceOverlayKind, TextSurfaceStatus, TextSurfaceStyleOverlay,
    TextSurfaceStyleSpan,
};
pub use theme::{
    ControlMetrics, ControlPalette, ControlSize, ControlStateMetrics, ControlTypography,
    DecorativeColors, DecorativeHue, DecorativePalette, DefaultTheme, GlowTone, NeutralRamp,
    SemanticTone, SurfacePalette, ThemeAspectRatios, ThemeBlurScale, ThemeBoxShadowScale,
    ThemeBreakpoints, ThemeColorScheme, ThemeColors, ThemeContainers, ThemeDensity,
    ThemeDropShadowScale, ThemeFontFamilies, ThemeFontStack, ThemeFontWeights, ThemeGlows,
    ThemeInsetShadowScale, ThemeLeading, ThemeMotion, ThemePerspective, ThemeRadii, ThemeShadow,
    ThemeShadowLayer, ThemeShadows, ThemeTextScale, ThemeTextShadowScale, ThemeTextToken,
    ThemeTracking, ToneRoles, paint_theme_glow, paint_theme_inset_shadow, paint_theme_shadow,
};
pub use workspace::{
    AdaptiveBreakpoints, AdaptiveClass, AdaptiveView, ConstraintOrientation, ConstraintQuery,
    ConstraintView, MasterDetail, MasterDetailRoute, MasterDetailState, ResponsiveSidebar,
    ResponsiveSidebarMode, ResponsiveSidebarSnapshot, ResponsiveSidebarState,
};
