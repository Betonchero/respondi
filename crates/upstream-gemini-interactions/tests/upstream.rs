use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use respondi_core::{Transform, TransformConfig, Upstream, UpstreamError};
use respondi_ir::{
    Event, Finish, Item, Message, Part, Reasoning, ReasoningEffort, Request, Role, TextFormat,
    Tool, ToolCall, ToolChoice, ToolMode, ToolOutput, Usage,
};
use respondi_upstream_gemini_interactions::{
    Config, GeminiInteractions, request, response,
    stream::{InteractionStreamDecoder, SseParser},
};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn base_request() -> Request {
    Request {
        model: Some("gemini-test".to_owned()),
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
fn encodes_a_full_interaction_request() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![
                    Part::Text("hello".to_owned()),
                    Part::Image {
                        url: "https://example.test/a.png".to_owned(),
                        detail: None,
                    },
                ],
                phase: None,
            }),
            Item::Reasoning(Reasoning {
                id: None,
                content: Vec::new(),
                summary: vec!["thinking".to_owned()],
                encrypted_content: Some("sig_1".to_owned()),
                format: Some(respondi_upstream_gemini_interactions::REASONING_FORMAT.to_owned()),
                model: None,
            }),
            Item::ToolCall(ToolCall {
                id: None,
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

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert_eq!(encoded["model"], "gemini-test");
    assert_eq!(encoded["stream"], false);
    assert_eq!(encoded["store"], false);
    assert_eq!(encoded["system_instruction"], "be brief");
    assert_eq!(encoded["tools"][0]["type"], "function");
    assert!(
        encoded["generation_config"].get("temperature").is_none(),
        "temperature is not part of the Interactions generation_config"
    );
    assert!(
        encoded["generation_config"].get("top_p").is_none(),
        "top_p is not part of the Interactions generation_config"
    );
    assert_eq!(encoded["generation_config"]["max_output_tokens"], 128);
    assert_eq!(encoded["generation_config"]["thinking_level"], "medium");
    assert_eq!(encoded["generation_config"]["thinking_summaries"], "auto");
    assert_eq!(
        encoded["generation_config"]["tool_choice"]["allowed_tools"]["tools"][0],
        "lookup"
    );
    assert_eq!(encoded["response_format"]["mime_type"], "application/json");

    let steps = encoded["input"].as_array().expect("steps");
    assert_eq!(steps[0]["type"], "user_input");
    assert_eq!(steps[0]["content"][1]["type"], "image");
    assert_eq!(steps[0]["content"][1]["uri"], "https://example.test/a.png");
    assert_eq!(steps[1]["type"], "thought");
    assert_eq!(steps[1]["signature"], "sig_1");
    assert_eq!(steps[1]["summary"][0]["text"], "thinking");
    assert_eq!(steps[2]["type"], "function_call");
    assert_eq!(steps[2]["id"], "call_1");
    assert_eq!(steps[2]["arguments"]["q"], "x");
    assert_eq!(steps[3]["type"], "function_result");
    assert_eq!(steps[3]["call_id"], "call_1");
    assert_eq!(steps[3]["name"], "lookup");
    assert_eq!(steps[3]["result"][0]["text"], "result");
}

#[test]
fn does_not_forward_prompt_cache_key() {
    let mut request = base_request();
    request.prompt_cache_key = Some("conv_123".to_owned());

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert!(encoded.get("prompt_cache_key").is_none());
}

#[test]
fn forwards_only_label_compatible_metadata_as_labels() {
    let request = Request {
        metadata: [
            ("env".to_owned(), "prod".to_owned()),
            ("trace-id".to_owned(), "abc_123-xyz".to_owned()),
            ("Bad Key".to_owned(), "x".to_owned()),
            ("team".to_owned(), "Payments".to_owned()),
            ("too_long".to_owned(), "a".repeat(64)),
        ]
        .into(),
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert_eq!(encoded["labels"]["env"], "prod");
    assert_eq!(encoded["labels"]["trace-id"], "abc_123-xyz");
    assert!(encoded["labels"].get("Bad Key").is_none());
    assert!(encoded["labels"].get("team").is_none());
    assert!(encoded["labels"].get("too_long").is_none());
}

#[test]
fn omits_labels_when_no_metadata_is_compatible() {
    let request = Request {
        metadata: [("Bad Key".to_owned(), "x".to_owned())].into(),
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert!(encoded.get("labels").is_none());
}

#[test]
fn omits_function_calls_without_a_thought_signature() {
    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("weather?".to_owned())],
                phase: None,
            }),
            Item::ToolCall(ToolCall {
                id: None,
                call_id: "call_1".to_owned(),
                name: "lookup".to_owned(),
                arguments: "{}".to_owned(),
            }),
            Item::ToolOutput(ToolOutput {
                call_id: "call_1".to_owned(),
                parts: vec![Part::Text("sunny".to_owned())],
            }),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");
    let steps = encoded["input"].as_array().expect("steps");

    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["type"], "user_input");
    assert_eq!(steps[1]["type"], "function_result");
    assert_eq!(steps[1]["name"], "lookup");
}

#[test]
fn drops_reasoning_encrypted_for_another_dialect() {
    for format in [
        None,
        Some("anthropic-claude-v1"),
        Some("openai-responses-v1"),
    ] {
        let request = Request {
            input: vec![
                Item::Message(Message {
                    role: Role::User,
                    parts: vec![Part::Text("hello".to_owned())],
                    phase: None,
                }),
                Item::Reasoning(Reasoning {
                    summary: vec!["plan".to_owned()],
                    encrypted_content: Some("sig_1".to_owned()),
                    format: format.map(str::to_owned),
                    ..Default::default()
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

        let encoded = request::encode(&request, "gemini-test").expect("encode");
        let steps = encoded["input"].as_array().expect("steps");
        assert!(
            steps.iter().all(|step| step["type"] != "thought"),
            "format {format:?} must not replay a Gemini thought signature"
        );
        // Without a replayed signature the call cannot be reconstructed, so
        // only the tool flow remains (existing `thought_available` rule).
        assert!(steps.iter().all(|step| step["type"] != "function_call"));
    }
}

#[test]
fn honours_a_configured_reasoning_format_override() {
    let payload = json!({
        "id": "int_1",
        "model": "gemini-upstream",
        "status": "requires_action",
        "steps": [
            {"type": "thought", "signature": "sig_1", "summary": [{"type": "text", "text": "plan"}]},
            {"type": "function_call", "id": "call_1", "name": "lookup", "arguments": {"q": "x"}}
        ]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "fallback",
        "custom-gemini-v1",
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning");
    };
    assert_eq!(reasoning.format.as_deref(), Some("custom-gemini-v1"));

    let request = Request {
        input: vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("hello".to_owned())],
                phase: None,
            }),
            Item::Reasoning(reasoning.clone()),
            Item::ToolCall(ToolCall {
                id: None,
                call_id: "call_1".to_owned(),
                name: "lookup".to_owned(),
                arguments: "{\"q\":\"x\"}".to_owned(),
            }),
        ],
        ..base_request()
    };
    let encoded =
        request::encode_with(&request, "gemini-test", "custom-gemini-v1").expect("encode");
    let steps = encoded["input"].as_array().expect("steps");
    assert!(
        steps
            .iter()
            .any(|step| step["type"] == "thought" && step["signature"] == "sig_1"),
        "the override must authorize the thought signature: {steps:?}"
    );
}

#[test]
fn splits_data_urls_into_data_and_mime_type() {
    let request = Request {
        input: vec![Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Image {
                url: "data:image/png;base64,AAAA".to_owned(),
                detail: None,
            }],
            phase: None,
        })],
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");
    let image = &encoded["input"][0]["content"][0];

    assert_eq!(image["type"], "image");
    assert_eq!(image["mime_type"], "image/png");
    assert_eq!(image["data"], "AAAA");
    assert!(image.get("uri").is_none());
}

#[test]
fn rejects_unsupported_request_features() {
    let mut request = base_request();
    request.background = true;
    assert!(request::encode(&request, "gemini-test").is_err());

    let mut request = base_request();
    request.previous_response_id = Some("resp_1".to_owned());
    assert!(request::encode(&request, "gemini-test").is_err());
}

#[test]
fn encodes_streaming_and_tool_modes() {
    let request = Request {
        stream: true,
        tool_choice: Some(ToolChoice::Mode(ToolMode::Required)),
        reasoning_effort: Some(ReasoningEffort::XHigh),
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert_eq!(encoded["stream"], true);
    assert_eq!(encoded["generation_config"]["tool_choice"], "any");
    assert_eq!(encoded["generation_config"]["thinking_level"], "high");
}

fn message(role: Role, text: &str) -> Item {
    Item::Message(Message {
        role,
        parts: vec![Part::Text(text.to_owned())],
        phase: None,
    })
}

#[test]
fn keeps_leading_instructions_positional_as_system_input() {
    let request = Request {
        input: vec![
            message(Role::System, "system rules"),
            message(Role::Developer, "developer rules"),
            message(Role::User, "hello"),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert_eq!(encoded["system_instruction"], "be brief");
    let steps = encoded["input"].as_array().expect("steps");
    assert_eq!(steps.len(), 3);
    assert_eq!(steps[0]["type"], "system_input");
    assert_eq!(steps[0]["content"][0]["text"], "system rules");
    assert_eq!(steps[1]["type"], "system_input");
    assert_eq!(steps[1]["content"][0]["text"], "developer rules");
    assert_eq!(steps[2]["type"], "user_input");
    assert_eq!(steps[2]["content"][0]["text"], "hello");
}

#[test]
fn keeps_mid_conversation_instructions_positional() {
    let request = Request {
        instructions: None,
        input: vec![
            message(Role::User, "hello"),
            message(Role::Assistant, "hi"),
            message(Role::Developer, "answer in French"),
            message(Role::User, "how are you?"),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert!(encoded.get("system_instruction").is_none());
    let steps = encoded["input"].as_array().expect("steps");
    let kinds: Vec<_> = steps.iter().map(|step| &step["type"]).collect();
    assert_eq!(
        kinds,
        vec!["user_input", "model_output", "system_input", "user_input"]
    );
    assert_eq!(steps[2]["content"][0]["text"], "answer in French");
    assert_eq!(steps[3]["content"][0]["text"], "how are you?");
}

#[test]
fn mid_conversation_instructions_leave_the_system_prompt_unchanged() {
    let prefix = base_request();
    let prefix = Request {
        input: vec![
            message(Role::System, "system rules"),
            message(Role::User, "hello"),
        ],
        ..prefix
    };
    let extended = Request {
        input: vec![
            message(Role::System, "system rules"),
            message(Role::User, "hello"),
            message(Role::Assistant, "hi"),
            message(Role::Developer, "answer in French"),
            message(Role::User, "how are you?"),
        ],
        ..base_request()
    };

    let prefix = request::encode(&prefix, "gemini-test").expect("encode");
    let extended = request::encode(&extended, "gemini-test").expect("encode");

    assert_eq!(prefix["system_instruction"], "be brief");
    assert_eq!(extended["system_instruction"], prefix["system_instruction"]);
}

#[test]
fn skips_empty_instructions() {
    let request = Request {
        instructions: Some("   ".to_owned()),
        input: Vec::new(),
        ..base_request()
    };

    let encoded = request::encode(&request, "gemini-test").expect("encode");

    assert!(encoded.get("system_instruction").is_none());
}

#[test]
fn decodes_an_interaction_timeline() {
    let payload = json!({
        "id": "int_1",
        "model": "gemini-upstream",
        "status": "requires_action",
        "steps": [
            {"type": "thought", "signature": "sig_1", "summary": [{"type": "text", "text": "plan"}]},
            {"type": "model_output", "content": [{"type": "text", "text": "working"}]},
            {"type": "function_call", "id": "call_1", "name": "lookup", "arguments": {"q": "x"}}
        ],
        "usage": {
            "total_input_tokens": 10,
            "total_output_tokens": 5,
            "total_tokens": 15,
            "total_cached_tokens": 2,
            "total_thought_tokens": 3
        }
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "fallback").expect("decode");

    assert_eq!(decoded.id.as_deref(), Some("int_1"));
    assert_eq!(decoded.model, "gemini-upstream");
    assert_eq!(decoded.finish, Finish::ToolCalls);
    assert_eq!(
        decoded.usage,
        Some(Usage {
            input_tokens: 10,
            output_tokens: 5,
            total_tokens: 15,
            cached_tokens: 2,
            reasoning_tokens: 3,
        })
    );

    match &decoded.items[0] {
        Item::Reasoning(reasoning) => {
            assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
            assert_eq!(reasoning.summary, vec!["plan"]);
            assert_eq!(
                reasoning.format.as_deref(),
                Some(respondi_upstream_gemini_interactions::REASONING_FORMAT)
            );
        }
        other => panic!("expected reasoning, got {other:?}"),
    }
    assert!(
        matches!(&decoded.items[1], Item::Message(message) if message.parts == vec![Part::Text("working".to_owned())])
    );
    assert!(matches!(
        &decoded.items[2],
        Item::ToolCall(call) if call.call_id == "call_1" && call.arguments == "{\"q\":\"x\"}"
    ));
}

#[test]
fn decodes_completed_and_incomplete_statuses() {
    let completed = json!({"id": "int_1", "status": "completed", "steps": []});
    let decoded = response::decode(completed.to_string().as_bytes(), "model").expect("decode");
    assert_eq!(decoded.finish, Finish::Stop);

    let incomplete = json!({"id": "int_1", "status": "incomplete", "steps": []});
    let decoded = response::decode(incomplete.to_string().as_bytes(), "model").expect("decode");
    assert_eq!(decoded.finish, Finish::Length);
}

#[test]
fn decodes_error_envelopes() {
    let error = response::decode_error(
        400,
        br#"{"error":{"message":"bad request","code":"invalid_request"}}"#,
    );
    match error {
        UpstreamError::Status {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 400);
            assert_eq!(code.as_deref(), Some("invalid_request"));
            assert_eq!(message, "bad request");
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
    let mut decoder = InteractionStreamDecoder::new();
    decoder
        .on_data(r#"{"event_type":"step.start","index":1,"step":{"type":"model_output"}}"#)
        .expect("start");
    let events = decoder
        .on_data(r#"{"event_type":"step.delta","index":1,"delta":{"type":"text","text":"Hel"}}"#)
        .expect("delta");
    assert_eq!(events, vec![Event::TextDelta("Hel".to_owned())]);

    decoder
        .on_data(
            r#"{"event_type":"interaction.completed","interaction":{"status":"completed","usage":{"total_input_tokens":3,"total_output_tokens":2,"total_tokens":5,"total_cached_tokens":0,"total_thought_tokens":0}}}"#,
        )
        .expect("completion");

    let events = decoder.finalize();
    assert_eq!(
        events,
        vec![
            Event::Usage(Usage {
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

#[test]
fn stream_decoder_emits_reasoning_signature_and_summary() {
    let mut decoder = InteractionStreamDecoder::new();
    decoder
        .on_data(r#"{"event_type":"step.start","index":0,"step":{"type":"thought"}}"#)
        .expect("start");

    let events = decoder
        .on_data(
            r#"{"event_type":"step.delta","index":0,"delta":{"type":"thought_signature","signature":"sig_1"}}"#,
        )
        .expect("signature");
    assert_eq!(events, vec![Event::ReasoningSignature("sig_1".to_owned())]);

    let events = decoder
        .on_data(
            r#"{"event_type":"step.delta","index":0,"delta":{"type":"thought_summary","content":{"type":"text","text":"plan"}}}"#,
        )
        .expect("summary");
    assert_eq!(
        events,
        vec![Event::ReasoningSummaryDelta("plan".to_owned())]
    );
}

#[test]
fn stream_decoder_emits_tool_call_lifecycle() {
    let mut decoder = InteractionStreamDecoder::new();
    let events = decoder
        .on_data(
            r#"{"event_type":"step.start","index":1,"step":{"type":"function_call","id":"call_1","name":"lookup","arguments":{}}}"#,
        )
        .expect("start");
    assert_eq!(
        events,
        vec![Event::ToolCallStart {
            index: 1,
            id: "call_1".to_owned(),
            name: "lookup".to_owned(),
        }]
    );

    let events = decoder
        .on_data(
            r#"{"event_type":"step.delta","index":1,"delta":{"type":"arguments_delta","arguments":"{\"q\":"}}"#,
        )
        .expect("delta");
    assert_eq!(
        events,
        vec![Event::ToolCallDelta {
            index: 1,
            arguments: "{\"q\":".to_owned(),
        }]
    );

    let events = decoder
        .on_data(
            r#"{"event_type":"step.delta","index":1,"delta":{"type":"arguments_delta","arguments":"\"x\"}"}}"#,
        )
        .expect("delta");
    assert_eq!(
        events,
        vec![Event::ToolCallDelta {
            index: 1,
            arguments: "\"x\"}".to_owned(),
        }]
    );

    let events = decoder
        .on_data(r#"{"event_type":"step.stop","index":1}"#)
        .expect("stop");
    assert_eq!(
        events,
        vec![Event::ToolCallEnd {
            index: 1,
            call_id: "call_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{\"q\":\"x\"}".to_owned(),
        }]
    );
}

#[test]
fn stream_decoder_reports_error_events() {
    let mut decoder = InteractionStreamDecoder::new();
    let error = decoder
        .on_data(r#"{"event_type":"error","error":{"message":"boom","code":"invalid_request"}}"#)
        .expect_err("error");

    assert!(matches!(
        error,
        UpstreamError::Status {
            code: Some(ref code),
            ..
        } if code == "invalid_request"
    ));
}

fn client(base_url: String, timeout: Duration) -> GeminiInteractions {
    client_with(base_url, timeout, 0)
}

fn client_with(base_url: String, timeout: Duration, retry_attempts: u32) -> GeminiInteractions {
    GeminiInteractions::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "gemini-default".to_owned(),
        reasoning_format: respondi_upstream_gemini_interactions::REASONING_FORMAT.to_owned(),
        timeout,
        connect_timeout: Duration::from_secs(2),
        retry_attempts,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig::default(),
    })
    .expect("client")
}

fn client_with_transforms(
    base_url: String,
    request_transforms: TransformConfig,
) -> GeminiInteractions {
    GeminiInteractions::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "gemini-default".to_owned(),
        reasoning_format: respondi_upstream_gemini_interactions::REASONING_FORMAT.to_owned(),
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
        .and(path("/interactions"))
        .and(header("x-goog-api-key", "test-key"))
        .and(body_partial_json(
            json!({"store": false, "model": "gemini-test"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "int_1",
            "model": "gemini-upstream",
            "status": "completed",
            "steps": [{"type": "model_output", "content": [{"type": "text", "text": "hello"}]}],
            "usage": {"total_input_tokens": 1, "total_output_tokens": 2, "total_tokens": 3}
        })))
        .mount(&server)
        .await;

    let response = client(server.uri(), Duration::from_secs(5))
        .complete(base_request())
        .await
        .expect("completion");

    assert_eq!(response.model, "gemini-upstream");
    assert_eq!(response.finish, Finish::Stop);
    assert!(
        matches!(&response.items[0], Item::Message(message) if message.role == Role::Assistant)
    );
}

#[tokio::test]
async fn applies_request_transforms_to_the_upstream_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/interactions"))
        .and(body_partial_json(
            json!({"generation_config": {"thinking_level": "high"}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "int_1",
            "model": "gemini-upstream",
            "status": "completed",
            "steps": []
        })))
        .mount(&server)
        .await;

    let mut request = base_request();
    request.reasoning_effort = Some(ReasoningEffort::Low);

    let transforms = TransformConfig {
        headers: Default::default(),
        request_transforms: vec![Transform {
            id: "effort".to_owned(),
            script: Some(
                r#"if .generation_config.thinking_level == "low" then .generation_config.thinking_level = "high" else . end"#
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
    assert_eq!(response.model, "gemini-upstream");
}

#[tokio::test]
async fn sends_provider_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/interactions"))
        .and(header("x-provider", "yes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "int_1",
            "model": "gemini-upstream",
            "status": "completed",
            "steps": []
        })))
        .mount(&server)
        .await;

    let transforms = TransformConfig {
        headers: std::collections::BTreeMap::from([("X-Provider".to_owned(), "yes".to_owned())]),
        ..TransformConfig::default()
    };

    client_with_transforms(server.uri(), transforms)
        .complete(base_request())
        .await
        .expect("completion");
}

#[tokio::test]
async fn streams_events_from_a_mock_upstream() {
    let server = MockServer::start().await;
    let body = concat!(
        "event: interaction.created\n",
        "data: {\"event_type\":\"interaction.created\",\"interaction\":{\"model\":\"gemini-test\"}}\n\n",
        "event: step.start\n",
        "data: {\"event_type\":\"step.start\",\"index\":1,\"step\":{\"type\":\"model_output\"}}\n\n",
        "event: step.delta\n",
        "data: {\"event_type\":\"step.delta\",\"index\":1,\"delta\":{\"type\":\"text\",\"text\":\"Hel\"}}\n\n",
        "event: step.delta\n",
        "data: {\"event_type\":\"step.delta\",\"index\":1,\"delta\":{\"type\":\"text\",\"text\":\"lo\"}}\n\n",
        "event: interaction.completed\n",
        "data: {\"event_type\":\"interaction.completed\",\"interaction\":{\"status\":\"completed\",\"usage\":{\"total_input_tokens\":3,\"total_output_tokens\":2,\"total_tokens\":5,\"total_cached_tokens\":0,\"total_thought_tokens\":0}}}\n\n",
        "event: done\n",
        "data: [DONE]\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/interactions"))
        .and(header("accept", "text/event-stream"))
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
            Event::Usage(Usage {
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
        .and(path("/interactions"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {"message": "temporary"}
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/interactions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "int_retry",
            "model": "gemini-test",
            "status": "completed",
            "steps": []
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
        .and(path("/interactions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"message": "bad request", "code": "invalid_request"}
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
        let mut decoder = InteractionStreamDecoder::new();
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
