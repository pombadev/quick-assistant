//! Keeps copies of the files a request is about to change, so the last changes can be taken back.
//! A command can change files without naming them. Those are missed, and the user is told so.
use crate::acp::SEVERAL_FILES;
use crate::changes::{Line, Shade, path_line};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const FOLDER: &str = "undo";
const MOST_THINGS: usize = 5000;
const MOST_BYTES: u64 = 300_000_000;
/// Files larger than this are kept only if the disk can do it without using more room.
const LARGE_FILE: u64 = 50_000_000;
/// Linux calls this FICLONE.
const SHARE_CONTENTS: c_ulong = 0x4004_9409;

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
    }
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

    /// Where the next copy goes.
    fn place(&mut self) -> Result<PathBuf> {
        if self.used == 0 {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.folder)?;
        }
        self.used += 1;
        Ok(self.folder.join(self.used.to_string()))
    }

    fn keep(&mut self, file: &Path) -> Result<PathBuf> {
        let copy = self.place()?;
        copy_file(file, &copy)?;
        Ok(copy)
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

unsafe extern "C" {
    fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
}

/// On some disks this takes no time and no room, however large the file is. Fails on the others.
fn clone_file(from: &Path, to: &Path) -> Result<()> {
    let from = File::open(from)?;
    let about = from.metadata()?;
    let to = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(to)?;
    // SAFETY: both files stay open during the call, which takes the second as a plain number.
    if unsafe { ioctl(to.as_raw_fd(), SHARE_CONTENTS, from.as_raw_fd()) } != 0 {
        return Err(Error::last_os_error());
    }
    to.set_permissions(about.permissions())?;
    to.set_modified(about.modified()?)
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let about = std::fs::metadata(from)?;
    if about.len() > LARGE_FILE && clone_file(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    // Opened only for reading, because the copy of a file that may not be written may not be either.
    // A copy with another time is still better than none.
    let _ = File::open(to).and_then(|copy| copy.set_modified(about.modified()?));
    Ok(())
}

struct Budget {
    things: usize,
    bytes: u64,
}

impl Budget {
    fn full() -> Self {
        Self {
            things: MOST_THINGS,
            bytes: MOST_BYTES,
        }
    }
}

/// Everything at this place. With a store, files are copied as well.
fn look_through(
    path: &Path,
    budget: &mut Budget,
    store: &mut Option<&mut Store>,
    found: &mut Things,
) -> Result<()> {
    budget.things = budget
        .things
        .checked_sub(1)
        .ok_or(Error::other("too many files"))?;
    let mut state = State::now(path)?;
    if let (State::File(Stamp(size, ..), copy), Some(store)) = (&mut state, store.as_mut()) {
        if *size <= LARGE_FILE {
            budget.bytes = budget
                .bytes
                .checked_sub(*size)
                .ok_or(Error::other("too large"))?;
            *copy = Some(store.keep(path)?);
        } else {
            let place = store.place()?;
            if clone_file(path, &place).is_err() {
                budget.bytes = budget
                    .bytes
                    .checked_sub(*size)
                    .ok_or(Error::other("too large"))?;
                copy_file(path, &place)?;
            }
            *copy = Some(place);
        }
    }
    let is_folder = matches!(state, State::Folder);
    found.insert(path.to_owned(), state);
    if is_folder {
        for entry in std::fs::read_dir(path)? {
            look_through(&entry?.path(), budget, store, found)?;
        }
    }
    Ok(())
}

/// How things were before one step of a request.
#[derive(Debug)]
pub struct Kept {
    paths: Vec<PathBuf>,
    before: Things,
    store: Store,
    unsure: bool,
}

impl Kept {
    pub fn copy(touched: Touched, inside: &Path) -> Self {
        let mut kept = Self {
            paths: vec![],
            before: Things::new(),
            store: Store::new(inside),
            unsure: touched.unsure,
        };
        let mut budget = Budget::full();
        // A folder that turns out to be too large must not cost the single files their copies.
        let (folders, files): (Vec<_>, Vec<_>) =
            touched.paths.into_iter().partition(|path| path.is_dir());
        for path in files.into_iter().chain(folders) {
            let mut found = Things::new();
            budget.things = budget.things.max(MOST_THINGS);
            match look_through(&path, &mut budget, &mut Some(&mut kept.store), &mut found) {
                Ok(()) => {
                    kept.before.extend(found);
                    kept.paths.push(path);
                }
                Err(_) => kept.unsure = true,
            }
        }
        kept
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
        let mut budget = Budget {
            things: MOST_THINGS * 2,
            bytes: 0,
        };
        for path in &paths {
            unsure |= look_through(path, &mut budget, &mut None, &mut after).is_err();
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
                beside.push(".quick-assistant");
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
                .join(format!("quick-assistant-{name}-{}", std::process::id()));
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
            let touched = touched_by("Bash", &json!({"command": command}), &chats);
            undo.ran_a_command = true;
            undo.add(Kept::copy(touched, &chats.join(FOLDER)));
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
            look_through(
                &self.0.join("files"),
                &mut Budget::full(),
                &mut None,
                &mut found,
            )
            .unwrap();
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
        undo.settle();
        undo.swap();
        assert_alike(&place.everything(), &before);
    }

    #[test]
    fn a_large_file_comes_back() {
        let place = Place::new("undo-large");
        place.write("large", "the start");
        let file = fs::File::options().write(true).open(place.file("large"));
        file.unwrap().set_len(LARGE_FILE + 1).unwrap();
        let before = place.everything();
        let mut undo = Undo::default();
        place.run(&mut undo, "echo small > DIR/large");
        undo.settle();
        undo.swap();
        assert_alike(&place.everything(), &before);
        let start = fs::read(place.file("large")).unwrap();
        assert!(start.starts_with(b"the start"));
    }

    /// Run it with `TMPDIR` on btrfs or XFS to see such a file kept.
    #[test]
    fn a_huge_file_is_kept_only_where_that_takes_no_room() {
        let place = Place::new("undo-huge");
        place.write("huge", "the start");
        let huge = place.file("huge");
        let file = fs::File::options().write(true).open(&huge).unwrap();
        file.set_len(MOST_BYTES + 1).unwrap();
        let takes_no_room = clone_file(&huge, &place.0.join("try")).is_ok();
        println!("A copy takes no room here: {takes_no_room}");
        let before = place.everything();
        let mut undo = Undo::default();
        place.run(&mut undo, "echo small > DIR/huge");
        undo.settle();
        undo.swap();
        if takes_no_room {
            assert_alike(&place.everything(), &before);
        } else {
            assert_eq!(place.read("huge").unwrap(), "small\n");
        }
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
        undo.add(Kept::copy(touched, &place.0.join("chats").join(FOLDER)));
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
        let kept = Kept::copy(touched, &place.0.join("chats").join(FOLDER));
        assert!(kept.unsure && !kept.before.contains_key(&place.file("1")));
        assert!(matches!(kept.before[&small], State::File(_, Some(_))));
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
        let base = PathBuf::from(&home).join(".local/state/quick-assistant");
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
