//! The questions at the first start, one at a time: the names, always listening, and the mode.
use crate::card::{Button, Content, Mark, Opt, Press};
use crate::mode::Mode;
use crate::name;
use std::rc::Rc;

const LISTENING: [(&str, &str); 2] = [
    (
        "On",
        "Say my name any time. The microphone stays open, but nothing leaves this computer until you say it",
    ),
    ("Off", "The microphone opens only when you press Super+S"),
];

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Step {
    Assistant,
    Owner,
    Listening,
    Mode,
    Done,
}

const STEPS: [Step; 5] = [
    Step::Assistant,
    Step::Owner,
    Step::Listening,
    Step::Mode,
    Step::Done,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Answers {
    pub assistant: String,
    pub owner: String,
    /// Has to be picked, so that nobody has an open microphone without knowing.
    pub listens: Option<bool>,
    pub mode: Mode,
}

pub struct Welcome {
    pub step: Step,
    pub answers: Answers,
    pub problem: Option<String>,
    /// What was typed in the box before.
    pub draft: String,
}

impl Welcome {
    pub fn new(answers: Answers, draft: String) -> Self {
        Self {
            step: Step::Assistant,
            answers,
            problem: None,
            draft,
        }
    }

    /// What to show in the field, if this step has one.
    pub fn field(&self) -> Option<&str> {
        match self.step {
            Step::Assistant => Some(&self.answers.assistant),
            Step::Owner => Some(&self.answers.owner),
            _ => None,
        }
    }

    pub fn keep_typed(&mut self, typed: &str) {
        let typed = name::tidy(typed);
        match self.step {
            Step::Assistant => self.answers.assistant = typed.unwrap_or_else(|| name::USUAL.into()),
            Step::Owner => self.answers.owner = typed.unwrap_or_default(),
            _ => {}
        }
    }

    pub fn can_go_on(&self) -> bool {
        self.step != Step::Listening || (self.answers.listens.is_some() && self.problem.is_none())
    }

    pub fn go(&mut self, by: isize) {
        let at = (self.step as usize)
            .saturating_add_signed(by)
            .min(STEPS.len() - 1);
        self.step = STEPS[at];
        self.problem = None;
    }

    fn choices(&self) -> usize {
        match self.step {
            Step::Listening => LISTENING.len(),
            Step::Mode => Mode::ALL.len(),
            _ => 0,
        }
    }

    fn lit(&self) -> Option<usize> {
        match self.step {
            Step::Listening => self.answers.listens.map(|listens| usize::from(!listens)),
            Step::Mode => Mode::ALL.iter().position(|mode| *mode == self.answers.mode),
            _ => None,
        }
    }

    pub fn has_choices(&self) -> bool {
        self.choices() > 0
    }

    pub fn pick(&mut self, choice: usize) {
        if choice >= self.choices() {
            return;
        }
        self.problem = None;
        match self.step {
            Step::Listening => self.answers.listens = Some(choice == 0),
            _ => self.answers.mode = Mode::ALL[choice],
        }
    }

    pub fn move_light(&mut self, by: isize) {
        let last = self.choices().saturating_sub(1);
        self.pick(match self.lit() {
            Some(lit) => lit.saturating_add_signed(by).min(last),
            None if by > 0 => 0,
            None => last,
        });
    }

    /// Every question that has been answered, and the answer.
    fn said(&self) -> Vec<(&'static str, String)> {
        let Answers {
            assistant,
            owner,
            listens,
            mode,
        } = &self.answers;
        let all = [
            ("What should I be called?", assistant.clone()),
            (
                "And what should I call you?",
                if owner.is_empty() {
                    "Skipped".into()
                } else {
                    owner.clone()
                },
            ),
            (
                "Should I always listen for my name?",
                if *listens == Some(true) { "On" } else { "Off" }.into(),
            ),
            (
                "What should I do when I need your permission?",
                mode.name().into(),
            ),
        ];
        all.into_iter().take(self.step as usize).collect()
    }

    /// `typed` is what the field holds now.
    pub fn content(&self, typed: &str) -> Content {
        let mut said = self.said();
        // The talk is kept as what the user said, and what they were told after it. Here the assistant speaks first.
        let mut past: Vec<(String, String)> = vec![];
        let mut answer = String::new();
        for (question, next) in said.drain(..) {
            past.push((std::mem::replace(&mut answer, next), question.to_owned()));
        }
        let mut content = Content {
            past: Rc::new(past),
            asked: answer,
            ..Content::default()
        };
        let call = |name: &str| name::calls(name).map(|call| format!("\u{201c}{call}\u{201d}"));
        let next = |label: &str| Button {
            main: true,
            key: "Enter",
            ..Button::new(label, Press::Next)
        };
        content.buttons.push(next("Next"));
        match self.step {
            Step::Assistant => {
                let [hey, okay] = call(&name::tidy(typed).unwrap_or_else(|| name::USUAL.into()));
                content.headline = "Hi! What should I be called?".into();
                content.note = format!(
                    "Keep \u{201c}{}\u{201d}, or give me a name you like.",
                    name::USUAL
                );
                content.below_field = format!("You can call me with {hey} or {okay}");
                content.hint = name::USUAL;
            }
            Step::Owner => {
                content.headline = "And what should I call you?".into();
                content.hint = "Your name";
                if name::tidy(typed).is_none() {
                    content.buttons = vec![next("Skip")];
                }
            }
            Step::Listening => {
                let [hey, _] = call(&self.answers.assistant);
                content.headline = format!("Should I always listen for {hey}?");
                content.note = self.problem.clone().unwrap_or_default();
                content.options = self.options(&LISTENING);
            }
            Step::Mode => {
                content.headline = "What should I do when I need your permission?".into();
                content.options = self.options(&Mode::ALL.map(|mode| (mode.name(), mode.about())));
            }
            Step::Done => {
                let Answers {
                    assistant,
                    owner,
                    listens,
                    ..
                } = &self.answers;
                let [hey, _] = call(assistant);
                content.headline = if owner.is_empty() {
                    "All set".into()
                } else {
                    format!("All set, {owner}")
                };
                let start = match listens {
                    Some(true) => format!("Say {hey}, or press Super+A to type."),
                    _ => "Press Super+A to type, or Super+S to talk.".to_owned(),
                };
                content.note = format!(
                    "{start} To change any of this, right-click me in the top bar and choose Settings."
                );
                content.buttons = vec![next("Start")];
                return content;
            }
        }
        content.typing = self.field().is_some();
        content.field_first = true;
        for button in content.buttons.iter_mut().filter(|_| !self.can_go_on()) {
            (button.main, button.off) = (false, true);
        }
        if self.step > Step::Assistant {
            content.buttons.push(Button::new("Back", Press::Back));
        }
        content.count = format!("{} of 4", self.step as usize + 1);
        content
    }

    fn options(&self, choices: &[(&str, &str)]) -> Vec<Opt> {
        let lit = self.lit();
        let option = |(at, (label, about)): (usize, &(&str, &str))| Opt {
            label: (*label).to_owned(),
            about: (*about).to_owned(),
            mark: Mark::Number(at + 1),
            lit: lit == Some(at),
        };
        choices.iter().enumerate().map(option).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn at(step: Step) -> Welcome {
        let answers = Answers {
            assistant: "Assistant".into(),
            owner: "Sam".into(),
            listens: None,
            mode: Mode::AskMe,
        };
        let mut welcome = Welcome::new(answers, String::new());
        welcome.step = step;
        if step > Step::Listening {
            welcome.answers.listens = Some(true);
        }
        welcome
    }

    #[test]
    fn asks_everything_and_goes_back() {
        let mut welcome = at(Step::Assistant);
        welcome.answers.owner.clear();
        welcome.keep_typed("  Luna ");
        welcome.go(1);
        welcome.keep_typed(" ");
        welcome.go(1);
        assert!(!welcome.can_go_on(), "listening has to be picked");
        welcome.pick(7);
        assert_eq!(welcome.answers.listens, None);
        welcome.move_light(1);
        assert_eq!(welcome.answers.listens, Some(true));
        welcome.go(1);
        welcome.move_light(1);
        welcome.go(1);
        assert_eq!(welcome.step, Step::Done);
        let wanted = Answers {
            assistant: "Luna".into(),
            owner: String::new(),
            listens: Some(true),
            mode: Mode::AlwaysYes,
        };
        assert_eq!(welcome.answers, wanted);
        welcome.go(-4);
        assert_eq!(
            (welcome.step, welcome.field()),
            (Step::Assistant, Some("Luna"))
        );
        welcome.keep_typed("");
        assert_eq!(welcome.answers.assistant, "Assistant");
    }

    #[test]
    fn a_name_it_cannot_listen_for_stops_only_listening() {
        let mut welcome = at(Step::Listening);
        welcome.pick(0);
        welcome.problem = Some("No".into());
        assert!(!welcome.can_go_on());
        welcome.pick(1);
        assert!(welcome.can_go_on());
    }

    #[test]
    fn the_talk_starts_with_the_assistant() {
        let content = at(Step::Listening).content("");
        let past = [
            ("", "What should I be called?"),
            ("Assistant", "And what should I call you?"),
        ];
        assert_eq!(
            *content.past,
            past.map(|(asked, told)| (asked.to_owned(), told.to_owned()))
        );
        assert_eq!(content.asked, "Sam");
        assert!(at(Step::Assistant).content("").past.is_empty());
        assert!(
            at(Step::Assistant)
                .content("Luna")
                .below_field
                .contains("Okay Luna")
        );
    }
}
