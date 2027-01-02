//! A question on the card: what was asked, what is picked so far, and what a typed or spoken answer means.
use crate::changes::Line;
use crate::voice::yes_or_no;
use serde_json::Value;
use std::time::{Duration, Instant};

/// A click this soon was aimed at whatever was on the card before.
pub const TOO_SOON_TO_CLICK: Duration = Duration::from_millis(400);
const FINAL_STEP: &str = "final step";
const NO_YES: &str = " [Said aloud. This is not a yes to the final step: change what they want changed, then ask again.]";
const FINAL_WORDS: [&str; 20] = [
    "buy",
    "purchase",
    "pay",
    "order",
    "book",
    "send",
    "post",
    "reply",
    "submit",
    "publish",
    "share",
    "transfer",
    "delete",
    "remove",
    "erase",
    "cancel",
    "subscribe",
    "sign",
    "signup",
    "checkout",
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Question {
    pub id: String,
    pub tool: String,
    pub input: Value,
    pub title: String,
    pub detail: Vec<Line>,
    pub note: String,
    /// Empty when only a yes or no is needed.
    pub asks: Vec<Ask>,
    /// One yes is enough for the rest of this request.
    pub yes_covers_request: bool,
    pub sends_a_file: bool,
    /// It was allowed, but some of its files could not be copied before.
    pub lacks_backup: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ask {
    pub text: String,
    pub choices: Vec<Choice>,
    pub several: bool,
    pub final_step: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Choice {
    pub label: String,
    pub about: String,
}

impl Ask {
    pub fn read(asked: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_owned();
        let choice = |option: &Value| {
            let (label, about) = (text(&option["label"]), text(&option["description"]));
            let says_more = plain(&about) != plain(&label);
            Choice {
                about: if says_more { about } else { String::new() },
                label,
            }
        };
        let choices: Vec<Choice> = asked["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(choice)
            .collect();
        let labels = choices.iter().map(|choice| choice.label.as_str());
        let said = labels
            .chain([asked["question"].as_str().unwrap_or_default()])
            .collect::<Vec<_>>()
            .join(" ");
        let has_final_word = plain(&said)
            .split(' ')
            .any(|word| FINAL_WORDS.contains(&word));
        Self {
            final_step: has_final_word
                || plain(&text(&asked["question"])).starts_with(FINAL_STEP)
                || text(&asked["header"]).to_lowercase() == FINAL_STEP,
            text: asked["question"].as_str().unwrap_or_default().to_owned(),
            several: asked["multiSelect"] == true,
            choices,
        }
    }

    /// "How many?" is better answered with a number than with the number of a choice.
    pub fn numbers_pick(&self) -> bool {
        let has_digit = |choice: &Choice| choice.label.chars().any(|c| c.is_ascii_digit());
        !self.choices.iter().any(has_digit)
            && !plain(&self.text).split(' ').any(|word| word == "how")
    }

    fn only_choice(&self, fits: impl Fn(&str) -> bool) -> Option<usize> {
        let mut found = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| fits(&plain(&choice.label)));
        let first = found.next()?.0;
        found.next().is_none().then_some(first)
    }

    fn choice_named(&self, words: &str) -> Option<usize> {
        let words = plain(words);
        if words.is_empty() {
            return None;
        }
        self.only_choice(|label| label == words).or_else(|| {
            let (number, sure) = number_in(&words)?;
            (number < self.choices.len() && (sure || self.numbers_pick())).then_some(number)
        })
    }

    fn choice_meaning(&self, yes: bool) -> Option<usize> {
        self.only_choice(|label| if yes { is_yes(label) } else { is_no(label) })
    }
}

fn plain(text: &str) -> String {
    let text = text.to_lowercase().replace(['\'', '’'], "");
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

fn first_word(label: &str) -> &str {
    label.split(' ').next().unwrap_or_default()
}

fn is_yes(label: &str) -> bool {
    matches!(first_word(label), "yes" | "ok" | "okay" | "sure")
}

/// "Cancel" backs out, but "Cancel my order" does something.
fn is_no(label: &str) -> bool {
    matches!(first_word(label), "no" | "dont") || matches!(label, "cancel" | "stop")
}

/// The place in the list, and whether it can only mean a place in the list.
fn number_in(words: &str) -> Option<(usize, bool)> {
    let bare = words
        .trim_start_matches("the ")
        .trim_end_matches(" one")
        .trim_end_matches(" please");
    let named = bare
        .strip_prefix("number ")
        .or(bare.strip_prefix("option "));
    let place = |list: [&str; 4], word: &str| list.iter().position(|one| *one == word);
    if let Some(at) = place(["first", "second", "third", "fourth"], bare) {
        return Some((at, true));
    }
    let word = named.unwrap_or(bare);
    let at = place(["one", "two", "three", "four"], word).or(place(["1", "2", "3", "4"], word))?;
    Some((at, named.is_some()))
}

#[derive(Clone, Default, Debug, PartialEq)]
struct Picks {
    lit: Option<usize>,
    ticked: Vec<bool>,
    own_words: String,
    /// The AI must not take the own words for a yes.
    is_no_yes: bool,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Nothing is picked or typed yet.
    Unanswered,
    NextQuestion,
    AllAnswered(Vec<String>),
}

#[derive(Debug, PartialEq)]
pub enum Meaning {
    Yes,
    No,
    /// The choices now hold the answer.
    Picked,
    /// "Yes" was said, but it is not clear to which choice.
    WhichOne,
    OwnWords,
}

pub struct Asking {
    pub question: Question,
    pub nudge: Option<&'static str>,
    since: Instant,
    at: usize,
    picks: Vec<Picks>,
    just_typed_number: Option<(String, Picks)>,
}

impl Asking {
    pub fn new(question: Question) -> Self {
        let picks = question.asks.iter().map(|ask| Picks {
            ticked: vec![false; ask.choices.len()],
            ..Picks::default()
        });
        Self {
            picks: picks.collect(),
            question,
            nudge: None,
            since: Instant::now(),
            at: 0,
            just_typed_number: None,
        }
    }

    pub fn ask(&self) -> Option<&Ask> {
        self.question.asks.get(self.at)
    }

    /// It just came into view.
    pub fn is_shown_now(&mut self) {
        self.since = Instant::now();
    }

    pub fn too_soon_to_click(&self) -> bool {
        self.since.elapsed() < TOO_SOON_TO_CLICK
    }

    /// "2 of 3", or nothing for a single question.
    pub fn step(&self) -> String {
        let all = self.question.asks.len();
        if all > 1 {
            format!("{} of {all}", self.at + 1)
        } else {
            String::new()
        }
    }

    pub fn is_first(&self) -> bool {
        self.at == 0
    }

    pub fn is_last(&self) -> bool {
        self.at + 1 >= self.question.asks.len()
    }

    pub fn earlier_answers(&self) -> Vec<(String, String)> {
        (0..self.at)
            .map(|at| {
                (
                    self.question.asks[at].text.clone(),
                    self.answer(at).unwrap_or_default(),
                )
            })
            .collect()
    }

    pub fn is_lit(&self, choice: usize) -> bool {
        self.picks
            .get(self.at)
            .is_some_and(|picks| picks.lit == Some(choice))
    }

    pub fn is_ticked(&self, choice: usize) -> bool {
        self.picks
            .get(self.at)
            .is_some_and(|picks| picks.ticked.get(choice) == Some(&true))
    }

    pub fn ticked(&self) -> usize {
        self.picks.get(self.at).map_or(0, |picks| {
            picks.ticked.iter().filter(|ticked| **ticked).count()
        })
    }

    pub fn has_pick(&self) -> bool {
        self.ask().is_some_and(|ask| {
            if ask.several {
                self.ticked() > 0
            } else {
                self.picks[self.at].lit.is_some()
            }
        })
    }

    /// How he asks it when the user cannot be expected to look.
    pub fn aloud(&self) -> String {
        if let Some(nudge) = self.nudge {
            return nudge.to_owned();
        }
        let Some(ask) = self.ask() else {
            return self.question.title.clone();
        };
        let labels: Vec<&str> = ask.choices.iter().map(|one| one.label.as_str()).collect();
        match labels.as_slice() {
            [] => ask.text.clone(),
            [only] => format!("{}\n{only}?", ask.text),
            [all @ .., last] => format!("{}\n{}, or {last}?", ask.text, all.join(", ")),
        }
    }

    /// Buying, sending, deleting and the like need a click or a typed yes, but backing out does not.
    pub fn needs_a_clear_yes(&self) -> bool {
        let Some(ask) = self.ask() else { return true };
        let backs_out = |choice: &Choice| is_no(&plain(&choice.label));
        let lit = self.picks[self.at]
            .lit
            .filter(|_| !ask.several)
            .map(|lit| &ask.choices[lit]);
        ask.final_step && !lit.is_some_and(backs_out)
    }

    /// Others in the room can say yes too, so a spoken one is not enough for buying, sending and the like.
    pub fn what_a_spoken_yes_lacks(&self) -> Option<&'static str> {
        if self.ask().is_none() {
            let sends = self.question.sends_a_file;
            return sends.then_some("For this one, click Yes, or type yes.");
        }
        self.needs_a_clear_yes()
            .then_some("For this one, click Choose, or type yes.")
    }

    pub fn move_light(&mut self, by: isize) {
        let Some(count) = self
            .ask()
            .map(|ask| ask.choices.len())
            .filter(|count| *count > 0)
        else {
            return;
        };
        let lit = &mut self.picks[self.at].lit;
        let last = count as isize - 1;
        *lit = Some(match *lit {
            Some(at) => (at as isize + by).clamp(0, last) as usize,
            None if by > 0 => 0,
            None => last as usize,
        });
    }

    pub fn pick(&mut self, choice: usize) {
        let Some(ask) = self.ask().filter(|ask| choice < ask.choices.len()) else {
            return;
        };
        let several = ask.several;
        let picks = &mut self.picks[self.at];
        picks.lit = Some(choice);
        if several {
            picks.ticked[choice] = !picks.ticked[choice];
        }
        self.nudge = None;
    }

    pub fn tick_lit(&mut self) {
        if let Some(lit) = self.picks.get(self.at).and_then(|picks| picks.lit) {
            self.pick(lit);
        }
    }

    pub fn pick_number(&mut self, typed: &str) -> bool {
        let number = typed
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1));
        let fits = |ask: &Ask, number: usize| number < ask.choices.len() && ask.numbers_pick();
        let Some(number) = number.filter(|n| self.ask().is_some_and(|ask| fits(ask, *n))) else {
            return false;
        };
        let before = self.picks[self.at].clone();
        self.pick(number);
        self.just_typed_number = Some((typed.to_owned(), before));
        true
    }

    pub fn take_typed_number(&mut self) -> Option<TypedNumber> {
        self.just_typed_number
            .take()
            .map(|(text, before)| TypedNumber { text, before })
    }

    /// The number was the start of an own answer, such as "3 days".
    pub fn was_not_a_pick(&mut self, number: TypedNumber) -> String {
        self.picks[self.at] = number.before;
        number.text
    }

    pub fn own_words_started(&mut self) {
        self.nudge = None;
        if self.ask().is_some_and(|ask| !ask.several) {
            self.picks[self.at].lit = None;
        }
    }

    pub fn what_is_meant(&mut self, words: &str) -> Meaning {
        let yes = yes_or_no(words);
        let Some(ask) = self.ask() else {
            return match yes {
                Some(true) => Meaning::Yes,
                Some(false) => Meaning::No,
                None => Meaning::OwnWords,
            };
        };
        let named = ask.choice_named(words).or_else(|| ask.choice_meaning(yes?));
        match (named, yes) {
            (Some(choice), _) => {
                if !(ask.several && self.is_ticked(choice)) {
                    self.pick(choice);
                }
                Meaning::Picked
            }
            (None, Some(true)) if self.has_pick() => Meaning::Picked,
            (None, Some(true)) => Meaning::WhichOne,
            _ => Meaning::OwnWords,
        }
    }

    fn answer(&self, at: usize) -> Option<String> {
        let (ask, picks) = (&self.question.asks[at], &self.picks[at]);
        let is_picked = |choice: usize| {
            if ask.several {
                picks.ticked[choice]
            } else {
                picks.lit == Some(choice)
            }
        };
        let labels = ask
            .choices
            .iter()
            .enumerate()
            .filter(|(i, _)| is_picked(*i))
            .map(|(_, c)| c.label.as_str());
        let own = Some(picks.own_words.trim()).filter(|own| !own.is_empty());
        let parts: Vec<&str> = labels.chain(own).collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// Words said aloud for a final step go to the AI, but it may not act on them.
    pub fn settle_without_a_yes(&mut self, own_words: &str) -> Outcome {
        self.settle_as(own_words, true)
    }

    pub fn settle(&mut self, own_words: &str) -> Outcome {
        self.settle_as(own_words, false)
    }

    fn settle_as(&mut self, own_words: &str, is_no_yes: bool) -> Outcome {
        let picks = &mut self.picks[self.at];
        (picks.own_words, picks.is_no_yes) = (own_words.to_owned(), is_no_yes);
        self.nudge = None;
        if self.answer(self.at).is_none() {
            return Outcome::Unanswered;
        }
        if !self.is_last() {
            self.at += 1;
            self.since = Instant::now();
            return Outcome::NextQuestion;
        }
        Outcome::AllAnswered(
            (0..self.picks.len())
                .map(|at| {
                    let answer = self.answer(at).unwrap_or_default();
                    if self.picks[at].is_no_yes {
                        format!("{answer}{NO_YES}")
                    } else {
                        answer
                    }
                })
                .collect(),
        )
    }

    pub fn go_back(&mut self, own_words: &str) {
        if self.at > 0 {
            self.picks[self.at].own_words = own_words.to_owned();
            self.at -= 1;
            self.nudge = None;
        }
    }

    pub fn own_words(&self) -> String {
        self.picks
            .get(self.at)
            .map(|picks| picks.own_words.clone())
            .unwrap_or_default()
    }
}

pub struct TypedNumber {
    text: String,
    before: Picks,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoken_yes_is_not_enough_to_send_or_buy() {
        let sends = |sends_a_file| {
            Asking::new(Question {
                sends_a_file,
                ..Question::default()
            })
        };
        assert!(sends(true).what_a_spoken_yes_lacks().is_some());
        assert_eq!(sends(false).what_a_spoken_yes_lacks(), None);

        let choices = ["Yes, buy it", "No"].map(|label| Choice {
            label: label.into(),
            ..Choice::default()
        });
        let ask = Ask {
            text: "Buy the lamp?".into(),
            choices: choices.into(),
            final_step: true,
            ..Ask::default()
        };
        let mut buy = Asking::new(Question {
            asks: vec![ask],
            ..Question::default()
        });
        assert!(buy.what_a_spoken_yes_lacks().is_some());
        let Outcome::AllAnswered(answers) = buy.settle_without_a_yes("make it two") else {
            panic!("not answered");
        };
        assert!(answers[0].starts_with("make it two [") && answers[0].contains("not a yes"));
        assert_eq!(
            buy.settle("make it two"),
            Outcome::AllAnswered(vec!["make it two".into()])
        );
        assert_eq!(buy.what_is_meant("no"), Meaning::Picked);
        assert_eq!(
            buy.what_a_spoken_yes_lacks(),
            None,
            "backing out is always fine"
        );
    }
    use serde_json::json;

    fn asking(questions: Value) -> Asking {
        let asks = questions
            .as_array()
            .unwrap()
            .iter()
            .map(Ask::read)
            .collect();
        Asking::new(Question {
            asks,
            ..Question::default()
        })
    }

    fn one(text: &str, labels: &[&str], several: bool) -> Asking {
        let options: Vec<Value> = labels.iter().map(|label| json!({"label": label})).collect();
        asking(json!([{"question": text, "options": options, "multiSelect": several}]))
    }

    fn all(answers: &[&str]) -> Outcome {
        Outcome::AllAnswered(answers.iter().map(|answer| (*answer).to_owned()).collect())
    }

    #[test]
    fn nothing_is_picked_until_the_user_picks() {
        let mut tea = one("Tea?", &["Green", "Black"], false);
        assert_eq!(tea.settle(""), Outcome::Unanswered);
        tea.move_light(1);
        tea.move_light(1);
        tea.move_light(1);
        assert_eq!(tea.settle(""), all(&["Black"]));
        assert_eq!(
            one("Tea?", &["Green"], false).settle("Mint"),
            all(&["Mint"])
        );
    }

    #[test]
    fn yes_only_counts_when_one_choice_says_yes() {
        let mut send = one("Send it?", &["Yes, send it", "No"], false);
        assert_eq!(send.what_is_meant("Yes."), Meaning::Picked);
        assert_eq!(send.settle(""), all(&["Yes, send it"]));
        let mut send = one("Send it?", &["Yes, send it", "No"], false);
        assert_eq!(send.what_is_meant("nope"), Meaning::Picked);
        assert_eq!(send.settle(""), all(&["No"]));
        assert_eq!(
            one("Which?", &["Kdenlive", "Shotcut"], false).what_is_meant("yes"),
            Meaning::WhichOne
        );
        assert_eq!(
            one("Which?", &["Yes, now", "Yes, later"], false).what_is_meant("yes"),
            Meaning::WhichOne
        );
    }

    #[test]
    fn no_never_picks_a_choice_that_cancels_something() {
        let mut end = one(
            "Cancel your subscription?",
            &["Cancel subscription", "Keep it"],
            false,
        );
        assert_eq!(end.what_is_meant("no"), Meaning::OwnWords);
        end.pick(0);
        assert!(end.needs_a_clear_yes());
    }

    #[test]
    fn names_and_numbers_pick_but_other_words_are_an_own_answer() {
        for words in [
            "shotcut",
            "2",
            "two",
            "the second one",
            "number two",
            "Option 2",
        ] {
            let mut which = one("Which?", &["Kdenlive", "Shotcut"], false);
            assert_eq!(which.what_is_meant(words), Meaning::Picked, "{words}");
            assert_eq!(which.settle(""), all(&["Shotcut"]), "{words}");
        }
        for words in ["not Shotcut", "three", "something else"] {
            assert_eq!(
                one("Which?", &["Kdenlive", "Shotcut"], false).what_is_meant(words),
                Meaning::OwnWords
            );
        }
        assert_eq!(
            one("How many?", &["Ten", "Twenty"], false).what_is_meant("two"),
            Meaning::OwnWords
        );
    }

    #[test]
    fn a_number_can_turn_out_to_be_the_start_of_an_answer() {
        let mut trip = one("When?", &["Soon", "Later", "Never"], false);
        assert!(trip.pick_number("3"));
        assert!(trip.is_lit(2));
        let number = trip.take_typed_number().unwrap();
        assert_eq!(trip.was_not_a_pick(number), "3");
        assert!(!trip.has_pick());
        assert!(!trip.pick_number("4"));
    }

    #[test]
    fn several_can_be_ticked_and_unticked() {
        let mut apps = one("Install?", &["Firefox", "OBS", "Blender"], true);
        for choice in [0, 1, 2, 1] {
            apps.pick(choice);
        }
        assert_eq!(apps.ticked(), 2);
        assert_eq!(apps.what_is_meant("ok"), Meaning::Picked);
        assert_eq!(
            apps.settle("and Krita"),
            all(&["Firefox, Blender, and Krita"])
        );
    }

    #[test]
    fn several_questions_go_one_by_one_and_back() {
        let mut trip = asking(json!([
            {"question": "How far?", "options": [{"label": "Near"}, {"label": "Far"}]},
            {"question": "Where?", "options": [{"label": "Lake"}, {"label": "Hills"}]}]));
        trip.pick(0);
        assert_eq!(trip.settle(""), Outcome::NextQuestion);
        assert_eq!((trip.step().as_str(), trip.has_pick()), ("2 of 2", false));
        assert_eq!(
            trip.earlier_answers(),
            [("How far?".to_owned(), "Near".to_owned())]
        );
        trip.go_back("somewhere warm");
        trip.pick(1);
        assert_eq!(trip.settle(""), Outcome::NextQuestion);
        assert_eq!(trip.own_words(), "somewhere warm");
        assert_eq!(
            trip.settle("somewhere warm"),
            all(&["Far", "somewhere warm"])
        );
    }

    #[test]
    fn final_steps_need_a_clear_yes_unless_backing_out() {
        let mut send = one("Send this email to Sam?", &["Yes, send it", "No"], false);
        send.pick(0);
        assert!(send.needs_a_clear_yes());
        send.pick(1);
        assert!(!send.needs_a_clear_yes());
        assert!(!one("Which editor?", &["Zed", "Helix"], false).needs_a_clear_yes());
        let marked = asking(
            json!([{"question": "Go on?", "header": "Final step", "options": [{"label": "Yes"}]}]),
        );
        assert!(marked.needs_a_clear_yes());
    }
}
