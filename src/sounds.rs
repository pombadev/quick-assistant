//! Writes down how English words sound, with espeak-ng. It never speaks itself.
use espeak_ng::{translate::Translator, vfs};
use std::path::Path;
use std::sync::Once;

/// Not a real folder: the files are part of this program.
const FILES: &str = "/quick-assistant/espeak-ng-data";

/// In phonetic signs. The accent is "en-us" or "en-gb".
pub fn of(words: &str, accent: &str) -> Result<String, String> {
    static ADD_FILES: Once = Once::new();
    let files = Path::new(FILES);
    ADD_FILES.call_once(|| {
        vfs::add_files(files, espeak_ng_data_phonemes::ALL_FILES);
        vfs::add_files(files, espeak_ng_data_dict_en::ALL_FILES);
    });
    let (text, plurals) = without_plurals(&with_room(words));
    let spoken = Translator::new(accent, Some(files))
        .and_then(|translator| translator.text_to_ipa_words(&text))
        .map_err(|error| format!("I do not know how that sounds: {error}"))?;
    let mut sounds: Vec<String> = vec![];
    let mut plurals = plurals.into_iter().peekable();
    for word in spoken {
        sounds.extend(word.phonemes.split_whitespace().map(str::to_owned));
        let end = word.offset + word.length;
        while let Some(plural) = plurals.next_if(|plural| *plural <= end) {
            // Short words can be joined to the one before them, as in "AIs and".
            let joined = text[plural..end].split_whitespace().count();
            if let Some(name) = sounds.iter_mut().rev().nth(joined) {
                name.push_str(ending_of(name));
            }
        }
    }
    Ok(sounds.join(" "))
}

/// The library leaves out everything after a mark that a sign follows directly, as in "run ./setup".
fn with_room(words: &str) -> String {
    let mut roomy = String::new();
    for letter in words.chars() {
        let is_sign = !letter.is_alphanumeric() && !letter.is_whitespace();
        let is_mark = ".,;:!?)]'\"".contains(letter);
        if is_sign && !is_mark && roomy.ends_with(['.', ':', '!', '?']) {
            roomy.push(' ');
        }
        roomy.push(letter);
    }
    roomy
}

/// The library spells the end of "AIs" and "GPU's" as one more letter. This takes it off, and tells where.
fn without_plurals(words: &str) -> (String, Vec<usize>) {
    let (mut text, mut plurals) = (String::new(), vec![]);
    for word in words.split_inclusive(|c: char| !c.is_alphanumeric() && c != '\'') {
        let name = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        let singular = name.strip_suffix("'s").or_else(|| name.strip_suffix('s'));
        match singular {
            Some(short) if short.len() > 1 && short.chars().all(|c| c.is_ascii_uppercase()) => {
                text.push_str(short);
                plurals.push(text.len());
                text.push_str(&word[name.len()..]);
            }
            _ => text.push_str(word),
        }
    }
    (text, plurals)
}

fn ending_of(sounds: &str) -> &'static str {
    match sounds.chars().last() {
        Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
        Some('s' | 'z' | 'ʃ' | 'ʒ') => "ɪz",
        _ => "z",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_down_both_accents() {
        assert_eq!(of("Hey Bendy", "en-us").unwrap().trim(), "hˈeɪ bˈɛndi");
        let bath = |accent| of("a hot bath", accent).unwrap();
        assert_ne!(bath("en-us"), bath("en-gb"));
    }

    #[test]
    fn leaves_nothing_out() {
        for text in ["run ./setup again", "it costs:€5 again", "one.😀 and again"] {
            assert!(of(text, "en-us").unwrap().ends_with("ɐɡˈɛn"), "{text}");
        }
    }

    #[test]
    fn says_several_ais() {
        assert_eq!(
            of("AIs", "en-us").unwrap(),
            of("AI", "en-us").unwrap() + "z"
        );
        let sounds = of("the PDF's and the GPUs.", "en-gb").unwrap();
        assert!(
            sounds.contains("ˈɛfs ") && sounds.ends_with("jˈuːz"),
            "{sounds}"
        );
    }

    /// For trying other versions of it: SOUNDS_OF is a file with a sentence in each line.
    #[test]
    #[ignore]
    fn same_as_the_real_program() {
        let text = std::fs::read_to_string(std::env::var("SOUNDS_OF").unwrap()).unwrap();
        let (mut lines, mut others, mut slowest) = (0, 0, std::time::Duration::ZERO);
        for (line, accent) in text
            .lines()
            .flat_map(|line| [(line, "en-us"), (line, "en-gb")])
        {
            let real = std::process::Command::new("espeak-ng")
                .args(["-q", "--ipa", "-v", accent, "--", line])
                .output()
                .unwrap();
            let real = String::from_utf8(real.stdout).unwrap();
            let began = std::time::Instant::now();
            let ours = of(line, accent).unwrap();
            slowest = slowest.max(began.elapsed());
            lines += 1;
            if !real.split_whitespace().eq(ours.split_whitespace()) {
                others += 1;
                println!(
                    "{accent}: {line}\n  real {}\n  ours {}",
                    real.trim(),
                    ours.trim()
                );
            }
        }
        println!("{others} of {lines} are different, the slowest took {slowest:?}");
    }
}
