//! WebSocket transport integration tests.
//!
//! The gateway is served on a real listener because an upgrade cannot be
//! driven through `tower::ServiceExt::oneshot`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt, stream};
use respondi_core::{EventStream, Upstream, UpstreamError};
use respondi_ir::{
    Event, Finish, Item, Message, Part, Request as IrRequest, Response as IrResponse, Role, Usage,
};
use respondi_protocol::StreamingEvent;
use respondi_server::{AppState, app};
use respondi_store::{RedbRequestLog, RedbStore, RequestLog};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Clone)]
struct MockUpstream {
    model: String,
    requests: Arc<Mutex<Vec<IrRequest>>>,
}

impl Default for MockUpstream {
    fn default() -> Self {
        Self::named("gpt-test")
    }
}

impl MockUpstream {
    fn named(model: &str) -> Self {
        Self {
            model: model.to_owned(),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<IrRequest> {
        self.requests.lock().expect("requests").clone()
    }
}

#[async_trait]
impl Upstream for MockUpstream {
    fn default_model(&self) -> &str {
        &self.model
    }

    async fn complete(&self, request: IrRequest) -> Result<IrResponse, UpstreamError> {
        Ok(IrResponse {
            id: None,
            model: self.model.clone(),
            items: vec![Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text(last_text(&request))],
                phase: None,
            })],
            finish: Finish::Stop,
            usage: None,
        })
    }

    async fn stream(&self, request: IrRequest) -> Result<EventStream, UpstreamError> {
        self.requests
            .lock()
            .expect("requests")
            .push(request.clone());
        let text = last_text(&request);
        if text.contains("fail-upstream") {
            return Err(UpstreamError::Status {
                status: 500,
                code: None,
                message: "mock upstream failure".to_owned(),
                param: None,
            });
        }

        let events = vec![
            Ok(Event::Start),
            Ok(Event::TextDelta(format!("echo: {text}"))),
            Ok(Event::Usage(Usage {
                input_tokens: 3,
                output_tokens: 4,
                total_tokens: 7,
                ..Usage::default()
            })),
            Ok(Event::Finish(Finish::Stop)),
        ];
        Ok(Box::pin(stream::iter(events)))
    }
}

fn last_text(request: &IrRequest) -> String {
    request
        .input
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Message(message) if matches!(message.role, Role::User) => Some(
                message
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Text(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<String>(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

async fn spawn(state: AppState) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app(state)).await.expect("serve");
    });
    format!("ws://{addr}/v1/responses")
}

async fn connect(url: &str) -> Socket {
    let (socket, _) = connect_async(url).await.expect("connect");
    socket
}

async fn connect_with_auth(url: &str, token: &str) -> Socket {
    let mut request = url.into_client_request().expect("request");
    request.headers_mut().insert(
        "authorization",
        format!("Bearer {token}").parse().expect("header"),
    );
    let (socket, _) = connect_async(request).await.expect("connect");
    socket
}

async fn send(socket: &mut Socket, body: Value) {
    socket
        .send(WsMessage::Text(body.to_string().into()))
        .await
        .expect("send");
}

async fn next_message(socket: &mut Socket) -> WsMessage {
    tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("timed out waiting for a message")
        .expect("socket closed")
        .expect("socket error")
}

async fn next_json(socket: &mut Socket) -> Value {
    match next_message(socket).await {
        WsMessage::Text(text) => serde_json::from_str(text.as_ref()).expect("json event"),
        other => panic!("expected a text frame, got {other:?}"),
    }
}

/// Read one turn, validating every streaming event and returning the events
/// plus the terminal (or error) frame.
async fn read_turn(socket: &mut Socket) -> (Vec<Value>, Value) {
    let mut events = Vec::new();
    loop {
        let event = next_json(socket).await;
        let kind = event["type"].as_str().unwrap_or_default().to_owned();
        if kind != "error" {
            serde_json::from_value::<StreamingEvent>(event.clone())
                .unwrap_or_else(|error| panic!("invalid streaming event {event}: {error}"));
        }
        events.push(event.clone());
        if matches!(
            kind.as_str(),
            "response.completed" | "response.incomplete" | "response.failed" | "error"
        ) {
            return (events, event);
        }
    }
}

fn sequence_numbers(events: &[Value]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|event| event["sequence_number"].as_u64())
        .collect()
}

#[tokio::test]
async fn creates_and_completes_a_response() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "model": "gpt-test", "input": "hello"}),
    )
    .await;

    let (events, terminal) = read_turn(&mut socket).await;
    assert_eq!(events[0]["type"], "response.created");
    assert_eq!(terminal["type"], "response.completed");

    let sequences = sequence_numbers(&events);
    assert!(
        sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "sequence numbers must increase: {sequences:?}"
    );

    let response = &terminal["response"];
    assert_eq!(response["status"], "completed");
    assert!(
        response["id"].as_str().unwrap().starts_with("resp_"),
        "response id: {}",
        response["id"]
    );
    assert_eq!(response["output"][0]["content"][0]["text"], "echo: hello");
}

#[tokio::test]
async fn processes_sequential_turns_on_one_connection() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream.clone()), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "store": false, "input": "first"}),
    )
    .await;
    send(
        &mut socket,
        json!({"type": "response.create", "store": false, "input": "second"}),
    )
    .await;

    let (_, first) = read_turn(&mut socket).await;
    let (_, second) = read_turn(&mut socket).await;

    assert_eq!(first["type"], "response.completed");
    assert_eq!(second["type"], "response.completed");
    assert_ne!(first["response"]["id"], second["response"]["id"]);
    assert_eq!(
        second["response"]["output"][0]["content"][0]["text"],
        "echo: second"
    );
    assert_eq!(upstream.requests().len(), 2);
}

#[tokio::test]
async fn continuation_resends_the_previous_turn() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream.clone()), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "store": false, "input": "remember cobalt"}),
    )
    .await;
    let (_, first) = read_turn(&mut socket).await;
    let response_id = first["response"]["id"].as_str().expect("id").to_owned();

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "store": false,
            "previous_response_id": response_id,
            "input": "what word?",
        }),
    )
    .await;
    let (_, second) = read_turn(&mut socket).await;
    assert_eq!(second["type"], "response.completed");

    let requests = upstream.requests();
    assert_eq!(requests.len(), 2);
    let continued = &requests[1];
    assert_eq!(continued.previous_response_id, None);
    assert_eq!(continued.input.len(), 3);
    assert_eq!(
        continued.input[0],
        Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text("remember cobalt".to_owned())],
            phase: None,
        })
    );
    assert_eq!(
        continued.input[1],
        Item::Message(Message {
            role: Role::Assistant,
            parts: vec![Part::Text("echo: remember cobalt".to_owned())],
            phase: None,
        })
    );
    assert_eq!(
        continued.input[2],
        Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text("what word?".to_owned())],
            phase: None,
        })
    );
}

#[tokio::test]
async fn reconnect_misses_store_false_responses() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;

    let mut first_socket = connect(&url).await;
    send(
        &mut first_socket,
        json!({"type": "response.create", "store": false, "input": "remember copper"}),
    )
    .await;
    let (_, first) = read_turn(&mut first_socket).await;
    let response_id = first["response"]["id"].as_str().expect("id").to_owned();
    drop(first_socket);

    let mut socket = connect(&url).await;
    send(
        &mut socket,
        json!({
            "type": "response.create",
            "store": false,
            "previous_response_id": response_id,
            "input": "continue",
        }),
    )
    .await;
    let (_, missed) = read_turn(&mut socket).await;
    assert_eq!(missed["type"], "error");
    assert_eq!(missed["status"], 400);
    assert_eq!(missed["error"]["code"], "previous_response_not_found");

    // The connection stays usable for the recovery path.
    send(
        &mut socket,
        json!({"type": "response.create", "store": false, "input": "recovered"}),
    )
    .await;
    let (_, recovered) = read_turn(&mut socket).await;
    assert_eq!(recovered["type"], "response.completed");
    assert_eq!(
        recovered["response"]["output"][0]["content"][0]["text"],
        "echo: recovered"
    );
}

#[tokio::test]
async fn failed_continuation_evicts_the_previous_id() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "store": false, "input": "remember ember"}),
    )
    .await;
    let (_, first) = read_turn(&mut socket).await;
    let response_id = first["response"]["id"].as_str().expect("id").to_owned();

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "store": false,
            "previous_response_id": response_id.clone(),
            "input": [{
                "type": "function_call_output",
                "call_id": "call_missing",
                "output": "no matching tool call",
            }],
        }),
    )
    .await;
    let (_, failed) = read_turn(&mut socket).await;
    assert_eq!(failed["type"], "error");
    assert_eq!(failed["status"], 400);
    assert_eq!(failed["error"]["code"], "invalid_request");

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "store": false,
            "previous_response_id": response_id,
            "input": "try again",
        }),
    )
    .await;
    let (_, evicted) = read_turn(&mut socket).await;
    assert_eq!(evicted["type"], "error");
    assert_eq!(evicted["error"]["code"], "previous_response_not_found");
}

#[tokio::test]
async fn rejects_transport_only_fields() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    for (field, value) in [
        ("stream", json!(true)),
        ("stream_options", json!({"include_usage": true})),
        ("background", json!(true)),
    ] {
        let mut body = serde_json::Map::new();
        body.insert("type".to_owned(), json!("response.create"));
        body.insert("input".to_owned(), json!("hello"));
        body.insert(field.to_owned(), value);
        send(&mut socket, Value::Object(body)).await;
        let (_, error) = read_turn(&mut socket).await;
        assert_eq!(error["type"], "error", "field {field}");
        assert_eq!(error["status"], 400, "field {field}");
        assert_eq!(error["error"]["code"], "invalid_request", "field {field}");
        assert_eq!(error["error"]["param"], field, "field {field}");
    }
}

#[tokio::test]
async fn rejects_bad_frames_without_closing_the_connection() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    socket
        .send(WsMessage::Text("{not json".into()))
        .await
        .expect("send");
    let (_, invalid) = read_turn(&mut socket).await;
    assert_eq!(invalid["error"]["code"], "invalid_request");

    send(&mut socket, json!({"type": "response.cancel"})).await;
    let (_, unknown) = read_turn(&mut socket).await;
    assert_eq!(unknown["error"]["code"], "invalid_request");
    assert_eq!(unknown["error"]["param"], "type");

    send(
        &mut socket,
        json!({"type": "response.create", "input": "still alive"}),
    )
    .await;
    let (_, completed) = read_turn(&mut socket).await;
    assert_eq!(completed["type"], "response.completed");
}

#[tokio::test]
async fn upstream_failure_sends_one_error_envelope() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "input": "please fail-upstream"}),
    )
    .await;
    let (events, failed) = read_turn(&mut socket).await;

    assert_eq!(events.len(), 1, "a failed turn is one envelope");
    assert_eq!(failed["type"], "error");
    assert_eq!(failed["status"], 500);
    assert_eq!(failed["error"]["code"], "server_error");

    // No trailing `response.failed` frame that would desynchronize the next turn.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), socket.next())
            .await
            .is_err(),
        "no message should follow the error envelope"
    );

    send(
        &mut socket,
        json!({"type": "response.create", "input": "recovered"}),
    )
    .await;
    let (_, completed) = read_turn(&mut socket).await;
    assert_eq!(completed["type"], "response.completed");
}

#[tokio::test]
async fn enforces_the_connection_limit() {
    let upstream = MockUpstream::default();
    let state = AppState::new(Arc::new(upstream), None)
        .with_websocket_connection_limit(Duration::from_millis(150));
    let url = spawn(state).await;
    let mut socket = connect(&url).await;

    let (_, error) = read_turn(&mut socket).await;
    assert_eq!(error["type"], "error");
    assert_eq!(error["status"], 400);
    assert_eq!(error["error"]["code"], "websocket_connection_limit_reached");

    match next_message(&mut socket).await {
        WsMessage::Close(_) => {}
        other => panic!("expected a close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn requires_a_bearer_token_on_the_handshake() {
    let upstream = MockUpstream::default();
    let state = AppState::new(Arc::new(upstream), Some("client-key".to_owned()));
    let url = spawn(state).await;

    let error = connect_async(url.as_str()).await.expect_err("unauthorized");
    match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => {
            assert_eq!(response.status(), 401);
        }
        other => panic!("expected an HTTP handshake error, got {other}"),
    }

    let mut socket = connect_with_auth(&url, "client-key").await;
    send(
        &mut socket,
        json!({"type": "response.create", "input": "hello"}),
    )
    .await;
    let (_, completed) = read_turn(&mut socket).await;
    assert_eq!(completed["type"], "response.completed");
}

#[tokio::test]
async fn plain_get_is_not_an_upgrade() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let http_url = url.replace("ws://", "http://");

    let response = reqwest::get(&http_url).await.expect("request");
    assert!(
        response.status().is_client_error(),
        "unexpected status {}",
        response.status()
    );
}

fn state_with_store(upstream: MockUpstream, dir: &TempDir) -> AppState {
    let store =
        RedbStore::open(dir.path().join("respondi.db"), Duration::ZERO, 1 << 20).expect("store");
    AppState::new(Arc::new(upstream), None).with_store(Arc::new(store))
}

#[tokio::test]
async fn websocket_turns_are_logged() {
    let upstream = MockUpstream::default();
    let dir = TempDir::new().expect("tempdir");
    let log = Arc::new(
        RedbRequestLog::open(dir.path().join("requests.db"), Duration::ZERO, 1 << 20, 0)
            .expect("log"),
    );
    let state = AppState::new(Arc::new(upstream), None).with_request_log(log.clone(), true, true);
    let url = spawn(state).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "model": "gpt-test", "input": "hello"}),
    )
    .await;
    let (_, terminal) = read_turn(&mut socket).await;
    assert_eq!(terminal["type"], "response.completed");

    let record = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(record) = log.list(10).await.expect("list").into_iter().next() {
                return record;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("request log record");

    assert_eq!(record.method, "WS");
    assert_eq!(record.path, "/v1/responses");
    assert_eq!(record.model.as_deref(), Some("gpt-test"));
    assert_eq!(
        record.request_body.as_ref().expect("request")["input"],
        "hello"
    );
    assert_eq!(
        record.response_body.as_ref().expect("response")["output"][0]["content"][0]["text"],
        "echo: hello"
    );
    assert_eq!(record.status, 200);
}

#[tokio::test]
async fn store_true_survives_a_reconnect() {
    let upstream = MockUpstream::default();
    let dir = TempDir::new().expect("tempdir");
    let url = spawn(state_with_store(upstream.clone(), &dir)).await;

    let mut first_socket = connect(&url).await;
    send(
        &mut first_socket,
        json!({"type": "response.create", "store": true, "input": "remember cobalt"}),
    )
    .await;
    let (_, first) = read_turn(&mut first_socket).await;
    assert_eq!(first["response"]["store"], true);
    let response_id = first["response"]["id"].as_str().expect("id").to_owned();
    drop(first_socket);

    let mut socket = connect(&url).await;
    send(
        &mut socket,
        json!({
            "type": "response.create",
            "previous_response_id": response_id,
            "input": "what word?",
        }),
    )
    .await;
    let (_, second) = read_turn(&mut socket).await;
    assert_eq!(second["type"], "response.completed");

    let requests = upstream.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].input.len(), 3);
    assert_eq!(
        requests[1].input[0],
        Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text("remember cobalt".to_owned())],
            phase: None,
        })
    );
    assert_eq!(
        requests[1].input[2],
        Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text("what word?".to_owned())],
            phase: None,
        })
    );
}

#[tokio::test]
async fn store_false_is_not_persisted_across_a_reconnect() {
    let upstream = MockUpstream::default();
    let dir = TempDir::new().expect("tempdir");
    let url = spawn(state_with_store(upstream, &dir)).await;

    let mut first_socket = connect(&url).await;
    send(
        &mut first_socket,
        json!({"type": "response.create", "store": false, "input": "remember copper"}),
    )
    .await;
    let (_, first) = read_turn(&mut first_socket).await;
    assert_eq!(first["response"]["store"], false);
    let response_id = first["response"]["id"].as_str().expect("id").to_owned();
    drop(first_socket);

    let mut socket = connect(&url).await;
    send(
        &mut socket,
        json!({
            "type": "response.create",
            "previous_response_id": response_id,
            "input": "continue",
        }),
    )
    .await;
    let (_, missed) = read_turn(&mut socket).await;
    assert_eq!(missed["type"], "error");
    assert_eq!(missed["error"]["code"], "previous_response_not_found");
}

#[tokio::test]
async fn store_true_without_a_backend_is_rejected() {
    let upstream = MockUpstream::default();
    let url = spawn(AppState::new(Arc::new(upstream), None)).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "store": true, "input": "hello"}),
    )
    .await;
    let (_, error) = read_turn(&mut socket).await;

    assert_eq!(error["type"], "error");
    assert_eq!(error["status"], 400);
    assert_eq!(error["error"]["code"], "invalid_request");
    assert_eq!(error["error"]["param"], "store");
}

fn two_upstream_state() -> (AppState, MockUpstream, MockUpstream) {
    let alpha = MockUpstream::named("gpt-alpha");
    let beta = MockUpstream::named("gpt-beta");
    let upstreams: BTreeMap<String, Arc<dyn Upstream>> = BTreeMap::from([
        (
            "alpha".to_owned(),
            Arc::new(alpha.clone()) as Arc<dyn Upstream>,
        ),
        (
            "beta".to_owned(),
            Arc::new(beta.clone()) as Arc<dyn Upstream>,
        ),
    ]);
    let state = AppState::with_upstreams(
        upstreams,
        Some(("alpha".to_owned(), "gpt-alpha".to_owned())),
        None,
    );
    (state, alpha, beta)
}

#[tokio::test]
async fn websocket_routes_a_qualified_model_and_qualifies_the_response() {
    let (state, alpha, beta) = two_upstream_state();
    let url = spawn(state).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "model": "beta/gpt-beta", "input": "hello"}),
    )
    .await;
    let (_, terminal) = read_turn(&mut socket).await;

    assert_eq!(terminal["type"], "response.completed");
    assert_eq!(terminal["response"]["model"], "beta/gpt-beta");
    let provenance: Value = serde_json::from_str(
        terminal["response"]["metadata"]["respondi"]
            .as_str()
            .expect("provenance string"),
    )
    .expect("provenance json");
    assert_eq!(provenance["requested_model"], "beta/gpt-beta");
    assert_eq!(provenance["served_model"], "gpt-beta");
    assert_eq!(provenance["upstream"], "beta");

    assert!(alpha.requests().is_empty());
    let requests = beta.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].model.as_deref(), Some("gpt-beta"));
}

#[tokio::test]
async fn websocket_routes_an_unprefixed_model_to_the_default_upstream() {
    let (state, alpha, beta) = two_upstream_state();
    let url = spawn(state).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({"type": "response.create", "model": "bare-model", "input": "hello"}),
    )
    .await;
    let (_, terminal) = read_turn(&mut socket).await;

    assert_eq!(terminal["response"]["model"], "alpha/bare-model");
    assert!(beta.requests().is_empty());
    let requests = alpha.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].model.as_deref(), Some("bare-model"));
}

#[tokio::test]
async fn websocket_continuation_keeps_the_parent_upstream_until_a_prefix_overrides_it() {
    let (state, alpha, beta) = two_upstream_state();
    let url = spawn(state).await;
    let mut socket = connect(&url).await;

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "model": "beta/gpt-beta",
            "store": false,
            "input": "remember cobalt"
        }),
    )
    .await;
    let (_, first) = read_turn(&mut socket).await;
    let parent = first["response"]["id"].as_str().expect("id").to_owned();

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "store": false,
            "previous_response_id": parent.clone(),
            "input": "what word?"
        }),
    )
    .await;
    let (_, second) = read_turn(&mut socket).await;

    assert_eq!(second["type"], "response.completed");
    assert_eq!(second["response"]["model"], "beta/gpt-beta");
    assert!(alpha.requests().is_empty());
    let beta_requests = beta.requests();
    assert_eq!(beta_requests.len(), 2);
    assert_eq!(beta_requests[1].model.as_deref(), Some("gpt-beta"));

    send(
        &mut socket,
        json!({
            "type": "response.create",
            "model": "alpha/gpt-alpha",
            "store": false,
            "previous_response_id": parent,
            "input": "switch providers"
        }),
    )
    .await;
    let (_, third) = read_turn(&mut socket).await;

    assert_eq!(third["type"], "response.completed");
    assert_eq!(third["response"]["model"], "alpha/gpt-alpha");
    assert_eq!(beta.requests().len(), 2);
    let alpha_requests = alpha.requests();
    assert_eq!(alpha_requests.len(), 1);
    assert_eq!(alpha_requests[0].model.as_deref(), Some("gpt-alpha"));
}
