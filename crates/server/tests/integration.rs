//! End-to-end HTTP tests against a mock upstream.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use respondi_server::config::{Config, Server, StoreConfig, Upstream};
use respondi_server::{AppState, app};
use respondi_store::{Store, StoreError, StoredTurn};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn post(app: axum::Router, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");

    let response = app.oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = serde_json::from_slice(&bytes).expect("json");
    (status, value)
}

async fn get(app: axum::Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = serde_json::from_slice(&bytes).expect("json");
    (status, value)
}

async fn send_json(app: axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request");
    let response = app.oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = serde_json::from_slice(&bytes).expect("json");
    (status, value)
}

fn state(base_url: String) -> AppState {
    let config = Config {
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                base_url,
                api_key: Some("test-key".to_owned()),
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    AppState::from_config(&config).expect("state")
}

#[tokio::test]
async fn returns_a_schema_valid_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-test",
            "choices": [{
                "message": {"role": "assistant", "content": "Hello from upstream"},
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 5,
                "completion_tokens": 3,
                "total_tokens": 8,
                "prompt_tokens_details": {"cached_tokens": 1},
                "completion_tokens_details": {"reasoning_tokens": 0}
            }
        })))
        .mount(&server)
        .await;

    let (status, body) = post(
        app(state(server.uri())),
        json!({
            "model": "gpt-test",
            "input": [{"type": "message", "role": "user", "content": "Say hello"}],
            "max_output_tokens": 64
        }),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["object"], "response");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["model"], "gpt-test");
    assert!(body["id"].as_str().unwrap().starts_with("resp_"));
    assert!(body["created_at"].is_i64());
    assert!(body["completed_at"].is_i64());
    assert_eq!(body["output"][0]["type"], "message");
    assert_eq!(body["output"][0]["role"], "assistant");
    assert_eq!(body["output"][0]["status"], "completed");
    assert_eq!(body["output"][0]["content"][0]["type"], "output_text");
    assert_eq!(
        body["output"][0]["content"][0]["text"],
        "Hello from upstream"
    );
    assert_eq!(body["usage"]["input_tokens"], 5);
    assert_eq!(body["usage"]["output_tokens"], 3);
    assert_eq!(body["usage"]["total_tokens"], 8);
}

#[tokio::test]
async fn replays_raw_traces_and_drops_foreign_reasoning() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-test",
            "choices": [{
                "message": {"role": "assistant", "content": "ok"},
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let (status, _) = post(
        app(state(server.uri())),
        json!({
            "model": "gpt-test",
            "input": [
                {"type": "message", "role": "user", "content": "first"},
                {"type": "reasoning", "summary": [], "content": [
                    {"type": "reasoning_text", "text": "raw trace"}
                ]},
                {
                    "type": "reasoning",
                    "summary": [{"type": "summary_text", "text": "thinking"}],
                    "encrypted_content": "sig_1",
                    "format": "google-gemini-v1"
                },
                {"type": "message", "role": "assistant", "content": [
                    {"type": "output_text", "text": "answer"}
                ]},
                {"type": "message", "role": "user", "content": "second"}
            ]
        }),
    )
    .await;

    assert_eq!(status, StatusCode::OK);

    // A raw-trace endpoint replays only `content`. The Gemini blob and the
    // summary must never reach a provider that did not mint them.
    let requests = server.received_requests().await.expect("upstream requests");
    let body: Value = serde_json::from_slice(&requests[0].body).expect("upstream body");
    let assistant = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["reasoning_content"], "raw trace");
    assert!(assistant.get("reasoning_details").is_none());
}

#[tokio::test]
async fn streams_sse_events_from_the_upstream() {
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hello\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}}\n\n",
        "data: [DONE]\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;

    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "model": "gpt-test",
                "input": "hello",
                "stream": true,
            })
            .to_string(),
        ))
        .expect("request");

    let response = app(state(server.uri()))
        .oneshot(request)
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );

    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");

    for event in [
        "response.created",
        "response.in_progress",
        "response.output_item.added",
        "response.content_part.added",
        "response.output_text.delta",
        "response.output_text.done",
        "response.content_part.done",
        "response.output_item.done",
        "response.completed",
    ] {
        assert!(
            text.contains(&format!("event: {event}\n")),
            "missing {event} in {text}"
        );
    }
    assert!(text.contains("\"text\":\"Hello there\""));
    assert!(text.contains("\"status\":\"completed\""));
}

#[tokio::test]
async fn maps_upstream_errors_to_the_error_envelope() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "message": "bad model",
                "code": "model_not_found",
                "param": "model"
            }
        })))
        .mount(&server)
        .await;

    let (status, body) = post(
        app(state(server.uri())),
        json!({"model": "missing", "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_eq!(body["error"]["param"], "model");
    assert_eq!(body["error"]["message"], "bad model");
}

#[tokio::test]
async fn rejects_unsupported_input_before_calling_upstream() {
    let server = MockServer::start().await;

    let (status, body) = post(
        app(state(server.uri())),
        json!({
            "input": [{
                "type": "message",
                "role": "user",
                "content": [{
                    "type": "input_file",
                    "filename": "a.pdf",
                    "file_data": "data"
                }]
            }]
        }),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
}

fn state_for(base_url: String, kind: &str) -> AppState {
    let config = Config {
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                kind: kind.to_owned(),
                base_url,
                api_key: Some("test-key".to_owned()),
                // These round-trip tests exercise the opt-in OpenRouter-style
                // behavior; the default is raw-only.
                reasoning_format: (kind == "openai-responses").then(|| "infer".to_owned()),
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    AppState::from_config(&config).expect("state")
}

#[tokio::test]
async fn round_trips_anthropic_thinking_signatures() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "model": "claude-test",
            "content": [
                {"type": "thinking", "thinking": "plan", "signature": "sig_1"},
                {"type": "text", "text": "answer"}
            ],
            "stop_reason": "end_turn"
        })))
        .mount(&server)
        .await;

    let (status, body) = post(
        app(state_for(server.uri(), "anthropic-messages")),
        json!({"model": "claude-test", "input": "hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["output"][0]["type"], "reasoning");
    assert_eq!(body["output"][0]["format"], "anthropic-claude-v1");
    assert_eq!(body["output"][0]["encrypted_content"], "sig_1");

    // Feed the stored turn back as the next request's input.
    let (status, _) = post(
        app(state_for(server.uri(), "anthropic-messages")),
        json!({"model": "claude-test", "input": body["output"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let requests = server.received_requests().await.expect("upstream requests");
    let replayed: Value = serde_json::from_slice(&requests[1].body).expect("upstream body");
    let assistant = replayed["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["content"][0]["type"], "thinking");
    assert_eq!(assistant["content"][0]["thinking"], "plan");
    assert_eq!(assistant["content"][0]["signature"], "sig_1");
}

fn state_with_store(base_url: String, dir: &TempDir) -> AppState {
    let config = Config {
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                base_url,
                api_key: Some("test-key".to_owned()),
                ..Default::default()
            },
        )]),
        store: StoreConfig {
            backend: "redb".to_owned(),
            path: dir.path().join("respondi.db").display().to_string(),
            retention: Duration::ZERO,
            max_bytes: 1 << 20,
        },
        ..Default::default()
    };
    AppState::from_config(&config).expect("state")
}

fn chat_response(text: &str) -> Value {
    chat_response_for("gpt-test", text)
}

fn chat_response_for(model: &str, text: &str) -> Value {
    json!({
        "id": "chatcmpl_1",
        "model": model,
        "choices": [{
            "message": {"role": "assistant", "content": text},
            "finish_reason": "stop"
        }]
    })
}

fn two_upstream_config(alpha: String, beta: String) -> Config {
    Config {
        server: Server {
            default_model: "alpha/gpt-alpha".to_owned(),
            ..Server::default()
        },
        upstreams: BTreeMap::from([
            (
                "alpha".to_owned(),
                Upstream {
                    base_url: alpha,
                    api_key: Some("alpha-key".to_owned()),
                    ..Upstream::default()
                },
            ),
            (
                "beta".to_owned(),
                Upstream {
                    base_url: beta,
                    api_key: Some("beta-key".to_owned()),
                    ..Upstream::default()
                },
            ),
        ]),
        ..Config::default()
    }
}

async fn mount_chat(server: &MockServer, model: &str) {
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(chat_response_for(model, "routed response")),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn stores_and_continues_a_turn() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(chat_response("Hello from upstream")),
        )
        .mount(&server)
        .await;
    let dir = TempDir::new().expect("tempdir");
    let state = state_with_store(server.uri(), &dir);

    let (status, first) = post(
        app(state.clone()),
        json!({"model": "gpt-test", "store": true, "input": "remember cobalt"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["store"], true);
    let response_id = first["id"].as_str().expect("id").to_owned();

    let (status, second) = post(
        app(state),
        json!({
            "model": "gpt-test",
            "previous_response_id": response_id,
            "input": "what word?",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["store"], false);

    let requests = server.received_requests().await.expect("upstream requests");
    assert_eq!(requests.len(), 2);
    let continued: Value = serde_json::from_slice(&requests[1].body).expect("upstream body");
    let messages = continued["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "remember cobalt");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"], "Hello from upstream");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"], "what word?");
}

#[tokio::test]
async fn omitted_store_does_not_persist() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chat_response("ok")))
        .mount(&server)
        .await;
    let dir = TempDir::new().expect("tempdir");
    let state = state_with_store(server.uri(), &dir);

    let (status, first) = post(
        app(state.clone()),
        json!({"model": "gpt-test", "input": "hello"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["store"], false);
    let response_id = first["id"].as_str().expect("id").to_owned();

    let (status, body) = post(
        app(state),
        json!({
            "model": "gpt-test",
            "previous_response_id": response_id,
            "input": "continue",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "previous_response_not_found");
}

#[tokio::test]
async fn store_true_without_a_backend_is_invalid() {
    let server = MockServer::start().await;
    let (status, body) = post(
        app(state(server.uri())),
        json!({"model": "gpt-test", "store": true, "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_eq!(body["error"]["param"], "store");
}

#[tokio::test]
async fn streaming_persists_the_terminal_turn() {
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hello\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let dir = TempDir::new().expect("tempdir");
    let state = state_with_store(server.uri(), &dir);

    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"model": "gpt-test", "store": true, "input": "hello", "stream": true})
                .to_string(),
        ))
        .expect("request");
    let response = app(state.clone()).oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");

    let terminal = text
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .find(|event| event["type"] == "response.completed")
        .expect("terminal event");
    assert_eq!(terminal["response"]["store"], true);
    let response_id = terminal["response"]["id"].as_str().expect("id").to_owned();

    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chat_response("ok")))
        .mount(&server)
        .await;

    let (status, body) = post(
        app(state),
        json!({
            "model": "gpt-test",
            "previous_response_id": response_id,
            "input": "continue",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
}

struct FailingStore;

#[async_trait]
impl Store for FailingStore {
    async fn get(&self, _id: &str) -> Result<Option<StoredTurn>, StoreError> {
        Ok(None)
    }

    async fn put(&self, _turn: StoredTurn) -> Result<(), StoreError> {
        Err(StoreError::Backend("disk full".to_owned()))
    }

    async fn prune(&self) -> Result<(), StoreError> {
        Ok(())
    }
}

#[tokio::test]
async fn persistence_failure_keeps_the_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chat_response("ok")))
        .mount(&server)
        .await;
    let state = state(server.uri()).with_store(std::sync::Arc::new(FailingStore));

    let (status, body) = post(
        app(state),
        json!({"model": "gpt-test", "store": true, "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "completed");
    assert_eq!(body["store"], false);
}

#[tokio::test]
async fn continuation_does_not_carry_instructions_or_tools() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chat_response("ok")))
        .mount(&server)
        .await;
    let dir = TempDir::new().expect("tempdir");
    let state = state_with_store(server.uri(), &dir);

    let (status, first) = post(
        app(state.clone()),
        json!({
            "model": "gpt-test",
            "store": true,
            "instructions": "first instructions",
            "input": "hello",
            "tools": [{
                "type": "function",
                "name": "get_weather",
                "description": "Weather lookup",
                "parameters": {"type": "object"}
            }]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let response_id = first["id"].as_str().expect("id").to_owned();

    let (status, second) = post(
        app(state),
        json!({
            "model": "gpt-test",
            "previous_response_id": response_id.clone(),
            "input": "again",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["previous_response_id"], response_id);

    let requests = server.received_requests().await.expect("upstream requests");
    let body: Value = serde_json::from_slice(&requests[1].body).expect("upstream body");
    let encoded = body.to_string();
    assert!(!encoded.contains("first instructions"));
    assert!(!encoded.contains("get_weather"));
}

#[tokio::test]
async fn round_trips_openai_responses_reasoning() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/responses"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "resp_1",
            "model": "gpt-test",
            "status": "completed",
            "output": [
                {
                    "type": "reasoning",
                    "id": "rs_1",
                    "summary": [{"type": "summary_text", "text": "plan"}],
                    "encrypted_content": "sig_1"
                },
                {
                    "type": "message",
                    "id": "msg_1",
                    "status": "completed",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": "answer", "annotations": []}]
                }
            ],
            "usage": {"input_tokens": 5, "output_tokens": 3, "total_tokens": 8}
        })))
        .mount(&server)
        .await;

    let (status, body) = post(
        app(state_for(server.uri(), "openai-responses")),
        json!({"model": "gpt-test", "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["output"][0]["type"], "reasoning");
    assert_eq!(body["output"][0]["format"], "openai-responses-v1");
    assert_eq!(body["output"][0]["encrypted_content"], "sig_1");
    assert_eq!(body["output"][1]["content"][0]["text"], "answer");

    let (status, _) = post(
        app(state_for(server.uri(), "openai-responses")),
        json!({"model": "gpt-test", "input": body["output"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let requests = server.received_requests().await.expect("upstream requests");
    let replayed: Value = serde_json::from_slice(&requests[1].body).expect("upstream body");
    assert_eq!(replayed["store"], false);
    assert!(replayed.get("previous_response_id").is_none());
    let input = replayed["input"].as_array().expect("input");
    let reasoning = input
        .iter()
        .find(|item| item["type"] == "reasoning")
        .expect("replayed reasoning");
    assert_eq!(reasoning["id"], "rs_1");
    // The summary is a display view, never replayed; the blob is, because the
    // dialect and model match.
    assert!(reasoning.get("summary").is_none());
    assert_eq!(reasoning["encrypted_content"], "sig_1");
}

#[tokio::test]
async fn streams_openai_responses_events() {
    let server = MockServer::start().await;
    let body = concat!(
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"msg_1\",\"status\":\"in_progress\",\"role\":\"assistant\",\"content\":[]}}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"msg_1\",\"content_index\":0,\"delta\":\"Hello\"}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"msg_1\",\"content_index\":0,\"delta\":\" there\"}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-test\",\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2,\"total_tokens\":5}}}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;

    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"model": "gpt-test", "input": "hello", "stream": true}).to_string(),
        ))
        .expect("request");

    let response = app(state_for(server.uri(), "openai-responses"))
        .oneshot(request)
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");
    for event in [
        "response.created",
        "response.in_progress",
        "response.output_item.added",
        "response.output_text.delta",
        "response.output_text.done",
        "response.output_item.done",
        "response.completed",
    ] {
        assert!(
            text.contains(&format!("event: {event}\n")),
            "missing {event} in {text}"
        );
    }
    assert!(text.contains("\"text\":\"Hello there\""));
}

#[tokio::test]
async fn streams_openai_responses_reasoning_with_its_upstream_id() {
    let server = MockServer::start().await;
    let body = concat!(
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\",\"summary\":[]}}\n\n",
        "event: response.reasoning_summary_text.delta\n",
        "data: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"item_id\":\"rs_1\",\"summary_index\":0,\"delta\":\"plan\"}\n\n",
        "event: response.output_item.done\n",
        "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\",\"format\":\"bedrock-openai-responses-v1\",\"summary\":[{\"type\":\"summary_text\",\"text\":\"plan\"}],\"encrypted_content\":\"sig_1\"}}\n\n",
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"message\",\"id\":\"msg_1\",\"status\":\"in_progress\",\"role\":\"assistant\",\"content\":[]}}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"item_id\":\"msg_1\",\"content_index\":0,\"delta\":\"answer\"}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-test\",\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2,\"total_tokens\":5}}}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;

    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"model": "gpt-test", "input": "hello", "stream": true}).to_string(),
        ))
        .expect("request");

    let response = app(state_for(server.uri(), "openai-responses"))
        .oneshot(request)
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8");

    // OpenAI binds encrypted reasoning to the id it minted, so the gateway
    // must not replace it with a generated one in the streamed output.
    assert!(
        text.contains("\"type\":\"reasoning\",\"id\":\"rs_1\""),
        "reasoning id was not preserved in {text}"
    );
    assert!(text.contains("\"encrypted_content\":\"sig_1\""));
    // The dialect arrives only on `output_item.done`, and the item carries the
    // model that minted it so a later replay can gate on both.
    assert!(
        text.contains("\"format\":\"bedrock-openai-responses-v1\""),
        "reasoning format was not preserved in {text}"
    );
    assert!(
        text.contains("\"model\":\"gpt-test\""),
        "reasoning model provenance was not stamped in {text}"
    );
}

#[tokio::test]
async fn routes_a_qualified_model_to_the_named_upstream() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    mount_chat(&alpha, "gpt-alpha").await;
    mount_chat(&beta, "gpt-beta").await;
    let state =
        AppState::from_config(&two_upstream_config(alpha.uri(), beta.uri())).expect("state");

    let (status, body) = post(
        app(state),
        json!({"model": "beta/gpt-beta", "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["model"], "beta/gpt-beta");
    let provenance: Value = serde_json::from_str(
        body["metadata"]["respondi"]
            .as_str()
            .expect("provenance string"),
    )
    .expect("provenance json");
    assert_eq!(provenance["requested_model"], "beta/gpt-beta");
    assert_eq!(provenance["served_model"], "gpt-beta");
    assert_eq!(provenance["upstream"], "beta");

    let alpha_requests = alpha.received_requests().await.expect("alpha requests");
    assert!(alpha_requests.is_empty());
    let beta_requests = beta.received_requests().await.expect("beta requests");
    assert_eq!(beta_requests.len(), 1);
    let upstream_body: Value = serde_json::from_slice(&beta_requests[0].body).expect("body");
    assert_eq!(upstream_body["model"], "gpt-beta");
}

#[tokio::test]
async fn routes_an_unprefixed_model_to_the_default_upstream() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    mount_chat(&alpha, "bare-model").await;
    mount_chat(&beta, "gpt-beta").await;
    let state =
        AppState::from_config(&two_upstream_config(alpha.uri(), beta.uri())).expect("state");

    let (status, body) = post(app(state), json!({"model": "bare-model", "input": "hello"})).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["model"], "alpha/bare-model");
    assert!(
        beta.received_requests()
            .await
            .expect("beta requests")
            .is_empty()
    );
    let alpha_requests = alpha.received_requests().await.expect("alpha requests");
    let upstream_body: Value = serde_json::from_slice(&alpha_requests[0].body).expect("body");
    assert_eq!(upstream_body["model"], "bare-model");
}

#[tokio::test]
async fn keeps_a_namespaced_model_id_intact_after_the_upstream_prefix() {
    let server = MockServer::start().await;
    let other = MockServer::start().await;
    mount_chat(&server, "anthropic/claude-sonnet").await;
    mount_chat(&other, "other-model").await;
    let config = Config {
        server: Server {
            default_model: "openrouter/anthropic/claude-sonnet".to_owned(),
            ..Server::default()
        },
        upstreams: BTreeMap::from([
            (
                "openrouter".to_owned(),
                Upstream {
                    base_url: server.uri(),
                    ..Upstream::default()
                },
            ),
            (
                "other".to_owned(),
                Upstream {
                    base_url: other.uri(),
                    ..Upstream::default()
                },
            ),
        ]),
        ..Config::default()
    };
    let state = AppState::from_config(&config).expect("state");

    let (status, body) = post(
        app(state),
        json!({"model": "openrouter/anthropic/claude-sonnet", "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["model"], "openrouter/anthropic/claude-sonnet");
    let requests = server.received_requests().await.expect("requests");
    let upstream_body: Value = serde_json::from_slice(&requests[0].body).expect("body");
    assert_eq!(upstream_body["model"], "anthropic/claude-sonnet");
    assert!(
        other
            .received_requests()
            .await
            .expect("other requests")
            .is_empty()
    );
}

#[tokio::test]
async fn continuation_stays_on_the_parent_upstream() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    mount_chat(&alpha, "gpt-alpha").await;
    mount_chat(&beta, "gpt-beta").await;
    let dir = TempDir::new().expect("tempdir");
    let mut config = two_upstream_config(alpha.uri(), beta.uri());
    config.store = StoreConfig {
        backend: "redb".to_owned(),
        path: dir.path().join("respondi.db").display().to_string(),
        retention: Duration::ZERO,
        max_bytes: 1 << 20,
    };
    let state = AppState::from_config(&config).expect("state");

    let (status, first) = post(
        app(state.clone()),
        json!({"model": "beta/gpt-beta", "store": true, "input": "remember cobalt"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let parent = first["id"].as_str().expect("id").to_owned();

    let (status, second) = post(
        app(state),
        json!({"previous_response_id": parent, "input": "what word?"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["model"], "beta/gpt-beta");
    assert!(
        alpha.received_requests().await.expect("alpha").is_empty(),
        "the continuation must not move to the default upstream"
    );
    let beta_requests = beta.received_requests().await.expect("beta requests");
    assert_eq!(beta_requests.len(), 2);
    let continued: Value = serde_json::from_slice(&beta_requests[1].body).expect("body");
    assert_eq!(continued["model"], "gpt-beta");
    let messages = continued["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["content"], "remember cobalt");
    assert_eq!(messages[2]["content"], "what word?");
}

#[tokio::test]
async fn an_explicit_prefix_overrides_the_parent_upstream_on_continuation() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    mount_chat(&alpha, "gpt-alpha").await;
    mount_chat(&beta, "gpt-beta").await;
    let dir = TempDir::new().expect("tempdir");
    let mut config = two_upstream_config(alpha.uri(), beta.uri());
    config.store = StoreConfig {
        backend: "redb".to_owned(),
        path: dir.path().join("respondi.db").display().to_string(),
        retention: Duration::ZERO,
        max_bytes: 1 << 20,
    };
    let state = AppState::from_config(&config).expect("state");

    let (status, first) = post(
        app(state.clone()),
        json!({"model": "beta/gpt-beta", "store": true, "input": "remember cobalt"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let parent = first["id"].as_str().expect("id").to_owned();

    let (status, second) = post(
        app(state),
        json!({
            "model": "alpha/gpt-alpha",
            "previous_response_id": parent,
            "input": "switch providers",
        }),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["model"], "alpha/gpt-alpha");
    assert_eq!(
        beta.received_requests().await.expect("beta requests").len(),
        1
    );
    let alpha_requests = alpha.received_requests().await.expect("alpha requests");
    assert_eq!(alpha_requests.len(), 1);
    let switched: Value = serde_json::from_slice(&alpha_requests[0].body).expect("body");
    assert_eq!(switched["model"], "gpt-alpha");
}

#[tokio::test]
async fn prefers_the_longest_upstream_prefix() {
    let short = MockServer::start().await;
    let long = MockServer::start().await;
    mount_chat(&short, "short-model").await;
    mount_chat(&long, "anthropic/claude-sonnet").await;
    let config = Config {
        server: Server {
            default_model: "open/short-model".to_owned(),
            ..Server::default()
        },
        upstreams: BTreeMap::from([
            (
                "open".to_owned(),
                Upstream {
                    base_url: short.uri(),
                    ..Upstream::default()
                },
            ),
            (
                "openrouter".to_owned(),
                Upstream {
                    base_url: long.uri(),
                    ..Upstream::default()
                },
            ),
        ]),
        ..Config::default()
    };
    let state = AppState::from_config(&config).expect("state");

    let (status, body) = post(
        app(state),
        json!({"model": "openrouter/anthropic/claude-sonnet", "input": "hello"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["model"], "openrouter/anthropic/claude-sonnet");
    assert!(
        short
            .received_requests()
            .await
            .expect("short requests")
            .is_empty()
    );
    let requests = long.received_requests().await.expect("long requests");
    assert_eq!(requests.len(), 1);
    let upstream_body: Value = serde_json::from_slice(&requests[0].body).expect("body");
    assert_eq!(upstream_body["model"], "anthropic/claude-sonnet");
}

fn image_request(image_url: String, store: Option<bool>) -> Value {
    let mut body = json!({
        "model": "gpt-test",
        "input": [{
            "type": "message",
            "role": "user",
            "content": [{"type": "input_image", "image_url": image_url}]
        }]
    });
    if let Some(store) = store {
        body["store"] = json!(store);
    }
    body
}

#[tokio::test]
async fn rejects_large_inline_media_when_storing() {
    let server = MockServer::start().await;
    let dir = TempDir::new().expect("tempdir");
    let state = state_with_store(server.uri(), &dir);
    let data = format!("data:image/png;base64,{}", "A".repeat(20_000));

    let (status, body) = post(app(state), image_request(data, Some(true))).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
    assert_eq!(body["error"]["param"], "input");
}

#[tokio::test]
async fn allows_inline_media_without_storing() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chat_response("ok")))
        .mount(&server)
        .await;
    let data = format!("data:image/png;base64,{}", "A".repeat(20_000));

    let (status, body) = post(app(state(server.uri())), image_request(data, None)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "completed");
}

#[tokio::test]
async fn rejects_private_media_urls() {
    let server = MockServer::start().await;

    let (status, body) = post(
        app(state(server.uri())),
        image_request("http://127.0.0.1/a.png".to_owned(), None),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
}

#[tokio::test]
async fn rejects_too_many_media_parts() {
    let server = MockServer::start().await;
    let parts = (0..17)
        .map(|index| {
            json!({
                "type": "input_image",
                "image_url": format!("https://example.test/{index}.png")
            })
        })
        .collect::<Vec<_>>();
    let body = json!({
        "model": "gpt-test",
        "input": [{"type": "message", "role": "user", "content": parts}]
    });

    let (status, body) = post(app(state(server.uri())), body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "invalid_request");
}

#[tokio::test]
async fn streaming_logs_the_terminal_response() {
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hello\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let dir = TempDir::new().expect("tempdir");
    let config = Config {
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                base_url: server.uri(),
                ..Default::default()
            },
        )]),
        request_log: respondi_server::config::RequestLogConfig {
            enabled: true,
            request_body: true,
            response_body: true,
            path: dir.path().join("requests.db").display().to_string(),
            retention: Duration::ZERO,
            cleanup_interval: Duration::ZERO,
            max_bytes: 1 << 20,
            max_body_bytes: 0,
        },
        ..Default::default()
    };
    let app = app(AppState::from_config(&config).expect("state"));

    let request = Request::builder()
        .method("POST")
        .uri("/v1/responses")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"model": "gpt-test", "input": "hello", "stream": true}).to_string(),
        ))
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    assert!(String::from_utf8_lossy(&bytes).contains("response.completed"));

    let id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let (_, body) = get(app.clone(), "/ui/api/requests?limit=10").await;
            if let Some(id) = body["requests"][0]["id"].as_str() {
                return id.to_owned();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("request log record");

    let (status, detail) = get(app, &format!("/ui/api/requests/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["request"]["stream"], true);
    assert_eq!(detail["log"]["request_body"]["input"], "hello");
    assert_eq!(
        detail["log"]["response_body"]["output"][0]["content"][0]["text"],
        "Hello there"
    );
}

#[tokio::test]
async fn persists_bodies_and_previews_transforms() {
    use respondi_core::{Transform, TransformConfig};
    use respondi_server::config::RequestLogConfig;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-test",
            "choices": [{
                "message": {"role": "assistant", "content": "logged"},
                "finish_reason": "stop"
            }],
            "usage": {"prompt_tokens": 2, "completion_tokens": 1, "total_tokens": 3}
        })))
        .mount(&server)
        .await;

    let dir = TempDir::new().expect("tempdir");
    let config = Config {
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                base_url: server.uri(),
                api_key: Some("test-key".to_owned()),
                request_transforms: TransformConfig {
                    headers: BTreeMap::from([
                        ("X-Custom".to_owned(), "visible".to_owned()),
                        ("X-Secret".to_owned(), "env:HOME".to_owned()),
                    ]),
                    request_transforms: vec![Transform {
                        id: "add-marker".to_owned(),
                        script: Some(r#".x_marker = true"#.to_owned()),
                        path: None,
                    }],
                    ..TransformConfig::default()
                },
                ..Default::default()
            },
        )]),
        request_log: RequestLogConfig {
            enabled: true,
            request_body: true,
            response_body: true,
            path: dir.path().join("requests.db").display().to_string(),
            retention: Duration::ZERO,
            cleanup_interval: Duration::ZERO,
            max_bytes: 1 << 20,
            max_body_bytes: 0,
        },
        ..Default::default()
    };
    let app = app(AppState::from_config(&config).expect("state"));

    let (status, _) = post(app.clone(), json!({"model": "gpt-test", "input": "hello"})).await;
    assert_eq!(status, StatusCode::OK);

    let id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let (_, body) = get(app.clone(), "/ui/api/requests?limit=10").await;
            if let Some(id) = body["requests"][0]["id"].as_str() {
                return id.to_owned();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("request log record");

    let (status, detail) = get(app.clone(), &format!("/ui/api/requests/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["request"]["id"], id);
    assert_eq!(detail["log"]["request_body"]["input"], "hello");
    assert_eq!(
        detail["log"]["upstream_request_before"]["x_marker"],
        Value::Null
    );
    assert_eq!(detail["log"]["upstream_request"]["x_marker"], true);
    assert_eq!(detail["log"]["transforms"][0]["id"], "add-marker");
    assert_eq!(detail["log"]["headers"][0]["name"], "X-Custom");
    assert_eq!(detail["log"]["headers"][0]["value"], "visible");
    assert_eq!(detail["log"]["headers"][1]["name"], "X-Secret");
    assert_eq!(detail["log"]["headers"][1]["value"], Value::Null);
    assert_eq!(detail["log"]["headers"][1]["secret"], true);
    assert_eq!(detail["log"]["headers"][1]["source"], "env:HOME");
    assert_eq!(
        detail["log"]["response_body"]["output"][0]["content"][0]["text"],
        "logged"
    );

    let (status, preview) = send_json(
        app.clone(),
        &format!("/ui/api/requests/{id}/preview"),
        json!({"transforms": []}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["body"]["x_marker"], Value::Null);

    let (status, preview) = send_json(
        app,
        &format!("/ui/api/requests/{id}/preview"),
        json!({"transforms": ["add-marker"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["body"]["x_marker"], true);
}

#[tokio::test]
async fn request_logging_is_off_by_default() {
    let server = MockServer::start().await;
    let state = state(server.uri());
    assert!(state.request_log().is_none());
    assert!(!state.logs_request_body());
    assert!(!state.logs_response_body());
}
