//! Shows what a change to a file takes away and adds, line by line.
use std::path::Path;

const SAME_LINES_SHOWN: usize = 2;
const LARGEST_COMPARISON: usize = 4_000_000;
const LARGEST_OLD_FILE: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shade {
    Plain,
    Dim,
    Removed,
    Added,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub shade: Shade,
}

impl Line {
    pub fn new(text: &str, shade: Shade) -> Self {
        Self {
            text: with_hidden_characters_shown(text),
            shade,
        }
    }
}

pub fn plain_lines(text: &str) -> Vec<Line> {
    let text = text.trim_end();
    if text.is_empty() {
        vec![]
    } else {
        text.split('\n')
            .map(|line| Line::new(line, Shade::Plain))
            .collect()
    }
}

/// Some characters take no space or reorder the text around them, which could disguise a command.
fn with_hidden_characters_shown(text: &str) -> String {
    let is_hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    text.replace('\t', "    ")
        .chars()
        .map(|c| if is_hidden(c) { '\u{fffd}' } else { c })
        .collect()
}

pub fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or(path.to_owned(), |name| name.to_string_lossy().into_owned())
}

pub fn path_line(path: &str) -> Line {
    let home = std::env::var("HOME").unwrap_or_default();
    let short = path
        .strip_prefix(&home)
        .filter(|rest| !home.is_empty() && rest.starts_with('/'));
    Line::new(
        &short.map_or(path.to_owned(), |rest| format!("~{rest}")),
        Shade::Dim,
    )
}

pub enum Before {
    Nothing,
    Text(String),
    Unreadable,
}

pub fn file_now(path: &str) -> Before {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Before::Nothing,
        Ok(about) if about.is_file() && about.len() <= LARGEST_OLD_FILE => {
            std::fs::read_to_string(path).map_or(Before::Unreadable, Before::Text)
        }
        _ => Before::Unreadable,
    }
}

pub fn compare(old: &str, new: &str) -> Vec<Line> {
    let split = |text: &'_ str| -> Vec<String> {
        if text.is_empty() {
            vec![]
        } else {
            text.split('\n').map(str::to_owned).collect()
        }
    };
    let (mut old, mut new) = (split(old), split(new));
    if old.is_empty() || new.is_empty() {
        for side in [&mut old, &mut new] {
            if side.last().is_some_and(String::is_empty) {
                side.pop();
            }
        }
    }
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut lines: Vec<(Shade, &str)> = old[..start]
        .iter()
        .map(|line| (Shade::Dim, line.as_str()))
        .collect();
    lines.extend(compare_middle(
        &old[start..old.len() - end],
        &new[start..new.len() - end],
    ));
    lines.extend(
        old[old.len() - end..]
            .iter()
            .map(|line| (Shade::Dim, line.as_str())),
    );
    without_long_same_parts(&lines)
}

fn compare_middle<'a>(old: &'a [String], new: &'a [String]) -> Vec<(Shade, &'a str)> {
    let removed = |line: &'a String| (Shade::Removed, line.as_str());
    let added = |line: &'a String| (Shade::Added, line.as_str());
    if old.len() * new.len() > LARGEST_COMPARISON {
        return old
            .iter()
            .map(removed)
            .chain(new.iter().map(added))
            .collect();
    }
    let width = new.len() + 1;
    let mut shared = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            shared[i * width + j] = if old[i] == new[j] {
                shared[(i + 1) * width + j + 1] + 1
            } else {
                shared[(i + 1) * width + j].max(shared[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j, mut lines) = (0, 0, vec![]);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            lines.push((Shade::Dim, old[i].as_str()));
            (i, j) = (i + 1, j + 1);
        } else if shared[(i + 1) * width + j] >= shared[i * width + j + 1] {
            lines.push(removed(&old[i]));
            i += 1;
        } else {
            lines.push(added(&new[j]));
            j += 1;
        }
    }
    lines.extend(old[i..].iter().map(removed));
    lines.extend(new[j..].iter().map(added));
    lines
}

fn without_long_same_parts(lines: &[(Shade, &str)]) -> Vec<Line> {
    let is_change = |at: usize| lines[at].0 != Shade::Dim;
    let near_a_change = |at: usize| {
        let around =
            at.saturating_sub(SAME_LINES_SHOWN)..(at + SAME_LINES_SHOWN + 1).min(lines.len());
        around.into_iter().any(is_change)
    };
    let mut shown = vec![];
    let mut skipped = 0;
    for (at, (shade, text)) in lines.iter().enumerate() {
        if !near_a_change(at) {
            skipped += 1;
            continue;
        }
        if std::mem::take(&mut skipped) > 0 && !shown.is_empty() {
            shown.push(Line::new("…", Shade::Dim));
        }
        let sign = match shade {
            Shade::Removed => "-",
            Shade::Added => "+",
            _ => " ",
        };
        shown.push(Line::new(&format!("{sign} {text}"), *shade));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(old: &str, new: &str) -> Vec<String> {
        compare(old, new)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[test]
    fn shows_only_what_changes_and_a_little_around_it() {
        let old = "a\nb\nc\nd\nsize = 11\ne\nf\ng\nh\ni\nj\nk\nlast\n";
        let new = old.replace("size = 11", "size = 13").replace("last", "end");
        assert_eq!(
            shown(old, &new),
            [
                "  c",
                "  d",
                "- size = 11",
                "+ size = 13",
                "  e",
                "  f",
                "…",
                "  j",
                "  k",
                "- last",
                "+ end",
                "  "
            ]
        );
        assert_eq!(compare(old, &new)[2].shade, Shade::Removed);
    }

    #[test]
    fn new_and_emptied_files() {
        assert_eq!(shown("", "one\ntwo\n"), ["+ one", "+ two"]);
        assert_eq!(shown("one\n", ""), ["- one"]);
        assert!(shown("same\n", "same\n").is_empty());
    }

    #[test]
    fn huge_changes_are_still_shown_in_full() {
        let old = (0..3000).map(|i| format!("old {i}\n")).collect::<String>();
        let new = (0..3000).map(|i| format!("new {i}\n")).collect::<String>();
        assert!(shown(&old, &new).len() >= 6000);
    }

    #[test]
    fn hidden_characters_cannot_disguise_a_command() {
        let lines = plain_lines("ls \u{202e}fdp.exe\r\n\trm x\u{200b}y");
        assert_eq!(lines[0].text, "ls \u{fffd}fdp.exe\u{fffd}");
        assert_eq!(lines[1].text, "    rm x\u{fffd}y");
    }
}
