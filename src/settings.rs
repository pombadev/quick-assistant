//! What the user chose at the first start, or later: the names and the mode.
use crate::mode::Mode;
use crate::{chats, name, notes};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub assistant: String,
    /// Empty if the user did not say.
    pub owner: String,
    pub mode: Mode,
}

impl Default for Settings {
    fn default() -> Self {
        Self { assistant: name::USUAL.into(), owner: String::new(), mode: Mode::default() }
    }
}

fn file() -> PathBuf {
    notes::file().with_file_name("settings.json")
}

impl Settings {
    /// None before the first start is done.
    pub fn saved() -> Option<Self> {
        Self::read(&std::fs::read_to_string(file()).ok()?)
    }

    fn read(text: &str) -> Option<Self> {
        let saved: Value = serde_json::from_str(text).ok()?;
        let word = |key: &str| saved[key].as_str().and_then(name::tidy);
        Some(Self {
            assistant: word("assistant").unwrap_or_else(|| name::USUAL.into()),
            owner: word("owner").unwrap_or_default(),
            mode: word("mode").as_deref().and_then(Mode::from_words).unwrap_or_default(),
        })
    }

    fn written(&self) -> String {
        format!("{:#}\n", json!({"assistant": self.assistant, "owner": self.owner, "mode": self.mode.name()}))
    }

    pub fn save(&self) {
        let file = file();
        let folder = file.parent().unwrap_or(&file);
        let done = std::fs::create_dir_all(folder).and_then(|()| chats::write_private(&file, &self.written()));
        if let Err(error) = done {
            eprintln!("Could not save the settings: {error}");
        }
    }

    pub fn for_claude(&self) -> String {
        let owner = if self.owner.is_empty() { String::new() } else { format!(" The user's name is {}.", self.owner) };
        format!("\n\nThe user calls you {}.{owner}\n", self.assistant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_as_it_was_saved() {
        for mode in Mode::ALL {
            let settings = Settings { assistant: "Mr \"R\" Robot".into(), owner: "Zoë".into(), mode };
            assert_eq!(Settings::read(&settings.written()), Some(settings));
        }
        assert_eq!(Settings::read("{}"), Some(Settings::default()));
        assert_eq!(Settings::read("not settings"), None);
    }

    #[test]
    fn tells_claude_only_the_names_it_has() {
        let nameless = Settings::default();
        assert!(!nameless.for_claude().contains("name is"));
        assert!(Settings { owner: "Sam".into(), ..nameless }.for_claude().contains("The user's name is Sam."));
    }
}
