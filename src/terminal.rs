//! The full Claude Code, or another AI's own program, in a terminal of our own. Ghostty's library works out what is on the screen;
//! this starts the program, passes on keys and mouse, and draws the result.
use crate::Event;
use crate::ai::Ai;
use crate::card::{Area, Icon, WIDTH, draw_background, draw_bar, draw_control};
use crate::colors::DARK;
use crate::pty::{Program, Size};
use crate::text::{Look, Window, Writer, paint, write};
use cosmic_text::{Attrs, Buffer, Color, Family, Metrics, Shaping, Style as Slant, Weight, Wrap};
use libghostty_vt::{
    Terminal as Screen,
    color::Rgb,
    effect::OnPtyWrite,
    error::Error,
    fmt::{Format, Formatter},
    focus, key,
    mode::Mode,
    mouse, paste,
    point::{Coordinate, Point, Space},
    render::{CellIterator, RenderState, RowIterator},
    screen::{CellWide, Screen as Which},
    style::Underline,
    terminal::ScrollViewport,
};
use serde_json::{Value, json};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tiny_skia::PixmapMut;

pub const TALLEST: f32 = 520.0;
pub const SHORTEST: f32 = 260.0;
const SIDE: f32 = 18.0;
const BAR: f32 = 38.0;
const ABOVE: f32 = BAR + 12.0;
const BELOW: f32 = 16.0;
const CONTROL: f32 = 30.0;
const FONTS: [&str; 5] = [
    "JetBrains Mono",
    "Adwaita Mono",
    "DejaVu Sans Mono",
    "Fira Code",
    "Noto Sans Symbols 2",
];
const LETTER_WIDTH: f32 = 7.8;
const LINE_TO_FONT: f32 = 1.32;
const LINES_KEPT: usize = 10_000;
const SLIDE: Duration = Duration::from_millis(220);
const LONGEST_HALF_DRAWN: Duration = Duration::from_millis(150);
const TIME_TO_START: Duration = Duration::from_secs(20);
const TIME_TO_APPEAR: Duration = Duration::from_secs(2);
const LETTERS_COMPARED: usize = 24;
const BUSY_IF_DRAWN_WITHIN: Duration = Duration::from_millis(1500);
const TOO_SHORT_A_LIFE: Duration = Duration::from_secs(5);

const TEXT: Rgb = Rgb {
    r: 226,
    g: 222,
    b: 232,
};
const PAPER: Rgb = Rgb {
    r: DARK.code_box[0],
    g: DARK.code_box[1],
    b: DARK.code_box[2],
};
const SELECTED: Color = Color::rgb(66, 84, 122);
const SCROLL_BAR: Color = Color::rgb(66, 61, 77);

struct Replies(mpsc::Sender<Vec<u8>>);

impl OnPtyWrite for Replies {
    fn on_pty_write<'t>(&mut self, _: &'t Screen<'_>, data: &'t [u8]) {
        let _ = self.0.send(data.to_vec());
    }
}

/// Words from the box or the microphone on their way into Claude Code.
struct Saying {
    words: String,
    since: Instant,
    /// What stood before the caret on its line when the words were put in.
    put_in: Option<String>,
}

/// What Claude Code has told us through its hooks.
#[derive(Default)]
pub struct Talk {
    pub chat: String,
    pub asked: String,
    pub answer: String,
    pub waits_for_answer: bool,
    pub has_messages: bool,
    record: PathBuf,
}

pub enum News {
    Asked,
    Answered,
}

/// A mouse press that may turn into a selection or a click on a link.
struct Press {
    from: Coordinate,
    dragged: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cell {
    width: u32,
    height: u32,
    font: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Letter {
    text: String,
    bold: bool,
    italic: bool,
    is_wide: bool,
}

/// What the bar at the top of the terminal offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Minimize,
    Close,
}

impl Control {
    const ALL: [Self; 2] = [Self::Minimize, Self::Close];

    fn area(self) -> Area {
        let from_right = match self {
            Self::Minimize => 2.0 * CONTROL + 14.0,
            Self::Close => CONTROL + 12.0,
        };
        Area {
            x: WIDTH - from_right,
            y: (BAR - CONTROL) / 2.0,
            w: CONTROL,
            h: CONTROL,
        }
    }

    pub fn at(place: (f32, f32)) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|control| control.area().holds(place))
    }
}

pub fn is_on_bar((_, y): (f32, f32)) -> bool {
    y < BAR
}

pub struct Terminal {
    pub ai: Ai,
    pub number: u64,
    program: Program,
    screen: Screen<'static>,
    picture: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    keys: key::Encoder<'static>,
    clicks: mouse::Encoder<'static>,
    letters: HashMap<Letter, Buffer>,
    fonts: Option<Vec<&'static str>>,
    height: f32,
    scale: f32,
    cell: Cell,
    size: Size,
    unscrolled: f32,
    press: Option<Press>,
    told_focus: Option<bool>,
    half_drawn_since: Option<Instant>,

    started: Instant,
    last_drawn: Instant,
    slide_began: Instant,
    is_closing: bool,
    is_minimized: bool,
    pointed_at: Option<Control>,
    title: Option<Buffer>,
    pub ended: bool,
    saying: VecDeque<Saying>,

    hooks_file: PathBuf,
    hooks_read: usize,
    pub talk: Talk,
}

fn cell_at(scale: f32) -> Cell {
    let width = (LETTER_WIDTH * scale).round().max(1.0);
    let font = width / 0.6;
    Cell {
        width: width as u32,
        height: (font * LINE_TO_FONT).round() as u32,
        font,
    }
}

fn size_for(height: f32, scale: f32, cell: Cell) -> Size {
    let columns = ((WIDTH - 2.0 * SIDE) * scale / cell.width as f32)
        .floor()
        .max(1.0) as u16;
    let rows = ((height - ABOVE - BELOW) * scale / cell.height as f32)
        .floor()
        .max(1.0) as u16;
    Size {
        rows,
        columns,
        width: columns * cell.width as u16,
        height: rows * cell.height as u16,
    }
}

/// Claude Code runs these by itself when a chat starts, a message is sent and an answer is ready.
fn hooks(file: &Path) -> String {
    let file = file.display().to_string().replace('\'', r"'\''");
    let note = format!("cat >> '{file}'; echo >> '{file}'");
    let run = json!([{"hooks": [{"type": "command", "command": note}]}]);
    json!({"hooks": {"SessionStart": run, "UserPromptSubmit": run, "Stop": run}}).to_string()
}

impl Terminal {
    pub fn start(
        (ai, earlier_chat): (Ai, Option<&str>),
        number: u64,
        home: &Path,
        notes: &Path,
        height: f32,
        scale: f32,
        events: &Sender<Event>,
    ) -> Result<Self, String> {
        let hooks_file = notes.join(format!("terminal-{number}.jsonl"));
        std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(notes).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&hooks_file);
        let mut command = Command::new(ai.program());
        command
            .current_dir(home)
            .env("PATH", crate::claude::path_with_this_program());
        if ai == Ai::Claude {
            command.arg("--settings").arg(hooks(&hooks_file));
        }
        if let Some(chat) = earlier_chat {
            command.args(["--resume", chat]);
        }
        crate::claude::forget_outer_claude(&mut command);
        command
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor");
        command
            .env("TERM_PROGRAM", "ghostty")
            .env("TERM_PROGRAM_VERSION", "1.1.0");
        Self::run(ai, command, number, hooks_file, height, scale, events)
    }

    fn run(
        ai: Ai,
        command: Command,
        number: u64,
        hooks_file: PathBuf,
        height: f32,
        scale: f32,
        events: &Sender<Event>,
    ) -> Result<Self, String> {
        let cell = cell_at(scale);
        let size = size_for(height, scale, cell);
        let (said, ended) = (events.clone(), events.clone());
        let program = Program::start(
            command,
            size,
            move || drop(said.send(Event::TerminalSaid(number))),
            move || drop(ended.send(Event::TerminalEnded(number))),
        )
        .map_err(|e| e.to_string())?;
        let now = Instant::now();
        let build = || -> Result<_, Error> {
            let mut screen = Screen::new(size.columns, size.rows)?;
            screen
                .register_effects(Replies(program.writer()))?
                .with_on_pty_write()?;
            screen
                .set_default_fg_color(Some(TEXT))?
                .set_default_bg_color(Some(PAPER))?;
            screen.set_scrollback_max_lines(Some(LINES_KEPT))?;
            screen.resize(size.columns, size.rows, cell.width, cell.height)?;
            let drawing = (
                RenderState::new()?,
                RowIterator::new()?,
                CellIterator::new()?,
            );
            Ok((
                screen,
                drawing,
                key::Encoder::new()?,
                mouse::Encoder::new()?,
            ))
        };
        let (screen, (picture, rows, cells), keys, clicks) = build().map_err(|e| e.to_string())?;
        Ok(Self {
            ai,
            number,
            program,
            screen,
            picture,
            rows,
            cells,
            keys,
            clicks,
            letters: HashMap::new(),
            fonts: None,
            height,
            scale,
            cell,
            size,
            unscrolled: 0.0,
            press: None,
            told_focus: None,
            half_drawn_since: None,
            started: now,
            last_drawn: now,
            slide_began: now,
            is_closing: false,
            is_minimized: false,
            pointed_at: None,
            title: None,
            ended: false,
            saying: VecDeque::new(),
            hooks_file,
            hooks_read: 0,
            talk: Talk::default(),
        })
    }

    /// Fits the text to a window this tall, on a screen with this scaling.
    pub fn fit(&mut self, height: f32, scale: f32) {
        if scale != self.scale {
            self.title = None;
        }
        (self.height, self.scale) = (height, scale);
        let cell = cell_at(scale);
        let size = size_for(height, scale, cell);
        if cell != self.cell {
            self.letters.clear();
        }
        if cell != self.cell || size != self.size {
            (self.cell, self.size) = (cell, size);
            let _ = self
                .screen
                .resize(size.columns, size.rows, cell.width, cell.height);
            self.program.resize(size);
        }
    }

    pub fn read(&mut self) {
        for piece in self.program.output() {
            self.screen.vt_write(&piece);
            self.last_drawn = Instant::now();
        }
        let is_half_drawn = self.is_on(Mode::SYNC_OUTPUT);
        self.half_drawn_since =
            is_half_drawn.then(|| self.half_drawn_since.unwrap_or_else(Instant::now));
    }

    fn is_on(&self, mode: Mode) -> bool {
        self.screen.mode(mode).unwrap_or(false)
    }

    /// False while the program is in the middle of changing the screen.
    pub fn can_be_drawn(&self) -> bool {
        self.half_drawn_since
            .is_none_or(|since| since.elapsed() > LONGEST_HALF_DRAWN)
    }

    pub fn is_working(&self) -> bool {
        self.talk.waits_for_answer && self.last_drawn.elapsed() < BUSY_IF_DRAWN_WITHIN
    }

    pub fn news(&mut self) -> Vec<News> {
        let text = std::fs::read(&self.hooks_file).unwrap_or_default();
        let fresh = text.get(self.hooks_read..).unwrap_or_default();
        let Some(end) = fresh.iter().rposition(|byte| *byte == b'\n') else {
            return vec![];
        };
        let fresh = String::from_utf8_lossy(&fresh[..end]).into_owned();
        self.hooks_read += end + 1;
        fresh
            .lines()
            .filter_map(|line| self.talk.note(&serde_json::from_str(line).ok()?))
            .collect()
    }

    pub fn show_again(&mut self) {
        if !self.is_closing {
            self.slide_began = Instant::now();
        }
    }

    /// Slides out of sight. The program goes on running.
    pub fn minimize(&mut self) {
        if !self.is_closing && !std::mem::replace(&mut self.is_minimized, true) {
            self.pointed_at = None;
            self.slide_began = Instant::now();
        }
    }

    /// False if it was not minimized.
    pub fn bring_back(&mut self) -> bool {
        let was_minimized = std::mem::take(&mut self.is_minimized);
        if was_minimized {
            self.show_again();
        }
        was_minimized
    }

    pub fn is_minimized(&self) -> bool {
        self.is_minimized
    }

    /// True if the bar looks different now.
    pub fn point_at(&mut self, place: Option<(f32, f32)>) -> bool {
        let pointed_at = place.and_then(Control::at);
        std::mem::replace(&mut self.pointed_at, pointed_at) != pointed_at
    }

    pub fn close(&mut self) {
        if !std::mem::replace(&mut self.is_closing, true) {
            self.slide_began = Instant::now();
            self.program.hang_up();
        }
    }

    pub fn is_closing(&self) -> bool {
        self.is_closing
    }

    pub fn is_sliding(&self) -> bool {
        self.slide_began.elapsed() < SLIDE
    }

    /// How much of the window is on screen, from 0 to 1.
    fn shown(&self) -> f32 {
        let part = (self.slide_began.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
        let left = (1.0 - part).powi(3);
        if self.is_closing || self.is_minimized {
            left
        } else {
            1.0 - left
        }
    }

    /// The program's last line, if it stopped before it could be used.
    pub fn why_it_failed(&self) -> Option<String> {
        if self.started.elapsed() > TOO_SHORT_A_LIFE
            || self.is_closing
            || !self.talk.asked.is_empty()
        {
            return None;
        }
        let mut lines = (0..u32::from(self.size.rows)).rev().map(|y| self.line(y));
        let text = lines.find(|line| !line.trim().is_empty());
        Some(text.map_or("it gave no reason".to_owned(), |line| {
            line.trim().to_owned()
        }))
    }

    // ---- words from the box or the microphone

    pub fn say(&mut self, words: &str) {
        self.saying.push_back(Saying {
            words: words.to_owned(),
            since: Instant::now(),
            put_in: None,
        });
    }

    /// Puts the words in first and presses Enter only once they stand right before the caret.
    /// If a question is open there instead, Enter would answer it. Gives back words that found no place.
    pub fn pass_on_words(&mut self) -> Option<String> {
        let saying = self.saying.front()?;
        let (words, waited) = (saying.words.clone(), saying.since.elapsed());
        match &saying.put_in {
            None if self.is_on(Mode::BRACKETED_PASTE) => {
                self.scroll_to_end();
                let before = self.line_to_caret();
                self.paste(&words);
                let saying = self.saying.front_mut()?;
                (saying.put_in, saying.since) = (Some(before), Instant::now());
                None
            }
            Some(before) if ends_with_words(&self.text_to_caret(), before, &words) => {
                self.saying.pop_front();
                self.program.write(b"\r".to_vec());
                None
            }
            _ if waited
                > if saying.put_in.is_some() {
                    TIME_TO_APPEAR
                } else {
                    TIME_TO_START
                } =>
            {
                self.saying.pop_front().map(|saying| saying.words)
            }
            _ => None,
        }
    }

    pub fn has_words_to_pass_on(&self) -> bool {
        !self.saying.is_empty()
    }

    fn caret(&self) -> (u16, u32) {
        let past_the_edge = u16::from(self.screen.is_cursor_pending_wrap().unwrap_or(false));
        let (x, y) = (
            self.screen.cursor_x().unwrap_or(0),
            self.screen.cursor_y().unwrap_or(0),
        );
        (x + past_the_edge, u32::from(y))
    }

    fn line_to_caret(&self) -> String {
        let (x, y) = self.caret();
        self.cells(y, x, Point::Active)
            .chars()
            .filter(|c| is_compared(*c))
            .collect()
    }

    fn text_to_caret(&self) -> String {
        let (_, y) = self.caret();
        let above = (0..y).map(|y| self.cells(y, self.size.columns, Point::Active));
        above
            .collect::<String>()
            .chars()
            .filter(|c| is_compared(*c))
            .chain(self.line_to_caret().chars())
            .collect()
    }

    fn line(&self, y: u32) -> String {
        self.cells(y, self.size.columns, Point::Viewport)
    }

    fn cells(&self, y: u32, columns: u16, area: fn(Coordinate) -> Point) -> String {
        let mut line = String::new();
        let mut letter = ['\0'; 16];
        for x in 0..columns {
            let Ok(place) = self.screen.grid_ref(area(Coordinate { x, y })) else {
                break;
            };
            match place.graphemes(&mut letter) {
                Ok(0) | Err(_) => line.push(' '),
                Ok(length) => line.extend(&letter[..length]),
            }
        }
        line
    }

    pub fn paste(&mut self, words: &str) {
        let mut words = words.as_bytes().to_vec();
        let mut ready = vec![0; words.len() + 64];
        if let Ok(length) = paste::encode(&mut words, self.is_on(Mode::BRACKETED_PASTE), &mut ready)
        {
            ready.truncate(length);
            self.program.write(ready);
        }
    }

    // ---- keys

    pub fn key(&mut self, event: &KeyEvent, held: Modifiers, repeated: bool) {
        if event.keysym.is_modifier_key() {
            return;
        }
        self.clear_selection();
        self.scroll_to_end();
        if let Ok(bytes) = self.encoded_key(event, held, repeated) {
            self.program.write(bytes);
        }
    }

    fn encoded_key(
        &mut self,
        event: &KeyEvent,
        held: Modifiers,
        repeated: bool,
    ) -> Result<Vec<u8>, Error> {
        let letter = event.keysym.key_char().filter(|c| !c.is_control());
        let text = event
            .utf8
            .clone()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control));
        let text = text.or_else(|| letter.filter(|_| held.ctrl).map(String::from));
        let mut pressed = key::Event::new()?;
        pressed
            .set_action(if repeated {
                key::Action::Repeat
            } else {
                key::Action::Press
            })
            .set_key(which_key(event.keysym, letter))
            .set_mods(mods(held))
            .set_unshifted_codepoint(letter.map_or('\0', |c| c.to_lowercase().next().unwrap_or(c)));
        if held.shift && text.is_some() {
            pressed.set_consumed_mods(key::Mods::SHIFT);
        }
        pressed.set_utf8(text);
        let mut bytes = vec![];
        self.keys
            .set_options_from_terminal(&self.screen)
            .encode_to_vec(&pressed, &mut bytes)?;
        Ok(bytes)
    }

    pub fn set_focus(&mut self, focused: bool) {
        if !self.is_on(Mode::FOCUS_EVENT) {
            self.told_focus = None;
        } else if self.told_focus != Some(focused) {
            self.told_focus = Some(focused);
            let event = if focused {
                focus::Event::Gained
            } else {
                focus::Event::Lost
            };
            let mut bytes = [0; 16];
            if let Ok(length) = event.encode(&mut bytes) {
                self.program.write(bytes[..length].to_vec());
            }
        }
    }

    // ---- mouse

    fn spot(&self, (x, y): (f32, f32)) -> Coordinate {
        let across = ((x - SIDE) * self.scale / self.cell.width as f32).max(0.0) as u16;
        let down = ((y - ABOVE) * self.scale / self.cell.height as f32).max(0.0) as u32;
        Coordinate {
            x: across.min(self.size.columns - 1),
            y: down.min(u32::from(self.size.rows) - 1),
        }
    }

    fn kept_spot(&self, at: (f32, f32)) -> Option<Coordinate> {
        let place = self.screen.grid_ref(Point::Viewport(self.spot(at))).ok()?;
        self.screen.point_from_grid_ref(place, Space::Screen).ok()?
    }

    pub fn mouse_down(&mut self, at: (f32, f32), held: Modifiers) {
        self.clear_selection();
        if self.program_wants_mouse(held) && !held.ctrl {
            return self.tell_mouse(mouse::Action::Press, Some(mouse::Button::Left), at, held);
        }
        self.press = self.kept_spot(at).map(|from| Press {
            from,
            dragged: false,
        });
    }

    pub fn mouse_moved(&mut self, at: (f32, f32), held: Modifiers, is_down: bool) -> bool {
        if self.press.is_none() {
            if self.program_wants_mouse(held) {
                self.tell_mouse(
                    mouse::Action::Motion,
                    is_down.then_some(mouse::Button::Left),
                    at,
                    held,
                );
            }
            return false;
        }
        let to = self.kept_spot(at);
        let (Some(press), Some(to)) = (&mut self.press, to) else {
            return false;
        };
        if press.from == to && !press.dragged {
            return false;
        }
        press.dragged = true;
        let from = press.from;
        let select = || -> Result<(), Error> {
            let ends = (
                self.screen.grid_ref(Point::Screen(from))?,
                self.screen.grid_ref(Point::Screen(to))?,
            );
            self.screen
                .set_selection(Some(self.screen.select(ends.0, ends.1, false)))?;
            Ok(())
        };
        select().is_ok()
    }

    /// Gives the link under the mouse if this was a click and not a selection.
    pub fn mouse_up(&mut self, at: (f32, f32), held: Modifiers) -> Option<String> {
        match self.press.take() {
            Some(press) if !press.dragged => self.link_at(at),
            Some(_) => None,
            None => {
                if self.program_wants_mouse(held) {
                    self.tell_mouse(mouse::Action::Release, Some(mouse::Button::Left), at, held);
                }
                None
            }
        }
    }

    fn program_wants_mouse(&self, held: Modifiers) -> bool {
        !held.shift && self.screen.is_mouse_tracking().unwrap_or(false)
    }

    fn tell_mouse(
        &mut self,
        action: mouse::Action,
        button: Option<mouse::Button>,
        at: (f32, f32),
        held: Modifiers,
    ) {
        let mut tell = || -> Result<Vec<u8>, Error> {
            let [side, above, below] = [SIDE, ABOVE, BELOW].map(|edge| (edge * self.scale) as u32);
            self.clicks.set_options_from_terminal(&self.screen);
            self.clicks.set_size(mouse::EncoderSize {
                screen_width: (WIDTH * self.scale) as u32,
                screen_height: (self.height * self.scale) as u32,
                cell_width: self.cell.width,
                cell_height: self.cell.height,
                padding_top: above,
                padding_bottom: below,
                padding_left: side,
                padding_right: side,
            })?;
            self.clicks.set_any_button_pressed(button.is_some());
            let mut event = mouse::Event::new()?;
            let position = mouse::Position {
                x: at.0 * self.scale,
                y: at.1 * self.scale,
            };
            event
                .set_action(action)
                .set_button(button)
                .set_mods(mods(held))
                .set_position(position);
            let mut bytes = vec![];
            self.clicks.encode_to_vec(&event, &mut bytes)?;
            Ok(bytes)
        };
        if let Ok(bytes) = tell() {
            self.program.write(bytes);
        }
    }

    pub fn wheel(&mut self, amount: f32, at: (f32, f32), held: Modifiers) {
        self.unscrolled += amount * 3.0 * self.scale / self.cell.height as f32;
        let lines = self.unscrolled.trunc();
        self.unscrolled -= lines;
        if lines == 0.0 {
            return;
        }
        let steps = lines.abs() as usize;
        if self.program_wants_mouse(held) {
            let button = if lines < 0.0 {
                mouse::Button::Four
            } else {
                mouse::Button::Five
            };
            for _ in 0..steps.div_ceil(3) {
                self.tell_mouse(mouse::Action::Press, Some(button), at, held);
            }
        } else if matches!(self.screen.active_screen(), Ok(Which::Alternate)) {
            let arrow: &[u8] = if lines < 0.0 { b"\x1b[A" } else { b"\x1b[B" };
            self.program.write(arrow.repeat(steps));
        } else {
            let _ = self
                .screen
                .scroll_viewport(ScrollViewport::Delta(lines as isize));
        }
    }

    fn scroll_to_end(&mut self) {
        let _ = self.screen.scroll_viewport(ScrollViewport::Bottom);
    }

    fn clear_selection(&mut self) {
        let _ = self.screen.set_selection(None);
    }

    pub fn selected(&self) -> Option<String> {
        let selection = self.screen.selection().ok()??;
        let read = || -> Result<Vec<u8>, Error> {
            let mut reader = Formatter::new(&self.screen)?;
            reader
                .set_format(Format::Plain)?
                .set_trim(true)?
                .set_unwrap(true)?
                .set_selection(Some(selection))?;
            Ok(reader.format_alloc(None)?.to_vec())
        };
        read()
            .ok()
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .filter(|text| !text.is_empty())
    }

    pub fn forget_selection(&mut self) {
        self.clear_selection();
    }

    fn link_at(&self, at: (f32, f32)) -> Option<String> {
        let spot = self.spot(at);
        let mut address = vec![0; 4096];
        let place = self.screen.grid_ref(Point::Viewport(spot)).ok()?;
        let hidden = place
            .hyperlink_uri(&mut address)
            .ok()
            .filter(|length| *length > 0);
        let hidden = hidden.and_then(|length| String::from_utf8(address[..length].to_vec()).ok());
        hidden
            .or_else(|| link_in(&self.line(spot.y), usize::from(spot.x)))
            .filter(|link| is_web(link))
    }

    // ---- drawing

    pub fn draw(&mut self, canvas: &mut PixmapMut, writer: &mut Writer, typed_into: bool) {
        let edge = if typed_into { DARK.caret } else { DARK.edge };
        draw_background(canvas, DARK.code_box, edge, self.scale);
        self.draw_bar(canvas, writer, edge);
        if self.draw_letters(canvas, writer, typed_into).is_err() {
            eprintln!("The terminal could not be drawn.");
        }
        let below =
            ((1.0 - self.shown()) * canvas.height() as f32) as usize * canvas.width() as usize * 4;
        if below > 0 {
            let pixels = canvas.data_mut();
            let kept = pixels.len() - below;
            pixels.copy_within(..kept, below);
            pixels[..below].fill(0);
        }
    }

    fn draw_bar(&mut self, canvas: &mut PixmapMut, writer: &mut Writer, edge: Color) {
        let s = self.scale;
        let rows = (BAR * s).round();
        draw_bar(canvas, rows as u32, DARK.background, edge, s);
        for (control, icon) in [
            (Control::Minimize, Icon::Dash),
            (Control::Close, Icon::Cross),
        ] {
            let is_hovered = self.pointed_at == Some(control);
            draw_control(canvas, control.area(), icon, is_hovered, s, &DARK);
        }
        let title = self.title.get_or_insert_with(|| {
            let name = vec![(self.ai.full_program().into(), Look::Normal)];
            writer.lay_out(&name, 14.0 * s, 600, WIDTH * s / 2.0)
        });
        let window = Window {
            x: (SIDE * s).round(),
            y: (9.0 * s).round(),
            top: 0.0,
            bottom: rows,
        };
        write(canvas, writer, title, &window, DARK.dim);
    }

    fn draw_letters(
        &mut self,
        canvas: &mut PixmapMut,
        writer: &mut Writer,
        typed_into: bool,
    ) -> Result<(), Error> {
        let Cell { width, height, .. } = self.cell;
        let fonts = self.fonts.get_or_insert_with(|| {
            FONTS
                .into_iter()
                .filter(|name| writer.first_installed(&[name]).is_some())
                .collect()
        });
        let (left, top) = (
            (SIDE * self.scale).round() as i32,
            (ABOVE * self.scale).round() as i32,
        );
        let whole = Window {
            x: 0.0,
            y: 0.0,
            top: 0.0,
            bottom: canvas.height() as f32,
        };
        let snapshot = self.picture.update(&self.screen)?;
        let colors = snapshot.colors()?;
        let mut rows = self.rows.update(&snapshot)?;
        let mut y = top;
        while let Some(row) = rows.next() {
            let selected = row.selection()?;
            let mut cells = self.cells.update(row)?;
            let (mut x, mut column) = (left, 0);
            while let Some(cell) = cells.next() {
                let style = cell.style()?;
                let (mut ink, mut behind) = (
                    cell.fg_color()?.unwrap_or(colors.foreground),
                    cell.bg_color()?,
                );
                if style.inverse {
                    (ink, behind) = (behind.unwrap_or(colors.background), Some(ink));
                }
                let is_selected = selected
                    .as_ref()
                    .is_some_and(|s| (s.start_x..=s.end_x).contains(&column));
                if is_selected {
                    paint(canvas, &whole, x, y, width, height, SELECTED);
                } else if let Some(behind) = behind.filter(|color| *color != PAPER) {
                    paint(canvas, &whole, x, y, width, height, color_of(behind));
                }
                if style.faint {
                    ink = between(ink, behind.unwrap_or(colors.background));
                }
                let ink = color_of(ink);
                let line = (self.scale.round() as u32).max(1);
                if style.underline != Underline::None {
                    paint(
                        canvas,
                        &whole,
                        x,
                        y + height as i32 - 2 * line as i32,
                        width,
                        line,
                        ink,
                    );
                }
                if style.strikethrough {
                    paint(canvas, &whole, x, y + height as i32 / 2, width, line, ink);
                }
                let text: String = cell.graphemes()?.into_iter().collect();
                if !style.invisible && !text.trim().is_empty() {
                    let window = Window {
                        x: x as f32,
                        y: y as f32,
                        top: y as f32,
                        bottom: y as f32 + height as f32,
                    };
                    let is_wide = cell.raw_cell()?.wide()? != CellWide::Narrow;
                    let kind = Letter {
                        text,
                        bold: style.bold,
                        italic: style.italic,
                        is_wide,
                    };
                    let shaped = self
                        .letters
                        .entry(kind)
                        .or_insert_with_key(|kind| shape(writer, fonts, self.cell, kind));
                    write(canvas, writer, shaped, &window, ink);
                }
                x += width as i32;
                column += 1;
            }
            y += height as i32;
        }
        let cursor = snapshot.cursor()?;
        if let Some(at) = cursor.viewport.filter(|_| cursor.visible) {
            let (x, y) = (
                left + i32::from(at.x) * width as i32,
                top + i32::from(at.y) * height as i32,
            );
            let bar = (2.0 * self.scale) as u32;
            if typed_into {
                paint(canvas, &whole, x, y, bar, height, DARK.caret);
            }
        }
        let bar = self.screen.scrollbar()?;
        if bar.offset + bar.len < bar.total {
            let room = canvas.height() as f32 - top as f32 - BELOW * self.scale;
            let long = (bar.len as f32 / bar.total as f32 * room).max(18.0 * self.scale);
            let from = bar.offset as f32 / (bar.total - bar.len) as f32 * (room - long);
            let x = canvas.width() as i32 - (10.0 * self.scale) as i32;
            paint(
                canvas,
                &whole,
                x,
                top + from as i32,
                (4.0 * self.scale) as u32,
                long as u32,
                SCROLL_BAR,
            );
        }
        Ok(())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.hooks_file);
    }
}

impl Talk {
    fn note(&mut self, said: &Value) -> Option<News> {
        let part = |name: &str| said[name].as_str().unwrap_or_default().to_owned();
        self.chat = part("session_id");
        self.record = PathBuf::from(part("transcript_path"));
        match (said["hook_event_name"].as_str()?, said["source"].as_str()) {
            ("SessionStart", Some(source @ ("clear" | "startup" | "resume"))) => {
                self.asked.clear();
                self.answer.clear();
                self.waits_for_answer = false;
                self.has_messages = source == "resume";
                None
            }
            ("UserPromptSubmit", _) => {
                self.has_messages = true;
                self.asked = part("prompt");
                self.answer.clear();
                self.waits_for_answer = true;
                Some(News::Asked)
            }
            ("Stop", _) => {
                self.answer = part("last_assistant_message");
                self.waits_for_answer = false;
                Some(News::Answered)
            }
            _ => None,
        }
    }

    /// No hook tells about Esc, but Claude Code writes it down in the chat.
    pub fn was_stopped_by_user(&self) -> bool {
        let record = std::fs::read(&self.record).unwrap_or_default();
        let record = String::from_utf8_lossy(&record);
        let mut messages = record
            .lines()
            .rev()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok());
        let last =
            messages.find(|entry| matches!(entry["type"].as_str(), Some("user" | "assistant")));
        last.is_some_and(|entry| {
            entry["message"]["content"]
                .to_string()
                .contains("[Request interrupted by user")
        })
    }
}

/// `before` is what stood on the caret's line, such as Claude Code's own prompt sign. The words must come
/// right after it: the same letters elsewhere on the screen prove nothing.
fn ends_with_words(text: &str, before: &str, words: &str) -> bool {
    let words: Vec<char> = words.chars().filter(|c| is_compared(*c)).collect();
    let end: String = words[words.len().saturating_sub(LETTERS_COMPARED)..]
        .iter()
        .collect();
    let is_there = match text.strip_suffix(&end) {
        Some(_) if words.len() > LETTERS_COMPARED => true,
        Some(rest) => !words.is_empty() && rest.ends_with(before),
        None => false,
    };
    let folded = text.rfind("[Pastedtext#").filter(|_| text.ends_with(']'));
    is_there || folded.is_some_and(|at| text[..at].ends_with(before))
}

/// Spaces, line breaks and drawn frames differ between what was typed and what Claude Code shows.
fn is_compared(letter: char) -> bool {
    !letter.is_whitespace() && !letter.is_control() && !('\u{2500}'..='\u{259f}').contains(&letter)
}

fn is_web(link: &str) -> bool {
    link.starts_with("https://") || link.starts_with("http://")
}

fn link_in(line: &str, column: usize) -> Option<String> {
    let letters: Vec<char> = line.chars().collect();
    let ends_link = |c: &char| c.is_whitespace() || "\"'<>()[]{}│`".contains(*c);
    if letters.get(column).is_none_or(ends_link) {
        return None;
    }
    let start = letters[..column]
        .iter()
        .rposition(ends_link)
        .map_or(0, |at| at + 1);
    let end = letters[column..]
        .iter()
        .position(ends_link)
        .map_or(letters.len(), |at| column + at);
    let word: String = letters[start..end].iter().collect();
    Some(
        word.trim_end_matches(['.', ',', ':', ';', '!', '?'])
            .to_owned(),
    )
    .filter(|word| is_web(word))
}

/// Signs like the pause sign are missing from most fonts for code, and would come out as a coloured picture
/// that is too wide. Pictures are right only where the program left room for them.
fn shape(writer: &mut Writer, fonts: &[&'static str], cell: Cell, letter: &Letter) -> Buffer {
    let mut shaped = |family: Family<'static>| {
        let mut buffer = Buffer::new(
            &mut writer.fonts,
            Metrics::new(cell.font, cell.height as f32),
        );
        let attrs = Attrs::new()
            .family(family)
            .weight(Weight(if letter.bold { 700 } else { 400 }))
            .style(if letter.italic {
                Slant::Italic
            } else {
                Slant::Normal
            });
        buffer.set_wrap(Wrap::None);
        buffer.set_text(&letter.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut writer.fonts, false);
        let mut glyphs = buffer.layout_runs().flat_map(|run| run.glyphs.iter());
        let is_from_family = glyphs.all(|glyph| {
            let face = writer.fonts.db().face(glyph.font_id);
            let is_it = |face: &cosmic_text::fontdb::FaceInfo| {
                face.families
                    .iter()
                    .any(|(name, _)| Family::Name(name) == family)
            };
            glyph.glyph_id != 0 && face.is_some_and(is_it)
        });
        (buffer, is_from_family)
    };
    let first = shaped(
        fonts
            .first()
            .map_or(Family::Monospace, |name| Family::Name(name)),
    );
    if first.1 || letter.is_wide {
        return first.0;
    }
    let others = fonts.iter().skip(1).map(|name| shaped(Family::Name(name)));
    others
        .into_iter()
        .find(|(_, is_from_family)| *is_from_family)
        .unwrap_or(first)
        .0
}

fn color_of(Rgb { r, g, b }: Rgb) -> Color {
    Color::rgb(r, g, b)
}

fn between(a: Rgb, b: Rgb) -> Rgb {
    let middle = |a: u8, b: u8| ((u16::from(a) * 3 + u16::from(b) * 2) / 5) as u8;
    Rgb {
        r: middle(a.r, b.r),
        g: middle(a.g, b.g),
        b: middle(a.b, b.b),
    }
}

fn mods(held: Modifiers) -> key::Mods {
    let all = [
        (held.shift, key::Mods::SHIFT),
        (held.ctrl, key::Mods::CTRL),
        (held.alt, key::Mods::ALT),
        (held.logo, key::Mods::SUPER),
        (held.caps_lock, key::Mods::CAPS_LOCK),
        (held.num_lock, key::Mods::NUM_LOCK),
    ];
    all.into_iter()
        .filter(|(held, _)| *held)
        .fold(key::Mods::empty(), |sum, (_, one)| sum | one)
}

fn which_key(pressed: Keysym, letter: Option<char>) -> key::Key {
    use key::Key;
    match pressed {
        Keysym::Return => Key::Enter,
        Keysym::KP_Enter => Key::NumpadEnter,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
        Keysym::Escape => Key::Escape,
        Keysym::Delete | Keysym::KP_Delete => Key::Delete,
        Keysym::Insert | Keysym::KP_Insert => Key::Insert,
        Keysym::Home | Keysym::KP_Home => Key::Home,
        Keysym::End | Keysym::KP_End => Key::End,
        Keysym::Page_Up | Keysym::KP_Page_Up => Key::PageUp,
        Keysym::Page_Down | Keysym::KP_Page_Down => Key::PageDown,
        Keysym::Up | Keysym::KP_Up => Key::ArrowUp,
        Keysym::Down | Keysym::KP_Down => Key::ArrowDown,
        Keysym::Left | Keysym::KP_Left => Key::ArrowLeft,
        Keysym::Right | Keysym::KP_Right => Key::ArrowRight,
        Keysym::F1 => Key::F1,
        Keysym::F2 => Key::F2,
        Keysym::F3 => Key::F3,
        Keysym::F4 => Key::F4,
        Keysym::F5 => Key::F5,
        Keysym::F6 => Key::F6,
        Keysym::F7 => Key::F7,
        Keysym::F8 => Key::F8,
        Keysym::F9 => Key::F9,
        Keysym::F10 => Key::F10,
        Keysym::F11 => Key::F11,
        Keysym::F12 => Key::F12,
        _ => match letter.map(|c| c.to_ascii_lowercase()) {
            Some(' ') => Key::Space,
            Some('[') => Key::BracketLeft,
            Some(']') => Key::BracketRight,
            Some('\\') => Key::Backslash,
            Some('/') => Key::Slash,
            Some('-') => Key::Minus,
            Some('=') => Key::Equal,
            Some(',') => Key::Comma,
            Some('.') => Key::Period,
            Some(';') => Key::Semicolon,
            Some('\'') => Key::Quote,
            Some('`') => Key::Backquote,
            Some(c @ 'a'..='z') => {
                Key::try_from(Key::A as i32 + (c as i32 - 'a' as i32)).unwrap_or(Key::Unidentified)
            }
            Some(c @ '0'..='9') => Key::try_from(Key::Digit0 as i32 + (c as i32 - '0' as i32))
                .unwrap_or(Key::Unidentified),
            _ => Key::Unidentified,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay_client_toolkit::reexports::calloop::channel;

    impl Terminal {
        fn lines(&self) -> Vec<String> {
            (0..u32::from(self.size.rows))
                .map(|y| self.line(y))
                .collect()
        }
    }

    fn running(script: &str) -> (Terminal, channel::Channel<Event>) {
        let (events, inbox) = channel::channel();
        let mut command = Command::new(std::env::var_os("SHELL").expect("SHELL is set"));
        command.args(["-c", script]);
        (
            Terminal::run(
                Ai::Claude,
                command,
                1,
                "/nonexistent".into(),
                520.0,
                1.0,
                &events,
            )
            .unwrap(),
            inbox,
        )
    }

    fn wait_until(terminal: &mut Terminal, what: impl Fn(&mut Terminal) -> bool) {
        let began = Instant::now();
        while !what(terminal) {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the screen says {:?}",
                terminal.lines()
            );
            terminal.read();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shows(terminal: &mut Terminal, words: &str) {
        wait_until(terminal, |terminal| {
            terminal.lines().join("\n").contains(words)
        });
    }

    fn press(keysym: Keysym, text: &str) -> KeyEvent {
        KeyEvent {
            time: 0,
            raw_code: 0,
            keysym,
            utf8: Some(text.to_owned()),
        }
    }

    #[test]
    fn fits_sixty_columns_beside_its_edges() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let size = size_for(TALLEST, scale, cell_at(scale));
            assert!(
                (60..=68).contains(&size.columns),
                "{} columns at {scale}",
                size.columns
            );
            assert!(
                (24..=28).contains(&size.rows),
                "{} rows at {scale}",
                size.rows
            );
        }
    }

    #[test]
    fn keys_arrive_as_a_terminal_would_send_them() {
        let (mut terminal, _inbox) = running("sleep 5");
        let none = Modifiers::default();
        let ctrl = Modifiers { ctrl: true, ..none };
        let shift = Modifiers {
            shift: true,
            ..none
        };
        let mut sent = |keysym, text: &str, held| {
            terminal
                .encoded_key(&press(keysym, text), held, false)
                .unwrap()
        };
        assert_eq!(sent(Keysym::a, "a", none), b"a");
        assert_eq!(sent(Keysym::A, "A", shift), b"A");
        assert_eq!(sent(Keysym::Return, "\r", none), b"\r");
        assert_eq!(sent(Keysym::BackSpace, "\x08", none), b"\x7f");
        assert_eq!(sent(Keysym::Up, "", none), b"\x1b[A");
        assert_eq!(sent(Keysym::Escape, "\x1b", none), b"\x1b");
        assert_eq!(sent(Keysym::c, "\x03", ctrl), b"\x03");
        assert_eq!(sent(Keysym::ISO_Left_Tab, "", shift), b"\x1b[Z");
        assert_eq!(sent(Keysym::eacute, "é", none), "é".as_bytes());
    }

    #[test]
    #[ignore]
    fn speed_of_the_terminal() {
        let (mut terminal, _inbox) = running(
            "for i in {1..60}; do print -P \"%F{green}line $i%f of a page of coloured words that fill it\"; done; sleep 9",
        );
        shows(&mut terminal, "line 60");
        let mut writer = Writer::new();
        let mut canvas = tiny_skia::Pixmap::new(540, 520).unwrap();
        terminal.fit(520.0, 1.0);
        std::thread::sleep(SLIDE);
        crate::tests::speed("terminal, whole page drawn", 100, || {
            canvas.fill(tiny_skia::Color::TRANSPARENT);
            terminal.draw(&mut canvas.as_mut(), &mut writer, true);
        });
        crate::tests::keep_picture("terminal", &canvas);
        crate::tests::speed("terminal, one line added", 100, || {
            terminal.screen.vt_write(b"\r\none more line of words");
            canvas.fill(tiny_skia::Color::TRANSPARENT);
            terminal.draw(&mut canvas.as_mut(), &mut writer, true);
        });
        let page = "words and more words on a line\r\n".repeat(2000);
        crate::tests::speed("terminal, 60 KB read", 30, || {
            terminal.screen.vt_write(page.as_bytes())
        });
        crate::tests::speed("terminal, news checked", 200, || drop(terminal.news()));
    }

    #[test]
    fn enter_follows_only_once_the_words_can_be_seen() {
        let (mut terminal, _inbox) = running("vared -p '> ' -c line; echo sent: $line");
        shows(&mut terminal, ">");
        terminal.say("open the door");
        wait_until(&mut terminal, |terminal| {
            assert_eq!(terminal.pass_on_words(), None);
            !terminal.has_words_to_pass_on()
        });
        shows(&mut terminal, "sent: open the door");
    }

    #[test]
    fn enter_is_not_pressed_while_a_question_hides_the_words() {
        let quiet = ":";
        let same_word_elsewhere = "(sleep 0.3; echo 'no new files yet') &";
        let clock = r"(for i in 7 8 9 10 11; do printf '\rworking %ss ' $i; sleep 0.2; done) &";
        for (meanwhile, words) in [(quiet, "no"), (same_word_elsewhere, "no"), (clock, "1")] {
            let script = format!(
                r"stty -echo; printf '\033[?2004hAllow this?\n'; {meanwhile}
                IFS= read -r line; echo approved"
            );
            let (mut terminal, _inbox) = running(&script);
            shows(&mut terminal, "Allow this?");
            terminal.say(words);
            let mut returned = None;
            while terminal.has_words_to_pass_on() {
                terminal.read();
                returned = terminal.pass_on_words();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                returned.as_deref(),
                Some(words),
                "while running {meanwhile}"
            );
            assert!(
                !terminal.lines().join("\n").contains("approved"),
                "while running {meanwhile}"
            );
        }
    }

    #[test]
    fn words_count_only_right_after_what_stood_before_the_caret() {
        assert!(ends_with_words("40tokens❯no", "❯", "no"));
        assert!(!ends_with_words("no❯", "❯", "no"));
        assert!(!ends_with_words("❯1.Yes2.no", "❯", "no"));
        assert!(ends_with_words("❯draftno", "❯draft", "no"));
        let long = "a message that is longer than what is compared";
        assert!(ends_with_words(
            &format!("❯{}", long.replace(' ', "")),
            "❯",
            long
        ));
        assert!(ends_with_words(
            "❯[Pastedtext#1+40lines]",
            "❯",
            "many\nlines"
        ));
        assert!(!ends_with_words(
            "❯[Pastedtext#1+40lines]",
            "❯[Pastedtext#1+40lines]",
            "many\nlines"
        ));
    }

    #[test]
    fn tells_a_chat_stopped_with_esc_from_one_that_was_cut_off() {
        let file =
            std::env::temp_dir().join(format!("quick-assistant-stopped-{}", std::process::id()));
        let talk = Talk {
            record: file.clone(),
            ..Talk::default()
        };
        let asked = r#"{"type":"user","message":{"content":"count to ten"}}"#;
        let stopped = r#"{"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#;
        std::fs::write(&file, format!("{asked}\n")).unwrap();
        assert!(!talk.was_stopped_by_user());
        std::fs::write(
            &file,
            format!("{asked}\n{stopped}\n{{\"type\":\"system\"}}\n"),
        )
        .unwrap();
        assert!(talk.was_stopped_by_user());
        std::fs::write(&file, format!("{stopped}\n{asked}\n")).unwrap();
        assert!(!talk.was_stopped_by_user());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn dragging_selects_and_the_wheel_shows_earlier_lines() {
        let (mut terminal, _inbox) = running("seq 1 200; printf 'first second'; sleep 5");
        shows(&mut terminal, "first second");
        let row = terminal
            .lines()
            .iter()
            .position(|line| line.contains("first second"))
            .unwrap();
        let at = |column: usize| {
            (
                SIDE + column as f32 * 8.0 + 4.0,
                ABOVE + (row as f32 + 0.5) * terminal.cell.height as f32,
            )
        };
        let (from, to) = (at(6), at(11));
        terminal.mouse_down(from, Modifiers::default());
        assert!(terminal.mouse_moved(to, Modifiers::default(), true));
        assert_eq!(terminal.mouse_up(to, Modifiers::default()), None);
        assert_eq!(terminal.selected().as_deref(), Some("second"));
        terminal.wheel(-150.0, from, Modifiers::default());
        assert!(!terminal.lines().join("\n").contains("first second"));
    }

    #[test]
    fn minimizing_keeps_the_program_running() {
        let (mut terminal, _inbox) = running("sleep .3; printf 'still here'; sleep 5");
        terminal.minimize();
        std::thread::sleep(SLIDE);
        assert_eq!(terminal.shown(), 0.0);
        shows(&mut terminal, "still here");
        assert!(terminal.bring_back());
        std::thread::sleep(SLIDE);
        assert_eq!(terminal.shown(), 1.0);
        assert!(!terminal.bring_back());
    }

    #[test]
    fn the_bar_is_not_part_of_the_text() {
        for control in Control::ALL {
            let area = control.area();
            let middle = (area.x + area.w / 2.0, area.y + area.h / 2.0);
            assert_eq!(Control::at(middle), Some(control));
            assert!(is_on_bar(middle));
        }
        assert_eq!(Control::at((SIDE, BAR / 2.0)), None);
        assert!(!is_on_bar((SIDE, ABOVE)));
    }

    #[test]
    fn finds_the_web_address_under_the_mouse() {
        let line = "see (https://a.b/c?d=1). Or file:///etc";
        assert_eq!(link_in(line, 10).as_deref(), Some("https://a.b/c?d=1"));
        assert_eq!(link_in(line, 1), None);
        assert_eq!(link_in(line, 33), None);
    }

    #[test]
    fn hooks_tell_what_was_asked_and_answered() {
        let mut talk = Talk::default();
        talk.note(
            &json!({"hook_event_name": "SessionStart", "source": "startup", "session_id": "a"}),
        );
        talk.note(&json!({"hook_event_name": "UserPromptSubmit", "session_id": "a", "prompt": "6 times 7?"}));
        assert!(talk.waits_for_answer);
        talk.note(
            &json!({"hook_event_name": "Stop", "session_id": "a", "last_assistant_message": "42"}),
        );
        assert_eq!(
            (
                talk.asked.as_str(),
                talk.answer.as_str(),
                talk.waits_for_answer
            ),
            ("6 times 7?", "42", false)
        );
        talk.note(
            &json!({"hook_event_name": "SessionStart", "source": "clear", "session_id": "b"}),
        );
        assert_eq!(
            (talk.chat.as_str(), talk.asked.as_str(), talk.has_messages),
            ("b", "", false)
        );
        talk.note(
            &json!({"hook_event_name": "SessionStart", "source": "resume", "session_id": "c"}),
        );
        assert_eq!((talk.chat.as_str(), talk.has_messages), ("c", true));
    }
}
