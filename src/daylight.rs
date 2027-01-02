//! Hears from the desktop whether it is dark or light, over its "settings portal".
use crate::Event;
use crate::bus::{ANSWER, Bus, Message, Packer, SIGNAL, Unpacker};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::Result;
use std::time::Duration;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PLACE: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const LOOKS: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";
const LIGHT: u32 = 2;

pub fn watch(events: Sender<Event>) {
    std::thread::spawn(move || {
        loop {
            if let Err(error) = Bus::connect().and_then(|bus| listen(bus, &events)) {
                eprintln!("The desktop does not say whether it is dark or light: {error}");
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

fn listen(mut bus: Bus, events: &Sender<Event>) -> Result<()> {
    bus.hear_about(&format!(
        "type='signal',interface='{SETTINGS}',member='SettingChanged',arg0='{LOOKS}'"
    ))?;
    let mut question = Packer::default();
    question.text(LOOKS);
    question.text(SCHEME);
    let asked = bus.call_on(PORTAL, PLACE, SETTINGS, "Read", "ss", &question)?;
    loop {
        let message = Message::read(&mut bus.stream)?;
        let scheme = match message.sort {
            ANSWER if message.answers == asked => scheme_in(&message.body, false),
            SIGNAL if message.member == "SettingChanged" => scheme_in(&message.body, true),
            _ => None,
        };
        if let Some(scheme) = scheme {
            let _ = events.send(Event::DesktopIsLight(scheme == LIGHT));
        }
    }
}

/// News starts with the name of what changed; the answer to a question is only the value.
fn scheme_in(body: &[u8], is_news: bool) -> Option<u32> {
    let mut body = Unpacker { bytes: body, at: 0 };
    if is_news && (body.text()? != LOOKS || body.text()? != SCHEME) {
        return None;
    }
    // The value is wrapped once, or twice by older desktops.
    let mut kind = body.kind()?;
    while kind == b"v" {
        kind = body.kind()?;
    }
    (kind == b"u").then(|| body.number())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_desktop_says() {
        for wraps in 0..3 {
            let mut answer = Packer::default();
            (0..wraps).for_each(|_| answer.kind("v"));
            answer.kind("u");
            answer.number(LIGHT);
            assert_eq!(scheme_in(&answer.0, false), Some(LIGHT));
        }
        for (what, heard) in [(SCHEME, Some(1)), ("accent-color", None)] {
            let mut news = Packer::default();
            news.text(LOOKS);
            news.text(what);
            news.kind("u");
            news.number(1);
            assert_eq!(scheme_in(&news.0, true), heard);
        }
        assert_eq!(scheme_in(b"", false), None);
    }
}
