mod navigation;
mod pipeline;
mod sources;

pub use pipeline::PipelineHandle;

/// Initialise GStreamer and statically register the Rust WebRTC plugin.
///
/// Registering the plugin in-process means users do not need a separate
/// `libgstrswebrtc` build and cannot accidentally load a mismatched version.
/// If a system-wide copy of the plugin is already registered we keep using it
/// instead of failing.
pub fn init() -> anyhow::Result<()> {
    gst::init()?;

    if let Err(error) = gstrswebrtc::plugin_register_static() {
        if gst::ElementFactory::find("webrtcsink").is_none() {
            return Err(error.into());
        }

        tracing::debug!(%error, "rswebrtc plugin was already registered");
    }

    Ok(())
}
