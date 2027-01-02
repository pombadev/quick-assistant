//! Shows reminders and starts planned jobs when their time has come.
use crate::ai::Ai;
use crate::job::Job;
use crate::plans::{Due, Kind};
use crate::{App, MOST_AT_ONCE, MOST_LISTED};
use jiff::{Timestamp, ZonedDateTime};
use std::sync::mpsc;
use std::time::Duration;

/// A job that nobody is watching ends after this.
const LONGEST_PLANNED: Duration = Duration::from_secs(15 * 60);
/// At login the network needs a moment, and a job that was missed would start before it is there.
const SETTLING_IN: Duration = Duration::from_secs(30);

impl App {
    pub fn plan(&mut self, kind: Kind, text: &str, reply: &mpsc::Sender<String>) {
        let done = self.plans.add(kind, text, &ZonedDateTime::now());
        let _ = reply.send(done.unwrap_or_else(|problem| problem));
    }

    pub fn do_what_is_due(&mut self) {
        if !self.plans.has_due(Timestamp::now()) {
            return;
        }
        let now = ZonedDateTime::now();
        let mut reminders = vec![];
        loop {
            let running = self.every_job().filter(|job| job.is_busy()).count();
            let jobs_may_start = running < MOST_AT_ONCE && self.started.elapsed() > SETTLING_IN;
            let Some(due) = self.plans.take_due(&now, jobs_may_start) else {
                break;
            };
            self.jobs_started += 1;
            // What came last time and was never looked at is old news.
            self.parked.retain(|job| {
                let is_same = job.planned.as_ref().map(|plan| plan.plan) == Some(due.number);
                !is_same || job.is_busy() || !job.unseen
            });
            if due.kind == Kind::Reminder {
                self.park(Job::reminder(self.jobs_started, &due));
                reminders.push(format!("Reminder: {}", due.words));
            } else {
                self.start_planned(&due, &now);
            }
        }
        if reminders.is_empty() {
            return;
        }
        self.card_changed = true;
        // The user set these themselves, so they come up even while away.
        if !self.is_in_use() {
            self.show_news();
        }
        self.speak(&reminders.join("\n"));
    }

    /// Runs beside whatever is in the box.
    pub fn start_planned(&mut self, due: &Due, now: &ZonedDateTime) {
        let mut job = Job::planned(self.jobs_started, due);
        let needs_chrome = matches!(&due.kind, Kind::Job(access) if access.chrome);
        let ai = if needs_chrome {
            Ai::Claude
        } else {
            self.settings.ai
        };
        let message = format!(
            "[The user set this up earlier, for {}. It is now {}. Nobody is there to answer questions. \
            Do it and give the result, without saying how you were started.]\n\n{}",
            due.repeat.as_ref().unwrap_or(&due.time),
            now.strftime("%A %Y-%m-%d %H:%M"),
            due.words
        );
        let number = job.number;
        match self.new_ai(ai, None, true) {
            Ok(ai) => {
                job.ai = Some(ai);
                job.turns = 1;
                job.start_working("Thinking");
                job.tell_ai(|ai| ai.say(&message));
                job.sent = message;
                self.park(job);
            }
            Err(problem) => {
                job.give_up(problem);
                self.park(job);
                self.finished(number);
            }
        }
        self.card_changed = true;
    }

    pub fn end_what_takes_too_long(&mut self) {
        let takes_too_long = |job: &&mut Job| {
            let planned = job.planned.as_ref().filter(|_| job.is_busy());
            planned.is_some_and(|plan| plan.since.elapsed() > LONGEST_PLANNED)
        };
        let Some(job) = self.every_job().find(takes_too_long) else {
            return;
        };
        let minutes = LONGEST_PLANNED.as_secs() / 60;
        job.give_up(format!(
            "This was not done after {minutes} minutes, so I stopped it."
        ));
        let number = job.number;
        self.finished(number);
    }

    /// The user closed the note about what is done.
    pub fn news_was_seen(&mut self) {
        for job in self.every_job() {
            job.waits_for_user &= job.is_reminder();
        }
        self.forget_reminders(MOST_LISTED);
    }

    /// The latest ones, because a note does not show more.
    pub fn forget_reminders(&mut self, most: usize) {
        let shown = self.finished_unseen().into_iter().take(most);
        let seen: Vec<(u64, u64)> = shown
            .filter_map(|job| {
                let plan = job.planned.as_ref().filter(|plan| plan.is_reminder)?;
                Some((job.number, plan.plan))
            })
            .collect();
        for (number, plan) in seen {
            self.parked.retain(|job| job.number != number);
            self.plans.was_seen(plan);
        }
    }
}
