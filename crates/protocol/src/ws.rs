//! WebSocket transport wire types.
//!
//! A WebSocket connection is a transport for the same response model: the
//! client sends a `response.create` event, the server replies with the
//! streaming events from [`crate::events`], one JSON object per text frame, and
//! failures use the error envelope below instead of an HTTP status line.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ProtocolError;
use crate::events::{ErrorPayload, StreamingEvent};
use crate::request::CreateResponseBody;

/// The only client event type defined by the specification.
pub const RESPONSE_CREATE: &str = "response.create";

/// HTTP/SSE-only fields that must not appear in a WebSocket create event.
const DISALLOWED_FIELDS: [&str; 3] = ["stream", "stream_options", "background"];

/// The error envelope returned for a failed WebSocket turn.
///
/// The spec requires one of these per failure, with an HTTP-style `status` and
/// a machine-readable `error.code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSocketErrorEvent {
    /// The event type, always `error`.
    #[serde(rename = "type")]
    pub type_: String,
    /// The HTTP-style status code for the failure.
    pub status: u16,
    /// The error payload.
    pub error: WebSocketError,
}

/// The payload of a [`WebSocketErrorEvent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSocketError {
    /// The error type, when one is known.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    /// The machine-readable error code.
    pub code: String,
    /// The human-readable error message.
    pub message: String,
    /// The parameter associated with the error, when known.
    #[serde(default)]
    pub param: Option<String>,
}

impl WebSocketErrorEvent {
    /// Build an error envelope from its parts.
    pub fn new(
        status: u16,
        error_type: Option<&str>,
        code: impl Into<String>,
        message: impl Into<String>,
        param: Option<String>,
    ) -> Self {
        Self {
            type_: "error".to_owned(),
            status,
            error: WebSocketError {
                type_: error_type.map(str::to_owned),
                code: code.into(),
                message: message.into(),
                param,
            },
        }
    }

    /// Build an error envelope from a streaming error payload.
    pub fn from_payload(status: u16, error: &ErrorPayload) -> Self {
        Self::new(
            status,
            Some(&error.type_),
            error
                .code
                .clone()
                .unwrap_or_else(|| "server_error".to_owned()),
            error.message.clone(),
            error.param.clone(),
        )
    }
}

/// Parse one client frame into a response-create body.
///
/// The `type` discriminator is consumed here, so it never reaches the request
/// body's forward-compatibility `extra` map. Transport-specific fields are
/// rejected by presence, as the specification requires.
pub fn parse_response_create(value: Value) -> Result<CreateResponseBody, ProtocolError> {
    let Value::Object(mut object) = value else {
        return Err(ProtocolError::invalid(
            None,
            "WebSocket client messages must be JSON objects",
        ));
    };

    match object.get("type").and_then(Value::as_str) {
        Some(RESPONSE_CREATE) => {}
        Some(other) => {
            return Err(ProtocolError::invalid(
                Some("type"),
                format!("unsupported WebSocket event type {other:?}; expected {RESPONSE_CREATE:?}"),
            ));
        }
        None => {
            return Err(ProtocolError::invalid(
                Some("type"),
                format!("WebSocket client messages need a type of {RESPONSE_CREATE:?}"),
            ));
        }
    }

    for field in DISALLOWED_FIELDS {
        if object.contains_key(field) {
            return Err(ProtocolError::invalid(
                Some(field),
                format!("{field} must not be sent in a WebSocket response.create message"),
            ));
        }
    }

    object.remove("type");
    serde_json::from_value(Value::Object(object)).map_err(ProtocolError::from)
}

/// Encode one streaming event as a WebSocket text frame.
///
/// This is the same JSON payload an SSE frame carries after its `data:` line.
pub fn encode_event_message(event: &StreamingEvent) -> Result<String, serde_json::Error> {
    serde_json::to_string(event)
}

/// Collect the request body of a create event from a JSON object.
///
/// Used before validation so a failed turn can still evict the
/// `previous_response_id` it referenced, even when another field is invalid.
pub fn referenced_previous_response_id(object: &Map<String, Value>) -> Option<String> {
    object
        .get("previous_response_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::events::ErrorPayload;

    #[test]
    fn accepts_a_response_create_event() {
        let body = parse_response_create(json!({
            "type": "response.create",
            "model": "test",
            "store": false,
            "input": "hello",
        }))
        .expect("body");

        assert_eq!(body.model.as_deref(), Some("test"));
        assert_eq!(body.store, Some(false));
        assert!(body.extra.is_empty(), "type must not reach the extra map");
    }

    #[test]
    fn preserves_unknown_fields() {
        let body = parse_response_create(json!({
            "type": "response.create",
            "future_field": {"nested": true},
        }))
        .expect("body");

        assert_eq!(body.extra["future_field"], json!({"nested": true}));
    }

    #[test]
    fn requires_the_response_create_type() {
        let missing = parse_response_create(json!({"input": "hello"})).expect_err("missing type");
        assert_eq!(missing.param(), Some("type"));

        let wrong = parse_response_create(json!({"type": "response.cancel"}))
            .expect_err("unsupported type");
        assert_eq!(wrong.param(), Some("type"));
    }

    #[test]
    fn rejects_transport_specific_fields() {
        for field in DISALLOWED_FIELDS {
            let error = parse_response_create(json!({
                "type": "response.create",
                field: true,
            }))
            .expect_err(field);
            assert_eq!(error.param(), Some(field), "field {field}");
        }
    }

    #[test]
    fn rejects_non_object_frames() {
        let error = parse_response_create(json!("response.create")).expect_err("not an object");
        assert_eq!(error.param(), None);
    }

    #[test]
    fn error_envelopes_carry_a_status_and_code() {
        let event = WebSocketErrorEvent::new(
            400,
            Some("invalid_request_error"),
            "previous_response_not_found",
            "previous response was not found",
            Some("previous_response_id".to_owned()),
        );
        let value = serde_json::to_value(&event).expect("serialize");

        assert_eq!(
            value,
            json!({
                "type": "error",
                "status": 400,
                "error": {
                    "type": "invalid_request_error",
                    "code": "previous_response_not_found",
                    "message": "previous response was not found",
                    "param": "previous_response_id",
                }
            })
        );
    }

    #[test]
    fn error_envelopes_from_streaming_payloads_keep_the_code() {
        let payload = ErrorPayload::new(
            "server_error",
            Some("server_error".to_owned()),
            "upstream failed",
            None,
        );
        let event = WebSocketErrorEvent::from_payload(500, &payload);
        assert_eq!(event.status, 500);
        assert_eq!(event.error.code, "server_error");
        assert_eq!(event.error.param, None);
    }

    #[test]
    fn event_messages_match_the_sse_data_payload() {
        let event = StreamingEvent::Error {
            sequence_number: 3,
            error: ErrorPayload::new("server_error", None, "boom", None),
        };
        let message = encode_event_message(&event).expect("message");
        let frame = crate::sse::encode_event(&event).expect("frame");
        let data = frame
            .lines()
            .find_map(|line| line.strip_prefix("data: "))
            .expect("data line");

        assert_eq!(message, data);
    }

    #[test]
    fn referenced_previous_response_id_reads_the_raw_object() {
        let value = json!({"previous_response_id": "resp_1", "temperature": 9.0});
        let object = value.as_object().expect("object");
        assert_eq!(
            referenced_previous_response_id(object).as_deref(),
            Some("resp_1")
        );
    }
}
