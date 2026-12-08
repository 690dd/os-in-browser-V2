use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::config::Config;
use crate::media::{DisplayController, PipelineHandle};

/// Geometry used to translate browser video coordinates back to host screen
/// coordinates.
///
/// The browser reports the resolution it is actually receiving, because
/// `webrtcsink` may downscale under congestion control. The host screen size is
/// expressed in the same coordinate space the input backend expects (physical
/// pixels on Windows and X11, points on macOS).
#[derive(Debug, Default)]
pub struct Geometry {
    /// Resolution negotiated on the `webrtcsink` video pad.
    pub video_width: u32,
    pub video_height: u32,
    /// Full primary-screen size in input coordinates.
    pub screen_width: u32,
    pub screen_height: u32,
    /// Resolution reported by the browser for the decoded stream.
    pub reported_width: u32,
    pub reported_height: u32,
}

impl Geometry {
    pub fn detect() -> Self {
        let (screen_width, screen_height) = crate::input::screen_size().unwrap_or((0, 0));
        Self { screen_width, screen_height, ..Self::default() }
    }

    pub fn set_reported(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.reported_width = width;
            self.reported_height = height;
        }
    }

    /// Re-read the primary screen size after a display-mode change.
    pub fn refresh_screen_size(&mut self) {
        if let Some((width, height)) = crate::input::screen_size() {
            self.screen_width = width;
            self.screen_height = height;
        }
    }

    pub fn map_to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let (video_width, video_height) = if self.reported_width > 0 && self.reported_height > 0 {
            (self.reported_width, self.reported_height)
        } else {
            (self.video_width, self.video_height)
        };

        if video_width == 0 || video_height == 0 {
            return (x, y);
        }

        let screen_width = if self.screen_width > 0 { self.screen_width } else { video_width };
        let screen_height = if self.screen_height > 0 { self.screen_height } else { video_height };

        let mapped_x = (x / f64::from(video_width) * f64::from(screen_width))
            .clamp(0.0, f64::from(screen_width));
        let mapped_y = (y / f64::from(video_height) * f64::from(screen_height))
            .clamp(0.0, f64::from(screen_height));

        (mapped_x, mapped_y)
    }
}

/// Shared state between the GStreamer threads, the input thread and the HTTP
/// server.
#[derive(Clone)]
pub struct AppState {
    pub started: Instant,
    pub instance_id: String,
    pub geometry: Arc<Mutex<Geometry>>,
    pub display: Arc<DisplayController>,
    pub signalling_url: String,
    pub input_enabled: bool,
    pub match_viewer: bool,
    pub input: Option<crate::input::InputHandle>,
    pipeline: Arc<Mutex<Option<PipelineHandle>>>,
    stopped: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(
        cfg: &Config,
        geometry: Arc<Mutex<Geometry>>,
        input: Option<crate::input::InputHandle>,
    ) -> Self {
        Self {
            started: Instant::now(),
            instance_id: uuid::Uuid::new_v4().to_string(),
            geometry,
            display: Arc::new(DisplayController::default()),
            signalling_url: format!("ws://{}:{}/", cfg.signalling_host, cfg.signalling_port),
            input_enabled: cfg.allow_input,
            match_viewer: cfg.match_viewer,
            input,
            pipeline: Arc::new(Mutex::new(None)),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_pipeline(&self, pipeline: PipelineHandle) {
        if let Ok(mut slot) = self.pipeline.lock() {
            *slot = Some(pipeline);
        }
    }

    /// Ask the live pipeline to re-read the display after a mode switch.
    #[cfg(target_os = "macos")]
    pub fn restart_capture(&self) {
        if let Ok(slot) = self.pipeline.lock()
            && let Some(pipeline) = slot.as_ref()
        {
            pipeline.restart_capture();
        }
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }

        if let Ok(mut slot) = self.pipeline.lock()
            && let Some(pipeline) = slot.take()
        {
            pipeline.stop();
        }
    }
}
