//! Questions and answers from every chat, so old ones can be searched, and which chat to carry on with.
use jiff::civil::{Date, DateTime};
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RECORD: &str = "chats.jsonl";
const LAST: &str = ".last-chat";
const WRITTEN_TIME: &str = "%Y-%m-%d %H:%M";
const MOST_SHOWN: usize = 8;
const MOST_LISTED: usize = 60;
const LONGEST_SHOWN: usize = 700;

/// The chat that was going on when the assistant last stopped.
pub struct Unfinished {
    pub chat: String,
    pub age: Duration,
    /// Every question with its answer, the oldest first.
    pub talk: Vec<(String, String)>,
}

/// An old chat on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Old {
    pub chat: String,
    /// The first question in it.
    pub asked: String,
    pub when: String,
}

pub fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    let fresh = file.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&fresh)?
        .write_all(text.as_bytes())?;
    std::fs::rename(fresh, file)
}

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn local_time() -> String {
    jiff::ZonedDateTime::now()
        .strftime(WRITTEN_TIME)
        .to_string()
}

pub fn record(folder: &Path, chat: &str, asked: &str, answer: &str) {
    let entry =
        json!({"when": local_time(), "chat": chat, "asked": asked, "answer": answer.trim()});
    let mut options = std::fs::OpenOptions::new();
    // The first line break keeps this entry whole even if the one before was cut off by a crash.
    let file = options
        .append(true)
        .create(true)
        .mode(0o600)
        .open(folder.join(RECORD));
    if let Err(error) = file.and_then(|mut file| file.write_all(format!("\n{entry}\n").as_bytes()))
    {
        eprintln!("Could not save this answer for later searches: {error}");
    }
}

fn entries(folder: &Path) -> Vec<Value> {
    let text = std::fs::read(folder.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn search(folder: &Path, words: &str) -> String {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<(usize, Value)> = entries(folder)
        .into_iter()
        .rev()
        .map(|entry| {
            let text = format!(
                "{} {} {}",
                part(&entry, "when"),
                part(&entry, "asked"),
                part(&entry, "answer")
            );
            let text = text.to_lowercase();
            (
                words
                    .iter()
                    .filter(|word| text.contains(word.as_str()))
                    .count(),
                entry,
            )
        })
        .filter(|(matches, _)| words.is_empty() || *matches > 0)
        .collect();
    found.sort_by_key(|(matches, _)| std::cmp::Reverse(*matches));
    if found.is_empty() {
        return "Nothing found in earlier chats.".into();
    }
    let shown: Vec<String> = found
        .iter()
        .take(MOST_SHOWN)
        .map(|(_, entry)| {
            let answer = shortened(part(entry, "answer"));
            format!(
                "[{}]\nUser: {}\nYou: {answer}",
                part(entry, "when"),
                shortened(part(entry, "asked"))
            )
        })
        .collect();
    let more = found.len().saturating_sub(MOST_SHOWN);
    let more = if more > 0 {
        format!("\n\n({more} more; use other words to narrow it down)")
    } else {
        String::new()
    };
    format!("{}{more}", shown.join("\n\n"))
}

fn part<'a>(entry: &'a Value, name: &str) -> &'a str {
    entry[name].as_str().unwrap_or_default()
}

fn shortened(text: &str) -> String {
    match text.char_indices().nth(LONGEST_SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The old chats, the one that was used last first.
pub fn old_ones(folder: &Path) -> Vec<Old> {
    newest_first(entries(folder), jiff::ZonedDateTime::now().date())
}

fn newest_first(entries: Vec<Value>, today: Date) -> Vec<Old> {
    let mut found: Vec<Old> = vec![];
    for entry in entries.iter().rev() {
        let (chat, asked) = (part(entry, "chat"), part(entry, "asked"));
        match found.iter_mut().find(|old| old.chat == chat) {
            Some(old) if !asked.trim().is_empty() => old.asked = asked.to_owned(),
            None if !chat.is_empty() && !asked.trim().is_empty() => found.push(Old {
                chat: chat.to_owned(),
                asked: asked.to_owned(),
                when: how_long_ago(part(entry, "when"), today),
            }),
            _ => {}
        }
    }
    found.truncate(MOST_LISTED);
    found
}

fn how_long_ago(when: &str, today: Date) -> String {
    let Ok(when) = DateTime::strptime(WRITTEN_TIME, when) else {
        return String::new();
    };
    let days = (today - when.date()).get_days();
    let written = match days {
        0 => "%H:%M",
        1 => return "Yesterday".into(),
        2..7 => "%A",
        ..300 => "%-d %B",
        _ => "%-d %B %Y",
    };
    when.strftime(written).to_string()
}

pub fn keep_open(folder: &Path, chat: &str) {
    let _ = write_private(&folder.join(LAST), &format!("{chat} {}\n", seconds_now()));
}

pub fn close(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(LAST));
}

/// Every question of a chat with its answer, the oldest first. Nothing if it was never held here.
pub fn talk(folder: &Path, chat: &str) -> Vec<(String, String)> {
    let words = |entry: Value| {
        (
            part(&entry, "asked").to_owned(),
            part(&entry, "answer").to_owned(),
        )
    };
    entries(folder)
        .into_iter()
        .filter(|entry| entry["chat"] == chat)
        .map(words)
        .collect()
}

pub fn unfinished(folder: &Path, kept_for: Duration) -> Option<Unfinished> {
    let text = std::fs::read_to_string(folder.join(LAST)).ok()?;
    let (chat, seconds) = text.trim().split_once(' ')?;
    let age = Duration::from_secs(seconds_now().saturating_sub(seconds.parse().ok()?));
    if age > kept_for {
        return None;
    }
    Some(Unfinished {
        chat: chat.to_owned(),
        age,
        talk: talk(folder, chat),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("bendy-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn finds_old_answers_best_match_first() {
        let folder = folder("search");
        assert_eq!(
            search(&folder, "anything"),
            "Nothing found in earlier chats."
        );
        record(
            &folder,
            "a",
            "What app cuts video?",
            "Kdenlive is a good video editor.",
        );
        record(&folder, "a", "What is 2 + 2?", "4");
        record(
            &folder,
            "b",
            "How long is the video?",
            "Ten minutes.\nNot more.",
        );
        std::fs::write(
            folder.join(RECORD),
            std::fs::read_to_string(folder.join(RECORD)).unwrap() + "half a li",
        )
        .unwrap();
        let found = search(&folder, "VIDEO editor");
        assert!(found.find("Kdenlive").unwrap() < found.find("Ten minutes").unwrap());
        assert!(!found.contains("2 + 2"));
        assert!(
            search(&folder, "").find("Ten minutes").unwrap()
                < search(&folder, "").find("Kdenlive").unwrap()
        );
        for i in 0..20 {
            record(&folder, "c", &format!("video {i}"), &"é".repeat(2000));
        }
        assert!(search(&folder, "video").contains("(14 more"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lists_old_chats_by_when_they_were_used() {
        let entry = |when: &str, chat: &str, asked: &str| json!({"when": when, "chat": chat, "asked": asked, "answer": "Yes"});
        let entries = vec![
            entry("2024-12-30 09:00", "old", "Long ago"),
            entry("2026-02-03 09:00", "a", "First question"),
            entry("2026-03-05 09:00", "week", "This week"),
            entry("2026-03-09 23:59", "b", "Late"),
            entry("2026-03-10 10:12", "a", "Second question"),
            entry("2026-03-10 10:13", "", "Lost"),
        ];
        let found = newest_first(entries, jiff::civil::date(2026, 3, 10));
        let found: Vec<[&str; 3]> = found
            .iter()
            .map(|old| [&old.chat, &old.asked, &old.when].map(String::as_str))
            .collect();
        assert_eq!(
            found,
            [
                ["a", "First question", "10:12"],
                ["b", "Late", "Yesterday"],
                ["week", "This week", "Thursday"],
                ["old", "Long ago", "30 December 2024"],
            ]
        );
        let today = jiff::civil::date(2026, 3, 10);
        assert_eq!(how_long_ago("2026-02-03 09:00", today), "3 February");
        assert_eq!(how_long_ago("2025-12-30 09:00", today), "30 December");
        assert_eq!(how_long_ago("some day", today), "");
    }

    #[test]
    fn carries_on_with_a_recent_chat_only() {
        let folder = folder("last");
        let half_an_hour = Duration::from_secs(1800);
        assert!(unfinished(&folder, half_an_hour).is_none());
        record(&folder, "abc", "Hi", "Hello");
        record(&folder, "other", "Not this", "one");
        record(&folder, "abc", "Bye", "See you");
        keep_open(&folder, "abc");
        let chat = unfinished(&folder, half_an_hour).unwrap();
        let talk = [("Hi", "Hello"), ("Bye", "See you")]
            .map(|(asked, answer)| (asked.to_owned(), answer.to_owned()));
        assert_eq!(
            (chat.chat.as_str(), chat.talk.as_slice()),
            ("abc", talk.as_slice())
        );
        std::fs::write(folder.join(LAST), format!("abc {}", seconds_now() - 1801)).unwrap();
        assert!(unfinished(&folder, half_an_hour).is_none());
        keep_open(&folder, "abc");
        close(&folder);
        assert!(unfinished(&folder, half_an_hour).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
