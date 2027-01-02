use crate::colors::DARK;
use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    SwashImage, Weight, Wrap,
};
use tiny_skia::PixmapMut;

const PREFERRED_FONTS: [&str; 4] = ["Adwaita Sans", "Inter", "Cantarell", "Noto Sans"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    Normal,
    Strong,
    Code,
    /// Which of the addresses of this text it opens.
    Link(usize),
}

pub type Pieces = Vec<(String, Look)>;

pub struct Writer {
    pub fonts: FontSystem,
    pub cache: SwashCache,
    pub link_color: Color,
    family: Option<&'static str>,
}

impl Writer {
    pub fn new() -> Self {
        let mut writer = Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
            link_color: DARK.caret,
            family: None,
        };
        writer.family = writer.first_installed(&PREFERRED_FONTS);
        writer
    }

    pub fn first_installed(&self, names: &[&'static str]) -> Option<&'static str> {
        let has = |name: &&str| {
            self.fonts
                .db()
                .faces()
                .any(|face| face.families.iter().any(|(family, _)| family == name))
        };
        names.iter().copied().find(has)
    }

    pub fn attrs(&self, weight: u16) -> Attrs<'static> {
        Attrs::new()
            .family(self.family.map_or(Family::SansSerif, Family::Name))
            .weight(Weight(weight))
    }

    pub fn lay_out(&mut self, pieces: &Pieces, size: f32, weight: u16, width: f32) -> Buffer {
        self.lay_out_again(None, pieces, size, weight, width)
    }

    /// Lines that are the same as in the earlier text keep their finished layout, so a growing answer costs
    /// only its last line.
    pub fn lay_out_again(
        &mut self,
        earlier: Option<Buffer>,
        pieces: &Pieces,
        size: f32,
        weight: u16,
        width: f32,
    ) -> Buffer {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, (size * 1.42).round()));
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_size(Some(width), None);
        let (normal, link_color) = (self.attrs(weight), self.link_color);
        let spans = pieces.iter().map(|(text, look)| {
            let attrs = match look {
                Look::Normal => normal.clone(),
                Look::Strong => normal.clone().weight(Weight(700)),
                Look::Code => Attrs::new().family(Family::Monospace),
                Look::Link(address) => normal.clone().color(link_color).metadata(address + 1),
            };
            (text.as_str(), attrs)
        });
        buffer.set_rich_text(spans, &normal, Shaping::Advanced, None);
        let is_alike =
            |old: &Buffer| old.metrics() == buffer.metrics() && old.size() == buffer.size();
        if let Some(earlier) = earlier.filter(is_alike) {
            for (line, finished) in buffer.lines.iter_mut().zip(earlier.lines) {
                if line.text() == finished.text() && line.attrs_list() == finished.attrs_list() {
                    *line = finished;
                }
            }
        }
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }
}

/// Where the links are in a text that was laid out, each with the number of its address: across, down to the line
/// under it, and how wide and tall its part of this row is.
pub fn links_in(buffer: &Buffer) -> Vec<(usize, [f32; 4])> {
    let mut found: Vec<(usize, [f32; 4])> = vec![];
    for run in buffer.layout_runs() {
        let first_in_row = found.len();
        for glyph in run.glyphs.iter().filter(|glyph| glyph.metadata > 0) {
            let address = glyph.metadata - 1;
            match found[first_in_row..].last_mut() {
                Some((last, [x, .., w, _])) if *last == address => *w = glyph.x + glyph.w - *x,
                _ => found.push((address, [glyph.x, run.line_top, glyph.w, run.line_height])),
            }
        }
    }
    found
}

pub fn size_of(buffer: &Buffer) -> (f32, f32) {
    buffer.layout_runs().fold((0.0, 0.0), |(w, _), run| {
        (f32::max(w, run.line_w), run.line_top + run.line_height)
    })
}

/// Only rows between `top` and `bottom` are touched, so scrolled text stays inside its box.
pub struct Window {
    pub x: f32,
    pub y: f32,
    pub top: f32,
    pub bottom: f32,
}

pub fn paint(
    canvas: &mut PixmapMut,
    window: &Window,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    color: Color,
) {
    let (width, height) = (canvas.width() as i32, canvas.height() as i32);
    let left = window.x as i32 + x;
    let top = window.y as i32 + y;
    let rows =
        top.max(window.top as i32).max(0)..(top + h as i32).min(window.bottom as i32).min(height);
    let columns = left.max(0)..(left + w as i32).min(width);
    let [r, g, b, a] = color.as_rgba();
    let pixels = canvas.data_mut();
    if a == 255 && !columns.is_empty() {
        for row in rows {
            let from = (row * width) as usize;
            let row =
                &mut pixels[(from + columns.start as usize) * 4..(from + columns.end as usize) * 4];
            row.as_chunks_mut::<4>().0.fill([r, g, b, 255]);
        }
        return;
    }
    for row in rows {
        for column in columns.clone() {
            let pixel = &mut pixels.as_chunks_mut::<4>().0[(row * width + column) as usize];
            *pixel = blend(*pixel, [r, g, b, 255], a);
        }
    }
}

pub fn write(
    canvas: &mut PixmapMut,
    writer: &mut Writer,
    buffer: &mut Buffer,
    window: &Window,
    color: Color,
) {
    buffer.shape_until_scroll(&mut writer.fonts, false);
    for run in buffer.layout_runs() {
        // Letters may reach a little out of their own line.
        let (top, room) = (window.y + run.line_top, run.line_height);
        if top + 2.0 * room < window.top {
            continue;
        }
        if top - room > window.bottom {
            break;
        }
        for glyph in run.glyphs {
            let ink = glyph.color_opt.unwrap_or(color);
            let physical = glyph.physical((0.0, run.line_y), 1.0);
            if let Some(image) = writer
                .cache
                .get_image(&mut writer.fonts, physical.cache_key)
            {
                stamp(canvas, window, image, physical.x, physical.y, ink);
            }
        }
    }
}

fn stamp(
    canvas: &mut PixmapMut,
    window: &Window,
    image: &SwashImage,
    x: i32,
    y: i32,
    color: Color,
) {
    let (x, y) = (x + image.placement.left, y - image.placement.top);
    let (across, down) = (image.placement.width as i32, image.placement.height as i32);
    if image.content != SwashContent::Mask {
        for (at, ink) in (0..).zip(image.data.as_chunks::<4>().0) {
            let ink = Color::rgba(ink[0], ink[1], ink[2], ink[3]);
            paint(canvas, window, x + at % across, y + at / across, 1, 1, ink);
        }
        return;
    }
    let (width, height) = (canvas.width() as i32, canvas.height() as i32);
    let (left, top) = (window.x as i32 + x, window.y as i32 + y);
    let rows =
        top.max(window.top as i32).max(0)..(top + down).min(window.bottom as i32).min(height);
    let columns = left.max(0)..(left + across).min(width);
    if columns.is_empty() {
        return;
    }
    let [r, g, b, _] = color.as_rgba();
    let pixels = canvas.data_mut().as_chunks_mut::<4>().0;
    for row in rows {
        let from = (row * width) as usize;
        let row_of_image = ((row - top) * across) as usize;
        let ink = &image.data[row_of_image + (columns.start - left) as usize..][..columns.len()];
        let under = &mut pixels[from + columns.start as usize..from + columns.end as usize];
        for (pixel, alpha) in under.iter_mut().zip(ink) {
            *pixel = blend(*pixel, [r, g, b, 255], *alpha);
        }
    }
}

fn blend(under: [u8; 4], ink: [u8; 4], alpha: u8) -> [u8; 4] {
    let alpha = u32::from(alpha);
    let mix = |i: usize| {
        ((u32::from(ink[i]) * alpha + u32::from(under[i]) * (255 - alpha) + 127) / 255) as u8
    };
    [mix(0), mix(1), mix(2), mix(3)]
}

/// The first line without the marks for bold and the like.
pub fn first_line(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().to_owned();
    read_marks(&line)
        .into_iter()
        .map(|(words, _)| words)
        .collect()
}

/// For words that are only looked at.
pub fn read_marks(markdown: &str) -> Pieces {
    let mut pieces = read_links(markdown).0;
    for (_, look) in &mut pieces {
        if matches!(look, Look::Link(_)) {
            *look = Look::Normal;
        }
    }
    pieces
}

/// The text, and the web addresses its links open.
pub fn read_links(markdown: &str) -> (Pieces, Vec<String>) {
    let mut read = Reader::default();
    let mut in_code = false;
    for line in markdown.trim_end().lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            read.add(&format!("{line}\n"), Look::Code);
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let body = line.trim_start();
        if let Some(heading) = body.strip_prefix('#') {
            read.words(heading.trim_start_matches('#').trim(), Look::Strong);
        } else if let Some(item) = body.strip_prefix("- ").or(body.strip_prefix("* ")) {
            read.add(&format!("{indent}•  "), Look::Normal);
            read.line(item);
        } else {
            read.add(indent, Look::Normal);
            read.line(body);
        }
        read.add("\n", Look::Normal);
    }
    if let Some((last, _)) = read.pieces.last_mut() {
        last.truncate(last.trim_end_matches('\n').len());
    }
    read.pieces.retain(|(text, _)| !text.is_empty());
    (read.pieces, read.addresses)
}

#[derive(Default)]
struct Reader {
    pieces: Pieces,
    addresses: Vec<String>,
}

impl Reader {
    fn add(&mut self, text: &str, look: Look) {
        if !text.is_empty() {
            self.pieces.push((text.to_owned(), look));
        }
    }

    fn line(&mut self, line: &str) {
        let mut rest = line;
        while !rest.is_empty() {
            let marks = [("**", Look::Strong), ("`", Look::Code)];
            let next = marks
                .into_iter()
                .filter_map(|(mark, look)| {
                    let start = rest.find(mark)?;
                    let inside = start + mark.len();
                    let end = inside + rest[inside..].find(mark)?;
                    (end > inside).then_some((start, inside, end, end + mark.len(), look))
                })
                .min_by_key(|found| found.0);
            let Some((start, inside, end, after, look)) = next else {
                break;
            };
            // The words of a link may have marks of their own.
            if let Some(link) =
                next_link(rest).filter(|link| link.start < start && link.end > start)
            {
                self.words(&rest[..link.end], Look::Normal);
                rest = &rest[link.end..];
                continue;
            }
            self.words(&rest[..start], Look::Normal);
            match look {
                Look::Code => self.add(&rest[inside..end], look),
                _ => self.words(&rest[inside..end], look),
            }
            rest = &rest[after..];
        }
        self.words(rest, Look::Normal);
    }

    /// Text in one look, except for the links in it.
    fn words(&mut self, text: &str, look: Look) {
        let mut rest = text;
        while let Some(link) = next_link(rest) {
            self.add(&rest[..link.start], look);
            let words = link.words.replace("**", "").replace('`', "");
            if is_web_address(link.address) {
                self.add(&words, Look::Link(self.addresses.len()));
                self.addresses.push(link.address.to_owned());
            } else {
                self.add(&words, look);
            }
            rest = &rest[link.end..];
        }
        self.add(rest, look);
    }
}

struct Link<'a> {
    start: usize,
    end: usize,
    words: &'a str,
    address: &'a str,
}

fn is_web_address(address: &str) -> bool {
    ["https://", "http://"]
        .iter()
        .any(|start| address.len() > start.len() && address.starts_with(start))
}

/// `[words](address)`, or an address on its own.
fn next_link(text: &str) -> Option<Link<'_>> {
    let (named, bare) = (named_link(text), bare_link(text));
    match (&named, &bare) {
        (Some(one), Some(other)) if other.start < one.start => bare,
        (None, _) => bare,
        _ => named,
    }
}

fn named_link(text: &str) -> Option<Link<'_>> {
    let middle = text.find("](")?;
    let start = text[..middle].rfind('[')?;
    let address = &text[middle + 2..];
    let mut open = 1;
    let length = address.find(|c| {
        open += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        open == 0
    })?;
    Some(Link {
        start,
        end: middle + 2 + length + 1,
        words: &text[start + 1..middle],
        // A title may follow the address.
        address: address[..length].split_whitespace().next().unwrap_or(""),
    })
}

fn bare_link(text: &str) -> Option<Link<'_>> {
    let start = [text.find("https://"), text.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let length = text[start..]
        .find(|c: char| c.is_whitespace() || "<>\"*`[]".contains(c))
        .unwrap_or(text.len() - start);
    let mut address = text[start..start + length].trim_end_matches(['.', ',', ';', ':', '!', '?']);
    while address.ends_with(')') && address.matches(')').count() > address.matches('(').count() {
        address = address[..address.len() - 1].trim_end_matches(['.', ',']);
    }
    is_web_address(address).then_some(Link {
        start,
        end: start + address.len(),
        words: address,
        address,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(text: &str, look: Look) -> (String, Look) {
        (text.to_owned(), look)
    }

    #[test]
    fn reads_bold_code_and_lists() {
        let pieces = read_marks("Use **this** or `that`\n- one");
        assert_eq!(
            pieces,
            [
                piece("Use ", Look::Normal),
                piece("this", Look::Strong),
                piece(" or ", Look::Normal),
                piece("that", Look::Code),
                piece("\n", Look::Normal),
                piece("•  ", Look::Normal),
                piece("one", Look::Normal),
            ]
        );
    }

    #[test]
    fn half_written_marks_are_left_alone() {
        assert_eq!(read_marks("a **b"), [piece("a **b", Look::Normal)]);
    }

    #[test]
    fn links_open_web_addresses_only() {
        let read = |text: &str| {
            let (pieces, addresses) = read_links(text);
            let shown: String = pieces.iter().map(|(words, _)| words.as_str()).collect();
            let links = pieces.into_iter().filter_map(|(words, look)| match look {
                Look::Link(at) => Some(format!("{words} > {}", addresses[at])),
                _ => None,
            });
            (shown, links.collect::<Vec<_>>())
        };
        for (text, shown, links) in [
            (
                "see [the page](https://a.b) now",
                "see the page now",
                vec!["the page > https://a.b"],
            ),
            ("[notes](/home/me/notes.md)", "notes", vec![]),
            ("[it](javascript:alert)", "it", vec![]),
            (
                "**[Café](https://a.b/x \"Title\")**, or [`b`](https://b.c)",
                "Café, or b",
                vec!["Café > https://a.b/x", "b > https://b.c"],
            ),
            (
                "(see https://a.b/c_(d)). Also https://e.f, or http://g.h?i=1.",
                "(see https://a.b/c_(d)). Also https://e.f, or http://g.h?i=1.",
                vec![
                    "https://a.b/c_(d) > https://a.b/c_(d)",
                    "https://e.f > https://e.f",
                    "http://g.h?i=1 > http://g.h?i=1",
                ],
            ),
            (
                "[film](https://w.org/Up_(film)) and [half](https://",
                "film and [half](https://",
                vec!["film > https://w.org/Up_(film)"],
            ),
            ("`curl https://a.b`", "curl https://a.b", vec![]),
        ] {
            let links: Vec<String> = links.into_iter().map(str::to_owned).collect();
            assert_eq!(read(text), (shown.to_owned(), links), "{text}");
        }
        assert_eq!(read_marks("[a](https://b)"), [piece("a", Look::Normal)]);
    }

    #[test]
    fn a_link_over_two_rows_has_two_places() {
        let mut writer = Writer::new();
        let (pieces, _) = read_links("Before [some longer words in a link](https://a.b) after");
        let buffer = writer.lay_out(&pieces, 16.0, 400, 150.0);
        let places = links_in(&buffer);
        assert!(places.len() >= 2);
        assert!(places.iter().all(|(address, _)| *address == 0));
        assert!(places[0].1[0] > 30.0 && places[1].1[1] > places[0].1[1]);
    }
}
