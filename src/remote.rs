use crate::Event;
use crate::mode::Mode;
use crate::plans::Access;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// Never part of a word, unlike a space or a new line.
const BETWEEN_WORDS: &str = "\0";

#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Type,
    Selected,
    Talk,
    TalkEnd,
    Hide,
    Settings,
    Look,
    Point(f32, f32),
    Ask(String),
    Mode(Option<Mode>),
    Wake(Option<bool>),
    Remind(String),
    Plan(Access, String),
    Plans,
    Cancel(String),
}

impl Order {
    pub fn read(words: &[&str]) -> Option<Self> {
        Some(match words {
            ["type"] => Self::Type,
            ["selected"] => Self::Selected,
            ["talk"] => Self::Talk,
            ["talk-end"] => Self::TalkEnd,
            ["hide"] => Self::Hide,
            ["settings"] => Self::Settings,
            ["look"] => Self::Look,
            ["point", x, y] => Self::Point(x.parse().ok()?, y.parse().ok()?),
            ["ask", rest @ ..] if !rest.is_empty() => Self::Ask(rest.join(" ")),
            ["mode"] => Self::Mode(None),
            ["mode", rest @ ..] => Self::Mode(Some(Mode::from_words(&rest.join(" "))?)),
            ["wake"] => Self::Wake(None),
            ["wake", "on"] => Self::Wake(Some(true)),
            ["wake", "off"] => Self::Wake(Some(false)),
            ["remind", rest @ ..] if !rest.is_empty() => Self::Remind(rest.join(" ")),
            ["plan", rest @ ..] => {
                let (access, rest) = read_access(rest)?;
                Self::Plan(access, rest.join(" "))
            }
            ["plans"] => Self::Plans,
            ["cancel", rest @ ..] if !rest.is_empty() => Self::Cancel(rest.join(" ")),
            _ => return None,
        })
    }
}

fn read_access<'a>(mut words: &'a [&'a str]) -> Option<(Access, &'a [&'a str])> {
    let mut access = Access::default();
    loop {
        words = match words {
            ["--chrome", rest @ ..] => {
                access.chrome = true;
                rest
            }
            ["--file", file, rest @ ..] => {
                access.files.push(file.into());
                rest
            }
            [] => return None,
            [first, ..] if first.starts_with("--") => return None,
            rest => return Some((access, rest)),
        };
    }
}

pub fn folder() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("quick-assistant")
}

fn address() -> PathBuf {
    folder().join("orders")
}

pub fn send(words: &[&str]) -> Result<String, String> {
    let not_running =
        "The assistant is not running. Start it with: systemctl --user start quick-assistant";
    let mut stream = UnixStream::connect(address()).map_err(|_| not_running.to_owned())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    stream
        .write_all(words.join(BETWEEN_WORDS).as_bytes())
        .map_err(|e| e.to_string())?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    stream
        .read_to_string(&mut answer)
        .map_err(|_| "The assistant did not answer.".to_owned())?;
    Ok(answer)
}

pub fn listen(events: Sender<Event>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    let only_me = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(folder(), only_me).map_err(|e| e.to_string())?;
    let address = address();
    if UnixStream::connect(&address).is_ok() {
        return Err("The assistant is already running.".into());
    }
    remove_leftover(&address);
    let listener = UnixListener::bind(&address).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let events = events.clone();
            std::thread::spawn(move || serve(stream, &events));
        }
    });
    Ok(())
}

fn remove_leftover(address: &Path) {
    let _ = std::fs::remove_file(address);
}

fn serve(mut stream: UnixStream, events: &Sender<Event>) -> Option<()> {
    let mut order = String::new();
    stream.read_to_string(&mut order).ok()?;
    let words: Vec<&str> = order.split(BETWEEN_WORDS).collect();
    let answer = match Order::read(&words) {
        Some(order) => {
            let (reply, answer) = mpsc::channel();
            events.send(Event::Order(order, reply)).ok()?;
            answer
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_default()
        }
        None => "I don't know that order.".to_owned(),
    };
    stream.write_all(answer.as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_orders() {
        assert_eq!(Order::read(&["type"]), Some(Order::Type));
        assert_eq!(
            Order::read(&["point", "10", "20.5"]),
            Some(Order::Point(10.0, 20.5))
        );
        assert_eq!(
            Order::read(&["ask", "what", "time"]),
            Some(Order::Ask("what time".into()))
        );
        assert_eq!(Order::read(&["point", "ten"]), None);
        assert_eq!(Order::read(&[]), None);
        assert_eq!(
            Order::read(&["mode", "always", "no"]),
            Some(Order::Mode(Some(Mode::AlwaysNo)))
        );
        assert_eq!(Order::read(&["mode", "whatever"]), None);
        assert_eq!(Order::read(&["wake", "on"]), Some(Order::Wake(Some(true))));
        assert_eq!(Order::read(&["wake", "maybe"]), None);
    }

    #[test]
    fn reads_what_a_job_may_look_at() {
        let access = Access {
            chrome: true,
            files: vec!["/home/me/to do.md".into()],
        };
        assert_eq!(
            Order::read(&[
                "plan",
                "--file",
                "/home/me/to do.md",
                "--chrome",
                "every day 08:00",
                "my day"
            ]),
            Some(Order::Plan(access, "every day 08:00 my day".into()))
        );
        assert_eq!(
            Order::read(&["plan", "17:00", "run", "--chrome"]),
            Some(Order::Plan(Access::default(), "17:00 run --chrome".into())),
            "after the time it is only a word"
        );
        assert_eq!(Order::read(&["plan", "--everything", "17:00", "x"]), None);
        assert_eq!(Order::read(&["plan", "--chrome"]), None);
    }

    #[test]
    fn keeps_every_line_of_a_question() {
        let (mut mine, theirs) = UnixStream::pair().unwrap();
        let (events, inbox) = smithay_client_toolkit::reexports::calloop::channel::channel();
        mine.write_all(
            ["ask", "a list:\n- one\n- two", "how many?"]
                .join(BETWEEN_WORDS)
                .as_bytes(),
        )
        .unwrap();
        mine.shutdown(Shutdown::Write).unwrap();
        let server = std::thread::spawn(move || serve(theirs, &events));
        let Ok(Event::Order(order, reply)) = inbox.recv() else {
            panic!("no order came")
        };
        assert_eq!(order, Order::Ask("a list:\n- one\n- two how many?".into()));
        reply.send("fine".into()).unwrap();
        server.join().unwrap();
        let mut answer = String::new();
        mine.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "fine");
    }
}
