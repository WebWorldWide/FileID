//! Terminal control on Unix: termios raw mode on the controlling terminal, the window size,
//! and key bytes read with a timeout, woken early by SIGWINCH on a resize.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The terminal's settings before raw mode, and the file kept open when stdin is not a tty.
struct Saved {
    fd: RawFd,
    termios: libc::termios,
    _tty: Option<File>,
}

static SAVED: Mutex<Option<Saved>> = Mutex::new(None);
static RESIZED: AtomicBool = AtomicBool::new(false);

fn check(ret: libc::c_int) -> io::Result<libc::c_int> {
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret)
    }
}

fn is_tty(fd: RawFd) -> bool {
    // SAFETY: isatty only inspects the descriptor.
    unsafe { libc::isatty(fd) == 1 }
}

/// stdin when it is the terminal, otherwise the controlling terminal itself.
fn input_fd() -> io::Result<(RawFd, Option<File>)> {
    if is_tty(libc::STDIN_FILENO) {
        return Ok((libc::STDIN_FILENO, None));
    }
    let tty = File::options().read(true).write(true).open("/dev/tty")?;
    Ok((tty.as_raw_fd(), Some(tty)))
}

extern "C" fn on_winch(_: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}

pub fn enable_raw_mode() -> io::Result<()> {
    let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    if saved.is_some() {
        return Ok(());
    }
    let (fd, tty) = input_fd()?;
    // SAFETY: termios is plain data; tcgetattr fills it for a valid tty descriptor.
    let mut original: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: fd is an open terminal descriptor and `original` is a valid out-pointer.
    check(unsafe { libc::tcgetattr(fd, &mut original) })?;
    let mut raw = original;
    // SAFETY: cfmakeraw only edits the struct it is given.
    unsafe { libc::cfmakeraw(&mut raw) };
    // SAFETY: fd is an open terminal descriptor and `raw` a fully initialised termios.
    check(unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) })?;
    // SAFETY: sigaction is zero-initialisable; the handler only stores to an atomic, which is
    // async-signal-safe, and it is installed without SA_RESTART so a blocked poll wakes.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_winch as extern "C" fn(libc::c_int) as usize;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGWINCH, &action, std::ptr::null_mut());
    }
    *saved = Some(Saved {
        fd,
        termios: original,
        _tty: tty,
    });
    Ok(())
}

/// Restores the settings `enable_raw_mode` replaced. Safe to call more than once and from a
/// panic hook.
pub fn disable_raw_mode() -> io::Result<()> {
    let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = saved.take() {
        // SAFETY: restoring the default disposition of SIGWINCH.
        unsafe { libc::signal(libc::SIGWINCH, libc::SIG_DFL) };
        // SAFETY: s.fd is still open (s owns the /dev/tty file if it opened one) and
        // s.termios is the struct tcgetattr filled.
        check(unsafe { libc::tcsetattr(s.fd, libc::TCSANOW, &s.termios) })?;
    }
    Ok(())
}

pub fn size() -> io::Result<(u16, u16)> {
    let mut last = io::Error::other("no terminal");
    for fd in [libc::STDOUT_FILENO, libc::STDIN_FILENO, libc::STDERR_FILENO] {
        // SAFETY: winsize is plain data and TIOCGWINSZ writes one through the pointer.
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: as above; an fd that is not a terminal makes ioctl fail, not misbehave.
        match check(unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) }) {
            Ok(_) if ws.ws_col > 0 && ws.ws_row > 0 => return Ok((ws.ws_col, ws.ws_row)),
            Ok(_) => {}
            Err(e) => last = e,
        }
    }
    let tty = File::open("/dev/tty").map_err(|_| last)?;
    // SAFETY: as above, on the controlling terminal.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: tty is open for the duration of the call.
    check(unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) })?;
    Ok((ws.ws_col, ws.ws_row))
}

pub enum Wake {
    Input,
    Resize,
    Timeout,
}

fn take_resize() -> bool {
    RESIZED.swap(false, Ordering::Relaxed)
}

fn current_fd() -> RawFd {
    SAVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(libc::STDIN_FILENO, |s| s.fd)
}

/// Waits up to `timeout` for key bytes (appended to `into`) or a resize.
pub fn read(into: &mut Vec<u8>, timeout: Duration) -> io::Result<Wake> {
    if take_resize() {
        return Ok(Wake::Resize);
    }
    let fd = current_fd();
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = libc::c_int::try_from(timeout.as_millis()).unwrap_or(libc::c_int::MAX);
    // SAFETY: one valid pollfd, count 1.
    let ready = unsafe { libc::poll(&mut pfd, 1, ms) };
    if ready < 0 {
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            return Ok(if take_resize() {
                Wake::Resize
            } else {
                Wake::Timeout
            });
        }
        return Err(err);
    }
    if take_resize() {
        return Ok(Wake::Resize);
    }
    if ready == 0 {
        return Ok(Wake::Timeout);
    }
    let mut chunk = [0u8; 1024];
    // SAFETY: chunk is a writable buffer of the length passed.
    let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
    if n < 0 {
        let err = io::Error::last_os_error();
        return match err.kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => Ok(Wake::Timeout),
            _ => Err(err),
        };
    }
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "terminal closed",
        ));
    }
    into.extend_from_slice(&chunk[..n as usize]);
    Ok(Wake::Input)
}

/// Whether more key bytes are already waiting.
pub fn input_pending() -> bool {
    let mut pfd = libc::pollfd {
        fd: current_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd, count 1, no wait.
    unsafe { libc::poll(&mut pfd, 1, 0) > 0 }
}
