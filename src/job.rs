//! One request and the chat it belongs to. Several can run at the same time, and only one of them is in the box.
use crate::ai::{Reply, RunningAi};
use crate::asking::{Asking, Question};
use crate::attach::{Attached, may_read};
use crate::mode::{Decision, Mode};
use crate::undo::{self, Kept, Undo};
use crate::{Event, chat_folder, chats};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

/// Older ones are still in the record of chats.
const MOST_EARLIER: usize = 100;

#[derive(Default)]
pub enum Phase {
    #[default]
    Idle,
    Listening,
    Hearing,
    Working,
    Asking(Asking),
    HearingReply(Asking),
}

/// What the user should hear about.
#[derive(Debug, PartialEq)]
pub enum Told {
    Nothing,
    Asks,
    Finished,
    ChatLost,
}

pub struct Job {
    pub number: u64,
    pub ai: Option<Box<dyn RunningAi>>,
    pub chat: Option<String>,
    pub last_used: Instant,
    pub turns: u32,
    pub phase: Phase,
    /// The questions and answers before this one, the oldest first.
    pub earlier: Rc<Vec<(String, String)>>,
    pub asked: String,
    pub sent: String,
    /// Questions that came while another one was open or the user was talking.
    pub waiting: VecDeque<Question>,
    pub status: String,
    pub answer: String,
    pub problem: Option<String>,
    answer_restarts: bool,
    pub stopped: bool,
    pub rest_is_approved: bool,
    /// Typed into the box, but not sent, when another job took its place there.
    pub draft: String,
    /// Goes along with the next message.
    pub attached: Vec<Attached>,
    /// Files the user dropped on the assistant. The AI may read them without asking.
    pub given: Vec<PathBuf>,
    pub undo: Undo,
    pub was_undone: Option<&'static str>,
    /// Finished while the box was closed.
    pub unseen: bool,
}

impl Job {
    pub fn new(number: u64) -> Self {
        Self {
            number,
            ai: None,
            chat: None,
            last_used: Instant::now(),
            turns: 0,
            phase: Phase::Idle,
            earlier: Rc::default(),
            asked: String::new(),
            sent: String::new(),
            waiting: VecDeque::new(),
            status: String::new(),
            answer: String::new(),
            problem: None,
            answer_restarts: false,
            stopped: false,
            rest_is_approved: false,
            draft: String::new(),
            attached: vec![],
            given: vec![],
            undo: Undo::default(),
            was_undone: None,
            unseen: false,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.turns > 0
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    pub fn asking(&self) -> Option<&Asking> {
        if let Phase::Asking(asking) = &self.phase {
            Some(asking)
        } else {
            None
        }
    }

    /// Nothing was asked here yet.
    pub fn is_blank(&self) -> bool {
        self.asked.is_empty() && !self.is_busy()
    }

    /// Something new is asked. What was said until now moves up.
    pub fn ask(&mut self, asked: String) {
        let before = std::mem::replace(&mut self.asked, asked);
        let answer = std::mem::take(&mut self.answer);
        if before.is_empty() && answer.is_empty() {
            return;
        }
        let answer = if answer.trim().is_empty() {
            self.problem.take().unwrap_or_default()
        } else {
            answer
        };
        let earlier = Rc::make_mut(&mut self.earlier);
        earlier.push((before, answer));
        if earlier.len() > MOST_EARLIER {
            earlier.remove(0);
        }
    }

    /// Shows a chat that was held before, with its last question as the current one.
    pub fn show_talk(&mut self, mut talk: Vec<(String, String)>) {
        (self.asked, self.answer) = talk.pop().unwrap_or_default();
        talk.drain(..talk.len().saturating_sub(MOST_EARLIER));
        self.earlier = Rc::new(talk);
    }

    pub fn back_from_listening(&mut self) {
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::HearingReply(asking) | Phase::Asking(asking) => Phase::Asking(asking),
            _ if self.is_busy() => Phase::Working,
            _ => Phase::Idle,
        };
    }

    pub fn start_working(&mut self, status: &str) {
        self.phase = Phase::Working;
        self.status = status.to_owned();
        self.answer.clear();
        self.problem = None;
        self.stopped = false;
    }

    /// If the AI is gone, it says so itself with `Reply::Gone`.
    pub fn tell_ai(&mut self, tell: impl FnOnce(&mut dyn RunningAi) -> std::io::Result<()>) {
        if let Some(ai) = &mut self.ai {
            let _ = tell(&mut **ai);
        }
    }

    pub fn hear(&mut self, reply: Reply, mode: Mode, events: &Sender<Event>) -> Told {
        self.last_used = Instant::now();
        match reply {
            Reply::Started { chat } => self.chat = Some(chat),
            Reply::NewMessage => self.answer_restarts = true,
            Reply::Words(words) => {
                if std::mem::take(&mut self.answer_restarts) {
                    self.answer.clear();
                }
                self.answer.push_str(&words);
            }
            Reply::Doing(status) => {
                self.answer.clear();
                if matches!(self.phase, Phase::Working) {
                    self.status = status;
                }
            }
            Reply::Asks(question) if self.is_settled(&question) => self.allow(question, events),
            Reply::Asks(question) => {
                self.waiting.push_back(question);
                return self.next_question(mode, events);
            }
            Reply::NoLongerAsks(id) => {
                self.waiting.retain(|question| question.id != id);
                if self.asking().is_some_and(|asking| asking.question.id == id) {
                    self.start_working("Thinking");
                }
            }
            Reply::Finished { error } => {
                self.turns = self.turns.saturating_sub(1);
                if self.turns == 0 {
                    self.finish(error);
                    return Told::Finished;
                }
            }
            Reply::ChatLost => return Told::ChatLost,
            Reply::Gone(why) => {
                let name = self.ai.take().map_or("The AI", |ai| ai.ai().name());
                self.turns = 0;
                if !self.is_idle() {
                    let why = if why.is_empty() {
                        "no reason given".to_owned()
                    } else {
                        why
                    };
                    self.finish(Some(format!(
                        "{name} stopped by itself ({why}). Ask again to restart it."
                    )));
                    return Told::Finished;
                }
            }
        }
        Told::Nothing
    }

    /// An earlier yes, or dropping the file here, already answered this.
    fn is_settled(&self, question: &Question) -> bool {
        question.yes_covers_request && self.rest_is_approved || may_read(question, &self.given)
    }

    /// Settles waiting questions that need nobody, until one does.
    pub fn next_question(&mut self, mode: Mode, events: &Sender<Event>) -> Told {
        while matches!(self.phase, Phase::Working | Phase::Idle) {
            let Some(question) = self.waiting.pop_front() else {
                break;
            };
            let decision = if self.is_settled(&question) {
                Decision::Allow
            } else {
                mode.decide(&question)
            };
            match decision {
                Decision::Allow => self.allow(question, events),
                Decision::Refuse(why) => self.tell_ai(|ai| ai.refuse_because(&question, why)),
                Decision::Show => {
                    self.phase = Phase::Asking(Asking::new(question));
                    return Told::Asks;
                }
            }
        }
        Told::Nothing
    }

    /// Files that may change are copied first. Only then does the AI get its yes, in `was_kept`.
    pub fn allow(&mut self, question: Question, events: &Sender<Event>) {
        let touched = undo::touched_by(&question.tool, &question.input, &chat_folder());
        self.undo.ran_a_command |= touched.by_command;
        if touched.is_nothing() {
            return self.tell_ai(|ai| ai.allow(&question));
        }
        let (number, events, store) = (
            self.number,
            events.clone(),
            chat_folder().join(undo::FOLDER),
        );
        std::thread::spawn(move || {
            let kept = Kept::copy(touched, &store);
            let _ = events.send(Event::Kept(number, Box::new((question, kept))));
        });
    }

    pub fn was_kept(&mut self, (question, kept): (Question, Kept)) {
        self.undo.add(kept);
        self.tell_ai(|ai| ai.allow(&question));
    }

    fn finish(&mut self, error: Option<String>) {
        self.waiting.clear();
        if !matches!(self.phase, Phase::Listening | Phase::Hearing) {
            self.phase = Phase::Idle;
        }
        self.status.clear();
        self.undo.settle();
        self.problem = if std::mem::take(&mut self.stopped) {
            Some("Stopped.".into())
        } else {
            error
        };
        if self.problem.is_none() && self.answer.trim().is_empty() {
            self.answer = "Done.".into();
        }
        if let Some(chat) = &self.chat {
            chats::keep_open(&chat_folder(), chat);
            if self.problem.is_none() {
                chats::record(&chat_folder(), chat, &self.asked, &self.answer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asking::Ask;
    use smithay_client_toolkit::reexports::calloop::channel::channel;

    fn working() -> Job {
        let mut job = Job::new(1);
        job.asked = "Something slow".into();
        job.turns = 1;
        job.start_working("Thinking");
        job
    }

    fn choice(id: &str) -> Question {
        Question {
            id: id.into(),
            asks: vec![Ask::default()],
            ..Question::default()
        }
    }

    #[test]
    fn what_was_said_moves_up() {
        let mut job = working();
        job.ask("Second".into());
        job.answer = "2".into();
        job.ask("Third".into());
        let said = [("Something slow", ""), ("Second", "2")]
            .map(|(asked, answer)| (asked.to_owned(), answer.to_owned()));
        assert_eq!(
            (
                job.earlier.as_slice(),
                job.asked.as_str(),
                job.answer.as_str()
            ),
            (said.as_slice(), "Third", "")
        );
        job.show_talk(said.to_vec());
        assert_eq!(
            (job.earlier.len(), job.asked.as_str(), job.answer.as_str()),
            (1, "Second", "2")
        );
    }

    #[test]
    fn questions_come_one_at_a_time() {
        let (events, _inbox) = channel();
        let mut job = working();
        assert_eq!(
            job.hear(Reply::Asks(choice("a")), Mode::AskMe, &events),
            Told::Asks
        );
        assert_eq!(
            job.hear(Reply::Asks(choice("b")), Mode::AskMe, &events),
            Told::Nothing
        );
        assert_eq!(job.asking().unwrap().question.id, "a");
        job.hear(Reply::NoLongerAsks("a".into()), Mode::AskMe, &events);
        assert_eq!(job.next_question(Mode::AskMe, &events), Told::Asks);
        assert_eq!(job.asking().unwrap().question.id, "b");
    }

    #[test]
    fn questions_wait_while_the_user_talks() {
        let (events, _inbox) = channel();
        let mut job = working();
        job.phase = Phase::Listening;
        assert_eq!(
            job.hear(Reply::Asks(choice("a")), Mode::AskMe, &events),
            Told::Nothing
        );
        job.back_from_listening();
        assert_eq!(job.next_question(Mode::AskMe, &events), Told::Asks);
    }

    #[test]
    fn finishes_only_after_the_last_turn() {
        let (events, _inbox) = channel();
        let mut job = working();
        job.turns = 2;
        assert_eq!(
            job.hear(Reply::Finished { error: None }, Mode::AskMe, &events),
            Told::Nothing
        );
        job.hear(Reply::Words("42".into()), Mode::AskMe, &events);
        assert_eq!(
            job.hear(Reply::Finished { error: None }, Mode::AskMe, &events),
            Told::Finished
        );
        assert!(job.is_idle() && !job.is_busy() && job.answer == "42");
    }
}
