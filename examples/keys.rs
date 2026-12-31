//! A pretend keyboard for testing on a hidden desktop. Reads a keymap file, then steps such as
//! `+125 +31 700 -31 -125`: press key 125, press key 31, wait 700 ms, let go of both.
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, Proxy, QueueHandle,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    },
    protocols_misc::zwp_virtual_keyboard_v1::client::{
        zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Manager,
        zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Keyboard,
    },
};
use std::{fs::File, os::fd::AsFd, thread::sleep, time::Duration};

const SUPER: u32 = 125;
const SUPER_IS_DOWN: u32 = 1 << 6;

struct Nothing;

macro_rules! ignore_events {
    ($($object:ty, $data:ty);*) => {$(
        impl Dispatch<$object, $data> for Nothing {
            fn event(_: &mut Self, _: &$object, _: <$object as Proxy>::Event, _: &$data, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore_events!(WlRegistry, GlobalListContents; WlSeat, (); Manager, (); Keyboard, ());

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let keymap = File::open(&args[0]).unwrap();
    let conn = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<Nothing>(&conn).unwrap();
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).unwrap();
    let manager: Manager = globals.bind(&qh, 1..=1, ()).unwrap();
    let keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
    keyboard.keymap(1, keymap.as_fd(), keymap.metadata().unwrap().len() as u32);
    queue.roundtrip(&mut Nothing).unwrap();
    sleep(Duration::from_millis(500));
    for step in &args[1..] {
        let number: u32 = step.trim_start_matches(['+', '-']).parse().unwrap();
        if step.starts_with(['+', '-']) {
            let down = u32::from(step.starts_with('+'));
            keyboard.key(0, number, down);
            if number == SUPER {
                keyboard.modifiers(down * SUPER_IS_DOWN, 0, 0, 0);
            }
            queue.roundtrip(&mut Nothing).unwrap();
            sleep(Duration::from_millis(60));
        } else {
            sleep(Duration::from_millis(number.into()));
        }
    }
}
