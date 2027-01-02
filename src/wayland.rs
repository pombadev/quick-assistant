use crate::terminal::{self, Control};
use crate::{App, Event, Grabbed, voice};
use cosmic_text::{Action, Motion};
use smithay_client_toolkit::{
    compositor::CompositorHandler,
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        client::{
            Connection, QueueHandle,
            protocol::{
                wl_keyboard::WlKeyboard,
                wl_output::{Transform, WlOutput},
                wl_pointer::WlPointer,
                wl_seat::WlSeat,
                wl_surface::WlSurface,
            },
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::wlr_layer::{LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
    shm::{Shm, ShmHandler},
};
use std::process::{Command, Stdio};

const LEFT_BUTTON: u32 = 0x110;

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(panel) = self.card_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.waiting_for_frame = false;
        } else if let Some(panel) = self
            .terminal_panel
            .as_mut()
            .filter(|panel| panel.is(surface))
        {
            panel.waiting_for_frame = false;
        } else if let Some(panel) = self.robot_panel.as_mut().filter(|panel| panel.is(surface)) {
            panel.waiting_for_frame = false;
            self.draw_robot();
        } else if self
            .flight
            .as_ref()
            .is_some_and(|flight| flight.panel.is(surface))
        {
            self.draw_flight();
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &WlSurface,
        output: &WlOutput,
    ) {
        if self
            .card_panel
            .as_ref()
            .is_some_and(|panel| panel.is(surface))
        {
            self.card_entered(output);
        }
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self
            .card_panel
            .as_ref()
            .is_some_and(|panel| panel.is_layer(layer))
        {
            self.hide();
        } else if self
            .robot_panel
            .as_ref()
            .is_some_and(|panel| panel.is_layer(layer))
        {
            self.robot_panel = None;
        } else if self
            .terminal_panel
            .as_ref()
            .is_some_and(|panel| panel.is_layer(layer))
        {
            self.remove_terminal_panel();
        } else if self
            .flight
            .as_ref()
            .is_some_and(|flight| flight.panel.is_layer(layer))
        {
            self.land();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(panel) = self
            .card_panel
            .as_mut()
            .filter(|panel| panel.is_layer(layer))
        {
            if !std::mem::replace(&mut panel.configured, true) {
                let took_keyboard = panel.takes_keyboard;
                self.draw_card();
                if let Some(panel) = self
                    .card_panel
                    .as_ref()
                    .filter(|_| !took_keyboard && !self.folded)
                {
                    panel.share_keyboard();
                }
            }
        } else if let Some(panel) = self
            .terminal_panel
            .as_mut()
            .filter(|panel| panel.is_layer(layer))
        {
            if !std::mem::replace(&mut panel.configured, true) {
                self.draw_terminal();
                if let Some(panel) = &self.terminal_panel {
                    panel.share_keyboard();
                }
            }
        } else if let Some(panel) = self
            .robot_panel
            .as_mut()
            .filter(|panel| panel.is_layer(layer))
            && !std::mem::replace(&mut panel.configured, true)
        {
            self.draw_robot();
            // Without this, grabbing the robot would take the keyboard away from the card.
            // Only once it is on screen, or it would take the keyboard just by appearing.
            if let Some(panel) = self.robot_panel.as_ref().filter(|_| !self.folded) {
                panel.share_keyboard();
            }
        } else if let Some(flight) = self
            .flight
            .as_mut()
            .filter(|flight| flight.panel.is_layer(layer))
            && !std::mem::replace(&mut flight.panel.configured, true)
        {
            self.draw_flight();
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let repeat = Box::new(|app: &mut App, _: &WlKeyboard, event| app.repeated_key(&event));
            let handle = self.handle.clone();
            self.keyboard = self
                .seats
                .get_keyboard_with_repeat(qh, &seat, None, handle, repeat)
                .ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Some(drops) = &mut self.drops {
                drops.listen(&seat, qh);
            }
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
            let (shapes, pointer) = (self.shapes.as_ref(), self.pointer.as_ref());
            self.shape = shapes
                .zip(pointer)
                .map(|(shapes, pointer)| shapes.get_shape_device(pointer, qh));
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
        if capability == Capability::Pointer {
            if let Some(watch) = &mut self.mouse_watch {
                watch.stop();
            }
            if let Some(shape) = self.shape.take() {
                shape.destroy();
            }
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        surface: &WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if [&self.card_panel, &self.robot_panel, &self.terminal_panel]
            .into_iter()
            .flatten()
            .any(|panel| panel.is(surface))
        {
            self.terminal_has_keyboard = self
                .terminal_panel
                .as_ref()
                .is_some_and(|panel| panel.is(surface));
            self.card.has_keyboard = true;
            self.card_changed = true;
            self.terminal_changed = true;
        }
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: &WlSurface,
        _: u32,
    ) {
        self.card.has_keyboard = false;
        self.terminal_has_keyboard = false;
        self.card_changed = true;
        self.terminal_changed = true;
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.repeated_key(&event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

pub fn open_link(link: String) {
    std::thread::spawn(move || {
        Command::new("xdg-open")
            .arg(link)
            .stdout(Stdio::null())
            .status()
    });
}

fn is_enter(key: Keysym) -> bool {
    matches!(key, Keysym::Return | Keysym::KP_Enter)
}

impl App {
    /// Holding a key down repeats it. Enter must be pressed anew, or one long press could answer the next question too.
    fn repeated_key(&mut self, event: &KeyEvent) {
        let is_typing = |text: &String| !text.chars().any(char::is_control);
        let picks = event.utf8.as_ref().is_some_and(is_typing) && self.choosing().is_some();
        if self.terminal_with_keys().is_some() {
            if !is_enter(event.keysym) {
                self.key_for_terminal(event, true);
            }
        } else if !is_enter(event.keysym) && !picks {
            self.key(event);
        }
    }

    fn key(&mut self, event: &KeyEvent) {
        let Modifiers {
            ctrl,
            shift,
            alt,
            logo,
            ..
        } = self.modifiers;
        if self.terminal_with_keys().is_some() {
            return self.key_for_terminal(event, false);
        }
        self.card_changed = true;
        if event.keysym == Keysym::Escape && self.undoing.take().is_some() {
            return;
        }
        if self.shows_old_chats && self.key_for_old_chats(event) {
            return;
        }
        if self.key_for_settings(event) || self.key_for_welcome(event) {
            return;
        }
        if self.offers_download && self.key_for_download(event) {
            return;
        }
        let number = self.take_typed_number();
        let reading = self.card.has_more_detail() && self.card.is_empty();
        match event.keysym {
            Keysym::Escape => self.close(),
            Keysym::Up if self.choosing().is_some() => self.move_light(-1),
            Keysym::Down if self.choosing().is_some() => self.move_light(1),
            Keysym::Up if reading => self.card.scrolled(-40.0),
            Keysym::Down if reading => self.card.scrolled(40.0),
            Keysym::space
                if self
                    .choosing()
                    .is_some_and(|asking| asking.ask().is_some_and(|ask| ask.several)) =>
            {
                if let Some(asking) = self.choosing() {
                    asking.tick_lit();
                }
            }
            Keysym::Return | Keysym::KP_Enter if shift => self.card.insert("\n"),
            Keysym::Return | Keysym::KP_Enter => self.enter_pressed(),
            Keysym::BackSpace if ctrl => self.card.delete_word(),
            Keysym::BackSpace => self.card.act(Action::Backspace),
            Keysym::Delete => self.card.act(Action::Delete),
            Keysym::Left if ctrl => self.card.go(Motion::LeftWord, shift),
            Keysym::Right if ctrl => self.card.go(Motion::RightWord, shift),
            Keysym::Left => self.card.go(Motion::Left, shift),
            Keysym::Right => self.card.go(Motion::Right, shift),
            Keysym::Up => self.card.go(Motion::Up, shift),
            Keysym::Down => self.card.go(Motion::Down, shift),
            Keysym::Home => self.card.go(Motion::Home, shift),
            Keysym::End => self.card.go(Motion::End, shift),
            Keysym::Page_Up => self.card.scrolled(-300.0),
            Keysym::Page_Down => self.card.scrolled(300.0),
            Keysym::a if ctrl => self.card.select_all(),
            Keysym::n if ctrl => self.pressed(crate::card::Press::NewChat),
            Keysym::c if ctrl => self.copy(false),
            Keysym::x if ctrl => self.copy(true),
            Keysym::v if ctrl => self.paste(),
            _ if !ctrl && !alt && !logo => {
                if let Some(text) = event
                    .utf8
                    .as_deref()
                    .filter(|text| !text.chars().any(char::is_control))
                {
                    self.typed_text(text, number);
                }
            }
            _ => {}
        }
    }

    fn key_for_terminal(&mut self, event: &KeyEvent, repeated: bool) {
        let held = self.modifiers;
        let Some(terminal) = self.terminal_with_keys() else {
            return;
        };
        let selected = terminal.selected();
        match event.keysym {
            Keysym::V | Keysym::v if held.ctrl && held.shift => self.paste(),
            Keysym::Insert if held.shift => self.paste(),
            Keysym::C | Keysym::c if held.ctrl && (held.shift || selected.is_some()) => {
                terminal.forget_selection();
                if let Some(text) = selected {
                    std::thread::spawn(move || voice::copy(&text));
                }
            }
            _ => terminal.key(event, held, repeated),
        }
        self.terminal_changed = true;
    }

    fn paste(&self) {
        let events = self.events.clone();
        std::thread::spawn(move || {
            voice::clipboard_text().map(|text| events.send(Event::Pasted(text)));
        });
    }

    /// Typing a name goes on as usual.
    fn key_for_settings(&mut self, event: &KeyEvent) -> bool {
        if !self.has_settings_open() {
            return false;
        }
        match event.keysym {
            Keysym::Escape => self.go_back_in_settings(),
            key if is_enter(key) => self.go_on_in_settings(),
            Keysym::n if self.modifiers.ctrl => {}
            _ if self.is_changing_a_name() => return false,
            _ => {}
        }
        true
    }

    /// Whoever types wants to go on with the chat in the box.
    fn key_for_old_chats(&mut self, event: &KeyEvent) -> bool {
        match event.keysym {
            Keysym::Up => self.card.scrolled(-40.0),
            Keysym::Down => self.card.scrolled(40.0),
            Keysym::Page_Up => self.card.scrolled(-200.0),
            Keysym::Page_Down => self.card.scrolled(200.0),
            Keysym::Escape => self.shows_old_chats = false,
            _ => {
                self.shows_old_chats &= event.utf8.is_none();
                return false;
            }
        }
        true
    }

    fn key_for_welcome(&mut self, event: &KeyEvent) -> bool {
        let ctrl = self.modifiers.ctrl;
        let Some(welcome) = self.welcome() else {
            return false;
        };
        let number = event
            .utf8
            .as_deref()
            .and_then(|text| text.parse::<usize>().ok());
        match event.keysym {
            Keysym::Escape => return false,
            key if is_enter(key) => self.go_on_in_welcome(),
            Keysym::n if ctrl => {}
            _ if welcome.field().is_some() => return false,
            Keysym::Up if welcome.has_choices() => welcome.move_light(-1),
            Keysym::Down if welcome.has_choices() => welcome.move_light(1),
            _ => {
                if let Some(choice) = number.and_then(|number| number.checked_sub(1)) {
                    welcome.pick(choice);
                }
            }
        }
        true
    }

    fn key_for_download(&mut self, event: &KeyEvent) -> bool {
        match event.keysym {
            Keysym::Escape => self.leave_download(),
            key if is_enter(key) && !self.modifiers.shift => return self.enter_on_download(),
            _ => return false,
        }
        true
    }

    fn move_light(&mut self, by: isize) {
        if let Some(asking) = self.choosing() {
            asking.move_light(by);
        }
    }

    fn copy(&mut self, cut: bool) {
        let text = match self.card.selected() {
            Some(text) if cut => {
                self.card.delete_selected();
                text
            }
            Some(text) => text,
            None => self.job.answer.clone(),
        };
        if !text.is_empty() {
            std::thread::spawn(move || voice::copy(&text));
        }
    }

    fn update_mouse_shape(&self) {
        if let Some(shape) = &self.shape {
            let look = match (self.card.over_button(), self.card.over_text()) {
                _ if self.drag.is_some() => Shape::Grabbing,
                _ if self.mouse_in_terminal.is_some() => self.shape_in_terminal(),
                _ if self.folded => Shape::Pointer,
                (true, _) => Shape::Pointer,
                (_, true) => Shape::Text,
                _ => Shape::Grab,
            };
            shape.set_shape(self.pointer_serial, look);
        }
    }
}

impl App {
    fn shape_in_terminal(&self) -> Shape {
        match self.mouse_in_terminal {
            Some(at) if Control::at(at).is_some() => Shape::Pointer,
            Some(at) if terminal::is_on_bar(at) => Shape::Default,
            _ => Shape::Text,
        }
    }

    fn mouse_on_terminal(&mut self, what: &PointerEventKind, at: (f32, f32)) {
        let held = self.modifiers;
        match what {
            PointerEventKind::Enter { serial } => {
                self.pointer_serial = *serial;
                self.mouse_in_terminal = Some(at);
                self.update_mouse_shape();
            }
            PointerEventKind::Motion { .. } => {
                self.mouse_in_terminal = Some(at);
                self.update_mouse_shape();
            }
            PointerEventKind::Leave { .. } => self.mouse_in_terminal = None,
            PointerEventKind::Press {
                button: LEFT_BUTTON,
                ..
            } => match Control::at(at) {
                Some(Control::Minimize) => return self.minimize_terminal(),
                Some(Control::Close) => return self.close_terminal(),
                None => self.send_keys_to_terminal(true),
            },
            _ => {}
        }
        let Some(terminal) = self
            .terminal
            .as_mut()
            .filter(|terminal| !terminal.is_closing() && !terminal.is_minimized())
        else {
            return;
        };
        self.terminal_changed |= terminal.point_at(self.mouse_in_terminal);
        if terminal::is_on_bar(at) && !self.mouse_is_down_in_terminal {
            return;
        }
        match what {
            PointerEventKind::Press {
                button: LEFT_BUTTON,
                ..
            } => {
                terminal.mouse_down(at, held);
                self.mouse_is_down_in_terminal = true;
            }
            PointerEventKind::Motion { .. } => {
                self.terminal_changed |=
                    terminal.mouse_moved(at, held, self.mouse_is_down_in_terminal);
            }
            PointerEventKind::Release {
                button: LEFT_BUTTON,
                ..
            } => {
                self.mouse_is_down_in_terminal = false;
                if let Some(link) = terminal.mouse_up(at, held) {
                    open_link(link);
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                terminal.wheel(vertical.absolute as f32, at, held);
                self.terminal_changed = true;
            }
            _ => {}
        }
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let on_card = self
                .card_panel
                .as_ref()
                .is_some_and(|panel| panel.is(&event.surface));
            let place = (event.position.0 as f32, event.position.1 as f32);
            let at = on_card.then_some(place);
            let has_left = matches!(event.kind, PointerEventKind::Leave { .. });
            self.mouse_is_over_own_window(&event.surface, (!has_left).then_some(place));
            if self
                .terminal_panel
                .as_ref()
                .is_some_and(|panel| panel.is(&event.surface))
            {
                self.mouse_on_terminal(&event.kind, place);
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.pointer_serial = serial;
                    self.card_changed |= self.card.mouse_moved(at);
                    self.update_mouse_shape();
                }
                PointerEventKind::Motion { .. } if self.drag.is_some() => self.drag(place),
                PointerEventKind::Motion { .. } => {
                    self.card_changed |= self.card.mouse_moved(at);
                    self.update_mouse_shape();
                }
                PointerEventKind::Leave { .. } => self.card_changed |= self.card.mouse_moved(None),
                PointerEventKind::Press {
                    button: LEFT_BUTTON,
                    ..
                } => {
                    self.send_keys_to_terminal(false);
                    if let Some(press) = self.card.mouse_down() {
                        self.pressed(press);
                    } else if !self.card.is_selecting() {
                        self.grab(
                            place,
                            if on_card {
                                Grabbed::Card
                            } else {
                                Grabbed::Robot
                            },
                        );
                        self.update_mouse_shape();
                    }
                }
                PointerEventKind::Release {
                    button: LEFT_BUTTON,
                    ..
                } => {
                    self.card.mouse_up();
                    self.let_go();
                    self.update_mouse_shape();
                }
                PointerEventKind::Release { .. } => {}
                PointerEventKind::Axis { .. } if !on_card => {}
                PointerEventKind::Axis { vertical, .. } => {
                    self.card.scrolled(vertical.absolute as f32 * 2.0);
                    self.card_changed = true;
                }
                PointerEventKind::Press { .. } => {}
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.screen.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
smithay_client_toolkit::delegate_dispatch2!(App);
