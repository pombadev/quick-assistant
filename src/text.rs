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
}

pub type Pieces = Vec<(String, Look)>;

pub struct Writer {
    pub fonts: FontSystem,
    pub cache: SwashCache,
    family: Option<&'static str>,
}

impl Writer {
    pub fn new() -> Self {
        let mut writer = Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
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
        let normal = self.attrs(weight);
        let spans = pieces.iter().map(|(text, look)| {
            let attrs = match look {
                Look::Normal => normal.clone(),
                Look::Strong => normal.clone().weight(Weight(700)),
                Look::Code => Attrs::new().family(Family::Monospace),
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
            let glyph = glyph.physical((0.0, run.line_y), 1.0);
            if let Some(image) = writer.cache.get_image(&mut writer.fonts, glyph.cache_key) {
                stamp(canvas, window, image, glyph.x, glyph.y, color);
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

pub fn read_marks(markdown: &str) -> Pieces {
    let mut pieces = Pieces::new();
    let mut in_code = false;
    for line in markdown.trim_end().lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            pieces.push((format!("{line}\n"), Look::Code));
            continue;
        }
        let indent = &line[..line.len() - line.trim_start().len()];
        let body = line.trim_start();
        if let Some(heading) = body.strip_prefix('#') {
            pieces.push((
                heading.trim_start_matches('#').trim().to_owned(),
                Look::Strong,
            ));
        } else if let Some(item) = body.strip_prefix("- ").or(body.strip_prefix("* ")) {
            pieces.push((format!("{indent}•  "), Look::Normal));
            read_line(item, &mut pieces);
        } else {
            pieces.push((indent.to_owned(), Look::Normal));
            read_line(body, &mut pieces);
        }
        pieces.push(("\n".into(), Look::Normal));
    }
    if let Some((last, _)) = pieces.last_mut() {
        last.truncate(last.trim_end_matches('\n').len());
    }
    pieces.retain(|(text, _)| !text.is_empty());
    pieces
}

fn read_line(line: &str, pieces: &mut Pieces) {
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
        pieces.push((without_link(&rest[..start]), Look::Normal));
        pieces.push((rest[inside..end].to_owned(), look));
        rest = &rest[after..];
    }
    pieces.push((without_link(rest), Look::Normal));
}

fn without_link(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(middle) = rest.find("](") {
        let (Some(open), Some(close)) = (rest[..middle].rfind('['), rest[middle..].find(')'))
        else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..middle]);
        rest = &rest[middle + close + 1..];
    }
    out + rest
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
    fn links_show_only_their_words() {
        assert_eq!(
            without_link("see [the page](https://a.b) now"),
            "see the page now"
        );
    }
}
