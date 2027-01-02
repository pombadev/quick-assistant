//! Just enough D-Bus, the way desktop programs talk to each other, for the icon in the top bar and for hearing
//! whether the desktop is dark or light.
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::os::unix::{fs::MetadataExt, net::UnixStream};
use std::sync::{Arc, Mutex, PoisonError};

pub const BUS: &str = "org.freedesktop.DBus";

pub const CALL: u8 = 1;
pub const ANSWER: u8 = 2;
pub const REFUSAL: u8 = 3;
pub const SIGNAL: u8 = 4;
const WANTS_NO_ANSWER: u8 = 1;
const LARGEST_MESSAGE: usize = 1 << 20;

/// Values laid out the way D-Bus wants them: the smallest byte first, each lined up to its own size.
#[derive(Default)]
pub struct Packer(pub Vec<u8>);

impl Packer {
    pub fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    pub fn number(&mut self, value: u32) {
        self.align(4);
        self.0.extend(value.to_le_bytes());
    }

    pub fn text(&mut self, text: &str) {
        self.number(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    pub fn kind(&mut self, kind: &str) {
        self.0.push(kind.len() as u8);
        self.0.extend(kind.as_bytes());
        self.0.push(0);
    }

    pub fn list(&mut self, item_alignment: usize, fill: impl FnOnce(&mut Self)) {
        self.number(0);
        let length_at = self.0.len() - 4;
        self.align(item_alignment);
        let start = self.0.len();
        fill(self);
        let length = (self.0.len() - start) as u32;
        self.0[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }
}

pub struct Unpacker<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Unpacker<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(taken)
    }

    pub fn number(&mut self) -> Option<u32> {
        self.at = self.at.next_multiple_of(4);
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn text(&mut self) -> Option<String> {
        let length = self.number()? as usize;
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        self.take(1).map(|_| text)
    }

    pub fn kind(&mut self) -> Option<&'a [u8]> {
        let length = self.take(1)?[0] as usize;
        let kind = self.take(length)?;
        self.take(1).map(|_| kind)
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Message {
    pub sort: u8,
    pub flags: u8,
    pub number: u32,
    /// The number of the call this is the answer to.
    pub answers: u32,
    pub interface: String,
    pub member: String,
    pub sender: String,
    pub body: Vec<u8>,
}

impl Message {
    pub fn read(from: &mut impl Read) -> Result<Self> {
        let garbled = || Error::other("the bus sent something unreadable");
        let mut start = [0; 16];
        from.read_exact(&mut start)?;
        let number = |at: usize| {
            u32::from_le_bytes([start[at], start[at + 1], start[at + 2], start[at + 3]])
        };
        let (body_length, fields_length) = (number(4) as usize, number(12) as usize);
        if start[0] != b'l' || body_length > LARGEST_MESSAGE || fields_length > LARGEST_MESSAGE {
            return Err(garbled());
        }
        let mut fields = vec![0; fields_length.next_multiple_of(8)];
        from.read_exact(&mut fields)?;
        let mut body = vec![0; body_length];
        from.read_exact(&mut body)?;

        let mut message = Self {
            sort: start[1],
            flags: start[2],
            number: number(8),
            body,
            ..Self::default()
        };
        let mut fields = Unpacker {
            bytes: &fields[..fields_length],
            at: 0,
        };
        while fields.at < fields_length {
            fields.at = fields.at.next_multiple_of(8);
            let Some(field) = fields.take(1) else { break };
            match fields.kind().ok_or_else(garbled)? {
                b"s" | b"o" => {
                    let text = fields.text().ok_or_else(garbled)?;
                    match field[0] {
                        2 => message.interface = text,
                        3 => message.member = text,
                        7 => message.sender = text,
                        _ => {}
                    }
                }
                b"u" => {
                    let number = fields.number().ok_or_else(garbled)?;
                    if field[0] == 5 {
                        message.answers = number;
                    }
                }
                b"g" => drop(fields.kind().ok_or_else(garbled)?),
                _ => return Err(garbled()),
            }
        }
        Ok(message)
    }

    pub fn texts(&self) -> impl Iterator<Item = String> {
        let mut body = Unpacker {
            bytes: &self.body,
            at: 0,
        };
        std::iter::from_fn(move || body.text())
    }
}

fn pack(
    sort: u8,
    number: u32,
    fields: &[(u8, &str, &str)],
    answers: Option<u32>,
    body: &[u8],
) -> Vec<u8> {
    let mut packed = Packer(vec![b'l', sort, 0, 1]);
    packed.number(body.len() as u32);
    packed.number(number);
    packed.list(8, |list| {
        for (field, kind, value) in fields {
            list.align(8);
            list.0.push(*field);
            list.kind(kind);
            if *kind == "g" {
                list.kind(value)
            } else {
                list.text(value)
            }
        }
        if let Some(answers) = answers {
            list.align(8);
            list.0.push(5);
            list.kind("u");
            list.number(answers);
        }
    });
    packed.align(8);
    packed.0.extend(body);
    packed.0
}

pub struct Bus {
    pub stream: BufReader<UnixStream>,
    /// Messages are numbered.
    sent: u32,
    /// Held while a message is written, so that two of them do not get mixed up.
    writing: Arc<Mutex<()>>,
}

/// Tells everybody who listens that something changed, while another thread waits for messages.
pub struct Crier {
    stream: UnixStream,
    sent: u32,
    writing: Arc<Mutex<()>>,
}

impl Crier {
    /// Far from the numbers that the bus itself counts up.
    const FIRST: u32 = 1 << 30;

    pub fn cry(&mut self, path: &str, interface: &str, member: &str) -> Result<()> {
        self.sent += 1;
        let fields = [(1, "o", path), (2, "s", interface), (3, "s", member)];
        let message = pack(SIGNAL, Self::FIRST + self.sent, &fields, None, &[]);
        let _alone = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.stream.write_all(&message)
    }
}

impl Bus {
    pub fn connect() -> Result<Self> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
        let path = address
            .split([';', ','])
            .find_map(|part| part.strip_prefix("unix:path="));
        let usual = || {
            format!(
                "{}/bus",
                std::env::var("XDG_RUNTIME_DIR").unwrap_or_default()
            )
        };
        let mut stream =
            BufReader::new(UnixStream::connect(path.map_or_else(usual, str::to_owned))?);

        let me = std::fs::metadata("/proc/self")?.uid().to_string();
        let me: String = me.bytes().map(|digit| format!("{digit:02x}")).collect();
        write!(stream.get_mut(), "\0AUTH EXTERNAL {me}\r\n")?;
        let mut welcome = String::new();
        stream.read_line(&mut welcome)?;
        if !welcome.starts_with("OK ") {
            return Err(Error::other("the bus did not let me in"));
        }
        write!(stream.get_mut(), "BEGIN\r\n")?;
        let mut bus = Self {
            stream,
            sent: 0,
            writing: Arc::default(),
        };
        bus.call(
            BUS,
            "/org/freedesktop/DBus",
            "Hello",
            "",
            &Packer::default(),
        )?;
        Ok(bus)
    }

    pub fn send(
        &mut self,
        sort: u8,
        fields: &[(u8, &str, &str)],
        answers: Option<u32>,
        body: &Packer,
    ) -> Result<()> {
        self.sent += 1;
        let message = pack(sort, self.sent, fields, answers, &body.0);
        let _alone = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.stream.get_mut().write_all(&message)
    }

    pub fn crier(&self) -> Result<Crier> {
        Ok(Crier {
            stream: self.stream.get_ref().try_clone()?,
            sent: 0,
            writing: self.writing.clone(),
        })
    }

    pub fn call(
        &mut self,
        to: &str,
        path: &str,
        member: &str,
        kind: &str,
        body: &Packer,
    ) -> Result<()> {
        self.call_on(to, path, to, member, kind, body).map(|_| ())
    }

    /// For programs whose interface has another name than they have. Gives the number the answer will mention.
    pub fn call_on(
        &mut self,
        to: &str,
        path: &str,
        interface: &str,
        member: &str,
        kind: &str,
        body: &Packer,
    ) -> Result<u32> {
        let mut fields = vec![
            (1, "o", path),
            (2, "s", interface),
            (3, "s", member),
            (6, "s", to),
        ];
        if !kind.is_empty() {
            fields.push((8, "g", kind));
        }
        self.send(CALL, &fields, None, body)?;
        Ok(self.sent)
    }

    pub fn answer(
        &mut self,
        call: &Message,
        sort: u8,
        extra: &[(u8, &str, &str)],
        body: &Packer,
    ) -> Result<()> {
        if call.flags & WANTS_NO_ANSWER != 0 {
            return Ok(());
        }
        let mut fields = vec![(6, "s", call.sender.as_str())];
        fields.extend(extra);
        self.send(sort, &fields, Some(call.number), body)
    }

    /// From now on, signals that fit this rule arrive too.
    pub fn hear_about(&mut self, rule: &str) -> Result<()> {
        let mut body = Packer::default();
        body.text(rule);
        self.call(BUS, "/org/freedesktop/DBus", "AddMatch", "s", &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_packs() {
        let mut body = Packer::default();
        body.text("one");
        body.text("");
        body.text("three");
        let fields = [
            (1, "o", "/StatusNotifierItem"),
            (2, "s", "org.kde.StatusNotifierItem"),
            (3, "s", "Activate"),
            (7, "s", ":1.5"),
            (8, "g", "sss"),
        ];
        let packed = pack(CALL, 9, &fields, Some(4), &body.0);
        let message = Message::read(&mut packed.as_slice()).unwrap();
        assert_eq!(
            (message.sort, message.number, message.answers),
            (CALL, 9, 4)
        );
        assert_eq!(
            (message.interface.as_str(), message.member.as_str()),
            ("org.kde.StatusNotifierItem", "Activate")
        );
        assert_eq!(message.sender, ":1.5");
        assert_eq!(message.texts().collect::<Vec<_>>(), ["one", "", "three"]);
    }

    #[test]
    fn refuses_garbled_messages() {
        assert!(Message::read(&mut [0xff; 64].as_slice()).is_err());
        assert!(Message::read(&mut b"l".as_slice()).is_err());
    }
}
