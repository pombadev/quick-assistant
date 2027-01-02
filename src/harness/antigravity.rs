//! Google's Antigravity.
use super::{Harness, USUAL};
use serde_json::json;

pub static ANTIGRAVITY: Harness = Harness {
    name: "Antigravity",
    program: "agy",
    serves_with: &["agy", "acp"],
    signs_in_with: "agy login",
    instructions: include_str!("../../assets/antigravity.md"),
    takes_instructions: Some(|text| json!({"antigravity": {"systemPrompt": {"append": text}}})),
    asks_first: Some("default"),
    tools: &[
        ("search_web", "WebSearch"),
        ("ask_question", "AskUserQuestion"),
    ],
    inputs: &[
        ("CommandLine", "command"),
        ("Cwd", "cwd"),
        ("toolSummary", "description"),
        ("Path", "path"),
    ],
    edits_every_match: true,
    ..USUAL
};
