//! Gets what he needs to hear and to speak. That is too large to come with the program, so the user is asked first.
use crate::card::{Button, Content, Press};
use crate::speech::Voice;
use crate::welcome::Step;
use crate::{App, Event, data_folder, hearing, size_in_words};
use sha2::{Digest, Sha256};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOOKS_EVERY: Duration = Duration::from_millis(250);
const TRIES_AGAIN_AFTER: Duration = Duration::from_secs(3);
/// In a row, without anything coming in.
const TRIES: u32 = 4;
const CONNECTS_WITHIN: Duration = Duration::from_secs(15);
/// Without anything coming in, the connection counts as broken.
const WAITS_FOR_MORE: Duration = Duration::from_secs(30);
const PIECE: usize = 128 * 1024;
/// That may wait to be saved.
const MOST_PIECES: usize = 16;
/// How a server says what it sends.
const ONLY_A_PART: u16 = 206;
const NOTHING_MORE: u16 = 416;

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
    let packed = bzip2::read::MultiBzDecoder::new(std::fs::File::open(packed)?);
    for entry in tar::Archive::new(packed).entries()? {
        let mut entry = entry?;
        let inside = place_inside(&entry.path()?);
        if let Some(inside) = inside.filter(|_| entry.header().entry_type().is_file()) {
            let file = new.join(inside);
            std::fs::create_dir_all(file.parent().unwrap_or(&new))?;
            std::io::copy(&mut entry, &mut std::fs::File::create(file)?)?;
        }
    }
    std::fs::rename(new.join(sound), new.join("voice.onnx"))?;
    let _ = std::fs::remove_dir_all(place);
    std::fs::rename(new, place)
}

/// Without the folder that everything is in. Nothing for what he does not need, or what would land elsewhere.
fn place_inside(path: &Path) -> Option<PathBuf> {
    let parts = path.components().filter(|part| *part != Component::CurDir);
    let inside: PathBuf = parts.skip(1).collect();
    let is_wanted = |part| matches!(part, Component::Normal(name) if name != "espeak-ng-data");
    let is_named = inside.file_name().is_some();
    (is_named && inside.components().all(is_wanted)).then_some(inside)
}

enum Piece {
    /// What comes next belongs at the start of the file, not at its end.
    FromTheStart,
    Bytes(Vec<u8>),
    /// That was all of it.
    End,
}

/// Gives what is still missing after the first `there` bytes. It ends without [`Piece::End`] if the
/// connection breaks, and soon after nobody takes the pieces any more.
fn fetch(address: &str, there: u64, pieces: &SyncSender<Piece>) -> Option<()> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(CONNECTS_WITHIN)
        .timeout_read(WAITS_FOR_MORE)
        .build();
    let mut request = agent.get(address);
    if there > 0 {
        request = request.set("Range", &format!("bytes={there}-"));
    }
    let answer = match request.call() {
        Ok(answer) => answer,
        Err(ureq::Error::Status(NOTHING_MORE, _)) => return pieces.send(Piece::End).ok(),
        Err(_) => return None,
    };
    if answer.status() != ONLY_A_PART {
        pieces.send(Piece::FromTheStart).ok()?;
    }
    let mut answer = answer.into_reader();
    let mut piece = vec![0; PIECE];
    loop {
        match answer.read(&mut piece).ok()? {
            0 => return pieces.send(Piece::End).ok(),
            read => pieces.send(Piece::Bytes(piece[..read].into())).ok()?,
        }
    }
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
        sha256(file).is_ok_and(|sum| sum == self.sha256)
    }

    /// Whether the server sent all it has.
    fn get_rest(
        &self,
        part: &Path,
        there: u64,
        watch: &mut dyn FnMut(u64) -> bool,
    ) -> Result<bool, Trouble> {
        let cannot_save = |_| Trouble::Other("I could not save it. Is the disk full?".to_owned());
        let mut options = OpenOptions::new();
        let mut file = options
            .create(true)
            .append(true)
            .open(part)
            .map_err(cannot_save)?;
        let (sender, pieces) = mpsc::sync_channel(MOST_PIECES);
        let address = self.address;
        std::thread::spawn(move || fetch(address, there, &sender));
        let (mut got, mut looked) = (there, Instant::now());
        loop {
            match pieces.recv_timeout(LOOKS_EVERY) {
                Ok(Piece::Bytes(bytes)) => {
                    file.write_all(&bytes).map_err(cannot_save)?;
                    got += bytes.len() as u64;
                }
                Ok(Piece::FromTheStart) => {
                    file.set_len(0).map_err(cannot_save)?;
                    got = 0;
                }
                Ok(Piece::End) => return Ok(true),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
            if looked.elapsed() >= LOOKS_EVERY {
                looked = Instant::now();
                if !watch(got.min(self.size)) {
                    return Err(Trouble::Stopped);
                }
            }
        }
    }

    /// What a broken connection left behind is continued.
    fn get(&self, folder: &Path, watch: &mut dyn FnMut(u64) -> bool) -> Result<(), Trouble> {
        let (file, part) = (folder.join(self.name), self.part(folder));
        let mut tries = TRIES;
        while self.got(folder) < self.size {
            let before = self.got(folder);
            if !watch(before) {
                return Err(Trouble::Stopped);
            }
            let is_all = self.get_rest(&part, before, watch)?;
            if is_all && self.got(folder) < self.size {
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

fn sha256(file: &Path) -> std::io::Result<String> {
    let (mut file, mut sum) = (std::fs::File::open(file)?, Sha256::new());
    let mut piece = vec![0; PIECE];
    loop {
        match file.read(&mut piece)? {
            0 => break,
            read => sum.update(&piece[..read]),
        }
    }
    Ok(sum
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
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
        let folder = std::env::temp_dir().join(format!("bendy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// What a pretend server does with each request, one after the other.
    #[derive(Clone, Copy, PartialEq)]
    enum Server {
        Sends(&'static str),
        /// It cannot go on in the middle.
        SendsFromTheStart(&'static str),
        BreaksOffAfter(usize),
        IsGone,
        Hangs,
    }

    /// From where on, for each request that asked for a part only.
    type Asked = &'static [Option<usize>];

    const HELLO: &str = "hello\n";

    /// "hello\n", from a pretend server on this computer. Also gives what was asked of it.
    fn hello(answers: &'static [Server]) -> (File, std::thread::JoinHandle<Vec<Option<usize>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/hello", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let answer = |answer: &Server| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                while !asked.ends_with("\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    asked.push(byte[0].into());
                }
                let from = asked.split("bytes=").nth(1);
                let from = from.map(|rest| rest.split('-').next().unwrap().parse().unwrap());
                let rest = |all: &'static str| &all[from.unwrap_or(0)..];
                let (status, whole, sent) = match *answer {
                    Server::Sends(all) if rest(all).is_empty() => ("416 No", "", ""),
                    Server::Sends(all) if from.is_some() => ("206 Part", rest(all), rest(all)),
                    Server::Sends(all) | Server::SendsFromTheStart(all) => ("200 OK", all, all),
                    Server::BreaksOffAfter(bytes) => ("200 OK", HELLO, &HELLO[..bytes]),
                    Server::IsGone => ("404 Gone", "", ""),
                    Server::Hangs => {
                        std::thread::sleep(Duration::from_secs(3));
                        return from;
                    }
                };
                let length = whole.len();
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{sent}");
                stream.write_all(head.as_bytes()).unwrap();
                from
            };
            answers.iter().map(answer).collect()
        });
        let file = File {
            name: "hello",
            address: Box::leak(address.into_boxed_str()),
            size: HELLO.len() as u64,
            sha256: "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03",
        };
        (file, server)
    }

    #[test]
    fn goes_on_where_it_broke_off() {
        let cases: [(&str, &str, &'static [Server], Asked); 4] = [
            ("new", "", &[Server::Sends(HELLO)], &[None]),
            ("rest", "hel", &[Server::Sends(HELLO)], &[Some(3)]),
            (
                "start",
                "hel",
                &[Server::SendsFromTheStart(HELLO)],
                &[Some(3)],
            ),
            (
                "twice",
                "",
                &[
                    Server::BreaksOffAfter(2),
                    Server::IsGone,
                    Server::Sends(HELLO),
                ],
                &[None, Some(2), Some(2)],
            ),
        ];
        for (name, there, answers, asked) in cases {
            let folder = new_folder(name);
            let (file, server) = hello(answers);
            if !there.is_empty() {
                std::fs::write(file.part(&folder), there).unwrap();
            }
            assert_eq!(file.got(&folder), there.len() as u64);
            assert_eq!(file.get(&folder, &mut |_| true), Ok(()), "{name}");
            let got = std::fs::read_to_string(folder.join("hello")).unwrap();
            assert_eq!(got, HELLO, "{name}");
            assert!(!file.part(&folder).exists());
            assert_eq!(server.join().unwrap(), asked, "{name}");
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn throws_away_a_wrong_file() {
        let cases: [(&str, &'static [Server]); 3] = [
            ("HEL", &[Server::Sends(HELLO)]),
            ("hel", &[Server::Sends("hell")]),
            ("hello", &[Server::Sends("hello")]),
        ];
        for (there, answers) in cases {
            let folder = new_folder(&format!("wrong-{there}"));
            let (file, _) = hello(answers);
            std::fs::write(file.part(&folder), there).unwrap();
            assert_eq!(file.get(&folder, &mut |_| true), Err(Trouble::wrong_file()));
            assert_eq!(file.got(&folder), 0);
            assert!(!folder.join("hello").exists());
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn stops_when_told_even_if_nothing_comes() {
        let folder = new_folder("stops");
        let (file, _) = hello(&[Server::Hangs]);
        let (mut looks, started) = (0, Instant::now());
        let mut watch = |_| {
            looks += 1;
            looks < 3
        };
        assert_eq!(file.get(&folder, &mut watch), Err(Trouble::Stopped));
        assert!(started.elapsed() < Duration::from_secs(2));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn unpacks_only_what_he_needs() {
        let inside = |path: &str| place_inside(Path::new(path));
        assert_eq!(inside("voice/tokens.txt"), Some("tokens.txt".into()));
        assert_eq!(inside("./voice/a/b"), Some("a/b".into()));
        for unwanted in [
            "voice/",
            "voice/espeak-ng-data/en_dict",
            "voice/../../x",
            "/voice/../x",
        ] {
            assert_eq!(inside(unwanted), None, "{unwanted}");
        }
    }

    /// The real addresses: `cargo test --release try_the_servers -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn try_the_servers() {
        for file in Part::ALL.iter().flat_map(|part| part.files()) {
            let (sender, pieces) = mpsc::sync_channel(MOST_PIECES);
            fetch(file.address, file.size - 900, &sender).expect(file.name);
            let came = |piece| match piece {
                Piece::Bytes(bytes) => bytes.len(),
                Piece::End => 0,
                Piece::FromTheStart => panic!("{} cannot be continued", file.name),
            };
            assert_eq!(pieces.try_iter().map(came).sum::<usize>(), 900);
        }
    }

    /// With the real voices: `cargo test --release try_unpacking -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the voices in target/downloads"]
    fn try_unpacking() {
        for (file, packed, sound) in [
            (
                &ALBA[0],
                "vits-piper-en_GB-alba-medium",
                "en_GB-alba-medium.onnx",
            ),
            (&KITTENS[0], "kitten-nano-en-v0_8-fp32", "model.fp32.onnx"),
        ] {
            let packed = PathBuf::from(format!("target/downloads/{packed}.tar.bz2"));
            let started = Instant::now();
            assert!(file.is_right(&packed));
            let checked = started.elapsed();
            let place = new_folder(file.name).join("voice");
            unpack(&packed, &place, sound).unwrap();
            println!(
                "{}: checked in {checked:?}, in all {:?}",
                place.display(),
                started.elapsed()
            );
        }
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
