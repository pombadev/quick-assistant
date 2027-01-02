//! What happens when the AI needs a permission or an answer.
use crate::asking::Question;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    AskMe,
    AlwaysYes,
    AlwaysNo,
    Away,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Show,
    Allow,
    Refuse(&'static str),
}

const ALWAYS_NO: &str = "The user has set you to always get a no when something needs their permission. \
Do not look for a way around it. Do what you can without it, and say in one sentence what you left out.";
const AWAY: &str = "The user is away and cannot approve this. Do not look for a way around it. \
Carry on with everything that does not need it, and end with a short list of what is waiting for their yes.";
const AWAY_CHOICE: &str = "The user is away and cannot answer. Take the most sensible choice yourself, \
as long as it is easy to undo, and say at the end what you chose.";

impl Mode {
    pub const ALL: [Self; 4] = [Self::AskMe, Self::AlwaysYes, Self::AlwaysNo, Self::Away];

    pub fn name(self) -> &'static str {
        match self {
            Self::AskMe => "Ask me",
            Self::AlwaysYes => "Always yes",
            Self::AlwaysNo => "Always no",
            Self::Away => "Away",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::AskMe => "Shows a question and waits for you",
            Self::AlwaysYes => {
                "Runs commands and changes files without asking. Buying, sending or deleting online still asks"
            }
            Self::AlwaysNo => "Turns down everything that needs your permission",
            Self::Away => {
                "No pop-ups, except reminders. Skips what needs your permission and lists it for when you are back"
            }
        }
    }

    pub fn from_words(words: &str) -> Option<Self> {
        let words = words.to_lowercase().replace(['\'', '’'], "");
        match words.trim().trim_end_matches(['.', '!']) {
            "ask" | "ask me" | "ask me first" | "im back" => Some(Self::AskMe),
            "always yes" => Some(Self::AlwaysYes),
            "always no" => Some(Self::AlwaysNo),
            "away" | "afk" | "im afk" | "im away" => Some(Self::Away),
            _ => None,
        }
    }

    pub fn decide(self, question: &Question) -> Decision {
        let is_choice = !question.asks.is_empty();
        let is_final = question.sends_a_file || question.asks.iter().any(|ask| ask.final_step);
        match self {
            Self::AskMe => Decision::Show,
            Self::AlwaysYes if is_choice || is_final => Decision::Show,
            Self::AlwaysYes => Decision::Allow,
            Self::AlwaysNo if is_choice && !is_final => Decision::Show,
            Self::AlwaysNo => Decision::Refuse(ALWAYS_NO),
            Self::Away if is_choice && !is_final => Decision::Refuse(AWAY_CHOICE),
            Self::Away => Decision::Refuse(AWAY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asking::Ask;

    fn question(asks: Vec<Ask>, sends_a_file: bool) -> Question {
        Question {
            asks,
            sends_a_file,
            ..Question::default()
        }
    }

    #[test]
    fn each_mode_treats_each_question_as_promised() {
        let command = question(vec![], false);
        let upload = question(vec![], true);
        let choice = question(vec![Ask::default()], false);
        let buying = question(
            vec![Ask {
                final_step: true,
                ..Ask::default()
            }],
            false,
        );
        let all = [&command, &upload, &choice, &buying];
        let decide = |mode: Mode| all.map(|question| mode.decide(question));
        use Decision::{Allow, Refuse, Show};
        assert_eq!(decide(Mode::AskMe), [Show, Show, Show, Show]);
        assert_eq!(decide(Mode::AlwaysYes), [Allow, Show, Show, Show]);
        assert_eq!(
            decide(Mode::AlwaysNo),
            [
                Refuse(ALWAYS_NO),
                Refuse(ALWAYS_NO),
                Show,
                Refuse(ALWAYS_NO)
            ]
        );
        assert_eq!(
            decide(Mode::Away),
            [
                Refuse(AWAY),
                Refuse(AWAY),
                Refuse(AWAY_CHOICE),
                Refuse(AWAY)
            ]
        );
    }

    #[test]
    fn only_the_exact_words_change_the_mode() {
        assert_eq!(Mode::from_words("Always yes."), Some(Mode::AlwaysYes));
        assert_eq!(Mode::from_words("I'm AFK"), Some(Mode::Away));
        assert_eq!(Mode::from_words(Mode::Away.name()), Some(Mode::Away));
        assert_eq!(Mode::from_words("yes always use the first one"), None);
        assert_eq!(Mode::from_words("yes"), None);
    }
}
