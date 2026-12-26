//! Receive XDND directly via a standard XdndProxy. The window stays owned by
//! winit. Neither its X event queue nor ordinary pointer events are consumed.
use super::{
    Channel, DropEffect, FileDragEvent, MAX_URI_BYTES, Proxy, Wake, WindowId, Worker, local_files,
};
use sui_core::Point;
use x11rb::{
    connection::Connection,
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    Atoms: Cookies {
        XdndProxy, XdndAware, XdndEnter, XdndPosition, XdndLeave, XdndDrop,
        XdndStatus, XdndFinished, XdndActionCopy, XdndSelection, XdndTypeList,
        INCR, SUI_FILE_OFFER, UriList: b"text/uri-list",
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Destination {
    conn: RustConnection,
    atoms: Atoms,
    window: Window,
    proxy: Window,
    root: Window,
    id: WindowId,
}

struct Offer {
    source: Window,
    supported: bool,
    position: Option<Point>,
    timestamp: Option<Timestamp>,
    incremental: Option<Vec<u8>>,
    entered: bool,
}

pub(super) fn register(window: Window, id: WindowId, events: Proxy) -> Option<Worker> {
    let destination = Destination::new(window, id).ok()?;
    Worker::start(events, true, move |ui| destination.run(ui))
}

impl Destination {
    fn new(window: Window, id: WindowId) -> Result<Self> {
        let (conn, _) = RustConnection::connect(None)?;
        let atoms = Atoms::new(&conn)?.reply()?;
        let root = conn.get_geometry(window)?.reply()?.root;
        let proxy = conn.generate_id()?;
        conn.create_window(
            0,
            proxy,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        conn.change_property32(
            PropMode::REPLACE,
            proxy,
            atoms.XdndAware,
            AtomEnum::ATOM,
            &[5],
        )?
        .check()?;
        for target in [proxy, window] {
            conn.change_property32(
                PropMode::REPLACE,
                target,
                atoms.XdndProxy,
                AtomEnum::WINDOW,
                &[proxy],
            )?
            .check()?;
        }
        Ok(Self {
            conn,
            atoms,
            window,
            proxy,
            root,
            id,
        })
    }

    fn send(&self, source: Window, kind: Atom, words: [u32; 5]) -> Result<()> {
        let message = ClientMessageEvent::new(32, source, kind, words);
        self.conn
            .send_event(false, source, EventMask::NO_EVENT, message)?;
        self.conn.flush()?;
        Ok(())
    }

    fn status(&self, source: Window, effect: DropEffect) -> Result<()> {
        let accept = effect == DropEffect::Copy;
        // Bit 1 requests positions even inside the same target rectangle.
        self.send(
            source,
            self.atoms.XdndStatus,
            [
                self.window,
                2 | u32::from(accept),
                0,
                0,
                if accept { self.atoms.XdndActionCopy } else { 0 },
            ],
        )
    }

    fn enter(&self, words: [u32; 5]) -> Result<Offer> {
        let source = words[0];
        let version = words[1] >> 24;
        let uris = if words[1] & 1 == 0 {
            words[2..].contains(&self.atoms.UriList)
        } else {
            self.conn
                .get_property(
                    false,
                    source,
                    self.atoms.XdndTypeList,
                    AtomEnum::ATOM,
                    0,
                    4096,
                )?
                .reply()?
                .value32()
                .is_some_and(|mut types| types.any(|atom| atom == self.atoms.UriList))
        };
        self.conn.change_window_attributes(
            source,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?;
        self.conn.flush()?;
        Ok(Offer {
            source,
            supported: version >= 3 && uris,
            position: None,
            timestamp: None,
            incremental: None,
            entered: false,
        })
    }

    fn position(&self, ui: &Channel, offer: &mut Offer, words: [u32; 5]) -> Result<()> {
        if !offer.supported {
            return self.status(offer.source, DropEffect::None);
        }
        let (x, y) = ((words[2] >> 16) as i16, words[2] as i16);
        let local = self
            .conn
            .translate_coordinates(self.root, self.window, x, y)?
            .reply()?;
        let point = Point::new(f32::from(local.dst_x), f32::from(local.dst_y));
        offer.position = Some(point);
        if offer.entered {
            return self.status(offer.source, ui.send(self.id, FileDragEvent::Move(point)));
        }
        if offer.timestamp.is_none() {
            offer.timestamp = Some(words[3]);
            self.conn.convert_selection(
                self.proxy,
                self.atoms.XdndSelection,
                self.atoms.UriList,
                self.atoms.SUI_FILE_OFFER,
                words[3],
            )?;
            self.conn.flush()?;
        }
        Ok(())
    }

    fn selection(&self, ui: &Channel, offer: &mut Offer) -> Result<()> {
        let reply = self
            .conn
            .get_property(
                true,
                self.proxy,
                self.atoms.SUI_FILE_OFFER,
                AtomEnum::ANY,
                0,
                (MAX_URI_BYTES / 4) as u32,
            )?
            .reply()?;
        if reply.type_ == self.atoms.INCR && offer.incremental.is_none() {
            offer.incremental = Some(Vec::new());
            return Ok(());
        }
        if reply.type_ != self.atoms.UriList || reply.format != 8 || reply.bytes_after != 0 {
            offer.supported = false;
            return self.status(offer.source, DropEffect::None);
        }
        if let Some(bytes) = offer.incremental.as_mut()
            && !reply.value.is_empty()
        {
            if bytes.len() + reply.value.len() > MAX_URI_BYTES {
                offer.supported = false;
                offer.incremental = None;
                return self.status(offer.source, DropEffect::None);
            }
            bytes.extend(reply.value);
            return Ok(());
        }
        let data = offer.incremental.take().unwrap_or(reply.value);
        let Some(paths) = local_files(&data) else {
            offer.supported = false;
            return self.status(offer.source, DropEffect::None);
        };
        let Some(position) = offer.position else {
            return Ok(());
        };
        offer.entered = true;
        self.status(
            offer.source,
            ui.send(self.id, FileDragEvent::Enter { paths, position }),
        )
    }

    fn end(&self, ui: &Channel, offer: Offer, drop: bool) -> Result<()> {
        let _ = self.conn.change_window_attributes(
            offer.source,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
        );
        if drop {
            // XDND has no separate drop coordinates. Use the last position
            // acknowledged to this source, never the last mouse-move event.
            let accepted = offer.entered
                && offer
                    .position
                    .is_some_and(|p| ui.send(self.id, FileDragEvent::Drop(p)) == DropEffect::Copy);
            self.send(
                offer.source,
                self.atoms.XdndFinished,
                [
                    self.window,
                    u32::from(accepted),
                    if accepted {
                        self.atoms.XdndActionCopy
                    } else {
                        0
                    },
                    0,
                    0,
                ],
            )?;
        } else if offer.entered {
            ui.send(self.id, FileDragEvent::Leave);
        }
        self.conn.flush()?;
        Ok(())
    }

    fn handle(&self, ui: &Channel, current: &mut Option<Offer>, event: Event) -> Result<()> {
        let a = &self.atoms;
        match event {
            Event::ClientMessage(message)
                if message.format == 32
                    && (message.window == self.window || message.window == self.proxy) =>
            {
                let words = message.data.as_data32();
                let kind = message.type_;
                if kind == a.XdndEnter {
                    if let Some(old) = current.take() {
                        self.end(ui, old, false)?;
                    }
                    *current = Some(self.enter(words)?);
                } else if let Some(offer) = current.as_mut()
                    && offer.source == words[0]
                {
                    if kind == a.XdndPosition {
                        self.position(ui, offer, words)?;
                    } else if kind == a.XdndDrop || kind == a.XdndLeave {
                        self.end(ui, current.take().unwrap(), kind == a.XdndDrop)?;
                    }
                }
            }
            Event::SelectionNotify(s)
                if s.requestor == self.proxy
                    && s.selection == a.XdndSelection
                    && s.target == a.UriList =>
            {
                if let Some(offer) = current.as_mut()
                    && !offer.entered
                    && offer.timestamp == Some(s.time)
                {
                    if s.property == a.SUI_FILE_OFFER {
                        self.selection(ui, offer)?;
                    } else {
                        offer.supported = false;
                        self.status(offer.source, DropEffect::None)?;
                    }
                }
            }
            Event::PropertyNotify(p)
                if p.window == self.proxy
                    && p.atom == a.SUI_FILE_OFFER
                    && p.state == Property::NEW_VALUE =>
            {
                if let Some(offer) = current.as_mut()
                    && offer.incremental.is_some()
                {
                    self.selection(ui, offer)?;
                }
            }
            Event::DestroyNotify(d)
                if current
                    .as_ref()
                    .is_some_and(|offer| offer.source == d.window) =>
            {
                self.end(ui, current.take().unwrap(), false)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn run(self, ui: Channel) {
        let mut current = None;
        while let Ok(event) = self.conn.poll_for_event() {
            if let Some(event) = event {
                if self.handle(&ui, &mut current, event).is_err()
                    && let Some(old) = current.take()
                {
                    let _ = self.end(&ui, old, false);
                }
            } else {
                match ui.wait(self.conn.stream()) {
                    Some(Wake::Display) => {}
                    Some(Wake::Feedback(id, effect)) => {
                        if let Some(offer) = &current
                            && offer.entered
                            && id == self.id
                        {
                            let _ = self.status(offer.source, effect);
                        }
                    }
                    None => break,
                }
            }
        }
        if let Some(old) = current {
            let _ = self.end(&ui, old, false);
        }
    }
}

impl Drop for Destination {
    fn drop(&mut self) {
        // Let the original winit destination resume if the native listener
        // is torn down. Closing this connection destroys our proxy.
        let _ = self.conn.delete_property(self.window, self.atoms.XdndProxy);
        let _ = self.conn.flush();
    }
}
