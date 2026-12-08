use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use gst::prelude::*;
use tracing::{info, warn};

use crate::config::Config;
use crate::input::InputHandle;
use crate::media::{navigation, sources};
use crate::state::Geometry;

/// Owns the live GStreamer pipeline.
#[derive(Clone)]
pub struct PipelineHandle {
    pipeline: gst::Pipeline,
    /// The platform capture element. macOS screen capture fixes its output
    /// size when it starts, so a display-mode switch needs it restarted.
    ///
    /// The other backends follow the new mode by themselves, so this is only
    /// built and used on macOS.
    #[cfg(target_os = "macos")]
    capture: gst::Element,
    stopped: Arc<AtomicBool>,
}

impl PipelineHandle {
    pub fn build(
        config: &Config,
        geometry: Arc<Mutex<Geometry>>,
        input: Option<InputHandle>,
    ) -> Result<Self> {
        let pipeline = gst::Pipeline::with_name("osib");
        let webrtcsink = gst::ElementFactory::make("webrtcsink")
            .name("ws")
            .build()
            .context("webrtcsink is unavailable; gst-plugin-webrtc was not linked")?;

        configure_webrtcsink(&webrtcsink, config)?;
        relax_h264_level(&webrtcsink);
        pin_x264_baseline(&webrtcsink, config);
        pipeline.add(&webrtcsink)?;

        let video_pad = webrtcsink
            .request_pad_simple("video_%u")
            .context("webrtcsink did not expose a video request pad")?;

        install_geometry_probe(&video_pad, Arc::clone(&geometry));

        if let Some(input) = input {
            install_navigation_probe(&video_pad, geometry, input);
        }

        let (video_source, video_description) = sources::video(config)?;
        #[cfg(target_os = "macos")]
        let capture = video_source
            .by_name("video-capture")
            .context("video capture bin is missing its capture element")?;
        pipeline.add(&video_source)?;
        let video_src = video_source.static_pad("src").context("video source has no src pad")?;
        video_src.link(&video_pad).context("failed to link video source to webrtcsink")?;
        info!(source = %video_description, "video capture configured");

        if let Some((audio_source, audio_description)) = sources::audio(config)? {
            let audio_pad = webrtcsink
                .request_pad_simple("audio_%u")
                .context("webrtcsink did not expose an audio request pad")?;
            pipeline.add(&audio_source)?;
            let audio_src =
                audio_source.static_pad("src").context("audio source has no src pad")?;
            audio_src.link(&audio_pad).context("failed to link audio source to webrtcsink")?;
            info!(source = %audio_description, "audio capture configured");
        }

        if let Err(state) = pipeline.set_state(gst::State::Playing) {
            // `set_state` only says "element failed to change state"; the bus
            // carries the actual reason (missing element, display error, ...).
            let detail = pipeline.bus().and_then(|bus| {
                let mut detail = None;
                while let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) {
                    if let gst::MessageView::Error(error) = message.view() {
                        detail = Some(format!("{} ({:?})", error.error(), error.debug()));
                        break;
                    }
                }
                detail
            });
            let _ = pipeline.set_state(gst::State::Null);

            return Err(state).context(match detail {
                Some(detail) => format!("failed to start the GStreamer pipeline: {detail}"),
                None => "failed to start the GStreamer pipeline".to_string(),
            });
        }

        let handle = Self {
            pipeline,
            #[cfg(target_os = "macos")]
            capture,
            stopped: Arc::new(AtomicBool::new(false)),
        };
        handle.spawn_bus_watch();

        Ok(handle)
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.pipeline.set_state(gst::State::Null);
    }

    /// Restart the capture element so it re-reads the display configuration.
    ///
    /// `avfvideosrc` in screen-capture mode fixes its output size when it
    /// starts, so a display mode applied after streaming began is not visible
    /// until the element restarts. The other backends pick the new size up by
    /// themselves, so they never pay for the hiccup. `webrtcsink` renegotiates
    /// the new caps with the viewer.
    #[cfg(target_os = "macos")]
    pub fn restart_capture(&self) {
        if self.stopped.load(Ordering::Relaxed) {
            return;
        }

        if let Err(error) = self.capture.set_state(gst::State::Ready) {
            warn!(%error, "capture element did not stop for reconfiguration");
            return;
        }

        if let Err(error) = self.capture.sync_state_with_parent() {
            warn!(%error, "capture element did not restart after the display change");
        } else {
            info!("capture restarted to follow the new display mode");
        }
    }

    fn spawn_bus_watch(&self) {
        let Some(bus) = self.pipeline.bus() else {
            return;
        };
        let stopped = Arc::clone(&self.stopped);

        let _ = std::thread::Builder::new().name("osib-bus".to_string()).spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(250)) else {
                    continue;
                };

                use gst::MessageView;
                match message.view() {
                    MessageView::Eos(..) => {
                        info!("pipeline reached end of stream");
                        break;
                    }
                    MessageView::Error(error) => {
                        let detail = error.error();
                        warn!(
                            error = %detail,
                            debug = ?error.debug(),
                            "pipeline error"
                        );
                        break;
                    }
                    MessageView::Warning(warning) => {
                        let detail = warning.error();
                        warn!(error = %detail, "pipeline warning");
                    }
                    _ => {}
                }
            }
        });
    }
}

fn configure_webrtcsink(webrtcsink: &gst::Element, config: &Config) -> Result<()> {
    webrtcsink.set_property("run-signalling-server", true);
    webrtcsink.set_property("signalling-server-host", config.signalling_host.as_str());
    webrtcsink.set_property("signalling-server-port", u32::from(config.signalling_port));
    webrtcsink.set_property("enable-control-data-channel", config.allow_input);
    webrtcsink.set_property("do-fec", config.fec);
    webrtcsink.set_property("do-retransmission", config.retransmission);
    webrtcsink.set_property_from_str("congestion-control", "gcc");
    webrtcsink.set_property("min-bitrate", config.min_bitrate);
    webrtcsink.set_property("max-bitrate", config.max_bitrate);
    webrtcsink.set_property("start-bitrate", config.start_bitrate);
    webrtcsink.set_property("video-caps", config.video_caps()?);

    // The signalling server is a raw WebSocket endpoint without TLS, so only
    // bind it to loopback and let the axum proxy + Tailscale Serve terminate
    // TLS for the browser.
    if !config.signalling_host.eq_ignore_ascii_case("127.0.0.1")
        && !config.signalling_host.eq_ignore_ascii_case("localhost")
        && config.signalling_host != "::1"
    {
        tracing::warn!(
            host = %config.signalling_host,
            "signalling server is not bound to loopback; keep it private"
        );
    }

    // `stun-server` is a nullable string: an empty value disables STUN, which
    // is the default on a Tailscale-only deployment.
    webrtcsink.set_property("stun-server", config.stun_server.clone());

    Ok(())
}

/// Let the encoder exceed the level the browser advertised for H.264.
///
/// gst-plugins-base 1.28 removes `level-asymmetry-allowed` from the caps it
/// parses out of the browser's SDP answer, so `webrtcsink` no longer sees that
/// level asymmetry was negotiated and pins the per-consumer encoder filter to
/// the browser's level. A 1440x900@60 screen is level 4.2 while browsers
/// answer with 3.1, so the filter rejects our stream (`can intersect: 0`) and
/// the session stalls. Drop the level (and the level-carrying
/// `profile-level-id`) from that filter; both are informational for the
/// payloader.
///
/// `consumer-pipeline-created` is emitted from the signalling task, not from
/// the thread that built the pipeline, so all handlers here must be the
/// thread-safe `connect*` variants: the `*_local` ones panic when invoked
/// from another thread.
fn relax_h264_level(webrtcsink: &gst::Element) {
    webrtcsink.connect("consumer-pipeline-created", false, |values| {
        let pipeline = values.get(2).and_then(|value| value.get::<gst::Pipeline>().ok())?;

        pipeline.connect("element-added", false, |values| {
            let element = values.get(1).and_then(|value| value.get::<gst::Element>().ok())?;

            if element.name().starts_with("webrtc-enc-filter") {
                element.connect_notify(Some("caps"), |element, _| {
                    relax_h264_caps(element);
                });
            }

            None
        });

        None
    });
}

/// Make x264 emit constrained baseline.
///
/// `webrtcsink`'s initial discovery fixes the H.264 parser caps to
/// `profile=constrained-baseline`, but `x264enc` has no `profile` property: it
/// derives the profile from the enabled features, and its default CABAC makes
/// it emit High. Disabling CABAC yields constrained baseline, which is what
/// the sink negotiates. x264 runs with `tune=zerolatency`, so it emits no
/// B-frames and loses nothing from baseline here.
fn pin_x264_baseline(webrtcsink: &gst::Element, config: &Config) {
    let key_int_max = config.key_int_max;

    webrtcsink.connect("encoder-setup", false, move |values| {
        if let Some(encoder) = values.get(2).and_then(|value| value.get::<gst::Element>().ok()) {
            if encoder.factory().is_some_and(|factory| factory.name().as_str() == "x264enc") {
                if encoder.find_property("cabac").is_some() {
                    encoder.set_property("cabac", false);
                }
                if encoder.find_property("dct8x8").is_some() {
                    encoder.set_property("dct8x8", false);
                }
            }

            if key_int_max > 0 {
                set_keyframe_interval(&encoder, key_int_max);
            }
        }

        // The signal returns gboolean; returning None here panics the caller.
        Some(gst::glib::Value::from(false))
    });
}

/// Set whichever keyframe-distance property the negotiated encoder exposes.
///
/// `x264enc` calls it `key-int-max`, VP8/VP9 call it `keyframe-max-dist` and
/// some AV1 encoders use `gop-size`. The knob is off by default because a
/// shorter interval costs bitrate, and `webrtcsink` already requests a
/// keyframe for every new consumer.
fn set_keyframe_interval(encoder: &gst::Element, frames: u32) {
    for property in ["key-int-max", "keyframe-max-dist", "gop-size"] {
        if encoder.find_property(property).is_some() {
            encoder.set_property(property, frames);
            return;
        }
    }

    tracing::debug!(
        encoder = %encoder.name(),
        "encoder exposes no keyframe-distance property"
    );
}

fn relax_h264_caps(element: &gst::Element) {
    let Ok(caps) = element.property_value("caps").get::<Option<gst::Caps>>() else {
        return;
    };
    let Some(caps) = caps else {
        return;
    };

    let mut changed = false;
    let structures: Vec<gst::Structure> = caps
        .iter()
        .map(|structure| {
            let mut structure = structure.to_owned();
            if structure.name().as_str() == "video/x-h264" {
                for field in ["level", "profile-level-id"] {
                    if structure.has_field(field) {
                        structure.remove_field(field);
                        changed = true;
                    }
                }
            }
            structure
        })
        .collect();

    if changed {
        element.set_property("caps", structures.into_iter().collect::<gst::Caps>());
    }
}

fn install_geometry_probe(pad: &gst::Pad, geometry: Arc<Mutex<Geometry>>) {
    let _ = pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        let Some(gst::PadProbeData::Event(event)) = info.data.as_ref() else {
            return gst::PadProbeReturn::Ok;
        };
        // `EventView::Caps` yields the caps *event*, not the caps payload.
        let gst::EventView::Caps(caps_event) = event.view() else {
            return gst::PadProbeReturn::Ok;
        };
        let Some(structure) = caps_event.caps().structure(0) else {
            return gst::PadProbeReturn::Ok;
        };

        let width = structure.get::<i32>("width").unwrap_or(0);
        let height = structure.get::<i32>("height").unwrap_or(0);

        if width <= 0 || height <= 0 {
            return gst::PadProbeReturn::Ok;
        }

        if let Ok(mut geometry) = geometry.lock() {
            geometry.video_width = width as u32;
            geometry.video_height = height as u32;
        }

        gst::PadProbeReturn::Ok
    });
}

fn install_navigation_probe(pad: &gst::Pad, geometry: Arc<Mutex<Geometry>>, input: InputHandle) {
    let _ = pad.add_probe(gst::PadProbeType::EVENT_UPSTREAM, move |_, info| {
        let Some(gst::PadProbeData::Event(event)) = info.data.as_ref() else {
            return gst::PadProbeReturn::Ok;
        };
        let gst::EventView::Navigation(navigation_event) = event.view() else {
            return gst::PadProbeReturn::Ok;
        };

        navigation::handle(navigation_event.structure(), geometry.as_ref(), &input);

        gst::PadProbeReturn::Ok
    });
}
