//! A deterministic OpenAI-compatible upstream for compliance runs.
//!
//! It answers with plain text, or with a `get_weather` tool call when the
//! request declares tools, and supports both JSON and streaming responses on
//! the Chat Completions and Responses surfaces.

use std::convert::Infallible;

use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::{Stream, stream};
use serde_json::{Value, json};

const TEXT: &str = "Hello from the mock upstream.";
const TOOL_NAME: &str = "get_weather";
const TOOL_ARGUMENTS: &str = r#"{"location":"San Francisco, CA"}"#;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind = std::env::var("MOCK_UPSTREAM_BIND").unwrap_or_else(|_| "127.0.0.1:9099".to_owned());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    eprintln!("respondi-mock-upstream listening on {bind}");
    axum::serve(listener, app()).await?;
    Ok(())
}

fn app() -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/v1/responses", post(responses))
}

async fn healthz() -> &'static str {
    "ok"
}

async fn chat_completions(Json(body): Json<Value>) -> Response {
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("mock-model")
        .to_owned();
    let wants_tools = body
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty());
    let streaming = body.get("stream").and_then(Value::as_bool).unwrap_or(false);

    if streaming {
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from_stream(stream_frames(&model, wants_tools)))
            .expect("valid streaming response")
    } else {
        Json(completion(&model, wants_tools)).into_response()
    }
}

fn completion(model: &str, wants_tools: bool) -> Value {
    let (message, finish_reason) = if wants_tools {
        (
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_mock",
                    "type": "function",
                    "function": {
                        "name": TOOL_NAME,
                        "arguments": TOOL_ARGUMENTS,
                    }
                }]
            }),
            "tool_calls",
        )
    } else {
        (json!({"role": "assistant", "content": TEXT}), "stop")
    };

    json!({
        "id": "chatcmpl_mock",
        "object": "chat.completion",
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": finish_reason,
        }],
        "usage": {
            "prompt_tokens": 12,
            "completion_tokens": 6,
            "total_tokens": 18,
            "prompt_tokens_details": {"cached_tokens": 0},
            "completion_tokens_details": {"reasoning_tokens": 0},
        }
    })
}

fn stream_frames(
    model: &str,
    wants_tools: bool,
) -> impl Stream<Item = Result<Bytes, Infallible>> + use<> {
    let mut frames = Vec::new();

    frames.push(chunk(model, json!({"role": "assistant"}), None));
    if wants_tools {
        frames.push(chunk(
            model,
            json!({
                "tool_calls": [{
                    "index": 0,
                    "id": "call_mock",
                    "type": "function",
                    "function": {
                        "name": TOOL_NAME,
                        "arguments": TOOL_ARGUMENTS,
                    }
                }]
            }),
            Some("tool_calls"),
        ));
    } else {
        for word in TEXT.split_inclusive(' ') {
            frames.push(chunk(model, json!({"content": word}), None));
        }
        frames.push(chunk(model, json!({}), Some("stop")));
    }

    frames.push(format!(
        "data: {}\n\n",
        json!({
            "id": "chatcmpl_mock",
            "object": "chat.completion.chunk",
            "model": model,
            "choices": [],
            "usage": {
                "prompt_tokens": 12,
                "completion_tokens": 6,
                "total_tokens": 18,
                "prompt_tokens_details": {"cached_tokens": 0},
                "completion_tokens_details": {"reasoning_tokens": 0},
            }
        })
    ));
    frames.push("data: [DONE]\n\n".to_owned());

    stream::iter(frames.into_iter().map(|frame| Ok(Bytes::from(frame))))
}

fn chunk(model: &str, delta: Value, finish_reason: Option<&str>) -> String {
    format!(
        "data: {}\n\n",
        json!({
            "id": "chatcmpl_mock",
            "object": "chat.completion.chunk",
            "model": model,
            "choices": [{
                "index": 0,
                "delta": delta,
                "finish_reason": finish_reason,
            }],
        })
    )
}

async fn responses(Json(body): Json<Value>) -> Response {
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("mock-model")
        .to_owned();
    let wants_tools = body
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty());
    let streaming = body.get("stream").and_then(Value::as_bool).unwrap_or(false);

    if streaming {
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from_stream(responses_stream_frames(
                &model,
                wants_tools,
            )))
            .expect("valid streaming response")
    } else {
        Json(responses_resource(&model, wants_tools, "completed")).into_response()
    }
}

fn responses_resource(model: &str, wants_tools: bool, status: &str) -> Value {
    let output = if wants_tools {
        json!([{
            "type": "function_call",
            "id": "fc_mock",
            "call_id": "call_mock",
            "name": TOOL_NAME,
            "arguments": TOOL_ARGUMENTS,
            "status": "completed",
        }])
    } else {
        json!([{
            "type": "message",
            "id": "msg_mock",
            "status": "completed",
            "role": "assistant",
            "content": [{
                "type": "output_text",
                "text": TEXT,
                "annotations": [],
            }],
        }])
    };

    json!({
        "id": "resp_mock",
        "object": "response",
        "created_at": 0,
        "status": status,
        "model": model,
        "output": output,
        "usage": {
            "input_tokens": 12,
            "input_tokens_details": {"cached_tokens": 0},
            "output_tokens": 6,
            "output_tokens_details": {"reasoning_tokens": 0},
            "total_tokens": 18,
        }
    })
}

fn responses_stream_frames(
    model: &str,
    wants_tools: bool,
) -> impl Stream<Item = Result<Bytes, Infallible>> + use<> {
    let mut frames = Vec::new();
    let mut sequence = 0;
    let mut push = |event: &str, value: Value| {
        frames.push(response_frame(event, value));
    };

    push(
        "response.created",
        json!({
            "type": "response.created",
            "sequence_number": sequence,
            "response": responses_resource(model, false, "in_progress"),
        }),
    );
    sequence += 1;
    push(
        "response.in_progress",
        json!({
            "type": "response.in_progress",
            "sequence_number": sequence,
            "response": responses_resource(model, false, "in_progress"),
        }),
    );
    sequence += 1;

    if wants_tools {
        push(
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "sequence_number": sequence,
                "output_index": 0,
                "item": {
                    "type": "function_call",
                    "id": "fc_mock",
                    "call_id": "call_mock",
                    "name": TOOL_NAME,
                    "arguments": "",
                    "status": "in_progress",
                },
            }),
        );
        sequence += 1;
        push(
            "response.function_call_arguments.delta",
            json!({
                "type": "response.function_call_arguments.delta",
                "sequence_number": sequence,
                "item_id": "fc_mock",
                "output_index": 0,
                "delta": TOOL_ARGUMENTS,
            }),
        );
        sequence += 1;
        push(
            "response.function_call_arguments.done",
            json!({
                "type": "response.function_call_arguments.done",
                "sequence_number": sequence,
                "item_id": "fc_mock",
                "output_index": 0,
                "arguments": TOOL_ARGUMENTS,
            }),
        );
        sequence += 1;
        push(
            "response.output_item.done",
            json!({
                "type": "response.output_item.done",
                "sequence_number": sequence,
                "output_index": 0,
                "item": {
                    "type": "function_call",
                    "id": "fc_mock",
                    "call_id": "call_mock",
                    "name": TOOL_NAME,
                    "arguments": TOOL_ARGUMENTS,
                    "status": "completed",
                },
            }),
        );
    } else {
        push(
            "response.output_item.added",
            json!({
                "type": "response.output_item.added",
                "sequence_number": sequence,
                "output_index": 0,
                "item": {
                    "type": "message",
                    "id": "msg_mock",
                    "status": "in_progress",
                    "role": "assistant",
                    "content": [],
                },
            }),
        );
        sequence += 1;
        push(
            "response.content_part.added",
            json!({
                "type": "response.content_part.added",
                "sequence_number": sequence,
                "item_id": "msg_mock",
                "output_index": 0,
                "content_index": 0,
                "part": {"type": "output_text", "text": "", "annotations": []},
            }),
        );
        sequence += 1;
        for word in TEXT.split_inclusive(' ') {
            push(
                "response.output_text.delta",
                json!({
                    "type": "response.output_text.delta",
                    "sequence_number": sequence,
                    "item_id": "msg_mock",
                    "output_index": 0,
                    "content_index": 0,
                    "delta": word,
                }),
            );
            sequence += 1;
        }
        push(
            "response.output_text.done",
            json!({
                "type": "response.output_text.done",
                "sequence_number": sequence,
                "item_id": "msg_mock",
                "output_index": 0,
                "content_index": 0,
                "text": TEXT,
            }),
        );
        sequence += 1;
        push(
            "response.content_part.done",
            json!({
                "type": "response.content_part.done",
                "sequence_number": sequence,
                "item_id": "msg_mock",
                "output_index": 0,
                "content_index": 0,
                "part": {"type": "output_text", "text": TEXT, "annotations": []},
            }),
        );
        sequence += 1;
        push(
            "response.output_item.done",
            json!({
                "type": "response.output_item.done",
                "sequence_number": sequence,
                "output_index": 0,
                "item": {
                    "type": "message",
                    "id": "msg_mock",
                    "status": "completed",
                    "role": "assistant",
                    "content": [{
                        "type": "output_text",
                        "text": TEXT,
                        "annotations": [],
                    }],
                },
            }),
        );
    }
    sequence += 1;

    push(
        "response.completed",
        json!({
            "type": "response.completed",
            "sequence_number": sequence,
            "response": responses_resource(model, wants_tools, "completed"),
        }),
    );

    stream::iter(frames.into_iter().map(|frame| Ok(Bytes::from(frame))))
}

fn response_frame(event: &str, value: Value) -> String {
    format!("event: {event}\ndata: {value}\n\n")
}
