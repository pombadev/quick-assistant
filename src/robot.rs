use std::f32::consts::{PI, TAU};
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

/// The middle of the face inside the robot's own window.
pub const FACE: (f32, f32) = (HOLE.0, HOLE.1 - 232.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mood {
    #[default]
    Ready,
    Listening,
    Working,
    Talking,
}

impl Mood {
    fn tint(self) -> [u8; 3] {
        match self {
            Mood::Listening => [255, 120, 90],
            Mood::Working => [255, 205, 110],
            Mood::Ready | Mood::Talking => [120, 215, 255],
        }
    }
}

pub struct Robot {
    pub mood: Mood,
    pub pointing: bool,
    pub facing_right: bool,
    /// How loud the voice is right now, 0 to 1. Opens the mouth.
    pub voice: f32,
    /// Which way the mouse is, -1 to 1 for left to right and up to down. None looks straight ahead.
    pub mouse: Option<(f32, f32)>,
    /// False sends the robot down into the hole.
    pub up: bool,
    time: f32,
    rise: f32,
    hole: f32,
    mouth: f32,
    gaze: (f32, f32),
    /// 0 looks straight ahead, 1 looks where the gaze goes.
    watching: f32,
    waving_hand: (f32, f32),
    resting_hand: (f32, f32),
    night: Pixmap,
}

impl Robot {
    pub fn new() -> Self {
        Self {
            mood: Mood::Ready,
            pointing: false,
            facing_right: false,
            voice: 0.0,
            mouse: None,
            up: true,
            time: 0.0,
            rise: 0.0,
            hole: 0.0,
            mouth: 0.0,
            gaze: (0.0, 0.0),
            watching: 0.0,
            waving_hand: (-60.0, -110.0),
            resting_hand: (60.0, -110.0),
            night: night_sky(),
        }
    }

    pub fn is_hidden(&self) -> bool {
        !self.up && self.rise <= 0.0 && self.hole <= 0.0
    }

    fn dipping(&self) -> bool {
        self.mood == Mood::Working && !self.pointing
    }

    fn sink(&self) -> f32 {
        (1.0 - self.rise).powi(2) * FULL_DROP
    }

    fn hover(&self) -> f32 {
        (self.time * 2.0).sin() * 6.0
    }

    pub fn step(&mut self, dt: f32) {
        self.time += dt;
        let t = self.time;
        let hole_needed = !self.up || self.pointing || self.dipping() || self.rise < 0.97;
        let hole_goal = if self.is_down_for_good() || !hole_needed { 0.0 } else { 1.0 };
        self.hole += (hole_goal - self.hole).clamp(-dt * 4.0, dt * 6.0);

        let rise_goal = match (self.up, self.dipping()) {
            (false, _) => 0.0,
            (true, true) => 0.5 + (t * 2.4).sin() * 0.05,
            (true, false) => 1.0,
        };
        if self.hole > 0.6 || rise_goal <= self.rise {
            self.rise += (rise_goal - self.rise).clamp(-dt * 2.7, dt * 2.4);
        }
        self.mouth += (self.voice - self.mouth) * settle(20.0, dt);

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
                Mood::Talking => ((-90.0, -136.0 - self.mouth * 34.0), (80.0, -124.0)),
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

    pub fn draw(&self, canvas: &mut PixmapMut, scale: f32) {
        let mut place = Transform::from_translate(HOLE.0, HOLE.1).post_scale(scale, scale);
        if self.facing_right {
            place = Transform::from_scale(-1.0, 1.0).post_concat(place);
        }
        self.draw_hole_back(canvas, place);
        if self.rise > 0.0 {
            let mask = (self.sink() > 1.0).then(|| above_hole(canvas, place)).flatten();
            self.draw_body(canvas, place.pre_translate(0.0, self.sink()), mask.as_ref());
        }
        self.draw_hole_front(canvas, place);
        if self.dipping() && self.rise > 0.0 {
            let on_body = place.pre_translate(0.0, self.sink());
            for (hand, side) in [(self.waving_hand, 1.0), (self.resting_hand, -1.0)] {
                let hand = mitten(hand, side, false);
                outline_then_fill(canvas, &hand, on_body, None);
            }
        }
    }

    fn draw_hole_back(&self, canvas: &mut PixmapMut, place: Transform) {
        if self.hole <= 0.01 {
            return;
        }
        let grown = place.pre_scale(self.hole, self.hole);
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
        if let (Some(shader), Some(path)) = (dark, oval(0.0, 0.0, HOLE_RADIUS.0, HOLE_RADIUS.1, 0.0)) {
            let paint = Paint { shader, ..Paint::default() };
            canvas.fill_path(&path, &paint, FillRule::Winding, grown, None);
        }
        rim(canvas, grown, PI, TAU);
    }

    fn draw_hole_front(&self, canvas: &mut PixmapMut, place: Transform) {
        if self.hole <= 0.01 {
            return;
        }
        let grown = place.pre_scale(self.hole, self.hole);
        rim(canvas, grown, 0.0, PI);
        let speed = if self.dipping() { 3.6 } else { 1.4 };
        let t = self.time;
        for i in 0..14 {
            let n = i as f32;
            let angle = n / 14.0 * TAU + t * speed;
            let spread = 1.1 + 0.16 * (t * 3.0 + n * 2.0).sin();
            let radius = 1.2 + 1.6 * (t * 4.0 + n).sin().abs();
            let x = angle.cos() * HOLE_RADIUS.0 * spread;
            let y = angle.sin() * HOLE_RADIUS.1 * spread * 1.4 - 7.0;
            self.spark(canvas, x, y, radius, grown);
        }
    }

    fn spark(&self, canvas: &mut PixmapMut, x: f32, y: f32, radius: f32, place: Transform) {
        for (grow, alpha) in [(3.2, 28), (1.9, 70), (1.0, 255)] {
            if let Some(path) = PathBuilder::from_circle(x, y, radius * grow) {
                fill(canvas, &path, self.tint(alpha), place, None);
            }
        }
    }

    fn tint(&self, alpha: u8) -> [u8; 4] {
        let [r, g, b] = self.mood.tint();
        [r, g, b, alpha]
    }

    fn draw_body(&self, canvas: &mut PixmapMut, place: Transform, mask: Option<&Mask>) {
        let hover = self.hover();
        let tilt = match self.mood {
            Mood::Listening => -0.16,
            Mood::Working if !self.pointing => (self.time * 2.4).sin() * 0.08,
            _ => 0.0,
        };
        let (gaze, watching) = (self.gaze, self.watching);
        let tilt = tilt + gaze.0 * 0.07 * watching;
        let head = (gaze.0 * 4.0 * watching, -232.0 + hover + gaze.1 * 4.0 * watching);

        self.draw_jet(canvas, place, mask);
        if self.pointing {
            self.draw_dust(canvas, place, mask);
        }

        let shapes = [
            torso(hover),
            oval(head.0, head.1, 66.0, 48.0, tilt),
            mitten(self.waving_hand, 1.0, self.pointing),
            mitten(self.resting_hand, -1.0, false),
        ];
        for shape in &shapes[..2] {
            outline(canvas, shape, INK, LINE * 2.0, place, mask);
        }
        for shape in &shapes[..2] {
            fill_some(canvas, shape, SHELL, place, mask);
        }
        fill_some(canvas, &torso_shade(hover), SHADE, place, mask);
        if !self.dipping() {
            for shape in &shapes[2..] {
                outline_then_fill(canvas, shape, place, mask);
            }
        }

        let turned = toward((-7.0, 2.0), (gaze.0 * 11.0, 2.0 + gaze.1 * 7.0), watching);
        let visor = oval(head.0 + turned.0, head.1 + turned.1, 50.0, 33.0, tilt);
        self.window_to_night(canvas, &visor, place, mask);
        fill_some(canvas, &visor, [5, 6, 26, 102], place, mask);
        outline(canvas, &visor, INK, LINE, place, mask);

        let chest = PathBuilder::from_circle(-6.0, -134.0 + hover, 17.0);
        self.window_to_night(canvas, &chest, place, mask);
        outline(canvas, &chest, INK, LINE, place, mask);

        let eyes = toward((-9.0, 0.0), (gaze.0 * 23.0, gaze.1 * 15.0 - 2.0), watching);
        let face = place.pre_translate(head.0 + eyes.0, head.1 + eyes.1).pre_rotate(tilt.to_degrees());
        self.draw_face(canvas, face, mask);
    }

    fn draw_jet(&self, canvas: &mut PixmapMut, place: Transform, mask: Option<&Mask>) {
        let strength = 0.55 + 0.25 * (self.time * 9.0).sin();
        for (grow, alpha) in [(1.9, 30.0), (1.45, 60.0), (1.0, 255.0)] {
            let jet = oval(0.0, -40.0 + self.hover(), 15.0 * grow, 6.0 * grow, 0.0);
            fill_some(canvas, &jet, self.tint((alpha * strength) as u8), place, mask);
        }
    }

    fn draw_dust(&self, canvas: &mut PixmapMut, place: Transform, mask: Option<&Mask>) {
        let (from, to) = ((-40.0, -140.0), (self.waving_hand.0, self.waving_hand.1 + 18.0));
        for i in 0..12 {
            let along = (i as f32 / 12.0 + self.time * 0.5).fract();
            let lift = (along * PI).sin();
            let (x, y) = toward(from, to, along);
            if let Some(dot) = PathBuilder::from_circle(x, y - lift * 16.0, 0.8 + 2.4 * lift) {
                fill(canvas, &dot, self.tint(255), place, mask);
            }
        }
    }

    fn window_to_night(&self, canvas: &mut PixmapMut, shape: &Option<Path>, place: Transform, mask: Option<&Mask>) {
        let Some(shape) = shape else { return };
        let drift = Transform::from_translate(-self.time * 16.0, 0.0);
        let shader = Pattern::new(self.night.as_ref(), SpreadMode::Reflect, FilterQuality::Bilinear, 1.0, drift);
        let paint = Paint { shader, ..Paint::default() };
        canvas.fill_path(shape, &paint, FillRule::Winding, place, mask);
    }

    fn draw_face(&self, canvas: &mut PixmapMut, face: Transform, mask: Option<&Mask>) {
        let height = 24.0 * (1.0 - blink(self.time) * 0.9);
        let look_up = if self.dipping() { -7.0 * (1.0 - self.watching) } else { 0.0 };
        for side in [-1.0, 1.0] {
            let eye = capsule(side * 19.0, look_up, 15.0, height);
            self.glow(canvas, &eye, face, mask);
        }
        let mouth = if self.mood == Mood::Listening {
            PathBuilder::from_circle(0.0, 19.0, 5.0)
        } else {
            oval(0.0, 19.0, 9.0 - self.mouth, 1.6 + self.mouth * 7.0, 0.0)
        };
        self.glow(canvas, &mouth, face, mask);
    }

    fn glow(&self, canvas: &mut PixmapMut, shape: &Option<Path>, place: Transform, mask: Option<&Mask>) {
        for (width, alpha) in [(15.0, 16), (10.0, 26), (5.0, 48)] {
            outline(canvas, shape, self.tint(alpha), width, place, mask);
        }
        fill_some(canvas, shape, self.tint(255), place, mask);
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
    if phase < 0.18 { (phase / 0.18 * PI).sin() } else { 0.0 }
}

fn solid([r, g, b, a]: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint
}

fn fill(canvas: &mut PixmapMut, path: &Path, color: [u8; 4], place: Transform, mask: Option<&Mask>) {
    canvas.fill_path(path, &solid(color), FillRule::Winding, place, mask);
}

fn fill_some(canvas: &mut PixmapMut, path: &Option<Path>, color: [u8; 4], place: Transform, mask: Option<&Mask>) {
    if let Some(path) = path {
        fill(canvas, path, color, place, mask);
    }
}

fn outline(canvas: &mut PixmapMut, path: &Option<Path>, color: [u8; 4], width: f32, place: Transform, mask: Option<&Mask>) {
    if let Some(path) = path {
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        canvas.stroke_path(path, &solid(color), &stroke, place, mask);
    }
}

fn outline_then_fill(canvas: &mut PixmapMut, path: &Option<Path>, place: Transform, mask: Option<&Mask>) {
    outline(canvas, path, INK, LINE * 2.0, place, mask);
    fill_some(canvas, path, SHELL, place, mask);
}

fn rim(canvas: &mut PixmapMut, place: Transform, from: f32, to: f32) {
    let mut arc = PathBuilder::new();
    for i in 0..=32 {
        let angle = from + (to - from) * i as f32 / 32.0;
        let (x, y) = (angle.cos() * HOLE_RADIUS.0, angle.sin() * HOLE_RADIUS.1);
        if i == 0 { arc.move_to(x, y) } else { arc.line_to(x, y) }
    }
    let arc = arc.finish();
    for (width, color) in [(13.0, [255, 143, 90, 56]), (8.0, [255, 171, 106, 112]), (4.0, [255, 220, 166, 255])] {
        outline(canvas, &arc, color, width, place, None);
    }
}

fn above_hole(canvas: &PixmapMut, place: Transform) -> Option<Mask> {
    let mut mask = Mask::new(canvas.width(), canvas.height())?;
    let mut opening = PathBuilder::new();
    opening.push_rect(Rect::from_ltrb(-WIDTH, -HEIGHT, WIDTH, 0.0)?);
    opening.push_path(&oval(0.0, 0.0, HOLE_RADIUS.0, HOLE_RADIUS.1, 0.0)?);
    mask.fill_path(&opening.finish()?, FillRule::Winding, true, place);
    Some(mask)
}

fn oval(x: f32, y: f32, rx: f32, ry: f32, tilt: f32) -> Option<Path> {
    let path = PathBuilder::from_oval(Rect::from_ltrb(-rx, -ry, rx, ry)?)?;
    path.transform(Transform::from_rotate(tilt.to_degrees()).post_translate(x, y))
}

fn capsule(x: f32, y: f32, width: f32, height: f32) -> Option<Path> {
    rounded(x - width / 2.0, y - height / 2.0, width, height, width.min(height) / 2.0)
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let bend = r * 0.5523;
    let (right, bottom) = (x + w, y + h);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(right - r, y);
    p.cubic_to(right - r + bend, y, right, y + r - bend, right, y + r);
    p.line_to(right, bottom - r);
    p.cubic_to(right, bottom - r + bend, right - r + bend, bottom, right - r, bottom);
    p.line_to(x + r, bottom);
    p.cubic_to(x + r - bend, bottom, x, bottom - r + bend, x, bottom - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - bend, x + r - bend, y, x + r, y);
    p.close();
    p.finish()
}

fn torso(hover: f32) -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(-42.0, -172.0 + hover);
    p.cubic_to(-52.0, -108.0 + hover, -18.0, -52.0 + hover, 0.0, -52.0 + hover);
    p.cubic_to(18.0, -52.0 + hover, 52.0, -108.0 + hover, 42.0, -172.0 + hover);
    p.quad_to(0.0, -192.0 + hover, -42.0, -172.0 + hover);
    p.close();
    p.finish()
}

fn torso_shade(hover: f32) -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(40.0, -168.0 + hover);
    p.cubic_to(50.0, -108.0 + hover, 18.0, -54.0 + hover, 2.0, -54.0 + hover);
    p.cubic_to(20.0, -84.0 + hover, 28.0, -130.0 + hover, 24.0, -176.0 + hover);
    p.close();
    p.finish()
}

fn mitten((x, y): (f32, f32), side: f32, pointing: bool) -> Option<Path> {
    let mut p = PathBuilder::new();
    if pointing {
        p.push_path(&rounded(x - 6.0, y - 23.0, 12.0, 30.0, 6.0)?);
    } else {
        p.push_path(&oval(x + side * 11.0, y + 3.0, 6.0, 9.0, -side * 0.5)?);
    }
    p.push_path(&oval(x, y + 10.0, 16.0, 15.0, 0.0)?);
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
    let clouds = [[255, 60, 150], [70, 90, 255], [255, 130, 60], [20, 190, 220], [150, 70, 255]];
    let mut canvas = sky.as_mut();
    for i in 0..34 {
        let (x, y, radius) = (random() * w as f32, random() * h as f32, 60.0 + random() * 120.0);
        let [r, g, b] = clouds[i % clouds.len()];
        let center = Point::from_xy(x, y);
        let stops = vec![
            GradientStop::new(0.0, Color::from_rgba8(r, g, b, 150)),
            GradientStop::new(1.0, Color::from_rgba8(r, g, b, 0)),
        ];
        let Some(shader) = RadialGradient::new(center, 0.0, center, radius, stops, SpreadMode::Pad, Transform::identity()) else {
            continue;
        };
        let paint = Paint { shader, blend_mode: BlendMode::Screen, ..Paint::default() };
        if let Some(cloud) = PathBuilder::from_circle(x, y, radius) {
            canvas.fill_path(&cloud, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    for i in 0..420 {
        let (x, y) = (random() * w as f32, random() * h as f32);
        let radius = 0.6 + random().powi(5) * 2.4;
        let warm = if i % 6 == 0 { [255, 227, 176] } else { [255, 255, 255] };
        let alpha = (100.0 + random() * 155.0) as u8;
        if let Some(star) = PathBuilder::from_circle(x, y, radius) {
            fill(&mut canvas, &star, [warm[0], warm[1], warm[2], alpha], Transform::identity(), None);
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
            (Mood::Talking, false, 3.0),
            (Mood::Talking, true, 3.0),
            (Mood::Ready, false, 0.42),
        ];
        let mut sheet = Pixmap::new(w * looks.len() as u32, h).unwrap();
        sheet.fill(Color::from_rgba8(135, 145, 166, 255));
        for (i, (mood, pointing, seconds)) in looks.into_iter().enumerate() {
            let mut robot = Robot::new();
            (robot.mood, robot.pointing) = (mood, pointing);
            robot.voice = if mood == Mood::Talking { 0.7 } else { 0.0 };
            run(&mut robot, seconds);
            let mut one = Pixmap::new(w, h).unwrap();
            robot.draw(&mut one.as_mut(), scale);
            assert!(one.pixels().iter().any(|p| p.alpha() > 0));
            let left = (w * i as u32) as i32;
            sheet.as_mut().draw_pixmap(left, 0, one.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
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
            let on_screen = if facing_right { -robot.gaze.0 } else { robot.gaze.0 };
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
            robot.mouse = Some(((column % 3) as f32 - 1.0, row as f32 - 1.0)).map(|(x, y): (f32, f32)| {
                let far = (x * x + y * y).sqrt().max(1.0);
                (x / far, y / far)
            });
            run(&mut robot, 3.0);
            let mut one = Pixmap::new(w, HEIGHT as u32).unwrap();
            robot.draw(&mut one.as_mut(), 1.0);
            let spot = ((w * column) as i32, (h * row) as i32);
            sheet.as_mut().draw_pixmap(spot.0, spot.1, one.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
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
        assert_eq!(picture.pixel(0, 0).unwrap().alpha(), 0, "the background must stay see-through");
        if let Ok(path) = std::env::var("ROBOT_ICON") {
            picture.save_png(path).unwrap();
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
