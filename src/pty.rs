//! Runs a program that believes it is in a real terminal window.
use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const SET_SIZE: c_ulong = 0x5414;
const HANG_UP: c_int = 1;
const KILL: c_int = 9;
const TIME_TO_LEAVE: Duration = Duration::from_secs(3);
/// When this much output waits to be drawn, the program has to wait too.
const PIECES_WAITING: usize = 16;

unsafe extern "C" {
    fn openpty(
        ours: *mut c_int,
        theirs: *mut c_int,
        name: *mut c_char,
        how: *const c_void,
        size: *const Size,
    ) -> c_int;
    fn login_tty(theirs: c_int) -> c_int;
    fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
    fn kill(process: c_int, signal: c_int) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub rows: u16,
    pub columns: u16,
    pub width: u16,
    pub height: u16,
}

pub struct Program {
    process: c_int,
    is_gone: Arc<AtomicBool>,
    ours: File,
    keys: mpsc::Sender<Vec<u8>>,
    output: mpsc::Receiver<Vec<u8>>,
}

fn open_pair(size: Size) -> std::io::Result<(OwnedFd, OwnedFd)> {
    let (mut ours, mut theirs) = (-1, -1);
    // SAFETY: both numbers and the size live through the call; the name and the settings may be left out.
    if unsafe {
        openpty(
            &mut ours,
            &mut theirs,
            std::ptr::null_mut(),
            std::ptr::null(),
            &size,
        )
    } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: openpty just made these two and nothing else owns them.
    let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs)) };
    // Copies made this way are not passed on to other programs started later.
    Ok((ours.try_clone()?, theirs.try_clone()?))
}

impl Program {
    pub fn start(
        mut command: Command,
        size: Size,
        said_something: impl Fn() + Send + 'static,
        ended: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (ours, theirs) = open_pair(size)?;
        let their_number = theirs.as_raw_fd();
        // SAFETY: login_tty only makes system calls that are allowed between fork and exec.
        unsafe {
            command.pre_exec(move || match login_tty(their_number) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            });
        }
        let mut child = command.spawn()?;
        drop(theirs);

        let ours = File::from(ours);
        let (mut reader, mut writer) = (ours.try_clone()?, ours.try_clone()?);
        let (say, output) = mpsc::sync_channel(PIECES_WAITING);
        std::thread::spawn(move || {
            let mut piece = vec![0; 64 * 1024];
            while let Ok(length @ 1..) = reader.read(&mut piece) {
                if say.send(piece[..length].to_vec()).is_err() {
                    return;
                }
                said_something();
            }
        });
        let (keys, typed) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in typed {
                if writer.write_all(&bytes).is_err() {
                    return;
                }
            }
        });
        let process = child.id() as c_int;
        let is_gone = Arc::new(AtomicBool::new(false));
        let gone = is_gone.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            gone.store(true, Ordering::SeqCst);
            // Its last words may still be on their way.
            std::thread::sleep(Duration::from_millis(50));
            ended();
        });
        Ok(Self {
            process,
            is_gone,
            ours,
            keys,
            output,
        })
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.keys.send(bytes);
        }
    }

    pub fn writer(&self) -> mpsc::Sender<Vec<u8>> {
        self.keys.clone()
    }

    pub fn output(&self) -> Vec<Vec<u8>> {
        self.output.try_iter().take(PIECES_WAITING).collect()
    }

    pub fn resize(&self, size: Size) {
        // SAFETY: the file is open and the size lives through the call.
        unsafe { ioctl(self.ours.as_raw_fd(), SET_SIZE, &size) };
    }

    /// Tells the program that its window was closed. If it stays anyway, it is ended.
    pub fn hang_up(&self) {
        if self.is_gone.load(Ordering::SeqCst) {
            return;
        }
        let (process, is_gone) = (self.process, self.is_gone.clone());
        // SAFETY: this only sends a signal to the program started here.
        unsafe { kill(process, HANG_UP) };
        std::thread::spawn(move || {
            std::thread::sleep(TIME_TO_LEAVE);
            if !is_gone.load(Ordering::SeqCst) {
                // SAFETY: as above.
                unsafe { kill(process, KILL) };
            }
        });
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.hang_up();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size {
        rows: 10,
        columns: 63,
        width: 504,
        height: 170,
    };

    fn run(script: &str) -> (Program, mpsc::Receiver<()>) {
        let (tell, ended) = mpsc::channel();
        let mut command = Command::new(std::env::var_os("SHELL").expect("SHELL is set"));
        command.args(["-c", script]);
        let program = Program::start(
            command,
            SIZE,
            || {},
            move || tell.send(()).unwrap_or_default(),
        )
        .unwrap();
        (program, ended)
    }

    fn said(program: &Program) -> String {
        program
            .output()
            .into_iter()
            .map(|piece| String::from_utf8_lossy(&piece).into_owned())
            .collect()
    }

    #[test]
    fn the_program_sees_a_terminal_of_the_right_size() {
        let (program, ended) = run("test -t 0 && test -t 1 && stty size");
        ended.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(said(&program).trim(), "10 63");
    }

    #[test]
    fn what_is_typed_reaches_the_program() {
        let (program, ended) = run("read line; echo \"got $line\"");
        program.write(b"hello\r".to_vec());
        ended.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(said(&program).contains("got hello"));
    }

    #[test]
    fn a_program_that_ignores_the_closing_is_ended_anyway() {
        let (program, ended) = run("trap '' HUP; echo ready; while :; do sleep 0.1; done");
        while !said(&program).contains("ready") {
            std::thread::sleep(Duration::from_millis(10));
        }
        program.hang_up();
        ended
            .recv_timeout(TIME_TO_LEAVE + Duration::from_secs(2))
            .unwrap();
    }
}
