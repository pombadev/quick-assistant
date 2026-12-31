//! Tells where the mouse is anywhere on the desktop, so the robot can watch it. A desktop that does not offer
//! this only tells about the mouse while it is over the assistant's own windows.
use crate::App;
use crate::panel::Quiet;
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{
            Connection, QueueHandle,
            globals::GlobalList,
            protocol::{
                wl_output::{Transform, WlOutput},
                wl_pointer::WlPointer,
            },
        },
        protocols::ext::{
            image_capture_source::v1::client::{
                ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
                ext_output_image_capture_source_manager_v1::{
                    self, ExtOutputImageCaptureSourceManagerV1,
                },
            },
            image_copy_capture::v1::client::{
                ext_image_copy_capture_cursor_session_v1::{
                    self, ExtImageCopyCaptureCursorSessionV1,
                },
                ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1},
            },
        },
    },
};

/// How near the mouse must be before the robot no longer turns all the way toward it.
const NEAR: f32 = 170.0;

pub struct MouseOn(WlOutput);

macro_rules! ignore_events {
    ($($object:ty, $event:ty);*) => {$(
        impl Dispatch2<$object, App> for Quiet {
            fn event(&self, _: &mut App, _: &$object, _: $event, _: &Connection, _: &QueueHandle<App>) {}
        }
    )*};
}
ignore_events!(
    ExtImageCaptureSourceV1, ext_image_capture_source_v1::Event;
    ExtOutputImageCaptureSourceManagerV1, ext_output_image_capture_source_manager_v1::Event;
    ExtImageCopyCaptureManagerV1, ext_image_copy_capture_manager_v1::Event
);

impl Dispatch2<ExtImageCopyCaptureCursorSessionV1, App> for MouseOn {
    fn event(
        &self,
        app: &mut App,
        _: &ExtImageCopyCaptureCursorSessionV1,
        event: ext_image_copy_capture_cursor_session_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let ext_image_copy_capture_cursor_session_v1::Event::Position { x, y } = event {
            if let Some(watch) = &mut app.mouse_watch {
                watch.has_told = true;
            }
            app.mouse_is_on(&self.0, (x as f32, y as f32));
        }
    }
}

/// Only the position is asked for, never a picture.
pub struct MouseWatch {
    sources: ExtOutputImageCaptureSourceManagerV1,
    captures: ExtImageCopyCaptureManagerV1,
    sessions: Vec<ExtImageCopyCaptureCursorSessionV1>,
    /// Some desktops offer this but never say anything.
    has_told: bool,
}

impl MouseWatch {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<Self> {
        Some(Self {
            sources: globals.bind(qh, 1..=1, Quiet).ok()?,
            captures: globals.bind(qh, 1..=1, Quiet).ok()?,
            sessions: vec![],
            has_told: false,
        })
    }

    pub fn has_told(&self) -> bool {
        self.has_told
    }

    pub fn watch(&mut self, screens: Vec<WlOutput>, pointer: &WlPointer, qh: &QueueHandle<App>) {
        if self.sessions.len() == screens.len() {
            return;
        }
        self.stop();
        for screen in screens {
            let source = self.sources.create_source(&screen, qh, Quiet);
            self.sessions
                .push(self.captures.create_pointer_cursor_session(
                    &source,
                    pointer,
                    qh,
                    MouseOn(screen),
                ));
            source.destroy();
        }
    }

    pub fn stop(&mut self) {
        for session in self.sessions.drain(..) {
            session.destroy();
        }
    }
}

/// A screen's own pixels for each unit the desktop counts in.
pub fn pixels_per_unit(mode: (i32, i32), transform: Transform, logical_width: f32) -> f32 {
    let on_its_side = matches!(
        transform,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    );
    let width = if on_its_side { mode.1 } else { mode.0 };
    width as f32 / logical_width
}

/// Which way to look to see the mouse: -1 to 1 for left to right and up to down.
pub fn direction(face: (f32, f32), mouse: (f32, f32)) -> (f32, f32) {
    let (x, y) = (mouse.0 - face.0, mouse.1 - face.1);
    let far = (x * x + y * y + NEAR * NEAR).sqrt();
    (x / far, y / far)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_toward_the_mouse() {
        let face = (1000.0, 1000.0);
        assert_eq!(direction(face, face), (0.0, 0.0));
        let (x, y) = direction(face, (-4000.0, 1000.0));
        assert!(x < -0.99 && y == 0.0);
        let (x, y) = direction(face, (1100.0, 900.0));
        assert!(
            (0.3..0.7).contains(&x) && (x + y).abs() < 0.001,
            "turns only a little for a near mouse"
        );
    }

    #[test]
    fn knows_the_scaling_of_a_screen() {
        assert_eq!(
            pixels_per_unit((2880, 1800), Transform::Normal, 2304.0),
            1.25
        );
        assert_eq!(pixels_per_unit((2560, 1440), Transform::_90, 1440.0), 1.0);
    }
}
