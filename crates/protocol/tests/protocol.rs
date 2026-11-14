use respondi_protocol::{
    Annotation, ContentPart, CreateResponseBody, DONE_FRAME, ErrorPayload, EventSequencer,
    InputParam, ItemField, ItemParam, ResponseBuilder, StreamingEvent, TerminalGuard, encode_event,
    encode_frame,
};
use serde_json::{Value, json};

fn sample_response() -> respondi_protocol::ResponseResource {
    ResponseBuilder::new("resp_test", "gpt-test")
        .completed_at(1_700_000_001)
        .instructions("be brief")
        .add_output(ItemField::Message {
            id: "msg_test".to_owned(),
            status: respondi_protocol::MessageStatus::Completed,
            role: respondi_protocol::MessageRole::Assistant,
            content: vec![ContentPart::OutputText {
                text: "hello".to_owned(),
                annotations: Vec::new(),
                logprobs: None,
            }],
            phase: Some(respondi_protocol::Phase::FinalAnswer),
        })
        .usage(respondi_protocol::Usage {
            input_tokens: 1,
            output_tokens: 2,
            total_tokens: 3,
            input_tokens_details: respondi_protocol::InputTokensDetails::default(),
            output_tokens_details: respondi_protocol::OutputTokensDetails::default(),
            cost_usd: None,
        })
        .build()
}

#[test]
fn usage_serializes_cost_only_when_known() {
    let usage = respondi_protocol::Usage {
        input_tokens: 1_000_000,
        output_tokens: 500_000,
        total_tokens: 1_500_000,
        input_tokens_details: respondi_protocol::InputTokensDetails {
            cached_tokens: 400_000,
        },
        output_tokens_details: respondi_protocol::OutputTokensDetails::default(),
        cost_usd: Some(1.7),
    };
    let value = serde_json::to_value(&usage).expect("json");
    assert_eq!(value["cost_usd"], json!(1.7));

    let usage = respondi_protocol::Usage {
        cost_usd: None,
        ..usage
    };
    let value = serde_json::to_value(&usage).expect("json");
    assert!(value.get("cost_usd").is_none());
}

#[test]
fn request_round_trips_all_fields() {
    let value = json!({
        "model": "gpt-test",
        "input": [
            {
                "type": "message",
                "role": "user",
                "content": [
                    {"type": "input_text", "text": "hello"},
                    {"type": "input_image", "image_url": "https://example.test/a.png", "detail": "high"}
                ]
            }
        ],
        "previous_response_id": "resp_prev",
        "include": ["reasoning.encrypted_content", "message.output_text.logprobs"],
        "tools": [
            {
                "type": "function",
                "name": "lookup",
                "description": "Look something up",
                "parameters": {"type": "object"},
                "strict": true
            }
        ],
        "tool_choice": "auto",
        "metadata": {"trace": "abc"},
        "text": {"format": {"type": "text"}, "verbosity": "low"},
        "temperature": 0.5,
        "top_p": 0.9,
        "presence_penalty": 0.1,
        "frequency_penalty": 0.2,
        "parallel_tool_calls": true,
        "stream": true,
        "stream_options": {"include_obfuscation": false},
        "background": false,
        "max_output_tokens": 128,
        "max_tool_calls": 2,
        "reasoning": {"effort": "medium", "summary": "auto"},
        "safety_identifier": "user_1",
        "prompt_cache_key": "cache_1",
        "truncation": "disabled",
        "instructions": "be brief",
        "store": true,
        "service_tier": "default",
        "top_logprobs": 3,
        "future_field": {"kept": true}
    });

    let request: CreateResponseBody = serde_json::from_value(value.clone()).expect("request");
    request.validate().expect("valid request");
    let round_trip = serde_json::to_value(&request).expect("serialize");
    assert_eq!(round_trip, value);
}

#[test]
fn minimal_request_builds_a_complete_response() {
    let request: CreateResponseBody = serde_json::from_value(json!({})).expect("request");
    request.validate().expect("valid request");

    let response = ResponseBuilder::from_request("resp_min", "gpt-test", &request)
        .completed()
        .build();
    let value = serde_json::to_value(&response).expect("serialize");

    for field in [
        "id",
        "object",
        "created_at",
        "completed_at",
        "status",
        "incomplete_details",
        "model",
        "previous_response_id",
        "instructions",
        "output",
        "error",
        "tools",
        "tool_choice",
        "truncation",
        "parallel_tool_calls",
        "text",
        "top_p",
        "presence_penalty",
        "frequency_penalty",
        "top_logprobs",
        "temperature",
        "reasoning",
        "usage",
        "max_output_tokens",
        "max_tool_calls",
        "store",
        "background",
        "service_tier",
        "metadata",
        "safety_identifier",
        "prompt_cache_key",
    ] {
        assert!(value.get(field).is_some(), "missing field: {field}");
    }

    assert_eq!(value["object"], "response");
    assert_eq!(value["status"], "completed");
    assert_eq!(value["text"]["format"]["type"], "text");
    assert_eq!(value["tool_choice"], "auto");
    assert_eq!(value["metadata"], json!({}));
}

#[test]
fn response_round_trips() {
    let response = sample_response();
    let value = serde_json::to_value(&response).expect("serialize");
    let decoded: respondi_protocol::ResponseResource =
        serde_json::from_value(value).expect("deserialize");
    assert_eq!(decoded, response);
}

#[test]
fn every_input_item_type_deserializes() {
    let items = json!([
        {"type": "item_reference", "id": "item_1"},
        {"id": "item_2"},
        {"type": "reasoning", "summary": [{"type": "summary_text", "text": "thinking"}]},
        {"type": "compaction", "encrypted_content": "ciphertext"},
        {"type": "message", "role": "user", "content": "hi"},
        {"type": "message", "role": "system", "content": "system"},
        {"type": "message", "role": "developer", "content": "developer"},
        {
            "type": "message",
            "role": "assistant",
            "phase": "final_answer",
            "content": [{"type": "output_text", "text": "done"}]
        },
        {
            "type": "function_call",
            "call_id": "call_1",
            "name": "lookup",
            "arguments": "{}"
        },
        {
            "type": "function_call_output",
            "call_id": "call_1",
            "output": "result"
        },
        {"role": "user", "content": "inferred"}
    ]);

    let items: Vec<ItemParam> = serde_json::from_value(items).expect("items");
    assert_eq!(items.len(), 11);
    assert!(matches!(items[0], ItemParam::ItemReference(_)));
    assert!(matches!(items[1], ItemParam::ItemReference(_)));
    assert!(matches!(items[2], ItemParam::Reasoning(_)));
    assert!(matches!(items[3], ItemParam::Compaction(_)));
    assert!(matches!(items[4], ItemParam::UserMessage(_)));
    assert!(matches!(items[5], ItemParam::SystemMessage(_)));
    assert!(matches!(items[6], ItemParam::DeveloperMessage(_)));
    assert!(matches!(items[7], ItemParam::AssistantMessage(_)));
    assert!(matches!(items[8], ItemParam::FunctionCall(_)));
    assert!(matches!(items[9], ItemParam::FunctionCallOutput(_)));
    assert!(matches!(items[10], ItemParam::UserMessage(_)));
}

#[test]
fn reasoning_format_round_trips_and_signature_is_an_input_alias() {
    let item: ItemParam = serde_json::from_value(json!({
        "type": "reasoning",
        "summary": [],
        "encrypted_content": "blob",
        "format": "google-gemini-v1",
        "model": "gemini-test",
    }))
    .expect("reasoning item");

    let ItemParam::Reasoning(reasoning) = &item else {
        panic!("expected a reasoning item")
    };
    assert_eq!(reasoning.format.as_deref(), Some("google-gemini-v1"));
    assert_eq!(reasoning.model.as_deref(), Some("gemini-test"));

    let serialized = serde_json::to_value(&item).expect("serialize");
    assert_eq!(serialized["format"], "google-gemini-v1");
    assert_eq!(serialized["model"], "gemini-test");

    // OpenRouter's Responses API spells the opaque blob `signature`. It is
    // accepted on input so a captured trajectory replays unchanged, and is
    // never written back.
    let aliased: ItemParam = serde_json::from_value(json!({
        "type": "reasoning",
        "summary": [],
        "signature": "blob",
        "format": "anthropic-claude-v1",
    }))
    .expect("aliased reasoning item");
    let ItemParam::Reasoning(aliased) = aliased else {
        panic!("expected a reasoning item")
    };
    assert_eq!(aliased.signature.as_deref(), Some("blob"));
    let serialized = serde_json::to_value(ItemParam::Reasoning(aliased)).expect("serialize");
    assert!(serialized.get("signature").is_none());
}

#[test]
fn rejects_an_empty_reasoning_format() {
    let item: ItemParam = serde_json::from_value(json!({
        "type": "reasoning",
        "summary": [],
        "format": "",
    }))
    .expect("parses");
    let error = item.validate().expect_err("empty format is invalid");
    assert_eq!(error.param(), Some("input.format"));
}

#[test]
fn rejects_an_empty_reasoning_model() {
    let item: ItemParam = serde_json::from_value(json!({
        "type": "reasoning",
        "summary": [],
        "model": "",
    }))
    .expect("parses");
    let error = item.validate().expect_err("empty model is invalid");
    assert_eq!(error.param(), Some("input.model"));
}

#[test]
fn bare_string_input_is_a_user_message() {
    let request: CreateResponseBody =
        serde_json::from_value(json!({"input": "hello"})).expect("request");
    assert!(matches!(request.input, Some(InputParam::Text(_))));
}

#[test]
fn all_streaming_events_round_trip_and_sequence() {
    let response = Box::new(sample_response());
    let item = Box::new(ItemField::Message {
        id: "msg_test".to_owned(),
        status: respondi_protocol::MessageStatus::Completed,
        role: respondi_protocol::MessageRole::Assistant,
        content: Vec::new(),
        phase: None,
    });

    let events = vec![
        StreamingEvent::ResponseCreated {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::ResponseQueued {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::ResponseInProgress {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::ResponseCompleted {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::ResponseFailed {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::ResponseIncomplete {
            sequence_number: 0,
            response: response.clone(),
        },
        StreamingEvent::OutputItemAdded {
            sequence_number: 0,
            output_index: 0,
            item: Some(item.clone()),
        },
        StreamingEvent::OutputItemDone {
            sequence_number: 0,
            output_index: 0,
            item: Some(item),
        },
        StreamingEvent::ReasoningSummaryPartAdded {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            summary_index: 0,
            part: ContentPart::SummaryText {
                text: "summary".to_owned(),
            },
        },
        StreamingEvent::ReasoningSummaryPartDone {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            summary_index: 0,
            part: ContentPart::SummaryText {
                text: "summary".to_owned(),
            },
        },
        StreamingEvent::ContentPartAdded {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            part: ContentPart::OutputText {
                text: String::new(),
                annotations: Vec::new(),
                logprobs: None,
            },
        },
        StreamingEvent::ContentPartDone {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            part: ContentPart::OutputText {
                text: "hello".to_owned(),
                annotations: Vec::new(),
                logprobs: None,
            },
        },
        StreamingEvent::OutputTextDelta {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            delta: "hel".to_owned(),
            logprobs: None,
            obfuscation: None,
        },
        StreamingEvent::OutputTextDone {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            text: "hello".to_owned(),
            logprobs: None,
        },
        StreamingEvent::RefusalDelta {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            delta: "no".to_owned(),
        },
        StreamingEvent::RefusalDone {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            refusal: "no".to_owned(),
        },
        StreamingEvent::ReasoningDelta {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            content_index: 0,
            delta: "hmm".to_owned(),
            obfuscation: None,
        },
        StreamingEvent::ReasoningDone {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            content_index: 0,
            text: "hmm".to_owned(),
        },
        StreamingEvent::ReasoningSummaryDelta {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            summary_index: 0,
            delta: "sum".to_owned(),
            obfuscation: None,
        },
        StreamingEvent::ReasoningSummaryDone {
            sequence_number: 0,
            item_id: "rs_1".to_owned(),
            output_index: 0,
            summary_index: 0,
            text: "sum".to_owned(),
        },
        StreamingEvent::OutputTextAnnotationAdded {
            sequence_number: 0,
            item_id: "msg_1".to_owned(),
            output_index: 0,
            content_index: 0,
            annotation_index: 0,
            annotation: Some(Annotation::UrlCitation {
                url: "https://example.test".to_owned(),
                start_index: 0,
                end_index: 5,
                title: "Example".to_owned(),
            }),
        },
        StreamingEvent::FunctionCallArgumentsDelta {
            sequence_number: 0,
            item_id: "fc_1".to_owned(),
            output_index: 0,
            delta: "{".to_owned(),
            obfuscation: None,
        },
        StreamingEvent::FunctionCallArgumentsDone {
            sequence_number: 0,
            item_id: "fc_1".to_owned(),
            output_index: 0,
            arguments: "{}".to_owned(),
        },
        StreamingEvent::Error {
            sequence_number: 0,
            error: ErrorPayload::new(
                "server_error",
                Some("upstream_error".to_owned()),
                "boom",
                None,
            ),
        },
    ];

    assert_eq!(events.len(), 24);

    let mut sequencer = EventSequencer::new();
    let mut guard = TerminalGuard::default();
    let mut last = None;

    for event in events {
        let event = sequencer.assign(event);
        guard.observe(&event);

        if let Some(previous) = last {
            assert!(event.sequence_number() > previous);
        }
        last = Some(event.sequence_number());

        let value = serde_json::to_value(&event).expect("serialize");
        assert_eq!(value["type"], event.event_type());

        let decoded: StreamingEvent = serde_json::from_value(value).expect("deserialize");
        assert_eq!(decoded, event);
    }

    guard.finish().expect("terminal event seen");
}

#[test]
fn terminal_guard_rejects_a_stream_without_terminal_event() {
    let guard = TerminalGuard::default();
    assert!(guard.finish().is_err());
}

#[test]
fn rejects_unknown_enum_values() {
    assert!(serde_json::from_str::<CreateResponseBody>(r#"{"service_tier":"bogus"}"#).is_err());
    assert!(serde_json::from_str::<CreateResponseBody>(r#"{"truncation":"bogus"}"#).is_err());
    assert!(
        serde_json::from_str::<CreateResponseBody>(r#"{"reasoning":{"effort":"bogus"}}"#).is_err()
    );
}

#[test]
fn request_parser_never_panics_on_arbitrary_bytes() {
    for seed in 0..512u64 {
        let bytes = arbitrary(seed, (seed as usize * 11) % 400);
        if let Ok(request) = serde_json::from_slice::<CreateResponseBody>(&bytes) {
            let _ = request.validate();
        }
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
fn sse_frames_match_the_wire_format() {
    assert_eq!(
        encode_frame("response.created", r#"{"type":"response.created"}"#),
        "event: response.created\ndata: {\"type\":\"response.created\"}\n\n"
    );
    assert_eq!(DONE_FRAME, "data: [DONE]\n\n");

    let event = StreamingEvent::ResponseCreated {
        sequence_number: 7,
        response: Box::new(sample_response()),
    };
    let frame = encode_event(&event).expect("frame");
    assert!(frame.starts_with("event: response.created\ndata: {"));
    assert!(frame.ends_with("\n\n"));

    let data = frame
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .expect("data line");
    let value: Value = serde_json::from_str(data).expect("json");
    assert_eq!(value["sequence_number"], 7);
}
