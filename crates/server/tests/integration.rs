//! End-to-end HTTP tests against a mock upstream.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use respondi_server::config::{Config, Upstream};
use respondi_server::{AppState, app};
use serde_json::{Value, json};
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

fn state(base_url: String) -> AppState {
    let config = Config {
        upstream: Upstream {
            base_url,
            api_key: Some("test-key".to_owned()),
            ..Default::default()
        },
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
        upstream: Upstream {
            kind: kind.to_owned(),
            base_url,
            api_key: Some("test-key".to_owned()),
            ..Default::default()
        },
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
