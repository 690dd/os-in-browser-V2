mod enigo_backend;
mod keysym;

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
        Ok(Ok(())) => Ok(InputHandle { tx: Arc::new(Mutex::new(tx)) }),
        Ok(Err(error)) => Err(error),
        Err(_) => anyhow::bail!("input thread exited during startup"),
    }
}

fn run(mut backend: enigo_backend::Backend, rx: Receiver<InputEvent>) {
    while let Ok(event) = rx.recv() {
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
