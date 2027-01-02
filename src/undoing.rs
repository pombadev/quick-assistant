//! Takes the changes of the last request back, or makes them again, after the user has seen what that means.
use crate::card::{Button, Content, Press};
use crate::changes::Line;
use crate::undo::{self, Undo};
use crate::{App, Event, voice};
use std::time::Instant;

impl App {
    pub fn ask_to_undo(&mut self) {
        self.shown_since = Instant::now();
        self.card.forget_detail();
        if self.job.undo.has_changes() {
            self.undoing = Some(self.job.undo.plan());
        } else {
            self.job.problem = Some("There is nothing I can undo.".into());
        }
    }

    /// Large files take a while, so this goes on in the background.
    pub fn do_undo(&mut self) {
        self.undoing = None;
        if !self.job.undo.has_changes() {
            return;
        }
        let mut undo = std::mem::take(&mut self.job.undo);
        self.job.is_undoing = true;
        let (number, events) = (self.job.number, self.events.clone());
        std::thread::spawn(move || {
            let failed = undo.swap();
            let _ = events.send(Event::Undone(number, Box::new((undo, failed))));
        });
    }

    pub fn undone(&mut self, number: u64, (undo, failed): (Undo, Vec<String>)) {
        let is_open = self.open;
        let is_in_box = self.job.number == number;
        let Some(job) = self.every_job().find(|job| job.number == number) else {
            return;
        };
        let (said, for_ai) = if undo.are_undone() {
            (
                "Done. It is back to how it was.",
                "The user undid the file changes of your last request.",
            )
        } else {
            (
                "Done. The changes are made again.",
                "The user undid your file changes, then made them again.",
            )
        };
        job.problem = Some(match failed.as_slice() {
            [] => said.to_owned(),
            names => format!(
                "I could not do this for {}. The rest is done.",
                names.join(", ")
            ),
        });
        job.was_undone = Some(for_ai);
        job.is_undoing = false;
        job.undo = undo;
        if !is_open {
            job.delete_backup();
        }
        if is_in_box && let Some(words) = self.held_words.take() {
            self.submit(&words);
        }
    }

    /// Words that answer the undo question, or ask for it. False if they mean something else.
    pub fn is_about_undo(&mut self, words: &str) -> bool {
        match (self.undoing.is_some(), voice::yes_or_no(words)) {
            (true, Some(true)) => self.do_undo(),
            (true, Some(false)) => self.undoing = None,
            (true, None) => {
                self.undoing = None;
                return false;
            }
            (false, _)
                if undo::is_asked_for(words) && self.job.is_idle() && self.terminal.is_none() =>
            {
                self.ask_to_undo()
            }
            _ => return false,
        }
        true
    }

    pub fn undo_content(&self, plan: &[Line]) -> Content {
        let missed = "Commands ran as well. I kept only the files they named, so something else may stay changed.";
        let (headline, yes) = if self.job.undo.are_undone() {
            ("Make these changes again?", "Redo")
        } else {
            ("Undo these changes?", "Undo")
        };
        Content {
            headline: headline.into(),
            detail: plan.to_vec(),
            note: if self.job.undo.may_miss_some() {
                missed.into()
            } else {
                String::new()
            },
            buttons: vec![
                Button {
                    main: true,
                    ..Button::new(yes, Press::Undo)
                },
                Button::new("Cancel", Press::KeepChanges),
            ],
            typing: true,
            wants_yes: true,
            ..Content::default()
        }
    }
}
