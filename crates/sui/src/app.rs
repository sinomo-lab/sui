use crate::{
    Application, CommandController, CommandCtx, CommandKey, EmbeddedSvgImageResource, FontHandle,
    ImageHandle, Observable, RegisteredFont, RegisteredImage, Result, Runtime, UrlPolicy, Widget,
    WindowBuilder, WindowIcon, WindowRenderOptions, WindowRenderSettings,
};

use crate::{CommandSender, CommandTarget};

#[cfg(all(target_os = "android", feature = "mobile"))]
use crate::AndroidApp;

/// User-facing SUI application builder.
///
/// `App` is the recommended entrypoint for Rust applications. It keeps the
/// public surface small while still producing the same runtime used by lower
/// level integration and debug tools. The builder is intentionally owned and
/// value-oriented: construct it on any thread, register resources up front,
/// add windows, then build or run it on the UI thread.
pub struct App {
    application: Application,
}

impl Default for App {
    fn default() -> Self {
        Self {
            application: Application::new(),
        }
    }
}

impl App {
    /// Create an empty application with SUI's built-in widget resources
    /// already registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a window to the application.
    pub fn window(mut self, window: Window) -> Self {
        self.application = self.application.window(window.into_window_builder());
        self
    }

    /// Attach an application-scoped service outside the widget tree.
    pub fn controller(mut self, controller: impl CommandController + 'static) -> Self {
        self.application = self.application.controller(controller);
        self
    }

    /// Decide which URLs `EventCtx::open_url` hands to the platform, in place
    /// of the default that opens only `http`, `https`, and `mailto` URLs. See
    /// [`UrlPolicy`].
    pub fn url_policy(mut self, policy: UrlPolicy) -> Self {
        self.application = self.application.url_policy(policy);
        self
    }

    /// Set the limits of the cache of text layouts that the application's
    /// widgets measure and paint with, in place of the defaults.
    ///
    /// The cache keeps up to 4,096 layouts and 32 MiB of them alive on its
    /// own, and up to 4 MiB of keys of layouts that widgets hold beyond
    /// that. An application that shows long documents can raise the limits
    /// here. The runtime is built with them, so they hold from the first
    /// frame on, also when the application runs its event loop with
    /// [`run`](Self::run). Start from the defaults and change what should
    /// differ:
    ///
    /// ```
    /// use sui::{App, TextLayoutCacheLimits};
    ///
    /// let mut limits = TextLayoutCacheLimits::default();
    /// limits.max_held_key_bytes = 16 * 1024 * 1024;
    /// let runtime = App::new().text_layout_cache_limits(limits).build()?;
    /// assert_eq!(runtime.text_layout_cache_limits(), limits);
    /// # Ok::<(), sui::Error>(())
    /// ```
    ///
    /// [`Runtime::text_layout_cache_limits`] reads the limits of a built
    /// runtime, and [`Runtime::set_text_layout_cache_limits`] changes them
    /// later.
    pub fn text_layout_cache_limits(mut self, limits: crate::TextLayoutCacheLimits) -> Self {
        self.application = self.application.text_layout_cache_limits(limits);
        self
    }

    /// Install the icon set widgets draw their icons from. See
    /// [`IconSet`](crate::IconSet).
    pub fn icon_set(self, set: impl crate::IconSet) -> Self {
        crate::install_icon_set(set);
        self
    }

    /// Subscribe an application-scoped typed command handler.
    pub fn on_command<T, F>(mut self, key: CommandKey<T>, handler: F) -> Self
    where
        T: Send + Sync + 'static,
        F: FnMut(&mut CommandCtx, &T) + 'static,
    {
        self.application = self.application.on_command(key, handler);
        self
    }

    /// Add a window by title and root widget.
    pub fn main_window<W>(self, title: impl Into<String>, root: W) -> Self
    where
        W: Widget + 'static,
    {
        self.window(Window::new(title).root(root))
    }

    /// Mutably access the application's resource registry.
    pub fn resources(&mut self) -> ResourceRegistry<'_> {
        ResourceRegistry {
            application: &mut self.application,
        }
    }

    /// Configure resources while preserving builder-style application setup.
    pub fn with_resources(
        mut self,
        configure: impl FnOnce(&mut ResourceRegistry<'_>) -> Result<()>,
    ) -> Result<Self> {
        configure(&mut self.resources())?;
        Ok(self)
    }

    /// Set initial render options for every window when the app starts.
    pub fn render_options(mut self, options: WindowRenderOptions) -> Self {
        self.application = self.application.with_window_render_options(options);
        self
    }

    /// Set initial render options and text compositing for every window.
    ///
    /// ```
    /// use sui::{App, WindowRenderOptions};
    ///
    /// let settings = WindowRenderOptions::new(true, 1.0).with_browser_text();
    /// let app = App::new().render_settings(settings);
    /// ```
    pub fn render_settings(mut self, settings: WindowRenderSettings) -> Self {
        self.application = self.application.with_window_render_settings(settings);
        self
    }

    /// Configure renderer feathering when the WGPU renderer is enabled.
    #[cfg(feature = "wgpu")]
    pub fn feathering(mut self, enabled: bool) -> Self {
        self.application = self.application.with_feathering_enabled(enabled);
        self
    }

    /// Configure renderer feather width when the WGPU renderer is enabled.
    #[cfg(feature = "wgpu")]
    pub fn feather_width(mut self, width: f32) -> Self {
        self.application = self.application.with_feather_width(width);
        self
    }

    /// Attach a shared registry for app-owned WGPU textures rendered through
    /// SUI's normal image composition path.
    #[cfg(feature = "wgpu")]
    pub fn external_texture_registry(
        mut self,
        registry: crate::WgpuExternalTextureRegistry,
    ) -> Self {
        self.application = self.application.with_external_texture_registry(registry);
        self
    }

    /// Return the configured app-owned texture registry, if one is attached.
    #[cfg(feature = "wgpu")]
    pub fn configured_external_texture_registry(
        &self,
    ) -> Option<&crate::WgpuExternalTextureRegistry> {
        self.application.external_texture_registry()
    }

    /// Build the runtime without starting a platform event loop.
    ///
    /// This is the right entrypoint for tests, headless rendering, embedding,
    /// and custom platform integrations.
    pub fn build(self) -> Result<Runtime> {
        self.application.build()
    }

    /// Run the app on the default desktop/web platform event loop.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run(self) -> Result<()> {
        self.application.run()
    }

    /// Run the app with a configured desktop platform host.
    ///
    /// Optional native-surface libraries use this to attach platform
    /// extensions while preserving the renderer configuration stored in this
    /// application builder.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run_with_platform(self, platform: crate::DesktopPlatform) -> Result<()> {
        self.application.run_with_platform(platform)
    }

    /// Run the app and receive a cloneable, thread-safe command handle once the
    /// event loop is ready.
    ///
    /// Background tasks normally send typed window/application commands. A bare
    /// [`UiHandle::wake`] only schedules controller wake hooks and never creates
    /// a widget event.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run_with_handle(self, on_ready: impl FnOnce(UiHandle)) -> Result<()> {
        self.application
            .run_with(|commands| on_ready(UiHandle::new(commands)))
    }

    /// Start the app on the desktop without blocking and receive a UI command
    /// handle once its event loop is ready.
    ///
    /// The caller drives the event loop by calling
    /// [`PumpedDesktop::pump`](crate::PumpedDesktop::pump) repeatedly, which
    /// lets another framework's event loop, such as a JavaScript runtime's,
    /// own the main thread.
    #[cfg(all(
        feature = "desktop",
        any(target_os = "windows", target_os = "macos", target_os = "linux")
    ))]
    pub fn start_pumped_with_handle(
        self,
        on_ready: impl FnOnce(UiHandle),
    ) -> Result<crate::PumpedDesktop> {
        self.application
            .start_pumped_with(|commands| on_ready(UiHandle::new(commands)))
    }

    /// Start the app in the browser and receive a UI command handle once its
    /// event loop is ready. The first window draws on `canvas`, or on the
    /// page's element with id `sui-main-canvas`; `on_exit` runs when the app
    /// exits, with the error it stopped with, if any.
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    pub fn start_web_with_handle(
        self,
        canvas: Option<crate::WebCanvas>,
        on_ready: impl FnOnce(UiHandle),
        on_exit: impl FnOnce(Result<()>) + 'static,
    ) -> Result<()> {
        self.application.start_web_with(
            canvas,
            |commands| on_ready(UiHandle::new(commands)),
            on_exit,
        )
    }

    /// Run with a configured platform host and receive a UI command handle
    /// once its event loop is ready.
    #[cfg(any(feature = "desktop", feature = "web"))]
    pub fn run_with_platform_and_handle(
        self,
        platform: crate::DesktopPlatform,
        on_ready: impl FnOnce(UiHandle),
    ) -> Result<()> {
        self.application
            .run_with_platform_and_handle(platform, |commands| {
                on_ready(UiHandle::new(commands));
            })
    }

    #[cfg(all(target_os = "android", feature = "mobile"))]
    pub fn run_android(self, android_app: AndroidApp) -> Result<()> {
        self.application.run_android(android_app)
    }

    #[cfg(all(target_os = "android", feature = "mobile"))]
    pub fn run_android_with_handle(
        self,
        android_app: AndroidApp,
        on_ready: impl FnOnce(UiHandle),
    ) -> Result<()> {
        self.application
            .run_android_with(android_app, |commands| on_ready(UiHandle::new(commands)))
    }

    /// Convert back to the lower-level application builder.
    ///
    /// This is intended for debug tooling and migration code. Regular demos and
    /// applications should prefer [`App`] methods directly.
    pub fn into_application(self) -> Application {
        self.application
    }
}

impl From<App> for Application {
    fn from(app: App) -> Self {
        app.into_application()
    }
}

/// User-facing window builder.
pub struct Window {
    builder: WindowBuilder,
}

impl Window {
    /// Create a window with a title and the default SUI icon.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            builder: WindowBuilder::new().title(title),
        }
    }

    /// Set the window root widget.
    pub fn root<W>(mut self, root: W) -> Self
    where
        W: Widget + 'static,
    {
        self.builder = self.builder.root(root);
        self
    }

    /// Provide `value` to every widget of the window. A theme given this
    /// way is the theme of the whole window:
    ///
    /// ```no_run
    /// use sui::prelude::*;
    ///
    /// fn main() -> Result<()> {
    ///     App::new()
    ///         .window(
    ///             Window::new("Settings")
    ///                 .provide(DefaultTheme::dark())
    ///                 .root(Label::new("Ready")),
    ///         )
    ///         .run()
    /// }
    /// ```
    ///
    /// A widget reads the value from its context, a theme with
    /// `ctx.theme()` and a value of another type with `ctx.inherited::<T>()`,
    /// unless a widget between it and the root provides a value of the same
    /// type, as a [`ThemeScope`](crate::ThemeScope) does for the theme.
    pub fn provide<T>(mut self, value: T) -> Self
    where
        T: Clone + 'static,
    {
        self.builder = self.builder.provide(value);
        self
    }

    /// Provide a value that follows `source`, such as a
    /// `Signal<DefaultTheme>`, to every widget of the window. The widgets
    /// that read the value are measured or painted again when it changes.
    pub fn provide_from<T, O>(mut self, source: O) -> Self
    where
        T: 'static,
        O: Observable<T> + 'static,
    {
        self.builder = self.builder.provide_from(source);
        self
    }

    /// Attach a controller owned by this window rather than by its widget tree.
    pub fn controller(mut self, controller: impl CommandController + 'static) -> Self {
        self.builder = self.builder.controller(controller);
        self
    }

    /// Subscribe a lifecycle-safe handler owned by this window.
    pub fn on_command<T, F>(mut self, key: CommandKey<T>, handler: F) -> Self
    where
        T: Send + Sync + 'static,
        F: FnMut(&mut CommandCtx, &T) + 'static,
    {
        self.builder = self.builder.on_command(key, handler);
        self
    }

    /// Set a platform icon.
    pub fn icon(mut self, icon: WindowIcon) -> Self {
        self.builder = self.builder.icon(icon);
        self
    }

    /// Set an SVG platform icon.
    pub fn icon_svg(mut self, svg: impl Into<Vec<u8>>) -> Self {
        self.builder = self.builder.icon_svg(svg);
        self
    }

    /// Remove the platform icon.
    pub fn without_icon(mut self) -> Self {
        self.builder = self.builder.without_icon();
        self
    }

    /// Request an initial logical client size for the native window.
    pub fn initial_size(mut self, size: crate::Size) -> Self {
        self.builder = self.builder.initial_size(size);
        self
    }

    /// Request an initial physical desktop position for the native window.
    ///
    /// Desktop hosts may adjust or ignore an unsafe position after monitor
    /// topology changes.
    pub fn initial_position(mut self, position: crate::Point) -> Self {
        self.builder = self.builder.initial_position(position);
        self
    }

    pub(crate) fn into_window_builder(self) -> WindowBuilder {
        self.builder
    }
}

/// Resource registration facade for user code.
///
/// Resource handles are stable, cheap to copy, and safe to store in widget
/// state. Register resources during app construction and pass handles through
/// UI state instead of moving raw image/font blobs through render paths.
pub struct ResourceRegistry<'a> {
    application: &'a mut Application,
}

impl ResourceRegistry<'_> {
    /// Register a font with an explicit stable handle.
    pub fn register_font(&mut self, handle: FontHandle, font: RegisteredFont) -> Result<()> {
        self.application.register_font(handle, font)
    }

    /// Register a TrueType, OpenType, WOFF, or WOFF2 font and allocate a
    /// stable handle. Fails when the data is not such a font.
    pub fn font_bytes(&mut self, data: impl Into<Vec<u8>>) -> Result<FontHandle> {
        self.application.register_font_bytes(data)
    }

    /// Register an image with an explicit stable handle.
    pub fn image(&mut self, handle: ImageHandle, image: RegisteredImage) -> Result<()> {
        self.application.register_image(handle, image)
    }

    /// Register RGBA8 pixels and allocate an image handle.
    pub fn rgba_image(
        &mut self,
        width: u32,
        height: u32,
        data: impl Into<Vec<u8>>,
    ) -> Result<ImageHandle> {
        self.application.register_rgba_image(width, height, data)
    }

    /// Register SVG bytes at their intrinsic size and allocate an image handle.
    pub fn svg_image(&mut self, data: impl AsRef<[u8]>) -> Result<ImageHandle> {
        self.application.register_svg_image(data)
    }

    /// Register SVG bytes at their intrinsic size with an explicit handle.
    pub fn svg_image_with_handle(
        &mut self,
        handle: ImageHandle,
        data: impl AsRef<[u8]>,
    ) -> Result<()> {
        self.application
            .register_svg_image_with_handle(handle, data)
    }

    /// Rasterize SVG bytes at an explicit size and allocate an image handle.
    pub fn svg_image_at_size(
        &mut self,
        width: u32,
        height: u32,
        data: impl AsRef<[u8]>,
    ) -> Result<ImageHandle> {
        self.application
            .register_svg_image_at_size(width, height, data)
    }

    /// Rasterize SVG bytes at an explicit size and handle.
    pub fn svg_image_at_size_with_handle(
        &mut self,
        handle: ImageHandle,
        width: u32,
        height: u32,
        data: impl AsRef<[u8]>,
    ) -> Result<()> {
        self.application
            .register_svg_image_at_size_with_handle(handle, width, height, data)
    }

    /// Register one compile-time embedded SVG resource.
    pub fn embedded_svg_image(&mut self, resource: EmbeddedSvgImageResource) -> Result<()> {
        self.application.register_embedded_svg_image(resource)
    }

    /// Register multiple compile-time embedded SVG resources.
    pub fn embedded_svg_images(
        &mut self,
        resources: impl IntoIterator<Item = EmbeddedSvgImageResource>,
    ) -> Result<()> {
        self.application.register_embedded_svg_images(resources)
    }
}

/// Cloneable, thread-safe UI command handle for background work.
///
/// A handle posts typed commands to its runtime's command queue from any
/// thread. Posting never runs a handler; the UI thread runs them the next time
/// it drains the queue. A platform host drains it when the post wakes its
/// event loop. Headless code drains it with
/// [`Runtime::process_commands`](crate::Runtime::process_commands), which
/// `sinomo-ui-testing` calls whenever it processes queued work.
///
/// Commands posted from one thread are delivered in the order they were
/// posted. Commands from different threads are delivered in the order they
/// reached the queue. Each send returns the command's sequence number, as
/// [`CommandSender`]'s do; numbers are unique and increase in the order one
/// thread sends.
///
/// A handle may outlive its runtime. Once the runtime is gone, sends still
/// return a sequence number and wakes still return, but nothing is delivered.
///
/// Running apps hand out a handle through `App::run_with_handle` and the
/// other `*_with_handle` entry points. Headless code and tests get one from
/// a built runtime with [`UiHandle::from_runtime`].
#[derive(Clone)]
pub struct UiHandle {
    commands: CommandSender,
}

impl UiHandle {
    fn new(commands: CommandSender) -> Self {
        Self { commands }
    }

    /// A handle that posts to `runtime`'s command queue, the same queue a
    /// platform host drains for the handle it passes to `*_with_handle`
    /// callbacks.
    ///
    /// Nothing wakes a headless runtime: call
    /// [`Runtime::process_commands`](crate::Runtime::process_commands) on the
    /// UI thread to deliver what was posted, then render as usual.
    pub fn from_runtime(runtime: &Runtime) -> Self {
        Self::new(runtime.command_sender())
    }

    /// Schedule controller wake hooks without synthesizing a widget event.
    pub fn wake(&self) {
        self.commands.wake();
    }

    /// Ask the application to exit. `App::run` returns once the platform
    /// loop finishes its current turn; this may be called from any thread.
    pub fn request_exit(&self) {
        self.commands.request_exit();
    }

    pub fn send<T>(&self, target: CommandTarget, key: CommandKey<T>, payload: T) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.send(target, key, payload)
    }

    pub fn send_widget<T>(
        &self,
        window_id: crate::WindowId,
        widget_id: crate::WidgetId,
        key: CommandKey<T>,
        payload: T,
    ) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands
            .send_widget(window_id, widget_id, key, payload)
    }

    pub fn send_focused<T>(&self, window_id: crate::WindowId, key: CommandKey<T>, payload: T) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.send_focused(window_id, key, payload)
    }

    pub fn send_window<T>(&self, window_id: crate::WindowId, key: CommandKey<T>, payload: T) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.send_window(window_id, key, payload)
    }

    pub fn send_application<T>(&self, key: CommandKey<T>, payload: T) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.send_application(key, payload)
    }

    pub fn broadcast_window<T>(
        &self,
        window_id: crate::WindowId,
        key: CommandKey<T>,
        payload: T,
    ) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.broadcast_window(window_id, key, payload)
    }

    pub fn broadcast_application<T>(&self, key: CommandKey<T>, payload: T) -> u64
    where
        T: Send + Sync + 'static,
    {
        self.commands.broadcast_application(key, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Constraints, MeasureCtx, Size};

    struct TestWidget;

    impl Widget for TestWidget {
        fn measure(&mut self, _ctx: &mut MeasureCtx, _constraints: Constraints) -> Size {
            Size::new(32.0, 24.0)
        }
    }

    #[test]
    #[cfg(feature = "wgpu")]
    fn application_uses_plain_renderer_configuration_defaults() {
        let app = Application::new();
        let options = sui_render_wgpu::FeatheringOptions::default();
        assert_eq!(app.feathering_enabled(), options.enabled);
        assert_eq!(app.feather_width(), options.width);
    }

    #[test]
    fn app_builds_window_after_registering_resources() -> Result<()> {
        let mut app = App::new();
        let image = {
            let mut resources = app.resources();
            resources.rgba_image(1, 1, vec![255, 0, 0, 255])?
        };

        let runtime = app
            .main_window(format!("Image {image:?}"), TestWidget)
            .build()?;

        assert_eq!(runtime.window_ids().len(), 1);
        Ok(())
    }

    #[test]
    fn initial_render_settings_reach_every_embedded_window_and_expire_with_it() -> Result<()> {
        let base = WindowRenderOptions::new(true, 1.0);
        let settings = base.with_browser_text();
        let runtime = App::new()
            .render_settings(settings)
            .window(Window::new("First").root(TestWidget))
            .window(Window::new("Second").root(TestWidget))
            .build()?;
        let windows = runtime.window_ids();
        assert_eq!(windows.len(), 2);
        for &id in &windows {
            assert_eq!(crate::window_render_settings(id), Some(settings));
            assert_eq!(crate::window_render_options(id), Some(settings.options));
        }
        drop(runtime);
        for id in windows {
            assert_eq!(crate::window_render_settings(id), None);
        }

        let runtime = Application::new()
            .with_window_render_options(base)
            .window(WindowBuilder::new().root(TestWidget))
            .build()?;
        assert_eq!(
            crate::window_render_settings(runtime.window_ids()[0]),
            Some(base.into())
        );
        Ok(())
    }

    #[test]
    fn app_builds_its_runtime_with_the_text_layout_cache_limits_it_was_given() -> Result<()> {
        let defaults = crate::TextLayoutCacheLimits::default();
        let mut limits = defaults;
        limits.max_entries = 8_192;
        limits.max_held_key_bytes = 16 * 1024 * 1024;

        let runtime = App::new()
            .text_layout_cache_limits(limits)
            .window(Window::new("Limits").root(TestWidget))
            .build()?;
        assert_eq!(runtime.text_layout_cache_limits(), limits);

        // The builder that `App` wraps, and that runs the event loop, takes
        // them the same way and from `App`.
        let runtime = Application::new()
            .text_layout_cache_limits(limits)
            .build()?;
        assert_eq!(runtime.text_layout_cache_limits(), limits);
        let runtime = App::new()
            .text_layout_cache_limits(limits)
            .into_application()
            .build()?;
        assert_eq!(runtime.text_layout_cache_limits(), limits);

        // An app that is given none builds its runtime with the defaults.
        assert_eq!(App::new().build()?.text_layout_cache_limits(), defaults);
        Ok(())
    }

    #[test]
    fn app_with_resources_preserves_builder_style() -> Result<()> {
        let runtime = App::new()
            .with_resources(|resources| {
                resources.rgba_image(1, 1, vec![0, 255, 0, 255])?;
                Ok(())
            })?
            .window(Window::new("Resource setup").root(TestWidget))
            .build()?;

        assert_eq!(runtime.window_ids().len(), 1);
        Ok(())
    }

    /// Notes the surface color of the theme it paints with.
    struct ThemeProbe(std::rc::Rc<std::cell::Cell<Option<crate::Color>>>);

    impl Widget for ThemeProbe {
        fn measure(&mut self, _ctx: &mut MeasureCtx, constraints: Constraints) -> Size {
            constraints.clamp(Size::new(32.0, 24.0))
        }

        fn paint(&self, ctx: &mut crate::PaintCtx) {
            use crate::ThemeContext;
            self.0.set(Some(ctx.theme().palette.surface));
        }
    }

    fn painted_surface(
        window: impl FnOnce(Window) -> Window,
    ) -> Result<(Runtime, crate::WindowId, impl Fn() -> Option<crate::Color>)> {
        let seen = std::rc::Rc::new(std::cell::Cell::new(None));
        let probe = ThemeProbe(std::rc::Rc::clone(&seen));
        let mut runtime = App::new()
            .window(window(Window::new("Theme")).root(probe))
            .build()?;
        let window_id = runtime.window_ids()[0];
        runtime.handle_event(
            window_id,
            crate::Event::Window(crate::WindowEvent::Resized(Size::new(320.0, 180.0))),
        )?;
        runtime.render(window_id)?;
        Ok((runtime, window_id, move || seen.get()))
    }

    #[test]
    fn window_provides_a_theme_to_its_widgets() -> Result<()> {
        use crate::{DefaultTheme, Signal};

        let light = DefaultTheme::light();
        let dark = DefaultTheme::dark();
        assert_ne!(light.palette.surface, dark.palette.surface);

        let (_runtime, _window_id, surface) = painted_surface(|window| window)?;
        assert_eq!(surface(), Some(DefaultTheme::default().palette.surface));

        let (_runtime, _window_id, surface) = painted_surface(|window| window.provide(dark))?;
        assert_eq!(surface(), Some(dark.palette.surface));

        // A theme that follows a signal has the widgets that read it painted
        // again when it changes.
        let theme = Signal::new(light);
        let source = theme.clone();
        let (mut runtime, window_id, surface) =
            painted_surface(|window| window.provide_from(source))?;
        assert_eq!(surface(), Some(light.palette.surface));
        theme.set(dark);
        runtime.render(window_id)?;
        assert_eq!(surface(), Some(dark.palette.surface));
        Ok(())
    }
}
