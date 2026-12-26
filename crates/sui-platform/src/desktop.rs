use std::{
    cell::Cell,
    collections::HashMap,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use sui_core::{
    CursorGrabMode, CursorIcon, Error, Event, ImeEvent, KeyState, KeyboardEvent, Modifiers, Point,
    PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerKind,
    RawMouseMotionEvent, Result, ScrollDelta, SemanticsRole, Size, Vector, WindowEvent, WindowId,
};
use sui_render_wgpu::{MemoryTrimLevel, WgpuExternalTextureRegistry, WgpuRenderer};
use sui_runtime::{
    CommandSender, FramePacing, PresentationLatencyDiagnostics, Runtime,
    WindowIcon as RuntimeWindowIcon, WindowPerformanceSnapshot, window_performance_snapshot,
};
use web_time::Instant;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    error::{EventLoopError, OsError},
    event::{
        DeviceEvent, DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase,
        WindowEvent as WinitWindowEvent,
    },
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey, PhysicalKey},
    monitor::MonitorHandle,
    window::{
        CursorGrabMode as WinitCursorGrabMode, CursorIcon as WinitCursorIcon, Window,
        WindowAttributes, WindowId as HostWindowId,
    },
};

#[cfg(target_os = "windows")]
use accesskit_winit::{
    Adapter as AccessKitAdapter, Event as AccessKitEvent, WindowEvent as AccessKitWindowEvent,
};

#[cfg(target_os = "windows")]
use std::collections::HashSet;

#[cfg(not(target_arch = "wasm32"))]
use winit::window::Icon as WinitIcon;

#[cfg(not(target_arch = "wasm32"))]
const DEFAULT_WINDOW_ICON_SIZE: u32 = 256;

#[cfg(target_arch = "wasm32")]
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_os = "android")]
use winit::platform::android::EventLoopBuilderExtAndroid;
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

#[cfg(target_arch = "wasm32")]
const WEB_LEGACY_FAVICON_ID: &str = "sui-window-icon";
#[cfg(target_arch = "wasm32")]
const WEB_SVG_FAVICON_ID: &str = "sui-window-icon-svg";
#[cfg(target_arch = "wasm32")]
const WEB_PNG_FAVICON_ID: &str = "sui-window-icon-png";
#[cfg(target_arch = "wasm32")]
const WEB_APPLE_TOUCH_ICON_ID: &str = "sui-window-apple-touch-icon";

use crate::frame_pacing::FrameCadence;
use crate::{
    AccessibilitySnapshot, PresentedFrame, detect_window_display_capabilities,
    headless::PlatformWindow, present::present_with,
};

#[cfg(target_os = "windows")]
use crate::windows_accessibility::{AccessKitSnapshot, build_accesskit_snapshot};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
mod file_drag;

#[derive(Debug)]
enum DesktopUserEvent {
    #[cfg(target_os = "linux")]
    FileDrag(file_drag::linux::Request),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    FileDragUpdated,
    ExternalWake(WakeSignal),
    ReactiveWake(WakeSignal),
    #[cfg(target_os = "windows")]
    AccessKit(AccessKitEvent),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum HostLifecycle {
    #[default]
    AwaitingResume,
    Resumed,
    Suspended,
}

/// Optional integration driven alongside SUI's desktop event loop.
///
/// Extensions are updated on the UI thread after runtime work and window
/// synchronization. They are intended for native child surfaces and other
/// platform-owned objects that must follow SUI window and widget lifecycles
/// without becoming dependencies of the renderer-neutral runtime.
pub trait DesktopExtension: fmt::Debug {
    /// Synchronize extension state with the current runtime and native windows.
    fn update(&mut self, _context: DesktopExtensionContext<'_>) -> Result<()> {
        Ok(())
    }

    /// Observe a successfully submitted content frame. The timestamp is captured
    /// immediately after the renderer returns from presentation, before diagnostics
    /// or extension work. This is not a physical scanout timestamp.
    fn frame_presented(
        &mut self,
        _context: DesktopExtensionContext<'_>,
        _frame: DesktopFramePresented,
    ) -> Result<()> {
        Ok(())
    }

    /// Release or suspend native resources before the host surfaces suspend.
    fn suspended(&mut self) -> Result<()> {
        Ok(())
    }

    /// Request a maximum idle interval while the extension has work that must
    /// be pumped even when SUI itself has no scheduled wakeup.
    fn poll_interval(&self) -> Option<Duration> {
        None
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DesktopFramePresented {
    pub window_id: WindowId,
    pub frame_index: u64,
    pub presented_at: Instant,
    pub runtime_duration: Duration,
}

/// Read-only state supplied to a [`DesktopExtension`] update.
pub struct DesktopExtensionContext<'a> {
    runtime: &'a Runtime,
    renderer: &'a WgpuRenderer,
    windows: &'a HashMap<WindowId, WindowState>,
    commands: &'a CommandSender,
}

impl<'a> DesktopExtensionContext<'a> {
    /// Borrow the retained runtime for widget graph and lifecycle snapshots.
    pub const fn runtime(&self) -> &'a Runtime {
        self.runtime
    }

    /// Inspect renderer state and adapter metadata without enabling GPU interop.
    pub const fn renderer(&self) -> &'a WgpuRenderer {
        self.renderer
    }

    /// Borrow the command sender associated with the running application.
    pub const fn command_sender(&self) -> &'a CommandSender {
        self.commands
    }

    /// Look up one live native window by its SUI identifier.
    pub fn window(&self, window_id: WindowId) -> Option<DesktopWindow<'a>> {
        self.windows.get(&window_id).map(DesktopWindow::from_state)
    }
}

impl fmt::Debug for DesktopExtensionContext<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopExtensionContext")
            .field("window_count", &self.windows.len())
            .finish_non_exhaustive()
    }
}

/// A live `winit` window exposed to a desktop extension.
#[derive(Clone, Copy)]
pub struct DesktopWindow<'a> {
    id: WindowId,
    window: &'a Window,
}

impl<'a> DesktopWindow<'a> {
    fn from_state(state: &'a WindowState) -> Self {
        Self {
            id: state.id,
            window: state.window.as_ref(),
        }
    }

    /// Return the SUI window identifier.
    pub const fn id(self) -> WindowId {
        self.id
    }

    /// Borrow the native `winit` window.
    pub const fn host_window(self) -> &'a Window {
        self.window
    }
}

impl fmt::Debug for DesktopWindow<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopWindow")
            .field("id", &self.id)
            .field("host_id", &self.window.id())
            .finish()
    }
}

impl HostLifecycle {
    fn is_resumed(self) -> bool {
        self == Self::Resumed
    }

    /// Returns `true` when host surfaces need to be created or restored.
    fn resume(&mut self) -> bool {
        if self.is_resumed() {
            return false;
        }
        *self = Self::Resumed;
        true
    }

    /// Returns `true` when live host surfaces need to be released.
    fn suspend(&mut self) -> bool {
        let had_surfaces = self.is_resumed();
        *self = Self::Suspended;
        had_surfaces
    }
}

#[cfg(target_os = "windows")]
impl From<AccessKitEvent> for DesktopUserEvent {
    fn from(event: AccessKitEvent) -> Self {
        Self::AccessKit(event)
    }
}

#[derive(Debug, Default)]
pub struct DesktopPlatform {
    renderer: WgpuRenderer,
    automation: Option<DesktopAutomationConfig>,
    extensions: Vec<Box<dyn DesktopExtension>>,
    #[cfg(target_arch = "wasm32")]
    web_canvas: Option<web_sys::HtmlCanvasElement>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DesktopAutomationAction {
    ScrollPixels { delta: Vector },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesktopAutomationConfig {
    pub label: String,
    pub target_role: SemanticsRole,
    pub target_name: String,
    pub action: DesktopAutomationAction,
    pub step_interval: Duration,
    pub duration: Duration,
    pub report_interval: Duration,
    pub startup_timeout: Duration,
}

#[derive(Debug, Clone)]
struct DesktopAutomationState {
    config: DesktopAutomationConfig,
    armed_at: Instant,
    started_at: Option<Instant>,
    next_step_at: Instant,
    last_report_at: Option<Instant>,
    last_report_frame_index: u64,
    target_window_id: Option<WindowId>,
    pointer_primed: bool,
    shutdown_requested: bool,
}

impl DesktopAutomationState {
    fn new(config: DesktopAutomationConfig) -> Self {
        let now = Instant::now();
        Self {
            config,
            armed_at: now,
            started_at: None,
            next_step_at: now,
            last_report_at: None,
            last_report_frame_index: 0,
            target_window_id: None,
            pointer_primed: false,
            shutdown_requested: false,
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        if self.shutdown_requested {
            return None;
        }

        let mut next = self.next_step_at;
        if let Some(started_at) = self.started_at {
            next = next.min(started_at + self.config.duration);
            if let Some(last_report_at) = self.last_report_at {
                next = next.min(last_report_at + self.config.report_interval);
            }
        } else {
            next = next.min(self.armed_at + self.config.startup_timeout);
        }

        Some(next)
    }
}

impl DesktopPlatform {
    const DEFAULT_WINDOW_SIZE: Size = Size::new(1280.0, 720.0);

    pub fn new() -> Self {
        crate::reset_window_performance_store();
        Self::default()
    }

    pub fn with_feather_width(mut self, feather_width: f32) -> Self {
        self.set_feather_width(feather_width);
        self
    }

    pub fn with_feathering_enabled(mut self, enabled: bool) -> Self {
        self.set_feathering_enabled(enabled);
        self
    }

    /// Enable synchronized presentation. Focused, drawable windows continue
    /// presenting retained content so variable-refresh displays stay responsive.
    pub fn with_vsync_enabled(mut self, enabled: bool) -> Self {
        self.set_vsync_enabled(enabled);
        self
    }

    pub fn with_external_texture_registry(mut self, registry: WgpuExternalTextureRegistry) -> Self {
        self.set_external_texture_registry(registry);
        self
    }

    pub fn with_automation(mut self, automation: DesktopAutomationConfig) -> Self {
        self.automation = Some(automation);
        self
    }

    /// Draw the first window on `canvas` instead of the page's element with id
    /// `sui-main-canvas`.
    #[cfg(target_arch = "wasm32")]
    pub fn with_web_canvas(mut self, canvas: web_sys::HtmlCanvasElement) -> Self {
        self.web_canvas = Some(canvas);
        self
    }

    /// Attach an optional UI-thread desktop integration.
    pub fn with_extension(mut self, extension: impl DesktopExtension + 'static) -> Self {
        self.extensions.push(Box::new(extension));
        self
    }

    pub fn renderer(&self) -> &WgpuRenderer {
        &self.renderer
    }

    pub fn feather_width(&self) -> f32 {
        self.renderer.feather_width()
    }

    pub fn feathering_enabled(&self) -> bool {
        self.renderer.feathering_enabled()
    }

    pub fn vsync_enabled(&self) -> bool {
        self.renderer.vsync_enabled()
    }

    pub fn set_feather_width(&mut self, feather_width: f32) {
        self.renderer.set_feather_width(feather_width);
    }

    pub fn set_feathering_enabled(&mut self, enabled: bool) {
        self.renderer.set_feathering_enabled(enabled);
    }

    pub fn set_vsync_enabled(&mut self, enabled: bool) {
        self.renderer.set_vsync_enabled(enabled);
    }

    pub fn set_external_texture_registry(&mut self, registry: WgpuExternalTextureRegistry) {
        self.renderer.set_external_texture_registry(registry);
    }

    pub fn renderer_mut(&mut self) -> &mut WgpuRenderer {
        &mut self.renderer
    }

    pub fn run(self, runtime: Runtime) -> Result<Vec<PlatformWindow>> {
        self.run_with(runtime, |_| {})
    }

    #[cfg(target_os = "android")]
    pub fn run_android(
        self,
        runtime: Runtime,
        android_app: AndroidApp,
    ) -> Result<Vec<PlatformWindow>> {
        self.run_android_with(runtime, android_app, |_| {})
    }

    /// Like [`run`](Self::run) but hands the caller a typed, thread-safe
    /// [`CommandSender`] before the loop starts.
    pub fn run_with(
        self,
        mut runtime: Runtime,
        on_ready: impl FnOnce(CommandSender),
    ) -> Result<Vec<PlatformWindow>> {
        let (event_loop, event_loop_proxy, external_wake_pending, reactive_wake_pending) =
            create_event_loop(&mut runtime, on_ready)?;

        #[cfg(target_arch = "wasm32")]
        {
            self.spawn_web(
                event_loop,
                runtime,
                event_loop_proxy,
                external_wake_pending,
                reactive_wake_pending,
                |result| {
                    if let Err(error) = result {
                        report_unhandled_web_error(&error);
                    }
                },
            );
            Ok(Vec::new())
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            #[allow(unused_mut)]
            let mut app = DesktopApp::new(
                runtime,
                self.renderer,
                self.automation,
                self.extensions,
                event_loop_proxy,
                external_wake_pending,
                reactive_wake_pending,
            );
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            let mut app = file_drag::Driver::new(app);
            event_loop.run_app(&mut app).map_err(map_event_loop_error)?;
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            let mut app = app.0.borrow_mut();

            if let Some(error) = app.last_error.take() {
                return Err(error);
            }

            Ok(app.snapshot_windows())
        }
    }

    /// Start the application in the browser. The browser's event loop drives
    /// it; this returns once the app is scheduled, and `on_exit` runs when
    /// the app exits, with the error it stopped with, if any.
    ///
    /// Only one app can run per page.
    #[cfg(target_arch = "wasm32")]
    pub fn start_web(
        self,
        mut runtime: Runtime,
        on_ready: impl FnOnce(CommandSender),
        on_exit: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        let (event_loop, event_loop_proxy, external_wake_pending, reactive_wake_pending) =
            create_event_loop(&mut runtime, on_ready)?;
        self.spawn_web(
            event_loop,
            runtime,
            event_loop_proxy,
            external_wake_pending,
            reactive_wake_pending,
            on_exit,
        );
        Ok(())
    }

    /// Initialize the renderer, then hand the app to the browser's event
    /// loop.
    #[cfg(target_arch = "wasm32")]
    fn spawn_web(
        self,
        event_loop: EventLoop<DesktopUserEvent>,
        runtime: Runtime,
        event_loop_proxy: EventLoopProxy<DesktopUserEvent>,
        external_wake_pending: Arc<AtomicBool>,
        reactive_wake_pending: Arc<AtomicBool>,
        on_exit: impl FnOnce(Result<()>) + 'static,
    ) {
        let mut app = DesktopApp::new(
            runtime,
            self.renderer,
            self.automation,
            self.extensions,
            event_loop_proxy,
            external_wake_pending,
            reactive_wake_pending,
        );
        app.web_canvas = self.web_canvas;
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(error) = app.renderer.initialize_async(None).await {
                on_exit(Err(error));
                return;
            }
            app.on_exit = Some(Box::new(on_exit));
            event_loop.spawn_app(app);
        });
    }

    /// Start the application without blocking: the caller drives the event
    /// loop by calling [`PumpedDesktop::pump`] repeatedly, for example from
    /// another framework's event loop.
    ///
    /// Like [`run_with`](Self::run_with), this must be called on the main
    /// thread, and only once per process.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub fn start_pumped(
        self,
        mut runtime: Runtime,
        on_ready: impl FnOnce(CommandSender),
    ) -> Result<PumpedDesktop> {
        let (event_loop, event_loop_proxy, external_wake_pending, reactive_wake_pending) =
            create_event_loop(&mut runtime, on_ready)?;
        let app = DesktopApp::new(
            runtime,
            self.renderer,
            self.automation,
            self.extensions,
            event_loop_proxy,
            external_wake_pending,
            reactive_wake_pending,
        );
        Ok(PumpedDesktop {
            app: file_drag::Driver::new(app),
            event_loop,
            exited: false,
        })
    }

    #[cfg(target_os = "android")]
    pub fn run_android_with(
        self,
        mut runtime: Runtime,
        android_app: AndroidApp,
        on_ready: impl FnOnce(CommandSender),
    ) -> Result<Vec<PlatformWindow>> {
        runtime.set_clipboard_backend(crate::android_clipboard::AndroidClipboardBackend::new(
            android_app.clone(),
        ));
        runtime.set_url_opener_backend(crate::android_url_opener::AndroidUrlOpenerBackend::new(
            android_app.clone(),
        ));
        crate::android_file_dialog::set_android_app(android_app.clone());
        let mut event_loop_builder = EventLoop::<DesktopUserEvent>::with_user_event();
        event_loop_builder.with_android_app(android_app);
        let event_loop = event_loop_builder.build().map_err(map_event_loop_error)?;
        let event_loop_proxy = event_loop.create_proxy();
        let external_wake_pending = Arc::new(AtomicBool::new(false));
        let reactive_wake_pending = Arc::new(AtomicBool::new(false));
        let waker = Waker::new(
            event_loop_proxy.clone(),
            external_wake_pending.clone(),
            WakeKind::External,
        );
        let reactive_waker = Waker::new(
            event_loop_proxy.clone(),
            reactive_wake_pending.clone(),
            WakeKind::Reactive,
        );
        runtime.set_external_waker(move || reactive_waker.wake());
        let commands = runtime.command_sender();
        let command_waker = waker.clone();
        runtime.set_command_waker(move || command_waker.wake());
        on_ready(commands);

        let mut app = DesktopApp::new(
            runtime,
            self.renderer,
            self.automation,
            self.extensions,
            event_loop_proxy,
            external_wake_pending,
            reactive_wake_pending,
        );
        event_loop.run_app(&mut app).map_err(map_event_loop_error)?;

        if let Some(error) = app.last_error.take() {
            return Err(error);
        }

        Ok(app.snapshot_windows())
    }
}

/// Create the event loop and connect the runtime's wakers to it.
#[allow(clippy::type_complexity)]
fn create_event_loop(
    runtime: &mut Runtime,
    on_ready: impl FnOnce(CommandSender),
) -> Result<(
    EventLoop<DesktopUserEvent>,
    EventLoopProxy<DesktopUserEvent>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
)> {
    let event_loop = EventLoop::<DesktopUserEvent>::with_user_event()
        .build()
        .map_err(map_event_loop_error)?;
    let event_loop_proxy = event_loop.create_proxy();
    let external_wake_pending = Arc::new(AtomicBool::new(false));
    let reactive_wake_pending = Arc::new(AtomicBool::new(false));
    let waker = Waker::new(
        event_loop_proxy.clone(),
        external_wake_pending.clone(),
        WakeKind::External,
    );
    let reactive_waker = Waker::new(
        event_loop_proxy.clone(),
        reactive_wake_pending.clone(),
        WakeKind::Reactive,
    );
    runtime.set_external_waker(move || reactive_waker.wake());
    let commands = runtime.command_sender();
    let command_waker = waker.clone();
    runtime.set_command_waker(move || command_waker.wake());
    on_ready(commands);
    Ok((
        event_loop,
        event_loop_proxy,
        external_wake_pending,
        reactive_wake_pending,
    ))
}

/// What a host should do after [`PumpedDesktop::pump`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopPumpStatus {
    /// Keep pumping. `next_wake` is how soon the application needs another
    /// turn for its own timers and animations; `None` means only new
    /// platform events, such as input, need attention.
    Continue { next_wake: Option<Duration> },
    /// The application exited. Pumping again does nothing.
    Exited,
}

/// A desktop application that its host drives one event-loop turn at a time
/// with [`pump`](Self::pump), instead of blocking in
/// [`DesktopPlatform::run_with`].
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub struct PumpedDesktop {
    // Release the windows and their Wayland read guards before winit
    // joins its pump notifier, which can be waiting for those guards.
    app: file_drag::Driver,
    event_loop: EventLoop<DesktopUserEvent>,
    exited: bool,
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
impl PumpedDesktop {
    /// Process pending events and due work, waiting up to `timeout` for new
    /// events (`None` waits indefinitely, so hosts usually pass a short or
    /// zero timeout). Returns an error the application stopped with.
    pub fn pump(&mut self, timeout: Option<Duration>) -> Result<DesktopPumpStatus> {
        use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};

        if self.exited {
            return Ok(DesktopPumpStatus::Exited);
        }
        let status = self.event_loop.pump_app_events(timeout, &mut self.app);
        let mut app = self.app.0.borrow_mut();
        if let Some(error) = app.last_error.take() {
            self.exited = true;
            return Err(error);
        }
        match status {
            PumpStatus::Exit(_) => {
                self.exited = true;
                Ok(DesktopPumpStatus::Exited)
            }
            PumpStatus::Continue => Ok(DesktopPumpStatus::Continue {
                next_wake: app
                    .next_wake
                    .get()
                    .map(|at| at.saturating_duration_since(Instant::now())),
            }),
        }
    }

    /// Whether the application has exited.
    pub fn has_exited(&self) -> bool {
        self.exited
    }

    /// The application's windows as of the last turn.
    pub fn windows(&self) -> Vec<PlatformWindow> {
        self.app.0.borrow().snapshot_windows()
    }
}

struct DesktopApp {
    runtime: Runtime,
    renderer: WgpuRenderer,
    // Native children owned by extensions must drop before their parent
    // windows, so this field intentionally precedes `windows`.
    extensions: Vec<Box<dyn DesktopExtension>>,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    file_drags: file_drag::Host,
    automation: Option<DesktopAutomationState>,
    started_at: Instant,
    frame_clock: f64,
    host_lifecycle: HostLifecycle,
    windows: HashMap<WindowId, WindowState>,
    host_to_runtime: HashMap<HostWindowId, WindowId>,
    #[cfg(target_os = "windows")]
    closing_windows: HashSet<HostWindowId>,
    last_error: Option<Error>,
    external_wake_pending: Arc<AtomicBool>,
    reactive_wake_pending: Arc<AtomicBool>,
    /// When the application next needs a turn for its own work, as of the
    /// latest control-flow update: `None` waits for events.
    next_wake: Cell<Option<Instant>>,
    /// The canvas for the next window created in the browser.
    #[cfg(target_arch = "wasm32")]
    web_canvas: Option<web_sys::HtmlCanvasElement>,
    /// Whether a window already uses the page's `sui-main-canvas` element.
    #[cfg(target_arch = "wasm32")]
    web_main_canvas_used: bool,
    /// Runs when the browser's event loop finishes the app.
    #[cfg(target_arch = "wasm32")]
    on_exit: Option<Box<dyn FnOnce(Result<()>)>>,
}

impl DesktopApp {
    #[cfg(target_arch = "wasm32")]
    fn web_viewport_logical_size() -> LogicalSize<f64> {
        Self::web_canvas_logical_size(None).unwrap_or_else(Self::web_window_logical_size)
    }

    #[cfg(target_arch = "wasm32")]
    fn web_window_logical_size() -> LogicalSize<f64> {
        let width = web_sys::window()
            .and_then(|window| window.inner_width().ok())
            .and_then(|value| value.as_f64())
            .unwrap_or(DesktopPlatform::DEFAULT_WINDOW_SIZE.width as f64)
            .max(1.0);
        let height = web_sys::window()
            .and_then(|window| window.inner_height().ok())
            .and_then(|value| value.as_f64())
            .unwrap_or(DesktopPlatform::DEFAULT_WINDOW_SIZE.height as f64)
            .max(1.0);

        LogicalSize::new(width, height)
    }

    #[cfg(target_arch = "wasm32")]
    fn web_element_logical_size(element: &web_sys::Element) -> Option<LogicalSize<f64>> {
        let rect = element.get_bounding_client_rect();
        let width = rect.width();
        let height = rect.height();
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            return Some(LogicalSize::new(width, height));
        }

        let width = f64::from(element.client_width());
        let height = f64::from(element.client_height());
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            return Some(LogicalSize::new(width, height));
        }

        None
    }

    #[cfg(target_arch = "wasm32")]
    fn web_element_is_document_sizing_root(element: &web_sys::Element) -> bool {
        matches!(
            element.tag_name().to_ascii_lowercase().as_str(),
            "body" | "html"
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn web_find_resize_container(element: &web_sys::Element) -> Option<web_sys::Element> {
        let mut current = Some(element.clone());
        while let Some(candidate) = current {
            if candidate.has_attribute("data-sui-resize-container") {
                return Some(candidate);
            }
            current = candidate.parent_element();
        }
        None
    }

    #[cfg(target_arch = "wasm32")]
    fn web_canvas_sizing_element(canvas: &web_sys::HtmlCanvasElement) -> Option<web_sys::Element> {
        let canvas_element = canvas.clone().dyn_into::<web_sys::Element>().ok()?;
        if let Some(container) = Self::web_find_resize_container(&canvas_element) {
            return Some(container);
        }

        let root = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("sui-root"));

        if let Some(root) = root {
            if let Some(parent) = root.parent_element()
                && !Self::web_element_is_document_sizing_root(&parent)
                && Self::web_element_logical_size(&parent).is_some()
            {
                return Some(parent);
            }
            return Some(root);
        }

        canvas.parent_element().or(Some(canvas_element))
    }

    #[cfg(target_arch = "wasm32")]
    fn web_canvas_logical_size(
        canvas: Option<&web_sys::HtmlCanvasElement>,
    ) -> Option<LogicalSize<f64>> {
        let canvas = canvas.cloned().or_else(|| {
            web_sys::window()?
                .document()
                .and_then(|document| document.get_element_by_id("sui-main-canvas"))
                .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
        })?;
        let canvas_element: &web_sys::Element = canvas.as_ref();

        Self::web_canvas_sizing_element(&canvas)
            .as_ref()
            .and_then(Self::web_element_logical_size)
            .or_else(|| Self::web_element_logical_size(canvas_element))
            .or_else(|| {
                canvas
                    .parent_element()
                    .as_ref()
                    .and_then(Self::web_element_logical_size)
            })
    }

    /// The canvas for a new window: the configured canvas, else the page's
    /// `sui-main-canvas` element for the first window. `None` lets winit
    /// create a canvas and append it to the page.
    #[cfg(target_arch = "wasm32")]
    fn web_canvas_for_window(&mut self) -> Option<web_sys::HtmlCanvasElement> {
        let window = web_sys::window()?;
        let canvas = match self.web_canvas.take() {
            Some(canvas) => canvas,
            None if !self.web_main_canvas_used => {
                self.web_main_canvas_used = true;
                window
                    .document()
                    .and_then(|document| document.get_element_by_id("sui-main-canvas"))
                    .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())?
            }
            None => return None,
        };
        let scale_factor = window.device_pixel_ratio().max(1.0);
        let size = Self::web_canvas_logical_size(Some(&canvas))
            .unwrap_or_else(Self::web_window_logical_size);
        let width = size.width;
        let height = size.height;
        canvas.set_width(((width * scale_factor).round().max(1.0)) as u32);
        canvas.set_height(((height * scale_factor).round().max(1.0)) as u32);
        Some(canvas)
    }

    #[cfg(target_arch = "wasm32")]
    fn initial_web_physical_size(window: &Window) -> PhysicalSize<u32> {
        window
            .canvas()
            .map(|canvas| PhysicalSize::new(canvas.width().max(1), canvas.height().max(1)))
            .unwrap_or_else(|| window.inner_size())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn initial_window_physical_size(window: &Window) -> PhysicalSize<u32> {
        window.inner_size()
    }

    #[cfg(target_arch = "wasm32")]
    fn initial_window_physical_size(window: &Window) -> PhysicalSize<u32> {
        Self::initial_web_physical_size(window)
    }

    fn new(
        runtime: Runtime,
        renderer: WgpuRenderer,
        automation: Option<DesktopAutomationConfig>,
        extensions: Vec<Box<dyn DesktopExtension>>,
        event_loop_proxy: EventLoopProxy<DesktopUserEvent>,
        external_wake_pending: Arc<AtomicBool>,
        reactive_wake_pending: Arc<AtomicBool>,
    ) -> Self {
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        {
            runtime.set_clipboard_backend(crate::os_clipboard::OsClipboardBackend::new());
            runtime.set_url_opener_backend(crate::os_url_opener::OsUrlOpenerBackend::new());
        }

        #[cfg(target_arch = "wasm32")]
        {
            runtime.set_clipboard_backend(crate::web_interop::WebClipboardBackend::default());
            runtime.set_url_opener_backend(crate::web_interop::WebUrlOpenerBackend);
        }

        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        let _ = event_loop_proxy;

        Self {
            runtime,
            renderer,
            extensions,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            file_drags: file_drag::Host::new(event_loop_proxy),
            automation: automation.map(DesktopAutomationState::new),
            started_at: Instant::now(),
            frame_clock: 0.0,
            host_lifecycle: HostLifecycle::default(),
            windows: HashMap::new(),
            host_to_runtime: HashMap::new(),
            #[cfg(target_os = "windows")]
            closing_windows: HashSet::new(),
            last_error: None,
            next_wake: Cell::new(None),
            #[cfg(target_arch = "wasm32")]
            web_canvas: None,
            #[cfg(target_arch = "wasm32")]
            web_main_canvas_used: false,
            #[cfg(target_arch = "wasm32")]
            on_exit: None,
            external_wake_pending,
            reactive_wake_pending,
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn snapshot_windows(&self) -> Vec<PlatformWindow> {
        self.windows.values().map(WindowState::snapshot).collect()
    }

    fn refresh_window_display_capabilities(&mut self, window_id: WindowId) -> Result<()> {
        let capabilities = self
            .windows
            .get(&window_id)
            .map(|window| detect_window_display_capabilities(window.window.as_ref()))
            .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
        self.renderer
            .set_window_display_capabilities(window_id, capabilities)?;
        Ok(())
    }

    fn restore_window_surfaces(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let runtime_window_ids = self.runtime.window_ids();
        let window_ids: Vec<_> = self
            .windows
            .keys()
            .copied()
            .filter(|window_id| runtime_window_ids.contains(window_id))
            .collect();

        for window_id in window_ids {
            let window = Arc::clone(&self.windows[&window_id].window);
            self.renderer
                .register_window(window_id, Arc::clone(&window))?;
            self.refresh_window_display_capabilities(window_id)?;

            let scale_factor = window.scale_factor();
            let physical_size = Self::initial_window_physical_size(&window);
            let size = window_logical_size(&window, physical_size, scale_factor);
            let mut unchanged = false;
            if let Some(state) = self.windows.get_mut(&window_id) {
                unchanged = state.scale_factor == scale_factor
                    && state.suspended_size.take() == Some(physical_size);
                state.scale_factor = scale_factor;
                state.monitor = window.current_monitor();
                state.refresh_interval = monitor_refresh_interval(state.monitor.as_ref());
                state.display_capabilities_dirty = false;
                state.redraw_requested = false;
                state.redraw_requested_at_ms = None;
                state.present_pending = unchanged;
            }
            if unchanged {
                // Layout and the retained scene still fit the window; only
                // the new surface needs the current frame.
                window.request_redraw();
                continue;
            }

            // The window changed while suspended. Re-delivering its current
            // scale and size invalidates layout/paint and schedules a fresh frame
            // without replacing the retained runtime or widget tree.
            self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::ScaleFactorChanged {
                    scale_factor,
                    raw_dpi: None,
                    suggested_size: Some(size),
                }),
            )?;
            self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::Resized(size)),
            )?;
        }

        Ok(())
    }

    fn suspend_window_surfaces(&mut self) -> Result<()> {
        if !self.host_lifecycle.suspend() {
            return Ok(());
        }

        for extension in &mut self.extensions {
            extension.suspended()?;
        }

        let window_ids = self.windows.keys().copied().collect::<Vec<_>>();
        for window_id in window_ids {
            if let Err(error) = self
                .runtime
                .handle_event(window_id, Event::Window(WindowEvent::Focused(false)))
            {
                self.last_error = Some(error);
            }
        }

        for (window_id, window) in &mut self.windows {
            // On Android the native SurfaceView is invalid as soon as this
            // callback returns. Drop wgpu surfaces synchronously while retaining
            // the host window, SUI runtime state, and the renderer's retained
            // scene for the next Resumed event.
            self.renderer.suspend_window(*window_id);
            window.suspended_size = Some(window.window.inner_size());
            window.display_capabilities_dirty = true;
            window.redraw_requested = false;
            window.redraw_requested_at_ms = None;
            window.android_back_down_seen = false;
            window.preedit_active = false;
            release_host_cursor(window);
            if window.ime_allowed {
                window.window.set_ime_allowed(false);
                window.ime_allowed = false;
            }
        }
        // A backgrounded app is a likely target for the system to reclaim;
        // keep only what makes returning to it fast.
        self.renderer.trim_memory(MemoryTrimLevel::Background);

        Ok(())
    }

    fn sync_extensions(&mut self) -> Result<()> {
        let commands = self.runtime.command_sender();
        let runtime = &self.runtime;
        let windows = &self.windows;
        for extension in &mut self.extensions {
            extension.update(DesktopExtensionContext {
                runtime,
                renderer: &self.renderer,
                windows,
                commands: &commands,
            })?;
        }
        Ok(())
    }

    fn sync_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let runtime_window_ids = self.runtime.window_ids();

        let removed_ids: Vec<_> = self
            .windows
            .keys()
            .copied()
            .filter(|window_id| !runtime_window_ids.contains(window_id))
            .collect();

        for window_id in removed_ids {
            if let Some(mut window) = self.windows.remove(&window_id) {
                // Winit posts window destruction to the Windows message queue.
                // Keep pumping until Destroyed arrives, even for the last window.
                #[cfg(target_os = "windows")]
                self.closing_windows.insert(window.window.id());
                release_host_cursor(&mut window);
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                crate::file_dialog::unregister_native_file_dialog_parent(window_id);
                self.renderer.remove_window(window_id);
                self.host_to_runtime.remove(&window.window.id());
                crate::clear_window_performance(window_id);
            }
        }

        for window_id in runtime_window_ids {
            if self.windows.contains_key(&window_id) {
                continue;
            }

            let title = self.runtime.window_title(window_id)?.to_string();
            let window_icon = self.runtime.window_icon(window_id)?.cloned();
            #[cfg(target_arch = "wasm32")]
            let initial_size = Self::web_viewport_logical_size();
            #[cfg(not(target_arch = "wasm32"))]
            let requested_size = self
                .runtime
                .window_initial_size(window_id)?
                .unwrap_or(DesktopPlatform::DEFAULT_WINDOW_SIZE);
            #[cfg(not(target_arch = "wasm32"))]
            let monitors = event_loop.available_monitors().collect::<Vec<_>>();
            #[cfg(not(target_arch = "wasm32"))]
            let (initial_size, initial_position) = safe_initial_window_placement(
                requested_size,
                self.runtime.window_initial_position(window_id)?,
                &monitors,
            );
            #[cfg(not(target_arch = "wasm32"))]
            let initial_size = LogicalSize::new(initial_size.width, initial_size.height);
            #[allow(unused_mut)]
            let mut attributes = WindowAttributes::default()
                .with_title(title.clone())
                .with_inner_size(initial_size);
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(position) = initial_position {
                attributes = attributes.with_position(PhysicalPosition::new(
                    f64::from(position.x),
                    f64::from(position.y),
                ));
            }
            #[cfg(target_os = "windows")]
            {
                // AccessKit must attach its native provider before the HWND is shown for
                // the first time. The window is made visible after the adapter and the
                // renderer-backed WindowState have both been installed below.
                use winit::platform::windows::WindowAttributesExtWindows;
                // SUI installs its own OLE destination. Two targets cannot
                // register the same HWND.
                attributes = attributes.with_visible(false).with_drag_and_drop(false);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                attributes = attributes.with_window_icon(
                    window_icon
                        .as_ref()
                        .map(window_icon_to_winit_icon)
                        .transpose()?,
                );
            }
            #[cfg(target_arch = "wasm32")]
            {
                install_web_favicon(window_icon.as_ref())?;
                let canvas = self.web_canvas_for_window();
                let append = canvas.is_none();
                attributes = attributes.with_canvas(canvas).with_append(append);
            }
            let window = Arc::new(event_loop.create_window(attributes).map_err(map_os_error)?);
            window.set_ime_allowed(false);

            // Set up the drop destination before desktop integrations that
            // may initialize COM on the window thread.
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            let file_drop = self.file_drags.register(window_id, &window);
            let host_id = window.id();
            let monitor = window.current_monitor();
            let scale_factor = window.scale_factor();
            let size = window_logical_size(
                &window,
                Self::initial_window_physical_size(&window),
                scale_factor,
            );
            #[cfg(target_os = "windows")]
            let accesskit_adapter = AccessKitAdapter::with_event_loop_proxy(
                event_loop,
                window.as_ref(),
                self.file_drags.proxy.clone(),
            );
            #[cfg(target_os = "windows")]
            let mut accesskit_snapshot =
                build_accesskit_snapshot(window_id, scale_factor, &title, &[]);
            #[cfg(target_os = "windows")]
            {
                accesskit_snapshot.synchronized = false;
            }
            // Interop clients need their GPU context during layout. Android
            // creates its device synchronously, so register the resumed surface
            // early and overlap pipeline compilation with layout instead.
            let prepare_in_background =
                !cfg!(target_os = "android") && self.renderer.external_texture_registry().is_none();
            if prepare_in_background {
                self.renderer
                    .prepare_window(window_id, Arc::clone(&window))?;
            } else {
                self.renderer
                    .register_window(window_id, Arc::clone(&window))?;
            }
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            crate::file_dialog::register_native_file_dialog_parent(window_id, &window);

            self.host_to_runtime.insert(host_id, window_id);
            self.windows.insert(
                window_id,
                WindowState {
                    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                    _file_drop: file_drop,
                    id: window_id,
                    title,
                    display_capabilities_dirty: false,
                    awaiting_performance_bootstrap: true,
                    redraw_requested: false,
                    redraw_requested_at_ms: None,
                    frame_index: 0,
                    pending_event_time_ms: 0.0,
                    last_non_redraw_event_at_ms: None,
                    occluded: false,
                    semantics: None,
                    #[cfg(target_os = "windows")]
                    accesskit_adapter,
                    #[cfg(target_os = "windows")]
                    accesskit_snapshot,
                    pointer: PointerState::default(),
                    focused: false,
                    applied_cursor_grab: CursorGrabMode::None,
                    applied_cursor_icon: CursorIcon::Default,
                    applied_cursor_revision: 0,
                    touch_points: HashMap::new(),
                    android_back_down_seen: false,
                    suspended_size: None,
                    present_pending: false,
                    ime_allowed: false,
                    preedit_active: false,
                    scale_factor,
                    refresh_interval: monitor_refresh_interval(monitor.as_ref()),
                    monitor,
                    cadence: FrameCadence::default(),
                    frame_pacing: FramePacing::Timer,
                    window,
                },
            );
            if !prepare_in_background {
                self.refresh_window_display_capabilities(window_id)?;
                #[cfg(target_os = "windows")]
                self.windows[&window_id].window.set_visible(true);
            }
            self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::ScaleFactorChanged {
                    scale_factor,
                    raw_dpi: None,
                    suggested_size: Some(size),
                }),
            )?;

            self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::Resized(size)),
            )?;
            if prepare_in_background {
                self.renderer
                    .register_window(window_id, Arc::clone(&self.windows[&window_id].window))?;
                self.refresh_window_display_capabilities(window_id)?;
                #[cfg(target_os = "windows")]
                self.windows[&window_id].window.set_visible(true);
            }
        }

        self.exit_if_windows_closed(event_loop);

        Ok(())
    }

    fn exit_if_windows_closed(&self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            return;
        }
        #[cfg(target_os = "windows")]
        if !self.closing_windows.is_empty() {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        event_loop.exit();
    }

    fn drive_runtime(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        if self.runtime.exit_requested() {
            event_loop.exit();
            return Ok(());
        }

        // Winit may deliver AboutToWait and user events before the first
        // Resumed callback. In particular, Android has no native window (and
        // therefore cannot create a wgpu surface) during that interval.
        if !self.host_lifecycle.is_resumed() {
            event_loop.set_control_flow(ControlFlow::Wait);
            return Ok(());
        }

        self.sync_windows(event_loop)?;
        if self.windows.is_empty() {
            return Ok(());
        }

        self.update_clock();
        self.runtime.tick(self.frame_clock);

        while self.dispatch_ready_events(event_loop)? {}

        self.sync_windows(event_loop)?;

        self.sync_extensions()?;

        #[cfg(target_arch = "wasm32")]
        self.process_web_interop_commands(event_loop)?;

        let window_ids: Vec<_> = self.windows.keys().copied().collect();
        for window_id in window_ids.iter().copied() {
            self.sync_frame_pacing(window_id)?;
            self.request_redraw_if_needed(window_id)?;
        }

        self.drive_automation(event_loop)?;
        if self
            .automation
            .as_ref()
            .is_some_and(|automation| automation.shutdown_requested)
        {
            let window_ids = self.runtime.window_ids();
            for window_id in window_ids {
                self.runtime.remove_window(window_id)?;
                crate::clear_window_performance(window_id);
            }
            self.sync_windows(event_loop)?;
            return Ok(());
        }

        self.update_control_flow(event_loop)?;
        Ok(())
    }

    fn dispatch_ready_events(&mut self, event_loop: &ActiveEventLoop) -> Result<bool> {
        let events = self.runtime.drain_ready_events();
        let had_events = !events.is_empty();
        for (window_id, event) in events {
            if self.windows.contains_key(&window_id) {
                self.process_event(event_loop, window_id, event)?;
            }
        }
        Ok(had_events)
    }

    /// Pace animation frames by the display while the window presents with
    /// vsync, and by the runtime's timer when it is hidden or unsynchronized
    /// (a hidden window gets no redraws to pace by).
    fn sync_frame_pacing(&mut self, window_id: WindowId) -> Result<()> {
        let vsync = self.renderer.vsync_enabled();
        let Some(window) = self.windows.get_mut(&window_id) else {
            return Ok(());
        };
        let size = window.window.inner_size();
        let presenting = !window.occluded
            && window.window.is_minimized() != Some(true)
            && size.width > 0
            && size.height > 0;
        let pacing = if vsync && presenting {
            FramePacing::Display
        } else {
            FramePacing::Timer
        };
        if window.frame_pacing != pacing {
            window.frame_pacing = pacing;
            window.cadence = FrameCadence::default();
            self.runtime.set_frame_pacing(window_id, pacing)?;
        }
        Ok(())
    }

    /// Start a display-paced animation frame before rendering, stamped with
    /// the time the frame should reach the screen.
    fn begin_display_paced_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
    ) -> Result<()> {
        let now = self.frame_clock;
        let Some(window) = self.windows.get_mut(&window_id) else {
            return Ok(());
        };
        if window.frame_pacing != FramePacing::Display
            || !self.runtime.has_pending_animation_frames(window_id)?
        {
            return Ok(());
        }
        let frame_time = window.cadence.next(now, window.refresh_interval);
        for event in self.runtime.begin_animation_frame(window_id, frame_time)? {
            self.process_event(event_loop, window_id, event)?;
        }
        Ok(())
    }

    fn request_redraw_if_needed(&mut self, window_id: WindowId) -> Result<()> {
        // A focused VSync window must keep presenting even when its retained UI
        // is unchanged. Otherwise windowed VRR can lower the whole monitor's
        // refresh rate while the user is interacting with an idle view. Android
        // and the web have no shared desktop monitor to protect (the browser
        // owns presentation pacing); continuous presentation there wastes
        // CPU/GPU and battery even when the scene is unchanged.
        let keep_presenting = !cfg!(any(target_os = "android", target_arch = "wasm32"))
            && self.renderer.vsync_enabled()
            && self
                .windows
                .get(&window_id)
                .is_some_and(|window| window.focused);
        // Display-paced animation needs a redraw to start its next frame,
        // even before anything has been invalidated.
        let animating = self
            .windows
            .get(&window_id)
            .is_some_and(|window| window.frame_pacing == FramePacing::Display)
            && self.runtime.has_pending_animation_frames(window_id)?;
        let capturing = crate::has_pending_window_debug_captures(window_id);
        let present_pending = self
            .windows
            .get(&window_id)
            .is_some_and(|window| window.present_pending);
        let must_present = keep_presenting || animating || capturing || present_pending;
        if !must_present && !self.runtime.needs_render(window_id)? {
            return Ok(());
        }

        let now_ms = self.current_time_ms();

        let Some(window) = self.windows.get_mut(&window_id) else {
            return Ok(());
        };

        let size = window.window.inner_size();
        if window.occluded
            || window.window.is_minimized() == Some(true)
            || size.width == 0
            || size.height == 0
        {
            return Ok(());
        }
        if window.redraw_requested {
            return Ok(());
        }

        // A delivered RedrawRequested is a real request to paint. Publish
        // accessibility-only changes here, before asking winit for one.
        if !must_present
            && !window.display_capabilities_dirty
            && !window.awaiting_performance_bootstrap
            && let Some(update) = self.runtime.refresh_semantics_only(window_id)?
        {
            window.apply_logical_output(
                self.runtime.window_title(window_id)?,
                &update.nodes,
                update.ime_composition_rect,
            );
            #[cfg(target_arch = "wasm32")]
            crate::web_interop::publish_snapshot(
                window_id,
                window.frame_index,
                window.scale_factor,
                update.viewport,
                &update.nodes,
                None,
            );
            // A callback may have requested additional work while the
            // semantic tree was being built.
            if !self.runtime.needs_render(window_id)?
                && !crate::has_pending_window_debug_captures(window_id)
            {
                window.pending_event_time_ms = 0.0;
                window.last_non_redraw_event_at_ms = None;
                return self.sync_window_cursor(window_id);
            }
        }

        window.redraw_requested = true;
        window.redraw_requested_at_ms = Some(now_ms);
        window.window.request_redraw();
        Ok(())
    }

    fn update_clock(&mut self) {
        self.frame_clock = self.started_at.elapsed().as_secs_f64();
    }

    fn current_time_ms(&self) -> f64 {
        self.started_at.elapsed().as_secs_f64() * 1000.0
    }

    fn update_control_flow(&self, event_loop: &ActiveEventLoop) -> Result<()> {
        if self.windows.is_empty() {
            self.exit_if_windows_closed(event_loop);
            return Ok(());
        }

        let mut next_deadline: Option<f64> = None;

        for window_id in self.runtime.window_ids() {
            let deadline = self.runtime.next_wakeup_time(window_id)?;
            next_deadline = match (next_deadline, deadline) {
                (Some(current), Some(candidate)) => Some(current.min(candidate)),
                (None, Some(candidate)) => Some(candidate),
                (current, None) => current,
            };
        }

        if let Some(automation_deadline) = self
            .automation
            .as_ref()
            .and_then(DesktopAutomationState::next_deadline)
        {
            let candidate = (automation_deadline - self.started_at).as_secs_f64();
            next_deadline = match next_deadline {
                Some(current) => Some(current.min(candidate)),
                None => Some(candidate),
            };
        }

        if let Some(interval) = self
            .extensions
            .iter()
            .filter_map(|extension| extension.poll_interval())
            .min()
        {
            let candidate = self.frame_clock + interval.as_secs_f64();
            next_deadline = match next_deadline {
                Some(current) => Some(current.min(candidate)),
                None => Some(candidate),
            };
        }

        match next_deadline {
            Some(deadline) if deadline <= self.frame_clock => {
                self.next_wake.set(Some(Instant::now()));
                event_loop.set_control_flow(ControlFlow::Poll);
            }
            Some(deadline) => {
                let when = self.started_at + Duration::from_secs_f64(deadline.max(0.0));
                self.next_wake.set(Some(when));
                event_loop.set_control_flow(ControlFlow::WaitUntil(when));
            }
            None => {
                self.next_wake.set(None);
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }

        Ok(())
    }

    fn process_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: Event,
    ) -> Result<()> {
        self.process_event_with_outcome(event_loop, window_id, event)
            .map(|_| ())
    }

    fn process_event_with_outcome(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: Event,
    ) -> Result<bool> {
        if !self.windows.contains_key(&window_id) {
            return Ok(false);
        }

        let event_arrived_at_ms = self.current_time_ms();

        let is_redraw = matches!(event, Event::Window(WindowEvent::RedrawRequested));
        let is_close = matches!(event, Event::Window(WindowEvent::CloseRequested));

        // Event handlers start widget motion from EventCtx::current_time(). Keep that
        // time current for input after the event loop has been idle, not only for
        // redraw and ready-event delivery.
        self.update_clock();
        self.runtime.tick(self.frame_clock);

        if is_redraw {
            // Windows can deliver WM_PAINT inside its modal move/resize loop
            // without AboutToWait. Advance one batch of due wakes so animation
            // and timers do not freeze while the title bar or border is held.
            // Do not chase newly scheduled future deadlines in this callback.
            self.dispatch_ready_events(event_loop)?;
            self.begin_display_paced_frame(event_loop, window_id)?;
        }

        let event_started = Instant::now();
        let handled = self.runtime.dispatch_event(window_id, event)?;
        let event_time_ms = event_started.elapsed().as_secs_f64() * 1000.0;

        self.sync_window_cursor(window_id)?;

        // Idle pointer motion can run for seconds without requesting a frame.
        // Charge input work only while a frame is pending, otherwise the next
        // redraw inherits an arbitrarily large, unrelated "frame time".
        if !is_redraw
            && !is_close
            && self.runtime.needs_render(window_id)?
            && let Some(window) = self.windows.get_mut(&window_id)
        {
            window.pending_event_time_ms += event_time_ms;
            window.last_non_redraw_event_at_ms = Some(event_arrived_at_ms);
        }

        if !is_redraw && !is_close {
            self.request_redraw_if_needed(window_id)?;
        }

        // Render only in response to `RedrawRequested`. Every other event (resize, scale
        // change, input) marks the schedule and asks winit for a redraw via
        // `request_redraw_if_needed` above; winit then delivers `RedrawRequested` and we render
        // here. Rendering synchronously inside the originating event instead clears the frame
        // schedule, so the redraw winit subsequently delivers finds `needs_render() == false`
        // and becomes a no-op — and a synchronous present issued inside a `Resized` callback is
        // not reliably composited (notably during the Windows modal resize loop), leaving the
        // window stale until an unrelated event repaints it.
        if is_redraw {
            if let Some(window) = self.windows.get_mut(&window_id) {
                window.redraw_requested = false;
            }

            self.render_window_if_needed(window_id, event_time_ms)?;
            self.service_debug_captures(window_id)?;
            // Chain continuous presentation from WM_PAINT/RedrawRequested;
            // AboutToWait alone cannot sustain it during an OS modal loop.
            self.request_redraw_if_needed(window_id)?;
        }

        if is_close {
            if let Some(window) = self.windows.get_mut(&window_id) {
                release_host_cursor(window);
            }
            self.runtime.remove_window(window_id)?;
            crate::clear_window_performance(window_id);
            self.sync_windows(event_loop)?;
            self.sync_extensions()?;
        }

        self.exit_if_windows_closed(event_loop);

        Ok(handled)
    }

    fn sync_window_cursor(&mut self, window_id: WindowId) -> Result<()> {
        let desired = self.runtime.window_cursor_state(window_id)?;
        let Some(window) = self.windows.get_mut(&window_id) else {
            return Ok(());
        };
        if window.applied_cursor_revision == desired.revision {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if let Some(listener) = &window._file_drop {
            // The target can move under a stationary pointer during auto-scroll.
            listener.refresh(window_id, self.runtime.file_drag_effect(window_id)?);
        }

        let requested_grab = if window.focused {
            desired.grab_mode
        } else {
            CursorGrabMode::None
        };
        window.applied_cursor_grab = apply_host_cursor_grab(window.window.as_ref(), requested_grab);
        window
            .window
            .set_cursor_visible(desired.visible || !window.focused);
        if window.applied_cursor_icon != desired.icon {
            window.window.set_cursor(host_cursor_icon(desired.icon));
            window.applied_cursor_icon = desired.icon;
        }
        window.applied_cursor_revision = desired.revision;
        Ok(())
    }

    /// Make the captures the app asked for from the frame just presented,
    /// then wake the widgets waiting for them.
    fn service_debug_captures(&mut self, window_id: WindowId) -> Result<()> {
        for token in crate::service_window_debug_captures(&mut self.renderer, window_id) {
            self.runtime.wake_async(window_id, token)?;
        }
        Ok(())
    }

    fn render_window_if_needed(&mut self, window_id: WindowId, event_time_ms: f64) -> Result<()> {
        // Windows can still deliver redraws and async wakes while minimized.
        // Preserve pending runtime work until there is a drawable native surface.
        if self.windows.get(&window_id).is_none_or(|host| {
            let size = host.window.inner_size();
            host.occluded
                || host.window.is_minimized() == Some(true)
                || size.width == 0
                || size.height == 0
        }) {
            return Ok(());
        }
        let present_pending = self
            .windows
            .get(&window_id)
            .is_some_and(|window| window.present_pending);
        if !self.runtime.needs_render(window_id)? && !present_pending {
            return Ok(());
        }
        if let Some(window) = self.windows.get_mut(&window_id) {
            window.present_pending = false;
        }

        #[cfg(target_arch = "wasm32")]
        reserve_heap_headroom();

        self.update_clock();
        self.runtime.tick(self.frame_clock);

        let render_started_at_ms = self.current_time_ms();
        let mut presentation_latency = PresentationLatencyDiagnostics::default();
        if let Some(window) = self.windows.get(&window_id) {
            presentation_latency = PresentationLatencyDiagnostics::new(
                window
                    .last_non_redraw_event_at_ms
                    .map(|timestamp| (render_started_at_ms - timestamp).max(0.0))
                    .unwrap_or(0.0),
                0.0,
                window
                    .redraw_requested_at_ms
                    .map(|timestamp| (render_started_at_ms - timestamp).max(0.0))
                    .unwrap_or(0.0),
            );
        }

        if self
            .windows
            .get(&window_id)
            .is_some_and(|window| window.display_capabilities_dirty)
        {
            self.refresh_window_display_capabilities(window_id)?;
            if let Some(window) = self.windows.get_mut(&window_id) {
                window.display_capabilities_dirty = false;
            }
        }
        let PresentedFrame {
            output,
            runtime_time_ms,
            renderer_time_ms,
            presented_at,
        } = present_with(
            &mut self.runtime,
            &mut self.renderer,
            window_id,
            Runtime::render_shared,
        )?;
        // A render pass can rebuild the widget graph after reactive state
        // removed the cursor owner. Apply the runtime's resulting reset even
        // when no further input event arrives.
        self.sync_window_cursor(window_id)?;
        let presented_at = (!self.extensions.is_empty()).then_some(presented_at);
        let presented_at_ms = self.current_time_ms();
        if let Some(window) = self.windows.get(&window_id) {
            presentation_latency.event_to_present_ms = window
                .last_non_redraw_event_at_ms
                .map(|timestamp| (presented_at_ms - timestamp).max(0.0))
                .unwrap_or(0.0);
        }

        let mut frame_index = 0;
        let mut pending_event_time_ms = 0.0;

        if let Some(window) = self.windows.get_mut(&window_id) {
            frame_index = window.frame_index + 1;
            pending_event_time_ms = std::mem::take(&mut window.pending_event_time_ms);
            window.frame_index = frame_index;

            window.apply_logical_output(
                &output.title,
                &output.semantics,
                output.ime_composition_rect,
            );
            window.last_non_redraw_event_at_ms = None;
            window.redraw_requested_at_ms = None;
        }

        crate::publish_frame_performance(
            window_id,
            frame_index,
            pending_event_time_ms,
            event_time_ms,
            runtime_time_ms,
            presentation_latency,
            &output,
            &self.renderer,
            renderer_time_ms,
        );

        if let Some(presented_at) = presented_at {
            let commands = self.runtime.command_sender();
            for extension in &mut self.extensions {
                extension.frame_presented(
                    DesktopExtensionContext {
                        runtime: &self.runtime,
                        renderer: &self.renderer,
                        windows: &self.windows,
                        commands: &commands,
                    },
                    DesktopFramePresented {
                        window_id,
                        frame_index,
                        presented_at,
                        runtime_duration: Duration::from_secs_f64(runtime_time_ms / 1000.0),
                    },
                )?;
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(window) = self.windows.get(&window_id) {
            let performance = window_performance_snapshot(window_id);
            crate::web_interop::publish_snapshot(
                window_id,
                frame_index,
                window.scale_factor,
                output.frame.viewport,
                &output.semantics,
                performance.as_ref(),
            );
        }

        let bootstrap_redraw_at_ms = self.current_time_ms();
        if let Some(window) = self.windows.get_mut(&window_id)
            && window.awaiting_performance_bootstrap
        {
            window.awaiting_performance_bootstrap = false;
            if !window.redraw_requested {
                window.redraw_requested = true;
                window.redraw_requested_at_ms = Some(bootstrap_redraw_at_ms);
                window.window.request_redraw();
            }
        }

        Ok(())
    }

    fn handle_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        host_id: HostWindowId,
        event: WinitWindowEvent,
    ) -> Result<()> {
        let Some(window_id) = self.host_to_runtime.get(&host_id).copied() else {
            return Ok(());
        };

        #[cfg(target_os = "windows")]
        if let Some(window) = self.windows.get_mut(&window_id) {
            // AccessKit's winit adapter must see each native window event first so
            // focus, geometry, and lifecycle state stay synchronized with UIA.
            window
                .accesskit_adapter
                .process_event(window.window.as_ref(), &event);
        }

        if let Some(file_event) = map_external_file_window_event(&event) {
            return self.process_event(event_loop, window_id, Event::Window(file_event));
        }

        match event {
            WinitWindowEvent::CloseRequested => self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::CloseRequested),
            ),
            // A minimized Windows surface reports zero dimensions. Keep the
            // last valid layout and process the restoring nonzero resize.
            WinitWindowEvent::Resized(size) if size.width == 0 || size.height == 0 => Ok(()),
            WinitWindowEvent::Resized(size) => {
                let size = self.windows.get_mut(&window_id).map_or_else(
                    || physical_size_to_logical_size(size, 1.0),
                    |window| {
                        window.update_monitor();
                        window_logical_size(&window.window, size, window.scale_factor)
                    },
                );
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::Resized(size)),
                )
            }
            WinitWindowEvent::Moved(position) => {
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.update_monitor();
                }
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::Moved(Point::new(
                        position.x as f32,
                        position.y as f32,
                    ))),
                )
            }
            WinitWindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let suggested_size = self.windows.get_mut(&window_id).map(|window| {
                    window.scale_factor = scale_factor;
                    window.display_capabilities_dirty = true;
                    window.monitor = window.window.current_monitor();
                    window.refresh_interval = monitor_refresh_interval(window.monitor.as_ref());
                    window_logical_size(&window.window, window.window.inner_size(), scale_factor)
                });
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::ScaleFactorChanged {
                        scale_factor,
                        raw_dpi: None,
                        suggested_size,
                    }),
                )
            }
            WinitWindowEvent::Focused(focused) => {
                if focused {
                    // The setting may have changed while another app had focus.
                    crate::motion_preference::sync_system_motion_preference();
                }
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.focused = focused;
                    if !focused {
                        window.android_back_down_seen = false;
                        window.preedit_active = false;
                        release_host_cursor(window);
                    }
                }
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::Focused(focused)),
                )
            }
            WinitWindowEvent::Occluded(occluded) => {
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.occluded = occluded;
                }
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::Occluded(occluded)),
                )
            }
            WinitWindowEvent::RedrawRequested => self.process_event(
                event_loop,
                window_id,
                Event::Window(WindowEvent::RedrawRequested),
            ),
            WinitWindowEvent::ModifiersChanged(modifiers) => {
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.pointer.modifiers = modifiers_state_to_modifiers(modifiers.state());
                }
                Ok(())
            }
            WinitWindowEvent::CursorMoved { position, .. } => {
                let event = if let Some(window) = self.windows.get_mut(&window_id) {
                    let next_position =
                        physical_position_to_logical_point(position, window.scale_factor);
                    let delta = Vector::new(
                        next_position.x - window.pointer.position.x,
                        next_position.y - window.pointer.position.y,
                    );
                    window.pointer.position = next_position;
                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: PointerEventKind::Move,
                        position: next_position,
                        delta,
                        scroll_delta: None,
                        button: None,
                        buttons: window.pointer.buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::CursorEntered { .. } => {
                let event = if let Some(window) = self.windows.get(&window_id) {
                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: PointerEventKind::Enter,
                        position: window.pointer.position,
                        delta: Vector::ZERO,
                        scroll_delta: None,
                        button: None,
                        buttons: window.pointer.buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::CursorLeft { .. } => {
                let event = if let Some(window) = self.windows.get(&window_id) {
                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: PointerEventKind::Leave,
                        position: window.pointer.position,
                        delta: Vector::ZERO,
                        scroll_delta: None,
                        button: None,
                        buttons: window.pointer.buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::MouseInput { state, button, .. } => {
                let event = if let Some(window) = self.windows.get_mut(&window_id) {
                    let Some(pointer_button) = map_mouse_button(button) else {
                        return Ok(());
                    };

                    match state {
                        ElementState::Pressed => window.pointer.buttons.insert(pointer_button),
                        ElementState::Released => {
                            window.pointer.buttons =
                                remove_pointer_button(window.pointer.buttons, pointer_button);
                        }
                    }

                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: match state {
                            ElementState::Pressed => PointerEventKind::Down,
                            ElementState::Released => PointerEventKind::Up,
                        },
                        position: window.pointer.position,
                        delta: Vector::ZERO,
                        scroll_delta: None,
                        button: Some(pointer_button),
                        buttons: window.pointer.buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::MouseWheel { delta, .. } => {
                let event = if let Some(window) = self.windows.get(&window_id) {
                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: PointerEventKind::Scroll,
                        position: window.pointer.position,
                        delta: Vector::ZERO,
                        scroll_delta: Some(match delta {
                            MouseScrollDelta::LineDelta(x, y) => {
                                ScrollDelta::Lines(Vector::new(x, y))
                            }
                            MouseScrollDelta::PixelDelta(position) => ScrollDelta::Pixels(
                                physical_position_to_logical_vector(position, window.scale_factor),
                            ),
                        }),
                        button: None,
                        buttons: window.pointer.buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::Touch(touch) => {
                let event = if let Some(window) = self.windows.get_mut(&window_id) {
                    let position =
                        physical_position_to_logical_point(touch.location, window.scale_factor);
                    let previous = window
                        .touch_points
                        .get(&touch.id)
                        .copied()
                        .unwrap_or(position);
                    let kind = match touch.phase {
                        TouchPhase::Started => PointerEventKind::Down,
                        TouchPhase::Moved => PointerEventKind::Move,
                        TouchPhase::Ended => PointerEventKind::Up,
                        TouchPhase::Cancelled => PointerEventKind::Cancel,
                    };
                    let was_primary = window
                        .touch_points
                        .keys()
                        .min()
                        .copied()
                        .map(|id| id == touch.id)
                        .unwrap_or(true);
                    match touch.phase {
                        TouchPhase::Started | TouchPhase::Moved => {
                            window.touch_points.insert(touch.id, position);
                        }
                        TouchPhase::Ended | TouchPhase::Cancelled => {
                            window.touch_points.remove(&touch.id);
                        }
                    }
                    let buttons = match touch.phase {
                        TouchPhase::Started | TouchPhase::Moved => PointerButtons::new(1),
                        TouchPhase::Ended | TouchPhase::Cancelled => PointerButtons::NONE,
                    };
                    Event::Pointer(PointerEvent {
                        pointer_id: touch.id,
                        kind,
                        position,
                        delta: Vector::new(position.x - previous.x, position.y - previous.y),
                        scroll_delta: None,
                        button: match touch.phase {
                            TouchPhase::Started | TouchPhase::Ended => Some(PointerButton::Primary),
                            TouchPhase::Moved | TouchPhase::Cancelled => None,
                        },
                        buttons,
                        modifiers: window.pointer.modifiers,
                        pointer_kind: PointerKind::Touch,
                        is_primary: was_primary,
                    })
                } else {
                    return Ok(());
                };

                self.process_event(event_loop, window_id, event)
            }
            WinitWindowEvent::KeyboardInput { event, .. } => {
                let (effective_state, is_android_back) = if cfg!(target_os = "android") {
                    let down_seen = self
                        .windows
                        .get_mut(&window_id)
                        .map(|window| &mut window.android_back_down_seen);
                    down_seen.map_or((event.state, false), |down_seen| {
                        normalize_android_back_event(
                            &event.logical_key,
                            event.state,
                            event.repeat,
                            down_seen,
                        )
                    })
                } else {
                    (event.state, false)
                };
                let modifiers = self
                    .windows
                    .get(&window_id)
                    .map(|window| window.pointer.modifiers)
                    .unwrap_or(Modifiers::NONE);
                let keyboard_event = KeyboardEvent {
                    key: logical_key_to_string(&event.logical_key),
                    code: physical_key_to_string(&event.physical_key),
                    text: event.text.as_ref().map(|text| text.to_string()),
                    state: match effective_state {
                        ElementState::Pressed => KeyState::Pressed,
                        ElementState::Released => KeyState::Released,
                    },
                    modifiers,
                    repeat: event.repeat,
                    is_composing: false,
                };
                let handled = self.process_event_with_outcome(
                    event_loop,
                    window_id,
                    Event::Keyboard(keyboard_event),
                )?;
                if is_android_back && !handled {
                    self.process_event(
                        event_loop,
                        window_id,
                        Event::Window(WindowEvent::CloseRequested),
                    )?;
                }
                Ok(())
            }
            WinitWindowEvent::Ime(ime) => {
                let Some(window) = self.windows.get_mut(&window_id) else {
                    return Ok(());
                };
                let events = map_ime_event(ime, &mut window.preedit_active);
                for event in events.into_iter().flatten() {
                    self.process_event(event_loop, window_id, Event::Ime(event))?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn handle_device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: DeviceEvent,
    ) -> Result<()> {
        let DeviceEvent::MouseMotion { delta } = event else {
            return Ok(());
        };
        let Some((window_id, modifiers)) = self.windows.iter().find_map(|(&window_id, window)| {
            (window.focused && window.applied_cursor_grab != CursorGrabMode::None)
                .then_some((window_id, window.pointer.modifiers))
        }) else {
            return Ok(());
        };
        let delta = raw_mouse_motion_to_vector(delta);
        self.process_event(
            event_loop,
            window_id,
            Event::RawMouseMotion(RawMouseMotionEvent { delta, modifiers }),
        )
    }

    #[cfg(target_os = "windows")]
    fn handle_accesskit_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: AccessKitEvent,
    ) -> Result<()> {
        let Some(window_id) = self.host_to_runtime.get(&event.window_id).copied() else {
            return Ok(());
        };

        match event.window_event {
            AccessKitWindowEvent::InitialTreeRequested => {
                let Some(window) = self.windows.get_mut(&window_id) else {
                    return Ok(());
                };
                let snapshot = build_accesskit_snapshot(
                    window_id,
                    window.scale_factor,
                    &window.title,
                    window.semantics.as_deref().map_or(&[][..], Vec::as_slice),
                );
                let update = snapshot.full_update();
                window.accesskit_snapshot = snapshot;
                let WindowState {
                    accesskit_adapter, ..
                } = window;
                accesskit_adapter.update_if_active(|| update);
                Ok(())
            }
            AccessKitWindowEvent::ActionRequested(request) => {
                let mapped = self
                    .windows
                    .get(&window_id)
                    .and_then(|window| window.accesskit_snapshot.map_action(&request));
                let Some((target, action)) = mapped else {
                    return Ok(());
                };

                // Accessibility callbacks arrive through the event-loop proxy, so
                // widget state continues to be mutated exclusively on the UI thread.
                self.update_clock();
                self.runtime.tick(self.frame_clock);
                let _handled = self
                    .runtime
                    .handle_semantics_action(window_id, target, action)?;
                self.drive_runtime(event_loop)
            }
            AccessKitWindowEvent::AccessibilityDeactivated => Ok(()),
        }
    }

    fn handle_error(&mut self, event_loop: &ActiveEventLoop, error: Error) {
        self.last_error = Some(error);
        event_loop.exit();
    }

    fn drive_automation(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let mut state = match self.automation.take() {
            Some(state) => state,
            None => return Ok(()),
        };

        if state.shutdown_requested {
            self.automation = Some(state);
            return Ok(());
        }

        if state.started_at.is_none() && now >= state.armed_at + state.config.startup_timeout {
            println!(
                "[desktop automation:{}] timed out waiting for target {:?} named {:?}",
                state.config.label, state.config.target_role, state.config.target_name
            );
            state.shutdown_requested = true;
            self.automation = Some(state);
            return Ok(());
        }

        if let Some((window_id, target_point)) = self.find_automation_target(&state) {
            if state.started_at.is_none() {
                state.started_at = Some(now);
                state.last_report_at = Some(now);
                state.last_report_frame_index = window_performance_snapshot(window_id)
                    .map(|snapshot| snapshot.frame_index)
                    .unwrap_or(0);
                state.target_window_id = Some(window_id);
                println!(
                    "[desktop automation:{}] started on window {}",
                    state.config.label,
                    window_id.get()
                );
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Window(WindowEvent::Focused(true)),
                )?;
            }

            if !state.pointer_primed {
                self.inject_pointer_move(event_loop, window_id, target_point, true)?;
                state.pointer_primed = true;
            }

            self.report_automation_progress(&mut state, false);

            let started_at = state.started_at.expect("automation should have started");
            if now >= started_at + state.config.duration {
                self.report_automation_progress(&mut state, true);
                println!("[desktop automation:{}] completed", state.config.label);
                state.shutdown_requested = true;
                self.automation = Some(state);
                return Ok(());
            }

            if now >= state.next_step_at {
                self.inject_automation_action(
                    event_loop,
                    window_id,
                    target_point,
                    &state.config.action,
                )?;
                state.next_step_at = now + state.config.step_interval;
            }
        }

        self.automation = Some(state);
        Ok(())
    }

    fn find_automation_target(&self, state: &DesktopAutomationState) -> Option<(WindowId, Point)> {
        self.windows.iter().find_map(|(window_id, window)| {
            let nodes = window.semantics.as_ref()?;
            let node = nodes.iter().find(|node| {
                node.role == state.config.target_role
                    && node.name.as_deref() == Some(state.config.target_name.as_str())
            })?;
            let point = if node.role == SemanticsRole::ScrollView {
                Point::new(
                    node.bounds.x() + node.bounds.width().min(48.0),
                    node.bounds.y() + node.bounds.height() * 0.5,
                )
            } else {
                Point::new(
                    node.bounds.x() + node.bounds.width() * 0.5,
                    node.bounds.y() + node.bounds.height() * 0.5,
                )
            };
            Some((*window_id, point))
        })
    }

    fn report_automation_progress(&self, state: &mut DesktopAutomationState, force: bool) {
        let Some(window_id) = state.target_window_id else {
            return;
        };
        let now = Instant::now();
        let Some(last_report_at) = state.last_report_at else {
            state.last_report_at = Some(now);
            return;
        };
        if !force && now < last_report_at + state.config.report_interval {
            return;
        }
        let Some(snapshot) = window_performance_snapshot(window_id) else {
            state.last_report_at = Some(now);
            return;
        };
        let elapsed = (now - last_report_at).as_secs_f64().max(f64::EPSILON);
        let frame_delta = snapshot
            .frame_index
            .saturating_sub(state.last_report_frame_index);
        let observed_fps = frame_delta as f64 / elapsed;
        Self::print_automation_snapshot(&state.config.label, observed_fps, &snapshot);
        state.last_report_at = Some(now);
        state.last_report_frame_index = snapshot.frame_index;
    }

    fn print_automation_snapshot(
        label: &str,
        observed_fps: f64,
        snapshot: &WindowPerformanceSnapshot,
    ) {
        let slowest_phase = snapshot
            .slowest_phase()
            .map(|sample| format!("{}:{:.3}ms", sample.phase.label(), sample.duration_ms))
            .unwrap_or_else(|| "n/a".to_string());
        let phase_breakdown = if snapshot.phase_timings.is_empty() {
            "n/a".to_string()
        } else {
            snapshot
                .phase_timings
                .iter()
                .map(|sample| format!("{}={:.3}", sample.phase.label(), sample.duration_ms))
                .collect::<Vec<_>>()
                .join(",")
        };
        let renderer_breakdown = format!(
            "comp={:.3},traverse={:.3},batch={:.3},upload={:.3},encode={:.3},submit={:.3},res={:.3},bind={:.3},atlas_miss={}({:.3}ms)",
            snapshot.renderer_submission.composition_time_us as f64 / 1000.0,
            snapshot
                .renderer_submission
                .retained_scene_traversal_time_us as f64
                / 1000.0,
            snapshot.renderer_submission.batch_prepare_time_us as f64 / 1000.0,
            snapshot.renderer_submission.gpu_upload_time_us as f64 / 1000.0,
            snapshot.renderer_submission.pass_encode_time_us as f64 / 1000.0,
            snapshot.renderer_submission.queue_submit_time_us as f64 / 1000.0,
            snapshot.renderer_submission.resource_collection_time_us as f64 / 1000.0,
            snapshot.renderer_submission.bind_group_prepare_time_us as f64 / 1000.0,
            snapshot.renderer_submission.text_atlas_miss_count,
            snapshot.renderer_submission.text_atlas_miss_time_us as f64 / 1000.0,
        );
        let hotspot = snapshot
            .retained_packet_hotspot
            .as_ref()
            .map(|hotspot| {
                format!(
                    "widget={:?},total={:.3}ms,cmds={},text={},paths={},rects={}",
                    hotspot.owner_widget_id,
                    hotspot.total_time_us as f64 / 1000.0,
                    hotspot.command_count,
                    hotspot.text_command_count,
                    hotspot.path_command_count,
                    hotspot.rect_command_count,
                )
            })
            .unwrap_or_else(|| "n/a".to_string());
        println!(
            "[desktop automation:{label}] observed_fps={observed_fps:.1} frame={} total={:.3}ms slowest={} dirty={:.1}% cmds={} acq={:.3}ms pres={:.3}ms build={:.3}ms state={:.3}ms layers={} draws={} phases=[{}] renderer=[{}] hotspot=[{}]",
            snapshot.frame_index,
            snapshot.total_time_ms,
            slowest_phase,
            snapshot.scene.dirty_coverage,
            snapshot.scene.command_count,
            snapshot.renderer_submission.surface_acquire_time_us as f64 / 1000.0,
            snapshot.renderer_submission.surface_present_time_us as f64 / 1000.0,
            snapshot.renderer_submission.retained_packet_build_time_us as f64 / 1000.0,
            snapshot.renderer_submission.retained_state_update_time_us as f64 / 1000.0,
            snapshot.renderer_submission.visible_layer_count,
            snapshot.renderer_submission.draw_count,
            phase_breakdown,
            renderer_breakdown,
            hotspot,
        );
    }

    #[cfg(target_arch = "wasm32")]
    fn process_web_interop_commands(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        for command in crate::web_interop::drain_commands() {
            match command {
                crate::web_interop::WebInteropCommand::Click { target } => {
                    if let Some((window_id, node)) = self.find_semantics_node(&target) {
                        if let Some(action) = web_click_semantics_action(&node) {
                            let _ = self
                                .runtime
                                .handle_semantics_action(window_id, node.id, action)?;
                        } else {
                            self.inject_pointer_click(event_loop, window_id, center(node.bounds))?;
                        }
                    }
                }
                crate::web_interop::WebInteropCommand::Scroll {
                    target,
                    delta_x,
                    delta_y,
                } => {
                    if let Some((window_id, point)) = self.find_semantics_node_point(&target) {
                        self.inject_pointer_scroll(
                            event_loop,
                            window_id,
                            point,
                            Vector::new(delta_x, delta_y),
                        )?;
                    }
                }
                crate::web_interop::WebInteropCommand::Key { target, key } => {
                    if let Some((window_id, point)) = self.find_semantics_node_point(&target) {
                        self.inject_pointer_click(event_loop, window_id, point)?;
                        self.inject_key(event_loop, window_id, key)?;
                    }
                }
                crate::web_interop::WebInteropCommand::Text { target, text } => {
                    if let Some((window_id, point)) = self.find_semantics_node_point(&target) {
                        self.inject_pointer_click(event_loop, window_id, point)?;
                        self.inject_text(event_loop, window_id, text)?;
                    }
                }
            }
        }

        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    fn find_semantics_node(
        &self,
        target: &crate::web_interop::WebInteropTarget,
    ) -> Option<(WindowId, sui_core::SemanticsNode)> {
        self.windows.iter().find_map(|(window_id, window)| {
            let nodes = window.semantics.as_ref()?;
            let node = target
                .widget_id
                .and_then(|widget_id| nodes.iter().find(|node| node.id == widget_id))
                .or_else(|| {
                    nodes.iter().find(|node| {
                        target.role.as_deref().is_none_or(|role| {
                            format!("{:?}", node.role).eq_ignore_ascii_case(role)
                        }) && target
                            .name
                            .as_deref()
                            .is_none_or(|name| node.name.as_deref() == Some(name))
                    })
                })?;
            Some((*window_id, node.clone()))
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn find_semantics_node_point(
        &self,
        target: &crate::web_interop::WebInteropTarget,
    ) -> Option<(WindowId, Point)> {
        self.find_semantics_node(target)
            .map(|(window_id, node)| (window_id, center(node.bounds)))
    }

    #[cfg(target_arch = "wasm32")]
    fn inject_pointer_click(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        point: Point,
    ) -> Result<()> {
        self.inject_pointer_move(event_loop, window_id, point, false)?;
        let modifiers = self
            .windows
            .get(&window_id)
            .map(|window| window.pointer.modifiers)
            .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;

        let down_buttons = {
            let window = self
                .windows
                .get_mut(&window_id)
                .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
            window.pointer.buttons.insert(PointerButton::Primary);
            window.pointer.buttons
        };
        self.process_event(
            event_loop,
            window_id,
            Event::Pointer(PointerEvent {
                pointer_id: 1,
                kind: PointerEventKind::Down,
                position: point,
                delta: Vector::ZERO,
                scroll_delta: None,
                button: Some(PointerButton::Primary),
                buttons: down_buttons,
                modifiers,
                pointer_kind: PointerKind::Mouse,
                is_primary: true,
            }),
        )?;

        let up_buttons = {
            let window = self
                .windows
                .get_mut(&window_id)
                .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
            window.pointer.buttons =
                remove_pointer_button(window.pointer.buttons, PointerButton::Primary);
            window.pointer.buttons
        };
        self.process_event(
            event_loop,
            window_id,
            Event::Pointer(PointerEvent {
                pointer_id: 1,
                kind: PointerEventKind::Up,
                position: point,
                delta: Vector::ZERO,
                scroll_delta: None,
                button: Some(PointerButton::Primary),
                buttons: up_buttons,
                modifiers,
                pointer_kind: PointerKind::Mouse,
                is_primary: true,
            }),
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn inject_pointer_scroll(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        point: Point,
        delta: Vector,
    ) -> Result<()> {
        self.inject_pointer_move(event_loop, window_id, point, false)?;
        let (buttons, modifiers) = self
            .windows
            .get(&window_id)
            .map(|window| (window.pointer.buttons, window.pointer.modifiers))
            .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
        self.process_event(
            event_loop,
            window_id,
            Event::Pointer(PointerEvent {
                pointer_id: 1,
                kind: PointerEventKind::Scroll,
                position: point,
                delta: Vector::ZERO,
                scroll_delta: Some(ScrollDelta::Pixels(delta)),
                button: None,
                buttons,
                modifiers,
                pointer_kind: PointerKind::Mouse,
                is_primary: true,
            }),
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn inject_key(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        key: String,
    ) -> Result<()> {
        self.process_event(
            event_loop,
            window_id,
            Event::Keyboard(KeyboardEvent::new(key.clone(), KeyState::Pressed)),
        )?;
        self.process_event(
            event_loop,
            window_id,
            Event::Keyboard(KeyboardEvent::new(key, KeyState::Released)),
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn inject_text(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        text: String,
    ) -> Result<()> {
        self.process_event(
            event_loop,
            window_id,
            Event::Ime(ImeEvent::CompositionStart),
        )?;
        self.process_event(
            event_loop,
            window_id,
            Event::Ime(ImeEvent::CompositionUpdate {
                text: text.clone(),
                cursor_range: None,
            }),
        )?;
        self.process_event(
            event_loop,
            window_id,
            Event::Ime(ImeEvent::CompositionCommit { text }),
        )?;
        self.process_event(event_loop, window_id, Event::Ime(ImeEvent::CompositionEnd))
    }

    fn inject_automation_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        target_point: Point,
        action: &DesktopAutomationAction,
    ) -> Result<()> {
        match action {
            DesktopAutomationAction::ScrollPixels { delta } => {
                self.inject_pointer_move(event_loop, window_id, target_point, false)?;
                let (buttons, modifiers) = self
                    .windows
                    .get(&window_id)
                    .map(|window| (window.pointer.buttons, window.pointer.modifiers))
                    .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
                self.process_event(
                    event_loop,
                    window_id,
                    Event::Pointer(PointerEvent {
                        pointer_id: 1,
                        kind: PointerEventKind::Scroll,
                        position: target_point,
                        delta: Vector::ZERO,
                        scroll_delta: Some(ScrollDelta::Pixels(*delta)),
                        button: None,
                        buttons,
                        modifiers,
                        pointer_kind: PointerKind::Mouse,
                        is_primary: true,
                    }),
                )
            }
        }
    }

    fn inject_pointer_move(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        position: Point,
        emit_enter: bool,
    ) -> Result<()> {
        let (previous, buttons, modifiers) = {
            let window = self
                .windows
                .get(&window_id)
                .ok_or_else(|| Error::new(format!("missing window {}", window_id.get())))?;
            (
                window.pointer.position,
                window.pointer.buttons,
                window.pointer.modifiers,
            )
        };

        if emit_enter {
            self.process_event(
                event_loop,
                window_id,
                Event::Pointer(PointerEvent {
                    pointer_id: 1,
                    kind: PointerEventKind::Enter,
                    position,
                    delta: Vector::ZERO,
                    scroll_delta: None,
                    button: None,
                    buttons,
                    modifiers,
                    pointer_kind: PointerKind::Mouse,
                    is_primary: true,
                }),
            )?;
        }

        if let Some(window) = self.windows.get_mut(&window_id) {
            window.pointer.position = position;
        }

        self.process_event(
            event_loop,
            window_id,
            Event::Pointer(PointerEvent {
                pointer_id: 1,
                kind: PointerEventKind::Move,
                position,
                delta: Vector::new(position.x - previous.x, position.y - previous.y),
                scroll_delta: None,
                button: None,
                buttons,
                modifiers,
                pointer_kind: PointerKind::Mouse,
                is_primary: true,
            }),
        )
    }
}

/// Background-thread signal that wakes the desktop event loop (carried as a winit user event).
#[derive(Debug, Clone, Copy)]
pub struct WakeSignal;

/// A cheap, cloneable, `Send` handle that wakes the running desktop UI from any thread.
/// Pending [`wake`](Self::wake) calls are coalesced into one event-loop signal. This is a
/// scheduler primitive: it does not synthesize or route a widget event.
#[derive(Clone)]
pub struct Waker {
    proxy: EventLoopProxy<DesktopUserEvent>,
    pending: Arc<AtomicBool>,
    kind: WakeKind,
}

#[derive(Debug, Clone, Copy)]
enum WakeKind {
    External,
    Reactive,
}

impl Waker {
    fn new(
        proxy: EventLoopProxy<DesktopUserEvent>,
        pending: Arc<AtomicBool>,
        kind: WakeKind,
    ) -> Self {
        Self {
            proxy,
            pending,
            kind,
        }
    }

    pub fn wake(&self) {
        if self
            .pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let event = match self.kind {
            WakeKind::External => DesktopUserEvent::ExternalWake(WakeSignal),
            WakeKind::Reactive => DesktopUserEvent::ReactiveWake(WakeSignal),
        };
        if self.proxy.send_event(event).is_err() {
            self.pending.store(false, Ordering::Release);
        }
    }
}

impl ApplicationHandler<DesktopUserEvent> for DesktopApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        crate::motion_preference::sync_system_motion_preference();
        if self.host_lifecycle.resume()
            && let Err(error) = self.restore_window_surfaces(event_loop)
        {
            self.handle_error(event_loop, error);
            return;
        }
        if let Err(error) = self.drive_runtime(event_loop) {
            self.handle_error(event_loop, error);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(on_exit) = self.on_exit.take() {
            on_exit(self.last_error.take().map_or(Ok(()), Err));
        }
    }

    fn memory_warning(&mut self, _event_loop: &ActiveEventLoop) {
        // Everything the renderer frees here is rebuilt by the next frame.
        self.renderer.trim_memory(MemoryTrimLevel::Critical);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.suspend_window_surfaces() {
            self.handle_error(event_loop, error);
            return;
        }
        event_loop.set_control_flow(ControlFlow::Wait);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: DesktopUserEvent) {
        match event {
            #[cfg(target_os = "linux")]
            DesktopUserEvent::FileDrag(request) => {
                request.dispatch(self);
                if let Err(error) = self.drive_runtime(event_loop) {
                    self.handle_error(event_loop, error);
                }
            }
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            DesktopUserEvent::FileDragUpdated => {
                if let Err(error) = self.drive_runtime(event_loop) {
                    self.handle_error(event_loop, error);
                }
            }
            DesktopUserEvent::ExternalWake(_signal) => {
                self.external_wake_pending.store(false, Ordering::Release);
                // Scheduler wakes and typed commands are processed outside the
                // widget event tree. No synthetic root event is created.
                self.runtime.process_commands();
                if let Err(error) = self.drive_runtime(event_loop) {
                    self.handle_error(event_loop, error);
                }
            }
            DesktopUserEvent::ReactiveWake(_signal) => {
                self.reactive_wake_pending.store(false, Ordering::Release);
                self.runtime.process_reactive_updates();
                if let Err(error) = self.drive_runtime(event_loop) {
                    self.handle_error(event_loop, error);
                }
            }
            #[cfg(target_os = "windows")]
            DesktopUserEvent::AccessKit(event) => {
                if let Err(error) = self.handle_accesskit_event(event_loop, event) {
                    self.handle_error(event_loop, error);
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: HostWindowId,
        event: WinitWindowEvent,
    ) {
        #[cfg(target_os = "windows")]
        if matches!(event, WinitWindowEvent::Destroyed) && self.closing_windows.remove(&window_id) {
            self.exit_if_windows_closed(event_loop);
            return;
        }
        if !self.host_lifecycle.is_resumed() {
            return;
        }
        if let Err(error) = self.handle_window_event(event_loop, window_id, event) {
            self.handle_error(event_loop, error);
        }
    }

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if !self.host_lifecycle.is_resumed() {
            return;
        }
        if let Err(error) = self.handle_device_event(event_loop, event) {
            self.handle_error(event_loop, error);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.drive_runtime(event_loop) {
            self.handle_error(event_loop, error);
        }
    }
}

/// The monitor's refresh period in seconds, when the platform reports it.
fn monitor_refresh_interval(monitor: Option<&MonitorHandle>) -> Option<f64> {
    monitor
        .and_then(|monitor| monitor.refresh_rate_millihertz())
        .filter(|millihertz| *millihertz > 0)
        .map(|millihertz| 1000.0 / f64::from(millihertz))
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct WindowState {
    // Unregister before releasing the native window.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    _file_drop: Option<file_drag::Registration>,
    id: WindowId,
    title: String,
    display_capabilities_dirty: bool,
    awaiting_performance_bootstrap: bool,
    redraw_requested: bool,
    redraw_requested_at_ms: Option<f64>,
    frame_index: u64,
    pending_event_time_ms: f64,
    last_non_redraw_event_at_ms: Option<f64>,
    semantics: Option<Arc<Vec<sui_core::SemanticsNode>>>,
    #[cfg(target_os = "windows")]
    accesskit_adapter: AccessKitAdapter,
    #[cfg(target_os = "windows")]
    accesskit_snapshot: AccessKitSnapshot,
    pointer: PointerState,
    focused: bool,
    occluded: bool,
    applied_cursor_grab: CursorGrabMode,
    applied_cursor_icon: CursorIcon,
    applied_cursor_revision: u64,
    touch_points: HashMap<u64, Point>,
    android_back_down_seen: bool,
    /// The surface size when the window was suspended, to tell on resume
    /// whether layout must change or the retained frame can simply be shown.
    suspended_size: Option<PhysicalSize<u32>>,
    /// A new surface has no contents, so the next frame must be presented
    /// even when nothing in the window changed.
    present_pending: bool,
    ime_allowed: bool,
    preedit_active: bool,
    scale_factor: f64,
    monitor: Option<MonitorHandle>,
    /// The monitor's refresh period, when the platform reports it.
    refresh_interval: Option<f64>,
    cadence: FrameCadence,
    frame_pacing: FramePacing,
    window: Arc<Window>,
}

impl WindowState {
    fn apply_logical_output(
        &mut self,
        title: &str,
        nodes: &Arc<Vec<sui_core::SemanticsNode>>,
        ime_composition_rect: Option<sui_core::Rect>,
    ) {
        if self.title != title {
            title.clone_into(&mut self.title);
            self.window.set_title(title);
        }
        #[cfg(target_os = "windows")]
        {
            let mut active = false;
            self.accesskit_adapter.update_if_active(|| {
                active = true;
                let previous = self.semantics.as_deref().map_or(&[][..], Vec::as_slice);
                self.accesskit_snapshot
                    .advance(self.id, self.scale_factor, title, previous, nodes)
            });
            self.accesskit_snapshot.synchronized = active;
        }
        self.semantics = Some(Arc::clone(nodes));
        apply_ime_composition_rect(
            self.window.as_ref(),
            &mut self.ime_allowed,
            ime_composition_rect,
        );
    }

    fn update_monitor(&mut self) {
        // A move or resize can cross displays without a DPI change. Looking
        // up the current Windows monitor is cheap; querying its mode is not.
        let monitor = self.window.current_monitor();
        if monitor != self.monitor {
            self.refresh_interval = monitor_refresh_interval(monitor.as_ref());
            self.monitor = monitor;
            self.display_capabilities_dirty = true;
            self.present_pending = true;
        }
    }

    fn snapshot(&self) -> PlatformWindow {
        PlatformWindow {
            id: self.id,
            title: self.title.clone(),
            accessibility: self
                .semantics
                .as_deref()
                .map(|nodes| AccessibilitySnapshot::new(self.id, nodes.clone())),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PointerState {
    position: Point,
    buttons: PointerButtons,
    modifiers: Modifiers,
}

impl Default for PointerState {
    fn default() -> Self {
        Self {
            position: Point::ZERO,
            buttons: PointerButtons::NONE,
            modifiers: Modifiers::NONE,
        }
    }
}

fn apply_host_cursor_grab(window: &Window, requested: CursorGrabMode) -> CursorGrabMode {
    apply_cursor_grab_with(requested, |mode| window.set_cursor_grab(mode))
}

fn apply_cursor_grab_with<E>(
    requested: CursorGrabMode,
    mut set_mode: impl FnMut(WinitCursorGrabMode) -> std::result::Result<(), E>,
) -> CursorGrabMode {
    match requested {
        CursorGrabMode::None => {
            let _ = set_mode(WinitCursorGrabMode::None);
            CursorGrabMode::None
        }
        CursorGrabMode::Confined => {
            if set_mode(WinitCursorGrabMode::Confined).is_ok() {
                CursorGrabMode::Confined
            } else {
                let _ = set_mode(WinitCursorGrabMode::None);
                CursorGrabMode::None
            }
        }
        CursorGrabMode::Locked => {
            if set_mode(WinitCursorGrabMode::Locked).is_ok() {
                CursorGrabMode::Locked
            } else if set_mode(WinitCursorGrabMode::Confined).is_ok() {
                CursorGrabMode::Confined
            } else {
                let _ = set_mode(WinitCursorGrabMode::None);
                CursorGrabMode::None
            }
        }
    }
}

fn release_host_cursor(window: &mut WindowState) {
    let _ = window.window.set_cursor_grab(WinitCursorGrabMode::None);
    window.window.set_cursor_visible(true);
    window.applied_cursor_grab = CursorGrabMode::None;
}

/// The host's cursor for a shape. Each one has a counterpart of the same
/// name, and the platform substitutes the nearest shape it has.
fn host_cursor_icon(icon: CursorIcon) -> WinitCursorIcon {
    match icon {
        CursorIcon::Default => WinitCursorIcon::Default,
        CursorIcon::ContextMenu => WinitCursorIcon::ContextMenu,
        CursorIcon::Help => WinitCursorIcon::Help,
        CursorIcon::Pointer => WinitCursorIcon::Pointer,
        CursorIcon::Progress => WinitCursorIcon::Progress,
        CursorIcon::Wait => WinitCursorIcon::Wait,
        CursorIcon::Cell => WinitCursorIcon::Cell,
        CursorIcon::Crosshair => WinitCursorIcon::Crosshair,
        CursorIcon::Text => WinitCursorIcon::Text,
        CursorIcon::VerticalText => WinitCursorIcon::VerticalText,
        CursorIcon::Alias => WinitCursorIcon::Alias,
        CursorIcon::Copy => WinitCursorIcon::Copy,
        CursorIcon::Move => WinitCursorIcon::Move,
        CursorIcon::NoDrop => WinitCursorIcon::NoDrop,
        CursorIcon::NotAllowed => WinitCursorIcon::NotAllowed,
        CursorIcon::Grab => WinitCursorIcon::Grab,
        CursorIcon::Grabbing => WinitCursorIcon::Grabbing,
        CursorIcon::EResize => WinitCursorIcon::EResize,
        CursorIcon::NResize => WinitCursorIcon::NResize,
        CursorIcon::NeResize => WinitCursorIcon::NeResize,
        CursorIcon::NwResize => WinitCursorIcon::NwResize,
        CursorIcon::SResize => WinitCursorIcon::SResize,
        CursorIcon::SeResize => WinitCursorIcon::SeResize,
        CursorIcon::SwResize => WinitCursorIcon::SwResize,
        CursorIcon::WResize => WinitCursorIcon::WResize,
        CursorIcon::EwResize => WinitCursorIcon::EwResize,
        CursorIcon::NsResize => WinitCursorIcon::NsResize,
        CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
        CursorIcon::ColResize => WinitCursorIcon::ColResize,
        CursorIcon::RowResize => WinitCursorIcon::RowResize,
        CursorIcon::AllScroll => WinitCursorIcon::AllScroll,
        CursorIcon::ZoomIn => WinitCursorIcon::ZoomIn,
        CursorIcon::ZoomOut => WinitCursorIcon::ZoomOut,
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn safe_initial_window_placement(
    requested_size: Size,
    requested_position: Option<Point>,
    monitors: &[MonitorHandle],
) -> (Size, Option<Point>) {
    let mut size = if requested_size.width.is_finite()
        && requested_size.height.is_finite()
        && requested_size.width > 0.0
        && requested_size.height > 0.0
    {
        requested_size
    } else {
        DesktopPlatform::DEFAULT_WINDOW_SIZE
    };
    size.width = size.width.clamp(320.0, 8_192.0);
    size.height = size.height.clamp(240.0, 8_192.0);

    let requested_position = requested_position.filter(|position| {
        position.x.is_finite()
            && position.y.is_finite()
            && position.x.abs() <= 1_000_000.0
            && position.y.abs() <= 1_000_000.0
    });
    let mut best = None;
    for monitor in monitors {
        let origin = monitor.position();
        let extent = monitor.size();
        let scale = monitor.scale_factor().max(1.0);
        let physical_width = f64::from(size.width) * scale;
        let physical_height = f64::from(size.height) * scale;
        let intersection = requested_position.map_or(0.0, |position| {
            let left = f64::from(position.x).max(f64::from(origin.x));
            let top = f64::from(position.y).max(f64::from(origin.y));
            let right = (f64::from(position.x) + physical_width)
                .min(f64::from(origin.x) + f64::from(extent.width));
            let bottom = (f64::from(position.y) + physical_height)
                .min(f64::from(origin.y) + f64::from(extent.height));
            (right - left).max(0.0) * (bottom - top).max(0.0)
        });
        if best
            .as_ref()
            .is_none_or(|(_, best_intersection): &(&MonitorHandle, f64)| {
                intersection > *best_intersection
            })
        {
            best = Some((monitor, intersection));
        }
    }

    let Some((monitor, intersection)) = best else {
        return (size, None);
    };
    let scale = monitor.scale_factor().max(1.0);
    let monitor_size = monitor.size();
    size.width = size
        .width
        .min((f64::from(monitor_size.width) / scale).max(320.0) as f32);
    size.height = size
        .height
        .min((f64::from(monitor_size.height) / scale).max(240.0) as f32);

    let Some(position) = requested_position else {
        return (size, None);
    };
    let visible_threshold = 96.0 * 48.0;
    if intersection < visible_threshold {
        return (size, None);
    }
    let origin = monitor.position();
    let physical_width = f64::from(size.width) * scale;
    let minimum_x = f64::from(origin.x) - physical_width + 96.0;
    let maximum_x = f64::from(origin.x) + f64::from(monitor_size.width) - 96.0;
    let minimum_y = f64::from(origin.y);
    let maximum_y = f64::from(origin.y) + f64::from(monitor_size.height) - 48.0;
    let x = f64::from(position.x).clamp(minimum_x, maximum_x);
    let y = f64::from(position.y).clamp(minimum_y, maximum_y);
    (size, Some(Point::new(x as f32, y as f32)))
}

fn window_logical_size(_window: &Window, size: PhysicalSize<u32>, scale_factor: f64) -> Size {
    #[cfg(target_arch = "wasm32")]
    if scale_factor != 1.0
        && let Some(canvas) = _window.canvas()
    {
        return web_canvas_viewport(
            size,
            (canvas.client_width(), canvas.client_height()),
            scale_factor,
        );
    }
    physical_size_to_logical_size(size, scale_factor)
}

// Some browser resize observers report the CSS box in the device-pixel
// field, notably under Chromium device emulation. Dividing that size by
// the pixel ratio again would shrink layout while pointers use CSS points.
// Preserve genuine physical sizes, including a fractional CSS box rounded
// to physical pixels, and avoid querying layout on pointer events.
#[cfg(any(test, target_arch = "wasm32"))]
fn web_canvas_viewport(reported: PhysicalSize<u32>, client: (i32, i32), scale_factor: f64) -> Size {
    let (width, height) = client;
    if width > 0
        && height > 0
        && reported.width == width as u32
        && reported.height == height as u32
        && ((f64::from(width) * (scale_factor - 1.)).abs() > 1.
            || (f64::from(height) * (scale_factor - 1.)).abs() > 1.)
    {
        return Size::new(width as f32, height as f32);
    }
    physical_size_to_logical_size(reported, scale_factor)
}

fn physical_size_to_logical_size(size: PhysicalSize<u32>, scale_factor: f64) -> Size {
    let logical = size.to_logical::<f32>(scale_factor);
    Size::new(logical.width, logical.height)
}

fn physical_position_to_logical_point(position: PhysicalPosition<f64>, scale_factor: f64) -> Point {
    let logical = position.to_logical::<f32>(scale_factor);
    Point::new(logical.x, logical.y)
}

fn physical_position_to_logical_vector(
    position: PhysicalPosition<f64>,
    scale_factor: f64,
) -> Vector {
    let logical = position.to_logical::<f32>(scale_factor);
    Vector::new(logical.x, logical.y)
}

fn raw_mouse_motion_to_vector(delta: (f64, f64)) -> Vector {
    Vector::new(delta.0 as f32, delta.1 as f32)
}

fn apply_ime_composition_rect(
    window: &Window,
    ime_allowed: &mut bool,
    rect: Option<sui_core::Rect>,
) {
    let cursor_area = rect.and_then(|rect| sanitize_ime_cursor_area(rect, window.scale_factor()));
    let next_ime_allowed = cursor_area.is_some();
    if next_ime_allowed != *ime_allowed {
        window.set_ime_allowed(next_ime_allowed);
        *ime_allowed = next_ime_allowed;
    }

    if let Some((position, size)) = cursor_area {
        window.set_ime_cursor_area(position, size);
    }
}

fn sanitize_ime_cursor_area(
    rect: sui_core::Rect,
    scale_factor: f64,
) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    if !rect.x().is_finite()
        || !rect.y().is_finite()
        || !rect.width().is_finite()
        || !rect.height().is_finite()
    {
        return None;
    }

    let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let position = LogicalPosition::new(rect.x() as f64, rect.y() as f64);
    let size = LogicalSize::new(rect.width().max(1.0) as f64, rect.height().max(1.0) as f64);
    let PhysicalPosition { x, y } = position.to_physical::<i32>(scale_factor);
    let PhysicalSize { width, height } = size.to_physical::<i32>(scale_factor);
    let x = x.min(i32::MAX - 1);
    let y = y.min(i32::MAX - 1);
    let max_width = ((i32::MAX as i64) - (x as i64)).clamp(1, i32::MAX as i64) as i32;
    let max_height = ((i32::MAX as i64) - (y as i64)).clamp(1, i32::MAX as i64) as i32;
    let width = width.clamp(1, max_width) as u32;
    let height = height.clamp(1, max_height) as u32;

    Some((
        PhysicalPosition::new(x, y),
        PhysicalSize::new(width, height),
    ))
}

fn modifiers_state_to_modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        meta: state.super_key(),
    }
}

fn map_mouse_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Primary),
        MouseButton::Right => Some(PointerButton::Secondary),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back => Some(PointerButton::Back),
        MouseButton::Forward => Some(PointerButton::Forward),
        MouseButton::Other(value) => Some(PointerButton::Other(value)),
    }
}

fn remove_pointer_button(buttons: PointerButtons, removed: PointerButton) -> PointerButtons {
    let mut next = PointerButtons::NONE;

    for button in [
        PointerButton::Primary,
        PointerButton::Secondary,
        PointerButton::Middle,
        PointerButton::Back,
        PointerButton::Forward,
    ] {
        if button != removed && buttons.contains(button) {
            next.insert(button);
        }
    }

    next
}

/// Free heap that a web frame makes sure of before it starts.
#[cfg(target_arch = "wasm32")]
const HEAP_HEADROOM_BYTES: usize = 1024 * 1024;

/// Makes the allocator hold [`HEAP_HEADROOM_BYTES`] of free memory in one
/// piece. The allocator grows a WebAssembly memory by the 64 KiB page it is
/// short of, and each growth costs the browser about as much whatever its
/// size, so a frame that needs a megabyte more would otherwise pay for
/// sixteen of them. Asking for the piece and giving it straight back grows
/// the memory once, by all of it, and only when there is no such piece.
#[cfg(target_arch = "wasm32")]
fn reserve_heap_headroom() {
    let mut headroom = Vec::<u8>::new();
    // A memory that cannot grow any further leaves the frame what it has.
    let _ = headroom.try_reserve_exact(HEAP_HEADROOM_BYTES);
    // Without this the compiler removes an allocation that nothing reads.
    std::hint::black_box(&headroom);
}

#[cfg(any(target_arch = "wasm32", test))]
fn web_click_semantics_action(
    node: &sui_core::SemanticsNode,
) -> Option<sui_core::SemanticsActionRequest> {
    use sui_core::{SemanticsAction, SemanticsActionRequest};

    if node.actions.contains(&SemanticsAction::Activate) {
        Some(SemanticsActionRequest::Activate)
    } else if node.state.expanded == Some(false) && node.actions.contains(&SemanticsAction::Expand)
    {
        Some(SemanticsActionRequest::Expand)
    } else if node.state.expanded == Some(true) && node.actions.contains(&SemanticsAction::Collapse)
    {
        Some(SemanticsActionRequest::Collapse)
    } else if node.role != sui_core::SemanticsRole::TextInput
        && node.actions.contains(&SemanticsAction::Copy)
    {
        Some(SemanticsActionRequest::Copy)
    } else {
        None
    }
}

#[cfg(target_arch = "wasm32")]
fn center(bounds: sui_core::Rect) -> Point {
    Point::new(
        bounds.x() + (bounds.width() * 0.5),
        bounds.y() + (bounds.height() * 0.5),
    )
}

fn logical_key_to_string(key: &Key) -> String {
    match key {
        Key::Character(text) => text.to_string(),
        Key::Named(named) => named_key_to_string(*named),
        _ => format!("{key:?}"),
    }
}

fn normalize_android_back_event(
    key: &Key,
    state: ElementState,
    repeat: bool,
    down_seen: &mut bool,
) -> (ElementState, bool) {
    if !matches!(key, Key::Named(NamedKey::BrowserBack)) {
        return (state, false);
    }

    match state {
        ElementState::Pressed => {
            if !repeat {
                *down_seen = true;
            }
            (state, !repeat)
        }
        ElementState::Released if std::mem::take(down_seen) => (state, false),
        // Android's input queue lets the active IME pre-dispatch Back. Some IMEs consume
        // the Down edge and return only Up to the app, so normalize that release-only
        // sequence into the single activation expected by the runtime and window host.
        ElementState::Released => (ElementState::Pressed, !repeat),
    }
}

fn named_key_to_string(key: NamedKey) -> String {
    match key {
        NamedKey::Enter => "Enter".to_string(),
        NamedKey::Space => " ".to_string(),
        NamedKey::Tab => "Tab".to_string(),
        NamedKey::Escape => "Escape".to_string(),
        NamedKey::ArrowDown => "ArrowDown".to_string(),
        NamedKey::ArrowLeft => "ArrowLeft".to_string(),
        NamedKey::ArrowRight => "ArrowRight".to_string(),
        NamedKey::ArrowUp => "ArrowUp".to_string(),
        _ => format!("{key:?}"),
    }
}

fn physical_key_to_string(key: &PhysicalKey) -> String {
    match key {
        PhysicalKey::Code(code) => format!("{code:?}"),
        PhysicalKey::Unidentified(native_key) => format!("{native_key:?}"),
    }
}

fn map_ime_event(event: Ime, preedit_active: &mut bool) -> [Option<ImeEvent>; 2] {
    // X11 can enable the input method on focus and then deliver ordinary
    // keystrokes. Starting a composition then would suppress those keys.
    match event {
        Ime::Enabled => [None, None],
        Ime::Preedit(text, cursor_range) if !text.is_empty() => {
            let start = (!*preedit_active).then_some(ImeEvent::CompositionStart);
            *preedit_active = true;
            let update = ImeEvent::CompositionUpdate {
                text,
                cursor_range: cursor_range.map(|(start, end)| start..end),
            };
            [start, Some(update)]
        }
        // winit clears preedit with an empty string, including before
        // a commit. A cancellation may have no subsequent commit at all.
        Ime::Preedit(..) | Ime::Disabled => [
            std::mem::take(preedit_active).then_some(ImeEvent::CompositionEnd),
            None,
        ],
        Ime::Commit(text) => {
            *preedit_active = false;
            [Some(ImeEvent::CompositionCommit { text }), None]
        }
    }
}

fn map_external_file_window_event(event: &WinitWindowEvent) -> Option<WindowEvent> {
    match event {
        WinitWindowEvent::HoveredFile(path) => Some(WindowEvent::ExternalFileHovered(path.clone())),
        WinitWindowEvent::HoveredFileCancelled => Some(WindowEvent::ExternalFileHoverCancelled),
        WinitWindowEvent::DroppedFile(path) => Some(WindowEvent::ExternalFileDropped(path.clone())),
        _ => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn window_icon_to_winit_icon(icon: &RuntimeWindowIcon) -> Result<WinitIcon> {
    match icon {
        RuntimeWindowIcon::Svg { data } => svg_window_icon_to_winit_icon(data),
        RuntimeWindowIcon::Rgba8 {
            width,
            height,
            data,
        } => WinitIcon::from_rgba(data.to_vec(), *width, *height).map_err(map_icon_error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn svg_window_icon_to_winit_icon(svg: &[u8]) -> Result<WinitIcon> {
    let (width, height, rgba) = rasterize_svg_window_icon_rgba8(svg, DEFAULT_WINDOW_ICON_SIZE)?;
    WinitIcon::from_rgba(rgba, width, height).map_err(map_icon_error)
}

#[cfg(not(target_arch = "wasm32"))]
fn rasterize_svg_window_icon_rgba8(svg: &[u8], size: u32) -> Result<(u32, u32, Vec<u8>)> {
    if size == 0 {
        return Err(Error::new("window icon bitmap size must be non-zero"));
    }
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg, &options, &resvg::usvg::Resolvers::default())
        .map_err(|error| Error::new(format!("failed to parse window icon SVG: {error}")))?;
    let source_size = tree.size();
    let scale = (size as f32 / source_size.width()).min(size as f32 / source_size.height());
    let offset_x = (size as f32 - source_size.width() * scale) * 0.5;
    let offset_y = (size as f32 - source_size.height() * scale) * 0.5;
    let transform =
        resvg::tiny_skia::Transform::from_translate(offset_x, offset_y).pre_scale(scale, scale);

    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)
        .ok_or_else(|| Error::new("failed to allocate window icon bitmap"))?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }

    Ok((size, size, rgba))
}

#[cfg(not(target_arch = "wasm32"))]
fn map_icon_error(error: winit::window::BadIcon) -> Error {
    Error::new(format!("failed to create window icon: {error}"))
}

#[cfg(target_arch = "wasm32")]
fn install_web_favicon(icon: Option<&RuntimeWindowIcon>) -> Result<()> {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return Ok(());
    };
    let Some(head) = document.head() else {
        return Ok(());
    };

    remove_web_icon_link(&document, WEB_LEGACY_FAVICON_ID);
    let Some(RuntimeWindowIcon::Svg { data }) = icon else {
        remove_web_icon_links(&document);
        return Ok(());
    };

    let svg_url = svg_favicon_data_url(data);
    install_web_icon_link(
        &document,
        &head,
        WEB_SVG_FAVICON_ID,
        "icon",
        "image/svg+xml",
        "any",
        &svg_url,
    )?;
    install_web_png_icon(
        &document,
        &head,
        data,
        WEB_PNG_FAVICON_ID,
        "icon",
        "64x64",
        64,
    );
    install_web_png_icon(
        &document,
        &head,
        data,
        WEB_APPLE_TOUCH_ICON_ID,
        "apple-touch-icon",
        "180x180",
        180,
    );
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn install_web_icon_link(
    document: &web_sys::Document,
    head: &web_sys::HtmlHeadElement,
    id: &str,
    rel: &str,
    mime_type: &str,
    sizes: &str,
    href: &str,
) -> Result<()> {
    let link = if let Some(link) = document.get_element_by_id(id) {
        link
    } else {
        let link = document
            .create_element("link")
            .map_err(|_| Error::new("failed to create web icon link element"))?;
        link.set_attribute("id", id)
            .map_err(|_| Error::new("failed to configure web icon id"))?;
        head.append_child(&link)
            .map_err(|_| Error::new("failed to attach web icon link"))?;
        link
    };

    link.set_attribute("rel", rel)
        .map_err(|_| Error::new("failed to configure web icon rel"))?;
    link.set_attribute("type", mime_type)
        .map_err(|_| Error::new("failed to configure web icon type"))?;
    if sizes.is_empty() {
        link.remove_attribute("sizes")
            .map_err(|_| Error::new("failed to clear web icon sizes"))?;
    } else {
        link.set_attribute("sizes", sizes)
            .map_err(|_| Error::new("failed to configure web icon sizes"))?;
    }
    link.set_attribute("href", href)
        .map_err(|_| Error::new("failed to configure web icon href"))
}

#[cfg(target_arch = "wasm32")]
fn remove_web_icon_links(document: &web_sys::Document) {
    remove_web_icon_link(document, WEB_SVG_FAVICON_ID);
    remove_web_icon_link(document, WEB_PNG_FAVICON_ID);
    remove_web_icon_link(document, WEB_APPLE_TOUCH_ICON_ID);
}

#[cfg(target_arch = "wasm32")]
fn remove_web_icon_link(document: &web_sys::Document, id: &str) {
    let Some(link) = document.get_element_by_id(id) else {
        return;
    };
    let Some(parent) = link.parent_node() else {
        return;
    };
    let _ = parent.remove_child(&link);
}

#[cfg(target_arch = "wasm32")]
fn svg_favicon_data_url(svg: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let mut url = String::from("data:image/svg+xml;charset=utf-8,");
    for byte in svg {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                url.push(*byte as char)
            }
            byte => {
                url.push('%');
                url.push(HEX[(byte >> 4) as usize] as char);
                url.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    url
}

#[cfg(target_arch = "wasm32")]
fn install_web_png_icon(
    document: &web_sys::Document,
    head: &web_sys::HtmlHeadElement,
    svg: &[u8],
    link_id: &str,
    rel: &str,
    sizes: &str,
    size: u32,
) {
    use wasm_bindgen::closure::Closure;

    let Ok(canvas_element) = document.create_element("canvas") else {
        return;
    };
    let Ok(canvas) = canvas_element.dyn_into::<web_sys::HtmlCanvasElement>() else {
        return;
    };
    canvas.set_width(size);
    canvas.set_height(size);

    let Ok(Some(context)) = canvas.get_context("2d") else {
        return;
    };
    let Ok(context) = context.dyn_into::<web_sys::CanvasRenderingContext2d>() else {
        return;
    };
    let Ok(image) = web_sys::HtmlImageElement::new() else {
        return;
    };

    let svg_url = svg_favicon_data_url(svg);
    let document = document.clone();
    let head = head.clone();
    let link_id = link_id.to_string();
    let rel = rel.to_string();
    let sizes = sizes.to_string();
    let image_for_load = image.clone();
    let onload = Closure::<dyn FnMut()>::new(move || {
        let size = size as f64;
        context.clear_rect(0.0, 0.0, size, size);
        if context
            .draw_image_with_html_image_element_and_dw_and_dh(&image_for_load, 0.0, 0.0, size, size)
            .is_ok()
            && let Ok(png_url) = canvas.to_data_url_with_type("image/png")
        {
            let _ = install_web_icon_link(
                &document,
                &head,
                &link_id,
                &rel,
                "image/png",
                &sizes,
                &png_url,
            );
        }
    });

    image.set_onload(Some(onload.as_ref().unchecked_ref()));
    image.set_src(&svg_url);
    onload.forget();
}

/// Hand the browser an error that ended an app nobody is waiting on, as a
/// rejected promise with no handler. The browser logs it as an uncaught
/// error and reports it to the page in an `unhandledrejection` event, so
/// the page can show that the app failed to start.
#[cfg(target_arch = "wasm32")]
fn report_unhandled_web_error(error: &Error) {
    let _ = js_sys::Promise::reject(&js_sys::Error::new(&error.to_string()));
}

fn map_event_loop_error(error: EventLoopError) -> Error {
    Error::new(format!("winit event loop error: {error}"))
}

fn map_os_error(error: OsError) -> Error {
    Error::new(format!("failed to create desktop window: {error}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        HostLifecycle, apply_cursor_grab_with, map_external_file_window_event,
        normalize_android_back_event, physical_position_to_logical_point,
        physical_position_to_logical_vector, physical_size_to_logical_size,
        rasterize_svg_window_icon_rgba8, raw_mouse_motion_to_vector, sanitize_ime_cursor_area,
        web_click_semantics_action, window_icon_to_winit_icon,
    };
    use sui_core::{
        CursorGrabMode, Rect, SemanticsAction, SemanticsActionRequest, SemanticsNode,
        SemanticsRole, WindowEvent,
    };
    use sui_runtime::WindowIcon;
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    use winit::{
        event::{ElementState, WindowEvent as WinitWindowEvent},
        keyboard::{Key, NamedKey},
        window::CursorGrabMode as WinitCursorGrabMode,
    };

    #[test]
    fn host_lifecycle_waits_for_resume_and_handles_redundant_callbacks() {
        let mut lifecycle = HostLifecycle::default();

        assert!(!lifecycle.is_resumed());
        assert!(!lifecycle.suspend());
        assert!(lifecycle.resume());
        assert!(lifecycle.is_resumed());
        assert!(!lifecycle.resume());
        assert!(lifecycle.suspend());
        assert!(!lifecycle.is_resumed());
        assert!(!lifecycle.suspend());
        assert!(lifecycle.resume());
    }

    #[test]
    fn locked_cursor_grab_falls_back_to_confined_then_releases() {
        let mut attempts = Vec::new();
        let applied = apply_cursor_grab_with(CursorGrabMode::Locked, |mode| {
            attempts.push(mode);
            match mode {
                WinitCursorGrabMode::Locked => Err(()),
                WinitCursorGrabMode::Confined => Ok(()),
                WinitCursorGrabMode::None => Ok(()),
            }
        });
        assert_eq!(applied, CursorGrabMode::Confined);
        assert_eq!(
            attempts,
            [WinitCursorGrabMode::Locked, WinitCursorGrabMode::Confined]
        );

        attempts.clear();
        let applied = apply_cursor_grab_with(CursorGrabMode::Locked, |mode| {
            attempts.push(mode);
            (mode == WinitCursorGrabMode::None).then_some(()).ok_or(())
        });
        assert_eq!(applied, CursorGrabMode::None);
        assert_eq!(
            attempts,
            [
                WinitCursorGrabMode::Locked,
                WinitCursorGrabMode::Confined,
                WinitCursorGrabMode::None
            ]
        );
    }

    #[test]
    fn converts_physical_size_to_logical_size() {
        let size = physical_size_to_logical_size(PhysicalSize::new(640, 360), 2.0);

        assert_eq!(size.width, 320.0);
        assert_eq!(size.height, 180.0);
    }

    #[test]
    fn canvas_coordinates_use_the_pixel_ratio_once() {
        let css = (412, 869);
        let reported = PhysicalSize::new(412, 869);
        let browser = super::web_canvas_viewport(reported, css, 2.625);
        assert_eq!((browser.width, browser.height), (412., 869.));
        for (size, client, scale) in [
            (PhysicalSize::new(1082, 2281), css, 2.625),
            (PhysicalSize::new(824, 1738), css, 2.),
            (reported, css, 1.),
            (reported, (0, 0), 2.),
            (PhysicalSize::new(0, 0), css, 2.),
        ] {
            assert_eq!(
                super::web_canvas_viewport(size, client, scale),
                physical_size_to_logical_size(size, scale)
            );
        }
    }

    #[test]
    fn converts_physical_pointer_position_to_logical_point() {
        let point = physical_position_to_logical_point(PhysicalPosition::new(240.0, 120.0), 1.5);

        assert_eq!(point.x, 160.0);
        assert_eq!(point.y, 80.0);
    }

    #[test]
    fn converts_physical_scroll_delta_to_logical_vector() {
        let delta = physical_position_to_logical_vector(PhysicalPosition::new(90.0, 45.0), 1.5);

        assert_eq!(delta.x, 60.0);
        assert_eq!(delta.y, 30.0);
    }

    #[test]
    fn preserves_raw_mouse_motion_without_dpi_scaling() {
        let delta = raw_mouse_motion_to_vector((12.5, -7.25));

        assert_eq!(delta.x, 12.5);
        assert_eq!(delta.y, -7.25);
    }

    #[test]
    fn android_back_normalization_activates_once_for_press_and_release() {
        let browser_back = Key::Named(NamedKey::BrowserBack);
        let mut down_seen = false;

        assert_eq!(
            normalize_android_back_event(
                &browser_back,
                ElementState::Pressed,
                false,
                &mut down_seen,
            ),
            (ElementState::Pressed, true)
        );
        assert!(down_seen);
        assert_eq!(
            normalize_android_back_event(
                &browser_back,
                ElementState::Released,
                false,
                &mut down_seen,
            ),
            (ElementState::Released, false)
        );
        assert!(!down_seen);
        assert_eq!(
            normalize_android_back_event(
                &browser_back,
                ElementState::Pressed,
                true,
                &mut down_seen,
            ),
            (ElementState::Pressed, false)
        );
        assert_eq!(
            normalize_android_back_event(
                &Key::Named(NamedKey::Escape),
                ElementState::Pressed,
                false,
                &mut down_seen,
            ),
            (ElementState::Pressed, false)
        );
    }

    #[test]
    fn android_back_normalization_promotes_release_only_delivery() {
        let mut down_seen = false;
        assert_eq!(
            normalize_android_back_event(
                &Key::Named(NamedKey::BrowserBack),
                ElementState::Released,
                false,
                &mut down_seen,
            ),
            (ElementState::Pressed, true)
        );
        assert!(!down_seen);
    }

    #[test]
    fn web_click_prefers_advertised_non_geometric_semantics_actions() {
        let mut node = SemanticsNode::new(
            sui_core::WidgetId::new(7),
            SemanticsRole::Status,
            Rect::new(0.0, 0.0, 120.0, 32.0),
        );
        node.state.expanded = Some(false);
        node.actions.push(SemanticsAction::Expand);
        assert_eq!(
            web_click_semantics_action(&node),
            Some(SemanticsActionRequest::Expand)
        );

        node.state.expanded = Some(true);
        node.actions = vec![SemanticsAction::Collapse];
        assert_eq!(
            web_click_semantics_action(&node),
            Some(SemanticsActionRequest::Collapse)
        );

        node.state.expanded = None;
        node.actions = vec![SemanticsAction::Copy];
        assert_eq!(
            web_click_semantics_action(&node),
            Some(SemanticsActionRequest::Copy)
        );
    }

    #[test]
    fn enabling_ime_leaves_plain_typing_available_until_preedit_begins() {
        use super::{Ime, ImeEvent, map_ime_event};

        let mut active = false;
        let mut translate = |event| {
            map_ime_event(event, &mut active)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        };
        assert!(translate(Ime::Enabled).is_empty());
        assert!(translate(Ime::Preedit(String::new(), None)).is_empty());
        assert_eq!(
            translate(Ime::Preedit("a".into(), Some((1, 1)))),
            [
                ImeEvent::CompositionStart,
                ImeEvent::CompositionUpdate {
                    text: "a".into(),
                    cursor_range: Some(1..1),
                },
            ]
        );
        assert_eq!(
            translate(Ime::Preedit("ab".into(), None)),
            [ImeEvent::CompositionUpdate {
                text: "ab".into(),
                cursor_range: None,
            }]
        );
        assert_eq!(
            translate(Ime::Preedit(String::new(), None)),
            [ImeEvent::CompositionEnd]
        );
        assert_eq!(
            translate(Ime::Commit("啊不".into())),
            [ImeEvent::CompositionCommit {
                text: "啊不".into()
            }]
        );
        assert!(translate(Ime::Disabled).is_empty());
    }

    #[test]
    fn web_click_on_an_editor_with_copy_support_uses_the_pointer() {
        let mut editor = SemanticsNode::new(
            sui_core::WidgetId::new(7),
            SemanticsRole::TextInput,
            Rect::new(0.0, 0.0, 120.0, 32.0),
        );
        editor.actions = vec![SemanticsAction::Focus, SemanticsAction::Copy];
        assert_eq!(web_click_semantics_action(&editor), None);
    }

    #[test]
    fn maps_winit_external_file_window_events() {
        let path = PathBuf::from(r"C:\workspace\agent.json");

        assert_eq!(
            map_external_file_window_event(&WinitWindowEvent::HoveredFile(path.clone())),
            Some(WindowEvent::ExternalFileHovered(path.clone()))
        );
        assert_eq!(
            map_external_file_window_event(&WinitWindowEvent::DroppedFile(path.clone())),
            Some(WindowEvent::ExternalFileDropped(path))
        );
        assert_eq!(
            map_external_file_window_event(&WinitWindowEvent::HoveredFileCancelled),
            Some(WindowEvent::ExternalFileHoverCancelled)
        );
        assert_eq!(
            map_external_file_window_event(&WinitWindowEvent::Focused(true)),
            None
        );
    }

    #[test]
    fn sanitize_ime_cursor_area_preserves_valid_geometry() {
        let (position, size) =
            sanitize_ime_cursor_area(Rect::new(10.0, 20.0, 4.0, 6.0), 1.5).unwrap();

        assert_eq!(position, PhysicalPosition::new(15, 30));
        assert_eq!(size, PhysicalSize::new(6, 9));
    }

    #[test]
    fn sanitize_ime_cursor_area_clamps_overflowing_geometry() {
        let (position, size) =
            sanitize_ime_cursor_area(Rect::new(f32::MAX, f32::MAX, f32::MAX, f32::MAX), 1.0)
                .unwrap();

        assert_eq!(position, PhysicalPosition::new(i32::MAX - 1, i32::MAX - 1));
        assert_eq!(size, PhysicalSize::new(1, 1));
    }

    #[test]
    fn sanitize_ime_cursor_area_rejects_non_finite_geometry() {
        assert!(sanitize_ime_cursor_area(Rect::new(f32::NAN, 0.0, 10.0, 10.0), 1.0).is_none());
        assert!(sanitize_ime_cursor_area(Rect::new(0.0, 0.0, f32::INFINITY, 10.0), 1.0).is_none());
    }

    #[test]
    fn default_svg_window_icon_rasterizes_to_winit_icon() {
        assert!(window_icon_to_winit_icon(&WindowIcon::sui()).is_ok());
    }

    #[test]
    fn default_svg_window_icon_rasterizes_to_bitmap() {
        let (width, height, rgba) =
            rasterize_svg_window_icon_rgba8(WindowIcon::sui().as_svg().unwrap(), 64).unwrap();

        assert_eq!((width, height), (64, 64));
        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }
}
