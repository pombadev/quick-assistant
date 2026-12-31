use crate::Event;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const SPEAKER: &str = "127.0.0.1:8423";
const VOICE: &str = "bm_george";
/// The voice server holds back while the processor is hot, so a slow answer means: use the plain voice.
const VOICE_PATIENCE: Duration = Duration::from_secs(5);
const LOUDNESS_STEP: f32 = 0.04;

pub fn start_listening(folder: &Path) -> bool {
    let _ = std::fs::create_dir_all(folder);
    let file = format!("--file={}", folder.join("heard.txt").display());
    quietly(Command::new("voxtype").args(["record", "start", "--no-osd", &file]))
}

pub fn cancel_listening() {
    quietly(Command::new("voxtype").args(["record", "cancel"]));
}

pub fn finish_listening(folder: PathBuf, events: Sender<Event>) {
    std::thread::spawn(move || {
        let done = Command::new("voxtype").args(["record", "stop", "--wait", "--timeout", "30"]).output();
        let heard = match done {
            Ok(output) if output.status.success() => std::fs::read_to_string(folder.join("heard.txt")).ok(),
            _ => None,
        };
        let _ = std::fs::remove_file(folder.join("heard.txt"));
        let heard = heard.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());
        let _ = events.send(Event::Heard(heard));
    });
}

fn quietly(command: &mut Command) -> bool {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Reads text aloud, one sentence at a time so the first words come quickly.
pub struct Speech {
    pub number: u64,
    stopped: Arc<AtomicBool>,
    player: Arc<Mutex<Option<Child>>>,
}

pub struct Loudness {
    started: Instant,
    levels: Vec<f32>,
}

impl Loudness {
    pub fn now(&self) -> f32 {
        let step = (self.started.elapsed().as_secs_f32() / LOUDNESS_STEP) as usize;
        self.levels.get(step).copied().unwrap_or(0.0)
    }
}

impl Speech {
    pub fn start(number: u64, text: &str, folder: PathBuf, events: Sender<Event>) -> Self {
        let speech = Self { number, stopped: Arc::default(), player: Arc::default() };
        let (stopped, player) = (speech.stopped.clone(), speech.player.clone());
        let sentences = sentences(&plain(text));
        let (ready, clips) = mpsc::sync_channel::<PathBuf>(2);

        let quit = stopped.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            let mut natural = true;
            for (i, sentence) in sentences.iter().enumerate() {
                if quit.load(Ordering::Relaxed) {
                    break;
                }
                let clip = folder.join(format!("speech-{number}-{i}.wav"));
                let wav = if natural { natural_voice(sentence) } else { None };
                natural = wav.is_some();
                let recorded = match wav {
                    Some(wav) => std::fs::write(&clip, wav).is_ok(),
                    None => plain_voice(sentence, &clip),
                };
                if !recorded || ready.send(clip).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for clip in clips {
                if !stopped.load(Ordering::Relaxed) {
                    let levels = std::fs::read(&clip).map(|wav| levels(&wav)).unwrap_or_default();
                    let started = Command::new("pw-play").arg(&clip).stderr(Stdio::null()).spawn();
                    if let Ok(child) = started {
                        *player.lock().unwrap() = Some(child);
                        let _ = events.send(Event::Speaking(number, Loudness { started: Instant::now(), levels }));
                        wait_for(&player);
                    }
                }
                let _ = std::fs::remove_file(&clip);
            }
            let _ = events.send(Event::Spoken(number));
        });
        speech
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(child) = self.player.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}

fn wait_for(player: &Mutex<Option<Child>>) {
    loop {
        if let Some(child) = player.lock().unwrap().as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
        } else {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn plain_voice(sentence: &str, clip: &Path) -> bool {
    quietly(Command::new("espeak-ng").arg("-w").arg(clip).arg("--").arg(sentence))
}

fn natural_voice(sentence: &str) -> Option<Vec<u8>> {
    let mut server = TcpStream::connect_timeout(&SPEAKER.parse().ok()?, Duration::from_secs(1)).ok()?;
    server.set_read_timeout(Some(VOICE_PATIENCE)).ok()?;
    let body = json!({"text": sentence, "voice": VOICE}).to_string();
    write!(
        server,
        "POST /synthesize HTTP/1.0\r\nHost: {SPEAKER}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    let mut response = Vec::new();
    server.read_to_end(&mut response).ok()?;
    let split = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&response[..split]);
    let ok = head.split_whitespace().nth(1) == Some("200");
    let sound = response.split_off(split + 4);
    (ok && sound.starts_with(b"RIFF")).then_some(sound)
}

fn levels(wav: &[u8]) -> Vec<f32> {
    let Some(data) = wav.windows(4).position(|w| w == b"data") else { return vec![] };
    if wav.len() < 36 || wav[34] != 16 {
        return vec![];
    }
    let number = |at: usize| u32::from_le_bytes([wav[at], wav[at + 1], wav[at + 2], wav[at + 3]]);
    let per_second = number(24) as f32 * f32::from(wav[22].max(1));
    let samples: Vec<f32> =
        wav[data + 8..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
    let step = ((per_second * LOUDNESS_STEP) as usize).max(1);
    let loud: Vec<f32> =
        samples.chunks(step).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let top = loud.iter().copied().fold(0.01, f32::max);
    loud.into_iter().map(|l| l / top).collect()
}

fn plain(text: &str) -> String {
    let mut words = String::new();
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code {
            let line = line.trim_start_matches(['#', '-', '*', ' ', '>']);
            words.push_str(&line.replace(['*', '`', '_'], ""));
            words.push(' ');
        }
    }
    words.trim().to_owned()
}

fn sentences(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        current.push(letter);
        let ends = matches!(letter, '.' | '!' | '?') && letters.peek().is_none_or(|next| next.is_whitespace());
        if ends && current.trim().len() > 12 {
            found.push(current.trim().to_owned());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        found.push(current.trim().to_owned());
    }
    found
}

/// What a spoken reply means when a yes or no question is open.
pub fn yes_or_no(heard: &str) -> Option<bool> {
    let words: String = heard.to_lowercase().chars().filter(|c| c.is_alphabetic() || *c == ' ').collect();
    match words.trim() {
        "yes" | "yeah" | "yep" | "sure" | "ok" | "okay" | "yes please" | "go ahead" | "do it" => Some(true),
        "no" | "nope" | "no thanks" | "dont" | "stop" | "cancel" => Some(false),
        _ => None,
    }
}

pub fn clipboard_text() -> Option<String> {
    let output = Command::new("wl-paste").args(["--no-newline", "--type", "text"]).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What is selected in any app right now, without having been copied.
pub fn selected_text() -> Option<String> {
    let output = Command::new("wl-paste").args(["--primary", "--no-newline", "--type", "text"]).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn copy(text: &str) {
    if let Ok(mut child) = Command::new("wl-copy").stdin(Stdio::piped()).spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_into_sentences_without_breaking_numbers() {
        let text = "It is 3.5 metres tall. Ask me more! Fine";
        assert_eq!(sentences(text), ["It is 3.5 metres tall.", "Ask me more! Fine"]);
    }

    #[test]
    fn leaves_out_marks_and_code_when_reading_aloud() {
        assert_eq!(plain("**Done.** Run `ls`:\n```\nls -la\n```\n- one"), "Done. Run ls: one");
    }

    #[test]
    fn only_a_clear_yes_counts_as_yes() {
        assert_eq!(yes_or_no("Yes."), Some(true));
        assert_eq!(yes_or_no("No, thanks"), Some(false));
        assert_eq!(yes_or_no("Yes but use the other one"), None);
    }
}
