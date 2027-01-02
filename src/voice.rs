use crate::{ears, name};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use wl_clipboard_rs::{copy, paste};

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

fn bare(heard: &str) -> String {
    let words = heard.to_lowercase().replace(['\'', '\u{2019}'], "");
    let words = words.split(|c: char| !c.is_alphanumeric());
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The user is done talking. Any other words may be meant for the AI.
pub fn ends_talk(heard: &str, name: &str) -> bool {
    let (words, name) = (bare(heard), bare(name));
    let mut words = words.trim_end_matches(&name).trim();
    for polite in ["okay ", "ok ", "no ", "great ", "thanks ", "thank you "] {
        words = words.strip_prefix(polite).unwrap_or(words);
    }
    for polite in [" thanks", " thank you"] {
        words = words.strip_suffix(polite).unwrap_or(words);
    }
    matches!(
        words,
        "bye"
            | "bye bye"
            | "goodbye"
            | "good bye"
            | "see you"
            | "see you later"
            | "talk to you later"
            | "good night"
            | "thats all"
            | "that is all"
            | "thats it"
            | "were done"
            | "im done"
            | "stop listening"
            | "end conversation"
            | "end the conversation"
    )
}

/// He should be quiet, and nothing else.
pub fn hushes(heard: &str) -> bool {
    matches!(
        bare(heard).as_str(),
        "stop"
            | "stop stop"
            | "stop it"
            | "wait"
            | "wait wait"
            | "hold on"
            | "quiet"
            | "be quiet"
            | "shut up"
            | "hush"
            | "enough"
            | "stop talking"
    )
}

/// Noise often turns into such words as well.
pub fn needs_no_answer(heard: &str) -> bool {
    matches!(
        bare(heard).as_str(),
        "" | "you" | "thanks" | "thank you" | "thank you very much" | "hm" | "hmm" | "uh" | "um"
    )
}

/// The microphone heard him, not the user: most of it is what he was just saying.
pub fn is_from(heard: &str, said: &str) -> bool {
    let (heard, said) = (bare(heard), format!(" {} ", bare(said)));
    let words: Vec<&str> = heard.split(' ').collect();
    let pairs = words.len().saturating_sub(1);
    let same = words
        .windows(2)
        .filter(|two| said.contains(&format!(" {} ", two.join(" "))));
    pairs >= 3 && same.count() * 10 >= pairs * 8
}

pub fn clipboard_text() -> Option<String> {
    text_in(paste::ClipboardType::Regular)
}

/// What is selected in any app right now, without having been copied.
pub fn selected_text() -> Option<String> {
    text_in(paste::ClipboardType::Primary)
}

fn text_in(clipboard: paste::ClipboardType) -> Option<String> {
    let (mut pipe, _) =
        paste::get_contents(clipboard, paste::Seat::Unspecified, paste::MimeType::Text).ok()?;
    let mut text = vec![];
    pipe.read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// A thread of its own goes on handing out the text, until something else is copied.
pub fn copy(text: &str) {
    let text = copy::Source::Bytes(text.as_bytes().into());
    let _ = copy::Options::new().copy(text, copy::MimeType::Text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_the_talk_is_over() {
        for over in [
            "Bye.",
            "Okay, bye Bendy!",
            "That's all, thanks.",
            "No, that's all.",
            "Good night, Bendy.",
            "Thanks, bye-bye",
        ] {
            assert!(ends_talk(over, "Bendy"), "{over}");
        }
        for goes_on in [
            "Say bye to Sam",
            "Thank you.",
            "What does goodbye mean?",
            "Is that all?",
            "Okay",
            "Bendy",
            "",
        ] {
            assert!(!ends_talk(goes_on, "Bendy"), "{goes_on}");
        }
        assert!(hushes("Stop!") && hushes("Hold on.") && !hushes("Stop the music"));
    }

    #[test]
    fn tells_his_own_words_from_the_users() {
        let said = "Your first meeting is at half past nine with the design team. Shall I move the later one?";
        assert!(is_from("meeting is at half past nine with", said));
        assert!(is_from("the design team, shall I move", said));
        for users in [
            "Move the later one to Friday please",
            "Yes",
            "Half past nine?",
            "The design team",
            "No, leave it",
        ] {
            assert!(!is_from(users, said), "{users}");
        }
    }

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
