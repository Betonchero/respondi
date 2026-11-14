use respondi_protocol::{
    ContentPart, ItemField, MessageRole, MessageStatus, ResponseBuilder, Usage,
};
use serde_json::Value;

fn assert_required(value: &Value, keys: &[&str]) {
    let object = value.as_object().expect("object");
    for key in keys {
        assert!(object.contains_key(*key), "missing key: {key}");
    }
}

fn assert_nullable_string(value: &Value, key: &str) {
    let field = &value[key];
    assert!(
        field.is_null() || field.is_string(),
        "{key} must be a string or null, got {field}"
    );
}

fn assert_nullable_integer(value: &Value, key: &str) {
    let field = &value[key];
    assert!(
        field.is_null() || field.is_i64(),
        "{key} must be an integer or null, got {field}"
    );
}

fn assert_number(value: &Value, key: &str) {
    assert!(value[key].is_number(), "{key} must be a number");
}

fn assert_boolean(value: &Value, key: &str) {
    assert!(value[key].is_boolean(), "{key} must be a boolean");
}

fn assert_response_schema(value: &Value) {
    assert_required(
        value,
        &[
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
        ],
    );

    assert!(value["id"].is_string());
    assert_eq!(value["object"], "response");
    assert!(value["created_at"].is_i64());
    assert_nullable_integer(value, "completed_at");
    assert!(value["status"].is_string());
    if !value["incomplete_details"].is_null() {
        assert_required(&value["incomplete_details"], &["reason"]);
        assert!(value["incomplete_details"]["reason"].is_string());
    }
    assert!(value["model"].is_string());
    assert_nullable_string(value, "previous_response_id");
    assert_nullable_string(value, "instructions");
    assert!(value["output"].is_array());
    assert!(value["error"].is_null() || value["error"].is_object());
    assert!(value["tools"].is_array());

    match &value["tool_choice"] {
        Value::String(mode) => assert!(matches!(mode.as_str(), "none" | "auto" | "required")),
        Value::Object(_) => {
            assert!(value["tool_choice"]["type"].is_string());
        }
        other => panic!("tool_choice must be a string or object, got {other}"),
    }

    assert!(matches!(
        value["truncation"].as_str(),
        Some("auto" | "disabled")
    ));
    assert_boolean(value, "parallel_tool_calls");

    assert_required(&value["text"], &["format"]);
    assert!(value["text"]["format"]["type"].is_string());

    assert_number(value, "top_p");
    assert_number(value, "presence_penalty");
    assert_number(value, "frequency_penalty");
    assert!(value["top_logprobs"].is_i64());
    assert_number(value, "temperature");

    if !value["reasoning"].is_null() {
        assert_required(&value["reasoning"], &["effort", "summary"]);
    }

    if !value["usage"].is_null() {
        let usage = &value["usage"];
        assert_required(
            usage,
            &[
                "input_tokens",
                "output_tokens",
                "total_tokens",
                "input_tokens_details",
                "output_tokens_details",
            ],
        );
        assert_required(&usage["input_tokens_details"], &["cached_tokens"]);
        assert_required(&usage["output_tokens_details"], &["reasoning_tokens"]);
    }

    assert_nullable_integer(value, "max_output_tokens");
    assert_nullable_integer(value, "max_tool_calls");
    assert_boolean(value, "store");
    assert_boolean(value, "background");
    assert!(value["service_tier"].is_string());
    assert!(value["metadata"].is_object());
    assert_nullable_string(value, "safety_identifier");
    assert_nullable_string(value, "prompt_cache_key");

    for item in value["output"].as_array().expect("output") {
        assert_item_schema(item);
    }
}

fn assert_item_schema(item: &Value) {
    match item["type"].as_str().expect("item type") {
        "message" => {
            assert_required(item, &["id", "status", "role", "content"]);
            assert!(matches!(
                item["status"].as_str(),
                Some("in_progress" | "completed" | "incomplete")
            ));
            assert!(matches!(
                item["role"].as_str(),
                Some("user" | "assistant" | "system" | "developer")
            ));
            for part in item["content"].as_array().expect("content") {
                assert_content_part(part);
            }
        }
        "function_call" => {
            assert_required(item, &["id", "call_id", "name", "arguments", "status"]);
        }
        "function_call_output" => {
            assert_required(item, &["id", "call_id", "output", "status"]);
        }
        "reasoning" => {
            assert_required(item, &["id", "summary"]);
            assert!(item["summary"].is_array());
        }
        "compaction" => {
            assert_required(item, &["id", "encrypted_content"]);
        }
        other => panic!("unknown item type: {other}"),
    }
}

fn assert_content_part(part: &Value) {
    match part["type"].as_str().expect("content type") {
        "input_text" | "text" | "summary_text" | "reasoning_text" => {
            assert!(part["text"].is_string());
        }
        "output_text" => {
            assert!(part["text"].is_string());
            assert!(part["annotations"].is_array());
        }
        "refusal" => assert!(part["refusal"].is_string()),
        "input_image" => {
            assert!(part["image_url"].is_null() || part["image_url"].is_string());
            assert!(part["detail"].is_string());
        }
        "input_file" => {
            assert!(part["filename"].is_null() || part["filename"].is_string());
            assert!(part["file_url"].is_null() || part["file_url"].is_string());
        }
        "input_video" => assert!(part["video_url"].is_string()),
        other => panic!("unknown content type: {other}"),
    }
}

#[test]
fn builder_output_matches_the_response_schema() {
    let response = ResponseBuilder::new("resp_schema", "gpt-test")
        .completed_at(1_700_000_000)
        .instructions("instructions")
        .parallel_tool_calls(false)
        .temperature(0.7)
        .top_p(0.8)
        .presence_penalty(0.1)
        .frequency_penalty(0.2)
        .top_logprobs(2)
        .max_output_tokens(256)
        .max_tool_calls(4)
        .store(false)
        .background(true)
        .safety_identifier("user_1")
        .prompt_cache_key("cache_1")
        .usage(Usage::default())
        .add_output(ItemField::Message {
            id: "msg_1".to_owned(),
            status: MessageStatus::Completed,
            role: MessageRole::Assistant,
            content: vec![
                ContentPart::OutputText {
                    text: "hello".to_owned(),
                    annotations: Vec::new(),
                    logprobs: None,
                },
                ContentPart::Refusal {
                    refusal: "no".to_owned(),
                },
            ],
            phase: Some(respondi_protocol::Phase::Commentary),
        })
        .add_output(ItemField::FunctionCall {
            id: "fc_1".to_owned(),
            call_id: "call_1".to_owned(),
            name: "lookup".to_owned(),
            arguments: "{}".to_owned(),
            status: respondi_protocol::FunctionCallStatus::Completed,
        })
        .add_output(ItemField::Reasoning {
            id: "rs_1".to_owned(),
            content: None,
            summary: vec![ContentPart::SummaryText {
                text: "thinking".to_owned(),
            }],
            encrypted_content: None,
            format: None,
            model: None,
        })
        .build();

    let value = serde_json::to_value(&response).expect("serialize");
    assert_response_schema(&value);
}
