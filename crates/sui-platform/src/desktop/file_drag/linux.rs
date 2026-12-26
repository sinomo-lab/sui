//! Linux drop protocols. Only the protocol connection and transfer buffers
//! live on the worker. Widgets and native window ownership stay on the UI thread.
use super::{DesktopUserEvent, DropEffect, EventLoopProxy, FileDragEvent, Window, WindowId};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    ffi::OsString,
    fmt,
    io::{Read, Write},
    os::{
        fd::AsFd,
        unix::{ffi::OsStringExt, net::UnixStream},
    },
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[allow(unsafe_code)]
mod wayland;
mod x11;

type Proxy = EventLoopProxy<DesktopUserEvent>;

#[derive(Default)]
pub(super) struct Manager {
    wayland: Weak<wayland::Connection>,
}

// Keep each guard alive until its associated window is unregistered.
pub(in crate::desktop) enum Registration {
    X11(Worker),
    Wayland(wayland::Surface),
}

// One active offer per protocol worker. A new position receives a direct
// reply. Between positions, only a *change* in acceptance wakes the worker.
type Feedback = Arc<Mutex<Option<(WindowId, DropEffect)>>>;

impl Registration {
    pub(in crate::desktop) fn refresh(&self, id: WindowId, effect: DropEffect) {
        let worker = match self {
            Self::X11(worker) => worker,
            Self::Wayland(surface) => surface.worker(),
        };
        let mut feedback = worker.feedback.lock().unwrap();
        if let Some((window, previous)) = &mut *feedback
            && *window == id
            && *previous != effect
        {
            *previous = effect;
            // Nonblocking. A full socket already has a pending wake.
            let _ = (&worker.socket).write(&[1]);
        }
    }
}

impl Manager {
    pub(super) fn register(
        &mut self,
        id: WindowId,
        window: &Window,
        proxy: Proxy,
    ) -> Option<Registration> {
        let handle = window.window_handle().ok()?.as_raw();
        let xid = match handle {
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            RawWindowHandle::Wayland(handle) => {
                let connection = match self.wayland.upgrade() {
                    Some(connection) => connection,
                    None => {
                        let connection = wayland::Connection::new(window, proxy)?;
                        self.wayland = Arc::downgrade(&connection);
                        connection
                    }
                };
                return Some(Registration::Wayland(
                    connection.register(handle.surface.as_ptr() as usize, id),
                ));
            }
            _ => return None,
        };
        x11::register(xid, id, proxy).map(Registration::X11)
    }
}

pub(in crate::desktop) struct Request {
    pub window: WindowId,
    pub event: FileDragEvent,
    pub physical: bool,
    feedback: Feedback,
    reply: mpsc::Sender<DropEffect>,
}

impl Request {
    pub(in crate::desktop) fn dispatch(self, app: &mut super::DesktopApp) {
        let active = matches!(
            self.event,
            FileDragEvent::Enter { .. } | FileDragEvent::Move(_)
        );
        let effect = app.dispatch_file_drag(self.window, self.event, self.physical);
        *self.feedback.lock().unwrap() = active.then_some((self.window, effect));
        let _ = self.reply.send(effect);
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileDrag")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

pub(in crate::desktop) struct Worker {
    stop: Arc<AtomicBool>,
    feedback: Feedback,
    socket: UnixStream,
    thread: Option<thread::JoinHandle<()>>,
}

struct Channel {
    stop: Arc<AtomicBool>,
    feedback: Feedback,
    socket: UnixStream,
    proxy: Proxy,
    physical: bool,
}

enum Wake {
    Display,
    Feedback(WindowId, DropEffect),
}

impl Worker {
    fn start(
        proxy: Proxy,
        physical: bool,
        run: impl FnOnce(Channel) + Send + 'static,
    ) -> Option<Self> {
        let (socket, peer) = UnixStream::pair().ok()?;
        socket.set_nonblocking(true).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let feedback = Feedback::default();
        let channel = Channel {
            stop: stop.clone(),
            feedback: feedback.clone(),
            socket: peer,
            proxy,
            physical,
        };
        let thread = thread::Builder::new()
            .name("sui-file-drag".into())
            .spawn(move || run(channel))
            .ok()?;
        Some(Self {
            stop,
            feedback,
            socket,
            thread: Some(thread),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Channel {
    fn send(&self, window: WindowId, event: FileDragEvent) -> DropEffect {
        if self.stop.load(Ordering::Acquire) {
            return DropEffect::None;
        }
        let (reply, rx) = mpsc::channel();
        let request = Request {
            window,
            event,
            physical: self.physical,
            feedback: self.feedback.clone(),
            reply,
        };
        if self
            .proxy
            .send_event(DesktopUserEvent::FileDrag(request))
            .is_err()
        {
            return DropEffect::None;
        }
        // Do not deadlock teardown if the UI closes the window while an
        // offer is queued. Idle workers sleep in poll, not on this timer.
        while !self.stop.load(Ordering::Acquire) {
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(effect) => return effect,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        DropEffect::None
    }

    fn take_feedback(&self) -> Option<(WindowId, DropEffect)> {
        let mut bytes = [0; 128];
        if (&self.socket).read(&mut bytes).ok()? == 0 {
            return None;
        }
        *self.feedback.lock().unwrap()
    }

    fn wait(&self, fd: &impl AsFd) -> Option<Wake> {
        let mut fds = [
            PollFd::new(fd, PollFlags::IN),
            PollFd::new(&self.socket, PollFlags::IN),
        ];
        loop {
            match poll(&mut fds, None) {
                Ok(_) if self.stop.load(Ordering::Acquire) => return None,
                Ok(_) if fds[1].revents().contains(PollFlags::IN) => {
                    if let Some((id, effect)) = self.take_feedback() {
                        return Some(Wake::Feedback(id, effect));
                    }
                }
                Ok(_) if fds[0].revents().contains(PollFlags::IN) => return Some(Wake::Display),
                Err(rustix::io::Errno::INTR) => continue,
                _ => return None,
            }
        }
    }
}

const MAX_URI_BYTES: usize = 8 * 1024 * 1024;

/// text/uri-list is a list of URLs, not a list of UTF-8 file names.
/// Preserve native bytes and reject mixed or remote offers as a unit.
fn local_files(data: &[u8]) -> Option<Vec<PathBuf>> {
    if data.len() > MAX_URI_BYTES {
        return None;
    }
    let mut paths = Vec::new();
    for line in data.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        if !line.get(..5)?.eq_ignore_ascii_case(b"file:") {
            return None;
        }
        let mut path = &line[5..];
        if let Some(rest) = path.strip_prefix(b"//") {
            let slash = rest.iter().position(|&b| b == b'/')?;
            if slash != 0 && !rest[..slash].eq_ignore_ascii_case(b"localhost") {
                return None;
            }
            path = &rest[slash..];
        }
        if !path.starts_with(b"/") || path.iter().any(|b| matches!(b, b'?' | b'#' | b'\r')) {
            return None;
        }
        for (i, &byte) in path.iter().enumerate() {
            if byte == b'%' && !path.get(i + 1..i + 3)?.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
        }
        let decoded = percent_encoding::percent_decode(path).collect::<Vec<_>>();
        if decoded.contains(&0) {
            return None;
        }
        paths.push(PathBuf::from(OsString::from_vec(decoded)));
    }
    (!paths.is_empty()).then_some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uri_list_preserves_local_paths_and_rejects_partial_or_remote_offers() {
        let files = local_files(
            b"# ignored\r\nfile:///tmp/hello%20world\r\nfile://localhost/tmp/%ff%23+\nfile:/a\n",
        )
        .unwrap();
        assert_eq!(
            files,
            [
                PathBuf::from("/tmp/hello world"),
                PathBuf::from(OsString::from_vec(b"/tmp/\xff#+".to_vec())),
                PathBuf::from("/a")
            ]
        );
        for invalid in [
            "",
            "# no files\n",
            "https://example.org/",
            "file:relative",
            "file:///good\nfile://server/share",
            "file:///a%00",
            "file:/bad%F",
            "file:///a?b",
            "file:///x%GG",
        ] {
            assert!(local_files(invalid.as_bytes()).is_none(), "{invalid}");
        }
    }
}
