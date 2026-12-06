use anyhow::{Context, Result};
use gst::prelude::*;

use crate::config::Config;

/// Build the platform video capture chain as a bin with a single `src` pad.
pub fn video(config: &Config) -> Result<(gst::Bin, String)> {
    let mut elements = Vec::new();
    let description;

    #[cfg(target_os = "linux")]
    {
        let source = element("ximagesrc", "video-capture")?;
        set_if_exists(&source, "show-pointer", true);
        set_if_exists(&source, "use-damage", config.use_damage);
        // `ximagesrc` captures the whole X screen (all monitors combined).
        if config.monitor > 0 {
            tracing::warn!(
                monitor = config.monitor,
                "ximagesrc captures the whole X screen; --monitor is ignored on X11"
            );
        }
        elements.push(source);
        description = "ximagesrc".to_string();
    }

    #[cfg(target_os = "windows")]
    {
        // D3D11 capture is much cheaper than GDI, but it produces GPU memory
        // buffers. Only use it when `d3d11download` is available to bring the
        // frames back to system memory for the encoder.
        let d3d11_ready = gst::ElementFactory::find("d3d11screencapturesrc").is_some()
            && gst::ElementFactory::find("d3d11download").is_some();

        if d3d11_ready {
            let source = element("d3d11screencapturesrc", "video-capture")?;
            set_if_exists(&source, "show-cursor", true);
            set_if_exists(&source, "monitor-index", config.monitor as i32);
            elements.push(source);

            if gst::ElementFactory::find("d3d11convert").is_some() {
                elements.push(element("d3d11convert", "video-d3d11-convert")?);
            }
            elements.push(element("d3d11download", "video-d3d11-download")?);
            description = "d3d11screencapturesrc".to_string();
        } else {
            let source = element("gdiscreencapsrc", "video-capture")?;
            set_if_exists(&source, "cursor", true);
            set_if_exists(&source, "monitor", config.monitor as i32);
            elements.push(source);
            description = "gdiscreencapsrc".to_string();
        }
    }

    #[cfg(target_os = "macos")]
    {
        let source = element("avfvideosrc", "video-capture")?;
        set_if_exists(&source, "capture-screen", true);
        set_if_exists(&source, "capture-screen-cursor", true);
        elements.push(source);
        description = "avfvideosrc (screen capture)".to_string();
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        anyhow::bail!("OS in Browser does not support this operating system yet");
    }

    elements
        .push(capsfilter("video-framerate", &format!("video/x-raw,framerate={}/1", config.fps))?);
    elements.push(element("videoconvert", "video-convert")?);
    elements.push(latency_queue("video-queue")?);

    Ok((make_bin("video-source", &elements)?, description))
}

/// Build the optional system audio capture chain.
pub fn audio(config: &Config) -> Result<Option<(gst::Bin, String)>> {
    if !config.audio {
        return Ok(None);
    }

    let mut elements = Vec::new();
    let description;

    #[cfg(target_os = "linux")]
    {
        if gst::ElementFactory::find("pipewiresrc").is_some() {
            elements.push(element("pipewiresrc", "audio-capture")?);
            description = "pipewiresrc".to_string();
        } else {
            elements.push(element("pulsesrc", "audio-capture")?);
            description = "pulsesrc".to_string();
        }
    }

    #[cfg(target_os = "windows")]
    {
        if gst::ElementFactory::find("wasapi2src").is_some() {
            let source = element("wasapi2src", "audio-capture")?;
            set_if_exists(&source, "low-latency", true);
            // `loopback` captures the default render device (system audio)
            // instead of the default microphone.
            set_if_exists(&source, "loopback", true);
            elements.push(source);
            description = "wasapi2src (loopback)".to_string();
        } else {
            elements.push(element("wasapisrc", "audio-capture")?);
            description = "wasapisrc".to_string();
        }
    }

    #[cfg(target_os = "macos")]
    {
        elements.push(element("osxaudiosrc", "audio-capture")?);
        description = "osxaudiosrc".to_string();
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        anyhow::bail!("OS in Browser does not support this operating system yet");
    }

    elements.push(element("audioconvert", "audio-convert")?);
    elements.push(element("audioresample", "audio-resample")?);
    elements.push(capsfilter("audio-format", "audio/x-raw,rate=48000,channels=2")?);
    elements.push(audio_queue("audio-queue")?);

    Ok(Some((make_bin("audio-source", &elements)?, description)))
}

fn element(factory: &str, name: &str) -> Result<gst::Element> {
    gst::ElementFactory::make(factory).name(name).build().with_context(|| {
        format!("GStreamer element {factory:?} is missing; install the matching GStreamer plugins")
    })
}

fn capsfilter(name: &str, caps: &str) -> Result<gst::Element> {
    let parsed: gst::Caps = caps.parse().with_context(|| format!("invalid caps {caps:?}"))?;

    let filter = element("capsfilter", name)?;
    filter.set_property("caps", parsed);
    Ok(filter)
}

fn latency_queue(name: &str) -> Result<gst::Element> {
    let queue = element("queue", name)?;
    queue.set_property("max-size-buffers", 1u32);
    queue.set_property("max-size-bytes", 0u32);
    queue.set_property("max-size-time", 0u64);
    queue.set_property_from_str("leaky", "downstream");
    Ok(queue)
}

fn audio_queue(name: &str) -> Result<gst::Element> {
    let queue = element("queue", name)?;
    queue.set_property("max-size-buffers", 0u32);
    queue.set_property("max-size-bytes", 0u32);
    queue.set_property("max-size-time", 200_000_000u64);
    queue.set_property_from_str("leaky", "downstream");
    Ok(queue)
}

fn set_if_exists(element: &gst::Element, property: &str, value: impl Into<gst::glib::Value>) {
    if element.find_property(property).is_some() {
        element.set_property(property, value);
    } else {
        tracing::debug!(property, "optional GStreamer property is not available");
    }
}

fn make_bin(name: &str, elements: &[gst::Element]) -> Result<gst::Bin> {
    let bin = gst::Bin::with_name(name);
    bin.add_many(elements)?;
    gst::Element::link_many(elements)?;

    let last = elements.last().context("empty element chain")?;
    let src = last
        .static_pad("src")
        .with_context(|| format!("element {} has no src pad", last.name()))?;
    let ghost = gst::GhostPad::with_target(&src)?;
    bin.add_pad(&ghost)?;

    Ok(bin)
}
