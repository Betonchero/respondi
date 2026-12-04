//! Streaming assembly tests.

use futures_util::{StreamExt, stream};
use respondi_core::{EventStream, Pricing, UpstreamError, assemble};
use respondi_ir::{Event, Finish, Usage};
use respondi_protocol::{CreateResponseBody, ItemField, ResponseStatus, StreamingEvent};

fn request() -> CreateResponseBody {
    CreateResponseBody {
        model: Some("gpt-test".to_owned()),
        ..Default::default()
    }
}

async fn collect_with_pricing_and_format(
    events: Vec<Result<Event, UpstreamError>>,
    pricing: Option<Pricing>,
    reasoning_format: Option<&'static str>,
) -> Vec<StreamingEvent> {
    let stream: EventStream = Box::pin(stream::iter(events));
    assemble(
        stream,
        "resp_test",
        "gpt-test",
        1_700_000_000,
        request(),
        pricing,
        reasoning_format.map(str::to_owned),
    )
    .collect()
    .await
}

async fn collect_with_pricing(
    events: Vec<Result<Event, UpstreamError>>,
    pricing: Option<Pricing>,
) -> Vec<StreamingEvent> {
    collect_with_pricing_and_format(events, pricing, None).await
}

async fn collect(events: Vec<Result<Event, UpstreamError>>) -> Vec<StreamingEvent> {
    collect_with_pricing(events, None).await
}

fn types(events: &[StreamingEvent]) -> Vec<&'static str> {
    events.iter().map(StreamingEvent::event_type).collect()
}

fn final_response(events: &[StreamingEvent]) -> &respondi_protocol::ResponseResource {
    match events.last().expect("terminal event") {
        StreamingEvent::ResponseCompleted { response, .. }
        | StreamingEvent::ResponseIncomplete { response, .. }
        | StreamingEvent::ResponseFailed { response, .. } => response,
        other => panic!("expected a terminal event, got {}", other.event_type()),
    }
}

fn assert_sequence_numbers(events: &[StreamingEvent]) {
    for (expected, event) in events.iter().enumerate() {
        assert_eq!(event.sequence_number(), expected as u64);
    }
}

#[tokio::test]
async fn assembles_a_text_response() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::TextDelta("hello".to_owned())),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    assert_eq!(
        types(&events),
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
            "response.output_text.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    assert_sequence_numbers(&events);

    let response = final_response(&events);
    assert_eq!(response.status, ResponseStatus::Completed);
    assert_eq!(response.output.len(), 1);
    match &response.output[0] {
        ItemField::Message { content, .. } => {
            assert_eq!(content.len(), 1);
        }
        other => panic!("expected message item, got {other:?}"),
    }
}

#[tokio::test]
async fn assembles_a_tool_call_response() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ToolCallStart {
            index: 0,
            id: "call_1".to_owned(),
            name: "lookup".to_owned(),
        }),
        Ok(Event::ToolCallDelta {
            index: 0,
            arguments: "{\"q\":".to_owned(),
        }),
        Ok(Event::ToolCallDelta {
            index: 0,
            arguments: "\"x\"}".to_owned(),
        }),
        Ok(Event::ToolCallEnd {
            index: 0,
            call_id: "call_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{\"q\":\"x\"}".to_owned(),
        }),
        Ok(Event::Finish(Finish::ToolCalls)),
    ])
    .await;

    assert_eq!(
        types(&events),
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.delta",
            "response.function_call_arguments.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    assert_sequence_numbers(&events);

    let response = final_response(&events);
    match &response.output[0] {
        ItemField::FunctionCall {
            call_id,
            name,
            arguments,
            status,
            ..
        } => {
            assert_eq!(call_id, "call_1");
            assert_eq!(name, "lookup");
            assert_eq!(arguments, "{\"q\":\"x\"}");
            assert_eq!(*status, respondi_protocol::FunctionCallStatus::Completed);
        }
        other => panic!("expected function call item, got {other:?}"),
    }
}

#[tokio::test]
async fn assembles_reasoning_before_the_message() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ReasoningDelta("think".to_owned())),
        Ok(Event::TextDelta("answer".to_owned())),
        Ok(Event::Usage(Usage {
            input_tokens: 10,
            output_tokens: 4,
            total_tokens: 14,
            cached_tokens: 2,
            reasoning_tokens: 3,
        })),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    assert_eq!(
        types(&events),
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.content_part.added",
            "response.reasoning.delta",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
            "response.reasoning.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.output_text.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    assert_sequence_numbers(&events);

    let response = final_response(&events);
    assert_eq!(response.output.len(), 2);
    assert!(matches!(response.output[0], ItemField::Reasoning { .. }));
    assert!(matches!(response.output[1], ItemField::Message { .. }));
    let usage = response.usage.as_ref().expect("usage");
    assert_eq!(usage.input_tokens, 10);
    assert_eq!(usage.output_tokens, 4);
    assert_eq!(usage.total_tokens, 14);
    assert_eq!(usage.input_tokens_details.cached_tokens, 2);
    assert_eq!(usage.output_tokens_details.reasoning_tokens, 3);
    assert!(usage.cost_usd.is_none());
}

#[tokio::test]
async fn assembles_usage_cost_when_priced() {
    let pricing = Pricing {
        input: Some(1.0),
        output: Some(2.0),
        cache_create: None,
        cache_hit: Some(0.25),
    };
    let events = collect_with_pricing(
        vec![
            Ok(Event::TextDelta("answer".to_owned())),
            Ok(Event::Usage(Usage {
                input_tokens: 1_000_000,
                output_tokens: 500_000,
                total_tokens: 1_500_000,
                cached_tokens: 400_000,
                reasoning_tokens: 100_000,
            })),
            Ok(Event::Finish(Finish::Stop)),
        ],
        Some(pricing),
    )
    .await;

    let usage = final_response(&events).usage.as_ref().expect("usage");
    let cost = usage.cost_usd.expect("cost");
    assert!((cost - 1.7).abs() < 1e-12);
}

#[tokio::test]
async fn assembles_reasoning_summary_parts() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ReasoningSummaryDelta("summary".to_owned())),
        Ok(Event::TextDelta("answer".to_owned())),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    assert_eq!(
        types(&events),
        vec![
            "response.created",
            "response.in_progress",
            "response.output_item.added",
            "response.reasoning_summary_part.added",
            "response.reasoning_summary_text.delta",
            "response.output_item.added",
            "response.content_part.added",
            "response.output_text.delta",
            "response.reasoning_summary_text.done",
            "response.reasoning_summary_part.done",
            "response.output_item.done",
            "response.output_text.done",
            "response.content_part.done",
            "response.output_item.done",
            "response.completed",
        ]
    );
    assert_sequence_numbers(&events);

    let response = final_response(&events);
    match &response.output[0] {
        ItemField::Reasoning {
            content, summary, ..
        } => {
            assert!(content.is_none());
            assert_eq!(summary.len(), 1);
        }
        other => panic!("expected reasoning item, got {other:?}"),
    }
}

#[tokio::test]
async fn assembles_reasoning_signatures_as_encrypted_content() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ReasoningSignature("sig_1".to_owned())),
        Ok(Event::TextDelta("answer".to_owned())),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    let response = final_response(&events);
    match &response.output[0] {
        ItemField::Reasoning {
            encrypted_content, ..
        } => assert_eq!(encrypted_content.as_deref(), Some("sig_1")),
        other => panic!("expected reasoning item, got {other:?}"),
    }
}

#[tokio::test]
async fn stamps_the_upstream_reasoning_format() {
    let events = collect_with_pricing_and_format(
        vec![
            Ok(Event::Start),
            Ok(Event::ReasoningSummaryDelta("plan".to_owned())),
            Ok(Event::ReasoningSignature("sig_1".to_owned())),
            Ok(Event::Finish(Finish::Stop)),
        ],
        None,
        Some("google-gemini-v1"),
    )
    .await;

    // The done event and the terminal snapshot must agree with the
    // non-streaming response, or a stored trajectory loses its provenance.
    let done = events
        .iter()
        .find_map(|event| match event {
            StreamingEvent::OutputItemDone { item, .. } => item.as_deref(),
            _ => None,
        })
        .expect("reasoning item done event");
    match done {
        ItemField::Reasoning {
            format,
            encrypted_content,
            ..
        } => {
            assert_eq!(format.as_deref(), Some("google-gemini-v1"));
            assert_eq!(encrypted_content.as_deref(), Some("sig_1"));
        }
        other => panic!("expected reasoning item, got {other:?}"),
    }

    let response = final_response(&events);
    match &response.output[0] {
        ItemField::Reasoning { format, .. } => {
            assert_eq!(format.as_deref(), Some("google-gemini-v1"));
        }
        other => panic!("expected reasoning item, got {other:?}"),
    }
}

#[tokio::test]
async fn preserves_the_upstream_reasoning_item_id() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ReasoningStart {
            id: Some("rs_upstream".to_owned()),
        }),
        Ok(Event::ReasoningSummaryDelta("plan".to_owned())),
        Ok(Event::ReasoningSignature("sig_1".to_owned())),
        Ok(Event::ReasoningEnd),
        Ok(Event::TextDelta("answer".to_owned())),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    // The OpenAI Responses API binds encrypted reasoning to the item id it
    // minted, so a streamed reasoning item must keep that id for replay.
    let added = events
        .iter()
        .find_map(|event| match event {
            StreamingEvent::OutputItemAdded { item, .. } => item.as_deref(),
            _ => None,
        })
        .expect("reasoning item added event");
    match added {
        ItemField::Reasoning { id, .. } => assert_eq!(id, "rs_upstream"),
        other => panic!("expected reasoning item, got {other:?}"),
    }

    let response = final_response(&events);
    match &response.output[0] {
        ItemField::Reasoning { id, .. } => assert_eq!(id, "rs_upstream"),
        other => panic!("expected reasoning item, got {other:?}"),
    }
}

#[tokio::test]
async fn assembles_separate_reasoning_items_per_block() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::ReasoningSummaryDelta("first".to_owned())),
        Ok(Event::ReasoningSignature("sig_1".to_owned())),
        Ok(Event::ReasoningEnd),
        Ok(Event::ReasoningSummaryDelta("second".to_owned())),
        Ok(Event::ReasoningSignature("sig_2".to_owned())),
        Ok(Event::ReasoningEnd),
        Ok(Event::TextDelta("answer".to_owned())),
        Ok(Event::Finish(Finish::Stop)),
    ])
    .await;

    let response = final_response(&events);
    assert_eq!(response.output.len(), 3);
    match (&response.output[0], &response.output[1]) {
        (
            ItemField::Reasoning {
                encrypted_content: first,
                ..
            },
            ItemField::Reasoning {
                encrypted_content: second,
                ..
            },
        ) => {
            assert_eq!(first.as_deref(), Some("sig_1"));
            assert_eq!(second.as_deref(), Some("sig_2"));
        }
        other => panic!("expected reasoning items, got {other:?}"),
    }
    assert!(matches!(response.output[2], ItemField::Message { .. }));
    assert_sequence_numbers(&events);
}

#[tokio::test]
async fn assembles_an_incomplete_response() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::TextDelta("partial".to_owned())),
        Ok(Event::Finish(Finish::Length)),
    ])
    .await;

    assert_eq!(
        events.last().expect("terminal").event_type(),
        "response.incomplete"
    );
    let response = final_response(&events);
    assert_eq!(response.status, ResponseStatus::Incomplete);
    assert_eq!(
        response
            .incomplete_details
            .as_ref()
            .map(|d| d.reason.as_str()),
        Some("max_output_tokens")
    );
}

#[tokio::test]
async fn assembles_a_failed_response_after_an_upstream_error() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::TextDelta("partial".to_owned())),
        Err(UpstreamError::Timeout),
    ])
    .await;

    assert_eq!(
        &types(&events)[types(&events).len() - 2..],
        &["error", "response.failed"]
    );
    assert_sequence_numbers(&events);

    let response = final_response(&events);
    assert_eq!(response.status, ResponseStatus::Failed);
    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("timeout")
    );
    match &response.output[0] {
        ItemField::Message {
            status, content, ..
        } => {
            assert_eq!(*status, respondi_protocol::MessageStatus::Incomplete);
            assert_eq!(content.len(), 1);
        }
        other => panic!("expected message item, got {other:?}"),
    }
}

#[tokio::test]
async fn maps_stream_errors_to_the_matching_type() {
    let events = collect(vec![
        Ok(Event::Start),
        Err(UpstreamError::Status {
            status: 429,
            code: Some("rate_limit".to_owned()),
            message: "slow down".to_owned(),
            param: None,
        }),
    ])
    .await;

    match &events[events.len() - 2] {
        StreamingEvent::Error { error, .. } => {
            assert_eq!(error.type_, "too_many_requests_error");
            assert_eq!(error.code.as_deref(), Some("too_many_requests"));
        }
        other => panic!("expected error event, got {}", other.event_type()),
    }
}

#[tokio::test]
async fn assembles_a_terminal_event_when_the_upstream_ends_without_finish() {
    let events = collect(vec![Ok(Event::Start), Ok(Event::TextDelta("x".to_owned()))]).await;

    assert_eq!(
        events.last().expect("terminal").event_type(),
        "response.completed"
    );
    assert_eq!(final_response(&events).status, ResponseStatus::Completed);
}

#[tokio::test]
async fn assembles_interleaved_text_and_tool_calls() {
    let events = collect(vec![
        Ok(Event::Start),
        Ok(Event::TextDelta("a".to_owned())),
        Ok(Event::ToolCallStart {
            index: 0,
            id: "call_1".to_owned(),
            name: "lookup".to_owned(),
        }),
        Ok(Event::ToolCallDelta {
            index: 0,
            arguments: "{}".to_owned(),
        }),
        Ok(Event::TextDelta("b".to_owned())),
        Ok(Event::ToolCallEnd {
            index: 0,
            call_id: "call_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{}".to_owned(),
        }),
        Ok(Event::Finish(Finish::ToolCalls)),
    ])
    .await;

    let response = final_response(&events);
    assert_eq!(response.output.len(), 2);
    match &response.output[0] {
        ItemField::Message { content, .. } => {
            assert!(matches!(
                &content[0],
                respondi_protocol::ContentPart::OutputText { text, .. } if text == "ab"
            ));
        }
        other => panic!("expected message item, got {other:?}"),
    }
    assert!(matches!(response.output[1], ItemField::FunctionCall { .. }));
    assert_sequence_numbers(&events);
}
