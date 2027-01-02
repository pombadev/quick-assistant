//! What sets the programs apart that speak the Agent Client Protocol. `acp.rs` knows only the protocol.
//! To add one, describe it in a file of its own, like `antigravity.rs`, and put it into `ALL`.
pub mod antigravity;

use serde_json::Value;

pub static ALL: [&Harness; 1] = [&antigravity::ANTIGRAVITY];

/// The first four have to be given. `..USUAL` fills in the rest.
#[derive(Debug)]
pub struct Harness {
    pub name: &'static str,
    /// Its own program, for the built-in terminal.
    pub program: &'static str,
    /// The command that speaks the protocol.
    pub serves_with: &'static [&'static str],
    /// The command that signs the user in.
    pub signs_in_with: &'static str,
    /// What its own program needs before the id of a chat, to go on with that chat.
    pub carries_on_with: &'static [&'static str],

    /// What it is told after the instructions for all AIs, such as the names of its own tools.
    pub instructions: &'static str,
    /// Its own way to be given instructions, from before the protocol had one.
    pub takes_instructions: Option<fn(&str) -> Value>,
    /// The id of the mode in which it asks before it runs commands and changes files. Without one it has to do that
    /// from the start, because nothing else protects the user.
    pub asks_first: Option<&'static str>,
    /// Its tools, and Claude's that do the same.
    pub tools: &'static [(&'static str, &'static str)],
    /// What it calls the parts of a tool's input, and the usual names: command, cwd, description, path.
    pub inputs: &'static [(&'static str, &'static str)],
    /// Its edits change every place with the same text.
    pub edits_every_match: bool,
}

const USUAL: Harness = Harness {
    name: "",
    program: "",
    serves_with: &[],
    signs_in_with: "",
    carries_on_with: &["--resume"],
    instructions: "",
    takes_instructions: None,
    asks_first: None,
    tools: &[],
    inputs: &[],
    edits_every_match: false,
};

/// Chats are kept under the name of the program, so two of them cannot share one.
impl PartialEq for Harness {
    fn eq(&self, other: &Self) -> bool {
        self.program == other.program
    }
}

impl Harness {
    /// Claude's name for this tool.
    pub fn claudes_tool(&self, name: &str) -> Option<&'static str> {
        let same = self.tools.iter().find(|(own, _)| *own == name);
        same.map(|(_, claudes)| *claudes)
    }

    /// The part of a tool's input with this usual name.
    pub fn input<'a>(&self, given: &'a Value, usual: &str) -> Option<&'a str> {
        let own = self.inputs.iter().filter(|(_, name)| *name == usual);
        own.map(|(own, _)| *own)
            .chain([usual])
            .find_map(|name| given[name].as_str())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One that has only what every harness must have.
    pub fn plain(serves_with: &'static [&'static str]) -> &'static Harness {
        Box::leak(Box::new(Harness {
            name: "Plain",
            program: serves_with[0],
            serves_with,
            signs_in_with: "plain login",
            ..USUAL
        }))
    }

    #[test]
    fn each_is_described_and_has_a_program_of_its_own() {
        for (at, one) in ALL.iter().enumerate() {
            assert!(
                !one.name.is_empty() && !one.program.is_empty() && !one.signs_in_with.is_empty()
            );
            assert!(!one.serves_with.is_empty(), "{}", one.name);
            assert!(!one.program.contains(':'), "it marks the chats");
            assert!(!ALL[..at].contains(one), "{} is there twice", one.name);
        }
    }

    #[test]
    fn its_own_names_come_before_the_usual_ones() {
        let harness = Harness {
            inputs: &[("CommandLine", "command")],
            ..USUAL
        };
        let given = serde_json::json!({"CommandLine": "ls", "command": "run", "cwd": "/x"});
        assert_eq!(harness.input(&given, "command"), Some("ls"));
        assert_eq!(harness.input(&given, "cwd"), Some("/x"));
        assert_eq!(USUAL.input(&given, "command"), Some("run"));
        assert_eq!(harness.input(&given, "path"), None);
    }
}
