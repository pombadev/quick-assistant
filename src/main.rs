mod asking;
mod card;
mod changes;
mod chats;
mod claude;
mod mode;
mod mouse;
mod notes;
mod place;
mod panel;
mod pty;
mod remote;
mod robot;
mod shapes;
mod text;
mod terminal;
mod tray;
mod voice;
mod wayland;

use asking::{Asking, Meaning, Outcome, Question, TOO_SOON_TO_CLICK, TypedNumber};
use card::{Button, Card, Content, Mark, Opt, Press};
use claude::{Claude, Reply};
use mode::{Decision, Mode};
use panel::{Panel, Screen, Spot, Touch};
use place::{Moved, ScreenArea};
use remote::Order;
use robot::{Mood, Robot};
use smithay_client_toolkit::{
    output::OutputState,
    reexports::{
        calloop::{EventLoop, LoopHandle, channel},
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_pointer::WlPointer, wl_surface::WlSurface},
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1,
    },
    registry::RegistryState,
    seat::{SeatState, keyboard::Modifiers, pointer::cursor_shape::CursorShapeManager},
    shell::wlr_layer::{Anchor, KeyboardInteractivity},
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use mouse::MouseWatch;
use terminal::{News, Terminal};
use voice::{Loudness, Speech};

const ROBOT_SCALE: f32 = 0.85;
/// The robot's head and body, which can be grabbed to drag it.
const ROBOT_BODY: Touch = Touch::Only(61, 18, 119, 203);
const PICTURE_WIDTH: f32 = 1536.0;
const CHAT_KEPT_FOR: Duration = Duration::from_secs(30 * 60);
const SPOKEN_CARD_STAYS_FOR: Duration = Duration::from_secs(12);
const SHORTEST_TALK: Duration = Duration::from_millis(300);
const FRAME: Duration = Duration::from_millis(14);

const HELP: &str = "quick-assistant start         run the assistant in the background
quick-assistant type          open it to type (again to close it)
quick-assistant talk          start listening
quick-assistant talk-end      stop listening and answer
quick-assistant ask WORDS     ask something right away
quick-assistant hide          put it away
quick-assistant mode [MODE]   show or set the mode: ask, always yes, always no, afk
quick-assistant chats [WORDS] search what was said in earlier chats
quick-assistant remember NOTE add a note about you, read at the start of every chat
quick-assistant forget WORDS  remove the note with these words
quick-assistant look          save a picture of the screen it is on
quick-assistant point X Y     point at a spot in that picture";

pub enum Event {
    Claude(u64, Reply),
    Order(Order, mpsc::Sender<String>),
    BarIconClicked,
    Heard(Option<String>),
    Speaking(u64, Loudness),
    Spoken(u64),
    Pasted(String),
    Pictured(Option<Picture>),
    TerminalSaid(u64),
    TerminalEnded(u64),
}

#[derive(Clone)]
pub struct Picture {
    path: PathBuf,
    pixels_per_unit: f32,
    size: (u32, u32),
    output: Option<WlOutput>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Listening(Instant),
    Hearing,
    Working,
    Asking(Asking),
    HearingReply(Asking),
}

struct Look {
    reply: mpsc::Sender<String>,
    hidden_since: Instant,
    taking: bool,
}

struct Trip {
    output: Option<WlOutput>,
    spot: Spot,
    pointing: bool,
    facing_right: bool,
}

/// The mouse is holding the robot or the card.
struct Drag {
    what: Grabbed,
    /// The card's bottom left corner, across all screens, when the drag began.
    card: (f32, f32),
    /// The top left corner of the grabbed window, across all screens, when the drag began.
    window: (f32, f32),
    grabbed_at: (f32, f32),
    robot_was_on_left: bool,
    held: Option<Panel>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Grabbed {
    Card,
    Robot,
}

pub struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    screen: Screen,
    qh: QueueHandle<App>,
    handle: LoopHandle<'static, App>,
    events: channel::Sender<Event>,

    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    shapes: Option<CursorShapeManager>,
    shape: Option<WpCursorShapeDeviceV1>,
    pointer_serial: u32,
    mouse_watch: Option<MouseWatch>,
    /// Where the mouse was last seen, across all screens.
    mouse: Option<(f32, f32)>,
    modifiers: Modifiers,

    card: Card,
    card_panel: Option<Panel>,
    card_changed: bool,
    robot: Robot,
    robot_panel: Option<Panel>,
    terminal: Option<Terminal>,
    terminals_started: u64,
    pub terminal_panel: Option<Panel>,
    pub terminal_changed: bool,
    pub mouse_in_terminal: bool,
    pub mouse_is_down_in_terminal: bool,
    /// Asked while the terminal was still closing.
    held_words: Option<(String, bool)>,
    robot_drawn: Instant,
    robot_is_home: bool,
    trip: Option<Trip>,
    moved: Moved,
    robot_on_left: bool,
    drag: Option<Drag>,
    open: bool,
    close_at: Option<Instant>,

    claude: Option<Claude>,
    claudes_started: u64,
    chat: Option<String>,
    last_used: Instant,
    turns: u32,
    phase: Phase,
    asked: String,
    sent: String,
    /// Questions that came while another one was open or the user was talking.
    waiting: VecDeque<Question>,
    mode: Mode,
    /// The highlighted mode while the list of modes is on the card.
    pub lit_mode: Option<usize>,
    modes_shown: Instant,
    status: String,
    answer: String,
    problem: Option<String>,
    answer_restarts: bool,
    stopped: bool,
    rest_is_approved: bool,

    spoken: bool,
    speech: Option<Speech>,
    speeches_started: u64,
    loudness: Option<Loudness>,
    look: Option<Look>,
    picture: Option<Picture>,
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["start"] => run().map(|()| String::new()),
        ["chats", words @ ..] => Ok(chats::search(&chat_folder(), &words.join(" "))),
        ["remember", note @ ..] => notes::remember(&note.join(" ")),
        ["forget", words @ ..] => notes::forget(&words.join(" ")),
        other if Order::read(other).is_some() => remote::send(other),
        _ => Err(HELP.to_owned()),
    };
    match result {
        Ok(answer) if answer.is_empty() => ExitCode::SUCCESS,
        Ok(answer) => {
            println!("{answer}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|_| "No Wayland desktop found.".to_owned())?;
    let (globals, queue) = registry_queue_init(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let mut event_loop = EventLoop::<App>::try_new().map_err(|e| e.to_string())?;
    let handle = event_loop.handle();
    WaylandSource::new(conn, queue).insert(handle.clone()).map_err(|e| e.to_string())?;
    let (events, inbox) = channel::channel();
    handle
        .insert_source(inbox, |event, (), app: &mut App| {
            if let channel::Event::Msg(event) = event {
                app.happened(event);
            }
        })
        .map_err(|e| e.to_string())?;
    remote::listen(events.clone())?;
    tray::show_icon(events.clone());

    let now = Instant::now();
    let earlier = chats::unfinished(&chat_folder(), CHAT_KEPT_FOR);
    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        screen: Screen::new(&globals, &qh)?,
        mouse_watch: MouseWatch::new(&globals, &qh),
        mouse: None,
        shapes: CursorShapeManager::bind(&globals, &qh).ok(),
        qh,
        handle,
        events,
        keyboard: None,
        pointer: None,
        shape: None,
        pointer_serial: 0,
        modifiers: Modifiers::default(),
        card: Card::new(),
        card_panel: None,
        card_changed: false,
        robot: Robot::new(),
        robot_panel: None,
        terminal: None,
        terminals_started: 0,
        terminal_panel: None,
        terminal_changed: false,
        mouse_in_terminal: false,
        mouse_is_down_in_terminal: false,
        held_words: None,
        robot_drawn: now,
        robot_is_home: true,
        trip: None,
        moved: Moved::remembered(&chat_folder()),
        robot_on_left: false,
        drag: None,
        open: false,
        close_at: None,
        claude: None,
        claudes_started: 0,
        chat: None,
        last_used: now,
        turns: 0,
        phase: Phase::Idle,
        asked: String::new(),
        sent: String::new(),
        waiting: VecDeque::new(),
        mode: Mode::default(),
        lit_mode: None,
        modes_shown: now,
        status: String::new(),
        answer: String::new(),
        problem: None,
        answer_restarts: false,
        stopped: false,
        rest_is_approved: false,
        spoken: false,
        speech: None,
        speeches_started: 0,
        loudness: None,
        look: None,
        picture: None,
    };
    if let Some(earlier) = earlier {
        app.chat = Some(earlier.chat);
        app.last_used = now.checked_sub(earlier.age).unwrap_or(now);
        (app.asked, app.answer) = (earlier.asked, earlier.answer);
    }
    loop {
        event_loop.dispatch(app.next_check(), &mut app).map_err(|e| e.to_string())?;
        app.tick();
    }
}

fn chat_folder() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state");
    state.unwrap_or_else(home).join("quick-assistant")
}

fn robot_size() -> (u32, u32) {
    ((robot::WIDTH * ROBOT_SCALE).ceil() as u32, (robot::HEIGHT * ROBOT_SCALE).ceil() as u32)
}

/// Where the robot's window goes so that its fingertip lands just under the spot.
fn place_beside(target: (f32, f32), screen_width: f32) -> (Spot, bool) {
    let (width, _) = robot_size();
    let (tip_x, tip_y) = (robot::FINGERTIP.0 * ROBOT_SCALE, robot::FINGERTIP.1 * ROBOT_SCALE);
    let facing_right = target.0 + width as f32 > screen_width;
    let tip_x = if facing_right { width as f32 - tip_x } else { tip_x };
    let spot = Spot {
        anchor: Anchor::TOP | Anchor::LEFT,
        margin: ((target.1 - tip_y + 4.0) as i32, 0, 0, (target.0 - tip_x) as i32),
    };
    (spot, facing_right)
}

impl App {
    fn next_check(&self) -> Duration {
        let now = Instant::now();
        let waiting = [
            self.look.as_ref().filter(|look| !look.taking).map(|_| Duration::from_millis(15)),
            self.close_at.map(|at| at.saturating_duration_since(now)),
            self.robot_panel.is_some().then_some(Duration::from_millis(100)),
            self.terminal.as_ref().filter(|terminal| terminal.has_words_to_pass_on()).map(|_| Duration::from_millis(50)),
        ];
        waiting.into_iter().flatten().min().unwrap_or(Duration::from_secs(60))
    }

    fn tick(&mut self) {
        if self.close_at.is_some_and(|at| Instant::now() >= at) {
            if self.terminal.is_some() {
                self.close_at = None;
                self.problem = None;
            } else if self.card.is_under_mouse() {
                self.close_at = Some(Instant::now() + Duration::from_secs(3));
            } else {
                self.hide();
            }
        }
        if matches!(self.phase, Phase::Working) && !self.waiting.is_empty() {
            self.ask_next();
        }
        self.check_terminal();
        self.take_picture_when_hidden();
        self.travel_when_down();
        if !self.open && self.robot.is_hidden() && self.trip.is_none() {
            self.robot_panel = None;
        }
        self.watch_mouse();
        let idle = matches!(self.phase, Phase::Idle) && !self.open && self.terminal.is_none();
        let idle = idle && self.mode != Mode::Away;
        if idle && (self.claude.is_some() || self.chat.is_some()) && self.last_used.elapsed() > CHAT_KEPT_FOR {
            self.forget_chat();
        }
        self.refresh_card();
    }

    fn happened(&mut self, event: Event) {
        match event {
            Event::Order(order, reply) => self.obey(order, reply),
            Event::BarIconClicked if self.open => self.hide(),
            Event::BarIconClicked => self.open_to_type(),
            Event::Claude(number, reply) => {
                if self.claude.as_ref().is_some_and(|claude| claude.number == number) {
                    self.claude_says(reply);
                }
            }
            Event::Heard(words) => self.heard(words),
            Event::Speaking(number, loudness) if self.is_saying(number) => self.loudness = Some(loudness),
            Event::Spoken(number) if self.is_saying(number) => self.finished_speaking(),
            Event::Speaking(..) | Event::Spoken(_) => {}
            Event::Pasted(text) if self.card.terminal_has_keys => {
                if let Some(terminal) = &mut self.terminal {
                    terminal.paste(&text);
                }
            }
            Event::Pasted(text) => {
                if let Some(asking) = self.choosing() {
                    asking.own_words_started();
                }
                self.card.insert(&text);
                self.card_changed = true;
            }
            Event::Pictured(picture) => self.pictured(picture),
            Event::TerminalSaid(number) => {
                if let Some(terminal) = self.terminal.as_mut().filter(|terminal| terminal.number == number) {
                    terminal.read();
                    self.terminal_changed = true;
                }
            }
            Event::TerminalEnded(number) => {
                if let Some(terminal) = self.terminal.as_mut().filter(|terminal| terminal.number == number) {
                    terminal.read();
                    terminal.ended = true;
                }
            }
        }
    }

    fn obey(&mut self, order: Order, reply: mpsc::Sender<String>) {
        match order {
            Order::Type if self.open && self.card.has_keyboard => self.hide(),
            Order::Type => self.open_to_type(),
            Order::Talk => self.listen(),
            Order::TalkEnd => self.stop_listening(),
            Order::Hide => self.hide(),
            Order::Mode(mode) => {
                if let Some(mode) = mode {
                    self.use_mode(mode);
                }
                let _ = reply.send(self.mode.name().to_owned());
            }
            Order::Point(..) if self.mode == Mode::Away => {
                let _ = reply.send("The user is away, so there is nobody to show this to.".into());
            }
            Order::Ask(words) => {
                self.show(false);
                self.submit(&words, false);
            }
            Order::Point(x, y) => {
                let _ = reply.send(self.point_at(x, y));
            }
            Order::Look => {
                if self.look.is_none() {
                    self.look = Some(Look { reply, hidden_since: Instant::now(), taking: false });
                    self.draw_card();
                    self.draw_terminal();
                    self.draw_robot();
                }
            }
        }
    }

    fn show(&mut self, with_keyboard: bool) {
        let is_old = self.last_used.elapsed() > CHAT_KEPT_FOR && self.mode != Mode::Away;
        if !self.open && matches!(self.phase, Phase::Idle) && is_old && self.terminal.is_none() {
            self.forget_chat();
        }
        self.last_used = Instant::now();
        self.open = true;
        self.robot.up = true;
        self.wake_claude();
        self.fill_card();
        if self.card_panel.is_none() || (with_keyboard && !self.card.has_keyboard) {
            self.open_card(with_keyboard, None);
        }
    }

    fn open_card(&mut self, with_keyboard: bool, output: Option<WlOutput>) {
        let height = self.card.lay_out(1.0);
        // niri gives a new on-demand window the keyboard. Other desktops wait for a click,
        // so there the card holds the keyboard until it is closed.
        let keyboard = match (with_keyboard, std::env::var_os("NIRI_SOCKET").is_some()) {
            (false, _) => KeyboardInteractivity::None,
            (true, true) => KeyboardInteractivity::OnDemand,
            (true, false) => KeyboardInteractivity::Exclusive,
        };
        let size = (card::WIDTH as u32, height);
        let spot = output
            .as_ref()
            .map_or(place::USUAL_CARD_SPOT, |output| self.moved.card(self.output_size(output), self.stack(height as f32)));
        self.card_panel = None;
        self.card_panel =
            Panel::open(&self.screen, &self.qh, output.as_ref(), size, &spot, keyboard, &Touch::Everywhere);
    }

    fn card_spot(&self, height: f32) -> Spot {
        let output = self.card_panel.as_ref().and_then(|panel| panel.output.as_ref());
        output.map_or(place::USUAL_CARD_SPOT, |output| self.moved.card(self.output_size(output), self.stack(height)))
    }

    pub fn grab(&mut self, at: (f32, f32), what: Grabbed) {
        let Some((panel, output)) = self.card_panel.as_ref().and_then(|panel| Some((panel, panel.output.clone()?)))
        else {
            return;
        };
        let screen = self.screen_area(&output);
        let card = screen.global(self.moved.card_corner(screen.size, self.stack(panel.height())));
        let window = match what {
            Grabbed::Card => (card.0, card.1 - panel.height()),
            Grabbed::Robot => {
                let (_, _, bottom, left) = self.home_spot(&output).margin;
                let foot = screen.global((left as f32, bottom as f32));
                (foot.0, foot.1 - robot_size().1 as f32)
            }
        };
        self.drag = Some(Drag { what, card, window, grabbed_at: at, robot_was_on_left: self.robot_on_left, held: None });
    }

    /// `at` is counted from where the window was when it was grabbed.
    pub fn drag(&mut self, at: (f32, f32)) {
        let Some(drag) = &self.drag else { return };
        let mouse = (drag.window.0 + at.0, drag.window.1 + at.1);
        let mut card = (drag.card.0 + at.0 - drag.grabbed_at.0, drag.card.1 + at.1 - drag.grabbed_at.1);
        let what = drag.what;
        let was_on_left = drag.robot_was_on_left;
        let Some(output) = self.card_panel.as_ref().and_then(|panel| panel.output.clone()) else { return };

        let under_mouse = self.outputs.outputs().find(|output| self.screen_area(output).holds(mouse));
        let crossed_to = under_mouse.filter(|other| *other != output);
        let screen = self.screen_area(crossed_to.as_ref().unwrap_or(&output));
        let other_side = place::card_shift_when_robot_changes_side(robot_size());
        if what == Grabbed::Robot && self.robot_is_home {
            let card_if_on_right = card.0 - if was_on_left { other_side } else { 0.0 };
            if crossed_to.is_some() {
                self.robot_on_left = card_if_on_right < screen.corner.0;
            }
            card.0 = card_if_on_right + if self.robot_on_left { other_side } else { 0.0 };
        }
        let height = self.card_panel.as_ref().map_or(0.0, Panel::height);
        self.moved = Moved::to(screen.local(card), screen.size, self.stack(height));

        if let Some(output) = crossed_to {
            return self.carry_to(output, what);
        }
        if let Some(panel) = &self.card_panel {
            panel.drag_to(&self.card_spot(height));
        }
        self.move_terminal(&output);
        if let Some(robot) = self.robot_panel.as_ref().filter(|_| self.robot_is_home) {
            robot.drag_to(&self.home_spot(&output));
        }
    }

    /// A window cannot change screens, so new ones open on the next screen. The one being held
    /// stays, emptied, until the mouse lets go: closing it would end the drag.
    fn carry_to(&mut self, output: WlOutput, what: Grabbed) {
        let old_card = self.card_panel.take();
        let old_robot = if self.robot_is_home { self.robot_panel.take() } else { None };
        if let Some(drag) = self.drag.as_mut().filter(|drag| drag.held.is_none()) {
            drag.held = match what {
                Grabbed::Card => old_card,
                Grabbed::Robot => old_robot,
            };
            if let Some(held) = &mut drag.held {
                held.show(&self.qh, |_, _| {});
            }
        }
        self.open_card(self.card.has_keyboard, Some(output.clone()));
        self.remove_terminal_panel();
        self.show_terminal(&output);
        if self.robot_is_home {
            let spot = self.home_spot(&output);
            self.robot.facing_right = self.robot_on_left;
            self.place_robot(Some(output), &spot, &ROBOT_BODY);
        }
    }

    pub fn let_go(&mut self) {
        if self.drag.take().is_none() {
            return;
        }
        self.moved.remember(&chat_folder());
        let Some(output) = self.card_panel.as_ref().and_then(|panel| panel.output.clone()) else { return };
        self.fit_terminal(&output);
        let on_left = self.best_side(&output);
        if on_left != self.robot_on_left && self.robot_is_home {
            self.robot_on_left = on_left;
            self.robot_is_home = false;
            self.go_home();
        }
    }

    fn best_side(&self, output: &WlOutput) -> bool {
        self.moved.robot_goes_left(self.output_size(output), robot_size(), self.robot_on_left)
    }

    fn screen_area(&self, output: &WlOutput) -> ScreenArea {
        let corner = self.outputs.info(output).and_then(|info| info.logical_position).unwrap_or_default();
        ScreenArea { corner: (corner.0 as f32, corner.1 as f32), size: self.output_size(output) }
    }

    fn open_to_type(&mut self) {
        self.spoken = false;
        self.speech = None;
        self.close_at = None;
        self.send_keys_to_terminal(false);
        self.show(true);
    }

    fn hide(&mut self) {
        if matches!(self.phase, Phase::Listening(_)) {
            voice::cancel_listening();
            self.phase = if self.turns > 0 { Phase::Working } else { Phase::Idle };
        }
        self.open = false;
        self.lit_mode = None;
        self.close_at = None;
        self.speech = None;
        self.loudness = None;
        self.card_panel = None;
        self.remove_terminal_panel();
        self.card.terminal_has_keys = false;
        self.drag = None;
        self.card.has_keyboard = false;
        self.card.mouse_moved(None);
        self.robot.up = false;
        self.trip = None;
        self.robot.voice = 0.0;
    }

    pub fn card_entered(&mut self, output: &WlOutput) {
        if let Some(panel) = &mut self.card_panel {
            panel.output = Some(output.clone());
        }
        if let Some(panel) = &self.card_panel {
            panel.move_to(&self.card_spot(panel.height()));
            self.card_changed = true;
        }
        self.show_terminal(output);
        let elsewhere = self.robot_panel.as_ref().is_some_and(|panel| panel.output.as_ref() != Some(output));
        if self.robot_panel.is_none() || (elsewhere && self.robot_is_home) {
            self.open_robot(output.clone());
        }
    }

    fn home_spot(&self, output: &WlOutput) -> Spot {
        self.moved.robot(self.output_size(output), robot_size(), self.robot_on_left)
    }

    fn output_size(&self, output: &WlOutput) -> (f32, f32) {
        let size = self.outputs.info(output).and_then(|info| info.logical_size).unwrap_or((1920, 1080));
        (size.0 as f32, size.1 as f32)
    }

    /// Asks for the mouse only while the robot is there to look at it.
    fn watch_mouse(&mut self) {
        let Some(watch) = &mut self.mouse_watch else { return };
        match self.pointer.as_ref().filter(|_| self.robot_panel.is_some()) {
            Some(pointer) => watch.watch(self.outputs.outputs().collect(), pointer, &self.qh),
            None => watch.stop(),
        }
    }

    pub fn mouse_is_on(&mut self, output: &WlOutput, pixel: (f32, f32)) {
        let area = self.screen_area(output);
        let Some(info) = self.outputs.info(output) else { return };
        let Some(mode) = info.modes.iter().find(|mode| mode.current) else { return };
        let scale = mouse::pixels_per_unit(mode.dimensions, info.transform, area.size.0);
        self.mouse = Some((area.corner.0 + pixel.0 / scale, area.corner.1 + pixel.1 / scale));
    }

    /// For desktops that tell about the mouse only while it is over one of the assistant's windows.
    pub fn mouse_is_over_own_window(&mut self, surface: &WlSurface, at: Option<(f32, f32)>) {
        if self.mouse_watch.as_ref().is_some_and(MouseWatch::has_told) {
            return;
        }
        let panels = [&self.card_panel, &self.terminal_panel, &self.robot_panel];
        let panel = panels.into_iter().flatten().find(|panel| panel.is(surface));
        self.mouse = panel.zip(at).and_then(|(panel, at)| {
            let corner = self.panel_corner(panel)?;
            Some((corner.0 + at.0, corner.1 + at.1))
        });
    }

    /// A window's top left corner across all screens.
    fn panel_corner(&self, panel: &Panel) -> Option<(f32, f32)> {
        let area = self.screen_area(panel.output.as_ref()?);
        let (x, y) = panel.corner_on(area.size);
        Some((area.corner.0 + x, area.corner.1 + y))
    }

    fn way_to_mouse(&self) -> Option<(f32, f32)> {
        let corner = self.panel_corner(self.robot_panel.as_ref()?)?;
        let face = (corner.0 + robot::FACE.0 * ROBOT_SCALE, corner.1 + robot::FACE.1 * ROBOT_SCALE);
        Some(mouse::direction(face, self.mouse?))
    }

    fn open_robot(&mut self, output: WlOutput) {
        self.robot_on_left = self.best_side(&output);
        let spot = self.home_spot(&output);
        self.robot.come_back();
        self.robot.facing_right = self.robot_on_left;
        self.robot_is_home = true;
        self.place_robot(Some(output), &spot, &ROBOT_BODY);
    }

    fn place_robot(&mut self, output: Option<WlOutput>, spot: &Spot, touch: &Touch) {
        let nobody = KeyboardInteractivity::None;
        self.robot_drawn = Instant::now();
        self.robot_panel =
            Panel::open(&self.screen, &self.qh, output.as_ref(), robot_size(), spot, nobody, touch);
    }

    fn point_at(&mut self, x: f32, y: f32) -> String {
        let Some(picture) = self.picture.clone() else {
            return "Take a picture first: quick-assistant look".into();
        };
        if !(0.0..=picture.size.0 as f32).contains(&x) || !(0.0..=picture.size.1 as f32).contains(&y) {
            return format!("That spot is outside the picture, which is {} by {}.", picture.size.0, picture.size.1);
        }
        if !self.open {
            self.show(false);
        }
        let target = (x / picture.pixels_per_unit, y / picture.pixels_per_unit);
        let width = picture.output.as_ref().map_or(1920.0, |output| self.output_size(output).0);
        let (spot, facing_right) = place_beside(target, width);
        self.trip = Some(Trip { output: picture.output, spot, pointing: true, facing_right });
        "Pointing at it now.".into()
    }

    fn go_home(&mut self) {
        self.trip = None;
        if self.robot_is_home {
            return;
        }
        let output = self.card_panel.as_ref().and_then(|panel| panel.output.clone());
        if let Some(output) = output {
            let spot = self.home_spot(&output);
            self.trip = Some(Trip { output: Some(output), spot, pointing: false, facing_right: self.robot_on_left });
        }
    }

    fn travel_when_down(&mut self) {
        if self.trip.is_none() {
            return;
        }
        self.robot.up = false;
        if self.robot_panel.is_some() && !self.robot.is_hidden() {
            return;
        }
        let Some(trip) = self.trip.take() else { return };
        let same_screen = self.robot_panel.as_ref().is_some_and(|panel| panel.output == trip.output);
        let touch = if trip.pointing { Touch::Nowhere } else { ROBOT_BODY };
        match &self.robot_panel {
            Some(panel) if same_screen => {
                panel.move_to(&trip.spot);
                panel.touch(&self.screen, &touch);
            }
            _ => self.place_robot(trip.output, &trip.spot, &touch),
        }
        self.robot_is_home = !trip.pointing;
        self.robot.pointing = trip.pointing;
        self.robot.facing_right = trip.facing_right;
        self.robot.up = true;
        self.draw_robot();
    }

    fn take_picture_when_hidden(&mut self) {
        let Some(look) = &mut self.look else { return };
        if look.taking || look.hidden_since.elapsed() < Duration::from_millis(90) {
            return;
        }
        look.taking = true;
        let on_card = self.card_panel.as_ref().and_then(|panel| panel.output.clone());
        let output = on_card.or(self.robot_panel.as_ref().and_then(|panel| panel.output.clone()));
        let output = output.or_else(|| self.outputs.outputs().next());
        let name = output.as_ref().and_then(|o| self.outputs.info(o)).and_then(|info| info.name);
        let (width, height) = output.as_ref().map_or((1920.0, 1080.0), |o| self.output_size(o));
        let pixels_per_unit = (PICTURE_WIDTH / width.max(height)).min(1.0);
        let events = self.events.clone();
        std::thread::spawn(move || {
            let path = remote::folder().join("screen.png");
            let mut grim = Command::new("grim");
            grim.arg("-s").arg(pixels_per_unit.to_string());
            if let Some(name) = name {
                grim.arg("-o").arg(name);
            }
            let taken = grim.arg(&path).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
            let size = picture_size(&path);
            let picture = size.filter(|_| taken).map(|size| Picture { path, pixels_per_unit, size, output });
            let _ = events.send(Event::Pictured(picture));
        });
    }

    fn pictured(&mut self, picture: Option<Picture>) {
        let Some(look) = self.look.take() else { return };
        let answer = match &picture {
            Some(p) => format!("{} is a picture of the screen, {} by {} pixels.", p.path.display(), p.size.0, p.size.1),
            None => "The picture could not be taken.".into(),
        };
        self.picture = picture.or(self.picture.take());
        let _ = look.reply.send(answer);
        self.draw_card();
        self.draw_terminal();
        self.draw_robot();
    }

    fn wake_claude(&mut self) {
        if self.claude.is_some() || self.terminal.is_some() {
            return;
        }
        self.claudes_started += 1;
        let (number, earlier_chat) = (self.claudes_started, self.chat.as_deref());
        match Claude::start(number, &chat_folder(), &remote::folder(), earlier_chat, self.events.clone()) {
            Ok(claude) => self.claude = Some(claude),
            Err(error) => self.problem = Some(format!("I could not start the claude program: {error}")),
        }
    }

    fn start_new_chat(&mut self) {
        self.forget_chat();
        self.close_at = None;
        self.go_home();
        if self.terminal.take_if(|terminal| !terminal.is_closing()).is_some() {
            self.start_terminal();
        }
        self.wake_claude();
    }

    fn forget_chat(&mut self) {
        self.claude = None;
        self.chat = None;
        chats::close(&chat_folder());
        self.turns = 0;
        self.waiting.clear();
        self.phase = Phase::Idle;
        self.asked.clear();
        self.answer.clear();
        self.status.clear();
        self.problem = None;
        self.speech = None;
        self.loudness = None;
        self.picture = None;
        let _ = std::fs::remove_file(remote::folder().join("screen.png"));
    }

    fn submit(&mut self, words: &str, spoken: bool) {
        self.speech = None;
        self.loudness = None;
        self.close_at = None;
        self.last_used = Instant::now();
        self.go_home();
        let words = words.trim();
        if let Some(terminal) = &mut self.terminal {
            if terminal.is_closing() {
                self.held_words = Some((words.to_owned(), spoken));
            } else {
                self.problem = None;
                terminal.say(words);
            }
            return;
        }
        self.spoken = spoken;
        match &self.phase {
            Phase::Asking(asking) if asking.ask().is_some() => return self.settle(words),
            Phase::Asking(_) => {
                self.asked = words.to_owned();
                return self.answer_question("Thinking", |claude, question| claude.refuse(question, Some(words)));
            }
            _ => {}
        }
        self.asked = words.to_owned();
        self.waiting.clear();
        self.wake_claude();
        if self.turns > 0 {
            self.tell_claude(Claude::stop_working);
        }
        self.turns += 1;
        self.rest_is_approved = false;
        self.start_working("Thinking");
        let message = if spoken { format!("[spoken] {words}") } else { words.to_owned() };
        self.tell_claude(|claude| claude.say(&message));
        self.sent = message;
    }

    fn start_over_without_the_lost_chat(&mut self) {
        self.claude = None;
        self.chat = None;
        chats::close(&chat_folder());
        self.wake_claude();
        self.turns = 0;
        if matches!(self.phase, Phase::Working) {
            self.turns = 1;
            let message = self.sent.clone();
            self.tell_claude(|claude| claude.say(&message));
        }
    }

    fn start_working(&mut self, status: &str) {
        self.phase = Phase::Working;
        self.status = status.to_owned();
        self.answer.clear();
        self.problem = None;
        self.stopped = false;
        self.card.scroll_to_top();
    }

    fn tell_claude(&mut self, tell: impl FnOnce(&mut Claude) -> std::io::Result<()>) {
        if let Some(claude) = &mut self.claude
            && tell(claude).is_err()
        {
            self.claude_says(Reply::Gone(String::new()));
        }
    }

    fn claude_says(&mut self, reply: Reply) {
        self.last_used = Instant::now();
        match reply {
            Reply::Started { chat } => self.chat = Some(chat),
            Reply::NewMessage => self.answer_restarts = true,
            Reply::Words(words) => {
                if std::mem::take(&mut self.answer_restarts) {
                    self.answer.clear();
                }
                self.answer.push_str(&words);
            }
            Reply::Doing(status) => {
                self.answer.clear();
                if matches!(self.phase, Phase::Working) {
                    self.status = status;
                }
            }
            Reply::Asks(question) if question.yes_covers_request && self.rest_is_approved => {
                self.tell_claude(|claude| claude.allow(&question));
            }
            Reply::Asks(question) => {
                self.waiting.push_back(question);
                if matches!(self.phase, Phase::Working | Phase::Idle) {
                    self.ask_next();
                }
            }
            Reply::NoLongerAsks(id) => {
                self.waiting.retain(|question| question.id != id);
                if matches!(&self.phase, Phase::Asking(asking) if asking.question.id == id) {
                    self.start_working("Thinking");
                }
            }
            Reply::Finished { error } => {
                self.turns = self.turns.saturating_sub(1);
                if self.turns == 0 {
                    self.finished(error);
                }
            }
            Reply::ChatLost => self.start_over_without_the_lost_chat(),
            Reply::Gone(why) => {
                self.claude = None;
                self.waiting.clear();
                self.turns = 0;
                if !matches!(self.phase, Phase::Idle) {
                    let why = if why.is_empty() { "no reason given".to_owned() } else { why };
                    self.finished(Some(format!("Claude stopped by itself ({why}). Ask again to restart it.")));
                }
            }
        }
    }

    fn ask_next(&mut self) {
        while let Some(question) = self.waiting.pop_front() {
            if question.yes_covers_request && self.rest_is_approved {
                self.tell_claude(|claude| claude.allow(&question));
                continue;
            }
            match self.mode.decide(&question) {
                Decision::Allow => {
                    self.tell_claude(|claude| claude.allow(&question));
                    continue;
                }
                Decision::Refuse(why) => {
                    self.tell_claude(|claude| claude.refuse_because(&question, why));
                    continue;
                }
                Decision::Show => {}
            }
            let asking = Asking::new(question);
            if self.spoken {
                self.read_aloud(&asking.aloud());
            }
            self.phase = Phase::Asking(asking);
            self.card.forget_detail();
            self.close_at = None;
            if !self.open {
                self.show(false);
            }
            return;
        }
    }

    pub fn use_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.lit_mode = None;
        self.last_used = Instant::now();
        self.card_changed = true;
        if mode == Mode::Away {
            self.speech = None;
            self.loudness = None;
        }
        let Phase::Asking(asking) = &self.phase else { return };
        if mode.decide(&asking.question) != Decision::Show {
            let question = asking.question.clone();
            self.start_working("Thinking");
            self.waiting.push_front(question);
        }
    }

    fn answer_question(&mut self, status: &str, tell: impl FnOnce(&mut Claude, &Question) -> std::io::Result<()>) {
        let Phase::Asking(asking) = std::mem::take(&mut self.phase) else { return };
        self.speech = None;
        self.loudness = None;
        self.last_used = Instant::now();
        self.start_working(status);
        self.tell_claude(|claude| tell(claude, &asking.question));
    }

    fn approve(&mut self) {
        let Phase::Asking(asking) = &mut self.phase else { return };
        if !self.card.has_shown_all(&asking.question.detail) {
            let nudge = "Scroll to the end of it first, then say yes.";
            asking.nudge = Some(nudge);
            if self.spoken {
                self.read_aloud(nudge);
            }
            return;
        }
        let covers_request = asking.question.yes_covers_request;
        let title = asking.question.title.trim_end_matches(" Okay?").trim_end_matches('.').to_owned();
        self.rest_is_approved |= covers_request;
        let status = if covers_request { "Using Chrome" } else { &title };
        self.answer_question(status, |claude, question| claude.allow(question));
    }

    fn refuse(&mut self) {
        self.answer_question("Thinking", |claude, question| claude.refuse(question, None));
    }

    fn settle(&mut self, own_words: &str) {
        let Phase::Asking(asking) = &mut self.phase else { return };
        match asking.settle(own_words) {
            Outcome::Unanswered => {}
            Outcome::NextQuestion => {
                let (own_words, aloud) = (asking.own_words(), asking.aloud());
                self.card.clear_input();
                self.card.insert(&own_words);
                if self.spoken {
                    self.read_aloud(&aloud);
                }
            }
            Outcome::AllAnswered(answers) => {
                self.card.clear_input();
                self.answer_question("Thinking", |claude, question| claude.answer_all(question, &answers));
            }
        }
    }

    /// Typed or spoken words while a question is open. Unlike words from anywhere else, these can approve it.
    fn reply_in_words(&mut self, words: &str, spoken: bool) {
        let Phase::Asking(asking) = &mut self.phase else { return self.submit(words, spoken) };
        self.spoken = spoken;
        match asking.what_is_meant(words) {
            Meaning::Yes => self.approve(),
            Meaning::No => self.refuse(),
            Meaning::Picked => self.settle(""),
            Meaning::WhichOne => {
                let nudge = "Which one? Say its name or number.";
                asking.nudge = Some(nudge);
                if spoken {
                    self.read_aloud(nudge);
                }
            }
            Meaning::OwnWords => {
                if spoken {
                    asking.own_words_started();
                }
                self.submit(words, spoken);
            }
        }
    }

    pub fn enter_pressed(&mut self) {
        let typed = self.card.typed();
        let Phase::Asking(asking) = &mut self.phase else {
            if !typed.is_empty() {
                self.card.clear_input();
                match Mode::from_words(&typed).filter(|_| self.terminal.is_none()) {
                    Some(mode) => self.use_mode(mode),
                    None => self.submit(&typed, false),
                }
            }
            return;
        };
        if !typed.is_empty() {
            if let Some(mode) = Mode::from_words(&typed) {
                self.card.clear_input();
                self.use_mode(mode);
            } else if asking.has_pick() && voice::yes_or_no(&typed).is_none() {
                self.settle(&typed);
            } else {
                self.card.clear_input();
                self.reply_in_words(&typed, false);
            }
        } else if asking.has_pick() {
            if asking.needs_a_clear_yes() {
                asking.nudge = Some("Type yes, or click Choose.");
            } else {
                self.settle("");
            }
        }
    }

    /// The open question, if it has choices and nothing has been typed that the keys would belong to.
    pub fn choosing(&mut self) -> Option<&mut Asking> {
        let nothing_typed = self.card.is_empty();
        match &mut self.phase {
            Phase::Asking(asking) if nothing_typed && asking.ask().is_some() => Some(asking),
            _ => None,
        }
    }

    pub fn take_typed_number(&mut self) -> Option<TypedNumber> {
        match &mut self.phase {
            Phase::Asking(asking) => asking.take_typed_number(),
            _ => None,
        }
    }

    /// `number` is the key pressed just before, if it picked a choice.
    pub fn typed_text(&mut self, text: &str, number: Option<TypedNumber>) {
        if let Some(asking) = self.choosing() {
            if asking.pick_number(text) {
                return;
            }
            let start = number.map(|number| asking.was_not_a_pick(number)).unwrap_or_default();
            asking.own_words_started();
            self.card.insert(&start);
        }
        self.card.insert(text);
    }

    fn finished(&mut self, error: Option<String>) {
        self.waiting.clear();
        if !matches!(self.phase, Phase::Listening(_) | Phase::Hearing) {
            self.phase = Phase::Idle;
        }
        self.status.clear();
        self.problem = if std::mem::take(&mut self.stopped) { Some("Stopped.".into()) } else { error };
        if self.problem.is_none() && self.answer.trim().is_empty() {
            self.answer = "Done.".into();
        }
        if let Some(chat) = &self.chat {
            chats::keep_open(&chat_folder(), chat);
            if self.problem.is_none() {
                chats::record(&chat_folder(), chat, &self.asked, &self.answer);
            }
        }
        if self.mode == Mode::Away {
            return;
        }
        if !self.open {
            self.show(false);
        }
        if self.spoken {
            let words = self.problem.clone().unwrap_or_else(|| self.answer.clone());
            self.read_aloud(&words);
        }
    }

    fn read_aloud(&mut self, words: &str) {
        self.loudness = None;
        self.speech = None;
        self.speeches_started += 1;
        self.speech = Some(Speech::start(self.speeches_started, words, remote::folder(), self.events.clone()));
    }

    fn is_saying(&self, number: u64) -> bool {
        self.speech.as_ref().is_some_and(|speech| speech.number == number)
    }

    fn finished_speaking(&mut self) {
        self.speech = None;
        self.loudness = None;
        if self.spoken && matches!(self.phase, Phase::Idle) && !self.card.has_keyboard {
            self.close_at = Some(Instant::now() + SPOKEN_CARD_STAYS_FOR);
        }
    }

    fn listen(&mut self) {
        if matches!(self.phase, Phase::Listening(_) | Phase::Hearing | Phase::HearingReply(_)) {
            return;
        }
        self.speech = None;
        self.loudness = None;
        self.close_at = None;
        self.show(false);
        if voice::start_listening(&remote::folder()) {
            self.phase = match std::mem::take(&mut self.phase) {
                Phase::Asking(question) => Phase::HearingReply(question),
                _ => Phase::Listening(Instant::now()),
            };
        } else {
            self.problem = Some("I could not start listening. Is voxtype running?".into());
        }
    }

    fn stop_listening(&mut self) {
        match &self.phase {
            Phase::Listening(since) if since.elapsed() < SHORTEST_TALK => {
                voice::cancel_listening();
                self.phase = if self.turns > 0 { Phase::Working } else { Phase::Idle };
                self.problem = Some("Hold the keys down while you talk.".into());
                self.close_at = Some(Instant::now() + Duration::from_secs(4));
            }
            Phase::Listening(_) => {
                self.phase = Phase::Hearing;
                voice::finish_listening(remote::folder(), self.events.clone());
            }
            Phase::HearingReply(_) => voice::finish_listening(remote::folder(), self.events.clone()),
            _ => {}
        }
    }

    fn heard(&mut self, words: Option<String>) {
        let asking = matches!(self.phase, Phase::HearingReply(_));
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::HearingReply(question) => Phase::Asking(question),
            other => other,
        };
        let mode = words.as_deref().and_then(Mode::from_words).filter(|_| self.terminal.is_none());
        if mode.is_some() && !asking {
            self.phase = if self.turns > 0 { Phase::Working } else { Phase::Idle };
        }
        match words {
            _ if mode.is_some() => self.use_mode(mode.unwrap_or_default()),
            Some(words) if asking => self.reply_in_words(&words, true),
            Some(words) => {
                if self.terminal.is_some() {
                    self.phase = Phase::Idle;
                }
                self.submit(&words, true);
            }
            None if asking => {}
            None => {
                self.phase = if self.turns > 0 { Phase::Working } else { Phase::Idle };
                self.problem = Some("I didn't hear anything.".into());
                self.close_at = Some(Instant::now() + Duration::from_secs(4));
            }
        }
    }

    pub fn pressed(&mut self, press: Press) {
        match press {
            Press::Close => self.hide(),
            Press::Stop => {
                self.stopped = true;
                self.tell_claude(Claude::stop_working);
            }
            Press::NewChat => self.start_new_chat(),
            Press::ShowModes => {
                let current = Mode::ALL.iter().position(|mode| *mode == self.mode);
                self.lit_mode = if self.lit_mode.is_some() { None } else { current };
                self.modes_shown = Instant::now();
            }
            Press::Pick(choice) if self.lit_mode.is_some() => {
                if self.modes_shown.elapsed() > TOO_SOON_TO_CLICK {
                    self.use_mode(Mode::ALL[choice]);
                }
            }
            Press::OpenTerminal => self.open_terminal(),
            Press::CloseTerminal => self.close_terminal(),
            Press::Yes | Press::No | Press::Pick(_) | Press::Confirm | Press::Back => {
                let typed = self.card.typed();
                let Phase::Asking(asking) = &mut self.phase else { return };
                if asking.too_soon_to_click() {
                    return;
                }
                match press {
                    Press::Yes => self.approve(),
                    Press::No => self.refuse(),
                    Press::Pick(choice) => asking.pick(choice),
                    Press::Back => {
                        asking.go_back(&typed);
                        let own_words = asking.own_words();
                        self.card.clear_input();
                        self.card.insert(&own_words);
                    }
                    _ => self.settle(&typed),
                }
            }
        }
    }

    fn open_terminal(&mut self) {
        self.claude = None;
        self.speech = None;
        self.loudness = None;
        self.problem = None;
        self.go_home();
        self.start_terminal();
        if self.terminal.is_none() {
            return self.wake_claude();
        }
        if let Some(output) = self.card_panel.as_ref().and_then(|panel| panel.output.clone()) {
            self.show_terminal(&output);
        }
    }

    fn start_terminal(&mut self) {
        self.terminals_started += 1;
        let (number, scale) = (self.terminals_started, self.card_panel.as_ref().map_or(1.0, |panel| panel.scale));
        let height = self.terminal_panel.as_ref().map_or(terminal::TALLEST, Panel::height);
        let chat = self.chat.as_deref();
        match Terminal::start(number, &chat_folder(), &remote::folder(), chat, height, scale, &self.events) {
            Ok(terminal) => self.terminal = Some(terminal),
            Err(error) => {
                self.problem = Some(format!("I could not start Claude Code: {error}"));
                self.remove_terminal_panel();
                self.card.terminal_has_keys = false;
            }
        }
        self.terminal_changed = true;
    }

    pub fn remove_terminal_panel(&mut self) {
        self.terminal_panel = None;
        self.mouse_in_terminal = false;
        self.mouse_is_down_in_terminal = false;
    }

    fn close_terminal(&mut self) {
        self.card.terminal_has_keys = false;
        self.terminal_changed = true;
        self.problem = None;
        if let Some(terminal) = &mut self.terminal {
            terminal.close();
        }
    }

    /// How tall the card and the terminal above it are together.
    fn stack(&self, card_height: f32) -> f32 {
        card_height + self.terminal_panel.as_ref().map_or(0.0, |panel| panel.height() + place::TERMINAL_GAP)
    }

    /// The terminal takes the room above the box. If there is too little, the box makes way.
    fn room_for_terminal(&self, output: &WlOutput) -> f32 {
        let screen = self.output_size(output);
        let card_height = self.card_panel.as_ref().map_or(0.0, Panel::height);
        let (_, bottom) = self.moved.card_corner(screen, card_height);
        let above = screen.1 - card_height - 2.0 * place::TERMINAL_GAP;
        (above - bottom).clamp(terminal::SHORTEST, terminal::TALLEST).min(above).floor()
    }

    fn terminal_spot(&self, output: &WlOutput) -> Spot {
        let card_height = self.card_panel.as_ref().map_or(0.0, Panel::height);
        self.moved.terminal(self.output_size(output), card_height, self.stack(card_height))
    }

    fn show_terminal(&mut self, output: &WlOutput) {
        if self.terminal.is_none() || self.terminal_panel.is_some() {
            return;
        }
        let height = self.room_for_terminal(output);
        let size = (card::WIDTH as u32, height as u32);
        // niri gives a new window the keyboard. This one gets it only when it is clicked.
        let nobody = KeyboardInteractivity::None;
        let spot = self.terminal_spot(output);
        self.terminal_panel =
            Panel::open(&self.screen, &self.qh, Some(output), size, &spot, nobody, &Touch::Everywhere);
        self.stand_where_all_fits(output);
        if self.drag.is_none() && let Some(terminal) = &mut self.terminal {
            terminal.show_again();
        }
        self.terminal_changed = true;
    }

    fn fit_terminal(&mut self, output: &WlOutput) {
        let (height, usual_spot) = (self.room_for_terminal(output), self.terminal_spot(output));
        let Some(panel) = &mut self.terminal_panel else { return };
        if panel.height() != height {
            panel.resize((card::WIDTH as u32, height as u32), &usual_spot);
            self.move_terminal(output);
            self.terminal_changed = true;
        }
    }

    fn stand_where_all_fits(&mut self, output: &WlOutput) {
        let screen = self.output_size(output);
        let Some(card_height) = self.card_panel.as_ref().map(Panel::height) else { return };
        let stack = self.stack(card_height);
        self.moved = Moved::to(self.moved.card_corner(screen, stack), screen, stack);
        if let Some(panel) = &self.card_panel {
            panel.drag_to(&self.card_spot(card_height));
        }
        if let Some(robot) = self.robot_panel.as_ref().filter(|_| self.robot_is_home) {
            robot.drag_to(&self.home_spot(output));
        }
        self.move_terminal(output);
    }

    fn move_terminal(&self, output: &WlOutput) {
        if let Some(panel) = &self.terminal_panel {
            panel.drag_to(&self.terminal_spot(output));
        }
    }

    fn check_terminal(&mut self) {
        let is_focused = self.card.terminal_has_keys && self.card.has_keyboard && self.terminal_panel.is_some();
        let Some(terminal) = &mut self.terminal else { return };
        terminal.set_focus(is_focused);
        self.last_used = Instant::now();
        for news in terminal.news() {
            let talk = &terminal.talk;
            chats::keep_open(&chat_folder(), &talk.chat);
            if let News::Answered = news {
                chats::record(&chat_folder(), &talk.chat, &talk.asked, &talk.answer);
            }
        }
        if let Some(words) = terminal.pass_on_words() {
            self.problem = Some("Not sent. Claude Code is asking you something above: click it to answer.".into());
            if self.card.is_empty() {
                self.card.insert(&words);
            }
            self.card_changed = true;
        }
        self.terminal_changed |= terminal.is_sliding();
        if terminal.ended && !terminal.is_closing() {
            self.problem = terminal.why_it_failed().map(|why| format!("Claude Code stopped right away: {why}"));
            terminal.close();
            self.card.terminal_has_keys = false;
        }
        if terminal.is_closing() && !terminal.is_sliding() {
            let has_ended = terminal.ended;
            self.remove_terminal_panel();
            if has_ended {
                self.back_from_terminal();
            }
        }
    }

    /// The box carries on with the chat that was last open in the terminal.
    fn back_from_terminal(&mut self) {
        let Some(terminal) = self.terminal.take() else { return };
        let talk = &terminal.talk;
        let is_other_chat = !talk.chat.is_empty() && self.chat.as_ref() != Some(&talk.chat);
        if !talk.asked.is_empty() {
            self.chat = Some(talk.chat.clone());
            (self.asked, self.answer) = (talk.asked.clone(), talk.answer.trim().to_owned());
            if talk.waits_for_answer {
                let cut_off = "The terminal closed before Claude was done. Ask again to carry on.";
                self.problem = Some(if talk.was_stopped_by_user() { "Stopped." } else { cut_off }.into());
            }
        } else if is_other_chat && talk.has_messages {
            self.chat = Some(talk.chat.clone());
            (self.asked, self.answer) = chats::last_words(&chat_folder(), &talk.chat);
            if self.asked.is_empty() {
                self.asked = "Carrying on an earlier chat".into();
            }
        } else if is_other_chat {
            self.forget_chat();
        }
        self.card_changed = true;
        self.card.scroll_to_top();
        self.wake_claude();
        if let Some((words, spoken)) = self.held_words.take() {
            self.submit(&words, spoken);
        }
    }

    pub fn terminal_with_keys(&mut self) -> Option<&mut Terminal> {
        let has_keys = self.card.terminal_has_keys && self.terminal_panel.is_some();
        self.terminal.as_mut().filter(|terminal| has_keys && !terminal.is_closing())
    }

    pub fn send_keys_to_terminal(&mut self, to_terminal: bool) {
        if to_terminal {
            self.problem = None;
        }
        self.card.terminal_has_keys = to_terminal && self.terminal.as_ref().is_some_and(|t| !t.is_closing());
        self.card_changed = true;
        self.terminal_changed = true;
    }

    pub fn draw_terminal(&mut self) {
        let hidden = self.look.is_some();
        let typed_into = self.card.terminal_has_keys && self.card.has_keyboard;
        let Some(panel) = self.terminal_panel.as_mut().filter(|panel| panel.configured) else { return };
        let Some(terminal) = &mut self.terminal else { return };
        terminal.fit(panel.height(), panel.scale);
        let writer = &mut self.card.writer;
        panel.show(&self.qh, |canvas, _| {
            if !hidden {
                terminal.draw(canvas, writer, typed_into);
            }
        });
        self.terminal_changed = false;
    }

    fn mood(&self) -> Mood {
        match self.phase {
            Phase::Listening(_) | Phase::HearingReply(_) => Mood::Listening,
            _ if self.speech.is_some() && self.loudness.is_some() => Mood::Talking,
            _ if self.terminal.as_ref().is_some_and(Terminal::is_working) => Mood::Working,
            Phase::Working | Phase::Hearing => Mood::Working,
            Phase::Idle | Phase::Asking(_) => Mood::Ready,
        }
    }

    fn content(&self) -> Content {
        let asked = self.asked.clone();
        let problem = self.problem.clone().unwrap_or_default();
        if let Some(lit) = self.lit_mode {
            let option = |(i, mode): (usize, &Mode)| Opt {
                label: mode.name().into(),
                about: mode.about().into(),
                mark: Mark::Dot,
                lit: i == lit,
            };
            return Content {
                headline: "When I need your permission".into(),
                options: Mode::ALL.iter().enumerate().map(option).collect(),
                buttons: vec![Button::new("Back", Press::ShowModes)],
                ..Content::default()
            };
        }
        match &self.phase {
            Phase::Listening(_) => Content { headline: "Listening".into(), ..Content::default() },
            Phase::Hearing => Content { headline: "Got it".into(), ..Content::default() },
            Phase::Working => Content {
                asked,
                headline: if self.answer.is_empty() { self.status.clone() } else { String::new() },
                answer: self.answer.clone(),
                buttons: vec![Button::new("Stop", Press::Stop), self.mode_button()],
                typing: self.card.has_keyboard,
                ..Content::default()
            },
            Phase::Asking(asking) | Phase::HearingReply(asking) => self.question_content(asking),
            Phase::Idle if self.terminal.is_some() => Content {
                headline: problem,
                buttons: vec![Button::new("New chat", Press::NewChat), Button::new("Close terminal", Press::CloseTerminal)],
                typing: true,
                ..Content::default()
            },
            Phase::Idle => {
                let mut buttons = vec![];
                if !self.asked.is_empty() {
                    buttons.push(Button::new("New chat", Press::NewChat));
                }
                buttons.push(Button::new("Open in terminal", Press::OpenTerminal));
                buttons.push(self.mode_button());
                Content { asked, headline: problem, answer: self.answer.clone(), buttons, typing: true, ..Content::default() }
            }
        }
    }

    fn mode_button(&self) -> Button {
        let warns = self.mode == Mode::AlwaysYes;
        Button { aside: true, warns, ..Button::new(self.mode.button(), Press::ShowModes) }
    }

    fn question_content(&self, asking: &Asking) -> Content {
        let key = |key: &'static str| if self.card.has_keyboard { key } else { "" };
        let question = &asking.question;
        let mut content = Content { asked: self.asked.clone(), typing: true, ..Content::default() };
        let Some(ask) = asking.ask() else {
            let typed = voice::yes_or_no(&self.card.typed());
            let typed_key = |meaning| if typed == Some(meaning) { "Enter" } else { "" };
            let yes = Button::new("Yes", Press::Yes);
            let all_shown = self.card.has_shown_all(&question.detail);
            let yes = if all_shown {
                Button { key: typed_key(true), main: typed != Some(false), ..yes }
            } else {
                Button { key: "read it all first", off: true, ..yes }
            };
            content.headline = question.title.clone();
            content.detail = question.detail.clone();
            content.note = asking.nudge.filter(|_| !all_shown).map_or(question.note.clone(), str::to_owned);
            let no = Button { key: typed_key(false), main: typed == Some(false), ..Button::new("No", Press::No) };
            content.buttons = vec![yes, no, self.mode_button()];
            content.wants_yes = true;
            return content;
        };
        content.headline = ask.text.clone();
        content.step = asking.step();
        content.earlier = asking.earlier_answers();
        content.note = asking.nudge.unwrap_or_default().to_owned();
        content.options = ask.choices.iter().enumerate().map(|(i, choice)| Opt {
            label: choice.label.clone(),
            about: choice.about.clone(),
            lit: asking.is_lit(i),
            mark: match ask.several {
                true => Mark::Tick(asking.is_ticked(i)),
                false if ask.numbers_pick() => Mark::Number(i + 1),
                false => Mark::Dot,
            },
        }).collect();
        let label = match (asking.is_last(), ask.several && asking.ticked() > 0) {
            (false, _) => "Next".to_owned(),
            (true, true) => format!("Choose {}", asking.ticked()),
            (true, false) => "Choose".to_owned(),
        };
        let ready = asking.has_pick() || !self.card.is_empty();
        let enter_confirms = !(asking.needs_a_clear_yes() && self.card.is_empty());
        let enter = if enter_confirms { key("Enter") } else { "" };
        let confirm = Button { key: enter, off: !ready, main: ready, ..Button::new(&label, Press::Confirm) };
        content.wants_yes = ask.final_step;
        if !asking.is_first() {
            content.buttons.push(Button::new("Back", Press::Back));
        }
        content.buttons.push(confirm);
        if ask.several {
            content.beside_buttons = key("Space ticks").to_owned();
        }
        content
    }

    fn fill_card(&mut self) {
        let content = self.content();
        if self.card.content != content {
            self.card.content = content;
            self.card_changed = true;
        }
    }

    fn refresh_card(&mut self) {
        self.robot.mood = self.mood();
        self.robot.voice = self.loudness.as_ref().map_or(0.0, Loudness::now);
        if !self.open {
            return;
        }
        self.fill_card();
        let ready = |panel: &Option<Panel>| panel.as_ref().is_some_and(|p| p.configured && !p.waiting_for_frame);
        if self.card_changed && ready(&self.card_panel) {
            self.draw_card();
        }
        let can_be_drawn = self.terminal.as_ref().is_some_and(|t| t.is_sliding() || t.can_be_drawn());
        if self.terminal_changed && can_be_drawn && ready(&self.terminal_panel) {
            self.draw_terminal();
        }
    }

    pub fn draw_card(&mut self) {
        let Some(panel) = self.card_panel.as_ref().filter(|panel| panel.configured) else { return };
        let place_unknown = panel.output.is_none() && self.moved != Moved::default();
        let hidden = self.look.is_some() || place_unknown;
        let height = self.card.lay_out(panel.scale);
        let spot = self.card_spot(height as f32);
        let Some(panel) = self.card_panel.as_mut() else { return };
        panel.resize((card::WIDTH as u32, height), &spot);
        let card = &mut self.card;
        panel.show(&self.qh, |canvas, _| {
            if !hidden {
                card.draw(canvas);
            }
        });
        self.card_changed = false;
        if let Some(output) = self.card_panel.as_ref().and_then(|panel| panel.output.clone()) {
            self.move_terminal(&output);
        }
    }

    pub fn draw_robot(&mut self) {
        let hidden = self.look.is_some();
        let way_to_mouse = self.way_to_mouse();
        let Some(panel) = self.robot_panel.as_mut().filter(|panel| panel.configured) else { return };
        let since = self.robot_drawn.elapsed();
        if since < FRAME && !hidden && panel.has_shown_something() {
            if !panel.waiting_for_frame {
                panel.ask_for_frame(&self.qh);
            }
            return;
        }
        self.robot_drawn = Instant::now();
        self.robot.mouse = way_to_mouse;
        self.robot.step(since.as_secs_f32().min(0.05));
        let robot = &mut self.robot;
        panel.show(&self.qh, |canvas, scale| {
            if !hidden {
                robot.draw(canvas, scale * ROBOT_SCALE);
            }
        });
    }

    pub fn scale_changed(&mut self, surface: &WlSurface, scale: f32) {
        if let Some(panel) = self.card_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.scale = scale;
            self.card_changed = true;
        } else if let Some(panel) = self.terminal_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.scale = scale;
            self.terminal_changed = true;
        } else if let Some(panel) = self.robot_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.scale = scale;
        }
    }
}

fn picture_size(path: &std::path::Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut head = [0u8; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    let number = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    head.starts_with(b"\x89PNG").then(|| (number(16), number(20)))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn speed(name: &str, times: usize, mut work: impl FnMut()) {
        let mut taken: Vec<f64> = (0..times)
            .map(|_| {
                let began = Instant::now();
                work();
                began.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        taken.sort_by(f64::total_cmp);
        println!("{:9.1} µs  {name}", taken[times / 2]);
    }

    /// Lets two versions be compared by eye or by pixel: `PICTURES=/some/folder`, together with the speed tests.
    pub fn keep_picture(name: &str, picture: &tiny_skia::Pixmap) {
        if let Some(folder) = std::env::var_os("PICTURES") {
            picture.save_png(PathBuf::from(folder).join(format!("{name}.png"))).unwrap();
        }
    }

    fn fingertip(target: (f32, f32), screen_width: f32) -> (f32, f32) {
        let (spot, facing_right) = place_beside(target, screen_width);
        let tip = (robot::FINGERTIP.0 * ROBOT_SCALE, robot::FINGERTIP.1 * ROBOT_SCALE);
        let across = if facing_right { robot_size().0 as f32 - tip.0 } else { tip.0 };
        (spot.margin.3 as f32 + across, spot.margin.0 as f32 + tip.1)
    }

    #[test]
    fn the_finger_lands_on_the_spot_from_both_sides() {
        for target in [(600.0, 500.0), (2500.0, 500.0), (3.0, 700.0)] {
            let (x, y) = fingertip(target, 2560.0);
            assert!((x - target.0).abs() < 2.0, "{x} is not {}", target.0);
            assert!((0.0..8.0).contains(&(y - target.1)), "{y} is not just under {}", target.1);
        }
    }
}
