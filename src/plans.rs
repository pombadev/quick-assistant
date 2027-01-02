//! Reminders, and jobs that start by themselves at a set time. They are kept in a file, so they survive a restart.
use crate::chats::write_private;
use jiff::civil::{Date, Time, Weekday};
use jiff::{Span, Timestamp, ZonedDateTime};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE: &str = "plans.json";
const MOST_PLANS: usize = 50;
/// Each run uses the subscription while nobody is looking.
const MOST_JOBS: usize = 10;
/// A job that comes back every day or week is left out if it is later than this, and waits for its next time.
const LATEST_REPEAT: Duration = Duration::from_secs(12 * 60 * 60);
/// The clock is looked at every minute, so anything later than this was missed.
const MISSED_AFTER: Duration = Duration::from_secs(2 * 60);

const WEEK: [(Weekday, &str); 7] = [
    (Weekday::Monday, "monday"),
    (Weekday::Tuesday, "tuesday"),
    (Weekday::Wednesday, "wednesday"),
    (Weekday::Thursday, "thursday"),
    (Weekday::Friday, "friday"),
    (Weekday::Saturday, "saturday"),
    (Weekday::Sunday, "sunday"),
];
const HOW_TO_SAY_WHEN: &str = "Start with the time, in one of these ways: \"in 20 minutes\", \"17:00\", \
\"tomorrow 09:00\", \"friday 09:00\", \"2027-03-31 09:00\", \"every day 08:00\", \"every weekday 08:00\", \
\"every monday,thursday 08:00\".";

/// What a job may look at without asking, settled when it was set up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Access {
    pub chrome: bool,
    pub files: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Reminder,
    Job(Access),
}

#[derive(Clone, Debug, PartialEq)]
struct Repeat {
    days: Vec<Weekday>,
    at: Time,
}

#[derive(Clone, Debug, PartialEq)]
struct Plan {
    number: u64,
    kind: Kind,
    words: String,
    next: Timestamp,
    repeat: Option<Repeat>,
    /// A reminder that was shown, but not seen yet. The file does not say so: after a restart it is shown again.
    is_shown: bool,
    /// When a reminder that comes back was shown last, until it is seen.
    unseen: Option<Timestamp>,
    /// That was before a restart, so it is shown once more.
    comes_again: bool,
}

/// Something whose time has come.
#[derive(Debug, PartialEq)]
pub struct Due {
    pub number: u64,
    pub kind: Kind,
    pub words: String,
    /// "today at 17:00"
    pub time: String,
    /// "every weekday at 08:00", if it comes back.
    pub repeat: Option<String>,
    pub was_missed: bool,
}

pub struct Plans {
    file: PathBuf,
    plans: Vec<Plan>,
    /// Never given out twice while running, because an answer in the box may still belong to an old one.
    last_number: u64,
}

impl Plans {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let saved = serde_json::from_str::<Vec<Value>>(&text);
        if saved.is_err() && !text.is_empty() {
            let aside = file.with_extension("unreadable");
            eprintln!(
                "Could not read the reminders. They are now in {}",
                aside.display()
            );
            let _ = std::fs::rename(&file, aside);
        }
        let saved = saved.unwrap_or_default();
        let plans: Vec<Plan> = saved.iter().filter_map(Plan::read).collect();
        Self {
            file,
            last_number: plans.iter().map(|plan| plan.number).max().unwrap_or(0),
            plans,
        }
    }

    fn save(&self) -> Result<(), String> {
        let plans: Vec<Value> = self.plans.iter().map(Plan::as_json).collect();
        let folder = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)
            .and_then(|()| write_private(&self.file, &format!("{:#}\n", Value::from(plans))))
            .map_err(|error| format!("Could not save the reminders: {error}"))
    }

    fn save_or_complain(&self) {
        if let Err(problem) = self.save() {
            eprintln!("{problem}");
        }
    }

    /// `text` is the time and then the words. The answer says when that will be.
    pub fn add(&mut self, kind: Kind, text: &str, now: &ZonedDateTime) -> Result<String, String> {
        let (next, repeat, words) = read_when(text.trim(), now)?;
        if words.is_empty() {
            return Err("Say what it is about, after the time.".into());
        }
        let is_job = |plan: &&Plan| plan.kind != Kind::Reminder;
        let jobs = self.plans.iter().filter(is_job).count();
        if self.plans.len() >= MOST_PLANS || (kind != Kind::Reminder && jobs >= MOST_JOBS) {
            return Err(format!(
                "There is no room for more: at most {MOST_PLANS}, and {MOST_JOBS} of them jobs. Cancel something first."
            ));
        }
        if let Kind::Job(access) = &kind
            && let Some(file) = access
                .files
                .iter()
                .find(|file| !file.is_absolute() || !file.exists())
        {
            return Err(format!(
                "There is no {}. Give the full path of a file or folder.",
                file.display()
            ));
        }
        let plan = Plan {
            number: self.last_number + 1,
            kind,
            words: words.to_owned(),
            next,
            repeat,
            is_shown: false,
            unseen: None,
            comes_again: false,
        };
        let answer = format!("Set. {}", plan.in_words(now));
        self.plans.push(plan);
        if let Err(problem) = self.save() {
            self.plans.pop();
            return Err(problem);
        }
        self.last_number += 1;
        Ok(answer)
    }

    pub fn list(&self, now: &ZonedDateTime) -> String {
        let mut plans: Vec<&Plan> = self.plans.iter().filter(|plan| !plan.is_shown).collect();
        plans.sort_by_key(|plan| plan.next);
        let plans: Vec<String> = plans.iter().map(|plan| plan.in_words(now)).collect();
        let plans = if plans.is_empty() {
            "Nothing is set.".to_owned()
        } else {
            plans.join("\n")
        };
        format!("It is now {}.\n{plans}", now.strftime("%A %Y-%m-%d %H:%M"))
    }

    /// `which` is the number from the list, or words that only one of them has.
    pub fn cancel(&mut self, which: &str, now: &ZonedDateTime) -> Result<String, String> {
        let which = which.trim().to_lowercase();
        let number: Option<u64> = which.trim_start_matches('#').parse().ok();
        let has_number = |plan: &&Plan| Some(plan.number) == number;
        let has_words =
            |plan: &&Plan| !which.is_empty() && plan.words.to_lowercase().contains(&which);
        let waiting = || self.plans.iter().filter(|plan| !plan.is_shown);
        let mut found: Vec<&Plan> = waiting().filter(has_number).collect();
        if found.is_empty() {
            found = waiting().filter(has_words).collect();
        }
        match found.as_slice() {
            [] => Err(format!("Nothing like that is set. {}", self.list(now))),
            [one] => {
                let (number, gone) = (one.number, one.in_words(now));
                self.plans.retain(|plan| plan.number != number);
                self.save()?;
                Ok(format!("Cancelled. {gone}"))
            }
            several => {
                let several: Vec<String> = several.iter().map(|plan| plan.in_words(now)).collect();
                Err(format!(
                    "Several are like that. Give the number of one:\n{}",
                    several.join("\n")
                ))
            }
        }
    }

    fn is_due(plan: &Plan, now: Timestamp) -> bool {
        plan.comes_again || !plan.is_shown && plan.next <= now
    }

    pub fn has_due(&self, now: Timestamp) -> bool {
        self.plans.iter().any(|plan| Self::is_due(plan, now))
    }

    /// How long nothing will come. What is already due and has to wait for something else does not count.
    pub fn next_in(&self, now: Timestamp) -> Option<Duration> {
        let coming = self.plans.iter().filter(|plan| plan.next > now);
        let next = coming.map(|plan| plan.next).min()?;
        Duration::try_from(now.duration_until(next)).ok()
    }

    /// One thing whose time has come. Jobs stay due as long as none `may_start`.
    pub fn take_due(&mut self, now: &ZonedDateTime, jobs_may_start: bool) -> Option<Due> {
        let moment = now.timestamp();
        loop {
            let may_come = |plan: &Plan| {
                Self::is_due(plan, moment) && (jobs_may_start || plan.kind == Kind::Reminder)
            };
            let at = self.plans.iter().position(may_come)?;
            let plan = self.plans[at].clone();
            // After days without the computer, only the last time counts.
            let last = plan
                .repeat
                .as_ref()
                .and_then(|repeat| repeat.last_before(now));
            let first = plan.unseen.unwrap_or(plan.next);
            let meant = last.map_or(first, |last| last.max(first));
            let late = Duration::try_from(meant.duration_until(moment)).unwrap_or_default();
            let next = plan
                .repeat
                .as_ref()
                .and_then(|repeat| repeat.next_after(now));
            match next {
                Some(next) => {
                    self.plans[at].next = next;
                    self.plans[at].comes_again = false;
                    self.plans[at].unseen = (plan.kind == Kind::Reminder).then_some(meant);
                }
                None if plan.kind == Kind::Reminder => self.plans[at].is_shown = true,
                None => {
                    self.plans.remove(at);
                }
            }
            self.save_or_complain();
            if next.is_some() && late > LATEST_REPEAT && plan.kind != Kind::Reminder {
                continue;
            }
            return Some(Due {
                number: plan.number,
                time: moment_in_words(meant, now),
                repeat: plan.repeat.as_ref().map(Repeat::in_words),
                was_missed: late > MISSED_AFTER,
                kind: plan.kind,
                words: plan.words,
            });
        }
    }

    /// The user saw this reminder, so it need not come again after a restart.
    pub fn was_seen(&mut self, number: u64) {
        let was_shown =
            |plan: &Plan| plan.number == number && (plan.is_shown || plan.unseen.is_some());
        let Some(at) = self.plans.iter().position(was_shown) else {
            return;
        };
        if self.plans[at].is_shown {
            self.plans.remove(at);
        } else {
            self.plans[at].unseen = None;
        }
        self.save_or_complain();
    }
}

impl Plan {
    fn read(saved: &Value) -> Option<Self> {
        let words = |value: &Value| value.as_str().map(str::to_owned);
        let access = &saved["job"];
        let kind = if access.is_object() {
            let files = access["files"].as_array()?.iter();
            Kind::Job(Access {
                chrome: access["chrome"] == true,
                files: files
                    .filter_map(|file| words(file).map(Into::into))
                    .collect(),
            })
        } else {
            Kind::Reminder
        };
        let repeat = match &saved["repeat"] {
            Value::Null => None,
            repeat => Some(Repeat {
                days: days(repeat["days"].as_str()?)?,
                at: time(repeat["at"].as_str()?)?,
            }),
        };
        let unseen: Option<Timestamp> = saved["unseen"].as_str().and_then(|at| at.parse().ok());
        Some(Self {
            number: saved["number"].as_u64()?,
            kind,
            words: words(&saved["words"])?,
            next: saved["next"].as_str()?.parse().ok()?,
            repeat,
            is_shown: false,
            comes_again: unseen.is_some(),
            unseen,
        })
    }

    fn as_json(&self) -> Value {
        let mut plan = json!({
            "number": self.number,
            "words": self.words,
            "next": self.next.to_string(),
        });
        if let Kind::Job(access) = &self.kind {
            let files: Vec<String> = access
                .files
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            plan["job"] = json!({"chrome": access.chrome, "files": files});
        }
        if let Some(unseen) = self.unseen {
            plan["unseen"] = json!(unseen.to_string());
        }
        if let Some(repeat) = &self.repeat {
            plan["repeat"] = json!({
                "days": repeat.names().join(","),
                "at": repeat.at.strftime("%H:%M").to_string(),
            });
        }
        plan
    }

    fn in_words(&self, now: &ZonedDateTime) -> String {
        let next = moment_in_words(self.next, now);
        let when = match &self.repeat {
            Some(repeat) => format!("{}, next {next}", repeat.in_words()),
            None => next,
        };
        let (kind, mut access) = match &self.kind {
            Kind::Reminder => ("Reminder", vec![]),
            Kind::Job(access) => {
                let files = access.files.iter().map(|file| file.display().to_string());
                let chrome = access.chrome.then(|| "pages in Chrome".to_owned());
                ("Job", chrome.into_iter().chain(files).collect())
            }
        };
        if !access.is_empty() {
            access = vec![format!(" (may read {})", access.join(", "))];
        }
        format!(
            "{kind} {}, {when}: {}{}",
            self.number,
            self.words,
            access.concat()
        )
    }
}

impl Repeat {
    fn next_after(&self, now: &ZonedDateTime) -> Option<Timestamp> {
        let mut date = now.date();
        // A whole week and a day, because today's time may have passed.
        for _ in 0..8 {
            if self.days.contains(&date.weekday())
                && let Some(next) = moment(date, self.at, now)
                && next > now.timestamp()
            {
                return Some(next);
            }
            date = date.tomorrow().ok()?;
        }
        None
    }

    fn last_before(&self, now: &ZonedDateTime) -> Option<Timestamp> {
        let mut date = now.date();
        for _ in 0..8 {
            if self.days.contains(&date.weekday())
                && let Some(last) = moment(date, self.at, now)
                && last <= now.timestamp()
            {
                return Some(last);
            }
            date = date.yesterday().ok()?;
        }
        None
    }

    fn names(&self) -> Vec<&'static str> {
        let is_in = |(day, _): &&(Weekday, &str)| self.days.contains(day);
        WEEK.iter().filter(is_in).map(|(_, name)| *name).collect()
    }

    fn in_words(&self) -> String {
        let days = match self.names().as_slice() {
            all if all.len() == 7 => "day".to_owned(),
            ["monday", "tuesday", "wednesday", "thursday", "friday"] => "weekday".to_owned(),
            some => some.join(", "),
        };
        format!("every {days} at {}", self.at.strftime("%H:%M"))
    }
}

fn moment(date: Date, at: Time, now: &ZonedDateTime) -> Option<Timestamp> {
    let there = date
        .to_datetime(at)
        .to_zoned_datetime(now.time_zone().clone());
    Some(there.ok()?.timestamp())
}

fn moment_in_words(moment: Timestamp, now: &ZonedDateTime) -> String {
    let there = ZonedDateTime::new(moment, now.time_zone().clone());
    let (date, today) = (there.date(), now.date());
    let day = if date == today {
        "today".to_owned()
    } else if Ok(date) == today.tomorrow().map_err(|_| ()) {
        "tomorrow".to_owned()
    } else if Ok(date) == today.yesterday().map_err(|_| ()) {
        "yesterday".to_owned()
    } else if date.year() == today.year() {
        there.strftime("%A %-d %B").to_string()
    } else {
        there.strftime("%A %-d %B %Y").to_string()
    };
    format!("{day} at {}", there.strftime("%H:%M"))
}

fn next_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_once(char::is_whitespace).unwrap_or((text, ""))
}

fn time(word: &str) -> Option<Time> {
    let (hour, minute) = word.split_once(':')?;
    Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

/// "day", "weekday", "weekend", or names of days with commas between them.
fn days(words: &str) -> Option<Vec<Weekday>> {
    let words = words.to_lowercase();
    let all = WEEK.map(|(day, _)| day);
    match words.as_str() {
        "day" => return Some(all.to_vec()),
        "weekday" => return Some(all[..5].to_vec()),
        "weekend" => return Some(all[5..].to_vec()),
        _ => {}
    }
    let day = |word: &str| {
        let is_it = |(_, name): &&(Weekday, &str)| *name == word || name[..3] == *word;
        WEEK.iter().find(is_it).map(|(day, _)| *day)
    };
    words.split(',').map(day).collect()
}

/// The time at the start of `text`, with "at" before it or not, and what comes after it.
fn read_time(text: &str) -> Option<(Time, &str)> {
    let (word, rest) = next_word(text);
    if word.eq_ignore_ascii_case("at") {
        let (word, rest) = next_word(rest);
        return Some((time(word)?, rest));
    }
    Some((time(word)?, rest))
}

/// "20 minutes", "1 hour 30 minutes" or "90s" at the start of `text`, and what comes after it.
fn read_length(mut text: &str) -> Option<(Span, &str)> {
    let mut length = None;
    loop {
        let (word, mut rest) = next_word(text);
        let end = word.find(|c: char| !c.is_ascii_digit());
        let (amount, mut unit) = word.split_at(end.unwrap_or(word.len()));
        if unit.is_empty() {
            (unit, rest) = next_word(rest);
        }
        let Ok(amount) = amount.parse::<u16>().map(i64::from) else {
            break;
        };
        let so_far: Span = length.unwrap_or_default();
        length = Some(match unit.to_lowercase().as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => so_far.seconds(amount),
            "m" | "min" | "mins" | "minute" | "minutes" => so_far.minutes(amount),
            "h" | "hour" | "hours" => so_far.hours(amount),
            "d" | "day" | "days" => so_far.days(amount),
            "w" | "week" | "weeks" => so_far.weeks(amount),
            _ => break,
        });
        text = rest;
    }
    Some((length?, text))
}

fn read_when<'a>(
    text: &'a str,
    now: &ZonedDateTime,
) -> Result<(Timestamp, Option<Repeat>, &'a str), String> {
    let unclear = || HOW_TO_SAY_WHEN.to_owned();
    let (first, rest) = next_word(text);
    let first = first.to_lowercase();
    let today = now.date();
    if first == "in" {
        let (length, words) = read_length(rest).ok_or_else(unclear)?;
        let then = now.checked_add(length).map_err(|_| unclear())?;
        return Ok((then.timestamp(), None, words.trim()));
    }
    if first == "every" {
        let (which, rest) = next_word(rest);
        let (at, words) = read_time(rest).ok_or_else(unclear)?;
        let days = days(which).ok_or_else(unclear)?;
        let repeat = Repeat { days, at };
        let next = repeat.next_after(now).ok_or_else(unclear)?;
        return Ok((next, Some(repeat), words.trim()));
    }
    if let Some((at, words)) = read_time(text) {
        let days = WEEK.map(|(day, _)| day).to_vec();
        let next = Repeat { days, at }.next_after(now).ok_or_else(unclear)?;
        return Ok((next, None, words.trim()));
    }
    let (at, words) = read_time(rest).ok_or_else(unclear)?;
    let next = match first.as_str() {
        "today" => moment(today, at, now),
        "tomorrow" => today.tomorrow().ok().and_then(|day| moment(day, at, now)),
        day => match day.parse::<Date>() {
            Ok(date) => moment(date, at, now),
            Err(_) => WEEK
                .iter()
                .find(|(_, name)| *name == day || name[..3] == *day)
                .and_then(|(day, _)| {
                    let days = vec![*day];
                    Repeat { days, at }.next_after(now)
                }),
        },
    };
    let next = next.ok_or_else(unclear)?;
    if next <= now.timestamp() {
        return Err(format!(
            "That time has passed. It is now {}.",
            now.strftime("%A %Y-%m-%d %H:%M")
        ));
    }
    Ok((next, None, words.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::{Offset, TimeZone};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("bendy-plans-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 2027-01-02 is a Saturday.
    fn at(day: i8, hour: i8, minute: i8) -> ZonedDateTime {
        Date::constant(2027, 1, day)
            .at(hour, minute, 0, 0)
            .to_zoned_datetime(TimeZone::fixed(Offset::constant(1)))
            .unwrap()
    }

    fn when(text: &str) -> (String, String) {
        let now = at(2, 15, 0);
        let (next, repeat, words) = read_when(text, &now).unwrap();
        let next = moment_in_words(next, &now);
        let repeat = repeat.map(|repeat| format!("{}, ", repeat.in_words()));
        (
            format!("{}{next}", repeat.unwrap_or_default()),
            words.to_owned(),
        )
    }

    #[test]
    fn understands_when() {
        for (text, time, words) in [
            (
                "in 20 minutes take the pizza out",
                "today at 15:20",
                "take the pizza out",
            ),
            ("in 1 hour 30 minutes 5 eggs", "today at 16:30", "5 eggs"),
            ("in 90m tea", "today at 16:30", "tea"),
            (
                "in 2 days call Ana",
                "Monday 4 January at 15:00",
                "call Ana",
            ),
            ("17:00 call the bank", "today at 17:00", "call the bank"),
            (
                "at 9:05 call the bank",
                "tomorrow at 09:05",
                "call the bank",
            ),
            ("tomorrow at 09:00 bins", "tomorrow at 09:00", "bins"),
            ("Friday 09:00 rent", "Friday 8 January at 09:00", "rent"),
            ("2027-03-31 09:00 tax", "Wednesday 31 March at 09:00", "tax"),
            (
                "every day 08:00 news",
                "every day at 08:00, tomorrow at 08:00",
                "news",
            ),
            (
                "every weekday 08:00 my calendar",
                "every weekday at 08:00, Monday 4 January at 08:00",
                "my calendar",
            ),
            (
                "every sat,wednesday at 16:00 water the plants",
                "every wednesday, saturday at 16:00, today at 16:00",
                "water the plants",
            ),
        ] {
            assert_eq!(when(text), (time.into(), words.into()), "{text}");
        }
    }

    #[test]
    fn says_so_when_the_time_is_unclear_or_gone() {
        let now = at(2, 15, 0);
        for unclear in [
            "",
            "tea",
            "in a while tea",
            "in 20 tea",
            "25:00 tea",
            "every tea",
            "every moonday 08:00 tea",
            "in 99999999999 minutes tea",
            "2027-02-30 09:00 tea",
        ] {
            let problem = read_when(unclear, &now).unwrap_err();
            assert_eq!(problem, HOW_TO_SAY_WHEN, "{unclear}");
        }
        for gone in [
            "today 14:00 tea",
            "2027-01-02 15:00 tea",
            "2026-12-31 15:00 tea",
        ] {
            let problem = read_when(gone, &now).unwrap_err();
            assert!(problem.starts_with("That time has passed."), "{gone}");
        }
    }

    #[test]
    fn an_unseen_reminder_comes_again_after_a_restart_but_a_seen_one_does_not() {
        let folder = Folder::new("unseen");
        let mut plans = Plans::load(&folder.0);
        plans
            .add(Kind::Reminder, "17:00 call the bank", &at(2, 15, 0))
            .unwrap();
        let mut plans = Plans::load(&folder.0);
        assert_eq!(plans.take_due(&at(2, 16, 59), true), None);
        let due = plans.take_due(&at(2, 17, 0), true).unwrap();
        assert_eq!(
            (due.words.as_str(), due.was_missed),
            ("call the bank", false)
        );
        assert_eq!(plans.take_due(&at(2, 17, 1), true), None, "only once");
        assert!(plans.list(&at(2, 17, 1)).ends_with("Nothing is set."));

        let mut plans = Plans::load(&folder.0);
        let due = plans.take_due(&at(3, 9, 0), true).unwrap();
        assert_eq!(
            (due.time.as_str(), due.was_missed),
            ("yesterday at 17:00", true)
        );
        plans.was_seen(due.number);
        let mut plans = Plans::load(&folder.0);
        assert_eq!(plans.take_due(&at(3, 9, 0), true), None);
    }

    #[test]
    fn what_repeats_comes_once_however_often_it_was_missed() {
        let folder = Folder::new("repeats");
        let mut plans = Plans::load(&folder.0);
        let to_do = folder.0.join("to do.md");
        std::fs::write(&to_do, "- rest").unwrap();
        let job = Kind::Job(Access {
            chrome: true,
            files: vec![to_do],
        });
        plans
            .add(job.clone(), "every day 08:00 my day", &at(2, 15, 0))
            .unwrap();
        let mut plans = Plans::load(&folder.0);
        let due = plans.take_due(&at(6, 9, 30), true).unwrap();
        assert_eq!((due.kind, due.was_missed), (job, true));
        assert_eq!(due.time, "today at 08:00");
        assert_eq!(due.repeat.as_deref(), Some("every day at 08:00"));
        assert_eq!(plans.take_due(&at(6, 9, 30), true), None);
        let too_late = plans.take_due(&at(8, 7, 0), true);
        assert_eq!(too_late, None, "yesterday's is no use any more");
        assert!(plans.take_due(&at(8, 8, 0), true).is_some());
    }

    #[test]
    fn a_reminder_that_repeats_comes_until_it_is_seen() {
        let folder = Folder::new("repeats-unseen");
        let mut plans = Plans::load(&folder.0);
        plans
            .add(Kind::Reminder, "every monday 19:00 bins", &at(2, 15, 0))
            .unwrap();
        let due = plans.take_due(&at(4, 19, 0), true).unwrap();
        assert!(!due.was_missed);
        assert_eq!(plans.take_due(&at(4, 19, 1), true), None, "only once");

        let mut plans = Plans::load(&folder.0);
        assert!(plans.has_due(at(5, 9, 0).timestamp()));
        let due = plans.take_due(&at(5, 9, 0), true).unwrap();
        assert_eq!(due.time, "yesterday at 19:00");
        assert!(due.was_missed);
        plans.was_seen(due.number);

        let mut plans = Plans::load(&folder.0);
        assert_eq!(plans.take_due(&at(5, 9, 0), true), None);
        let late = plans.take_due(&at(13, 12, 0), true).unwrap();
        assert_eq!(
            late.time, "Monday 11 January at 19:00",
            "also after more than 12 hours"
        );
    }

    #[test]
    fn a_job_waits_until_it_may_start() {
        let folder = Folder::new("waits");
        let mut plans = Plans::load(&folder.0);
        let now = at(2, 15, 0);
        plans
            .add(Kind::Job(Access::default()), "16:00 the news", &now)
            .unwrap();
        plans.add(Kind::Reminder, "18:00 tea", &now).unwrap();
        let later = at(2, 16, 0);
        assert!(plans.has_due(later.timestamp()));
        assert_eq!(plans.take_due(&later, false), None);
        let next = plans.next_in(later.timestamp());
        assert_eq!(
            next,
            Some(Duration::from_secs(2 * 60 * 60)),
            "or the main loop would never rest"
        );
        assert_eq!(plans.take_due(&later, true).unwrap().words, "the news");
    }

    #[test]
    fn cancels_only_what_is_surely_meant() {
        let folder = Folder::new("cancels");
        let mut plans = Plans::load(&folder.0);
        let now = at(2, 15, 0);
        for text in ["17:00 green tea", "18:00 black tea", "19:00 call Ana"] {
            plans.add(Kind::Reminder, text, &now).unwrap();
        }
        assert!(plans.cancel("", &now).is_err());
        assert!(plans.cancel("coffee", &now).is_err());
        assert!(plans.cancel("tea", &now).unwrap_err().contains("Several"));
        plans.cancel("call ana", &now).unwrap();
        plans.cancel("1", &now).unwrap();
        let left = Plans::load(&folder.0).list(&now);
        assert!(left.contains("black tea") && !left.contains("green"));
    }

    #[test]
    fn has_a_limit_and_wants_files_that_are_there() {
        let folder = Folder::new("limit");
        let mut plans = Plans::load(&folder.0);
        let now = at(2, 15, 0);
        for file in ["Cargo.toml", "/no/such/file"] {
            let job = Kind::Job(Access {
                files: vec![file.into()],
                ..Access::default()
            });
            assert!(plans.add(job, "17:00 x", &now).is_err(), "{file}");
        }
        let mut add = |kind: Kind| plans.add(kind, "17:00 x", &now).is_ok();
        assert!((0..MOST_JOBS).all(|_| add(Kind::Job(Access::default()))));
        assert!(!add(Kind::Job(Access::default())));
        assert!((MOST_JOBS..MOST_PLANS).all(|_| add(Kind::Reminder)));
        assert!(!add(Kind::Reminder));
    }

    #[test]
    fn a_damaged_file_is_put_aside_not_written_over() {
        let folder = Folder::new("damaged");
        std::fs::write(folder.0.join(FILE), "[{\"number\": 1").unwrap();
        let mut plans = Plans::load(&folder.0);
        plans
            .add(Kind::Reminder, "17:00 tea", &at(2, 15, 0))
            .unwrap();
        let aside = std::fs::read_to_string(folder.0.join("plans.unreadable")).unwrap();
        assert_eq!(aside, "[{\"number\": 1");
    }
}
