//! The terminal stack: raw mode and the alternate screen, key input, a cell buffer flushed by
//! diff, layout, and the handful of widgets the UI draws with.

pub mod buffer;
pub mod input;
pub mod layout;
pub mod style;
pub mod terminal;
pub mod text;
pub mod unicode;
#[rustfmt::skip]
mod unicode_tables;
pub mod widgets;

#[cfg(unix)]
mod sys_unix;
#[cfg(unix)]
use sys_unix as sys;
#[cfg(windows)]
mod sys_windows;
#[cfg(windows)]
use sys_windows as sys;

use std::collections::VecDeque;
use std::io::{self, Stdout, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub use sys::size;
use sys::{disable_raw_mode, enable_raw_mode};

use input::{Event, Parsed};

use terminal::Terminal;

const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l";
const LEAVE: &[u8] = b"\x1b[0m\x1b[?1049l\x1b[?25h";

fn emit(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// Raw mode, the alternate screen and a hidden cursor for as long as it lives. Dropping it
/// restores the terminal, and so does a panic, before its message prints.
pub struct Session {
    pub terminal: Terminal<Stdout>,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Best-effort and idempotent: it runs from the panic hook and again on drop, and a second
/// leave-alternate-screen would move the cursor back over the panic message.
fn restore() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let _ = emit(LEAVE);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        restore();
    }
}

pub fn enter() -> io::Result<Session> {
    enable_raw_mode()?;
    ACTIVE.store(true, Ordering::SeqCst);
    let terminal = match emit(ENTER).and_then(|()| Terminal::new(io::stdout())) {
        Ok(terminal) => terminal,
        Err(error) => {
            restore();
            return Err(error);
        }
    };
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        previous(info);
    }));
    Ok(Session { terminal })
}

#[cfg(test)]
/// Draws one frame and returns what a blank terminal shows after receiving it: the cells the
/// flush sends land on an empty screen, so columns hidden under a wide grapheme keep their
/// blank cell.
pub fn render_headless(
    width: u16,
    height: u16,
    render: impl FnOnce(&mut widgets::Frame<'_>),
) -> buffer::Buffer {
    let area = layout::Rect::new(0, 0, width, height);
    let mut frame = buffer::Buffer::empty(area);
    render(&mut widgets::Frame { buffer: &mut frame });
    let mut screen = buffer::Buffer::empty(area);
    terminal::apply_changes(&buffer::Buffer::empty(area), &frame, &mut screen);
    screen
}

/// Key and resize events from the terminal.
#[derive(Default)]
pub struct Events {
    pending: Vec<u8>,
    queue: VecDeque<Event>,
}

impl Events {
    /// Waits up to `timeout` for an event; true when [`Events::read`] has one ready.
    pub fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.queue.is_empty() {
                return Ok(true);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match sys::read(&mut self.pending, left)? {
                sys::Wake::Resize => self.queue.push_back(Event::Resize),
                sys::Wake::Input => {}
                sys::Wake::Timeout if left.is_zero() => {
                    self.decode();
                    return Ok(!self.queue.is_empty());
                }
                sys::Wake::Timeout => {}
            }
            self.decode();
            if Instant::now() >= deadline {
                return Ok(!self.queue.is_empty());
            }
        }
    }

    /// The next event, waiting for one if none is ready.
    pub fn read(&mut self) -> io::Result<Event> {
        loop {
            if let Some(event) = self.queue.pop_front() {
                return Ok(event);
            }
            self.poll(Duration::from_secs(3600))?;
        }
    }

    fn decode(&mut self) {
        let mut start = 0;
        while start < self.pending.len() {
            let rest = &self.pending[start..];
            let more = rest == [0x1B] && sys::input_pending();
            match input::parse(rest, more) {
                Parsed::Event(key, len) => {
                    self.queue.push_back(Event::Key(key));
                    start += len;
                }
                Parsed::Skip(len) => start += len,
                Parsed::Incomplete => break,
            }
        }
        self.pending.drain(..start);
    }
}
