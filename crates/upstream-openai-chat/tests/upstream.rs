use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use respondi_core::{ModelTransforms, Transform, TransformConfig, Upstream, UpstreamError};
use respondi_ir::{
    Event, Finish, Item, Message, Part, ReasoningEffort, Request, Role, TextFormat, Tool, ToolCall,
    ToolChoice, ToolMode, ToolOutput,
};
use respondi_upstream_openai_chat::{
    Config, OpenAiChat, request, response,
    stream::{ChatStreamDecoder, SseParser},
};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn base_request() -> Request {
    Request {
        model: Some("gpt-test".to_owned()),
        previous_response_id: None,
        instructions: Some("be brief".to_owned()),
        input: Vec::new(),
        include: Vec::new(),
        tools: Vec::new(),
        tool_choice: None,
        parallel_tool_calls: true,
        temperature: None,
        top_p: None,
        presence_penalty: None,
        frequency_penalty: None,
        max_output_tokens: None,
        max_tool_calls: None,
        top_logprobs: None,
        text_format: None,
        reasoning_effort: None,
        stream: false,
        background: false,
        store: true,
        metadata: Default::default(),
        safety_identifier: None,
        prompt_cache_key: None,
    }
}

#[test]
fn encodes_a_full_chat_request() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![
                    Part::Text("hello".to_owned()),
                    Part::Image {
                        url: "https://example.test/a.png".to_owned(),
                        detail: Some("high".to_owned()),
                    },
                ],
                phase: None,
            }),
            Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("calling".to_owned())],
                phase: Some(respondi_ir::Phase::Commentary),
            }),
            Item::ToolCall(ToolCall {
                id: Some("fc_1".to_owned()),
                call_id: "call_1".to_owned(),
                name: "lookup".to_owned(),
                arguments: "{\"q\":\"x\"}".to_owned(),
            }),
            Item::ToolOutput(ToolOutput {
                call_id: "call_1".to_owned(),
                parts: vec![Part::Text("result".to_owned())],
            }),
        ],
        tools: vec![Tool {
            name: "lookup".to_owned(),
            description: Some("Look something up".to_owned()),
            parameters: Some(json!({"type": "object"})),
            strict: Some(true),
        }],
        tool_choice: Some(ToolChoice::Function("lookup".to_owned())),
        temperature: Some(0.5),
        top_p: Some(0.9),
        presence_penalty: Some(0.1),
        frequency_penalty: Some(0.2),
        max_output_tokens: Some(128),
        text_format: Some(TextFormat::JsonSchema {
            name: "answer".to_owned(),
            description: Some("An answer".to_owned()),
            schema: Some(json!({"type": "object"})),
            strict: true,
        }),
        reasoning_effort: Some(ReasoningEffort::Medium),
        ..base_request()
    };

    let encoded = request::encode(&request, "gpt-test").expect("encode");

    assert_eq!(encoded["model"], "gpt-test");
    assert_eq!(encoded["stream"], false);
    assert_eq!(encoded["max_completion_tokens"], 128);
    assert_eq!(encoded["reasoning_effort"], "medium");
    assert_eq!(encoded["tool_choice"]["function"]["name"], "lookup");
    assert_eq!(encoded["tools"][0]["function"]["strict"], true);
    assert_eq!(encoded["response_format"]["type"], "json_schema");

    let messages = encoded["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "be brief");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"][0]["type"], "text");
    assert_eq!(messages[1]["content"][1]["type"], "image_url");
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["content"], "calling");
    assert_eq!(messages[2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "call_1");
    assert_eq!(messages[3]["content"], "result");
}

#[test]
fn replays_raw_reasoning_traces_only() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("hello".to_owned())],
                phase: None,
            }),
            Item::Reasoning(respondi_ir::Reasoning {
                id: None,
                content: vec!["first".to_owned(), "second".to_owned()],
                // A summary is a display view, never replayed upstream.
                summary: vec!["summary".to_owned()],
                ..Default::default()
            }),
            Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("hi".to_owned())],
                phase: None,
            }),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gpt-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");
    let assistant = messages
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["reasoning_content"], "first\n\nsecond");
    assert!(assistant.get("reasoning_details").is_none());
}

#[test]
fn drops_encrypted_reasoning_minted_by_another_dialect() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("hello".to_owned())],
                phase: None,
            }),
            Item::Reasoning(respondi_ir::Reasoning {
                summary: vec!["thinking".to_owned()],
                encrypted_content: Some("sig_1".to_owned()),
                format: Some("anthropic-claude-v1".to_owned()),
                ..Default::default()
            }),
            Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("hi".to_owned())],
                phase: None,
            }),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gpt-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");
    for message in messages {
        assert!(
            message.get("reasoning_content").is_none(),
            "no reasoning may be replayed from another dialect: {message}"
        );
    }
}

#[test]
fn drops_a_display_only_reasoning_summary() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("hello".to_owned())],
                phase: None,
            }),
            Item::Reasoning(respondi_ir::Reasoning {
                summary: vec!["display summary".to_owned()],
                ..Default::default()
            }),
            Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("hi".to_owned())],
                phase: None,
            }),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gpt-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");
    for message in messages {
        assert!(
            message.get("reasoning_content").is_none(),
            "a summary is display-only and must not be replayed: {message}"
        );
    }
}

#[test]
fn replays_reasoning_content_before_a_tool_call() {
    let request = Request {
        input: vec![
            Item::Reasoning(respondi_ir::Reasoning {
                id: None,
                content: vec!["thinking".to_owned()],
                summary: Vec::new(),
                encrypted_content: None,
                format: None,
                model: None,
            }),
            Item::ToolCall(ToolCall {
                id: None,
                call_id: "call_1".to_owned(),
                name: "lookup".to_owned(),
                arguments: "{}".to_owned(),
            }),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gpt-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");
    let assistant = messages
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["reasoning_content"], "thinking");
    assert_eq!(assistant["tool_calls"][0]["id"], "call_1");
}

#[test]
fn caps_output_with_max_completion_tokens() {
    let mut request = base_request();
    request.max_output_tokens = Some(64);

    let encoded = request::encode(&request, "gpt-test").expect("encode");
    assert_eq!(encoded["max_completion_tokens"], 64);
    assert!(encoded.get("max_tokens").is_none());
}

#[test]
fn encodes_streaming_requests_with_usage() {
    let mut request = base_request();
    request.stream = true;

    let encoded = request::encode(&request, "gpt-test").expect("encode");

    assert_eq!(encoded["stream"], true);
    assert_eq!(encoded["stream_options"]["include_usage"], true);
}

#[test]
fn forwards_prompt_cache_key() {
    let mut request = base_request();
    request.prompt_cache_key = Some("conv_123".to_owned());

    let encoded = request::encode(&request, "gpt-test").expect("encode");

    assert_eq!(encoded["prompt_cache_key"], "conv_123");
}

#[test]
fn omits_prompt_cache_key_when_absent() {
    let encoded = request::encode(&base_request(), "gpt-test").expect("encode");

    assert!(encoded.get("prompt_cache_key").is_none());
}

#[test]
fn rejects_unsupported_request_features() {
    let mut request = base_request();
    request.previous_response_id = Some("resp_1".to_owned());
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::Unsupported(_))
    ));

    let mut request = base_request();
    request.background = true;
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::Unsupported(_))
    ));

    let mut request = base_request();
    request.tool_choice = Some(ToolChoice::Allowed {
        tools: vec!["lookup".to_owned()],
        mode: ToolMode::Auto,
    });
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::Unsupported(_))
    ));

    let mut request = base_request();
    request.input = vec![Item::Message(Message {
        role: Role::User,
        parts: vec![Part::File {
            filename: Some("a.pdf".to_owned()),
            file_data: Some("data".to_owned()),
            file_url: None,
        }],
        phase: None,
    })];
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::Unsupported(_))
    ));
}

#[test]
fn decodes_text_tool_calls_usage_and_finish() {
    let payload = json!({
        "id": "chatcmpl_1",
        "model": "gpt-4o",
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "hello",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "lookup", "arguments": "{\"q\":\"x\"}"}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {
            "prompt_tokens": 10,
            "completion_tokens": 4,
            "total_tokens": 14,
            "prompt_tokens_details": {"cached_tokens": 3},
            "completion_tokens_details": {"reasoning_tokens": 2}
        }
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "fallback").expect("decode");

    assert_eq!(decoded.id.as_deref(), Some("chatcmpl_1"));
    assert_eq!(decoded.model, "gpt-4o");
    assert_eq!(decoded.finish, Finish::ToolCalls);
    assert_eq!(decoded.items.len(), 2);
    assert!(matches!(&decoded.items[0], Item::Message(message) if message.role == Role::Assistant));
    assert!(matches!(
        &decoded.items[1],
        Item::ToolCall(call) if call.call_id == "call_1" && call.name == "lookup"
    ));
    let usage = decoded.usage.expect("usage");
    assert_eq!(usage.input_tokens, 10);
    assert_eq!(usage.output_tokens, 4);
    assert_eq!(usage.total_tokens, 14);
    assert_eq!(usage.cached_tokens, 3);
    assert_eq!(usage.reasoning_tokens, 2);
}

#[test]
fn decodes_reasoning_content_from_nim_style_responses() {
    let payload = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "Hello there friend.",
                "reasoning_content": "Thinking Process: pick three words."
            },
            "finish_reason": "stop"
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
    match &decoded.items[0] {
        Item::Reasoning(reasoning) => {
            assert_eq!(
                reasoning.content,
                vec!["Thinking Process: pick three words."]
            );
        }
        other => panic!("expected reasoning item, got {other:?}"),
    }
    assert!(matches!(&decoded.items[1], Item::Message(_)));
}

#[test]
fn reasoning_content_takes_precedence_over_the_openrouter_alias() {
    let payload = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "four",
                "reasoning_content": "de facto",
                "reasoning": "openrouter"
            },
            "finish_reason": "stop"
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
    match &decoded.items[0] {
        Item::Reasoning(reasoning) => assert_eq!(reasoning.content, vec!["de facto"]),
        other => panic!("expected reasoning item, got {other:?}"),
    }
}

#[test]
fn decodes_openrouter_reasoning_field() {
    let payload = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "four",
                "reasoning": "The user asked for the number."
            },
            "finish_reason": "stop"
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
    assert_eq!(decoded.items.len(), 2);
    match &decoded.items[0] {
        Item::Reasoning(reasoning) => {
            assert_eq!(reasoning.content, vec!["The user asked for the number."]);
            assert!(reasoning.summary.is_empty());
        }
        other => panic!("expected reasoning item, got {other:?}"),
    }
    assert!(matches!(&decoded.items[1], Item::Message(_)));
}

/// Only OpenRouter sends `reasoning_details`, and it also sends the plain
/// `reasoning` string. A text-only adapter reads the string and ignores the
/// array, so no reasoning item comes from details alone.
#[test]
fn ignores_reasoning_details_without_a_string_trace() {
    let payload = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "four",
                "reasoning": null,
                "reasoning_details": [
                    {"type": "reasoning.text", "text": "First step."},
                    {"type": "reasoning.summary", "summary": "short summary"}
                ]
            },
            "finish_reason": "stop"
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
    assert!(
        decoded
            .items
            .iter()
            .all(|item| !matches!(item, Item::Reasoning(_))),
        "reasoning_details alone must not produce a reasoning item"
    );
}

#[test]
fn maps_finish_reasons() {
    for (reason, expected) in [
        ("stop", Finish::Stop),
        ("length", Finish::Length),
        ("content_filter", Finish::ContentFilter),
        ("tool_calls", Finish::ToolCalls),
    ] {
        let payload = json!({
            "choices": [{"message": {"content": "x"}, "finish_reason": reason}]
        });
        let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
        assert_eq!(decoded.finish, expected);
    }
}

#[test]
fn decodes_error_envelopes() {
    let error = response::decode_error(
        400,
        br#"{"error":{"message":"bad request","code":"invalid","param":"model"}}"#,
    );
    match error {
        UpstreamError::Status {
            status,
            code,
            message,
            param,
        } => {
            assert_eq!(status, 400);
            assert_eq!(code.as_deref(), Some("invalid"));
            assert_eq!(message, "bad request");
            assert_eq!(param.as_deref(), Some("model"));
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn sse_parser_handles_partial_chunks_and_multiline_data() {
    let mut parser = SseParser::new();
    parser.feed(b"data: {\"a\":");
    parser.feed(b"1}\n\ndata: second");
    assert_eq!(parser.pop().as_deref(), Some("{\"a\":1}"));
    assert_eq!(parser.pop(), None);

    parser.feed(b"\n\n");
    assert_eq!(parser.pop().as_deref(), Some("second"));
}

#[test]
fn stream_decoder_emits_text_usage_and_finish() {
    let mut decoder = ChatStreamDecoder::new();
    let first = decoder
        .on_data(
            r#"{"choices":[{"delta":{"role":"assistant","content":"Hel"},"finish_reason":null}]}"#,
        )
        .expect("chunk");
    assert_eq!(first, vec![Event::TextDelta("Hel".to_owned())]);

    let second = decoder
        .on_data(r#"{"choices":[{"delta":{"content":"lo"},"finish_reason":"stop"}]}"#)
        .expect("chunk");
    assert_eq!(second, vec![Event::TextDelta("lo".to_owned())]);

    decoder
        .on_data(
            r#"{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}}"#,
        )
        .expect("usage");

    let final_events = decoder.finalize();
    assert!(matches!(
        final_events[0],
        Event::Usage(respondi_ir::Usage {
            input_tokens: 3,
            output_tokens: 2,
            total_tokens: 5,
            ..
        })
    ));
    assert_eq!(final_events[1], Event::Finish(Finish::Stop));
}

#[test]
fn stream_decoder_emits_tool_call_lifecycle() {
    let mut decoder = ChatStreamDecoder::new();
    decoder
        .on_data(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"lookup","arguments":""}}]},"finish_reason":null}]}"#,
        )
        .expect("start");
    decoder
        .on_data(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"q\":"}}]},"finish_reason":null}]}"#,
        )
        .expect("delta");
    decoder
        .on_data(
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"x\"}"}}]},"finish_reason":"tool_calls"}]}"#,
        )
        .expect("delta");

    let events = decoder.finalize();
    assert_eq!(
        events[0],
        Event::ToolCallEnd {
            index: 0,
            call_id: "call_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{\"q\":\"x\"}".to_owned(),
        }
    );
    assert_eq!(events[1], Event::Finish(Finish::ToolCalls));
}

#[test]
fn stream_decoder_prefers_reasoning_content() {
    let mut decoder = ChatStreamDecoder::new();
    let events = decoder
        .on_data(
            r#"{"choices":[{"delta":{"reasoning_content":"de facto","reasoning":"openrouter"},"finish_reason":null}]}"#,
        )
        .expect("chunk");

    assert_eq!(events, vec![Event::ReasoningDelta("de facto".to_owned())]);
}

#[test]
fn stream_decoder_reads_the_openrouter_reasoning_alias() {
    let mut decoder = ChatStreamDecoder::new();
    let events = decoder
        .on_data(r#"{"choices":[{"delta":{"reasoning":"thought"},"finish_reason":null}]}"#)
        .expect("chunk");

    assert_eq!(events, vec![Event::ReasoningDelta("thought".to_owned())]);
}

#[test]
fn stream_decoder_ignores_reasoning_details() {
    let mut decoder = ChatStreamDecoder::new();
    let events = decoder
        .on_data(
            r#"{"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","text":"x"}]},"finish_reason":null}]}"#,
        )
        .expect("chunk");

    assert!(events.is_empty());
}

#[test]
fn stream_decoder_reports_error_chunks() {
    let mut decoder = ChatStreamDecoder::new();
    let error = decoder
        .on_data(r#"{"error":{"message":"boom","code":"server_error"}}"#)
        .expect_err("error");

    assert!(matches!(
        error,
        UpstreamError::Status {
            code: Some(ref code),
            ..
        } if code == "server_error"
    ));
}

fn client(base_url: String, timeout: Duration) -> OpenAiChat {
    client_with(base_url, timeout, 0)
}

fn client_with(base_url: String, timeout: Duration, retry_attempts: u32) -> OpenAiChat {
    OpenAiChat::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "gpt-default".to_owned(),
        timeout,
        connect_timeout: Duration::from_secs(2),
        retry_attempts,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig::default(),
    })
    .expect("client")
}

fn client_with_transforms(base_url: String, request_transforms: TransformConfig) -> OpenAiChat {
    OpenAiChat::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "gpt-default".to_owned(),
        timeout: Duration::from_secs(5),
        connect_timeout: Duration::from_secs(2),
        retry_attempts: 0,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms,
    })
    .expect("client")
}

#[tokio::test]
async fn completes_against_a_mock_upstream() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-upstream",
            "choices": [{
                "message": {"role": "assistant", "content": "hello"},
                "finish_reason": "stop"
            }],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3}
        })))
        .mount(&server)
        .await;

    let client = client(server.uri(), Duration::from_secs(5));
    let response = client.complete(base_request()).await.expect("completion");

    assert_eq!(response.model, "gpt-upstream");
    assert_eq!(response.finish, Finish::Stop);
    assert!(
        matches!(&response.items[0], Item::Message(message) if message.role == Role::Assistant)
    );
}

#[tokio::test]
async fn applies_request_transforms_to_the_upstream_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(body_partial_json(json!({"reasoning_effort": "max"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-upstream",
            "choices": [{
                "message": {"role": "assistant", "content": "hello"},
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let mut request = base_request();
    request.reasoning_effort = Some(ReasoningEffort::XHigh);

    let transforms = TransformConfig {
        headers: Default::default(),
        request_transforms: vec![Transform {
            id: "effort".to_owned(),
            script: Some(
                r#"if .reasoning_effort == "xhigh" then .reasoning_effort = "max" else . end"#
                    .to_owned(),
            ),
            path: None,
        }],
        models: Default::default(),
    };

    let response = client_with_transforms(server.uri(), transforms)
        .complete(request)
        .await
        .expect("completion");
    assert_eq!(response.model, "gpt-upstream");
}

#[tokio::test]
async fn sends_provider_and_model_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("x-provider", "provider"))
        .and(header("x-model", "model"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_1",
            "model": "gpt-upstream",
            "choices": [{
                "message": {"role": "assistant", "content": "hello"},
                "finish_reason": "stop"
            }]
        })))
        .mount(&server)
        .await;

    let transforms = TransformConfig {
        headers: BTreeMap::from([("X-Provider".to_owned(), "provider".to_owned())]),
        request_transforms: Vec::new(),
        models: BTreeMap::from([(
            "gpt-test".to_owned(),
            ModelTransforms {
                headers: BTreeMap::from([("X-Model".to_owned(), "model".to_owned())]),
                request_transforms: Vec::new(),
            },
        )]),
    };

    client_with_transforms(server.uri(), transforms)
        .complete(base_request())
        .await
        .expect("completion");
}

#[tokio::test]
async fn sends_headers_on_streaming_requests() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("accept", "text/event-stream"))
        .and(header("x-provider", "yes"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("data: [DONE]\n\n"),
        )
        .mount(&server)
        .await;

    let transforms = TransformConfig {
        headers: BTreeMap::from([("X-Provider".to_owned(), "yes".to_owned())]),
        ..TransformConfig::default()
    };
    let mut request = base_request();
    request.stream = true;
    let mut stream = client_with_transforms(server.uri(), transforms)
        .stream(request)
        .await
        .expect("stream");
    while let Some(event) = stream.next().await {
        event.expect("event");
    }
}

#[tokio::test]
async fn streams_events_from_a_mock_upstream() {
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hel\"},\"finish_reason\":null}]}\n\n",
        "data: {\"id\":\"chatcmpl_1\",\"model\":\"gpt-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\n",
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

    let mut request = base_request();
    request.stream = true;
    let mut stream = client(server.uri(), Duration::from_secs(5))
        .stream(request)
        .await
        .expect("stream");
    let mut events = Vec::new();
    while let Some(event) = stream.next().await {
        events.push(event.expect("event"));
    }

    assert_eq!(
        events,
        vec![
            Event::Start,
            Event::TextDelta("Hel".to_owned()),
            Event::TextDelta("lo".to_owned()),
            Event::Usage(respondi_ir::Usage {
                input_tokens: 3,
                output_tokens: 2,
                total_tokens: 5,
                cached_tokens: 0,
                reasoning_tokens: 0,
            }),
            Event::Finish(Finish::Stop),
        ]
    );
}

#[tokio::test]
async fn retries_transient_upstream_failures() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {"message": "temporary"}
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl_retry",
            "model": "gpt-test",
            "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}]
        })))
        .mount(&server)
        .await;

    let response = client_with(server.uri(), Duration::from_secs(5), 1)
        .complete(base_request())
        .await
        .expect("completion");

    assert_eq!(response.finish, Finish::Stop);
}

#[tokio::test]
async fn does_not_retry_client_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"message": "bad request"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let error = client_with(server.uri(), Duration::from_secs(5), 2)
        .complete(base_request())
        .await
        .expect_err("error");

    assert!(matches!(error, UpstreamError::Status { status: 400, .. }));
}

#[test]
fn sse_parser_never_panics_on_arbitrary_bytes() {
    for seed in 0..512u64 {
        let bytes = arbitrary(seed, (seed as usize * 7) % 300);
        let mut parser = SseParser::new();
        for chunk in bytes.chunks(7) {
            parser.feed(chunk);
            while parser.pop().is_some() {}
        }
        parser.finish();
        while parser.pop().is_some() {}
    }
}

#[test]
fn stream_decoder_never_panics_on_arbitrary_payloads() {
    for seed in 0..512u64 {
        let bytes = arbitrary(seed, (seed as usize * 5) % 200);
        let payload = String::from_utf8_lossy(&bytes);
        let mut decoder = ChatStreamDecoder::new();
        let _ = decoder.on_data(&payload);
        let _ = decoder.finalize();
    }
}

fn arbitrary(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state & 0xff) as u8
        })
        .collect()
}

#[test]
fn translates_error_bodies_without_leaking_html() {
    let error = response::decode_error(502, b"<html>internal stack trace</html>");

    match error {
        UpstreamError::Status {
            status, message, ..
        } => {
            assert_eq!(status, 502);
            assert_eq!(message, "upstream returned status 502");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[tokio::test]
async fn maps_upstream_4xx_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"message": "bad request", "code": "invalid", "param": "model"}
        })))
        .mount(&server)
        .await;

    let error = client(server.uri(), Duration::from_secs(5))
        .complete(base_request())
        .await
        .expect_err("error");

    assert!(matches!(error, UpstreamError::Status { status: 400, .. }));
}

#[tokio::test]
async fn maps_upstream_5xx_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {"message": "boom", "code": "server_error"}
        })))
        .mount(&server)
        .await;

    let error = client(server.uri(), Duration::from_secs(5))
        .complete(base_request())
        .await
        .expect_err("error");

    assert!(matches!(error, UpstreamError::Status { status: 500, .. }));
}

#[tokio::test]
async fn maps_timeouts() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(300))
                .set_body_json(json!({
                    "choices": [{"message": {"content": "late"}, "finish_reason": "stop"}]
                })),
        )
        .mount(&server)
        .await;

    let error = client(server.uri(), Duration::from_millis(50))
        .complete(base_request())
        .await
        .expect_err("timeout");

    assert!(matches!(error, UpstreamError::Timeout));
}
