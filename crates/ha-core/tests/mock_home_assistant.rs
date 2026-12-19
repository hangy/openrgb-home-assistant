// SPDX-License-Identifier: GPL-2.0-or-later
//! End-to-end tests of the Home Assistant client against a mock HA server.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::get,
    Router,
};
use ha_core::{HaClient, HaConfig, HaSnapshot};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{broadcast, mpsc},
    time::{sleep, timeout},
};

const TEST_TIMEOUT: Duration = Duration::from_secs(5);

struct MockState {
    token: String,
    states: Vec<Value>,
    commands: mpsc::UnboundedSender<Value>,
    events: broadcast::Sender<Value>,
}

struct MockHa {
    url: String,
    commands: mpsc::UnboundedReceiver<Value>,
    events: broadcast::Sender<Value>,
}

impl MockHa {
    async fn start(states: Vec<Value>, token: &str) -> Self {
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(32);
        let state = Arc::new(MockState {
            token: token.to_owned(),
            states,
            commands,
            events: events.clone(),
        });

        let app = Router::new()
            .route("/api/states", get(states_handler))
            .route("/api/websocket", get(websocket_handler))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        Self {
            url: format!("http://{address}"),
            commands: commands_rx,
            events,
        }
    }

    async fn command_matching(&mut self, predicate: impl Fn(&Value) -> bool) -> Value {
        timeout(TEST_TIMEOUT, async {
            loop {
                let command = self.commands.recv().await.expect("mock server stopped");
                if predicate(&command) {
                    return command;
                }
            }
        })
        .await
        .expect("timed out waiting for a Home Assistant command")
    }

    fn push_state(&self, entity_id: &str, old_state: Value, new_state: Value) {
        self.events
            .send(json!({
                "event_type": "state_changed",
                "data": {
                    "entity_id": entity_id,
                    "old_state": old_state,
                    "new_state": new_state
                }
            }))
            .expect("no WebSocket subscriber");
    }
}

async fn states_handler(State(state): State<Arc<MockState>>, headers: HeaderMap) -> Response {
    let authorized = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == format!("Bearer {}", state.token));

    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    Json(state.states.clone()).into_response()
}

async fn websocket_handler(
    upgrade: WebSocketUpgrade,
    State(state): State<Arc<MockState>>,
) -> impl IntoResponse {
    upgrade.on_upgrade(move |socket| websocket_session(socket, state))
}

async fn websocket_session(mut socket: WebSocket, state: Arc<MockState>) {
    send_json(
        &mut socket,
        json!({"type": "auth_required", "ha_version": "mock"}),
    )
    .await;

    let Some(Ok(Message::Text(auth))) = socket.recv().await else {
        return;
    };
    let Ok(auth) = serde_json::from_str::<Value>(auth.as_str()) else {
        return;
    };

    if auth.get("type").and_then(Value::as_str) != Some("auth")
        || auth.get("access_token").and_then(Value::as_str) != Some(state.token.as_str())
    {
        send_json(
            &mut socket,
            json!({"type": "auth_invalid", "message": "Invalid access token"}),
        )
        .await;
        return;
    }

    send_json(
        &mut socket,
        json!({"type": "auth_ok", "ha_version": "mock"}),
    )
    .await;

    let mut events = state.events.subscribe();
    let mut subscription_id: Option<u64> = None;

    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(command) = serde_json::from_str::<Value>(text.as_str()) else {
                            continue;
                        };
                        let _ = state.commands.send(command.clone());

                        match command.get("type").and_then(Value::as_str) {
                            Some("subscribe_events") => {
                                subscription_id = command.get("id").and_then(Value::as_u64);
                                send_result(&mut socket, command["id"].clone(), true).await;
                            }
                            Some("call_service") => {
                                send_result(&mut socket, command["id"].clone(), true).await;
                            }
                            Some("ping") => {
                                send_json(&mut socket, json!({"id": command["id"], "type": "pong"})).await;
                            }
                            _ => {
                                send_result(&mut socket, command["id"].clone(), false).await;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = socket.send(Message::Pong(payload)).await;
                    }
                    _ => break,
                }
            }
            event = events.recv() => {
                if let (Ok(event), Some(id)) = (event, subscription_id) {
                    send_json(
                        &mut socket,
                        json!({"id": id, "type": "event", "event": event}),
                    )
                    .await;
                }
            }
        }
    }
}

async fn send_json(socket: &mut WebSocket, value: Value) {
    let _ = socket.send(Message::Text(value.to_string().into())).await;
}

async fn send_result(socket: &mut WebSocket, id: Value, success: bool) {
    send_json(
        socket,
        json!({
            "id": id,
            "type": "result",
            "success": success,
            "result": null
        }),
    )
    .await;
}

fn light_state(
    entity_id: &str,
    name: &str,
    state: &str,
    rgb: Option<[u8; 3]>,
    brightness: Option<u8>,
) -> Value {
    let mut attributes = serde_json::Map::new();
    attributes.insert("friendly_name".into(), json!(name));
    if let Some(rgb) = rgb {
        attributes.insert("rgb_color".into(), json!(rgb));
    }
    if let Some(brightness) = brightness {
        attributes.insert("brightness".into(), json!(brightness));
    }

    json!({
        "entity_id": entity_id,
        "state": state,
        "attributes": attributes
    })
}

async fn wait_for(client: &HaClient, predicate: impl Fn(&HaSnapshot) -> bool) -> HaSnapshot {
    timeout(TEST_TIMEOUT, async {
        loop {
            let snapshot = client.snapshot();
            if predicate(&snapshot) {
                return snapshot;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("timed out waiting for Home Assistant state")
}

#[tokio::test]
async fn lists_lights_and_applies_state_changed_events() {
    let mut mock = MockHa::start(
        vec![
            light_state(
                "light.kitchen",
                "Kitchen",
                "on",
                Some([255, 0, 0]),
                Some(128),
            ),
            json!({"entity_id": "switch.coffee", "state": "on", "attributes": {}}),
            light_state("light.desk", "Desk", "off", None, None),
        ],
        "secret",
    )
    .await;

    let client = HaClient::start(HaConfig {
        url: mock.url.clone(),
        token: "secret".to_owned(),
    })
    .unwrap();

    let snapshot = wait_for(&client, |snapshot| snapshot.connected).await;
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.lights.len(), 2);
    assert_eq!(snapshot.lights[0].entity_id, "light.desk");
    assert_eq!(snapshot.lights[1].entity_id, "light.kitchen");
    assert_eq!(snapshot.lights[1].rgb, Some([255, 0, 0]));
    assert_eq!(snapshot.lights[1].brightness, Some(128));

    mock.command_matching(|command| command["type"] == "subscribe_events")
        .await;

    mock.push_state(
        "light.kitchen",
        light_state(
            "light.kitchen",
            "Kitchen",
            "on",
            Some([255, 0, 0]),
            Some(128),
        ),
        light_state(
            "light.kitchen",
            "Kitchen",
            "on",
            Some([0, 255, 0]),
            Some(42),
        ),
    );

    let snapshot = wait_for(&client, |snapshot| {
        snapshot
            .lights
            .iter()
            .any(|light| light.entity_id == "light.kitchen" && light.brightness == Some(42))
    })
    .await;
    let kitchen = snapshot
        .lights
        .iter()
        .find(|light| light.entity_id == "light.kitchen")
        .unwrap();
    assert_eq!(kitchen.rgb, Some([0, 255, 0]));

    // Newly created HA lights show up live as well.
    mock.push_state(
        "light.new",
        Value::Null,
        light_state("light.new", "New lamp", "on", Some([1, 2, 3]), Some(7)),
    );
    wait_for(&client, |snapshot| {
        snapshot
            .lights
            .iter()
            .any(|light| light.entity_id == "light.new")
    })
    .await;

    client.disconnect();
}

#[tokio::test]
async fn sends_rgb_and_brightness_as_turn_on_service_data() {
    let mut mock = MockHa::start(
        vec![light_state(
            "light.kitchen",
            "Kitchen",
            "on",
            Some([10, 20, 30]),
            Some(100),
        )],
        "secret",
    )
    .await;

    let client = HaClient::start(HaConfig {
        url: mock.url.clone(),
        token: "secret".to_owned(),
    })
    .unwrap();
    wait_for(&client, |snapshot| snapshot.connected).await;

    client.set_rgb("light.kitchen", [1, 2, 3]).unwrap();
    let command = mock
        .command_matching(|command| {
            command["type"] == "call_service" && command["service_data"]["rgb_color"].is_array()
        })
        .await;
    assert_eq!(command["domain"], "light");
    assert_eq!(command["service"], "turn_on");
    assert_eq!(command["service_data"]["entity_id"], "light.kitchen");
    assert_eq!(command["service_data"]["rgb_color"], json!([1, 2, 3]));

    client.set_brightness("light.kitchen", 77).unwrap();
    let command = mock
        .command_matching(|command| {
            command["type"] == "call_service" && command["service_data"]["brightness"].is_number()
        })
        .await;
    assert_eq!(command["service_data"]["brightness"], 77);

    client.disconnect();
}

#[tokio::test]
async fn reports_rejected_access_token_without_exposing_it() {
    let mock = MockHa::start(
        vec![light_state(
            "light.kitchen",
            "Kitchen",
            "on",
            Some([1, 2, 3]),
            None,
        )],
        "correct-token",
    )
    .await;

    let client = HaClient::start(HaConfig {
        url: mock.url,
        token: "wrong-token".to_owned(),
    })
    .unwrap();

    let snapshot = wait_for(&client, |snapshot| {
        snapshot
            .error
            .as_deref()
            .is_some_and(|error| error.contains("access token"))
    })
    .await;
    assert!(!snapshot.connected);
    assert!(!snapshot.error.unwrap().contains("wrong-token"));

    client.disconnect();
}
