//! The AIs that can answer, and what the box needs from each of them.
use crate::Event;
use crate::asking::Question;
use crate::harness::{self, Harness};
use crate::settings::Settings;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ai {
    #[default]
    Claude,
    /// Any other, through the protocol they share.
    Other(&'static Harness),
}

impl Ai {
    pub fn all() -> Vec<Self> {
        let others = harness::ALL.into_iter().map(Self::Other);
        std::iter::once(Self::Claude).chain(others).collect()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Other(harness) => harness.name,
        }
    }

    /// What its own program is called, the one in the built-in terminal.
    pub fn full_program(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Other(harness) => harness.name,
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Other(harness) => harness.program,
        }
    }

    /// What its own program needs before the id of a chat, to go on with that chat.
    pub fn carries_on_with(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["--resume"],
            Self::Other(harness) => harness.carries_on_with,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::all()
            .into_iter()
            .find(|ai| ai.name().eq_ignore_ascii_case(name))
    }

    pub fn is_installed(self) -> bool {
        let folders = crate::claude::path_with_this_program();
        let server = match self {
            Self::Claude => None,
            Self::Other(harness) => harness.serves_with.first().copied(),
        };
        [Some(self.program()), server]
            .into_iter()
            .flatten()
            .all(|program| {
                std::env::split_paths(&folders).any(|folder| folder.join(program).is_file())
            })
    }

    /// The name a chat is kept under. Claude's have no mark, because they are older than the choice.
    pub fn chat_named(self, id: &str) -> String {
        if self == Self::Claude {
            id.to_owned()
        } else {
            format!("{}:{id}", self.program())
        }
    }

    /// Whose chat this is, and what that AI itself calls it.
    pub fn of_chat(chat: &str) -> (Self, &str) {
        let marked = chat.split_once(':').and_then(|(program, id)| {
            Self::all()
                .into_iter()
                .find(|ai| ai.program() == program)
                .map(|ai| (ai, id))
        });
        marked.unwrap_or((Self::Claude, chat))
    }

    /// A chat goes on with the AI it began with. Without one, `usual` starts a new one.
    pub fn to_carry_on(chat: Option<&str>, usual: Self) -> (Self, Option<&str>) {
        chat.map(Self::of_chat)
            .map_or((usual, None), |(ai, id)| (ai, Some(id)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Started {
        chat: String,
    },
    NewMessage,
    Words(String),
    Doing(String),
    Asks(Question),
    /// The question with this id no longer needs an answer.
    NoLongerAsks(String),
    Finished {
        error: Option<String>,
    },
    /// The chat to carry on with no longer exists.
    ChatLost,
    Gone(String),
}

/// What an AI program is started with.
pub struct Setup<'a> {
    /// Its replies come with this number.
    pub number: u64,
    pub home: &'a Path,
    pub pictures: &'a Path,
    pub settings: &'a Settings,
    pub earlier_chat: Option<&'a str>,
    /// Nobody asked for this just now, so it leaves the screen alone.
    pub unattended: bool,
    pub events: Sender<Event>,
}

/// A running AI with one chat. Its replies come as `Event::Ai`.
pub trait RunningAi {
    fn ai(&self) -> Ai;
    fn number(&self) -> u64;
    fn say(&mut self, text: &str) -> std::io::Result<()>;
    fn stop_working(&mut self) -> std::io::Result<()>;
    fn allow(&mut self, question: &Question) -> std::io::Result<()>;
    /// `instead` is what the user said in place of a yes or no.
    fn refuse(&mut self, question: &Question, instead: Option<&str>) -> std::io::Result<()>;
    fn refuse_because(&mut self, question: &Question, why: &str) -> std::io::Result<()>;
    fn answer_all(&mut self, question: &Question, answers: &[String]) -> std::io::Result<()>;
}

pub fn said_instead(text: &str) -> String {
    format!("The user did not approve this and said instead: {text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_remembers_whose_it_is() {
        for ai in Ai::all() {
            assert_eq!(Ai::of_chat(&ai.chat_named("7f-1")), (ai, "7f-1"));
            assert_eq!(Ai::from_name(ai.name()), Some(ai));
        }
        let other = Ai::Other(harness::ALL[0]);
        assert_eq!(
            Ai::to_carry_on(Some("an-older-chat"), other),
            (Ai::Claude, Some("an-older-chat"))
        );
        assert_eq!(Ai::to_carry_on(None, other), (other, None));
    }
}
