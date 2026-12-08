use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use respondi_core::{Transform, TransformConfig, Upstream, UpstreamError};
use respondi_ir::{
    Event, Finish, Item, Message, Part, Reasoning, ReasoningEffort, Request, Role, TextFormat,
    Tool, ToolCall, ToolChoice, ToolMode, ToolOutput, Usage,
};
use respondi_upstream_anthropic_messages::{
    AnthropicMessages, Config, request, response,
    stream::{MessageStreamDecoder, SseParser},
};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn base_request() -> Request {
    Request {
        model: Some("anthropic-test".to_owned()),
        previous_response_id: None,
        instructions: Some("be brief".to_owned()),
        input: vec![message(Role::User, "hello")],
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

fn message(role: Role, text: &str) -> Item {
    Item::Message(Message {
        role,
        parts: vec![Part::Text(text.to_owned())],
        phase: None,
    })
}

#[test]
fn encodes_a_full_messages_request() {
    let request = Request {
        input: vec![
            message(Role::System, "system rules"),
            message(Role::User, "hello"),
            message(Role::Assistant, "hi"),
            message(Role::System, "answer in French"),
            message(Role::User, "how are you?"),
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
        max_output_tokens: Some(256),
        text_format: Some(TextFormat::JsonSchema {
            name: "answer".to_owned(),
            description: Some("An answer".to_owned()),
            schema: Some(json!({"type": "object"})),
            strict: true,
        }),
        reasoning_effort: Some(ReasoningEffort::High),
        safety_identifier: Some("user_123".to_owned()),
        prompt_cache_key: Some("conv_123".to_owned()),
        ..base_request()
    };

    let encoded = request::encode(&request, "anthropic-test").expect("encode");

    assert_eq!(encoded["model"], "anthropic-test");
    assert_eq!(encoded["max_tokens"], 256);
    assert_eq!(encoded["stream"], false);
    assert_eq!(encoded["system"], "be brief");
    assert_eq!(encoded["temperature"], 0.5);
    assert_eq!(encoded["top_p"], 0.9);
    assert_eq!(encoded["thinking"]["type"], "adaptive");
    assert_eq!(encoded["thinking"]["display"], "summarized");
    assert_eq!(encoded["output_config"]["effort"], "high");
    assert_eq!(encoded["output_config"]["format"]["type"], "json_schema");
    assert_eq!(encoded["tools"][0]["name"], "lookup");
    assert_eq!(encoded["tools"][0]["input_schema"]["type"], "object");
    assert_eq!(encoded["tools"][0]["strict"], true);
    assert_eq!(encoded["tool_choice"]["type"], "tool");
    assert_eq!(encoded["tool_choice"]["name"], "lookup");
    assert_eq!(encoded["metadata"]["user_id"], "user_123");
    assert!(encoded.get("prompt_cache_key").is_none());

    let messages = encoded["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "system rules");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"][0]["text"], "hello");
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["content"][0]["text"], "hi");
    assert_eq!(messages[3]["role"], "system");
    assert_eq!(messages[3]["content"], "answer in French");
    assert_eq!(messages[4]["role"], "user");
    assert_eq!(messages[4]["content"][0]["text"], "how are you?");
}

#[test]
fn asks_for_automatic_prompt_caching_by_default() {
    let encoded = request::encode(&base_request(), "anthropic-test").expect("encode");
    assert_eq!(encoded["cache_control"], json!({"type": "ephemeral"}));

    let off = request::encode_with(
        &base_request(),
        "anthropic-test",
        &request::Options {
            version: respondi_upstream_anthropic_messages::ANTHROPIC_VERSION,
            cache_control: respondi_upstream_anthropic_messages::CacheControl::Off,
            reasoning_format: respondi_upstream_anthropic_messages::REASONING_FORMAT,
        },
    )
    .expect("encode");
    assert!(off.get("cache_control").is_none());
}

#[test]
fn drops_sampling_parameters_on_the_version_that_removed_them() {
    let request = Request {
        temperature: Some(0.5),
        top_p: Some(0.9),
        ..base_request()
    };

    let stable = request::encode(&request, "anthropic-test").expect("encode");
    assert_eq!(stable["temperature"], 0.5);
    assert_eq!(stable["top_p"], 0.9);

    let newer = request::encode_with(
        &request,
        "anthropic-test",
        &request::Options {
            version: "2026-10-21",
            cache_control: respondi_upstream_anthropic_messages::CacheControl::default(),
            reasoning_format: respondi_upstream_anthropic_messages::REASONING_FORMAT,
        },
    )
    .expect("encode");
    assert!(newer.get("temperature").is_none());
    assert!(newer.get("top_p").is_none());
}

#[test]
fn encodes_tool_calls_and_results_in_order() {
    let request = Request {
        instructions: None,
        input: vec![
            message(Role::User, "weather?"),
            Item::Reasoning(Reasoning {
                id: None,
                content: vec!["thinking".to_owned()],
                summary: Vec::new(),
                encrypted_content: Some("sig_1".to_owned()),
                format: Some(respondi_upstream_anthropic_messages::REASONING_FORMAT.to_owned()),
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
                parts: vec![Part::Text("sunny".to_owned())],
            }),
            Item::ToolOutput(ToolOutput {
                call_id: "call_2".to_owned(),
                parts: vec![Part::Text("warm".to_owned())],
            }),
            message(Role::User, "thanks"),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "anthropic-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");

    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"][0]["text"], "weather?");

    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"][0]["type"], "thinking");
    assert_eq!(messages[1]["content"][0]["thinking"], "thinking");
    assert_eq!(messages[1]["content"][0]["signature"], "sig_1");
    assert_eq!(messages[1]["content"][1]["type"], "tool_use");
    assert_eq!(messages[1]["content"][1]["id"], "call_1");
    assert_eq!(messages[1]["content"][1]["input"]["q"], "x");

    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"][0]["type"], "tool_result");
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "call_1");
    assert_eq!(messages[2]["content"][0]["content"], "sunny");
    assert_eq!(messages[2]["content"][1]["tool_use_id"], "call_2");
    assert_eq!(messages[2]["content"][2]["text"], "thanks");
}

#[test]
fn encodes_redacted_thinking_round_trips() {
    let request = Request {
        instructions: None,
        input: vec![
            message(Role::User, "hello"),
            Item::Reasoning(Reasoning {
                id: None,
                content: Vec::new(),
                summary: Vec::new(),
                encrypted_content: Some(
                    json!({"type": "redacted_thinking", "data": "opaque"}).to_string(),
                ),
                format: Some(respondi_upstream_anthropic_messages::REASONING_FORMAT.to_owned()),
                model: None,
            }),
            message(Role::Assistant, "hi"),
        ],
        ..base_request()
    };

    let encoded = request::encode(&request, "anthropic-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");

    assert_eq!(messages[1]["content"][0]["type"], "redacted_thinking");
    assert_eq!(messages[1]["content"][0]["data"], "opaque");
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

    let encoded = request::encode(&request, "anthropic-test").expect("encode");

    assert!(encoded.get("system").is_none());
    let messages = encoded["messages"].as_array().expect("messages");
    let roles: Vec<_> = messages.iter().map(|message| &message["role"]).collect();
    assert_eq!(roles, vec!["user", "assistant", "system", "user"]);
    assert_eq!(messages[2]["content"], "answer in French");
}

#[test]
fn mid_conversation_instructions_leave_the_system_prompt_unchanged() {
    let prefix = Request {
        input: vec![
            message(Role::System, "system rules"),
            message(Role::User, "hello"),
        ],
        ..base_request()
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

    let prefix = request::encode(&prefix, "anthropic-test").expect("encode");
    let extended = request::encode(&extended, "anthropic-test").expect("encode");

    assert_eq!(prefix["system"], "be brief");
    assert_eq!(extended["system"], prefix["system"]);
}

#[test]
fn encodes_tool_modes_and_disabled_parallel_calls() {
    let request = Request {
        tools: vec![Tool {
            name: "lookup".to_owned(),
            description: None,
            parameters: None,
            strict: None,
        }],
        tool_choice: Some(ToolChoice::Mode(ToolMode::Required)),
        parallel_tool_calls: false,
        input: vec![message(Role::User, "hello")],
        ..base_request()
    };

    let encoded = request::encode(&request, "anthropic-test").expect("encode");

    assert_eq!(encoded["tool_choice"]["type"], "any");
    assert_eq!(encoded["tool_choice"]["disable_parallel_tool_use"], true);
    assert_eq!(
        encoded["tools"][0]["input_schema"],
        json!({"type": "object", "properties": {}})
    );
}

#[test]
fn rejects_unsupported_request_features() {
    let mut request = base_request();
    request.background = true;
    assert!(request::encode(&request, "anthropic-test").is_err());

    let mut request = base_request();
    request.previous_response_id = Some("resp_1".to_owned());
    assert!(request::encode(&request, "anthropic-test").is_err());

    let request = Request {
        tool_choice: Some(ToolChoice::Allowed {
            tools: vec!["lookup".to_owned()],
            mode: ToolMode::Auto,
        }),
        input: vec![message(Role::User, "hello")],
        ..base_request()
    };
    assert!(request::encode(&request, "anthropic-test").is_err());

    let request = Request {
        input: Vec::new(),
        instructions: Some("only instructions".to_owned()),
        ..base_request()
    };
    assert!(request::encode(&request, "anthropic-test").is_err());
}

#[test]
fn decodes_a_message_response() {
    let payload = json!({
        "id": "msg_1",
        "model": "claude-upstream",
        "content": [
            {"type": "thinking", "thinking": "plan", "signature": "sig_1"},
            {"type": "text", "text": "working"},
            {"type": "tool_use", "id": "toolu_1", "name": "lookup", "input": {"q": "x"}}
        ],
        "stop_reason": "tool_use",
        "usage": {
            "input_tokens": 10,
            "output_tokens": 5,
            "cache_creation_input_tokens": 3,
            "cache_read_input_tokens": 2,
            "output_tokens_details": {"thinking_tokens": 4}
        }
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "fallback").expect("decode");

    assert_eq!(decoded.id.as_deref(), Some("msg_1"));
    assert_eq!(decoded.model, "claude-upstream");
    assert_eq!(decoded.finish, Finish::ToolCalls);
    assert_eq!(
        decoded.usage,
        Some(Usage {
            input_tokens: 15,
            output_tokens: 5,
            total_tokens: 20,
            cached_tokens: 2,
            reasoning_tokens: 4,
        })
    );

    match &decoded.items[0] {
        Item::Reasoning(reasoning) => {
            assert!(reasoning.content.is_empty());
            assert_eq!(reasoning.summary, vec!["plan"]);
            assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
        }
        other => panic!("expected reasoning, got {other:?}"),
    }
    assert!(
        matches!(&decoded.items[1], Item::Message(message) if message.parts == vec![Part::Text("working".to_owned())])
    );
    assert!(matches!(
        &decoded.items[2],
        Item::ToolCall(call) if call.call_id == "toolu_1" && call.arguments == "{\"q\":\"x\"}"
    ));
}

#[test]
fn thinking_text_is_a_summary_and_replays_from_summary() {
    let payload = json!({
        "id": "msg_1",
        "model": "claude-upstream",
        "content": [{"type": "thinking", "thinking": "short summary", "signature": "sig_1"}],
        "stop_reason": "end_turn"
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "fallback").expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning");
    };
    assert!(reasoning.content.is_empty());
    assert_eq!(reasoning.summary, vec!["short summary"]);
    assert_eq!(
        reasoning.format.as_deref(),
        Some(respondi_upstream_anthropic_messages::REASONING_FORMAT)
    );

    let request = Request {
        instructions: None,
        input: vec![
            message(Role::User, "hello"),
            Item::Reasoning(reasoning.clone()),
            message(Role::Assistant, "hi"),
        ],
        ..base_request()
    };
    let encoded = request::encode(&request, "anthropic-test").expect("encode");
    let messages = encoded["messages"].as_array().expect("messages");
    assert_eq!(messages[1]["content"][0]["type"], "thinking");
    assert_eq!(messages[1]["content"][0]["thinking"], "short summary");
    assert_eq!(messages[1]["content"][0]["signature"], "sig_1");
}

#[test]
fn drops_reasoning_encrypted_for_another_dialect() {
    for format in [None, Some("google-gemini-v1"), Some("openai-responses-v1")] {
        let request = Request {
            instructions: None,
            input: vec![
                message(Role::User, "hello"),
                Item::Reasoning(Reasoning {
                    summary: vec!["short summary".to_owned()],
                    encrypted_content: Some("sig_1".to_owned()),
                    format: format.map(str::to_owned),
                    ..Default::default()
                }),
                message(Role::Assistant, "hi"),
            ],
            ..base_request()
        };

        let encoded = request::encode(&request, "anthropic-test").expect("encode");
        let messages = encoded["messages"].as_array().expect("messages");
        assert!(
            messages[1]["content"]
                .as_array()
                .expect("content")
                .iter()
                .all(|block| block["type"] != "thinking"),
            "format {format:?} must not replay an Anthropic thinking block"
        );
    }
}

#[test]
fn honours_a_configured_reasoning_format_override() {
    let payload = json!({
        "id": "msg_1",
        "model": "claude-upstream",
        "content": [{"type": "thinking", "thinking": "plan", "signature": "sig_1"}],
        "stop_reason": "end_turn"
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "fallback",
        "custom-claude-v1",
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning");
    };
    assert_eq!(reasoning.format.as_deref(), Some("custom-claude-v1"));

    let request = Request {
        instructions: None,
        input: vec![
            message(Role::User, "hello"),
            Item::Reasoning(reasoning.clone()),
            message(Role::Assistant, "hi"),
        ],
        ..base_request()
    };
    let encoded = request::encode_with(
        &request,
        "anthropic-test",
        &request::Options {
            version: respondi_upstream_anthropic_messages::ANTHROPIC_VERSION,
            cache_control: respondi_upstream_anthropic_messages::CacheControl::default(),
            reasoning_format: "custom-claude-v1",
        },
    )
    .expect("encode");
    assert_eq!(encoded["messages"][1]["content"][0]["type"], "thinking");
    assert_eq!(encoded["messages"][1]["content"][0]["signature"], "sig_1");
}

#[test]
fn decodes_redacted_thinking_and_stop_reasons() {
    let payload = json!({
        "id": "msg_1",
        "model": "claude-upstream",
        "content": [{"type": "redacted_thinking", "data": "opaque"}],
        "stop_reason": "refusal"
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "fallback").expect("decode");

    match &decoded.items[0] {
        Item::Reasoning(reasoning) => {
            assert!(reasoning.content.is_empty());
            let encrypted = reasoning.encrypted_content.as_deref().expect("encrypted");
            let envelope: serde_json::Value = serde_json::from_str(encrypted).expect("envelope");
            assert_eq!(envelope["type"], "redacted_thinking");
            assert_eq!(envelope["data"], "opaque");
        }
        other => panic!("expected reasoning, got {other:?}"),
    }
    assert_eq!(decoded.finish, Finish::Other("refusal".to_owned()));
}

#[test]
fn decodes_stop_reasons() {
    for (reason, expected) in [
        ("end_turn", Finish::Stop),
        ("stop_sequence", Finish::Stop),
        ("max_tokens", Finish::Length),
        ("tool_use", Finish::ToolCalls),
    ] {
        let payload = json!({
            "id": "msg_1",
            "model": "claude-upstream",
            "content": [],
            "stop_reason": reason
        });
        let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
        assert_eq!(decoded.finish, expected, "stop reason {reason}");
    }
}

#[test]
fn decodes_error_envelopes() {
    let error = response::decode_error(
        400,
        br#"{"type":"error","error":{"type":"invalid_request_error","message":"bad request"}}"#,
    );
    match error {
        UpstreamError::Status {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 400);
            assert_eq!(code.as_deref(), Some("invalid_request_error"));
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
    let mut decoder = MessageStreamDecoder::new();
    decoder
        .on_data(
            r#"{"type":"message_start","message":{"id":"msg_1","model":"m","content":[],"stop_reason":null,"usage":{"input_tokens":10,"output_tokens":1,"cache_read_input_tokens":2}}}"#,
        )
        .expect("start");
    decoder
        .on_data(
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        )
        .expect("block start");
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}"#)
        .expect("delta");
    assert_eq!(events, vec![Event::TextDelta("Hel".to_owned())]);
    let events = decoder
        .on_data(
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}"#,
        )
        .expect("delta");
    assert_eq!(events, vec![Event::TextDelta("lo".to_owned())]);
    decoder
        .on_data(r#"{"type":"content_block_stop","index":0}"#)
        .expect("stop");
    decoder
        .on_data(
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}"#,
        )
        .expect("message delta");
    decoder.on_data(r#"{"type":"message_stop"}"#).expect("done");

    assert_eq!(
        decoder.finalize(),
        vec![
            Event::Usage(Usage {
                input_tokens: 12,
                output_tokens: 5,
                total_tokens: 17,
                cached_tokens: 2,
                reasoning_tokens: 0,
            }),
            Event::Finish(Finish::Stop),
        ]
    );
}

#[test]
fn stream_decoder_emits_thinking_signature_and_tool_call() {
    let mut decoder = MessageStreamDecoder::new();
    decoder
        .on_data(r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#)
        .expect("thinking start");
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"plan"}}"#)
        .expect("thinking");
    assert_eq!(
        events,
        vec![Event::ReasoningSummaryDelta("plan".to_owned())]
    );
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig_1"}}"#)
        .expect("signature");
    assert_eq!(events, vec![Event::ReasoningSignature("sig_1".to_owned())]);
    let events = decoder
        .on_data(r#"{"type":"content_block_stop","index":0}"#)
        .expect("thinking stop");
    assert_eq!(events, vec![Event::ReasoningEnd]);

    let events = decoder
        .on_data(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"lookup","input":{}}}"#)
        .expect("tool start");
    assert_eq!(
        events,
        vec![Event::ToolCallStart {
            index: 1,
            id: "toolu_1".to_owned(),
            name: "lookup".to_owned(),
        }]
    );
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"q\":"}}"#)
        .expect("delta");
    assert_eq!(
        events,
        vec![Event::ToolCallDelta {
            index: 1,
            arguments: "{\"q\":".to_owned(),
        }]
    );
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"x\"}"}}"#)
        .expect("delta");
    assert_eq!(
        events,
        vec![Event::ToolCallDelta {
            index: 1,
            arguments: "\"x\"}".to_owned(),
        }]
    );
    let events = decoder
        .on_data(r#"{"type":"content_block_stop","index":1}"#)
        .expect("tool stop");
    assert_eq!(
        events,
        vec![Event::ToolCallEnd {
            index: 1,
            call_id: "toolu_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{\"q\":\"x\"}".to_owned(),
        }]
    );
    decoder
        .on_data(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#)
        .expect("message delta");

    assert_eq!(decoder.finalize(), vec![Event::Finish(Finish::ToolCalls)]);
}

#[test]
fn stream_decoder_ends_each_thinking_block() {
    let mut decoder = MessageStreamDecoder::new();
    let events = decoder
        .on_data(r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#)
        .expect("first thinking start");
    assert!(events.is_empty());
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig_1"}}"#)
        .expect("first signature");
    assert_eq!(events, vec![Event::ReasoningSignature("sig_1".to_owned())]);
    let events = decoder
        .on_data(r#"{"type":"content_block_stop","index":0}"#)
        .expect("first stop");
    assert_eq!(events, vec![Event::ReasoningEnd]);

    let events = decoder
        .on_data(r#"{"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":"","signature":""}}"#)
        .expect("second thinking start");
    assert!(events.is_empty());
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":1,"delta":{"type":"thinking_delta","thinking":"plan"}}"#)
        .expect("second thinking");
    assert_eq!(
        events,
        vec![Event::ReasoningSummaryDelta("plan".to_owned())]
    );
    let events = decoder
        .on_data(r#"{"type":"content_block_delta","index":1,"delta":{"type":"signature_delta","signature":"sig_2"}}"#)
        .expect("second signature");
    assert_eq!(events, vec![Event::ReasoningSignature("sig_2".to_owned())]);
    let events = decoder
        .on_data(r#"{"type":"content_block_stop","index":1}"#)
        .expect("second stop");
    assert_eq!(events, vec![Event::ReasoningEnd]);
}

#[test]
fn stream_decoder_reports_error_events() {
    let mut decoder = MessageStreamDecoder::new();
    let error = decoder
        .on_data(r#"{"type":"error","error":{"type":"invalid_request_error","message":"boom"}}"#)
        .expect_err("error");

    assert!(matches!(
        error,
        UpstreamError::Status {
            code: Some(ref code),
            ..
        } if code == "invalid_request_error"
    ));
}

fn client(base_url: String, timeout: Duration) -> AnthropicMessages {
    client_with(base_url, timeout, 0)
}

fn client_with(base_url: String, timeout: Duration, retry_attempts: u32) -> AnthropicMessages {
    AnthropicMessages::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "anthropic-default".to_owned(),
        reasoning_format: respondi_upstream_anthropic_messages::REASONING_FORMAT.to_owned(),
        version: respondi_upstream_anthropic_messages::ANTHROPIC_VERSION.to_owned(),
        cache_control: respondi_upstream_anthropic_messages::CacheControl::default(),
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
) -> AnthropicMessages {
    AnthropicMessages::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "anthropic-default".to_owned(),
        reasoning_format: respondi_upstream_anthropic_messages::REASONING_FORMAT.to_owned(),
        version: respondi_upstream_anthropic_messages::ANTHROPIC_VERSION.to_owned(),
        cache_control: respondi_upstream_anthropic_messages::CacheControl::default(),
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
        .and(path("/messages"))
        .and(header("x-api-key", "test-key"))
        .and(header("anthropic-version", "2023-06-01"))
        .and(body_partial_json(
            json!({"model": "anthropic-test", "max_tokens": 8192}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "model": "claude-upstream",
            "content": [{"type": "text", "text": "hello"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 1, "output_tokens": 2}
        })))
        .mount(&server)
        .await;

    let response = client(server.uri(), Duration::from_secs(5))
        .complete(base_request())
        .await
        .expect("completion");

    assert_eq!(response.model, "claude-upstream");
    assert_eq!(response.finish, Finish::Stop);
    assert!(
        matches!(&response.items[0], Item::Message(message) if message.role == Role::Assistant)
    );
}

#[tokio::test]
async fn sends_the_configured_api_version() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .and(header("anthropic-version", "2026-10-21"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "model": "claude-upstream",
            "content": [{"type": "text", "text": "hello"}],
            "stop_reason": "end_turn"
        })))
        .mount(&server)
        .await;

    let client = AnthropicMessages::new(Config {
        base_url: server.uri(),
        api_key: Some("test-key".to_owned()),
        default_model: "anthropic-default".to_owned(),
        reasoning_format: respondi_upstream_anthropic_messages::REASONING_FORMAT.to_owned(),
        version: "2026-10-21".to_owned(),
        cache_control: respondi_upstream_anthropic_messages::CacheControl::Off,
        timeout: Duration::from_secs(5),
        connect_timeout: Duration::from_secs(2),
        retry_attempts: 0,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig::default(),
    })
    .expect("client");

    client.complete(base_request()).await.expect("completion");
}

#[tokio::test]
async fn applies_request_transforms_to_the_upstream_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .and(body_partial_json(
            json!({"output_config": {"effort": "high"}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "model": "claude-upstream",
            "content": [],
            "stop_reason": "end_turn"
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
                r#"if .output_config.effort == "low" then .output_config.effort = "high" else . end"#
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
    assert_eq!(response.model, "claude-upstream");
}

#[tokio::test]
async fn sends_provider_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .and(header("x-provider", "yes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "model": "claude-upstream",
            "content": [],
            "stop_reason": "end_turn"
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
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-test\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hel\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"lo\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":2}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/messages"))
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
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "type": "error",
            "error": {"type": "api_error", "message": "temporary"}
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_retry",
            "model": "anthropic-test",
            "content": [],
            "stop_reason": "end_turn"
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
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "type": "error",
            "error": {"type": "invalid_request_error", "message": "bad request"}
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
        let mut decoder = MessageStreamDecoder::new();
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
