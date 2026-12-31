//! Draws soft-edged shapes from the distance between each pixel and the edge. One row at a time goes through all
//! shapes before it is written, which is many times quicker than drawing the shapes one after another.
use std::f32::consts::FRAC_1_SQRT_2;
use std::rc::Rc;
use tiny_skia::{Path, PathSegment, Pixmap, PixmapMut};

type Spot = (f32, f32);

/// After adding this, the lowest bits of a number are its rounded value: quicker than converting it.
const LAST_BITS_ARE_WHOLE: f32 = 8_388_608.0;

#[derive(Clone)]
pub enum Form {
    Oval(f32, f32),
    /// Exact also far away from a very flat oval, but slower.
    FlatOval(f32, f32),
    /// Half its width, half its height, and the size of its corners.
    Rounded(f32, f32, f32),
    Outline(Rc<Outline>),
}

#[derive(Clone)]
pub struct Placed {
    pub form: Form,
    pub at: Spot,
    /// In radians, clockwise.
    pub turned: f32,
}

#[derive(Clone, Copy)]
pub enum Ink {
    Plain([u8; 4]),
    /// The moving night sky, darkened by this much.
    Sky(f32),
}

/// Fills the shape after making it this much bigger on every side.
pub type Layer = (f32, Ink);

pub struct Shape {
    forms: [Option<Placed>; 2],
    layers: Vec<Layer>,
    above_hole_only: bool,
    from: Spot,
    to: Spot,
}

pub enum Step<'a> {
    Shape(Shape),
    Picture(&'a Picture),
}

/// How the pixels of the window look up into the sky.
pub struct Sky<'a> {
    pub picture: &'a Pixmap,
    pub at: Spot,
    /// Sky pixels for each step to the right and each step down.
    pub step: Spot,
}

pub struct Picture {
    pixels: Pixmap,
    from: (usize, usize),
    to: (usize, usize),
}

/// The distances to an edge that no simple sum can give, worked out once.
pub struct Outline {
    left: i32,
    top: f32,
    width: usize,
    height: usize,
    distances: Vec<f32>,
}

impl Placed {
    pub fn new(form: Form, at: Spot, turned: f32) -> Self {
        Self { form, at, turned }
    }

    fn reach(&self) -> (Spot, Spot) {
        let (cos, sin) = (self.turned.cos().abs(), self.turned.sin().abs());
        let around = |w: f32, h: f32| {
            let (w, h) = (w * cos + h * sin, w * sin + h * cos);
            (
                (self.at.0 - w, self.at.1 - h),
                (self.at.0 + w, self.at.1 + h),
            )
        };
        match &self.form {
            Form::Oval(w, h) | Form::FlatOval(w, h) | Form::Rounded(w, h, _) => around(*w, *h),
            Form::Outline(edge) => {
                let (left, top) = (edge.left as f32, self.at.1 + edge.top);
                (
                    (left, top),
                    (left + edge.width as f32, top + edge.height as f32 - 1.0),
                )
            }
        }
    }

    fn distances(&self, columns: &[f32], y: f32, out: &mut [f32], is_first: bool) {
        let (sin, cos) = self.turned.sin_cos();
        let down = y - self.at.1;
        let turn = move |x: f32| {
            let across = x - self.at.0;
            (across * cos + down * sin, down * cos - across * sin)
        };
        match self.form {
            Form::Oval(w, h) => {
                let (w, h) = (1.0 / w, 1.0 / h);
                put(columns, out, is_first, move |x| {
                    let (x, y) = turn(x);
                    let (x, y) = (x * w, y * h);
                    let far = (x * x + y * y + 1e-6).sqrt();
                    let steep = ((x * w) * (x * w) + (y * h) * (y * h) + 1e-6 * w * h).sqrt();
                    far * (far - 1.0) / steep
                });
            }
            Form::FlatOval(w, h) => put(columns, out, is_first, move |x| {
                let (x, y) = turn(x);
                from_flat_oval(x.abs(), y.abs(), w, h)
            }),
            Form::Rounded(w, h, corner) => put(columns, out, is_first, move |x| {
                let (x, y) = turn(x);
                let (x, y) = (x.abs() - w + corner, y.abs() - h + corner);
                let outside = (x.max(0.0) * x.max(0.0) + y.max(0.0) * y.max(0.0)).sqrt();
                outside + x.max(y).min(0.0) - corner
            }),
            Form::Outline(ref edge) => {
                let row = (y - self.at.1 - edge.top).max(0.0);
                let above = (row as usize).min(edge.height - 2);
                let part = (row - above as f32).min(1.0);
                let first = (columns[0] - 0.5) as i32 - edge.left;
                let from = above * edge.width + first.max(0) as usize;
                let (above, below) = (
                    &edge.distances[from..],
                    &edge.distances[from + edge.width..],
                );
                for ((out, above), below) in out.iter_mut().zip(above).zip(below) {
                    let distance = above + (below - above) * part;
                    *out = if is_first {
                        distance
                    } else {
                        out.min(distance)
                    };
                }
            }
        }
    }
}

/// The distance is asked for in one place only: otherwise the compiler no longer does many pixels at once.
#[inline(always)]
fn put(columns: &[f32], out: &mut [f32], is_first: bool, distance: impl Fn(f32) -> f32) {
    if is_first {
        out.fill(f32::MAX);
    }
    for (out, x) in out.iter_mut().zip(columns) {
        *out = out.min(distance(*x));
    }
}

#[inline(always)]
fn from_flat_oval(x: f32, y: f32, w: f32, h: f32) -> f32 {
    // Written out, because the compiler can handle many pixels at once only without an inner loop.
    let start = (FRAC_1_SQRT_2, FRAC_1_SQRT_2);
    let (across, down) = nearer(nearer(nearer(start, x, y, w, h), x, y, w, h), x, y, w, h);
    let (off_x, off_y) = (x - w * across, y - h * down);
    let distance = (off_x * off_x + off_y * off_y).sqrt();
    if (x / w) * (x / w) + (y / h) * (y / h) < 1.0 {
        -distance
    } else {
        distance
    }
}

/// One step along the oval toward the point on it that is nearest to x, y.
#[inline(always)]
fn nearer((across, down): Spot, x: f32, y: f32, w: f32, h: f32) -> Spot {
    let apart = w * w - h * h;
    let (middle_x, middle_y) = (
        apart * across * across * across / w,
        -apart * down * down * down / h,
    );
    let (edge_x, edge_y) = (w * across - middle_x, h * down - middle_y);
    let (way_x, way_y) = (x - middle_x, y - middle_y);
    let longer =
        ((edge_x * edge_x + edge_y * edge_y) / (way_x * way_x + way_y * way_y + 1e-9)).sqrt();
    let across = ((way_x * longer + middle_x) / w).max(0.0).min(1.0);
    let down = ((way_y * longer + middle_y) / h).max(0.0).min(1.0);
    let long = (across * across + down * down + 1e-9).sqrt();
    (across / long, down / long)
}

impl Shape {
    pub fn new(form: Placed, layers: Vec<Layer>) -> Self {
        Self::joined([Some(form), None], layers)
    }

    /// Two forms that melt into one shape.
    pub fn both(one: Placed, other: Placed, layers: Vec<Layer>) -> Self {
        Self::joined([Some(one), Some(other)], layers)
    }

    fn joined(forms: [Option<Placed>; 2], layers: Vec<Layer>) -> Self {
        let grown = layers.iter().map(|(grow, _)| *grow).fold(0.0, f32::max) + 1.0;
        let (mut from, mut to) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for form in forms.iter().flatten() {
            let (low, high) = form.reach();
            let grown = if let Form::Outline(_) = form.form {
                0.0
            } else {
                grown
            };
            from = (from.0.min(low.0 - grown), from.1.min(low.1 - grown));
            to = (to.0.max(high.0 + grown), to.1.max(high.1 + grown));
        }
        Self {
            forms,
            layers,
            above_hole_only: false,
            from,
            to,
        }
    }

    pub fn above_hole_only(mut self, only: bool) -> Self {
        self.above_hole_only = only;
        self
    }
}

impl Picture {
    pub fn new(pixels: Pixmap) -> Self {
        let (width, height) = (pixels.width() as usize, pixels.height() as usize);
        let (mut from, mut to) = ((width, height), (0, 0));
        for (at, _) in pixels
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.alpha() > 0)
        {
            let (x, y) = (at % width, at / width);
            from = (from.0.min(x), from.1.min(y));
            to = (to.0.max(x + 1), to.1.max(y + 1));
        }
        Self { pixels, from, to }
    }
}

impl Outline {
    /// The path is in pixels. Its place across is final, but it can still be moved up and down.
    pub fn new(path: &Path, room: f32) -> Self {
        let lines = straight_lines(path);
        let bounds = path.bounds();
        let left = (bounds.left() - room).floor() as i32;
        let top = (bounds.top() - room).floor();
        let width = ((bounds.right() + room).ceil() as i32 - left) as usize;
        let height = (bounds.bottom() + room - top).ceil() as usize + 1;
        let spots = (0..width * height).map(|at| {
            (
                left as f32 + (at % width) as f32 + 0.5,
                top + (at / width) as f32,
            )
        });
        let distances = spots.map(|spot| distance_to_lines(spot, &lines)).collect();
        Self {
            left,
            top,
            width,
            height,
            distances,
        }
    }
}

fn straight_lines(path: &Path) -> Vec<(Spot, Spot)> {
    const PIECES: u32 = 24;
    let mut lines = vec![];
    let (mut start, mut pen) = ((0.0, 0.0), (0.0, 0.0));
    for segment in path.segments() {
        let mut bend = |curve: &dyn Fn(f32, Spot) -> Spot| {
            let from = pen;
            for piece in 1..=PIECES {
                let next = curve(piece as f32 / PIECES as f32, from);
                lines.push((pen, next));
                pen = next;
            }
        };
        match segment {
            PathSegment::MoveTo(to) => {
                start = (to.x, to.y);
                pen = start;
            }
            PathSegment::LineTo(to) => {
                lines.push((pen, (to.x, to.y)));
                pen = (to.x, to.y);
            }
            PathSegment::QuadTo(a, to) => bend(&|t, from| {
                let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                (
                    u * from.0 + v * a.x + w * to.x,
                    u * from.1 + v * a.y + w * to.y,
                )
            }),
            PathSegment::CubicTo(a, b, to) => bend(&|t, from| {
                let s = 1.0 - t;
                let (u, v, w, z) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
                (
                    u * from.0 + v * a.x + w * b.x + z * to.x,
                    u * from.1 + v * a.y + w * b.y + z * to.y,
                )
            }),
            PathSegment::Close => {
                lines.push((pen, start));
                pen = start;
            }
        }
    }
    lines
}

fn distance_to_lines((x, y): Spot, lines: &[(Spot, Spot)]) -> f32 {
    let (mut nearest, mut is_inside) = (f32::MAX, false);
    for ((ax, ay), (bx, by)) in lines.iter().copied() {
        let (along_x, along_y, to_x, to_y) = (bx - ax, by - ay, x - ax, y - ay);
        let part = ((to_x * along_x + to_y * along_y)
            / (along_x * along_x + along_y * along_y).max(1e-9))
        .clamp(0.0, 1.0);
        let (off_x, off_y) = (to_x - along_x * part, to_y - along_y * part);
        nearest = nearest.min(off_x * off_x + off_y * off_y);
        if (ay > y) != (by > y) && x < along_x * (y - ay) / along_y + ax {
            is_inside = !is_inside;
        }
    }
    if is_inside {
        -nearest.sqrt()
    } else {
        nearest.sqrt()
    }
}

/// Red, green, blue and see-through values of one row.
struct Row {
    inks: [Vec<f32>; 4],
    distances: Vec<f32>,
    cover: Vec<f32>,
    clip: Vec<f32>,
    sky: [Vec<f32>; 3],
    sky_line: Vec<[f32; 4]>,
}

/// Everything in `steps`, the first one at the back, on a canvas that is still empty.
/// `hole` is the opening that shapes marked with `above_hole_only` disappear into.
pub fn draw(canvas: &mut PixmapMut, steps: &[Step], sky: &Sky, hole: &Placed) {
    let width = canvas.width() as usize;
    let columns: Vec<f32> = (0..width).map(|x| x as f32 + 0.5).collect();
    let empty = || vec![0.0f32; width];
    let mut row = Row {
        inks: std::array::from_fn(|_| empty()),
        distances: empty(),
        cover: empty(),
        clip: empty(),
        sky: std::array::from_fn(|_| empty()),
        sky_line: vec![],
    };
    let pixels = canvas.data_mut().as_chunks_mut::<4>().0;
    for (y, out) in pixels.chunks_exact_mut(width).enumerate() {
        let middle = y as f32 + 0.5;
        let is_beside_hole = middle > hole.at.1;
        if is_beside_hole {
            hole.distances(&columns, middle, &mut row.clip, true);
            for clip in &mut row.clip {
                *clip = (0.5 - *clip).clamp(0.0, 1.0);
            }
        }
        let (mut first, mut last) = (width, 0);
        for step in steps {
            let (from, to) = match step {
                Step::Picture(picture) if (picture.from.1..picture.to.1).contains(&y) => {
                    row.lay(picture, y, width);
                    (picture.from.0, picture.to.0)
                }
                Step::Shape(shape) if middle > shape.from.1 && middle < shape.to.1 => {
                    let from = shape.from.0.max(0.0) as usize;
                    let to = (shape.to.0.max(0.0).ceil() as usize).min(width);
                    if from >= to {
                        continue;
                    }
                    let is_clipped = shape.above_hole_only && is_beside_hole;
                    row.fill(shape, sky, &columns, (from, to), middle, is_clipped);
                    (from, to)
                }
                _ => continue,
            };
            (first, last) = (first.min(from), last.max(to));
        }
        if first < last {
            row.write(&mut out[first..last], first, last);
        }
    }
}

impl Row {
    fn lay(&mut self, picture: &Picture, y: usize, width: usize) {
        let from = picture.from.0;
        let pixels = &picture.pixels.pixels()[y * width + from..y * width + picture.to.0];
        for (i, pixel) in pixels.iter().enumerate() {
            let left = 1.0 - f32::from(pixel.alpha()) / 255.0;
            let over = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
            for (ink, over) in self.inks.iter_mut().zip(over) {
                ink[from + i] = ink[from + i] * left + f32::from(over);
            }
        }
    }

    fn fill(
        &mut self,
        shape: &Shape,
        sky: &Sky,
        columns: &[f32],
        (from, to): (usize, usize),
        y: f32,
        is_clipped: bool,
    ) {
        let distances = &mut self.distances[from..to];
        for (i, form) in shape.forms.iter().flatten().enumerate() {
            form.distances(&columns[from..to], y, distances, i == 0);
        }
        let cover = &mut self.cover[from..to];
        for (grow, ink) in &shape.layers {
            let strength = if let Ink::Plain([.., alpha]) = ink {
                f32::from(*alpha) / 255.0
            } else {
                1.0
            };
            for (cover, distance) in cover.iter_mut().zip(&*distances) {
                *cover = (grow + 0.5 - distance).clamp(0.0, 1.0) * strength;
            }
            if is_clipped {
                for (cover, clip) in cover.iter_mut().zip(&self.clip[from..to]) {
                    *cover *= clip;
                }
            }
            match *ink {
                Ink::Plain([r, g, b, _]) => {
                    for (under, ink) in self.inks.iter_mut().zip([r, g, b, 255]) {
                        let ink = f32::from(ink);
                        for (under, cover) in under[from..to].iter_mut().zip(&*cover) {
                            *under += (ink - *under) * cover;
                        }
                    }
                }
                Ink::Sky(darkened) => {
                    look_up(
                        sky,
                        &columns[from..to],
                        y,
                        darkened,
                        &mut self.sky_line,
                        &mut self.sky,
                    );
                    for (under, sky) in self.inks.iter_mut().zip(&self.sky) {
                        for ((under, cover), ink) in
                            under[from..to].iter_mut().zip(&*cover).zip(sky)
                        {
                            *under += (ink - *under) * cover;
                        }
                    }
                    for (under, cover) in self.inks[3][from..to].iter_mut().zip(&*cover) {
                        *under += (255.0 - *under) * cover;
                    }
                }
            }
        }
    }

    fn write(&mut self, out: &mut [[u8; 4]], from: usize, to: usize) {
        let [r, g, b, a] = &mut self.inks;
        let (r, g, b, a) = (
            &mut r[from..to],
            &mut g[from..to],
            &mut b[from..to],
            &mut a[from..to],
        );
        for ((((out, r), g), b), a) in out.iter_mut().zip(&*r).zip(&*g).zip(&*b).zip(&*a) {
            let [r, g, b, a] = [r, g, b, a].map(|ink| (ink + LAST_BITS_ARE_WHOLE).to_bits() & 255);
            *out = (r | g << 8 | b << 16 | a << 24).to_le_bytes();
        }
        for ink in [r, g, b, a] {
            ink.fill(0.0);
        }
    }
}

/// The sky goes on forever: past its edge it is mirrored.
fn look_up(
    sky: &Sky,
    columns: &[f32],
    y: f32,
    darkened: f32,
    line: &mut Vec<[f32; 4]>,
    out: &mut [Vec<f32>; 3],
) {
    const NIGHT: [f32; 4] = [5.0, 6.0, 26.0, 255.0];
    let (width, height) = (sky.picture.width() as i32, sky.picture.height() as i32);
    let mirrored = |at: i32, size: i32| if at < size { at } else { 2 * size - 1 - at };
    let down = sky.at.1 + y * sky.step.1 - 0.5;
    let row = |y: i32| {
        let from = (mirrored(y.rem_euclid(2 * height), height) * width) as usize;
        &sky.picture.data().as_chunks::<4>().0[from..from + width as usize]
    };
    let (above, below) = (row(down.floor() as i32), row(down.floor() as i32 + 1));
    let down = down - down.floor();

    // First the stretch of sky this row needs, already mixed from the two sky rows around it.
    let across = |x: f32| sky.at.0 + x * sky.step.0 - 0.5;
    let (one_end, other_end) = (across(columns[0]), across(columns[columns.len() - 1]));
    let start = one_end.min(other_end).floor();
    let needed = (one_end.max(other_end) - start) as i32 + 3;
    line.clear();
    let mut next = (start as i32).rem_euclid(2 * width);
    line.extend((0..needed).map(|_| {
        let at = mirrored(next, width) as usize;
        next = if next + 1 == 2 * width { 0 } else { next + 1 };
        let (above, below) = (above[at], below[at]);
        std::array::from_fn(|ink| {
            let (above, below) = (f32::from(above[ink]), f32::from(below[ink]));
            let mixed = above + (below - above) * down;
            mixed + (NIGHT[ink] - mixed) * darkened
        })
    }));

    let [red, green, blue] = out;
    for (((x, red), green), blue) in columns.iter().zip(red).zip(green).zip(blue) {
        let at = across(*x) - start;
        let left = at as usize;
        let part = at - left as f32;
        let (left, right) = (line[left], line[left + 1]);
        let mixed: [f32; 4] =
            std::array::from_fn(|ink| left[ink] + (right[ink] - left[ink]) * part);
        [*red, *green, *blue, _] = mixed;
    }
}
