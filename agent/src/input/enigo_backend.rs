use anyhow::Result;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};

use crate::input::InputEvent;
use crate::input::keysym;

/// Thin wrapper around `enigo` that owns the platform connection.
pub struct Backend {
    enigo: Enigo,
}

impl Backend {
    pub fn new() -> Result<Self> {
        let enigo = Enigo::new(&Settings::default())
            .map_err(|error| anyhow::anyhow!("failed to initialise input backend: {error:?}"))?;
        Ok(Self { enigo })
    }

    pub fn apply(&mut self, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::Move { x, y } => {
                self.enigo
                    .move_mouse(x.round() as i32, y.round() as i32, Coordinate::Abs)
                    .map_err(|error| anyhow::anyhow!("move_mouse failed: {error:?}"))?;
            }
            InputEvent::Button { button, pressed, x, y } => {
                self.enigo
                    .move_mouse(x.round() as i32, y.round() as i32, Coordinate::Abs)
                    .map_err(|error| anyhow::anyhow!("move_mouse failed: {error:?}"))?;

                let Some(button) = map_button(button) else {
                    return Ok(());
                };
                let direction = if pressed { Direction::Press } else { Direction::Release };
                self.enigo
                    .button(button, direction)
                    .map_err(|error| anyhow::anyhow!("button failed: {error:?}"))?;
            }
            InputEvent::Scroll { delta_x, delta_y } => {
                let vertical = scroll_lines(delta_y);
                if vertical != 0 {
                    self.enigo
                        .scroll(vertical, Axis::Vertical)
                        .map_err(|error| anyhow::anyhow!("vertical scroll failed: {error:?}"))?;
                }

                let horizontal = scroll_lines(delta_x);
                if horizontal != 0 {
                    self.enigo
                        .scroll(horizontal, Axis::Horizontal)
                        .map_err(|error| anyhow::anyhow!("horizontal scroll failed: {error:?}"))?;
                }
            }
            InputEvent::Key { keysym, pressed, modifiers } => {
                // Modifier state arrives with every event, so standalone
                // modifier presses are not injected. A lost key-up can then
                // never leave Control or Command stuck on the host.
                if keysym::is_modifier(&keysym) {
                    return Ok(());
                }

                let Some(key) = keysym::to_enigo_key(&keysym) else {
                    tracing::debug!(keysym, "unsupported keysym");
                    return Ok(());
                };

                let held = keysym::modifier_keys(modifiers);

                if pressed {
                    for modifier in &held {
                        self.enigo
                            .key(*modifier, Direction::Press)
                            .map_err(|error| anyhow::anyhow!("modifier press failed: {error:?}"))?;
                    }
                    self.enigo
                        .key(key, Direction::Press)
                        .map_err(|error| anyhow::anyhow!("key press failed: {error:?}"))?;
                } else {
                    self.enigo
                        .key(key, Direction::Release)
                        .map_err(|error| anyhow::anyhow!("key release failed: {error:?}"))?;
                    for modifier in held.iter().rev() {
                        self.enigo.key(*modifier, Direction::Release).map_err(|error| {
                            anyhow::anyhow!("modifier release failed: {error:?}")
                        })?;
                    }
                }
            }
        }

        Ok(())
    }
}

fn map_button(button: u8) -> Option<Button> {
    match button {
        1 => Some(Button::Left),
        2 => Some(Button::Middle),
        3 => Some(Button::Right),
        4 => Some(Button::Back),
        5 => Some(Button::Forward),
        _ => None,
    }
}

/// Browsers report wheel deltas in pixels; a typical wheel notch is 100 px.
fn scroll_lines(delta: f64) -> i32 {
    if delta == 0.0 {
        return 0;
    }

    let lines = (delta / 100.0).round() as i32;
    if lines == 0 { delta.signum() as i32 } else { lines }
}
