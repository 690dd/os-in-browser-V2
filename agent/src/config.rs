use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::cli::Cli;

/// Validated runtime configuration.
#[derive(Debug, Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub signalling_host: String,
    pub signalling_port: u16,
    pub web_root: PathBuf,
    pub fps: u32,
    pub codecs: Vec<String>,
    pub min_bitrate: u32,
    pub max_bitrate: u32,
    pub start_bitrate: u32,
    pub stun_server: Option<String>,
    pub audio: bool,
    pub allow_input: bool,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub use_damage: bool,
    /// Monitor index. Read on Linux (warning only) and Windows; the macOS
    /// screen-capture element always captures the main display.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub monitor: u32,
    /// Switch the host display to a mode that matches the viewer's window.
    pub match_viewer: bool,
    /// Retransmit lost RTP packets (WebRTC NACK).
    pub retransmission: bool,
    /// Enable WebRTC forward error correction.
    pub fec: bool,
    /// Distance between keyframes in frames; zero leaves the encoder default.
    pub key_int_max: u32,
}

impl Config {
    pub fn from_cli(cli: Cli) -> Result<Self> {
        if cli.fps == 0 || cli.fps > 240 {
            bail!("--fps must be between 1 and 240");
        }
        if cli.min_bitrate == 0 {
            bail!("--min-bitrate must be greater than zero");
        }
        if cli.max_bitrate < cli.min_bitrate {
            bail!("--max-bitrate must be greater than or equal to --min-bitrate");
        }
        if cli.start_bitrate < cli.min_bitrate || cli.start_bitrate > cli.max_bitrate {
            bail!("--start-bitrate must be between --min-bitrate and --max-bitrate");
        }
        if cli.key_int_max > 3600 {
            bail!("--key-int-max must be at most 3600 frames");
        }

        let codecs = normalize_codecs(&cli.codecs)?;
        let web_root = match cli.web_root {
            Some(path) => path,
            None => find_web_root()?,
        };

        if !web_root.join("index.html").is_file() {
            bail!("{} does not contain index.html; build the web client first", web_root.display());
        }

        let stun_server = {
            let value = cli.stun_server.trim();
            if value.is_empty() { None } else { Some(value.to_string()) }
        };

        Ok(Self {
            bind: cli.bind,
            signalling_host: cli.signalling_host,
            signalling_port: cli.signalling_port,
            web_root,
            fps: cli.fps,
            codecs,
            min_bitrate: cli.min_bitrate,
            max_bitrate: cli.max_bitrate,
            start_bitrate: cli.start_bitrate,
            stun_server,
            audio: cli.audio,
            allow_input: cli.allow_input,
            use_damage: cli.use_damage,
            monitor: cli.monitor,
            match_viewer: cli.match_viewer,
            retransmission: cli.retransmission,
            fec: cli.fec,
            key_int_max: cli.key_int_max,
        })
    }

    /// Caps describing the encoded video streams `webrtcsink` may produce.
    pub fn video_caps(&self) -> Result<gst::Caps> {
        let caps = self
            .codecs
            .iter()
            .map(|codec| format!("video/x-{codec}"))
            .collect::<Vec<_>>()
            .join("; ");

        caps.parse().with_context(|| format!("failed to build video caps from {caps:?}"))
    }
}

fn normalize_codecs(raw: &[String]) -> Result<Vec<String>> {
    const KNOWN: &[&str] = &["h264", "vp8", "vp9", "av1"];

    let mut codecs = Vec::new();
    for codec in raw {
        let codec = codec.trim().to_ascii_lowercase();
        if codec.is_empty() {
            continue;
        }
        if !KNOWN.contains(&codec.as_str()) {
            bail!("unsupported codec {codec:?}; expected one of {KNOWN:?}");
        }
        if !codecs.contains(&codec) {
            codecs.push(codec);
        }
    }

    if codecs.is_empty() {
        bail!("at least one video codec is required");
    }

    Ok(codecs)
}

fn find_web_root() -> Result<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("web/dist"));
        candidates.push(dir.join("dist"));
        candidates.push(dir.join("web"));
    }

    candidates.push(PathBuf::from("web/dist"));
    candidates.push(PathBuf::from("dist"));

    for candidate in candidates {
        if candidate.join("index.html").is_file() {
            return Ok(candidate);
        }
    }

    bail!(
        "could not find the browser client; run `npm --prefix web install && npm --prefix web run build` \
         or pass --web-root <dir>"
    )
}
