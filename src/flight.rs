//! The box shrinking into the robot's head, or growing out of it.
use crate::App;
use crate::panel::{Panel, Screen, Spot, Touch};
use smithay_client_toolkit::{
    reexports::client::{QueueHandle, protocol::wl_output::WlOutput},
    shell::wlr_layer::{Anchor, KeyboardInteractivity},
};
use std::time::{Duration, Instant};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

const LASTS: Duration = Duration::from_millis(240);
const SMALLEST: f32 = 0.05;
const ROOM_AROUND_HEAD: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    IntoHead,
    OutOfHead,
}

/// Counted from the top left corner of the screen.
pub struct Route {
    pub corner: (f32, f32),
    pub size: (f32, f32),
    pub head: (f32, f32),
    pub way: Way,
}

pub struct Flight {
    pub panel: Panel,
    pub way: Way,
    picture: Pixmap,
    /// Counted from the top left corner of its own window.
    route: Route,
    began: Option<Instant>,
}

impl Flight {
    pub fn open(
        screen: &Screen,
        qh: &QueueHandle<App>,
        output: &WlOutput,
        picture: Pixmap,
        route: Route,
        scale: f32,
    ) -> Option<Self> {
        let (corner, size, head) = (route.corner, route.size, route.head);
        let left = corner.0.min(head.0 - ROOM_AROUND_HEAD).floor();
        let top = corner.1.min(head.1 - ROOM_AROUND_HEAD).floor();
        let right = (corner.0 + size.0).max(head.0 + ROOM_AROUND_HEAD).ceil();
        let bottom = (corner.1 + size.1).max(head.1 + ROOM_AROUND_HEAD).ceil();
        let spot = Spot {
            anchor: Anchor::TOP | Anchor::LEFT,
            margin: (top as i32, 0, 0, left as i32),
        };
        let window = ((right - left) as u32, (bottom - top) as u32);
        let mut panel = Panel::open(
            screen,
            qh,
            Some(output),
            window,
            &spot,
            KeyboardInteractivity::None,
            &Touch::Nowhere,
        )?;
        panel.scale = scale;
        let inside = |(x, y): (f32, f32)| (x - left, y - top);
        let route = Route {
            corner: inside(corner),
            head: inside(head),
            ..route
        };
        Some(Self {
            panel,
            way: route.way,
            picture,
            route,
            began: None,
        })
    }

    pub fn has_begun(&self) -> bool {
        self.began.is_some()
    }

    pub fn is_over(&self) -> bool {
        self.began.is_some_and(|began| began.elapsed() >= LASTS)
    }

    pub fn draw(&mut self, qh: &QueueHandle<App>) {
        let began = *self.began.get_or_insert_with(Instant::now);
        let part = (began.elapsed().as_secs_f32() / LASTS.as_secs_f32()).min(1.0);
        let (size, (left, top), opacity) = self.route.at(part);
        let picture = &self.picture;
        let pixels_per_unit = picture.width() as f32 / self.route.size.0;
        self.panel.show(qh, |canvas, scale| {
            let zoom = size * scale / pixels_per_unit;
            let place = Transform::from_row(zoom, 0.0, 0.0, zoom, left * scale, top * scale);
            let paint = PixmapPaint {
                opacity,
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            };
            canvas.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
        });
    }
}

impl Route {
    /// How large the box is, where its top left corner is and how solid it looks.
    fn at(&self, part: f32) -> (f32, (f32, f32), f32) {
        let to_head = match self.way {
            Way::IntoHead => part * part,
            Way::OutOfHead => (1.0 - part).powi(3),
        };
        let size = 1.0 - to_head * (1.0 - SMALLEST);
        let middle = |corner: f32, length: f32, head: f32| {
            let start = corner + length / 2.0;
            start + (head - start) * to_head - length * size / 2.0
        };
        let left = middle(self.corner.0, self.size.0, self.head.0);
        let top = middle(self.corner.1, self.size.1, self.head.1);
        (size, (left, top), ((1.0 - to_head) / 0.3).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_from_its_place_into_the_head_and_back() {
        for (way, at_box, at_head) in [(Way::IntoHead, 0.0, 1.0), (Way::OutOfHead, 1.0, 0.0)] {
            let route = Route {
                corner: (10.0, 200.0),
                size: (540.0, 100.0),
                head: (620.0, 60.0),
                way,
            };
            assert_eq!(route.at(at_box), (1.0, (10.0, 200.0), 1.0));
            let (size, (left, top), opacity) = route.at(at_head);
            let middle = (left + 270.0 * size, top + 50.0 * size);
            assert!(
                (middle.0 - 620.0).abs() < 0.01 && (middle.1 - 60.0).abs() < 0.01,
                "{middle:?}"
            );
            assert!(size < 0.06 && opacity == 0.0);
        }
    }
}
