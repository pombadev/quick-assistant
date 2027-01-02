use crate::changes::{Line, Shade};
use crate::colors::{Colors, DARK};
use crate::robot::rounded;
use crate::text::{Look, Pieces, Window, Writer, paint, read_marks, size_of, write};
use cosmic_text::{
    Action, Buffer, Color, Cursor, Edit, Editor, Metrics, Motion, Selection, Shaping, Wrap,
};
use std::rc::Rc;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

pub const WIDTH: f32 = 540.0;
const PADDING: f32 = 24.0;
const GAP: f32 = 12.0;
const CORNER: f32 = 22.0;
const TALLEST_TALK: f32 = 440.0;
const BUBBLE_SIDE: f32 = 14.0;
const BUBBLE_TOP: f32 = 8.0;
const BUBBLE_CORNER: f32 = 16.0;
const LONGEST_QUESTION: usize = 1000;
const TALLEST_INPUT: f32 = 116.0;
const TALLEST_DETAIL: f32 = 200.0;
const DETAIL_LINE: f32 = 20.0;
const SETTING_SIDE: f32 = 16.0;
const PILL: f32 = 32.0;
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Yes,
    No,
    Pick(usize),
    Confirm,
    Back,
    StopListening,
    Interrupt,
    EndConversation,
    Stop,
    NewChat,
    OpenTerminal,
    /// Brings back the minimized terminal.
    ShowTerminal,
    Job(u64),
    /// Leaves out one of the things that go along with the question.
    Detach(usize),
    /// Asks this right away.
    Ready(&'static str),
    AskToUndo,
    Undo,
    KeepChanges,
    Close,
    Fold,
    Download,
    StopDownload,
    LeaveDownload,
    /// The next question at the first start.
    Next,
    /// Uses this choice of this setting, both counted from the top.
    Set(usize, usize),
}

/// One line of the settings screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Words {
        label: String,
        value: String,
    },
    Choice {
        label: String,
        about: String,
        choices: Vec<Choice>,
    },
    Switch {
        label: String,
        about: String,
        on: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub lit: bool,
    pub off: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub label: String,
    pub press: Press,
    pub main: bool,
    /// The key that does the same, shown small next to the label.
    pub key: &'static str,
    pub off: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Number(usize),
    Dot,
    Tick(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub label: String,
    pub about: String,
    pub mark: Mark,
    pub lit: bool,
}

/// How another job is doing, shown as a colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    NeedsYou,
    Working,
    Done,
}

impl Sign {
    fn color(self, colors: &Colors) -> Color {
        match self {
            Self::NeedsYou => colors.warning,
            Self::Working => colors.caret,
            Self::Done => colors.added,
        }
    }
}

/// Another job, on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub number: u64,
    pub label: String,
    pub state: &'static str,
    pub sign: Option<Sign>,
}

impl Button {
    pub fn new(label: &str, press: Press) -> Self {
        Self {
            label: label.to_owned(),
            press,
            main: false,
            key: "",
            off: false,
        }
    }
}

#[derive(Default, Clone, PartialEq)]
pub struct Content {
    pub can_fold: bool,
    pub has_minimized_terminal: bool,
    pub jobs: Vec<Row>,
    /// What was said in this chat before, above the current question and scrolled along with the answer.
    pub past: Rc<Vec<(String, String)>>,
    /// What the AI is doing or what went wrong, at the end of the talk.
    pub status: String,
    /// What goes along with the question that is being typed.
    pub attached: Vec<String>,
    pub asked: String,
    pub headline: String,
    pub answer: String,
    pub step: String,
    pub earlier: Vec<(String, String)>,
    pub detail: Vec<Line>,
    pub note: String,
    pub options: Vec<Opt>,
    pub settings: Vec<Setting>,
    pub buttons: Vec<Button>,
    pub beside_buttons: String,
    /// At the right end of the buttons.
    pub count: String,
    pub typing: bool,
    /// The field is above the choices and the buttons, with these words under it.
    pub field_first: bool,
    pub below_field: String,
    /// Shown while nothing is typed, instead of the usual words.
    pub hint: &'static str,
    pub wants_yes: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn holds(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

struct DetailRow {
    buffer: Buffer,
    top: f32,
    height: f32,
    color: Color,
}

/// The exact command or change, kept laid out because it can be thousands of lines.
#[derive(Default)]
struct Detail {
    lines: Vec<Line>,
    scale: f32,
    rows: Vec<DetailRow>,
    full: f32,
    scroll: f32,
    seen_to_end: bool,
}

/// One message in its bubble. Its place is counted from the top of the talk.
struct Said {
    buffer: Buffer,
    bubble: Area,
    color: Color,
    fill: [u8; 4],
}

impl Said {
    fn bottom(&self) -> f32 {
        self.bubble.y + self.bubble.h
    }
}

/// What was said before, kept laid out because it only ever gets longer.
#[derive(Default)]
struct Past {
    talk: Rc<Vec<(String, String)>>,
    scale: f32,
    said: Vec<Said>,
    full: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum From {
    User,
    Ai,
    /// Not the AI's words, but news about them.
    Assistant,
}

impl From {
    /// Room below. A question stays close to its answer.
    fn gap(self) -> f32 {
        if self == Self::User { 8.0 } else { 16.0 }
    }
}

/// Something in the settings that can be clicked.
struct Setter {
    area: Area,
    press: Press,
    look: SetterLook,
}

enum SetterLook {
    Pill { label: Buffer, lit: bool, off: bool },
    Switch { whole: Area, on: bool },
}

struct Block {
    area: Area,
    buffer: Buffer,
    color: Color,
}

pub struct Card {
    pub content: Content,
    colors: &'static Colors,
    pub has_keyboard: bool,
    /// The keys go to the terminal instead of the box.
    pub terminal_has_keys: bool,
    pub writer: Writer,
    input: Editor<'static>,
    scale: f32,
    blocks: Vec<Block>,
    past: Past,
    asked: Option<Said>,
    answer: Option<Said>,
    status: Option<Said>,
    /// Where the talk is seen, and how tall all of it is.
    talk: Option<(Area, f32)>,
    code_box: Option<Area>,
    detail: Detail,
    dividers: Vec<f32>,
    jobs: Vec<(Area, Row)>,
    /// Each with the spot that leaves it out.
    attached: Vec<(Area, Area)>,
    options: Vec<(Area, Opt)>,
    /// The boxes behind the settings, and what can be clicked in them.
    settings: Vec<Area>,
    setters: Vec<Setter>,
    buttons: Vec<(Area, Buffer, Option<Buffer>, Button)>,
    field: Option<Area>,
    close: Area,
    fold: Option<Area>,
    terminal: Option<Area>,
    height: f32,
    scroll: f32,
    /// The user looks at another part of the talk than the current question.
    has_scrolled: bool,
    mouse: Option<(f32, f32)>,
    selecting: bool,
}

impl Card {
    pub fn new() -> Self {
        let mut writer = Writer::new();
        let input = Editor::new(Buffer::new(&mut writer.fonts, Metrics::new(16.0, 23.0)));
        let mut card = Self {
            content: Content::default(),
            colors: &DARK,
            has_keyboard: false,
            terminal_has_keys: false,
            writer,
            input,
            scale: 1.0,
            blocks: vec![],
            past: Past::default(),
            asked: None,
            answer: None,
            status: None,
            talk: None,
            code_box: None,
            detail: Detail::default(),
            dividers: vec![],
            jobs: vec![],
            attached: vec![],
            options: vec![],
            settings: vec![],
            setters: vec![],
            buttons: vec![],
            field: None,
            close: Area::default(),
            fold: None,
            terminal: None,
            height: 0.0,
            scroll: 0.0,
            has_scrolled: false,
            mouse: None,
            selecting: false,
        };
        card.clear_input();
        card
    }

    pub fn colors(&self) -> &'static Colors {
        self.colors
    }

    pub fn use_colors(&mut self, colors: &'static Colors) {
        self.colors = colors;
        // What is kept laid out has its colours in it.
        self.past.scale = 0.0;
        self.detail.scale = 0.0;
    }

    pub fn typed(&self) -> String {
        self.input.with_buffer(|buffer| {
            buffer
                .lines
                .iter()
                .map(|line| line.text())
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_owned()
        })
    }

    pub fn is_empty(&self) -> bool {
        self.typed().is_empty()
    }

    pub fn clear_input(&mut self) {
        let attrs = self.writer.attrs(400);
        self.input.set_selection(Selection::None);
        self.input.set_cursor(Cursor::new(0, 0));
        self.input
            .with_buffer_mut(|buffer| buffer.set_text("", &attrs, Shaping::Advanced, None));
    }

    /// Back to the current question and its answer.
    pub fn scroll_to_top(&mut self) {
        self.scroll = 0.0;
        self.has_scrolled = false;
    }

    /// Places everything and returns how tall the card has to be, in screen units.
    pub fn lay_out(&mut self, scale: f32) -> u32 {
        self.scale = scale;
        let s = scale;
        let inner = WIDTH - PADDING * 2.0;
        let mut content = self.content.clone();
        let mut y = PADDING - 4.0;
        self.blocks.clear();
        self.close = Area {
            x: WIDTH - 42.0,
            y: 10.0,
            w: 30.0,
            h: 30.0,
        };
        self.fold = content.can_fold.then_some(Area {
            x: self.close.x - 32.0,
            ..self.close
        });
        let beside = self.fold.unwrap_or(self.close);
        self.terminal = content.has_minimized_terminal.then_some(Area {
            x: beside.x - 32.0,
            ..beside
        });
        let controls = self.terminal.unwrap_or(beside).x;
        let beside_controls = controls - PADDING - 4.0;

        self.dividers.clear();
        self.jobs.clear();
        for row in std::mem::take(&mut content.jobs) {
            // The first row makes room for the closing cross.
            let right = if self.jobs.is_empty() {
                controls - 4.0
            } else {
                WIDTH - PADDING + 10.0
            };
            let area = Area {
                x: PADDING - 10.0,
                y,
                w: right - PADDING + 10.0,
                h: 30.0,
            };
            self.add_text(
                vec![(row.state.into(), Look::Normal)],
                14.0,
                400,
                row.sign
                    .map_or(self.colors.dim, |sign| sign.color(self.colors)),
                y + 5.5,
                120.0,
            );
            let state = self.blocks.last_mut().map_or(0.0, |block| {
                block.area.x = right - 10.0 - block.area.w;
                block.area.x
            });
            self.add_line(
                &row.label,
                15.0,
                self.colors.dim,
                (PADDING + 18.0, y + 5.0),
                state - PADDING - 34.0,
            );
            self.jobs.push((area, row));
            y += 32.0;
        }
        let has_jobs = !self.jobs.is_empty();
        if has_jobs {
            y += 6.0;
            self.dividers.push(y);
            y += GAP + 2.0;
        }

        if !content.step.is_empty() {
            self.add_text(
                vec![(content.step.clone(), Look::Normal)],
                15.0,
                400,
                self.colors.dim,
                y - 1.0,
                80.0,
            );
        }
        // The talk has the full width, so it starts below the cross.
        let top_of_talk = if has_jobs {
            y
        } else {
            self.close.y + self.close.h + 6.0
        };
        let below_talk = self.lay_out_talk(&content, top_of_talk);
        if self.talk.is_some() {
            y = below_talk;
        }
        let mut under_earlier = None;
        for (question, answer) in std::mem::take(&mut content.earlier) {
            let pieces = vec![
                (format!("{question} "), Look::Normal),
                (answer, Look::Strong),
            ];
            y = self.add_text(pieces, 15.0, 400, self.colors.dim, y, inner) + 4.0;
            under_earlier = Some(y + 5.0);
        }
        if let Some(divider) = under_earlier {
            self.dividers.push(divider);
            y += GAP + 5.0;
        }
        if !content.headline.is_empty() {
            let room = if self.talk.is_none() && !has_jobs {
                beside_controls
            } else {
                inner
            };
            y = self.add_text(
                vec![(content.headline.clone(), Look::Normal)],
                20.0,
                600,
                self.colors.text,
                y,
                room,
            ) + GAP;
        }

        self.code_box = None;
        if !content.detail.is_empty() {
            self.lay_out_detail(&content.detail, inner - 28.0);
            let height = self.detail.full.min(TALLEST_DETAIL);
            self.code_box = Some(Area {
                x: PADDING,
                y,
                w: inner,
                h: height + 20.0,
            });
            y += height + 20.0 + GAP;
            if self.detail.full > height {
                let words = match self.detail.rows_below() {
                    0 => "That is all of it".to_owned(),
                    1 => "1 more line, scroll to read it".to_owned(),
                    more => format!("{more} more lines, scroll to read them"),
                };
                y = self.add_text(
                    vec![(words, Look::Normal)],
                    14.0,
                    400,
                    self.colors.dim,
                    y - 4.0,
                    inner,
                ) + GAP;
            }
        }
        if !content.note.is_empty() {
            y = self.add_text(
                vec![(content.note.clone(), Look::Normal)],
                15.0,
                400,
                self.colors.dim,
                y - 2.0,
                inner,
            ) + GAP;
        }

        self.field = None;
        self.attached.clear();
        if content.typing && content.field_first {
            y = self.lay_out_field(&content.attached, y, beside_controls);
            if !content.below_field.is_empty() {
                y = self.add_text(
                    read_marks(&content.below_field),
                    15.0,
                    400,
                    self.colors.dim,
                    y - 3.0,
                    inner,
                ) + GAP;
            }
        }

        self.options.clear();
        for option in content.options {
            let top = y;
            let label = vec![(option.label.clone(), Look::Normal)];
            let mut texts = vec![(label, 16.0, 600, self.colors.text)];
            if !option.about.is_empty() {
                texts.push((
                    vec![(option.about.clone(), Look::Normal)],
                    14.5,
                    400,
                    self.colors.dim,
                ));
            }
            y += 9.0;
            for (pieces, size, weight, color) in texts {
                y = self.add_text(pieces, size, weight, color, y, inner - 56.0);
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x += 42.0;
                }
            }
            let mark = match option.mark {
                Mark::Number(number) => number.to_string(),
                Mark::Dot => "•".into(),
                Mark::Tick(_) => String::new(),
            };
            if !mark.is_empty() {
                let color = if option.lit {
                    self.colors.caret
                } else {
                    self.colors.dim
                };
                self.add_text(
                    vec![(mark, Look::Normal)],
                    16.0,
                    600,
                    color,
                    top + 9.0,
                    24.0,
                );
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x += 16.0;
                }
            }
            y += 10.0;
            self.options.push((
                Area {
                    x: PADDING,
                    y: top,
                    w: inner,
                    h: y - top,
                },
                option,
            ));
            y += 6.0;
        }
        if !self.options.is_empty() {
            y += GAP - 6.0;
        }

        self.settings.clear();
        self.setters.clear();
        for (at, setting) in content.settings.iter().enumerate() {
            y = self.lay_out_setting(at, setting, y) + 8.0;
        }
        if !self.settings.is_empty() {
            y += GAP - 8.0;
        }

        self.buttons.clear();
        if !content.buttons.is_empty() {
            let alone = y < PADDING;
            let right = if alone {
                controls - 8.0
            } else {
                WIDTH - PADDING
            };
            if alone {
                self.move_controls(y + (40.0 - self.close.h) / 2.0);
            }
            let mut x = PADDING;
            for button in content.buttons {
                let pieces: Pieces = vec![(shorten(&button.label, 56), Look::Normal)];
                let buffer = self.writer.lay_out(&pieces, 15.0 * s, 600, inner * s);
                let key = (!button.key.is_empty()).then(|| {
                    self.writer.lay_out(
                        &vec![(button.key.into(), Look::Normal)],
                        13.5 * s,
                        500,
                        inner * s,
                    )
                });
                let w = size_of(&buffer).0 / s
                    + key.as_ref().map_or(0.0, |key| size_of(key).0 / s + 8.0)
                    + 32.0;
                if x > PADDING && x + w > right {
                    x = PADDING;
                    y += 48.0;
                }
                self.buttons
                    .push((Area { x, y, w, h: 40.0 }, buffer, key, button));
                x += w + 8.0;
            }
            if !content.beside_buttons.is_empty() {
                let words = vec![(content.beside_buttons.clone(), Look::Normal)];
                self.add_text(
                    words,
                    14.0,
                    400,
                    self.colors.dim,
                    y + 10.0,
                    WIDTH - PADDING - x,
                );
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x = x + 4.0;
                }
            }
            if !content.count.is_empty() {
                self.add_text(
                    vec![(content.count.clone(), Look::Normal)],
                    14.5,
                    400,
                    self.colors.dim,
                    y + 10.0,
                    inner,
                );
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x = WIDTH - PADDING - block.area.w;
                }
            }
            y += 40.0 + GAP;
        }

        if content.typing && !content.field_first {
            y = self.lay_out_field(&content.attached, y, beside_controls);
        }
        self.height = y - GAP + PADDING - 4.0;
        self.height.ceil() as u32
    }

    fn lay_out_setting(&mut self, at: usize, setting: &Setting, top: f32) -> f32 {
        let (left, right) = (PADDING + SETTING_SIDE, WIDTH - PADDING - SETTING_SIDE);
        let mut y = top + 11.0;
        match setting {
            Setting::Words { label, value } => {
                let change = self.add_pill("Change", (0.0, top + 7.0), Press::Set(at, 0));
                change.area.x = right + 6.0 - change.area.w;
                let end = change.area.x;
                self.add_line(label, 16.0, self.colors.dim, (left, y), 200.0);
                let after = self.blocks.last().map_or(left, |b| b.area.x + b.area.w);
                self.add_line(
                    value,
                    16.0,
                    self.colors.text,
                    (after + 8.0, y),
                    end - after - 20.0,
                );
                y = top + 46.0;
            }
            Setting::Choice {
                label,
                about,
                choices,
            } => {
                y = self.add_setting_text(label, about, y, right - left) + 9.0;
                let mut x = left;
                for (number, choice) in choices.iter().enumerate() {
                    let pill = self.add_pill(&choice.label, (x, y), Press::Set(at, number));
                    if x > left && x + pill.area.w > right {
                        (x, y) = (left, y + PILL + 6.0);
                        (pill.area.x, pill.area.y) = (x, y);
                    }
                    if let SetterLook::Pill { lit, off, .. } = &mut pill.look {
                        (*lit, *off) = (choice.lit, choice.off);
                    }
                    x += pill.area.w + 6.0;
                }
                y += PILL + 13.0;
            }
            Setting::Switch { label, about, on } => {
                y = self.add_setting_text(label, about, y, right - left - 62.0) + 12.0;
                let whole = Area {
                    x: PADDING,
                    y: top,
                    w: WIDTH - PADDING * 2.0,
                    h: y - top,
                };
                self.setters.push(Setter {
                    area: Area {
                        x: right - 42.0,
                        y: (top + y) / 2.0 - 12.0,
                        w: 42.0,
                        h: 24.0,
                    },
                    press: Press::Set(at, usize::from(!on)),
                    look: SetterLook::Switch { whole, on: *on },
                });
            }
        }
        self.settings.push(Area {
            x: PADDING,
            y: top,
            w: WIDTH - PADDING * 2.0,
            h: y - top,
        });
        y
    }

    fn add_setting_text(&mut self, label: &str, about: &str, mut y: f32, width: f32) -> f32 {
        for (text, size, weight, color) in [
            (label, 16.0, 600, self.colors.text),
            (about, 14.5, 400, self.colors.dim),
        ] {
            if !text.is_empty() {
                let pieces = vec![(text.to_owned(), Look::Normal)];
                y = self.add_text(pieces, size, weight, color, y, width);
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x += SETTING_SIDE;
                }
            }
        }
        y
    }

    fn add_pill(&mut self, label: &str, (x, y): (f32, f32), press: Press) -> &mut Setter {
        let pieces = vec![(label.to_owned(), Look::Normal)];
        let s = self.scale;
        let label = self.writer.lay_out(&pieces, 14.5 * s, 600, WIDTH * s);
        self.setters.push(Setter {
            area: Area {
                x,
                y,
                w: size_of(&label).0 / s + 26.0,
                h: PILL,
            },
            press,
            look: SetterLook::Pill {
                label,
                lit: false,
                off: false,
            },
        });
        self.setters.last_mut().expect("one was just added")
    }

    fn draw_settings(&mut self, canvas: &mut PixmapMut) {
        let s = self.scale;
        for area in &self.settings {
            fill_round(canvas, *area, 12.0, self.colors.option, s);
        }
        for setter in &mut self.setters {
            let area = setter.area;
            let hovered = self
                .mouse
                .is_some_and(|mouse| setter_area(setter).holds(mouse));
            match &mut setter.look {
                SetterLook::Pill { label, lit, off } => {
                    let (fill, ink) = match (*lit, *off) {
                        (true, _) => (self.colors.lit, self.colors.on_lit),
                        (_, true) => (self.colors.option, self.colors.off),
                        _ if hovered => (self.colors.button_hover, self.colors.text),
                        _ => (self.colors.button, self.colors.text),
                    };
                    if *off {
                        fill_round(canvas, area, PILL / 2.0, self.colors.button, s);
                        let inside = Area {
                            x: area.x + 1.0,
                            y: area.y + 1.0,
                            w: area.w - 2.0,
                            h: area.h - 2.0,
                        };
                        fill_round(canvas, inside, PILL / 2.0 - 1.0, fill, s);
                    } else {
                        fill_round(canvas, area, PILL / 2.0, fill, s);
                    }
                    let inside = Area {
                        x: area.x + 13.0,
                        y: area.y + 5.5,
                        ..area
                    };
                    write(
                        canvas,
                        &mut self.writer,
                        label,
                        &window(inside, s, 0.0),
                        ink,
                    );
                }
                SetterLook::Switch { on, .. } => {
                    let fill = match (*on, hovered) {
                        (true, _) => self.colors.lit,
                        (false, true) => self.colors.button_hover,
                        (false, false) => self.colors.switched_off,
                    };
                    fill_round(canvas, area, 12.0, fill, s);
                    let knob_fill = if *on {
                        self.colors.on_lit.as_rgba()
                    } else {
                        self.colors.knob_off
                    };
                    let knob = Area {
                        x: area.x + if *on { 21.0 } else { 3.0 },
                        y: area.y + 3.0,
                        w: 18.0,
                        h: 18.0,
                    };
                    fill_round(canvas, knob, 9.0, knob_fill, s);
                }
            }
        }
    }

    /// The field to type in, below what goes along with the question.
    fn lay_out_field(&mut self, attached: &[String], mut y: f32, beside_controls: f32) -> f32 {
        let (s, inner) = (self.scale, WIDTH - PADDING * 2.0);
        for (at, label) in attached.iter().enumerate() {
            let area = Area {
                x: PADDING,
                y,
                w: inner,
                h: 36.0,
            };
            self.add_line(
                label,
                15.0,
                self.colors.dim,
                (area.x + 14.0, y + 8.0),
                inner - 58.0,
            );
            self.attached.push((
                area,
                Area {
                    x: area.x + area.w - 34.0,
                    y: y + 3.0,
                    w: 30.0,
                    h: 30.0,
                },
            ));
            y += if at + 1 == attached.len() { 44.0 } else { 40.0 };
        }
        let alone = y < PADDING;
        let across = if alone { beside_controls - 4.0 } else { inner };
        let fonts = &mut self.writer.fonts;
        let tall = self.input.with_buffer_mut(|buffer| {
            buffer.set_metrics(Metrics::new(16.0 * s, (23.0 * s).round()));
            buffer.set_wrap(Wrap::WordOrGlyph);
            buffer.set_size(Some((across - 28.0) * s), None);
            buffer.shape_until_scroll(fonts, false);
            (size_of(buffer).1 / s).clamp(23.0, TALLEST_INPUT)
        });
        let (width, height) = ((across - 28.0) * s, tall * s);
        self.input
            .with_buffer_mut(|buffer| buffer.set_size(Some(width), Some(height + 1.0)));
        self.input.shape_as_needed(fonts, false);
        let area = Area {
            x: PADDING,
            y,
            w: across,
            h: tall + 22.0,
        };
        if alone {
            self.move_controls(area.y + (area.h - self.close.h) / 2.0);
        }
        self.field = Some(area);
        y + area.h + GAP
    }

    fn move_controls(&mut self, y: f32) {
        self.close.y = y;
        for control in [&mut self.fold, &mut self.terminal].into_iter().flatten() {
            control.y = y;
        }
    }

    fn lay_out_detail(&mut self, lines: &[Line], width: f32) {
        let s = self.scale;
        if self.detail.lines != lines || self.detail.scale != s {
            let is_new = self.detail.lines != lines;
            let mut top = 0.0;
            let rows = lines.iter().map(|line| {
                let buffer = self.writer.lay_out(
                    &vec![(line.text.clone(), Look::Code)],
                    14.0 * s,
                    400,
                    width * s,
                );
                let height = (size_of(&buffer).1 / s).max(DETAIL_LINE);
                let color = match line.shade {
                    Shade::Plain => self.colors.text,
                    Shade::Dim => self.colors.dim,
                    Shade::Removed => self.colors.removed,
                    Shade::Added => self.colors.added,
                };
                top += height;
                DetailRow {
                    buffer,
                    top: top - height,
                    height,
                    color,
                }
            });
            self.detail.rows = rows.collect();
            self.detail.full = top;
            self.detail.lines = lines.to_vec();
            self.detail.scale = s;
            if is_new {
                self.detail.scroll = 0.0;
                self.detail.seen_to_end = false;
            }
        }
        self.detail.scroll_by(0.0);
    }

    /// Whether all of these lines have been on the card, including the ones that had to be scrolled to.
    pub fn has_shown_all(&self, lines: &[Line]) -> bool {
        lines.is_empty() || (self.detail.lines == lines && self.detail.seen_to_end)
    }

    pub fn forget_detail(&mut self) {
        self.detail = Detail::default();
    }

    pub fn has_more_detail(&self) -> bool {
        self.code_box.is_some() && self.detail.full > TALLEST_DETAIL
    }

    /// What was said: the user on the right, the AI on the left, the newest at the bottom.
    /// A long answer is shown from its question on.
    fn lay_out_talk(&mut self, content: &Content, y: f32) -> f32 {
        let earlier = self.answer.take().map(|said| said.buffer);
        (self.asked, self.status, self.talk) = (None, None, None);
        if self.past.scale != self.scale || !content.past.starts_with(&self.past.talk) {
            self.past = Past {
                scale: self.scale,
                ..Past::default()
            };
        }
        for (asked, answer) in &content.past[self.past.talk.len()..] {
            for (words, from) in [(asked, From::User), (answer, From::Ai)] {
                if let Some(said) = self.lay_out_said(words, from, self.past.full, None) {
                    self.past.full = said.bottom() + from.gap();
                    self.past.said.push(said);
                }
            }
        }
        self.past.talk = content.past.clone();

        let current = self.past.full;
        let mut top = current;
        self.asked = self.lay_out_said(&content.asked, From::User, top, None);
        top = self
            .asked
            .as_ref()
            .map_or(top, |said| said.bottom() + From::User.gap());
        self.answer = self.lay_out_said(&content.answer, From::Ai, top, earlier);
        top = self
            .answer
            .as_ref()
            .map_or(top, |said| said.bottom() + From::User.gap());
        self.status = self.lay_out_said(&content.status, From::Assistant, top, None);
        let last = [&self.status, &self.answer, &self.asked]
            .into_iter()
            .flatten()
            .next();
        let Some(full) = last.map(Said::bottom) else {
            self.scroll_to_top();
            return y;
        };
        let area = Area {
            x: PADDING,
            y,
            w: WIDTH - PADDING * 2.0,
            h: full.min(TALLEST_TALK),
        };
        let wanted = if self.has_scrolled {
            self.scroll
        } else {
            current
        };
        self.scroll = wanted.clamp(0.0, (full - area.h).max(0.0));
        self.talk = Some((area, full));
        y + area.h + GAP
    }

    fn lay_out_said(
        &mut self,
        words: &str,
        from: From,
        top: f32,
        earlier: Option<Buffer>,
    ) -> Option<Said> {
        if words.trim().is_empty() {
            return None;
        }
        let s = self.scale;
        let widest = WIDTH - PADDING * 2.0;
        let (pieces, room, color, fill) = match from {
            From::User => (
                vec![(shorten(words, LONGEST_QUESTION), Look::Normal)],
                widest * 0.8,
                self.colors.text,
                self.colors.own_bubble,
            ),
            From::Ai => (
                read_marks(words),
                widest,
                self.colors.text,
                self.colors.bubble,
            ),
            From::Assistant => (
                vec![(words.to_owned(), Look::Normal)],
                widest,
                self.colors.dim,
                self.colors.bubble,
            ),
        };
        let buffer = self.writer.lay_out_again(
            earlier,
            &pieces,
            16.0 * s,
            400,
            (room - BUBBLE_SIDE * 2.0) * s,
        );
        let (w, h) = size_of(&buffer);
        let (w, h) = ((w / s).ceil() + BUBBLE_SIDE * 2.0, h / s + BUBBLE_TOP * 2.0);
        let x = if from == From::User { widest - w } else { 0.0 };
        Some(Said {
            buffer,
            bubble: Area { x, y: top, w, h },
            color,
            fill,
        })
    }

    /// As much of the text as fits on one line.
    fn add_line(&mut self, text: &str, size: f32, color: Color, (x, y): (f32, f32), width: f32) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let length = text.chars().count();
        let mut fits = (width / size * 2.6) as usize;
        loop {
            let line = if length > fits {
                shorten(&text, fits)
            } else {
                text.clone()
            };
            self.add_text(vec![(line, Look::Normal)], size, 400, color, y, WIDTH * 3.0);
            let Some(block) = self.blocks.last_mut() else {
                return;
            };
            block.area.x = x;
            if block.area.w <= width || fits < 4 {
                return;
            }
            fits = fits.min(length) * 9 / 10;
            self.blocks.pop();
        }
    }

    fn add_text(
        &mut self,
        pieces: Pieces,
        size: f32,
        weight: u16,
        color: Color,
        y: f32,
        width: f32,
    ) -> f32 {
        let buffer = self
            .writer
            .lay_out(&pieces, size * self.scale, weight, width * self.scale);
        let (w, h) = size_of(&buffer);
        let area = Area {
            x: PADDING,
            y,
            w: w / self.scale,
            h: h / self.scale,
        };
        self.blocks.push(Block {
            area,
            buffer,
            color,
        });
        area.y + area.h
    }

    pub fn draw(&mut self, canvas: &mut PixmapMut) {
        let s = self.scale;
        draw_background(canvas, self.colors.background, self.colors.edge, s);
        if let Some(area) = self.code_box {
            fill_round(canvas, area, 10.0, self.colors.code_box, s);
            let inside = Area {
                x: area.x + 14.0,
                y: area.y + 10.0,
                w: area.w - 28.0,
                h: area.h - 20.0,
            };
            let scroll = self.detail.scroll;
            for row in &mut self.detail.rows {
                if row.top + row.height > scroll && row.top < scroll + inside.h {
                    let window = window(inside, s, scroll - row.top);
                    write(
                        canvas,
                        &mut self.writer,
                        &mut row.buffer,
                        &window,
                        row.color,
                    );
                }
            }
            draw_scroll_bar(
                canvas,
                inside,
                area.x + area.w - 9.0,
                scroll,
                self.detail.full,
                s,
                self.colors,
            );
        }
        for y in self.dividers.iter().copied() {
            fill_round(
                canvas,
                Area {
                    x: PADDING,
                    y,
                    w: WIDTH - PADDING * 2.0,
                    h: 1.0,
                },
                0.5,
                self.colors.button,
                s,
            );
        }
        for (area, row) in &self.jobs {
            if self.mouse.is_some_and(|mouse| area.holds(mouse)) {
                fill_round(canvas, *area, 10.0, self.colors.button, s);
            }
            let dot = Area {
                x: PADDING,
                y: area.y + area.h / 2.0 - 4.0,
                w: 8.0,
                h: 8.0,
            };
            fill_round(
                canvas,
                dot,
                4.0,
                row.sign.map_or(self.colors.quiet_line, |sign| {
                    sign.color(self.colors).as_rgba()
                }),
                s,
            );
        }
        for (area, away) in &self.attached {
            fill_round(canvas, *area, 10.0, self.colors.code_box, s);
            if self.mouse.is_some_and(|mouse| away.holds(mouse)) {
                fill_round(canvas, *away, 15.0, self.colors.button, s);
            }
            draw_icon(canvas, *away, Icon::Cross, s, self.colors);
        }
        for (area, option) in &self.options {
            let hovered = self.mouse.is_some_and(|mouse| area.holds(mouse));
            let inside = Area {
                x: area.x + 2.0,
                y: area.y + 2.0,
                w: area.w - 4.0,
                h: area.h - 4.0,
            };
            if option.lit {
                fill_round(canvas, *area, 12.0, self.colors.lit, s);
                fill_round(canvas, inside, 10.0, self.colors.lit_option, s);
            } else {
                fill_round(
                    canvas,
                    *area,
                    12.0,
                    if hovered {
                        self.colors.button
                    } else {
                        self.colors.option
                    },
                    s,
                );
            }
            if let Mark::Tick(ticked) = option.mark {
                draw_tick(
                    canvas,
                    Area {
                        x: area.x + 14.0,
                        y: area.y + 12.0,
                        w: 17.0,
                        h: 17.0,
                    },
                    ticked,
                    s,
                    self.colors,
                );
            }
        }
        self.draw_settings(canvas);
        for block in &mut self.blocks {
            let window = window(block.area, s, 0.0);
            write(
                canvas,
                &mut self.writer,
                &mut block.buffer,
                &window,
                block.color,
            );
        }
        self.draw_talk(canvas);
        let hovered = |area: &Area| self.mouse.is_some_and(|mouse| area.holds(mouse));
        for (area, buffer, key, button) in &mut self.buttons {
            let (color, ink, key_ink) = match (button.main, hovered(area)) {
                _ if button.off => (self.colors.button, self.colors.off, self.colors.off),
                (true, false) => (
                    self.colors.main_button,
                    self.colors.on_main,
                    self.colors.on_main_dim,
                ),
                (true, true) => (
                    self.colors.main_button_hover,
                    self.colors.on_main,
                    self.colors.on_main_dim,
                ),
                (false, false) => (self.colors.button, self.colors.text, self.colors.dim),
                (false, true) => (self.colors.button_hover, self.colors.text, self.colors.dim),
            };
            fill_round(canvas, *area, 12.0, color, s);
            let label = Area {
                x: area.x + 16.0,
                y: area.y + 9.0,
                ..*area
            };
            let after = Area {
                x: label.x + size_of(buffer).0 / s + 8.0,
                y: area.y + 10.5,
                ..*area
            };
            write(
                canvas,
                &mut self.writer,
                buffer,
                &window(label, s, 0.0),
                ink,
            );
            if let Some(key) = key {
                write(
                    canvas,
                    &mut self.writer,
                    key,
                    &window(after, s, 0.0),
                    key_ink,
                );
            }
        }
        let controls = [
            (Some(self.close), Icon::Cross),
            (self.fold, Icon::Dash),
            (self.terminal, Icon::Terminal),
        ];
        for (area, icon) in controls {
            if let Some(area) = area {
                draw_control(canvas, area, icon, hovered(&area), s, self.colors);
            }
        }
        self.draw_field(canvas);
    }

    fn draw_talk(&mut self, canvas: &mut PixmapMut) {
        let (Some((area, full)), s) = (self.talk, self.scale) else {
            return;
        };
        let (first, last) = (
            (area.y * s).round() as u32,
            ((area.y + area.h) * s).round() as u32,
        );
        let (width, last) = (canvas.width(), last.min(canvas.height()));
        let current = [&mut self.asked, &mut self.answer, &mut self.status]
            .into_iter()
            .flatten();
        for said in self.past.said.iter_mut().chain(current) {
            let bubble = said.bubble;
            if bubble.y + bubble.h <= self.scroll || bubble.y >= self.scroll + area.h {
                continue;
            }
            // Only these rows of the card are painted on, so a bubble is cut off where the talk ends.
            let rows =
                &mut canvas.data_mut()[(first * width * 4) as usize..(last * width * 4) as usize];
            if let Some(mut talk) = PixmapMut::from_bytes(rows, width, last - first) {
                let seen = Area {
                    x: area.x + bubble.x,
                    y: bubble.y - self.scroll,
                    ..bubble
                };
                fill_round(&mut talk, seen, BUBBLE_CORNER, said.fill, s);
            }
            let across = Area {
                x: area.x + bubble.x + BUBBLE_SIDE,
                ..area
            };
            let window = window(across, s, self.scroll - bubble.y - BUBBLE_TOP);
            write(
                canvas,
                &mut self.writer,
                &mut said.buffer,
                &window,
                said.color,
            );
        }
        draw_scroll_bar(
            canvas,
            area,
            WIDTH - 12.0,
            self.scroll,
            full,
            s,
            self.colors,
        );
    }

    fn draw_field(&mut self, canvas: &mut PixmapMut) {
        let (Some(area), s) = (self.field, self.scale) else {
            return;
        };
        fill_round(canvas, area, 12.0, self.colors.field, s);
        let inside = Area {
            x: area.x + 14.0,
            y: area.y + 11.0,
            w: area.w - 28.0,
            h: area.h - 20.0,
        };
        let window = window(inside, s, 0.0);
        if self.typed().is_empty() {
            let asking = self
                .content
                .buttons
                .iter()
                .any(|button| button.press == Press::No);
            let hint = match (asking, self.content.answer.is_empty()) {
                _ if !self.content.hint.is_empty() => self.content.hint,
                _ if self.content.wants_yes => "Type yes or no, or tell me what to do instead",
                _ if !self.content.options.is_empty() => "Or type your own answer",
                (true, _) => "Or tell me what to do instead",
                (false, true) => "Ask, or tell me what to do",
                (false, false) => "Say something back",
            };
            let mut buffer = self.writer.lay_out(
                &vec![(hint.into(), Look::Normal)],
                16.0 * s,
                400,
                inside.w * s,
            );
            write(
                canvas,
                &mut self.writer,
                &mut buffer,
                &window,
                self.colors.dim,
            );
        }
        let caret = if self.has_keyboard && !self.terminal_has_keys {
            self.colors.caret
        } else {
            Color::rgba(0, 0, 0, 0)
        };
        let Writer { fonts, cache, .. } = &mut self.writer;
        self.input.draw(
            fonts,
            cache,
            self.colors.text,
            caret,
            self.colors.selected,
            self.colors.text,
            |x, y, w, h, color| {
                let w = if color == caret {
                    w.max((2.0 * s) as u32)
                } else {
                    w
                };
                paint(canvas, &window, x, y, w, h, color);
            },
        );
    }

    pub fn mouse_moved(&mut self, to: Option<(f32, f32)>) -> bool {
        let over = |mouse: Option<(f32, f32)>, card: &Self| {
            mouse.and_then(|m| card.places_to_click().position(|area| area.holds(m)))
        };
        let changed = over(self.mouse, self) != over(to, self);
        self.mouse = to;
        if self.selecting
            && let (Some(area), Some((x, y))) = (self.field, to)
        {
            let (x, y) = self.in_field(area, x, y);
            self.input
                .action(&mut self.writer.fonts, Action::Drag { x, y });
            return true;
        }
        changed
    }

    pub fn over_text(&self) -> bool {
        self.mouse
            .zip(self.field)
            .is_some_and(|(mouse, field)| field.holds(mouse))
    }

    pub fn over_button(&self) -> bool {
        self.mouse
            .is_some_and(|m| self.places_to_click().any(|area| area.holds(m)))
    }

    fn places_to_click(&self) -> impl Iterator<Item = Area> {
        let rows = self
            .jobs
            .iter()
            .map(|job| job.0)
            .chain(self.attached.iter().map(|one| one.1));
        let choices = self
            .buttons
            .iter()
            .map(|b| b.0)
            .chain(self.options.iter().map(|o| o.0));
        rows.chain(choices)
            .chain(self.setters.iter().filter(|s| !s.is_off()).map(setter_area))
            .chain([self.close])
            .chain(self.fold)
            .chain(self.terminal)
    }

    pub fn mouse_down(&mut self) -> Option<Press> {
        let mouse = self.mouse?;
        if self.close.holds(mouse) {
            return Some(Press::Close);
        }
        if self.fold.is_some_and(|fold| fold.holds(mouse)) {
            return Some(Press::Fold);
        }
        if self.terminal.is_some_and(|area| area.holds(mouse)) {
            return Some(Press::ShowTerminal);
        }
        if let Some(area) = self.field.filter(|area| area.holds(mouse)) {
            let (x, y) = self.in_field(area, mouse.0, mouse.1);
            self.input
                .action(&mut self.writer.fonts, Action::Click { x, y });
            self.selecting = true;
        }
        if let Some((_, row)) = self.jobs.iter().find(|(area, _)| area.holds(mouse)) {
            return Some(Press::Job(row.number));
        }
        if let Some(at) = self.attached.iter().position(|(_, away)| away.holds(mouse)) {
            return Some(Press::Detach(at));
        }
        if let Some(choice) = self.options.iter().position(|(area, _)| area.holds(mouse)) {
            return Some(Press::Pick(choice));
        }
        let mut setters = self.setters.iter().filter(|setter| !setter.is_off());
        if let Some(setter) = setters.find(|setter| setter_area(setter).holds(mouse)) {
            return Some(setter.press.clone());
        }
        self.buttons
            .iter()
            .find(|(area, ..)| area.holds(mouse))
            .map(|(.., button)| button.press.clone())
    }

    pub fn is_selecting(&self) -> bool {
        self.selecting
    }

    pub fn mouse_up(&mut self) {
        self.selecting = false;
    }

    fn in_field(&self, area: Area, x: f32, y: f32) -> (i32, i32) {
        (
            ((x - area.x - 14.0) * self.scale) as i32,
            ((y - area.y - 11.0) * self.scale) as i32,
        )
    }

    pub fn scrolled(&mut self, by: f32) {
        if self.has_more_detail() {
            self.detail.scroll_by(by);
        } else if let Some((area, full)) = &self.talk {
            self.has_scrolled = true;
            self.scroll = (self.scroll + by).clamp(0.0, (full - area.h).max(0.0));
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.input.insert_string(text, None);
    }

    pub fn selected(&self) -> Option<String> {
        self.input.copy_selection().filter(|text| !text.is_empty())
    }

    pub fn delete_selected(&mut self) {
        self.input.delete_selection();
    }

    pub fn act(&mut self, action: Action) {
        self.input.action(&mut self.writer.fonts, action);
    }

    pub fn select_all(&mut self) {
        self.input
            .set_selection(Selection::Normal(Cursor::new(0, 0)));
        self.act(Action::Motion(Motion::BufferEnd));
    }

    pub fn go(&mut self, motion: Motion, selecting: bool) {
        if !selecting {
            self.input.set_selection(Selection::None);
        } else if self.input.selection() == Selection::None {
            self.input
                .set_selection(Selection::Normal(self.input.cursor()));
        }
        self.act(Action::Motion(motion));
    }

    pub fn delete_word(&mut self) {
        if self.selected().is_none() {
            self.go(Motion::LeftWord, true);
        }
        self.delete_selected();
        self.input.set_selection(Selection::None);
    }
}

impl Setter {
    fn is_off(&self) -> bool {
        matches!(self.look, SetterLook::Pill { off: true, .. })
    }
}

/// A switch can be clicked anywhere in its box.
fn setter_area(setter: &Setter) -> Area {
    match setter.look {
        SetterLook::Switch { whole, .. } => whole,
        SetterLook::Pill { .. } => setter.area,
    }
}

impl Detail {
    /// Never moves further than one boxful, so no line can be skipped.
    fn scroll_by(&mut self, by: f32) {
        let shown = self.full.min(TALLEST_DETAIL);
        let most = shown - DETAIL_LINE;
        self.scroll =
            (self.scroll + by.clamp(-most.max(0.0), most.max(0.0))).clamp(0.0, self.full - shown);
        self.seen_to_end |= self.rows_below() == 0;
    }

    fn rows_below(&self) -> usize {
        let bottom = self.scroll + self.full.min(TALLEST_DETAIL) + 1.0;
        self.rows
            .iter()
            .rev()
            .take_while(|row| row.top + row.height > bottom)
            .count()
    }
}

pub fn shorten(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

fn window(area: Area, scale: f32, scroll: f32) -> Window {
    Window {
        x: (area.x * scale).round(),
        y: ((area.y - scroll) * scale).round(),
        top: (area.y * scale).floor(),
        bottom: ((area.y + area.h) * scale).ceil() + 1.0,
    }
}

fn paint_of([r, g, b, a]: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint
}

fn fill_round(canvas: &mut PixmapMut, area: Area, radius: f32, color: [u8; 4], scale: f32) {
    if let Some(path) = rounded(area.x, area.y, area.w, area.h, radius.min(area.h / 2.0)) {
        canvas.fill_path(
            &path,
            &paint_of(color),
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

/// Only the rows with the round corners are really drawn. All rows between them are the same, so they are copied.
pub fn draw_background(canvas: &mut PixmapMut, color: [u8; 4], edge: Color, scale: f32) {
    let (width, height) = (canvas.width(), canvas.height());
    let corner = (CORNER * scale).ceil() as u32 + 2;
    if height <= corner * 2 {
        return draw_background_part(canvas, color, edge, scale, 0, height);
    }
    let row = width as usize * 4;
    let bottom = height - corner;
    let pixels = canvas.data_mut();
    for (from, rows) in [(0, corner), (bottom, corner)] {
        let part = &mut pixels[from as usize * row..(from + rows) as usize * row];
        if let Some(mut part) = PixmapMut::from_bytes(part, width, rows) {
            draw_background_part(&mut part, color, edge, scale, from, height);
        }
    }
    let (above, below) = pixels.split_at_mut(corner as usize * row);
    let straight = &above[above.len() - row..];
    for copy in below[..(bottom - corner) as usize * row].chunks_exact_mut(row) {
        copy.copy_from_slice(straight);
    }
}

/// Gives the top of a window, down to this many pixels, a colour of its own.
pub fn draw_bar(canvas: &mut PixmapMut, rows: u32, color: [u8; 4], edge: Color, scale: f32) {
    let (width, height) = (canvas.width(), canvas.height());
    let rows = rows.min(height);
    let pixels = &mut canvas.data_mut()[..(rows * width * 4) as usize];
    if let Some(mut bar) = PixmapMut::from_bytes(pixels, width, rows) {
        bar.fill(tiny_skia::Color::TRANSPARENT);
        draw_background_part(&mut bar, color, edge, scale, 0, height);
    }
}

fn draw_background_part(
    canvas: &mut PixmapMut,
    color: [u8; 4],
    edge: Color,
    scale: f32,
    from: u32,
    height: u32,
) {
    let (width, height, up) = (canvas.width() as f32, height as f32, -(from as f32));
    if let Some(path) = rounded(0.0, 0.0, width / scale, height / scale, CORNER) {
        let place = Transform::from_scale(scale, scale).post_translate(0.0, up);
        canvas.fill_path(&path, &paint_of(color), FillRule::Winding, place, None);
    }
    // In whole pixels, so the line stays sharp at any screen scaling.
    let line = scale.round().max(1.0);
    if let Some(path) = rounded(
        line / 2.0,
        line / 2.0,
        width - line,
        height - line,
        CORNER * scale - line / 2.0,
    ) {
        let stroke = Stroke {
            width: line,
            ..Stroke::default()
        };
        canvas.stroke_path(
            &path,
            &paint_of(edge.as_rgba()),
            &stroke,
            Transform::from_translate(0.0, up),
            None,
        );
    }
}

fn draw_scroll_bar(
    canvas: &mut PixmapMut,
    area: Area,
    x: f32,
    scroll: f32,
    full: f32,
    scale: f32,
    colors: &Colors,
) {
    if full > area.h + 1.0 {
        let height = (area.h / full * area.h).max(18.0);
        let y = area.y + scroll / (full - area.h) * (area.h - height);
        fill_round(
            canvas,
            Area {
                x,
                y,
                w: 4.0,
                h: height,
            },
            2.0,
            colors.button_hover,
            scale,
        );
    }
}

fn draw_tick(canvas: &mut PixmapMut, area: Area, ticked: bool, scale: f32, colors: &Colors) {
    let inside = Area {
        x: area.x + 1.5,
        y: area.y + 1.5,
        w: area.w - 3.0,
        h: area.h - 3.0,
    };
    fill_round(
        canvas,
        area,
        5.0,
        if ticked {
            colors.lit
        } else {
            colors.quiet_line
        },
        scale,
    );
    if !ticked {
        fill_round(canvas, inside, 3.5, colors.option, scale);
        return;
    }
    let mut path = PathBuilder::new();
    path.move_to(area.x + 4.5, area.y + 8.8);
    path.line_to(area.x + 7.5, area.y + 11.8);
    path.line_to(area.x + 12.8, area.y + 5.6);
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width: 2.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(
            &path,
            &paint_of(colors.on_lit.as_rgba()),
            &stroke,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Cross,
    Dash,
    Terminal,
}

/// One of the small round buttons at the top right.
pub fn draw_control(
    canvas: &mut PixmapMut,
    area: Area,
    icon: Icon,
    is_hovered: bool,
    scale: f32,
    colors: &Colors,
) {
    if is_hovered {
        fill_round(canvas, area, 15.0, colors.button, scale);
    }
    draw_icon(canvas, area, icon, scale, colors);
}

fn draw_icon(canvas: &mut PixmapMut, area: Area, icon: Icon, scale: f32, colors: &Colors) {
    let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    let lines: &[&[(f32, f32)]] = match icon {
        Icon::Cross => &[&[(-5.0, -5.0), (5.0, 5.0)], &[(-5.0, 5.0), (5.0, -5.0)]],
        Icon::Dash => &[&[(-5.5, 0.0), (5.5, 0.0)]],
        Icon::Terminal => &[
            &[(-7.0, -5.0), (-2.0, 0.0), (-7.0, 5.0)],
            &[(0.5, 5.5), (7.0, 5.5)],
        ],
    };
    let color = match icon {
        Icon::Terminal => colors.lit,
        _ => colors.dim.as_rgba(),
    };
    let mut path = PathBuilder::new();
    for line in lines {
        path.move_to(x + line[0].0, y + line[0].1);
        for (across, down) in &line[1..] {
            path.line_to(x + across, y + down);
        }
    }
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width: 1.8,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(
            &path,
            &paint_of(color),
            &stroke,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{compare, plain_lines};
    use crate::colors::LIGHT;
    use crate::download::Hearing;
    use crate::welcome::{Step, tests::at};
    use tiny_skia::{Pixmap, PixmapPaint};

    fn card_with(content: Content) -> Card {
        let mut card = Card::new();
        card.content = content;
        card.lay_out(1.0);
        card
    }

    #[test]
    fn grows_with_its_words_but_stops_at_a_limit() {
        let short = card_with(Content {
            answer: "441".into(),
            ..Content::default()
        })
        .height;
        let mut long = card_with(Content {
            answer: "Many words here. ".repeat(400),
            ..Content::default()
        });
        assert!(short < 120.0);
        assert!(long.height > TALLEST_TALK && long.height < TALLEST_TALK + 80.0);
        long.scrolled(99999.0);
        let (area, full) = long.talk.unwrap();
        assert_eq!(long.scroll, full - area.h);
    }

    #[test]
    fn earlier_messages_are_above_the_current_question() {
        let said = |n: usize| {
            (0..n)
                .map(|i| (format!("Question {i}"), "Some words. ".repeat(20)))
                .collect::<Vec<_>>()
        };
        let content = |n: usize, answer: &str| Content {
            past: Rc::new(said(n)),
            asked: "Now?".into(),
            answer: answer.into(),
            ..Content::default()
        };
        let mut card = card_with(content(1, "Yes."));
        assert_eq!(card.scroll, 0.0, "a short talk is seen whole");
        card.content = content(9, "Yes.");
        card.lay_out(1.0);
        let (area, full) = card.talk.unwrap();
        assert_eq!(
            (area.h, card.scroll),
            (TALLEST_TALK, full - TALLEST_TALK),
            "the newest is seen"
        );
        assert_eq!(card.past.said.len(), 18);
        card.content = content(9, &"Long answer. ".repeat(400));
        card.lay_out(1.0);
        assert_eq!(
            card.scroll,
            card.asked.as_ref().unwrap().bubble.y,
            "a long answer starts with its question"
        );
        card.scrolled(-99999.0);
        card.content.answer.push_str("more");
        card.lay_out(1.0);
        assert_eq!(card.scroll, 0.0, "stays where the user reads");
        card.scroll_to_top();
        card.lay_out(1.0);
        assert!(card.scroll > 0.0);
        card.content = Content {
            answer: "New".into(),
            ..Content::default()
        };
        card.lay_out(1.0);
        assert!(card.height < 120.0 && card.scroll == 0.0);
    }

    #[test]
    #[ignore]
    fn speed_of_the_card() {
        let paragraph =
            "Rain **softens** the edges of the day, and `drips` from every leaf in the garden. "
                .repeat(4);
        for (name, answer) in [
            ("empty box", String::new()),
            ("short answer", "It is 42.".to_owned()),
            ("300 words", vec![paragraph.clone(); 5].join("\n\n")),
            ("2000 words", vec![paragraph.clone(); 33].join("\n\n")),
        ] {
            let mut card = card_with(Content {
                answer,
                typing: true,
                ..Content::default()
            });
            card.insert("typed");
            crate::tests::speed(&format!("card laid out, {name}"), 60, || {
                card.lay_out(1.0);
            });
            crate::tests::speed(&format!("card laid out as it grows, {name}"), 60, || {
                card.content.answer.push_str("rain ");
                card.lay_out(1.0);
            });
            let mut canvas = Pixmap::new(WIDTH as u32, card.lay_out(1.0)).unwrap();
            crate::tests::speed(&format!("card drawn, {name}"), 60, || {
                canvas.fill(tiny_skia::Color::TRANSPARENT);
                card.draw(&mut canvas.as_mut());
            });
            crate::tests::keep_picture(&format!("card {name}"), &canvas);
        }
    }

    #[test]
    fn typing_deleting_and_selecting() {
        let mut card = card_with(Content {
            typing: true,
            ..Content::default()
        });
        card.insert("hello big world");
        card.delete_word();
        assert_eq!(card.typed(), "hello big");
        card.select_all();
        assert_eq!(card.selected().as_deref(), Some("hello big "));
        card.insert("new");
        assert_eq!(card.typed(), "new");
        card.clear_input();
        assert_eq!(card.typed(), "");
    }

    #[test]
    fn clicking_a_button_reports_it() {
        let mut card = card_with(Content {
            buttons: vec![Button::new("Yes", Press::Yes)],
            ..Content::default()
        });
        let area = card.buttons[0].0;
        card.mouse_moved(Some((area.x + 4.0, area.y + 4.0)));
        assert_eq!(card.mouse_down(), Some(Press::Yes));
        card.mouse_moved(Some((WIDTH - 27.0, 27.0)));
        assert_eq!(card.mouse_down(), Some(Press::Close));
    }

    fn long_command() -> Vec<Line> {
        (0..40)
            .map(|i| Line::new(&format!("rm old-file-{i}"), Shade::Plain))
            .collect()
    }

    #[test]
    fn a_long_command_has_to_be_scrolled_to_its_end() {
        let lines = long_command();
        let mut card = Card::new();
        assert!(!card.has_shown_all(&lines), "not on the card yet");
        card = card_with(Content {
            detail: lines.clone(),
            ..Content::default()
        });
        assert!(card.has_more_detail() && !card.has_shown_all(&lines));
        card.scrolled(99999.0);
        assert!(
            !card.has_shown_all(&lines),
            "one move cannot jump over lines"
        );
        for _ in 0..5 {
            card.scrolled(300.0);
        }
        assert!(card.has_shown_all(&lines));
        card.scrolled(-300.0);
        assert!(
            card.has_shown_all(&lines),
            "scrolling back up does not lock it again"
        );
        let other = plain_lines("rm something-else");
        assert!(!card.has_shown_all(&other), "another command starts over");
    }

    #[test]
    fn a_short_command_needs_no_scrolling() {
        let lines = plain_lines("ls");
        assert!(
            card_with(Content {
                detail: lines.clone(),
                ..Content::default()
            })
            .has_shown_all(&lines)
        );
    }

    #[test]
    fn clicking_the_dash_folds_it() {
        let mut card = card_with(Content {
            asked: "Hello".into(),
            can_fold: true,
            ..Content::default()
        });
        let fold = card.fold.unwrap();
        card.mouse_moved(Some((fold.x + 15.0, fold.y + 15.0)));
        assert_eq!(card.mouse_down(), Some(Press::Fold));
    }

    #[test]
    fn clicking_the_blue_icon_brings_the_terminal_back() {
        let content = Content {
            can_fold: true,
            has_minimized_terminal: true,
            buttons: vec![Button::new("New chat", Press::NewChat)],
            typing: true,
            ..Content::default()
        };
        let mut card = card_with(content.clone());
        let icon = card.terminal.unwrap();
        assert!(icon.x + icon.w <= card.fold.unwrap().x);
        assert_eq!(icon.y, card.close.y);
        card.mouse_moved(Some((icon.x + 15.0, icon.y + 15.0)));
        assert_eq!(card.mouse_down(), Some(Press::ShowTerminal));
        let without = card_with(Content {
            has_minimized_terminal: false,
            ..content
        });
        assert!(without.terminal.is_none());
    }

    #[test]
    fn clicking_a_choice_picks_it() {
        let option = |label: &str| Opt {
            label: label.into(),
            about: "Why".into(),
            mark: Mark::Dot,
            lit: false,
        };
        let mut card = card_with(Content {
            options: vec![option("A"), option("B")],
            ..Content::default()
        });
        let area = card.options[1].0;
        card.mouse_moved(Some((area.x + 200.0, area.y + 20.0)));
        assert!(card.over_button());
        assert_eq!(card.mouse_down(), Some(Press::Pick(1)));
    }

    /// `SETTINGS_SHEET=/some/file.png cargo test --release draws_the_settings` saves a picture to check by eye.
    #[test]
    fn draws_the_settings() {
        use crate::ai::Ai;
        use crate::settings_screen::{Now, tests::screen};
        let shown = |installed: &[Ai], backs_up: bool| {
            let settings = crate::settings::Settings {
                owner: "Sam".into(),
                backs_up,
                aloud: crate::settings::Aloud::ALL[usize::from(backs_up) * 2],
                voice: crate::speech::Voice::Bruno,
                ..Default::default()
            };
            let now = Now {
                settings: &settings,
                mode: settings.mode,
                listens: false,
                hearing: Hearing::Missing { left: 948_012_281 },
            };
            screen(installed, backs_up).content(&now, "")
        };
        let scale = 2.0;
        let wide = (WIDTH * scale) as u32;
        let mut sheet = Pixmap::new(wide * 2 + 120, 2100).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(135, 145, 166, 255));
        for (at, content) in [shown(&Ai::ALL, true), shown(&[Ai::Claude], false)]
            .into_iter()
            .enumerate()
        {
            let mut card = card_with(content);
            card.use_colors([&DARK, &LIGHT][at]);
            let height = card.lay_out(scale);
            let mut one = Pixmap::new(wide, (height as f32 * scale) as u32).unwrap();
            card.draw(&mut one.as_mut());
            let x = 40 + at as i32 * (wide as i32 + 40);
            let (paint, straight) = (PixmapPaint::default(), Transform::identity());
            sheet
                .as_mut()
                .draw_pixmap(x, 40, one.as_ref(), &paint, straight, None);
            let antigravity = card.setters[3].area;
            card.mouse_moved(Some((antigravity.x + 5.0, antigravity.y + 5.0)));
            let pressed = (at == 0).then_some(Press::Set(2, 1));
            assert_eq!(
                card.mouse_down(),
                pressed,
                "only an installed AI can be picked"
            );
        }
        if let Ok(path) = std::env::var("SETTINGS_SHEET") {
            sheet.save_png(path).unwrap();
        }
    }

    /// `CARD_SHEET=/some/file.png cargo test --release draws_every_card` saves a picture to check by eye.
    #[test]
    fn draws_every_card() {
        let yes = || Button {
            main: true,
            ..Button::new("Yes", Press::Yes)
        };
        let no = || Button::new("No", Press::No);
        let option = |label: &str, about: &str, mark, lit| Opt {
            label: label.into(),
            about: about.into(),
            mark,
            lit,
        };
        let enter = |label: &str| Button {
            key: "Enter",
            main: true,
            ..Button::new(label, Press::Confirm)
        };
        let empty = Content {
            typing: true,
            ..Content::default()
        };
        let row = |label: &str, state, sign| Row {
            number: 1,
            label: label.into(),
            state,
            sign,
        };
        let cards = [
            Content { buttons: vec![Button::new("Open in terminal", Press::OpenTerminal)], ..empty.clone() },
            Content {
                headline: "Listening".into(),
                note: "I answer when you stop talking.".into(),
                ..Content::default()
            },
            Content {
                asked: "Find me a cheap flight to Delhi in March".into(),
                status: "Looking it up on the web".into(),
                buttons: vec![Button::new("Stop", Press::Stop), Button::new("Ask something else", Press::NewChat)],
                ..empty.clone()
            },
            Content {
                asked: "Should my game cost money or show ads?".into(),
                answer: "Charge once. It fits a **game for kids** better.\n\n- Ads in kids' games come with strict rules\n- Parents tend to trust a single price\n- See `pricing.md` for more".into(),
                buttons: vec![Button::new("New chat", Press::NewChat), Button::new("Open in terminal", Press::OpenTerminal)],
                ..empty.clone()
            },
            Content {
                asked: "Clean up my downloads".into(),
                headline: "Move old files to the bin. Okay?".into(),
                detail: long_command(),
                buttons: vec![Button { key: "read it all first", off: true, ..Button::new("Yes", Press::Yes) }, no()],
                ..empty.clone()
            },
            Content {
                asked: "Make my terminal font bigger".into(),
                headline: "Change wezterm.lua. Okay?".into(),
                detail: [Line::new("~/.config/wezterm/wezterm.lua", Shade::Dim)]
                    .into_iter()
                    .chain(compare("a\nconfig.font_size = 11", "a\nconfig.font_size = 13"))
                    .collect(),
                buttons: vec![yes(), no()],
                wants_yes: true,
                ..empty.clone()
            },
            Content {
                asked: "Find me a cheap flight to Delhi".into(),
                headline: "Use Chrome for this request?".into(),
                detail: plain_lines("Open google.com/travel/flights"),
                note: "Yes lasts until this request is done. Sending a file asks again.".into(),
                buttons: vec![yes(), no()],
                ..empty.clone()
            },
            Content {
                asked: "Install a video editor".into(),
                headline: "Which one would you like?".into(),
                options: vec![
                    option("Kdenlive", "Free, easy to start with", Mark::Number(1), false),
                    option("DaVinci Resolve", "More powerful, needs a good graphics card", Mark::Number(2), true),
                    option("Shotcut", "", Mark::Number(3), false),
                ],
                buttons: vec![enter("Choose")],
                ..empty.clone()
            },
            Content {
                asked: "Set up my new laptop".into(),
                headline: "What should I install?".into(),
                options: vec![
                    option("Firefox", "Web browser", Mark::Tick(true), false),
                    option("OBS", "Screen recording", Mark::Tick(true), true),
                    option("Blender", "3D drawing, large download. This one has a much longer explanation, to see how it wraps.", Mark::Tick(false), false),
                ],
                buttons: vec![enter("Choose 2")],
                beside_buttons: "Space ticks".into(),
                ..empty.clone()
            },
            Content {
                asked: "Plan a weekend trip".into(),
                step: "2 of 3".into(),
                earlier: vec![("How far?".into(), "Under 4 hours".into())],
                headline: "Where would you rather be?".into(),
                options: vec![
                    option("Mountains", "Cold, quiet, good walks", Mark::Number(1), false),
                    option("Lake", "Warmer, busier", Mark::Number(2), false),
                ],
                buttons: vec![Button::new("Back", Press::Back), Button { off: true, main: false, ..enter("Next") }],
                ..empty.clone()
            },
            Content {
                jobs: vec![
                    row("Find a cheap flight to Delhi in March and compare the three best ones", "Working", Some(Sign::Working)),
                    row("Clean up my downloads", "Needs you", Some(Sign::NeedsYou)),
                    row("What is a good name for a cat?", "Done", Some(Sign::Done)),
                ],
                attached: vec!["“The mitochondria is the powerhouse of the cell, and it makes most of the energy that a cell needs to live.”".into(), "holiday (folder)".into()],
                buttons: vec![Button::new("Explain", Press::Undo), Button::new("Fix writing", Press::Undo), Button::new("Translate", Press::Undo)],
                ..empty.clone()
            },
            Content {
                past: Rc::new(vec![
                    ("What is the tallest mountain?".into(), "Mount Everest, **8,849 metres**.".into()),
                    ("And the second one?".into(), "K2, 8,611 metres. It is on the border of Pakistan and China.".into()),
                ]),
                asked: "Which is harder to climb?".into(),
                answer: "K2. It is steeper, and the weather is worse.".into(),
                buttons: vec![Button::new("New chat", Press::NewChat), Button::new("Open in terminal", Press::OpenTerminal)],
                ..empty.clone()
            },
            Content {
                headline: "Done".into(),
                options: vec![
                    option("Find a cheap flight to Delhi", "The cheapest is IndiGo on 4 March, for 210 dollars.", Mark::Dot, false),
                    option("Clean up my downloads", "I moved 14 files to the bin.", Mark::Dot, false),
                ],
                ..Content::default()
            },
            Content {
                headline: "Undo these changes?".into(),
                detail: vec![
                    Line::new("  ~/notes/todo.md goes back to how it was", Shade::Plain),
                    Line::new("+ ~/Downloads/old and 12 things in it comes back", Shade::Added),
                    Line::new("- ~/notes/new.md goes away", Shade::Removed),
                ],
                note: "Commands ran as well. I kept only the files they named, so something else may stay changed.".into(),
                buttons: vec![Button { main: true, ..Button::new("Undo", Press::Undo) }, Button::new("Cancel", Press::KeepChanges)],
                wants_yes: true,
                ..empty
            },
            Content {
                has_minimized_terminal: true,
                buttons: vec![Button::new("New chat", Press::NewChat)],
                typing: true,
                ..Content::default()
            },
            Content {
                can_fold: true,
                headline: "Listening".into(),
                note: "I answer when you stop talking.".into(),
                buttons: vec![Button::new("Stop listening", Press::StopListening)],
                ..Content::default()
            },
        ];
        let steps = [
            Step::Assistant,
            Step::Owner,
            Step::Talking,
            Step::Listening,
            Step::Mode,
            Step::Done,
        ];
        let (got, whole) = (212_400_000, 1_079_039_852);
        let coming = Hearing::Coming { got, whole };
        let downloads = [
            Hearing::Missing { left: whole },
            coming.clone(),
            Hearing::Failed {
                got,
                whole,
                why: String::new(),
            },
            Hearing::Ready,
        ];
        let cards = cards
            .into_iter()
            .chain(steps.map(|step| {
                let mut welcome = at(step);
                if step == Step::Talking {
                    welcome.pick(0);
                    return welcome.content("", &downloads[0]);
                }
                welcome.content("Assistant", &coming)
            }))
            .chain(downloads.iter().map(Hearing::content));
        let scale = 1.5;
        let width = (WIDTH * scale) as u32 + 24;
        let mut sheet = Pixmap::new(width * 3 + 24, 5600).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(135, 145, 166, 255));
        let mut bottoms = [24; 3];
        for (i, content) in cards.enumerate() {
            let mut card = Card::new();
            card.content = Content {
                can_fold: content.headline != "Done",
                ..content
            };
            if std::env::var_os("CARD_LIGHT").is_some() {
                card.use_colors(&LIGHT);
            }
            card.has_keyboard = true;
            if i == 2 {
                card.insert("what about a free trial?");
            }
            let height = card.lay_out(scale);
            let mut one =
                Pixmap::new((WIDTH * scale) as u32, (height as f32 * scale) as u32).unwrap();
            card.draw(&mut one.as_mut());
            let (x, y) = (24 + (i % 3) as i32 * width as i32, bottoms[i % 3]);
            sheet.as_mut().draw_pixmap(
                x,
                y,
                one.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            bottoms[i % 3] += one.height() as i32 + 24;
        }
        if let Ok(path) = std::env::var("CARD_SHEET") {
            sheet.save_png(path).unwrap();
        }
    }
}
