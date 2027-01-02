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

/// The screen is in parts, so that each of them fits on a small display.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Page {
    #[default]
    General,
    Voice,
    Safety,
}

impl Page {
    pub const ALL: [Self; 3] = [Self::General, Self::Voice, Self::Safety];

    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Voice => "Voice",
            Self::Safety => "Safety",
        }
    }

    fn lines(self) -> &'static [Line] {
        match self {
            Self::General => &[Line::Assistant, Line::Owner, Line::Ai, Line::Theme],
            Self::Voice => &[Line::Talks, Line::Listens, Line::Aloud, Line::Voice],
            Self::Safety => &[Line::Mode, Line::BacksUp],
        }
    }
}

/// One line of the screen.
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
    page: Page,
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
    pub fn new(page: Page, draft: String, box_was_open: bool) -> Self {
        let mut screen = Self {
            page,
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
        self.installed = Ai::all()
            .into_iter()
            .filter(|ai| ai.is_installed())
            .collect();
        self.can_hear = crate::hearing::is_installed();
        self.can_listen = self.can_hear && crate::ears::can_listen_for_name();
        let voices = Voice::ALL.into_iter().filter(|voice| voice.is_installed());
        self.voices = voices.collect();
    }

    fn lines(&self, page: Page) -> Vec<Line> {
        let is_shown = |line: &Line| match line {
            Line::Talks => !self.can_hear,
            Line::Listens => self.can_listen,
            Line::Aloud => !self.voices.is_empty(),
            Line::Voice => self.voices.len() > 1,
            _ => true,
        };
        let lines = page.lines().iter().copied();
        lines.filter(is_shown).collect()
    }

    pub fn turn_to(&mut self, page: Page) {
        (self.page, self.problem) = (page, None);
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
    pub fn set(&mut self, line: usize, choice: usize) -> Option<Change> {
        self.problem = None;
        match self.lines(self.page).get(line)? {
            Line::Assistant => self.naming = Some(Name::Assistant),
            Line::Owner => self.naming = Some(Name::Owner),
            Line::Ai => {
                let ai = *Ai::all().get(choice)?;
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
        Content {
            as_tall_as: Page::ALL.map(|page| self.page(page, now)).into(),
            ..match self.naming {
                Some(name) => Self::naming(name, typed),
                None => Content {
                    note: self.problem.clone().unwrap_or_default(),
                    ..self.page(self.page, now)
                },
            }
        }
    }

    fn naming(name: Name, typed: &str) -> Content {
        let save = Button {
            main: true,
            key: "Enter",
            ..Button::new("Save", Press::Next)
        };
        let mut content = Content {
            buttons: vec![save, Button::new("Cancel", Press::Back)],
            typing: true,
            field_first: true,
            ..Content::default()
        };
        match name {
            Name::Assistant => {
                let typed = name::tidy(typed).unwrap_or_else(|| name::USUAL.into());
                let [hey, okay] = name::calls(&typed);
                content.headline = "What should I be called?".into();
                content.below_field =
                    format!("You can call me with \u{201c}{hey}\u{201d} or \u{201c}{okay}\u{201d}");
                content.hint = name::USUAL;
            }
            Name::Owner => {
                content.headline = "What should I call you?".into();
                content.hint = "Your name";
            }
        }
        content
    }

    fn page(&self, page: Page, now: &Now) -> Content {
        Content {
            headline: "Settings".into(),
            settings: self
                .lines(page)
                .into_iter()
                .map(|line| self.setting(line, now))
                .collect(),
            tabs: Page::ALL
                .map(|shown| Choice {
                    label: shown.name().into(),
                    lit: shown == page,
                    off: false,
                })
                .into(),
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
                let missing = Ai::all().into_iter().filter(is_missing).map(install);
                Setting::Choice {
                    label: "Who answers".into(),
                    about: missing.collect::<Vec<_>>().join(". "),
                    other_abouts: vec![],
                    choices: Ai::all()
                        .into_iter()
                        .map(|ai| Choice {
                            label: ai.name().into(),
                            lit: ai == now.settings.ai,
                            off: is_missing(&ai),
                        })
                        .collect(),
                }
            }
            Line::Mode => Setting::Choice {
                label: "When I need your permission".into(),
                about: now.mode.about().into(),
                other_abouts: Mode::ALL.map(Mode::about).into(),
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
                label: "When you ask with Super+S".into(),
                about: now.settings.aloud.about().into(),
                other_abouts: Aloud::ALL.map(Aloud::about).into(),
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
                other_abouts: vec![],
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
                about: String::new(),
                other_abouts: vec![],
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

    pub fn screen(page: Page, installed: &[Ai], can_listen: bool) -> SettingsScreen {
        SettingsScreen {
            page,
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
        let mut labels = vec![];
        let pages = Page::ALL.map(|page| [(page, true), (page, false)]);
        for (page, can_listen) in pages.into_iter().flatten() {
            let mut screen = screen(page, &Ai::all(), can_listen);
            for (line, shown) in screen.content(&now, "").settings.iter().enumerate() {
                match shown {
                    Setting::Words { label, .. }
                    | Setting::Choice { label, .. }
                    | Setting::Switch { label, .. } => labels.push(label.clone()),
                }
                match shown {
                    Setting::Words { .. } => {
                        assert_eq!(screen.set(line, 0), None);
                        assert!(screen.field(&settings).is_some());
                        assert_eq!(screen.end_naming(None, &settings), None);
                    }
                    Setting::Choice { label, .. } if label.starts_with("Who") => {
                        assert_eq!(screen.set(line, 1), Some(Change::Ai(Ai::all()[1])));
                    }
                    Setting::Choice { label, .. } if label == "When you ask with Super+S" => {
                        let talks = Some(Change::Aloud(Aloud::KeepTalking));
                        assert_eq!(screen.set(line, 2), talks);
                    }
                    Setting::Choice { label, .. } if label == "Colors" => {
                        assert_eq!(screen.set(line, 1), Some(Change::Theme(Theme::Light)));
                    }
                    Setting::Choice { label, .. } if label == "Voice" => {
                        assert_eq!(screen.set(line, 2), Some(Change::Voice(Voice::Bruno)));
                    }
                    Setting::Choice { .. } => {
                        assert_eq!(screen.set(line, 1), Some(Change::Mode(Mode::AlwaysYes)));
                    }
                    Setting::Switch { label, .. } if label.starts_with("Always") => {
                        assert_eq!(screen.set(line, 1), Some(Change::Listens(true)));
                    }
                    Setting::Switch { label, .. } if label == "Talk to me" => {
                        assert_eq!(screen.set(line, 1), Some(Change::Talks(true)));
                    }
                    Setting::Switch { .. } => {
                        assert_eq!(screen.set(line, 0), Some(Change::BacksUp(false)));
                    }
                }
            }
            assert_eq!(screen.set(10, 0), None);
        }
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), 10, "every setting is on one of the pages");
    }

    #[test]
    fn a_missing_ai_cannot_be_picked() {
        let mut screen = screen(Page::General, &[Ai::Claude], true);
        assert_eq!(screen.set(2, 1), None);
        assert_eq!(screen.set(2, 0), Some(Change::Ai(Ai::Claude)));
    }

    #[test]
    fn a_name_is_changed_only_when_saved() {
        let settings = Settings::default();
        let mut screen = screen(Page::General, &Ai::all(), true);
        let named = |assistant: &str, owner: &str| Change::Names {
            assistant: assistant.into(),
            owner: owner.into(),
        };
        screen.set(0, 0);
        assert_eq!(
            screen.end_naming(Some(" Luna "), &settings),
            Some(named("Luna", ""))
        );
        assert!(!screen.is_naming());
        screen.set(0, 0);
        assert_eq!(screen.end_naming(Some(""), &settings), None);
        screen.set(1, 0);
        assert_eq!(
            screen.end_naming(Some("Sam"), &settings),
            Some(named("Assistant", "Sam"))
        );
    }
}
