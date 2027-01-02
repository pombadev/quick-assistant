//! Finished pictures of parts that look the same for a while, so that their outlines are not worked out again.
use tiny_skia::{Pixmap, PixmapMut, Transform};

/// Lines on a tiny part are drawn wider than they should be, by up to this much.
const THIN_LINE: i32 = 2;

/// A part of a picture, in pixels.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn whole(width: i32, height: i32) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }

    /// Everything a box covers once it is put in its place.
    pub fn of(around: (f32, f32, f32, f32), place: Transform) -> Self {
        let (left, top, right, bottom) = around;
        let mut corners = [(left, top), (right, top), (left, bottom), (right, bottom)]
            .map(tiny_skia::Point::from);
        place.map_points(&mut corners);
        let least =
            |of: fn(&tiny_skia::Point) -> f32| corners.iter().map(of).fold(f32::MAX, f32::min);
        let most =
            |of: fn(&tiny_skia::Point) -> f32| corners.iter().map(of).fold(f32::MIN, f32::max);
        Self {
            left: least(|p| p.x).floor() as i32,
            top: least(|p| p.y).floor() as i32,
            right: most(|p| p.x).ceil() as i32,
            bottom: most(|p| p.y).ceil() as i32,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn with(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn grown(self, by: i32) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    pub fn inside(self, width: i32, height: i32) -> Self {
        Self {
            left: self.left.clamp(0, width),
            top: self.top.clamp(0, height),
            right: self.right.clamp(0, width),
            bottom: self.bottom.clamp(0, height),
        }
    }

    /// The bytes of each of its rows, in a picture of this width that it fits in.
    pub fn rows(self, bytes: &mut [u8], width: i32) -> impl Iterator<Item = &mut [u8]> {
        let rows = (self.bottom - self.top).max(0) as usize;
        let (left, right) = (
            self.left as usize * 4,
            self.right.max(self.left) as usize * 4,
        );
        bytes
            .chunks_exact_mut(width.max(1) as usize * 4)
            .skip(self.top as usize)
            .take(rows)
            .map(move |row| &mut row[left..right])
    }
}

/// Puts a part on the nearest quarter of a pixel. Nobody sees the difference, and the same pictures come back.
pub fn steadied(place: Transform) -> Transform {
    let quarter = |x: f32| (x * 4.0).round() / 4.0;
    Transform {
        tx: quarter(place.tx),
        ty: quarter(place.ty),
        ..place
    }
}

struct Kept<Look> {
    look: Look,
    /// Where on a pixel it was drawn, without the whole pixels.
    place: Transform,
    /// Its top left corner, counted from the whole pixels of its place.
    corner: (i32, i32),
    picture: Pixmap,
}

/// The last few pictures of one part.
pub struct Layer<Look> {
    kept: Vec<Kept<Look>>,
    most: usize,
    oldest: usize,
}

impl<Look: PartialEq> Layer<Look> {
    pub fn new(most: usize) -> Self {
        Self {
            kept: vec![],
            most,
            oldest: 0,
        }
    }

    /// `around` is a box that the part stays within, and `draw` draws it the first time it looks like this.
    pub fn draw(
        &mut self,
        canvas: &mut PixmapMut,
        place: Transform,
        look: Look,
        around: (f32, f32, f32, f32),
        draw: impl FnOnce(&mut PixmapMut, Transform),
    ) -> Area {
        let whole = (place.tx.floor(), place.ty.floor());
        let place = place.post_translate(-whole.0, -whole.1);
        let found = self
            .kept
            .iter()
            .position(|kept| kept.place == place && kept.look == look);
        let at = match found {
            Some(at) => at,
            None => {
                let area = Area::of(around, place).grown(THIN_LINE);
                let size = (area.right - area.left, area.bottom - area.top);
                let Some(mut picture) = Pixmap::new(size.0.max(1) as u32, size.1.max(1) as u32)
                else {
                    return Area::default();
                };
                let to_corner = place.post_translate(-area.left as f32, -area.top as f32);
                draw(&mut picture.as_mut(), to_corner);
                self.keep(Kept {
                    look,
                    place,
                    corner: (area.left, area.top),
                    picture,
                })
            }
        };
        let kept = &self.kept[at];
        let corner = (
            whole.0 as i32 + kept.corner.0,
            whole.1 as i32 + kept.corner.1,
        );
        lay(canvas, &kept.picture, corner)
    }

    fn keep(&mut self, kept: Kept<Look>) -> usize {
        if self.kept.len() < self.most {
            self.kept.push(kept);
            return self.kept.len() - 1;
        }
        let at = self.oldest;
        self.kept[at] = kept;
        self.oldest = (at + 1) % self.most;
        at
    }
}

#[cfg(test)]
impl<Look> Layer<Look> {
    /// Whether the box around the part was too small for it.
    pub fn is_cut_off(&self) -> bool {
        self.kept.iter().any(|kept| {
            let (width, height) = (kept.picture.width(), kept.picture.height());
            let on_edge = |at: u32| {
                let (across, down) = (at % width, at / width);
                across == 0 || across == width - 1 || down == 0 || down == height - 1
            };
            let pixels = (0..).zip(kept.picture.pixels());
            pixels
                .into_iter()
                .any(|(at, pixel)| on_edge(at) && pixel.alpha() > 0)
        })
    }
}

/// A few pixels at once. The numbers are kept small, so that the processor can do them side by side.
fn laid_over<const BYTES: usize>(below: &[u8; BYTES], above: &[u8; BYTES]) -> [u8; BYTES] {
    let shines_through: [u16; BYTES] = std::array::from_fn(|at| 255 - u16::from(above[at | 3]));
    std::array::from_fn(|at| {
        let rest = u16::from(below[at]) * shines_through[at] + 128;
        above[at].wrapping_add(((rest + (rest >> 8)) >> 8) as u8)
    })
}

/// Lays a picture over what is there already.
fn lay(canvas: &mut PixmapMut, picture: &Pixmap, (left, top): (i32, i32)) -> Area {
    let (width, height) = (canvas.width() as i32, canvas.height() as i32);
    let size = (picture.width() as i32, picture.height() as i32);
    let area = Area {
        left,
        top,
        right: left + size.0,
        bottom: top + size.1,
    }
    .inside(width, height);
    if area.is_empty() {
        return Area::default();
    }
    let from = (area.left - left) as usize * 4;
    let rows = picture
        .data()
        .chunks_exact(size.0 as usize * 4)
        .skip((area.top - top) as usize);
    for (below, above) in area.rows(canvas.data_mut(), width).zip(rows) {
        let above = &above[from..from + below.len()];
        let (below, below_rest) = below.as_chunks_mut::<16>();
        let (above, above_rest) = above.as_chunks::<16>();
        for (below, above) in below.iter_mut().zip(above) {
            if *above != [0; 16] {
                *below = laid_over(below, above);
            }
        }
        let rest = below_rest.as_chunks_mut::<4>().0;
        for (below, above) in rest.iter_mut().zip(above_rest.as_chunks().0) {
            *below = laid_over(below, above);
        }
    }
    area
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{Color, Paint, Rect};

    fn square(canvas: &mut PixmapMut, place: Transform) {
        let square = Rect::from_xywh(0.0, 0.0, 4.0, 4.0).unwrap();
        canvas.fill_rect(square, &Paint::default(), place, None);
    }

    #[test]
    fn draws_a_part_only_when_it_looks_new() {
        let mut layer = Layer::new(2);
        let mut canvas = Pixmap::new(20, 20).unwrap();
        let mut drawn = 0;
        for (left, look) in [
            (1.0, 'a'),
            (7.0, 'a'),
            (7.25, 'a'),
            (1.0, 'a'),
            (1.0, 'b'),
            (1.0, 'a'),
        ] {
            let place = Transform::from_translate(left, 2.0);
            layer.draw(
                &mut canvas.as_mut(),
                place,
                look,
                (0.0, 0.0, 4.0, 4.0),
                |canvas, place| {
                    drawn += 1;
                    square(canvas, place);
                },
            );
        }
        assert_eq!(
            drawn, 4,
            "a, a between two pixels, b in place of the oldest, a again"
        );
        assert!(
            canvas.pixel(8, 3).unwrap().alpha() == 255 && canvas.pixel(8, 1).unwrap().alpha() == 0
        );
    }

    #[test]
    fn parts_may_stick_out_of_the_picture() {
        for (left, top) in [(-2.0, -2.0), (8.0, 8.0), (-50.0, 3.0), (3.0, 50.0)] {
            let mut canvas = Pixmap::new(10, 10).unwrap();
            let place = Transform::from_translate(left, top);
            let around = (0.0, 0.0, 4.0, 4.0);
            let area = Layer::new(1).draw(&mut canvas.as_mut(), place, (), around, square);
            let inked = canvas.pixels().iter().filter(|p| p.alpha() > 0).count();
            let on_canvas = if left.abs() < 10.0 && top.abs() < 10.0 {
                4
            } else {
                0
            };
            assert_eq!(inked, on_canvas, "two by two pixels are left of a corner");
            area.rows(canvas.data_mut(), 10).for_each(|row| row.fill(0));
            assert!(canvas.data().iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn lays_see_through_colours_like_a_normal_drawing() {
        let mut above = Pixmap::new(1, 1).unwrap();
        above.fill(Color::from_rgba8(200, 100, 0, 128));
        let mut canvas = Pixmap::new(1, 1).unwrap();
        canvas.fill(Color::from_rgba8(0, 100, 200, 255));
        lay(&mut canvas.as_mut(), &above, (0, 0));
        let pixel = canvas.pixel(0, 0).unwrap();
        for (is, should) in [
            (pixel.red(), 100),
            (pixel.green(), 100),
            (pixel.blue(), 100),
            (pixel.alpha(), 255),
        ] {
            assert!(is.abs_diff(should) <= 1, "{pixel:?}");
        }
    }
}
