//! Copying to the system clipboard, with OSC 52 (the outer terminal sets it) as a fallback.

use std::io::Write;

use base64::Engine;

pub struct Clipboard {
    system: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            system: arboard::Clipboard::new().ok(),
        }
    }

    pub fn copy(&mut self, text: &str) {
        if let Some(cb) = &mut self.system
            && cb.set_text(text.to_string()).is_ok()
        {
            return;
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(text);
        let mut out = std::io::stdout();
        let _ = write!(out, "\x1b]52;c;{encoded}\x07");
        let _ = out.flush();
    }

    pub fn paste(&mut self) -> Option<String> {
        self.system.as_mut()?.get_text().ok()
    }
}
