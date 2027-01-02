//! Keeps copies of the files a request is about to change, so the last changes can be taken back.
//! A command can change files without naming them. Those are missed, and the user is told so.
use crate::acp::SEVERAL_FILES;
use crate::changes::{Line, Shade, path_line};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const FOLDER: &str = "undo";
const MOST_THINGS: usize = 5000;
/// Commands after which something is no longer where or what it was.
const TAKES_AWAY: [&str; 7] = ["rm", "rmdir", "unlink", "shred", "mv", "rsync", "-delete"];
/// A copy that takes less time than this is not worth telling.
const SOON_DONE: Duration = Duration::from_millis(400);

/// Size, when it was changed, and who may use it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp(u64, i64, i64, u32);

#[derive(Clone, Debug)]
enum State {
    Missing,
    Folder,
    Link(PathBuf),
    File(Stamp, Option<PathBuf>),
}

impl State {
    fn now(path: &Path) -> Result<Self> {
        let about = match std::fs::symlink_metadata(path) {
            Ok(about) => about,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Ok(Self::Missing);
            }
            Err(error) => return Err(error),
        };
        if about.is_dir() {
            Ok(Self::Folder)
        } else if about.is_symlink() {
            Ok(Self::Link(std::fs::read_link(path)?))
        } else if about.is_file() {
            Ok(Self::File(
                Stamp(about.len(), about.mtime(), about.mtime_nsec(), about.mode()),
                None,
            ))
        } else {
            Err(Error::other("neither a file nor a folder"))
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Missing, Self::Missing) | (Self::Folder, Self::Folder) => true,
            (Self::Link(one), Self::Link(other)) => one == other,
            (Self::File(one, _), Self::File(other, _)) => one == other,
            _ => false,
        }
    }
}

type Things = BTreeMap<PathBuf, State>;

/// What a request is about to change.
#[derive(Default, Debug)]
pub struct Touched {
    paths: Vec<PathBuf>,
    pub by_command: bool,
    unsure: bool,
    takes_away: bool,
}

impl Touched {
    pub fn is_nothing(&self) -> bool {
        self.paths.is_empty()
    }
}

pub fn touched_by(tool: &str, input: &Value, base: &Path) -> Touched {
    let path = |name: &str| input[name].as_str().map(|path| base.join(path));
    let (named, by_command, unsure) = match tool {
        "Edit" | "Write" => (path("file_path").into_iter().collect(), false, false),
        "NotebookEdit" => (path("notebook_path").into_iter().collect(), false, false),
        SEVERAL_FILES => {
            let paths = input["paths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|path| path.as_str());
            (paths.map(|path| base.join(path)).collect(), false, false)
        }
        "Bash" => {
            let (paths, unsure) = named_in(input["command"].as_str().unwrap_or_default(), base);
            (paths, true, unsure)
        }
        _ => return Touched::default(),
    };
    let mut paths: Vec<PathBuf> = vec![];
    for path in named
        .iter()
        .flat_map(|path| [Some(path.clone()), path.canonicalize().ok()])
        .flatten()
    {
        if let Some(path) = first_missing(&path).filter(|path| is_kept_safe(path, base)) {
            paths.push(path);
        }
    }
    paths.sort();
    // A folder comes right before what is in it.
    paths.dedup_by(|inner, outer| inner.starts_with(outer));
    Touched {
        paths,
        by_command,
        unsure,
        takes_away: !by_command || takes_away(input["command"].as_str().unwrap_or_default()),
    }
}

fn takes_away(command: &str) -> bool {
    let words = split_command(command).into_iter().flatten();
    words.into_iter().any(|word| {
        let name = word.text.rsplit('/').next().unwrap_or_default();
        TAKES_AWAY.contains(&name)
    })
}

/// The path itself or, if the folder it is in is missing too, the outermost missing folder.
fn first_missing(path: &Path) -> Option<PathBuf> {
    let path: PathBuf = path.components().collect();
    let ancestors: Vec<&Path> = path.ancestors().collect();
    let missing = ancestors
        .iter()
        .rev()
        .find(|path| std::fs::symlink_metadata(path).is_err());
    let has_dots = path
        .components()
        .any(|part| part == std::path::Component::ParentDir);
    if has_dots {
        let parent = path.parent()?.canonicalize().ok()?;
        return Some(parent.join(path.file_name()?));
    }
    Some(missing.map_or(path.clone(), |path| path.to_path_buf()))
}

/// Only the user's own files, and never a folder so wide that it holds the copies as well.
fn is_kept_safe(path: &Path, base: &Path) -> bool {
    let owner = |path: &Path| {
        std::fs::symlink_metadata(path)
            .map(|about| about.uid())
            .ok()
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let owner_here = owner(path).or_else(|| owner(path.parent()?));
    let me = std::fs::metadata("/proc/self")
        .map(|about| about.uid())
        .ok();
    let is_mine = me.is_some() && owner_here == me;
    is_mine
        && !home.starts_with(path)
        && !base.starts_with(path)
        && !path.starts_with(base.join(FOLDER))
}

/// The files and folders a command names, and whether it may name more than could be worked out.
fn named_in(command: &str, base: &Path) -> (Vec<PathBuf>, bool) {
    let home = std::env::var("HOME").unwrap_or_default();
    let (mut paths, mut unsure, mut folder) = (vec![], false, base.to_owned());
    for part in split_command(command) {
        let mut words = part.into_iter();
        let mut is_first = true;
        while let Some(Word {
            mut text,
            quoted_from,
        }) = words.next()
        {
            if let Some((option, value)) = text.split_once('=').filter(|_| quoted_from != Some(0))
                && (option.starts_with('-')
                    || option.chars().all(|c| c.is_alphanumeric() || c == '_'))
            {
                text = value.to_owned();
            }
            if quoted_from != Some(0) && (text == "~" || text.starts_with("~/")) {
                text = format!("{home}{}", &text[1..]);
            }
            text = text.replace("${HOME}", &home).replace("$HOME", &home);
            if text.contains(['$', '`']) {
                unsure = true;
                continue;
            }
            if std::mem::take(&mut is_first) && text == "cd" {
                match words.next() {
                    Some(to) if !to.text.contains(['$', '`', '*']) => {
                        let to = if quoted_from.is_none() && to.text.starts_with('~') {
                            format!("{home}{}", &to.text[1..])
                        } else {
                            to.text
                        };
                        folder = folder.join(to.replace("$HOME", &home));
                    }
                    _ => unsure = true,
                }
                continue;
            }
            if text.is_empty() || text.starts_with('-') || text.len() > 4000 {
                continue;
            }
            if quoted_from.is_none() && text.contains(['*', '?', '[', '{']) {
                match matches(&folder, &text) {
                    Some(found) => paths.extend(found),
                    None => unsure = true,
                }
                continue;
            }
            paths.push(folder.join(text));
        }
    }
    (paths, unsure)
}

pub struct Word {
    pub text: String,
    /// Where the first quotation mark was. Stars and ~ mean something only outside of them.
    quoted_from: Option<usize>,
}

/// Without these, and without what joins commands, every word means just itself.
pub const MEANS_MORE_TO_THE_SHELL: [char; 15] = [
    '$', '`', '<', '>', '(', ')', '{', '}', '[', '*', '?', '~', '#', '!', '\\',
];

/// The words of every simple command in a line of shell.
pub fn split_command(command: &str) -> Vec<Vec<Word>> {
    let mut parts = vec![vec![]];
    let mut word: Option<Word> = None;
    let mut letters = command.chars().peekable();
    let end_word = |word: &mut Option<Word>, parts: &mut Vec<Vec<Word>>| {
        if let (Some(word), Some(part)) = (word.take(), parts.last_mut()) {
            part.push(word);
        }
    };
    while let Some(letter) = letters.next() {
        let current = |word: &mut Option<Word>, letter: Option<char>, is_quoted: bool| {
            let word = word.get_or_insert(Word {
                text: String::new(),
                quoted_from: None,
            });
            if is_quoted && word.quoted_from.is_none() {
                word.quoted_from = Some(word.text.len());
            }
            word.text.extend(letter);
        };
        match letter {
            '\'' => {
                current(&mut word, None, true);
                for letter in letters.by_ref().take_while(|letter| *letter != '\'') {
                    current(&mut word, Some(letter), true);
                }
            }
            '"' => {
                current(&mut word, None, true);
                while let Some(letter) = letters.next().filter(|letter| *letter != '"') {
                    let escaped = letter == '\\'
                        && letters
                            .peek()
                            .is_some_and(|next| ['"', '\\', '$', '`'].contains(next));
                    current(
                        &mut word,
                        if escaped {
                            letters.next()
                        } else {
                            Some(letter)
                        },
                        true,
                    );
                }
            }
            '\\' => match letters.next() {
                Some('\n') | None => {}
                letter => current(&mut word, letter, true),
            },
            ' ' | '\t' | '<' | '>' => end_word(&mut word, &mut parts),
            '\n' | ';' | '&' | '|' | '(' | ')' => {
                end_word(&mut word, &mut parts);
                parts.push(vec![]);
            }
            letter => current(&mut word, Some(letter), false),
        }
    }
    end_word(&mut word, &mut parts);
    parts
}

/// The files that a pattern with * and ? stands for, or nothing if it uses more than that.
fn matches(folder: &Path, pattern: &str) -> Option<Vec<PathBuf>> {
    if pattern.contains(['[', '{']) || pattern.contains("**") {
        return None;
    }
    let mut found = vec![if pattern.starts_with('/') {
        PathBuf::from("/")
    } else {
        folder.to_owned()
    }];
    for part in pattern.split('/').filter(|part| !part.is_empty()) {
        if !part.contains(['*', '?']) {
            found.iter_mut().for_each(|path| path.push(part));
            continue;
        }
        let mut next = vec![];
        for path in &found {
            for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if (part.starts_with('.') || !name.starts_with('.')) && fits(&name, part) {
                    next.push(entry.path());
                }
            }
            if next.len() > MOST_THINGS {
                return None;
            }
        }
        found = next;
    }
    Some(found)
}

fn fits(name: &str, pattern: &str) -> bool {
    let (name, pattern): (Vec<char>, Vec<char>) =
        (name.chars().collect(), pattern.chars().collect());
    let (mut at, mut in_pattern, mut star) = (0, 0, None);
    while at < name.len() {
        match pattern.get(in_pattern) {
            Some('*') => {
                star = Some((in_pattern, at));
                in_pattern += 1;
            }
            Some(letter) if *letter == '?' || *letter == name[at] => {
                (at, in_pattern) = (at + 1, in_pattern + 1)
            }
            _ => {
                let Some((star_at, from)) = star else {
                    return false;
                };
                star = Some((star_at, from + 1));
                (at, in_pattern) = (from + 1, star_at + 1);
            }
        }
    }
    pattern[in_pattern..].iter().all(|letter| *letter == '*')
}

/// A folder for copies, gone together with this.
#[derive(Debug)]
struct Store {
    folder: PathBuf,
    used: u64,
}

impl Store {
    fn new(inside: &Path) -> Self {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        Self {
            folder: inside.join(format!("{}-{number}", std::process::id())),
            used: 0,
        }
    }

    fn keep(&mut self, file: &Path) -> Result<PathBuf> {
        if self.used == 0 {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.folder)?;
        }
        self.used += 1;
        let copy = self.folder.join(self.used.to_string());
        copy_file(file, &copy)?;
        Ok(copy)
    }

    /// Copies all files among these, or none of them.
    fn keep_all(&mut self, things: &mut Things, copying: &Copying) -> Result<()> {
        let mut made: Vec<PathBuf> = vec![];
        for (path, state) in things {
            let State::File(_, copy) = state else {
                continue;
            };
            let kept = if copying.is_given_up() {
                Err(Error::other("no longer needed"))
            } else {
                self.keep(path)
            };
            match kept {
                Ok(kept) => {
                    made.push(kept.clone());
                    *copy = Some(kept);
                }
                Err(error) => {
                    for copy in made {
                        let _ = std::fs::remove_file(copy);
                    }
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.used > 0 {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

/// Copies from before the assistant was last started cannot be used any more.
pub fn forget_old_copies(home: &Path) {
    let _ = std::fs::remove_dir_all(home.join(FOLDER));
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let about = std::fs::metadata(from)?;
    if let Err(error) = std::fs::copy(from, to) {
        // On a full disk, half a copy would take the last room there is.
        let _ = std::fs::remove_file(to);
        return Err(error);
    }
    // Opened only for reading, because the copy of a file that may not be written may not be either.
    // A copy with another time is still better than none.
    let _ = File::open(to).and_then(|copy| copy.set_modified(about.modified()?));
    Ok(())
}

/// Everything at this place, but not more than `most` things.
fn is_too_much(error: &Error) -> bool {
    error.kind() == ErrorKind::Other && error.to_string() == TOO_MUCH
}

fn look_through(path: &Path, most: &mut usize, found: &mut Things) -> Result<()> {
    *most = most.checked_sub(1).ok_or(Error::other(TOO_MUCH))?;
    let state = State::now(path)?;
    let is_folder = matches!(state, State::Folder);
    found.insert(path.to_owned(), state);
    if is_folder {
        for entry in std::fs::read_dir(path)? {
            look_through(&entry?.path(), most, found)?;
        }
    }
    Ok(())
}

const TOO_MUCH: &str = "too many files";

/// Copies that are being made right now.
#[derive(Debug)]
pub struct Copying {
    began: Instant,
    bytes: AtomicU64,
    given_up: AtomicBool,
}

impl Copying {
    pub fn new() -> Self {
        Self {
            began: Instant::now(),
            bytes: AtomicU64::new(0),
            given_up: AtomicBool::new(false),
        }
    }

    /// The file being copied now is still copied to its end, but no other.
    pub fn give_up(&self) {
        self.given_up.store(true, Ordering::Relaxed);
    }

    pub fn is_given_up(&self) -> bool {
        self.given_up.load(Ordering::Relaxed)
    }

    /// How much it is, once it takes long enough to tell the user.
    pub fn size_to_tell(&self) -> Option<u64> {
        let bytes = self.bytes.load(Ordering::Relaxed);
        (bytes > 0 && self.began.elapsed() > SOON_DONE).then_some(bytes)
    }
}

/// How things were before one step of a request.
#[derive(Debug)]
pub struct Kept {
    paths: Vec<PathBuf>,
    before: Things,
    store: Store,
    unsure: bool,
    missing: Vec<(PathBuf, &'static str)>,
}

impl Kept {
    pub fn copy(touched: Touched, inside: &Path, copying: &Copying) -> Self {
        let mut kept = Self {
            paths: vec![],
            before: Things::new(),
            store: Store::new(inside),
            unsure: touched.unsure,
            missing: vec![],
        };
        // A folder that turns out to be too large must not cost the single files their copies.
        let (folders, files): (Vec<_>, Vec<_>) =
            touched.paths.into_iter().partition(|path| path.is_dir());
        let mut all = vec![];
        for path in files.into_iter().chain(folders) {
            let mut found = Things::new();
            match look_through(&path, &mut MOST_THINGS.clone(), &mut found) {
                Ok(()) => all.push((path, found)),
                // Most commands that name a folder this large only look at it.
                Err(error) if is_too_much(&error) && !touched.takes_away => kept.unsure = true,
                Err(error) => kept.failed(path, &error),
            }
        }
        let size = |state: &State| match state {
            State::File(Stamp(size, ..), _) => *size,
            _ => 0,
        };
        let bytes = all.iter().flat_map(|(_, found)| found.values()).map(size);
        copying.bytes.store(bytes.sum(), Ordering::Relaxed);
        for (path, mut found) in all {
            match kept.store.keep_all(&mut found, copying) {
                Ok(()) => {
                    kept.before.extend(found);
                    kept.paths.push(path);
                }
                Err(error) => {
                    if copying.is_given_up() {
                        kept.unsure = true;
                    } else {
                        kept.failed(path, &error);
                    }
                }
            }
        }
        kept
    }

    fn failed(&mut self, path: PathBuf, error: &Error) {
        eprintln!("Could not back up {}: {error}", path.display());
        let why = match error.kind() {
            _ if is_too_much(error) => "there are too many files in it",
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full",
            ErrorKind::PermissionDenied => "I may not read all of it",
            _ => "something went wrong",
        };
        self.unsure = true;
        self.missing.push((path, why));
    }

    /// What has no copy and why, in words for the user. None if nothing is missing.
    pub fn lacks(&self) -> Option<String> {
        let (path, why) = self.missing.first()?;
        let more = match self.missing.len() - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let path = path_line(&path.display().to_string()).text;
        Some(format!("I could not back up {path}{more}: {why}."))
    }
}

#[derive(Debug)]
struct Change {
    path: PathBuf,
    before: State,
    after: State,
}

#[derive(Default)]
struct Changes {
    list: Vec<Change>,
    stores: Vec<Store>,
    unsure: bool,
    are_undone: bool,
}

/// The changes of the last request that changed anything.
#[derive(Default)]
pub struct Undo {
    pending: Vec<Kept>,
    pub ran_a_command: bool,
    last: Changes,
}

impl Undo {
    /// What an earlier step of this request kept is not copied again: only how it was at the start counts.
    pub fn leave_out_kept(&self, touched: &mut Touched) {
        let kept = self.pending.iter().flat_map(|kept| &kept.paths);
        touched
            .paths
            .retain(|path| !kept.clone().any(|kept| path.starts_with(kept)));
    }

    pub fn add(&mut self, kept: Kept) {
        self.pending.push(kept);
    }

    /// The request is done: works out what it really changed.
    pub fn settle(&mut self) {
        let ran_a_command = std::mem::take(&mut self.ran_a_command);
        let mut unsure = ran_a_command;
        let (mut before, mut paths, mut stores) = (Things::new(), Vec::<PathBuf>::new(), vec![]);
        for kept in std::mem::take(&mut self.pending) {
            for (path, state) in kept.before {
                // Something new in a place that was looked at earlier was made by this request.
                let was_seen = paths.iter().any(|seen| path.starts_with(seen));
                before
                    .entry(path)
                    .or_insert(if was_seen { State::Missing } else { state });
            }
            paths.extend(kept.paths);
            stores.push(kept.store);
            unsure |= kept.unsure;
        }
        let mut after = Things::new();
        let mut most = MOST_THINGS * 2;
        for path in &paths {
            unsure |= look_through(path, &mut most, &mut after).is_err();
        }
        for path in before.keys() {
            if let Ok(state) = State::now(path) {
                after.insert(path.clone(), state);
            }
        }
        let mut list = vec![];
        for (path, after) in after {
            let before = before.remove(&path).unwrap_or(State::Missing);
            if !before.is_like(&after) {
                list.push(Change {
                    path,
                    before,
                    after,
                });
            } else if let State::File(_, Some(copy)) = before {
                let _ = std::fs::remove_file(copy);
            }
        }
        if !list.is_empty() {
            self.last = Changes {
                list,
                stores,
                unsure,
                are_undone: false,
            };
        }
    }

    pub fn has_changes(&self) -> bool {
        !self.last.list.is_empty()
    }

    pub fn are_undone(&self) -> bool {
        self.last.are_undone
    }

    pub fn may_miss_some(&self) -> bool {
        self.last.unsure
    }

    /// What taking the changes back, or making them again, will do. Things in a folder are counted, not listed.
    pub fn plan(&self) -> Vec<Line> {
        struct Entry<'a> {
            change: &'a Change,
            inside: usize,
            changed_since: bool,
        }
        let direction = |change: &Change| {
            (
                matches!(change.before, State::Missing),
                matches!(change.after, State::Missing),
            )
        };
        let mut entries: Vec<Entry> = vec![];
        for change in &self.last.list {
            let changed_since =
                State::now(&change.path).is_ok_and(|now| !now.is_like(&change.after));
            // The list is in order, so what is in a folder follows right after it.
            match entries.last_mut() {
                Some(outer)
                    if direction(change) != (false, false)
                        && direction(change) == direction(outer.change)
                        && change.path.starts_with(&outer.change.path) =>
                {
                    outer.inside += 1;
                    outer.changed_since |= changed_since;
                }
                _ => entries.push(Entry {
                    change,
                    inside: 0,
                    changed_since,
                }),
            }
        }
        let line = |entry: Entry| {
            let name = path_line(&entry.change.path.display().to_string()).text;
            let count = match entry.inside {
                0 => String::new(),
                1 => " and 1 thing in it".into(),
                more => format!(" and {more} things in it"),
            };
            let (sign, what, shade) = match direction(entry.change) {
                (true, _) => ("-", "goes away", Shade::Removed),
                (_, true) => ("+", "comes back", Shade::Added),
                _ if self.last.are_undone => (" ", "is changed again", Shade::Plain),
                _ => (" ", "goes back to how it was", Shade::Plain),
            };
            let since = if entry.changed_since {
                ". It was changed since, and that is lost too"
            } else {
                ""
            };
            Line::new(&format!("{sign} {name}{count} {what}{since}"), shade)
        };
        entries.into_iter().map(line).collect()
    }

    /// Takes the changes back or, the second time, makes them again. Gives the names of what could not be done.
    pub fn swap(&mut self) -> Vec<String> {
        let mut store = Store::new(&self.store_place());
        let (mut list, mut failed) = (vec![], vec![]);
        let mut old = std::mem::take(&mut self.last.list);
        let mut put = |mut change: Change, failed: &mut Vec<String>| {
            match change.put_back(&mut store) {
                Ok(now) => {
                    let after = State::now(&change.path).unwrap_or(State::Missing);
                    if let State::File(_, Some(used)) = &change.before {
                        let _ = std::fs::remove_file(used);
                    }
                    (change.before, change.after) = (now, after);
                }
                Err(error) => {
                    eprintln!("Could not put {} back: {error}", change.path.display());
                    failed.push(path_line(&change.path.display().to_string()).text);
                }
            }
            list.push(change);
        };
        // What goes away comes first, from the inside out. Then folders come back before what is in them.
        old.sort_by(|a, b| a.path.cmp(&b.path));
        let (gone, back): (Vec<_>, Vec<_>) = old
            .into_iter()
            .partition(|change| matches!(change.before, State::Missing));
        gone.into_iter()
            .rev()
            .for_each(|change| put(change, &mut failed));
        back.into_iter().for_each(|change| put(change, &mut failed));
        list.sort_by(|a, b| a.path.cmp(&b.path));
        self.last.list = list;
        self.last.stores.push(store);
        self.last.are_undone = !self.last.are_undone;
        failed
    }

    fn store_place(&self) -> PathBuf {
        let place = self
            .last
            .stores
            .first()
            .and_then(|store| store.folder.parent());
        place.map_or_else(std::env::temp_dir, Path::to_path_buf)
    }
}

impl Change {
    /// Gives back what was there until now.
    fn put_back(&self, store: &mut Store) -> Result<State> {
        let path = &self.path;
        let mut now = State::now(path)?;
        if let State::File(_, copy) = &mut now {
            *copy = Some(store.keep(path)?);
        }
        let make_room = || match &now {
            State::Missing => Ok(()),
            State::Folder => std::fs::remove_dir(path),
            _ => std::fs::remove_file(path),
        };
        if !matches!(self.before, State::Missing) {
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
        }
        match &self.before {
            State::Missing => make_room()?,
            State::Folder if matches!(now, State::Folder) => {}
            State::Folder => {
                make_room()?;
                std::fs::create_dir(path)?;
            }
            State::Link(to) => {
                make_room()?;
                std::os::unix::fs::symlink(to, path)?;
            }
            State::File(_, None) => return Err(Error::other("there is no copy")),
            State::File(_, Some(copy)) => {
                let mut beside = path.as_os_str().to_owned();
                beside.push(".bendy");
                copy_file(copy, Path::new(&beside))?;
                if matches!(now, State::Folder) {
                    make_room()?;
                }
                std::fs::rename(&beside, path)?;
            }
        }
        Ok(now)
    }
}

/// Whether these words mean only "undo", as in "undo that".
pub fn is_asked_for(words: &str) -> bool {
    let words = words.to_lowercase();
    matches!(
        words.trim().trim_end_matches(['.', '!']),
        "undo" | "undo that" | "undo it" | "undo this" | "undo the last thing"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            // Not in the shared /tmp itself: only things in the user's own folders are kept.
            let place = std::env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("bendy-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&place);
            fs::create_dir_all(place.join("chats")).unwrap();
            fs::create_dir_all(place.join("files")).unwrap();
            Self(place)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join("files").join(name)
        }

        fn write(&self, name: &str, text: &str) {
            fs::create_dir_all(self.file(name).parent().unwrap()).unwrap();
            fs::write(self.file(name), text).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.file(name)).ok()
        }

        /// Runs a command the way the assistant does.
        fn run(&self, undo: &mut Undo, command: &str) {
            let command = command.replace("DIR", &self.0.join("files").display().to_string());
            let chats = self.0.join("chats");
            let mut touched = touched_by("Bash", &json!({"command": command}), &chats);
            undo.leave_out_kept(&mut touched);
            undo.ran_a_command = true;
            undo.add(Kept::copy(touched, &chats.join(FOLDER), &Copying::new()));
            let shell = std::env::var("SHELL").unwrap();
            assert!(
                Command::new(shell)
                    .arg("-c")
                    .arg(command)
                    .current_dir(chats)
                    .status()
                    .unwrap()
                    .success()
            );
        }

        fn everything(&self) -> Things {
            let mut found = Things::new();
            look_through(&self.0.join("files"), &mut MOST_THINGS.clone(), &mut found).unwrap();
            found
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn assert_alike(one: &Things, other: &Things) {
        assert_eq!(
            one.keys().collect::<Vec<_>>(),
            other.keys().collect::<Vec<_>>()
        );
        for (path, state) in one {
            assert!(
                state.is_like(&other[path]),
                "{} is {state:?}, not {:?}",
                path.display(),
                other[path]
            );
        }
    }

    #[test]
    fn takes_back_and_makes_again() {
        for (at, command) in [
            "rm DIR/a.txt",
            "rm -r DIR/deep",
            "rm DIR/*.txt",
            "mv DIR/a.txt DIR/deep/renamed.txt",
            "cd DIR && mv 'with space.txt' new.md && rm b.txt",
            "sed -i s/one/two/ DIR/a.txt",
            "echo more >> DIR/a.txt; mkdir -p DIR/x/y/z; touch DIR/x/y/z/w",
            "cp -r DIR/deep DIR/copy; rm -r DIR/deep; echo hi > DIR/copy/deeper/hi",
            "chmod 600 DIR/a.txt",
            "rm DIR/link; ln -s b.txt DIR/other-link",
            "rm DIR/a.txt; mkdir DIR/a.txt; touch DIR/a.txt/inside",
        ]
        .into_iter()
        .enumerate()
        {
            let place = Place::new(&format!("undo-{at}"));
            place.write("a.txt", "one");
            place.write("b.txt", "bee");
            place.write("with space.txt", "space");
            place.write("deep/deeper/c.txt", "sea");
            std::os::unix::fs::symlink("a.txt", place.file("link")).unwrap();
            fs::create_dir(place.file("deep/empty")).unwrap();
            let before = place.everything();
            let mut undo = Undo::default();
            place.run(&mut undo, command);
            undo.settle();
            let after = place.everything();
            assert!(undo.has_changes() && !undo.are_undone(), "{command}");
            assert_eq!(undo.swap(), Vec::<String>::new(), "{command}");
            assert_alike(&place.everything(), &before);
            assert!(undo.are_undone());
            assert_eq!(undo.swap(), Vec::<String>::new(), "{command}");
            assert_alike(&place.everything(), &after);
            assert_eq!(undo.swap(), Vec::<String>::new(), "{command}");
            assert_alike(&place.everything(), &before);
        }
    }

    #[test]
    fn several_steps_go_back_to_the_very_start() {
        let place = Place::new("undo-steps");
        place.write("a.txt", "one");
        let before = place.everything();
        let mut undo = Undo::default();
        place.run(&mut undo, "echo two > DIR/a.txt");
        place.run(
            &mut undo,
            "echo three > DIR/a.txt; mkdir DIR/new; echo x > DIR/new/x",
        );
        place.run(&mut undo, "echo y > DIR/new/x; mv DIR/new DIR/newer");
        let copies = place.0.join("chats").join(FOLDER);
        assert_eq!(
            fs::read_dir(copies).unwrap().count(),
            1,
            "a.txt is copied only once"
        );
        undo.settle();
        undo.swap();
        assert_alike(&place.everything(), &before);
    }

    #[test]
    fn a_file_of_any_size_comes_back() {
        let place = Place::new("undo-large");
        place.write("large", "the start");
        let file = fs::File::options().write(true).open(place.file("large"));
        file.unwrap().set_len(400_000_000).unwrap();
        let before = place.everything();
        let mut undo = Undo::default();
        place.run(&mut undo, "echo small > DIR/large");
        undo.settle();
        undo.swap();
        assert_alike(&place.everything(), &before);
        let start = fs::read(place.file("large")).unwrap();
        assert!(start.starts_with(b"the start"));
    }

    #[test]
    fn a_copy_that_is_given_up_leaves_nothing() {
        let place = Place::new("undo-given-up");
        place.write("a.txt", "one");
        let chats = place.0.join("chats");
        let input = json!({"file_path": place.file("a.txt")});
        let copying = Copying::new();
        copying.give_up();
        let kept = Kept::copy(
            touched_by("Edit", &input, &chats),
            &chats.join(FOLDER),
            &copying,
        );
        assert!(kept.unsure && kept.paths.is_empty());
        assert!(!chats.join(FOLDER).exists());
    }

    #[test]
    fn half_a_folder_is_not_kept() {
        let place = Place::new("undo-half");
        place.write("deep/a.txt", "one");
        place.write("deep/b.txt", "two");
        let mut found = place.everything();
        fs::remove_file(place.file("deep/b.txt")).unwrap();
        let mut store = Store::new(&place.0.join("chats").join(FOLDER));
        assert!(store.keep_all(&mut found, &Copying::new()).is_err());
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 0);
    }

    #[test]
    fn a_file_that_may_not_be_written_keeps_its_time() {
        let place = Place::new("undo-read-only");
        place.write("a.txt", "one");
        let file = fs::File::open(place.file("a.txt")).unwrap();
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        file.set_modified(long_ago).unwrap();
        file.set_permissions(fs::Permissions::from_mode(0o400))
            .unwrap();
        let before = place.everything();
        let mut undo = Undo::default();
        place.run(&mut undo, "rm -f DIR/a.txt");
        undo.settle();
        undo.swap();
        assert_alike(&place.everything(), &before);
    }

    #[test]
    fn leaves_alone_what_the_user_did_since() {
        let place = Place::new("undo-since");
        place.write("a.txt", "one");
        place.write("b.txt", "bee");
        let mut undo = Undo::default();
        place.run(&mut undo, "rm DIR/*.txt; mkdir DIR/new");
        undo.settle();
        place.write("mine.txt", "mine");
        place.write("new/mine.txt", "mine too");
        assert_eq!(
            undo.swap().len(),
            1,
            "a folder with something of the user in it stays"
        );
        assert_eq!(place.read("a.txt").as_deref(), Some("one"));
        assert_eq!(place.read("mine.txt").as_deref(), Some("mine"));
        assert_eq!(place.read("new/mine.txt").as_deref(), Some("mine too"));
    }

    #[test]
    fn says_what_will_happen() {
        let place = Place::new("undo-plan");
        place.write("a.txt", "one");
        place.write("b.txt", "bee");
        place.write("deep/c.txt", "sea");
        let mut undo = Undo::default();
        place.run(
            &mut undo,
            "rm -r DIR/deep; echo x > DIR/a.txt; echo n > DIR/new.txt",
        );
        undo.settle();
        place.write("a.txt", "changed by the user");
        let plan: Vec<String> = undo.plan().into_iter().map(|line| line.text).collect();
        assert_eq!(plan.len(), 3);
        assert!(plan[0].ends_with(
            "a.txt goes back to how it was. It was changed since, and that is lost too"
        ));
        assert!(
            plan[1].starts_with("+ ") && plan[1].ends_with("deep and 1 thing in it comes back")
        );
        assert!(plan[2].starts_with("- ") && plan[2].ends_with("new.txt goes away"));
        assert!(undo.may_miss_some());
    }

    #[test]
    fn a_request_that_changes_nothing_keeps_the_last_undo() {
        let place = Place::new("undo-last");
        place.write("a.txt", "one");
        let mut undo = Undo::default();
        place.run(&mut undo, "rm DIR/a.txt");
        undo.settle();
        place.run(&mut undo, "ls DIR");
        undo.settle();
        assert!(undo.has_changes());
        undo.swap();
        assert_eq!(place.read("a.txt").as_deref(), Some("one"));
        let copies = place.0.join("chats").join(FOLDER);
        assert!(fs::read_dir(&copies).unwrap().count() > 0);
        drop(undo);
        assert_eq!(
            fs::read_dir(&copies).unwrap().count(),
            0,
            "copies go away with the chat"
        );
    }

    #[test]
    fn a_changed_file_from_the_edit_tool_comes_back() {
        let place = Place::new("undo-edit");
        place.write("real.txt", "one");
        std::os::unix::fs::symlink("real.txt", place.file("link.txt")).unwrap();
        let touched = touched_by(
            "Edit",
            &json!({"file_path": place.file("link.txt")}),
            &place.0.join("chats"),
        );
        assert!(!touched.by_command && !touched.is_nothing());
        let mut undo = Undo::default();
        undo.add(Kept::copy(
            touched,
            &place.0.join("chats").join(FOLDER),
            &Copying::new(),
        ));
        place.write("real.txt", "two");
        undo.settle();
        assert!(!undo.may_miss_some());
        undo.swap();
        assert_eq!(place.read("real.txt").as_deref(), Some("one"));
    }

    #[test]
    fn too_much_is_not_copied_but_said() {
        let place = Place::new("undo-much");
        for i in 0..MOST_THINGS + 1 {
            fs::write(place.file(&format!("{i}")), "").unwrap();
        }
        let small = place.0.join("small.txt");
        fs::write(&small, "x").unwrap();
        let command = format!(
            "grep -r x {} > {}",
            place.file("").display(),
            small.display()
        );
        let touched = touched_by("Bash", &json!({"command": command}), &place.0.join("chats"));
        let kept = Kept::copy(
            touched,
            &place.0.join("chats").join(FOLDER),
            &Copying::new(),
        );
        assert!(kept.unsure && !kept.before.contains_key(&place.file("1")));
        assert_eq!(kept.lacks(), None, "it only looks at them");
        assert!(matches!(kept.before[&small], State::File(_, Some(_))));
    }

    #[test]
    fn says_what_it_could_not_copy_before_it_goes() {
        let place = Place::new("undo-lacks");
        let chats = place.0.join("chats");
        let lacks = |command: String| {
            let touched = touched_by("Bash", &json!({"command": command}), &chats);
            Kept::copy(touched, &chats.join(FOLDER), &Copying::new()).lacks()
        };
        place.write("a.txt", "one");
        let folder = place.file("").display().to_string();
        assert_eq!(lacks(format!("rm -r {folder}")), None);
        for i in 0..MOST_THINGS + 1 {
            fs::write(place.file(&format!("{i}")), "").unwrap();
        }
        assert_eq!(lacks(format!("du -sh {folder}")), None);
        let why = lacks(format!("cd /tmp && /usr/bin/rm -r {folder}")).unwrap();
        assert!(why.contains("too many files"), "{why}");

        place.write("secret/b.txt", "two");
        let secret = place.file("secret/b.txt");
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
        let why = lacks(format!("rm -f {}", secret.display())).unwrap();
        assert!(why.ends_with("I may not read all of it."), "{why}");
    }

    #[test]
    fn finds_what_a_command_names() {
        let base = Path::new("/nowhere/chats");
        let home = std::env::var("HOME").unwrap();
        let named = |command: &str| {
            let (paths, unsure) = named_in(command, base);
            (
                paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>(),
                unsure,
            )
        };
        let expect = |command: &str, paths: &[&str], unsure: bool| {
            let paths = paths.iter().map(|path| path.replace('~', &home)).collect();
            assert_eq!(named(command), (paths, unsure), "{command}");
        };
        expect(
            "/bin/rm -rf ~/a \"$HOME/b c\"",
            &["/bin/rm", "~/a", "~/b c"],
            false,
        );
        expect("cd ~/x && /bin/rm y>/z", &["/bin/rm", "~/x/y", "/z"], false);
        expect(
            "/bin/curl --output=~/f 'a b'\\ c",
            &["/bin/curl", "~/f", "/nowhere/chats/a b c"],
            false,
        );
        expect("/bin/rm $FILE", &["/bin/rm"], true);
        expect("/bin/rm /x/{a,b}", &["/bin/rm"], true);
        expect("/bin/rm '/x/*'", &["/bin/rm", "/x/*"], false);
    }

    #[test]
    fn never_touches_folders_that_are_too_wide_or_not_ours() {
        let home = std::env::var("HOME").unwrap();
        let base = PathBuf::from(&home).join(".local/state/bendy");
        for path in [
            "/",
            "/etc/passwd",
            "/usr/bin/new-thing",
            &home,
            &format!("{home}/.local"),
            "/dev/null",
        ] {
            assert!(!is_kept_safe(Path::new(path), &base), "{path}");
        }
    }

    #[test]
    fn patterns() {
        assert!(
            fits("a.txt", "*.txt")
                && fits("abc", "a?c")
                && fits("abc", "*")
                && fits("aXbXc", "a*b*c")
        );
        assert!(!fits("a.txt.old", "*.txt") && !fits("ac", "a?c"));
        assert!(is_asked_for("Undo that.") && !is_asked_for("undo the rename"));
    }
}
