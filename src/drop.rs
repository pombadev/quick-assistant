//! Files dragged from a file manager and dropped on the assistant.
use crate::attach::dropped_files;
use crate::{App, Event};
use smithay_client_toolkit::{
    data_device_manager::{
        DataDeviceManagerState,
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
    },
    reexports::client::{
        Connection, QueueHandle,
        globals::GlobalList,
        protocol::{
            wl_data_device::WlDataDevice, wl_data_device_manager::DndAction, wl_seat::WlSeat,
            wl_surface::WlSurface,
        },
    },
};
use std::io::Read;

const FILE_LIST: &str = "text/uri-list";

pub struct Drops {
    manager: DataDeviceManagerState,
    device: Option<DataDevice>,
}

impl Drops {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Self> {
        Some(Self {
            manager: DataDeviceManagerState::bind(globals, qh).ok()?,
            device: None,
        })
    }

    pub fn listen(&mut self, seat: &WlSeat, qh: &QueueHandle<App>) {
        self.device = Some(self.manager.get_data_device(qh, seat));
    }

    fn offer(&self) -> Option<DragOffer> {
        self.device.as_ref()?.data().drag_offer().filter(|offer| {
            offer.with_mime_types(|kinds| kinds.iter().any(|kind| kind == FILE_LIST))
        })
    }
}

impl App {
    fn dragged_files(&self) -> Option<DragOffer> {
        self.drops.as_ref()?.offer()
    }
}

impl DataDeviceHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataDevice,
        _: f64,
        _: f64,
        _: &WlSurface,
    ) {
        if let Some(offer) = self.dragged_files() {
            offer.accept_mime_type(offer.serial, Some(FILE_LIST.into()));
            offer.set_actions(DndAction::Copy, DndAction::Copy);
            self.dropping = true;
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.dropping = false;
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.dropping = false;
        let Some(offer) = self.dragged_files() else {
            return;
        };
        let Ok(mut pipe) = offer.receive(FILE_LIST.into()) else {
            return offer.destroy();
        };
        let events = self.events.clone();
        std::thread::spawn(move || {
            let mut list = vec![];
            let _ = pipe.read_to_end(&mut list);
            if !offer.selected_action.is_empty() {
                offer.finish();
            }
            offer.destroy();
            let _ = events.send(Event::Dropped(dropped_files(&String::from_utf8_lossy(
                &list,
            ))));
        });
    }
}

impl DataOfferHandler for App {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}
