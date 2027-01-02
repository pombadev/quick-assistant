//! Reads answers aloud. The voice is loaded for each answer and let go after it, so being silent costs nothing.
use crate::{Event, data_folder};
use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKittenModelConfig,
    OfflineTtsModelConfig, OfflineTtsVitsModelConfig,
};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

const SOUND_MAKER: &str = "voice.onnx";
/// The signs for sounds that the voice has learned, one on each line.
const SIGNS: &str = "tokens.txt";
/// How each of the Kitten voices sounds. Alba has no such file, she is alone in hers.
const KITTENS: &str = "voices.bin";
const MOST_LETTERS: usize = 600;
/// With about 500 at once, the Kitten voices end the whole program.
const MOST_SIGNS: usize = 250;
const THE_REST: &str = "The rest is in the box.";
/// How long each position of his mouth lasts.
const BEAT: Duration = Duration::from_millis(40);
/// From giving sound to the player until it can be heard.
const UNTIL_HEARD: Duration = Duration::from_millis(80);
/// Softer than this is a pause, compared to the loudest part of the sentence.
const PAUSE: f32 = 0.06;
const LOUDEST: f32 = 0.9;
const MOST_LOUDER: f32 = 4.0;

/// Alba is from Piper, all others are from Kitten and share their files.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Voice {
    #[default]
    Alba,
    Jasper,
    Bruno,
    Hugo,
    Leo,
    Bella,
    Luna,
    Rosie,
    Kiki,
}

impl Voice {
    pub const ALL: [Self; 9] = [
        Self::Alba,
        Self::Jasper,
        Self::Bruno,
        Self::Hugo,
        Self::Leo,
        Self::Bella,
        Self::Luna,
        Self::Rosie,
        Self::Kiki,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Alba => "Alba",
            Self::Jasper => "Jasper",
            Self::Bruno => "Bruno",
            Self::Hugo => "Hugo",
            Self::Leo => "Leo",
            Self::Bella => "Bella",
            Self::Luna => "Luna",
            Self::Rosie => "Rosie",
            Self::Kiki => "Kiki",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|voice| voice.name() == name)
    }

    pub fn is_installed(self) -> bool {
        let files: &[&str] = match self.place_among_kittens() {
            Some(_) => &[SOUND_MAKER, SIGNS, KITTENS],
            None => &[SOUND_MAKER, SIGNS],
        };
        files.iter().all(|file| self.folder().join(file).exists())
    }

    /// This one or, if its files are missing, another one that can speak.
    fn or_another(self) -> Option<Self> {
        let all = std::iter::once(self).chain(Self::ALL);
        all.into_iter().find(|voice| voice.is_installed())
    }

    fn folder(self) -> PathBuf {
        data_folder().join(match self {
            Self::Alba => "voice",
            _ => "kitten",
        })
    }

    /// Their order in the file with all of them.
    fn place_among_kittens(self) -> Option<i32> {
        match self {
            Self::Alba => None,
            Self::Jasper => Some(0),
            Self::Bella => Some(1),
            Self::Bruno => Some(2),
            Self::Luna => Some(3),
            Self::Hugo => Some(4),
            Self::Rosie => Some(5),
            Self::Leo => Some(6),
            Self::Kiki => Some(7),
        }
    }

    /// How it was taught to say its words.
    fn accent(self) -> &'static str {
        match self {
            Self::Alba => "en-gb-x-rp",
            _ => "en-us",
        }
    }

    /// How many samples make a second.
    fn rate(self) -> usize {
        match self {
            Self::Alba => 22_050,
            _ => 24_000,
        }
    }
}

/// Something being said. Dropping it makes him quiet at once.
pub struct Speech {
    pub number: u64,
    player: Arc<Mutex<Child>>,
    lips: Arc<Mutex<Lips>>,
    /// None when nothing more will come.
    sentences: Option<mpsc::Sender<Vec<Clause>>>,
    /// The answer as far as it was there, and how many sentences of it were passed on.
    answer: String,
    passed_on: usize,
}

/// How far his mouth is open at each moment, worked out from the sound.
#[derive(Default)]
struct Lips {
    began: Option<Instant>,
    /// From 0 to 1, one for each `BEAT`.
    open: Vec<f32>,
}

impl Lips {
    /// For a sentence that is given to the player now.
    fn add(&mut self, sound: &[i16], rate: usize, now: Instant) {
        let began = *self.began.get_or_insert(now);
        let passed = ((now - began).as_secs_f32() / BEAT.as_secs_f32()) as usize;
        if passed > self.open.len() {
            self.open.resize(passed, 0.0);
        }
        self.open.extend(openings(sound, rate));
    }

    /// None while there is nothing to be heard.
    fn at(&self, now: Instant) -> Option<f32> {
        let heard_for = (now - self.began?).checked_sub(UNTIL_HEARD)?;
        let beat = (heard_for.as_secs_f32() / BEAT.as_secs_f32()) as usize;
        self.open.get(beat).copied()
    }
}

fn openings(sound: &[i16], rate: usize) -> Vec<f32> {
    let loudness = |part: &[i16]| {
        let squares: f32 = part.iter().map(|sample| f32::from(*sample).powi(2)).sum();
        (squares / part.len() as f32).sqrt()
    };
    let beat = (rate as f32 * BEAT.as_secs_f32()) as usize;
    let loud: Vec<f32> = sound.chunks(beat).map(loudness).collect();
    let loudest = loud.iter().copied().fold(1.0, f32::max);
    let open = |loud: f32| match loud / loudest {
        part if part < PAUSE => 0.0,
        part => part.sqrt(),
    };
    loud.into_iter().map(open).collect()
}

impl Speech {
    /// None if there is nothing to speak with. Tells `Event::SaidAll` when he is done.
    pub fn start(voice: Voice, number: u64, events: Sender<Event>) -> Option<Self> {
        let voice = voice.or_another()?;
        let (sentences, to_say) = mpsc::channel::<Vec<Clause>>();
        let mut speaker = Speaker::new(voice);
        let mut player = Command::new("pw-play")
            .args(["--rate", &voice.rate().to_string()])
            .args(["--channels", "1", "--format", "s16"])
            .args(["--raw", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| eprintln!("Could not start pw-play to speak: {error}"))
            .ok()?;
        let (mut sound, mut end) = (player.stdin.take()?, player.stdout.take()?);
        let player = Arc::new(Mutex::new(player));
        let played_by = player.clone();
        let lips = Arc::new(Mutex::new(Lips::default()));
        let moved_by = lips.clone();
        std::thread::spawn(move || {
            for sentence in to_say {
                let spoken = match speaker.say(&sentence) {
                    Ok(spoken) => spoken,
                    Err(problem) => {
                        eprintln!("Could not read an answer aloud: {problem}");
                        break;
                    }
                };
                let mut lips = moved_by.lock().unwrap_or_else(PoisonError::into_inner);
                lips.add(&spoken, voice.rate(), Instant::now());
                drop(lips);
                let spoken: Vec<u8> = spoken.into_iter().flat_map(i16::to_le_bytes).collect();
                if sound.write_all(&spoken).is_err() {
                    // The player is gone, because he has to be quiet.
                    break;
                }
            }
            drop((speaker, sound));
            give_memory_back();
            // It says nothing, but this lasts until it has played everything.
            let _ = end.read_to_end(&mut vec![]);
            let mut player = played_by.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = player.wait();
            let _ = events.send(Event::SaidAll(number));
        });
        Some(Self {
            number,
            player,
            lips,
            sentences: Some(sentences),
            answer: String::new(),
            passed_on: 0,
        })
    }

    pub fn say(&self, words: &str) {
        for sentence in sentences(&speakable(words)) {
            self.pass_on(sentence);
        }
    }

    /// Says what is new in an answer that is still being written. Only whole sentences, until `is_whole`.
    pub fn follow(&mut self, answer: &str, is_whole: bool) {
        if !answer.starts_with(&self.answer) {
            self.passed_on = 0;
        }
        self.answer = answer.to_owned();
        for sentence in ready(answer, is_whole).into_iter().skip(self.passed_on) {
            self.pass_on(sentence);
            self.passed_on += 1;
        }
    }

    /// The answer is not complete yet.
    pub fn goes_on(&self) -> bool {
        self.sentences.is_some()
    }

    /// What of the answer may have been heard until now.
    pub fn said_lately(&self) -> &str {
        &self.answer
    }

    fn pass_on(&self, sentence: Vec<Clause>) {
        if let Some(sentences) = &self.sentences {
            let _ = sentences.send(sentence);
        }
    }

    /// Nothing more will come, so he is done after what he has to say now.
    pub fn end(&mut self) {
        self.sentences = None;
    }

    /// How far his mouth is open right now, from 0 to 1. None when he is done.
    pub fn mouth(&self) -> Option<f32> {
        let lips = self.lips.lock().unwrap_or_else(PoisonError::into_inner);
        lips.at(Instant::now())
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        let mut player = self.player.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = player.kill();
    }
}

/// Without this, most of what the voice needed stays with this program, unused.
fn give_memory_back() {
    unsafe extern "C" {
        safe fn malloc_trim(keep: usize) -> std::ffi::c_int;
    }
    malloc_trim(0);
}

struct Speaker {
    voice: Voice,
    loaded: Option<(OfflineTts, HashSet<char>)>,
}

impl Speaker {
    /// Loads the voice only when it has to say something.
    fn new(voice: Voice) -> Self {
        Self {
            voice,
            loaded: None,
        }
    }

    fn load(voice: Voice) -> Result<(OfflineTts, HashSet<char>), String> {
        let folder = voice.folder();
        let path = |file: &str| folder.join(file).to_string_lossy().into_owned();
        let signs = std::fs::read_to_string(path(SIGNS)).map_err(|e| e.to_string())?;
        let mut model = OfflineTtsModelConfig {
            num_threads: 2,
            ..OfflineTtsModelConfig::default()
        };
        let (maker, known_signs) = (Some(path(SOUND_MAKER)), Some(path(SIGNS)));
        if voice.place_among_kittens().is_some() {
            model.kitten = OfflineTtsKittenModelConfig {
                model: maker,
                tokens: known_signs,
                voices: Some(path(KITTENS)),
                ..OfflineTtsKittenModelConfig::default()
            };
        } else {
            model.vits = OfflineTtsVitsModelConfig {
                model: maker,
                tokens: known_signs,
                noise_scale: 0.5,
                noise_scale_w: 0.333,
                ..OfflineTtsVitsModelConfig::default()
            };
        }
        let config = OfflineTtsConfig {
            model,
            max_num_sentences: 1,
            silence_scale: 1.0,
            ..OfflineTtsConfig::default()
        };
        let voice = OfflineTts::create(&config).ok_or("the voice does not work")?;
        Ok((
            voice,
            signs
                .lines()
                .filter_map(|line| line.chars().next())
                .collect(),
        ))
    }

    /// The sound of one sentence, as the player wants it.
    fn say(&mut self, sentence: &[Clause]) -> Result<Vec<i16>, String> {
        if self.loaded.is_none() {
            self.loaded = Some(Self::load(self.voice)?);
        }
        let (voice, signs) = self.loaded.as_ref().ok_or("there is no voice")?;
        let mut sounds = String::new();
        for clause in sentence {
            sounds.push_str(&sounds_of(&clause.words, self.voice.accent())?);
            sounds.push(clause.mark);
            sounds.push(' ');
        }
        let sounds: Vec<char> = sounds
            .trim_end()
            .chars()
            .filter(|sign| signs.contains(sign))
            .collect();
        let mut samples = vec![];
        for part in short_parts(&sounds) {
            let config = GenerationConfig {
                sid: self.voice.place_among_kittens().unwrap_or(0),
                phoneme_codepoints: Some(vec![part.iter().map(|sign| *sign as i32).collect()]),
                ..GenerationConfig::default()
            };
            let spoken = voice
                .generate_with_config("", &config, None::<fn(&[f32], f32) -> bool>)
                .ok_or("the voice made no sound")?;
            samples.extend_from_slice(spoken.samples());
        }
        Ok(for_player(&samples))
    }
}

/// Cuts after a pause if there is one, or else between two words.
fn short_parts(mut sounds: &[char]) -> Vec<&[char]> {
    let mut parts = vec![];
    while sounds.len() > MOST_SIGNS {
        let start = &sounds[..MOST_SIGNS];
        let pause = start
            .windows(2)
            .rposition(|two| ",;:".contains(two[0]) && two[1] == ' ');
        let gap = pause
            .map(|mark| mark + 1)
            .or_else(|| start.iter().rposition(|sign| *sign == ' '))
            .filter(|gap| *gap > 0);
        let (part, rest) = sounds.split_at(gap.unwrap_or(MOST_SIGNS));
        parts.push(part);
        sounds = rest;
    }
    parts.push(sounds);
    parts
}

/// Some sentences come out softer than others.
fn for_player(samples: &[f32]) -> Vec<i16> {
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let louder = (LOUDEST / peak.max(1e-3)).min(MOST_LOUDER);
    samples
        .iter()
        .map(|sample| (sample * louder * 32767.0) as i16)
        .collect()
}

/// espeak-ng only writes down how the words sound. It says nothing itself.
fn sounds_of(words: &str, accent: &str) -> Result<String, String> {
    let told = Command::new("espeak-ng")
        .args(["-q", "--ipa", "-v", accent, "--", words])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("espeak-ng does not start: {error}"))?;
    let written = String::from_utf8_lossy(&told.stdout);
    let (mut sounds, mut is_language) = (String::new(), false);
    for sign in written.trim().chars() {
        match sign {
            // Which language the next part is in.
            '(' => is_language = true,
            ')' => is_language = false,
            _ if is_language => {}
            '\n' => sounds.push(' '),
            _ => sounds.push(sign),
        }
    }
    Ok(sounds)
}

/// Words that are said without a pause, and the mark after them.
#[derive(Debug, PartialEq)]
struct Clause {
    words: String,
    mark: char,
}

/// Whether there is anything to say of this answer yet.
pub fn has_something(answer: &str, is_whole: bool) -> bool {
    !ready(answer, is_whole).is_empty()
}

fn ready(answer: &str, is_whole: bool) -> Vec<Vec<Clause>> {
    let end = if is_whole {
        answer.len()
    } else {
        let ends_sentence = |two: &[u8]| ".!?".contains(two[0] as char) && two[1] == b' ';
        let sentence = answer.as_bytes().windows(2).rposition(ends_sentence);
        let line = answer.rfind('\n');
        let end = sentence.max(line).map_or(0, |last| last + 1);
        // The address of a link is not said, so it has to be complete.
        match answer[..end].rfind("](") {
            Some(link) if !answer[link..end].contains(')') => {
                answer[..link].rfind('\n').map_or(0, |last| last + 1)
            }
            _ => end,
        }
    };
    sentences(&speakable(&answer[..end]))
}

fn sentences(text: &str) -> Vec<Vec<Clause>> {
    let (mut all, mut sentence, mut words) = (vec![], vec![], String::new());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let ends_here = letters.peek().is_none_or(|next| next.is_whitespace());
        if !(ends_here && ".,;:!?".contains(letter)) {
            words.push(letter);
            continue;
        }
        let said = std::mem::take(&mut words);
        if said.chars().any(char::is_alphanumeric) {
            sentence.push(Clause {
                words: said.trim().to_owned(),
                mark: letter,
            });
        }
        if ".!?".contains(letter) && !sentence.is_empty() {
            all.push(std::mem::take(&mut sentence));
        }
    }
    all
}

/// What is worth hearing of an answer: no code, no addresses, no signs that only change how it looks.
fn speakable(answer: &str) -> String {
    let mut spoken = String::new();
    let mut is_code = false;
    for line in answer.lines().map(str::trim) {
        if line.starts_with("```") {
            is_code = !is_code;
            continue;
        }
        let line = if is_code { String::new() } else { plain(line) };
        for sentence in line.split_inclusive(". ") {
            if spoken.chars().count() + sentence.chars().count() > MOST_LETTERS
                && !spoken.is_empty()
            {
                spoken.push_str(THE_REST);
                return spoken;
            }
            spoken.push_str(sentence);
        }
        if !line.is_empty() {
            spoken.push(' ');
        }
    }
    spoken.trim_end().to_owned()
}

/// One line as somebody would read it out, with a mark at its end.
fn plain(line: &str) -> String {
    let line = line.trim_start_matches(['#', '>', '-', '*', '\u{2022}', ' ']);
    let mut words: Vec<String> = vec![];
    for word in without_link_targets(line).split_whitespace() {
        let address = word.trim_start_matches(['(', '<']);
        if address.starts_with("http://") || address.starts_with("https://") {
            let end = word.chars().last().filter(|last| ".,;:!?".contains(*last));
            words.push(format!(
                "a link{}",
                end.map(String::from).unwrap_or_default()
            ));
            continue;
        }
        let word: String = word
            .chars()
            .filter_map(|letter| match letter {
                '\u{2019}' => Some('\''),
                '\u{2013}' | '\u{2014}' => Some(','),
                '\u{2026}' => Some('.'),
                '_' | '|' => Some(' '),
                '*' | '`' | '#' | '~' | '"' => None,
                _ if letter.is_alphanumeric() || letter.is_ascii() => Some(letter),
                '\u{20ac}' | '\u{a3}' | '\u{b0}' => Some(letter),
                _ => None,
            })
            .collect();
        match words.last_mut() {
            // A dash on its own is a pause after the word before it.
            Some(before) if word == "," || word == "-" => before.push(','),
            _ if word.trim().is_empty() => {}
            _ => words.push(word),
        }
    }
    let mut line = words.join(" ");
    if !line.is_empty() && !line.ends_with(['.', '!', '?']) {
        line.truncate(line.trim_end_matches([',', ';', ':', ' ']).len());
        line.push('.');
    }
    line
}

/// `[the words](the address)` becomes `the words`.
fn without_link_targets(line: &str) -> String {
    let (mut kept, mut rest) = (String::new(), line);
    while let Some((before, after)) = rest.split_once("](") {
        let Some((_, after)) = after.split_once(')') else {
            break;
        };
        let (start, words) = before.rsplit_once('[').unwrap_or((before, ""));
        kept.push_str(start);
        kept.push_str(words);
        rest = after;
    }
    kept + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn his_mouth_follows_the_sound() {
        let rate = Voice::default().rate();
        let beat = (rate as f32 * BEAT.as_secs_f32()) as usize;
        let sound = [vec![0; beat * 5], vec![9000; beat * 5]].concat();
        let (mut lips, start) = (Lips::default(), Instant::now());
        assert_eq!(lips.at(start), None);
        lips.add(&sound, rate, start);
        let heard = start + UNTIL_HEARD;
        assert_eq!(lips.at(start), None, "the player needs a moment");
        assert_eq!(lips.at(heard + BEAT * 2), Some(0.0));
        assert_eq!(lips.at(heard + BEAT * 7), Some(1.0));
        assert_eq!(lips.at(heard + BEAT * 11), None, "he is done");
        lips.add(&sound, rate, start + BEAT * 20);
        assert_eq!(lips.at(heard + BEAT * 15), Some(0.0), "a late sentence");
        assert_eq!(lips.at(heard + BEAT * 27), Some(1.0));
    }

    #[test]
    fn says_what_a_person_would_read_out() {
        for (answer, spoken) in [
            (
                "**Done.** It is in `notes.txt`.",
                "Done. It is in notes.txt.",
            ),
            (
                "Three things:\n- bread\n- milk 🥛",
                "Three things. bread. milk.",
            ),
            ("See [the manual](https://a.b/c) now", "See the manual now."),
            (
                "It is at https://a.b/c, I think.",
                "It is at a link, I think.",
            ),
            (
                "Run this:\n```\nrm -r x\n```\nThat is all.",
                "Run this. That is all.",
            ),
            (
                "It\u{2019}s 20 \u{b0}C \u{2014} warm",
                "It's 20 \u{b0}C, warm.",
            ),
            ("", ""),
            ("```\nonly code\n```", ""),
        ] {
            assert_eq!(speakable(answer), spoken, "{answer}");
        }
    }

    #[test]
    fn a_long_answer_is_cut_after_a_sentence() {
        let spoken = speakable(&"This is one of many sentences. ".repeat(60));
        assert!(spoken.chars().count() <= MOST_LETTERS + THE_REST.len());
        assert!(
            spoken.ends_with(&format!("many sentences. {THE_REST}")),
            "{spoken}"
        );
    }

    #[test]
    fn pauses_come_where_the_marks_are() {
        let clause = |words: &str, mark| Clause {
            words: words.into(),
            mark,
        };
        assert_eq!(
            sentences("It costs 2.50, or 1,000 in all. Okay?"),
            [
                vec![clause("It costs 2.50", ','), clause("or 1,000 in all", '.')],
                vec![clause("Okay", '?')]
            ]
        );
        assert!(sentences("... !").is_empty());
    }

    /// Or he would say something twice, or leave it out.
    #[test]
    fn what_is_ready_early_stays_the_same_later() {
        let long = "One more sentence, as an example. ".repeat(40);
        for answer in [
            "You have 2 meetings. The first is at 9.30, with Sam! Shall I move it?",
            "**Three** things:\n1. Bread. And milk.\n2. [Tea](https://a.b/c. d)\n\nRun:\n```\nls. a\n```\nDone.",
            "It costs 2.50 \u{20ac}\u{2026} or more\u{2014}who knows? \u{1f44b} Bye",
            &long,
        ] {
            let whole = ready(answer, true);
            for (end, _) in answer.char_indices() {
                let early = ready(&answer[..end], false);
                assert!(whole.starts_with(&early), "{:?}", &answer[..end]);
            }
        }
        assert!(has_something("Yes. It", false) && !has_something("Yes, it", false));
    }

    #[test]
    fn a_long_sentence_is_said_in_parts() {
        let cut = |sounds: &str| -> Vec<String> {
            let sounds: Vec<char> = sounds.chars().collect();
            let parts = short_parts(&sounds);
            assert!(parts.iter().all(|part| part.len() <= MOST_SIGNS));
            assert_eq!(parts.concat(), sounds, "nothing is left out");
            parts.iter().map(|part| part.iter().collect()).collect()
        };
        assert_eq!(cut("həloʊ."), ["həloʊ."]);
        assert!(
            cut(&"wɜːd ".repeat(200))
                .iter()
                .all(|part| part.trim().ends_with('d'))
        );
        let with_pause = format!("{}, {}", "a ".repeat(50).trim(), "b ".repeat(120));
        assert!(cut(&with_pause)[0].ends_with("a,"));
        assert_eq!(cut(&"a".repeat(600)).len(), 3);
        cut(&format!(" {}", "a".repeat(600)));
    }

    #[test]
    fn soft_sentences_become_louder_but_silence_stays_silent() {
        let loudest = |sound: Vec<i16>| sound.into_iter().max().unwrap();
        assert!(loudest(for_player(&[0.0, 0.3, -0.2])) > 29000);
        assert!(loudest(for_player(&[2.0, -1.0])) < 29600);
        assert_eq!(loudest(for_player(&[0.0; 4])), 0);
    }

    /// Writes what he says to a sound file:
    /// `VOICE=Bruno SAY="Hello." SPOKEN=/some/file.s16 cargo test --release try_voice -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn try_voice() {
        let [voice, words, file] =
            ["VOICE", "SAY", "SPOKEN"].map(|name| std::env::var(name).unwrap());
        let voice = Voice::from_name(&voice).unwrap();
        let mut speaker = Speaker::new(voice);
        let mut spoken = vec![];
        for sentence in sentences(&speakable(&words)) {
            let began = std::time::Instant::now();
            let sound = speaker.say(&sentence).unwrap();
            println!(
                "{:.1} s of speech in {:.2} s",
                sound.len() as f32 / voice.rate() as f32,
                began.elapsed().as_secs_f32()
            );
            spoken.extend(sound.into_iter().flat_map(i16::to_le_bytes));
        }
        std::fs::write(file, spoken).unwrap();
    }
}
