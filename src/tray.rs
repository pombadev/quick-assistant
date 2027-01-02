//! The icon in the top bar. Bars and apps talk over D-Bus, using the "StatusNotifierItem" standard;
//! this speaks just enough of it to show one icon with a menu, and hear what is clicked. The menu has a standard
//! of its own, "dbusmenu". The bar draws it.
use crate::Event;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::os::unix::{fs::MetadataExt, net::UnixStream};
use std::time::Duration;
use tiny_skia::Pixmap;

const ICONS: [&[u8]; 2] = [
    include_bytes!("../assets/bar-32.png"),
    include_bytes!("../assets/bar-64.png"),
];
const PLACE: &str = "/StatusNotifierItem";
const ITEM: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const BUS: &str = "org.freedesktop.DBus";
const PROPERTIES: [&str; 9] = [
    "Category",
    "Id",
    "Title",
    "Status",
    "IconName",
    "IconPixmap",
    "ItemIsMenu",
    "ToolTip",
    "Menu",
];
const MENU_PLACE: &str = "/Menu";
const MENU: &str = "com.canonical.dbusmenu";
const MENU_PROPERTIES: [&str; 4] = ["Version", "TextDirection", "Status", "IconThemePath"];
const NODE: &str = "(ia{sv}av)";

const CALL: u8 = 1;
const ANSWER: u8 = 2;
const REFUSAL: u8 = 3;
const SIGNAL: u8 = 4;
const WANTS_NO_ANSWER: u8 = 1;
const LARGEST_MESSAGE: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Ask,
    Settings,
}

/// The lines of the menu. The bar knows each by its place in the list, counted from 1.
const ENTRIES: [(&str, Choice); 2] = [
    ("Ask something", Choice::Ask),
    ("Settings", Choice::Settings),
];

/// The menu never changes.
const REVISION: u32 = 1;

fn entry(id: u32) -> Option<(&'static str, Choice)> {
    ENTRIES.get(id.checked_sub(1)? as usize).copied()
}

pub fn show_icon(events: Sender<Event>) {
    std::thread::spawn(move || {
        loop {
            if let Err(error) = Bus::connect().and_then(|bus| bus.serve(&events)) {
                eprintln!("The icon in the top bar is not available: {error}");
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

/// Values laid out the way D-Bus wants them: little-endian, each lined up to its own size.
#[derive(Default)]
struct Packer(Vec<u8>);

impl Packer {
    fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    fn number(&mut self, value: u32) {
        self.align(4);
        self.0.extend(value.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    fn kind(&mut self, kind: &str) {
        self.0.push(kind.len() as u8);
        self.0.extend(kind.as_bytes());
        self.0.push(0);
    }

    fn list(&mut self, item_alignment: usize, fill: impl FnOnce(&mut Self)) {
        self.number(0);
        let length_at = self.0.len() - 4;
        self.align(item_alignment);
        let start = self.0.len();
        fill(self);
        let length = (self.0.len() - start) as u32;
        self.0[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }

    fn property(&mut self, name: &str) -> bool {
        let text = match name {
            "Category" => "ApplicationStatus",
            "Id" => "quick-assistant",
            "Title" => "Quick Assistant",
            "Status" => "Active",
            "IconName" => "",
            "ItemIsMenu" => {
                self.kind("b");
                self.number(0);
                return true;
            }
            "IconPixmap" => {
                self.kind("a(iiay)");
                self.icons();
                return true;
            }
            "ToolTip" => {
                self.kind("(sa(iiay)ss)");
                self.align(8);
                self.text("");
                self.list(8, |_| {});
                self.text("Quick Assistant");
                self.text("Click to ask something");
                return true;
            }
            "Menu" => {
                self.kind("o");
                self.text(MENU_PLACE);
                return true;
            }
            _ => return false,
        };
        self.kind("s");
        self.text(text);
        true
    }

    fn menu_property(&mut self, name: &str) -> bool {
        match name {
            "Version" => {
                self.kind("u");
                self.number(3);
            }
            "IconThemePath" => {
                self.kind("as");
                self.list(4, |_| {});
            }
            "TextDirection" | "Status" => {
                self.kind("s");
                self.text(if name == "Status" { "normal" } else { "ltr" });
            }
            _ => return false,
        }
        true
    }

    fn properties(&mut self, names: &[&str], property: fn(&mut Self, &str) -> bool) {
        self.list(8, |list| {
            for name in names {
                list.align(8);
                list.text(name);
                property(list, name);
            }
        });
    }

    /// The looks of the menu itself, which has number 0, or of one entry.
    fn looks(&mut self, id: u32) {
        self.list(8, |list| {
            let text = match (id, entry(id)) {
                (0, _) => ("children-display", "submenu"),
                (_, Some((label, _))) => ("label", label),
                _ => return,
            };
            list.align(8);
            list.text(text.0);
            list.kind("s");
            list.text(text.1);
        });
    }

    fn node(&mut self, id: u32) {
        self.align(8);
        self.number(id);
        self.looks(id);
        self.list(1, |children| {
            if id == 0 {
                for child in 1..=ENTRIES.len() as u32 {
                    children.kind(NODE);
                    children.node(child);
                }
            }
        });
    }

    fn icons(&mut self) {
        self.list(8, |list| {
            for icon in ICONS.iter().filter_map(|png| Pixmap::decode_png(png).ok()) {
                list.align(8);
                list.number(icon.width());
                list.number(icon.height());
                list.list(1, |bytes| {
                    for pixel in icon.pixels() {
                        let color = pixel.demultiply();
                        bytes
                            .0
                            .extend([color.alpha(), color.red(), color.green(), color.blue()]);
                    }
                });
            }
        });
    }
}

struct Unpacker<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Unpacker<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(taken)
    }

    fn number(&mut self) -> Option<u32> {
        self.at = self.at.next_multiple_of(4);
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&mut self) -> Option<String> {
        let length = self.number()? as usize;
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        self.take(1).map(|_| text)
    }

    fn kind(&mut self) -> Option<&'a [u8]> {
        let length = self.take(1)?[0] as usize;
        let kind = self.take(length)?;
        self.take(1).map(|_| kind)
    }
}

#[derive(Default, Debug, PartialEq)]
struct Message {
    sort: u8,
    flags: u8,
    number: u32,
    interface: String,
    member: String,
    sender: String,
    body: Vec<u8>,
}

impl Message {
    fn read(from: &mut impl Read) -> Result<Self> {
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
                b"u" => drop(fields.number().ok_or_else(garbled)?),
                b"g" => drop(fields.kind().ok_or_else(garbled)?),
                _ => return Err(garbled()),
            }
        }
        Ok(message)
    }

    fn texts(&self) -> impl Iterator<Item = String> {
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

struct Bus {
    stream: BufReader<UnixStream>,
    /// Messages are numbered.
    sent: u32,
}

impl Bus {
    fn connect() -> Result<Self> {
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
        Ok(Self { stream, sent: 0 })
    }

    fn send(
        &mut self,
        sort: u8,
        fields: &[(u8, &str, &str)],
        answers: Option<u32>,
        body: &Packer,
    ) -> Result<()> {
        self.sent += 1;
        let message = pack(sort, self.sent, fields, answers, &body.0);
        self.stream.get_mut().write_all(&message)
    }

    fn call(
        &mut self,
        to: &str,
        path: &str,
        member: &str,
        kind: &str,
        body: &Packer,
    ) -> Result<()> {
        let mut fields = vec![(1, "o", path), (2, "s", to), (3, "s", member), (6, "s", to)];
        if !kind.is_empty() {
            fields.push((8, "g", kind));
        }
        self.send(CALL, &fields, None, body)
    }

    fn answer(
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

    fn offer_icon(&mut self, name: &str) -> Result<()> {
        let mut body = Packer::default();
        body.text(name);
        self.call(
            WATCHER,
            "/StatusNotifierWatcher",
            "RegisterStatusNotifierItem",
            "s",
            &body,
        )
    }

    fn serve(mut self, events: &Sender<Event>) -> Result<()> {
        let name = format!("{ITEM}-{}-1", std::process::id());
        self.call(
            BUS,
            "/org/freedesktop/DBus",
            "Hello",
            "",
            &Packer::default(),
        )?;
        let mut body = Packer::default();
        body.text(&name);
        body.number(0);
        self.call(BUS, "/org/freedesktop/DBus", "RequestName", "su", &body)?;
        let mut body = Packer::default();
        body.text(&format!(
            "type='signal',sender='{BUS}',member='NameOwnerChanged',arg0='{WATCHER}'"
        ));
        self.call(BUS, "/org/freedesktop/DBus", "AddMatch", "s", &body)?;
        self.offer_icon(&name)?;

        loop {
            let message = Message::read(&mut self.stream)?;
            match message.sort {
                CALL => self.respond(&message, events)?,
                SIGNAL if message.member == "NameOwnerChanged" => {
                    let bar_arrived = message
                        .texts()
                        .nth(2)
                        .is_some_and(|owner| !owner.is_empty());
                    if bar_arrived {
                        self.offer_icon(&name)?;
                    }
                }
                _ => {}
            }
        }
    }

    fn respond(&mut self, call: &Message, events: &Sender<Event>) -> Result<()> {
        let mut body = Packer::default();
        let mut asked = Unpacker {
            bytes: &call.body,
            at: 0,
        };
        match call.member.as_str() {
            "GetLayout" => {
                body.number(REVISION);
                body.node(asked.number().unwrap_or(0));
                self.answer(call, ANSWER, &[(8, "g", "u(ia{sv}av)")], &body)
            }
            "GetGroupProperties" => {
                let count = asked.number().unwrap_or(0) / 4;
                let ids: Vec<u32> = std::iter::from_fn(|| asked.number())
                    .take(count as usize)
                    .collect();
                let ids = if ids.is_empty() {
                    (1..=ENTRIES.len() as u32).collect()
                } else {
                    ids
                };
                body.list(8, |list| {
                    for id in ids {
                        list.align(8);
                        list.number(id);
                        list.looks(id);
                    }
                });
                self.answer(call, ANSWER, &[(8, "g", "a(ia{sv})")], &body)
            }
            "AboutToShow" => {
                body.number(0);
                self.answer(call, ANSWER, &[(8, "g", "b")], &body)
            }
            "Event" => {
                let chosen = asked.number().and_then(entry);
                let is_click = asked.text().is_some_and(|what| what == "clicked");
                if let Some((_, choice)) = chosen.filter(|_| is_click) {
                    let _ = events.send(Event::ChosenInBar(choice));
                }
                self.answer(call, ANSWER, &[], &body)
            }
            "GetAll" if call.texts().next().is_some_and(|of| of == MENU) => {
                body.properties(&MENU_PROPERTIES, Packer::menu_property);
                self.answer(call, ANSWER, &[(8, "g", "a{sv}")], &body)
            }
            "Get" if call.texts().next().is_some_and(|of| of == MENU) => {
                if body.menu_property(&call.texts().nth(1).unwrap_or_default()) {
                    return self.answer(call, ANSWER, &[(8, "g", "v")], &body);
                }
                self.answer(
                    call,
                    REFUSAL,
                    &[(4, "s", "org.freedesktop.DBus.Error.UnknownProperty")],
                    &body,
                )
            }
            "GetAll" => {
                body.properties(&PROPERTIES, Packer::property);
                self.answer(call, ANSWER, &[(8, "g", "a{sv}")], &body)
            }
            "Get" if body.property(&call.texts().nth(1).unwrap_or_default()) => {
                self.answer(call, ANSWER, &[(8, "g", "v")], &body)
            }
            "Introspect" => {
                body.text(&description());
                self.answer(call, ANSWER, &[(8, "g", "s")], &body)
            }
            "Activate" => {
                let _ = events.send(Event::BarIconClicked);
                self.answer(call, ANSWER, &[], &body)
            }
            "SecondaryActivate" | "ContextMenu" | "Scroll" | "Ping" => {
                self.answer(call, ANSWER, &[], &body)
            }
            _ => self.answer(
                call,
                REFUSAL,
                &[(4, "s", "org.freedesktop.DBus.Error.UnknownMethod")],
                &body,
            ),
        }
    }
}

fn description() -> String {
    let kinds = ["s", "s", "s", "s", "s", "a(iiay)", "b", "(sa(iiay)ss)", "o"];
    let properties: String = PROPERTIES
        .iter()
        .zip(kinds)
        .map(|(name, kind)| format!(r#"<property name="{name}" type="{kind}" access="read"/>"#))
        .collect();
    let clicks: String = ["Activate", "SecondaryActivate", "ContextMenu"]
        .map(|name| format!(r#"<method name="{name}"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>"#))
        .concat();
    format!(
        r#"<node name="{PLACE}"><interface name="{ITEM}">{properties}{clicks}</interface><interface name="org.freedesktop.DBus.Properties"><method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method><method name="GetAll"><arg type="s" direction="in"/><arg type="a{{sv}}" direction="out"/></method></interface></node>"#
    )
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
            (1, "o", PLACE),
            (2, "s", ITEM),
            (3, "s", "Activate"),
            (7, "s", ":1.5"),
            (8, "g", "sss"),
        ];
        let packed = pack(CALL, 9, &fields, Some(4), &body.0);
        let message = Message::read(&mut packed.as_slice()).unwrap();
        assert_eq!((message.sort, message.number), (CALL, 9));
        assert_eq!(
            (message.interface.as_str(), message.member.as_str()),
            (ITEM, "Activate")
        );
        assert_eq!(message.sender, ":1.5");
        assert_eq!(message.texts().collect::<Vec<_>>(), ["one", "", "three"]);
    }

    #[test]
    fn every_line_of_the_menu_can_be_chosen() {
        assert_eq!(entry(0), None, "that is the menu itself");
        assert_eq!(entry(1), Some(("Ask something", Choice::Ask)));
        assert_eq!(entry(2), Some(("Settings", Choice::Settings)));
        assert_eq!(entry(3), None);
    }

    #[test]
    fn refuses_garbled_messages() {
        assert!(Message::read(&mut [0xff; 64].as_slice()).is_err());
        assert!(Message::read(&mut b"l".as_slice()).is_err());
    }

    #[test]
    fn has_every_property_and_both_icons() {
        assert!(
            PROPERTIES
                .iter()
                .all(|name| Packer::default().property(name))
        );
        assert!(!Packer::default().property("Unheard of"));
        assert!(
            MENU_PROPERTIES
                .iter()
                .all(|name| Packer::default().menu_property(name))
        );
        assert!(ICONS.iter().all(|png| Pixmap::decode_png(png).is_ok()));
    }
}
