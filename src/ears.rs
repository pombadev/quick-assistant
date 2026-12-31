//! Listens to the microphone: for the wake phrase, and to what the user says until they stop.
//! The microphone is open only while there is something to listen for, and what is heard stays on this computer.
use crate::{Event, voice};
use earshot::Detector;
use livekit_wakeword::WakeWordModel;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const RATE: usize = 16_000;
/// The pieces of sound the wake phrase is looked for in.
const PIECE: usize = 1280;
/// The pieces of sound that are either speech or not.
const FRAME: usize = 256;
const FRAME_SECONDS: f32 = FRAME as f32 / RATE as f32;

const SURE_OF_WAKE_PHRASE: f32 = 0.5;
const SURE_OF_SPEECH: f32 = 0.5;
/// Enough to start looking for the wake phrase, which is far more work than telling speech from silence.
const MAYBE_SPEECH: f32 = 0.1;
const KEPT_BEFORE_SPEECH: usize = RATE * 3 / 2;
const LOOKS_ON_AFTER_SPEECH: usize = RATE * 5 / 2;
/// The recording starts before the end of the wake phrase, so the first word after it is never cut.
const KEPT_BEFORE_WAKING: usize = RATE * 12 / 10;
const END_OF_WAKE_PHRASE: f32 = 0.35;

const LEAST_SPEECH: f32 = 0.25;
const QUIET_AFTER_SPEECH: f32 = 1.3;
const PATIENCE: f32 = 7.0;
const LONGEST_TALK: f32 = 110.0;
const MICROPHONE_RETRY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Until {
    /// The user lets go of the keys.
    Told,
    /// The user has said something and stopped.
    Quiet,
}

/// The wake phrase this computer has a model for. Its file is named after it: hey_jarvis.onnx.
pub fn wake_model() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share");
    let folder = data.unwrap_or_else(home).join("quick-assistant/wake");
    let files = std::fs::read_dir(folder).ok()?.flatten().map(|file| file.path());
    files.filter(|file| file.extension().is_some_and(|end| end == "onnx")).min()
}

/// "Hey Jarvis"
pub fn phrase_of(model: &Path) -> String {
    let name = model.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let capital = |word: &str| word[..1].to_uppercase() + &word[1..];
    name.split('_').filter(|word| word.is_ascii() && !word.is_empty()).map(capital).collect::<Vec<_>>().join(" ")
}

enum Input {
    Wake(Option<PathBuf>),
    Talk(Until),
    WaitForQuiet,
    Finish,
    Cancel,
    Sound(u64, Vec<i16>),
    Closed(u64),
}

pub struct Ears(mpsc::Sender<Input>);

impl Ears {
    pub fn new(folder: PathBuf, events: Sender<Event>) -> Self {
        let (tell, inbox) = mpsc::channel();
        let own = tell.clone();
        std::thread::spawn(move || Listener::new(folder, events, own).run(&inbox));
        Self(tell)
    }

    fn tell(&self, input: Input) {
        let _ = self.0.send(input);
    }

    /// Listens for the phrase of this model all the time, or no longer.
    pub fn wake_on(&self, model: Option<PathBuf>) {
        self.tell(Input::Wake(model));
    }

    pub fn start(&self, until: Until) {
        self.tell(Input::Talk(until));
    }

    pub fn wait_for_quiet(&self) {
        self.tell(Input::WaitForQuiet);
    }

    pub fn finish(&self) {
        self.tell(Input::Finish);
    }

    pub fn cancel(&self) {
        self.tell(Input::Cancel);
    }
}

struct Listener {
    folder: PathBuf,
    events: Sender<Event>,
    own: mpsc::Sender<Input>,
    microphone: Option<Child>,
    microphones_opened: u64,
    retry_at: Option<Instant>,
    /// Sound that did not fill a whole piece yet.
    rest: Vec<i16>,
    recent: VecDeque<i16>,
    watch: Option<Watch>,
    talk: Option<Talk>,
}

impl Listener {
    fn new(folder: PathBuf, events: Sender<Event>, own: mpsc::Sender<Input>) -> Self {
        Self {
            folder,
            events,
            own,
            microphone: None,
            microphones_opened: 0,
            retry_at: None,
            rest: vec![],
            recent: VecDeque::new(),
            watch: None,
            talk: None,
        }
    }

    fn run(mut self, inbox: &mpsc::Receiver<Input>) {
        loop {
            let input = match self.retry_at {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            };
            match input {
                Ok(input) => self.take(input),
                Err(mpsc::RecvTimeoutError::Timeout) => self.retry_at = None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.open_or_close_microphone();
        }
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Wake(None) => self.watch = None,
            Input::Wake(Some(model)) => match Watch::new(&model) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => {
                    self.watch = None;
                    self.say(Event::CannotHear(format!("I cannot listen for the wake phrase: {error}")));
                }
            },
            Input::Talk(until) => self.talk = Some(Talk::new(until)),
            Input::WaitForQuiet => {
                if let Some(talk) = &mut self.talk {
                    talk.until = Until::Quiet;
                }
            }
            Input::Finish => self.finish(),
            Input::Cancel => self.talk = None,
            Input::Sound(microphone, sound) if microphone == self.microphones_opened => self.hear(&sound),
            Input::Closed(microphone) if microphone == self.microphones_opened => {
                self.close_microphone();
                self.retry_at = Some(Instant::now() + MICROPHONE_RETRY);
                if self.talk.take().is_some() {
                    self.say(Event::CannotHear("I lost the microphone. Try again.".into()));
                }
            }
            Input::Sound(..) | Input::Closed(_) => {}
        }
    }

    fn say(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn open_or_close_microphone(&mut self) {
        let is_needed = self.talk.is_some() || (self.watch.is_some() && self.retry_at.is_none());
        if !is_needed {
            return self.close_microphone();
        }
        if self.microphone.is_some() {
            return;
        }
        self.retry_at = None;
        self.microphones_opened += 1;
        let format = ["--rate", "16000", "--channels", "1", "--format", "s16", "--raw", "-"];
        let mut command = Command::new("pw-record");
        command.args(format).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        match command.spawn() {
            Ok(mut child) => {
                let sound = child.stdout.take();
                self.microphone = Some(child);
                let (number, own) = (self.microphones_opened, self.own.clone());
                std::thread::spawn(move || pass_on(sound, number, &own));
            }
            Err(error) => {
                self.watch = None;
                self.talk = None;
                self.say(Event::CannotHear(format!("I could not open the microphone with pw-record: {error}")));
            }
        }
    }

    fn close_microphone(&mut self) {
        if let Some(mut child) = self.microphone.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.rest.clear();
        self.recent.clear();
        if let Some(watch) = &mut self.watch {
            watch.forget();
        }
    }

    fn hear(&mut self, sound: &[i16]) {
        self.rest.extend(sound);
        let whole = self.rest.len() / PIECE * PIECE;
        let sound: Vec<i16> = self.rest.drain(..whole).collect();
        for piece in sound.as_chunks::<PIECE>().0 {
            self.hear_piece(piece);
        }
    }

    fn hear_piece(&mut self, piece: &[i16]) {
        if let Some(talk) = &mut self.talk {
            match talk.hear(piece) {
                Outcome::GoesOn => {}
                Outcome::Finished => self.finish(),
                Outcome::Nothing => {
                    self.talk = None;
                    self.say(Event::Heard(None));
                }
            }
            return;
        }
        self.recent.extend(piece);
        let too_many = self.recent.len().saturating_sub(KEPT_BEFORE_WAKING);
        self.recent.drain(..too_many);
        if self.watch.as_mut().is_some_and(|watch| watch.hears_phrase(piece)) {
            // Whoever is told may not want it, and then cancels. Until then nothing is missed.
            self.talk = Some(Talk {
                sound: self.recent.drain(..).collect(),
                woken_by: self.watch.as_ref().map(|watch| watch.phrase.clone()),
                counts_from: END_OF_WAKE_PHRASE,
                ..Talk::new(Until::Quiet)
            });
            self.say(Event::Woken);
        }
    }

    fn finish(&mut self) {
        let Some(talk) = self.talk.take() else { return };
        if let Some(watch) = &mut self.watch {
            watch.forget();
        }
        self.say(Event::TalkEnded);
        let (folder, events) = (self.folder.clone(), self.events.clone());
        std::thread::spawn(move || {
            let _ = events.send(match voice::words_in(&talk.sound, talk.woken_by.as_deref(), &folder) {
                Ok(words) => Event::Heard(words),
                Err(problem) => Event::CannotHear(problem),
            });
        });
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.close_microphone();
    }
}

fn pass_on(sound: Option<impl Read>, number: u64, own: &mpsc::Sender<Input>) {
    let Some(mut sound) = sound else { return };
    let (mut bytes, mut filled) = ([0; PIECE * 2], 0);
    while let Ok(count @ 1..) = sound.read(&mut bytes[filled..]) {
        filled += count;
        let whole = filled / 2 * 2;
        let samples = bytes[..whole].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        bytes.copy_within(whole..filled, 0);
        filled -= whole;
        if own.send(Input::Sound(number, samples)).is_err() {
            return;
        }
    }
    let _ = own.send(Input::Closed(number));
}

fn speech_in(detector: &mut Detector, piece: &[i16]) -> impl Iterator<Item = f32> {
    piece.as_chunks::<FRAME>().0.iter().map(|frame| detector.predict(&frame[..]).as_f32())
}

/// Looks for the wake phrase, but only while somebody seems to be speaking.
struct Watch {
    phrase: String,
    model: WakeWordModel,
    speech: Detector,
    before: VecDeque<i16>,
    looks_on_for: usize,
}

impl Watch {
    fn new(model: &Path) -> Result<Self, String> {
        let phrase = phrase_of(model);
        let model = WakeWordModel::new(&[model], RATE as u32).map_err(|e| e.to_string())?;
        Ok(Self { phrase, model, speech: Detector::default(), before: VecDeque::new(), looks_on_for: 0 })
    }

    fn forget(&mut self) {
        let _ = self.model.reset();
        self.speech.reset();
        self.before.clear();
        self.looks_on_for = 0;
    }

    fn hears_phrase(&mut self, piece: &[i16]) -> bool {
        let is_speech = speech_in(&mut self.speech, piece).fold(0.0, f32::max) > MAYBE_SPEECH;
        self.before.extend(piece);
        if is_speech {
            self.looks_on_for = LOOKS_ON_AFTER_SPEECH;
        } else if self.looks_on_for == 0 {
            let too_many = self.before.len().saturating_sub(KEPT_BEFORE_SPEECH);
            self.before.drain(..too_many);
            return false;
        }
        self.looks_on_for = self.looks_on_for.saturating_sub(piece.len());
        let sound: Vec<i16> = self.before.drain(..).collect();
        let scores = self.model.predict(&sound).unwrap_or_default();
        let is_phrase = scores.into_values().any(|score| score > SURE_OF_WAKE_PHRASE);
        if is_phrase {
            // Or the same words would wake it again.
            self.forget();
        } else if self.looks_on_for == 0 {
            let _ = self.model.reset();
        }
        is_phrase
    }
}

#[derive(Debug, PartialEq)]
enum Outcome {
    GoesOn,
    Finished,
    Nothing,
}

/// One thing the user says.
struct Talk {
    until: Until,
    sound: Vec<i16>,
    speech: Detector,
    heard: f32,
    spoken: f32,
    quiet: f32,
    woken_by: Option<String>,
    /// The wake phrase itself does not count as saying something.
    counts_from: f32,
}

impl Talk {
    fn new(until: Until) -> Self {
        let speech = Detector::default();
        Self { until, sound: vec![], speech, heard: 0.0, spoken: 0.0, quiet: 0.0, woken_by: None, counts_from: 0.0 }
    }

    fn hear(&mut self, piece: &[i16]) -> Outcome {
        self.sound.extend(piece);
        for score in speech_in(&mut self.speech, piece) {
            self.heard += FRAME_SECONDS;
            if score < SURE_OF_SPEECH {
                self.quiet += FRAME_SECONDS;
            } else if self.heard > self.counts_from {
                self.spoken += FRAME_SECONDS;
                self.quiet = 0.0;
            }
        }
        let has_spoken = self.spoken >= LEAST_SPEECH;
        let is_done = self.until == Until::Quiet && has_spoken && self.quiet >= QUIET_AFTER_SPEECH;
        if is_done || self.heard >= LONGEST_TALK {
            Outcome::Finished
        } else if self.until == Until::Quiet && !has_spoken && self.quiet >= PATIENCE {
            Outcome::Nothing
        } else {
            Outcome::GoesOn
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ends like speech does: nothing here sounds like a voice, so only the time counts.
    #[test]
    fn gives_up_when_nobody_speaks() {
        let silence = [0; PIECE];
        let mut talk = Talk::new(Until::Quiet);
        let pieces = (0..1000).position(|_| talk.hear(&silence) != Outcome::GoesOn).unwrap();
        let seconds = (pieces + 1) as f32 * PIECE as f32 / RATE as f32;
        assert!((PATIENCE..PATIENCE + 0.2).contains(&seconds), "gave up after {seconds} s");
    }

    #[test]
    fn stops_soon_after_the_last_word() {
        let mut talk = Talk { spoken: 1.0, ..Talk::new(Until::Quiet) };
        let pieces = (0..1000).position(|_| talk.hear(&[0; PIECE]) == Outcome::Finished).unwrap();
        let seconds = (pieces + 1) as f32 * PIECE as f32 / RATE as f32;
        assert!((QUIET_AFTER_SPEECH..QUIET_AFTER_SPEECH + 0.2).contains(&seconds), "stopped after {seconds} s");
    }

    #[test]
    fn a_held_key_does_not_end_by_itself() {
        let mut talk = Talk { spoken: 1.0, ..Talk::new(Until::Told) };
        assert!((0..300).all(|_| talk.hear(&[0; PIECE]) == Outcome::GoesOn));
    }

    #[test]
    fn knows_the_phrase_by_the_file() {
        assert_eq!(phrase_of(Path::new("/a/hey_jarvis.onnx")), "Hey Jarvis");
    }

    #[test]
    fn the_model_loads_and_silence_is_not_the_phrase() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/wake/hey_jarvis.onnx");
        let mut watch = Watch::new(&model).unwrap();
        assert!((0..20).all(|_| !watch.hears_phrase(&[0; PIECE])));
    }

    /// Plays recordings (16 kHz, one channel, no header), each followed by silence, and says what was noticed.
    #[test]
    #[ignore]
    fn try_recordings() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/wake/hey_jarvis.onnx");
        let mut watch = Watch::new(&model).unwrap();
        for file in std::env::var("RECORDINGS").unwrap().split_whitespace() {
            let bytes = std::fs::read(file).unwrap();
            let mut sound: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
            let mut noise = 1_u32;
            sound.extend((0..RATE * 12).map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 16) as i16 % 21
            }));
            watch.forget();
            let started = Instant::now();
            let (mut woken, mut talk) = (vec![], None);
            for (at, piece) in sound.as_chunks::<PIECE>().0.iter().enumerate() {
                let at = at as f32 * PIECE as f32 / RATE as f32;
                if let Some(following) = &mut talk {
                    let following: &mut Talk = following;
                    let outcome = following.hear(piece);
                    if outcome != Outcome::GoesOn {
                        woken.push(format!("{outcome:?} at {at:.1}"));
                        talk = None;
                    }
                } else if watch.hears_phrase(piece) {
                    woken.push(format!("woken at {at:.1}"));
                    talk = Some(Talk { counts_from: END_OF_WAKE_PHRASE, ..Talk::new(Until::Quiet) });
                }
            }
            let work = started.elapsed().as_secs_f32() * 1000.0 / (sound.len() as f32 / RATE as f32);
            let left = talk.map(|talk| format!("STUCK spoken {:.1} quiet {:.1}", talk.spoken, talk.quiet));
            println!("{file} {} {} work {work:.1} ms per second", woken.join(", "), left.unwrap_or_default());
        }
    }
}
