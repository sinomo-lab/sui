//! OLE supplies the screen position even while the drag source owns capture.
use super::Destination;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    rc::Rc,
};
use sui_core::{DropEffect, FileDragEvent, Point};
use windows::Win32::{
    Foundation::{HWND, POINT, POINTL},
    Graphics::Gdi::ScreenToClient,
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL},
        Ole::{
            CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
            OleInitialize, OleUninitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
        },
        SystemServices::MODIFIERKEYS_FLAGS,
    },
    UI::Shell::{DragQueryFileW, HDROP},
};
use windows_core::{Ref, Result, implement};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub(in crate::desktop) struct Registration(HWND);

impl Registration {
    pub(super) fn install(window: &Window, destination: Destination) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let target: IDropTarget = FileTarget {
            handle: handle.hwnd.get(),
            id: destination.id,
        }
        .into();
        // SAFETY: registration and revocation both run in the window's UI
        // apartment. OLE retains the target until RevokeDragDrop.
        unsafe {
            OleInitialize(None).ok()?;
            if RegisterDragDrop(hwnd, &target).is_err() {
                OleUninitialize();
                return None;
            }
        }
        TARGETS.with_borrow_mut(|map| {
            map.insert(
                handle.hwnd.get(),
                Rc::new(LocalTarget {
                    hwnd,
                    destination,
                    over: Cell::new(false),
                }),
            );
        });
        Some(Self(hwnd))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        TARGETS.with_borrow_mut(|map| {
            map.remove(&(self.0.0 as isize));
        });
        // SAFETY: this guard precedes the owning window in WindowState.
        unsafe {
            let _ = RevokeDragDrop(self.0);
            OleUninitialize();
        }
    }
}

struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: GetData transferred ownership of this medium to us.
        unsafe { ReleaseStgMedium(&mut self.0) }
    }
}

fn files(data: &IDataObject) -> Option<Vec<PathBuf>> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    // SAFETY: read only the requested HGLOBAL variant while its medium is
    // alive. Query lengths before supplying writable UTF-16 buffers.
    unsafe {
        let medium = Medium(data.GetData(&format).ok()?);
        if medium.0.tymed != format.tymed {
            return None;
        }
        let handle = HDROP(medium.0.u.hGlobal.0);
        let count = DragQueryFileW(handle, u32::MAX, None);
        if count == 0 {
            return None;
        }
        let mut paths = Vec::new();
        for i in 0..count {
            let len = DragQueryFileW(handle, i, None);
            if len == 0 {
                return None;
            }
            let mut buffer = vec![0; len.checked_add(1)? as usize];
            if DragQueryFileW(handle, i, Some(&mut buffer)) != len {
                return None;
            }
            paths.push(PathBuf::from(OsString::from_wide(&buffer[..len as usize])));
        }
        Some(paths)
    }
}

// OLE dispatches to the window's apartment. The COM object itself must be
// thread safe, so it holds only identifiers. Even a late or off-thread call
// cannot dereference a window or UI callback.
thread_local! {
    static TARGETS: RefCell<HashMap<isize, Rc<LocalTarget>>> = RefCell::new(HashMap::new());
}

#[implement(IDropTarget, Agile = false)]
struct FileTarget {
    handle: isize,
    id: sui_core::WindowId,
}

struct LocalTarget {
    hwnd: HWND,
    destination: Destination,
    over: Cell<bool>,
}

impl LocalTarget {
    fn leave(&self) {
        if self.over.replace(false) {
            self.destination.send(FileDragEvent::Leave);
        }
    }

    fn dispatch(
        &self,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
        event: impl FnOnce(Point) -> FileDragEvent,
    ) {
        // SAFETY: IDropTarget supplies a writable, in/out operation mask
        // for this call. Never advertise Move to an external source.
        let Some(effect) = (unsafe { effect.as_mut() }) else {
            return;
        };
        let copy = effect.0 & DROPEFFECT_COPY.0 != 0;
        *effect = DROPEFFECT_NONE;
        let mut point = POINT { x: pt.x, y: pt.y };
        if !copy || !unsafe { ScreenToClient(self.hwnd, &mut point) }.as_bool() {
            self.leave();
            return;
        }
        if self.over.get()
            && self
                .destination
                .send(event(Point::new(point.x as f32, point.y as f32)))
                == DropEffect::Copy
        {
            *effect = DROPEFFECT_COPY;
        }
    }
}

impl FileTarget_Impl {
    fn local(&self) -> Option<Rc<LocalTarget>> {
        TARGETS.with_borrow(|map| {
            map.get(&self.handle)
                .filter(|target| target.destination.id == self.id)
                .cloned()
        })
    }

    fn with_effect(
        &self,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
        event: impl FnOnce(&LocalTarget, Point) -> FileDragEvent,
    ) {
        if let Some(local) = self.local() {
            local.dispatch(pt, effect, |point| event(&local, point));
        } else if !effect.is_null() {
            // SAFETY: OLE provides the in/out operation for this call.
            unsafe { *effect = DROPEFFECT_NONE };
        }
    }
}

impl IDropTarget_Impl for FileTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = data.as_ref().and_then(files);
        if let Some(local) = self.local() {
            local.leave();
            local.over.set(paths.is_some());
        }
        self.with_effect(pt, effect, |_, position| FileDragEvent::Enter {
            paths: paths.unwrap_or_default(),
            position,
        });
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.with_effect(pt, effect, |_, point| FileDragEvent::Move(point));
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if let Some(local) = self.local() {
            local.leave();
        }
        Ok(())
    }
    fn Drop(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.with_effect(pt, effect, |local, point| {
            local.over.set(false);
            FileDragEvent::Drop(point)
        });
        Ok(())
    }
}
