//! Drives the terminal session the way `fileid-tui` does, for the pty checks: echoes decoded
//! keys and resizes onto a small screen, quits on `q`, and with `panic` as its argument panics
//! on the first key so the restore-on-panic path can be observed.
#![allow(dead_code)]

#[path = "../src/term/mod.rs"]
mod term;

use std::time::Duration;

use term::input::Event;
use term::style::{Color, Style};
use term::text::Line;
use term::widgets::{Block, Borders, Paragraph};

fn main() -> std::io::Result<()> {
    let panic_on_key = std::env::args().nth(1).as_deref() == Some("panic");
    let mut session = term::enter()?;
    let mut events = term::Events::default();
    let mut log: Vec<String> = Vec::new();
    loop {
        session.terminal.draw(|f| {
            let area = f.area();
            let lines: Vec<Line> = log
                .iter()
                .rev()
                .take(20)
                .map(|s| Line::from(s.clone()))
                .collect();
            let block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Rgb(255, 204, 0)))
                .title(format!(" probe {}x{} ", area.width, area.height));
            f.render_widget(Paragraph::new(lines).block(block), area);
        })?;
        if !events.poll(Duration::from_millis(100))? {
            continue;
        }
        match events.read()? {
            Event::Key(key) => {
                if panic_on_key {
                    panic!("probe panic on {key:?}");
                }
                log.push(format!("{:?} {:?}", key.code, key.modifiers));
                if key.code == term::input::KeyCode::Char('q') {
                    break;
                }
            }
            Event::Resize => log.push("Resize".into()),
        }
    }
    drop(session);
    println!("probe log: {}", log.join(" | "));
    Ok(())
}
