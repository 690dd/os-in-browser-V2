use anyhow::Result;
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};

use crate::input::InputEvent;
use crate::input::keysym;

/// Thin wrapper around `enigo` that owns the platform connection.
pub struct Backend {
    enigo: Enigo,
    /// macOS `enigo::button` derives the event location from
    /// `NSEvent::mouseLocation` instead of the coordinates we pass, and that
    /// conversion (pixels vs. points) is wrong on a display-mode change. We
    /// therefore post mouse buttons ourselves at the known screen position and
    /// keep the click count for double/triple clicks in `clicks.last`.
    #[cfg(target_os = "macos")]
    clicks: ClickCounter,
}

impl Backend {
    pub fn new() -> Result<Self> {
        let enigo = Enigo::new(&Settings::default())
            .map_err(|error| anyhow::anyhow!("failed to initialise input backend: {error:?}"))?;
        Ok(Self {
            enigo,
            #[cfg(target_os = "macos")]
            clicks: ClickCounter::default(),
        })
    }

    pub fn apply(&mut self, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::Move { x, y } => {
                self.enigo
                    .move_mouse(x.round() as i32, y.round() as i32, Coordinate::Abs)
                    .map_err(|error| anyhow::anyhow!("move_mouse failed: {error:?}"))?;
            }
            InputEvent::Button { button, pressed, x, y } => {
                let x = x.round() as i32;
                let y = y.round() as i32;
                self.enigo
                    .move_mouse(x, y, Coordinate::Abs)
                    .map_err(|error| anyhow::anyhow!("move_mouse failed: {error:?}"))?;

                let Some(button) = map_button(button) else {
                    return Ok(());
                };

                #[cfg(target_os = "macos")]
                self.button_at(button, pressed, x, y)?;

                #[cfg(not(target_os = "macos"))]
                {
                    let direction = if pressed { Direction::Press } else { Direction::Release };
                    self.enigo
                        .button(button, direction)
                        .map_err(|error| anyhow::anyhow!("button failed: {error:?}"))?;
                }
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
            InputEvent::Refresh => {}
            InputEvent::CtrlAsCmd(_) => {}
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

    /// Release every modifier the backend may be holding.
    ///
    /// Used when the Control-as-Command preference changes: the press may have
    /// been delivered with one mapping and the release would otherwise use the
    /// other, leaving the first modifier stuck down.
    pub fn release_modifiers(&mut self) {
        for key in [enigo::Key::Control, enigo::Key::Alt, enigo::Key::Shift, enigo::Key::Meta] {
            let _ = self.enigo.key(key, Direction::Release);
        }
    }
}

#[cfg(target_os = "macos")]
impl Backend {
    /// Post a mouse button event at `(x, y)` without asking the OS where the
    /// pointer is.
    ///
    /// `enigo` 0.6 resolves the location from `NSEvent::mouseLocation`, which
    /// is reported in points while it subtracts `CGDisplayPixelsHigh` (pixels).
    /// The two agree on a 1x display, but after the viewer-driven mode switch
    /// on the hosted runner they did not, so every button event landed far
    /// below the pointer. Using the position we already mapped fixes that and
    /// also keeps press/release at the same place during a drag.
    fn button_at(&mut self, button: Button, pressed: bool, x: i32, y: i32) -> Result<()> {
        use core_graphics::display::CGPoint;
        use core_graphics::event::{
            CGEvent, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
        };
        use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

        let (event_type, mouse_button, number) = match (button, pressed) {
            (Button::Left, true) => (CGEventType::LeftMouseDown, CGMouseButton::Left, None),
            (Button::Left, false) => (CGEventType::LeftMouseUp, CGMouseButton::Left, None),
            (Button::Right, true) => (CGEventType::RightMouseDown, CGMouseButton::Right, None),
            (Button::Right, false) => (CGEventType::RightMouseUp, CGMouseButton::Right, None),
            (Button::Middle, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center, Some(2)),
            (Button::Middle, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, Some(2)),
            (Button::Back, true) => (CGEventType::OtherMouseDown, CGMouseButton::Center, Some(3)),
            (Button::Back, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, Some(3)),
            (Button::Forward, true) => {
                (CGEventType::OtherMouseDown, CGMouseButton::Center, Some(4))
            }
            (Button::Forward, false) => (CGEventType::OtherMouseUp, CGMouseButton::Center, Some(4)),
            _ => return Ok(()),
        };

        let click_count = self.clicks.next(pressed);
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map_err(|_| anyhow::anyhow!("could not create a mouse event source"))?;
        let event = CGEvent::new_mouse_event(
            source,
            event_type,
            CGPoint::new(f64::from(x), f64::from(y)),
            mouse_button,
        )
        .map_err(|_| anyhow::anyhow!("could not create a mouse button event"))?;

        if let Some(number) = number {
            event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, number);
        }
        event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, click_count);
        event.post(CGEventTapLocation::HID);
        Ok(())
    }
}

/// Counts consecutive presses so macOS still sees double and triple clicks.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct ClickCounter {
    last: Option<std::time::Instant>,
    count: i64,
}

#[cfg(target_os = "macos")]
impl ClickCounter {
    fn next(&mut self, pressed: bool) -> i64 {
        const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(300);

        if pressed {
            self.count = match self.last {
                Some(at) if at.elapsed() < DOUBLE_CLICK => (self.count % 3) + 1,
                _ => 1,
            };
            self.last = Some(std::time::Instant::now());
        }

        self.count.max(1)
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
