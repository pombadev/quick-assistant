//! What the user chose at the first start, or later on the settings screen.
use crate::ai::Ai;
use crate::colors::Theme;
use crate::mode::Mode;
use crate::speech::Voice;
use crate::{chats, name, notes};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub assistant: String,
    /// Empty if the user did not say.
    pub owner: String,
    pub mode: Mode,
    pub ai: Ai,
    /// Files are copied before an AI changes them, so that Undo can put them back.
    pub backs_up: bool,
    /// Answers to what the user said aloud are spoken too.
    pub speaks: bool,
    pub voice: Voice,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            assistant: name::USUAL.into(),
            owner: String::new(),
            mode: Mode::default(),
            ai: Ai::default(),
            backs_up: true,
            speaks: false,
            voice: Voice::default(),
            theme: Theme::default(),
        }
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
            mode: word("mode")
                .as_deref()
                .and_then(Mode::from_words)
                .unwrap_or_default(),
            ai: word("ai")
                .as_deref()
                .and_then(Ai::from_name)
                .unwrap_or_default(),
            backs_up: saved["backs_up"].as_bool().unwrap_or(true),
            speaks: saved["speaks"].as_bool().unwrap_or(false),
            voice: word("voice")
                .as_deref()
                .and_then(Voice::from_name)
                .unwrap_or_default(),
            theme: word("theme")
                .as_deref()
                .and_then(Theme::from_name)
                .unwrap_or_default(),
        })
    }

    fn written(&self) -> String {
        let (mode, ai) = (self.mode.name(), self.ai.name());
        let all = json!({
            "assistant": self.assistant,
            "owner": self.owner,
            "mode": mode,
            "ai": ai,
            "backs_up": self.backs_up,
            "speaks": self.speaks,
            "voice": self.voice.name(),
            "theme": self.theme.name(),
        });
        format!("{all:#}\n")
    }

    pub fn save(&self) {
        let file = file();
        let folder = file.parent().unwrap_or(&file);
        let done = std::fs::create_dir_all(folder)
            .and_then(|()| chats::write_private(&file, &self.written()));
        if let Err(error) = done {
            eprintln!("Could not save the settings: {error}");
        }
    }

    pub fn for_ai(&self) -> String {
        let owner = if self.owner.is_empty() {
            String::new()
        } else {
            format!(" The user's name is {}.", self.owner)
        };
        format!("\n\nThe user calls you {}.{owner}\n", self.assistant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_as_it_was_saved() {
        let choices = Mode::ALL
            .into_iter()
            .cycle()
            .zip(Ai::ALL.into_iter().cycle());
        let looks = Theme::ALL.into_iter().cycle();
        for (((mode, ai), theme), voice) in choices.zip(looks).zip(Voice::ALL) {
            let settings = Settings {
                assistant: "Mr \"R\" Robot".into(),
                owner: "Zoë".into(),
                mode,
                ai,
                backs_up: mode != Mode::AskMe,
                speaks: mode == Mode::AskMe,
                voice,
                theme,
            };
            assert_eq!(Settings::read(&settings.written()), Some(settings));
        }
        assert_eq!(Settings::read("{}"), Some(Settings::default()));
        assert_eq!(Settings::read("not settings"), None);
    }

    #[test]
    fn tells_the_ai_only_the_names_it_has() {
        let nameless = Settings::default();
        assert!(!nameless.for_ai().contains("name is"));
        assert!(
            Settings {
                owner: "Sam".into(),
                ..nameless
            }
            .for_ai()
            .contains("The user's name is Sam.")
        );
    }
}
