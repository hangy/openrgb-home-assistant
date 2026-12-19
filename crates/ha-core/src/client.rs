// SPDX-License-Identifier: GPL-2.0-or-later
use crate::{HaEndpoint, HaError, HaSnapshot, LightState};
use futures_util::{
    stream::{SplitSink, SplitStream},
    SinkExt, StreamExt,
};
use serde_json::{json, Value};
use std::{
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type WsWriter = SplitSink<WsStream, Message>;
type WsReader = SplitStream<WsStream>;

const NETWORK_TIMEOUT: Duration = Duration::from_secs(15);

/// Connection settings entered in the OpenRGB plugin tab.
#[derive(Clone, Debug)]
pub struct HaConfig {
    pub url: String,
    pub token: String,
}

#[derive(Debug)]
enum Command {
    SetRgb { entity_id: String, rgb: [u8; 3] },
    SetBrightness { entity_id: String, brightness: u8 },
    Shutdown,
}

enum SessionOutcome {
    Shutdown,
    Disconnected(String),
}

/// Non-blocking handle to the Home Assistant connection task.
///
/// All methods do only short in-memory work. Network traffic is performed by
/// the task spawned by [`HaClient::start`].
pub struct HaClient {
    snapshot: Arc<RwLock<HaSnapshot>>,
    command_tx: mpsc::UnboundedSender<Command>,
}

impl HaClient {
    /// Starts the connection task. Must be called from within a Tokio runtime.
    pub fn start(config: HaConfig) -> Result<Self, HaError> {
        let endpoint = HaEndpoint::parse(&config.url)?;
        let snapshot = Arc::new(RwLock::new(HaSnapshot {
            connected: false,
            error: Some("Connecting to Home Assistant".to_owned()),
            lights: Vec::new(),
        }));
        let (command_tx, command_rx) = mpsc::unbounded_channel();

        tokio::spawn(run_manager(
            config,
            endpoint,
            Arc::clone(&snapshot),
            command_rx,
        ));

        Ok(Self {
            snapshot,
            command_tx,
        })
    }

    /// Latest cached connection and light state.
    pub fn snapshot(&self) -> HaSnapshot {
        read_snapshot(&self.snapshot)
    }

    /// Queues a colour update; HA receives `light.turn_on` with `rgb_color`.
    pub fn set_rgb(&self, entity_id: &str, rgb: [u8; 3]) -> Result<(), HaError> {
        self.command_tx
            .send(Command::SetRgb {
                entity_id: entity_id.to_owned(),
                rgb,
            })
            .map_err(|_| HaError::Closed)
    }

    /// Queues a brightness update (HA's 0..255 brightness scale).
    pub fn set_brightness(&self, entity_id: &str, brightness: u8) -> Result<(), HaError> {
        self.command_tx
            .send(Command::SetBrightness {
                entity_id: entity_id.to_owned(),
                brightness,
            })
            .map_err(|_| HaError::Closed)
    }

    /// Stops the background task. The snapshot is marked disconnected
    /// immediately so the UI does not keep showing stale state.
    pub fn disconnect(&self) {
        {
            let mut snapshot = write_snapshot(&self.snapshot);
            snapshot.connected = false;
            snapshot.error = None;
        }
        let _ = self.command_tx.send(Command::Shutdown);
    }
}

fn read_snapshot(snapshot: &Arc<RwLock<HaSnapshot>>) -> HaSnapshot {
    snapshot
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn write_snapshot(
    snapshot: &Arc<RwLock<HaSnapshot>>,
) -> std::sync::RwLockWriteGuard<'_, HaSnapshot> {
    snapshot
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

async fn run_manager(
    config: HaConfig,
    endpoint: HaEndpoint,
    snapshot: Arc<RwLock<HaSnapshot>>,
    mut command_rx: mpsc::UnboundedReceiver<Command>,
) {
    let mut reconnect_delay = Duration::from_secs(1);

    loop {
        let outcome = run_session(&config, &endpoint, &snapshot, &mut command_rx).await;
        let was_connected = read_snapshot(&snapshot).connected;

        match outcome {
            SessionOutcome::Shutdown => {
                let mut state = write_snapshot(&snapshot);
                state.connected = false;
                state.error = None;
                return;
            }
            SessionOutcome::Disconnected(error) => {
                {
                    let mut state = write_snapshot(&snapshot);
                    state.connected = false;
                    state.error = Some(error);
                }

                if was_connected {
                    reconnect_delay = Duration::from_secs(1);
                } else {
                    reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(30));
                }

                // Sleep before reconnecting, but remain responsive to
                // disconnect requests (and to the plugin being unloaded).
                let delay = sleep(reconnect_delay);
                tokio::pin!(delay);
                loop {
                    tokio::select! {
                        _ = &mut delay => break,
                        command = command_rx.recv() => {
                            match command {
                                None | Some(Command::Shutdown) => {
                                    let mut state = write_snapshot(&snapshot);
                                    state.connected = false;
                                    state.error = None;
                                    return;
                                }
                                Some(_) => {
                                    // Updates while offline are intentionally
                                    // dropped; OpenRGB retries when the user
                                    // changes the colour again.
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

async fn run_session(
    config: &HaConfig,
    endpoint: &HaEndpoint,
    snapshot: &Arc<RwLock<HaSnapshot>>,
    command_rx: &mut mpsc::UnboundedReceiver<Command>,
) -> SessionOutcome {
    match session(config, endpoint, snapshot, command_rx).await {
        Ok(outcome) => outcome,
        Err(error) => SessionOutcome::Disconnected(error.to_string()),
    }
}

async fn session(
    config: &HaConfig,
    endpoint: &HaEndpoint,
    snapshot: &Arc<RwLock<HaSnapshot>>,
    command_rx: &mut mpsc::UnboundedReceiver<Command>,
) -> Result<SessionOutcome, HaError> {
    let (socket, _) = timeout(NETWORK_TIMEOUT, connect_async(endpoint.websocket_url()))
        .await
        .map_err(|_| HaError::Protocol("timed out connecting to Home Assistant".to_owned()))??;

    let (mut writer, mut reader) = socket.split();
    authenticate(&mut writer, &mut reader, &config.token).await?;

    // The REST states endpoint gives us the full list including entities that
    // do not emit an event immediately after subscribing.
    let http = reqwest::Client::builder()
        .timeout(NETWORK_TIMEOUT)
        .build()?;
    let response = http
        .get(endpoint.states_url())
        .bearer_auth(&config.token)
        .send()
        .await?;

    match response.status().as_u16() {
        401 | 403 => return Err(HaError::Authentication),
        status if !(200..300).contains(&status) => {
            return Err(HaError::Request(format!(
                "GET /api/states returned HTTP {status}"
            )));
        }
        _ => {}
    }

    let states: Vec<Value> = response.json().await?;
    let lights: Vec<LightState> = states
        .iter()
        .filter_map(LightState::from_ha_state)
        .collect();

    {
        let mut state = write_snapshot(snapshot);
        state.connected = true;
        state.error = None;
        state.replace_lights(lights);
    }

    let subscribe_id = 1_u64;
    writer
        .send(Message::Text(
            json!({
                "id": subscribe_id,
                "type": "subscribe_events",
                "event_type": "state_changed"
            })
            .to_string(),
        ))
        .await?;

    let mut next_id = subscribe_id + 1;

    loop {
        tokio::select! {
            message = reader.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            if value.get("type").and_then(Value::as_str) == Some("event") {
                                if let Some(event) = value.get("event") {
                                    let mut state = write_snapshot(snapshot);
                                    state.apply_state_event(event);
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        writer.send(Message::Pong(payload)).await?;
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return Err(HaError::Protocol(
                            "WebSocket closed by Home Assistant".to_owned(),
                        ));
                    }
                    Some(Err(error)) => return Err(HaError::WebSocket(error)),
                    _ => {}
                }
            }
            command = command_rx.recv() => {
                match command {
                    None | Some(Command::Shutdown) => {
                        let _ = writer.send(Message::Close(None)).await;
                        return Ok(SessionOutcome::Shutdown);
                    }
                    Some(Command::SetRgb { entity_id, rgb }) => {
                        send_turn_on(
                            &mut writer,
                            &mut next_id,
                            &entity_id,
                            json!({ "rgb_color": rgb }),
                        ).await?;
                    }
                    Some(Command::SetBrightness { entity_id, brightness }) => {
                        send_turn_on(
                            &mut writer,
                            &mut next_id,
                            &entity_id,
                            json!({ "brightness": brightness }),
                        ).await?;
                    }
                }
            }
        }
    }
}

async fn authenticate(
    writer: &mut WsWriter,
    reader: &mut WsReader,
    token: &str,
) -> Result<(), HaError> {
    let required = read_json(writer, reader).await?;
    if required.get("type").and_then(Value::as_str) != Some("auth_required") {
        return Err(HaError::Protocol(format!(
            "expected auth_required, got {required}"
        )));
    }

    writer
        .send(Message::Text(
            json!({ "type": "auth", "access_token": token }).to_string(),
        ))
        .await?;

    loop {
        let response = read_json(writer, reader).await?;
        match response.get("type").and_then(Value::as_str) {
            Some("auth_ok") => return Ok(()),
            Some("auth_invalid") => return Err(HaError::Authentication),
            Some("auth_required") => continue,
            Some(other) => {
                return Err(HaError::Protocol(format!(
                    "unexpected authentication response '{other}'"
                )));
            }
            None => {
                return Err(HaError::Protocol(
                    "authentication response has no type".to_owned(),
                ));
            }
        }
    }
}

async fn read_json(writer: &mut WsWriter, reader: &mut WsReader) -> Result<Value, HaError> {
    let message = timeout(NETWORK_TIMEOUT, reader.next())
        .await
        .map_err(|_| HaError::Protocol("timed out waiting for Home Assistant".to_owned()))?
        .ok_or_else(|| HaError::Protocol("connection closed by Home Assistant".to_owned()))??;

    match message {
        Message::Text(text) => serde_json::from_str(&text).map_err(|error| {
            HaError::Protocol(format!("invalid JSON from Home Assistant: {error}"))
        }),
        Message::Ping(payload) => {
            writer.send(Message::Pong(payload)).await?;
            Box::pin(read_json(writer, reader)).await
        }
        Message::Close(_) => Err(HaError::Protocol(
            "connection closed by Home Assistant".to_owned(),
        )),
        _ => Box::pin(read_json(writer, reader)).await,
    }
}

async fn send_turn_on(
    writer: &mut WsWriter,
    next_id: &mut u64,
    entity_id: &str,
    mut attributes: Value,
) -> Result<(), HaError> {
    let id = *next_id;
    *next_id += 1;

    if let Some(object) = attributes.as_object_mut() {
        object.insert("entity_id".to_owned(), Value::String(entity_id.to_owned()));
    }

    writer
        .send(Message::Text(
            json!({
                "id": id,
                "type": "call_service",
                "domain": "light",
                "service": "turn_on",
                "service_data": attributes
            })
            .to_string(),
        ))
        .await?;

    Ok(())
}
