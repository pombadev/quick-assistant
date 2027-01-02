//! Reads answers aloud. The voice is loaded for each answer and let go after it, so being silent costs nothing.
use crate::data_folder;
use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig,
    OfflineTtsVitsModelConfig,
};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

const VOICE: &str = "voice.onnx";
/// The signs for sounds that the voice has learned, one on each line.
const SIGNS: &str = "tokens.txt";
/// How the voice was taught to say its words.
const ACCENT: &str = "en-gb-x-rp";
const MOST_LETTERS: usize = 600;
const THE_REST: &str = "The rest is in the box.";
const LOUDEST: f32 = 0.9;
const MOST_LOUDER: f32 = 4.0;

fn folder() -> PathBuf {
    data_folder().join("voice")
}

pub fn can_speak() -> bool {
    [VOICE, SIGNS]
        .iter()
        .all(|file| folder().join(file).exists())
}

/// Something being said. Dropping it makes him quiet at once.
pub struct Speech {
    player: Arc<Mutex<Child>>,
}

impl Speech {
    /// None if there is nothing to say, or nothing to say it with.
    pub fn say(answer: &str) -> Option<Self> {
        let sentences = sentences(&speakable(answer));
        if sentences.is_empty() {
            return None;
        }
        let mut voice = Voice::load_later(folder());
        let mut player = Command::new("pw-play")
            .args(["--rate", "22050", "--channels", "1", "--format", "s16"])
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
        std::thread::spawn(move || {
            for sentence in &sentences {
                let spoken = match voice.say(sentence) {
                    Ok(spoken) => spoken,
                    Err(problem) => {
                        eprintln!("Could not read an answer aloud: {problem}");
                        break;
                    }
                };
                if sound.write_all(&spoken).is_err() {
                    // The player is gone, because he has to be quiet.
                    break;
                }
            }
            drop((voice, sound));
            give_memory_back();
            // It says nothing, but this lasts until it has played everything.
            let _ = end.read_to_end(&mut vec![]);
            let mut player = played_by.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = player.wait();
        });
        Some(Self { player })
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

struct Voice {
    folder: PathBuf,
    loaded: Option<(OfflineTts, HashSet<char>)>,
}

impl Voice {
    fn load_later(folder: PathBuf) -> Self {
        Self {
            folder,
            loaded: None,
        }
    }

    fn load(folder: &Path) -> Result<(OfflineTts, HashSet<char>), String> {
        let path = |file: &str| folder.join(file).to_string_lossy().into_owned();
        let signs = std::fs::read_to_string(path(SIGNS)).map_err(|e| e.to_string())?;
        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                vits: OfflineTtsVitsModelConfig {
                    model: Some(path(VOICE)),
                    tokens: Some(path(SIGNS)),
                    noise_scale: 0.5,
                    noise_scale_w: 0.333,
                    ..OfflineTtsVitsModelConfig::default()
                },
                num_threads: 2,
                ..OfflineTtsModelConfig::default()
            },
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
    fn say(&mut self, sentence: &[Clause]) -> Result<Vec<u8>, String> {
        if self.loaded.is_none() {
            self.loaded = Some(Self::load(&self.folder)?);
        }
        let (voice, signs) = self.loaded.as_ref().ok_or("there is no voice")?;
        let mut sounds = String::new();
        for clause in sentence {
            sounds.push_str(&sounds_of(&clause.words)?);
            sounds.push(clause.mark);
            sounds.push(' ');
        }
        let sounds = sounds
            .trim_end()
            .chars()
            .filter(|sign| signs.contains(sign));
        let config = GenerationConfig {
            phoneme_codepoints: Some(vec![sounds.map(|sign| sign as i32).collect()]),
            ..GenerationConfig::default()
        };
        let spoken = voice
            .generate_with_config("", &config, None::<fn(&[f32], f32) -> bool>)
            .ok_or("the voice made no sound")?;
        Ok(for_player(spoken.samples()))
    }
}

/// Some sentences come out softer than others.
fn for_player(samples: &[f32]) -> Vec<u8> {
    let peak = samples
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let louder = (LOUDEST / peak.max(1e-3)).min(MOST_LOUDER);
    let loud = samples
        .iter()
        .map(|sample| (sample * louder * 32767.0) as i16);
    loud.flat_map(i16::to_le_bytes).collect()
}

/// espeak-ng only writes down how the words sound. It says nothing itself.
fn sounds_of(words: &str) -> Result<String, String> {
    let told = Command::new("espeak-ng")
        .args(["-q", "--ipa", "-v", ACCENT, "--", words])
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

    #[test]
    fn soft_sentences_become_louder_but_silence_stays_silent() {
        let loudest = |sound: Vec<u8>| {
            let samples = sound
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b));
            samples.max().unwrap()
        };
        assert!(loudest(for_player(&[0.0, 0.3, -0.2])) > 29000);
        assert!(loudest(for_player(&[2.0, -1.0])) < 29600);
        assert_eq!(loudest(for_player(&[0.0; 4])), 0);
    }

    /// Writes what he says to a sound file:
    /// `VOICE=/folder/with/the/voice SAY="Hello." SPOKEN=/some/file.s16 cargo test --release try_voice -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn try_voice() {
        let [folder, words, file] =
            ["VOICE", "SAY", "SPOKEN"].map(|name| std::env::var(name).unwrap());
        let mut voice = Voice::load_later(folder.into());
        let mut spoken = vec![];
        for sentence in sentences(&speakable(&words)) {
            let began = std::time::Instant::now();
            let sound = voice.say(&sentence).unwrap();
            println!(
                "{:.1} s of speech in {:.2} s",
                sound.len() as f32 / 44100.0,
                began.elapsed().as_secs_f32()
            );
            spoken.extend(sound);
        }
        std::fs::write(file, spoken).unwrap();
    }
}
