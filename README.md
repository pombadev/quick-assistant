<img src="assets/icon.png" width="96" alt="Bendy, the robot">

# Quick Assistant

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
- [Rust](https://rustup.rs) and `zsh`. Tested with Rust 1.99.1.

These are needed only for some things:

| Program | Needed for |
|---|---|
| [voxtype](https://github.com/peteonrails/voxtype) and `pw-record` (PipeWire) | talking to it |
| `espeak-ng` | listening for its name, reading answers aloud |
| `pw-play` (PipeWire) | reading answers aloud |
| `wtype` | typing in other apps |
| `playerctl`, `wpctl` | music and sound volume |
| [Antigravity's `agy`](https://antigravity.google/docs/cli), signed in with `agy login` | using Antigravity in place of Claude |

On Arch, all but voxtype:

    sudo pacman -S --needed zsh rustup espeak-ng pipewire-audio wtype playerctl wireplumber

## Install

    git clone https://github.com/pombadev/quick-assistant
    cd quick-assistant
    ./setup

This downloads a ready-built library for listening (25 MB) and a voice (67 MB), checks both, builds the program, puts
it in `~/.local/bin`, starts it in the background now and at every login, and adds it to the app menu. On
niri it also adds the shortcuts below, with one line at the end of `config.kdl`. To update, run `git pull` and then `./setup` again.

At the first start it asks four things: its name, your name, whether to always listen, and when to ask for
permission.

## Use

| Shortcut | What it does |
|---|---|
| Super+A | open it to type, or close it |
| Super+S, held down | talk; let go when you are done |
| Super+S, tapped | talk; it answers when you stop talking, or when you tap again |
| Super+Shift+A | ask about the text you have selected, in any app |

The niri shortcuts need niri 26.12 or newer: 26.04 refuses the one for talking, and with it the whole settings file. After updating niri, log out and in again, because the old version runs until then. On other desktops, set your own shortcuts to run
`quick-assistant type`, `quick-assistant talk` (key down), `quick-assistant talk-end` (key up) and
`quick-assistant selected`.
`quick-assistant help` lists everything else it can do.

**Settings:** right-click the robot in the top bar and choose **Settings**, or run `quick-assistant settings`. There you
change the names, who answers, when it asks for permission, always listening, reading answers aloud, and backups. Every change counts at once. The box can be dark, light, or the same as your desktop.

It asks before it does anything that needs your permission. To change that, open the settings, or type or say
`always yes`, `always no`, `afk` or `ask me`. Your choice stays after a restart. The settings and
`quick-assistant mode` show which one is on.

**Calling it by its name.** With "Always listen" on, saying "Hey Assistant" or "Okay Assistant" works like
tapping Super+S, and you can go on talking without a pause. **Stop listening** throws away what you said and leaves the
box open. The answer comes as text, and the box stays until
you close it.

**Reading answers aloud.** Turn this on in the settings, and it also speaks the answer when you asked by voice. Talk, ask
something else or close the box to make it quiet. Of a long answer it reads only the start, and it leaves out code. The
speech is made on this computer, in English only. The voice is loaded for each answer (about 200 MB of memory) and let go
after it. It is Alba from [Piper](https://github.com/rhasspy/piper), made from
[recordings](https://datashare.ed.ac.uk/handle/10283/3270) by the University of Edinburgh
([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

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

Turn "Always listen" on or off in the settings, or with `quick-assistant wake on` and
`quick-assistant wake off`. While it is on, the microphone is open all the time. When it notices something like its name, the last two seconds
are turned into text on this computer to check for "hey" or "okay". Only what you say after that is sent to
Claude, everything else is thrown away. Anyone near the microphone can use it, and it can sometimes wake by mistake.

The dash next to the closing cross puts the box into the robot's head, and only the head stays. Click the head
to get the box back. It comes out by itself when Claude has a question or is done.

The box shows the whole chat: scroll up, or press Page Up, for earlier messages. After 30 minutes without use
a new chat starts.

**Files:** drag files or folders from a file manager onto the robot or the box, then ask about them. Dropping
something lets Claude read it without asking again. Changing it still needs your yes.

**Several things at once:** while something is running, press **Ask something else**, or close the box and
open it again. Up to 4 can run at the same time. The others are listed at the top of the box; click one to
open it. If the box is closed when something is done, a small note comes up; click it for the answer.

**Undo:** files are copied before Claude changes them. An **Undo** button then appears under the answer, or type
`undo`. It lists what will be put back before doing it. The copies are deleted when you move on: when you ask the next
thing, start a new chat, open the terminal or close the box. To have no copies at all, and no Undo, turn off "Back up
files before changing them" in the settings. Know its limits:

- It does not cover the built-in terminal. That runs the full Claude Code with your own settings, which may let
  it change files without asking. The mode does not apply there either.
- For commands, it covers only files the command names. If others may have changed, it says so.
- There is no limit on size. Copying a very large file can take a while, unless the disk can share the contents (btrfs and
  XFS do). The box then says how much it is backing up. **Stop** stops at once; the file being copied is
  finished in the background and then deleted.
- It skips folders with more than 5000 files, and files that are not yours.
- It cannot take back installed programs, sent messages or anything done on a web page.

The robot watches your mouse while it is on screen. It gets only the position, never a picture. Tested on niri
26.12; where the desktop does not tell the position, the robot sees the mouse only over its own windows.

**Another AI:** with `agy` installed, pick Claude or Antigravity under "Who answers new chats" in the settings. A chat stays with the AI it began with, so picking another one starts a new chat. Questions, modes,
Undo, dropped files and looking at the screen work the same. What differs with Antigravity:

- It cannot use your Chrome. It can search the web and open pages for you.
- It takes about 5 seconds to get ready after the box opens. You can type during that time.
- What you say in the built-in terminal is remembered, but not shown in the box or found when searching old chats.
- It also loads your own Antigravity settings, tools and rules. Anything you always allow there will not ask here.

It is reached through the [Agent Client Protocol](https://agentclientprotocol.com), which many AIs share, so more can follow.

## Where things are kept

- Chats: `~/.local/state/quick-assistant`
- Copies for undo: `~/.local/state/quick-assistant/undo`, deleted when you move on
- Names, mode, AI, backups, colors and reading aloud: `~/.config/quick-assistant/settings.json`
- What it knows about you: `~/.config/quick-assistant/about-you.md`

If it does not start, look at `journalctl --user -u quick-assistant`.
