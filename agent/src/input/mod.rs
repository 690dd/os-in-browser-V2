mod enigo_backend;
mod keysym;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};

/// Modifier keys that were held when the browser produced an event.
///
/// The browser reports these on every keyboard event via `modifier_state`, so
/// the agent does not have to rely on seeing the individual modifier key
/// presses or on the host's modifier state surviving a lossy path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

/// A normalised input event, already expressed in host screen coordinates.
///
/// Scroll deltas follow DOM wheel conventions: positive values scroll down
/// and right.
#[derive(Debug, Clone)]
pub enum InputEvent {
    Move {
        x: f64,
        y: f64,
    },
    Button {
        button: u8,
        pressed: bool,
        x: f64,
        y: f64,
    },
    Scroll {
        delta_x: f64,
        delta_y: f64,
    },
    Key {
        keysym: String,
        pressed: bool,
        modifiers: Modifiers,
    },
    /// Deliver the client's Control modifier as the host's Command modifier.
    ///
    /// Sent through the same channel as the key events so a preference change
    /// is applied in order relative to them, and so the input thread can
    /// release any modifier it is currently holding before switching.
    CtrlAsCmd(bool),
    /// Rebuild the platform backend so it re-reads the display geometry.
    ///
    /// The viewer-driven mode switch changes the screen size; a backend that
    /// cached the old geometry (macOS `enigo` derives button positions from
    /// the display height) then injects events at the wrong coordinates.
    Refresh,
}

/// Cheap, cloneable handle to the dedicated input thread.
///
/// The sender is wrapped in a mutex so the handle can be captured by a
/// GStreamer pad probe, which requires `Send + Sync`.
#[derive(Clone)]
pub struct InputHandle {
    tx: Arc<Mutex<Sender<InputEvent>>>,
    ctrl_as_cmd: Arc<AtomicBool>,
}

impl InputHandle {
    pub fn send(&self, event: InputEvent) {
        let Ok(tx) = self.tx.lock() else {
            tracing::warn!("input channel is poisoned");
            return;
        };

        if tx.send(event).is_err() {
            tracing::warn!("input backend has stopped");
        }
    }

    /// Ask the input thread to rebuild its backend after a display change.
    pub fn refresh(&self) {
        self.send(InputEvent::Refresh);
    }

    /// Whether Control chords are currently delivered as Command chords.
    pub fn ctrl_as_cmd(&self) -> bool {
        self.ctrl_as_cmd.load(Ordering::Relaxed)
    }

    /// Change how Control chords are delivered.
    ///
    /// The preference is stored before it is queued so `/api/info` reflects it
    /// immediately; the queued event makes the input thread apply it in order
    /// relative to the key events already in flight.
    pub fn set_ctrl_as_cmd(&self, enabled: bool) {
        self.ctrl_as_cmd.store(enabled, Ordering::Relaxed);
        self.send(InputEvent::CtrlAsCmd(enabled));
    }
}

/// Start the input backend on its own OS thread.
///
/// Some platform input APIs are not `Send`, so the backend is created and used
/// exclusively on this thread.
pub fn spawn() -> Result<InputHandle> {
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();

    std::thread::Builder::new()
        .name("osib-input".to_string())
        .spawn(move || match enigo_backend::Backend::new() {
            Ok(backend) => {
                let _ = ready_tx.send(Ok(()));
                run(backend, rx);
            }
            Err(error) => {
                let _ = ready_tx.send(Err(error));
            }
        })
        .context("failed to spawn the input thread")?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(InputHandle {
            tx: Arc::new(Mutex::new(tx)),
            ctrl_as_cmd: Arc::new(AtomicBool::new(default_ctrl_as_cmd())),
        }),
        Ok(Err(error)) => Err(error),
        Err(_) => anyhow::bail!("input thread exited during startup"),
    }
}

/// macOS applies copy, paste and menu shortcuts to Command, so a viewer on
/// Linux or Windows otherwise gets no clipboard shortcuts at all. The default
/// matches the host; the viewer can override it at runtime through
/// `/api/keyboard`.
fn default_ctrl_as_cmd() -> bool {
    cfg!(target_os = "macos")
}

/// Deliver Control chords as Command chords when the viewer asked for it.
///
/// Meta is left untouched, so a viewer that can send Super/Command directly
/// still works. Alt and Shift are unchanged; macOS keeps Option and Shift in
/// their usual roles.
pub fn remap_ctrl_to_meta(mut modifiers: Modifiers, enabled: bool) -> Modifiers {
    if enabled && modifiers.control {
        modifiers.control = false;
        modifiers.meta = true;
    }

    modifiers
}

fn run(mut backend: enigo_backend::Backend, rx: Receiver<InputEvent>) {
    let mut ctrl_as_cmd = default_ctrl_as_cmd();

    while let Ok(mut event) = rx.recv() {
        if let InputEvent::CtrlAsCmd(enabled) = &event {
            ctrl_as_cmd = *enabled;
            // A toggle can land between the press and the release of a chord.
            // Release everything the backend may still hold so the modifier
            // that was mapped one way cannot stay stuck after the switch.
            backend.release_modifiers();
            tracing::info!(enabled = *enabled, "Control-as-Command preference applied");
            continue;
        }

        if matches!(event, InputEvent::Refresh) {
            match enigo_backend::Backend::new() {
                Ok(replacement) => {
                    backend = replacement;
                    tracing::info!("input backend re-read the display after a mode switch");
                }
                Err(error) => {
                    tracing::warn!(%error, "could not reinitialise the input backend");
                }
            }
            continue;
        }

        if let InputEvent::Key { modifiers, .. } = &mut event {
            *modifiers = remap_ctrl_to_meta(*modifiers, ctrl_as_cmd);
        }

        if let Err(error) = backend.apply(event) {
            tracing::warn!(%error, "input event failed");
        }
    }
}

/// Size of the primary display in the coordinate space used by the input
/// backend.
#[cfg(target_os = "linux")]
pub fn screen_size() -> Option<(u32, u32)> {
    use x11rb::connection::Connection;

    let (connection, screen_index) = x11rb::connect(None).ok()?;
    let screen = connection.setup().roots.get(screen_index)?;
    Some((u32::from(screen.width_in_pixels), u32::from(screen.height_in_pixels)))
}

#[cfg(target_os = "windows")]
pub fn screen_size() -> Option<(u32, u32)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };

    if width > 0 && height > 0 { Some((width as u32, height as u32)) } else { None }
}

#[cfg(target_os = "macos")]
pub fn screen_size() -> Option<(u32, u32)> {
    use core_graphics::display::CGDisplay;

    let bounds = CGDisplay::main().bounds();
    let width = bounds.size.width.round();
    let height = bounds.size.height.round();

    if width > 0.0 && height > 0.0 { Some((width as u32, height as u32)) } else { None }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn screen_size() -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_is_delivered_as_meta_when_enabled() {
        let control = Modifiers { control: true, ..Modifiers::default() };

        assert_eq!(
            remap_ctrl_to_meta(control, true),
            Modifiers { meta: true, ..Modifiers::default() }
        );
        assert_eq!(remap_ctrl_to_meta(control, false), control);
    }

    #[test]
    fn other_modifiers_survive_the_remap() {
        let all = Modifiers { shift: true, control: true, alt: true, meta: true };

        assert_eq!(
            remap_ctrl_to_meta(all, true),
            Modifiers { shift: true, control: false, alt: true, meta: true }
        );

        let meta_only = Modifiers { meta: true, ..Modifiers::default() };
        assert_eq!(remap_ctrl_to_meta(meta_only, true), meta_only);
    }
}
