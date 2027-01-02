//! The icon in the top bar. Bars and apps talk over D-Bus, using the "StatusNotifierItem" standard;
//! this speaks just enough of it to show one icon with a menu, and hear what is clicked. The menu has a standard
//! of its own, "dbusmenu". The bar draws it.
use crate::Event;
use crate::bus::{ANSWER, BUS, Bus, CALL, Crier, Message, Packer, REFUSAL, SIGNAL, Unpacker};
use crate::colors::DARK;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::Result;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tiny_skia::{BlendMode, FillRule, Paint, PathBuilder, Pixmap, Transform};

const ICONS: [&[u8]; 2] = [
    include_bytes!("../assets/bar-32.png"),
    include_bytes!("../assets/bar-64.png"),
];
const PLACE: &str = "/StatusNotifierItem";
const ITEM: &str = "org.kde.StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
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

/// The only line of the menu, and the number the bar knows it by. The menu itself has number 0.
const SETTINGS: u32 = 1;

/// The menu never changes.
const REVISION: u32 = 1;

/// What the user should know while the box is closed. Shown as a dot on the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum News {
    #[default]
    Nothing,
    Working,
    NeedsYou,
}

impl News {
    fn about(self) -> &'static str {
        match self {
            Self::Nothing => "Click to ask something",
            Self::Working => "Still working",
            Self::NeedsYou => "Needs your answer",
        }
    }
}

#[derive(Default)]
struct Shown {
    news: News,
    /// Only while there is a bus.
    crier: Option<Crier>,
}

#[derive(Clone, Default)]
pub struct Tray(Arc<Mutex<Shown>>);

impl Tray {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn tell(&self, news: News) {
        let mut shown = self.shown();
        if shown.news == news {
            return;
        }
        shown.news = news;
        if let Some(crier) = &mut shown.crier {
            let told = crier
                .cry(PLACE, ITEM, "NewIcon")
                .and_then(|()| crier.cry(PLACE, ITEM, "NewToolTip"));
            if told.is_err() {
                shown.crier = None;
            }
        }
    }
}

pub fn show_icon(events: Sender<Event>) -> Tray {
    let tray = Tray::default();
    let own = tray.clone();
    std::thread::spawn(move || {
        loop {
            if let Err(error) = Bus::connect().and_then(|bus| bus.serve(&events, &own)) {
                eprintln!("The icon in the top bar is not available: {error}");
            }
            own.shown().crier = None;
            std::thread::sleep(Duration::from_secs(30));
        }
    });
    tray
}

/// The dot at the bottom right, with a gap around it.
fn draw_news(icon: &mut Pixmap, news: News) {
    let color = match news {
        News::Nothing => return,
        News::Working => DARK.caret,
        News::NeedsYou => DARK.warning,
    };
    let size = icon.width() as f32;
    let (radius, gap) = (size * 0.2, size * 0.07);
    let middle = size - radius;
    let [r, g, b, a] = color.as_rgba();
    let mut dot = Paint::default();
    dot.set_color_rgba8(r, g, b, a);
    let hole = Paint {
        blend_mode: BlendMode::Clear,
        ..Paint::default()
    };
    for (radius, paint) in [(radius + gap, hole), (radius, dot)] {
        if let Some(circle) = PathBuilder::from_circle(middle, middle, radius) {
            let (rule, place) = (FillRule::Winding, Transform::identity());
            icon.fill_path(&circle, &paint, rule, place, None);
        }
    }
}

impl Packer {
    fn property(&mut self, name: &str, news: News) -> bool {
        let text = match name {
            "Category" => "ApplicationStatus",
            "Id" => "bendy",
            "Title" => "Bendy",
            "Status" => "Active",
            "IconName" => "",
            "ItemIsMenu" => {
                self.kind("b");
                self.number(0);
                return true;
            }
            "IconPixmap" => {
                self.kind("a(iiay)");
                self.icons(news);
                return true;
            }
            "ToolTip" => {
                self.kind("(sa(iiay)ss)");
                self.align(8);
                self.text("");
                self.list(8, |_| {});
                self.text("Bendy");
                self.text(news.about());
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

    fn properties(&mut self, names: &[&str], property: impl Fn(&mut Self, &str) -> bool) {
        self.list(8, |list| {
            for name in names {
                list.align(8);
                list.text(name);
                property(list, name);
            }
        });
    }

    /// The looks of the menu itself, or of its line.
    fn looks(&mut self, id: u32) {
        self.list(8, |list| {
            let text = match id {
                0 => ("children-display", "submenu"),
                SETTINGS => ("label", "Settings"),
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
                children.kind(NODE);
                children.node(SETTINGS);
            }
        });
    }

    fn icons(&mut self, news: News) {
        self.list(8, |list| {
            for mut icon in ICONS.iter().filter_map(|png| Pixmap::decode_png(png).ok()) {
                draw_news(&mut icon, news);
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

impl Bus {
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

    fn serve(mut self, events: &Sender<Event>, tray: &Tray) -> Result<()> {
        let name = format!("{ITEM}-{}-1", std::process::id());
        let mut body = Packer::default();
        body.text(&name);
        body.number(0);
        self.call(BUS, "/org/freedesktop/DBus", "RequestName", "su", &body)?;
        self.hear_about(&format!(
            "type='signal',sender='{BUS}',member='NameOwnerChanged',arg0='{WATCHER}'"
        ))?;
        tray.shown().crier = Some(self.crier()?);
        self.offer_icon(&name)?;

        loop {
            let message = Message::read(&mut self.stream)?;
            match message.sort {
                CALL => {
                    let news = tray.shown().news;
                    self.respond(&message, events, news)?
                }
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

    fn respond(&mut self, call: &Message, events: &Sender<Event>, news: News) -> Result<()> {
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
                let ids = if ids.is_empty() { vec![SETTINGS] } else { ids };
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
                let is_settings = asked.number() == Some(SETTINGS);
                let is_click = asked.text().is_some_and(|what| what == "clicked");
                if is_settings && is_click {
                    let _ = events.send(Event::SettingsChosenInBar);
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
                body.properties(&PROPERTIES, |body, name| body.property(name, news));
                self.answer(call, ANSWER, &[(8, "g", "a{sv}")], &body)
            }
            "Get" if body.property(&call.texts().nth(1).unwrap_or_default(), news) => {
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
        r#"<node name="{PLACE}"><interface name="{ITEM}">{properties}{clicks}<signal name="NewIcon"/><signal name="NewToolTip"/></interface><interface name="org.freedesktop.DBus.Properties"><method name="Get"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method><method name="GetAll"><arg type="s" direction="in"/><arg type="a{{sv}}" direction="out"/></method></interface></node>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_every_property_and_both_icons() {
        assert!(
            PROPERTIES
                .iter()
                .all(|name| Packer::default().property(name, News::Nothing))
        );
        assert!(!Packer::default().property("Unheard of", News::Nothing));
        assert!(
            MENU_PROPERTIES
                .iter()
                .all(|name| Packer::default().menu_property(name))
        );
        assert!(ICONS.iter().all(|png| Pixmap::decode_png(png).is_ok()));
    }

    #[test]
    fn news_is_a_dot_on_the_icon() {
        let icon = |news| {
            let mut icon = Pixmap::decode_png(ICONS[1]).unwrap();
            draw_news(&mut icon, news);
            let color = icon.pixel(51, 51).unwrap().demultiply();
            [color.red(), color.green(), color.blue()]
        };
        let rgb = |color: cosmic_text::Color| [color.r(), color.g(), color.b()];
        assert_eq!(icon(News::Working), rgb(DARK.caret));
        assert_eq!(icon(News::NeedsYou), rgb(DARK.warning));
        assert_ne!(icon(News::Nothing), rgb(DARK.caret));
    }
}
