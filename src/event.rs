//! Everything the main loop reacts to, from its background threads.

use std::sync::mpsc::Sender;
use std::thread;

use crossterm::event::Event as InputEvent;

pub enum AppEvent {
    /// A key, mouse, paste or resize from the outer terminal.
    Input(InputEvent),
    /// Bytes the shell wrote.
    Output(Vec<u8>),
    /// The shell's pseudo-terminal closed.
    ShellExited,
    /// A command was handed to this blockterm (`blockterm send`).
    Inbox,
}

/// Reads the outer terminal's input on its own thread.
pub fn spawn_input_reader(events: Sender<AppEvent>) {
    let _ = thread::Builder::new()
        .name("input-reader".into())
        .spawn(move || {
            while let Ok(event) = crossterm::event::read() {
                if events.send(AppEvent::Input(event)).is_err() {
                    break;
                }
            }
        });
}
