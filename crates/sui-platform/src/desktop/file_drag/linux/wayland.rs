//! One data device per seat on winit's display. A second Wayland queue
//! handles just the objects created here, never winit's surface events.
use super::{
    Channel, DropEffect, FileDragEvent, MAX_URI_BYTES, Proxy, Window, WindowId, Worker, local_files,
};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{OFlags, fcntl_setfl},
    pipe::{PipeFlags, pipe_with},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    os::fd::AsFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use sui_core::Point;
use wayland_client::{
    Connection as Client, Dispatch, Proxy as _, QueueHandle, WEnum,
    backend::{Backend, WaylandError},
    delegate_noop, event_created_child,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::{self, WlDataOffer},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

const URI_LIST: &str = "text/uri-list";
type Windows = Arc<Mutex<HashMap<usize, WindowId>>>;

pub(super) struct Connection {
    worker: Worker,
    windows: Windows,
}

pub(in crate::desktop) struct Surface {
    connection: Arc<Connection>,
    address: usize,
}

impl Surface {
    pub(super) fn worker(&self) -> &Worker {
        &self.connection.worker
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.connection
            .windows
            .lock()
            .unwrap()
            .remove(&self.address);
    }
}

impl Connection {
    pub(super) fn new(window: &Window, proxy: Proxy) -> Option<Arc<Self>> {
        let RawDisplayHandle::Wayland(handle) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: a Surface registration owns this connection and is dropped
        // before its winit window. Dropping the last one stops and joins the
        // worker, including every clone of the borrowed display backend.
        let client = Client::from_backend(unsafe {
            Backend::from_foreign_display(handle.display.as_ptr().cast())
        });
        let windows = Windows::default();
        let registry = windows.clone();
        let worker = Worker::start(proxy, false, move |ui| run(client, registry, ui))?;
        Some(Arc::new(Self { windows, worker }))
    }

    pub(super) fn register(self: &Arc<Self>, address: usize, id: WindowId) -> Surface {
        self.windows.lock().unwrap().insert(address, id);
        Surface {
            address,
            connection: self.clone(),
        }
    }
}

struct Seat {
    seat: WlSeat,
    device: Option<WlDataDevice>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(device) = self.device.take()
            && device.version() >= 2
        {
            device.release();
        }
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

struct State {
    windows: Windows,
    ui: Channel,
    seats: HashMap<u32, Seat>,
    manager: Option<WlDataDeviceManager>,
    drag: Option<Drag>,
}

struct Drag {
    seat: u32,
    window: WindowId,
    position: Point,
    serial: u32,
    offer: WlDataOffer,
    transfer: Option<(File, Vec<u8>)>,
    accepted: Option<bool>,
}

impl Drag {
    fn update(&mut self, ui: &Channel, event: FileDragEvent) {
        self.set_effect(ui.send(self.window, event));
    }

    fn set_effect(&mut self, effect: DropEffect) {
        let copy = effect == DropEffect::Copy;
        if self.accepted == Some(copy) {
            return;
        }
        self.accepted = Some(copy);
        self.offer
            .accept(self.serial, copy.then(|| URI_LIST.to_owned()));
        if self.offer.version() >= 3 {
            let action = if copy {
                DndAction::Copy
            } else {
                DndAction::empty()
            };
            self.offer.set_actions(action, action);
        }
    }

    fn read(&mut self, ui: &Channel) -> io::Result<()> {
        let Some((file, data)) = &mut self.transfer else {
            return Ok(());
        };
        let limit = MAX_URI_BYTES + 1 - data.len();
        let result = file.take(limit as u64).read_to_end(data);
        if data.len() > MAX_URI_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        match result {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        let Some(paths) = local_files(data) else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        self.transfer = None;
        self.update(
            ui,
            FileDragEvent::Enter {
                position: self.position,
                paths,
            },
        );
        Ok(())
    }

    fn finish(self, ui: &Channel, dropped: bool) {
        if self.accepted.is_some() {
            let copy = self.offer.version() < 3
                || self
                    .offer
                    .data::<Offer>()
                    .is_some_and(|info| info.copy.load(Ordering::Relaxed));
            if dropped && copy && self.accepted == Some(true) {
                if ui.send(self.window, FileDragEvent::Drop(self.position)) == DropEffect::Copy
                    && self.offer.version() >= 3
                {
                    self.offer.finish();
                }
            } else {
                ui.send(self.window, FileDragEvent::Leave);
            }
        }
        self.offer.destroy();
    }
}

impl State {
    fn leave(&mut self) {
        if let Some(drag) = self.drag.take() {
            drag.finish(&self.ui, false);
        }
    }

    fn connect(&mut self, qh: &QueueHandle<Self>) {
        if let Some(manager) = &self.manager {
            for (&id, seat) in &mut self.seats {
                if seat.device.is_none() {
                    seat.device = Some(manager.get_data_device(&seat.seat, qh, id));
                }
            }
        }
    }
}

fn run(client: Client, windows: Windows, ui: Channel) {
    let mut queue = client.new_event_queue::<State>();
    let _registry = client.display().get_registry(&queue.handle(), ());
    let mut state = State {
        windows,
        ui,
        seats: HashMap::new(),
        manager: None,
        drag: None,
    };
    loop {
        if state.ui.stop.load(Ordering::Acquire) || queue.dispatch_pending(&mut state).is_err() {
            break;
        }
        let display = match client.flush() {
            Ok(()) => PollFlags::IN,
            Err(WaylandError::Io(err)) if err.kind() == io::ErrorKind::WouldBlock => {
                PollFlags::IN | PollFlags::OUT
            }
            Err(WaylandError::Io(err)) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let Some(read) = queue.prepare_read() else {
            continue;
        };
        let transfer = state.drag.as_ref().and_then(|drag| drag.transfer.as_ref());
        let mut fds = [
            PollFd::new(&client, display),
            PollFd::new(&state.ui.socket, PollFlags::IN),
            transfer.map_or_else(
                || PollFd::new(&client, PollFlags::empty()),
                |(file, _)| PollFd::new(file, PollFlags::IN),
            ),
        ];
        let count = if transfer.is_some() { 3 } else { 2 };
        match poll(&mut fds[..count], None) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
            _ => {}
        }
        if state.ui.stop.load(Ordering::Acquire)
            || fds[0]
                .revents()
                .intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL)
        {
            break;
        }
        // Never hold a synchronized display read while waiting for the UI.
        if fds[0].revents().contains(PollFlags::IN) {
            match read.read() {
                Ok(_) => {}
                Err(WaylandError::Io(err))
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => break,
            }
        } else {
            drop(read);
        }
        let transfer_ready = !fds[2].revents().is_empty();
        if fds[1].revents().contains(PollFlags::IN)
            && let Some((window, effect)) = state.ui.take_feedback()
            && let Some(drag) = &mut state.drag
            && drag.window == window
            && drag.accepted.is_some()
        {
            drag.set_effect(effect);
        }
        if transfer_ready
            && let Some(drag) = &mut state.drag
            && drag.read(&state.ui).is_err()
        {
            state.leave();
        }
    }
    state.leave();
    state.seats.clear();
    let _ = client.flush();
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Client,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                if interface == WlDataDeviceManager::interface().name {
                    state.manager = Some(registry.bind(name, version.min(3), qh, ()));
                } else if interface == WlSeat::interface().name {
                    state.seats.insert(
                        name,
                        Seat {
                            seat: registry.bind(name, version.min(5), qh, ()),
                            device: None,
                        },
                    );
                } else {
                    return;
                }
                state.connect(qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if state.drag.as_ref().is_some_and(|d| d.seat == name) {
                    state.leave();
                }
                state.seats.remove(&name);
            }
            _ => {}
        }
    }
}

delegate_noop!(State:ignore WlSeat);
delegate_noop!(State:ignore WlDataDeviceManager);

#[derive(Default)]
struct Offer {
    uris: AtomicBool,
    copy: AtomicBool,
    unsupported: AtomicBool,
}

impl Dispatch<WlDataOffer, Offer> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        info: &Offer,
        _: &Client,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } if mime_type == URI_LIST => {
                info.uris.store(true, Ordering::Relaxed)
            }
            wl_data_offer::Event::SourceActions { source_actions } => {
                let supported =
                    matches!(source_actions, WEnum::Value(a) if a.contains(DndAction::Copy));
                info.unsupported.store(!supported, Ordering::Relaxed);
            }
            wl_data_offer::Event::Action { dnd_action } => info.copy.store(
                dnd_action == WEnum::Value(DndAction::Copy),
                Ordering::Relaxed,
            ),
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, u32> for State {
    event_created_child!(State, WlDataDevice, [0 => (WlDataOffer, Offer::default())]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        seat: &u32,
        _: &Client,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        match event {
            Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                state.leave();
                let Some(offer) = id else {
                    return;
                };
                let window = state
                    .windows
                    .lock()
                    .unwrap()
                    .get(&(surface.id().as_ptr() as usize))
                    .copied();
                let supported = offer.data::<Offer>().is_some_and(|o| {
                    o.uris.load(Ordering::Relaxed) && !o.unsupported.load(Ordering::Relaxed)
                });
                let Some(window) = window.filter(|_| supported) else {
                    offer.accept(serial, None);
                    offer.destroy();
                    return;
                };
                let Ok((reader, writer)) = pipe_with(PipeFlags::CLOEXEC) else {
                    offer.destroy();
                    return;
                };
                if fcntl_setfl(&reader, OFlags::NONBLOCK).is_err() {
                    offer.destroy();
                    return;
                }
                offer.receive(URI_LIST.to_owned(), writer.as_fd());
                state.drag = Some(Drag {
                    window,
                    seat: *seat,
                    serial,
                    offer,
                    position: Point::new(x as f32, y as f32),
                    transfer: Some((reader.into(), Vec::new())),
                    accepted: None,
                });
            }
            Event::Motion { x, y, .. } => {
                if let Some(drag) = &mut state.drag
                    && drag.seat == *seat
                {
                    drag.position = Point::new(x as f32, y as f32);
                    if drag.transfer.is_none() {
                        drag.update(&state.ui, FileDragEvent::Move(drag.position));
                    }
                }
            }
            Event::Drop | Event::Leave
                if state.drag.as_ref().is_some_and(|drag| drag.seat == *seat) =>
            {
                if let Some(drag) = state.drag.take() {
                    drag.finish(&state.ui, matches!(event, Event::Drop));
                }
            }
            // Clipboard offers belong to the separate clipboard integration.
            Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }
}
