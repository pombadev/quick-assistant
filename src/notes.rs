//! A short list of things to know about the user. Claude reads it at the start of every chat.
//! It is a plain file the user can edit; Claude adds to it only after the user says yes on the card.
use std::path::PathBuf;

const LIMIT: usize = 2000;
const TITLE: &str = "# What Quick Assistant knows about you\n\nEdit or delete anything here. It is read at the start of every chat.\n\n";

pub fn file() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let usual = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config");
    config
        .unwrap_or_else(usual)
        .join("quick-assistant/about-you.md")
}

fn read() -> String {
    std::fs::read_to_string(file()).unwrap_or_default()
}

fn write(notes: &str) -> Result<(), String> {
    let file = file();
    let folder = file.parent().ok_or("There is no folder for the notes.")?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    crate::chats::write_private(&file, notes).map_err(|e| format!("Could not save the notes: {e}"))
}

pub fn for_ai() -> String {
    let notes = read();
    let notes = notes.strip_prefix(TITLE).unwrap_or(&notes).trim();
    if notes.is_empty() {
        return String::new();
    }
    let notes: String = notes.chars().take(2 * LIMIT).collect();
    format!("\n\nWhat the user wants you to know about them:\n{notes}\n")
}

pub fn remember(note: &str) -> Result<String, String> {
    write(&with_note(&read(), note)?)?;
    Ok("Remembered.".into())
}

pub fn forget(part: &str) -> Result<String, String> {
    let (rest, gone) = without_note(&read(), part)?;
    write(&rest)?;
    Ok(format!("Forgot: {gone}"))
}

fn with_note(notes: &str, note: &str) -> Result<String, String> {
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    if note.is_empty() {
        return Err("There is nothing to remember.".into());
    }
    let line = format!("- {note}");
    if notes
        .lines()
        .any(|old| old.trim().eq_ignore_ascii_case(&line))
    {
        return Err("That is already in the notes.".into());
    }
    let mut all = if notes.trim().is_empty() {
        TITLE.to_owned()
    } else {
        format!("{}\n", notes.trim_end())
    };
    if all == TITLE.trim_end().to_owned() + "\n" {
        all.push('\n');
    }
    all.push_str(&line);
    all.push('\n');
    let length = all.trim_start_matches(TITLE).chars().count();
    if length > LIMIT {
        return Err(format!(
            "The notes are full ({LIMIT} characters). Forget something first, or save something shorter. They say:\n{}",
            notes.trim_start_matches(TITLE)
        ));
    }
    Ok(all)
}

fn without_note(notes: &str, part: &str) -> Result<(String, String), String> {
    let part = part.trim().to_lowercase();
    let is_match = |line: &str| line.starts_with("- ") && line.to_lowercase().contains(&part);
    let found: Vec<&str> = notes
        .lines()
        .filter(|line| !part.is_empty() && is_match(line))
        .collect();
    match found.as_slice() {
        [] => Err(format!(
            "No note says that. They say:\n{}",
            notes.trim_start_matches(TITLE)
        )),
        [one] => {
            let rest: String = notes
                .lines()
                .filter(|line| line != one)
                .map(|line| format!("{line}\n"))
                .collect();
            Ok((rest, one.trim_start_matches("- ").to_owned()))
        }
        several => Err(format!(
            "Several notes say that. Use more words from one of them:\n{}",
            several.join("\n")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_and_removes_one_note() {
        let one = with_note("", "Prefers   Firefox\nover Chrome").unwrap();
        assert_eq!(one, format!("{TITLE}- Prefers Firefox over Chrome\n"));
        let two = with_note(&one, "Projects are in ~/Codes").unwrap();
        let (left, gone) = without_note(&two, "firefox").unwrap();
        assert_eq!(gone, "Prefers Firefox over Chrome");
        assert_eq!(left, format!("{TITLE}- Projects are in ~/Codes\n"));
        let (empty, _) = without_note(&left, "codes").unwrap();
        assert_eq!(with_note(&empty, "New").unwrap(), format!("{TITLE}- New\n"));
    }

    #[test]
    fn refuses_what_it_cannot_do_cleanly() {
        let notes = with_note(&with_note("", "Likes tea").unwrap(), "Likes rain").unwrap();
        assert!(with_note(&notes, "likes TEA").is_err(), "already there");
        assert!(with_note(&notes, "  ").is_err());
        assert!(
            with_note(&notes, &"x".repeat(LIMIT))
                .unwrap_err()
                .contains("full")
        );
        assert!(
            without_note(&notes, "likes")
                .unwrap_err()
                .contains("Several")
        );
        assert!(without_note(&notes, "coffee").is_err());
        assert!(
            without_note(&notes, "").is_err(),
            "nothing named, nothing removed"
        );
        assert!(
            without_note(&notes, "edit or delete").is_err(),
            "only notes can be removed"
        );
    }

    #[test]
    fn keeps_what_the_user_wrote_by_hand() {
        let notes = with_note("I live by the sea.\nI have a cat.", "Likes tea").unwrap();
        assert_eq!(notes, "I live by the sea.\nI have a cat.\n- Likes tea\n");
    }
}
