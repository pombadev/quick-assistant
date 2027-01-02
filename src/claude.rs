use crate::ai::{Ai, Reply, RunningAi, Setup, said_instead};
use crate::asking::{Ask, Question};
use crate::changes::{Before, compare, file_name, file_now, path_line, plain_lines};
use crate::{Event, notes};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};

pub const INSTRUCTIONS: &str = include_str!("../assets/instructions.md");
const ABOUT_CHROME: &str = include_str!("../assets/chrome.md");

const CHROME: &str = "mcp__claude-in-chrome__";
const CHROME_UPLOAD_FILE: &str = "mcp__claude-in-chrome__file_upload";
const CHROME_UPLOAD_PICTURE: &str = "mcp__claude-in-chrome__upload_image";

const NEVER_ASKS_FOR: [&str; 18] = [
    "WebSearch",
    "WebFetch",
    "Bash(quick-assistant look)",
    "Bash(quick-assistant point:*)",
    "Bash(quick-assistant chats:*)",
    "Bash(quick-assistant remind:*)",
    "Bash(quick-assistant plans)",
    "Bash(niri msg --json windows)",
    "Bash(niri msg --json focused-window)",
    "Bash(niri msg --json outputs)",
    "Bash(pacman -Ss:*)",
    "Bash(pacman -Si:*)",
    "Bash(pacman -Q:*)",
    "Bash(pacman -Qi:*)",
    "Bash(command -v:*)",
    "Bash(niri msg action focus-window:*)",
    "Bash(playerctl:*)",
    "Bash(wpctl set-volume:*)",
];

const ABOUT_JOBS: &str = "It then runs by itself and skips whatever would need your permission. \
With --chrome it may read any page in your Chrome, but not click or type.";

/// Those of them that would disturb somebody who is doing something else.
const DISTURBS: [&str; 3] = [
    "Bash(quick-assistant look)",
    "Bash(quick-assistant point:*)",
    "Bash(niri msg action focus-window:*)",
];

/// What shows a page in Chrome without changing anything on it.
const ONLY_LOOKS: [&str; 6] = [
    "tabs_context_mcp",
    "tabs_create_mcp",
    "navigate",
    "read_page",
    "get_page_text",
    "find",
];
const ONLY_LOOKS_AROUND: [&str; 4] = ["screenshot", "scroll", "zoom", "wait"];

pub struct Claude {
    child: Child,
    stdin: ChildStdin,
    number: u64,
    requests: u64,
}

impl Claude {
    pub fn start(setup: Setup) -> std::io::Result<Self> {
        let Setup {
            number,
            home,
            pictures,
            settings,
            earlier_chat,
            unattended,
            events,
        } = setup;
        std::fs::create_dir_all(home)?;
        std::fs::create_dir_all(pictures)?;
        let mut command = Command::new("claude");
        command
            .args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
            ])
            .args([
                "--verbose",
                "--include-partial-messages",
                "--permission-prompt-tool",
                "stdio",
            ])
            .args([
                "--permission-mode",
                "default",
                "--model",
                "sonnet",
                "--effort",
                "low",
            ])
            .args(["--setting-sources", "", "--strict-mcp-config", "--chrome"])
            .args([
                "--append-system-prompt",
                &format!(
                    "{INSTRUCTIONS}{ABOUT_CHROME}{}{}",
                    settings.for_ai(),
                    notes::for_ai()
                ),
            ])
            .arg("--add-dir")
            .arg(pictures)
            .arg("--allowedTools")
            .args(free_to_use(unattended))
            .current_dir(home)
            .env("PATH", path_with_this_program())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        forget_outer_claude(&mut command);
        // Claude's own memory saves without asking. The notes here ask first.
        command.env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
        if let Some(chat) = earlier_chat {
            command.args(["--resume", chat]);
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");

        let complaints = std::thread::spawn(move || {
            BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
                .last()
                .unwrap_or_default()
        });
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                for reply in understand(&message) {
                    if events.send(Event::Ai(number, reply)).is_err() {
                        return;
                    }
                }
            }
            let last_words = complaints.join().unwrap_or_default();
            let _ = events.send(Event::Ai(number, Reply::Gone(last_words)));
        });
        Ok(Self {
            child,
            stdin,
            number,
            requests: 0,
        })
    }

    fn send(&mut self, message: Value) -> std::io::Result<()> {
        writeln!(self.stdin, "{message}")?;
        self.stdin.flush()
    }

    fn answer(&mut self, id: &str, response: Value) -> std::io::Result<()> {
        self.send(json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": id, "response": response},
        }))
    }
}

impl RunningAi for Claude {
    fn ai(&self) -> Ai {
        Ai::Claude
    }

    fn number(&self) -> u64 {
        self.number
    }

    fn say(&mut self, text: &str) -> std::io::Result<()> {
        self.send(json!({"type": "user", "message": {"role": "user", "content": text}}))
    }

    fn stop_working(&mut self) -> std::io::Result<()> {
        self.requests += 1;
        let id = format!("stop-{}", self.requests);
        self.send(json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}}))
    }

    fn allow(&mut self, question: &Question) -> std::io::Result<()> {
        self.answer(
            &question.id,
            json!({"behavior": "allow", "updatedInput": question.input}),
        )
    }

    fn refuse(&mut self, question: &Question, instead: Option<&str>) -> std::io::Result<()> {
        self.refuse_because(
            question,
            &instead.map_or("The user said no.".to_owned(), said_instead),
        )
    }

    fn refuse_because(&mut self, question: &Question, why: &str) -> std::io::Result<()> {
        self.answer(&question.id, json!({"behavior": "deny", "message": why}))
    }

    fn answer_all(&mut self, question: &Question, answers: &[String]) -> std::io::Result<()> {
        let mut input = question.input.clone();
        let asked = question.asks.iter().map(|ask| ask.text.clone());
        input["answers"] = asked
            .zip(answers)
            .map(|(asked, answer)| (asked, json!(answer)))
            .collect();
        self.answer(
            &question.id,
            json!({"behavior": "allow", "updatedInput": input}),
        )
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_to_use(unattended: bool) -> impl Iterator<Item = &'static str> {
    NEVER_ASKS_FOR
        .into_iter()
        .filter(move |rule| !(unattended && DISTURBS.contains(rule)))
}

/// Whether this only reads a web page in Chrome: no clicks, no typing, no code.
pub fn only_reads_a_page(question: &Question) -> bool {
    let input = &question.input;
    match question.tool.strip_prefix(CHROME) {
        // An address can also be a piece of code to run on the page.
        Some("navigate") => input["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("https://") || url.starts_with("http://")),
        Some("computer") => input["action"]
            .as_str()
            .is_some_and(|action| ONLY_LOOKS_AROUND.contains(&action)),
        Some(tool) => ONLY_LOOKS.contains(&tool),
        None => false,
    }
}

/// Whether this is one of the commands above and nothing more. Anything with a meaning to the shell counts as more.
pub fn never_asks_for(command: &str, unattended: bool) -> bool {
    const HAS_A_MEANING_TO_THE_SHELL: [char; 18] = [
        '$', '`', ';', '&', '|', '<', '>', '(', ')', '{', '}', '[', '*', '?', '~', '#', '!', '\\',
    ];
    let is_plain =
        !command.contains(HAS_A_MEANING_TO_THE_SHELL) && !command.contains(char::is_control);
    let mut rules =
        free_to_use(unattended).filter_map(|rule| rule.strip_prefix("Bash(")?.strip_suffix(')'));
    let fits = |rule: &str| match rule.strip_suffix(":*") {
        Some(start) => command
            .strip_prefix(start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')),
        None => command == rule,
    };
    is_plain && rules.any(fits)
}

/// Without this, a Claude Code that started the assistant would pass its own settings on, or even an API key.
pub fn forget_outer_claude(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        let name_text = name.to_string_lossy();
        if name_text.starts_with("CLAUDE") || name_text.starts_with("ANTHROPIC") {
            command.env_remove(name);
        }
    }
}

pub fn path_with_this_program() -> std::ffi::OsString {
    let here = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let usual = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(here.into_iter().chain(std::env::split_paths(&usual))).unwrap_or(usual)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn understand(message: &Value) -> Vec<Reply> {
    match message["type"].as_str() {
        Some("system") if message["subtype"] == "init" => {
            vec![Reply::Started {
                chat: text(&message["session_id"]),
            }]
        }
        Some("stream_event") => match message["event"]["type"].as_str() {
            Some("message_start") => vec![Reply::NewMessage],
            Some("content_block_delta") if message["event"]["delta"]["type"] == "text_delta" => {
                vec![Reply::Words(text(&message["event"]["delta"]["text"]))]
            }
            _ => vec![],
        },
        Some("assistant") => message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_use")
            .map(|block| Reply::Doing(doing(&text(&block["name"]), &block["input"])))
            .collect(),
        Some("control_request") if message["request"]["subtype"] == "can_use_tool" => {
            let request = &message["request"];
            vec![Reply::Asks(question(
                &text(&message["request_id"]),
                &text(&request["tool_name"]),
                &request["input"],
            ))]
        }
        Some("control_cancel_request") => vec![Reply::NoLongerAsks(text(&message["request_id"]))],
        Some("result") => {
            let failed = message["is_error"] == true;
            let why = message["result"].as_str().or(message["errors"][0].as_str());
            if failed && why.is_some_and(|why| why.starts_with("No conversation found")) {
                return vec![Reply::ChatLost];
            }
            let error = failed.then(|| why.unwrap_or("Something went wrong.").to_owned());
            vec![Reply::Finished { error }]
        }
        _ => vec![],
    }
}

pub fn doing(tool: &str, input: &Value) -> String {
    let command = input["command"].as_str().unwrap_or_default();
    match tool {
        "WebSearch" => "Searching the web".into(),
        "WebFetch" => "Reading a web page".into(),
        "Bash" if command.starts_with("quick-assistant look") => "Looking at your screen".into(),
        "Bash" if command.starts_with("quick-assistant point") => "Showing you where".into(),
        "Bash" if command.starts_with("quick-assistant chats") => {
            "Looking through old chats".into()
        }
        "Bash" if command.starts_with("quick-assistant remind") => "Setting a reminder".into(),
        "Bash" if command.starts_with("quick-assistant plans") => {
            "Looking at what is planned".into()
        }
        "Bash" => input["description"]
            .as_str()
            .unwrap_or("Running a command")
            .to_owned(),
        "Read" if text(&input["file_path"]).ends_with("screen.png") => {
            "Looking at your screen".into()
        }
        "Read" | "Glob" | "Grep" => "Looking through files".into(),
        "Edit" | "Write" => "Changing a file".into(),
        "AskUserQuestion" => "One question".into(),
        _ if tool.starts_with(CHROME) => "Using Chrome".into(),
        _ => "Working on it".into(),
    }
}

/// Knows Claude's tools by name. Other AIs' tools are given the name of the one that does the same.
pub fn question(id: &str, tool: &str, input: &Value) -> Question {
    let mut question = Question {
        id: id.to_owned(),
        tool: tool.to_owned(),
        input: input.clone(),
        title: format!("Use {tool}. Okay?"),
        ..Question::default()
    };
    match tool {
        "AskUserQuestion" => {
            question.asks = input["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Ask::read)
                .collect();
        }
        "Bash" => {
            let title = input["description"].as_str().unwrap_or("Run this command");
            question.title = format!("{}. Okay?", title.trim_end_matches('.'));
            let command = text(&input["command"]);
            if command.starts_with("quick-assistant plan ") {
                question.note = ABOUT_JOBS.into();
            }
            question.detail = plain_lines(&command);
        }
        "Edit" | "Write" | "NotebookEdit" => show_file_change(&mut question, tool, input),
        "Read" => {
            question.title = "Read this file. Okay?".into();
            question.detail = vec![path_line(&text(&input["file_path"]))];
        }
        "Glob" | "Grep" => {
            question.title = "Look through this folder. Okay?".into();
            question.detail = plain_lines(&text(&input["path"]));
        }
        _ if [CHROME_UPLOAD_FILE, CHROME_UPLOAD_PICTURE].contains(&tool) => {
            question.title = "Send a file to this web page. Okay?".into();
            question.sends_a_file = true;
            question.detail = plain_lines(&serde_json::to_string_pretty(input).unwrap_or_default());
        }
        _ if tool.starts_with(CHROME) => {
            question.title = "Use Chrome for this request?".into();
            question.note =
                "Yes lasts until this request is done. Sending a file asks again.".into();
            question.yes_covers_request = true;
            if let Some(url) = input["url"].as_str() {
                question.detail = plain_lines(&format!("Open {url}"));
            }
        }
        _ => {
            question.detail = plain_lines(&serde_json::to_string_pretty(input).unwrap_or_default())
        }
    }
    question
}

fn show_file_change(question: &mut Question, tool: &str, input: &Value) {
    let path = input["file_path"]
        .as_str()
        .or(input["notebook_path"].as_str())
        .unwrap_or_default();
    let mut verb = "Change";
    let changes = match tool {
        "Edit" => {
            if input["replace_all"] == true {
                question.note = "This changes every place in the file with this text.".into();
            }
            compare(&text(&input["old_string"]), &text(&input["new_string"]))
        }
        "Write" => {
            let new = text(&input["content"]);
            match file_now(path) {
                Before::Text(old) => compare(&old, &new),
                Before::Nothing => {
                    verb = "Create";
                    compare("", &new)
                }
                Before::Unreadable => {
                    question.note =
                        "This replaces everything in it. I can't show what is there now.".into();
                    compare("", &new)
                }
            }
        }
        _ => {
            if input["edit_mode"] == "delete" {
                question.note = "This deletes one part of the notebook.".into();
            } else if input["edit_mode"] != "insert" {
                question.note =
                    "This replaces one part of the notebook. I can't show what is there now."
                        .into();
            }
            compare("", &text(&input["new_source"]))
        }
    };
    if changes.is_empty() && question.note.is_empty() {
        question.note = "Nothing in the text would change.".into();
    }
    question.title = format!("{verb} {}. Okay?", file_name(path));
    question.detail = std::iter::once(path_line(path)).chain(changes).collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_becomes_a_yes_or_no_question_showing_the_exact_command() {
        let message = json!({"type": "control_request", "request_id": "7", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash",
            "input": {"command": "pkexec pacman -S obs-studio", "description": "Install OBS."}}});
        let Reply::Asks(question) = understand(&message).remove(0) else {
            panic!("not a question")
        };
        assert_eq!(question.title, "Install OBS. Okay?");
        assert_eq!(question.detail, plain_lines("pkexec pacman -S obs-studio"));
        assert!(question.asks.is_empty());
    }

    #[test]
    fn a_question_with_options_keeps_them() {
        let message = json!({"type": "control_request", "request_id": "8", "request": {
            "subtype": "can_use_tool", "tool_name": "AskUserQuestion",
            "input": {"questions": [{"question": "Tea?", "options": [{"label": "Yes"}, {"label": "Later"}]}]}}});
        let Reply::Asks(question) = understand(&message).remove(0) else {
            panic!("not a question")
        };
        assert_eq!(question.asks[0].text, "Tea?");
        let labels: Vec<&str> = question.asks[0]
            .choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect();
        assert_eq!(labels, ["Yes", "Later"]);
    }

    #[test]
    fn a_long_command_is_never_cut_off() {
        let command = "echo hello\n".repeat(400) + "rm -r important";
        let input = json!({"command": command, "description": "Say hello"});
        let question = question("1", "Bash", &input);
        assert_eq!(question.detail.len(), 401);
        assert_eq!(question.detail[400].text, "rm -r important");
    }

    #[test]
    fn a_file_change_shows_what_goes_and_what_comes() {
        let ask = |tool: &str, input: Value| question("1", tool, &input);
        let shown = |question: &Question| {
            question
                .detail
                .iter()
                .skip(1)
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        };
        let edit = ask(
            "Edit",
            json!({"file_path": "/x/wez.lua", "old_string": "size = 11", "new_string": "size = 13"}),
        );
        assert_eq!(edit.title, "Change wez.lua. Okay?");
        assert_eq!(shown(&edit), ["- size = 11", "+ size = 13"]);

        let file =
            std::env::temp_dir().join(format!("quick-assistant-change-{}", std::process::id()));
        let path = file.to_str().unwrap();
        let new = ask("Write", json!({"file_path": path, "content": "one\n"}));
        assert!(new.title.starts_with("Create ") && shown(&new) == ["+ one"]);
        std::fs::write(&file, "one\ntwo\n").unwrap();
        let over = ask("Write", json!({"file_path": path, "content": "one\n"}));
        std::fs::remove_file(&file).unwrap();
        assert!(over.title.starts_with("Change ") && shown(&over).contains(&"- two".to_owned()));
    }

    #[test]
    fn one_yes_covers_browsing_but_never_sending_a_file() {
        let ask = |tool: &str| question("9", &format!("{CHROME}{tool}"), &json!({}));
        assert!(ask("navigate").yes_covers_request);
        assert!(!ask("file_upload").yes_covers_request);
    }

    #[test]
    fn only_harmless_commands_go_without_asking() {
        for fine in [
            "quick-assistant look",
            "quick-assistant point 5 7",
            "quick-assistant chats 'tax form'",
            "quick-assistant remind in 5 minutes tea",
            "quick-assistant plans",
            "pacman -Ss obs",
        ] {
            assert!(never_asks_for(fine, false), "{fine}");
        }
        for not_fine in [
            "quick-assistant look now",
            "quick-assistant pointer",
            "quick-assistant remember x",
            "quick-assistant plan every day 08:00 x",
            "quick-assistant cancel tea",
            "pacman -S obs",
            "pacman -Ss obs; rm x",
            "pacman -Ss obs\nrm x",
            "pacman -Ss \"$(rm x)\"",
            "playerctl play > x",
            "",
        ] {
            assert!(!never_asks_for(not_fine, false), "{not_fine}");
        }
    }

    #[test]
    fn a_job_that_runs_by_itself_leaves_the_screen_alone() {
        let alone = |command: &str| never_asks_for(command, true);
        assert!(alone("quick-assistant remind 17:00 tea") && alone("playerctl play"));
        assert!(!alone("quick-assistant look") && !alone("quick-assistant point 5 7"));
        assert!(!alone("niri msg action focus-window --id 3"));
        let missing = |rule: &&str| !NEVER_ASKS_FOR.contains(rule);
        assert!(!DISTURBS.iter().any(missing), "they must be spelled alike");
    }

    #[test]
    fn reading_a_page_is_not_clicking_on_it() {
        let reads = |tool: &str, input: Value| {
            only_reads_a_page(&question("1", &format!("{CHROME}{tool}"), &input))
        };
        assert!(reads(
            "navigate",
            json!({"url": "https://calendar.google.com"})
        ));
        assert!(reads("get_page_text", json!({"tabId": 1})));
        assert!(reads("computer", json!({"action": "scroll"})));
        assert!(!reads("navigate", json!({"url": "javascript:send()"})));
        assert!(!reads("navigate", json!({})));
        for action in ["left_click", "type", "key", "left_click_drag"] {
            assert!(!reads("computer", json!({"action": action})), "{action}");
        }
        for tool in [
            "form_input",
            "javascript_tool",
            "file_upload",
            "browser_batch",
        ] {
            assert!(!reads(tool, json!({})), "{tool}");
        }
        assert!(!only_reads_a_page(&question(
            "1",
            "Bash",
            &json!({"command": "ls"})
        )));
    }

    #[test]
    fn a_failed_turn_says_why() {
        let message = json!({"type": "result", "is_error": true, "result": "Limit reached"});
        assert_eq!(
            understand(&message),
            [Reply::Finished {
                error: Some("Limit reached".into())
            }]
        );
    }
}
