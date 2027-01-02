//! Talking back and forth: he reads each answer aloud while it is being written, then listens again by himself.
use crate::job::{Phase, Told};
use crate::mode::Mode;
use crate::settings::Aloud;
use crate::speech::{self, Speech};
use crate::{App, voice};
use std::time::{Duration, Instant};

/// Then he stops listening, so that the microphone does not stay open for nobody.
const SILENCE_ENDS_IT: Duration = Duration::from_secs(60);

pub struct Conversation {
    last_word: Instant,
    /// What he was saying when the user interrupted him.
    was_saying: String,
    /// What he said before he was done the last time.
    said_last: String,
    /// His voice got past the filter, so nobody can talk over him any more.
    heard_himself: u32,
}

impl App {
    pub fn is_conversation(&self) -> bool {
        self.conversation.is_some()
    }

    pub fn is_speaking(&self) -> bool {
        self.speech.is_some()
    }

    pub fn is_hearing(&self) -> bool {
        matches!(
            self.job.phase,
            Phase::Listening | Phase::Hearing | Phase::HearingReply(_)
        )
    }

    /// The user said something by voice. From now on it goes back and forth, if they called him by his name
    /// or always want that.
    pub fn begin_conversation(&mut self) {
        let wanted = (self.was_called || self.settings.aloud == Aloud::KeepTalking)
            && self.mode != Mode::Away;
        if self.is_conversation() || !wanted || self.terminal.is_some() {
            return;
        }
        self.conversation = Some(Conversation {
            last_word: Instant::now(),
            was_saying: String::new(),
            said_last: String::new(),
            heard_himself: 0,
        });
        self.ears.converse(true);
    }

    pub fn end_conversation(&mut self) {
        if self.conversation.take().is_none() {
            return;
        }
        self.stop_hearing();
        self.ears.converse(false);
        self.hush();
        self.card_changed = true;
    }

    /// Something else takes the place of talking.
    pub fn stop_talking_and_hearing(&mut self) {
        self.end_conversation();
        self.stop_hearing();
        self.hush();
    }

    pub fn stop_hearing(&mut self) {
        if self.is_hearing() {
            self.ears.cancel();
            self.job.back_from_listening();
        }
    }

    /// He says nothing more of this answer.
    pub fn hush(&mut self) {
        self.is_hushed = true;
        self.speech = None;
        self.ears.he_speaks(false);
    }

    // ---- he speaks

    fn start_speech(&mut self) -> bool {
        if self.speech.is_none() {
            self.speeches_started += 1;
            let (number, events) = (self.speeches_started, self.events.clone());
            self.speech = Speech::start(self.settings.voice, number, events);
            let can_be_interrupted = self
                .conversation
                .as_ref()
                .is_some_and(|conversation| conversation.heard_himself < 2);
            self.ears
                .he_speaks(can_be_interrupted && self.speech.is_some());
        }
        self.speech.is_some()
    }

    pub fn may_speak(&self) -> bool {
        self.settings.speaks() || self.is_conversation()
    }

    pub fn speak(&mut self, words: &str) {
        if self.may_speak() {
            self.say(words);
        }
    }

    /// Not while the user talks: the microphone would hear him.
    pub fn say(&mut self, words: &str) {
        if self.is_hearing() || !speech::has_something(words, true) {
            return;
        }
        let is_in_the_middle = self.speech.as_ref().is_some_and(Speech::goes_on);
        if !is_in_the_middle {
            self.speech = None;
        }
        if self.start_speech()
            && let Some(speech) = &mut self.speech
        {
            speech.say(words);
            if !is_in_the_middle {
                speech.end();
            }
        }
    }

    /// Says what is new in the answer in the box.
    pub fn read_answer(&mut self, is_whole: bool) {
        let is_wanted = self.job.asked_aloud && self.may_speak() && self.mode != Mode::Away;
        // With more turns, these are the last words of an answer that the user did not wait for.
        let is_current = self.job.turns <= 1 && !self.job.answer_is_old();
        if !is_wanted || !is_current || self.is_hushed || self.is_hearing() {
            return;
        }
        let answer = self.job.answer.clone();
        if speech::has_something(&answer, is_whole)
            && self.start_speech()
            && let Some(speech) = &mut self.speech
        {
            speech.follow(&answer, is_whole);
        }
    }

    /// The answer in the box is complete.
    pub fn end_answer(&mut self) {
        self.read_answer(true);
        match &mut self.speech {
            Some(speech) => speech.end(),
            None => self.listen_on(),
        }
    }

    /// The AI waits for the user, so he asks them, and listens for the reply.
    pub fn ask_aloud(&mut self, told: &Told) {
        if *told != Told::Asks || !self.is_conversation() {
            return;
        }
        let Some(asking) = self.job.asking() else {
            return;
        };
        let words = asking.aloud();
        self.is_hushed = false;
        if self.start_speech()
            && let Some(speech) = &mut self.speech
        {
            speech.say(&words);
            speech.end();
        } else {
            self.listen_on();
        }
    }

    pub fn said_all(&mut self, number: u64) {
        if self.speech.as_ref().is_none_or(|one| one.number != number) {
            return;
        }
        let said = self.speech.take().map(|speech| speech.said_lately());
        self.ears.he_speaks(false);
        self.card_changed = true;
        if let Some(conversation) = &mut self.conversation {
            conversation.last_word = Instant::now();
            conversation.said_last = said.unwrap_or_default();
        }
        self.listen_on();
    }

    // ---- the user speaks

    /// It is the user's turn. Does nothing while the AI works, and ends it all when nobody has talked for long.
    pub fn listen_on(&mut self) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        let left = SILENCE_ENDS_IT.saturating_sub(conversation.last_word.elapsed());
        let is_busy = matches!(self.job.phase, Phase::Working) || self.is_speaking();
        if is_busy || self.is_hearing() {
            return;
        }
        let is_possible = self.is_in_use()
            && self.terminal.is_none()
            && self.undoing.is_none()
            && self.welcome.is_none()
            && !self.has_settings_open()
            && self.mode != Mode::Away;
        if !is_possible || left.is_zero() {
            return self.end_conversation();
        }
        self.begin_hearing(true);
        self.ears.listen_on(left);
    }

    pub fn begin_hearing(&mut self, hands_free: bool) {
        (self.hands_free, self.talk_began) = (hands_free, Instant::now());
        self.job.phase = match std::mem::take(&mut self.job.phase) {
            Phase::Asking(question) | Phase::HearingReply(question) => {
                Phase::HearingReply(question)
            }
            _ => Phase::Listening,
        };
        self.card.forget_loudness();
        self.card_changed = true;
    }

    /// The microphone hears these words while he speaks. If they are not his own, the user talks over him, and
    /// what they say is being recorded already.
    pub fn talks_over_him(&mut self, check: u64, words: &str) {
        let Some(conversation) = &mut self.conversation else {
            return self.ears.talks_over_him(check, false);
        };
        let said = match &self.speech {
            Some(speech) => speech.said_lately(),
            None => conversation.said_last.clone(),
        };
        let is_user = !voice::is_his(words, &said, &self.settings.assistant);
        self.ears.talks_over_him(check, is_user);
        if is_user {
            self.was_interrupted();
        }
    }

    pub fn was_interrupted(&mut self) {
        let Some(conversation) = &mut self.conversation else {
            return;
        };
        conversation.was_saying = match &self.speech {
            Some(speech) => speech.said_lately(),
            None => conversation.said_last.clone(),
        };
        conversation.last_word = Instant::now();
        if self.is_speaking() {
            self.hush();
            self.begin_hearing(true);
        }
    }

    /// The stop button does the same as talking over him.
    fn interrupt(&mut self) {
        if !self.is_speaking() {
            return;
        }
        self.hush();
        if let Some(conversation) = &mut self.conversation {
            conversation.last_word = Instant::now();
            self.begin_hearing(true);
            self.ears.listen_on(SILENCE_ENDS_IT);
        }
    }

    /// The one button that ends whatever goes on.
    pub fn stop(&mut self) {
        let is_working = matches!(self.job.phase, Phase::Working);
        match (self.is_hearing(), self.is_speaking()) {
            (true, _) if self.is_conversation() => self.end_conversation(),
            (true, _) => self.stop_hearing(),
            (_, true) if self.is_conversation() => self.interrupt(),
            (_, is_speaking) => {
                if is_speaking {
                    self.hush();
                }
                if is_working {
                    self.stop_work();
                }
            }
        }
        self.card_changed = true;
    }

    /// The microphone in the box does the same as tapping the keys for talking.
    pub fn talk(&mut self) {
        self.listen();
        if self.is_hearing() && !self.hands_free {
            self.hands_free = true;
            self.ears.wait_for_quiet();
        }
    }

    /// When the user talks over him, his own words may come first.
    pub fn only_the_users(&self, words: String) -> String {
        match &self.conversation {
            Some(conversation) if !conversation.was_saying.is_empty() => {
                voice::without_his(&words, &conversation.was_saying, &self.settings.assistant)
                    .to_owned()
            }
            _ => words,
        }
    }

    /// True if these words need nothing else: nobody spoke, or the user only steered the conversation.
    pub fn is_about_conversation(&mut self, words: Option<&str>) -> bool {
        let Some(conversation) = &mut self.conversation else {
            return false;
        };
        let Some(words) = words else {
            self.job.back_from_listening();
            self.listen_on();
            return true;
        };
        let was_saying = std::mem::take(&mut conversation.was_saying);
        if !was_saying.is_empty() && voice::is_his(words, &was_saying, &self.settings.assistant) {
            conversation.heard_himself += 1;
            if conversation.heard_himself == 2 {
                eprintln!("He heard himself again, so only the button interrupts him now.");
            }
            self.job.back_from_listening();
            self.listen_on();
            return true;
        }
        // Noise is often written down as a small word, and must not keep the microphone open for ever.
        if voice::needs_no_answer(words) {
            self.job.back_from_listening();
            self.listen_on();
            return true;
        }
        conversation.last_word = Instant::now();
        self.is_hushed = false;
        if voice::ends_talk(words, &self.settings.assistant) {
            self.end_conversation();
        } else if voice::hushes(words) && !matches!(self.job.phase, Phase::HearingReply(_)) {
            self.job.back_from_listening();
            self.is_hushed = true;
            if self.job.is_busy() {
                self.stop_work();
            }
            self.listen_on();
        } else {
            return false;
        }
        true
    }

    /// Clicking or typing a reply takes the place of saying it.
    pub fn reply_by_hand(&mut self) {
        self.stop_hearing();
    }
}
