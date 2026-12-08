use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;

/// Stream this desktop to a browser over a private Tailscale network.
#[derive(Debug, Clone, Parser)]
#[command(name = "osib-agent", version, about, long_about = None)]
pub struct Cli {
    /// Address the HTTP and WebSocket server listens on.
    ///
    /// Keep this on loopback and let `tailscale serve` terminate TLS.
    #[arg(long, env = "OSIB_BIND", default_value = "127.0.0.1:8080")]
    pub bind: SocketAddr,

    /// Loopback host for the internal GStreamer signalling server.
    #[arg(long, env = "OSIB_SIGNALLING_HOST", default_value = "127.0.0.1")]
    pub signalling_host: String,

    /// Port for the internal GStreamer signalling server.
    #[arg(long, env = "OSIB_SIGNALLING_PORT", default_value_t = 8443)]
    pub signalling_port: u16,

    /// Directory containing the built browser client.
    ///
    /// When omitted the agent looks next to its executable and in `./web/dist`.
    #[arg(long, env = "OSIB_WEB_ROOT")]
    pub web_root: Option<PathBuf>,

    /// Capture frame rate.
    #[arg(long, env = "OSIB_FPS", default_value_t = 60)]
    pub fps: u32,

    /// Preferred video codecs, in order of preference.
    ///
    /// Supported values: `h264`, `vp8`, `vp9`, `av1`.
    #[arg(long, env = "OSIB_CODECS", default_value = "h264,vp8,vp9", value_delimiter = ',')]
    pub codecs: Vec<String>,

    /// Minimum congestion-controlled bitrate in bit/s.
    #[arg(long, env = "OSIB_MIN_BITRATE", default_value_t = 1_000_000)]
    pub min_bitrate: u32,

    /// Maximum bitrate in bit/s.
    #[arg(long, env = "OSIB_MAX_BITRATE", default_value_t = 40_000_000)]
    pub max_bitrate: u32,

    /// Starting bitrate in bit/s.
    #[arg(long, env = "OSIB_START_BITRATE", default_value_t = 8_000_000)]
    pub start_bitrate: u32,

    /// STUN server URI. Leave empty to disable STUN (recommended on Tailscale).
    #[arg(long, env = "OSIB_STUN_SERVER", default_value = "")]
    pub stun_server: String,

    /// Capture system audio as well as video.
    #[arg(long, env = "OSIB_AUDIO", default_value_t = false)]
    pub audio: bool,

    /// Inject remote mouse and keyboard events.
    ///
    /// Enabled by default. Pass `--allow-input=false` to watch without
    /// injecting input.
    #[arg(
        long,
        env = "OSIB_ALLOW_INPUT",
        default_value_t = true,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true"
    )]
    pub allow_input: bool,

    /// Use XDamage on X11 to skip unchanged frames (Linux only).
    #[arg(long, env = "OSIB_USE_DAMAGE", default_value_t = false)]
    pub use_damage: bool,

    /// Monitor index to capture, starting at zero (platform dependent).
    #[arg(long, env = "OSIB_MONITOR", default_value_t = 0)]
    pub monitor: u32,

    /// Resize the host display to match the viewer's window when supported.
    ///
    /// The agent only switches to an existing mode with a matching aspect
    /// ratio and a size that fits the viewer. Pass `--match-viewer=false` to
    /// keep the host's current display mode.
    #[arg(
        long,
        env = "OSIB_MATCH_VIEWER",
        default_value_t = true,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true"
    )]
    pub match_viewer: bool,

    /// Ask the network stack to retransmit lost RTP packets.
    #[arg(
        long,
        env = "OSIB_RETRANSMISSION",
        default_value_t = true,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true"
    )]
    pub retransmission: bool,

    /// Enable forward error correction on the WebRTC RTP stream.
    ///
    /// FEC recovers from loss without a retransmission round trip, but adds
    /// bandwidth and is usually unnecessary on a healthy Tailscale path.
    #[arg(
        long,
        env = "OSIB_FEC",
        default_value_t = false,
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_missing_value = "true"
    )]
    pub fec: bool,

    /// Maximum distance between keyframes, in frames (0 uses the encoder default).
    ///
    /// A shorter interval helps a decoder recover after heavy loss at the cost
    /// of a larger bitrate. It does not affect the first frame, which
    /// `webrtcsink` requests explicitly for every new consumer.
    #[arg(long, env = "OSIB_KEY_INT_MAX", default_value_t = 0)]
    pub key_int_max: u32,
}
