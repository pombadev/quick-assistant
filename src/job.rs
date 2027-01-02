//! One request and the chat it belongs to. Several can run at the same time, and only one of them is in the box.
use crate::ai::{Reply, RunningAi};
use crate::asking::{Asking, Question};
use crate::attach::{Attached, may_read};
use crate::claude::only_reads_a_page;
use crate::mode::{Decision, Mode};
use crate::plans::{Due, Kind};
use crate::undo::{self, Copying, Kept, Undo};
use crate::{Event, chat_folder, chats};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// Older ones are still in the record of chats.
const MOST_EARLIER: usize = 100;

/// What the user chose, for everything an AI wants to do.
pub struct Rules {
    pub mode: Mode,
    /// Where files are copied to before they are changed. None if the user does not want that.
    pub copies: Option<PathBuf>,
    pub events: Sender<Event>,
}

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

/// How the last request ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Answered(Instant),
    Stopped,
    Failed,
}

/// What the user should hear about.
#[derive(Debug, PartialEq)]
pub enum Told {
    Nothing,
    Asks,
    Finished,
    ChatLost,
}

/// This did not come from the box: its time had come.
pub struct Planned {
    /// Its number in the list of plans.
    pub plan: u64,
    pub is_reminder: bool,
    reads_chrome: bool,
    pub since: Instant,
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
    pub end: Option<End>,
    /// The user said it instead of typing it, so the answer may be spoken too.
    pub asked_aloud: bool,
    answer_restarts: bool,
    pub stopped: bool,
    pub rest_is_approved: bool,
    /// Typed into the box, but not sent, when another job took its place there.
    pub draft: String,
    /// Goes along with the next message.
    pub attached: Vec<Attached>,
    /// Files the user dropped on the assistant. The AI may read them without asking.
    pub given: Vec<PathBuf>,
    /// What the AI was allowed to do, and does once its files are copied.
    copying: Vec<(Arc<Copying>, Question)>,
    pub undo: Undo,
    /// Files are being put back at this moment, and `undo` is away for that.
    pub is_undoing: bool,
    pub was_undone: Option<&'static str>,
    /// Finished while the box was closed.
    pub unseen: bool,
    /// Kept until the user has seen it, however long that takes.
    pub waits_for_user: bool,
    pub planned: Option<Planned>,
    /// What the AI must know before the next message, because it happened without it.
    pub background: Option<String>,
    /// Something the user must know about this answer.
    pub remark: Option<String>,
}

impl Planned {
    fn new(due: &Due) -> Self {
        Self {
            plan: due.number,
            is_reminder: due.kind == Kind::Reminder,
            reads_chrome: matches!(&due.kind, Kind::Job(access) if access.chrome),
            since: Instant::now(),
        }
    }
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
            end: None,
            asked_aloud: false,
            answer_restarts: false,
            stopped: false,
            rest_is_approved: false,
            draft: String::new(),
            attached: vec![],
            given: vec![],
            copying: vec![],
            undo: Undo::default(),
            is_undoing: false,
            was_undone: None,
            unseen: false,
            waits_for_user: false,
            planned: None,
            background: None,
            remark: None,
        }
    }

    /// Nothing runs for a reminder until the user answers it.
    pub fn reminder(number: u64, due: &Due) -> Self {
        let answer = if due.was_missed {
            format!("This was for {}.", due.time)
        } else {
            format!("Set for {}.", due.time)
        };
        Self {
            planned: Some(Planned::new(due)),
            background: Some(format!(
                "You just reminded the user of this, set for {}: {}",
                due.time, due.words
            )),
            asked: due.words.clone(),
            answer,
            end: Some(End::Answered(Instant::now())),
            unseen: true,
            waits_for_user: true,
            ..Self::new(number)
        }
    }

    /// Starts by itself. It may look at what the user allowed when setting it up, and nothing else.
    pub fn planned(number: u64, due: &Due) -> Self {
        let files = match &due.kind {
            Kind::Job(access) => access.files.as_slice(),
            Kind::Reminder => &[],
        };
        let given = files.iter().filter_map(|file| file.canonicalize().ok());
        Self {
            planned: Some(Planned::new(due)),
            asked: due.words.clone(),
            given: given.collect(),
            ..Self::new(number)
        }
    }

    /// A new message began, but it has no words yet.
    pub fn answer_is_old(&self) -> bool {
        self.answer_restarts
    }

    pub fn is_reminder(&self) -> bool {
        self.planned.as_ref().is_some_and(|plan| plan.is_reminder)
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

    /// The user typed or added something that only exists here.
    pub fn has_something_unsent(&self) -> bool {
        !self.draft.is_empty() || !self.attached.is_empty()
    }

    /// Nothing was asked here yet.
    pub fn is_blank(&self) -> bool {
        self.asked.is_empty() && !self.is_busy()
    }

    /// Something new is asked. What was said until now moves up.
    pub fn ask(&mut self, asked: String) {
        self.remark = None;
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

    /// What to read aloud, now that this is done, if it was not read while it was being written.
    pub fn spoken_answer(&self) -> Option<&str> {
        match self.end.filter(|_| self.asked_aloud)? {
            End::Answered(_) => Some(&self.answer),
            End::Failed => self.problem.as_deref(),
            End::Stopped => None,
        }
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
        self.end = None;
        self.stopped = false;
    }

    /// If the AI is gone, it says so itself with `Reply::Gone`.
    pub fn tell_ai(&mut self, tell: impl FnOnce(&mut dyn RunningAi) -> std::io::Result<()>) {
        if let Some(ai) = &mut self.ai {
            let _ = tell(&mut **ai);
        }
    }

    pub fn hear(&mut self, reply: Reply, rules: &Rules) -> Told {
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
            Reply::Asks(question) if self.is_settled(&question) => self.allow(question, rules),
            Reply::Asks(question) => {
                self.waiting.push_back(question);
                return self.next_question(rules);
            }
            Reply::NoLongerAsks(id) => {
                self.waiting.retain(|question| question.id != id);
                self.copying.retain(|(copying, question)| {
                    let is_needed = question.id != id;
                    if !is_needed {
                        copying.give_up();
                    }
                    is_needed
                });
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
                // The user did not wait for that one. What comes now belongs to the next.
                self.answer.clear();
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
        let may_read_pages = self.planned.as_ref().is_some_and(|plan| plan.reads_chrome);
        question.yes_covers_request && self.rest_is_approved
            || may_read(question, &self.given)
            || may_read_pages && only_reads_a_page(question)
    }

    /// Settles waiting questions that need nobody, until one does.
    pub fn next_question(&mut self, rules: &Rules) -> Told {
        // Nobody asked for it just now, so not even "Always yes" counts.
        let mode = match self.planned {
            Some(_) => Mode::Away,
            None => rules.mode,
        };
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
                Decision::Allow => self.allow(question, rules),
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
    pub fn allow(&mut self, question: Question, rules: &Rules) {
        if question.lacks_backup {
            if rules.mode == Mode::AlwaysYes {
                self.remark = Some(format!("{} Undo cannot bring it back.", question.note));
            }
            return self.tell_ai(|ai| ai.allow(&question));
        }
        let mut touched = undo::touched_by(&question.tool, &question.input, &chat_folder());
        self.undo.ran_a_command |= touched.by_command;
        self.undo.leave_out_kept(&mut touched);
        let Some(store) = rules.copies.clone().filter(|_| !touched.is_nothing()) else {
            return self.tell_ai(|ai| ai.allow(&question));
        };
        let (number, events) = (self.number, rules.events.clone());
        let copying = Arc::new(Copying::new());
        self.copying.push((copying.clone(), question));
        std::thread::spawn(move || {
            let kept = Kept::copy(touched, &store, &copying);
            if !copying.is_given_up() {
                let _ = events.send(Event::Kept(number, Box::new((copying, kept))));
            }
        });
    }

    /// Without a copy of everything, the user is asked once more.
    pub fn was_kept(&mut self, (copying, kept): (Arc<Copying>, Kept), rules: &Rules) -> Told {
        let is_this = |(one, _): &(Arc<Copying>, Question)| Arc::ptr_eq(one, &copying);
        let Some(at) = self.copying.iter().position(is_this) else {
            return Told::Nothing;
        };
        let (_, mut question) = self.copying.remove(at);
        let lacks = kept.lacks();
        self.undo.add(kept);
        let Some(lacks) = lacks else {
            self.tell_ai(|ai| ai.allow(&question));
            return Told::Nothing;
        };
        question.title = "Do it without a backup?".into();
        question.note = lacks;
        question.lacks_backup = true;
        self.waiting.push_front(question);
        self.next_question(rules)
    }

    /// How many bytes are being copied, if that takes a while.
    pub fn backing_up(&self) -> Option<u64> {
        let sizes = self.copying.iter().map(|(copying, _)| copying);
        sizes
            .filter_map(|copying| copying.size_to_tell())
            .reduce(|one, other| one + other)
    }

    fn give_up_copying(&mut self) -> Vec<Question> {
        let given_up = self.copying.drain(..).map(|(copying, question)| {
            copying.give_up();
            question
        });
        given_up.collect()
    }

    pub fn stop_working(&mut self) {
        for question in self.give_up_copying() {
            self.tell_ai(|ai| ai.refuse_because(&question, "The user stopped this."));
        }
        self.tell_ai(|ai| ai.stop_working());
    }

    /// The user moves on, so the last changes can no longer be taken back.
    pub fn delete_backup(&mut self) {
        let old = std::mem::take(&mut self.undo);
        if old.has_changes() {
            // Large files take a while to delete.
            std::thread::spawn(move || drop(old));
        }
    }

    pub fn give_up(&mut self, why: String) {
        self.ai = None;
        self.turns = 0;
        self.finish(Some(why));
    }

    fn finish(&mut self, error: Option<String>) {
        self.waiting.clear();
        self.give_up_copying();
        if !matches!(self.phase, Phase::Listening | Phase::Hearing) {
            self.phase = Phase::Idle;
        }
        self.status.clear();
        self.undo.settle();
        let was_stopped = std::mem::take(&mut self.stopped);
        self.end = Some(match &error {
            _ if was_stopped => End::Stopped,
            Some(_) => End::Failed,
            None => End::Answered(Instant::now()),
        });
        self.problem = if was_stopped {
            Some("Stopped.".into())
        } else {
            error
        };
        if self.problem.is_none() && self.answer.trim().is_empty() {
            self.answer = "Done.".into();
        }
        if let Some(chat) = &self.chat {
            if self.planned.is_none() {
                chats::keep_open(&chat_folder(), chat);
            }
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
    use serde_json::json;
    use smithay_client_toolkit::reexports::calloop::channel::channel;

    fn working() -> Job {
        let mut job = Job::new(1);
        job.asked = "Something slow".into();
        job.turns = 1;
        job.start_working("Thinking");
        job
    }

    fn asking_me() -> Rules {
        Rules {
            mode: Mode::AskMe,
            copies: None,
            events: channel().0,
        }
    }

    fn choice(id: &str) -> Question {
        Question {
            id: id.into(),
            asks: vec![Ask::default()],
            ..Question::default()
        }
    }

    /// Writes down what it is told.
    struct Listener(Rc<std::cell::RefCell<Vec<String>>>);

    impl Listener {
        fn hears(&self, what: &str) -> std::io::Result<()> {
            self.0.borrow_mut().push(what.into());
            Ok(())
        }
    }

    impl RunningAi for Listener {
        fn number(&self) -> u64 {
            1
        }
        fn ai(&self) -> crate::ai::Ai {
            crate::ai::Ai::Claude
        }
        fn say(&mut self, _: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn stop_working(&mut self) -> std::io::Result<()> {
            self.hears("stop")
        }
        fn allow(&mut self, _: &Question) -> std::io::Result<()> {
            self.hears("yes")
        }
        fn refuse(&mut self, _: &Question, _: Option<&str>) -> std::io::Result<()> {
            self.hears("no")
        }
        fn refuse_because(&mut self, _: &Question, _: &str) -> std::io::Result<()> {
            self.hears("no")
        }
        fn answer_all(&mut self, _: &Question, _: &[String]) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// An AI that wants to change a file of the user, and what it was told since.
    fn about_to_change_a_file(
        name: &str,
    ) -> (Job, Question, Rc<std::cell::RefCell<Vec<String>>>, Rules) {
        let folder = std::env::temp_dir().join(format!("bendy-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.canonicalize().unwrap().join("a.txt");
        std::fs::write(&file, "one").unwrap();
        let question = Question {
            id: "a".into(),
            tool: "Edit".into(),
            input: serde_json::json!({"file_path": file}),
            ..Question::default()
        };
        let (mut job, heard) = (working(), Rc::default());
        job.ai = Some(Box::new(Listener(Rc::clone(&heard))));
        let rules = Rules {
            copies: Some(folder.join("copies")),
            ..asking_me()
        };
        (job, question, heard, rules)
    }

    fn remove_changed_file(question: &Question) {
        let file = PathBuf::from(question.input["file_path"].as_str().unwrap());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn files_are_copied_before_the_yes_if_the_user_wants_that() {
        let (mut job, question, heard, mut rules) = about_to_change_a_file("job-copies");
        job.allow(question.clone(), &rules);
        assert!(heard.borrow().is_empty());
        let copying = job.copying[0].0.clone();
        let touched = undo::touched_by("Edit", &question.input, &chat_folder());
        let kept = Kept::copy(touched, rules.copies.as_ref().unwrap(), &copying);
        job.was_kept((copying, kept), &rules);
        assert_eq!(*heard.borrow(), ["yes"]);
        (rules.copies, job.undo) = (None, Undo::default());
        job.allow(question.clone(), &rules);
        assert!(job.copying.is_empty());
        assert_eq!(*heard.borrow(), ["yes", "yes"]);
        remove_changed_file(&question);
    }

    #[test]
    fn without_a_backup_the_user_is_asked_once_more() {
        use std::os::unix::fs::PermissionsExt;
        let (mut job, question, heard, mut rules) = about_to_change_a_file("job-no-backup");
        let file = question.input["file_path"].as_str().unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
        for (mode, told, answers) in [
            (Mode::AskMe, Told::Asks, 0),
            (Mode::AlwaysYes, Told::Nothing, 1),
        ] {
            rules.mode = mode;
            job.allow(question.clone(), &rules);
            let copying = job.copying[0].0.clone();
            let touched = undo::touched_by("Edit", &question.input, &chat_folder());
            let kept = Kept::copy(touched, rules.copies.as_ref().unwrap(), &copying);
            assert_eq!(job.was_kept((copying, kept), &rules), told);
            assert_eq!(heard.borrow().len(), answers);
            if let Phase::Asking(asking) = std::mem::take(&mut job.phase) {
                assert!(asking.question.note.contains("could not back up"));
                job.allow(asking.question, &rules);
                assert_eq!(heard.borrow_mut().drain(..).count(), 1);
                assert!(job.copying.is_empty() && job.remark.is_none());
                job.start_working("Thinking");
            }
        }
        assert!(job.remark.unwrap().contains("Undo cannot"));
        remove_changed_file(&question);
    }

    #[test]
    fn stopping_during_a_copy_never_says_yes() {
        let (mut job, question, heard, rules) = about_to_change_a_file("job-stop");
        job.allow(question.clone(), &rules);
        let copying = job.copying[0].0.clone();
        job.stop_working();
        assert!(copying.is_given_up() && job.backing_up().is_none());
        let kept = Kept::copy(undo::Touched::default(), &chat_folder(), &copying);
        job.was_kept((copying, kept), &rules);
        assert_eq!(*heard.borrow(), ["no", "stop"]);
        remove_changed_file(&question);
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
        let rules = asking_me();
        let mut job = working();
        assert_eq!(job.hear(Reply::Asks(choice("a")), &rules), Told::Asks);
        assert_eq!(job.hear(Reply::Asks(choice("b")), &rules), Told::Nothing);
        assert_eq!(job.asking().unwrap().question.id, "a");
        job.hear(Reply::NoLongerAsks("a".into()), &rules);
        assert_eq!(job.next_question(&rules), Told::Asks);
        assert_eq!(job.asking().unwrap().question.id, "b");
    }

    #[test]
    fn questions_wait_while_the_user_talks() {
        let rules = asking_me();
        let mut job = working();
        job.phase = Phase::Listening;
        assert_eq!(job.hear(Reply::Asks(choice("a")), &rules), Told::Nothing);
        job.back_from_listening();
        assert_eq!(job.next_question(&rules), Told::Asks);
    }

    #[test]
    fn only_what_was_asked_aloud_is_answered_aloud() {
        let finished = |asked_aloud: bool, stopped: bool, error: Option<&str>| {
            let mut job = working();
            (job.asked_aloud, job.stopped, job.answer) = (asked_aloud, stopped, "42".into());
            let error = error.map(str::to_owned);
            job.hear(Reply::Finished { error }, &asking_me());
            job.spoken_answer().map(str::to_owned)
        };
        assert_eq!(finished(true, false, None).as_deref(), Some("42"));
        assert_eq!(finished(true, false, Some("No.")).as_deref(), Some("No."));
        assert_eq!(finished(true, true, None), None);
        assert_eq!(finished(false, false, None), None);
    }

    #[test]
    fn finishes_only_after_the_last_turn() {
        let rules = asking_me();
        let mut job = working();
        job.turns = 2;
        assert_eq!(
            job.hear(Reply::Finished { error: None }, &rules),
            Told::Nothing
        );
        job.hear(Reply::Words("42".into()), &rules);
        assert_eq!(
            job.hear(Reply::Finished { error: None }, &rules),
            Told::Finished
        );
        assert!(job.is_idle() && !job.is_busy() && job.answer == "42");
    }

    #[test]
    fn a_planned_job_keeps_to_what_was_settled_even_with_always_yes() {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        let to_do = folder.join(format!("bendy-to-do-{}", std::process::id()));
        std::fs::write(&to_do, "- rest").unwrap();
        let due = Due {
            number: 1,
            kind: Kind::Job(crate::plans::Access {
                chrome: true,
                files: vec![to_do.clone()],
            }),
            words: "My day".into(),
            time: "today at 08:00".into(),
            repeat: None,
            was_missed: false,
        };
        let always_yes = Rules {
            mode: Mode::AlwaysYes,
            ..asking_me()
        };
        let heard = Rc::default();
        let mut job = Job::planned(1, &due);
        job.ai = Some(Box::new(Listener(Rc::clone(&heard))));
        job.turns = 1;
        job.start_working("Thinking");
        let chrome = |tool: &str| format!("mcp__claude-in-chrome__{tool}");
        for (tool, input) in [
            (chrome("navigate"), json!({"url": "https://example.com"})),
            (chrome("computer"), json!({"action": "left_click"})),
            ("Read".into(), json!({"file_path": to_do})),
            ("Read".into(), json!({"file_path": "/etc/hostname"})),
            ("Bash".into(), json!({"command": "rm x"})),
            ("Write".into(), json!({"file_path": to_do, "content": ""})),
        ] {
            let question = crate::claude::question(&tool, &tool, &input);
            assert_eq!(job.hear(Reply::Asks(question), &always_yes), Told::Nothing);
        }
        std::fs::remove_file(&to_do).unwrap();
        let heard = heard.borrow();
        let allowed: Vec<bool> = heard.iter().map(|what| *what == "yes").collect();
        assert_eq!(
            allowed,
            [true, false, true, false, false, false],
            "{heard:?}"
        );
    }
}
