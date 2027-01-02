//! Listens to the microphone: for somebody calling the assistant, and to what the user says until they stop.
//! The microphone is open only while there is something to listen for, and what is heard stays on this computer.
use crate::{Event, name, voice};
use earshot::Detector;
use sherpa_onnx::{KeywordSpotter, KeywordSpotterConfig, OnlineStream};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const RATE: usize = 16_000;
/// The pieces of sound the name is looked for in.
const PIECE: usize = 1280;
/// The pieces of sound that are either speech or not.
const FRAME: usize = 256;
const FRAME_SECONDS: f32 = FRAME as f32 / RATE as f32;

/// Noticing the name too often does no harm, because the words are checked before it wakes.
const NAME_SCORE: f32 = 5.0;
const SURE_OF_NAME: f32 = 0.03;
const SURE_OF_SPEECH: f32 = 0.5;
/// Enough to start looking for the name, which is far more work than telling speech from silence.
/// At 0.1 any fan or hiss kept it looking. At 0.5 it still finds every name that it finds at 0.1.
const MAYBE_SPEECH: f32 = 0.5;
const KEPT_BEFORE_SPEECH: usize = RATE * 3 / 2;
const LOOKS_ON_AFTER_SPEECH: usize = RATE * 5 / 2;
/// The end of the name does not count as saying something.
const END_OF_NAME: f32 = 0.35;
/// Holds the greeting and the name. They are cut from the words later.
const KEPT_BEFORE_NAME: usize = RATE * 2;

const LEAST_SPEECH: f32 = 0.25;
const QUIET_AFTER_SPEECH: f32 = 1.3;
const PATIENCE: f32 = 7.0;
const LONGEST_TALK: f32 = 110.0;
/// He hears the end of his own voice when it is not filtered out.
const END_OF_HIS_VOICE: f32 = 0.35;
/// Speech of this length within `INTERRUPTS_WITHIN` makes him stop talking.
const INTERRUPTS_AFTER: f32 = 0.35;
const INTERRUPTS_WITHIN: f32 = 1.0;
/// What the filter leaves of his voice still sounds like speech, but is never nearly as loud as the user.
/// While both talk, the user comes through in bursts, so a few loud moments have to do.
const AS_LOUD_AS_THE_USER: f32 = 0.1;
const LOUD_FOR: f32 = 0.08;
const MICROPHONE_RETRY: Duration = Duration::from_secs(3);
/// The filter needs a moment before it can be listened to.
const FILTER_RETRY: Duration = Duration::from_millis(200);
const FILTER_TRIES: u32 = 15;

/// What the speakers play is taken out of what the microphone hears, by PipeWire's own filter.
const FILTERED: &str = "quick-assistant-ears";
const FILTER: &str = r#"
context.spa-libs = {
    audio.convert.* = audioconvert/libspa-audioconvert
    support.* = support/libspa-support
}
context.modules = [
    { name = libpipewire-module-rt flags = [ ifexists nofail ] }
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-echo-cancel
      args = {
          monitor.mode = true
          library.name = aec/libspa-aec-webrtc
          audio.channels = 1
          audio.position = [ MONO ]
          source.props = {
              node.name = quick-assistant-ears
              node.description = "Quick Assistant hears"
              priority.session = 1
          }
      }
    }
]
"#;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Until {
    /// The user lets go of the keys.
    Told,
    /// The user has said something and stopped.
    Quiet,
}

/// The assistant's name, and how it sounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Called {
    name: String,
    sounds: String,
}

impl Called {
    pub fn new(name: &str) -> Result<Self, String> {
        if !can_listen_for_name() {
            return Err(
                "The part that listens for my name is missing. Run the setup again.".into(),
            );
        }
        let dictionary =
            std::fs::read_to_string(model_folder().join(DICTIONARY)).unwrap_or_default();
        Ok(Self {
            name: name.to_owned(),
            sounds: name::sounds(name, &dictionary)?,
        })
    }
}

const MODEL: [&str; 4] = ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];
const DICTIONARY: &str = "words.txt";

fn model_folder() -> PathBuf {
    #[cfg(test)]
    return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/wake");
    #[cfg(not(test))]
    {
        crate::data_folder().join("wake")
    }
}

pub fn can_listen_for_name() -> bool {
    MODEL.iter().all(|file| model_folder().join(file).exists())
}

enum Input {
    Wake(Option<Called>),
    /// Whether the words around the noticed name were somebody calling.
    Checked(u64, Result<bool, String>),
    /// How many seconds it waits for the first word.
    Talk(Until, f32),
    /// The user and the assistant talk back and forth, or are done with that.
    Converse(bool),
    /// While he speaks, the user may talk over him.
    HeSpeaks(bool),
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

    /// Listens for this name all the time, or no longer.
    pub fn wake_on(&self, called: Option<Called>) {
        self.tell(Input::Wake(called));
    }

    pub fn start(&self, until: Until) {
        self.tell(Input::Talk(until, PATIENCE));
    }

    /// The next thing the user says in a conversation.
    pub fn listen_on(&self, patience: Duration) {
        self.tell(Input::Talk(Until::Quiet, patience.as_secs_f32()));
    }

    /// Meanwhile the microphone stays open, and his own voice is filtered out of what it hears.
    pub fn converse(&self, wanted: bool) {
        self.tell(Input::Converse(wanted));
    }

    pub fn he_speaks(&self, speaks: bool) {
        self.tell(Input::HeSpeaks(speaks));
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
    checks_started: u64,
    is_conversation: bool,
    filter: Option<Child>,
    filter_tries: u32,
    interruption: Option<Interruption>,
    /// When they last said something.
    users_loudness: f32,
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
            checks_started: 0,
            is_conversation: false,
            filter: None,
            filter_tries: 0,
            interruption: None,
            users_loudness: 0.0,
        }
    }

    fn run(mut self, inbox: &mpsc::Receiver<Input>) {
        loop {
            let input = match self.retry_at {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox
                    .recv()
                    .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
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
            Input::Wake(Some(called)) => match Watch::new(called) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => {
                    self.watch = None;
                    self.say(Event::CannotHear(format!(
                        "I cannot listen for my name: {error}"
                    )));
                }
            },
            Input::Checked(check, was_called) => self.checked(check, was_called),
            Input::Talk(until, patience) => {
                self.talk = Some(Talk {
                    patience,
                    counts_from: if self.is_conversation && self.filter.is_none() {
                        END_OF_HIS_VOICE
                    } else {
                        0.0
                    },
                    ..Talk::new(until)
                });
            }
            Input::Converse(wanted) if wanted != self.is_conversation => {
                self.is_conversation = wanted;
                (self.interruption, self.filter_tries) = (None, 0);
                // It opens again at once if it is needed, with the filter or without.
                self.close_microphone();
                if wanted {
                    self.start_filter();
                } else {
                    self.stop_filter();
                }
            }
            Input::Converse(_) => {}
            Input::HeSpeaks(speaks) => {
                self.interruption = (speaks && self.filter.is_some()).then(|| Interruption {
                    least_loudness: self.users_loudness * AS_LOUD_AS_THE_USER,
                    ..Interruption::default()
                });
            }
            Input::WaitForQuiet => {
                if let Some(talk) = &mut self.talk {
                    talk.until = Until::Quiet;
                }
            }
            Input::Finish => self.finish(),
            Input::Cancel => self.talk = None,
            Input::Sound(microphone, sound) if microphone == self.microphones_opened => {
                self.filter_tries = 0;
                self.hear(&sound)
            }
            Input::Closed(microphone) if microphone == self.microphones_opened => {
                self.close_microphone();
                if self.filter.is_some() {
                    self.filter_tries += 1;
                    self.retry_at = Some(Instant::now() + FILTER_RETRY);
                    if self.filter_tries >= FILTER_TRIES {
                        eprintln!("His own voice cannot be filtered out of the microphone.");
                        self.stop_filter();
                    }
                    return;
                }
                self.retry_at = Some(Instant::now() + MICROPHONE_RETRY);
                if self.talk.take().is_some() {
                    self.say(Event::CannotHear(
                        "I lost the microphone. Try again.".into(),
                    ));
                }
            }
            Input::Sound(..) | Input::Closed(_) => {}
        }
    }

    fn say(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn open_or_close_microphone(&mut self) {
        let may_wait = self.watch.is_some() || self.is_conversation;
        let is_needed =
            (self.talk.is_some() && self.filter.is_none()) || (may_wait && self.retry_at.is_none());
        if !is_needed {
            return self.close_microphone();
        }
        if self.microphone.is_some() {
            return;
        }
        self.retry_at = None;
        self.microphones_opened += 1;
        let format = [
            "--rate",
            "16000",
            "--channels",
            "1",
            "--format",
            "s16",
            "--raw",
            "-",
        ];
        let mut command = Command::new("pw-record");
        if self.filter.is_some() {
            let only_this = "{ node.dont-fallback = true, node.dont-reconnect = true }";
            command.args(["--target", FILTERED, "-P", only_this]);
        }
        command
            .args(format)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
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
                self.say(Event::CannotHear(format!(
                    "I could not open the microphone with pw-record: {error}"
                )));
            }
        }
    }

    fn start_filter(&mut self) {
        let file = self.folder.join("filter.conf");
        let started = std::fs::create_dir_all(&self.folder)
            .and_then(|()| std::fs::write(&file, FILTER))
            .and_then(|()| {
                Command::new("pipewire")
                    .arg("-c")
                    .arg(&file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            });
        self.filter = started
            .map_err(|error| eprintln!("Could not start the filter for his own voice: {error}"))
            .ok();
    }

    fn stop_filter(&mut self) {
        self.interruption = None;
        if let Some(mut filter) = self.filter.take() {
            let _ = filter.kill();
            let _ = filter.wait();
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
                _ if talk.is_checked_as.is_some() => {}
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
        let too_many = self.recent.len().saturating_sub(KEPT_BEFORE_NAME);
        self.recent.drain(..too_many);
        if let Some(interruption) = &mut self.interruption
            && interruption.hears(piece)
        {
            self.interruption = None;
            // What the user said until now belongs to it. They may have called him by his name.
            self.talk = Some(Talk {
                sound: self.recent.drain(..).collect(),
                woken_by: self.watch.as_ref().map(|watch| watch.called.name.clone()),
                spoken: LEAST_SPEECH,
                ..Talk::new(Until::Quiet)
            });
            return self.say(Event::Interrupted);
        }
        if self
            .watch
            .as_mut()
            .is_some_and(|watch| watch.notices_name(piece))
        {
            self.check();
        }
    }

    /// The name was noticed. What follows is recorded while its words are checked, so nothing is missed.
    fn check(&mut self) {
        let Some(name) = self.watch.as_ref().map(|watch| watch.called.name.clone()) else {
            return;
        };
        self.checks_started += 1;
        let sound: Vec<i16> = self.recent.drain(..).collect();
        self.talk = Some(Talk {
            sound: sound.clone(),
            woken_by: Some(name.clone()),
            is_checked_as: Some(self.checks_started),
            counts_from: END_OF_NAME,
            ..Talk::new(Until::Quiet)
        });
        let (check, folder, own) = (self.checks_started, self.folder.clone(), self.own.clone());
        std::thread::spawn(move || {
            own.send(Input::Checked(
                check,
                voice::is_call(&sound, &name, &folder),
            ))
        });
    }

    fn checked(&mut self, check: u64, was_called: Result<bool, String>) {
        let Some(mut talk) = self.talk.take_if(|talk| talk.is_checked_as == Some(check)) else {
            return;
        };
        match was_called {
            Ok(true) => {
                talk.is_checked_as = None;
                self.talk = Some(talk);
                // Whoever is told may not want it, and then cancels.
                self.say(Event::Woken);
            }
            Ok(false) => {
                let since: Vec<i16> = talk
                    .sound
                    .drain(talk.sound.len() - talk.heard_samples()..)
                    .collect();
                self.recent.extend(talk.sound);
                for piece in since.as_chunks::<PIECE>().0 {
                    self.hear_piece(piece);
                }
            }
            Err(problem) => self.say(Event::CannotHear(problem)),
        }
    }

    fn finish(&mut self) {
        let Some(talk) = self.talk.take() else { return };
        self.users_loudness = talk.loudness();
        if let Some(watch) = &mut self.watch {
            watch.forget();
        }
        self.say(Event::TalkEnded);
        let (folder, events) = (self.folder.clone(), self.events.clone());
        std::thread::spawn(move || {
            let _ = events.send(
                match voice::words_in(&talk.sound, talk.woken_by.as_deref(), &folder) {
                    Ok(words) => Event::Heard(words),
                    Err(problem) => Event::CannotHear(problem),
                },
            );
        });
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.close_microphone();
        self.stop_filter();
    }
}

fn pass_on(sound: Option<impl Read>, number: u64, own: &mpsc::Sender<Input>) {
    let Some(mut sound) = sound else { return };
    let (mut bytes, mut filled) = ([0; PIECE * 2], 0);
    while let Ok(count @ 1..) = sound.read(&mut bytes[filled..]) {
        filled += count;
        let whole = filled / 2 * 2;
        let samples = bytes[..whole]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        bytes.copy_within(whole..filled, 0);
        filled -= whole;
        if own.send(Input::Sound(number, samples)).is_err() {
            return;
        }
    }
    let _ = own.send(Input::Closed(number));
}

fn speech_in(detector: &mut Detector, piece: &[i16]) -> impl Iterator<Item = f32> {
    piece
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| detector.predict(&frame[..]).as_f32())
}

fn loudness(sound: &[i16]) -> f32 {
    let squares: f32 = sound.iter().map(|sample| f32::from(*sample).powi(2)).sum();
    (squares / sound.len().max(1) as f32).sqrt()
}

/// Looks for the name, but only while somebody seems to be speaking.
struct Watch {
    called: Called,
    spotter: KeywordSpotter,
    stream: OnlineStream,
    speech: Detector,
    before: VecDeque<i16>,
    looks_on_for: usize,
}

impl Watch {
    fn new(called: Called) -> Result<Self, String> {
        let [encoder, decoder, joiner, tokens] =
            MODEL.map(|file| Some(model_folder().join(file).to_string_lossy().into_owned()));
        let mut config = KeywordSpotterConfig {
            keywords_score: NAME_SCORE,
            keywords_threshold: SURE_OF_NAME,
            keywords_buf: Some(called.sounds.clone()),
            ..KeywordSpotterConfig::default()
        };
        let model = &mut config.model_config;
        (
            model.transducer.encoder,
            model.transducer.decoder,
            model.transducer.joiner,
        ) = (encoder, decoder, joiner);
        (model.tokens, model.num_threads) = (tokens, 1);
        let spotter =
            KeywordSpotter::create(&config).ok_or("its files do not work. Run the setup again.")?;
        let stream = spotter.create_stream();
        Ok(Self {
            called,
            spotter,
            stream,
            speech: Detector::default(),
            before: VecDeque::new(),
            looks_on_for: 0,
        })
    }

    fn forget(&mut self) {
        self.stream = self.spotter.create_stream();
        self.speech.reset();
        self.before.clear();
        self.looks_on_for = 0;
    }

    fn notices_name(&mut self, piece: &[i16]) -> bool {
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
        let sound: Vec<f32> = self
            .before
            .drain(..)
            .map(|sample| f32::from(sample) / 32768.0)
            .collect();
        self.stream.accept_waveform(RATE as i32, &sound);
        let mut is_noticed = false;
        while !is_noticed && self.spotter.is_ready(&self.stream) {
            self.spotter.decode(&self.stream);
            is_noticed = self
                .spotter
                .get_result(&self.stream)
                .is_some_and(|found| !found.keyword.is_empty());
        }
        if is_noticed {
            // Or the same words would be noticed again.
            self.forget();
        } else if self.looks_on_for == 0 {
            self.stream = self.spotter.create_stream();
        }
        is_noticed
    }
}

/// Notices that the user talks while he does.
#[derive(Default)]
struct Interruption {
    speech: Detector,
    least_loudness: f32,
    /// How loud each of the last moments was, or 0 without speech.
    lately: VecDeque<f32>,
}

impl Interruption {
    fn hears(&mut self, piece: &[i16]) -> bool {
        let frames = piece.as_chunks::<FRAME>().0.iter();
        let heard = speech_in(&mut self.speech, piece).zip(frames);
        self.lately.extend(heard.map(|(score, frame)| {
            if score > SURE_OF_SPEECH {
                loudness(frame).max(1.0)
            } else {
                0.0
            }
        }));
        let most = (INTERRUPTS_WITHIN / FRAME_SECONDS) as usize;
        let too_many = self.lately.len().saturating_sub(most);
        self.lately.drain(..too_many);
        let lasts = |least: f32| {
            let moments = self.lately.iter().filter(|loud| **loud >= least).count();
            moments as f32 * FRAME_SECONDS
        };
        lasts(1.0) >= INTERRUPTS_AFTER && lasts(self.least_loudness.max(1.0)) >= LOUD_FOR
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
    patience: f32,
    /// How loud each moment of speech was.
    loud: Vec<f32>,
    /// The name that was called.
    woken_by: Option<String>,
    /// The number of the check that is still running, on whether it was called at all.
    is_checked_as: Option<u64>,
    counts_from: f32,
}

impl Talk {
    fn new(until: Until) -> Self {
        let speech = Detector::default();
        Self {
            until,
            sound: vec![],
            speech,
            heard: 0.0,
            spoken: 0.0,
            quiet: 0.0,
            patience: PATIENCE,
            loud: vec![],
            woken_by: None,
            is_checked_as: None,
            counts_from: 0.0,
        }
    }

    /// Of the usual word, neither a cough nor a whisper.
    fn loudness(&self) -> f32 {
        let mut loud = self.loud.clone();
        loud.sort_by(f32::total_cmp);
        loud.get(loud.len() / 2).copied().unwrap_or_default()
    }

    /// How much of the sound came after the talk began.
    fn heard_samples(&self) -> usize {
        ((self.heard / FRAME_SECONDS).round() as usize * FRAME).min(self.sound.len())
    }

    fn hear(&mut self, piece: &[i16]) -> Outcome {
        self.sound.extend(piece);
        let frames = piece.as_chunks::<FRAME>().0.iter();
        for (score, frame) in speech_in(&mut self.speech, piece).zip(frames) {
            self.heard += FRAME_SECONDS;
            if score < SURE_OF_SPEECH {
                self.quiet += FRAME_SECONDS;
            } else if self.heard > self.counts_from {
                self.spoken += FRAME_SECONDS;
                self.quiet = 0.0;
                self.loud.push(loudness(frame));
            }
        }
        let has_spoken = self.spoken >= LEAST_SPEECH;
        let waits = self.until == Until::Quiet && self.is_checked_as.is_none();
        if waits && !has_spoken && self.quiet >= QUIET_AFTER_SPEECH {
            // That was a cough or a door. Silence before the first word is not worth keeping.
            self.spoken = 0.0;
            let too_many = self.sound.len().saturating_sub(KEPT_BEFORE_SPEECH);
            if self.woken_by.is_none() {
                self.sound.drain(..too_many);
            }
        }
        let is_done = self.until == Until::Quiet && has_spoken && self.quiet >= QUIET_AFTER_SPEECH;
        if is_done || self.heard >= LONGEST_TALK {
            Outcome::Finished
        } else if self.until == Until::Quiet
            && !has_spoken
            && self.heard >= self.patience
            && self.quiet >= QUIET_AFTER_SPEECH
        {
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
        let pieces = (0..1000)
            .position(|_| talk.hear(&silence) != Outcome::GoesOn)
            .unwrap();
        let seconds = (pieces + 1) as f32 * PIECE as f32 / RATE as f32;
        assert!(
            (PATIENCE..PATIENCE + 0.2).contains(&seconds),
            "gave up after {seconds} s"
        );
    }

    #[test]
    fn stops_soon_after_the_last_word() {
        let mut talk = Talk {
            spoken: 1.0,
            ..Talk::new(Until::Quiet)
        };
        let pieces = (0..1000)
            .position(|_| talk.hear(&[0; PIECE]) == Outcome::Finished)
            .unwrap();
        let seconds = (pieces + 1) as f32 * PIECE as f32 / RATE as f32;
        assert!(
            (QUIET_AFTER_SPEECH..QUIET_AFTER_SPEECH + 0.2).contains(&seconds),
            "stopped after {seconds} s"
        );
    }

    #[test]
    fn waits_a_minute_in_a_conversation_and_keeps_only_the_end_of_the_silence() {
        let mut talk = Talk {
            patience: 60.0,
            ..Talk::new(Until::Quiet)
        };
        let pieces = |seconds: usize| seconds * RATE / PIECE;
        assert!((0..pieces(59)).all(|_| talk.hear(&[0; PIECE]) == Outcome::GoesOn));
        assert!(talk.sound.len() <= KEPT_BEFORE_SPEECH + PIECE);
        assert!((0..pieces(2)).any(|_| talk.hear(&[0; PIECE]) == Outcome::Nothing));
    }

    #[test]
    fn a_held_key_does_not_end_by_itself() {
        let mut talk = Talk {
            spoken: 1.0,
            ..Talk::new(Until::Told)
        };
        assert!((0..300).all(|_| talk.hear(&[0; PIECE]) == Outcome::GoesOn));
    }

    #[test]
    fn silence_is_not_the_name() {
        let mut watch = Watch::new(Called::new("Assistant").unwrap()).unwrap();
        assert!((0..20).all(|_| !watch.notices_name(&[0; PIECE])));
    }

    #[test]
    fn a_noisy_room_does_not_keep_it_looking() {
        let mut watch = Watch::new(Called::new("Assistant").unwrap()).unwrap();
        let mut random = 1_u32;
        let pieces = 20 * RATE / PIECE;
        let looked = (0..pieces).filter(|_| {
            let hiss = std::array::from_fn::<i16, PIECE, _>(|_| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (random >> 16) as i16 / 300
            });
            watch.notices_name(&hiss);
            watch.looks_on_for > 0
        });
        let looked = looked.count();
        assert!(looked * 5 < pieces, "looked at {looked} of {pieces} pieces");
    }

    /// Plays recordings (16 kHz, one channel, no header), each followed by silence, and says what was noticed:
    /// `NAME=Luna RECORDINGS="a.s16 b.s16" cargo test --release try_recordings -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn try_recordings() {
        let name = std::env::var("NAME").unwrap();
        let folder =
            std::env::temp_dir().join(format!("quick-assistant-ears-{}", std::process::id()));
        let mut watch = Watch::new(Called::new(&name).unwrap()).unwrap();
        for file in std::env::var("RECORDINGS").unwrap().split_whitespace() {
            let bytes = std::fs::read(file).unwrap();
            let mut sound: Vec<i16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect();
            sound.extend([0; RATE]);
            watch.forget();
            let (mut noticed, mut work) = (vec![], Duration::ZERO);
            for (at, piece) in sound.as_chunks::<PIECE>().0.iter().enumerate() {
                let started = Instant::now();
                let is_noticed = watch.notices_name(piece);
                work += started.elapsed();
                if is_noticed {
                    let end = (at + 1) * PIECE;
                    let sound = &sound[end.saturating_sub(KEPT_BEFORE_NAME)..end];
                    let is_call = voice::is_call(sound, &name, &folder).unwrap();
                    noticed.push(if is_call { "CALLED" } else { "refused" });
                }
            }
            let work = work.as_secs_f32() * 1000.0 / (sound.len() as f32 / RATE as f32);
            println!("{file} {} work {work:.1}", noticed.join(","));
        }
    }
}
