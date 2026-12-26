#![forbid(unsafe_code)]

mod clipboard;
mod color;
mod dpi;
mod drag;
mod error;
mod event;
mod geometry;
mod id;
mod invalidation;
mod motion;
mod semantics;
mod url_opener;

pub use clipboard::{Clipboard, ClipboardBackend, LocalClipboardBackend};
pub use color::{Color, ColorSpace, Oklch};
pub use dpi::{DpiInfo, SafeAreaInsets};
pub use drag::{
    DragDropScope, DragEvent, DragEventKind, DragOutcome, DragPayload, DragPreview, DragScopeId,
    DragSessionId, DropEffect, DropEffects, FileDragEvent,
};
pub use error::{Error, Result};
pub use event::{
    CursorGrabMode, CursorIcon, CustomEvent, Event, ImeEvent, KeyState, KeyboardEvent, Modifiers,
    PointerButton, PointerButtons, PointerEvent, PointerEventKind, PointerKind,
    RawMouseMotionEvent, ScrollDelta, SemanticsEvent, WakeEvent, WindowEvent,
};
pub use geometry::{Path, PathBuilder, PathElement, Point, Rect, Size, Transform, Vector};
pub use id::{AsyncWakeToken, FontHandle, ImageHandle, SurfaceId, TimerToken, WidgetId, WindowId};
pub use invalidation::{DirtyRegion, InvalidationKind, InvalidationRequest, InvalidationTarget};
pub use motion::{MotionPolicy, MotionPreference};
pub use semantics::{
    EditableTextSemantics, SemanticsAction, SemanticsActionRequest, SemanticsLiveRegion,
    SemanticsNode, SemanticsPopupKind, SemanticsRelations, SemanticsRole, SemanticsState,
    SemanticsTextRange, SemanticsValue, ToggleState,
};
pub use url_opener::{LocalUrlOpenerBackend, UrlOpener, UrlOpenerBackend, UrlPolicy};
