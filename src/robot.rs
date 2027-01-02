//! Bendy, the steel robot next to the box, and the tail that makes the box his speech bubble.
use crate::layer::{Area, Layer, steadied};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::LazyLock;
use std::time::Duration;
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Rect, Stroke,
    Transform,
};

type Color = [u8; 4];
type Spot = (f32, f32);

pub const WIDTH: f32 = 330.0;
pub const HEIGHT: f32 = 438.0;
/// The middle of the hole, where he stands. Everything below is counted from here.
const HOLE: Spot = (WIDTH / 2.0, 402.0);
const HOLE_RADIUS: Spot = (112.0, 23.0);
/// Where his shoulders are while he stands on the ground.
const SHOULDERS: f32 = -184.0;
/// Where the head sits, from the shoulders. The body folds up to here.
const HEAD: Spot = (-2.0, -90.0);
const NECK: f32 = 54.0;
const FULL_DROP: f32 = 430.0;
/// While he works, he stands this deep in the hole.
const WORKING_DEPTH: f32 = 138.0;
const TOO_SMALL_TO_SEE: f32 = 0.03;
pub const FACE: Spot = (HOLE.0, HOLE.1 + SHOULDERS + HEAD.1);
/// The tip of his finger when he points to the left.
pub const FINGERTIP: Spot = (HOLE.0 - 152.0, HOLE.1 + SHOULDERS - 20.0);

const INK: Color = [21, 23, 28, 255];
const METAL: Color = [157, 180, 198, 255];
const SHADE: Color = [111, 138, 159, 255];
const SHINE: Color = [198, 214, 226, 255];
const TEETH: Color = [251, 243, 210, 255];
const TONGUE: Color = [216, 98, 92, 255];
const GOGGLES: Color = [26, 24, 32, 255];
const DEPTHS: Color = [21, 18, 46, 255];
const WHITE: Color = [255, 255, 255, 255];
const LINE: f32 = 4.0;
const LIMB: f32 = 17.0;

/// How hard everything is pulled to where it should be, and how much that is slowed down.
const PULL: f32 = 130.0;
const DRAG: f32 = 15.5;
const LONGEST_STEP: f32 = 1.0 / 180.0;
/// Closer than this to its goal, a spring stops, because nobody can see it swing.
const AT_REST: f32 = 0.003;
const HOPS_LAST: f32 = 1.8;

/// Time from one picture to the next. Breathing is so slow that more pictures would look the same.
const MOVING: Duration = Duration::from_millis(13);
const SHAKING: Duration = Duration::from_millis(30);
const CALM: Duration = Duration::from_millis(47);

const ROOM_FOR_CORNER: f32 = 30.0;
const TAIL_ROOT: f32 = 20.0;
/// A box that is much lower than his mouth has a tail that only points there.
const LONGEST_TAIL: f32 = 84.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mood {
    Ready,
    Listening,
    Working,
    Asking,
    Done,
    Failed,
}

/// The side of the box that is next to him, in the measure of his window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bubble {
    pub edge: f32,
    pub top: f32,
    pub bottom: f32,
    pub fill: Color,
    pub line: Color,
    pub line_width: f32,
}

#[derive(Clone, Copy, PartialEq)]
struct Mouth {
    middle: f32,
    half: f32,
    /// How far down the lips are, at five places from left to right.
    upper_lip: [f32; 5],
    lower_lip: [f32; 5],
    /// How much of the opening the teeth fill.
    upper_teeth: f32,
    lower_teeth: f32,
}

#[derive(Clone, Copy, PartialEq)]
struct Arm {
    /// The four points of one curve.
    bend: [[f32; 2]; 4],
    /// Across, down, and turned in degrees.
    hand: [f32; 3],
    /// Across, turned in degrees, and how long.
    fingers: [[f32; 3]; 3],
}

#[derive(Clone, Copy, PartialEq)]
struct Pose {
    tint: [f32; 3],
    mouth: Mouth,
    pupils: f32,
    left: Arm,
    right: Arm,
    /// Of the head, in degrees.
    lean: f32,
}

const OPEN: [[f32; 3]; 3] = [[-10.0, -14.0, 20.0], [1.0, 3.0, 22.0], [11.0, 20.0, 19.0]];
const POINTING: [[f32; 3]; 3] = [[-8.0, -6.0, 36.0], [3.0, 8.0, 13.0], [11.0, 26.0, 13.0]];

const LEFT_HANGS: Arm = Arm {
    bend: [[-38.0, 2.0], [-66.0, 30.0], [-74.0, 66.0], [-66.0, 96.0]],
    hand: [-65.0, 110.0, 176.0],
    fingers: OPEN,
};
const RIGHT_HANGS: Arm = Arm {
    bend: [[46.0, 2.0], [72.0, 30.0], [76.0, 66.0], [66.0, 94.0]],
    hand: [64.0, 108.0, 186.0],
    fingers: OPEN,
};
const LEFT_POINTS: Arm = Arm {
    bend: [[-38.0, 2.0], [-62.0, 20.0], [-84.0, 8.0], [-102.0, -6.0]],
    hand: [-113.0, -13.0, -62.0],
    fingers: POINTING,
};
const RIGHT_ON_HIP: Arm = Arm {
    bend: [[46.0, 2.0], [86.0, 20.0], [92.0, 54.0], [66.0, 68.0]],
    hand: [56.0, 72.0, 232.0],
    fingers: OPEN,
};
const LEFT_UP: Arm = Arm {
    bend: [[-38.0, 2.0], [-76.0, 8.0], [-92.0, -18.0], [-92.0, -46.0]],
    hand: [-92.0, -60.0, -10.0],
    fingers: OPEN,
};
const RIGHT_UP: Arm = Arm {
    bend: [[46.0, 2.0], [84.0, 8.0], [96.0, -22.0], [92.0, -52.0]],
    hand: [92.0, -66.0, 8.0],
    fingers: OPEN,
};
const RIGHT_AT_EAR: Arm = Arm {
    bend: [[46.0, 2.0], [92.0, 14.0], [104.0, -30.0], [78.0, -62.0]],
    hand: [71.0, -74.0, -30.0],
    fingers: OPEN,
};
const LEFT_ON_RIM: Arm = Arm {
    bend: [[-38.0, 2.0], [-62.0, -26.0], [-92.0, -14.0], [-90.0, 18.0]],
    hand: [-90.0, 32.0, 180.0],
    fingers: OPEN,
};
const RIGHT_ON_RIM: Arm = Arm {
    bend: [[46.0, 2.0], [70.0, -26.0], [102.0, -14.0], [100.0, 18.0]],
    hand: [100.0, 32.0, 180.0],
    fingers: OPEN,
};
const LEFT_DROOPS: Arm = Arm {
    bend: [[-38.0, 2.0], [-58.0, 30.0], [-62.0, 66.0], [-56.0, 100.0]],
    hand: [-55.0, 114.0, 176.0],
    fingers: OPEN,
};
const RIGHT_DROOPS: Arm = Arm {
    bend: [[46.0, 2.0], [64.0, 30.0], [66.0, 66.0], [58.0, 98.0]],
    hand: [57.0, 112.0, 186.0],
    fingers: OPEN,
};

const SMIRK: Mouth = Mouth {
    middle: -3.0,
    half: 35.0,
    upper_lip: [2.0, 6.0, 4.0, -5.0, -15.0],
    lower_lip: [13.0, 20.0, 17.0, 8.0, -5.0],
    upper_teeth: 0.5,
    lower_teeth: 0.5,
};
const ROUND: Mouth = Mouth {
    middle: -3.0,
    half: 15.0,
    upper_lip: [2.0, -9.0, -12.0, -9.0, 2.0],
    lower_lip: [6.0, 17.0, 20.0, 17.0, 6.0],
    upper_teeth: 0.0,
    lower_teeth: 0.0,
};
const GRITTED: Mouth = Mouth {
    middle: -4.0,
    half: 36.0,
    upper_lip: [-9.0; 5],
    lower_lip: [17.0; 5],
    upper_teeth: 0.5,
    lower_teeth: 0.5,
};
const DOUBTFUL: Mouth = Mouth {
    middle: -1.0,
    half: 26.0,
    upper_lip: [5.0, 1.0, -3.0, -6.0, -8.0],
    lower_lip: [12.0, 11.0, 8.0, 6.0, 2.0],
    upper_teeth: 0.5,
    lower_teeth: 0.5,
};
const GRIN: Mouth = Mouth {
    middle: -3.0,
    half: 34.0,
    upper_lip: [-10.0; 5],
    lower_lip: [-2.0, 15.0, 23.0, 15.0, -2.0],
    upper_teeth: 0.42,
    lower_teeth: 0.0,
};
const WOBBLY: Mouth = Mouth {
    middle: -3.0,
    half: 33.0,
    upper_lip: [6.0, -5.0, 1.0, -5.0, 6.0],
    lower_lip: [17.0, 12.0, 15.0, 12.0, 17.0],
    upper_teeth: 0.5,
    lower_teeth: 0.5,
};

/// His mouth while he speaks, between two words and at the loudest.
const SPEAKS_SHUT: Mouth = Mouth {
    middle: -3.0,
    half: 29.0,
    upper_lip: [2.0, 1.0, 1.0, 0.0, -2.0],
    lower_lip: [8.0, 10.0, 10.0, 9.0, 5.0],
    upper_teeth: 0.5,
    lower_teeth: 0.5,
};
const SPEAKS_LOUD: Mouth = Mouth {
    middle: -3.0,
    half: 25.0,
    upper_lip: [-4.0, -11.0, -12.0, -11.0, -6.0],
    lower_lip: [6.0, 23.0, 29.0, 23.0, 4.0],
    upper_teeth: 0.28,
    lower_teeth: 0.0,
};
/// Few enough that the pictures of his head can be kept.
const WAYS_TO_OPEN: f32 = 6.0;

impl Mouth {
    fn speaking(open: f32) -> Self {
        let open = (open.clamp(0.0, 1.0) * WAYS_TO_OPEN).round() / WAYS_TO_OPEN;
        let between = |shut: f32, loud: f32| shut + (loud - shut) * open;
        let (shut, loud) = (SPEAKS_SHUT, SPEAKS_LOUD);
        let lip =
            |shut: [f32; 5], loud: [f32; 5]| std::array::from_fn(|at| between(shut[at], loud[at]));
        Self {
            middle: between(shut.middle, loud.middle),
            half: between(shut.half, loud.half),
            upper_lip: lip(shut.upper_lip, loud.upper_lip),
            lower_lip: lip(shut.lower_lip, loud.lower_lip),
            upper_teeth: between(shut.upper_teeth, loud.upper_teeth),
            lower_teeth: between(shut.lower_teeth, loud.lower_teeth),
        }
    }
}

impl Mood {
    fn tint(self) -> [f32; 3] {
        match self {
            Self::Ready | Self::Asking | Self::Done => [120.0, 215.0, 255.0],
            Self::Listening => [155.0, 126.0, 245.0],
            Self::Working | Self::Failed => [255.0, 205.0, 110.0],
        }
    }

    fn pose(self) -> Pose {
        let (mouth, pupils, left, right, lean) = match self {
            Self::Ready => (SMIRK, 0.36, LEFT_HANGS, RIGHT_HANGS, -3.0),
            Self::Listening => (ROUND, 0.52, LEFT_HANGS, RIGHT_AT_EAR, 9.0),
            Self::Working => (GRITTED, 0.30, LEFT_ON_RIM, RIGHT_ON_RIM, 0.0),
            Self::Asking => (DOUBTFUL, 0.40, LEFT_POINTS, RIGHT_ON_HIP, -13.0),
            Self::Done => (GRIN, 0.48, LEFT_UP, RIGHT_UP, 4.0),
            Self::Failed => (WOBBLY, 0.22, LEFT_DROOPS, RIGHT_DROOPS, -7.0),
        };
        Pose {
            tint: self.tint(),
            mouth,
            pupils,
            left,
            right,
            lean,
        }
    }
}

/// Numbers that swing to a new place like a weight on a spring.
trait Springy: Sized {
    fn swing(&mut self, goal: &Self, speed: &mut Self, dt: f32);
    fn largest(&self) -> f32;
    fn farthest(&self, other: &Self) -> f32;
}

impl Springy for f32 {
    fn swing(&mut self, goal: &Self, speed: &mut Self, dt: f32) {
        *speed += ((goal - *self) * PULL - *speed * DRAG) * dt;
        *self += *speed * dt;
    }

    fn largest(&self) -> f32 {
        self.abs()
    }

    fn farthest(&self, other: &Self) -> f32 {
        (self - other).abs()
    }
}

impl<T: Springy, const N: usize> Springy for [T; N] {
    fn swing(&mut self, goal: &Self, speed: &mut Self, dt: f32) {
        for ((value, goal), speed) in self.iter_mut().zip(goal).zip(speed) {
            value.swing(goal, speed, dt);
        }
    }

    fn largest(&self) -> f32 {
        self.iter().map(T::largest).fold(0.0, f32::max)
    }

    fn farthest(&self, other: &Self) -> f32 {
        let pairs = self.iter().zip(other);
        pairs
            .map(|(one, other)| one.farthest(other))
            .fold(0.0, f32::max)
    }
}

macro_rules! springy {
    ($name:ident: $($field:ident),+) => {
        impl Springy for $name {
            fn swing(&mut self, goal: &Self, speed: &mut Self, dt: f32) {
                $(self.$field.swing(&goal.$field, &mut speed.$field, dt);)+
            }

            fn largest(&self) -> f32 {
                [$(self.$field.largest()),+].into_iter().fold(0.0, f32::max)
            }

            fn farthest(&self, other: &Self) -> f32 {
                [$(self.$field.farthest(&other.$field)),+].into_iter().fold(0.0, f32::max)
            }
        }
    };
}
springy!(Mouth: middle, half, upper_lip, lower_lip, upper_teeth, lower_teeth);
springy!(Arm: bend, hand, fingers);
springy!(Pose: tint, mouth, pupils, left, right, lean);

const STILL: Pose = {
    let arm = Arm {
        bend: [[0.0; 2]; 4],
        hand: [0.0; 3],
        fingers: [[0.0; 3]; 3],
    };
    let mouth = Mouth {
        middle: 0.0,
        half: 0.0,
        upper_lip: [0.0; 5],
        lower_lip: [0.0; 5],
        upper_teeth: 0.0,
        lower_teeth: 0.0,
    };
    Pose {
        tint: [0.0; 3],
        mouth,
        pupils: 0.0,
        left: arm,
        right: arm,
        lean: 0.0,
    }
};

/// Everything that one picture of him depends on, in steps too small to see.
#[derive(Clone, PartialEq)]
struct Seen {
    scale: f32,
    facing_right: bool,
    ground: Transform,
    legs: Transform,
    trunk: Transform,
    /// Like the trunk, but not folded up.
    hands: Transform,
    head: Transform,
    sway: f32,
    pose: Pose,
    eyes: Eyes,
    is_up: bool,
    is_in_hole: bool,
    hole: f32,
    body_size: f32,
    bubble: Option<Bubble>,
    tail: f32,
}

#[derive(Clone, Copy, PartialEq)]
struct Eyes {
    tint: Color,
    look: Spot,
    open: f32,
    pupils: f32,
}

/// The parts of him that are kept as finished pictures. Breathing and swaying bring back the same few of each.
struct Layers {
    legs: Layer<f32>,
    trunk: Layer<(Arm, Arm)>,
    head: Layer<(Color, Mouth)>,
    eyes: Layer<Eyes>,
    hands: Layer<(Arm, Arm)>,
}

impl Layers {
    fn new() -> Self {
        Self {
            legs: Layer::new(12),
            trunk: Layer::new(6),
            head: Layer::new(8),
            eyes: Layer::new(5),
            hands: Layer::new(6),
        }
    }
}

pub struct Robot {
    pub mood: Mood,
    pub pointing: bool,
    pub facing_right: bool,
    /// Which way the mouse is, -1 to 1 for left to right and up to down. None looks straight ahead.
    pub mouse: Option<Spot>,
    /// False sends the robot down into the hole.
    pub up: bool,
    /// Folds the body and the hands up into the head.
    pub head_only: bool,
    /// The box, while it is there to speak through.
    pub bubble: Option<Bubble>,
    /// How far his mouth is open, from 0 to 1, while he speaks.
    pub speaking: Option<f32>,
    time: f32,
    pose: Pose,
    speed: Pose,
    /// How long ago he became happy about something that is done.
    happy_for: Option<f32>,
    /// Follows `speaking` without jumps.
    open: f32,
    /// 1 has its whole body, 0 is only a head.
    body: f32,
    rise: f32,
    hole: f32,
    gaze: Spot,
    /// 0 looks straight ahead, 1 looks where the gaze goes.
    watching: f32,
    /// How far the tail of the bubble has come out.
    tail: f32,
    /// He changed his place, his size or his eyes at the last step.
    is_moving: bool,
    shown: Option<Seen>,
    layers: Layers,
}

impl Robot {
    pub fn new() -> Self {
        Self {
            mood: Mood::Ready,
            pointing: false,
            facing_right: false,
            mouse: None,
            up: true,
            head_only: false,
            bubble: None,
            speaking: None,
            time: 0.0,
            pose: Mood::Ready.pose(),
            speed: STILL,
            happy_for: None,
            open: 0.0,
            body: 1.0,
            rise: 0.0,
            hole: 0.0,
            gaze: (0.0, 0.0),
            watching: 0.0,
            tail: 0.0,
            is_moving: true,
            shown: None,
            layers: Layers::new(),
        }
    }

    /// Starts over from down in the hole.
    pub fn come_back(&mut self) {
        let head_only = self.head_only;
        *self = Self {
            head_only,
            body: if head_only { 0.0 } else { 1.0 },
            ..Self::new()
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
    pub fn face(&self) -> Spot {
        (FACE.0, FACE.1 + self.sink())
    }

    fn goal(&self) -> Pose {
        if self.pointing {
            return Pose {
                left: LEFT_POINTS,
                right: RIGHT_ON_HIP,
                tint: self.mood.tint(),
                ..Mood::Ready.pose()
            };
        }
        if self.head_only && self.mood == Mood::Working {
            return Pose {
                left: LEFT_HANGS,
                right: RIGHT_HANGS,
                ..Mood::Working.pose()
            };
        }
        if self.mood == Mood::Done && self.bubble.is_some() {
            // The other hand would cover the tail of the bubble.
            return Pose {
                left: LEFT_HANGS,
                ..Mood::Done.pose()
            };
        }
        self.mood.pose()
    }

    /// How long the last picture of him can stay.
    pub fn next_picture(&self) -> Duration {
        let blinks = blink(self.time) > 0.0 || blink(self.time + CALM.as_secs_f32()) > 0.0;
        let hops = self.happy_for.is_some_and(|since| since < HOPS_LAST);
        if self.is_moving || self.speaking.is_some() || blinks || hops || self.speed.largest() > 1.0
        {
            MOVING
        } else if self.dipping() {
            SHAKING
        } else {
            CALM
        }
    }

    fn place(&self) -> [f32; 7] {
        let (x, y) = self.gaze;
        [
            self.rise,
            self.hole,
            self.body,
            self.tail,
            self.watching,
            x,
            y,
        ]
    }

    pub fn step(&mut self, dt: f32) {
        let before = self.place();
        self.time += dt;
        let hole_needed = !self.up || self.pointing || self.dipping() || self.rise < 0.97;
        let hole_goal = if self.is_down_for_good() || !hole_needed {
            0.0
        } else {
            1.0
        };
        self.hole += (hole_goal - self.hole).clamp(-dt * 4.0, dt * 6.0);

        let rise_goal = match (self.up, self.dipping()) {
            (false, _) => 0.0,
            (true, true) => 1.0 - (WORKING_DEPTH / FULL_DROP).sqrt(),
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

        let mut goal = self.goal();
        self.open += (self.speaking.unwrap_or_default() - self.open) * settle(32.0, dt);
        if self.speaking.is_some() {
            // Too quick for the springs.
            goal.mouth = Mouth::speaking(self.open);
            (self.pose.mouth, self.speed.mouth) = (goal.mouth, STILL.mouth);
        }
        let steps = (dt / LONGEST_STEP).ceil().max(1.0);
        for _ in 0..steps as u32 {
            self.pose.swing(&goal, &mut self.speed, dt / steps);
        }
        if self.speed.largest() < AT_REST * 10.0 && self.pose.farthest(&goal) < AT_REST {
            (self.pose, self.speed) = (goal, STILL);
        }
        self.happy_for = (self.mood == Mood::Done && !self.pointing)
            .then(|| self.happy_for.map_or(0.0, |since| since + dt));

        let speaks = self.bubble.is_some() && !self.pointing && self.up && self.rise > 0.3;
        self.tail = if self.bubble.is_none() {
            0.0
        } else {
            (self.tail + if speaks { dt } else { -dt } * 5.0).clamp(0.0, 1.0)
        };
        let moved = before.iter().zip(self.place());
        self.is_moving = moved
            .into_iter()
            .any(|(from, to)| (from - to).abs() > 0.002);
    }

    fn is_down_for_good(&self) -> bool {
        !self.up && self.rise <= 0.0
    }

    fn hop(&self) -> f32 {
        let Some(since) = self.happy_for.filter(|since| *since < HOPS_LAST) else {
            return 0.0;
        };
        -(since * 7.0).sin().abs() * 16.0 * (-since * 1.1).exp() * f32::from(!self.head_only)
    }

    fn breath(&self) -> f32 {
        (self.time * 2.4).sin() * 2.0
    }

    fn seen(&self, scale: f32) -> Seen {
        let in_steps =
            |x: f32, per_pixel: f32| (x * scale * per_pixel).round() / (scale * per_pixel);
        let side = if self.facing_right { -1.0 } else { 1.0 };
        let middle = (HOLE.0 * scale, HOLE.1 * scale);
        let ground = Transform::from_row(side * scale, 0.0, 0.0, scale, middle.0, middle.1);
        let sink = self.sink();
        let shaking = if self.dipping() {
            in_steps((self.time * 34.0).sin() * 1.2, 1.0)
        } else {
            0.0
        };
        let shoulders = SHOULDERS + sink + self.hop();
        let body_size = self.body_size();
        let body = ground.pre_translate(shaking, shoulders);
        let standing = body
            .pre_translate(0.0, HEAD.1 * (1.0 - body_size))
            .pre_scale(body_size, body_size);
        let stretched = 1.0 + in_steps(self.breath(), 1.0) * 0.003;
        let head = ground
            .pre_translate(HEAD.0 + shaking, shoulders + HEAD.1 + self.breath())
            .pre_concat(Transform::from_rotate_at(self.pose.lean, 0.0, NECK));

        let ahead = if self.pointing {
            (-7.0, 2.0)
        } else {
            (-5.0, 2.5)
        };
        let watched = (self.gaze.0 * 8.5, self.gaze.1 * 8.5);
        let mut look = toward(ahead, watched, self.watching);
        if self.dipping() {
            look = (look.0 * 0.8, look.1 * 0.8 + 1.6);
        }
        Seen {
            scale,
            facing_right: self.facing_right,
            ground,
            legs: steadied(standing),
            trunk: steadied(standing.pre_scale(1.0, stretched)),
            hands: steadied(body),
            head: steadied(head),
            sway: in_steps((self.time * 1.2).sin() * 3.0, 2.0),
            pose: self.pose,
            eyes: Eyes {
                tint: self.tint(),
                look: (in_steps(look.0, 4.0), in_steps(look.1, 4.0)),
                open: 1.0 - blink(self.time) * 0.92,
                pupils: self.pose.pupils,
            },
            is_up: self.rise > 0.0,
            is_in_hole: sink > 1.0,
            hole: self.hole,
            body_size,
            bubble: self.bubble,
            tail: self.tail,
        }
    }

    /// Whether a new picture would be the same as the last one.
    pub fn looks_the_same(&self, scale: f32) -> bool {
        self.shown.as_ref() == Some(&self.seen(scale))
    }

    /// For when his last picture is no longer on screen.
    pub fn forget_picture(&mut self) {
        self.shown = None;
    }

    /// Draws on an empty canvas and says which part of it is no longer empty.
    pub fn draw(&mut self, canvas: &mut PixmapMut, scale: f32) -> Area {
        let seen = self.seen(scale);
        let area = self.layers.draw(canvas, &seen);
        self.shown = Some(seen);
        area
    }

    fn tint(&self) -> Color {
        let [r, g, b] = self.pose.tint.map(|ink| ink.round() as u8);
        [r, g, b, 255]
    }
}

/// A box that an arm stays within: left, top, right and bottom.
fn around_arms(arms: [&Arm; 2]) -> (f32, f32, f32, f32) {
    const HAND: f32 = 46.0;
    let room = LIMB / 2.0 + LINE;
    let bends = arms
        .iter()
        .flat_map(|arm| arm.bend.map(|spot| (spot, room)));
    let hands = arms.iter().map(|arm| ([arm.hand[0], arm.hand[1]], HAND));
    bends.chain(hands).fold(
        (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
        |(left, top, right, bottom), ([x, y], room)| {
            (
                left.min(x - room),
                top.min(y - room),
                right.max(x + room),
                bottom.max(y + room),
            )
        },
    )
}

impl Layers {
    fn draw(&mut self, canvas: &mut PixmapMut, seen: &Seen) -> Area {
        let (scale, ground, pose) = (seen.scale, seen.ground, &seen.pose);
        let size = (canvas.width() as f32, canvas.height() as f32);
        let arms = (pose.left, pose.right);
        let mut area = Area::default();

        if seen.is_up {
            if seen.body_size > TOO_SMALL_TO_SEE {
                let legs = (-64.0, 72.0, 72.0, 190.0);
                let drawn = self
                    .legs
                    .draw(canvas, seen.legs, seen.sway, legs, |canvas, place| {
                        draw_legs(&mut Pen::new(canvas, place), seen.sway);
                    });
                area = area.with(drawn);
                let (left, top, right, bottom) = around_arms([&pose.left, &pose.right]);
                let trunk = (
                    left.min(-58.0),
                    top.min(-42.0),
                    right.max(64.0),
                    bottom.max(102.0),
                );
                let drawn = self
                    .trunk
                    .draw(canvas, seen.trunk, arms, trunk, |canvas, place| {
                        draw_trunk(&mut Pen::new(canvas, place), &pose.left, &pose.right);
                    });
                area = area.with(drawn);
            }
            let (tint, head) = (seen.eyes.tint, (-76.0, -114.0, 62.0, 68.0));
            let drawn = self.head.draw(
                canvas,
                seen.head,
                (tint, pose.mouth),
                head,
                |canvas, place| {
                    draw_head(&mut Pen::new(canvas, place), tint, &pose.mouth);
                },
            );
            area = area.with(drawn);
            let around = (-58.0, -36.0, 36.0, 12.0);
            self.eyes
                .draw(canvas, seen.head, seen.eyes, around, |canvas, place| {
                    draw_eyes(&mut Pen::new(canvas, place), &seen.eyes);
                });
        }

        let mut pen = Pen::new(canvas, ground);
        if seen.is_in_hole {
            pen.mode = BlendMode::DestinationOut;
            let below = (size.1 / scale, size.0 / scale);
            pen.fill(&around_hole(seen.hole, below.1, below.0), WHITE);
        }

        // From here on everything goes behind him, the nearest first.
        pen.mode = BlendMode::DestinationOver;
        let is_open = seen.hole > 0.01;
        let rim = mixed(seen.eyes.tint, WHITE, 0.25);
        let hole = (HOLE_RADIUS.0 * seen.hole, HOLE_RADIUS.1 * seen.hole);
        if is_open {
            pen.oval((0.0, 0.0), hole, DEPTHS);
            pen.oval((0.0, 0.0), (hole.0 + 5.0, hole.1 + 4.0), rim);
            let (w, h) = (hole.0 + 7.0, hole.1 + 7.0);
            area = area.with(Area::of((-w, -h, w, h), ground));
        }
        let on_ground = (1.0 - seen.hole) * seen.body_size;
        if on_ground > 0.0 && seen.is_up {
            let (w, h) = (70.0 * on_ground, 9.0 * on_ground);
            pen.oval((4.0, 2.0), (w, h), faded(INK, 0.22));
            area = area.with(Area::of((3.0 - w, 1.0 - h, 5.0 + w, 3.0 + h), ground));
        }
        if let Some(tail) = draw_tail(&mut pen, seen) {
            area = area.with(Area::of(tail, ground));
        }

        pen.mode = BlendMode::SourceOver;
        if is_open && seen.is_in_hole {
            let front = arc(hole.0 + 2.5, hole.1 + 2.0);
            pen.line(&front, rim, 5.0);
            if seen.is_up && seen.body_size >= 1.0 {
                let depth = (seen.hands.ty - ground.ty) / scale;
                // Hands that reach over the edge are in front of it.
                let reach_over = |arm: &Arm| arm.hand[1] + depth < 14.0;
                let around = around_arms([&pose.left, &pose.right]);
                if reach_over(&pose.left) && reach_over(&pose.right) {
                    self.hands
                        .draw(canvas, seen.hands, arms, around, |canvas, place| {
                            let mut pen = Pen::new(canvas, place);
                            draw_hand(&mut pen, &pose.left);
                            draw_hand(&mut pen, &pose.right);
                        });
                } else {
                    let mut pen = Pen::new(canvas, seen.hands);
                    for arm in [&pose.left, &pose.right]
                        .into_iter()
                        .filter(|arm| reach_over(arm))
                    {
                        draw_hand(&mut pen, arm);
                    }
                }
            }
        }
        area.inside(size.0 as i32, size.1 as i32)
    }
}

/// Grows out of the side of the box and ends near his mouth.
/// Returns the box it stays within.
fn draw_tail(pen: &mut Pen, seen: &Seen) -> Option<(f32, f32, f32, f32)> {
    let bubble = seen.bubble.filter(|_| seen.tail > 0.0)?;
    let side = if seen.facing_right { -1.0 } else { 1.0 };
    let mut mouth = tiny_skia::Point::from_xy(-62.0, 34.0);
    seen.head.map_point(&mut mouth);
    seen.ground.invert()?.map_point(&mut mouth);
    let mouth = (mouth.x, mouth.y);
    let edge = side * (bubble.edge - HOLE.0);
    let (top, bottom) = (bubble.top - HOLE.1, bubble.bottom - HOLE.1);
    let room = ((bottom - top) / 2.0 - ROOM_FOR_CORNER).max(0.0);
    let half = TAIL_ROOT.min(room);
    let middle = (top + bottom) / 2.0;
    let root = middle + (mouth.1 - 8.0 - middle).clamp(half - room, room - half);
    if half < 4.0 || mouth.0 <= edge {
        return None;
    }
    let out = 1.0 - (1.0 - seen.tail).powi(3);
    let far = (mouth.0 - edge).hypot(mouth.1 - root);
    let tip = toward((edge, root), mouth, out * (LONGEST_TAIL / far).min(1.0));
    let along = |from: Spot, across: f32, down: f32| {
        (
            from.0 + (tip.0 - from.0) * across,
            from.1 + (tip.1 - from.1) * down,
        )
    };
    let (above, below) = ((edge, root - half), (edge, root + half));
    let (first, last) = (along(above, 0.2, 0.25), along(below, 0.25, 0.0));
    let sides = |p: &mut PathBuilder| {
        p.quad_to(first.0, first.1, tip.0, tip.1);
        p.quad_to(last.0, last.1 + half * 0.2, below.0, below.1);
    };
    let inside = edge - bubble.line_width * 2.0;
    let line = drawn(|p| {
        p.move_to(above.0 - bubble.line_width / 2.0, above.1);
        p.line_to(above.0, above.1);
        sides(p);
        p.line_to(below.0 - bubble.line_width / 2.0, below.1);
    });
    let filled = drawn(|p| {
        p.move_to(inside, above.1);
        p.line_to(above.0, above.1);
        sides(p);
        p.line_to(inside, below.1);
        p.close();
    });
    pen.line(&line, bubble.line, bubble.line_width);
    pen.fill(&filled, bubble.fill);
    let room = bubble.line_width + 1.0;
    Some((
        inside - room,
        tip.1.min(root - half) - room,
        tip.0 + room,
        tip.1.max(root + half * 1.2) + room,
    ))
}

fn draw_legs(pen: &mut Pen, sway: f32) {
    for (leg, foot) in [
        (
            [
                [22.0, 88.0],
                [28.0 + sway, 112.0],
                [44.0 - sway, 128.0],
                [34.0, 156.0],
            ],
            (34.0, 156.0),
        ),
        (
            [
                [-20.0, 88.0],
                [-28.0 + sway, 116.0],
                [-4.0 - sway, 134.0],
                [-16.0, 162.0],
            ],
            (-16.0, 162.0),
        ),
    ] {
        draw_limb(pen, &leg);
        let standing = pen.place;
        pen.place = standing.pre_translate(foot.0, foot.1);
        pen.part("foot", METAL);
        pen.fill(&PARTS["foot shade"], SHADE);
        pen.place = standing;
    }
}

fn draw_trunk(pen: &mut Pen, left: &Arm, right: &Arm) {
    draw_limb(pen, &right.bend);
    draw_hand(pen, right);
    pen.ringed((46.0, 2.0), (12.0, 14.0), SHADE, LINE);
    pen.fill(&PARTS["body"], METAL);
    pen.fill(&PARTS["body shade"], SHADE);
    pen.line(&PARTS["body shine"], SHINE, 6.0);
    pen.line(&PARTS["body"], INK, LINE);
    pen.line(&PARTS["body seam"], INK, 3.0);
    pen.part("collar", SHADE);
    draw_limb(pen, &left.bend);
    draw_hand(pen, left);
    pen.ringed((-38.0, 2.0), (14.0, 15.0), METAL, LINE);
}

fn draw_head(pen: &mut Pen, tint: Color, mouth: &Mouth) {
    pen.oval((27.0, -90.0), (20.0, 20.0), faded(tint, 0.22));
    pen.line(&PARTS["antenna"], INK, 11.0);
    pen.line(&PARTS["antenna"], SHADE, 4.5);
    pen.fill(&PARTS["antenna tip"], tint);
    pen.line(&PARTS["antenna tip"], INK, 3.5);
    pen.fill(&PARTS["head"], METAL);
    pen.fill(&PARTS["head shade"], SHADE);
    pen.line(&PARTS["head"], INK, LINE);
    pen.line(&PARTS["head seam"], INK, 3.0);
    pen.fill(&PARTS["strap"], SHADE);
    pen.line(&PARTS["strap"], INK, 3.0);
    pen.part("goggles", METAL);
    pen.fill(&PARTS["glass"], GOGGLES);
    pen.line(&PARTS["glass"], INK, 3.0);
    pen.place = pen.place.pre_translate(-3.0, 32.0).pre_scale(0.98, 0.98);
    draw_mouth(pen, mouth);
}

fn draw_eyes(pen: &mut Pen, eyes: &Eyes) {
    let Eyes { tint, look, .. } = *eyes;
    let white = mixed(mixed(tint, TEETH, 0.45), TEETH, 0.84);
    let head = pen.place;
    for (x, width) in [(9.0, 1.0), (-32.0, 0.9)] {
        pen.place = head.pre_translate(x, -12.0).pre_scale(width, eyes.open);
        pen.oval((0.0, 0.0), (23.0, 16.5), faded(tint, 0.3));
        pen.oval((0.0, 0.0), (18.0, 18.0), white);
        let pupil = 18.0 * eyes.pupils;
        pen.oval(look, (pupil, pupil), INK);
        pen.oval((look.0 - 2.3, look.1 - 2.7), (2.0, 2.0), WHITE);
        pen.line(&PARTS["eye"], INK, 3.5);
    }
}

fn draw_mouth(pen: &mut Pen, mouth: &Mouth) {
    const POINTS: usize = 25;
    let at = |i: usize| i as f32 / (POINTS - 1) as f32;
    let x = |u: f32| mouth.middle + mouth.half * (2.0 * u - 1.0);
    let upper = |u: f32| smooth(&mouth.upper_lip, u);
    let lower = |u: f32| smooth(&mouth.lower_lip, u).max(upper(u) + 1.0);
    let between = |u: f32, part: f32| upper(u) + (lower(u) - upper(u)) * part;
    let band = |from: &dyn Fn(f32) -> f32, to: &dyn Fn(f32) -> f32| {
        drawn(|p| {
            p.move_to(x(0.0), from(0.0));
            (1..POINTS).for_each(|i| p.line_to(x(at(i)), from(at(i))));
            (0..POINTS)
                .rev()
                .for_each(|i| p.line_to(x(at(i)), to(at(i))));
            p.close();
        })
    };
    let lips = band(&upper, &lower);
    pen.fill(&lips, INK);

    let seen = 1.0 - (mouth.upper_teeth + mouth.lower_teeth) * 1.25;
    if seen > 0.0 {
        let deepest = (0..POINTS).map(|i| lower(at(i))).fold(f32::MIN, f32::max);
        let top = |u: f32| {
            let across = (2.0 * u - 1.0) * 2.0;
            let arch = 8.0 * (1.0 - across * across).max(0.0).sqrt();
            (deepest - 1.0 - arch).max(upper(u)).min(lower(u))
        };
        pen.fill(&band(&top, &lower), faded(TONGUE, seen));
    }
    let rows = [
        (0.0, mouth.upper_teeth),
        (1.0 - mouth.lower_teeth, mouth.lower_teeth),
    ];
    for (from, height) in rows.into_iter().filter(|(_, height)| *height > 0.02) {
        let (top, bottom) = (|u| between(u, from), |u| between(u, from + height));
        pen.fill(&band(&top, &bottom), TEETH);
        let gaps = drawn(|p| {
            for u in [0.17, 0.335, 0.5, 0.665, 0.83] {
                p.move_to(x(u), top(u));
                p.line_to(x(u), bottom(u));
            }
            let edge: &dyn Fn(f32) -> f32 = if from == 0.0 { &bottom } else { &top };
            p.move_to(x(0.0), edge(0.0));
            (1..POINTS).for_each(|i| p.line_to(x(at(i)), edge(at(i))));
        });
        pen.line(&gaps, INK, 3.0);
    }
    pen.line(&lips, INK, LINE);
}

/// A soft line through five heights, `u` from 0 to 1.
fn smooth(heights: &[f32; 5], u: f32) -> f32 {
    let first = ((u * 4.0) as usize).min(3);
    let t = u * 4.0 - first as f32;
    let (b, c) = (heights[first], heights[first + 1]);
    let a = if first == 0 {
        2.0 * b - c
    } else {
        heights[first - 1]
    };
    let d = if first == 3 {
        2.0 * c - b
    } else {
        heights[first + 2]
    };
    let (one, two) = (2.0 * a - 5.0 * b + 4.0 * c - d, 3.0 * b - a - 3.0 * c + d);
    0.5 * (2.0 * b + (c - a) * t + one * t * t + two * t * t * t)
}

fn draw_limb(pen: &mut Pen, bend: &[[f32; 2]; 4]) {
    const RING_EVERY: f32 = 18.0;
    const PIECES: usize = 24;
    let [[ax, ay], [bx, by], [cx, cy], [dx, dy]] = *bend;
    let whole = drawn(|p| {
        p.move_to(ax, ay);
        p.cubic_to(bx, by, cx, cy, dx, dy);
    });
    let rings = drawn(|p| {
        let mut to_next = RING_EVERY / 2.0 + 1.5;
        let mut from = (ax, ay);
        for piece in 1..=PIECES {
            let t = piece as f32 / PIECES as f32;
            let s = 1.0 - t;
            let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let along = |axis: usize| -> f32 {
                weights
                    .iter()
                    .zip(bend)
                    .map(|(w, spot)| w * spot[axis])
                    .sum()
            };
            let to = (along(0), along(1));
            let (x, y) = (to.0 - from.0, to.1 - from.1);
            let length = (x * x + y * y).sqrt().max(1e-3);
            while to_next <= length {
                let (at_x, at_y) = toward(from, to, to_next / length);
                let half = LIMB / 2.0 / length;
                p.move_to(at_x - y * half, at_y + x * half);
                p.line_to(at_x + y * half, at_y - x * half);
                to_next += RING_EVERY;
            }
            to_next -= length;
            from = to;
        }
    });
    pen.line(&whole, INK, LIMB + 7.0);
    pen.line(&whole, SHADE, LIMB);
    pen.line(&rings, INK, 3.0);
}

fn draw_hand(pen: &mut Pen, arm: &Arm) {
    let before = pen.place;
    let [x, y, turned] = arm.hand;
    let hand = before
        .pre_translate(x, y)
        .pre_concat(Transform::from_rotate(turned));
    for [x, turned, length] in arm.fingers {
        pen.place = hand
            .pre_translate(x, -1.0)
            .pre_concat(Transform::from_rotate(turned));
        let finger = drawn(|p| {
            p.move_to(0.0, 4.5 - length);
            p.line_to(0.0, -0.5);
        });
        pen.line(&finger, INK, 12.5);
        pen.line(&finger, METAL, 5.5);
    }
    pen.place = hand;
    pen.part("palm", METAL);
    pen.place = before;
}

/// The parts of him that never change their shape.
static PARTS: LazyLock<HashMap<&str, Path>> = LazyLock::new(|| {
    let parts = [
        (
            "head",
            "M -37 54 L -46 -40 Q -46 -64 5 -64 Q 54 -64 54 -40 L 43 54 Q 3 66 -37 54 Z",
        ),
        (
            "head shade",
            "M 32 -61.4 Q 54 -56 54 -40 L 43 54 Q 34 56.7 25 58.2 C 40 22 45 -30 32 -61.4 Z",
        ),
        ("head seam", "M -45 -46 Q 4 -35 53 -46"),
        ("antenna", "M 18 -62 L 27 -90"),
        (
            "antenna tip",
            "M 17 -93 C 21 -107 42 -101 38 -87 L 32 -79 L 20 -83 Z",
        ),
        ("strap", "M 40 -22 L 52 -25 L 52 -6 L 40 -3 Z"),
        (
            "goggles",
            "M -52 -37 L 30 -37 Q 42 -37 42 -25 L 42 1 Q 42 12 30 12 L -52 12 Q -70 10 -70 -12 Q -70 -35 -52 -37 Z",
        ),
        (
            "glass",
            "M -50 -30 L 24 -30 Q 34 -30 34 -21 L 34 -3 Q 34 5 24 5 L -50 5 Q -62 3 -62 -12 Q -62 -28 -50 -30 Z",
        ),
        (
            "body",
            "M -34 -24 Q 2 -34 40 -24 L 53 78 Q 55 94 2 96 Q -50 94 -47 78 Z",
        ),
        (
            "body shade",
            "M 28 -25 L 40 -24 L 53 78 Q 54.4 89.2 27 94 C 40 62 42 10 28 -25 Z",
        ),
        ("body shine", "M -26 -6 L -36 64"),
        ("body seam", "M -45 64 Q 2 78 51 64"),
        (
            "collar",
            "M -36 -22 Q 2 -10 42 -22 L 36 -36 Q 2 -27 -30 -36 Z",
        ),
        ("foot", "M -34 22 C -34 -10 26 -10 26 22 Z"),
        (
            "foot shade",
            "M 6 1 C 20 6 24 14 24 20 L -4 20 Q 8 12 6 1 Z",
        ),
        ("palm", "M -10 20 L -17 0 Q 0 -8 18 1 L 10 20 Z"),
    ];
    let mut parts: HashMap<_, _> = parts.map(|(name, text)| (name, path_from(text))).into();
    let eye = PathBuilder::from_circle(0.0, 0.0, 18.0).expect("the circle has a size");
    parts.insert("eye", eye);
    parts
});

/// Reads the same letters as pictures in SVG files use, with spaces between everything.
fn path_from(text: &str) -> Path {
    let mut words = text.split(' ');
    drawn(|p| {
        while let Some(letter) = words.next() {
            let mut number = || -> f32 {
                let word = words.next().unwrap_or_default();
                word.parse().expect("the shapes of the robot are fixed")
            };
            match letter {
                "M" => p.move_to(number(), number()),
                "L" => p.line_to(number(), number()),
                "Q" => p.quad_to(number(), number(), number(), number()),
                "C" => p.cubic_to(number(), number(), number(), number(), number(), number()),
                _ => p.close(),
            }
        }
    })
}

/// Falls back to a dot nobody sees when there is nothing to draw, like a limb too short for a ring.
fn drawn(draw: impl FnOnce(&mut PathBuilder)) -> Path {
    let mut path = PathBuilder::new();
    draw(&mut path);
    path.finish().unwrap_or_else(|| {
        PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 1e-3, 1e-3).expect("it has a size"))
    })
}

struct Pen<'a, 'b> {
    canvas: &'a mut PixmapMut<'b>,
    place: Transform,
    mode: BlendMode,
}

impl<'a, 'b> Pen<'a, 'b> {
    fn new(canvas: &'a mut PixmapMut<'b>, place: Transform) -> Self {
        Self {
            canvas,
            place,
            mode: BlendMode::SourceOver,
        }
    }

    fn paint(&self, [r, g, b, a]: Color) -> Paint<'static> {
        let mut paint = Paint {
            blend_mode: self.mode,
            ..Paint::default()
        };
        paint.set_color_rgba8(r, g, b, a);
        paint
    }

    fn fill(&mut self, path: &Path, color: Color) {
        let paint = self.paint(color);
        self.canvas
            .fill_path(path, &paint, FillRule::EvenOdd, self.place, None);
    }

    fn line(&mut self, path: &Path, color: Color, width: f32) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let paint = self.paint(color);
        self.canvas
            .stroke_path(path, &paint, &stroke, self.place, None);
    }

    /// One of his parts, with a line around it.
    fn part(&mut self, name: &str, color: Color) {
        self.fill(&PARTS[name], color);
        self.line(&PARTS[name], INK, LINE);
    }

    fn oval(&mut self, middle: Spot, radius: Spot, color: Color) {
        if let Some(path) = oval(middle, radius) {
            self.fill(&path, color);
        }
    }

    fn ringed(&mut self, middle: Spot, radius: Spot, color: Color, width: f32) {
        let half = width / 2.0;
        self.oval(middle, (radius.0 + half, radius.1 + half), INK);
        self.oval(middle, (radius.0 - half, radius.1 - half), color);
    }
}

fn oval((x, y): Spot, (w, h): Spot) -> Option<Path> {
    PathBuilder::from_oval(Rect::from_ltrb(x - w, y - h, x + w, y + h)?)
}

/// The front half of an oval, from right to left.
fn arc(w: f32, h: f32) -> Path {
    drawn(|p| {
        p.move_to(w, 0.0);
        front_edge(p, w, h);
    })
}

fn front_edge(p: &mut PathBuilder, w: f32, h: f32) {
    const PIECES: usize = 32;
    for i in 1..=PIECES {
        let angle = PI * i as f32 / PIECES as f32;
        p.line_to(angle.cos() * w, angle.sin() * h);
    }
}

/// All that is below the ground and not in the hole.
fn around_hole(open: f32, width: f32, height: f32) -> Path {
    let (w, h) = (HOLE_RADIUS.0 * open, HOLE_RADIUS.1 * open);
    drawn(|p| {
        p.move_to(width, 0.0);
        p.line_to(w, 0.0);
        front_edge(p, w, h);
        p.line_to(-width, 0.0);
        p.line_to(-width, height);
        p.line_to(width, height);
        p.close();
    })
}

fn settle(speed: f32, dt: f32) -> f32 {
    1.0 - (-speed * dt).exp()
}

fn toward(from: Spot, to: Spot, k: f32) -> Spot {
    (from.0 + (to.0 - from.0) * k, from.1 + (to.1 - from.1) * k)
}

fn mixed(from: Color, to: Color, k: f32) -> Color {
    std::array::from_fn(|ink| {
        let (from, to) = (f32::from(from[ink]), f32::from(to[ink]));
        (from + (to - from) * k).round() as u8
    })
}

fn faded([r, g, b, _]: Color, strength: f32) -> Color {
    [r, g, b, (strength * 255.0) as u8]
}

fn blink(t: f32) -> f32 {
    let phase = t % 3.7;
    if phase < 0.18 {
        (phase / 0.18 * PI).sin()
    } else {
        0.0
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{Color, Pixmap, PixmapPaint};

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
            picture.pixels()[(WIDTH as usize) * (FACE.1 as usize + 80)..]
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

    #[test]
    fn the_finger_ends_where_it_says() {
        let mut robot = Robot::new();
        robot.pointing = true;
        run(&mut robot, 3.0);
        let mut picture = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
        robot.draw(&mut picture.as_mut(), 1.0);
        let is_drawn = |left: f32| {
            let pixel = picture.pixel((FINGERTIP.0 + left) as u32, FINGERTIP.1 as u32);
            pixel.unwrap().alpha() > 0
        };
        assert!(is_drawn(3.0) && !is_drawn(-9.0));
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
            (Mood::Asking, false, 3.0),
            (Mood::Done, false, 3.0),
            (Mood::Failed, false, 3.0),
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

    /// Goes through everything he does, and compares each picture with one that uses no kept parts.
    #[test]
    fn kept_parts_look_like_freshly_drawn_ones() {
        let moods = [
            (Mood::Ready, false, false),
            (Mood::Listening, false, false),
            (Mood::Working, false, false),
            (Mood::Asking, false, false),
            (Mood::Done, false, false),
            (Mood::Failed, false, false),
            (Mood::Ready, true, false),
            (Mood::Ready, false, true),
            (Mood::Working, false, true),
            (Mood::Working, false, false),
        ];
        for (facing_right, scale) in [(false, 0.8), (true, 1.0), (false, 1.6)] {
            let (w, h) = ((WIDTH * scale) as u32, (HEIGHT * scale) as u32);
            let mut robot = Robot::new();
            robot.facing_right = facing_right;
            robot.bubble = Some(Bubble {
                edge: if facing_right { 290.0 } else { 40.0 },
                top: 150.0,
                bottom: 380.0,
                fill: INK,
                line: WHITE,
                line_width: 1.25,
            });
            for (at, (mood, pointing, head_only)) in moods.into_iter().enumerate() {
                (robot.mood, robot.pointing, robot.head_only) = (mood, pointing, head_only);
                robot.mouse = Some((at as f32 / 5.0 - 1.0, 0.3));
                for picture in 0..40 {
                    robot.step(0.05);
                    let mut one = Pixmap::new(w, h).unwrap();
                    let area = robot.draw(&mut one.as_mut(), scale);
                    assert!(robot.looks_the_same(scale));
                    let mut fresh = Pixmap::new(w, h).unwrap();
                    let mut layers = Layers::new();
                    layers.draw(&mut fresh.as_mut(), &robot.seen(scale));
                    let what = format!("{mood:?}, pointing {pointing}, picture {picture}");
                    assert!(one == fresh, "{what}: an old part was used");
                    let cut_off = [
                        layers.legs.is_cut_off(),
                        layers.trunk.is_cut_off(),
                        layers.head.is_cut_off(),
                        layers.eyes.is_cut_off(),
                        layers.hands.is_cut_off(),
                    ];
                    assert_eq!(cut_off, [false; 5], "{what}: a part is cut off");
                    area.rows(one.data_mut(), w as i32)
                        .for_each(|row| row.fill(0));
                    let is_empty = one.data().iter().all(|byte| *byte == 0);
                    assert!(is_empty, "{what}: he is drawn outside of {area:?}");
                }
            }
        }
    }

    #[test]
    fn needs_few_new_pictures_while_he_only_breathes() {
        let mut robot = Robot::new();
        run(&mut robot, 4.0);
        let mut picture = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
        let mut needed = 0;
        for _ in 0..200 {
            robot.step(CALM.as_secs_f32());
            if !robot.looks_the_same(0.8) {
                robot.draw(&mut picture.as_mut(), 0.8);
                needed += 1;
            }
        }
        println!("{needed} of 200 pictures were needed");
        assert!((60..190).contains(&needed), "{needed} of 200");
    }

    #[test]
    fn is_drawn_less_often_while_nothing_happens() {
        let calm_share = |robot: &mut Robot, calm: Duration| {
            let is_calm = (0..600).filter(|_| {
                robot.step(1.0 / 60.0);
                robot.next_picture() == calm
            });
            is_calm.count() as f32 / 600.0
        };
        let mut robot = Robot::new();
        run(&mut robot, 0.5);
        assert_eq!(robot.next_picture(), MOVING);
        run(&mut robot, 3.0);
        assert!(calm_share(&mut robot, CALM) > 0.85);
        robot.mouse = Some((-1.0, 0.5));
        robot.step(1.0 / 60.0);
        assert_eq!(robot.next_picture(), MOVING);
        robot.mood = Mood::Working;
        run(&mut robot, 3.0);
        assert!(calm_share(&mut robot, SHAKING) > 0.85);
    }

    /// Writes a picture of the robot looking in nine directions, on both sides of the card:
    /// `ROBOT_LOOKS=/some/file.png cargo test --release draws_every_direction`
    #[test]
    fn draws_every_direction() {
        let (w, h) = (WIDTH as u32, 210);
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
            let mut one = Pixmap::new(w, h).unwrap();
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

    /// `ROBOT_MOUTHS=/some/file.png cargo test --release his_mouth_moves_while_he_speaks` saves a picture to check by eye.
    #[test]
    fn his_mouth_moves_while_he_speaks() {
        let (w, h) = (WIDTH as u32, 210);
        let mut sheet = Pixmap::new(w * 4, h * 2).unwrap();
        sheet.fill(Color::from_rgba8(135, 145, 166, 255));
        let mut robot = Robot::new();
        robot.mood = Mood::Done;
        run(&mut robot, 5.0);
        let smile = robot.pose.mouth;
        for at in 0..8 {
            robot.speaking = (at < 7).then_some(at as f32 / 6.0);
            run(&mut robot, if at < 7 { 0.3 } else { 3.0 });
            assert_eq!(robot.next_picture() == MOVING && at < 7, at < 7);
            let mut one = Pixmap::new(w, h).unwrap();
            robot.draw(&mut one.as_mut(), 1.0);
            let spot = ((w * (at % 4)) as i32, (h * (at / 4)) as i32);
            sheet.as_mut().draw_pixmap(
                spot.0,
                spot.1,
                one.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            let expected = match at {
                7 => smile,
                _ => Mouth::speaking(at as f32 / 6.0),
            };
            assert!(robot.pose.mouth == expected, "mouth {at}");
        }
        if let Ok(path) = std::env::var("ROBOT_MOUTHS") {
            sheet.save_png(path).unwrap();
        }
    }

    /// Writes the picture the app menu icon is cut from:
    /// `ROBOT_ICON=/some/file.png cargo test --release draws_the_icon`
    #[test]
    fn draws_the_icon() {
        let scale = 4.0;
        let mut robot = Robot::new();
        robot.head_only = true;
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
            ("ready", Mood::Ready, false, 0.8),
            ("ready, 1.25 screen", Mood::Ready, false, 1.0),
            ("working", Mood::Working, false, 0.8),
            ("pointing", Mood::Ready, true, 0.8),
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
        let (mut robot, mut beat) = (Robot::new(), 0);
        let mut canvas = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
        run(&mut robot, 3.0);
        crate::tests::speed("robot speaking", 300, || {
            beat += 1;
            robot.speaking = Some((beat as f32 * 0.4).sin().abs());
            robot.step(1.0 / 60.0);
            canvas.fill(Color::TRANSPARENT);
            robot.draw(&mut canvas.as_mut(), 1.0);
        });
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
