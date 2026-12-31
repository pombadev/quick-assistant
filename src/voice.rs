use crate::{ears, name};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const JUST_THE_CALL: usize = ears::RATE * 13 / 10;

/// The words in a recording. If the assistant was called by this name, only those after it.
pub fn words_in(
    sound: &[i16],
    woken_by: Option<&str>,
    folder: &Path,
) -> Result<Option<String>, String> {
    let words = all_words_in(sound, &folder.join("heard.wav"))?;
    let words = woken_by
        .and_then(|name| name::after_call(&words, name))
        .unwrap_or(&words);
    Ok(words
        .chars()
        .any(char::is_alphanumeric)
        .then(|| words.to_owned()))
}

/// Whether somebody calls the assistant in this recording: "Hey" or "Okay", and its name.
pub fn is_call(sound: &[i16], name: &str, folder: &Path) -> Result<bool, String> {
    let file = folder.join("called.wav");
    // While others talk, the words come out clearer without most of what they said before.
    for sound in [sound, &sound[sound.len().saturating_sub(JUST_THE_CALL)..]] {
        if name::after_call(&all_words_in(sound, &file)?, name).is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn all_words_in(sound: &[i16], file: &Path) -> Result<String, String> {
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(file));
    std::fs::write(file, wav(sound)).map_err(|e| format!("I could not keep the recording: {e}"))?;
    let done = Command::new("voxtype")
        .arg("transcribe")
        .arg(file)
        .stdin(Stdio::null())
        .output();
    let _ = std::fs::remove_file(file);
    let done = done.map_err(|e| format!("I could not start voxtype: {e}"))?;
    if !done.status.success() {
        return Err("voxtype could not turn that into words.".into());
    }
    Ok(after_progress(&String::from_utf8_lossy(&done.stdout))
        .trim()
        .to_owned())
}

/// voxtype first tells what it is doing, then leaves a line empty.
fn after_progress(told: &str) -> &str {
    let is_progress = told.starts_with("Loading audio file");
    if is_progress {
        told.split_once("\n\n").map_or("", |(_, words)| words)
    } else {
        told
    }
}

fn wav(sound: &[i16]) -> Vec<u8> {
    let (rate, length) = (ears::RATE as u32, sound.len() as u32 * 2);
    let mut wav = Vec::with_capacity(44 + sound.len() * 2);
    wav.extend(b"RIFF");
    wav.extend((36 + length).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1_u16, 1].map(u16::to_le_bytes).concat());
    wav.extend([rate, rate * 2].map(u32::to_le_bytes).concat());
    wav.extend([2_u16, 16].map(u16::to_le_bytes).concat());
    wav.extend(b"data");
    wav.extend(length.to_le_bytes());
    wav.extend(sound.iter().flat_map(|sample| sample.to_le_bytes()));
    wav
}

/// What a spoken reply means when a yes or no question is open.
pub fn yes_or_no(heard: &str) -> Option<bool> {
    let words: String = heard
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic() || *c == ' ')
        .collect();
    match words.trim() {
        "yes" | "yeah" | "yep" | "sure" | "ok" | "okay" | "yes please" | "go ahead" | "do it" => {
            Some(true)
        }
        "no" | "nope" | "no thanks" | "dont" | "stop" | "cancel" => Some(false),
        _ => None,
    }
}

pub fn clipboard_text() -> Option<String> {
    let output = Command::new("wl-paste")
        .args(["--no-newline", "--type", "text"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What is selected in any app right now, without having been copied.
pub fn selected_text() -> Option<String> {
    let output = Command::new("wl-paste")
        .args(["--primary", "--no-newline", "--type", "text"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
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
    fn leaves_out_what_voxtype_says_about_itself() {
        let told = "Loading audio file: \"a.wav\"\nProcessing 5 samples...\n\nWhat time is it?\n";
        assert_eq!(after_progress(told).trim(), "What time is it?");
        assert_eq!(after_progress("What time is it?"), "What time is it?");
        assert_eq!(after_progress("Loading audio file: \"a.wav\"\n"), "");
    }

    #[test]
    fn a_recording_says_how_long_it_is() {
        let file = wav(&[1, -2, 3]);
        assert_eq!(file.len(), 50);
        assert_eq!(file[40..44], 6_u32.to_le_bytes());
        assert_eq!(file[44..], [1, 0, 254, 255, 3, 0]);
    }

    #[test]
    fn only_a_clear_yes_counts_as_yes() {
        assert_eq!(yes_or_no("Yes."), Some(true));
        assert_eq!(yes_or_no("No, thanks"), Some(false));
        assert_eq!(yes_or_no("Yes but use the other one"), None);
    }
}
