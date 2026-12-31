use crate::changes::{Line, Shade};
use crate::robot::rounded;
use crate::text::{Look, Pieces, Window, Writer, paint, read_marks, size_of, write};
use cosmic_text::{Action, Buffer, Color, Cursor, Edit, Editor, Metrics, Motion, Selection, Shaping, Wrap};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

pub const WIDTH: f32 = 540.0;
const PADDING: f32 = 24.0;
const GAP: f32 = 12.0;
const CORNER: f32 = 22.0;
const TALLEST_ANSWER: f32 = 400.0;
const TALLEST_INPUT: f32 = 116.0;
const TALLEST_DETAIL: f32 = 200.0;
const DETAIL_LINE: f32 = 20.0;
const LONGEST_BIG_ANSWER: usize = 110;

const BACKGROUND: [u8; 4] = [21, 19, 26, 246];
pub const EDGE: Color = Color::rgba(226, 218, 240, 92);
const FIELD: [u8; 4] = [36, 33, 43, 255];
pub const CODE_BOX: [u8; 4] = [7, 6, 10, 255];
const BUTTON: [u8; 4] = [48, 44, 56, 255];
const BUTTON_HOVER: [u8; 4] = [66, 61, 77, 255];
const OPTION: [u8; 4] = [34, 31, 41, 255];
const LIT_OPTION: [u8; 4] = [53, 48, 64, 255];
const LIGHT: [u8; 4] = [120, 215, 255, 255];
const QUIET_LINE: [u8; 4] = [119, 112, 127, 255];
const MAIN_BUTTON: [u8; 4] = [242, 239, 245, 255];
const MAIN_BUTTON_HOVER: [u8; 4] = [255, 255, 255, 255];
const BRIGHT: Color = Color::rgb(242, 239, 245);
pub const DIM: Color = Color::rgb(168, 161, 178);
const DARK: Color = Color::rgb(23, 20, 29);
pub const WARNING: Color = Color::rgb(255, 200, 110);
const OFF: Color = Color::rgb(127, 120, 136);
const DARK_DIM: Color = Color::rgb(103, 98, 112);
const REMOVED: Color = Color::rgb(255, 157, 145);
pub const ADDED: Color = Color::rgb(143, 224, 168);
pub const CARET: Color = Color::rgb(120, 215, 255);
const SELECTED: Color = Color::rgb(66, 84, 122);

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Yes,
    No,
    Pick(usize),
    Confirm,
    Back,
    ShowModes,
    Stop,
    NewChat,
    OpenTerminal,
    CloseTerminal,
    Job(u64),
    /// Leaves out one of the things that go along with the question.
    Detach(usize),
    /// Asks this right away.
    Ready(&'static str),
    AskToUndo,
    Undo,
    KeepChanges,
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub label: String,
    pub press: Press,
    pub main: bool,
    /// The key that does the same, shown small next to the label.
    pub key: &'static str,
    pub off: bool,
    /// Kept at the right edge, away from the other buttons.
    pub aside: bool,
    pub warns: bool,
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

/// Another job, on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub number: u64,
    pub label: String,
    pub state: &'static str,
    pub shade: Option<Color>,
}

impl Button {
    pub fn new(label: &str, press: Press) -> Self {
        Self { label: label.to_owned(), press, main: false, key: "", off: false, aside: false, warns: false }
    }
}

#[derive(Default, Clone, PartialEq)]
pub struct Content {
    pub jobs: Vec<Row>,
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
    pub buttons: Vec<Button>,
    pub beside_buttons: String,
    pub typing: bool,
    pub wants_yes: bool,
}

#[derive(Clone, Copy, Default)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn holds(&self, (x, y): (f32, f32)) -> bool {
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

struct Block {
    area: Area,
    buffer: Buffer,
    color: Color,
}

pub struct Card {
    pub content: Content,
    pub has_keyboard: bool,
    /// The keys go to the terminal instead of the box.
    pub terminal_has_keys: bool,
    pub writer: Writer,
    input: Editor<'static>,
    scale: f32,
    blocks: Vec<Block>,
    answer: Option<(Area, Buffer, f32)>,
    code_box: Option<Area>,
    detail: Detail,
    dividers: Vec<f32>,
    jobs: Vec<(Area, Row)>,
    /// Each with the spot that leaves it out.
    attached: Vec<(Area, Area)>,
    options: Vec<(Area, Opt)>,
    buttons: Vec<(Area, Buffer, Option<Buffer>, Button)>,
    field: Option<Area>,
    close: Area,
    height: f32,
    scroll: f32,
    follow: bool,
    mouse: Option<(f32, f32)>,
    selecting: bool,
}

impl Card {
    pub fn new() -> Self {
        let mut writer = Writer::new();
        let input = Editor::new(Buffer::new(&mut writer.fonts, Metrics::new(16.0, 23.0)));
        let mut card = Self {
            content: Content::default(),
            has_keyboard: false,
            terminal_has_keys: false,
            writer,
            input,
            scale: 1.0,
            blocks: vec![],
            answer: None,
            code_box: None,
            detail: Detail::default(),
            dividers: vec![],
            jobs: vec![],
            attached: vec![],
            options: vec![],
            buttons: vec![],
            field: None,
            close: Area::default(),
            height: 0.0,
            scroll: 0.0,
            follow: false,
            mouse: None,
            selecting: false,
        };
        card.clear_input();
        card
    }

    pub fn typed(&self) -> String {
        self.input.with_buffer(|buffer| {
            buffer.lines.iter().map(|line| line.text()).collect::<Vec<_>>().join("\n").trim().to_owned()
        })
    }

    pub fn is_empty(&self) -> bool {
        self.typed().is_empty()
    }

    pub fn clear_input(&mut self) {
        let attrs = self.writer.attrs(400);
        self.input.set_selection(Selection::None);
        self.input.set_cursor(Cursor::new(0, 0));
        self.input.with_buffer_mut(|buffer| buffer.set_text("", &attrs, Shaping::Advanced, None));
    }

    pub fn scroll_to_top(&mut self) {
        self.scroll = 0.0;
        self.follow = false;
    }

    /// Places everything and returns how tall the card has to be, in screen units.
    pub fn lay_out(&mut self, scale: f32) -> u32 {
        self.scale = scale;
        let s = scale;
        let inner = WIDTH - PADDING * 2.0;
        let content = self.content.clone();
        let mut y = PADDING - 4.0;
        self.blocks.clear();
        self.close = Area { x: WIDTH - 42.0, y: 12.0, w: 30.0, h: 30.0 };

        self.dividers.clear();
        self.jobs.clear();
        for row in content.jobs {
            // The first row makes room for the closing cross.
            let right = if self.jobs.is_empty() { self.close.x - 4.0 } else { WIDTH - PADDING + 10.0 };
            let area = Area { x: PADDING - 10.0, y, w: right - PADDING + 10.0, h: 30.0 };
            self.add_text(vec![(row.state.into(), Look::Normal)], 14.0, 400, row.shade.unwrap_or(DIM), y + 5.5, 120.0);
            let state = self.blocks.last_mut().map_or(0.0, |block| {
                block.area.x = right - 10.0 - block.area.w;
                block.area.x
            });
            self.add_line(&row.label, 15.0, DIM, (PADDING + 18.0, y + 5.0), state - PADDING - 34.0);
            self.jobs.push((area, row));
            y += 32.0;
        }
        let has_jobs = !self.jobs.is_empty();
        if has_jobs {
            y += 6.0;
            self.dividers.push(y);
            y += GAP + 2.0;
        }

        if !content.asked.is_empty() {
            let asked = shorten(&content.asked, 130);
            let room = if content.step.is_empty() { inner - 24.0 } else { inner - 92.0 };
            let top = y;
            y = self.add_text(vec![(asked, Look::Normal)], 15.0, 400, DIM, y, room) + GAP - 4.0;
            if !content.step.is_empty() {
                self.add_text(vec![(content.step.clone(), Look::Normal)], 15.0, 400, DIM, top, 80.0);
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x = self.close.x - 6.0 - block.area.w;
                }
            }
        }
        let mut under_earlier = None;
        for (question, answer) in content.earlier {
            let pieces = vec![(format!("{question} "), Look::Normal), (answer, Look::Strong)];
            y = self.add_text(pieces, 15.0, 400, DIM, y, inner) + 4.0;
            under_earlier = Some(y + 5.0);
        }
        if let Some(divider) = under_earlier {
            self.dividers.push(divider);
            y += GAP + 5.0;
        }
        if !content.headline.is_empty() {
            let room = if content.asked.is_empty() { inner - 24.0 } else { inner };
            y = self.add_text(vec![(content.headline.clone(), Look::Normal)], 20.0, 600, BRIGHT, y, room) + GAP;
        }

        let earlier = self.answer.take().map(|(_, buffer, _)| buffer);
        if !content.answer.trim().is_empty() {
            let short = content.answer.len() <= LONGEST_BIG_ANSWER && !content.answer.trim().contains('\n');
            let (size, weight) = if short { (20.0, 600) } else { (16.0, 400) };
            let room = if content.asked.is_empty() && content.headline.is_empty() { inner - 24.0 } else { inner };
            let pieces = read_marks(&content.answer);
            let buffer = self.writer.lay_out_again(earlier, &pieces, size * s, weight, room * s);
            let full = size_of(&buffer).1 / s;
            let area = Area { x: PADDING, y, w: inner, h: full.min(TALLEST_ANSWER) };
            self.scroll = self.scroll.clamp(0.0, (full - area.h).max(0.0));
            if self.follow {
                self.scroll = (full - area.h).max(0.0);
            }
            y += area.h + GAP;
            self.answer = Some((area, buffer, full));
        } else {
            self.scroll_to_top();
        }

        self.code_box = None;
        if !content.detail.is_empty() {
            self.lay_out_detail(&content.detail, inner - 28.0);
            let height = self.detail.full.min(TALLEST_DETAIL);
            self.code_box = Some(Area { x: PADDING, y, w: inner, h: height + 20.0 });
            y += height + 20.0 + GAP;
            if self.detail.full > height {
                let words = match self.detail.rows_below() {
                    0 => "That is all of it".to_owned(),
                    1 => "1 more line, scroll to read it".to_owned(),
                    more => format!("{more} more lines, scroll to read them"),
                };
                y = self.add_text(vec![(words, Look::Normal)], 14.0, 400, DIM, y - 4.0, inner) + GAP;
            }
        }
        if !content.note.is_empty() {
            y = self.add_text(vec![(content.note.clone(), Look::Normal)], 15.0, 400, DIM, y - 2.0, inner) + GAP;
        }

        self.options.clear();
        for option in content.options {
            let top = y;
            let label = vec![(option.label.clone(), Look::Normal)];
            let mut texts = vec![(label, 16.0, 600, BRIGHT)];
            if !option.about.is_empty() {
                texts.push((vec![(option.about.clone(), Look::Normal)], 14.5, 400, DIM));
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
                let color = if option.lit { CARET } else { DIM };
                self.add_text(vec![(mark, Look::Normal)], 16.0, 600, color, top + 9.0, 24.0);
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x += 16.0;
                }
            }
            y += 10.0;
            self.options.push((Area { x: PADDING, y: top, w: inner, h: y - top }, option));
            y += 6.0;
        }
        if !self.options.is_empty() {
            y += GAP - 6.0;
        }

        self.buttons.clear();
        if !content.buttons.is_empty() {
            let alone = y < PADDING;
            let right = if alone { self.close.x - 8.0 } else { WIDTH - PADDING };
            if alone {
                self.close.y = y + (40.0 - self.close.h) / 2.0;
            }
            let mut x = PADDING;
            for button in content.buttons {
                let pieces: Pieces = vec![(shorten(&button.label, 56), Look::Normal)];
                let buffer = self.writer.lay_out(&pieces, 15.0 * s, 600, inner * s);
                let key = (!button.key.is_empty()).then(|| {
                    self.writer.lay_out(&vec![(button.key.into(), Look::Normal)], 13.5 * s, 500, inner * s)
                });
                let w = size_of(&buffer).0 / s + key.as_ref().map_or(0.0, |key| size_of(key).0 / s + 8.0) + 32.0;
                if x > PADDING && x + w > right {
                    x = PADDING;
                    y += 48.0;
                }
                if button.aside {
                    x = right - w;
                }
                self.buttons.push((Area { x, y, w, h: 40.0 }, buffer, key, button));
                x += w + 8.0;
            }
            if !content.beside_buttons.is_empty() {
                let words = vec![(content.beside_buttons.clone(), Look::Normal)];
                self.add_text(words, 14.0, 400, DIM, y + 10.0, WIDTH - PADDING - x);
                if let Some(block) = self.blocks.last_mut() {
                    block.area.x = x + 4.0;
                }
            }
            y += 40.0 + GAP;
        }

        self.field = None;
        self.attached.clear();
        if content.typing {
            for (at, label) in content.attached.iter().enumerate() {
                let area = Area { x: PADDING, y, w: inner, h: 36.0 };
                self.add_line(label, 15.0, DIM, (area.x + 14.0, y + 8.0), inner - 58.0);
                self.attached.push((area, Area { x: area.x + area.w - 34.0, y: y + 3.0, w: 30.0, h: 30.0 }));
                y += if at + 1 == content.attached.len() { 44.0 } else { 40.0 };
            }
            let alone = y < PADDING;
            let across = if alone { inner - 26.0 } else { inner };
            let fonts = &mut self.writer.fonts;
            let tall = self.input.with_buffer_mut(|buffer| {
                buffer.set_metrics(Metrics::new(16.0 * s, (23.0 * s).round()));
                buffer.set_wrap(Wrap::WordOrGlyph);
                buffer.set_size(Some((across - 28.0) * s), None);
                buffer.shape_until_scroll(fonts, false);
                (size_of(buffer).1 / s).clamp(23.0, TALLEST_INPUT)
            });
            let (width, height) = ((across - 28.0) * s, tall * s);
            self.input.with_buffer_mut(|buffer| buffer.set_size(Some(width), Some(height + 1.0)));
            self.input.shape_as_needed(fonts, false);
            let area = Area { x: PADDING, y, w: across, h: tall + 22.0 };
            if alone {
                self.close.y = area.y + (area.h - self.close.h) / 2.0;
            }
            y += area.h + GAP;
            self.field = Some(area);
        }
        self.height = y - GAP + PADDING - 4.0;
        self.height.ceil() as u32
    }

    fn lay_out_detail(&mut self, lines: &[Line], width: f32) {
        let s = self.scale;
        if self.detail.lines != lines || self.detail.scale != s {
            let is_new = self.detail.lines != lines;
            let mut top = 0.0;
            let rows = lines.iter().map(|line| {
                let buffer = self.writer.lay_out(&vec![(line.text.clone(), Look::Code)], 14.0 * s, 400, width * s);
                let height = (size_of(&buffer).1 / s).max(DETAIL_LINE);
                let color = match line.shade {
                    Shade::Plain => BRIGHT,
                    Shade::Dim => DIM,
                    Shade::Removed => REMOVED,
                    Shade::Added => ADDED,
                };
                top += height;
                DetailRow { buffer, top: top - height, height, color }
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

    /// As much of the text as fits on one line.
    fn add_line(&mut self, text: &str, size: f32, color: Color, (x, y): (f32, f32), width: f32) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let length = text.chars().count();
        let mut fits = (width / size * 2.6) as usize;
        loop {
            let line = if length > fits { shorten(&text, fits) } else { text.clone() };
            self.add_text(vec![(line, Look::Normal)], size, 400, color, y, WIDTH * 3.0);
            let Some(block) = self.blocks.last_mut() else { return };
            block.area.x = x;
            if block.area.w <= width || fits < 4 {
                return;
            }
            fits = fits.min(length) * 9 / 10;
            self.blocks.pop();
        }
    }

    fn add_text(&mut self, pieces: Pieces, size: f32, weight: u16, color: Color, y: f32, width: f32) -> f32 {
        let buffer = self.writer.lay_out(&pieces, size * self.scale, weight, width * self.scale);
        let (w, h) = size_of(&buffer);
        let area = Area { x: PADDING, y, w: w / self.scale, h: h / self.scale };
        self.blocks.push(Block { area, buffer, color });
        area.y + area.h
    }

    pub fn draw(&mut self, canvas: &mut PixmapMut) {
        let s = self.scale;
        draw_background(canvas, BACKGROUND, EDGE, s);
        if let Some(area) = self.code_box {
            fill_round(canvas, area, 10.0, CODE_BOX, s);
            let inside = Area { x: area.x + 14.0, y: area.y + 10.0, w: area.w - 28.0, h: area.h - 20.0 };
            let scroll = self.detail.scroll;
            for row in &mut self.detail.rows {
                if row.top + row.height > scroll && row.top < scroll + inside.h {
                    let window = window(inside, s, scroll - row.top);
                    write(canvas, &mut self.writer, &mut row.buffer, &window, row.color);
                }
            }
            draw_scroll_bar(canvas, inside, area.x + area.w - 9.0, scroll, self.detail.full, s);
        }
        for y in self.dividers.iter().copied() {
            fill_round(canvas, Area { x: PADDING, y, w: WIDTH - PADDING * 2.0, h: 1.0 }, 0.5, BUTTON, s);
        }
        for (area, row) in &self.jobs {
            if self.mouse.is_some_and(|mouse| area.holds(mouse)) {
                fill_round(canvas, *area, 10.0, BUTTON, s);
            }
            let dot = Area { x: PADDING, y: area.y + area.h / 2.0 - 4.0, w: 8.0, h: 8.0 };
            fill_round(canvas, dot, 4.0, row.shade.map_or(QUIET_LINE, |shade| shade.as_rgba()), s);
        }
        for (area, away) in &self.attached {
            fill_round(canvas, *area, 10.0, CODE_BOX, s);
            if self.mouse.is_some_and(|mouse| away.holds(mouse)) {
                fill_round(canvas, *away, 15.0, BUTTON, s);
            }
            draw_cross(canvas, *away, s);
        }
        for (area, option) in &self.options {
            let hovered = self.mouse.is_some_and(|mouse| area.holds(mouse));
            let inside = Area { x: area.x + 2.0, y: area.y + 2.0, w: area.w - 4.0, h: area.h - 4.0 };
            if option.lit {
                fill_round(canvas, *area, 12.0, LIGHT, s);
                fill_round(canvas, inside, 10.0, LIT_OPTION, s);
            } else {
                fill_round(canvas, *area, 12.0, if hovered { BUTTON } else { OPTION }, s);
            }
            if let Mark::Tick(ticked) = option.mark {
                draw_tick(canvas, Area { x: area.x + 14.0, y: area.y + 12.0, w: 17.0, h: 17.0 }, ticked, s);
            }
        }
        for block in &mut self.blocks {
            let window = window(block.area, s, 0.0);
            write(canvas, &mut self.writer, &mut block.buffer, &window, block.color);
        }
        if let Some((area, buffer, full)) = &mut self.answer {
            write(canvas, &mut self.writer, buffer, &window(*area, s, self.scroll), BRIGHT);
            draw_scroll_bar(canvas, *area, WIDTH - 12.0, self.scroll, *full, s);
        }
        let hovered = |area: &Area| self.mouse.is_some_and(|mouse| area.holds(mouse));
        for (area, buffer, key, button) in &mut self.buttons {
            let (color, ink, key_ink) = match (button.main, hovered(area)) {
                _ if button.off => (BUTTON, OFF, OFF),
                (_, over) if button.warns => (if over { BUTTON_HOVER } else { BUTTON }, WARNING, DIM),
                (true, false) => (MAIN_BUTTON, DARK, DARK_DIM),
                (true, true) => (MAIN_BUTTON_HOVER, DARK, DARK_DIM),
                (false, false) => (BUTTON, BRIGHT, DIM),
                (false, true) => (BUTTON_HOVER, BRIGHT, DIM),
            };
            fill_round(canvas, *area, 12.0, color, s);
            let label = Area { x: area.x + 16.0, y: area.y + 9.0, ..*area };
            let after = Area { x: label.x + size_of(buffer).0 / s + 8.0, y: area.y + 10.5, ..*area };
            write(canvas, &mut self.writer, buffer, &window(label, s, 0.0), ink);
            if let Some(key) = key {
                write(canvas, &mut self.writer, key, &window(after, s, 0.0), key_ink);
            }
        }
        if hovered(&self.close) {
            fill_round(canvas, self.close, 15.0, BUTTON, s);
        }
        draw_cross(canvas, self.close, s);
        self.draw_field(canvas);
    }

    fn draw_field(&mut self, canvas: &mut PixmapMut) {
        let (Some(area), s) = (self.field, self.scale) else { return };
        fill_round(canvas, area, 12.0, FIELD, s);
        let inside = Area { x: area.x + 14.0, y: area.y + 11.0, w: area.w - 28.0, h: area.h - 20.0 };
        let window = window(inside, s, 0.0);
        if self.typed().is_empty() {
            let asking = self.content.buttons.iter().any(|button| button.press == Press::No);
            let in_terminal = self.content.buttons.iter().any(|button| button.press == Press::CloseTerminal);
            let hint = match (asking, self.content.answer.is_empty()) {
                _ if in_terminal => "Type here, or click the terminal",
                _ if self.content.wants_yes => "Type yes or no, or tell me what to do instead",
                _ if !self.content.options.is_empty() => "Or type your own answer",
                (true, _) => "Or tell me what to do instead",
                (false, true) => "Ask, or tell me what to do",
                (false, false) => "Say something back",
            };
            let mut buffer = self.writer.lay_out(&vec![(hint.into(), Look::Normal)], 16.0 * s, 400, inside.w * s);
            write(canvas, &mut self.writer, &mut buffer, &window, DIM);
        }
        let caret = if self.has_keyboard && !self.terminal_has_keys { CARET } else { Color::rgba(0, 0, 0, 0) };
        let Writer { fonts, cache, .. } = &mut self.writer;
        self.input.draw(fonts, cache, BRIGHT, caret, SELECTED, BRIGHT, |x, y, w, h, color| {
            let w = if color == caret { w.max((2.0 * s) as u32) } else { w };
            paint(canvas, &window, x, y, w, h, color);
        });
    }

    pub fn mouse_moved(&mut self, to: Option<(f32, f32)>) -> bool {
        let over = |mouse: Option<(f32, f32)>, card: &Self| {
            mouse.and_then(|m| card.places_to_click().position(|area| area.holds(m)))
        };
        let changed = over(self.mouse, self) != over(to, self);
        self.mouse = to;
        if self.selecting && let (Some(area), Some((x, y))) = (self.field, to) {
            let (x, y) = self.in_field(area, x, y);
            self.input.action(&mut self.writer.fonts, Action::Drag { x, y });
            return true;
        }
        changed
    }

    pub fn is_under_mouse(&self) -> bool {
        self.mouse.is_some()
    }

    pub fn over_text(&self) -> bool {
        self.mouse.zip(self.field).is_some_and(|(mouse, field)| field.holds(mouse))
    }

    pub fn over_button(&self) -> bool {
        self.mouse.is_some_and(|m| self.places_to_click().any(|area| area.holds(m)))
    }

    fn places_to_click(&self) -> impl Iterator<Item = Area> {
        let rows = self.jobs.iter().map(|job| job.0).chain(self.attached.iter().map(|one| one.1));
        let choices = self.buttons.iter().map(|b| b.0).chain(self.options.iter().map(|o| o.0));
        rows.chain(choices).chain([self.close])
    }

    pub fn mouse_down(&mut self) -> Option<Press> {
        let mouse = self.mouse?;
        if self.close.holds(mouse) {
            return Some(Press::Close);
        }
        if let Some(area) = self.field.filter(|area| area.holds(mouse)) {
            let (x, y) = self.in_field(area, mouse.0, mouse.1);
            self.input.action(&mut self.writer.fonts, Action::Click { x, y });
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
        self.buttons.iter().find(|(area, ..)| area.holds(mouse)).map(|(.., button)| button.press.clone())
    }

    pub fn is_selecting(&self) -> bool {
        self.selecting
    }

    pub fn mouse_up(&mut self) {
        self.selecting = false;
    }

    fn in_field(&self, area: Area, x: f32, y: f32) -> (i32, i32) {
        (((x - area.x - 14.0) * self.scale) as i32, ((y - area.y - 11.0) * self.scale) as i32)
    }

    pub fn scrolled(&mut self, by: f32) {
        self.follow = false;
        if self.has_more_detail() {
            self.detail.scroll_by(by);
        } else if let Some((area, _, full)) = &self.answer {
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
        self.input.set_selection(Selection::Normal(Cursor::new(0, 0)));
        self.act(Action::Motion(Motion::BufferEnd));
    }

    pub fn go(&mut self, motion: Motion, selecting: bool) {
        if !selecting {
            self.input.set_selection(Selection::None);
        } else if self.input.selection() == Selection::None {
            self.input.set_selection(Selection::Normal(self.input.cursor()));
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

impl Detail {
    /// Never moves further than one boxful, so no line can be skipped.
    fn scroll_by(&mut self, by: f32) {
        let shown = self.full.min(TALLEST_DETAIL);
        let most = shown - DETAIL_LINE;
        self.scroll = (self.scroll + by.clamp(-most.max(0.0), most.max(0.0))).clamp(0.0, self.full - shown);
        self.seen_to_end |= self.rows_below() == 0;
    }

    fn rows_below(&self) -> usize {
        let bottom = self.scroll + self.full.min(TALLEST_DETAIL) + 1.0;
        self.rows.iter().rev().take_while(|row| row.top + row.height > bottom).count()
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
        canvas.fill_path(&path, &paint_of(color), FillRule::Winding, Transform::from_scale(scale, scale), None);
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

fn draw_background_part(canvas: &mut PixmapMut, color: [u8; 4], edge: Color, scale: f32, from: u32, height: u32) {
    let (width, height, up) = (canvas.width() as f32, height as f32, -(from as f32));
    if let Some(path) = rounded(0.0, 0.0, width / scale, height / scale, CORNER) {
        let place = Transform::from_scale(scale, scale).post_translate(0.0, up);
        canvas.fill_path(&path, &paint_of(color), FillRule::Winding, place, None);
    }
    // In whole pixels, so the line stays sharp at any screen scaling.
    let line = scale.round().max(1.0);
    if let Some(path) = rounded(line / 2.0, line / 2.0, width - line, height - line, CORNER * scale - line / 2.0) {
        let stroke = Stroke { width: line, ..Stroke::default() };
        canvas.stroke_path(&path, &paint_of(edge.as_rgba()), &stroke, Transform::from_translate(0.0, up), None);
    }
}

fn draw_scroll_bar(canvas: &mut PixmapMut, area: Area, x: f32, scroll: f32, full: f32, scale: f32) {
    if full > area.h + 1.0 {
        let height = (area.h / full * area.h).max(18.0);
        let y = area.y + scroll / (full - area.h) * (area.h - height);
        fill_round(canvas, Area { x, y, w: 4.0, h: height }, 2.0, BUTTON_HOVER, scale);
    }
}

fn draw_tick(canvas: &mut PixmapMut, area: Area, ticked: bool, scale: f32) {
    let inside = Area { x: area.x + 1.5, y: area.y + 1.5, w: area.w - 3.0, h: area.h - 3.0 };
    fill_round(canvas, area, 5.0, if ticked { LIGHT } else { QUIET_LINE }, scale);
    if !ticked {
        fill_round(canvas, inside, 3.5, OPTION, scale);
        return;
    }
    let mut path = PathBuilder::new();
    path.move_to(area.x + 4.5, area.y + 8.8);
    path.line_to(area.x + 7.5, area.y + 11.8);
    path.line_to(area.x + 12.8, area.y + 5.6);
    if let Some(path) = path.finish() {
        let stroke = Stroke { width: 2.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        canvas.stroke_path(&path, &paint_of([23, 20, 29, 255]), &stroke, Transform::from_scale(scale, scale), None);
    }
}

fn draw_cross(canvas: &mut PixmapMut, area: Area, scale: f32) {
    let (x, y, arm) = (area.x + area.w / 2.0, area.y + area.h / 2.0, 5.0);
    let mut path = PathBuilder::new();
    for side in [-1.0, 1.0] {
        path.move_to(x - arm, y - arm * side);
        path.line_to(x + arm, y + arm * side);
    }
    if let Some(path) = path.finish() {
        let stroke = Stroke { width: 1.8, line_cap: LineCap::Round, ..Stroke::default() };
        canvas.stroke_path(&path, &paint_of([168, 161, 178, 255]), &stroke, Transform::from_scale(scale, scale), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{compare, plain_lines};
    use crate::mode::Mode;
    use tiny_skia::{Pixmap, PixmapPaint};

    fn card_with(content: Content) -> Card {
        let mut card = Card::new();
        card.content = content;
        card.lay_out(1.0);
        card
    }

    #[test]
    fn grows_with_its_words_but_stops_at_a_limit() {
        let short = card_with(Content { answer: "441".into(), ..Content::default() }).height;
        let mut long = card_with(Content { answer: "Many words here. ".repeat(400), ..Content::default() });
        assert!(short < 100.0);
        assert!(long.height > 400.0 && long.height < 480.0);
        long.scrolled(99999.0);
        let (area, _, full) = long.answer.as_ref().unwrap();
        assert_eq!(long.scroll, full - area.h);
    }

    #[test]
    #[ignore]
    fn speed_of_the_card() {
        let paragraph = "Rain **softens** the edges of the day, and `drips` from every leaf in the garden. ".repeat(4);
        for (name, answer) in [
            ("empty box", String::new()),
            ("short answer", "It is 42.".to_owned()),
            ("300 words", vec![paragraph.clone(); 5].join("\n\n")),
            ("2000 words", vec![paragraph.clone(); 33].join("\n\n")),
        ] {
            let mut card = card_with(Content { answer, typing: true, ..Content::default() });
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
        let mut card = card_with(Content { typing: true, ..Content::default() });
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
        let mut card = card_with(Content { buttons: vec![Button::new("Yes", Press::Yes)], ..Content::default() });
        let area = card.buttons[0].0;
        card.mouse_moved(Some((area.x + 4.0, area.y + 4.0)));
        assert_eq!(card.mouse_down(), Some(Press::Yes));
        card.mouse_moved(Some((WIDTH - 27.0, 27.0)));
        assert_eq!(card.mouse_down(), Some(Press::Close));
    }

    fn long_command() -> Vec<Line> {
        (0..40).map(|i| Line::new(&format!("rm old-file-{i}"), Shade::Plain)).collect()
    }

    #[test]
    fn a_long_command_has_to_be_scrolled_to_its_end() {
        let lines = long_command();
        let mut card = Card::new();
        assert!(!card.has_shown_all(&lines), "not on the card yet");
        card = card_with(Content { detail: lines.clone(), ..Content::default() });
        assert!(card.has_more_detail() && !card.has_shown_all(&lines));
        card.scrolled(99999.0);
        assert!(!card.has_shown_all(&lines), "one move cannot jump over lines");
        for _ in 0..5 {
            card.scrolled(300.0);
        }
        assert!(card.has_shown_all(&lines));
        card.scrolled(-300.0);
        assert!(card.has_shown_all(&lines), "scrolling back up does not lock it again");
        let other = plain_lines("rm something-else");
        assert!(!card.has_shown_all(&other), "another command starts over");
    }

    #[test]
    fn a_short_command_needs_no_scrolling() {
        let lines = plain_lines("ls");
        assert!(card_with(Content { detail: lines.clone(), ..Content::default() }).has_shown_all(&lines));
    }

    #[test]
    fn clicking_a_choice_picks_it() {
        let option = |label: &str| Opt { label: label.into(), about: "Why".into(), mark: Mark::Dot, lit: false };
        let mut card = card_with(Content { options: vec![option("A"), option("B")], ..Content::default() });
        let area = card.options[1].0;
        card.mouse_moved(Some((area.x + 200.0, area.y + 20.0)));
        assert!(card.over_button());
        assert_eq!(card.mouse_down(), Some(Press::Pick(1)));
    }

    /// `CARD_SHEET=/some/file.png cargo test --release draws_every_card` saves a picture to check by eye.
    #[test]
    fn draws_every_card() {
        let yes = || Button { main: true, ..Button::new("Yes", Press::Yes) };
        let mode = |mode: Mode| {
            let warns = mode == Mode::AlwaysYes;
            Button { aside: true, warns, ..Button::new(mode.button(), Press::ShowModes) }
        };
        let no = || Button::new("No", Press::No);
        let option = |label: &str, about: &str, mark, lit| Opt { label: label.into(), about: about.into(), mark, lit };
        let enter = |label: &str| Button { key: "Enter", main: true, ..Button::new(label, Press::Confirm) };
        let empty = Content { typing: true, ..Content::default() };
        let row = |label: &str, state, shade| Row { number: 1, label: label.into(), state, shade };
        let cards = [
            Content { buttons: vec![Button::new("Open in terminal", Press::OpenTerminal), mode(Mode::AskMe)], ..empty.clone() },
            Content { headline: "Listening".into(), ..Content::default() },
            Content {
                asked: "Should my game cost money or show ads?".into(),
                answer: "Charge once. It fits a **game for kids** better.\n\n- Ads in kids' games come with strict rules\n- Parents tend to trust a single price\n- See `pricing.md` for more".into(),
                buttons: vec![Button::new("New chat", Press::NewChat), Button::new("Open in terminal", Press::OpenTerminal), mode(Mode::AlwaysYes)],
                ..empty.clone()
            },
            Content {
                asked: "Clean up my downloads".into(),
                headline: "Move old files to the bin. Okay?".into(),
                detail: long_command(),
                buttons: vec![Button { key: "read it all first", off: true, ..Button::new("Yes", Press::Yes) }, no(), mode(Mode::AskMe)],
                ..empty.clone()
            },
            Content {
                asked: "Make my terminal font bigger".into(),
                headline: "Change wezterm.lua. Okay?".into(),
                detail: [Line::new("~/.config/wezterm/wezterm.lua", Shade::Dim)]
                    .into_iter()
                    .chain(compare("a\nconfig.font_size = 11", "a\nconfig.font_size = 13"))
                    .collect(),
                buttons: vec![yes(), no(), mode(Mode::AskMe)],
                wants_yes: true,
                ..empty.clone()
            },
            Content {
                asked: "Find me a cheap flight to Delhi".into(),
                headline: "Use Chrome for this request?".into(),
                detail: plain_lines("Open google.com/travel/flights"),
                note: "Yes lasts until this request is done. Sending a file asks again.".into(),
                buttons: vec![yes(), no(), mode(Mode::AskMe)],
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
                    row("Find a cheap flight to Delhi in March and compare the three best ones", "Working", Some(CARET)),
                    row("Clean up my downloads", "Needs you", Some(WARNING)),
                    row("What is a good name for a cat?", "Done", Some(ADDED)),
                ],
                attached: vec!["“The mitochondria is the powerhouse of the cell, and it makes most of the energy that a cell needs to live.”".into(), "holiday (folder)".into()],
                buttons: vec![Button::new("Explain", Press::Undo), Button::new("Fix writing", Press::Undo), Button::new("Translate", Press::Undo), mode(Mode::AskMe)],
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
                headline: "When I need your permission".into(),
                options: Mode::ALL.map(|m| option(m.name(), m.about(), Mark::Dot, m == Mode::AskMe)).to_vec(),
                buttons: vec![Button::new("Back", Press::ShowModes)],
                ..Content::default()
            },
        ];
        let scale = 1.5;
        let width = (WIDTH * scale) as u32 + 24;
        let mut sheet = Pixmap::new(width * 3 + 24, 3000).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(135, 145, 166, 255));
        let mut bottoms = [24; 3];
        for (i, content) in cards.into_iter().enumerate() {
            let mut card = Card::new();
            card.content = content;
            card.has_keyboard = true;
            if i == 2 {
                card.insert("what about a free trial?");
            }
            let height = card.lay_out(scale);
            let mut one = Pixmap::new((WIDTH * scale) as u32, (height as f32 * scale) as u32).unwrap();
            card.draw(&mut one.as_mut());
            let (x, y) = (24 + (i % 3) as i32 * width as i32, bottoms[i % 3]);
            sheet.as_mut().draw_pixmap(x, y, one.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            bottoms[i % 3] += one.height() as i32 + 24;
        }
        if let Ok(path) = std::env::var("CARD_SHEET") {
            sheet.save_png(path).unwrap();
        }
    }
}
