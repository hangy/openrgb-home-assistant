// SPDX-License-Identifier: GPL-2.0-or-later
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HaError {
    #[error("invalid Home Assistant URL: {0}")]
    Url(#[from] url::ParseError),

    #[error("Home Assistant URL must include a host name")]
    MissingHost,

    #[error("WebSocket error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Home Assistant protocol error: {0}")]
    Protocol(String),

    #[error("Home Assistant rejected the long-lived access token")]
    Authentication,

    #[error("Home Assistant request failed: {0}")]
    Request(String),

    #[error("Home Assistant client has shut down")]
    Closed,
}
