mod proxy;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{State, ws::WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};

use crate::config::Config;
use crate::media::{self, DisplayInfo, DisplayMode};
use crate::state::AppState;

pub async fn run(config: Config, state: AppState) -> anyhow::Result<()> {
    let index = config.web_root.join("index.html");
    let static_files = ServeDir::new(&config.web_root).not_found_service(ServeFile::new(index));

    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/info", get(info))
        .route("/api/viewport", post(set_viewport))
        .route("/api/window", post(set_window))
        .route("/api/display", get(display))
        .route("/api/keyboard", post(set_keyboard))
        .route("/api/clipboard", get(clipboard_get).post(clipboard_set))
        .route("/webrtc", get(websocket))
        .fallback_service(static_files)
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(address = %config.bind, "HTTP server listening");

    axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await?;

    Ok(())
}

async fn healthz() -> &'static str {
    "ok"
}

#[derive(Serialize)]
struct InfoResponse {
    name: &'static str,
    hostname: String,
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    gstreamer: String,
    instance_id: String,
    uptime_seconds: u64,
    input_enabled: bool,
    keyboard: KeyboardInfo,
    video: VideoInfo,
}

#[derive(Serialize)]
struct KeyboardInfo {
    /// Whether Control chords are delivered as Command.
    ctrl_as_cmd: bool,
    /// Whether the host can apply the remap at all (macOS with input enabled).
    ctrl_as_cmd_supported: bool,
}

#[derive(Serialize)]
struct VideoInfo {
    capture_width: u32,
    capture_height: u32,
    reported_width: u32,
    reported_height: u32,
    screen_width: u32,
    screen_height: u32,
}

async fn info(State(state): State<AppState>) -> Json<InfoResponse> {
    let video = state
        .geometry
        .lock()
        .map(|geometry| VideoInfo {
            capture_width: geometry.video_width,
            capture_height: geometry.video_height,
            reported_width: geometry.reported_width,
            reported_height: geometry.reported_height,
            screen_width: geometry.screen_width,
            screen_height: geometry.screen_height,
        })
        .unwrap_or(VideoInfo {
            capture_width: 0,
            capture_height: 0,
            reported_width: 0,
            reported_height: 0,
            screen_width: 0,
            screen_height: 0,
        });

    let keyboard = KeyboardInfo {
        ctrl_as_cmd: state.input.as_ref().map(|input| input.ctrl_as_cmd()).unwrap_or(false),
        ctrl_as_cmd_supported: cfg!(target_os = "macos") && state.input.is_some(),
    };

    Json(InfoResponse {
        name: "OS in Browser",
        hostname: hostname(),
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        gstreamer: gst::version_string().to_string(),
        instance_id: state.instance_id.clone(),
        uptime_seconds: state.started.elapsed().as_secs(),
        input_enabled: state.input_enabled,
        keyboard,
        video,
    })
}

#[derive(Deserialize)]
struct ViewportRequest {
    width: u32,
    height: u32,
}

async fn set_viewport(
    State(state): State<AppState>,
    Json(viewport): Json<ViewportRequest>,
) -> StatusCode {
    if let Ok(mut geometry) = state.geometry.lock() {
        geometry.set_reported(viewport.width, viewport.height);
    }

    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct KeyboardRequest {
    ctrl_as_cmd: bool,
}

/// Change how the client's Control chords are delivered on the host.
///
/// Only macOS needs the remap (it applies clipboard and menu shortcuts to
/// Command), so the endpoint is a no-op elsewhere. The preference lives in the
/// agent rather than in the client because the navigation stream carries the
/// raw browser modifier state.
async fn set_keyboard(
    State(state): State<AppState>,
    Json(request): Json<KeyboardRequest>,
) -> Response {
    if !cfg!(target_os = "macos") {
        return (
            StatusCode::NOT_IMPLEMENTED,
            "Control-as-Command is only meaningful on macOS hosts",
        )
            .into_response();
    }

    let Some(input) = state.input.as_ref() else {
        return (StatusCode::CONFLICT, "input injection is disabled").into_response();
    };

    input.set_ctrl_as_cmd(request.ctrl_as_cmd);
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct WindowRequest {
    width: u32,
    height: u32,
    #[serde(default = "default_dpr")]
    dpr: f64,
}

fn default_dpr() -> f64 {
    1.0
}

/// Convert the viewer's CSS-pixel window into a physical-pixel target.
fn desired_display(request: WindowRequest) -> Option<DisplayMode> {
    const MAX_SIDE: u32 = 16_384;
    const MAX_PHYSICAL: f64 = 32_768.0;

    if request.width == 0
        || request.height == 0
        || request.width > MAX_SIDE
        || request.height > MAX_SIDE
    {
        return None;
    }

    let dpr = if request.dpr.is_finite() && request.dpr > 0.0 {
        request.dpr.clamp(0.5, 4.0)
    } else {
        1.0
    };

    let width = (f64::from(request.width) * dpr).round();
    let height = (f64::from(request.height) * dpr).round();

    if !(1.0..=MAX_PHYSICAL).contains(&width) || !(1.0..=MAX_PHYSICAL).contains(&height) {
        return None;
    }

    Some(DisplayMode::new(width as u32, height as u32))
}

async fn set_window(
    State(state): State<AppState>,
    Json(request): Json<WindowRequest>,
) -> StatusCode {
    let Some(desired) = desired_display(request) else {
        return StatusCode::BAD_REQUEST;
    };

    if !state.match_viewer {
        return StatusCode::NO_CONTENT;
    }

    if !state.display.claim(desired) {
        return StatusCode::NO_CONTENT;
    }

    let display = Arc::clone(&state.display);
    let geometry = Arc::clone(&state.geometry);
    let input = state.input.clone();
    #[cfg(target_os = "macos")]
    let pipeline = state.clone();

    // Display reconfiguration can take a few hundred milliseconds, so run it on
    // the blocking pool, but answer only once it is done: the client reports its
    // window before it starts negotiating, and replying early would race the
    // first offer with the mode switch. Failure is logged by
    // `DisplayController::apply`.
    let _ = tokio::task::spawn_blocking(move || {
        let outcome = display.apply(desired);

        if outcome.switched() {
            #[cfg(target_os = "macos")]
            {
                // `avfvideosrc` only learns about a new display size when it
                // restarts, and the mode change needs a moment to commit.
                std::thread::sleep(std::time::Duration::from_millis(500));
                pipeline.restart_capture();
            }

            if let Ok(mut geometry) = geometry.lock() {
                geometry.refresh_screen_size();
            }

            // The input backend may have cached the old display geometry.
            if let Some(input) = input {
                input.refresh();
            }
        }
    })
    .await;

    StatusCode::NO_CONTENT
}

#[derive(Serialize)]
struct DisplayResponse {
    supported: bool,
    current: Option<DisplayMode>,
    modes: Vec<DisplayMode>,
    detail: String,
    desired: Option<DisplayMode>,
    last_change: Option<String>,
}

async fn display(State(state): State<AppState>) -> Json<DisplayResponse> {
    let info =
        tokio::task::spawn_blocking(media::display_info).await.unwrap_or_else(|_| DisplayInfo {
            supported: false,
            current: None,
            modes: Vec::new(),
            detail: "display query failed".to_string(),
        });

    Json(DisplayResponse {
        supported: info.supported,
        current: info.current,
        modes: info.modes,
        detail: info.detail,
        desired: state.display.desired(),
        last_change: state.display.last(),
    })
}

async fn websocket(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| proxy::proxy(socket, state.signalling_url.clone()))
}

fn hostname() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "host".to_string())
}

async fn clipboard_get() -> Response {
    (StatusCode::NOT_IMPLEMENTED, "clipboard synchronisation is planned for a later milestone")
        .into_response()
}

async fn clipboard_set() -> Response {
    (StatusCode::NOT_IMPLEMENTED, "clipboard synchronisation is planned for a later milestone")
        .into_response()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};

        if let Ok(mut stream) = signal(SignalKind::terminate()) {
            stream.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_size_is_converted_to_physical_pixels() {
        let desired = desired_display(WindowRequest { width: 1280, height: 720, dpr: 2.0 });

        assert_eq!(desired, Some(DisplayMode::new(2560, 1440)));
    }

    #[test]
    fn zero_or_absurd_window_sizes_are_rejected() {
        assert_eq!(desired_display(WindowRequest { width: 0, height: 720, dpr: 1.0 }), None);
        assert_eq!(desired_display(WindowRequest { width: 40_000, height: 720, dpr: 1.0 }), None);
    }
}
