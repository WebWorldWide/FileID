//! Terminal control on Windows: the console in virtual-terminal mode, so output uses the same
//! escape sequences as Unix and keys arrive as the same byte sequences, read from console
//! input records. Resizes arrive as buffer-size records and are also caught by comparing the
//! window size whenever a wait times out.

use std::io;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
    ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetNumberOfConsoleInputEvents, GetStdHandle, INPUT_RECORD,
    KEY_EVENT, ReadConsoleInputW, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
    WINDOW_BUFFER_SIZE_EVENT,
};
use windows::Win32::System::Threading::WaitForSingleObject;

const VK_MENU: u16 = 0x12;

struct Saved {
    input: CONSOLE_MODE,
    output: CONSOLE_MODE,
}

struct State {
    saved: Option<Saved>,
    size: (u16, u16),
    high_surrogate: Option<u16>,
}

static STATE: Mutex<State> = Mutex::new(State {
    saved: None,
    size: (0, 0),
    high_surrogate: None,
});

/// The console's own input and output buffers, so raw mode, key reads and the size still reach the console
/// when stdin or stdout is redirected. Falls back to the std handles when the process has no console.
fn handles() -> io::Result<(HANDLE, HANDLE)> {
    static CONSOLE: OnceLock<(isize, isize)> = OnceLock::new();
    let &(input, output) = CONSOLE.get_or_init(|| {
        (
            open_console(windows::core::w!("CONIN$")).unwrap_or(0),
            open_console(windows::core::w!("CONOUT$")).unwrap_or(0),
        )
    });
    let input = match input {
        0 => std_handle(STD_INPUT_HANDLE)?,
        raw => HANDLE(raw as *mut _),
    };
    let output = match output {
        0 => std_handle(STD_OUTPUT_HANDLE)?,
        raw => HANDLE(raw as *mut _),
    };
    Ok((input, output))
}

fn open_console(name: windows::core::PCWSTR) -> Option<isize> {
    // SAFETY: `name` is a static NUL-terminated wide string; no security attributes or template are passed. The
    // handle is kept for the life of the process and never closed.
    let handle = unsafe {
        CreateFileW(
            name,
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    (!handle.is_invalid()).then_some(handle.0 as isize)
}

fn std_handle(which: windows::Win32::System::Console::STD_HANDLE) -> io::Result<HANDLE> {
    // SAFETY: GetStdHandle has no preconditions; the handles are owned by the process.
    unsafe { GetStdHandle(which) }.map_err(io::Error::other)
}

fn mode(handle: HANDLE) -> io::Result<CONSOLE_MODE> {
    let mut mode = CONSOLE_MODE(0);
    // SAFETY: handle is a console or std handle and `mode` a valid out-pointer.
    unsafe { GetConsoleMode(handle, &mut mode) }.map_err(io::Error::other)?;
    Ok(mode)
}

fn set_mode(handle: HANDLE, mode: CONSOLE_MODE) -> io::Result<()> {
    // SAFETY: handle is a console handle whose mode was just read.
    unsafe { SetConsoleMode(handle, mode) }.map_err(io::Error::other)
}

pub fn enable_raw_mode() -> io::Result<()> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.saved.is_some() {
        return Ok(());
    }
    let (input, output) = handles()?;
    let saved = Saved {
        input: mode(input)?,
        output: mode(output)?,
    };
    let raw_input = CONSOLE_MODE(
        (saved.input.0 & !(ENABLE_LINE_INPUT.0 | ENABLE_ECHO_INPUT.0 | ENABLE_PROCESSED_INPUT.0))
            | ENABLE_VIRTUAL_TERMINAL_INPUT.0
            | ENABLE_WINDOW_INPUT.0,
    );
    set_mode(input, raw_input)?;
    let vt_output = CONSOLE_MODE(
        saved.output.0 | ENABLE_PROCESSED_OUTPUT.0 | ENABLE_VIRTUAL_TERMINAL_PROCESSING.0,
    );
    if let Err(e) = set_mode(output, vt_output) {
        let _ = set_mode(input, saved.input);
        return Err(e);
    }
    state.saved = Some(saved);
    state.size = size_of(output).unwrap_or((0, 0));
    Ok(())
}

pub fn disable_raw_mode() -> io::Result<()> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(saved) = state.saved.take() {
        let (input, output) = handles()?;
        set_mode(input, saved.input)?;
        set_mode(output, saved.output)?;
    }
    Ok(())
}

fn size_of(output: HANDLE) -> io::Result<(u16, u16)> {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: output is the console output handle and `info` a valid out-pointer.
    unsafe { GetConsoleScreenBufferInfo(output, &mut info) }.map_err(io::Error::other)?;
    let width = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
    let height = i32::from(info.srWindow.Bottom) - i32::from(info.srWindow.Top) + 1;
    Ok((
        u16::try_from(width.max(1)).unwrap_or(u16::MAX),
        u16::try_from(height.max(1)).unwrap_or(u16::MAX),
    ))
}

pub fn size() -> io::Result<(u16, u16)> {
    size_of(handles()?.1)
}

pub enum Wake {
    Input,
    Resize,
    Timeout,
}

/// Waits up to `timeout` for key bytes (appended to `into`) or a resize.
pub fn read(into: &mut Vec<u8>, timeout: Duration) -> io::Result<Wake> {
    let (input, output) = handles()?;
    let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: input is the console input handle, which is waitable.
    let signalled = unsafe { WaitForSingleObject(input, ms) } == WAIT_OBJECT_0;
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !signalled {
        let now = size_of(output)?;
        let changed = now != state.size;
        state.size = now;
        return Ok(if changed { Wake::Resize } else { Wake::Timeout });
    }
    let mut records = [INPUT_RECORD::default(); 64];
    let mut count = 0u32;
    // SAFETY: records is a writable slice and `count` a valid out-pointer; the wait above
    // means at least one record is ready, so this does not block indefinitely.
    unsafe { ReadConsoleInputW(input, &mut records, &mut count) }.map_err(io::Error::other)?;
    let mut resized = false;
    let mut units = Vec::new();
    for record in &records[..count as usize] {
        match u32::from(record.EventType) {
            KEY_EVENT => {
                // SAFETY: EventType says the union holds a key event.
                let key = unsafe { record.Event.KeyEvent };
                // SAFETY: both union views are plain integers.
                let unit = unsafe { key.uChar.UnicodeChar };
                // The console types a character it has no key for (each half of a surrogate pair, an
                // Alt+Numpad code) as Alt+Numpad presses and delivers it on the Alt key-up.
                if unit != 0 && (key.bKeyDown.as_bool() || key.wVirtualKeyCode == VK_MENU) {
                    for _ in 0..key.wRepeatCount.max(1) {
                        units.push(unit);
                    }
                }
            }
            WINDOW_BUFFER_SIZE_EVENT => resized = true,
            _ => {}
        }
    }
    if let Some(high) = state.high_surrogate.take() {
        units.insert(0, high);
    }
    if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        state.high_surrogate = units.pop();
    }
    for c in char::decode_utf16(units) {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        let mut utf8 = [0u8; 4];
        into.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
    }
    if resized {
        state.size = size_of(output)?;
        return Ok(Wake::Resize);
    }
    Ok(Wake::Input)
}

/// Whether more key input is already waiting.
pub fn input_pending() -> bool {
    let Ok((input, _)) = handles() else {
        return false;
    };
    let mut n = 0u32;
    // SAFETY: input is the console input handle and `n` a valid out-pointer.
    unsafe { GetNumberOfConsoleInputEvents(input, &mut n) }.is_ok() && n > 0
}
