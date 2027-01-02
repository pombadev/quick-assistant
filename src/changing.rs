//! The settings at work: opens and closes their screen, and does at once what the user changes there.
use crate::App;
use crate::settings_screen::{Change, Page, SettingsScreen};
use std::time::Instant;

impl App {
    pub fn open_settings(&mut self, page: Page) {
        let box_was_open = self.is_in_use();
        let folds_again = self.folded || self.folds_again;
        if let Some(screen) = self.settings_screen.as_mut().filter(|_| box_was_open) {
            if !screen.is_naming() {
                screen.turn_to(page);
            }
            return;
        }
        // A note that something is done stays for later.
        self.notice = false;
        self.end_conversation();
        self.send_keys_to_terminal(false);
        self.stop_hearing();
        self.show(true);
        self.folds_again = folds_again;
        let draft = self.leave_screens().unwrap_or_else(|| self.card.typed());
        self.leave_cards();
        self.settings_screen = Some(SettingsScreen::new(page, draft, box_was_open));
        self.fill_settings_field();
    }

    pub fn fill_settings_field(&mut self) {
        self.card.clear_input();
        let screen = self.settings_screen.as_ref();
        if let Some(words) = screen.and_then(|screen| screen.field(&self.settings)) {
            self.card.insert(words);
            self.card.select_all();
        }
        self.card.scroll_to_top();
        self.card_changed = true;
    }

    pub fn leave_settings(&mut self) -> Option<String> {
        let screen = self.settings_screen.take()?;
        self.put_back_draft(&screen.draft);
        Some(screen.draft)
    }

    /// Saves the name in the field or, without one, closes the settings.
    pub fn go_on_in_settings(&mut self) {
        let typed = self.card.typed();
        let Some(screen) = &mut self.settings_screen else {
            return;
        };
        if screen.is_naming() {
            let change = screen.end_naming(Some(&typed), &self.settings);
            self.change_setting(change);
            return self.fill_settings_field();
        }
        let stays = screen.box_was_open || self.job.asking().is_some();
        self.leave_settings();
        if stays {
            self.job.unseen = false;
        } else if self.finished_unseen().is_empty() {
            self.put_away();
        } else {
            self.shown_since = Instant::now();
            self.notice = true;
        }
    }

    pub fn go_back_in_settings(&mut self) {
        match &mut self.settings_screen {
            Some(screen) if screen.is_naming() => {
                screen.end_naming(None, &self.settings);
                self.fill_settings_field();
            }
            _ => self.go_on_in_settings(),
        }
    }

    pub fn set(&mut self, line: usize, choice: usize) {
        let Some(screen) = &mut self.settings_screen else {
            return;
        };
        let change = screen.set(line, choice);
        if screen.is_naming() {
            self.fill_settings_field();
        }
        self.change_setting(change);
    }

    pub fn change_setting(&mut self, change: Option<Change>) {
        let Some(change) = change else { return };
        self.is_set_up = true;
        let done = match change {
            Change::Names { assistant, owner } => {
                (self.settings.assistant, self.settings.owner) = (assistant, owner);
                self.tell_ai_the_names();
                // It listens for the new name from now on, if it can.
                match self.always_listens {
                    true => self.listen_always(true),
                    false => Ok(()),
                }
            }
            Change::Ai(ai) => {
                self.use_ai(ai);
                Ok(())
            }
            Change::Mode(mode) => {
                self.use_mode(mode);
                Ok(())
            }
            Change::Talks(wanted) => {
                match wanted {
                    true => self.start_download(),
                    false => self.stop_download(),
                }
                Ok(())
            }
            Change::Listens(wanted) => self.listen_always(wanted),
            Change::Aloud(aloud) => {
                self.settings.aloud = aloud;
                self.hush();
                Ok(())
            }
            Change::Voice(voice) => {
                self.settings.voice = voice;
                self.hush();
                self.say(&format!(
                    "Hi, I'm {}. This is how I sound.",
                    self.settings.assistant
                ));
                Ok(())
            }
            Change::BacksUp(wanted) => {
                self.settings.backs_up = wanted;
                Ok(())
            }
            Change::Theme(theme) => {
                self.settings.theme = theme;
                self.use_colors();
                Ok(())
            }
        };
        self.settings.save();
        if let Some(screen) = &mut self.settings_screen {
            screen.problem = done.err();
        }
        self.card_changed = true;
    }

    pub fn use_colors(&mut self) {
        self.card
            .use_colors(self.settings.theme.colors(self.desktop_is_light));
        self.card_changed = true;
    }

    pub fn has_settings_open(&self) -> bool {
        self.settings_screen.is_some()
    }

    /// The settings have a field only while a name is being changed.
    pub fn is_changing_a_name(&self) -> bool {
        let screen = self.settings_screen.as_ref();
        screen.is_some_and(SettingsScreen::is_naming)
    }
}
