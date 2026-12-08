use std::sync::Mutex;

use crate::input::{InputEvent, InputHandle, Modifiers};
use crate::state::Geometry;

/// Read the modifier state the browser attached to a navigation event.
///
/// `gstwebrtc-api` sends modifiers as a `+`-joined string (`control-mask`,
/// `shift-mask`, `mod1-mask`, `meta-mask`, …); `gst_video` parses it into a
/// `NavigationModifierType` and stores it under `state`. `mod1` is Alt on
/// X11 and Option on macOS, and both `meta` and `super` mean Command/Super.
fn modifiers(structure: &gst::StructureRef) -> Modifiers {
    use gst_video::NavigationModifierType as Mask;

    let Some(state) = structure.get::<Mask>("state") else {
        return Modifiers::default();
    };

    Modifiers {
        shift: state.contains(Mask::SHIFT_MASK),
        control: state.contains(Mask::CONTROL_MASK),
        alt: state.contains(Mask::MOD1_MASK),
        meta: state.intersects(Mask::META_MASK | Mask::SUPER_MASK),
    }
}

/// Translate a `GstNavigation` event pushed by `webrtcsink` into host input.
///
/// `gst_video::NavigationEvent::structure()` uses hyphenated event names and
/// stores pointer coordinates in video-frame pixels.
pub fn handle(
    structure: Option<&gst::StructureRef>,
    geometry: &Mutex<Geometry>,
    input: &InputHandle,
) {
    let Some(structure) = structure else {
        return;
    };

    let Ok(kind) = structure.get::<String>("event") else {
        return;
    };

    let point = || {
        let x = structure.get::<f64>("pointer_x").ok()?;
        let y = structure.get::<f64>("pointer_y").ok()?;
        let guard = geometry.lock().ok()?;
        Some(guard.map_to_screen(x, y))
    };

    match kind.as_str() {
        "mouse-move" => {
            if let Some((x, y)) = point() {
                input.send(InputEvent::Move { x, y });
            }
        }
        "mouse-button-press" | "mouse-button-release" => {
            let button = structure.get::<i32>("button").unwrap_or(1);
            if let Some((x, y)) = point() {
                input.send(InputEvent::Button {
                    button: button.clamp(1, u8::MAX as i32) as u8,
                    pressed: kind == "mouse-button-press",
                    x,
                    y,
                });
            }
        }
        "mouse-scroll" => {
            // GStreamer follows the WPE/WebKit wheel convention, where a
            // positive delta means scrolling up or left. `InputEvent` uses
            // DOM-style pixel deltas (positive is down/right), so flip them.
            let delta_x = -structure.get::<f64>("delta_pointer_x").unwrap_or(0.0);
            let delta_y = -structure.get::<f64>("delta_pointer_y").unwrap_or(0.0);
            input.send(InputEvent::Scroll { delta_x, delta_y });
        }
        "key-press" | "key-release" => {
            if let Ok(keysym) = structure.get::<String>("key") {
                input.send(InputEvent::Key {
                    keysym,
                    pressed: kind == "key-press",
                    modifiers: modifiers(structure),
                });
            }
        }
        _ => {
            tracing::trace!(event = %kind, "ignoring navigation event");
        }
    }
}
