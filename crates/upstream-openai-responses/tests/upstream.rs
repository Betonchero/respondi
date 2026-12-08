use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use respondi_core::{ReasoningFormat, TransformConfig, Upstream, UpstreamError};
use respondi_ir::{
    Event, Finish, Item, Message, Part, Reasoning, ReasoningEffort, Request, Role, TextFormat,
    Tool, ToolCall, ToolChoice, ToolMode, ToolOutput, Usage,
};
use respondi_upstream_openai_responses::{
    Config, OpenAiResponses, request, response,
    stream::{ResponsesStreamDecoder, SseParser},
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
fn encodes_a_full_responses_request() {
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
            Item::Reasoning(Reasoning {
                id: Some("rs_1".to_owned()),
                content: vec!["raw".to_owned()],
                summary: vec!["plan".to_owned()],
                encrypted_content: Some("sig_1".to_owned()),
                format: Some("openai-responses-v1".to_owned()),
                model: Some("gpt-test".to_owned()),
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
        include: vec!["reasoning.encrypted_content".to_owned()],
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
        max_tool_calls: Some(2),
        text_format: Some(TextFormat::JsonSchema {
            name: "answer".to_owned(),
            description: Some("An answer".to_owned()),
            schema: Some(json!({"type": "object"})),
            strict: true,
        }),
        reasoning_effort: Some(ReasoningEffort::Medium),
        stream: true,
        metadata: [("trace".to_owned(), "abc".to_owned())]
            .into_iter()
            .collect(),
        safety_identifier: Some("user_1".to_owned()),
        prompt_cache_key: Some("conv_1".to_owned()),
        ..base_request()
    };

    let encoded = request::encode_with(
        &request,
        "gpt-test",
        &ReasoningFormat::Fixed("openai-responses-v1".to_owned()),
        true,
    )
    .expect("encode");

    assert_eq!(encoded["model"], "gpt-test");
    assert_eq!(encoded["stream"], true);
    assert_eq!(encoded["store"], false);
    assert_eq!(encoded["instructions"], "be brief");
    assert_eq!(encoded["temperature"], 0.5);
    assert_eq!(encoded["top_p"], 0.9);
    assert_eq!(encoded["presence_penalty"], 0.1);
    assert_eq!(encoded["frequency_penalty"], 0.2);
    assert_eq!(encoded["max_output_tokens"], 128);
    assert_eq!(encoded["max_tool_calls"], 2);
    assert_eq!(encoded["reasoning"]["effort"], "medium");
    assert_eq!(encoded["metadata"]["trace"], "abc");
    assert_eq!(encoded["safety_identifier"], "user_1");
    assert_eq!(encoded["prompt_cache_key"], "conv_1");
    assert_eq!(encoded["include"], json!(["reasoning.encrypted_content"]));

    assert_eq!(encoded["tools"][0]["type"], "function");
    assert_eq!(encoded["tools"][0]["name"], "lookup");
    assert_eq!(encoded["tools"][0]["strict"], true);
    assert_eq!(
        encoded["tool_choice"],
        json!({"type": "function", "name": "lookup"})
    );
    assert_eq!(encoded["text"]["format"]["type"], "json_schema");
    assert_eq!(encoded["text"]["format"]["name"], "answer");
    assert_eq!(encoded["text"]["format"]["strict"], true);

    let input = encoded["input"].as_array().expect("input");
    assert_eq!(input[0]["type"], "message");
    assert_eq!(input[0]["role"], "user");
    assert_eq!(
        input[0]["content"][0],
        json!({"type": "input_text", "text": "hello"})
    );
    assert_eq!(input[0]["content"][1]["type"], "input_image");
    assert_eq!(input[0]["content"][1]["detail"], "high");
    assert_eq!(input[1]["type"], "reasoning");
    assert_eq!(input[1]["id"], "rs_1");
    assert_eq!(
        input[1]["content"][0],
        json!({"type": "reasoning_text", "text": "raw"})
    );
    assert_eq!(input[1]["encrypted_content"], "sig_1");
    // The summary is a display view, never a trace, and `format` is gateway
    // metadata the provider does not need.
    assert!(input[1].get("summary").is_none());
    assert!(input[1].get("format").is_none());
    assert_eq!(input[2]["type"], "function_call");
    assert_eq!(input[2]["call_id"], "call_1");
    assert_eq!(input[3]["type"], "function_call_output");
    assert_eq!(input[3]["output"], "result");
}

#[test]
fn replays_raw_traces_to_any_model_but_a_blob_only_to_its_own() {
    let request = Request {
        input: vec![
            // Another dialect and model: raw trace replays, blob is dropped.
            Item::Reasoning(Reasoning {
                content: vec!["thinking".to_owned()],
                summary: vec!["display".to_owned()],
                encrypted_content: Some("sig_1".to_owned()),
                format: Some("anthropic-claude-v1".to_owned()),
                model: Some("claude-test".to_owned()),
                ..Default::default()
            }),
            // Same dialect, different model: raw replays, blob is dropped.
            Item::Reasoning(Reasoning {
                content: vec!["raw".to_owned()],
                encrypted_content: Some("sig_2".to_owned()),
                format: Some("openai-responses-v1".to_owned()),
                model: Some("gpt-other".to_owned()),
                ..Default::default()
            }),
            // Raw-only: replays broadly.
            Item::Reasoning(Reasoning {
                content: vec!["bare".to_owned()],
                format: Some("unknown".to_owned()),
                ..Default::default()
            }),
            // Blob-only, matching dialect and model: the only blob replayed.
            Item::Reasoning(Reasoning {
                encrypted_content: Some("sig_3".to_owned()),
                format: Some("openai-responses-v1".to_owned()),
                model: Some("gpt-test".to_owned()),
                ..Default::default()
            }),
        ],
        ..base_request()
    };

    let encoded =
        request::encode_with(&request, "gpt-test", &ReasoningFormat::Infer, true).expect("encode");
    let input = encoded["input"].as_array().expect("input");

    assert_eq!(input.len(), 4);
    assert_eq!(input[0]["content"][0]["text"], "thinking");
    assert!(input[0].get("encrypted_content").is_none());

    assert_eq!(input[1]["content"][0]["text"], "raw");
    assert!(input[1].get("encrypted_content").is_none());

    assert_eq!(input[2]["content"][0]["text"], "bare");
    assert!(input[2].get("encrypted_content").is_none());

    assert!(input[3].get("content").is_none());
    assert_eq!(input[3]["encrypted_content"], "sig_3");
}

#[test]
fn drops_reasoning_with_no_replayable_content() {
    let request = Request {
        input: vec![Item::Reasoning(Reasoning {
            summary: vec!["display".to_owned()],
            encrypted_content: Some("sig_1".to_owned()),
            format: Some("openai-responses-v1".to_owned()),
            model: Some("gpt-other".to_owned()),
            ..Default::default()
        })],
        ..base_request()
    };

    let encoded =
        request::encode_with(&request, "gpt-test", &ReasoningFormat::Infer, true).expect("encode");
    assert_eq!(encoded["input"], json!([]));
}

#[test]
fn rejects_non_zero_top_logprobs() {
    let mut request = base_request();
    request.top_logprobs = Some(3);
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::InvalidRequest { param: Some(param), .. }) if param == "top_logprobs"
    ));

    request.top_logprobs = Some(0);
    assert!(request::encode(&request, "gpt-test").is_ok());
}

#[test]
fn rejects_logprob_includes() {
    let mut request = base_request();
    request.include = vec!["message.output_text.logprobs".to_owned()];
    assert!(matches!(
        request::encode(&request, "gpt-test"),
        Err(UpstreamError::InvalidRequest { param: Some(param), .. }) if param == "include"
    ));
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
}

#[test]
fn decodes_text_tool_calls_usage_and_finish() {
    let payload = json!({
        "id": "resp_1",
        "model": "gpt-4o",
        "status": "completed",
        "output": [
            {
                "type": "reasoning",
                "id": "rs_1",
                "summary": [{"type": "summary_text", "text": "plan"}],
                "content": [{"type": "reasoning_text", "text": "raw"}],
                "format": "openai-responses-v1",
                "encrypted_content": "sig_1"
            },
            {
                "type": "message",
                "id": "msg_1",
                "status": "completed",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "hello", "annotations": []}]
            },
            {
                "type": "function_call",
                "id": "fc_1",
                "call_id": "call_1",
                "name": "lookup",
                "arguments": "{\"q\":\"x\"}",
                "status": "completed"
            }
        ],
        "usage": {
            "input_tokens": 10,
            "output_tokens": 4,
            "total_tokens": 14,
            "input_tokens_details": {"cached_tokens": 3},
            "output_tokens_details": {"reasoning_tokens": 2}
        }
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "fallback",
        &ReasoningFormat::Infer,
    )
    .expect("decode");

    assert_eq!(decoded.id.as_deref(), Some("resp_1"));
    assert_eq!(decoded.model, "gpt-4o");
    assert_eq!(decoded.finish, Finish::ToolCalls);
    assert_eq!(decoded.items.len(), 3);

    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    assert_eq!(reasoning.id.as_deref(), Some("rs_1"));
    assert_eq!(reasoning.summary, vec!["plan"]);
    assert_eq!(reasoning.content, vec!["raw"]);
    assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
    // No upstream `format`, but a blob proves a dialect: it is inferred.
    assert_eq!(reasoning.format.as_deref(), Some("openai-responses-v1"));
    // Provenance is the model the gateway requested (`fallback` here).
    assert_eq!(reasoning.model.as_deref(), Some("fallback"));

    assert!(matches!(&decoded.items[1], Item::Message(message) if message.role == Role::Assistant));
    assert!(matches!(
        &decoded.items[2],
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
fn preserves_upstream_dialect_and_reads_the_signature_alias() {
    let payload = json!({
        "id": "resp_1",
        "model": "gpt-upstream",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "id": "rs_1",
            "format": "bedrock-openai-responses-v1",
            "summary": [],
            "content": null,
            "signature": "sig_1"
        }]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "gpt-test",
        &ReasoningFormat::Infer,
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    // OpenRouter names the blob `signature`; the upstream dialect is kept.
    assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
    assert_eq!(
        reasoning.format.as_deref(),
        Some("bedrock-openai-responses-v1")
    );
    assert_eq!(reasoning.model.as_deref(), Some("gpt-test"));
    assert!(reasoning.content.is_empty());
    assert!(reasoning.summary.is_empty());
}

#[test]
fn keeps_an_explicit_unknown_dialect() {
    let payload = json!({
        "id": "resp_1",
        "model": "deepseek-flash",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "format": "unknown",
            "summary": [],
            "content": [{"type": "reasoning_text", "text": "raw"}],
            "encrypted_content": "resp_1-0"
        }]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "deepseek-flash",
        &ReasoningFormat::Infer,
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    assert_eq!(reasoning.format.as_deref(), Some("unknown"));
    assert_eq!(reasoning.content, vec!["raw"]);
    // `unknown` is raw-only: the placeholder blob is dropped.
    assert!(reasoning.encrypted_content.is_none());
}

#[test]
fn drops_a_dummy_blob_when_a_raw_trace_exists() {
    let payload = json!({
        "id": "resp_1",
        "model": "deepseek-flash",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "summary": [],
            "content": [{"type": "reasoning_text", "text": "raw"}],
            "encrypted_content": "resp_1-0"
        }]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "deepseek-flash",
        &ReasoningFormat::Infer,
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    // No provider dialect and a raw trace: the placeholder is not a trace, so
    // it is dropped and nothing is inferred.
    assert!(reasoning.format.is_none());
    assert_eq!(reasoning.content, vec!["raw"]);
    assert!(reasoning.encrypted_content.is_none());

    // The replay carries only the raw trace.
    let request = Request {
        input: vec![Item::Reasoning(reasoning.clone())],
        ..base_request()
    };
    let encoded = request::encode_with(&request, "deepseek-flash", &ReasoningFormat::Infer, true)
        .expect("encode");
    assert_eq!(encoded["input"][0]["content"][0]["text"], "raw");
    assert!(encoded["input"][0].get("encrypted_content").is_none());
}

#[test]
fn missing_format_with_a_raw_trace_round_trips() {
    let payload = json!({
        "id": "resp_1",
        "model": "deepseek-flash",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "summary": [],
            "content": [{"type": "reasoning_text", "text": "raw"}]
        }]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "deepseek-flash",
        &ReasoningFormat::Infer,
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    // No provider format and no blob: provenance stays absent, not `unknown`.
    assert!(reasoning.format.is_none());
    assert_eq!(reasoning.content, vec!["raw"]);

    // Raw traces replay even without a dialect.
    let request = Request {
        input: vec![Item::Reasoning(reasoning.clone())],
        ..base_request()
    };
    let encoded = request::encode_with(&request, "deepseek-flash", &ReasoningFormat::Infer, true)
        .expect("encode");
    assert_eq!(encoded["input"][0]["content"][0]["text"], "raw");
    assert!(encoded["input"][0].get("encrypted_content").is_none());
    assert!(encoded["input"][0].get("format").is_none());
}

#[test]
fn maps_incomplete_reasons() {
    let payload = json!({
        "id": "resp_1",
        "status": "incomplete",
        "incomplete_details": {"reason": "max_output_tokens"},
        "output": [{
            "type": "message",
            "role": "assistant",
            "content": [{"type": "output_text", "text": "x", "annotations": []}]
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "model").expect("decode");
    assert_eq!(decoded.finish, Finish::Length);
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
    let mut decoder = ResponsesStreamDecoder::new();
    let first = decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"message","id":"msg_1","status":"in_progress","role":"assistant","content":[]}}"#,
        )
        .expect("added");
    assert!(first.is_empty());

    let second = decoder
        .on_data(
            r#"{"type":"response.output_text.delta","output_index":0,"item_id":"msg_1","content_index":0,"delta":"Hel"}"#,
        )
        .expect("delta");
    assert_eq!(second, vec![Event::TextDelta("Hel".to_owned())]);

    decoder
        .on_data(
            r#"{"type":"response.output_text.delta","output_index":0,"item_id":"msg_1","content_index":0,"delta":"lo"}"#,
        )
        .expect("delta");
    decoder
        .on_data(
            r#"{"type":"response.completed","response":{"id":"resp_1","model":"gpt-test","status":"completed","usage":{"input_tokens":3,"output_tokens":2,"total_tokens":5}}}"#,
        )
        .expect("completed");

    let final_events = decoder.finalize();
    assert_eq!(
        final_events[0],
        Event::Usage(Usage {
            input_tokens: 3,
            output_tokens: 2,
            total_tokens: 5,
            ..Default::default()
        })
    );
    assert_eq!(final_events[1], Event::Finish(Finish::Stop));
}

#[test]
fn stream_decoder_emits_tool_call_lifecycle() {
    let mut decoder = ResponsesStreamDecoder::new();
    decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"lookup","arguments":"","status":"in_progress"}}"#,
        )
        .expect("start");
    decoder
        .on_data(
            r#"{"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_1","delta":"{\"q\":"}"#,
        )
        .expect("delta");
    decoder
        .on_data(
            r#"{"type":"response.function_call_arguments.delta","output_index":0,"item_id":"fc_1","delta":"\"x\"}"}"#,
        )
        .expect("delta");
    decoder
        .on_data(
            r#"{"type":"response.function_call_arguments.done","output_index":0,"item_id":"fc_1","arguments":"{\"q\":\"x\"}"}"#,
        )
        .expect("done");
    decoder
        .on_data(
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"lookup","arguments":"{\"q\":\"x\"}","status":"completed"}}"#,
        )
        .expect("item done");
    decoder
        .on_data(
            r#"{"type":"response.completed","response":{"id":"resp_1","model":"gpt-test","status":"completed"}}"#,
        )
        .expect("completed");

    let events = decoder.finalize();
    assert_eq!(events, vec![Event::Finish(Finish::ToolCalls)]);
}

#[test]
fn stream_decoder_emits_reasoning_summary_and_signature() {
    let mut decoder = ResponsesStreamDecoder::new_with(ReasoningFormat::Infer);
    let added = decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}"#,
        )
        .expect("added");
    assert_eq!(
        added,
        vec![Event::ReasoningStart {
            id: Some("rs_1".to_owned())
        }]
    );
    let summary = decoder
        .on_data(
            r#"{"type":"response.reasoning_summary_text.delta","output_index":0,"item_id":"rs_1","summary_index":0,"delta":"plan"}"#,
        )
        .expect("summary");
    assert_eq!(
        summary,
        vec![Event::ReasoningSummaryDelta("plan".to_owned())]
    );

    let content = decoder
        .on_data(
            r#"{"type":"response.reasoning_text.delta","output_index":0,"item_id":"rs_1","content_index":0,"delta":"raw"}"#,
        )
        .expect("content");
    assert_eq!(content, vec![Event::ReasoningDelta("raw".to_owned())]);

    let done = decoder
        .on_data(
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","format":"openai-responses-v1","summary":[{"type":"summary_text","text":"plan"}],"encrypted_content":"sig_1"}}"#,
        )
        .expect("done");
    assert_eq!(
        done,
        vec![
            // The dialect often arrives only on `output_item.done`, after the
            // item started, so it is reported as its own event.
            Event::ReasoningFormat("openai-responses-v1".to_owned()),
            Event::ReasoningSignature("sig_1".to_owned()),
            Event::ReasoningEnd
        ]
    );

    decoder
        .on_data(
            r#"{"type":"response.completed","response":{"id":"resp_1","model":"gpt-test","status":"completed"}}"#,
        )
        .expect("completed");
    assert_eq!(decoder.finalize(), vec![Event::Finish(Finish::Stop)]);
}

#[test]
fn stream_decoder_drops_a_dummy_blob_with_a_raw_trace() {
    let mut decoder = ResponsesStreamDecoder::new_with(ReasoningFormat::Infer);
    decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}"#,
        )
        .expect("added");
    decoder
        .on_data(
            r#"{"type":"response.reasoning_text.delta","output_index":0,"item_id":"rs_1","content_index":0,"delta":"raw"}"#,
        )
        .expect("delta");

    // DeepSeek sends a placeholder blob next to the raw trace; it must not be
    // reported as a signature nor labelled with an inferred dialect.
    let done = decoder
        .on_data(
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[],"content":[],"encrypted_content":"resp_1-0"}}"#,
        )
        .expect("done");
    assert_eq!(done, vec![Event::ReasoningEnd]);
}

#[test]
fn stream_decoder_infers_a_dialect_for_a_blob_without_a_raw_trace() {
    let mut decoder = ResponsesStreamDecoder::new_with(ReasoningFormat::Infer);
    decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}"#,
        )
        .expect("added");
    decoder
        .on_data(
            r#"{"type":"response.reasoning_summary_text.delta","output_index":0,"item_id":"rs_1","summary_index":0,"delta":"plan"}"#,
        )
        .expect("summary");

    // A summary is a display view, not a raw trace, so a blob with no dialect
    // still infers one and is kept.
    let done = decoder
        .on_data(
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"plan"}],"content":[],"encrypted_content":"sig_1"}}"#,
        )
        .expect("done");
    assert_eq!(
        done,
        vec![
            Event::ReasoningFormat("openai-responses-v1".to_owned()),
            Event::ReasoningSignature("sig_1".to_owned()),
            Event::ReasoningEnd
        ]
    );
}

#[test]
fn default_disables_encrypted_replay_and_keeps_raw_text() {
    let payload = json!({
        "id": "resp_1",
        "model": "gpt-upstream",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "id": "rs_1",
            "summary": [{"type": "summary_text", "text": "plan"}],
            "content": [{"type": "reasoning_text", "text": "raw"}],
            "format": "openai-responses-v1",
            "encrypted_content": "sig_1"
        }]
    });

    let decoded = response::decode(payload.to_string().as_bytes(), "gpt-test").expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    assert_eq!(reasoning.content, vec!["raw"]);
    assert_eq!(reasoning.summary, vec!["plan"]);
    assert!(reasoning.format.is_none());
    assert!(reasoning.encrypted_content.is_none());

    let request = Request {
        input: vec![Item::Reasoning(reasoning.clone())],
        ..base_request()
    };
    let encoded = request::encode(&request, "gpt-test").expect("encode");
    assert_eq!(encoded["input"][0]["content"][0]["text"], "raw");
    assert!(encoded["input"][0].get("encrypted_content").is_none());
    assert!(encoded["input"][0].get("summary").is_none());
}

#[test]
fn fixed_format_stamps_and_ignores_the_provider_dialect() {
    let payload = json!({
        "id": "resp_1",
        "model": "gpt-upstream",
        "status": "completed",
        "output": [{
            "type": "reasoning",
            "id": "rs_1",
            "summary": [],
            "content": [],
            "format": "bedrock-openai-responses-v1",
            "encrypted_content": "sig_1"
        }]
    });

    let decoded = response::decode_with(
        payload.to_string().as_bytes(),
        "gpt-test",
        &ReasoningFormat::Fixed("my-dialect".to_owned()),
    )
    .expect("decode");
    let Item::Reasoning(reasoning) = &decoded.items[0] else {
        panic!("expected reasoning")
    };
    assert_eq!(reasoning.format.as_deref(), Some("my-dialect"));
    assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));

    let request = Request {
        input: vec![Item::Reasoning(reasoning.clone())],
        ..base_request()
    };
    let matching = request::encode_with(
        &request,
        "gpt-test",
        &ReasoningFormat::Fixed("my-dialect".to_owned()),
        true,
    )
    .expect("encode");
    assert_eq!(matching["input"][0]["encrypted_content"], "sig_1");

    let other = request::encode_with(
        &request,
        "gpt-test",
        &ReasoningFormat::Fixed("other-dialect".to_owned()),
        true,
    )
    .expect("encode");
    assert_eq!(other["input"], json!([]));
}

#[test]
fn encrypted_replay_can_ignore_the_minting_model() {
    let reasoning = Reasoning {
        encrypted_content: Some("sig_1".to_owned()),
        format: Some("my-dialect".to_owned()),
        model: Some("gpt-other".to_owned()),
        ..Default::default()
    };
    let request = Request {
        input: vec![Item::Reasoning(reasoning)],
        ..base_request()
    };

    let checked = request::encode_with(
        &request,
        "gpt-test",
        &ReasoningFormat::Fixed("my-dialect".to_owned()),
        true,
    )
    .expect("encode");
    assert_eq!(checked["input"], json!([]));

    let unchecked = request::encode_with(
        &request,
        "gpt-test",
        &ReasoningFormat::Fixed("my-dialect".to_owned()),
        false,
    )
    .expect("encode");
    assert_eq!(unchecked["input"][0]["encrypted_content"], "sig_1");
}

#[test]
fn stream_decoder_default_drops_the_blob_but_keeps_raw_text() {
    let mut decoder = ResponsesStreamDecoder::new();
    decoder
        .on_data(
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}"#,
        )
        .expect("added");
    decoder
        .on_data(
            r#"{"type":"response.reasoning_text.delta","output_index":0,"item_id":"rs_1","content_index":0,"delta":"raw"}"#,
        )
        .expect("delta");
    let done = decoder
        .on_data(
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","format":"openai-responses-v1","summary":[],"content":[],"encrypted_content":"sig_1"}}"#,
        )
        .expect("done");
    assert_eq!(done, vec![Event::ReasoningEnd]);
}

#[test]
fn stream_decoder_reports_error_events() {
    let mut decoder = ResponsesStreamDecoder::new();
    let error = decoder
        .on_data(r#"{"type":"error","code":"server_error","message":"boom","param":"model"}"#)
        .expect_err("error");

    assert!(matches!(
        error,
        UpstreamError::Status {
            code: Some(ref code),
            ..
        } if code == "server_error"
    ));
}

fn client(base_url: String) -> OpenAiResponses {
    OpenAiResponses::new(Config {
        base_url,
        api_key: Some("test-key".to_owned()),
        default_model: "gpt-default".to_owned(),
        reasoning_format: ReasoningFormat::default(),
        reasoning_model_check: true,
        timeout: Duration::from_secs(5),
        connect_timeout: Duration::from_secs(2),
        retry_attempts: 0,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig::default(),
    })
    .expect("client")
}

#[tokio::test]
async fn completes_against_a_mock_upstream() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/responses"))
        .and(header("authorization", "Bearer test-key"))
        .and(body_partial_json(json!({"store": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "resp_1",
            "model": "gpt-upstream",
            "status": "completed",
            "output": [{
                "type": "message",
                "id": "msg_1",
                "status": "completed",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "hello", "annotations": []}]
            }],
            "usage": {"input_tokens": 1, "output_tokens": 2, "total_tokens": 3}
        })))
        .mount(&server)
        .await;

    let client = client(server.uri());
    assert_eq!(client.reasoning_format(), None);
    let response = client.complete(base_request()).await.expect("completion");

    assert_eq!(response.model, "gpt-upstream");
    assert_eq!(response.finish, Finish::Stop);
    assert!(
        matches!(&response.items[0], Item::Message(message) if message.role == Role::Assistant)
    );
}

#[tokio::test]
async fn sends_provider_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/responses"))
        .and(header("x-provider", "yes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "resp_1",
            "model": "gpt-upstream",
            "status": "completed",
            "output": [{
                "type": "message",
                "id": "msg_1",
                "status": "completed",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "hello", "annotations": []}]
            }]
        })))
        .mount(&server)
        .await;

    let client = OpenAiResponses::new(Config {
        base_url: server.uri(),
        api_key: Some("test-key".to_owned()),
        default_model: "gpt-default".to_owned(),
        reasoning_format: ReasoningFormat::default(),
        reasoning_model_check: true,
        timeout: Duration::from_secs(5),
        connect_timeout: Duration::from_secs(2),
        retry_attempts: 0,
        retry_backoff: Duration::from_millis(1),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig {
            headers: std::collections::BTreeMap::from([(
                "X-Provider".to_owned(),
                "yes".to_owned(),
            )]),
            ..TransformConfig::default()
        },
    })
    .expect("client");

    client.complete(base_request()).await.expect("completion");
}

#[tokio::test]
async fn streams_events_from_a_mock_upstream() {
    let server = MockServer::start().await;
    let body = concat!(
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"msg_1\",\"status\":\"in_progress\",\"role\":\"assistant\",\"content\":[]}}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"msg_1\",\"content_index\":0,\"delta\":\"Hel\"}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"msg_1\",\"content_index\":0,\"delta\":\"lo\"}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-test\",\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2,\"total_tokens\":5}}}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/responses"))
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
    let mut events = client(server.uri()).stream(request).await.expect("stream");

    let mut collected = Vec::new();
    while let Some(event) = events.next().await {
        collected.push(event.expect("event"));
    }

    assert_eq!(collected[0], Event::Start);
    assert_eq!(collected[1], Event::TextDelta("Hel".to_owned()));
    assert_eq!(collected[2], Event::TextDelta("lo".to_owned()));
    assert_eq!(
        collected[3],
        Event::Usage(Usage {
            input_tokens: 3,
            output_tokens: 2,
            total_tokens: 5,
            ..Default::default()
        })
    );
    assert_eq!(collected[4], Event::Finish(Finish::Stop));
}

#[tokio::test]
async fn maps_upstream_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/responses"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"message": "bad model", "code": "model_not_found", "param": "model"}
        })))
        .mount(&server)
        .await;

    let error = client(server.uri())
        .complete(base_request())
        .await
        .expect_err("error");

    assert!(matches!(
        error,
        UpstreamError::Status {
            status: 400,
            code: Some(ref code),
            ..
        } if code == "model_not_found"
    ));
}

/// Real OpenRouter smoke test for the Responses surface.
///
/// It is ignored by default because it needs a provider key. Run it with:
///
/// ```sh
/// OPENROUTER_API_KEY=... cargo test -p respondi-upstream-openai-responses \
///   --test upstream -- --ignored openrouter_smoke
/// ```
///
/// Set `OPENROUTER_MODEL` to pick another model. The test exercises JSON,
/// streaming, and, when the model returns encrypted reasoning, a replayed
/// reasoning item.
#[tokio::test]
#[ignore = "requires OPENROUTER_API_KEY"]
async fn openrouter_smoke() {
    let api_key = std::env::var("OPENROUTER_API_KEY").expect("OPENROUTER_API_KEY");
    let model = std::env::var("OPENROUTER_MODEL")
        .unwrap_or_else(|_| "nvidia/nemotron-3.5-lightning:free".to_owned());
    let client = OpenAiResponses::new(Config {
        base_url: "https://openrouter.ai/api/v1".to_owned(),
        api_key: Some(api_key),
        default_model: model.clone(),
        reasoning_format: ReasoningFormat::Infer,
        reasoning_model_check: true,
        timeout: Duration::from_secs(60),
        connect_timeout: Duration::from_secs(10),
        retry_attempts: 1,
        retry_backoff: Duration::from_millis(500),
        scripts_dir: PathBuf::new(),
        request_transforms: TransformConfig::default(),
    })
    .expect("client");

    let request = Request {
        model: Some(model),
        input: vec![Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text("Say hello in exactly three words.".to_owned())],
            phase: None,
        })],
        ..base_request()
    };

    let response = client
        .complete(request.clone())
        .await
        .expect("JSON completion");
    assert!(!response.items.is_empty(), "expected output items");

    let mut stream_request = request.clone();
    stream_request.stream = true;
    let mut events = client.stream(stream_request).await.expect("stream");
    let mut text = String::new();
    let mut finished = false;
    while let Some(event) = events.next().await {
        match event.expect("stream event") {
            Event::TextDelta(delta) => text.push_str(&delta),
            Event::Finish(_) => finished = true,
            _ => {}
        }
    }
    assert!(finished, "stream did not finish");
    assert!(!text.is_empty(), "stream produced no text");

    let mut reasoning_request = request.clone();
    reasoning_request.reasoning_effort = Some(ReasoningEffort::Low);
    reasoning_request.include = vec!["reasoning.encrypted_content".to_owned()];
    let response = client
        .complete(reasoning_request)
        .await
        .expect("reasoning completion");
    let reasoning = response.items.iter().find_map(|item| match item {
        Item::Reasoning(reasoning)
            if !reasoning.content.is_empty() || reasoning.encrypted_content.is_some() =>
        {
            Some(reasoning)
        }
        _ => None,
    });
    if let Some(reasoning) = reasoning {
        let replay = Request {
            input: vec![
                Item::Message(Message {
                    role: Role::User,
                    parts: vec![Part::Text("Say hello in exactly three words.".to_owned())],
                    phase: None,
                }),
                Item::Reasoning(reasoning.clone()),
                Item::Message(Message {
                    role: Role::Assistant,
                    parts: vec![Part::Text("Hello there friend.".to_owned())],
                    phase: None,
                }),
                Item::Message(Message {
                    role: Role::User,
                    parts: vec![Part::Text("Now say goodbye.".to_owned())],
                    phase: None,
                }),
            ],
            ..request
        };
        client.complete(replay).await.expect("reasoning replay");
    }
}
