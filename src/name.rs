//! The assistant's name: what it may be, how it sounds, and whether somebody is calling it.
use std::process::{Command, Stdio};

pub const USUAL: &str = "Assistant";
const LONGEST: usize = 30;
/// Speech turned into text often has "he" or "hi" where the user said "hey".
const GREETINGS: [&str; 6] = ["hey", "hay", "he", "hi", "okay", "ok"];
const GREETING_SOUNDS: [&str; 2] = ["HH EY1", "OW2 K EY1"];
/// Names with this few sounds are easier to notice together with the greeting.
const FEW_SOUNDS: usize = 4;
/// How much the words have to look like the name. "Robert" passes for "Robot", "Roman" does not.
const ALIKE: f32 = 0.65;
/// From here on it is the name, however it was written down.
const SURELY_ALIKE: f32 = 0.9;
/// For words that only look like the name when they are put together, such as "but Andy" for "Bendy".
const ALIKE_TOGETHER: f32 = 0.7;
/// A name can be several words, or be heard as several.
const MOST_WORDS: usize = 4;
/// Letters that are mistaken for each other at the start of a name.
const STARTS_ALIKE: [&str; 11] = [
    "aeiouhy", "bpv", "ckqg", "csz", "cgjs", "dt", "fpv", "vw", "kn", "rw", "lr",
];

/// What espeak-ng writes, and the sounds the listening model knows. Longer ones come first.
const SOUNDS: [(&str, &str); 52] = [
    ("tʃ", "CH"),
    ("dʒ", "JH"),
    ("aʊ", "AW"),
    ("aɪ", "AY"),
    ("eɪ", "EY"),
    ("oʊ", "OW"),
    ("ɔɪ", "OY"),
    ("oː", "AO"),
    ("ɜ", "ER"),
    ("ɚ", "ER"),
    ("i", "IY"),
    ("u", "UW"),
    ("ɑ", "AA"),
    ("ɒ", "AA"),
    ("a", "AA"),
    ("ɔ", "AO"),
    ("æ", "AE"),
    ("ʌ", "AH"),
    ("ə", "AH"),
    ("ɐ", "AH"),
    ("ᵻ", "IH"),
    ("ɪ", "IH"),
    ("ɛ", "EH"),
    ("e", "EH"),
    ("ʊ", "UH"),
    ("o", "OW"),
    ("ŋ", "NG"),
    ("ʃ", "SH"),
    ("ʒ", "ZH"),
    ("θ", "TH"),
    ("ð", "DH"),
    ("ɹ", "R"),
    ("r", "R"),
    ("ɾ", "T"),
    ("ʔ", "T"),
    ("j", "Y"),
    ("ɡ", "G"),
    ("x", "K"),
    ("h", "HH"),
    ("b", "B"),
    ("d", "D"),
    ("f", "F"),
    ("k", "K"),
    ("l", "L"),
    ("m", "M"),
    ("n", "N"),
    ("p", "P"),
    ("s", "S"),
    ("t", "T"),
    ("v", "V"),
    ("w", "W"),
    ("z", "Z"),
];
const VOWELS: [&str; 15] = [
    "AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW",
];
/// The other vowels are never without any stress in the words the model has learned from.
const CAN_BE_UNSTRESSED: [&str; 7] = ["AH", "ER", "IH", "IY", "OW", "UH", "UW"];

/// What the user typed as a name, on one line and not too long. None if nothing is left.
pub fn tidy(typed: &str) -> Option<String> {
    let words = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = words
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The ways to call it: "Hey Assistant", "Okay Assistant".
pub fn calls(name: &str) -> [String; 2] {
    ["Hey", "Okay"].map(|greeting| format!("{greeting} {name}"))
}

/// What the listening model has to look for, one way to say it on each line.
/// `dictionary` has the words the model has learned from, each on a line with its sounds.
pub fn sounds(name: &str, dictionary: &str) -> Result<String, String> {
    let spoken: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let learned: Option<Vec<&str>> = spoken
        .split_whitespace()
        .map(|word| learned_sounds(word, dictionary))
        .collect();
    let learned = learned.map(|words| words.join(" "));
    let guessed = guessed_sounds(&spoken);
    let mut all: Vec<String> = learned
        .into_iter()
        .chain(guessed.as_ref().ok().cloned())
        .collect();
    all.dedup();
    all.retain(|sounds| sounds.contains(' '));
    if all.is_empty() {
        guessed?;
        return Err(format!(
            "I can't tell how \u{201c}{name}\u{201d} sounds. Try a name with letters."
        ));
    }
    let with_greeting = |alone: &String| {
        let is_short = alone.split(' ').count() <= FEW_SOUNDS;
        let greetings = GREETING_SOUNDS.iter().filter(move |_| is_short);
        greetings
            .map(|greeting| format!("{greeting} {alone}"))
            .collect::<Vec<_>>()
    };
    let ways: Vec<String> = all
        .iter()
        .flat_map(|alone| [vec![alone.clone()], with_greeting(alone)].concat())
        .collect();
    Ok(ways
        .iter()
        .map(|way| format!("{way} @called"))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn learned_sounds<'a>(word: &str, dictionary: &'a str) -> Option<&'a str> {
    let word = word.to_uppercase();
    let mut entries = dictionary.lines().filter_map(|line| line.split_once(' '));
    entries
        .find(|(entry, _)| *entry == word)
        .map(|(_, sounds)| sounds.trim())
}

fn guessed_sounds(spoken: &str) -> Result<String, String> {
    let mut command = Command::new("espeak-ng");
    command
        .args(["-q", "--ipa", "-v", "en-us", "--", spoken.trim()])
        .stdin(Stdio::null());
    let told = command
        .output()
        .map_err(|_| "I need the program espeak-ng to know how my name sounds.".to_owned())?;
    Ok(known_sounds(&String::from_utf8_lossy(&told.stdout)).join(" "))
}

fn known_sounds(written: &str) -> Vec<String> {
    let (mut sounds, mut stress, mut rest) = (vec![], '0', written);
    while let Some(first) = rest.chars().next() {
        let known = SOUNDS.iter().find(|(written, _)| rest.starts_with(written));
        rest = &rest[known.map_or(first.len_utf8(), |(written, _)| written.len())..];
        match (first, known) {
            ('ˈ', _) => stress = '1',
            ('ˌ', _) => stress = '2',
            // Which language the next part is in.
            ('(', _) => rest = rest.split_once(')').map_or("", |(_, after)| after),
            (_, Some((_, sound))) if VOWELS.contains(sound) => {
                let stressed = if stress == '0' && !CAN_BE_UNSTRESSED.contains(sound) {
                    '2'
                } else {
                    stress
                };
                sounds.push(format!("{sound}{stressed}"));
                stress = '0';
            }
            (_, Some((_, sound))) => sounds.push((*sound).to_owned()),
            _ => {}
        }
    }
    sounds
}

/// What was said after calling the assistant by its name. None if nobody called it.
pub fn after_call<'a>(words: &'a str, name: &str) -> Option<&'a str> {
    let name: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(letters)
        .filter(|word| !word.is_empty())
        .collect();
    let mut spoken: Vec<(usize, String)> = vec![];
    let mut at = 0;
    for part in words.split_inclusive(|c: char| !c.is_alphanumeric()) {
        at += part.len();
        let word = letters(part);
        if !word.is_empty() {
            spoken.push((at, word));
        }
    }
    let mut best: Option<(f32, usize)> = None;
    for (at, _) in spoken
        .iter()
        .enumerate()
        .filter(|(_, (_, word))| GREETINGS.contains(&word.as_str()))
    {
        let mut heard = vec![];
        for (end, word) in spoken[at + 1..].iter().take(MOST_WORDS) {
            heard.push(word.clone());
            if let Some(score) = heard_as(&heard, &name)
                && best.is_none_or(|(highest, _)| score > highest)
            {
                best = Some((score, *end));
            }
        }
    }
    best.map(|(_, end)| words[end..].trim_start_matches(|c: char| !c.is_alphanumeric()))
}

/// How much the heard words are like the name. None if they are something else.
fn heard_as(heard: &[String], name: &[String]) -> Option<f32> {
    let (words, whole_name) = (heard.concat(), name.concat());
    let score = likeness(&words, &whole_name);
    let needed = if heard.len() > name.len() {
        ALIKE_TOGETHER
    } else {
        ALIKE
    };
    let could_be =
        score >= needed && starts_alike(&words, &whole_name) && beats(heard) >= beats(name);
    (score >= SURELY_ALIKE || could_be).then_some(score)
}

fn starts_alike(one: &str, other: &str) -> bool {
    let (Some(one), Some(other)) = (one.chars().next(), other.chars().next()) else {
        return false;
    };
    let can_tell = one.is_ascii_alphabetic() && other.is_ascii_alphabetic();
    let sound_alike = |letters: &&str| letters.contains(one) && letters.contains(other);
    !can_tell || one == other || STARTS_ALIKE.iter().any(sound_alike)
}

/// About how many syllables the words have: "Bendy" has two, "Ben" has one and "Ben D" has two.
fn beats(words: &[String]) -> usize {
    let is_vowel = |letter: char| "aeiouy".contains(letter);
    let in_word = |word: &String| {
        // The last letter of "Claude" is silent.
        let spoken = word.strip_suffix('e').unwrap_or(word);
        let groups = spoken.split(|letter| !is_vowel(letter));
        groups.filter(|group| !group.is_empty()).count().max(1)
    };
    words.iter().map(in_word).sum()
}

fn letters(words: &str) -> String {
    words
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// From 0 to 1: how many letters both have in the same order.
fn likeness(one: &str, other: &str) -> f32 {
    let other: Vec<char> = other.chars().collect();
    let mut shared = vec![0; other.len() + 1];
    for letter in one.chars() {
        let mut before = 0;
        for (at, other) in other.iter().enumerate() {
            let above = shared[at + 1];
            shared[at + 1] = if letter == *other {
                before + 1
            } else {
                above.max(shared[at])
            };
            before = above;
        }
    }
    2.0 * shared[other.len()] as f32 / (one.chars().count() + other.len()).max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_becomes_one_short_line() {
        assert_eq!(tidy("  Mr \n Robot "), Some("Mr Robot".into()));
        assert_eq!(tidy(" \n "), None);
        assert_eq!(tidy(&"a".repeat(90)).unwrap().len(), LONGEST);
    }

    #[test]
    fn writes_down_how_a_name_sounds() {
        let sounds = |written| known_sounds(written).join(" ");
        assert_eq!(sounds("ɐsˈɪstənt"), "AH0 S IH1 S T AH0 N T");
        assert_eq!(sounds("ɹˈoʊbɑːt"), "R OW1 B AA2 T");
        assert_eq!(sounds("dʒˈɑːɹvɪs\n"), "JH AA1 R V IH0 S");
        assert_eq!(sounds("(fr)ʃˈɛf(en)"), "SH EH1 F");
        assert_eq!(sounds("\u{1f916}"), "");
    }

    #[test]
    fn looks_a_name_up_and_guesses_the_others() {
        let dictionary = "FRIDAY F R AY1 D IY0\nFRIDAYS F R AY1 D IY0 Z\nMR M IH1 S T ER0\n";
        let ways = |name| sounds(name, dictionary).unwrap();
        assert_eq!(
            ways("Friday"),
            "F R AY1 D IY0 @called\nF R AY1 D EY2 @called"
        );
        assert_eq!(ways("Pomba"), "P AA1 M B AH0 @called");
        assert!(ways("Mr Friday").starts_with("M IH1 S T ER0 F R AY1 D IY0 @called"));
        assert_eq!(
            ways("Luna").lines().count(),
            3,
            "a short name is also looked for with its greeting"
        );
        assert!(sounds("\u{1f916}", dictionary).is_err());
        assert!(
            sounds("--help", dictionary).is_ok(),
            "a name is never taken as an option"
        );
    }

    #[test]
    fn finds_what_was_said_after_the_name() {
        let rest = |words| after_call(words, "Jarvis");
        assert_eq!(
            rest("Hey Jarvis, what time is it?"),
            Some("what time is it?")
        );
        assert_eq!(rest("So, okay JARVIS. Stop."), Some("Stop."));
        assert_eq!(rest("Hey Jarvis."), Some(""));
        assert_eq!(rest("What time is it?"), None);
        assert_eq!(rest("Tell me all there is to know about Jarvis"), None);
        assert_eq!(after_call("Hey Mr. Robot, stop", "Mr Robot"), Some("stop"));
        assert_eq!(after_call("Okay, É lodie: ça va", "Élodie"), Some("ça va"));
    }

    #[test]
    fn forgives_a_name_that_was_misheard_but_not_another_word() {
        for (words, name) in [
            ("He's assistant.", "Assistant"),
            ("Hey, Robert. What is going on?", "Robot"),
            ("Hey, Pixelm.", "Pixel"),
            ("stand alone. Hey Pumba! I can't.", "Pomba"),
            ("Okay, Bandy.", "Bendy"),
            ("Hey, Benny, what time is it?", "Bendy"),
            ("Okay, Ben D. Open my downloads.", "Bendy"),
            ("Hey, Cloud, stop.", "Claude"),
        ] {
            assert!(after_call(words, name).is_some(), "{words}");
        }
        for (words, name) in [
            ("OK, a system.", "Assistant"),
            ("Okay, the resistance.", "Assistant"),
            ("Hey, a robber.", "Robot"),
            ("Okay, the maximum.", "Max"),
            ("Hey, pick some.", "Pixel"),
            ("I spoke to the shop assistant.", "Assistant"),
            ("Hey Ben, are you coming?", "Bendy"),
            ("Hey Andy, how was work?", "Bendy"),
            ("Hi Wendy, nice to see you.", "Bendy"),
            ("Okay, but Andy said no.", "Bendy"),
            ("Okay, end the call.", "Bendy"),
            ("He bends the rules.", "Bendy"),
            ("He bent the front wheel.", "Bendy"),
            ("He's been there before.", "Bendy"),
        ] {
            assert_eq!(after_call(words, name), None, "{words}");
        }
    }
}
