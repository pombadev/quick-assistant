<img src="assets/icon.png" width="96" alt="Bendy, the robot">

# Bendy

A small floating robot that puts Claude on your Linux desktop. Call it up by typing or by voice to
install something, look something up, ask about what is on your screen, or control Chrome and other apps.
It runs the `claude` program with your own Claude subscription, so it needs no API key.
Google's Antigravity can answer instead.

## Before you start

You need:

- A Wayland desktop that lets apps float above windows (the "layer shell" protocol). Tested on niri and
  sway. GNOME does not have it.
- A 64-bit Intel or AMD computer. The ready-built terminal part in `vendor/ghostty` is only for those.
- [Claude Code](https://claude.com/claude-code), logged in: run `claude` once to check.
- [Rust](https://rustup.rs) with a C compiler such as gcc, and [Node.js](https://nodejs.org), which runs `setup`. Node.js has to be 20.19, or 22.7 and newer. Tested with Rust 1.99.1 and Node.js 24.

These are needed only for some things:

| Program | Needed for |
|---|---|
| `pw-record` (PipeWire) | talking to it |
| `pw-play` (PipeWire) | reading answers aloud |
| `pipewire` with its echo filter | talking back and forth, so that it does not hear itself |
| `xdg-open` | opening links |
| `wtype` | typing in other apps |
| `playerctl`, `wpctl` | music and sound volume |
| [Antigravity's `agy`](https://antigravity.google/docs/cli), signed in with `agy login` | using Antigravity in place of Claude |

On Arch, all but Antigravity:

    sudo pacman -S --needed nodejs rustup gcc pipewire-audio xdg-utils wtype playerctl wireplumber
    rustup default stable

## Install

    git clone https://github.com/pombadev/bendy
    cd bendy
    ./setup

This downloads a ready-built library for listening (25 MB), checks it, builds the program, puts
it in `~/.local/bin`, starts it in the background now and at every login, and adds it to the app menu. On
niri it also adds the shortcuts below, with one line at the end of `config.kdl`. To update, run `git pull` and then `./setup` again.

Sway does not tell the system when it has started, so there add this line at the end of its settings, or Bendy does not
start at login:

    exec systemctl --user start bendy.service

At the first start it asks for its name, your name, whether you want to talk to it, whether to always listen, and when to
ask for permission.

If you want to talk to it, it downloads what it needs to hear and to speak, about 1.1 GB, in the background. You can type
meanwhile. If the download breaks off, it goes on from there. Afterwards this takes 610 MB on the disk. If you chose
"Only type", you can change your mind in the settings or by pressing Super+S.

## Use

| Shortcut | What it does |
|---|---|
| Super+A | open it to type, or close it |
| Super+S, held down | talk; let go when you are done |
| Super+S, tapped | talk; it answers when you stop talking, or when you tap again |
| Super+Shift+A | ask about the text you have selected, in any app |

The niri shortcuts need niri 26.12 or newer: 26.04 refuses the one for talking, and with it the whole settings file, so `setup` leaves them out there. After updating niri, log out and in again, because the old version runs until then. On other desktops, set your own shortcuts to run
`bendy type`, `bendy talk` (key down), `bendy talk-end` (key up) and
`bendy selected`.
`bendy help` lists everything else it can do.

**The box** has the same icons at the top all the time: old chats and a new chat on the left; settings, minimize and close on
the right. An empty box lists your last three chats; one click goes on with one. At the right end of the field is the
microphone. While the assistant works, speaks or listens, that is the stop button. Under an answer you can copy it or open the
chat in a terminal, and a click opens the links in it. When it asks you to choose, one click is the answer, except before buying, sending or deleting something online.

**Settings:** click the icon with the two sliders at the top of the box, right-click the robot in the top bar, or run `bendy settings`. They
have three pages: **General** for the names, who answers and the colors, **Voice** for listening and speaking, and **Safety** for permission and
backups. Every change counts at once.

It asks before it does anything that needs your permission. To change that, open the settings, or type or say
`always yes`, `always no`, `away` or `ask me`. Your choice stays after a restart. Unless it is "Ask me", the top of the box shows it, and a click there
lets you change it.

**Calling it by its name.** With "Always listen" on, saying "Hey Assistant" or "Okay Assistant" opens the box
and starts a conversation: you can go on talking without a pause, it speaks the answer, and then it listens again, so you
need not say its name again. While it listens, the field is violet and its bars move with your voice. The stop button throws away what you said and leaves the
box open. The box stays until you close it.

**When you ask with Super+S**, the settings let you choose what happens:

- **Only show:** the answer comes as text.
- **Read aloud:** it also speaks the answer.
- **Keep talking:** it speaks the answer, then listens again, so you can talk back and forth.

**Talking back and forth.** Call it by its name, or use Super+S with "Keep talking". Ask once, and then just answer. Talk over it, or click the stop button, to stop it in the
middle. Say "bye", click the stop button while it listens, or close the box to end it. It also ends when you have been silent for a
minute. It asks aloud when it needs your permission, and you can say yes or no. Buying, sending or deleting something online
needs a click or a typed yes. The microphone is open during the whole conversation and cannot tell who is talking, so other
people or a television nearby can answer for you.

**What you say** is turned into text on this computer, in English only, by IBM's
[Granite Speech](https://huggingface.co/ibm-granite/granite-speech-5.0-470m-turboctc)
([Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0)) and [telmo](https://github.com/mesa-hills-research/telmo). That
takes about a quarter of a second and, only for that moment, 500 MB of memory.

**Reading aloud.** Click the stop button, ask something else or close the box to make it quiet. Of a long answer it reads only the start, and it leaves out code. The
speech is made on this computer, in English only. The voice is loaded for each answer (about 200 MB of memory) and let go
after it.

The settings offer nine voices, and a click on one lets you hear it. Alba is from
[Piper](https://github.com/rhasspy/piper), made from [recordings](https://datashare.ed.ac.uk/handle/10283/3270) by the
University of Edinburgh ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). The other eight are from
[Kitten TTS](https://github.com/KittenML/KittenTTS) ([Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0)).
How English words sound comes from [eSpeak NG](https://github.com/espeak-ng/espeak-ng)
([GPL 3](https://www.gnu.org/licenses/gpl-3.0.html)), whose data is part of the built program.

You choose its name at the first start. Some names are heard much better than others, and long ones are not always
better. The same 32 computer-made American voices called each of these names:

| Name | Heard in a quiet room | With someone else talking |
|---|---|---|
| Assistant | 32 of 32 | 26 of 32 |
| Winston | 32 of 32 | 25 of 32 |
| Computer | 32 of 32 | 23 of 32 |
| Jessica | 30 of 32 | 23 of 32 |
| Professor | 31 of 32 | 22 of 32 |
| Robot | 29 of 32 | 15 of 32 |
| Alexander | 20 of 32 | 16 of 32 |
| Isabella | 3 of 32 | 4 of 32 |

Your own voice may give other results, so try a name a few times before you settle on it.

Turn "Always listen" on or off in the settings, or with `bendy wake on` and
`bendy wake off`. While it is on, the microphone is open all the time. When it notices something like its name, the last two seconds
are turned into text on this computer to check for "hey" or "okay". Only what you say after that is sent to
Claude, everything else is thrown away. Anyone near the microphone can use it, and it can sometimes wake by mistake.

The dash next to the closing cross puts the box into the robot's head, and only the head stays. Click the head
to get the box back. It comes out by itself when Claude has a question or is done.

The box shows the whole chat: scroll up, or press Page Up, for earlier messages. After 30 minutes without use
a new chat starts. You find the old ones behind the clock icon.

While the box is closed, a blue dot on the robot in the top bar says that it is still working, and a yellow one that it needs your
answer.

**Reminders:** say or type "remind me at 5 to call the bank" or "tell me in 20 minutes to take the pizza out". It comes up
at that time, also when you are "Away", and says it aloud unless you chose "Only show". Click the reminder to answer it, for example
"again in 10 minutes". Reminders can come back on the days of the week you choose. What came while the computer was off or
asleep is shown when it is back, and what you have not seen yet comes again after a restart.

**Jobs at a set time:** "every weekday at 8, tell me what is on my calendar". The job runs by itself, with your
subscription, and the answer waits until you have seen it. Nobody is there to say yes, so the rules are strict and no mode loosens
them, not even "Always yes":

- It may search the web, play music and set reminders. Everything else that needs your permission is skipped and listed in the answer.
- It reads files or pages in your Chrome only if that was settled when you set it up. It can then open and read any page in
  Chrome, but not click or type.
- It is stopped after 15 minutes. If the computer was off, a repeating job is made up for only within 12 hours.

Ask "what is planned?" to see everything, and "cancel the one about the calendar" to take one off. The commands are
`bendy plans` and `bendy cancel`. Times of the day on days of the week work; every hour or every month does not.

**Files:** drag files or folders from a file manager onto the robot or the box, then ask about them. Dropping
something lets Claude read it without asking again. Changing it still needs your yes.

**Several things at once:** while something is running, click the plus at the top, or close the box and
open it again. Up to 4 can run at the same time. The others are listed at the top of the box; click one to
open it. If the box is closed when something is done, a small note comes up; click it for the answer.

**Undo:** files are copied before Claude changes them. **Undo** then appears under the answer, or type
`undo`. It lists what will be put back before doing it. The copies are deleted when you move on: when you ask the next
thing, start a new chat, open the terminal or close the box. To have no copies at all, and no Undo, turn off "Back up
files before changing them" in the settings. Know its limits:

- It does not cover the built-in terminal. That runs the full Claude Code with your own settings, which may let
  it change files without asking. The mode does not apply there either.
- For commands, it covers only files the command names. If others may have changed, it says so.
- If something cannot be copied, for example because the disk is full or a folder to be deleted has more than 5000 things in it, you
  are asked once more. With "Always yes" it goes ahead and says so under the answer.
- There is no limit on size. Copying a very large file can take a while, unless the disk can share the contents (btrfs and
  XFS do). The box then says how much it is backing up. **Stop** stops at once; the file being copied is
  finished in the background and then deleted.
- It skips folders with more than 5000 files, and files that are not yours.
- It cannot take back installed programs, sent messages or anything done on a web page.

The robot watches your mouse while it is on screen. It gets only the position, never a picture. Tested on niri
26.12; where the desktop does not tell the position, the robot sees the mouse only over its own windows.

**Another AI:** with `agy` installed, pick Claude or Antigravity under "Who answers" in the settings. A chat stays with the AI it began with, so picking another one starts a new chat. Questions, modes,
Undo, dropped files and looking at the screen work the same. What differs with Antigravity:

- It cannot use your Chrome. It can search the web and open pages for you.
- It takes about 5 seconds to get ready after the box opens. You can type during that time.
- What you say in the built-in terminal is remembered, but not shown in the box or found when searching old chats.
- It also loads your own Antigravity settings, tools and rules. Anything you always allow there will not ask here.

It is reached through the [Agent Client Protocol](https://agentclientprotocol.com), which many AIs share. To add another one that
speaks it, describe it in a small file next to `src/harness/antigravity.rs` and list it in `src/harness.rs`.

## Where things are kept

- Chats: `~/.local/state/bendy`
- Copies for undo: `~/.local/state/bendy/undo`, deleted when you move on
- Names, mode, AI, backups, colors, what happens when you ask with Super+S, and its voice: `~/.config/bendy/settings.json`
- What it needs to hear and to speak: `~/.local/share/bendy`
- What it knows about you: `~/.config/bendy/about-you.md`

If it does not start, look at `journalctl --user -u bendy`.
