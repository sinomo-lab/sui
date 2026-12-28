#![forbid(unsafe_code)]

//! Public Rust facade for SUI.
//!
//! Most applications can import [`prelude`] and construct an [`App`] with one
//! or more [`Window`] values. Lower-level runtime, scene, renderer, and widget
//! types are re-exported for custom widgets, embedding, tests, and tooling.
//!
//! ```no_run
//! use sui::prelude::*;
//!
//! fn main() -> Result<()> {
//!     App::new()
//!         .main_window("Hello SUI", Label::new("Ready"))
//!         .run()
//! }
//! ```

/// User-facing application, window, resource, and wake-handle builders.
pub mod app;
/// Composite widgets and application-shell building blocks.
pub mod composites;
/// Layout and containment widgets.
pub mod containers;
/// Primitive controls, labels, inputs, and icons.
pub mod controls;

pub use app::{App, ResourceRegistry, UiHandle, Window};

pub use composites::{
    ActionTileGeometry, ActionTilePaint, BottomSheet, BrowserTabBar, CalloutPaint, CodePanelPaint,
    CodeTextLine, CodeTextPaint, CodeTextSpan, CommandButtonFill, CommandButtonPaint, CommandGroup,
    CommandPalette, ContextMenu, ContextMenuHandle, Dialog, DisclosureButtonPaint, DockPanel,
    EmptyState, EmptyStatePaint, FieldGroup, FormRow, FormSection, FramedField, HairlineEdge, Menu,
    MenuItem, PanelSection, Popover, PopoverAlignment, PresetStrip, ProgressBar, PropertyRow,
    PropertyRowLayout, SectionLabel, SectionLabelPaint, SectionPanelGeometry, SectionPanelPaint,
    ShadowBox, SheetState, SideSheet, SideSheetPlacement, Spinner, StatusBar, StatusBarHost,
    StatusBarSegment, Surface, SurfaceAppearance, SurfaceBorder, SurfaceElevation, SurfaceRole,
    TabBar, TabBarItem, Tabs, ToolPalette, ToolPaletteItem, Toolbar, Tooltip, TooltipAlignment,
    TooltipPlacement, paint_action_tile, paint_border, paint_callout, paint_code_lines,
    paint_code_panel, paint_command_button, paint_disclosure_button, paint_empty_state,
    paint_hairline, paint_placement_badge_with, paint_rounded_panel, paint_rounded_rect,
    paint_section_label, paint_section_label_detail, paint_section_panel,
};
pub use containers::{
    Align, Background, ContentExtent, CursorRegion, Dock, FixedPaneSplit, Flex, MeasuredBottomDock,
    Overflow, Padding, RebuildOnChange, RebuildOnConstraints, ScrollAxes, ScrollBar,
    ScrollBarColors, ScrollState, ScrollView, SemanticRegion, ShaderEffect, SizedBox, Stack,
    SwitchView, TrailingSlotRow, VirtualScrollView,
};
pub use controls::{
    BUILTIN_ICON_GLYPHS, Button, ButtonAppearance, Checkbox, CheckboxIndicatorState,
    ChoiceAppearance, DateTimeInput, FieldAppearance, Icon, IconButton, IconButtonPaint, IconGlyph,
    InteractionPreview, Label, Link, NumberInput, PasswordInput, RadioButton, RadioGroup, Select,
    Separator, Slider, Switch, TextArea, TextInput, draw_glyph, paint_checkbox_indicator,
    paint_icon_button,
};
pub use sui_core::{
    AsyncWakeToken, Clipboard, ClipboardBackend, Color, ColorSpace, CursorGrabMode, CursorIcon,
    CustomEvent, DirtyRegion, DpiInfo, DragDropScope, DragEvent, DragEventKind, DragOutcome,
    DragPayload, DragPreview, DragScopeId, DragSessionId, DropEffect, DropEffects, Error, Event,
    FileDragEvent, FontHandle, ImageHandle, ImeEvent, InvalidationKind, InvalidationRequest,
    InvalidationTarget, KeyState, KeyboardEvent, LocalClipboardBackend, LocalUrlOpenerBackend,
    Modifiers, MotionPolicy, MotionPreference, Oklch, Path, PathBuilder, PathElement, Point,
    PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerKind,
    RawMouseMotionEvent, Rect, Result, SafeAreaInsets, ScrollDelta, SemanticsAction,
    SemanticsActionRequest, SemanticsEvent, SemanticsLiveRegion, SemanticsNode, SemanticsPopupKind,
    SemanticsRelations, SemanticsRole, SemanticsState, SemanticsTextRange, SemanticsValue, Size,
    SurfaceId, TimerToken, ToggleState, Transform, UrlOpener, UrlOpenerBackend, UrlPolicy, Vector,
    WakeEvent, WidgetId, WindowEvent, WindowId,
};
pub use sui_layout::Padding as Insets;
pub use sui_layout::{
    Alignment, Axis, Constraints, FlexAlignContent, FlexBasis, FlexItem, FlexItemLayout,
    FlexItemMeasure, FlexJustify, FlexLayout, FlexLineLayout, FlexStyle, FlexWrap, GridItem,
    GridItemLayout, GridLayout, GridPlacement, GridStyle, GridTrack, GridTrackMax, IntrinsicSize,
    LayoutContext, arrange_flex, flex_layout, grid_layout,
};
#[cfg(all(target_os = "android", feature = "mobile"))]
pub use sui_platform::AndroidApp;
/// The canvas element a browser app draws a window on.
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub use sui_platform::WebCanvas;
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub use sui_platform::WebUrlOpenerBackend;
#[cfg(any(feature = "desktop", feature = "web", feature = "mobile"))]
pub use sui_platform::{
    DesktopExtension, DesktopExtensionContext, DesktopPlatform, DesktopWindow, FileDialogFilter,
    FileDialogFuture, FileDialogMode, FileDialogRequest, FileDialogSelection, FileDialogService,
    FolderEntry, HeadlessPlatform, NativeFileDialogs, PlatformFile, PlatformFolder, PlatformWindow,
    Waker, show_file_dialog,
};
#[cfg(all(
    feature = "desktop",
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
pub use sui_platform::{DesktopPumpStatus, PumpedDesktop};
#[cfg(all(
    feature = "desktop",
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
pub use sui_platform::{OsClipboardBackend, OsUrlOpenerBackend};
pub use sui_reactive::{
    Change as ObservableChange, Changed, Observable, Observer, Selector, Signal, SourceId,
    Subscription, Task, TaskHandle, TaskState, WeakObserver, Zip, batch, combine, combine_named,
};
#[cfg(feature = "wgpu")]
pub use sui_render_wgpu::{
    DisplayCapabilities, DisplayColorPrimaries, OutputGamut, RendererCapabilities, RendererInterop,
    RequestedToneMappingMode, RgbaImage, StemDarkening, TextCoveragePolicy, TextHinting,
    WgpuExternalTextureContext, WgpuExternalTextureRegistry, WgpuRenderer,
};
pub use sui_runtime::{
    AnimateCtx, Application as RuntimeApplication, ArrangeCtx, Command, CommandController,
    CommandCtx, CommandDelivery, CommandKey, CommandSender, CommandTarget, CoordinateMap,
    DEFAULT_SUI_LOGO_SVG, EXTERNAL_WAKE_KIND, EmbeddedSvgImageResource, EventCtx, EventPhase,
    EventRoutePhase, EventRouteStep, FocusRestorePolicy, FocusScope, FocusScopeState, FocusState,
    FrameClock, FramePacing, FrameSchedule, HitRegion, IconSet, InheritedValues, KeyedChildren,
    KeyedReconcile, LayerOptions, MeasureCtx, Motion, OVERLAY_DISMISS_REQUEST, OutputColorRange,
    OverlayDismissPolicy, OverlayDismissReason, OverlayDismissRequest, OverlayFocusBehavior,
    OverlayInitialFocus, OverlayKind, OverlayModality, OverlayOptions, PaintBoundaryMode, PaintCtx,
    REACTIVE_CHANGED, RenderOutput, Runtime, SemanticsCtx, SemanticsReuse, SemanticsUpdate,
    SingleChild, StackHostOptions, StackOrderPolicy, StackSurfaceOptions, Widget, WidgetChildren,
    WidgetDiagnosticsCtx, WidgetPod, WidgetPodMutVisitor, WidgetPodVisitor, WindowBuilder,
    WindowColorManagementMode, WindowCursorState, WindowDynamicRangeMode, WindowIcon,
    WindowOutputColorPrimaries, WindowRenderOptions, WindowRenderSettings, WindowStemDarkening,
    WindowTextCompositing, WindowTextCoveragePolicy, WindowTextHinting, WindowTextSubpixelOrder,
    WindowToneMappingMode, app_motion_preference, clear_icon_set, clear_window_render_options,
    default_sui_logo_image, has_icon_set, install_icon_set, mark_output_untracked, motion_policy,
    motion_time_scale, reset_motion_settings, set_app_motion_preference, set_motion_time_scale,
    set_system_motion_preference, set_window_render_options, set_window_render_settings,
    system_motion_preference, window_output_color_range, window_output_color_range_signal,
    window_render_options, window_render_settings,
};
pub use sui_scene::{
    Border, Brush, GradientStop, ImagePixelSnap, ImageRegistry, ImageSampling, ImageSource,
    LayerCompositionMode, LayerProperties, RegisteredExternalImage, RegisteredImage,
    RegisteredImageFormat, Scene, SceneCommand, SceneFrame, Shader, ShaderUniform, ShadowParams,
    ShadowPlacement, StrokeStyle, TextCompositing, TextRenderCoveragePolicy, TextRenderHinting,
    TextRenderMode, TextRenderPolicy, TextRenderSettings, TextRenderStemDarkening,
    TextSubpixelOrder, WidgetShader,
};
pub use sui_text::{
    FontFamilyStack, FontFeature, FontFeatures, FontRegistry, FontStretch, FontStyle, FontWeight,
    PersistentTextLayout, RegisteredFont, ResolvedTextFace, ShapedGlyph, ShapedText,
    ShapedTextWindow, TextAffinity, TextAlign, TextCluster, TextCursor, TextDirection,
    TextDocument, TextFlowDirection, TextGlyphInstance, TextLayout, TextLayoutCacheLimits,
    TextLayoutHandle, TextLayoutId, TextLayoutMetadata, TextLayoutRegistry, TextLayoutRequest,
    TextLayoutRun, TextLayoutVersion, TextLayoutView, TextLine, TextLineWindow, TextMeasurement,
    TextParagraph, TextParagraphLayout, TextParagraphStyle, TextRun, TextRunView, TextSelection,
    TextSelectionGeometry, TextSpan, TextSpanId, TextStyle, TextWrap, TextWritingMode,
};
pub use sui_widgets::SignalMeter;
pub use sui_widgets::animation::{
    ANIMATION_DOCUMENT_VERSION, AnimatedValue, AnimationBinding, AnimationBindingInvalidation,
    AnimationDocument, AnimationDocumentFormatError, AnimationEditorCommand, AnimationEditorState,
    AnimationPlayer, AnimationProperty, AnimationPropertyPath, AnimationSelection, AnimationSpec,
    AnimationTargetId, AnimationTick, AnimationValue, AnimationValueKind, Blink, Clip,
    CompiledClip, CompiledTimeline, CompiledTrack, Easing, Interpolate, Keyframe,
    KeyframeSelection, LoopMode, MotionScalar, MotionValue, PlaybackState, Progress, Pulse,
    SampleBatch, SampleBuffer, SampledAnimationValue, SharedCompiledTimeline, SpringF32,
    SpringSpec, Timeline, TimelineBindingSink, TimelinePlayer, TimelineSnap, TimelineTick, Track,
    Transition, invalidation_for_animation_property,
};
pub use sui_widgets::animation::{
    MIN_ANIMATION_DOCUMENT_VERSION, PlaybackSpan, Stagger, StaggerOrigin, TimelineMarker,
};
pub use sui_widgets::{
    ActionCard, AdaptiveBreakpoints, AdaptiveClass, AdaptiveView, AspectRatio, AspectRatioFit,
    BasicSyntaxHighlighter, Breadcrumb, BreadcrumbItem, BreadcrumbOverflow, BrushPreview,
    BrushPreviewShape, BrushPreviewSpec, Canvas, CanvasColors, CanvasGridStyle, CanvasItemId,
    CanvasPath, CanvasPlacement, CanvasResizeHandle, CanvasRuler, CanvasRulerAxis,
    CanvasRulerColors, CanvasShape, CanvasSpatialIndex, CanvasStroke, CanvasSurface,
    CanvasViewport, CanvasZoomBehavior, CanvasZoomContext, CollectionAnchor,
    CollectionAnchorGravity, CollectionChange, CollectionDelta, CollectionExtentIndex,
    CollectionModelError, CollectionSync, CollectionWindow, ColorPalette, ColorPaletteSwatch,
    ColorPicker, ColorPickerColors, ColorSwatch, ConstraintOrientation, ConstraintQuery,
    ConstraintView, ControlMetrics, ControlPalette, ControlSize, ControlTypography, CoverageDots,
    CoverageDotsConfig, DOCK_PANEL_DRAG_KIND, DecorativeColors, DecorativeHue, DecorativePalette,
    DefaultTheme, DetailRow, DockCloseAction, DockFloatingGroup, DockLayoutError, DockNode,
    DockPanelId, DockPanelOptions, DockPlacement, DockWorkspace, DockWorkspaceSnapshot,
    DockWorkspaceState, DockZone, DragDropHost, Draggable, DropHover, DropTarget, EffectToken,
    FloatingStack, FloatingViewConfig, FloatingViewSnapshot, FloatingWorkspace,
    FloatingWorkspaceState, GlowTone, Grid, GridCell, HdrColorRoles, HdrEffectTokens,
    HdrLuminanceTokens, HdrMaterialTokens, HdrPolicyTokens, HdrThemeMode, HdrThemeTokens, Image,
    ImageFit, LayerList, LayerListItem, LayerListReorderChange, LayoutTransition,
    LeadingLabelCellPaint, ListAppearance, ListItem, ListView, MasterDetail, MasterDetailRoute,
    MasterDetailState, MaterialToken, NeutralRamp, NotificationCenter, NotificationHost,
    NotificationId, NotificationUrgency, OverlayAlignment, OverlayCollisionPolicy, OverlayHost,
    OverlayPlacement, OverlayPlacementRequest, OverlayPlacementResult, OverlaySide, PixelCanvas,
    PixelCanvasBlendMode, PixelCanvasBrushShape, PixelCanvasColors, PixelCanvasExportSnapshot,
    PixelCanvasState, PixelCanvasTool, PlacementBadge, PlacementBadgePaint, ReorderableList,
    ReorderableListChange, ResolvedEffectStyle, ResolvedHdrStyle, ResolvedMaterialStyle,
    ResponsiveSidebar, ResponsiveSidebarMode, ResponsiveSidebarSnapshot, ResponsiveSidebarState,
    RichAttachment, RichBlockId, RichDocumentBlock, RichDocumentBlockKind, RichDocumentModel,
    RichDocumentRenderContext, RichDocumentRendererRegistry, RichDocumentSnapshot,
    RichDocumentSpan, RichDocumentStatus, RichDocumentStyle, RichDocumentUpdate, RichDocumentView,
    RichDocumentViewState, RichExtensionBlock, RichHeadingStyle, RichInlineImage, RichInlineKind,
    RichInlineStyle, RichLink, RichListItem, RichSpanStyle, RichSyntaxHighlighter, RichSyntaxSpan,
    RichSyntaxTokenKind, RichTable, RichTableAlignment, RichTableCell, RichText, RichTextSourceMap,
    RichTextSourceSpan, SafeArea, SafeAreaEdges, ScrollAlignment, SegmentedControl,
    SegmentedControlItem, SelectionChange, SelectionClipboardBehavior, SelectionEntry,
    SelectionIntent, SelectionOrder, SelectionOwnerId, SelectionPayload, SelectionPoint,
    SelectionScope, SemanticColorToken, SemanticTone, SimpleColorPicker, SimpleColorPickerMode,
    SplitExtent, SplitPaneSide, SplitState, SplitStateSnapshot, SplitView, StatusBadge,
    SurfacePalette, TEXT_COMMAND, Table, TableColumn, TableColumnAlignment, TableRow,
    TextBlockPaint, TextCellPaint, TextCommand, TextSelectionInfo, TextSurface,
    TextSurfaceOverlayKind, TextSurfaceStatus, TextSurfaceStyleOverlay, TextSurfaceStyleSpan,
    ThemeAspectRatios, ThemeBlurScale, ThemeBreakpoints, ThemeColorScheme, ThemeColors,
    ThemeContainers, ThemeDensity, ThemeFontFamilies, ThemeFontStack, ThemeFontWeights, ThemeGlows,
    ThemeLeading, ThemeMotion, ThemePerspective, ThemeRadii, ThemeShadow, ThemeShadowLayer,
    ThemeShadows, ThemeTextScale, ThemeTextToken, ThemeTracking, ToneRoles, TransientNotification,
    TreeItem, TreeView, VirtualCollectionModel, VirtualCollectionSource, VirtualList,
    VirtualListChrome, VirtualListSelectionMode, VirtualListState, VirtualTable,
    VirtualTableColumn, VirtualTableRowActivationKind, VirtualTableRowContext,
    VirtualTableSortDirection, VirtualTableState, VirtualViewportSnapshot, WidgetColorRole,
    WidgetEffectRole, WidgetLuminanceRole, WidgetMaterialRole, detail_row_height_for_value,
    paint_canvas_grid, paint_coverage_dots, paint_coverage_dots_with_config, paint_detail_row_at,
    paint_leading_label_cell, paint_placement_badge, paint_progress_bar, paint_status_badge,
    paint_text, paint_text_block, paint_text_cell, paint_text_line, paint_text_line_elided,
    paint_theme_glow, paint_theme_inset_shadow, paint_theme_shadow, place_overlay,
    resolve_effect_role, resolve_luminance_role, resolve_material_role, resolve_semantic_color,
    resolve_widget_hdr_style, text_line_baseline, wrap_text_lines,
};
pub use sui_widgets::{
    ElidedLine, Elision, Paragraph, TextOverflow, TextPlacement, TextShaper, VerticalAlign,
};
pub use sui_widgets::{KeyedStack, Presence, PresenceTransition};
pub use sui_widgets::{Provide, ThemeContext, ThemeScope, WidgetTheme};

/// Lower-level application builder for runtime and platform integration.
///
/// Regular applications should prefer [`App`]. This type remains public for
/// custom embedding, debug tooling, and direct [`Runtime`] construction.
pub struct Application {
    inner: RuntimeApplication,
    #[cfg(feature = "wgpu")]
    feathering_enabled: bool,
    #[cfg(feature = "wgpu")]
    feather_width: f32,
    #[cfg(feature = "wgpu")]
    external_texture_registry: Option<WgpuExternalTextureRegistry>,
    initial_window_render_settings: Option<WindowRenderSettings>,
}

impl Default for Application {
    fn default() -> Self {
        Self {
            inner: RuntimeApplication::default(),
            #[cfg(feature = "wgpu")]
            feathering_enabled: sui_render_wgpu::FeatheringOptions::default().enabled,
            #[cfg(feature = "wgpu")]
            feather_width: sui_render_wgpu::FeatheringOptions::default().width,
            #[cfg(feature = "wgpu")]
            external_texture_registry: None,
            initial_window_render_settings: None,
        }
    }
}

impl Application {
    /// Create an empty application.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a lower-level window builder.
    pub fn window(mut self, window: WindowBuilder) -> Self {
        self.inner = self.inner.window(window);
        self
    }

    /// Attach an application-scoped controller outside the widget tree.
    pub fn controller(mut self, controller: impl CommandController + 'static) -> Self {
        self.inner = self.inner.controller(controller);
        self
    }

    /// Decide which URLs `EventCtx::open_url` hands to the platform, in place
    /// of the default that opens only `http`, `https`, and `mailto` URLs. See
    /// [`UrlPolicy`].
    pub fn url_policy(mut self, policy: UrlPolicy) -> Self {
        self.inner = self.inner.url_policy(policy);
        self
    }

    /// Set the limits of the cache of text layouts that the application's
    /// widgets measure and paint with, in place of the defaults. See
    /// [`App::text_layout_cache_limits`].
    pub fn text_layout_cache_limits(mut self, limits: TextLayoutCacheLimits) -> Self {
        self.inner = self.inner.text_layout_cache_limits(limits);
        self
    }

    /// Install the icon set widgets draw their icons from. See [`IconSet`].
    pub fn icon_set(self, set: impl IconSet) -> Self {
        install_icon_set(set);
        self
    }

    /// Subscribe an application-scoped typed command handler.
    pub fn on_command<T, F>(mut self, key: CommandKey<T>, handler: F) -> Self
    where
        T: Send + Sync + 'static,
        F: FnMut(&mut CommandCtx, &T) + 'static,
    {
        self.inner = self.inner.on_command(key, handler);
        self
    }

    #[cfg(feature = "wgpu")]
    /// Enable or disable analytic-edge feathering in the WGPU renderer.
    pub fn with_feathering_enabled(mut self, enabled: bool) -> Self {
        self.feathering_enabled = enabled;
        self
    }

    #[cfg(feature = "wgpu")]
    /// Set the analytic-edge feather width in logical pixels.
    pub fn with_feather_width(mut self, feather_width: f32) -> Self {
        self.feather_width = feather_width.max(0.0);
        self
    }

    #[cfg(feature = "wgpu")]
    /// Attach an app-owned external texture registry.
    pub fn with_external_texture_registry(mut self, registry: WgpuExternalTextureRegistry) -> Self {
        self.external_texture_registry = Some(registry);
        self
    }

    #[cfg(feature = "wgpu")]
    /// Return whether renderer feathering is enabled.
    pub fn feathering_enabled(&self) -> bool {
        self.feathering_enabled
    }

    #[cfg(feature = "wgpu")]
    /// Return the configured renderer feather width.
    pub fn feather_width(&self) -> f32 {
        self.feather_width
    }

    #[cfg(feature = "wgpu")]
    /// Borrow the configured external texture registry, if present.
    pub fn external_texture_registry(&self) -> Option<&WgpuExternalTextureRegistry> {
        self.external_texture_registry.as_ref()
    }

    /// Set initial render options for every window with linear text blending.
    pub fn with_window_render_options(self, options: WindowRenderOptions) -> Self {
        self.with_window_render_settings(options.into())
    }

    /// Set initial render options and the text compositing space for every window.
    pub fn with_window_render_settings(mut self, settings: WindowRenderSettings) -> Self {
        self.initial_window_render_settings = Some(settings.clamped());
        self
    }

    /// Return the initial base options, if configured. To include text
    /// compositing use [`Self::initial_window_render_settings`].
    pub fn initial_window_render_options(&self) -> Option<WindowRenderOptions> {
        self.initial_window_render_settings
            .map(|settings| settings.options)
    }

    /// Return the initial render settings, including text compositing.
    pub fn initial_window_render_settings(&self) -> Option<WindowRenderSettings> {
        self.initial_window_render_settings
    }

    /// Register a font with an explicit handle.
    pub fn register_font(&mut self, handle: FontHandle, font: RegisteredFont) -> Result<()> {
        self.inner.register_font(handle, font)
    }

    /// Register a TrueType, OpenType, WOFF, or WOFF2 font and allocate a
    /// handle. Fails when the data is not such a font.
    pub fn register_font_bytes(&mut self, data: impl Into<Vec<u8>>) -> Result<FontHandle> {
        self.inner.register_font_bytes(data)
    }

    /// Register an image with an explicit handle.
    pub fn register_image(&mut self, handle: ImageHandle, image: RegisteredImage) -> Result<()> {
        self.inner.register_image(handle, image)
    }

    /// Register RGBA8 pixels and allocate an image handle.
    pub fn register_rgba_image(
        &mut self,
        width: u32,
        height: u32,
        data: impl Into<Vec<u8>>,
    ) -> Result<ImageHandle> {
        self.inner.register_rgba_image(width, height, data)
    }

    /// Register SVG bytes at their intrinsic size and allocate an image handle.
    pub fn register_svg_image(&mut self, data: impl AsRef<[u8]>) -> Result<ImageHandle> {
        self.inner.register_svg_image(data)
    }

    /// Register SVG bytes at their intrinsic size with an explicit handle.
    pub fn register_svg_image_with_handle(
        &mut self,
        handle: ImageHandle,
        data: impl AsRef<[u8]>,
    ) -> Result<()> {
        self.inner.register_svg_image_with_handle(handle, data)
    }

    /// Rasterize SVG bytes at an explicit size and allocate an image handle.
    pub fn register_svg_image_at_size(
        &mut self,
        width: u32,
        height: u32,
        data: impl AsRef<[u8]>,
    ) -> Result<ImageHandle> {
        self.inner.register_svg_image_at_size(width, height, data)
    }

    /// Rasterize SVG bytes at an explicit size and handle.
    pub fn register_svg_image_at_size_with_handle(
        &mut self,
        handle: ImageHandle,
        width: u32,
        height: u32,
        data: impl AsRef<[u8]>,
    ) -> Result<()> {
        self.inner
            .register_svg_image_at_size_with_handle(handle, width, height, data)
    }

    /// Register one embedded SVG resource.
    pub fn register_embedded_svg_image(
        &mut self,
        resource: EmbeddedSvgImageResource,
    ) -> Result<()> {
        self.inner.register_embedded_svg_image(resource)
    }

    /// Register multiple embedded SVG resources.
    pub fn register_embedded_svg_images(
        &mut self,
        resources: impl IntoIterator<Item = EmbeddedSvgImageResource>,
    ) -> Result<()> {
        self.inner.register_embedded_svg_images(resources)
    }

    /// Build the retained runtime without starting a platform event loop.
    pub fn build(self) -> Result<Runtime> {
        self.inner.build()
    }

    #[cfg(any(feature = "desktop", feature = "web"))]
    /// Build and run the application on the default desktop or web platform.
    pub fn run(self) -> Result<()> {
        self.run_with_platform(DesktopPlatform::new())
    }

    #[cfg(any(feature = "desktop", feature = "web"))]
    /// Build and run the application with a configured desktop platform host.
    ///
    /// This is the integration point for optional native-surface libraries.
    /// Renderer settings already configured on the application are applied to
    /// the supplied platform before the event loop starts.
    pub fn run_with_platform(self, platform: DesktopPlatform) -> Result<()> {
        self.run_with_platform_and_handle(platform, |_| {})
    }

    /// Like [`run_with_platform`](Self::run_with_platform) but invokes
    /// `on_ready` with the application's typed command sender.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run_with_platform_and_handle(
        self,
        platform: DesktopPlatform,
        on_ready: impl FnOnce(CommandSender),
    ) -> Result<()> {
        let (platform, runtime) = self.prepare_platform(platform)?;
        let _ = platform.run_with(runtime, on_ready)?;
        Ok(())
    }

    /// Start the application on the desktop without blocking, invoking
    /// `on_ready` with the application's typed command sender. The caller
    /// drives the event loop with [`PumpedDesktop::pump`].
    #[cfg(all(
        feature = "desktop",
        any(target_os = "windows", target_os = "macos", target_os = "linux")
    ))]
    pub fn start_pumped_with(self, on_ready: impl FnOnce(CommandSender)) -> Result<PumpedDesktop> {
        let (platform, runtime) = self.prepare_platform(DesktopPlatform::new())?;
        platform.start_pumped(runtime, on_ready)
    }

    /// Start the application in the browser, drawing the first window on
    /// `canvas` (or the page's `sui-main-canvas` element). `on_ready`
    /// receives the command sender; `on_exit` runs when the app exits.
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    pub fn start_web_with(
        self,
        canvas: Option<WebCanvas>,
        on_ready: impl FnOnce(CommandSender),
        on_exit: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        let mut platform = DesktopPlatform::new();
        if let Some(canvas) = canvas {
            platform = platform.with_web_canvas(canvas);
        }
        let (platform, runtime) = self.prepare_platform(platform)?;
        platform.start_web(runtime, on_ready, on_exit)
    }

    /// Build the runtime and apply this application's renderer settings to
    /// `platform`.
    #[cfg(any(feature = "desktop", feature = "web"))]
    fn prepare_platform(self, mut platform: DesktopPlatform) -> Result<(DesktopPlatform, Runtime)> {
        let feathering_enabled = self.feathering_enabled;
        let feather_width = self.feather_width;
        let external_texture_registry = self.external_texture_registry.clone();
        let initial_window_render_settings = self.initial_window_render_settings;
        let runtime = self.build()?;
        platform.set_feathering_enabled(feathering_enabled);
        platform.set_feather_width(feather_width);
        if let Some(registry) = external_texture_registry {
            platform.set_external_texture_registry(registry);
        }
        if let Some(settings) = initial_window_render_settings {
            for window_id in runtime.window_ids() {
                set_window_render_settings(window_id, settings);
            }
        }
        Ok((platform, runtime))
    }

    /// Like [`run`](Self::run) but invokes `on_ready` with a typed,
    /// thread-safe [`CommandSender`] once the event loop is created.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run_with(self, on_ready: impl FnOnce(CommandSender)) -> Result<()> {
        self.run_with_platform_and_handle(DesktopPlatform::new(), on_ready)
    }

    #[cfg(all(target_os = "android", feature = "mobile"))]
    /// Build and run the application in an Android native activity.
    pub fn run_android(self, android_app: AndroidApp) -> Result<()> {
        self.run_android_with(android_app, |_| {})
    }

    #[cfg(all(target_os = "android", feature = "mobile"))]
    /// Run on Android and invoke `on_ready` with a cross-thread command handle.
    pub fn run_android_with(
        self,
        android_app: AndroidApp,
        on_ready: impl FnOnce(CommandSender),
    ) -> Result<()> {
        let feathering_enabled = self.feathering_enabled;
        let feather_width = self.feather_width;
        let external_texture_registry = self.external_texture_registry.clone();
        let initial_window_render_settings = self.initial_window_render_settings;
        let runtime = self.build()?;
        let mut platform = DesktopPlatform::new()
            .with_feathering_enabled(feathering_enabled)
            .with_feather_width(feather_width);
        if let Some(registry) = external_texture_registry {
            platform.set_external_texture_registry(registry);
        }
        if let Some(settings) = initial_window_render_settings {
            for window_id in runtime.window_ids() {
                set_window_render_settings(window_id, settings);
            }
        }
        let _ = platform.run_android_with(runtime, android_app, on_ready)?;
        Ok(())
    }

    #[cfg(not(any(feature = "desktop", feature = "web", feature = "mobile")))]
    /// Return an error when no platform event-loop feature is enabled.
    pub fn run(self) -> Result<()> {
        let _ = self;
        Err(Error::new(
            "Application::run requires the `desktop`, `web`, or `mobile` feature to provide a platform event loop",
        ))
    }
}

/// Common imports for ordinary SUI application and widget code.
/// Tooling plumbing for inspectors, tests, and benchmarks: frame timings and
/// scene statistics, inspector snapshots and traces, renderer debug captures,
/// desktop automation, and accessibility audits. Applications rarely need it.
pub mod diagnostics {
    #[cfg(any(feature = "desktop", feature = "web", feature = "mobile"))]
    pub use sui_platform::{
        AccessibilityIssue, AccessibilityIssueSeverity, AccessibilityIssueTarget,
        AccessibilitySnapshot, DebugCaptureTicket, DesktopAutomationAction,
        DesktopAutomationConfig, WindowOutputDiagnostics, request_window_debug_capture,
        take_window_debug_capture, validate_accessibility_snapshot, window_output_diagnostics,
        window_output_diagnostics_signal,
    };
    #[cfg(feature = "wgpu")]
    pub use sui_render_wgpu::{
        DebugCaptureArtifact, DebugCaptureEncoding, DebugCaptureId, DebugCaptureRequest,
        DebugCaptureStage, DebugSdrVisualization, HdrRgbaImage, OutputStrategy, fit_to_sdr,
    };
    pub use sui_runtime::{
        AsyncTaskInspectorSnapshot, COMMAND_HISTORY_LENGTH, CacheMetrics, CacheMetricsDelta,
        CommandDispatchSample, EventRouteTraceSample, FramePhase, FramePhaseSample,
        InspectorHistorySnapshot, InvalidationTraceSample, OverlayManagerSnapshot, OverlaySnapshot,
        OverlayTraceKind, OverlayTraceSample, PresentationLatencyDiagnostics,
        ReactiveInvalidationSample, RenderDiagnostics, RendererSubmissionDiagnostics,
        RetainedPacketRebuildDiagnostics, SceneStatistics, SceneStatisticsDetailMode,
        SchedulerInspectorSnapshot, TextCacheDeltaDiagnostics, TextCacheDiagnostics,
        TimerInspectorSnapshot, WidgetDiagnostic, WidgetDiagnosticsSnapshot,
        WidgetGeometrySnapshot, WidgetGraphSnapshot, WidgetNodeSnapshot, WidgetRebuildSample,
        WindowInspectorSnapshot, WindowPerformanceSnapshot, WindowPerformanceSummary,
        set_window_scene_statistics_detail_mode, window_command_dispatches_signal,
        window_performance_snapshot, window_performance_summary,
        window_scene_statistics_detail_mode,
    };
}

pub mod prelude {
    pub use crate::UiHandle;
    #[cfg(any(feature = "desktop", feature = "web", feature = "mobile"))]
    pub use crate::{
        FileDialogFilter, FileDialogMode, FileDialogRequest, FileDialogSelection,
        FileDialogService, FolderEntry, NativeFileDialogs, PlatformFile, PlatformFolder,
        show_file_dialog,
    };

    pub use crate::{
        ActionCard, AdaptiveBreakpoints, AdaptiveClass, AdaptiveView, Align, Alignment, AnimateCtx,
        AnimatedValue, AnimationBinding, AnimationDocument, AnimationDocumentFormatError,
        AnimationPlayer, AnimationProperty, AnimationPropertyPath, AnimationSpec,
        AnimationTargetId, AnimationTick, AnimationValue, AnimationValueKind, App, ArrangeCtx,
        AspectRatio, AspectRatioFit, AsyncWakeToken, Axis, Background, BasicSyntaxHighlighter,
        Blink, BottomSheet, Breadcrumb, BreadcrumbItem, BreadcrumbOverflow, BrowserTabBar, Brush,
        BrushPreview, BrushPreviewShape, BrushPreviewSpec, Button, ButtonAppearance, Canvas,
        CanvasColors, CanvasGridStyle, CanvasItemId, CanvasPath, CanvasPlacement,
        CanvasResizeHandle, CanvasRuler, CanvasRulerAxis, CanvasRulerColors, CanvasShape,
        CanvasSpatialIndex, CanvasStroke, CanvasSurface, CanvasViewport, CanvasZoomBehavior,
        CanvasZoomContext, Checkbox, ChoiceAppearance, Clip, CollectionAnchor,
        CollectionAnchorGravity, CollectionChange, CollectionDelta, CollectionExtentIndex,
        CollectionModelError, CollectionSync, CollectionWindow, Color, ColorPalette,
        ColorPaletteSwatch, ColorPicker, ColorPickerColors, ColorSwatch, Command,
        CommandController, CommandCtx, CommandDelivery, CommandGroup, CommandKey, CommandPalette,
        CommandSender, CommandTarget, ConstraintOrientation, ConstraintQuery, ConstraintView,
        Constraints, ContentExtent, ContextMenu, ContextMenuHandle, ControlMetrics, ControlPalette,
        ControlSize, ControlTypography, CoordinateMap, CoverageDots, CoverageDotsConfig,
        CursorGrabMode, CursorIcon, CursorRegion, DOCK_PANEL_DRAG_KIND, DateTimeInput,
        DecorativeHue, DefaultTheme, DetailRow, Dialog, Dock, DockCloseAction, DockFloatingGroup,
        DockLayoutError, DockNode, DockPanel, DockPanelId, DockPanelOptions, DockPlacement,
        DockWorkspace, DockWorkspaceSnapshot, DockWorkspaceState, DockZone, DragDropHost,
        DragDropScope, DragEvent, DragEventKind, DragOutcome, DragPayload, DragPreview,
        DragScopeId, DragSessionId, Draggable, DropEffect, DropEffects, DropHover, DropTarget,
        Easing, EmptyState, Error, Event, EventCtx, EventPhase, FieldAppearance, FieldGroup,
        FileDragEvent, FixedPaneSplit, Flex, FlexAlignContent, FlexBasis, FlexItem, FlexJustify,
        FlexStyle, FlexWrap, FloatingViewConfig, FloatingViewSnapshot, FloatingWorkspace,
        FloatingWorkspaceState, FocusRestorePolicy, FocusScope, FocusScopeState, FontFeature,
        FontFeatures, FontHandle, FontStretch, FontStyle, FontWeight, FormRow, FormSection,
        FrameClock, FramedField, GlowTone, Grid, GridCell, GridItem, GridPlacement, GridStyle,
        GridTrack, GridTrackMax, HitRegion, Icon, IconButton, IconGlyph, Image, ImageFit,
        ImageHandle, ImeEvent, InheritedValues, Insets, InteractionPreview, Interpolate,
        IntrinsicSize, KeyState, KeyboardEvent, KeyedChildren, KeyedReconcile, KeyedStack,
        Keyframe, Label, LayerList, LayerListItem, LayerListReorderChange, LayoutTransition, Link,
        ListAppearance, ListItem, ListView, LoopMode, MasterDetail, MasterDetailRoute,
        MasterDetailState, MeasureCtx, MeasuredBottomDock, Menu, MenuItem, Modifiers, Motion,
        MotionPolicy, MotionPreference, MotionScalar, MotionValue, NeutralRamp, NotificationCenter,
        NotificationHost, NotificationId, NotificationUrgency, NumberInput, Observable, Observer,
        Overflow, OverlayAlignment, OverlayCollisionPolicy, OverlayDismissPolicy,
        OverlayDismissReason, OverlayFocusBehavior, OverlayHost, OverlayKind, OverlayOptions,
        OverlayPlacement, OverlayPlacementRequest, OverlayPlacementResult, OverlaySide, Padding,
        PaintCtx, PanelSection, PasswordInput, Path, PathBuilder, PixelCanvas,
        PixelCanvasBlendMode, PixelCanvasBrushShape, PixelCanvasColors, PixelCanvasExportSnapshot,
        PixelCanvasState, PixelCanvasTool, PlacementBadge, PlaybackState, Point, PointerButton,
        PointerEvent, Popover, Presence, PresenceTransition, PresetStrip, Progress, ProgressBar,
        PropertyRow, PropertyRowLayout, Provide, Pulse, RadioButton, RadioGroup,
        RawMouseMotionEvent, RebuildOnChange, RebuildOnConstraints, Rect, RegisteredFont,
        RegisteredImage, ReorderableList, ReorderableListChange, ResourceRegistry,
        ResponsiveSidebar, ResponsiveSidebarMode, ResponsiveSidebarSnapshot,
        ResponsiveSidebarState, Result, RichAttachment, RichBlockId, RichDocumentBlock,
        RichDocumentBlockKind, RichDocumentModel, RichDocumentRenderContext,
        RichDocumentRendererRegistry, RichDocumentSnapshot, RichDocumentSpan, RichDocumentStatus,
        RichDocumentStyle, RichDocumentUpdate, RichDocumentView, RichDocumentViewState,
        RichExtensionBlock, RichHeadingStyle, RichInlineImage, RichInlineKind, RichInlineStyle,
        RichLink, RichListItem, RichSpanStyle, RichSyntaxHighlighter, RichSyntaxSpan,
        RichSyntaxTokenKind, RichTable, RichTableAlignment, RichTableCell, RichText,
        RichTextSourceMap, RichTextSourceSpan, SafeArea, SafeAreaEdges, SafeAreaInsets,
        ScrollAlignment, ScrollAxes, ScrollBar, ScrollBarColors, ScrollState, ScrollView,
        SectionLabel, SegmentedControl, SegmentedControlItem, Select, SelectionChange,
        SelectionClipboardBehavior, SelectionEntry, SelectionIntent, SelectionOrder,
        SelectionOwnerId, SelectionPayload, SelectionPoint, SelectionScope, Selector,
        SemanticRegion, SemanticTone, SemanticsCtx, SemanticsReuse, Separator, Shader,
        ShaderEffect, ShaderUniform, ShadowBox, ShadowParams, ShadowPlacement, ShapedText,
        SheetState, SideSheet, SideSheetPlacement, Signal, SimpleColorPicker,
        SimpleColorPickerMode, SingleChild, Size, SizedBox, Slider, SourceId, Spinner, SplitExtent,
        SplitPaneSide, SplitState, SplitStateSnapshot, SplitView, SpringF32, SpringSpec, Stack,
        Stagger, StaggerOrigin, StatusBar, StatusBarHost, StatusBarSegment, StrokeStyle,
        Subscription, Surface, SurfaceAppearance, SurfaceBorder, SurfaceElevation, SurfacePalette,
        SurfaceRole, Switch, SwitchView, TabBar, TabBarItem, Table, TableColumn,
        TableColumnAlignment, TableRow, Tabs, Task, TaskHandle, TaskState, TextArea, TextCommand,
        TextDocument, TextInput, TextLayout, TextMeasurement, TextParagraph, TextParagraphStyle,
        TextSelectionInfo, TextSpan, TextSpanId, TextStyle, TextWrap, ThemeAspectRatios,
        ThemeBlurScale, ThemeBreakpoints, ThemeColorScheme, ThemeColors, ThemeContainers,
        ThemeContext, ThemeDensity, ThemeFontFamilies, ThemeFontStack, ThemeFontWeights,
        ThemeGlows, ThemeLeading, ThemeMotion, ThemePerspective, ThemeRadii, ThemeScope,
        ThemeShadow, ThemeShadowLayer, ThemeShadows, ThemeTextScale, ThemeTextToken, ThemeTracking,
        Timeline, TimelineMarker, TimelinePlayer, TimelineSnap, TimelineTick, TimerToken,
        ToolPalette, ToolPaletteItem, Toolbar, Tooltip, TooltipAlignment, TooltipPlacement, Track,
        TrailingSlotRow, Transform, TransientNotification, Transition, TreeItem, TreeView,
        UrlPolicy, VirtualCollectionModel, VirtualCollectionSource, VirtualList, VirtualListChrome,
        VirtualListSelectionMode, VirtualListState, VirtualScrollView, VirtualTable,
        VirtualTableColumn, VirtualTableRowActivationKind, VirtualTableRowContext,
        VirtualTableSortDirection, VirtualTableState, VirtualViewportSnapshot, WakeEvent,
        WeakObserver, Widget, WidgetChildren, WidgetPod, WidgetShader, WidgetTheme, Window,
        WindowCursorState, WindowRenderOptions, paint_text, paint_text_line,
        paint_text_line_elided, text_line_baseline,
    };
    pub use crate::{
        ElidedLine, Elision, Paragraph, TextAlign, TextOverflow, TextPlacement, TextShaper,
        VerticalAlign,
    };
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "wgpu")]
    use crate::{
        Application, WgpuExternalTextureRegistry, WindowColorManagementMode,
        WindowDynamicRangeMode, WindowOutputColorPrimaries, WindowRenderOptions,
        WindowToneMappingMode,
    };

    #[test]
    fn prelude_exports_rich_text_document_types() {
        use crate::prelude::*;

        let style = TextStyle::new(Color::WHITE);
        let document = TextDocument {
            paragraphs: vec![TextParagraph::from_spans(vec![TextSpan::new(
                "Hello rich text",
                style,
            )])],
        };
        let _widget = RichText::new(document);
        let _theme = DefaultTheme::default().with_density(ThemeDensity::Compact);
    }

    #[cfg(feature = "wgpu")]
    #[test]
    fn application_feather_width_is_configurable() {
        let options = WindowRenderOptions::new(true, 1.5)
            .with_color_management_mode(WindowColorManagementMode::PreferHdr)
            .with_output_color_primaries(WindowOutputColorPrimaries::DisplayP3)
            .with_dynamic_range_mode(WindowDynamicRangeMode::HighDynamicRange)
            .with_tone_mapping_mode(WindowToneMappingMode::Reinhard);
        let app = Application::new()
            .with_feathering_enabled(false)
            .with_feather_width(2.25)
            .with_window_render_options(options);
        let clamped = Application::new().with_feather_width(-1.0);

        assert!(!app.feathering_enabled());
        assert_eq!(app.feather_width(), 2.25);
        assert_eq!(clamped.feather_width(), 0.0);
        assert_eq!(app.initial_window_render_options(), Some(options));
    }

    #[cfg(feature = "wgpu")]
    #[test]
    fn application_accepts_external_texture_registry() {
        let registry = WgpuExternalTextureRegistry::new();
        let app = Application::new().with_external_texture_registry(registry.clone());

        assert!(app.external_texture_registry().is_some());
        assert!(registry.context().is_none());
    }
}
