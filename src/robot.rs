use crate::shapes::{self, Form, Ink, Outline, Picture, Placed, Shape, Sky, Step};
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use tiny_skia::*;

pub const WIDTH: f32 = 288.0;
pub const HEIGHT: f32 = 344.0;
const HOLE: (f32, f32) = (WIDTH / 2.0, 306.0);
const HOLE_RADIUS: (f32, f32) = (88.0, 19.0);
const FULL_DROP: f32 = 300.0;

/// Where the fingertip ends up inside the robot's own window when it points left.
pub const FINGERTIP: (f32, f32) = (HOLE.0 - 118.0, HOLE.1 - 196.0);

const INK: [u8; 4] = [21, 23, 28, 255];
const SHELL: [u8; 4] = [246, 243, 251, 255];
const SHADE: [u8; 4] = [207, 200, 230, 255];
const LINE: f32 = 3.0;
/// Where the middle of the head is, counted from the hole. The body folds up into it.
const HEAD: f32 = -232.0;
/// A body this small is fully behind the head.
const TOO_SMALL_TO_SEE: f32 = 0.05;

/// The middle of the face inside the robot's own window, when it stands up straight.
pub const FACE: (f32, f32) = (HOLE.0, HOLE.1 + HEAD);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mood {
    #[default]
    Ready,
    Listening,
    Working,
}

impl Mood {
    fn tint(self) -> [u8; 3] {
        match self {
            Mood::Listening => [255, 120, 90],
            Mood::Working => [255, 205, 110],
            Mood::Ready => [120, 215, 255],
        }
    }
}

pub struct Robot {
    pub mood: Mood,
    pub pointing: bool,
    pub facing_right: bool,
    /// Which way the mouse is, -1 to 1 for left to right and up to down. None looks straight ahead.
    pub mouse: Option<(f32, f32)>,
    /// False sends the robot down into the hole.
    pub up: bool,
    /// Folds the body and the hands up into the head.
    pub head_only: bool,
    time: f32,
    /// 1 has its whole body, 0 is only a head.
    body: f32,
    rise: f32,
    hole: f32,
    gaze: (f32, f32),
    /// 0 looks straight ahead, 1 looks where the gaze goes.
    watching: f32,
    waving_hand: (f32, f32),
    resting_hand: (f32, f32),
    ready: Ready,
}

/// What stays the same from picture to picture, so it is worked out only once.
struct Ready {
    night: Pixmap,
    bodies: Option<Bodies>,
    hole: Option<Hole>,
}

struct Bodies {
    made_for: (f32, bool, f32),
    torso: Rc<Outline>,
    shade: Rc<Outline>,
}

struct Hole {
    made_for: (f32, f32),
    back: Picture,
    front: Picture,
}

impl Robot {
    pub fn new() -> Self {
        Self::with(Ready {
            night: night_sky(),
            bodies: None,
            hole: None,
        })
    }

    fn with(ready: Ready) -> Self {
        Self {
            mood: Mood::Ready,
            pointing: false,
            facing_right: false,
            mouse: None,
            up: true,
            head_only: false,
            time: 0.0,
            body: 1.0,
            rise: 0.0,
            hole: 0.0,
            gaze: (0.0, 0.0),
            watching: 0.0,
            waving_hand: (-60.0, -110.0),
            resting_hand: (60.0, -110.0),
            ready,
        }
    }

    /// Starts over from down in the hole.
    pub fn come_back(&mut self) {
        let ready = std::mem::replace(&mut self.ready, Ready::nothing());
        let head_only = self.head_only;
        *self = Self {
            head_only,
            body: if head_only { 0.0 } else { 1.0 },
            ..Self::with(ready)
        };
    }

    pub fn is_hidden(&self) -> bool {
        !self.up && self.rise <= 0.0 && self.hole <= 0.0
    }

    fn dipping(&self) -> bool {
        self.mood == Mood::Working && !self.pointing && !self.head_only
    }

    fn body_size(&self) -> f32 {
        self.body * self.body * (3.0 - 2.0 * self.body)
    }

    fn sink(&self) -> f32 {
        (1.0 - self.rise).powi(2) * FULL_DROP
    }

    /// The middle of the face right now, also when it is down in the hole.
    pub fn face(&self) -> (f32, f32) {
        (FACE.0, FACE.1 + self.sink())
    }

    fn hover(&self) -> f32 {
        (self.time * 2.0).sin() * 6.0
    }

    pub fn step(&mut self, dt: f32) {
        self.time += dt;
        let t = self.time;
        let hole_needed = !self.up || self.pointing || self.dipping() || self.rise < 0.97;
        let hole_goal = if self.is_down_for_good() || !hole_needed {
            0.0
        } else {
            1.0
        };
        self.hole += (hole_goal - self.hole).clamp(-dt * 4.0, dt * 6.0);

        let rise_goal = match (self.up, self.dipping()) {
            (false, _) => 0.0,
            (true, true) => 0.5 + (t * 2.4).sin() * 0.05,
            (true, false) => 1.0,
        };
        if self.hole > 0.6 || rise_goal <= self.rise {
            self.rise += (rise_goal - self.rise).clamp(-dt * 2.7, dt * 2.4);
        }
        let body_goal = if self.head_only && !self.pointing {
            0.0
        } else {
            1.0
        };
        self.body += (body_goal - self.body).clamp(-dt * 4.2, dt * 4.2);

        let mouse = self.mouse.filter(|_| !self.pointing);
        if let Some((x, y)) = mouse {
            let x = if self.facing_right { -x } else { x };
            self.gaze = toward(self.gaze, (x, y), settle(11.0, dt));
        }
        self.watching += (f32::from(mouse.is_some()) - self.watching) * settle(6.0, dt);

        let on_rim = -self.sink() - 9.0;
        let (waving, resting) = if self.pointing {
            ((-118.0, -174.0), (80.0, -124.0))
        } else {
            match self.mood {
                Mood::Working => ((-72.0, on_rim), (72.0, on_rim)),
                Mood::Listening => ((-82.0, -226.0), (80.0, -150.0)),
                Mood::Ready => (
                    (-90.0, -168.0 + (t * 6.0).sin() * 9.0),
                    (80.0, -124.0 + (t * 2.0 + 1.0).sin() * 5.0),
                ),
            }
        };
        let k = settle(8.4, dt);
        self.waving_hand = toward(self.waving_hand, waving, k);
        self.resting_hand = toward(self.resting_hand, resting, k);
    }

    fn is_down_for_good(&self) -> bool {
        !self.up && self.rise <= 0.0
    }

    /// Draws on an empty canvas.
    pub fn draw(&mut self, canvas: &mut PixmapMut, scale: f32) {
        self.prepare(canvas, scale);
        let (Some(bodies), Some(hole)) = (&self.ready.bodies, &self.ready.hole) else {
            return;
        };
        let mut parts = Parts {
            scale,
            side: if self.facing_right { -1.0 } else { 1.0 },
            sink: self.sink(),
            size: 1.0,
            steps: vec![],
        };
        let is_open = self.hole > 0.01;
        if is_open {
            parts.steps.push(Step::Picture(&hole.back));
        }
        if self.rise > 0.0 {
            self.add_body(&mut parts, bodies);
        }
        if is_open {
            parts.steps.push(Step::Picture(&hole.front));
            self.add_sparks(&mut parts);
        }
        if self.dipping() && self.rise > 0.0 {
            parts.add_hand(self.waving_hand, 1.0, false, false);
            parts.add_hand(self.resting_hand, -1.0, false, false);
        }
        let step = parts.side / scale;
        let sky = Sky {
            picture: &self.ready.night,
            at: (self.time * 16.0 - parts.side * HOLE.0, -HOLE.1 - parts.sink),
            step: (step, 1.0 / scale),
        };
        let opening = Form::Oval(HOLE_RADIUS.0 * scale, HOLE_RADIUS.1 * scale);
        shapes::draw(
            canvas,
            &parts.steps,
            &sky,
            &Placed::new(opening, (HOLE.0 * scale, HOLE.1 * scale), 0.0),
        );
    }

    fn prepare(&mut self, canvas: &PixmapMut, scale: f32) {
        let size = self.body_size();
        let made_for = (scale, self.facing_right, size);
        if self
            .ready
            .bodies
            .as_ref()
            .is_none_or(|bodies| bodies.made_for != made_for)
        {
            let side = if self.facing_right { -1.0 } else { 1.0 };
            let place =
                Transform::from_row(side * scale, 0.0, 0.0, scale, HOLE.0 * scale, 0.0).pre_concat(
                    Transform::from_row(size, 0.0, 0.0, size, 0.0, HEAD * (1.0 - size)),
                );
            let edge = |path: Option<Path>| {
                let path = path
                    .and_then(|path| path.transform(place))
                    .expect("the body has a fixed, valid shape");
                Rc::new(Outline::new(&path, LINE * scale + 1.5))
            };
            self.ready.bodies = Some(Bodies {
                made_for,
                torso: edge(torso()),
                shade: edge(torso_shade()),
            });
        }
        let made_for = (scale, self.hole);
        if self
            .ready
            .hole
            .as_ref()
            .is_none_or(|hole| hole.made_for != made_for)
        {
            let grown = Transform::from_translate(HOLE.0, HOLE.1)
                .post_scale(scale, scale)
                .pre_scale(self.hole, self.hole);
            let picture = |draw: fn(&mut PixmapMut, Transform)| {
                let mut picture =
                    Pixmap::new(canvas.width(), canvas.height()).expect("the window has a size");
                if self.hole > 0.01 {
                    draw(&mut picture.as_mut(), grown);
                }
                Picture::new(picture)
            };
            let (back, front) = (
                picture(hole_back),
                picture(|canvas, place| rim(canvas, place, 0.0, PI)),
            );
            self.ready.hole = Some(Hole {
                made_for,
                back,
                front,
            });
        }
    }

    fn add_sparks(&self, parts: &mut Parts) {
        let speed = if self.dipping() { 3.6 } else { 1.4 };
        let t = self.time;
        for i in 0..14 {
            let n = i as f32;
            let angle = n / 14.0 * TAU + t * speed;
            let spread = 1.1 + 0.16 * (t * 3.0 + n * 2.0).sin();
            let radius = 1.2 + 1.6 * (t * 4.0 + n).sin().abs();
            let x = angle.cos() * HOLE_RADIUS.0 * spread;
            let y = angle.sin() * HOLE_RADIUS.1 * spread * 1.4 - 7.0;
            let glow = [(3.2, 28), (1.9, 70), (1.0, 255)]
                .map(|(grow, alpha)| ((grow - 1.0) * radius * self.hole, self.tint(alpha)));
            let dot = Form::Oval(radius * self.hole, radius * self.hole);
            parts.add(
                dot,
                (x * self.hole, y * self.hole - parts.sink),
                0.0,
                &glow,
                false,
            );
        }
    }

    fn tint(&self, alpha: u8) -> [u8; 4] {
        let [r, g, b] = self.mood.tint();
        [r, g, b, alpha]
    }

    fn add_body(&self, parts: &mut Parts, bodies: &Bodies) {
        let hover = self.hover();
        let tilt = match self.mood {
            Mood::Listening => -0.16,
            Mood::Working if !self.pointing => (self.time * 2.4).sin() * 0.08,
            _ => 0.0,
        };
        let (gaze, watching) = (self.gaze, self.watching);
        let tilt = tilt + gaze.0 * 0.07 * watching;
        let head = (
            gaze.0 * 4.0 * watching,
            HEAD + hover + gaze.1 * 4.0 * watching,
        );

        let size = self.body_size();
        let has_body = size > TOO_SMALL_TO_SEE;
        let is_whole = size >= 1.0;
        let add_hands = |parts: &mut Parts| {
            if !self.dipping() {
                parts.add_hand(self.waving_hand, 1.0, self.pointing, true);
                parts.add_hand(self.resting_hand, -1.0, false, true);
            }
        };
        let skull = Form::Oval(66.0, 48.0);
        if has_body {
            parts.size = size;
            self.add_jet(parts);
            if self.pointing {
                self.add_dust(parts);
            }
            parts.add_outline(&bodies.torso, hover, LINE, INK);
            parts.size = 1.0;
        }
        parts.add(skull.clone(), head, tilt, &[(LINE, INK)], true);
        if has_body {
            parts.size = size;
            parts.add_outline(&bodies.torso, hover, 0.0, SHELL);
            parts.add_outline(&bodies.shade, hover, 0.0, SHADE);
            parts.add_window(Form::Oval(17.0, 17.0), (-6.0, -134.0 + hover), 0.0, 0.0);
            if !is_whole {
                add_hands(parts);
            }
            parts.size = 1.0;
        }
        parts.add(skull, head, tilt, &[(0.0, SHELL)], true);
        if is_whole {
            add_hands(parts);
        }

        let turned = toward((-7.0, 2.0), (gaze.0 * 11.0, 2.0 + gaze.1 * 7.0), watching);
        parts.add_window(
            Form::Oval(50.0, 33.0),
            (head.0 + turned.0, head.1 + turned.1),
            tilt,
            0.4,
        );

        let eyes = toward((-9.0, 0.0), (gaze.0 * 23.0, gaze.1 * 15.0 - 2.0), watching);
        self.add_face(parts, (head.0 + eyes.0, head.1 + eyes.1), tilt);
    }

    fn add_jet(&self, parts: &mut Parts) {
        let strength = 0.55 + 0.25 * (self.time * 9.0).sin();
        for (grow, alpha) in [(1.9, 30.0), (1.45, 60.0), (1.0, 255.0)] {
            let jet = Form::Oval(15.0 * grow, 6.0 * grow);
            parts.add(
                jet,
                (0.0, -40.0 + self.hover()),
                0.0,
                &[(0.0, self.tint((alpha * strength) as u8))],
                true,
            );
        }
    }

    fn add_dust(&self, parts: &mut Parts) {
        let (from, to) = (
            (-40.0, -140.0),
            (self.waving_hand.0, self.waving_hand.1 + 18.0),
        );
        for i in 0..12 {
            let along = (i as f32 / 12.0 + self.time * 0.5).fract();
            let lift = (along * PI).sin();
            let (x, y) = toward(from, to, along);
            let size = 0.8 + 2.4 * lift;
            parts.add(
                Form::Oval(size, size),
                (x, y - lift * 16.0),
                0.0,
                &[(0.0, self.tint(255))],
                true,
            );
        }
    }

    fn add_face(&self, parts: &mut Parts, face: (f32, f32), tilt: f32) {
        let height = 24.0 * (1.0 - blink(self.time) * 0.9);
        let look_up = if self.dipping() {
            -7.0 * (1.0 - self.watching)
        } else {
            0.0
        };
        let glow = [(7.5, 16), (5.0, 26), (2.5, 48), (0.0, 255)]
            .map(|(grow, alpha)| (grow, self.tint(alpha)));
        let on_face = |x: f32, y: f32| {
            let (sin, cos) = tilt.sin_cos();
            (face.0 + x * cos - y * sin, face.1 + x * sin + y * cos)
        };
        for side in [-1.0, 1.0] {
            let eye = Form::Rounded(7.5, height / 2.0, height.min(15.0) / 2.0);
            parts.add(eye, on_face(side * 19.0, look_up), tilt, &glow, true);
        }
        let mouth = match self.mood {
            Mood::Listening => Form::Oval(5.0, 5.0),
            _ => Form::FlatOval(9.0, 1.6),
        };
        parts.add(mouth, on_face(0.0, 19.0), tilt, &glow, true);
    }
}

impl Ready {
    fn nothing() -> Self {
        Self {
            night: Pixmap::new(1, 1).expect("one pixel is a valid size"),
            bodies: None,
            hole: None,
        }
    }
}

/// Collects shapes in the robot's own measure, counted from the middle of the hole, and turns them into pixels.
struct Parts<'a> {
    scale: f32,
    /// -1 when the robot is mirrored.
    side: f32,
    sink: f32,
    /// Smaller than 1 while the body folds up into the head.
    size: f32,
    steps: Vec<Step<'a>>,
}

impl Parts<'_> {
    fn placed(&self, form: Form, (x, y): (f32, f32), turned: f32) -> Placed {
        let k = self.scale * self.size;
        // An outline has its size and place in it already.
        let y = if matches!(form, Form::Outline(_)) {
            y
        } else {
            HEAD + (y - HEAD) * self.size
        };
        let form = match form {
            Form::Oval(w, h) => Form::Oval(w * k, h * k),
            Form::FlatOval(w, h) => Form::FlatOval(w * k, h * k),
            Form::Rounded(w, h, corner) => Form::Rounded(w * k, h * k, corner * k),
            Form::Outline(edge) => Form::Outline(edge),
        };
        Placed::new(
            form,
            (
                (HOLE.0 + self.side * x * self.size) * self.scale,
                (HOLE.1 + self.sink + y) * self.scale,
            ),
            self.side * turned,
        )
    }

    fn layers(&self, layers: &[(f32, [u8; 4])]) -> Vec<shapes::Layer> {
        layers
            .iter()
            .map(|(grow, ink)| (grow * self.scale, Ink::Plain(*ink)))
            .collect()
    }

    fn push(&mut self, shape: Shape, above_hole_only: bool) {
        let only = above_hole_only && self.sink > 1.0;
        self.steps.push(Step::Shape(shape.above_hole_only(only)));
    }

    fn add(
        &mut self,
        form: Form,
        at: (f32, f32),
        turned: f32,
        layers: &[(f32, [u8; 4])],
        above_hole_only: bool,
    ) {
        let shape = Shape::new(self.placed(form, at, turned), self.layers(layers));
        self.push(shape, above_hole_only);
    }

    fn add_outline(&mut self, edge: &Rc<Outline>, down: f32, grow: f32, ink: [u8; 4]) {
        self.add(
            Form::Outline(edge.clone()),
            (0.0, down),
            0.0,
            &[(grow, ink)],
            true,
        );
    }

    /// A round window through which the night sky shows.
    fn add_window(&mut self, form: Form, at: (f32, f32), turned: f32, darkened: f32) {
        let half = LINE / 2.0 * self.scale;
        let layers = vec![(half, Ink::Plain(INK)), (-half, Ink::Sky(darkened))];
        let shape = Shape::new(self.placed(form, at, turned), layers);
        self.push(shape, true);
    }

    fn add_hand(&mut self, (x, y): (f32, f32), side: f32, pointing: bool, above_hole_only: bool) {
        let thumb = if pointing {
            self.placed(Form::Rounded(6.0, 15.0, 6.0), (x, y - 8.0), 0.0)
        } else {
            self.placed(
                Form::Oval(6.0, 9.0),
                (x + side * 11.0, y + 3.0),
                -side * 0.5,
            )
        };
        let palm = self.placed(Form::Oval(16.0, 15.0), (x, y + 10.0), 0.0);
        let shape = Shape::both(thumb, palm, self.layers(&[(LINE, INK), (0.0, SHELL)]));
        self.push(shape, above_hole_only);
    }
}

fn settle(speed: f32, dt: f32) -> f32 {
    1.0 - (-speed * dt).exp()
}

fn toward(from: (f32, f32), to: (f32, f32), k: f32) -> (f32, f32) {
    (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k)
}

fn blink(t: f32) -> f32 {
    let phase = t % 3.7;
    if phase < 0.18 {
        (phase / 0.18 * PI).sin()
    } else {
        0.0
    }
}

fn solid([r, g, b, a]: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint
}

fn fill(canvas: &mut PixmapMut, path: &Path, color: [u8; 4]) {
    canvas.fill_path(
        path,
        &solid(color),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn outline(
    canvas: &mut PixmapMut,
    path: &Option<Path>,
    color: [u8; 4],
    width: f32,
    place: Transform,
) {
    if let Some(path) = path {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(path, &solid(color), &stroke, place, None);
    }
}

fn rim(canvas: &mut PixmapMut, place: Transform, from: f32, to: f32) {
    let mut arc = PathBuilder::new();
    for i in 0..=32 {
        let angle = from + (to - from) * i as f32 / 32.0;
        let (x, y) = (angle.cos() * HOLE_RADIUS.0, angle.sin() * HOLE_RADIUS.1);
        if i == 0 {
            arc.move_to(x, y)
        } else {
            arc.line_to(x, y)
        }
    }
    let arc = arc.finish();
    for (width, color) in [
        (13.0, [255, 143, 90, 56]),
        (8.0, [255, 171, 106, 112]),
        (4.0, [255, 220, 166, 255]),
    ] {
        outline(canvas, &arc, color, width, place);
    }
}

fn hole_back(canvas: &mut PixmapMut, place: Transform) {
    let dark = RadialGradient::new(
        Point::zero(),
        0.0,
        Point::zero(),
        HOLE_RADIUS.0,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(5, 6, 26, 255)),
            GradientStop::new(1.0, Color::from_rgba8(42, 26, 116, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    let opening = Rect::from_ltrb(-HOLE_RADIUS.0, -HOLE_RADIUS.1, HOLE_RADIUS.0, HOLE_RADIUS.1);
    if let (Some(shader), Some(path)) = (dark, opening.and_then(PathBuilder::from_oval)) {
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        canvas.fill_path(&path, &paint, FillRule::Winding, place, None);
    }
    rim(canvas, place, PI, TAU);
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let bend = r * 0.5523;
    let (right, bottom) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(right - r, y);
    p.cubic_to(right - r + bend, y, right, y + r - bend, right, y + r);
    p.line_to(right, bottom - r);
    p.cubic_to(
        right,
        bottom - r + bend,
        right - r + bend,
        bottom,
        right - r,
        bottom,
    );
    p.line_to(x + r, bottom);
    p.cubic_to(x + r - bend, bottom, x, bottom - r + bend, x, bottom - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - bend, x + r - bend, y, x + r, y);
    p.close();
    p.finish()
}

fn torso() -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(-42.0, -172.0);
    p.cubic_to(-52.0, -108.0, -18.0, -52.0, 0.0, -52.0);
    p.cubic_to(18.0, -52.0, 52.0, -108.0, 42.0, -172.0);
    p.quad_to(0.0, -192.0, -42.0, -172.0);
    p.close();
    p.finish()
}

fn torso_shade() -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(40.0, -168.0);
    p.cubic_to(50.0, -108.0, 18.0, -54.0, 2.0, -54.0);
    p.cubic_to(20.0, -84.0, 28.0, -130.0, 24.0, -176.0);
    p.close();
    p.finish()
}

fn night_sky() -> Pixmap {
    let (w, h) = (640u32, 320u32);
    let mut sky = Pixmap::new(w, h).expect("sky size is fixed and valid");
    sky.fill(Color::from_rgba8(20, 18, 90, 255));
    let mut seed = 11u64;
    let mut random = move || {
        seed = seed * 16807 % 2147483647;
        seed as f32 / 2147483647.0
    };
    let clouds = [
        [255, 60, 150],
        [70, 90, 255],
        [255, 130, 60],
        [20, 190, 220],
        [150, 70, 255],
    ];
    let mut canvas = sky.as_mut();
    for i in 0..34 {
        let (x, y, radius) = (
            random() * w as f32,
            random() * h as f32,
            60.0 + random() * 120.0,
        );
        let [r, g, b] = clouds[i % clouds.len()];
        let center = Point::from_xy(x, y);
        let stops = vec![
            GradientStop::new(0.0, Color::from_rgba8(r, g, b, 150)),
            GradientStop::new(1.0, Color::from_rgba8(r, g, b, 0)),
        ];
        let Some(shader) = RadialGradient::new(
            center,
            0.0,
            center,
            radius,
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            continue;
        };
        let paint = Paint {
            shader,
            blend_mode: BlendMode::Screen,
            ..Paint::default()
        };
        if let Some(cloud) = PathBuilder::from_circle(x, y, radius) {
            canvas.fill_path(
                &cloud,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    for i in 0..420 {
        let (x, y) = (random() * w as f32, random() * h as f32);
        let radius = 0.6 + random().powi(5) * 2.4;
        let warm = if i % 6 == 0 {
            [255, 227, 176]
        } else {
            [255, 255, 255]
        };
        let alpha = (100.0 + random() * 155.0) as u8;
        if let Some(star) = PathBuilder::from_circle(x, y, radius) {
            fill(&mut canvas, &star, [warm[0], warm[1], warm[2], alpha]);
        }
    }
    sky
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(robot: &mut Robot, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            robot.step(1.0 / 60.0);
        }
    }

    #[test]
    fn comes_up_out_of_the_hole_and_closes_it() {
        let mut robot = Robot::new();
        run(&mut robot, 3.0);
        assert_eq!(robot.rise, 1.0);
        assert_eq!(robot.hole, 0.0);
    }

    #[test]
    fn hides_fully_when_sent_down() {
        let mut robot = Robot::new();
        run(&mut robot, 3.0);
        robot.up = false;
        run(&mut robot, 2.0);
        assert!(robot.is_hidden());
    }

    #[test]
    fn stays_half_in_the_hole_while_working() {
        let mut robot = Robot::new();
        robot.mood = Mood::Working;
        run(&mut robot, 4.0);
        assert!((0.4..0.6).contains(&robot.rise));
    }

    #[test]
    fn folds_up_into_its_head_and_grows_back() {
        let picture_of = |robot: &mut Robot| {
            let mut picture = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
            robot.draw(&mut picture.as_mut(), 1.0);
            picture
        };
        let has_body = |picture: &Pixmap| {
            picture.pixels()[(WIDTH as usize) * 150..]
                .iter()
                .any(|p| p.alpha() > 0)
        };
        for mood in [Mood::Ready, Mood::Working] {
            let mut robot = Robot::new();
            robot.mood = mood;
            run(&mut robot, 3.0);
            assert!(has_body(&picture_of(&mut robot)));
            robot.head_only = true;
            run(&mut robot, 1.5);
            let head = picture_of(&mut robot);
            assert!(!has_body(&head), "{mood:?} leaves something under the head");
            assert!(head.pixel(FACE.0 as u32, FACE.1 as u32).unwrap().alpha() == 255);
            robot.come_back();
            run(&mut robot, 3.0);
            assert!(
                !has_body(&picture_of(&mut robot)),
                "it stays a head on another screen"
            );
            robot.head_only = false;
            run(&mut robot, 1.5);
            assert!(has_body(&picture_of(&mut robot)));
        }
    }

    /// Writes the body folding up into the head, step by step:
    /// `ROBOT_FOLDS=/some/file.png cargo test --release draws_the_folding`
    #[test]
    fn draws_the_folding() {
        let (w, h) = (WIDTH as u32, HEIGHT as u32);
        let mut sheet = Pixmap::new(w * 8, h * 2).unwrap();
        sheet.fill(Color::from_rgba8(135, 145, 166, 255));
        for (row, mood) in [Mood::Ready, Mood::Working].into_iter().enumerate() {
            let mut robot = Robot::new();
            robot.mood = mood;
            run(&mut robot, 3.0);
            for column in 0..8 {
                let mut one = Pixmap::new(w, h).unwrap();
                robot.draw(&mut one.as_mut(), 1.0);
                let spot = ((w * column) as i32, (h * row as u32) as i32);
                sheet.as_mut().draw_pixmap(
                    spot.0,
                    spot.1,
                    one.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                robot.head_only = true;
                run(&mut robot, if column < 6 { 0.05 } else { 1.0 });
            }
        }
        if let Ok(path) = std::env::var("ROBOT_FOLDS") {
            sheet.save_png(path).unwrap();
        }
    }

    /// Writes one picture per mood so the look can be checked by eye:
    /// `ROBOT_SHEET=/some/file.png cargo test --release draws_every_mood`
    #[test]
    fn draws_every_mood() {
        let scale = 1.5;
        let (w, h) = ((WIDTH * scale) as u32, (HEIGHT * scale) as u32);
        let looks = [
            (Mood::Ready, false, 3.0),
            (Mood::Listening, false, 3.0),
            (Mood::Working, false, 3.0),
            (Mood::Ready, true, 3.0),
            (Mood::Ready, false, 0.42),
        ];
        let mut sheet = Pixmap::new(w * looks.len() as u32, h).unwrap();
        sheet.fill(Color::from_rgba8(135, 145, 166, 255));
        for (i, (mood, pointing, seconds)) in looks.into_iter().enumerate() {
            let mut robot = Robot::new();
            (robot.mood, robot.pointing) = (mood, pointing);
            run(&mut robot, seconds);
            let mut one = Pixmap::new(w, h).unwrap();
            robot.draw(&mut one.as_mut(), scale);
            assert!(one.pixels().iter().any(|p| p.alpha() > 0));
            let left = (w * i as u32) as i32;
            sheet.as_mut().draw_pixmap(
                left,
                0,
                one.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        if let Ok(path) = std::env::var("ROBOT_SHEET") {
            sheet.save_png(path).unwrap();
        }
    }

    #[test]
    fn turns_its_eyes_to_the_mouse_on_either_side_of_the_card() {
        for facing_right in [false, true] {
            let mut robot = Robot::new();
            (robot.facing_right, robot.mouse) = (facing_right, Some((1.0, -0.5)));
            run(&mut robot, 3.0);
            let on_screen = if facing_right {
                -robot.gaze.0
            } else {
                robot.gaze.0
            };
            assert!(on_screen > 0.95 && robot.gaze.1 < -0.45 && robot.watching > 0.95);
            robot.pointing = true;
            run(&mut robot, 2.0);
            assert!(robot.watching < 0.05, "it looks at what it points at");
        }
    }

    /// Writes a picture of the robot looking in nine directions, on both sides of the card:
    /// `ROBOT_LOOKS=/some/file.png cargo test --release draws_every_direction`
    #[test]
    fn draws_every_direction() {
        let (w, h) = (WIDTH as u32, 190);
        let mut sheet = Pixmap::new(w * 6, h * 3).unwrap();
        sheet.fill(Color::from_rgba8(135, 145, 166, 255));
        for at in 0..18 {
            let (column, row) = (at % 6, at / 6);
            let mut robot = Robot::new();
            robot.facing_right = column >= 3;
            robot.mouse =
                Some(((column % 3) as f32 - 1.0, row as f32 - 1.0)).map(|(x, y): (f32, f32)| {
                    let far = (x * x + y * y).sqrt().max(1.0);
                    (x / far, y / far)
                });
            run(&mut robot, 3.0);
            let mut one = Pixmap::new(w, HEIGHT as u32).unwrap();
            robot.draw(&mut one.as_mut(), 1.0);
            let spot = ((w * column) as i32, (h * row) as i32);
            sheet.as_mut().draw_pixmap(
                spot.0,
                spot.1,
                one.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        if let Ok(path) = std::env::var("ROBOT_LOOKS") {
            sheet.save_png(path).unwrap();
        }
    }

    /// Writes the picture the app menu icon is cut from:
    /// `ROBOT_ICON=/some/file.png cargo test --release draws_the_icon`
    #[test]
    fn draws_the_icon() {
        let scale = 4.0;
        let mut robot = Robot::new();
        run(&mut robot, 3.0);
        let mut picture = Pixmap::new((WIDTH * scale) as u32, (HEIGHT * scale) as u32).unwrap();
        robot.draw(&mut picture.as_mut(), scale);
        assert_eq!(
            picture.pixel(0, 0).unwrap().alpha(),
            0,
            "the background must stay see-through"
        );
        if let Ok(path) = std::env::var("ROBOT_ICON") {
            picture.save_png(path).unwrap();
        }
    }

    /// `cargo test --release speed -- --ignored --nocapture --test-threads 1`
    #[test]
    #[ignore]
    fn speed_of_the_robot() {
        for (name, mood, pointing, scale) in [
            ("ready", Mood::Ready, false, 0.85),
            ("ready, 1.25 screen", Mood::Ready, false, 1.0625),
            ("working", Mood::Working, false, 0.85),
            ("pointing", Mood::Ready, true, 0.85),
        ] {
            let mut robot = Robot::new();
            (robot.mood, robot.pointing, robot.mouse) = (mood, pointing, Some((0.6, -0.5)));
            run(&mut robot, 3.0);
            let mut canvas = Pixmap::new((WIDTH * scale) as u32, (HEIGHT * scale) as u32).unwrap();
            crate::tests::speed(&format!("robot {name}"), 300, || {
                robot.step(1.0 / 60.0);
                canvas.fill(Color::TRANSPARENT);
                robot.draw(&mut canvas.as_mut(), scale);
            });
            crate::tests::keep_picture(&format!("robot {name}"), &canvas);
        }
    }

    #[test]
    fn drawing_is_fast_enough_for_smooth_movement() {
        let mut robot = Robot::new();
        robot.mood = Mood::Working;
        run(&mut robot, 2.0);
        let mut canvas = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
        let started = std::time::Instant::now();
        for _ in 0..200 {
            robot.step(1.0 / 60.0);
            canvas.fill(Color::TRANSPARENT);
            robot.draw(&mut canvas.as_mut(), 1.0);
        }
        let each = started.elapsed().as_secs_f32() * 1000.0 / 200.0;
        println!("one picture takes {each:.2} ms");
        assert!(each < 8.0, "one picture takes {each:.2} ms");
    }
}
