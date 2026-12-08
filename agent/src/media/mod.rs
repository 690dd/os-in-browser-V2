mod display;
mod navigation;
mod pipeline;
mod sources;

pub use display::{
    DisplayController, DisplayInfo, DisplayMode, DisplayOutcome, info as display_info,
};
pub use pipeline::PipelineHandle;

/// Initialise GStreamer and statically register the Rust RTP and WebRTC plugins.
///
/// Registering the plugins in-process means users do not need a separate
/// `libgstrswebrtc`/`libgstrsrtp` build and cannot accidentally load a
/// mismatched version. `rtpgccbwe` comes from the RTP plugin; without it
/// `webrtcsink` silently disables congestion control. If a system-wide copy of
/// a plugin is already registered we keep using it instead of failing.
pub fn init() -> anyhow::Result<()> {
    gst::init()?;

    if let Err(error) = gstrsrtp::plugin_register_static() {
        if gst::ElementFactory::find("rtpgccbwe").is_none() {
            return Err(error.into());
        }

        tracing::debug!(%error, "rsrtp plugin was already registered");
    }

    if let Err(error) = gstrswebrtc::plugin_register_static() {
        if gst::ElementFactory::find("webrtcsink").is_none() {
            return Err(error.into());
        }

        tracing::debug!(%error, "rswebrtc plugin was already registered");
    }

    Ok(())
}
