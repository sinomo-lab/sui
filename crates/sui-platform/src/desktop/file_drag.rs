//! Native destinations need the pointer position and a reply to the source.
//! OLE and AppKit ask synchronously, between winit callbacks. Linux's protocol
//! threads send the offer to this same UI thread using the event-loop proxy.
use super::*;
use std::{cell::RefCell, rc::Rc};
use sui_core::{DropEffect, FileDragEvent};

#[cfg(target_os = "linux")]
pub(super) mod linux;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod windows;
#[cfg(target_os = "linux")]
pub(super) use linux::Registration;
#[cfg(target_os = "macos")]
pub(super) use macos::Registration;
#[cfg(target_os = "windows")]
pub(super) use windows::Registration;

pub(super) struct Host {
    pub(super) proxy: EventLoopProxy<DesktopUserEvent>,
    #[cfg(target_os = "linux")]
    linux: linux::Manager,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    owner: std::rc::Weak<RefCell<DesktopApp>>,
}

impl Host {
    pub(super) fn new(proxy: EventLoopProxy<DesktopUserEvent>) -> Self {
        Self {
            proxy,
            #[cfg(target_os = "linux")]
            linux: linux::Manager::default(),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            owner: std::rc::Weak::new(),
        }
    }

    pub(super) fn register(&mut self, id: WindowId, window: &Window) -> Option<Registration> {
        #[cfg(target_os = "linux")]
        {
            self.linux.register(id, window, self.proxy.clone())
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            Registration::install(
                window,
                Destination {
                    id,
                    owner: self.owner.clone(),
                },
            )
        }
    }
}

/// The window holds only a weak reference. A late native callback cannot
/// access a destroyed app, or re-enter widgets already on the stack.
#[cfg(any(target_os = "windows", target_os = "macos"))]
struct Destination {
    id: WindowId,
    owner: std::rc::Weak<RefCell<DesktopApp>>,
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl Destination {
    fn send(&self, event: FileDragEvent) -> DropEffect {
        let Some(app) = self.owner.upgrade() else {
            return DropEffect::None;
        };
        let Ok(mut app) = app.try_borrow_mut() else {
            return DropEffect::None;
        };
        let effect = app.dispatch_file_drag(self.id, event, cfg!(target_os = "windows"));
        let _ = app
            .file_drags
            .proxy
            .send_event(DesktopUserEvent::FileDragUpdated);
        effect
    }
}

impl DesktopApp {
    pub(super) fn dispatch_file_drag(
        &mut self,
        id: WindowId,
        mut event: FileDragEvent,
        physical: bool,
    ) -> DropEffect {
        if !self.host_lifecycle.is_resumed() {
            return DropEffect::None;
        }
        let Some(window) = self.windows.get(&id) else {
            return DropEffect::None;
        };
        if physical {
            let scale = window.scale_factor as f32;
            if let FileDragEvent::Enter { position, .. }
            | FileDragEvent::Move(position)
            | FileDragEvent::Drop(position) = &mut event
            {
                position.x /= scale;
                position.y /= scale;
            }
        }
        self.update_clock();
        self.runtime.tick(self.frame_clock);
        self.runtime
            .dispatch_file_drag(id, event)
            .unwrap_or(DropEffect::None)
    }
}

pub(super) struct Driver(pub(super) Rc<RefCell<DesktopApp>>);
impl Driver {
    pub(super) fn new(app: DesktopApp) -> Self {
        let app = Rc::new(RefCell::new(app));
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            app.borrow_mut().file_drags.owner = Rc::downgrade(&app);
        }
        Self(app)
    }
}

impl ApplicationHandler<DesktopUserEvent> for Driver {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.0.borrow_mut().resumed(el);
    }
    fn suspended(&mut self, el: &ActiveEventLoop) {
        self.0.borrow_mut().suspended(el);
    }
    fn memory_warning(&mut self, el: &ActiveEventLoop) {
        self.0.borrow_mut().memory_warning(el);
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.0.borrow_mut().about_to_wait(el);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: HostWindowId, event: WinitWindowEvent) {
        self.0.borrow_mut().window_event(el, id, event);
    }
    fn user_event(&mut self, el: &ActiveEventLoop, event: DesktopUserEvent) {
        self.0.borrow_mut().user_event(el, event);
    }
    fn device_event(&mut self, el: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.0.borrow_mut().device_event(el, id, event);
    }
}
