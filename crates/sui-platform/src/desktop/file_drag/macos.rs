//! NSWindow forwards dragging messages to its delegate. Interpose only
//! those messages, retaining and forwarding all other callbacks to winit.
use super::Destination;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject, Sel},
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingDestination, NSDraggingInfo, NSPasteboardTypeFileURL, NSView,
    NSWindow, NSWindowDelegate,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSURL};
use std::{
    cell::Cell,
    ffi::{CStr, OsStr},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
};
use sui_core::{DropEffect, FileDragEvent, Point};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

struct State {
    previous: Retained<ProtocolObject<dyn NSWindowDelegate>>,
    view: Retained<NSView>,
    destination: Destination,
    active: Cell<bool>,
}

impl State {
    fn position(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> Point {
        let p = self
            .view
            .convertPoint_fromView(sender.draggingLocation(), None);
        let bounds = self.view.bounds();
        let y = p.y - bounds.origin.y;
        Point::new(
            (p.x - bounds.origin.x) as f32,
            if self.view.isFlipped() {
                y
            } else {
                bounds.size.height - y
            } as f32,
        )
    }

    fn update(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        if !sender
            .draggingSourceOperationMask()
            .contains(NSDragOperation::Copy)
        {
            self.leave();
            return NSDragOperation::None;
        }
        let position = self.position(sender);
        let event = if self.active.get() {
            FileDragEvent::Move(position)
        } else {
            let Some(paths) = files(sender) else {
                return NSDragOperation::None;
            };
            self.active.set(true);
            FileDragEvent::Enter { paths, position }
        };
        operation(self.destination.send(event))
    }

    fn perform(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        if !sender
            .draggingSourceOperationMask()
            .contains(NSDragOperation::Copy)
        {
            self.leave();
            return false;
        }
        self.active.replace(false)
            && self
                .destination
                .send(FileDragEvent::Drop(self.position(sender)))
                == DropEffect::Copy
    }

    fn leave(&self) {
        if self.active.replace(false) {
            self.destination.send(FileDragEvent::Leave);
        }
    }
}

fn files(sender: &ProtocolObject<dyn NSDraggingInfo>) -> Option<Vec<PathBuf>> {
    let items = sender.draggingPasteboard().pasteboardItems()?;
    let mut paths = Vec::new();
    for i in 0..items.count() {
        let item = items.objectAtIndex(i);
        // SAFETY: the system pasteboard type lives for the entire process.
        let value = item.stringForType(unsafe { NSPasteboardTypeFileURL })?;
        let url = NSURL::URLWithString(&value)?;
        if !url.isFileURL()
            || url.host().is_some_and(|host| {
                !host.is_empty() && !host.to_string().eq_ignore_ascii_case("localhost")
            })
        {
            return None;
        }
        // SAFETY: copy the file-system bytes before releasing the NSURL.
        let bytes = unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) }.to_bytes();
        let path = PathBuf::from(OsStr::from_bytes(bytes));
        if !path.is_absolute() {
            return None;
        }
        paths.push(path);
    }
    (!paths.is_empty()).then_some(paths)
}

fn operation(effect: DropEffect) -> NSDragOperation {
    if effect == DropEffect::Copy {
        NSDragOperation::Copy
    } else {
        NSDragOperation::None
    }
}

define_class!(
    // SAFETY: NSObject has no additional subclass requirements. AppKit
    // invokes the delegate on the main thread.
    #[unsafe(super = NSObject)]
    #[name = "SUIFileDropDelegate"]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct FileDelegate;

    unsafe impl NSObjectProtocol for FileDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, selector: Sel) -> bool {
            // SAFETY: ask NSObject about methods on this delegate first.
            let implements: bool = unsafe { msg_send![super(self), respondsToSelector: selector] };
            implements || self.ivars().previous.respondsToSelector(selector)
        }
    }

    impl FileDelegate {
        #[unsafe(method(forwardingTargetForSelector:))]
        fn forward(&self, _selector: Sel) -> *mut AnyObject {
            Retained::as_ptr(&self.ivars().previous).cast_mut().cast()
        }
    }

    unsafe impl NSWindowDelegate for FileDelegate {}
    unsafe impl NSDraggingDestination for FileDelegate {
        #[unsafe(method(draggingEntered:))]
        fn entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.ivars().leave();
            self.ivars().update(sender)
        }

        #[unsafe(method(draggingUpdated:))]
        fn updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.ivars().update(sender)
        }

        #[unsafe(method(draggingExited:))]
        fn exited(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.ivars().leave();
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.ivars().update(sender) == NSDragOperation::Copy
        }

        #[unsafe(method(performDragOperation:))]
        fn perform(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.ivars().perform(sender)
        }

        #[unsafe(method(draggingEnded:))]
        fn ended(&self, _sender: &ProtocolObject<dyn NSDraggingInfo>) {
            self.ivars().leave();
        }
    }
);

pub(in crate::desktop) struct Registration {
    window: Retained<NSWindow>,
    delegate: Retained<FileDelegate>,
}

impl Registration {
    pub(super) fn install(window: &Window, destination: Destination) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: winit provides a live NSView for the duration of the
        // window borrow, and the registration retains it on the UI thread.
        let view = unsafe { Retained::retain(handle.ns_view.cast::<NSView>().as_ptr()) }?;
        let window = view.window()?;
        let previous = window.delegate()?;
        let this = FileDelegate::alloc(mtm).set_ivars(State {
            view,
            previous,
            destination,
            active: Cell::new(false),
        });
        // SAFETY: initialize this allocated delegate with NSObject's initializer.
        let delegate: Retained<FileDelegate> = unsafe { msg_send![super(this), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        window.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        Some(Self { window, delegate })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if self.window.delegate().is_some_and(|current| {
            std::ptr::eq(&*current, ProtocolObject::from_ref(&*self.delegate))
        }) {
            self.window
                .setDelegate(Some(&self.delegate.ivars().previous));
        }
    }
}
