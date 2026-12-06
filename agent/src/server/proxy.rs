use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tracing::{debug, warn};

/// Proxy a browser WebSocket to the loopback-only GStreamer signalling server.
///
/// This keeps `tailscale serve` limited to a single HTTPS port and avoids
/// exposing the signalling server directly.
pub async fn proxy(client: WebSocket, upstream_url: String) {
    let upstream = match tokio_tungstenite::connect_async(upstream_url.as_str()).await {
        Ok((stream, _response)) => stream,
        Err(error) => {
            warn!(%error, "failed to reach the GStreamer signalling server");
            return;
        }
    };

    let (mut client_tx, mut client_rx) = client.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();

    let client_to_upstream = async {
        while let Some(Ok(message)) = client_rx.next().await {
            let Some(message) = to_upstream(message) else {
                continue;
            };

            if upstream_tx.send(message).await.is_err() {
                debug!("signalling server closed while forwarding a client message");
                break;
            }
        }
    };

    let upstream_to_client = async {
        while let Some(Ok(message)) = upstream_rx.next().await {
            let Some(message) = to_client(message) else {
                continue;
            };

            if client_tx.send(message).await.is_err() {
                debug!("browser closed while forwarding a signalling message");
                break;
            }
        }
    };

    tokio::select! {
        _ = client_to_upstream => {}
        _ = upstream_to_client => {}
    }
}

fn to_upstream(message: Message) -> Option<UpstreamMessage> {
    match message {
        Message::Text(text) => Some(UpstreamMessage::Text(text.as_str().into())),
        Message::Binary(data) => Some(UpstreamMessage::Binary(data)),
        Message::Ping(data) => Some(UpstreamMessage::Ping(data)),
        Message::Pong(data) => Some(UpstreamMessage::Pong(data)),
        Message::Close(_) => Some(UpstreamMessage::Close(None)),
    }
}

fn to_client(message: UpstreamMessage) -> Option<Message> {
    match message {
        UpstreamMessage::Text(text) => Some(Message::Text(text.as_str().into())),
        UpstreamMessage::Binary(data) => Some(Message::Binary(data)),
        UpstreamMessage::Ping(data) => Some(Message::Ping(data)),
        UpstreamMessage::Pong(data) => Some(Message::Pong(data)),
        UpstreamMessage::Close(_) => Some(Message::Close(None)),
        _ => None,
    }
}
