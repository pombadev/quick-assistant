//! Talks to an AI through the Agent Client Protocol, which many of them share.
use crate::ai::{Ai, Reply, RunningAi, Setup, said_instead};
use crate::asking::{Ask, Question};
use crate::claude::{self, INSTRUCTIONS};
use crate::{Event, chat_folder, notes};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ContentBlock, CreateElicitationRequest,
    CreateElicitationResponse, ElicitationAcceptAction, ElicitationAction, ElicitationCapabilities,
    ElicitationContentValue, ElicitationFormCapabilities, ErrorCode, Implementation,
    InitializeRequest, MessageId, NewSessionRequest, PermissionOption, PermissionOptionKind,
    PromptRequest, PromptResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, ResumeSessionRequest, SelectedPermissionOutcome, SessionId,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest, SetSessionModeRequest,
    StopReason, TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client, Error, Responder, V1};
use serde_json::{Value, json};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

const ABOUT_ANTIGRAVITY: &str = include_str!("../assets/antigravity.md");
/// The one in which it asks before it runs commands and changes files.
const ASKS_FIRST: &str = "default";
const MOST_REMINDERS: u32 = 5;

type Result<T> = std::result::Result<T, Error>;

pub struct Acp {
    ai: Ai,
    number: u64,
    line: Line,
}

/// Shared by the box and the thread that listens to the AI.
#[derive(Clone)]
struct Line {
    ai: Ai,
    number: u64,
    unattended: bool,
    events: Sender<Event>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// None until the chat is ready, which takes a few seconds.
    chat: Option<(ConnectionTo<Agent>, SessionId)>,
    unsent: VecDeque<String>,
    is_answering: bool,
    message: Option<MessageId>,
    open: HashMap<String, Open>,
    questions: u64,
    refusal: Option<Refusal>,
    reminders: u32,
    is_closed: bool,
    listener: Option<Waker>,
}

/// A question the AI is waiting on.
enum Open {
    Permission(
        Responder<RequestPermissionResponse, V1>,
        Vec<PermissionOption>,
    ),
    Form(Responder<CreateElicitationResponse, V1>, Vec<Field>),
}

/// A no can only be given without a reason. Some AIs then stop without a word, so the reason is sent after it.
struct Refusal {
    why: String,
    must_be_told: bool,
}

struct Start {
    home: PathBuf,
    pictures: PathBuf,
    instructions: String,
    earlier: Option<String>,
}

impl Acp {
    pub fn start(ai: Ai, setup: Setup) -> std::io::Result<Self> {
        let Setup {
            number,
            home,
            pictures,
            settings,
            earlier_chat,
            unattended,
            events,
        } = setup;
        // It changes files in the folder for temporary files without asking, so it must not be the usual one.
        let temporary = pictures.join("temporary");
        std::fs::create_dir_all(home)?;
        std::fs::create_dir_all(&temporary)?;
        if !ai.is_installed() {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        let program = AcpAgentConfig::new(ai.program())
            .arg("acp")
            .env("PATH", claude::path_with_this_program().to_string_lossy())
            .env("TMPDIR", temporary.to_string_lossy());
        let start = Start {
            home: home.to_owned(),
            pictures: pictures.to_owned(),
            instructions: format!(
                "{INSTRUCTIONS}{ABOUT_ANTIGRAVITY}{}{}",
                settings.for_ai(),
                notes::for_ai()
            ),
            earlier: earlier_chat.map(str::to_owned),
        };
        let line = Line {
            ai,
            number,
            unattended,
            events,
            state: Arc::default(),
        };
        let listener = line.clone();
        std::thread::spawn(move || {
            let ended = wait_for(listener.clone().listen(AcpAgent::new(program), start));
            let why = ended.err().map(|error| in_words(ai, &error));
            let mut state = listener.state();
            state.chat = None;
            for _ in state.unsent.drain(..).filter(|_| why.is_some()) {
                listener.tell(Reply::Finished { error: why.clone() });
            }
            drop(state);
            listener.tell(Reply::Gone(why.unwrap_or_default()));
        });
        Ok(Self { ai, number, line })
    }

    fn take_open(&self, question: &Question) -> Option<Open> {
        self.line.state().open.remove(&question.id)
    }

    fn turn_down(&self, question: &Question, refusal: Refusal) -> std::io::Result<()> {
        self.line.state().refusal = Some(refusal);
        self.take_open(question)
            .map_or(Ok(()), |open| done(open.refuse()))
    }
}

impl RunningAi for Acp {
    fn ai(&self) -> Ai {
        self.ai
    }

    fn number(&self) -> u64 {
        self.number
    }

    fn say(&mut self, text: &str) -> std::io::Result<()> {
        let mut state = self.line.state();
        state.reminders = 0;
        state.unsent.push_back(text.to_owned());
        drop(state);
        done(self.line.send_next())
    }

    fn stop_working(&mut self) -> std::io::Result<()> {
        let mut state = self.line.state();
        state.refusal = None;
        for _ in state.unsent.drain(..) {
            self.line.tell(Reply::Finished { error: None });
        }
        if let Some((connection, chat)) = state.chat.as_ref().filter(|_| state.is_answering) {
            let _ = connection.send_notification(CancelNotification::new(chat.clone()));
        }
        for (_, open) in state.open.drain() {
            let _ = open.give_up();
        }
        Ok(())
    }

    fn allow(&mut self, question: &Question) -> std::io::Result<()> {
        self.take_open(question)
            .map_or(Ok(()), |open| done(open.allow()))
    }

    fn refuse(&mut self, question: &Question, instead: Option<&str>) -> std::io::Result<()> {
        let no = || {
            "The user said no. Do not look for a way around it. Say in one short sentence what was left out.".to_owned()
        };
        self.turn_down(
            question,
            Refusal {
                why: instead.map_or_else(no, said_instead),
                must_be_told: instead.is_some(),
            },
        )
    }

    fn refuse_because(&mut self, question: &Question, why: &str) -> std::io::Result<()> {
        self.turn_down(
            question,
            Refusal {
                why: why.to_owned(),
                must_be_told: false,
            },
        )
    }

    fn answer_all(&mut self, question: &Question, answers: &[String]) -> std::io::Result<()> {
        self.take_open(question)
            .map_or(Ok(()), |open| done(open.answer(answers)))
    }
}

impl Drop for Acp {
    fn drop(&mut self) {
        let mut state = self.line.state();
        state.is_closed = true;
        if let Some(listener) = state.listener.take() {
            listener.wake();
        }
    }
}

fn done(result: Result<()>) -> std::io::Result<()> {
    result.map_err(std::io::Error::other)
}

impl Line {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn tell(&self, reply: Reply) {
        let _ = self.events.send(Event::Ai(self.number, reply));
    }

    async fn listen(self, agent: AcpAgent, start: Start) -> Result<()> {
        let (updates, permissions, forms) = (self.clone(), self.clone(), self.clone());
        Client
            .v1()
            .on_receive_notification(
                async move |news: SessionNotification, _| {
                    updates.hear(news.update);
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .on_receive_request(
                async move |request: RequestPermissionRequest, responder, _| {
                    permissions.ask_permission(request, responder)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |request: CreateElicitationRequest, responder, _| {
                    forms.ask_choices(&request, responder)
                },
                agent_client_protocol::on_receive_request!(),
            )
            .connect_with(agent, async move |connection: ConnectionTo<Agent>| {
                let talk = async {
                    let Some(chat) = self.open_chat(&connection, start).await? else {
                        return Ok(());
                    };
                    self.state().chat = Some((connection.clone(), chat));
                    self.send_next()?;
                    connection.incoming_closed().await;
                    Ok(())
                };
                self.until_closed(talk).await
            })
            .await
    }

    async fn until_closed(&self, talk: impl Future<Output = Result<()>>) -> Result<()> {
        let mut talk = pin!(talk);
        poll_fn(|context| {
            let mut state = self.state();
            if state.is_closed {
                return Poll::Ready(Ok(()));
            }
            state.listener = Some(context.waker().clone());
            drop(state);
            talk.as_mut().poll(context)
        })
        .await
    }

    async fn open_chat(
        &self,
        connection: &ConnectionTo<Agent>,
        start: Start,
    ) -> Result<Option<SessionId>> {
        let forms = ElicitationCapabilities::new().form(ElicitationFormCapabilities::new());
        let hello = InitializeRequest::new(ProtocolVersion::V1)
            .client_capabilities(ClientCapabilities::new().elicitation(forms))
            .client_info(Implementation::new("bendy", env!("CARGO_PKG_VERSION")));
        connection.send_request(hello).block_task().await?;

        let extra = json!({"antigravity": {"systemPrompt": {"append": start.instructions}}});
        let extra = extra.as_object().cloned();
        let folders = vec![start.pictures];
        let (chat, modes, options) = if let Some(earlier) = start.earlier {
            let resume = ResumeSessionRequest::new(earlier.clone(), start.home)
                .additional_directories(folders)
                .meta(extra);
            match connection.send_request(resume).block_task().await {
                Ok(chat) => (earlier.into(), chat.modes, chat.config_options),
                Err(error) if error.code == ErrorCode::AuthRequired => return Err(error),
                Err(_) => {
                    self.tell(Reply::ChatLost);
                    return Ok(None);
                }
            }
        } else {
            let new = NewSessionRequest::new(start.home)
                .additional_directories(folders)
                .meta(extra);
            let chat = connection.send_request(new).block_task().await?;
            (chat.session_id, chat.modes, chat.config_options)
        };
        if modes.is_some_and(|modes| *modes.current_mode_id.0 != *ASKS_FIRST) {
            connection
                .send_request(SetSessionModeRequest::new(chat.clone(), ASKS_FIRST))
                .block_task()
                .await?;
        }
        if let Some(thinking) = quick_thinking(&json!(options)) {
            let quick = SetSessionConfigOptionRequest::new(chat.clone(), thinking, "low");
            let _ = connection.send_request(quick).block_task().await;
        }
        Ok(Some(chat))
    }

    /// One message at a time: the next one waits until this one is answered.
    fn send_next(&self) -> Result<()> {
        let mut state = self.state();
        if state.is_answering {
            return Ok(());
        }
        let Some((connection, chat)) = state.chat.clone() else {
            return Ok(());
        };
        let Some(words) = state.unsent.pop_front() else {
            return Ok(());
        };
        state.is_answering = true;
        state.refusal = None;
        drop(state);
        self.tell(Reply::Started {
            chat: self.ai.chat_named(&chat.0),
        });
        let line = self.clone();
        let message = PromptRequest::new(chat, vec![ContentBlock::Text(TextContent::new(words))]);
        connection
            .send_request(message)
            .on_receiving_result(async move |answer| line.answered(answer))
    }

    fn answered(&self, answer: Result<PromptResponse>) -> Result<()> {
        let mut state = self.state();
        state.is_answering = false;
        for id in std::mem::take(&mut state.open).into_keys() {
            self.tell(Reply::NoLongerAsks(id));
        }
        let error = match answer {
            Ok(answer) => match answer.stop_reason {
                StopReason::EndTurn => {
                    if let Some(refusal) = state
                        .refusal
                        .take()
                        .filter(|_| state.reminders < MOST_REMINDERS)
                    {
                        state.reminders += 1;
                        state.unsent.push_front(refusal.why);
                        drop(state);
                        return self.send_next();
                    }
                    None
                }
                StopReason::Cancelled => None,
                StopReason::MaxTokens => {
                    Some("The answer got too long, so it was cut off.".to_owned())
                }
                StopReason::MaxTurnRequests => {
                    Some("It took too many steps and stopped.".to_owned())
                }
                StopReason::Refusal => {
                    Some(format!("{} does not want to answer this.", self.ai.name()))
                }
                _ => Some("It stopped for an unknown reason.".to_owned()),
            },
            Err(error) => Some(in_words(self.ai, &error)),
        };
        drop(state);
        self.tell(Reply::Finished { error });
        self.send_next()
    }

    fn hear(&self, update: SessionUpdate) {
        match update {
            SessionUpdate::AgentMessageChunk(part) => {
                let ContentBlock::Text(words) = part.content else {
                    return;
                };
                let mut state = self.state();
                if state.message != part.message_id {
                    state.message = part.message_id;
                    self.tell(Reply::NewMessage);
                }
                // It went on by itself after the no.
                state.refusal.take_if(|refusal| !refusal.must_be_told);
                drop(state);
                self.tell(Reply::Words(words.text));
            }
            SessionUpdate::ToolCall(call) => self.tell(Reply::Doing(doing(&json!(call)))),
            _ => {}
        }
    }

    fn keep_open(&self, open: Open) -> String {
        let mut state = self.state();
        state.questions += 1;
        let id = state.questions.to_string();
        state.open.insert(id.clone(), open);
        id
    }

    fn ask_permission(
        &self,
        request: RequestPermissionRequest,
        responder: Responder<RequestPermissionResponse, V1>,
    ) -> Result<()> {
        let (tool, input) = in_claudes_terms(&json!(request.tool_call));
        let open = Open::Permission(responder, request.options);
        if tool == "Bash"
            && input["command"]
                .as_str()
                .is_some_and(|command| claude::never_asks_for(command, self.unattended))
        {
            return open.allow();
        }
        let mut question = claude::question(&self.keep_open(open), &tool, &input);
        if tool == SEVERAL_FILES {
            question.title = "Change these files?".into();
        }
        self.tell(Reply::Asks(question));
        Ok(())
    }

    fn ask_choices(
        &self,
        request: &CreateElicitationRequest,
        responder: Responder<CreateElicitationResponse, V1>,
    ) -> Result<()> {
        let request = json!(request);
        let fields = Field::all(&request["requestedSchema"]["properties"]);
        if fields.is_empty() {
            return responder.respond(CreateElicitationResponse::new(ElicitationAction::Cancel));
        }
        let asks = fields.iter().map(|field| field.ask.clone()).collect();
        let id = self.keep_open(Open::Form(responder, fields));
        self.tell(Reply::Asks(Question {
            id,
            tool: "AskUserQuestion".into(),
            asks,
            ..Question::default()
        }));
        Ok(())
    }
}

impl Open {
    fn choose(self, kind: PermissionOptionKind) -> Result<()> {
        match self {
            Self::Permission(responder, options) => {
                let option = options.into_iter().find(|option| option.kind == kind);
                let outcome = option.map_or(RequestPermissionOutcome::Cancelled, |option| {
                    RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                        option.option_id,
                    ))
                });
                responder.respond(RequestPermissionResponse::new(outcome))
            }
            Self::Form(responder, _) => {
                responder.respond(CreateElicitationResponse::new(ElicitationAction::Decline))
            }
        }
    }

    fn allow(self) -> Result<()> {
        self.choose(PermissionOptionKind::AllowOnce)
    }

    fn refuse(self) -> Result<()> {
        self.choose(PermissionOptionKind::RejectOnce)
    }

    fn give_up(self) -> Result<()> {
        match self {
            Self::Permission(responder, _) => responder.respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Cancelled,
            )),
            Self::Form(responder, _) => {
                responder.respond(CreateElicitationResponse::new(ElicitationAction::Cancel))
            }
        }
    }

    fn answer(self, answers: &[String]) -> Result<()> {
        let Self::Form(responder, fields) = self else {
            return self.refuse();
        };
        let filled: BTreeMap<_, _> = fields
            .iter()
            .zip(answers)
            .flat_map(|(field, answer)| field.fill(answer))
            .collect();
        let accept = ElicitationAcceptAction::new().content(filled);
        responder.respond(CreateElicitationResponse::new(ElicitationAction::Accept(
            accept,
        )))
    }
}

/// One question of a form.
#[derive(Debug, PartialEq)]
struct Field {
    name: String,
    ask: Ask,
    /// What stands for each choice in the answer.
    values: Vec<String>,
    /// The field for an answer in the user's own words.
    other: Option<String>,
}

impl Field {
    fn all(properties: &Value) -> Vec<Self> {
        let Some(properties) = properties.as_object() else {
            return vec![];
        };
        let is_other = |name: &str| {
            name.strip_suffix("_other")
                .is_some_and(|name| properties.contains_key(name))
        };
        properties
            .iter()
            .filter(|(name, _)| !is_other(name))
            .map(|(name, field)| Self::read(name, field, properties))
            .collect()
    }

    fn read(name: &str, field: &Value, all: &serde_json::Map<String, Value>) -> Self {
        let several = field["type"] == "array";
        let list = if several { &field["items"] } else { field };
        let named = ["oneOf", "anyOf"]
            .iter()
            .find_map(|key| list[*key].as_array());
        let options: Vec<Value> = match (named, list["enum"].as_array()) {
            (Some(named), _) => named.clone(),
            (None, Some(bare)) => bare
                .iter()
                .map(|value| json!({"const": value, "title": value}))
                .collect(),
            (None, None) => vec![],
        };
        let labels = options
            .iter()
            .map(|option| json!({"label": option["title"], "description": option["description"]}));
        let text = field["title"]
            .as_str()
            .or(field["description"].as_str())
            .unwrap_or(name);
        let other = format!("{name}_other");
        Self {
            ask: Ask::read(
                &json!({"question": text, "multiSelect": several, "options": labels.collect::<Vec<_>>()}),
            ),
            values: options
                .iter()
                .map(|option| option["const"].as_str().unwrap_or_default().to_owned())
                .collect(),
            other: all.contains_key(&other).then_some(other),
            name: name.to_owned(),
        }
    }

    /// The box gives the names of the picked choices, then the user's own words, with commas in between.
    fn fill(&self, answer: &str) -> Vec<(String, ElicitationContentValue)> {
        let mut picked = vec![];
        let mut rest = answer;
        for (choice, value) in self.ask.choices.iter().zip(&self.values) {
            let after = rest
                .strip_prefix(choice.label.as_str())
                .filter(|_| self.ask.several || picked.is_empty());
            if let Some(after) = after.and_then(|after| {
                if after.is_empty() {
                    Some(after)
                } else {
                    after.strip_prefix(", ")
                }
            }) {
                picked.push(value.clone());
                rest = after;
            }
        }
        let mut filled = vec![];
        if !rest.is_empty() {
            filled.push((
                self.other.as_ref().unwrap_or(&self.name).clone(),
                ElicitationContentValue::String(rest.to_owned()),
            ));
        }
        if self.ask.several && !picked.is_empty() {
            filled.push((
                self.name.clone(),
                ElicitationContentValue::StringArray(picked),
            ));
        } else if let Some(value) = picked.pop() {
            filled.push((self.name.clone(), ElicitationContentValue::String(value)));
        }
        filled
    }
}

pub const SEVERAL_FILES: &str = "Files";

/// For the shell, so that it stays one word whatever is in it.
fn quoted(path: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+,@".contains(c);
    if path.chars().all(is_plain) {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// The tool and its input as Claude would have called it, so that the card, Undo and dropped files work the same.
fn in_claudes_terms(call: &Value) -> (String, Value) {
    let given = &call["rawInput"];
    let word = |names: [&str; 2]| names.iter().find_map(|name| given[*name].as_str());
    let changes: Vec<&Value> = call["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == "diff")
        .collect();
    let path = call["locations"][0]["path"]
        .as_str()
        .or(word(["Path", "path"]));
    match (call["kind"].as_str(), changes.as_slice()) {
        (Some("execute"), _) if let Some(command) = word(["CommandLine", "command"]) => {
            let command = match word(["Cwd", "cwd"]) {
                Some(folder) if !folder.is_empty() && Path::new(folder) != chat_folder() => {
                    format!("cd {} && {command}", quoted(folder))
                }
                _ => command.to_owned(),
            };
            (
                "Bash".into(),
                json!({"command": command, "description": word(["toolSummary", "description"])}),
            )
        }
        (Some("edit"), [change]) => match change["oldText"].as_str() {
            Some(old) => {
                let input = json!({
                    "file_path": change["path"],
                    "old_string": old,
                    "new_string": change["newText"],
                    "replace_all": is_there_twice(&change["path"], old),
                });
                ("Edit".into(), input)
            }
            None => (
                "Write".into(),
                json!({"file_path": change["path"], "content": change["newText"]}),
            ),
        },
        (Some("edit" | "delete" | "move"), _) => {
            let places = call["locations"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(changes.iter().copied());
            let paths: Vec<&Value> = places.map(|place| &place["path"]).collect();
            (
                SEVERAL_FILES.into(),
                json!({"paths": paths, "changes": changes, "asked": given, "title": call["title"]}),
            )
        }
        (Some("read"), _) if path.is_some() => ("Read".into(), json!({"file_path": path})),
        _ => (
            call["name"]
                .as_str()
                .or(call["title"].as_str())
                .unwrap_or("a tool")
                .to_owned(),
            given.clone(),
        ),
    }
}

/// Its edits change every place with the same text.
fn is_there_twice(path: &Value, text: &str) -> bool {
    let now = path
        .as_str()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    !text.is_empty() && now.matches(text).nth(1).is_some()
}

fn doing(call: &Value) -> String {
    match (call["kind"].as_str(), call["name"].as_str()) {
        (_, Some("search_web")) => claude::doing("WebSearch", &Value::Null),
        (_, Some("ask_question")) => claude::doing("AskUserQuestion", &Value::Null),
        (Some("edit" | "delete" | "move"), _) => claude::doing("Edit", &Value::Null),
        (Some("search"), _) => claude::doing("Grep", &Value::Null),
        (Some("fetch"), _) => claude::doing("WebFetch", &Value::Null),
        _ => {
            let (tool, input) = in_claudes_terms(call);
            claude::doing(&tool, &input)
        }
    }
}

/// The name of the setting for how long it thinks, if that can be made short.
fn quick_thinking(options: &Value) -> Option<String> {
    let option = options
        .as_array()?
        .iter()
        .find(|option| option["category"] == "thought_level")?;
    let has_low = option["options"]
        .as_array()?
        .iter()
        .any(|choice| choice["value"] == "low");
    let is_low = option["currentValue"] == "low";
    (has_low && !is_low).then(|| option["id"].as_str().map(str::to_owned))?
}

fn in_words(ai: Ai, error: &Error) -> String {
    if error.code == ErrorCode::AuthRequired {
        return format!(
            "{} is not signed in. Run `{} login` in a terminal, then ask again.",
            ai.name(),
            ai.program()
        );
    }
    let why = match &error.data {
        Some(Value::String(more)) => format!("{}: {more}", error.message),
        _ => error.message.clone(),
    };
    format!("{} reported a problem: {why}", ai.name())
}

/// Runs one task on this thread until it is done.
fn wait_for<T>(task: impl Future<Output = T>) -> T {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut task = pin!(task);
    loop {
        if let Poll::Ready(done) = task.as_mut().poll(&mut Context::from_waker(&waker)) {
            return done;
        }
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_shown_and_kept_like_claudes() {
        let call = json!({"kind": "execute", "title": "rm a", "name": "run_command",
            "rawInput": {"CommandLine": "rm /x/a", "WaitMsBeforeAsync": 5000, "toolSummary": "Delete a"}});
        let (tool, input) = in_claudes_terms(&call);
        assert_eq!(
            (tool.as_str(), &input["command"]),
            ("Bash", &json!("rm /x/a"))
        );
        assert_eq!(claude::question("1", &tool, &input).title, "Delete a?");
        assert_eq!(doing(&call), "Delete a");
    }

    #[test]
    fn a_command_for_another_folder_says_so() {
        let command = |folder: &str| {
            let call = json!({"kind": "execute",
                "rawInput": {"CommandLine": "rm a.txt", "Cwd": folder}});
            let (_, input) = in_claudes_terms(&call);
            input["command"].as_str().unwrap().to_owned()
        };
        assert_eq!(command("/x/y"), "cd /x/y && rm a.txt");
        assert_eq!(command("/x/it's here"), r"cd '/x/it'\''s here' && rm a.txt");
        assert_eq!(command(chat_folder().to_str().unwrap()), "rm a.txt");
        assert_eq!(command(""), "rm a.txt");
    }

    #[test]
    fn a_file_change_is_shown_and_kept_like_claudes() {
        let file = std::env::temp_dir().join(format!("bendy-acp-{}", std::process::id()));
        std::fs::write(&file, "aa\nbb\naa\n").unwrap();
        let change = |old: Option<&str>| {
            let part = json!({"type": "diff", "path": file, "oldText": old, "newText": "cc"});
            in_claudes_terms(&json!({"kind": "edit", "content": [part]}))
        };
        let (tool, input) = change(Some("aa"));
        assert_eq!(
            (tool.as_str(), &input["replace_all"]),
            ("Edit", &json!(true))
        );
        assert!(
            claude::question("1", &tool, &input)
                .note
                .contains("every place")
        );
        assert_eq!(change(Some("bb")).1["replace_all"], false);
        assert_eq!(change(None).0, "Write");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn what_it_does_not_know_is_shown_in_full() {
        let call = json!({"kind": "other", "title": "Send mail", "rawInput": {"to": "Sam"}});
        let (tool, input) = in_claudes_terms(&call);
        let question = claude::question("1", &tool, &input);
        assert_eq!(question.title, "Use “Send mail”?");
        assert!(question.detail.iter().any(|line| line.text.contains("Sam")));
        let (tool, input) = in_claudes_terms(
            &json!({"kind": "delete", "locations": [{"path": "/x/a"}, {"path": "/x/b"}]}),
        );
        assert_eq!(
            (tool.as_str(), &input["paths"]),
            (SEVERAL_FILES, &json!(["/x/a", "/x/b"]))
        );
    }

    #[test]
    fn answers_go_into_the_right_fields() {
        let named = |names: [&str; 2]| {
            json!(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| json!({"const": (i + 1).to_string(), "title": name}))
                    .collect::<Vec<_>>()
            )
        };
        let form = json!({
            "q1": {"type": "array", "title": "Which fruits?", "items": {"anyOf": named(["Apple", "Pear"])}},
            "q1_other": {"type": "string", "title": "Other"},
            "q2": {"type": "string", "title": "Final step: send it?", "oneOf": named(["Yes, send", "No"])},
            "q2_other": {"type": "string", "title": "Other"},
        });
        let fields = Field::all(&form);
        assert_eq!(
            fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            ["q1", "q2"]
        );
        assert!(fields[0].ask.several && !fields[1].ask.several && fields[1].ask.final_step);
        let text = |name: &str, words: &str| {
            (
                name.to_owned(),
                ElicitationContentValue::String(words.into()),
            )
        };
        let list = |values: &[&str]| {
            let values = values.iter().map(|value| (*value).to_owned()).collect();
            (
                "q1".to_owned(),
                ElicitationContentValue::StringArray(values),
            )
        };
        assert_eq!(fields[0].fill("Apple, Pear"), [list(&["1", "2"])]);
        assert_eq!(
            fields[0].fill("Pear, and figs, dates"),
            [text("q1_other", "and figs, dates"), list(&["2"])]
        );
        assert_eq!(fields[1].fill("Yes, send"), [text("q2", "1")]);
        assert_eq!(fields[1].fill("Not now"), [text("q2_other", "Not now")]);
        assert_eq!(fields[1].fill(""), []);
    }

    #[test]
    fn thinks_only_briefly_if_it_can() {
        let options = |now: &str| {
            json!([{"id": "thought_level", "category": "thought_level", "currentValue": now,
            "options": [{"value": "low"}, {"value": "high"}]}])
        };
        assert_eq!(
            quick_thinking(&options("high")).as_deref(),
            Some("thought_level")
        );
        assert_eq!(quick_thinking(&options("low")), None);
        assert_eq!(quick_thinking(&Value::Null), None);
    }
}
