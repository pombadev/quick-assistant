//! A pretend mouse for testing on a hidden desktop: `click WIDTH HEIGHT X,Y [X,Y ...]` clicks each spot,
//! `X,Y:X,Y[:X,Y ...]` drags from the first through the others, and `X,Y~STEPS` turns the wheel there.
use smithay_client_toolkit::reexports::{
    client::{
        Connection, Dispatch, QueueHandle,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_pointer::{Axis, ButtonState},
            wl_registry::WlRegistry,
        },
    },
    protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Mouse,
    },
};
use std::{thread::sleep, time::Duration};

struct Nothing;

macro_rules! ignore_events {
    ($($object:ty, $data:ty);*) => {$(
        impl Dispatch<$object, $data> for Nothing {
            fn event(
                _: &mut Self,
                _: &$object,
                _: <$object as smithay_client_toolkit::reexports::client::Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore_events!(WlRegistry, GlobalListContents; Manager, (); Mouse, ());

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (width, height): (u32, u32) = (args[0].parse().unwrap(), args[1].parse().unwrap());
    let conn = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<Nothing>(&conn).unwrap();
    let qh = queue.handle();
    let manager: Manager = globals.bind(&qh, 1..=1, ()).unwrap();
    let mouse = manager.create_virtual_pointer(None, &qh, ());
    let pause = |queue: &mut smithay_client_toolkit::reexports::client::EventQueue<Nothing>| {
        queue.roundtrip(&mut Nothing).unwrap();
        sleep(Duration::from_millis(300));
    };
    pause(&mut queue);
    for spot in &args[2..] {
        let place = |text: &str| -> (u32, u32) {
            let (x, y) = text.split_once(',').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        };
        let (spot, steps) = spot
            .split_once('~')
            .map_or((spot.as_str(), 0), |(spot, steps)| {
                (spot, steps.parse().unwrap())
            });
        let path: Vec<(u32, u32)> = spot.split(':').map(place).collect();
        let (x, y) = path[0];
        for nudge in [2, 0] {
            mouse.motion_absolute(0, x + nudge, y, width, height);
            mouse.frame();
            pause(&mut queue);
        }
        for _ in 0..i32::abs(steps) {
            mouse.axis(0, Axis::VerticalScroll, 15.0 * f64::from(steps.signum()));
            mouse.frame();
            pause(&mut queue);
        }
        if steps != 0 {
            continue;
        }
        for state in [ButtonState::Pressed, ButtonState::Released] {
            mouse.button(0, 0x110, state);
            mouse.frame();
            pause(&mut queue);
            for leg in path.windows(2).filter(|_| state == ButtonState::Pressed) {
                let ((x, y), (to_x, to_y)) = (leg[0], leg[1]);
                for step in 1..=60 {
                    let between =
                        |a: u32, b: u32| (a as i64 + (b as i64 - a as i64) * step / 60) as u32;
                    mouse.motion_absolute(0, between(x, to_x), between(y, to_y), width, height);
                    mouse.frame();
                    queue.roundtrip(&mut Nothing).unwrap();
                    sleep(Duration::from_millis(8));
                }
                pause(&mut queue);
            }
        }
    }
    pause(&mut queue);
}
