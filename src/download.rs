//! Gets what he needs to hear and to speak. That is too large to come with the program, so the user is asked first.
use crate::card::{Button, Content, Press};
use crate::speech::Voice;
use crate::welcome::Step;
use crate::{App, Event, data_folder, hearing, size_in_words};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOOKS_EVERY: Duration = Duration::from_millis(250);
const TRIES_AGAIN_AFTER: Duration = Duration::from_secs(3);
/// In a row, without anything coming in.
const TRIES: u32 = 4;
/// What curl ends with when it could not write the file.
const COULD_NOT_WRITE: i32 = 23;

struct File {
    name: &'static str,
    address: &'static str,
    size: u64,
    sha256: &'static str,
}

#[derive(Clone, Copy)]
enum Part {
    Alba,
    Kittens,
    Hearing,
}

const ALBA: [File; 1] = [File {
    name: "alba.tar.bz2",
    address: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-en_GB-alba-medium.tar.bz2",
    size: 67_212_349,
    sha256: "fcd45962906933eec4431d3688f7d74aaac8713c87c6717f91fd3b23463aa1a1",
}];

const KITTENS: [File; 1] = [File {
    name: "kittens.tar.bz2",
    address: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kitten-nano-en-v0_8-fp32.tar.bz2",
    size: 63_815_222,
    sha256: "16092117bfe591ddcd58d078e1454603b8e1caea46f85653b2c2efae76bd883e",
}];

/// The names are those that telmo looks for.
const HEARING: [File; 3] = [
    File {
        name: "config.json",
        address: "https://huggingface.co/ibm-granite/granite-speech-5.0-470m-turboctc/resolve/1dd23f46f6d4e6eae2531982ba2e33220086dd97/config.json",
        size: 921,
        sha256: "aabd64a2da736a1a1c21237c896b71628f6dd7364f1f5ec8a77f5e04b3ef1011",
    },
    File {
        name: "tokenizer.json",
        address: "https://huggingface.co/ibm-granite/granite-speech-5.0-470m-turboctc/resolve/1dd23f46f6d4e6eae2531982ba2e33220086dd97/tokenizer.json",
        size: 1_699_784,
        sha256: "a1c3ca763ce0690faf0df3456365358547acfdf766122c9e4a69be8e8708042e",
    },
    File {
        name: "model.safetensors",
        address: "https://huggingface.co/ibm-granite/granite-speech-5.0-470m-turboctc/resolve/1dd23f46f6d4e6eae2531982ba2e33220086dd97/model.safetensors",
        size: 946_311_576,
        sha256: "5b569c3744c42a9172ac976881539926b66176d03fbaaa3c51b5d2960067f6fc",
    },
];

impl Part {
    /// Hearing comes last: once he hears, nobody is asked about the rest any more.
    const ALL: [Self; 3] = [Self::Alba, Self::Kittens, Self::Hearing];

    fn files(self) -> &'static [File] {
        match self {
            Self::Alba => &ALBA,
            Self::Kittens => &KITTENS,
            Self::Hearing => &HEARING,
        }
    }

    fn is_installed(self) -> bool {
        match self {
            Self::Alba => Voice::Alba.is_installed(),
            Self::Kittens => Voice::Jasper.is_installed(),
            Self::Hearing => hearing::is_installed(),
        }
    }

    fn size(self) -> u64 {
        self.files().iter().map(|file| file.size).sum()
    }

    /// How much of it is here already.
    fn got(self, folder: &Path) -> u64 {
        if self.is_installed() {
            return self.size();
        }
        self.files().iter().map(|file| file.got(folder)).sum()
    }

    fn install(self, folder: &Path) -> Result<(), String> {
        let (packed, sound) = match self {
            Self::Alba => (&ALBA[0], "en_GB-alba-medium.onnx"),
            Self::Kittens => (&KITTENS[0], "model.fp32.onnx"),
            Self::Hearing => return hearing::install(folder),
        };
        let place = match self {
            Self::Alba => Voice::Alba.folder(),
            _ => Voice::Jasper.folder(),
        };
        unpack(&folder.join(packed.name), &place, sound)
            .map_err(|error| format!("I could not unpack a voice: {error}"))
    }
}

/// The voice appears in its place only when it is complete.
fn unpack(packed: &Path, place: &Path, sound: &str) -> std::io::Result<()> {
    let new = place.with_extension("new");
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    let done = Command::new("tar")
        .args(["--strip-components=1", "--exclude=espeak-ng-data", "-xjf"])
        .arg(packed)
        .arg("-C")
        .arg(&new)
        .stdin(Stdio::null())
        .output()?;
    if !done.status.success() {
        let told = String::from_utf8_lossy(&done.stderr);
        return Err(std::io::Error::other(told.trim().to_owned()));
    }
    std::fs::rename(new.join(sound), new.join("voice.onnx"))?;
    let _ = std::fs::remove_dir_all(place);
    std::fs::rename(new, place)
}

fn folder() -> PathBuf {
    data_folder().join("downloads")
}

impl File {
    fn part(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.part", self.name))
    }

    /// How much of it is here already.
    fn got(&self, folder: &Path) -> u64 {
        if folder.join(self.name).exists() {
            return self.size;
        }
        std::fs::metadata(self.part(folder)).map_or(0, |file| file.len().min(self.size))
    }

    fn is_right(&self, file: &Path) -> bool {
        let sum = Command::new("sha256sum").arg(file).output();
        sum.is_ok_and(|sum| sum.stdout.starts_with(self.sha256.as_bytes()))
    }

    /// What a broken connection left behind is continued.
    fn get(&self, folder: &Path, watch: &mut dyn FnMut(u64) -> bool) -> Result<(), Trouble> {
        let (file, part) = (folder.join(self.name), self.part(folder));
        let mut tries = TRIES;
        while self.got(folder) < self.size {
            let before = self.got(folder);
            let mut curl = Command::new("curl")
                .args(["-fsSL", "--connect-timeout", "15"])
                .args([
                    "--speed-limit",
                    "1000",
                    "--speed-time",
                    "30",
                    "-C",
                    "-",
                    "-o",
                ])
                .arg(&part)
                .arg(self.address)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| Trouble::Other(format!("I could not start curl: {error}")))?;
            let ended = loop {
                if !watch(self.got(folder)) {
                    let _ = curl.kill();
                    let _ = curl.wait();
                    return Err(Trouble::Stopped);
                }
                match curl.try_wait() {
                    Ok(None) => std::thread::sleep(LOOKS_EVERY),
                    Ok(Some(ended)) => break ended.code(),
                    Err(_) => break None,
                }
            };
            if ended == Some(COULD_NOT_WRITE) {
                return Err(Trouble::Other(
                    "I could not save it. Is the disk full?".into(),
                ));
            }
            if ended == Some(0) && self.got(folder) < self.size {
                let _ = std::fs::remove_file(&part);
                return Err(Trouble::wrong_file());
            }
            if self.got(folder) < self.size {
                tries = if self.got(folder) > before {
                    TRIES
                } else {
                    tries - 1
                };
                if tries == 0 {
                    return Err(Trouble::BrokeOff);
                }
                let again = Instant::now() + TRIES_AGAIN_AFTER;
                while Instant::now() < again {
                    if !watch(self.got(folder)) {
                        return Err(Trouble::Stopped);
                    }
                    std::thread::sleep(LOOKS_EVERY);
                }
            }
        }
        watch(self.size);
        if file.exists() {
            return Ok(());
        }
        if !self.is_right(&part) {
            let _ = std::fs::remove_file(&part);
            return Err(Trouble::wrong_file());
        }
        std::fs::rename(&part, &file).map_err(|error| Trouble::Other(error.to_string()))
    }
}

#[derive(Debug, PartialEq)]
enum Trouble {
    Stopped,
    BrokeOff,
    Other(String),
}

impl Trouble {
    fn wrong_file() -> Self {
        Self::Other("What came in was not the right file, so I threw it away.".into())
    }
}

pub enum Progress {
    Got(u64),
    Ready,
    /// Why, if it was not the connection.
    Failed(Option<String>),
}

/// Dropping it stops it. What is here already stays for the next time.
pub struct Download {
    number: u64,
    got: u64,
    whole: u64,
    stop: Arc<AtomicBool>,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Download {
    fn start(number: u64, events: Sender<Event>) -> Self {
        let (got, whole) = so_far();
        let stop = Arc::new(AtomicBool::new(false));
        let is_stopped = stop.clone();
        std::thread::spawn(move || {
            let news = match get_all(&is_stopped, |got| {
                let _ = events.send(Event::Download(number, Progress::Got(got)));
            }) {
                Ok(()) => Progress::Ready,
                Err(Trouble::Stopped) => return,
                Err(Trouble::BrokeOff) => Progress::Failed(None),
                Err(Trouble::Other(why)) => Progress::Failed(Some(why)),
            };
            let _ = events.send(Event::Download(number, news));
        });
        Self {
            number,
            got,
            whole,
            stop,
        }
    }
}

/// How much is here already, and how much it is in all.
fn so_far() -> (u64, u64) {
    let folder = folder();
    let (got, sizes) = (
        Part::ALL.map(|part| part.got(&folder)),
        Part::ALL.map(Part::size),
    );
    (got.iter().sum(), sizes.iter().sum())
}

fn get_all(stop: &AtomicBool, tell: impl Fn(u64)) -> Result<(), Trouble> {
    /// One that was stopped may need a moment to end.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _only = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|held| held.into_inner());
    let folder = folder();
    std::fs::create_dir_all(&folder).map_err(|error| Trouble::Other(error.to_string()))?;
    let (mut before, mut told) = (0, None);
    for part in Part::ALL {
        if part.is_installed() {
            before += part.size();
            continue;
        }
        for file in part.files() {
            file.get(&folder, &mut |got| {
                if told != Some(before + got) {
                    told = Some(before + got);
                    tell(before + got);
                }
                !stop.load(Relaxed)
            })?;
            before += file.size;
        }
        part.install(&folder).map_err(Trouble::Other)?;
        for file in part.files() {
            let _ = std::fs::remove_file(folder.join(file.name));
        }
    }
    let _ = std::fs::remove_dir(folder);
    Ok(())
}

/// Whether he can hear, or how far he is from it.
#[derive(Clone, Debug, PartialEq)]
pub enum Hearing {
    Ready,
    Missing { left: u64 },
    Coming { got: u64, whole: u64 },
    Failed { got: u64, whole: u64, why: String },
}

impl Hearing {
    /// In a few words, while there is something to tell.
    pub fn status(&self) -> String {
        match self {
            Self::Ready | Self::Missing { .. } => String::new(),
            Self::Coming { got, whole } => {
                format!("Getting ready to hear you: {}%", got * 100 / whole.max(&1))
            }
            Self::Failed { .. } => "The download broke off".into(),
        }
    }

    pub fn content(&self) -> Content {
        let main = |label: &str, press| Button {
            main: true,
            key: "Enter",
            ..Button::new(label, press)
        };
        let not_now = || Button::new("Not now", Press::LeaveDownload);
        let in_mb = |bytes: &u64| bytes / 1_000_000;
        let (headline, note, buttons) = match self {
            Self::Ready => (
                "I can hear you now",
                "Hold Super+S while you talk, or tap it and talk.".into(),
                vec![main("OK", Press::LeaveDownload)],
            ),
            Self::Missing { left } => (
                "I can't hear you yet",
                format!(
                    "I first need to download what I need to hear you and to speak, about {}. It happens only once.",
                    size_in_words(*left)
                ),
                vec![main("Download", Press::Download), not_now()],
            ),
            Self::Coming { got, whole } => (
                "Getting ready to hear you",
                format!(
                    "{} of {} MB. You can go on typing meanwhile.",
                    in_mb(got),
                    in_mb(whole)
                ),
                vec![
                    Button::new("Stop the download", Press::StopDownload),
                    Button::new("Back", Press::LeaveDownload),
                ],
            ),
            Self::Failed { got, whole, why } => (
                "The download broke off",
                format!(
                    "{why} I got {} of {} MB, and go on from there.",
                    in_mb(got),
                    in_mb(whole)
                )
                .trim_start()
                .to_owned(),
                vec![main("Try again", Press::Download), not_now()],
            ),
        };
        Content {
            headline: headline.into(),
            note,
            buttons,
            typing: true,
            can_fold: true,
            ..Content::default()
        }
    }
}

impl App {
    pub fn hearing(&self) -> Hearing {
        if let Some(Download { got, whole, .. }) = self.download {
            return Hearing::Coming { got, whole };
        }
        if hearing::is_installed() {
            return Hearing::Ready;
        }
        let (got, whole) = so_far();
        match &self.download_failed {
            Some(why) => Hearing::Failed {
                got,
                whole,
                why: why.clone(),
            },
            None => Hearing::Missing { left: whole - got },
        }
    }

    pub fn start_download(&mut self) {
        self.download_failed = None;
        if self.download.is_none() && !hearing::is_installed() {
            self.downloads_started += 1;
            let (number, events) = (self.downloads_started, self.events.clone());
            self.download = Some(Download::start(number, events));
        }
    }

    pub fn stop_download(&mut self) {
        (self.download, self.download_failed) = (None, None);
    }

    pub fn download_says(&mut self, number: u64, news: Progress) {
        let Some(download) = self.download.as_mut().filter(|one| one.number == number) else {
            return;
        };
        self.card_changed = true;
        match news {
            Progress::Got(got) => download.got = got,
            Progress::Ready => {
                self.download = None;
                if self.always_listens {
                    self.job.problem = self.listen_always(true).err();
                }
            }
            Progress::Failed(why) => {
                self.download = None;
                self.download_failed = Some(why.unwrap_or_default());
                self.offer_download_if_wanted();
            }
        }
        if let Some(screen) = &mut self.settings_screen {
            screen.look_what_is_there();
        }
    }

    /// The user wants to be heard all the time, and would wait in vain.
    pub fn offer_download_if_wanted(&mut self) {
        if self.always_listens && !hearing::is_installed() && !self.open {
            self.offer_download(false);
        }
    }

    /// The user wants to talk, but he cannot hear yet.
    pub fn offer_download(&mut self, with_keyboard: bool) {
        // The questions of the first start ask about it themselves.
        let is_asked = self.welcome.as_ref();
        if is_asked.is_some_and(|welcome| welcome.step != Step::Done) {
            return;
        }
        self.end_conversation();
        self.hush();
        self.leave_screens();
        self.make_way();
        self.undoing = None;
        self.show(with_keyboard);
        self.offers_download = true;
        self.card.forget_detail();
        self.card_changed = true;
    }

    pub fn leave_download(&mut self) {
        self.offers_download = false;
        self.card_changed = true;
    }

    /// Enter on the card about the download. False if it means what it always means.
    pub fn enter_on_download(&mut self) -> bool {
        if !std::mem::take(&mut self.offers_download) {
            return false;
        }
        if !self.card.is_empty() {
            // A question that was behind this card must be seen before it is answered.
            return self.job.asking().is_some();
        }
        if matches!(
            self.hearing(),
            Hearing::Missing { .. } | Hearing::Failed { .. }
        ) {
            self.start_download();
            self.offers_download = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("quick-assistant-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// "hello\n", at an address that needs no network.
    fn hello(folder: &Path) -> File {
        let source = folder.join("source");
        std::fs::write(&source, "hello\n").unwrap();
        File {
            name: "hello",
            address: Box::leak(format!("file://{}", source.display()).into_boxed_str()),
            size: 6,
            sha256: "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03",
        }
    }

    #[test]
    fn goes_on_where_it_broke_off() {
        let folder = new_folder("goes-on");
        let file = hello(&folder);
        std::fs::write(file.part(&folder), "hel").unwrap();
        assert_eq!(file.got(&folder), 3);
        assert_eq!(file.get(&folder, &mut |_| true), Ok(()));
        assert_eq!(
            std::fs::read_to_string(folder.join("hello")).unwrap(),
            "hello\n"
        );
        assert!(!file.part(&folder).exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn throws_away_a_wrong_file() {
        let folder = new_folder("wrong");
        let file = hello(&folder);
        std::fs::write(file.part(&folder), "HEL").unwrap();
        assert_eq!(file.get(&folder, &mut |_| true), Err(Trouble::wrong_file()));
        assert_eq!(file.got(&folder), 0);
        assert!(!folder.join("hello").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn stops_when_told() {
        let folder = new_folder("stops");
        let file = hello(&folder);
        assert_eq!(file.get(&folder, &mut |_| false), Err(Trouble::Stopped));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn says_how_far_it_is() {
        let coming = Hearing::Coming {
            got: 212_400_000,
            whole: 1_079_039_852,
        };
        assert_eq!(coming.status(), "Getting ready to hear you: 19%");
        assert!(coming.content().note.starts_with("212 of 1079 MB."));
        let missing = Hearing::Missing {
            left: 1_079_039_852,
        };
        assert!(missing.content().note.contains("about 1.1 GB"));
    }
}
