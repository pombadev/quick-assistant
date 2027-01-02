use crate::changes::{Line, Shade};
use crate::chats::Old;
use crate::colors::{Colors, DARK};
use crate::mode::Mode;
use crate::robot::rounded;
use crate::text::{
    Look, Pieces, Window, Writer, links_in, paint, read_links, read_marks, size_of, write,
};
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
/// The row of icons at the top.
const ICONS_TOP: f32 = 14.0;
const ICON: f32 = 30.0;
const ICON_STEP: f32 = 36.0;
const MOST_CHATS_SEEN: usize = 8;
const CHAT_ROW: f32 = 32.0;
/// The bars that show how loud the user speaks.
const BARS: usize = 12;
const BAR_STEP: f32 = 5.0;
const TALLEST_BAR: f32 = 24.0;
/// Speech as quiet as this, and as loud as this, makes the shortest and the tallest bar.
const QUIETEST: f32 = 80.0;
const LOUDEST: f32 = 4000.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Yes,
    No,
    Pick(usize),
    Confirm,
    Back,
    /// Whatever goes on right now: he listens, speaks or works.
    Stop,
    Talk,
    NewChat,
    History,
    /// Goes on with this old chat.
    Chat(String),
    Settings,
    /// The settings about what he may do.
    Safety,
    Page(usize),
    Copy,
    /// Opens a web address.
    Link(String),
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
        /// What it says for the other choices. The choices stay in place whichever is shown.
        other_abouts: Vec<&'static str>,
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
    /// The icons for old chats and the settings.
    pub has_tools: bool,
    pub can_start_new: bool,
    /// Shown at the top, because it is not the usual one.
    pub mode: Option<Mode>,
    pub can_fold: bool,
    pub has_minimized_terminal: bool,
    pub jobs: Vec<Row>,
    pub chats_title: &'static str,
    pub chats: Rc<Vec<Old>>,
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
    /// Small ones under the answer.
    pub quiet_buttons: Vec<Button>,
    pub options: Vec<Opt>,
    /// A click on a choice is the answer.
    pub picks_at_once: bool,
    pub tabs: Vec<Choice>,
    pub settings: Vec<Setting>,
    /// The card gets as tall as the tallest of these, so that it keeps its size when one turns to them.
    pub as_tall_as: Vec<Content>,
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
    /// The microphone is open. The field shows that, and these words while nothing is typed.
    pub hears: Option<&'static str>,
    /// At the right end of the field: the microphone, or the button that stops what goes on.
    pub field_button: Option<Press>,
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
    addresses: Vec<String>,
    /// Counted from the first letter.
    links: Vec<(usize, Area)>,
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
    Row,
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
    chats: Vec<(Area, String)>,
    /// In rows, as far as there are more than fit.
    chats_scroll: f32,
    options: Vec<(Area, Opt)>,
    /// What is shown in a choice under the mouse, and in one that Enter takes.
    pick_hints: Option<[Buffer; 2]>,
    /// The box behind the settings, the lines in it, and what can be clicked there.
    settings: Option<Area>,
    setting_lines: Vec<f32>,
    setters: Vec<Setter>,
    buttons: Vec<(Area, Buffer, Option<Buffer>, Button)>,
    quiet_buttons: Vec<(Area, Buffer, Press)>,
    field: Option<Area>,
    /// Where the text begins, from the left edge of the field.
    field_inset: f32,
    field_button: Option<(Area, Press)>,
    /// How tall the bars are, from 0 to 1, the latest at the end.
    loudness: [f32; BARS],
    controls: Vec<(Area, Icon, Press)>,
    mode: Option<(Area, Buffer, Color)>,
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
            chats: vec![],
            chats_scroll: 0.0,
            options: vec![],
            pick_hints: None,
            settings: None,
            setting_lines: vec![],
            setters: vec![],
            buttons: vec![],
            quiet_buttons: vec![],
            field: None,
            field_inset: BUBBLE_SIDE,
            field_button: None,
            loudness: [0.0; BARS],
            controls: vec![],
            mode: None,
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
        self.writer.link_color = colors.caret;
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

    /// How loud the user speaks at this moment. Says whether the bars changed.
    pub fn heard(&mut self, loudness: f32) -> bool {
        let before = self.loudness;
        self.loudness.rotate_left(1);
        let size = (loudness / QUIETEST).max(1.0).ln() / (LOUDEST / QUIETEST).ln();
        self.loudness[BARS - 1] = (size.min(1.0) * 20.0).round() / 20.0;
        self.loudness != before
    }

    pub fn forget_loudness(&mut self) {
        self.loudness = [0.0; BARS];
    }

    /// Back to the current question and its answer.
    pub fn scroll_to_top(&mut self) {
        self.scroll = 0.0;
        self.chats_scroll = 0.0;
        self.has_scrolled = false;
    }

    /// Places everything and returns how tall the card has to be, in screen units.
    pub fn lay_out(&mut self, scale: f32) -> u32 {
        self.scale = scale;
        let mut content = self.content.clone();
        let others = std::mem::take(&mut content.as_tall_as).into_iter();
        let tallest = others.fold(0.0, |tallest: f32, other| {
            tallest.max(self.lay_out_content(other))
        });
        self.height = self.lay_out_content(content).max(tallest);
        self.height.ceil() as u32
    }

    fn lay_out_content(&mut self, mut content: Content) -> f32 {
        let s = self.scale;
        let inner = WIDTH - PADDING * 2.0;
        self.blocks.clear();
        self.dividers.clear();
        let beside_controls = self.lay_out_controls(&content);
        let mut y = if content.has_tools {
            ICONS_TOP + ICON + 9.0
        } else {
            ICONS_TOP + 1.0
        };

        self.jobs.clear();
        for row in std::mem::take(&mut content.jobs) {
            let color = row
                .sign
                .map_or(self.colors.dim, |sign| sign.color(self.colors));
            let label = (row.label.as_str(), self.colors.dim, PADDING + 18.0);
            let area = self.add_row(label, (row.state, color), y);
            self.jobs.push((area, row));
            y += CHAT_ROW;
        }
        let has_jobs = !self.jobs.is_empty();
        if has_jobs {
            y += 6.0;
            self.dividers.push(y);
            y += GAP + 2.0;
        }

        // The talk has the full width, so it starts below the icons.
        let top_of_talk = y.max(ICONS_TOP + ICON + 6.0);
        let below_talk = self.lay_out_talk(&content, top_of_talk);
        if self.talk.is_some() {
            y = below_talk;
        }
        self.quiet_buttons.clear();
        if !content.quiet_buttons.is_empty() {
            y = self.lay_out_quiet_buttons(&content.quiet_buttons, y - 5.0) + GAP - 4.0;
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
            let room = if self.talk.is_none() && !content.has_tools {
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

        self.chats.clear();
        if !content.chats_title.is_empty() {
            y = self.lay_out_chats(content.chats_title, &content.chats, y) + GAP - 4.0;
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

        (self.field, self.field_button) = (None, None);
        self.attached.clear();
        if content.typing && content.field_first {
            y = self.lay_out_field(&content, y);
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
        self.pick_hints = content.picks_at_once.then(|| {
            ["Click to choose", "Enter"].map(|hint| {
                let hint = vec![(hint.to_owned(), Look::Normal)];
                self.writer.lay_out(&hint, 14.5 * s, 400, inner * s)
            })
        });
        for option in std::mem::take(&mut content.options) {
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

        self.setters.clear();
        self.setting_lines.clear();
        if !content.tabs.is_empty() {
            self.lay_out_pills(&content.tabs, (PADDING, y), Press::Page);
            y += PILL + GAP;
        }
        self.settings = None;
        if !content.settings.is_empty() {
            let top = y;
            for (at, setting) in content.settings.iter().enumerate() {
                if at > 0 {
                    self.setting_lines.push(y);
                }
                y = self.lay_out_setting(at, setting, y);
            }
            self.settings = Some(Area {
                x: PADDING,
                y: top,
                w: inner,
                h: y - top,
            });
            y += GAP;
        }

        self.buttons.clear();
        if !content.buttons.is_empty() {
            let right = WIDTH - PADDING;
            let mut x = PADDING;
            for button in std::mem::take(&mut content.buttons) {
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
            y = self.lay_out_field(&content, y);
        }
        y - GAP + PADDING - 4.0
    }

    /// The icons at the top. Gives the room that is left for words beside them.
    fn lay_out_controls(&mut self, content: &Content) -> f32 {
        let place = |x: f32| Area {
            x,
            y: ICONS_TOP,
            w: ICON,
            h: ICON,
        };
        self.controls.clear();
        let mut right = WIDTH - PADDING - ICON + 4.0;
        let on_right = [
            (true, Icon::Cross, Press::Close),
            (content.can_fold, Icon::Dash, Press::Fold),
            (content.has_tools, Icon::Settings, Press::Settings),
            (
                content.has_minimized_terminal,
                Icon::Terminal,
                Press::ShowTerminal,
            ),
        ];
        for (_, icon, press) in on_right.into_iter().filter(|(is_shown, ..)| *is_shown) {
            self.controls.push((place(right), icon, press));
            right -= ICON_STEP;
        }
        let mut left = PADDING - 4.0;
        let on_left = [
            (content.has_tools, Icon::History, Press::History),
            (content.can_start_new, Icon::Plus, Press::NewChat),
        ];
        for (_, icon, press) in on_left.into_iter().filter(|(is_shown, ..)| *is_shown) {
            self.controls.push((place(left), icon, press));
            left += ICON_STEP;
        }
        left += 4.0;
        self.mode = content.mode.map(|mode| {
            let (words, s) = (vec![(mode.name().to_owned(), Look::Normal)], self.scale);
            let label = self.writer.lay_out(&words, 13.5 * s, 600, WIDTH * s);
            let area = Area {
                x: left,
                y: ICONS_TOP + 2.5,
                w: size_of(&label).0 / s + 22.0,
                h: 25.0,
            };
            left += area.w + 12.0;
            let color = match mode {
                Mode::AlwaysYes => self.colors.warning,
                _ => self.colors.dim,
            };
            (area, label, color)
        });
        if !content.step.is_empty() {
            let step = vec![(content.step.clone(), Look::Normal)];
            self.add_text(step, 15.0, 400, self.colors.dim, ICONS_TOP + 4.5, 80.0);
            if let Some(block) = self.blocks.last_mut().filter(|_| content.has_tools) {
                block.area.x = left + 2.0;
            }
        }
        right + ICON_STEP - PADDING - 8.0
    }

    /// Some words on the left and a few at the right end. Gives the area to click.
    fn add_row(
        &mut self,
        (label, color, x): (&str, Color, f32),
        (end, end_color): (&str, Color),
        y: f32,
    ) -> Area {
        let end = vec![(end.to_owned(), Look::Normal)];
        self.add_text(end, 14.0, 400, end_color, y + 5.5, 160.0);
        let end = self.blocks.last_mut().map_or(0.0, |block| {
            block.area.x = WIDTH - PADDING - block.area.w;
            block.area.x
        });
        self.add_line(label, 15.5, color, (x, y + 4.0), end - x - 16.0);
        Area {
            x: PADDING - 10.0,
            y,
            w: WIDTH - PADDING * 2.0 + 20.0,
            h: 30.0,
        }
    }

    fn lay_out_chats(&mut self, title: &str, chats: &[Old], mut y: f32) -> f32 {
        let title = vec![(title.to_owned(), Look::Normal)];
        y = self.add_text(title, 14.0, 400, self.colors.dim, y, WIDTH) + 4.0;
        let hidden = chats.len().saturating_sub(MOST_CHATS_SEEN);
        self.chats_scroll = self.chats_scroll.clamp(0.0, hidden as f32);
        let first = self.chats_scroll.round() as usize;
        for old in chats.iter().skip(first).take(MOST_CHATS_SEEN) {
            let label = (old.asked.as_str(), self.colors.text, PADDING);
            let area = self.add_row(label, (&old.when, self.colors.dim), y);
            self.chats.push((area, old.chat.clone()));
            y += CHAT_ROW;
        }
        y
    }

    fn lay_out_quiet_buttons(&mut self, buttons: &[Button], y: f32) -> f32 {
        let s = self.scale;
        let mut x = PADDING + 2.0;
        for button in buttons {
            let words = vec![(button.label.clone(), Look::Normal)];
            let label = self.writer.lay_out(&words, 14.0 * s, 400, WIDTH * s);
            let area = Area {
                x,
                y,
                w: size_of(&label).0 / s + 38.0,
                h: 28.0,
            };
            x += area.w + 2.0;
            self.quiet_buttons.push((area, label, button.press.clone()));
        }
        y + 28.0
    }

    /// Gives where the last row of them begins.
    fn lay_out_pills(
        &mut self,
        choices: &[Choice],
        (left, mut y): (f32, f32),
        press: impl Fn(usize) -> Press,
    ) -> f32 {
        let (mut x, right) = (left, WIDTH - PADDING - SETTING_SIDE);
        for (number, choice) in choices.iter().enumerate() {
            let pill = self.add_pill(choice, (x, y), press(number));
            if x > left && x + pill.area.w > right {
                (x, y) = (left, y + PILL + 6.0);
                (pill.area.x, pill.area.y) = (x, y);
            }
            x += pill.area.w + 6.0;
        }
        y
    }

    fn lay_out_setting(&mut self, at: usize, setting: &Setting, top: f32) -> f32 {
        let (left, right) = (PADDING + SETTING_SIDE, WIDTH - PADDING - SETTING_SIDE);
        let mut y = top + 12.0;
        match setting {
            Setting::Words { label, value } => {
                y = self.add_setting_text(label, "", top + 13.0, 200.0) + 14.0;
                let after = self.blocks.last().map_or(left, |b| b.area.x + b.area.w) + 20.0;
                self.add_line(
                    value,
                    16.0,
                    self.colors.dim,
                    (after, top + 13.0),
                    right - after,
                );
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x = right - block.area.w;
                }
                self.setters.push(Setter {
                    area: Area {
                        x: PADDING,
                        y: top,
                        w: WIDTH - PADDING * 2.0,
                        h: y - top,
                    },
                    press: Press::Set(at, 0),
                    look: SetterLook::Row,
                });
            }
            Setting::Choice {
                label,
                about,
                other_abouts,
                choices,
            } => {
                let press = |number| Press::Set(at, number);
                let first = self.setters.len();
                self.lay_out_pills(choices, (left, top + 9.0), press);
                let pills = &self.setters[first..];
                let width = pills.last().map_or(0.0, |pill| pill.area.x + pill.area.w) - left;
                let is_one_row = pills.iter().all(|pill| pill.area.y == top + 9.0);
                let words = vec![(label.clone(), Look::Normal)];
                let s = self.scale;
                let label_width = size_of(&self.writer.lay_out(&words, 16.0 * s, 600, 9e3)).0 / s;
                if about.is_empty() && is_one_row && label_width + width + 20.0 < right - left {
                    for pill in &mut self.setters[first..] {
                        pill.area.x += right - left - width;
                    }
                    return self.add_setting_text(label, "", top + 13.0, right - left) + 14.0;
                }
                self.setters.truncate(first);
                let shown = self.blocks.len();
                let room = other_abouts.iter().fold(0.0, |room: f32, other| {
                    let below = self.add_setting_text(label, other, y, right - left);
                    self.blocks.truncate(shown);
                    room.max(below)
                });
                y = self.add_setting_text(label, about, y, right - left);
                y = y.max(room) + 9.0;
                y = self.lay_out_pills(choices, (left, y), press) + PILL + 14.0;
            }
            Setting::Switch { label, about, on } => {
                y = self.add_setting_text(label, about, y, right - left - 62.0) + 13.0;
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

    fn add_pill(&mut self, choice: &Choice, (x, y): (f32, f32), press: Press) -> &mut Setter {
        let pieces = vec![(choice.label.clone(), Look::Normal)];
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
                lit: choice.lit,
                off: choice.off,
            },
        });
        self.setters.last_mut().expect("one was just added")
    }

    fn draw_settings(&mut self, canvas: &mut PixmapMut) {
        let s = self.scale;
        if let Some(area) = self.settings {
            fill_round(canvas, area, 12.0, self.colors.option, s);
            for y in &self.setting_lines {
                let line = Area {
                    y: *y,
                    h: 1.0,
                    ..area
                };
                fill_round(canvas, line, 0.0, self.colors.button, s);
            }
        }
        for setter in &mut self.setters {
            let area = setter.area;
            let hovered = self
                .mouse
                .is_some_and(|mouse| setter_area(setter).holds(mouse));
            match &mut setter.look {
                SetterLook::Row if hovered => {
                    fill_round(canvas, area, 12.0, self.colors.button, s);
                }
                SetterLook::Row => {}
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
    fn lay_out_field(&mut self, content: &Content, mut y: f32) -> f32 {
        let attached = &content.attached;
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
        self.field_inset = match content.hears {
            Some(_) => BUBBLE_SIDE + BARS as f32 * BAR_STEP + 10.0,
            None => BUBBLE_SIDE,
        };
        let button_room = match content.field_button {
            Some(_) => 48.0,
            None => BUBBLE_SIDE,
        };
        let across = inner - self.field_inset - button_room;
        let fonts = &mut self.writer.fonts;
        let tall = self.input.with_buffer_mut(|buffer| {
            buffer.set_metrics(Metrics::new(16.0 * s, (23.0 * s).round()));
            buffer.set_wrap(Wrap::WordOrGlyph);
            buffer.set_size(Some(across * s), None);
            buffer.shape_until_scroll(fonts, false);
            (size_of(buffer).1 / s).clamp(23.0, TALLEST_INPUT)
        });
        let (width, height) = (across * s, tall * s);
        self.input
            .with_buffer_mut(|buffer| buffer.set_size(Some(width), Some(height + 1.0)));
        self.input.shape_as_needed(fonts, false);
        let area = Area {
            x: PADDING,
            y,
            w: inner,
            h: tall + 22.0,
        };
        self.field_button = content.field_button.clone().map(|press| {
            let button = Area {
                x: area.x + area.w - 39.5,
                y: area.y + area.h - 39.5,
                w: 34.0,
                h: 34.0,
            };
            (button, press)
        });
        self.field = Some(area);
        y + area.h + GAP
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
            (self.scroll, self.has_scrolled) = (0.0, false);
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
        let (pieces, addresses) = match from {
            From::Ai => read_links(words),
            _ => (Pieces::new(), vec![]),
        };
        let (pieces, room, color, fill) = match from {
            From::User => (
                vec![(shorten(words, LONGEST_QUESTION), Look::Normal)],
                widest * 0.8,
                self.colors.text,
                self.colors.own_bubble,
            ),
            From::Ai => (pieces, widest, self.colors.text, self.colors.bubble),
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
            bubble: Area { x, y: top, w, h },
            color,
            fill,
            links: if addresses.is_empty() {
                vec![]
            } else {
                let place = |[x, y, w, h]: [f32; 4]| Area {
                    x: x / s,
                    y: y / s,
                    w: w / s,
                    h: h / s,
                };
                let links = links_in(&buffer).into_iter();
                links.map(|(at, link)| (at, place(link))).collect()
            },
            addresses,
            buffer,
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
        for (area, _) in &self.chats {
            if self.mouse.is_some_and(|mouse| area.holds(mouse)) {
                fill_round(canvas, *area, 10.0, self.colors.button, s);
            }
        }
        if let (Some((first, _)), Some((last, _))) = (self.chats.first(), self.chats.last()) {
            let seen = Area {
                h: last.y + last.h - first.y,
                ..*first
            };
            draw_scroll_bar(
                canvas,
                seen,
                WIDTH - 11.0,
                self.chats_scroll.round() * CHAT_ROW,
                seen.h + self.content.chats.len().saturating_sub(MOST_CHATS_SEEN) as f32 * CHAT_ROW,
                s,
                self.colors,
            );
        }
        for (area, away) in &self.attached {
            fill_round(canvas, *area, 10.0, self.colors.code_box, s);
            if self.mouse.is_some_and(|mouse| away.holds(mouse)) {
                fill_round(canvas, *away, 15.0, self.colors.button, s);
            }
            draw_icon(canvas, *away, Icon::Cross, 1.0, self.colors.dim, s);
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
        self.draw_pick_hints(canvas);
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
        for (area, label, press) in &mut self.quiet_buttons {
            let is_hovered = hovered(area);
            if is_hovered {
                fill_round(canvas, *area, 9.0, self.colors.button, s);
            }
            let icon = match press {
                Press::Copy => Icon::Copy,
                Press::AskToUndo => Icon::Undo,
                _ => Icon::Terminal,
            };
            let place = Area { w: 30.0, ..*area };
            draw_icon(canvas, place, icon, 0.8, self.colors.dim, s);
            let after = Area {
                x: area.x + 27.0,
                y: area.y + 4.0,
                ..*area
            };
            let ink = if is_hovered {
                self.colors.text
            } else {
                self.colors.dim
            };
            write(canvas, &mut self.writer, label, &window(after, s, 0.0), ink);
        }
        for (area, icon, _) in &self.controls {
            draw_control(canvas, *area, *icon, hovered(area), s, self.colors);
        }
        if let Some((area, label, color)) = &mut self.mode {
            let inside = Area {
                x: area.x + 1.0,
                y: area.y + 1.0,
                w: area.w - 2.0,
                h: area.h - 2.0,
            };
            let paper = if hovered(area) {
                self.colors.button
            } else {
                self.colors.field
            };
            fill_round(canvas, *area, 12.5, color.as_rgba(), s);
            fill_round(canvas, inside, 11.5, paper, s);
            let words = Area {
                x: area.x + 11.0,
                y: area.y + 3.0,
                ..*area
            };
            write(
                canvas,
                &mut self.writer,
                label,
                &window(words, s, 0.0),
                *color,
            );
        }
        self.draw_field(canvas);
    }

    fn draw_pick_hints(&mut self, canvas: &mut PixmapMut) {
        let Some([click, enter]) = &mut self.pick_hints else {
            return;
        };
        let s = self.scale;
        for (area, option) in &self.options {
            let is_hovered = self.mouse.is_some_and(|mouse| area.holds(mouse));
            let hint = match (is_hovered, option.lit && self.has_keyboard) {
                (true, _) => &mut *click,
                (_, true) => &mut *enter,
                _ => continue,
            };
            let (width, height) = size_of(hint);
            let place = Area {
                x: area.x + area.w - 16.0 - width / s,
                y: area.y + 10.5,
                w: width / s,
                h: height / s,
            };
            let reaches_it = |block: &Block| {
                let on_row = block.area.y < place.y + place.h && block.area.y + 20.0 > place.y;
                on_row && block.area.x + block.area.w > place.x - 12.0
            };
            if !self.blocks.iter().any(reaches_it) {
                write(
                    canvas,
                    &mut self.writer,
                    hint,
                    &window(place, s, 0.0),
                    self.colors.dim,
                );
            }
        }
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
            let line = (1.3 * s).round().max(1.0);
            for (_, link) in &said.links {
                paint(
                    canvas,
                    &window,
                    (link.x * s) as i32,
                    ((link.y + link.h - 3.5) * s) as i32,
                    (link.w * s) as u32,
                    line as u32,
                    self.colors.caret,
                );
            }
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
        if self.content.hears.is_some() {
            self.draw_open_microphone(canvas, area);
        } else {
            fill_round(canvas, area, 12.0, self.colors.field, s);
        }
        self.draw_field_button(canvas);
        let inside = Area {
            x: area.x + self.field_inset,
            y: area.y + 11.0,
            w: area.w - self.field_inset - 14.0,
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
                _ if self.content.hears.is_some() => self.content.hears.unwrap_or_default(),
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
                if self.content.hears.is_some() {
                    self.colors.text
                } else {
                    self.colors.dim
                },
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

    /// The field in the user's colour, with bars that follow their voice.
    fn draw_open_microphone(&self, canvas: &mut PixmapMut, area: Area) {
        let (s, voice) = (self.scale, self.colors.voice.as_rgba());
        let inside = Area {
            x: area.x + 1.5,
            y: area.y + 1.5,
            w: area.w - 3.0,
            h: area.h - 3.0,
        };
        fill_round(canvas, area, 12.0, voice, s);
        fill_round(canvas, inside, 10.5, self.colors.voice_field, s);
        for (at, size) in self.loudness.iter().enumerate() {
            let height = 4.0 + size * (TALLEST_BAR - 4.0);
            let bar = Area {
                x: area.x + BUBBLE_SIDE + at as f32 * BAR_STEP,
                y: area.y + 22.5 - height / 2.0,
                w: 3.0,
                h: height,
            };
            fill_round(canvas, bar, 1.5, voice, s);
        }
    }

    fn draw_field_button(&self, canvas: &mut PixmapMut) {
        let (Some((area, press)), s) = (&self.field_button, self.scale) else {
            return;
        };
        let is_hovered = self.mouse.is_some_and(|mouse| area.holds(mouse));
        if *press == Press::Talk {
            if is_hovered {
                fill_round(canvas, *area, 10.0, self.colors.button, s);
            }
            return draw_icon(canvas, *area, Icon::Microphone, 1.0, self.colors.dim, s);
        }
        let (fill, ink) = match (self.content.hears.is_some(), is_hovered) {
            (true, false) => (self.colors.voice.as_rgba(), self.colors.on_voice),
            (true, true) => (self.colors.voice_hover, self.colors.on_voice),
            (false, false) => (self.colors.button, self.colors.text),
            (false, true) => (self.colors.button_hover, self.colors.text),
        };
        fill_round(canvas, *area, 10.0, fill, s);
        let square = Area {
            x: area.x + 11.5,
            y: area.y + 11.5,
            w: 11.0,
            h: 11.0,
        };
        fill_round(canvas, square, 2.5, ink.as_rgba(), s);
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
            .chain(self.chats.iter().map(|chat| chat.0))
            .chain(self.links_seen().map(|link| link.0))
            .chain(self.attached.iter().map(|one| one.1));
        let choices = self
            .buttons
            .iter()
            .map(|b| b.0)
            .chain(self.quiet_buttons.iter().map(|b| b.0))
            .chain(self.options.iter().map(|o| o.0));
        rows.chain(choices)
            .chain(self.setters.iter().filter(|s| !s.is_off()).map(setter_area))
            .chain(self.controls.iter().map(|control| control.0))
            .chain(self.mode.iter().map(|mode| mode.0))
            .chain(self.field_button.iter().map(|button| button.0))
    }

    /// The links in the part of the talk that is on the card.
    fn links_seen(&self) -> impl Iterator<Item = (Area, &str)> {
        let current = self.answer.iter();
        let said = self.past.said.iter().chain(current);
        let (talk, _) = self.talk.unwrap_or_default();
        said.flat_map(move |said| {
            said.links.iter().filter_map(move |(at, link)| {
                let top = talk.y + said.bubble.y + BUBBLE_TOP + link.y - self.scroll;
                let (from, to) = (top.max(talk.y), (top + link.h).min(talk.y + talk.h));
                let place = Area {
                    x: talk.x + said.bubble.x + BUBBLE_SIDE + link.x,
                    y: from,
                    w: link.w,
                    h: to - from,
                };
                (place.h > 0.0).then_some((place, said.addresses[*at].as_str()))
            })
        })
    }

    pub fn mouse_down(&mut self) -> Option<Press> {
        let mouse = self.mouse?;
        let controls = self.controls.iter().map(|(area, _, press)| (area, press));
        let quiet = self
            .quiet_buttons
            .iter()
            .map(|(area, _, press)| (area, press));
        let field_button = self.field_button.iter().map(|(area, press)| (area, press));
        let mut small = controls.chain(quiet).chain(field_button);
        if let Some((_, press)) = small.find(|(area, _)| area.holds(mouse)) {
            return Some(press.clone());
        }
        if self.mode.as_ref().is_some_and(|mode| mode.0.holds(mouse)) {
            return Some(Press::Safety);
        }
        if let Some((_, address)) = self.links_seen().find(|(area, _)| area.holds(mouse)) {
            return Some(Press::Link(address.to_owned()));
        }
        if let Some((_, chat)) = self.chats.iter().find(|(area, _)| area.holds(mouse)) {
            return Some(Press::Chat(chat.clone()));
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
            ((x - area.x - self.field_inset) * self.scale) as i32,
            ((y - area.y - 11.0) * self.scale) as i32,
        )
    }

    pub fn scrolled(&mut self, by: f32) {
        if self.has_more_detail() {
            self.detail.scroll_by(by);
        } else if self.content.chats.len() > MOST_CHATS_SEEN {
            self.chats_scroll += by / CHAT_ROW;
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
        SetterLook::Pill { .. } | SetterLook::Row => setter.area,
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
    History,
    Plus,
    Settings,
    Copy,
    Undo,
    Microphone,
}

/// One of the small round buttons at the top.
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
    let color = match icon {
        Icon::Terminal => colors.caret,
        _ => colors.dim,
    };
    draw_icon(canvas, area, icon, 1.0, color, scale);
}

/// Part of a circle, in degrees: 0 is right, 90 is down.
fn arc(path: &mut PathBuilder, (x, y): (f32, f32), radius: f32, from: f32, to: f32) {
    let steps = ((to - from).abs() / 30.0).ceil();
    let step = (to - from).to_radians() / steps;
    let at = |angle: f32, radius: f32| (x + angle.cos() * radius, y + angle.sin() * radius);
    let start = at(from.to_radians(), radius);
    path.move_to(start.0, start.1);
    for number in 0..steps as u32 {
        let angle = from.to_radians() + step * number as f32;
        let bend = at(angle + step / 2.0, radius / (step / 2.0).cos());
        let end = at(angle + step, radius);
        path.quad_to(bend.0, bend.1, end.0, end.1);
    }
}

fn draw_icon(canvas: &mut PixmapMut, area: Area, icon: Icon, size: f32, color: Color, scale: f32) {
    let mut path = PathBuilder::new();
    let lines: &[&[(f32, f32)]] = match icon {
        Icon::Cross => &[&[(-5.0, -5.0), (5.0, 5.0)], &[(-5.0, 5.0), (5.0, -5.0)]],
        Icon::Dash => &[&[(-5.5, 0.0), (5.5, 0.0)]],
        Icon::Plus => &[&[(-6.0, 0.0), (6.0, 0.0)], &[(0.0, -6.0), (0.0, 6.0)]],
        Icon::Terminal => &[
            &[(-7.0, -5.0), (-2.0, 0.0), (-7.0, 5.0)],
            &[(0.5, 5.5), (7.0, 5.5)],
        ],
        Icon::History => {
            arc(&mut path, (0.0, 0.0), 6.9, 180.0, -140.0);
            &[
                &[(-7.0, -7.2), (-7.0, -3.3), (-3.1, -3.3)],
                &[(0.0, -3.8), (0.0, 0.3), (3.0, 1.8)],
            ]
        }
        Icon::Settings => {
            arc(&mut path, (3.0, -3.6), 2.1, 0.0, 360.0);
            arc(&mut path, (-3.0, 3.6), 2.1, 0.0, 360.0);
            &[
                &[(-7.0, -3.6), (0.9, -3.6)],
                &[(5.1, -3.6), (7.0, -3.6)],
                &[(-7.0, 3.6), (-5.1, 3.6)],
                &[(-0.9, 3.6), (7.0, 3.6)],
            ]
        }
        Icon::Copy => &[
            &[
                (-2.5, -2.5),
                (6.5, -2.5),
                (6.5, 6.5),
                (-2.5, 6.5),
                (-2.5, -2.5),
            ],
            &[
                (-4.5, 2.5),
                (-6.5, 2.5),
                (-6.5, -6.5),
                (2.5, -6.5),
                (2.5, -4.5),
            ],
        ],
        Icon::Undo => {
            arc(&mut path, (0.0, 2.6), 6.4, -145.0, 20.0);
            &[&[(-6.6, -5.6), (-6.6, -0.9), (-1.9, -0.9)]]
        }
        Icon::Microphone => {
            arc(&mut path, (0.0, -4.6), 2.7, 180.0, 360.0);
            arc(&mut path, (0.0, -0.2), 2.7, 0.0, 180.0);
            arc(&mut path, (0.0, -0.2), 5.6, 0.0, 180.0);
            &[
                &[(2.7, -4.6), (2.7, -0.2)],
                &[(-2.7, -4.6), (-2.7, -0.2)],
                &[(0.0, 5.4), (0.0, 7.8)],
            ]
        }
    };
    for line in lines {
        path.move_to(line[0].0, line[0].1);
        for (across, down) in &line[1..] {
            path.line_to(*across, *down);
        }
    }
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width: 1.7 / size,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let middle = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let place = Transform::from_scale(scale, scale)
            .pre_translate(middle.0, middle.1)
            .pre_scale(size, size);
        canvas.stroke_path(&path, &paint_of(color.as_rgba()), &stroke, place, None);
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
        card.mouse_moved(Some((WIDTH - 35.0, 27.0)));
        assert_eq!(card.mouse_down(), Some(Press::Close));
    }

    fn middle(area: Area) -> (f32, f32) {
        (area.x + area.w / 2.0, area.y + area.h / 2.0)
    }

    #[test]
    fn every_icon_does_its_own_thing() {
        let mut card = card_with(Content {
            has_tools: true,
            can_start_new: true,
            can_fold: true,
            has_minimized_terminal: true,
            mode: Some(Mode::AlwaysYes),
            field_button: Some(Press::Talk),
            quiet_buttons: vec![Button::new("Copy", Press::Copy)],
            asked: "Hi".into(),
            answer: "Hello".into(),
            typing: true,
            ..Content::default()
        });
        let mut places: Vec<(Area, Press)> = card
            .controls
            .iter()
            .map(|(area, _, press)| (*area, press.clone()))
            .collect();
        assert_eq!(places.len(), 6);
        places.push((card.mode.as_ref().unwrap().0, Press::Safety));
        places.push(card.field_button.clone().unwrap());
        places.push((card.quiet_buttons[0].0, Press::Copy));
        for (area, press) in places {
            card.mouse_moved(Some(middle(area)));
            assert!(card.over_button());
            assert_eq!(card.mouse_down(), Some(press));
        }
    }

    #[test]
    fn only_the_seen_part_of_a_link_opens() {
        let mut card = card_with(Content {
            answer: format!("[First](https://a.b) {}", "and more words ".repeat(300)),
            ..Content::default()
        });
        let place = card.links_seen().next().unwrap().0;
        card.mouse_moved(Some(middle(place)));
        assert!(card.over_button());
        assert_eq!(card.mouse_down(), Some(Press::Link("https://a.b".into())));
        card.scrolled(300.0);
        assert_eq!(card.links_seen().count(), 0);
        assert_eq!(card.mouse_down(), None);
    }

    #[test]
    fn old_chats_are_scrolled_by_rows() {
        let old = |n: usize| Old {
            chat: n.to_string(),
            asked: format!("Question {n}"),
            when: "Yesterday".into(),
        };
        let mut card = card_with(Content {
            chats_title: "Earlier chats",
            chats: Rc::new((0..20).map(old).collect()),
            ..Content::default()
        });
        let height = card.height;
        let mut first_after = |by: f32| {
            card.scrolled(by);
            card.lay_out(1.0);
            assert_eq!(card.height, height);
            card.mouse_moved(Some(middle(card.chats[0].0)));
            card.mouse_down()
        };
        assert_eq!(first_after(0.0), Some(Press::Chat("0".into())));
        assert_eq!(first_after(CHAT_ROW * 2.0), Some(Press::Chat("2".into())));
        assert_eq!(first_after(9e3), Some(Press::Chat("12".into())));
    }

    #[test]
    fn the_bars_follow_the_voice_and_rest_in_silence() {
        let mut card = Card::new();
        assert!(!card.heard(0.0), "nothing to draw again");
        assert!(card.heard(1000.0));
        let size = card.loudness[BARS - 1];
        assert!(size > 0.3 && size < 1.0);
        assert!(card.heard(9e9) && card.loudness[BARS - 1] == 1.0);
        for _ in 0..BARS {
            card.heard(0.0);
        }
        assert!(!card.heard(QUIETEST / 2.0));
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

    #[test]
    fn the_settings_keep_their_size_and_place() {
        use crate::ai::Ai;
        use crate::settings::{Aloud, Settings};
        use crate::settings_screen::{Now, Page, tests::screen};
        let mut card = card_with(Content::default());
        let mut heights = vec![];
        let mut places: Vec<(Press, f32, f32)> = vec![];
        for (at, mode) in Mode::ALL.into_iter().enumerate() {
            let settings = Settings {
                aloud: Aloud::ALL[at % Aloud::ALL.len()],
                ..Settings::default()
            };
            let now = Now {
                settings: &settings,
                mode,
                listens: false,
                hearing: Hearing::Ready,
            };
            for page in Page::ALL {
                card.content = screen(page, &Ai::ALL, true).content(&now, "");
                heights.push(card.lay_out(1.0));
                if page != Page::General {
                    let place = |setter: &Setter| {
                        let press = setter.press.clone();
                        (press, setter.area.x, setter.area.y)
                    };
                    places.extend(card.setters.iter().map(place));
                }
            }
            let mut naming = screen(Page::General, &Ai::ALL, true);
            naming.set(0, 0);
            card.content = naming.content(&now, "Luna");
            heights.push(card.lay_out(1.0));
        }
        heights.dedup();
        assert_eq!(heights.len(), 1, "{heights:?}");
        let rounds: Vec<_> = places.chunks(places.len() / Mode::ALL.len()).collect();
        assert!(rounds.iter().all(|round| round == &rounds[0]));
    }

    /// `SETTINGS_SHEET=/some/file.png cargo test --release draws_the_settings` saves a picture to check by eye.
    #[test]
    fn draws_the_settings() {
        use crate::ai::Ai;
        use crate::settings_screen::{Now, Page, tests::screen};
        let shown = |page: Page, installed: &[Ai], backs_up: bool| {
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
            screen(page, installed, backs_up).content(&now, "")
        };
        let scale = 2.0;
        let wide = (WIDTH * scale) as u32;
        let mut sheet = Pixmap::new(wide * 2 + 120, 2700).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(135, 145, 166, 255));
        let looks: [(&'static Colors, &[Ai], bool); 2] =
            [(&DARK, &Ai::ALL, true), (&LIGHT, &[Ai::Claude], false)];
        for (at, (colors, installed, backs_up)) in looks.into_iter().enumerate() {
            let mut y = 40;
            for page in Page::ALL {
                let mut card = card_with(shown(page, installed, backs_up));
                card.use_colors(colors);
                let height = card.lay_out(scale);
                assert!(height < 560, "it has to fit on a small screen");
                let mut one = Pixmap::new(wide, (height as f32 * scale) as u32).unwrap();
                card.draw(&mut one.as_mut());
                let x = 40 + at as i32 * (wide as i32 + 40);
                let (paint, straight) = (PixmapPaint::default(), Transform::identity());
                sheet
                    .as_mut()
                    .draw_pixmap(x, y, one.as_ref(), &paint, straight, None);
                y += one.height() as i32 + 40;
                if page == Page::General {
                    let is_antigravity = |setter: &&Setter| setter.press == Press::Set(2, 1);
                    let antigravity = card.setters.iter().find(is_antigravity).unwrap().area;
                    card.mouse_moved(Some(middle(antigravity)));
                    let pressed = (at == 0).then_some(Press::Set(2, 1));
                    assert_eq!(
                        card.mouse_down(),
                        pressed,
                        "only an installed AI can be picked"
                    );
                }
            }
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
        let old = |asked: &str, when: &str| Old {
            chat: String::new(),
            asked: asked.into(),
            when: when.into(),
        };
        let empty = Content {
            has_tools: true,
            can_start_new: true,
            field_button: Some(Press::Talk),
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
            Content {
                can_start_new: false,
                mode: Some(Mode::AlwaysYes),
                chats_title: "Recent",
                chats: Rc::new(vec![
                    old("Find me a cheap flight to Delhi in March, and compare the three best ones", "10:12"),
                    old("Clean up my downloads", "Yesterday"),
                    old("What is a good name for a cat?", "12 March"),
                ]),
                ..empty.clone()
            },
            Content {
                can_start_new: false,
                hears: Some("Listening. I answer when you stop"),
                field_button: Some(Press::Stop),
                ..empty.clone()
            },
            Content {
                asked: "Find me a cheap flight to Delhi in March".into(),
                status: "Looking it up on the web".into(),
                field_button: Some(Press::Stop),
                ..empty.clone()
            },
            Content {
                asked: "Should my game cost money or show ads?".into(),
                answer: "Charge once. It fits a **game for kids** better.\n\n- Ads in kids' games come with strict rules\n- Parents tend to trust a single price\n- See [what others charge](https://a.b) for more".into(),
                quiet_buttons: vec![Button::new("Copy", Press::Copy), Button::new("Undo", Press::AskToUndo), Button::new("Open in terminal", Press::OpenTerminal)],
                ..empty.clone()
            },
            Content {
                asked: "Clean up my downloads".into(),
                headline: "Move old files to the bin?".into(),
                detail: long_command(),
                buttons: vec![Button { key: "read it all first", off: true, ..Button::new("Yes", Press::Yes) }, no()],
                ..empty.clone()
            },
            Content {
                asked: "Make my terminal font bigger".into(),
                headline: "Change wezterm.lua?".into(),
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
                picks_at_once: true,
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
                picks_at_once: true,
                buttons: vec![Button::new("Back", Press::Back)],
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
                quiet_buttons: vec![Button::new("Copy", Press::Copy), Button::new("Undo", Press::AskToUndo), Button::new("Open in terminal", Press::OpenTerminal)],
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
                typing: true,
                ..Content::default()
            },
            Content {
                has_minimized_terminal: true,
                mode: Some(Mode::Away),
                ..empty.clone()
            },
            Content {
                asked: "Hey Bendy, what does my day look like?".into(),
                answer: "Your day is quite full. Lunch is with Robin at one, at [Café Soma](https://a.b). Shall I move any of them to Thursday?".into(),
                hears: Some("Listening. Say “bye” to end"),
                field_button: Some(Press::Stop),
                ..empty.clone()
            },
            Content {
                asked: "Please delete my old notes.".into(),
                headline: "Delete the old notes?".into(),
                detail: plain_lines("rm ~/old-notes.txt"),
                buttons: vec![yes(), no()],
                hears: Some("Say yes or no"),
                field_button: Some(Press::Stop),
                ..empty.clone()
            },
            Content {
                chats_title: "Earlier chats",
                chats: Rc::new((0..20).map(|n| old(&format!("Old question number {n}"), "Monday")).collect()),
                typing: false,
                ..empty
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
        let mut sheet = Pixmap::new(width * 3 + 24, 4700).unwrap();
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
            for at in 0..BARS {
                card.heard(200.0 * (1.0 + (at as f32 * 1.3).sin()) * at as f32);
            }
            let height = card.lay_out(scale);
            if card.content.picks_at_once {
                card.mouse_moved(Some(middle(card.options[0].0)));
            }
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
