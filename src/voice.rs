use crate::{ears, hearing, name};
use std::io::Read;
use wl_clipboard_rs::{copy, paste};

const JUST_THE_CALL: usize = ears::RATE * 13 / 10;

/// The words in a recording. If the assistant is called by this name in it, only those after that.
pub fn words_in(sound: &[i16], name: Option<&str>) -> Result<Option<String>, String> {
    let words = hearing::words(sound, name)?;
    let after_call = name.and_then(|name| name::after_call(&words, name));
    Ok(unless_empty(after_call.unwrap_or(&words)))
}

/// Only the words after the call, which ended about here in the recording. What was said before it was not meant
/// for him, so it is left out even if the name is not understood this time.
pub fn words_after_call(
    sound: &[i16],
    name: &str,
    call_ended: usize,
) -> Result<Option<String>, String> {
    let call_ended = call_ended.min(sound.len());
    let call_began = call_ended.saturating_sub(JUST_THE_CALL);
    for (sound, listens_for) in [(sound, Some(name)), (&sound[call_began..], None)] {
        if let Some(words) = name::after_call(&hearing::words(sound, listens_for)?, name) {
            return Ok(unless_empty(words));
        }
    }
    Ok(unless_empty(&hearing::words(&sound[call_ended..], None)?))
}

fn unless_empty(words: &str) -> Option<String> {
    let has_words = words.chars().any(char::is_alphanumeric);
    has_words.then(|| words.to_owned())
}

/// Whether somebody calls the assistant in this recording: "Hey" or "Okay", and its name.
pub fn is_call(sound: &[i16], name: &str) -> Result<bool, String> {
    // While others talk, the words come out clearer without most of what they said before.
    for sound in [sound, &sound[sound.len().saturating_sub(JUST_THE_CALL)..]] {
        // That it is listening for this name must not make it hear the name.
        if name::after_call(&hearing::words(sound, None)?, name).is_some() {
            return Ok(true);
        }
    }
    Ok(false)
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

/// "Yes, please buy it now" and the like, but not "Yes, but make it two".
pub fn starts_with_yes(heard: &str) -> bool {
    let words = bare(heard);
    let wants_something_else = ["but", "no", "not", "dont", "instead"];
    if words
        .split(' ')
        .any(|word| wants_something_else.contains(&word))
    {
        return false;
    }
    [
        "yes", "yeah", "yep", "sure", "ok", "okay", "go ahead", "do it",
    ]
    .into_iter()
    .any(|yes| words == yes || words.starts_with(&format!("{yes} ")))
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
            // These sound the same, and alone they mean nothing else.
            | "by"
            | "buy"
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

/// The microphone heard him, not the user. His words come back garbled and in pieces: of "That one didn't make
/// sense" it may hear "That one it". So the letters are compared, not the words.
pub fn is_his(heard: &str, said: &str, name: &str) -> bool {
    let (heard, said, name) = (bare(heard), bare(said), bare(name));
    let has = |text: &str, words: &str| format!(" {text} ").contains(&format!(" {words} "));
    let is_for_him = |words: &str| has(&heard, words) && !has(&said, words);
    if STOPS_HIM.into_iter().any(is_for_him) || is_for_him(&name) {
        return false;
    }
    let letters = |text: &str| text.chars().filter(|c| *c != ' ').collect::<Vec<_>>();
    let (heard, said) = (letters(&heard), letters(&said));
    // With a letter changed, a word as short as "yes" is found in almost any text.
    let may_change = if heard.len() <= 4 {
        0
    } else {
        heard.len() * 3 / 10
    };
    changes_to_find(&heard, &said) <= may_change
}

/// Leaves out the sentences at the beginning that are his, unless nothing else was heard. Very short ones stay:
/// a "Yes." matters too much.
pub fn without_his<'a>(heard: &'a str, said: &str, name: &str) -> &'a str {
    let mut left = heard.trim();
    while let Some((first, rest)) = left.split_once(['.', '?', '!']) {
        let rest = rest.trim_start_matches(['.', '?', '!', ' ']);
        if rest.is_empty() || first.split_whitespace().count() < 3 || !is_his(first, said, name) {
            break;
        }
        left = rest;
    }
    left
}

/// The user may say these while his own words are still in the microphone.
const STOPS_HIM: [&str; 8] = [
    "stop", "wait", "no", "hold on", "quiet", "enough", "bye", "goodbye",
];

/// How many letters have to change before these can be found somewhere in the text.
fn changes_to_find(letters: &[char], text: &[char]) -> usize {
    let mut changes = vec![0; text.len() + 1];
    for letter in letters {
        let mut before = changes[0];
        changes[0] += 1;
        for (at, other) in text.iter().enumerate() {
            let same = before + usize::from(letter != other);
            before = changes[at + 1];
            changes[at + 1] = same.min(before + 1).min(changes[at] + 1);
        }
    }
    changes.into_iter().min().unwrap_or_default()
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
    fn knows_a_yes_with_more_words() {
        for yes in [
            "Yes, please buy it now.",
            "Okay, send the mail",
            "Sure!",
            "Go ahead and buy",
        ] {
            assert!(starts_with_yes(yes), "{yes}");
        }
        for other in [
            "Yes, but make it two",
            "No",
            "Yesterday's",
            "Two, please",
            "Okay, don't",
            "",
        ] {
            assert!(!starts_with_yes(other), "{other}");
        }
    }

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
        let said = "That one didn't make sense to me, so it may be background noise again. I think I \
            misheard that as motion. Which town or city are you in? Your first meeting is at half past nine with \
            the design team. Shall I move the later one?";
        for his in [
            "meeting is at half past nine with",
            "the design team, shall I move",
            "That one it.",
            "I think I miss it.",
            "It.",
            "Which town or",
            "U first meeting.",
            "",
        ] {
            assert!(is_his(his, said, "Bendy"), "{his}");
        }
        for users in [
            "Yes",
            "No, leave it",
            "Stop.",
            "That one stop",
            "Hey Bendy",
            "That one didn't wait",
            "Actually make that Tuesday afternoon.",
            "What's the weather like?",
            "Can you open my downloads folder?",
            "Kathmandu",
            "Tell me about the other thing first",
        ] {
            assert!(!is_his(users, said, "Bendy"), "{users}");
        }
    }

    #[test]
    fn leaves_out_his_words_before_the_users() {
        let said = "Your day looks quite full. The first meeting is at half past nine. Say yes to move it.";
        for (heard, left) in [
            (
                "Your day looks quite full. What about Monday?",
                "What about Monday?",
            ),
            (
                "The day looks quite full.. The first meeting is. Stop.",
                "Stop.",
            ),
            ("Yes. Move it to Monday.", "Yes. Move it to Monday."),
            ("Your day looks quite full.", "Your day looks quite full."),
            (
                "What about Monday? Your day looks quite full.",
                "What about Monday? Your day looks quite full.",
            ),
        ] {
            assert_eq!(without_his(heard, said, "Bendy"), left);
        }
    }

    #[test]
    fn only_a_clear_yes_counts_as_yes() {
        assert_eq!(yes_or_no("Yes."), Some(true));
        assert_eq!(yes_or_no("No, thanks"), Some(false));
        assert_eq!(yes_or_no("Yes but use the other one"), None);
    }
}
