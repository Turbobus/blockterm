//! Buttons on screen (the folder path above the input box, the folder picker's OK and Cancel):
//! they light up under the mouse, look pressed while held, and click when released over them.
//! The UI registers each button as it draws it; clicks are matched against the last frame.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonId {
    /// The folder path above the input box: opens the folder picker.
    Path,
    TreeOk,
    TreeCancel,
    /// The update notice on the input box: restarts into the new version.
    Restart,
}

/// How a button is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Normal,
    Hover,
    Pressed,
}

/// What a mouse event did to the buttons.
pub enum Outcome {
    /// Not about a button: the rest of the screen handles it.
    Ignored,
    /// Pressed, held or released off the button: nothing else should react.
    Handled,
    Clicked(ButtonId),
}

#[derive(Default)]
pub struct Pointer {
    position: Option<(u16, u16)>,
    pressed: Option<ButtonId>,
    buttons: Vec<(Rect, ButtonId)>,
}

impl Pointer {
    /// Called before a frame is drawn: buttons are registered again as they are drawn.
    pub fn clear_buttons(&mut self) {
        self.buttons.clear();
    }

    /// Registers a button drawn at `rect` and says how to draw it.
    pub fn button(&mut self, rect: Rect, id: ButtonId) -> Look {
        self.buttons.push((rect, id));
        let over = self.position.is_some_and(|(c, r)| contains(rect, c, r));
        match (over, self.pressed == Some(id)) {
            (true, true) => Look::Pressed,
            (true, false) if self.pressed.is_none() => Look::Hover,
            _ => Look::Normal,
        }
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Outcome {
        self.position = Some((mouse.column, mouse.row));
        let under = self
            .buttons
            .iter()
            .find(|(r, _)| contains(*r, mouse.column, mouse.row))
            .map(|&(_, id)| id);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if under.is_some() => {
                self.pressed = under;
                Outcome::Handled
            }
            MouseEventKind::Up(MouseButton::Left) if self.pressed.is_some() => {
                let pressed = self.pressed.take();
                match pressed {
                    Some(id) if under == Some(id) => Outcome::Clicked(id),
                    _ => Outcome::Handled,
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.pressed.is_some() => Outcome::Handled,
            _ => Outcome::Ignored,
        }
    }
}

pub fn contains(r: Rect, col: u16, row: u16) -> bool {
    col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn mouse(kind: MouseEventKind, column: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn hovers_presses_and_clicks_on_release_over_the_button() {
        let rect = Rect::new(2, 0, 4, 1);
        let mut p = Pointer::default();
        p.button(rect, ButtonId::Path);
        assert!(matches!(
            p.on_mouse(mouse(MouseEventKind::Moved, 3)),
            Outcome::Ignored
        ));
        assert_eq!(p.button(rect, ButtonId::Path), Look::Hover);
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        assert!(matches!(p.on_mouse(mouse(down, 3)), Outcome::Handled));
        assert_eq!(p.button(rect, ButtonId::Path), Look::Pressed);
        assert!(matches!(
            p.on_mouse(mouse(up, 4)),
            Outcome::Clicked(ButtonId::Path)
        ));
        // Released somewhere else: no click.
        p.on_mouse(mouse(down, 3));
        assert!(matches!(p.on_mouse(mouse(up, 9)), Outcome::Handled));
        assert_eq!(p.button(rect, ButtonId::Path), Look::Normal);
    }
}
