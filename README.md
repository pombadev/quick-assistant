<img src="assets/icon.png" width="96" alt="The robot">

# Quick Assistant

A small floating robot that puts Claude on your Linux desktop. Call it up by typing or by voice to
install something, look something up, ask about what is on your screen, or control Chrome and other apps.
It runs the `claude` program with your own Claude subscription, so it needs no API key.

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
| `espeak-ng` and `pw-play` (PipeWire) | reading answers aloud |
| `grim` | looking at the screen |
| `wl-clipboard` | copy and paste, asking about selected text |
| `wtype` | typing in other apps |
| `playerctl`, `wpctl` | music and sound volume |

On Arch, all but voxtype:

    sudo pacman -S --needed zsh rustup espeak-ng pipewire-audio grim wl-clipboard wtype playerctl wireplumber

If a speech server answers at `127.0.0.1:8423/synthesize`, its voice is used instead of `espeak-ng`.

## Install

    git clone https://github.com/pombadev/quick-assistant
    cd quick-assistant
    ./setup

This builds the program, puts it in `~/.local/bin`, starts it in the background now and at every login,
and adds it to the app menu. On niri it also adds the shortcuts below, with one line at the end of
`config.kdl`. To update, run `git pull` and then `./setup` again.

## Use

| Shortcut | What it does |
|---|---|
| Super+A | open it to type, or close it |
| Super+S, held down | talk; let go when you are done |
| Super+S, tapped | talk; it answers when you stop talking, or when you tap again |
| Super+Shift+A | ask about the text you have selected, in any app |

The niri shortcuts need niri 25.11 or newer. On other desktops, set your own shortcuts to run
`quick-assistant type`, `quick-assistant talk` (key down), `quick-assistant talk-end` (key up) and
`quick-assistant selected`.
`quick-assistant help` lists everything else it can do.

It asks before it does anything that needs your permission. Change that with the **Mode** button, or by
right-clicking the robot in the top bar.

**Hey Jarvis.** With "Always listen" on, saying "Hey Jarvis" works like tapping Super+S, and you can go on
talking without a pause. Turn it on or off by right-clicking the robot in the top bar, or with
`quick-assistant wake on` and `wake off`. It is off at first, and stays as you set it. While it is on, the
microphone is open all the time. What it hears is looked at on this computer and thrown away; only what you say
after the phrase is turned into text, also on this computer, and sent to Claude. Anyone near the microphone can
use it, and it can sometimes wake by mistake.

The phrase comes from the file in `~/.local/share/quick-assistant/wake`. To use another one, train a model with
[LiveKit WakeWord](https://github.com/livekit/livekit-wakeword) and put it there instead.

The dash next to the closing cross puts the box into the robot's head, and only the robot stays. Click the robot
to get the box back. It comes out by itself when Claude has a question or is done.

The box shows the whole chat: scroll up, or press Page Up, for earlier messages. After 30 minutes without use
a new chat starts.

**Files:** drag files or folders from a file manager onto the robot or the box, then ask about them. Dropping
something lets Claude read it without asking again. Changing it still needs your yes.

**Several things at once:** while something is running, press **Ask something else**, or close the box and
open it again. Up to 4 can run at the same time. The others are listed at the top of the box; click one to
open it. If the box is closed when something is done, a small note comes up; click it for the answer.

**Undo:** when Claude changed files, an **Undo** button appears under the answer, or type `undo`. It lists what
will be put back before doing it. It covers the last request that changed something, until the assistant
restarts or that chat is gone. Know its limits:

- It does not cover the built-in terminal. That runs the full Claude Code with your own settings, which may let
  it change files without asking. The **Mode** button does not apply there either.
- For commands, it covers only files the command names. If others may have changed, it says so.
- It skips anything over 300 MB or 5000 files, and files that are not yours.
- It cannot take back installed programs, sent messages or anything done on a web page.

The robot watches your mouse while it is on screen. It gets only the position, never a picture. Tested on niri
26.12; where the desktop does not tell the position, the robot sees the mouse only over its own windows.

## Where things are kept

- Chats: `~/.local/state/quick-assistant`
- Copies for undo: `~/.local/state/quick-assistant/undo`, deleted when they are no longer needed
- What it knows about you: `~/.config/quick-assistant/about-you.md`

If it does not start, look at `journalctl --user -u quick-assistant`.
