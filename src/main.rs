mod acp;
mod ai;
mod asking;
mod attach;
mod bus;
mod card;
mod changes;
mod chats;
mod claude;
mod colors;
mod conversation;
mod daylight;
mod download;
mod drop;
mod ears;
mod flight;
mod hearing;
mod job;
mod layer;
mod look;
mod mode;
mod mouse;
mod name;
mod notes;
mod panel;
mod place;
mod plans;
mod pty;
mod remote;
mod robot;
mod settings;
mod settings_screen;
mod sounds;
mod speech;
mod terminal;
mod text;
mod tray;
mod undo;
mod voice;
mod wayland;
mod welcome;

use acp::Acp;
use ai::{Ai, Reply, RunningAi, Setup};
use asking::{Asking, Meaning, Outcome, Question, TOO_SOON_TO_CLICK, TypedNumber};
use attach::Attached;
use card::{Button, Card, Content, Mark, Opt, Press, Row, Sign};
use changes::Line;
use chats::Old;
use claude::Claude;
use conversation::Conversation;
use download::{Download, Progress};
use drop::Drops;
use ears::{Called, Ears, Until};
use flight::{Flight, Route, Way};
use jiff::{Timestamp, ZonedDateTime};
use job::{End, Job, Phase, Rules, Told};
use mode::{Decision, Mode};
use mouse::MouseWatch;
use panel::{Panel, Screen, Spot, Touch};
use place::{Moved, ScreenArea};
use plans::{Due, Kind, Plans};
use remote::Order;
use robot::{Bubble, Mood, Robot};
use settings::Settings;
use settings_screen::{Change, Now, Page, SettingsScreen};
use smithay_client_toolkit::{
    output::OutputState,
    reexports::{
        calloop::{EventLoop, LoopHandle, channel},
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{
                wl_keyboard::WlKeyboard, wl_output::WlOutput, wl_pointer::WlPointer,
                wl_surface::WlSurface,
            },
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1,
    },
    registry::RegistryState,
    seat::{SeatState, keyboard::Modifiers, pointer::cursor_shape::CursorShapeManager},
    shell::wlr_layer::{Anchor, KeyboardInteractivity},
};
use speech::Speech;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use terminal::{News, Terminal};
use tiny_skia::{Pixmap, PixmapMut, PixmapPaint, Transform};
use tray::Tray;
use undo::{Copying, Kept, Undo};
use welcome::{Answers, Step, Welcome};

const ROBOT_SCALE: f32 = 0.8;
/// The robot's head and body, which can be grabbed to drag it.
const ROBOT_BODY: Touch = Touch::Only(66, 24, 132, 302);
/// All there is to grab while the box is in the head.
const ROBOT_HEAD: Touch = Touch::Only(74, 24, 116, 130);
const PICTURE_WIDTH: f32 = 1536.0;
const CHAT_KEPT_FOR: Duration = Duration::from_secs(30 * 60);
/// A mouse that moves less than this while it is pressed clicks, and drags nothing.
const LONGEST_CLICK: f32 = 5.0;
/// Keys held shorter than this were tapped.
const SHORTEST_HOLD: Duration = Duration::from_millis(400);
const ALWAYS_LISTENS: &str = "always-listening";
/// Each one is a whole AI program, using memory and the subscription.
const MOST_AT_ONCE: usize = 4;
/// Comes before what was said by voice. The instructions tell the AI what it means.
const SAID_ALOUD: &str = "[Said aloud]\n\n";
const MOST_LISTED: usize = 5;
const SCROLL_FIRST: &str = "Scroll to the end of it first, then say yes.";
const MOST_RECENT: usize = 3;
/// How long the button says that it copied the answer.
const COPIED_FOR: Duration = Duration::from_secs(2);
const MOST_DROPPED: usize = 20;
/// A job that nobody is watching ends after this.
const LONGEST_PLANNED: Duration = Duration::from_secs(15 * 60);
/// At login the network needs a moment, and a job that was missed would start before it is there.
const SETTLING_IN: Duration = Duration::from_secs(30);
/// How long he cheers about an answer.
const HAPPY_FOR: Duration = Duration::from_secs(4);

const HELP: &str = "bendy start         run the assistant in the background
bendy type          open it to type (again to close it)
bendy selected      open it to ask about the text selected in any app
bendy talk          start listening (again to stop)
bendy talk-end      the keys were let go: after a hold, answer; after a tap, listen until it is quiet
bendy ask WORDS     ask something right away
bendy hide          put it away
bendy mode [MODE]   show or set the mode: ask, always yes, always no, away
bendy settings      open the settings
bendy wake [on|off] show or set listening for its name all the time
bendy chats [WORDS] search what was said in earlier chats
bendy remember NOTE add a note about you, read at the start of every chat
bendy forget WORDS  remove the note with these words
bendy remind WHEN WORDS
                    show a reminder. WHEN is: in 20 minutes, 17:00, tomorrow 09:00, every weekday 08:00 ...
bendy plan [--chrome] [--file PATH] WHEN WORDS
                    do something by itself at that time. It may only look things up, and read
                    pages in your Chrome or the named files if you say so here
bendy plans         list the reminders and planned jobs
bendy cancel WHICH  take one off the list, by its number or words
bendy look          save a picture of the screen it is on
bendy point X Y     point at a spot in that picture";

pub enum Event {
    Ai(u64, Reply),
    Order(Order, mpsc::Sender<String>),
    BarIconClicked,
    SettingsChosenInBar,
    DesktopIsLight(bool),
    /// The assistant was called by its name, and what follows is being recorded.
    Woken,
    FirstStart,
    /// He should listen all the time, and may lack what he needs for that.
    CannotListenYet,
    TalkEnded,
    Heard(Option<String>),
    /// These words were heard while he speaks. The number is that of the check.
    TalksOverHim(u64, String),
    /// Only his words were understood, but somebody is much louder than he is.
    TalksLouder,
    /// How loud the user spoke in the last moment, while the microphone is open for them.
    Loudness(f32),
    /// This speech is over.
    SaidAll(u64),
    CannotHear(String),
    Pasted(String),
    Selected(Option<String>),
    Dropped(Vec<PathBuf>),
    /// The files this question is about to change have been copied.
    Kept(u64, Box<(Arc<Copying>, Kept)>),
    /// The names are of what could not be put back.
    Undone(u64, Box<(Undo, Vec<String>)>),
    Download(u64, Progress),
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
    is_click: bool,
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
    /// Stays until the robot's new window shows something.
    old_robot_panel: Option<Panel>,
    /// The box got a new window, which covers the robot's hand.
    robot_is_under_card: bool,
    flight: Option<Flight>,
    terminal: Option<Terminal>,
    terminals_started: u64,
    pub terminal_panel: Option<Panel>,
    pub terminal_changed: bool,
    pub mouse_in_terminal: Option<(f32, f32)>,
    /// The desktop gave the keyboard to the terminal's window, not to the box.
    pub terminal_has_keyboard: bool,
    pub mouse_is_down_in_terminal: bool,
    /// Asked while the terminal was still closing, or while files were being put back.
    held_words: Option<String>,
    robot_drawn: Instant,
    robot_is_home: bool,
    desktop_is_light: bool,
    trip: Option<Trip>,
    moved: Moved,
    robot_on_left: bool,
    drag: Option<Drag>,
    open: bool,
    /// The box is in the robot's head.
    folded: bool,
    /// The box is about to come out of the head.
    unfolding: bool,
    /// The box came out of the head by itself, so closing a note puts it back there.
    folds_again: bool,

    /// The one in the box.
    job: Job,
    /// The others: still running, or done and not looked at yet.
    parked: Vec<Job>,
    jobs_started: u64,
    plans: Plans,
    started: Instant,
    ais_started: u64,
    /// The box shows only what got done while it was closed.
    notice: bool,
    mode: Mode,
    /// The names, and the mode to start with next time.
    settings: Settings,
    is_set_up: bool,
    /// The questions of the first start, while they are on the card.
    welcome: Option<Welcome>,
    settings_screen: Option<SettingsScreen>,
    /// What undo will do, while the card asks whether to do it.
    undoing: Option<Vec<Line>>,
    /// The card about what he needs to hear and to speak is on.
    offers_download: bool,
    /// The list of old chats covers the one in the box.
    shows_old_chats: bool,
    old_chats: Rc<Vec<Old>>,
    /// The few that an empty box offers.
    recent_chats: Rc<Vec<Old>>,
    copied_at: Option<Instant>,
    /// When the button in the field got another meaning.
    field_button_since: Instant,
    tray: Tray,
    download: Option<Download>,
    downloads_started: u64,
    /// Why it ended too early. Empty if the connection broke.
    download_failed: Option<String>,
    shown_since: Instant,
    drops: Option<Drops>,
    pub dropping: bool,

    ears: Ears,
    /// What he is saying, or said last.
    speech: Option<Speech>,
    speeches_started: u64,
    /// The user does not want to hear the rest of this answer.
    is_hushed: bool,
    conversation: Option<Conversation>,
    /// Listens until the user is quiet, not until they let go of the keys.
    hands_free: bool,
    /// By his name, not with the keys.
    was_called: bool,
    talk_began: Instant,
    always_listens: bool,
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
    WaylandSource::new(conn, queue)
        .insert(handle.clone())
        .map_err(|e| e.to_string())?;
    let (events, inbox) = channel::channel();
    handle
        .insert_source(inbox, |event, (), app: &mut App| {
            if let channel::Event::Msg(event) = event {
                app.happened(event);
            }
        })
        .map_err(|e| e.to_string())?;
    remote::listen(events.clone())?;
    let tray = tray::show_icon(events.clone());
    daylight::watch(events.clone());

    let ears = Ears::new(remote::folder(), events.clone());
    let now = Instant::now();
    undo::forget_old_copies(&chat_folder());
    let saved = Settings::saved();
    let is_set_up = saved.is_some();
    let settings = saved.unwrap_or_default();
    let earlier = chats::unfinished(&chat_folder(), CHAT_KEPT_FOR);
    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        screen: Screen::new(&globals, &qh)?,
        mouse_watch: MouseWatch::new(&globals, &qh),
        drops: Drops::new(&globals, &qh),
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
        old_robot_panel: None,
        robot_is_under_card: false,
        flight: None,
        terminal: None,
        terminals_started: 0,
        terminal_panel: None,
        terminal_changed: false,
        mouse_in_terminal: None,
        terminal_has_keyboard: false,
        mouse_is_down_in_terminal: false,
        held_words: None,
        robot_drawn: now,
        robot_is_home: true,
        desktop_is_light: false,
        trip: None,
        moved: Moved::remembered(&chat_folder()),
        robot_on_left: false,
        drag: None,
        open: false,
        folded: false,
        unfolding: false,
        folds_again: false,
        job: Job::new(0),
        parked: vec![],
        jobs_started: 0,
        ais_started: 0,
        notice: false,
        mode: settings.mode,
        settings,
        is_set_up,
        plans: Plans::load(&chat_folder()),
        started: now,
        welcome: None,
        settings_screen: None,
        undoing: None,
        offers_download: false,
        shows_old_chats: false,
        old_chats: Rc::default(),
        recent_chats: Rc::default(),
        copied_at: None,
        field_button_since: now,
        tray,
        download: None,
        downloads_started: 0,
        download_failed: None,
        shown_since: now,
        dropping: false,
        ears,
        speech: None,
        speeches_started: 0,
        is_hushed: false,
        conversation: None,
        hands_free: false,
        was_called: false,
        talk_began: now,
        always_listens: false,
        look: None,
        picture: None,
    };
    app.use_colors();
    if let Some(earlier) = earlier {
        app.job.chat = Some(earlier.chat);
        app.job.last_used = now.checked_sub(earlier.age).unwrap_or(now);
        app.job.show_talk(earlier.talk);
    }
    if chat_folder().join(ALWAYS_LISTENS).exists() {
        app.job.problem = app.listen_always(true).err();
        let _ = app.events.send(Event::CannotListenYet);
    }
    if !is_set_up {
        let _ = app.events.send(Event::FirstStart);
    }
    loop {
        event_loop
            .dispatch(app.next_check(), &mut app)
            .map_err(|e| e.to_string())?;
        app.tick();
    }
}

/// Has what the program needs to hear and to speak.
fn data_folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share");
    data.unwrap_or_else(home).join("bendy")
}

fn chat_folder() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state");
    state.unwrap_or_else(home).join("bendy")
}

/// The way file managers write it: 1 GB is 1000 MB.
fn size_in_words(bytes: u64) -> String {
    let in_units = |unit: f64| (bytes as f64 / unit).max(0.1);
    match bytes {
        999_500_000.. => match in_units(1e9) {
            few if few < 9.95 => format!("{few:.1} GB"),
            many => format!("{many:.0} GB"),
        },
        999_500.. => format!("{:.0} MB", in_units(1e6)),
        _ => format!("{:.0} kB", in_units(1e3).ceil()),
    }
}

fn robot_size() -> (u32, u32) {
    (
        (robot::WIDTH * ROBOT_SCALE).ceil() as u32,
        (robot::HEIGHT * ROBOT_SCALE).ceil() as u32,
    )
}

/// Where the robot's window goes so that its fingertip lands just under the spot.
fn place_beside(target: (f32, f32), screen_width: f32) -> (Spot, bool) {
    let (width, _) = robot_size();
    let (tip_x, tip_y) = (
        robot::FINGERTIP.0 * ROBOT_SCALE,
        robot::FINGERTIP.1 * ROBOT_SCALE,
    );
    let facing_right = target.0 + width as f32 > screen_width;
    let tip_x = if facing_right {
        width as f32 - tip_x
    } else {
        tip_x
    };
    let spot = Spot {
        anchor: Anchor::TOP | Anchor::LEFT,
        margin: (
            (target.1 - tip_y + 4.0) as i32,
            0,
            0,
            (target.0 - tip_x) as i32,
        ),
    };
    (spot, facing_right)
}

impl App {
    fn next_check(&self) -> Duration {
        let waiting = [
            self.look
                .as_ref()
                .filter(|look| !look.taking)
                .map(|_| Duration::from_millis(15)),
            self.robot_panel
                .is_some()
                .then_some(Duration::from_millis(100)),
            self.robot_is_due_in(),
            self.terminal
                .as_ref()
                .filter(|terminal| terminal.has_words_to_pass_on())
                .map(|_| Duration::from_millis(50)),
            self.copied_at
                .map(|at| COPIED_FOR.saturating_sub(at.elapsed())),
            // A little later than due, or it would wake just before.
            self.plans
                .next_in(Timestamp::now())
                .map(|next| next + Duration::from_millis(5)),
        ];
        waiting
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(Duration::from_secs(60))
    }

    fn tick(&mut self) {
        self.do_what_is_due();
        self.end_what_takes_too_long();
        self.ask_waiting_questions();
        self.check_terminal();
        self.take_picture_when_hidden();
        self.travel_when_down();
        if !self.open && self.robot.is_hidden() && self.trip.is_none() {
            self.robot_panel = None;
        }
        self.watch_mouse();
        let idle = matches!(self.job.phase, Phase::Idle) && !self.open && self.terminal.is_none();
        let idle = idle && self.mode != Mode::Away;
        if idle
            && (self.job.ai.is_some() || self.job.chat.is_some())
            && self.job.attached.is_empty()
            && self.job.last_used.elapsed() > CHAT_KEPT_FOR
        {
            self.forget_chat();
        }
        if self.mode != Mode::Away {
            let is_notice = self.notice;
            let is_old = |job: &Job| {
                let is_needed = job.unseen && (is_notice || job.waits_for_user);
                let is_done = !job.is_busy() && !is_needed && !job.has_something_unsent();
                is_done && job.last_used.elapsed() > CHAT_KEPT_FOR
            };
            while let Some(at) = self.parked.iter().position(is_old) {
                self.parked.remove(at).delete_backup();
            }
        }
        if self.shows_jobs() {
            self.job.unseen = false;
        }
        self.copied_at.take_if(|at| at.elapsed() >= COPIED_FOR);
        self.tray.tell(self.news_for_tray());
        self.refresh_card();
        if self.robot_is_due_in().is_some() {
            self.draw_robot();
        }
    }

    fn news_for_tray(&self) -> tray::News {
        let mut jobs = self.parked.iter().chain([&self.job]);
        if jobs.clone().any(|job| job.asking().is_some()) {
            tray::News::NeedsYou
        } else if jobs.any(Job::is_busy) || self.terminal.as_ref().is_some_and(Terminal::is_working)
        {
            tray::News::Working
        } else {
            tray::News::Nothing
        }
    }

    fn rules(&self) -> Rules {
        Rules {
            mode: self.mode,
            copies: self
                .settings
                .backs_up
                .then(|| chat_folder().join(undo::FOLDER)),
            events: self.events.clone(),
        }
    }

    fn ask_waiting_questions(&mut self) {
        let has_waiting =
            |job: &mut Job| matches!(job.phase, Phase::Working) && !job.waiting.is_empty();
        // Letting go of a sender wakes the main loop, so taking one on every round would keep it awake for ever.
        if self.every_job().any(has_waiting) {
            let rules = self.rules();
            let told: Vec<(u64, Told)> = self
                .every_job()
                .filter_map(|job| has_waiting(job).then(|| (job.number, job.next_question(&rules))))
                .collect();
            for (number, told) in told {
                self.was_told(number, told);
            }
        }
        let box_is_free = self.notice || self.folded || (!self.open && self.robot_panel.is_none());
        if box_is_free && self.terminal.is_none() && self.mode != Mode::Away {
            let unseen = self
                .parked
                .iter()
                .find(|job| job.unseen && job.asking().is_some());
            if let Some(number) = unseen.map(|job| job.number) {
                self.bring(number);
                self.show_question();
            }
        }
    }

    fn happened(&mut self, event: Event) {
        match event {
            Event::Order(order, reply) => self.obey(order, reply),
            Event::BarIconClicked if self.is_in_use() => self.close(),
            Event::BarIconClicked => self.open_to_type(),
            Event::SettingsChosenInBar => self.open_settings(Page::General),
            Event::DesktopIsLight(is_light) => {
                self.desktop_is_light = is_light;
                self.use_colors();
            }
            Event::FirstStart => {
                self.open_to_type();
                self.begin_welcome();
            }
            Event::CannotListenYet => self.offer_download_if_wanted(),
            Event::Download(number, news) => self.download_says(number, news),
            Event::Woken => self.woken(),
            Event::TalkEnded => {
                if matches!(self.job.phase, Phase::Listening) {
                    self.job.phase = Phase::Hearing;
                }
            }
            Event::CannotHear(problem) => self.cannot_hear(problem),
            Event::Ai(number, reply) => self.ai_says(number, reply),
            Event::Heard(words) => self.heard(words),
            Event::TalksOverHim(check, words) => self.talks_over_him(check, &words),
            Event::TalksLouder => self.was_interrupted(),
            Event::Loudness(loudness) => {
                self.card_changed |= self.is_hearing() && self.card.heard(loudness);
            }
            Event::SaidAll(number) => self.said_all(number),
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
            Event::Selected(text) => self.selected(text.as_deref().and_then(Attached::text)),
            Event::Dropped(files) => self.dropped(files),
            Event::Kept(number, kept) => {
                let rules = self.rules();
                let job = self.every_job().find(|job| job.number == number);
                if let Some(told) = job.map(|job| job.was_kept(*kept, &rules)) {
                    self.was_told(number, told);
                }
            }
            Event::Undone(number, done) => self.undone(number, *done),
            Event::Pictured(picture) => self.pictured(picture),
            Event::TerminalSaid(number) => {
                if let Some(terminal) = self
                    .terminal
                    .as_mut()
                    .filter(|terminal| terminal.number == number)
                {
                    terminal.read();
                    self.terminal_changed = true;
                }
            }
            Event::TerminalEnded(number) => {
                if let Some(terminal) = self
                    .terminal
                    .as_mut()
                    .filter(|terminal| terminal.number == number)
                {
                    terminal.read();
                    terminal.ended = true;
                }
            }
        }
    }

    fn obey(&mut self, order: Order, reply: mpsc::Sender<String>) {
        match order {
            Order::Type if self.is_in_use() && self.card.has_keyboard => self.close(),
            Order::Type => self.open_to_type(),
            Order::Selected => {
                let events = self.events.clone();
                std::thread::spawn(move || events.send(Event::Selected(voice::selected_text())));
            }
            Order::Talk => self.listen(),
            Order::TalkEnd => self.keys_let_go(),
            Order::Hide => self.close(),
            Order::Settings => self.open_settings(Page::General),
            Order::Mode(mode) => {
                if let Some(mode) = mode {
                    self.use_mode(mode);
                }
                let _ = reply.send(self.mode.name().to_owned());
            }
            Order::Wake(wanted) => {
                let done = wanted.map_or(Ok(()), |wanted| self.listen_always(wanted));
                let [hey, okay] = name::calls(&self.settings.assistant);
                let state = if self.always_listens && !hearing::is_installed() {
                    "On, but I cannot hear yet. Open the settings to download what I need for that."
                        .into()
                } else if self.always_listens {
                    format!("Listening for \"{hey}\" and \"{okay}\"")
                } else {
                    "Off".into()
                };
                let _ = reply.send(done.err().unwrap_or(state));
            }
            Order::Remind(text) => self.plan(Kind::Reminder, &text, &reply),
            Order::Plan(access, text) => self.plan(Kind::Job(access), &text, &reply),
            Order::Plans => {
                let _ = reply.send(self.plans.list(&ZonedDateTime::now()));
            }
            Order::Cancel(which) => {
                let done = self.plans.cancel(&which, &ZonedDateTime::now());
                let _ = reply.send(done.unwrap_or_else(|problem| problem));
            }
            Order::Point(..) if self.mode == Mode::Away => {
                let _ = reply.send("The user is away, so there is nobody to show this to.".into());
            }
            Order::Ask(words) => {
                self.leave_screens();
                self.notice = false;
                let needs_own_chat = self.job.is_busy() && self.terminal.is_none();
                let has_place = !needs_own_chat || self.start_another();
                self.show(false);
                if has_place {
                    self.submit(&words);
                }
            }
            Order::Point(x, y) => {
                let _ = reply.send(self.point_at(x, y));
            }
            Order::Look => {
                if self.look.is_none() {
                    self.look = Some(Look {
                        reply,
                        hidden_since: Instant::now(),
                        taking: false,
                    });
                    self.land();
                    self.draw_card();
                    self.draw_terminal();
                    self.draw_robot();
                }
            }
        }
    }

    fn show(&mut self, with_keyboard: bool) {
        self.show_on(with_keyboard, None);
    }

    fn show_on(&mut self, with_keyboard: bool, output: Option<WlOutput>) {
        let is_old = self.job.last_used.elapsed() > CHAT_KEPT_FOR && self.mode != Mode::Away;
        if !self.open && matches!(self.job.phase, Phase::Idle) && is_old && self.terminal.is_none()
        {
            self.forget_chat();
        }
        self.job.last_used = Instant::now();
        if !self.open {
            self.list_old_chats();
        }
        self.open = true;
        self.robot.up = true;
        let was_folded = std::mem::take(&mut self.folded);
        self.folds_again = !with_keyboard && (self.folds_again || was_folded);
        if !self.notice {
            self.wake_ai();
        }
        self.fill_card();
        if self.card_panel.is_none() || (with_keyboard && !self.card.has_keyboard) {
            self.open_card(with_keyboard, output);
        } else if let Some(panel) = self.card_panel.as_ref().filter(|_| was_folded) {
            panel.touch(&self.screen, &Touch::Everywhere);
            panel.share_keyboard();
        }
        if was_folded {
            self.flight = None;
            self.unfolding = true;
            if let Some(robot) = &self.robot_panel {
                robot.share_keyboard();
            }
            self.resize_robot_touch();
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
        let spot = output.as_ref().map_or(place::USUAL_CARD_SPOT, |output| {
            self.moved
                .card(self.output_size(output), self.stack(height as f32))
        });
        let touch = if self.folded {
            Touch::Nowhere
        } else {
            Touch::Everywhere
        };
        self.card_panel = None;
        self.card_panel = Panel::open(
            &self.screen,
            &self.qh,
            output.as_ref(),
            size,
            &spot,
            keyboard,
            &touch,
        );
        self.robot_is_under_card = self.robot_panel.is_some();
    }

    fn card_spot(&self, height: f32) -> Spot {
        let output = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.as_ref());
        output.map_or(place::USUAL_CARD_SPOT, |output| {
            self.moved
                .card(self.output_size(output), self.stack(height))
        })
    }

    pub fn grab(&mut self, at: (f32, f32), what: Grabbed) {
        let Some((panel, output)) = self
            .card_panel
            .as_ref()
            .and_then(|panel| Some((panel, panel.output.clone()?)))
        else {
            return;
        };
        let screen = self.screen_area(&output);
        let card = screen.global(
            self.moved
                .card_corner(screen.size, self.stack(panel.height())),
        );
        let window = match what {
            Grabbed::Card => (card.0, card.1 - panel.height()),
            Grabbed::Robot => {
                let (_, _, bottom, left) = self.home_spot(&output).margin;
                let foot = screen.global((left as f32, bottom as f32));
                (foot.0, foot.1 - robot_size().1 as f32)
            }
        };
        let robot_was_on_left = self.robot_on_left;
        self.drag = Some(Drag {
            what,
            card,
            window,
            grabbed_at: at,
            robot_was_on_left,
            is_click: true,
            held: None,
        });
    }

    /// `at` is counted from where the window was when it was grabbed.
    pub fn drag(&mut self, at: (f32, f32)) {
        let Some(drag) = &mut self.drag else { return };
        drag.is_click &= (at.0 - drag.grabbed_at.0).hypot(at.1 - drag.grabbed_at.1) < LONGEST_CLICK;
        if drag.is_click {
            return;
        }
        let mouse = (drag.window.0 + at.0, drag.window.1 + at.1);
        let mut card = (
            drag.card.0 + at.0 - drag.grabbed_at.0,
            drag.card.1 + at.1 - drag.grabbed_at.1,
        );
        let what = drag.what;
        let was_on_left = drag.robot_was_on_left;
        let Some(output) = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone())
        else {
            return;
        };

        let under_mouse = self
            .outputs
            .outputs()
            .find(|output| self.screen_area(output).holds(mouse));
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
        self.flight = None;
        let old_card = self.card_panel.take();
        let old_robot = if self.robot_is_home {
            self.robot_panel.take()
        } else {
            None
        };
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
            self.place_robot(Some(output), &spot, &self.robot_touch());
        }
    }

    pub fn let_go(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        if drag.is_click {
            if self.folded && drag.what == Grabbed::Robot {
                let output = self
                    .card_panel
                    .as_ref()
                    .and_then(|panel| panel.output.clone());
                self.show_on(true, output);
            }
            return;
        }
        self.moved.remember(&chat_folder());
        let Some(output) = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone())
        else {
            return;
        };
        self.fit_terminal(&output);
        let on_left = self.best_side(&output);
        if on_left != self.robot_on_left && self.robot_is_home {
            self.robot_on_left = on_left;
            self.robot_is_home = false;
            self.go_home();
        }
    }

    fn best_side(&self, output: &WlOutput) -> bool {
        self.moved
            .robot_goes_left(self.output_size(output), robot_size(), self.robot_on_left)
    }

    fn screen_area(&self, output: &WlOutput) -> ScreenArea {
        let corner = self
            .outputs
            .info(output)
            .and_then(|info| info.logical_position)
            .unwrap_or_default();
        ScreenArea {
            corner: (corner.0 as f32, corner.1 as f32),
            size: self.output_size(output),
        }
    }

    fn open_to_type(&mut self) {
        self.leave_settings();
        self.make_way();
        self.send_keys_to_terminal(false);
        self.show(true);
        let has_nothing_else =
            self.job.is_blank() && self.terminal.is_none() && self.parked.is_empty();
        if !self.is_set_up && self.welcome.is_none() && has_nothing_else {
            self.begin_welcome();
        }
    }

    /// Back to where the box was before it came out by itself.
    fn put_away(&mut self) {
        if self.folds_again {
            self.fold()
        } else {
            self.close()
        }
    }

    /// The user is done with what the box showed, so its copies for undo go. What is done but not seen keeps them.
    pub fn close(&mut self) {
        if self.notice {
            self.news_was_seen();
        }
        let has_shown_jobs = self.shows_jobs();
        if has_shown_jobs {
            self.job.unseen = false;
            self.forget_reminders(usize::MAX);
        }
        let may_tell = self.is_in_use() && !has_shown_jobs && self.terminal.is_none();
        for job in self.every_job() {
            if !job.is_busy() && !job.unseen {
                job.delete_backup();
            }
        }
        self.hide();
        let has_news = self
            .finished_unseen()
            .iter()
            .any(|job| job.is_reminder() || self.mode != Mode::Away);
        if may_tell && has_news {
            self.show_news();
        }
    }

    fn hide(&mut self) {
        self.end_conversation();
        self.leave_settings();
        self.stop_hearing();
        self.hush();
        self.open = false;
        (self.folded, self.unfolding, self.folds_again) = (false, false, false);
        self.flight = None;
        self.notice = false;
        self.dropping = false;
        self.leave_cards();
        self.card_panel = None;
        self.remove_terminal_panel();
        self.card.terminal_has_keys = false;
        self.drag = None;
        self.card.has_keyboard = false;
        self.card.mouse_moved(None);
        self.robot.up = false;
        self.trip = None;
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
        let covers_robot = std::mem::take(&mut self.robot_is_under_card);
        let elsewhere = self
            .robot_panel
            .as_ref()
            .is_some_and(|panel| panel.output.as_ref() != Some(output));
        if self.robot_panel.is_none() || (elsewhere && self.robot_is_home) {
            self.open_robot(output.clone());
        } else if covers_robot && self.robot_is_home && self.drag.is_none() {
            self.put_robot_on_top(output);
        }
    }

    fn put_robot_on_top(&mut self, output: &WlOutput) {
        self.old_robot_panel = self.robot_panel.take();
        self.place_robot(
            Some(output.clone()),
            &self.home_spot(output),
            &self.robot_touch(),
        );
        if let (Some(new), Some(old)) = (&mut self.robot_panel, &self.old_robot_panel) {
            new.scale = old.scale;
        }
    }

    fn home_spot(&self, output: &WlOutput) -> Spot {
        self.moved
            .robot(self.output_size(output), robot_size(), self.robot_on_left)
    }

    fn output_size(&self, output: &WlOutput) -> (f32, f32) {
        let size = self
            .outputs
            .info(output)
            .and_then(|info| info.logical_size)
            .unwrap_or((1920, 1080));
        (size.0 as f32, size.1 as f32)
    }

    /// Asks for the mouse only while the robot is there to look at it.
    fn watch_mouse(&mut self) {
        let Some(watch) = &mut self.mouse_watch else {
            return;
        };
        match self.pointer.as_ref().filter(|_| self.robot_panel.is_some()) {
            Some(pointer) => watch.watch(self.outputs.outputs().collect(), pointer, &self.qh),
            None => watch.stop(),
        }
    }

    pub fn mouse_is_on(&mut self, output: &WlOutput, pixel: (f32, f32)) {
        let area = self.screen_area(output);
        let Some(info) = self.outputs.info(output) else {
            return;
        };
        let Some(mode) = info.modes.iter().find(|mode| mode.current) else {
            return;
        };
        let scale = mouse::pixels_per_unit(mode.dimensions, info.transform, area.size.0);
        self.mouse = Some((
            area.corner.0 + pixel.0 / scale,
            area.corner.1 + pixel.1 / scale,
        ));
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
        let face = (
            corner.0 + robot::FACE.0 * ROBOT_SCALE,
            corner.1 + robot::FACE.1 * ROBOT_SCALE,
        );
        Some(mouse::direction(face, self.mouse?))
    }

    fn open_robot(&mut self, output: WlOutput) {
        self.robot_on_left = self.best_side(&output);
        let spot = self.home_spot(&output);
        self.robot.come_back();
        self.robot.facing_right = self.robot_on_left;
        self.robot_is_home = true;
        self.place_robot(Some(output), &spot, &self.robot_touch());
    }

    fn robot_touch(&self) -> Touch {
        if self.folded { ROBOT_HEAD } else { ROBOT_BODY }
    }

    fn resize_robot_touch(&self) {
        if let Some(robot) = self.robot_panel.as_ref().filter(|_| self.robot_is_home) {
            robot.touch(&self.screen, &self.robot_touch());
        }
    }

    fn place_robot(&mut self, output: Option<WlOutput>, spot: &Spot, touch: &Touch) {
        let nobody = KeyboardInteractivity::None;
        self.robot_drawn = Instant::now();
        self.robot_is_under_card = false;
        self.robot_panel = Panel::open(
            &self.screen,
            &self.qh,
            output.as_ref(),
            robot_size(),
            spot,
            nobody,
            touch,
        );
    }

    fn point_at(&mut self, x: f32, y: f32) -> String {
        let Some(picture) = self.picture.clone() else {
            return "Take a picture first: bendy look".into();
        };
        if !(0.0..=picture.size.0 as f32).contains(&x)
            || !(0.0..=picture.size.1 as f32).contains(&y)
        {
            return format!(
                "That spot is outside the picture, which is {} by {}.",
                picture.size.0, picture.size.1
            );
        }
        if !self.open {
            self.show(false);
        }
        let target = (x / picture.pixels_per_unit, y / picture.pixels_per_unit);
        let width = picture
            .output
            .as_ref()
            .map_or(1920.0, |output| self.output_size(output).0);
        let (spot, facing_right) = place_beside(target, width);
        self.trip = Some(Trip {
            output: picture.output,
            spot,
            pointing: true,
            facing_right,
        });
        "Pointing at it now.".into()
    }

    fn go_home(&mut self) {
        self.trip = None;
        if self.robot_is_home {
            return;
        }
        let output = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone());
        if let Some(output) = output {
            let spot = self.home_spot(&output);
            self.trip = Some(Trip {
                output: Some(output),
                spot,
                pointing: false,
                facing_right: self.robot_on_left,
            });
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
        let same_screen = self
            .robot_panel
            .as_ref()
            .is_some_and(|panel| panel.output == trip.output);
        let touch = if trip.pointing {
            Touch::Nowhere
        } else {
            self.robot_touch()
        };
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
        let on_card = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone());
        let output = on_card.or(self
            .robot_panel
            .as_ref()
            .and_then(|panel| panel.output.clone()));
        let output = output.or_else(|| self.outputs.outputs().next());
        let name = output
            .as_ref()
            .and_then(|o| self.outputs.info(o))
            .and_then(|info| info.name);
        let (width, height) = output
            .as_ref()
            .map_or((1920.0, 1080.0), |o| self.output_size(o));
        let pixels_per_unit = (PICTURE_WIDTH / width.max(height)).min(1.0);
        let pixels = |units: f32| (units * pixels_per_unit).round().max(1.0) as u32;
        let size = (pixels(width), pixels(height));
        let events = self.events.clone();
        std::thread::spawn(move || {
            let path = remote::folder().join("screen.png");
            let taken = look::take(name.as_deref(), size, &path);
            if let Err(problem) = &taken {
                eprintln!("No picture of the screen: {problem}");
            }
            let picture = taken.is_ok().then_some(Picture {
                path,
                pixels_per_unit,
                size,
                output,
            });
            let _ = events.send(Event::Pictured(picture));
        });
    }

    fn pictured(&mut self, picture: Option<Picture>) {
        let Some(look) = self.look.take() else { return };
        let answer = match &picture {
            Some(p) => format!(
                "{} is a picture of the screen, {} by {} pixels.",
                p.path.display(),
                p.size.0,
                p.size.1
            ),
            None => "The picture could not be taken.".into(),
        };
        self.picture = picture.or(self.picture.take());
        let _ = look.reply.send(answer);
        self.draw_card();
        self.draw_terminal();
        self.draw_robot();
    }

    fn wake_ai(&mut self) {
        if self.job.ai.is_none() && self.terminal.is_none() {
            let chat = self.job.chat.clone();
            let (ai, earlier) = Ai::to_carry_on(chat.as_deref(), self.settings.ai);
            self.job.ai = self.new_ai_or_problem(ai, earlier);
        }
    }

    fn new_ai_or_problem(&mut self, ai: Ai, earlier: Option<&str>) -> Option<Box<dyn RunningAi>> {
        let started = self.new_ai(ai, earlier, false);
        started
            .map_err(|problem| self.job.problem = Some(problem))
            .ok()
    }

    fn new_ai(
        &mut self,
        ai: Ai,
        earlier_chat: Option<&str>,
        unattended: bool,
    ) -> Result<Box<dyn RunningAi>, String> {
        self.ais_started += 1;
        let setup = Setup {
            number: self.ais_started,
            home: &chat_folder(),
            pictures: &remote::folder(),
            settings: &self.settings,
            earlier_chat,
            unattended,
            events: self.events.clone(),
        };
        let started: std::io::Result<Box<dyn RunningAi>> = match ai {
            Ai::Claude => Claude::start(setup).map(|ai| Box::new(ai) as _),
            _ => Acp::start(ai, setup).map(|ai| Box::new(ai) as _),
        };
        started.map_err(|error| {
            eprintln!("Could not start {}: {error}", ai.program());
            let why = if error.kind() == std::io::ErrorKind::NotFound {
                "It does not seem to be installed."
            } else {
                "The system did not let me."
            };
            format!("I could not start the program {}. {why}", ai.program())
        })
    }

    // ---- several jobs at once

    fn every_job(&mut self) -> impl Iterator<Item = &mut Job> {
        std::iter::once(&mut self.job).chain(&mut self.parked)
    }

    /// The box is there, with more than a note that something is done.
    /// Whether the user sees the chat and the list of others, and not something that stands in their place.
    fn shows_jobs(&self) -> bool {
        self.is_in_use()
            && self.welcome.is_none()
            && self.settings_screen.is_none()
            && self.undoing.is_none()
            && !self.offers_download
            && !self.shows_old_chats
    }

    fn is_in_use(&self) -> bool {
        self.open && !self.notice && !self.folded
    }

    /// Puts the box into the robot's head. Its window stays, empty, so that the head can still be dragged.
    fn fold(&mut self) {
        self.end_conversation();
        self.stop_hearing();
        self.card.mouse_moved(None);
        self.fly(Way::IntoHead);
        self.leave_cards();
        (self.folded, self.unfolding, self.folds_again, self.notice) = (true, false, false, false);
        self.remove_terminal_panel();
        self.card.terminal_has_keys = false;
        self.card.has_keyboard = false;
        if let Some(panel) = &self.card_panel {
            panel.step_aside(&self.screen);
        }
        if let Some(robot) = &self.robot_panel {
            robot.refuse_keyboard();
        }
        self.resize_robot_touch();
        self.go_home();
        if self.flight.is_none() {
            self.draw_card();
        }
    }

    fn fly(&mut self, way: Way) {
        self.flight = None;
        let robot = self
            .robot_panel
            .as_ref()
            .filter(|_| self.robot_is_home && self.robot.up);
        let (Some(robot), Some(card)) = (robot, &self.card_panel) else {
            return;
        };
        let Some(output) = card
            .output
            .clone()
            .filter(|output| robot.output.as_ref() == Some(output))
        else {
            return;
        };
        let (screen, scale, width) = (self.output_size(&output), card.scale, card::WIDTH);
        let (corner, face) = (robot.corner_on(screen), self.robot.face());
        let head = (
            corner.0 + face.0 * ROBOT_SCALE,
            corner.1 + face.1 * ROBOT_SCALE,
        );

        let card_height = self.card.lay_out(scale) as f32;
        let height = self.stack(card_height);
        let (left, bottom) = self.moved.card_corner(screen, height);
        let in_pixels = |length: f32| (length * scale).round() as u32;
        let Some(mut picture) = Pixmap::new(in_pixels(width), in_pixels(height)) else {
            return;
        };
        let mut add = |top: f32, height: f32, draw: &mut dyn FnMut(&mut PixmapMut)| {
            if let Some(mut part) = Pixmap::new(in_pixels(width), in_pixels(height)) {
                draw(&mut part.as_mut());
                let paint = PixmapPaint::default();
                picture.draw_pixmap(
                    0,
                    in_pixels(top) as i32,
                    part.as_ref(),
                    &paint,
                    Transform::identity(),
                    None,
                );
            }
        };
        add(height - card_height, card_height, &mut |canvas| {
            self.card.draw(canvas)
        });
        if let (Some(panel), Some(terminal)) = (&self.terminal_panel, &mut self.terminal) {
            add(0.0, panel.height(), &mut |canvas| {
                terminal.draw(canvas, &mut self.card.writer, false)
            });
        }
        let corner = (left.round(), screen.1 - bottom.round() - height);
        let route = Route {
            corner,
            size: (width, height),
            head,
            way,
        };
        self.flight = Flight::open(&self.screen, &self.qh, &output, picture, route, scale);
    }

    pub fn draw_flight(&mut self) {
        let Some(flight) = self
            .flight
            .as_mut()
            .filter(|flight| flight.panel.configured)
        else {
            return;
        };
        if flight.is_over() {
            return self.land();
        }
        let is_first = !flight.has_begun();
        flight.draw(&self.qh);
        if is_first {
            self.draw_card();
        }
    }

    /// Ends the flight. The box takes over from its picture without a gap.
    pub fn land(&mut self) {
        let Some(flight) = self.flight.take() else {
            return;
        };
        self.draw_card();
        if flight.way == Way::OutOfHead
            && let Some(output) = &flight.panel.output
        {
            self.show_terminal(output);
        }
    }

    fn card_is_in_head(&self) -> bool {
        let flying = self
            .flight
            .as_ref()
            .map(|flight| flight.way == Way::OutOfHead || flight.has_begun());
        self.unfolding || flying.unwrap_or(self.folded)
    }

    fn put_in_box(&mut self, job: Job) {
        self.end_conversation();
        self.stop_hearing();
        let mut old = std::mem::replace(&mut self.job, job);
        // Words that wait for files to be put back wait in their own chat.
        old.draft = self.held_words.take().unwrap_or_else(|| self.card.typed());
        self.card.clear_input();
        self.card.insert(&std::mem::take(&mut self.job.draft));
        self.card.forget_detail();
        self.card.scroll_to_top();
        self.leave_cards();
        self.notice = false;
        self.card_changed = true;
        self.shown_since = Instant::now();
        self.go_home();
        self.park(old);
    }

    fn park(&mut self, mut job: Job) {
        if job.is_blank() && !job.has_something_unsent() {
            return job.delete_backup();
        }
        if !job.is_busy() {
            job.ai = None;
        }
        self.parked.push(job);
        if self.parked.len() > MOST_LISTED
            && let Some(at) = self
                .parked
                .iter()
                .position(|job| !job.is_busy() && !job.unseen && !job.has_something_unsent())
        {
            self.parked.remove(at).delete_backup();
        }
    }

    /// Puts another job in the box.
    fn bring(&mut self, number: u64) {
        let Some(at) = self.parked.iter().position(|job| job.number == number) else {
            return;
        };
        if self.terminal.is_some() {
            self.job.problem = Some("Close the terminal first, then open that one.".into());
            return;
        }
        let mut job = self.parked.remove(at);
        (job.unseen, job.waits_for_user, job.last_used) = (false, false, Instant::now());
        if let Some(plan) = job.planned.as_ref().filter(|plan| plan.is_reminder) {
            self.plans.was_seen(plan.plan);
        }
        if let Phase::Asking(asking) = &mut job.phase {
            asking.is_shown_now();
        }
        self.put_in_box(job);
        self.wake_ai();
    }

    /// Empties the box for something new, while the job in it goes on. What is typed stays.
    fn start_another(&mut self) -> bool {
        if self.job.is_busy()
            && self.every_job().filter(|job| job.is_busy()).count() >= MOST_AT_ONCE
        {
            self.job.problem = Some(format!(
                "{MOST_AT_ONCE} things are running already. Stop one, or wait for one."
            ));
            return false;
        }
        let (typed, attached) = (self.card.typed(), std::mem::take(&mut self.job.attached));
        self.card.clear_input();
        self.jobs_started += 1;
        self.put_in_box(Job::new(self.jobs_started));
        self.card.insert(&typed);
        self.job.attached = attached;
        self.wake_ai();
        true
    }

    /// The user calls the assistant up: shows what got done, or an empty box if the last job is still running.
    fn make_way(&mut self) {
        if self.notice {
            self.open_finished(0);
        } else if !self.open && self.terminal.is_none() && matches!(self.job.phase, Phase::Working)
        {
            self.start_another();
        }
        self.notice = false;
    }

    /// Done while the box was closed, the latest first.
    fn finished_unseen(&self) -> Vec<&Job> {
        let mut jobs: Vec<&Job> = self
            .parked
            .iter()
            .chain([&self.job])
            .filter(|job| job.unseen && job.is_idle())
            .collect();
        jobs.sort_by_key(|job| std::cmp::Reverse(job.last_used));
        jobs
    }

    fn open_finished(&mut self, at: usize) {
        let Some(number) = self.finished_unseen().get(at).map(|job| job.number) else {
            return;
        };
        self.notice = false;
        // The note showed only the beginning of the others, so they stay until they are opened.
        for job in self.every_job() {
            job.unseen &= number != job.number;
            job.waits_for_user |= job.unseen && job.is_idle();
        }
        self.bring(number);
    }

    // ---- reminders, and jobs at a set time

    fn plan(&mut self, kind: Kind, text: &str, reply: &mpsc::Sender<String>) {
        let done = self.plans.add(kind, text, &ZonedDateTime::now());
        let _ = reply.send(done.unwrap_or_else(|problem| problem));
    }

    fn do_what_is_due(&mut self) {
        if !self.plans.has_due(Timestamp::now()) {
            return;
        }
        let now = ZonedDateTime::now();
        let mut reminders = vec![];
        loop {
            let running = self.every_job().filter(|job| job.is_busy()).count();
            let jobs_may_start = running < MOST_AT_ONCE && self.started.elapsed() > SETTLING_IN;
            let Some(due) = self.plans.take_due(&now, jobs_may_start) else {
                break;
            };
            self.jobs_started += 1;
            // What came last time and was never looked at is old news.
            self.parked.retain(|job| {
                let is_same = job.planned.as_ref().map(|plan| plan.plan) == Some(due.number);
                !is_same || job.is_busy() || !job.unseen
            });
            if due.kind == Kind::Reminder {
                self.park(Job::reminder(self.jobs_started, &due));
                reminders.push(format!("Reminder: {}", due.words));
            } else {
                self.start_planned(&due, &now);
            }
        }
        if reminders.is_empty() {
            return;
        }
        self.card_changed = true;
        // The user set these themselves, so they come up even while away.
        if !self.is_in_use() {
            self.show_news();
        }
        self.speak(&reminders.join("\n"));
    }

    /// Runs beside whatever is in the box.
    fn start_planned(&mut self, due: &Due, now: &ZonedDateTime) {
        let mut job = Job::planned(self.jobs_started, due);
        let needs_chrome = matches!(&due.kind, Kind::Job(access) if access.chrome);
        let ai = if needs_chrome {
            Ai::Claude
        } else {
            self.settings.ai
        };
        let message = format!(
            "[The user set this up earlier, for {}. It is now {}. Nobody is there to answer questions. \
            Do it and give the result, without saying how you were started.]\n\n{}",
            due.repeat.as_ref().unwrap_or(&due.time),
            now.strftime("%A %Y-%m-%d %H:%M"),
            due.words
        );
        let number = job.number;
        match self.new_ai(ai, None, true) {
            Ok(ai) => {
                job.ai = Some(ai);
                job.turns = 1;
                job.start_working("Thinking");
                job.tell_ai(|ai| ai.say(&message));
                job.sent = message;
                self.park(job);
            }
            Err(problem) => {
                job.give_up(problem);
                self.park(job);
                self.finished(number);
            }
        }
        self.card_changed = true;
    }

    fn end_what_takes_too_long(&mut self) {
        let takes_too_long = |job: &&mut Job| {
            let planned = job.planned.as_ref().filter(|_| job.is_busy());
            planned.is_some_and(|plan| plan.since.elapsed() > LONGEST_PLANNED)
        };
        let Some(job) = self.every_job().find(takes_too_long) else {
            return;
        };
        let minutes = LONGEST_PLANNED.as_secs() / 60;
        job.give_up(format!(
            "This was not done after {minutes} minutes, so I stopped it."
        ));
        let number = job.number;
        self.finished(number);
    }

    /// The user closed the note about what is done.
    fn news_was_seen(&mut self) {
        for job in self.every_job() {
            job.waits_for_user &= job.is_reminder();
        }
        self.forget_reminders(MOST_LISTED);
    }

    /// The latest ones, because a note does not show more.
    fn forget_reminders(&mut self, most: usize) {
        let shown = self.finished_unseen().into_iter().take(most);
        let seen: Vec<(u64, u64)> = shown
            .filter_map(|job| {
                let plan = job.planned.as_ref().filter(|plan| plan.is_reminder)?;
                Some((job.number, plan.plan))
            })
            .collect();
        for (number, plan) in seen {
            self.parked.retain(|job| job.number != number);
            self.plans.was_seen(plan);
        }
    }

    // ---- things that go along with a question

    fn selected(&mut self, text: Option<Attached>) {
        if text.is_some() && !self.is_in_use() && self.terminal.is_none() && !self.job.is_blank() {
            self.start_another();
        }
        self.notice = false;
        self.open_to_type();
        self.leave_screens();
        match text {
            Some(text) => {
                self.job.problem = None;
                self.job
                    .attached
                    .retain(|one| !matches!(one, Attached::Text(_)));
                self.job.attached.insert(0, text);
            }
            None => self.job.problem = Some("No text is selected.".into()),
        }
    }

    fn dropped(&mut self, files: Vec<PathBuf>) {
        self.dropping = false;
        self.card_changed = true;
        if !self.is_in_use() || !self.card.has_keyboard {
            self.open_to_type();
        }
        self.leave_screens();
        self.job.problem = files
            .is_empty()
            .then(|| "I can only take files and folders.".into());
        for file in files
            .iter()
            .filter_map(|file| file.canonicalize().ok())
            .map(Attached::File)
        {
            if self.job.attached.len() < MOST_DROPPED && !self.job.attached.contains(&file) {
                self.job.attached.push(file);
            }
        }
    }

    // ---- undo

    fn ask_to_undo(&mut self) {
        self.shown_since = Instant::now();
        self.card.forget_detail();
        if self.job.undo.has_changes() {
            self.undoing = Some(self.job.undo.plan());
        } else {
            self.job.problem = Some("There is nothing I can undo.".into());
        }
    }

    /// Large files take a while, so this goes on in the background.
    fn do_undo(&mut self) {
        self.undoing = None;
        if !self.job.undo.has_changes() {
            return;
        }
        let mut undo = std::mem::take(&mut self.job.undo);
        self.job.is_undoing = true;
        let (number, events) = (self.job.number, self.events.clone());
        std::thread::spawn(move || {
            let failed = undo.swap();
            let _ = events.send(Event::Undone(number, Box::new((undo, failed))));
        });
    }

    fn undone(&mut self, number: u64, (undo, failed): (Undo, Vec<String>)) {
        let is_open = self.open;
        let is_in_box = self.job.number == number;
        let Some(job) = self.every_job().find(|job| job.number == number) else {
            return;
        };
        let (said, for_ai) = if undo.are_undone() {
            (
                "Done. It is back to how it was.",
                "The user undid the file changes of your last request.",
            )
        } else {
            (
                "Done. The changes are made again.",
                "The user undid your file changes, then made them again.",
            )
        };
        job.problem = Some(match failed.as_slice() {
            [] => said.to_owned(),
            names => format!(
                "I could not do this for {}. The rest is done.",
                names.join(", ")
            ),
        });
        job.was_undone = Some(for_ai);
        job.is_undoing = false;
        job.undo = undo;
        if !is_open {
            job.delete_backup();
        }
        if is_in_box && let Some(words) = self.held_words.take() {
            self.submit(&words);
        }
    }

    /// Words that answer the undo question, or ask for it. False if they mean something else.
    fn is_about_undo(&mut self, words: &str) -> bool {
        match (self.undoing.is_some(), voice::yes_or_no(words)) {
            (true, Some(true)) => self.do_undo(),
            (true, Some(false)) => self.undoing = None,
            (true, None) => {
                self.undoing = None;
                return false;
            }
            (false, _)
                if undo::is_asked_for(words) && self.job.is_idle() && self.terminal.is_none() =>
            {
                self.ask_to_undo()
            }
            _ => return false,
        }
        true
    }

    fn start_new_chat(&mut self) {
        if self.job.is_busy() && self.terminal.is_none() {
            self.start_another();
            return;
        }
        self.forget_chat();
        self.go_home();
        if self
            .terminal
            .take_if(|terminal| !terminal.is_closing())
            .is_some()
        {
            self.start_terminal();
            self.show_terminal_above_box();
        }
        self.wake_ai();
    }

    /// Except for those that are in the box or in the list of jobs.
    fn list_old_chats(&mut self) {
        let mut old = chats::old_ones(&chat_folder());
        let here: Vec<String> = self
            .every_job()
            .filter_map(|job| job.chat.clone())
            .collect();
        old.retain(|old| !here.contains(&old.chat));
        self.recent_chats = Rc::new(old.iter().take(MOST_RECENT).cloned().collect());
        self.old_chats = Rc::new(old);
    }

    fn show_old_chats(&mut self) {
        self.shows_old_chats = !self.shows_old_chats;
        if self.shows_old_chats {
            self.stop_talking_and_hearing();
            self.list_old_chats();
        }
        self.card.scroll_to_top();
    }

    /// Goes on with an old chat. What is typed stays.
    fn open_old_chat(&mut self, chat: String) {
        self.stop_talking_and_hearing();
        self.leave_cards();
        if self.terminal.is_some() {
            self.job.problem = Some("Close the terminal first, then open that one.".into());
            return;
        }
        let attached = std::mem::take(&mut self.job.attached);
        if self.job.is_busy() {
            self.job.attached = attached;
            if !self.start_another() {
                return;
            }
        } else {
            self.forget_chat();
            self.go_home();
            self.job.attached = attached;
        }
        self.card.scroll_to_top();
        self.job.ai = None;
        self.job.show_talk(chats::talk(&chat_folder(), &chat));
        self.job.chat = Some(chat);
        self.wake_ai();
    }

    fn forget_chat(&mut self) {
        self.end_conversation();
        self.jobs_started += 1;
        let mut old = std::mem::replace(&mut self.job, Job::new(self.jobs_started));
        old.delete_backup();
        if old.is_undoing {
            self.held_words = None;
        }
        chats::close(&chat_folder());
        self.leave_cards();
        self.list_old_chats();
        self.picture = None;
        let _ = std::fs::remove_file(remote::folder().join("screen.png"));
    }

    fn submit(&mut self, words: &str) {
        self.submit_as(words, self.is_conversation());
    }

    /// `aloud` if the answer may be read to the user.
    fn submit_as(&mut self, words: &str, aloud: bool) {
        self.hush();
        self.job.last_used = Instant::now();
        self.go_home();
        let words = words.trim();
        if self.job.is_undoing {
            self.held_words = Some(words.to_owned());
            return;
        }
        if let Some(terminal) = &mut self.terminal {
            if terminal.is_closing() {
                self.held_words = Some(words.to_owned());
            } else {
                self.job.problem = None;
                terminal.say(&attach::message(
                    words,
                    &std::mem::take(&mut self.job.attached),
                ));
                self.bring_back_terminal();
            }
            return;
        }
        match &self.job.phase {
            Phase::Asking(asking) if asking.ask().is_some() => return self.settle(words),
            Phase::Asking(_) => {
                self.job.ask(words.to_owned());
                return self
                    .answer_question("Thinking", |ai, question| ai.refuse(question, Some(words)));
            }
            _ => {}
        }
        if !self.job.is_busy() {
            self.job.delete_backup();
        }
        let attached = std::mem::take(&mut self.job.attached);
        self.job.ask(attach::as_asked(words, &attached));
        self.job
            .given
            .extend(attached.iter().filter_map(|one| match one {
                Attached::File(path) => Some(path.clone()),
                Attached::Text(_) => None,
            }));
        self.job.waiting.clear();
        self.wake_ai();
        if self.job.turns > 0 {
            self.job.stop_working();
        }
        self.job.turns += 1;
        self.job.asked_aloud = aloud;
        self.is_hushed = false;
        self.job.rest_is_approved = false;
        self.start_working("Thinking");
        self.job.planned = None;
        let undone = self.job.was_undone.take().map(str::to_owned);
        let happened = [undone, self.job.background.take()].into_iter().flatten();
        let happened: String = happened.map(|what| format!("[{what}]\n\n")).collect();
        let aloud = if aloud && self.may_speak() {
            SAID_ALOUD
        } else {
            ""
        };
        let message = format!("{happened}{aloud}{}", attach::message(words, &attached));
        self.job.tell_ai(|ai| ai.say(&message));
        self.job.sent = message;
    }

    fn start_over_without_the_lost_chat(&mut self, number: u64) {
        chats::close(&chat_folder());
        let lost = self
            .every_job()
            .find(|job| job.number == number)
            .and_then(|job| job.chat.clone());
        let connection = self.new_ai_or_problem(
            lost.map_or(self.settings.ai, |chat| Ai::of_chat(&chat).0),
            None,
        );
        let Some(job) = self.every_job().find(|job| job.number == number) else {
            return;
        };
        (job.ai, job.chat, job.turns) = (connection, None, 0);
        job.remark = Some(
            "The AI no longer has this chat, so a new one began. It does not know what was said before."
                .into(),
        );
        if matches!(job.phase, Phase::Working) {
            job.turns = 1;
            let message = job.sent.clone();
            job.tell_ai(|ai| ai.say(&message));
        }
    }

    fn start_working(&mut self, status: &str) {
        self.job.start_working(status);
        self.card.scroll_to_top();
    }

    fn ai_says(&mut self, connection: u64, reply: Reply) {
        let rules = self.rules();
        let is_from = |job: &&mut Job| {
            job.ai
                .as_ref()
                .is_some_and(|one| one.number() == connection)
        };
        let Some(job) = self.every_job().find(is_from) else {
            return;
        };
        let number = job.number;
        let (adds, ends) = (
            matches!(reply, Reply::Words(_)),
            matches!(reply, Reply::NewMessage | Reply::Doing(_) | Reply::Asks(_)),
        );
        let is_in_box = number == self.job.number;
        if is_in_box && ends {
            self.read_answer(true);
        }
        let Some(job) = self.every_job().find(is_from) else {
            return;
        };
        let told = job.hear(reply, &rules);
        if is_in_box && adds {
            self.read_answer(false);
        }
        self.was_told(number, told);
    }

    fn was_told(&mut self, number: u64, told: Told) {
        match told {
            Told::Nothing => {}
            Told::ChatLost => self.start_over_without_the_lost_chat(number),
            Told::Finished => self.finished(number),
            Told::Asks if number == self.job.number => {
                self.show_question();
                self.ask_aloud(&told);
            }
            Told::Asks => {
                if let Some(job) = self.parked.iter_mut().find(|job| job.number == number) {
                    job.unseen = true;
                }
            }
        }
    }

    fn show_question(&mut self) {
        if self.job.asking().is_none() {
            return;
        }
        self.leave_screens();
        self.notice = false;
        self.leave_cards();
        self.card.forget_detail();
        if !self.open || self.folded {
            self.show(false);
        }
    }

    /// A chat stays with the AI it began with, so another one starts afresh.
    fn use_ai(&mut self, ai: Ai) {
        if ai == self.settings.ai {
            return;
        }
        self.settings.ai = ai;
        if self.is_set_up {
            self.settings.save();
        }
        if self.terminal.is_some() {
            return;
        }
        if !self.job.is_blank() || self.job.chat.is_some() {
            self.start_new_chat();
        }
        self.job.ai = None;
        self.card_changed = true;
        if self.open {
            self.wake_ai();
        }
    }

    pub fn use_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if self.is_set_up && self.settings.mode != mode {
            self.settings.mode = mode;
            self.settings.save();
        }
        self.job.last_used = Instant::now();
        self.card_changed = true;
        for job in self.every_job() {
            let Some(question) = job.asking().map(|asking| asking.question.clone()) else {
                continue;
            };
            if mode.decide(&question) != Decision::Show {
                job.start_working("Thinking");
                job.waiting.push_front(question);
            }
        }
    }

    fn answer_question(
        &mut self,
        status: &str,
        tell: impl FnOnce(&mut dyn RunningAi, &Question) -> std::io::Result<()>,
    ) {
        if let Some(question) = self.take_question(status) {
            self.job.tell_ai(|ai| tell(ai, &question));
        }
    }

    fn take_question(&mut self, status: &str) -> Option<Question> {
        self.job.asking()?;
        let Phase::Asking(asking) = std::mem::take(&mut self.job.phase) else {
            return None;
        };
        self.job.last_used = Instant::now();
        self.start_working(status);
        Some(asking.question)
    }

    fn approve(&mut self) {
        let Phase::Asking(asking) = &mut self.job.phase else {
            return;
        };
        if !self.card.has_shown_all(&asking.question.detail) {
            asking.nudge = Some(SCROLL_FIRST);
            return;
        }
        let covers_request = asking.question.yes_covers_request;
        let title = asking.question.title.trim_end_matches('?').to_owned();
        self.job.rest_is_approved |= covers_request;
        let status = if covers_request {
            "Using Chrome"
        } else {
            &title
        };
        if let Some(question) = self.take_question(status) {
            let rules = self.rules();
            self.job.allow(question, &rules);
        }
    }

    fn refuse(&mut self) {
        self.answer_question("Thinking", |ai, question| ai.refuse(question, None));
    }

    fn settle(&mut self, own_words: &str) {
        let Phase::Asking(asking) = &mut self.job.phase else {
            return;
        };
        let outcome = asking.settle(own_words);
        self.settled(outcome);
    }

    fn settled(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Unanswered => {}
            Outcome::NextQuestion => {
                let own_words = self.job.asking().map(Asking::own_words).unwrap_or_default();
                self.card.clear_input();
                self.card.insert(&own_words);
            }
            Outcome::AllAnswered(answers) => {
                self.card.clear_input();
                self.answer_question("Thinking", |ai, question| ai.answer_all(question, &answers));
            }
        }
    }

    /// Typed or spoken words while a question is open. Unlike words from anywhere else, these can approve it.
    fn reply_in_words(&mut self, words: &str, spoken: bool) {
        let Phase::Asking(asking) = &mut self.job.phase else {
            return self.submit(words);
        };
        let meaning = asking.what_is_meant(words);
        let lacks = asking
            .what_a_spoken_yes_lacks()
            .filter(|_| spoken && self.conversation.is_some());
        match meaning {
            Meaning::Yes | Meaning::Picked if lacks.is_some() => asking.nudge = lacks,
            Meaning::OwnWords if lacks.is_some() && voice::starts_with_yes(words) => {
                asking.nudge = lacks;
            }
            Meaning::OwnWords if lacks.is_some() && asking.ask().is_some() => {
                asking.own_words_started();
                let outcome = asking.settle_without_a_yes(words);
                self.settled(outcome);
            }
            Meaning::Yes => self.approve(),
            Meaning::No => self.refuse(),
            Meaning::Picked => self.settle(""),
            Meaning::WhichOne => asking.nudge = Some("Which one? Say its name or number."),
            Meaning::OwnWords => {
                if spoken {
                    asking.own_words_started();
                }
                self.submit(words);
            }
        }
    }

    pub fn enter_pressed(&mut self) {
        let typed = self.card.typed();
        if !typed.is_empty() {
            self.reply_by_hand();
            self.enter_was_pressed(typed);
            return self.listen_on();
        }
        self.enter_was_pressed(typed);
    }

    fn enter_was_pressed(&mut self, typed: String) {
        if !typed.is_empty() && self.is_about_undo(&typed) {
            return self.card.clear_input();
        }
        let Phase::Asking(asking) = &mut self.job.phase else {
            if !typed.is_empty() {
                self.card.clear_input();
                match Mode::from_words(&typed).filter(|_| self.terminal.is_none()) {
                    Some(mode) => self.use_mode(mode),
                    None => self.submit(&typed),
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
        let nothing_typed = self.card.is_empty() && !self.offers_download;
        match &mut self.job.phase {
            Phase::Asking(asking) | Phase::HearingReply(asking)
                if nothing_typed && asking.ask().is_some() =>
            {
                Some(asking)
            }
            _ => None,
        }
    }

    pub fn take_typed_number(&mut self) -> Option<TypedNumber> {
        match &mut self.job.phase {
            Phase::Asking(asking) | Phase::HearingReply(asking) => asking.take_typed_number(),
            _ => None,
        }
    }

    /// `number` is the key pressed just before, if it picked a choice.
    pub fn typed_text(&mut self, text: &str, number: Option<TypedNumber>) {
        if let Some(asking) = self.choosing() {
            if asking.pick_number(text) {
                return;
            }
            let start = number
                .map(|number| asking.was_not_a_pick(number))
                .unwrap_or_default();
            asking.own_words_started();
            self.card.insert(&start);
        }
        self.card.insert(text);
    }

    fn finished(&mut self, number: u64) {
        let (is_in_box, is_in_use) = (number == self.job.number, self.is_in_use());
        // They close together with the box, so the note about it comes then.
        let is_covered = is_in_use && !self.shows_jobs();
        let Some(job) = self.every_job().find(|job| job.number == number) else {
            return;
        };
        if !is_in_box {
            job.ai = None;
        }
        let spoken = job.spoken_answer().map(str::to_owned);
        // The user may not notice something that started by itself, even with the box open.
        job.waits_for_user = job.planned.is_some() && !is_in_box;
        job.unseen = !is_in_use || is_covered || job.waits_for_user;
        if !is_in_use && self.terminal.is_none() && self.mode != Mode::Away {
            self.show_news();
        }
        let went_well = matches!(self.job.end, Some(End::Answered(_)));
        match spoken.filter(|_| self.mode != Mode::Away) {
            _ if is_in_box && went_well => self.end_answer(),
            Some(words) if !self.is_hushed => self.speak(&words),
            _ if is_in_box => {
                self.hush();
                self.listen_on();
            }
            _ => {}
        }
    }

    /// Brings up the box with a note. Next to the terminal the box itself comes up, which lists the same things.
    fn show_news(&mut self) {
        self.shown_since = Instant::now();
        self.notice = self.terminal.is_none();
        self.show(false);
    }

    /// The keys for talking are pressed. While it listens by itself, that ends it.
    pub fn listen(&mut self) {
        self.shows_old_chats = false;
        if !hearing::is_installed() {
            return self.offer_download(true);
        }
        match self.job.phase {
            Phase::Listening | Phase::HearingReply(_)
                if self.hands_free && !self.is_conversation() =>
            {
                self.ears.finish()
            }
            Phase::Listening | Phase::HearingReply(_) if self.hands_free => {
                self.ears.start(Until::Told);
                self.begin_hearing(false);
            }
            Phase::Listening | Phase::HearingReply(_) | Phase::Hearing => {}
            _ => {
                self.was_called = false;
                self.ears.start(Until::Told);
                self.show_listening(false);
            }
        }
    }

    fn show_listening(&mut self, hands_free: bool) {
        self.hush();
        self.leave_screens();
        self.make_way();
        self.show(false);
        self.begin_hearing(hands_free);
    }

    fn keys_let_go(&mut self) {
        let is_listening = matches!(self.job.phase, Phase::Listening | Phase::HearingReply(_));
        if !is_listening || self.hands_free {
            return;
        }
        if self.talk_began.elapsed() < SHORTEST_HOLD {
            self.hands_free = true;
            self.ears.wait_for_quiet();
        } else {
            self.ears.finish();
        }
    }

    fn woken(&mut self) {
        let is_listening = matches!(
            self.job.phase,
            Phase::Listening | Phase::Hearing | Phase::HearingReply(_)
        );
        if is_listening || self.look.is_some() {
            return self.ears.cancel();
        }
        self.was_called = true;
        self.show_listening(true);
    }

    fn cannot_hear(&mut self, problem: String) {
        self.end_conversation();
        if matches!(
            self.job.phase,
            Phase::Listening | Phase::Hearing | Phase::HearingReply(_)
        ) {
            self.job.back_from_listening();
        }
        self.leave_screens();
        self.notice = false;
        self.show(false);
        self.job.problem = Some(problem);
    }

    /// Stays set when the computer restarts.
    fn listen_always(&mut self, wanted: bool) -> Result<(), String> {
        let called = wanted
            .then(|| Called::new(&self.settings.assistant))
            .transpose();
        let (called, done) = match called {
            Ok(called) => (called, Ok(())),
            Err(problem) => (None, Err(problem)),
        };
        self.always_listens = called.is_some();
        let _ = std::fs::create_dir_all(chat_folder());
        let mark = chat_folder().join(ALWAYS_LISTENS);
        let _ = if self.always_listens {
            std::fs::write(mark, "")
        } else {
            std::fs::remove_file(mark)
        };
        self.ears
            .wake_on(called.filter(|_| hearing::is_installed()));
        done
    }

    fn heard(&mut self, words: Option<String>) {
        // The user stopped it while the words were being written down.
        if !self.is_hearing() && !self.is_conversation() {
            return;
        }
        let words = words.map(|words| self.only_the_users(words));
        if self.is_about_conversation(words.as_deref()) {
            return;
        }
        let asking = matches!(self.job.phase, Phase::HearingReply(_));
        self.job.phase = match std::mem::take(&mut self.job.phase) {
            Phase::HearingReply(question) => Phase::Asking(question),
            other => other,
        };
        if let Some(words) = words.as_deref().filter(|_| !asking && !self.job.is_busy()) {
            let was_hearing = std::mem::replace(&mut self.job.phase, Phase::Idle);
            if self.is_about_undo(words) {
                return self.end_conversation();
            }
            self.job.phase = was_hearing;
        }
        let mode = words
            .as_deref()
            .and_then(Mode::from_words)
            .filter(|_| self.terminal.is_none());
        if mode.is_some() && !asking {
            self.job.back_from_listening();
        }
        if words.is_some() && self.was_called {
            self.begin_conversation();
            self.job.asked_aloud |= self.is_conversation();
            self.is_hushed = false;
        }
        match words {
            _ if mode.is_some() => {
                self.use_mode(mode.unwrap_or_default());
                self.listen_on();
            }
            Some(words) if asking => {
                self.reply_in_words(&words, true);
                // It was not clear, or there is one more question.
                self.ask_aloud(&Told::Asks);
            }
            Some(words) => {
                if self.terminal.is_some() {
                    self.job.phase = Phase::Idle;
                }
                self.begin_conversation();
                self.submit_as(&words, true);
            }
            None if asking => {}
            None => {
                self.job.back_from_listening();
                self.job.problem = Some("I didn't hear anything.".into());
            }
        }
    }

    // ---- the first start

    fn begin_welcome(&mut self) {
        let knows_listening = self.is_set_up || self.always_listens;
        let answers = Answers {
            assistant: self.settings.assistant.clone(),
            owner: self.settings.owner.clone(),
            talks: (hearing::is_installed() || self.download.is_some()).then_some(true),
            listens: knows_listening.then_some(self.always_listens),
            mode: self.mode,
        };
        let draft = self.leave_screens().unwrap_or_else(|| self.card.typed());
        self.leave_cards();
        self.welcome = Some(Welcome::new(answers, draft, !hearing::is_installed()));
        self.fill_welcome_field();
    }

    fn fill_welcome_field(&mut self) {
        self.card.clear_input();
        if let Some(words) = self.welcome.as_ref().and_then(Welcome::field) {
            self.card.insert(words);
            self.card.select_all();
        }
        self.card.scroll_to_top();
        self.card_changed = true;
    }

    /// Something else needs the box. Gives back what was typed there before.
    fn leave_screens(&mut self) -> Option<String> {
        self.offers_download = false;
        let settings = self.leave_settings();
        let Some(welcome) = self.welcome.take() else {
            return settings;
        };
        self.put_back_draft(&welcome.draft);
        Some(welcome.draft)
    }

    fn leave_cards(&mut self) {
        (self.undoing, self.offers_download, self.shows_old_chats) = (None, false, false);
    }

    fn put_back_draft(&mut self, draft: &str) {
        self.card.clear_input();
        self.card.insert(draft);
        self.card.scroll_to_top();
        self.card_changed = true;
    }

    pub fn go_on_in_welcome(&mut self) {
        let typed = self.card.typed();
        let Some(welcome) = &mut self.welcome else {
            return;
        };
        welcome.keep_typed(&typed);
        if welcome.step == Step::Listening && welcome.answers.listens == Some(true) {
            welcome.problem = Called::new(&welcome.answers.assistant).err();
        }
        if !welcome.can_go_on() {
            return;
        }
        if welcome.step == Step::Done {
            self.leave_screens();
            return;
        }
        let talks = (welcome.step == Step::Talking).then_some(welcome.answers.talks);
        welcome.go(1);
        if welcome.step == Step::Done {
            let answers = welcome.answers.clone();
            self.use_answers(answers);
        }
        match talks {
            Some(Some(true)) => self.start_download(),
            Some(_) => self.stop_download(),
            None => {}
        }
        self.fill_welcome_field();
    }

    fn go_back_in_welcome(&mut self) {
        let typed = self.card.typed();
        if let Some(welcome) = &mut self.welcome {
            welcome.keep_typed(&typed);
            welcome.go(-1);
        }
        self.fill_welcome_field();
    }

    fn use_answers(&mut self, answers: Answers) {
        let Answers {
            assistant,
            owner,
            talks,
            listens,
            mode,
        } = answers;
        let listens = listens.filter(|_| talks == Some(true));
        self.settings = Settings {
            assistant,
            owner,
            mode,
            ..self.settings.clone()
        };
        self.settings.save();
        self.is_set_up = true;
        self.use_mode(mode);
        if let Err(problem) = self.listen_always(listens == Some(true)) {
            self.job.problem = Some(problem);
        }
        self.tell_ai_the_names();
    }

    /// It is told them when it starts.
    fn tell_ai_the_names(&mut self) {
        if !self.job.is_busy() && self.terminal.is_none() {
            self.job.ai = None;
            self.wake_ai();
        }
    }

    // ---- the settings

    fn open_settings(&mut self, page: Page) {
        let box_was_open = self.is_in_use();
        let folds_again = self.folded || self.folds_again;
        if let Some(screen) = self.settings_screen.as_mut().filter(|_| box_was_open) {
            if !screen.is_naming() {
                screen.turn_to(page);
            }
            return;
        }
        // A note that something is done stays for later.
        self.notice = false;
        self.end_conversation();
        self.send_keys_to_terminal(false);
        self.stop_hearing();
        self.show(true);
        self.folds_again = folds_again;
        let draft = self.leave_screens().unwrap_or_else(|| self.card.typed());
        self.leave_cards();
        self.settings_screen = Some(SettingsScreen::new(page, draft, box_was_open));
        self.fill_settings_field();
    }

    fn fill_settings_field(&mut self) {
        self.card.clear_input();
        let screen = self.settings_screen.as_ref();
        if let Some(words) = screen.and_then(|screen| screen.field(&self.settings)) {
            self.card.insert(words);
            self.card.select_all();
        }
        self.card.scroll_to_top();
        self.card_changed = true;
    }

    fn leave_settings(&mut self) -> Option<String> {
        let screen = self.settings_screen.take()?;
        self.put_back_draft(&screen.draft);
        Some(screen.draft)
    }

    /// Saves the name in the field or, without one, closes the settings.
    pub fn go_on_in_settings(&mut self) {
        let typed = self.card.typed();
        let Some(screen) = &mut self.settings_screen else {
            return;
        };
        if screen.is_naming() {
            let change = screen.end_naming(Some(&typed), &self.settings);
            self.change_setting(change);
            return self.fill_settings_field();
        }
        let stays = screen.box_was_open || self.job.asking().is_some();
        self.leave_settings();
        if stays {
            self.job.unseen = false;
        } else if self.finished_unseen().is_empty() {
            self.put_away();
        } else {
            self.shown_since = Instant::now();
            self.notice = true;
        }
    }

    pub fn go_back_in_settings(&mut self) {
        match &mut self.settings_screen {
            Some(screen) if screen.is_naming() => {
                screen.end_naming(None, &self.settings);
                self.fill_settings_field();
            }
            _ => self.go_on_in_settings(),
        }
    }

    fn set(&mut self, line: usize, choice: usize) {
        let Some(screen) = &mut self.settings_screen else {
            return;
        };
        let change = screen.set(line, choice);
        if screen.is_naming() {
            self.fill_settings_field();
        }
        self.change_setting(change);
    }

    fn change_setting(&mut self, change: Option<Change>) {
        let Some(change) = change else { return };
        self.is_set_up = true;
        let done = match change {
            Change::Names { assistant, owner } => {
                (self.settings.assistant, self.settings.owner) = (assistant, owner);
                self.tell_ai_the_names();
                // It listens for the new name from now on, if it can.
                match self.always_listens {
                    true => self.listen_always(true),
                    false => Ok(()),
                }
            }
            Change::Ai(ai) => {
                self.use_ai(ai);
                Ok(())
            }
            Change::Mode(mode) => {
                self.use_mode(mode);
                Ok(())
            }
            Change::Talks(wanted) => {
                match wanted {
                    true => self.start_download(),
                    false => self.stop_download(),
                }
                Ok(())
            }
            Change::Listens(wanted) => self.listen_always(wanted),
            Change::Aloud(aloud) => {
                self.settings.aloud = aloud;
                self.hush();
                Ok(())
            }
            Change::Voice(voice) => {
                self.settings.voice = voice;
                self.hush();
                self.say(&format!(
                    "Hi, I'm {}. This is how I sound.",
                    self.settings.assistant
                ));
                Ok(())
            }
            Change::BacksUp(wanted) => {
                self.settings.backs_up = wanted;
                Ok(())
            }
            Change::Theme(theme) => {
                self.settings.theme = theme;
                self.use_colors();
                Ok(())
            }
        };
        self.settings.save();
        if let Some(screen) = &mut self.settings_screen {
            screen.problem = done.err();
        }
        self.card_changed = true;
    }

    fn use_colors(&mut self) {
        self.card
            .use_colors(self.settings.theme.colors(self.desktop_is_light));
        self.card_changed = true;
    }

    pub fn has_settings_open(&self) -> bool {
        self.settings_screen.is_some()
    }

    /// The settings have a field only while a name is being changed.
    pub fn is_changing_a_name(&self) -> bool {
        let screen = self.settings_screen.as_ref();
        screen.is_some_and(SettingsScreen::is_naming)
    }

    pub fn welcome(&mut self) -> Option<&mut Welcome> {
        self.welcome.as_mut()
    }

    pub fn pressed(&mut self, press: Press) {
        match press {
            Press::Close if self.notice => {
                self.news_was_seen();
                self.put_away();
            }
            Press::Close if self.has_settings_open() => self.go_back_in_settings(),
            Press::Close => self.close(),
            Press::Fold => self.fold(),
            Press::Next if self.has_settings_open() => self.go_on_in_settings(),
            Press::Back if self.has_settings_open() => self.go_back_in_settings(),
            Press::Set(line, choice) => self.set(line, choice),
            Press::Next => self.go_on_in_welcome(),
            Press::Back if self.welcome.is_some() => self.go_back_in_welcome(),
            Press::Pick(choice) if self.welcome.is_some() => {
                if let Some(welcome) = &mut self.welcome {
                    welcome.pick(choice);
                }
            }
            Press::Download => self.start_download(),
            Press::StopDownload => self.stop_download(),
            Press::LeaveDownload => self.leave_download(),
            Press::Stop | Press::Talk if self.field_button_since.elapsed() < TOO_SOON_TO_CLICK => {}
            Press::Stop => self.stop(),
            Press::Talk => self.talk(),
            Press::NewChat => self.start_new_chat(),
            Press::History => self.show_old_chats(),
            Press::Chat(chat) => self.open_old_chat(chat),
            Press::Settings => self.open_settings(Page::General),
            Press::Safety => self.open_settings(Page::Safety),
            Press::Page(number) => {
                if let (Some(screen), Some(page)) =
                    (&mut self.settings_screen, Page::ALL.get(number))
                {
                    screen.turn_to(*page);
                }
            }
            Press::Copy => {
                let answer = self.job.answer.clone();
                std::thread::spawn(move || voice::copy(&answer));
                self.copied_at = Some(Instant::now());
            }
            Press::Link(address) => wayland::open_link(address),
            Press::Pick(choice) if self.notice => {
                if self.shown_since.elapsed() > TOO_SOON_TO_CLICK {
                    self.open_finished(choice);
                }
            }
            Press::Job(number) => self.bring(number),
            Press::Detach(at) if at < self.job.attached.len() => drop(self.job.attached.remove(at)),
            Press::Detach(_) => {}
            Press::Ready(words) => self.submit(words),
            Press::AskToUndo => {
                self.stop_talking_and_hearing();
                self.ask_to_undo();
            }
            Press::Undo if self.shown_since.elapsed() > TOO_SOON_TO_CLICK => self.do_undo(),
            Press::Undo => {}
            Press::KeepChanges => self.undoing = None,
            Press::OpenTerminal => self.open_terminal(),
            Press::ShowTerminal => self.bring_back_terminal(),
            Press::Yes | Press::No | Press::Pick(_) | Press::Confirm | Press::Back => {
                self.reply_by_hand();
                let typed = self.card.typed();
                let Phase::Asking(asking) = &mut self.job.phase else {
                    return;
                };
                if asking.too_soon_to_click() {
                    return;
                }
                match press {
                    Press::Yes => self.approve(),
                    Press::No => self.refuse(),
                    Press::Pick(choice) => {
                        asking.pick(choice);
                        let is_enough = asking.ask().is_some_and(|ask| !ask.several);
                        if is_enough && !asking.needs_a_clear_yes() {
                            self.settle(&typed);
                        }
                    }
                    Press::Back => {
                        asking.go_back(&typed);
                        let own_words = asking.own_words();
                        self.card.clear_input();
                        self.card.insert(&own_words);
                    }
                    _ => self.settle(&typed),
                }
                self.listen_on();
            }
        }
    }

    pub fn stop_work(&mut self) {
        self.job.stopped = true;
        self.job.stop_working();
    }

    fn open_terminal(&mut self) {
        self.stop_talking_and_hearing();
        self.job.ai = None;
        self.job.problem = None;
        self.job.delete_backup();
        self.go_home();
        self.start_terminal();
        if self.terminal.is_none() {
            return self.wake_ai();
        }
        self.show_terminal_above_box();
    }

    fn show_terminal_above_box(&mut self) {
        if let Some(output) = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone())
        {
            self.show_terminal(&output);
        }
    }

    fn start_terminal(&mut self) {
        self.terminals_started += 1;
        let (number, scale) = (
            self.terminals_started,
            self.card_panel.as_ref().map_or(1.0, |panel| panel.scale),
        );
        let height = self
            .terminal_panel
            .as_ref()
            .map_or(terminal::TALLEST, Panel::height);
        let chat = Ai::to_carry_on(self.job.chat.as_deref(), self.settings.ai);
        match Terminal::start(
            chat,
            number,
            &chat_folder(),
            &remote::folder(),
            height,
            scale,
            &self.events,
        ) {
            Ok(terminal) => self.terminal = Some(terminal),
            Err(error) => {
                self.job.problem = Some(format!(
                    "I could not start the {} program: {error}",
                    chat.0.program()
                ));
                self.remove_terminal_panel();
                self.card.terminal_has_keys = false;
            }
        }
        self.terminal_changed = true;
    }

    pub fn remove_terminal_panel(&mut self) {
        self.terminal_panel = None;
        self.mouse_in_terminal = None;
        self.mouse_is_down_in_terminal = false;
    }

    /// The program in it goes on running.
    pub fn minimize_terminal(&mut self) {
        self.card.terminal_has_keys = false;
        self.terminal_changed = true;
        self.card_changed = true;
        if let Some(terminal) = &mut self.terminal {
            terminal.minimize();
        }
    }

    fn bring_back_terminal(&mut self) {
        if self.terminal.as_mut().is_some_and(Terminal::bring_back) {
            self.show_terminal_above_box();
            self.terminal_changed = true;
            self.card_changed = true;
        }
    }

    pub fn close_terminal(&mut self) {
        self.card.terminal_has_keys = false;
        self.terminal_changed = true;
        self.job.problem = None;
        if let Some(terminal) = &mut self.terminal {
            terminal.close();
        }
    }

    /// How tall the card and the terminal above it are together.
    fn stack(&self, card_height: f32) -> f32 {
        card_height
            + self
                .terminal_panel
                .as_ref()
                .map_or(0.0, |panel| panel.height() + place::TERMINAL_GAP)
    }

    /// The terminal takes the room above the box. If there is too little, the box makes way.
    fn room_for_terminal(&self, output: &WlOutput) -> f32 {
        let screen = self.output_size(output);
        let card_height = self.card_panel.as_ref().map_or(0.0, Panel::height);
        let (_, bottom) = self.moved.card_corner(screen, card_height);
        let above = screen.1 - card_height - 2.0 * place::TERMINAL_GAP;
        (above - bottom)
            .clamp(terminal::SHORTEST, terminal::TALLEST)
            .min(above)
            .floor()
    }

    fn terminal_spot(&self, output: &WlOutput) -> Spot {
        let card_height = self.card_panel.as_ref().map_or(0.0, Panel::height);
        self.moved.terminal(
            self.output_size(output),
            card_height,
            self.stack(card_height),
        )
    }

    fn show_terminal(&mut self, output: &WlOutput) {
        if self.terminal.as_ref().is_none_or(Terminal::is_minimized)
            || self.terminal_panel.is_some()
            || self.folded
            || self.card_is_in_head()
        {
            return;
        }
        let height = self.room_for_terminal(output);
        let size = (card::WIDTH as u32, height as u32);
        // niri gives a new window the keyboard. This one gets it only when it is clicked.
        let nobody = KeyboardInteractivity::None;
        let spot = self.terminal_spot(output);
        self.terminal_panel = Panel::open(
            &self.screen,
            &self.qh,
            Some(output),
            size,
            &spot,
            nobody,
            &Touch::Everywhere,
        );
        self.stand_where_all_fits(output);
        if self.drag.is_none()
            && let Some(terminal) = &mut self.terminal
        {
            terminal.show_again();
        }
        self.terminal_changed = true;
    }

    fn fit_terminal(&mut self, output: &WlOutput) {
        let (height, usual_spot) = (self.room_for_terminal(output), self.terminal_spot(output));
        let Some(panel) = &mut self.terminal_panel else {
            return;
        };
        if panel.height() != height {
            panel.resize((card::WIDTH as u32, height as u32), &usual_spot);
            self.move_terminal(output);
            self.terminal_changed = true;
        }
    }

    fn stand_where_all_fits(&mut self, output: &WlOutput) {
        let screen = self.output_size(output);
        let Some(card_height) = self.card_panel.as_ref().map(Panel::height) else {
            return;
        };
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
        let is_focused =
            self.card.terminal_has_keys && self.card.has_keyboard && self.terminal_panel.is_some();
        let Some(terminal) = &mut self.terminal else {
            return;
        };
        let mut needs_user = false;
        terminal.set_focus(is_focused);
        self.job.last_used = Instant::now();
        for news in terminal.news() {
            let talk = &terminal.talk;
            chats::keep_open(&chat_folder(), &talk.chat);
            if let News::Answered = news {
                chats::record(&chat_folder(), &talk.chat, &talk.asked, &talk.answer);
            }
        }
        if let Some(words) = terminal.pass_on_words() {
            self.job.problem = Some(format!(
                "Not sent. {} is asking you something above: click it to answer.",
                terminal.ai.name()
            ));
            if self.card.is_empty() {
                self.card.insert(&words);
            }
            self.card_changed = true;
            needs_user = true;
        }
        self.terminal_changed |= terminal.is_sliding();
        if terminal.ended && !terminal.is_closing() {
            let name = terminal.ai.name();
            self.job.problem = terminal
                .why_it_failed()
                .map(|why| format!("{name} stopped right away: {why}"));
            terminal.close();
            self.card.terminal_has_keys = false;
        }
        if (terminal.is_closing() || terminal.is_minimized()) && !terminal.is_sliding() {
            let has_ended = terminal.ended;
            let box_needs_keyboard = self.terminal_panel.is_some() && self.terminal_has_keyboard;
            self.remove_terminal_panel();
            if box_needs_keyboard {
                self.give_box_the_keyboard();
            }
            if has_ended {
                self.back_from_terminal();
            }
        }
        if needs_user {
            self.bring_back_terminal();
        }
    }

    /// The keyboard goes to a new window of the box, not to one that is there already.
    fn give_box_the_keyboard(&mut self) {
        self.terminal_has_keyboard = false;
        let output = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone());
        self.open_card(true, output);
    }

    /// The box carries on with the chat that was last open in the terminal.
    fn back_from_terminal(&mut self) {
        let Some(terminal) = self.terminal.take() else {
            return;
        };
        let talk = &terminal.talk;
        let is_other_chat = !talk.chat.is_empty() && self.job.chat.as_ref() != Some(&talk.chat);
        if !talk.asked.is_empty() {
            self.job.chat = Some(talk.chat.clone());
            let mut said = chats::talk(&chat_folder(), &talk.chat);
            said.pop_if(|(asked, _)| *asked == talk.asked);
            said.push((talk.asked.clone(), talk.answer.trim().to_owned()));
            self.job.show_talk(said);
            if talk.waits_for_answer {
                let cut_off =
                    "The terminal closed before the answer was done. Ask again to carry on.";
                self.job.problem = Some(
                    if talk.was_stopped_by_user() {
                        "Stopped."
                    } else {
                        cut_off
                    }
                    .into(),
                );
            }
        } else if is_other_chat && talk.has_messages {
            self.job.chat = Some(talk.chat.clone());
            self.job.show_talk(chats::talk(&chat_folder(), &talk.chat));
            if self.job.asked.is_empty() {
                self.job.asked = "Carrying on an earlier chat".into();
            }
        } else if is_other_chat {
            self.forget_chat();
        }
        self.card_changed = true;
        self.card.scroll_to_top();
        self.wake_ai();
        if let Some(words) = self.held_words.take() {
            self.submit(&words);
        }
    }

    pub fn terminal_with_keys(&mut self) -> Option<&mut Terminal> {
        let has_keys = self.card.terminal_has_keys && self.terminal_panel.is_some();
        self.terminal
            .as_mut()
            .filter(|terminal| has_keys && !terminal.is_closing())
    }

    pub fn send_keys_to_terminal(&mut self, to_terminal: bool) {
        if to_terminal {
            self.job.problem = None;
        }
        self.card.terminal_has_keys =
            to_terminal && self.terminal.as_ref().is_some_and(|t| !t.is_closing());
        self.card_changed = true;
        self.terminal_changed = true;
    }

    pub fn draw_terminal(&mut self) {
        let hidden = self.look.is_some();
        let typed_into = self.card.terminal_has_keys && self.card.has_keyboard;
        let Some(panel) = self
            .terminal_panel
            .as_mut()
            .filter(|panel| panel.configured)
        else {
            return;
        };
        let Some(terminal) = &mut self.terminal else {
            return;
        };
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
        if self
            .welcome
            .as_ref()
            .is_some_and(|welcome| matches!(welcome.step, Step::Talking | Step::Listening))
        {
            return Mood::Listening;
        }
        match self.job.phase {
            Phase::Listening | Phase::HearingReply(_) => Mood::Listening,
            _ if self.terminal.as_ref().is_some_and(Terminal::is_working) => Mood::Working,
            Phase::Working | Phase::Hearing => Mood::Working,
            Phase::Asking(_) => Mood::Asking,
            Phase::Idle if self.job.problem.is_some() && self.job.end != Some(End::Stopped) => {
                Mood::Failed
            }
            Phase::Idle if self.has_good_news() => Mood::Done,
            Phase::Idle => Mood::Ready,
        }
    }

    fn has_good_news(&self) -> bool {
        let is_new =
            |job: &Job| matches!(job.end, Some(End::Answered(at)) if at.elapsed() < HAPPY_FOR);
        is_new(&self.job) || self.parked.iter().any(is_new)
    }

    /// The side of the box the tail comes out of, while both are there and stand next to each other.
    fn bubble(&self) -> Option<Bubble> {
        let is_shown = self.open && self.robot_is_home && self.flight.is_none();
        if !is_shown || self.card_is_in_head() || self.trip.is_some() {
            return None;
        }
        let (card, robot) = (self.card_panel.as_ref()?, self.robot_panel.as_ref()?);
        let output = robot
            .output
            .as_ref()
            .filter(|_| card.has_shown_something())?;
        if card.output.as_ref() != Some(output) {
            return None;
        }
        let screen = self.output_size(output);
        let (corner, from) = (card.corner_on(screen), robot.corner_on(screen));
        let near = if self.robot.facing_right {
            corner.0
        } else {
            corner.0 + card::WIDTH
        };
        let down = |y: f32| (y - from.1) / ROBOT_SCALE;
        let colors = self.card.colors();
        Some(Bubble {
            edge: (near - from.0) / ROBOT_SCALE,
            top: down(corner.1),
            bottom: down(corner.1 + card.height()),
            fill: colors.background,
            line: colors.edge.as_rgba(),
            // As thick as the line around the box, which is in whole pixels.
            line_width: card.scale.round().max(1.0) / card.scale / ROBOT_SCALE,
        })
    }

    fn has_minimized_terminal(&self) -> bool {
        self.terminal
            .as_ref()
            .is_some_and(|terminal| terminal.is_minimized() && !terminal.is_closing())
    }

    fn content(&self) -> Content {
        if self.notice {
            return self.notice_content();
        }
        if let Some(welcome) = &self.welcome {
            return welcome.content(&self.card.typed(), &self.hearing());
        }
        if let Some(screen) = &self.settings_screen {
            let now = Now {
                settings: &self.settings,
                mode: self.mode,
                listens: self.always_listens,
                hearing: self.hearing(),
            };
            return screen.content(&now, &self.card.typed());
        }
        if let Some(plan) = &self.undoing {
            return self.undo_content(plan);
        }
        if self.offers_download {
            return self.hearing().content();
        }
        let tools = Content {
            has_tools: true,
            can_start_new: !self.job.is_blank() || self.terminal.is_some(),
            mode: Some(self.mode).filter(|mode| *mode != Mode::AskMe),
            can_fold: true,
            has_minimized_terminal: self.has_minimized_terminal(),
            ..Content::default()
        };
        if self.shows_old_chats {
            return Content {
                chats_title: if self.old_chats.is_empty() {
                    "No earlier chats yet"
                } else {
                    "Earlier chats"
                },
                chats: self.old_chats.clone(),
                ..tools
            };
        }
        let mut content = Content {
            has_tools: tools.has_tools,
            can_start_new: tools.can_start_new,
            mode: tools.mode,
            can_fold: tools.can_fold,
            has_minimized_terminal: tools.has_minimized_terminal,
            hears: self.hears(),
            field_button: self.field_button(),
            ..self.job_content()
        };
        content.jobs = self.parked.iter().map(row).collect();
        content.attached = self.job.attached.iter().map(Attached::label).collect();
        let is_ready = self.job.is_idle() || self.is_hearing();
        let is_empty = self.job.asked.is_empty() && is_ready && self.terminal.is_none();
        if is_empty && content.attached.is_empty() && !self.recent_chats.is_empty() {
            (content.chats_title, content.chats) = ("Recent", self.recent_chats.clone());
        }
        if self.dropping {
            content.headline = "Drop it here to ask about it".into();
        }
        content
    }

    fn notice_content(&self) -> Content {
        let jobs = self.finished_unseen();
        let went_well = jobs.iter().all(|job| job.problem.is_none());
        let reminders = jobs.iter().filter(|job| job.is_reminder()).count();
        let more = jobs.len().saturating_sub(MOST_LISTED);
        let option = |job: &&Job| Opt {
            label: card::shorten(&job.asked, 90),
            about: card::shorten(
                &text::first_line(job.problem.as_deref().unwrap_or(&job.answer)),
                110,
            ),
            mark: Mark::Dot,
            lit: false,
        };
        Content {
            headline: match reminders {
                _ if !went_well => "Finished, but not all went well",
                0 => "Done",
                1 if jobs.len() == 1 => "Reminder",
                all if all == jobs.len() => "Reminders",
                _ => "Reminders and finished jobs",
            }
            .into(),
            options: jobs.iter().take(MOST_LISTED).map(option).collect(),
            note: if more > 0 {
                format!("And {more} more.")
            } else {
                String::new()
            },
            ..Content::default()
        }
    }

    fn undo_content(&self, plan: &[Line]) -> Content {
        let missed = "Commands ran as well. I kept only the files they named, so something else may stay changed.";
        let (headline, yes) = if self.job.undo.are_undone() {
            ("Make these changes again?", "Redo")
        } else {
            ("Undo these changes?", "Undo")
        };
        Content {
            headline: headline.into(),
            detail: plan.to_vec(),
            note: if self.job.undo.may_miss_some() {
                missed.into()
            } else {
                String::new()
            },
            buttons: vec![
                Button {
                    main: true,
                    ..Button::new(yes, Press::Undo)
                },
                Button::new("Cancel", Press::KeepChanges),
            ],
            typing: true,
            wants_yes: true,
            ..Content::default()
        }
    }

    fn job_content(&self) -> Content {
        let remark = self.job.remark.clone().unwrap_or_default();
        let asked = self.job.asked.clone();
        let problem = self.job.problem.clone().unwrap_or_default();
        match &self.job.phase {
            Phase::Listening | Phase::Hearing if self.terminal.is_some() => Content {
                typing: true,
                ..Content::default()
            },
            Phase::Listening | Phase::Hearing => Content {
                past: self.job.earlier.clone(),
                quiet_buttons: self.buttons_under_answer(),
                asked,
                answer: self.job.answer.clone(),
                typing: true,
                ..Content::default()
            },
            Phase::Working => Content {
                past: self.job.earlier.clone(),
                asked,
                status: if let Some(bytes) = self.job.backing_up() {
                    format!("Backing up {}", size_in_words(bytes))
                } else if self.job.answer.is_empty() {
                    self.job.status.clone()
                } else {
                    String::new()
                },
                answer: self.job.answer.clone(),
                note: [problem, remark]
                    .into_iter()
                    .filter(|one| !one.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n"),
                typing: true,
                ..Content::default()
            },
            Phase::Asking(asking) | Phase::HearingReply(asking) => self.question_content(asking),
            Phase::Idle if self.terminal.is_some() => Content {
                headline: problem,
                hint: if self.has_minimized_terminal() {
                    "Type here"
                } else {
                    "Type here, or click the terminal"
                },
                typing: true,
                ..Content::default()
            },
            Phase::Idle if self.job.is_undoing => Content {
                past: self.job.earlier.clone(),
                asked,
                answer: self.job.answer.clone(),
                status: "Putting files back".into(),
                typing: true,
                ..Content::default()
            },
            Phase::Idle => {
                let ready = attach::ready_questions(&self.job.attached);
                let buttons: Vec<Button> = ready
                    .iter()
                    .map(|ready| Button::new(ready.label, Press::Ready(ready.words)))
                    .collect();
                Content {
                    past: self.job.earlier.clone(),
                    headline: if asked.is_empty() {
                        problem.clone()
                    } else {
                        String::new()
                    },
                    status: if asked.is_empty() {
                        String::new()
                    } else {
                        problem
                    },
                    asked,
                    answer: self.job.answer.clone(),
                    buttons,
                    note: remark,
                    quiet_buttons: self.buttons_under_answer(),
                    typing: true,
                    ..Content::default()
                }
            }
        }
    }

    fn buttons_under_answer(&self) -> Vec<Button> {
        if self.job.asked.is_empty() || self.job.is_busy() {
            return vec![];
        }
        let copy = if self.copied_at.is_some() {
            "Copied"
        } else {
            "Copy"
        };
        let undo = if self.job.undo.are_undone() {
            "Redo"
        } else {
            "Undo"
        };
        let all = [
            (!self.job.answer.is_empty(), copy, Press::Copy),
            (self.job.undo.has_changes(), undo, Press::AskToUndo),
            (true, "Open in terminal", Press::OpenTerminal),
        ];
        all.into_iter()
            .filter(|(is_needed, ..)| *is_needed)
            .map(|(_, label, press)| Button::new(label, press))
            .collect()
    }

    /// What the field says while the microphone is open.
    fn hears(&self) -> Option<&'static str> {
        Some(match &self.job.phase {
            Phase::HearingReply(asking) if asking.ask().is_none() => "Say yes or no",
            Phase::HearingReply(_) => "Say which one",
            Phase::Hearing => "Got it",
            Phase::Listening if self.is_conversation() => {
                "Listening. Say \u{201c}bye\u{201d} to end"
            }
            Phase::Listening if self.hands_free => "Listening. I answer when you stop",
            Phase::Listening => "Listening. Let go to send",
            _ => return None,
        })
    }

    fn field_button(&self) -> Option<Press> {
        let is_working = matches!(self.job.phase, Phase::Working);
        if is_working || self.is_hearing() || self.is_speaking() {
            Some(Press::Stop)
        } else {
            (!self.job.is_undoing).then_some(Press::Talk)
        }
    }

    fn question_content(&self, asking: &Asking) -> Content {
        let key = |key: &'static str| if self.card.has_keyboard { key } else { "" };
        let question = &asking.question;
        let mut content = Content {
            asked: self.job.asked.clone(),
            typing: true,
            ..Content::default()
        };
        let Some(ask) = asking.ask() else {
            let typed = voice::yes_or_no(&self.card.typed());
            let typed_key = |meaning| if typed == Some(meaning) { "Enter" } else { "" };
            let yes = Button::new("Yes", Press::Yes);
            let all_shown = self.card.has_shown_all(&question.detail);
            let yes = if all_shown {
                Button {
                    key: typed_key(true),
                    main: typed != Some(false),
                    ..yes
                }
            } else {
                Button {
                    key: "read it all first",
                    off: true,
                    ..yes
                }
            };
            content.headline = question.title.clone();
            content.detail = question.detail.clone();
            content.note = asking
                .nudge
                .filter(|nudge| !all_shown || *nudge != SCROLL_FIRST)
                .map_or(question.note.clone(), str::to_owned);
            let no = Button {
                key: typed_key(false),
                main: typed == Some(false),
                ..Button::new("No", Press::No)
            };
            content.buttons = vec![yes, no];
            content.wants_yes = true;
            return content;
        };
        content.headline = ask.text.clone();
        content.step = asking.step();
        content.earlier = asking.earlier_answers();
        content.note = asking.nudge.unwrap_or_default().to_owned();
        content.options = ask
            .choices
            .iter()
            .enumerate()
            .map(|(i, choice)| Opt {
                label: choice.label.clone(),
                about: choice.about.clone(),
                lit: asking.is_lit(i),
                mark: match ask.several {
                    true => Mark::Tick(asking.is_ticked(i)),
                    false if ask.numbers_pick() => Mark::Number(i + 1),
                    false => Mark::Dot,
                },
            })
            .collect();
        let label = match (asking.is_last(), ask.several && asking.ticked() > 0) {
            (false, _) => "Next".to_owned(),
            (true, true) => format!("Choose {}", asking.ticked()),
            (true, false) => "Choose".to_owned(),
        };
        let ready = asking.has_pick() || !self.card.is_empty();
        let enter_confirms = !(asking.needs_a_clear_yes() && self.card.is_empty());
        let enter = if enter_confirms { key("Enter") } else { "" };
        let confirm = Button {
            key: enter,
            off: !ready,
            main: ready,
            ..Button::new(&label, Press::Confirm)
        };
        content.wants_yes = ask.final_step;
        content.picks_at_once = !ask.several && !ask.final_step;
        if !asking.is_first() {
            content.buttons.push(Button::new("Back", Press::Back));
        }
        if !content.picks_at_once {
            content.buttons.push(confirm);
        }
        if ask.several {
            content.beside_buttons = key("Space ticks").to_owned();
        }
        content
    }

    fn fill_card(&mut self) {
        let content = self.content();
        if self.card.content != content {
            let meaning = |content: &Content| (content.field_button.clone(), content.hears);
            if meaning(&self.card.content) != meaning(&content) {
                self.field_button_since = Instant::now();
            }
            self.card.content = content;
            self.card_changed = true;
        }
    }

    fn refresh_card(&mut self) {
        self.robot.mood = self.mood();
        self.robot.head_only = self.folded;
        if !self.open {
            return;
        }
        self.fill_card();
        self.unfold();
        let ready = |panel: &Option<Panel>| {
            panel
                .as_ref()
                .is_some_and(|p| p.configured && !p.waiting_for_frame)
        };
        if self.card_changed && !self.card_is_in_head() && ready(&self.card_panel) {
            self.draw_card();
        }
        let can_be_drawn = self
            .terminal
            .as_ref()
            .is_some_and(|t| t.is_sliding() || t.can_be_drawn());
        if self.terminal_changed && can_be_drawn && ready(&self.terminal_panel) {
            self.draw_terminal();
        }
    }

    /// Starts the way out of the head, once the box's window is there.
    fn unfold(&mut self) {
        let output = self
            .card_panel
            .as_ref()
            .filter(|panel| panel.configured)
            .and_then(|panel| panel.output.clone());
        let Some(output) = output.filter(|_| self.unfolding && !self.robot_is_under_card) else {
            return;
        };
        self.unfolding = false;
        self.card_changed = true;
        self.fly(Way::OutOfHead);
        self.show_terminal(&output);
    }

    pub fn draw_card(&mut self) {
        let Some(panel) = self.card_panel.as_ref().filter(|panel| panel.configured) else {
            return;
        };
        let place_unknown = panel.output.is_none() && self.moved != Moved::default();
        let hidden = self.look.is_some() || place_unknown || self.card_is_in_head();
        let height = self.card.lay_out(panel.scale);
        let spot = self.card_spot(height as f32);
        let Some(panel) = self.card_panel.as_mut() else {
            return;
        };
        panel.resize((card::WIDTH as u32, height), &spot);
        let card = &mut self.card;
        panel.show(&self.qh, |canvas, _| {
            if !hidden {
                card.draw(canvas);
            }
        });
        self.card_changed = false;
        if let Some(output) = self
            .card_panel
            .as_ref()
            .and_then(|panel| panel.output.clone())
        {
            self.move_terminal(&output);
        }
    }

    pub fn draw_robot(&mut self) {
        let hidden = self.look.is_some();
        let way_to_mouse = self.way_to_mouse();
        self.robot.bubble = self.bubble();
        let Some(panel) = self.robot_panel.as_mut().filter(|panel| panel.configured) else {
            return;
        };
        self.robot.speaking = self.speech.as_ref().and_then(Speech::mouth);
        let since = self.robot_drawn.elapsed();
        if since < self.robot.next_picture() && !hidden && panel.has_shown_something() {
            return panel.pass_on_news();
        }
        self.robot_drawn = Instant::now();
        self.robot.mouse = way_to_mouse;
        self.robot.step(since.as_secs_f32().min(0.07));
        let robot = &mut self.robot;
        if hidden {
            robot.forget_picture();
            panel.show(&self.qh, |_, _| {});
        } else if panel.has_shown_something() && robot.looks_the_same(panel.scale * ROBOT_SCALE) {
            panel.pass_on_news();
        } else {
            panel.show_part(&self.qh, |canvas, scale| {
                robot.draw(canvas, scale * ROBOT_SCALE)
            });
        }
        self.old_robot_panel = None;
    }

    /// How long until he must be drawn again. None while the desktop has not shown the last picture yet.
    fn robot_is_due_in(&self) -> Option<Duration> {
        let panel = self.robot_panel.as_ref()?;
        let can_be_drawn = panel.configured && !panel.waiting_for_frame && self.look.is_none();
        let wait = self.robot.next_picture();
        can_be_drawn.then(|| wait.saturating_sub(self.robot_drawn.elapsed()))
    }

    pub fn scale_changed(&mut self, surface: &WlSurface, scale: f32) {
        if let Some(panel) = self.card_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.scale = scale;
            self.card_changed = true;
        } else if let Some(panel) = self
            .terminal_panel
            .as_mut()
            .filter(|panel| panel.is(surface))
        {
            panel.scale = scale;
            self.terminal_changed = true;
        } else if let Some(panel) = self.robot_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.scale = scale;
        } else if let Some(flight) = self
            .flight
            .as_mut()
            .filter(|flight| flight.panel.is(surface))
        {
            flight.panel.scale = scale;
        }
    }
}

fn row(job: &Job) -> Row {
    let (state, sign) = match &job.phase {
        Phase::Asking(_) => ("Needs you", Some(Sign::NeedsYou)),
        _ if job.is_busy() => ("Working", Some(Sign::Working)),
        _ if job.unseen && job.is_reminder() => ("Reminder", Some(Sign::NeedsYou)),
        _ if job.asked.is_empty() => ("Not sent", None),
        _ if job.problem.is_some() => ("Stopped", None),
        _ => ("Done", Some(Sign::Done)),
    };
    let label = [job.asked.as_str(), job.draft.as_str(), "New question"]
        .into_iter()
        .find(|label| !label.is_empty());
    Row {
        number: job.number,
        label: label.unwrap_or_default().to_owned(),
        state,
        sign,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        let sizes = [
            (1, "1 kB"),
            (999_000, "999 kB"),
            (999_999, "1 MB"),
            (320_000_000, "320 MB"),
            (999_999_999, "1.0 GB"),
            (1_540_000_000, "1.5 GB"),
            (9_990_000_000, "10 GB"),
            (20_000_000_000, "20 GB"),
        ];
        for (bytes, words) in sizes {
            assert_eq!(size_in_words(bytes), words);
        }
    }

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
            picture
                .save_png(PathBuf::from(folder).join(format!("{name}.png")))
                .unwrap();
        }
    }

    fn fingertip(target: (f32, f32), screen_width: f32) -> (f32, f32) {
        let (spot, facing_right) = place_beside(target, screen_width);
        let tip = (
            robot::FINGERTIP.0 * ROBOT_SCALE,
            robot::FINGERTIP.1 * ROBOT_SCALE,
        );
        let across = if facing_right {
            robot_size().0 as f32 - tip.0
        } else {
            tip.0
        };
        (spot.margin.3 as f32 + across, spot.margin.0 as f32 + tip.1)
    }

    #[test]
    fn the_finger_lands_on_the_spot_from_both_sides() {
        for target in [(600.0, 500.0), (2500.0, 500.0), (3.0, 700.0)] {
            let (x, y) = fingertip(target, 2560.0);
            assert!((x - target.0).abs() < 2.0, "{x} is not {}", target.0);
            assert!(
                (0.0..8.0).contains(&(y - target.1)),
                "{y} is not just under {}",
                target.1
            );
        }
    }
}
