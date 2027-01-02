//! The settings on the card. Every change counts at once.
use crate::ai::Ai;
use crate::card::{Button, Choice, Content, Press, Setting};
use crate::colors::Theme;
use crate::download::Hearing;
use crate::mode::Mode;
use crate::name;
use crate::settings::{Aloud, Settings};
use crate::size_in_words;
use crate::speech::Voice;

/// One line of the screen, from the top down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Assistant,
    Owner,
    Ai,
    Mode,
    Talks,
    Listens,
    Aloud,
    Voice,
    BacksUp,
    Theme,
}

/// What the user changed.
#[derive(Debug, PartialEq)]
pub enum Change {
    Names { assistant: String, owner: String },
    Ai(Ai),
    Mode(Mode),
    Talks(bool),
    Listens(bool),
    Aloud(Aloud),
    Voice(Voice),
    BacksUp(bool),
    Theme(Theme),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Name {
    Assistant,
    Owner,
}

/// How things are set now.
pub struct Now<'a> {
    pub settings: &'a Settings,
    pub mode: Mode,
    pub listens: bool,
    pub hearing: Hearing,
}

pub struct SettingsScreen {
    /// The name that is being changed, on a card of its own.
    naming: Option<Name>,
    pub problem: Option<String>,
    /// What was typed in the box before.
    pub draft: String,
    /// The box was open before, so it stays when this is done.
    pub box_was_open: bool,
    installed: Vec<Ai>,
    can_hear: bool,
    can_listen: bool,
    voices: Vec<Voice>,
}

impl SettingsScreen {
    pub fn new(draft: String, box_was_open: bool) -> Self {
        let mut screen = Self {
            naming: None,
            problem: None,
            draft,
            box_was_open,
            installed: vec![],
            can_hear: false,
            can_listen: false,
            voices: vec![],
        };
        screen.look_what_is_there();
        screen
    }

    pub fn look_what_is_there(&mut self) {
        self.installed = Ai::ALL.into_iter().filter(|ai| ai.is_installed()).collect();
        self.can_hear = crate::hearing::is_installed();
        self.can_listen = self.can_hear && crate::ears::can_listen_for_name();
        let voices = Voice::ALL.into_iter().filter(|voice| voice.is_installed());
        self.voices = voices.collect();
    }

    fn lines(&self, settings: &Settings) -> Vec<Line> {
        let all = [
            Line::Assistant,
            Line::Owner,
            Line::Ai,
            Line::Mode,
            Line::Talks,
            Line::Listens,
            Line::Aloud,
            Line::Voice,
            Line::BacksUp,
            Line::Theme,
        ];
        let is_shown = |line: &Line| match line {
            Line::Talks => !self.can_hear,
            Line::Listens => self.can_listen,
            Line::Aloud => !self.voices.is_empty(),
            Line::Voice => settings.speaks() && self.voices.len() > 1,
            _ => true,
        };
        all.into_iter().filter(is_shown).collect()
    }

    pub fn is_naming(&self) -> bool {
        self.naming.is_some()
    }

    /// What to put in the field, if there is one.
    pub fn field<'a>(&self, settings: &'a Settings) -> Option<&'a str> {
        self.naming.map(|name| match name {
            Name::Assistant => settings.assistant.as_str(),
            Name::Owner => settings.owner.as_str(),
        })
    }

    /// A click on a line. The names need something typed first, everything else changes at once.
    pub fn set(&mut self, line: usize, choice: usize, settings: &Settings) -> Option<Change> {
        self.problem = None;
        match self.lines(settings).get(line)? {
            Line::Assistant => self.naming = Some(Name::Assistant),
            Line::Owner => self.naming = Some(Name::Owner),
            Line::Ai => {
                let ai = *Ai::ALL.get(choice)?;
                return self.installed.contains(&ai).then_some(Change::Ai(ai));
            }
            Line::Mode => return Mode::ALL.get(choice).copied().map(Change::Mode),
            Line::Talks => return Some(Change::Talks(choice == 1)),
            Line::Listens => return Some(Change::Listens(choice == 1)),
            Line::Aloud => return Aloud::ALL.get(choice).copied().map(Change::Aloud),
            Line::Voice => return self.voices.get(choice).copied().map(Change::Voice),
            Line::BacksUp => return Some(Change::BacksUp(choice == 1)),
            Line::Theme => return Theme::ALL.get(choice).copied().map(Change::Theme),
        }
        None
    }

    /// Back from the field to all settings. Nothing is changed without `typed`.
    pub fn end_naming(&mut self, typed: Option<&str>, settings: &Settings) -> Option<Change> {
        let name = self.naming.take()?;
        let typed = name::tidy(typed?);
        let (mut assistant, mut owner) = (settings.assistant.clone(), settings.owner.clone());
        match name {
            Name::Assistant => assistant = typed.unwrap_or_else(|| name::USUAL.into()),
            Name::Owner => owner = typed.unwrap_or_default(),
        }
        let is_new = assistant != settings.assistant || owner != settings.owner;
        is_new.then_some(Change::Names { assistant, owner })
    }

    /// `typed` is what the field holds now.
    pub fn content(&self, now: &Now, typed: &str) -> Content {
        let main = |label: &str, key| Button {
            main: true,
            key,
            ..Button::new(label, Press::Next)
        };
        if let Some(name) = self.naming {
            let mut content = Content {
                buttons: vec![main("Save", "Enter"), Button::new("Cancel", Press::Back)],
                typing: true,
                field_first: true,
                ..Content::default()
            };
            match name {
                Name::Assistant => {
                    let typed = name::tidy(typed).unwrap_or_else(|| name::USUAL.into());
                    let [hey, okay] = name::calls(&typed);
                    content.headline = "What should I be called?".into();
                    content.below_field = format!(
                        "You can call me with \u{201c}{hey}\u{201d} or \u{201c}{okay}\u{201d}"
                    );
                    content.hint = name::USUAL;
                }
                Name::Owner => {
                    content.headline = "What should I call you?".into();
                    content.hint = "Your name";
                }
            }
            return content;
        }
        Content {
            headline: "Settings".into(),
            note: self.problem.clone().unwrap_or_default(),
            settings: self
                .lines(now.settings)
                .into_iter()
                .map(|line| self.setting(line, now))
                .collect(),
            buttons: vec![main("Done", "")],
            ..Content::default()
        }
    }

    fn setting(&self, line: Line, now: &Now) -> Setting {
        let words = |label: &str, value: &str| Setting::Words {
            label: label.into(),
            value: value.into(),
        };
        match line {
            Line::Assistant => words("My name", &now.settings.assistant),
            Line::Owner if now.settings.owner.is_empty() => words("Your name", "Not set"),
            Line::Owner => words("Your name", &now.settings.owner),
            Line::Ai => {
                let is_missing = |ai: &Ai| !self.installed.contains(ai);
                let install =
                    |ai: Ai| format!("To use {}, install its program {}", ai.name(), ai.program());
                let missing = Ai::ALL.into_iter().filter(is_missing).map(install);
                Setting::Choice {
                    label: "Who answers new chats".into(),
                    about: missing.collect::<Vec<_>>().join(". "),
                    choices: Ai::ALL
                        .map(|ai| Choice {
                            label: ai.name().into(),
                            lit: ai == now.settings.ai,
                            off: is_missing(&ai),
                        })
                        .into(),
                }
            }
            Line::Mode => Setting::Choice {
                label: "When I need your permission".into(),
                about: now.mode.about().into(),
                choices: Mode::ALL
                    .map(|mode| Choice {
                        label: mode.name().into(),
                        lit: mode == now.mode,
                        off: false,
                    })
                    .into(),
            },
            Line::Talks => Setting::Switch {
                label: "Talk to me".into(),
                about: match &now.hearing {
                    Hearing::Missing { left } => format!(
                        "I then download what I need to hear you and to speak, about {}",
                        size_in_words(*left)
                    ),
                    Hearing::Failed { .. } => {
                        format!("{}. Turn it on to go on", now.hearing.status())
                    }
                    _ => now.hearing.status(),
                },
                on: matches!(now.hearing, Hearing::Coming { .. }),
            },
            Line::Listens => {
                let [hey, _] = name::calls(&now.settings.assistant);
                Setting::Switch {
                    label: format!("Always listen for \u{201c}{hey}\u{201d}"),
                    about: "The microphone stays open, but nothing leaves this computer until you say it".into(),
                    on: now.listens,
                }
            }
            Line::Aloud => Setting::Choice {
                label: "When you ask by voice".into(),
                about: now.settings.aloud.about().into(),
                choices: Aloud::ALL
                    .map(|aloud| Choice {
                        label: aloud.name().into(),
                        lit: aloud == now.settings.aloud,
                        off: false,
                    })
                    .into(),
            },
            Line::Voice => Setting::Choice {
                label: "Voice".into(),
                about: "Click one to hear it".into(),
                choices: self
                    .voices
                    .iter()
                    .map(|voice| Choice {
                        label: voice.name().into(),
                        lit: *voice == now.settings.voice,
                        off: false,
                    })
                    .collect(),
            },
            Line::BacksUp => Setting::Switch {
                label: "Back up files before changing them".into(),
                about: "Copies stay on this computer".into(),
                on: now.settings.backs_up,
            },
            Line::Theme => Setting::Choice {
                label: "Colors".into(),
                about: match now.settings.theme {
                    Theme::System => "The same as the rest of your desktop".into(),
                    _ => String::new(),
                },
                choices: Theme::ALL
                    .map(|theme| Choice {
                        label: theme.name().into(),
                        lit: theme == now.settings.theme,
                        off: false,
                    })
                    .into(),
            },
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn screen(installed: &[Ai], can_listen: bool) -> SettingsScreen {
        SettingsScreen {
            naming: None,
            problem: None,
            draft: String::new(),
            box_was_open: false,
            installed: installed.to_vec(),
            can_hear: can_listen,
            can_listen,
            voices: if can_listen {
                Voice::ALL.into()
            } else {
                vec![]
            },
        }
    }

    #[test]
    fn every_line_changes_what_it_shows() {
        let settings = Settings {
            aloud: Aloud::Read,
            ..Settings::default()
        };
        let now = Now {
            settings: &settings,
            mode: Mode::AskMe,
            listens: false,
            hearing: Hearing::Missing { left: 1 },
        };
        for can_listen in [true, false] {
            let mut screen = screen(&Ai::ALL, can_listen);
            for (line, shown) in screen.content(&now, "").settings.iter().enumerate() {
                match shown {
                    Setting::Words { .. } => {
                        assert_eq!(screen.set(line, 0, &settings), None);
                        assert!(screen.field(&settings).is_some());
                        assert_eq!(screen.end_naming(None, &settings), None);
                    }
                    Setting::Choice { label, .. } if label.starts_with("Who") => {
                        assert_eq!(
                            screen.set(line, 1, &settings),
                            Some(Change::Ai(Ai::Antigravity))
                        );
                    }
                    Setting::Choice { label, .. } if label == "When you ask by voice" => {
                        let talks = Some(Change::Aloud(Aloud::KeepTalking));
                        assert_eq!(screen.set(line, 2, &settings), talks);
                    }
                    Setting::Choice { label, .. } if label == "Colors" => {
                        assert_eq!(
                            screen.set(line, 1, &settings),
                            Some(Change::Theme(Theme::Light))
                        );
                    }
                    Setting::Choice { label, .. } if label == "Voice" => {
                        assert_eq!(
                            screen.set(line, 2, &settings),
                            Some(Change::Voice(Voice::Bruno))
                        );
                    }
                    Setting::Choice { .. } => {
                        assert_eq!(
                            screen.set(line, 1, &settings),
                            Some(Change::Mode(Mode::AlwaysYes))
                        );
                    }
                    Setting::Switch { label, .. } if label.starts_with("Always") => {
                        assert_eq!(screen.set(line, 1, &settings), Some(Change::Listens(true)));
                    }
                    Setting::Switch { label, .. } if label == "Talk to me" => {
                        assert_eq!(screen.set(line, 1, &settings), Some(Change::Talks(true)));
                    }
                    Setting::Switch { .. } => {
                        assert_eq!(screen.set(line, 0, &settings), Some(Change::BacksUp(false)));
                    }
                }
            }
            assert_eq!(screen.set(10, 0, &settings), None);
        }
    }

    #[test]
    fn a_missing_ai_cannot_be_picked() {
        let (mut screen, settings) = (screen(&[Ai::Claude], true), Settings::default());
        assert_eq!(screen.set(2, 1, &settings), None);
        assert_eq!(screen.set(2, 0, &settings), Some(Change::Ai(Ai::Claude)));
    }

    #[test]
    fn a_name_is_changed_only_when_saved() {
        let settings = Settings::default();
        let mut screen = screen(&Ai::ALL, true);
        let named = |assistant: &str, owner: &str| Change::Names {
            assistant: assistant.into(),
            owner: owner.into(),
        };
        screen.set(0, 0, &settings);
        assert_eq!(
            screen.end_naming(Some(" Luna "), &settings),
            Some(named("Luna", ""))
        );
        assert!(!screen.is_naming());
        screen.set(0, 0, &settings);
        assert_eq!(screen.end_naming(Some(""), &settings), None);
        screen.set(1, 0, &settings);
        assert_eq!(
            screen.end_naming(Some("Sam"), &settings),
            Some(named("Assistant", "Sam"))
        );
    }
}
