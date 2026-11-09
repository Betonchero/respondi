//! Server-sent-event framing.

use crate::events::StreamingEvent;

/// The optional sentinel that closes an SSE stream.
pub const DONE_FRAME: &str = "data: [DONE]\n\n";

/// Encode one streaming event as an SSE frame.
pub fn encode_event(event: &StreamingEvent) -> Result<String, serde_json::Error> {
    let data = serde_json::to_string(event)?;
    Ok(encode_frame(event.event_type(), &data))
}

/// Encode a named SSE frame from a JSON payload.
pub fn encode_frame(event_type: &str, data: &str) -> String {
    format!("event: {event_type}\ndata: {data}\n\n")
}

/// Whether an SSE data payload is the `[DONE]` sentinel.
pub fn is_done(data: &str) -> bool {
    data.trim() == "[DONE]"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::{ResponseObject, ResponseStatus, Truncation};
    use crate::params::{TextField, TextFormat};
    use crate::response::ResponseResource;
    use crate::tools::ToolChoice;

    fn response() -> ResponseResource {
        ResponseResource {
            id: "resp_1".to_owned(),
            object: ResponseObject::Response,
            created_at: 1,
            completed_at: None,
            status: ResponseStatus::InProgress,
            incomplete_details: None,
            model: "test".to_owned(),
            previous_response_id: None,
            instructions: None,
            output: Vec::new(),
            error: None,
            tools: Vec::new(),
            tool_choice: ToolChoice::default(),
            truncation: Truncation::default(),
            parallel_tool_calls: true,
            text: TextField {
                format: TextFormat::Text,
                verbosity: None,
            },
            top_p: 1.0,
            presence_penalty: 0.0,
            frequency_penalty: 0.0,
            top_logprobs: 0,
            temperature: 1.0,
            reasoning: None,
            usage: None,
            max_output_tokens: None,
            max_tool_calls: None,
            store: true,
            background: false,
            service_tier: "default".to_owned(),
            metadata: serde_json::json!({}),
            safety_identifier: None,
            prompt_cache_key: None,
        }
    }

    #[test]
    fn frames_have_event_and_data_lines() {
        let event = StreamingEvent::ResponseCreated {
            sequence_number: 0,
            response: Box::new(response()),
        };
        let frame = encode_event(&event).expect("frame");
        assert!(frame.starts_with("event: response.created\ndata: {"));
        assert!(frame.ends_with("\n\n"));
    }

    #[test]
    fn done_sentinel_is_recognized() {
        assert!(is_done("[DONE]"));
        assert!(is_done(" [DONE]\n"));
        assert!(!is_done("{}"));
    }
}
