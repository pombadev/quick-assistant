# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Bendy is a floating robot for Wayland desktops that puts an AI (Claude, or Google's Antigravity) in a small box, called up by typing or by voice. It is one Rust program that draws everything itself: no GTK, Qt or Quickshell.

The program has the name of its mascot, a steel robot of our own. People can call him something else in the settings.

## Commands

Run cargo from the repository folder. `.cargo/config.toml` points to `vendor/ghostty` and `target/downloads`, and is not found from elsewhere, not even with `--manifest-path`.

```zsh
./setup                    # first build: downloads the sherpa-onnx library, builds, installs, restarts the service
cargo build --release      # target/release/bendy
cargo fmt                  # before every commit; standard settings, no rustfmt.toml
cargo clippy --all-targets # 2 known warnings: result_large_err in main.rs and wayland.rs
cargo test --release       # drawing-speed tests need an optimised build
cargo test --release only_harmless    # one test, by part of its name
```

Release builds use full link-time optimisation and are slow. For quicker test builds, in a folder of their own:

```zsh
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_TARGET_DIR=target/quick cargo test --release
```

- Ignored tests measure speed (`speed_of_the_card`, `speed_of_the_robot`, `speed_of_the_terminal`), play recordings to the name listener (`try_recordings`), write one down (`write_down`), speak (`try_voice`), compare the sounds with the real espeak-ng (`same_as_the_real_program`), talk to a real AI program (`try_a_harness`), use the real download servers and files (`try_the_servers`, `try_unpacking`) or take a picture of the real screen (`try_screen`). Run them with `-- --ignored --nocapture`.
- To look at drawings without a desktop, give a drawing test a file to write: `CARD_SHEET=/tmp/card.png cargo test --release draws_every_card`, or `SETTINGS_SHEET` for `draws_the_settings`. `CARD_LIGHT=1` draws the cards in the light colours. `src/robot.rs` has `ROBOT_SHEET`, `ROBOT_LOOKS`, `ROBOT_FOLDS`, `ROBOT_MOUTHS` and `ROBOT_ICON`.
- `examples/click.rs` and `examples/keys.rs` are a pretend mouse and keyboard for trying the program on a hidden desktop. Give such a desktop its own `XDG_RUNTIME_DIR`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME` and `XDG_DATA_HOME`, so it does not touch the installed assistant.

## How it fits together

**One program, two roles.** `bendy start` is the long-running service. Any other command (`type`, `talk`, `look`, `mode` …) is an `Order` sent to it over a socket (`remote.rs`), also `remind`, `plan`, `plans` and `cancel`. `chats`, `remember` and `forget` work on the files directly. The AIs call these same commands as their tools for the screen, old chats and notes.

**One event loop.** `App` in `main.rs` holds all state and runs on one thread (calloop). Slow work runs on other threads and comes back as an `Event`, handled in `App::happened`. `wayland.rs` implements the desktop's callbacks for `App`; `panel.rs` is one on-screen surface, and card, robot and terminal each have their own.

**Requests are jobs.** A `Job` (`job.rs`) is one chat with its AI, phase, waiting questions and undo copies. `App::job` is the one in the box; the others are in `App::parked` and go on running. AI output arrives as `Event::Ai(number, Reply)` → `Job::hear` → `Told`, which says whether the user must see something.

**AIs.** `ai.rs` has the shared shape: the `Ai` enum, `Reply` and the `RunningAi` trait.
- `claude.rs` runs `claude -p` with stream-json, on the user's subscription. Never use an API key.
- `acp.rs` speaks the Agent Client Protocol and nothing more: what an AI can do (resume or only load a chat, take a system prompt) is read from its first answer. It turns the AI's tool calls into Claude's tool names and inputs (`in_claudes_terms`), because the cards, `undo::touched_by`, `attach::may_read` and `Mode::decide` all go by those names.
- `harness.rs` says what sets the programs apart that speak it: a `Harness` has the command, the login and the habits, and most of it has a default. Antigravity is in `harness/antigravity.rs`. To add one, write such a file, put it into `harness::ALL`, and talk to it once with `HARNESS=Name cargo test --release try_a_harness -- --ignored --nocapture`. Never name one of them in `acp.rs`: its test talks to a stand-in that has no habits at all.
- Chats belong to one AI: ids of other AIs are kept with a mark (`agy:ID`), see `Ai::of_chat`.
- What the AIs are told: `assets/instructions.md` for all, then `assets/chrome.md` (Claude) or the harness's own file (`assets/antigravity.md`). An AI that cannot be given instructions gets them with the first message.

Antigravity's habits, which shaped some of what `acp.rs` does for all: it changes files in `TMPDIR` without asking, so each gets a private one; after a refusal it ends without a word, so the reason is sent as a follow-up message; its edits change every matching place (`Harness::edits_every_match`); whatever a command starts dies with the command, unless started with `setsid -f`.

**Permission.** An AI's request becomes a `Question` (`asking.rs`). `Mode::decide` shows, allows or refuses it. Only a click on Yes or No, or a typed or spoken yes or no, answers it; Enter on an empty box does nothing. Long details must be scrolled to the end before a yes counts. "Always yes" still asks for choices and for sending files, and choices include the "final step" question before buying, sending or deleting online. Before an allowed change, `undo.rs` copies the files it names, whatever their size (`undoing.rs` is the card that puts them back), and only then does the AI get its yes (`Event::Kept`). If something could not be copied, the user is asked once more (`Question::lacks_backup`); with "Always yes" it goes ahead and the answer says so (`Job::remark`). The user can turn that off in the settings. The copies go when the user moves on (`Job::delete_backup`): with the next question, a new chat, the terminal or closing the box, but not before the answer was seen.

**Reminders and planned jobs.** `plans.rs` keeps them in `plans.json` and reads times ("every weekday 08:00"). Only the running service changes that file. `App::next_check` wakes for the next one, `App::do_what_is_due` (`due.rs`) shows or starts it. Both become a parked `Job` with `Job::planned` set. Such a job always follows `Mode::Away`, whatever the user chose (`Job::next_question`), plus what its `Access` allows: named files, and Chrome tools that only look (`claude::only_reads_a_page`). It also gets a shorter list of free commands (`Setup::unattended`). A reminder stays in the file until the user has seen it, so a restart shows it again; of one that repeats, the time of the unseen one stays (`Plan::unseen`). The user sees the list of jobs only while nothing stands in its place (`App::shows_jobs`): what came meanwhile is shown as a note when the box closes. An answer that is still waiting (`waits_for_user`) and anything not sent yet (`Job::has_something_unsent`) is not cleared away after 30 minutes.

**Colours.** `colors.rs` has all colours of the box, dark and light. `daylight.rs` hears over D-Bus (`bus.rs`) which of them the desktop uses, for people who chose "System". The terminal is always dark, because the programs in it expect that.

**Settings.** `settings_screen.rs` is the screen and says what a click changes, `App::change_setting` (`changing.rs`) does it at once, and `settings.rs` keeps it in a file. It has three pages (`Page`), each short enough for a small display. The box stands on its bottom edge, so a change of height moves everything at the top away from the mouse: all pages are as tall as the tallest (`Content::as_tall_as`), and a description keeps room for its longest version (`other_abouts`). They open from the box, or from the menu of the icon in the top bar (`tray.rs`). That icon also gets a dot while a job works or waits for the user (`App::news_for_tray`).

**The box.** What is always there has a fixed place (`Card::lay_out_controls`): icons at the top, one button at the right end of the field. That button is the microphone, or stops whatever goes on (`App::stop`), and ignores a click right after it changed its meaning. Violet (`Colors::voice`) stands for the user: their bubbles, the field and the antenna while the microphone is open for them. The bars in the field come from `Event::Loudness`, and only speech moves them. Only web addresses become links (`text::read_links`). One click answers a question with a single choice, but never a final step (`Asking::needs_a_clear_yes`). Old chats come from `chats.jsonl` (`chats::old_ones`).

**Built-in terminal.** `terminal.rs` runs the AI's own full program above the box, on the same chat (`pty.rs` plus Ghostty's library). The modes and Undo do not reach in there. For Claude, hooks report what was said; for other AIs the box does not learn it. The bar at its top minimizes it (`Terminal::minimize`: the window goes, the program runs on, and a blue icon in the box brings it back) or closes it. niri gives the keyboard to the window that was clicked and to new windows only, so when the terminal goes, `App::give_box_the_keyboard` opens the box anew.

**Voice.** `ears.rs` listens for the name with sherpa-onnx, then `hearing.rs` turns the last seconds into text and `name.rs` checks for "hey" or "okay" plus the name. Before changing a limit in either file, try it on recordings of many voices, of other talk and of room noise (`try_recordings`): a lower `MAYBE_SPEECH` finds no more names, but keeps it working all the time. `speech.rs` reads an answer aloud if the question was spoken (`Job::asked_aloud`) and the setting is not "Only show" (`settings::Aloud`) or a conversation goes on (`App::may_speak`), sentence by sentence while the answer is still being written: espeak-ng (a Rust version with English data, built in: `sounds.rs`, which also works around what it leaves out) only writes down how the words sound, sherpa-onnx makes the speech, `pw-play` plays it. `speech::Voice` lists the voices: Alba from Piper, and eight from Kitten that share one set of files. The two kinds differ in accent and in samples per second. Dropping `App::speech` makes him quiet. `Speech::mouth` says how far his mouth is open, from how loud each moment of the sound is. Never let espeak-ng speak, the user cannot understand it.

`hearing.rs` is the only place that knows telmo, a young library, pinned to one version. The model is opened for each recording and let go after it, so nothing stays in memory. His name is made likelier only for the words after he was called, never while checking whether he was: that would wake him by mistake.

**What he needs to hear and to speak** is downloaded by the program itself (`download.rs`), once the user agrees: at the first start, in the settings, or when they want to talk (`App::offer_download`). `Hearing` says how far it is, for all of these places. It needs no other program for that: `fetch` gets the bytes on a thread of its own, so that stopping works at once even if nothing comes in, and `unpack` leaves out espeak-ng's data. It gets the voices first and the model for hearing last, so `hearing::is_installed` means that everything was there. IBM's files are turned into telmo's smaller form and then deleted. Until then `App::always_listens` is only a wish.

**Talking back and forth.** Calling him by his name always starts a conversation, whatever the setting says (`App::was_called`). With Super+S it takes the setting "Keep talking". The first spoken question starts a `Conversation` (`conversation.rs`): he reads the answer, then listens again by himself. It ends with the stop button while he listens, "bye" (`voice::ends_talk`), a minute of silence, or when the box goes. Only during a conversation, `ears.rs` runs a second `pipewire` with the webrtc echo filter and records from that (`bendy-ears`), started through `setpriv` so that it ends with the program even if that is killed, so that the microphone does not hear his own voice and the user can talk over him (`Interruption`). What is left of his voice still sounds like speech. So before he falls silent, the words are written down and compared with what he is saying (`voice::is_his`, by letters, because they come back garbled), and he goes on if they are his. Somebody suddenly much louder than what was left of him until then counts as the user all the same (`ears::A_JUMP`), because then only his words may be understood. His sentences are cut off the front of what the user said (`voice::without_his`). After six checks in a row that found only him, just the stop button interrupts him during that answer. During a conversation, voices much quieter than the user's are left out (`ears::IN_THE_BACKGROUND`). Messages that were spoken begin with "[Said aloud]", which `assets/instructions.md` explains to the AIs. During a conversation a spoken yes does not count for a final step such as buying or sending a file: that needs a click or a typed yes (`Asking::what_a_spoken_yes_lacks`). Other spoken words reach the AI with the remark that they are no yes.

**Drawing.** Text goes through cosmic-text (`text.rs`), everything else through tiny-skia. In `robot.rs` a `Mood` has a `Pose`, a list of numbers for the mouth, the arms and so on, and every number swings to its new value like a weight on a spring. `Robot::next_picture` says how soon he must be drawn again: seldom while he only breathes. A timer in `App::next_check` waits for that, and no picture is sent when it would look the same (`Robot::looks_the_same`), so whatever a picture depends on belongs in `Seen`. His parts are kept as finished pictures (`layer.rs`) at quarter-pixel steps, and `Panel::show_part` sends only the part of the window he covers. A new place or touch area of a window counts only from the next commit: `Panel::pass_on_news` makes sure there is one. The box is his speech bubble: its tail is drawn in his window, so that it follows his mouth.

## Decisions to keep

- Ask the user before adding a Rust library, and before settling a visible choice; show new looks first.
- Words on screen, in the readme and in comments are plain, everyday words.
- Start the user's own shell from `$SHELL`, never `bash`. `setup` is a Node.js script without packages, other helper scripts are zsh.
- The box closes only when the user closes it.
- The service must do almost nothing while idle: check its processor use after each feature.
- `rev` of `libghostty-vt` in `Cargo.toml` and the files in `vendor/ghostty` change together (see its README). The same goes for the `sherpa-onnx` version and the download in `setup`. A new version of telmo may not read the file the old one made: then the file needs a new name in `hearing.rs`.

## Where it keeps things

Chats, reminders, planned jobs and undo copies are in `~/.local/state/bendy`, settings and notes about the user in `~/.config/bendy`, the socket and screen pictures in `$XDG_RUNTIME_DIR/bendy`. What he needs to hear and to speak is in `~/.local/share/bendy`. The service is `bendy.service` (systemd user unit).
