mod proxy;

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
use crate::state::AppState;

pub async fn run(config: Config, state: AppState) -> anyhow::Result<()> {
    let index = config.web_root.join("index.html");
    let static_files = ServeDir::new(&config.web_root).not_found_service(ServeFile::new(index));

    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/info", get(info))
        .route("/api/viewport", post(set_viewport))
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
    video: VideoInfo,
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
