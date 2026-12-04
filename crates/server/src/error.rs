//! Structured API errors.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use respondi_core::UpstreamError;
use respondi_protocol::{ProtocolError, WebSocketErrorEvent};
use serde_json::{Value, json};

/// A copy of the error carried by a response for the dashboard log.
#[derive(Debug, Clone)]
pub struct ApiErrorInfo {
    /// The machine-readable error code.
    pub code: String,
    /// The human-readable error message.
    pub message: String,
}

/// An error returned to a client in the OpenResponses error envelope.
#[derive(Debug, Clone)]
pub struct ApiError {
    status: StatusCode,
    type_: &'static str,
    code: String,
    message: String,
    param: Option<String>,
}

impl ApiError {
    /// A malformed or semantically invalid request.
    pub fn invalid(param: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            type_: "invalid_request_error",
            code: "invalid_request".to_owned(),
            message: message.into(),
            param: param.map(str::to_owned),
        }
    }

    /// A request body larger than the configured limit.
    pub fn payload_too_large(limit: usize) -> Self {
        Self {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            type_: "invalid_request_error",
            code: "invalid_request".to_owned(),
            message: format!("request body exceeds the {limit} byte limit"),
            param: None,
        }
    }

    /// A missing or incorrect client bearer token.
    pub fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            type_: "invalid_request_error",
            code: "invalid_request".to_owned(),
            message: "missing or invalid authorization bearer token".to_owned(),
            param: None,
        }
    }

    /// A request whose content type is not JSON.
    pub fn unsupported_media_type() -> Self {
        Self {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            type_: "invalid_request_error",
            code: "invalid_request".to_owned(),
            message: "request content type must be application/json".to_owned(),
            param: None,
        }
    }

    /// The gateway is already handling as many requests as it allows.
    pub fn too_many_requests() -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            type_: "too_many_requests_error",
            code: "too_many_requests".to_owned(),
            message: "the gateway is at its concurrency limit; retry later".to_owned(),
            param: None,
        }
    }

    /// A previous response was referenced but is not available.
    pub fn previous_response_not_found(id: Option<&str>) -> Self {
        let message = match id {
            Some(id) => format!(
                "previous response {id:?} was not found; the gateway has no stored response with that id"
            ),
            None => "previous_response_id requires a response store".to_owned(),
        };
        Self {
            status: StatusCode::BAD_REQUEST,
            type_: "invalid_request_error",
            code: "previous_response_not_found".to_owned(),
            message,
            param: Some("previous_response_id".to_owned()),
        }
    }

    /// A WebSocket connection outlived the configured limit.
    pub fn websocket_connection_limit() -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            type_: "invalid_request_error",
            code: "websocket_connection_limit_reached".to_owned(),
            message: "the WebSocket connection reached its lifetime limit; open a new connection"
                .to_owned(),
            param: None,
        }
    }

    /// A deferred feature was requested explicitly.
    pub fn not_implemented(feature: &str) -> Self {
        Self {
            status: StatusCode::NOT_IMPLEMENTED,
            type_: "invalid_request_error",
            code: "not_implemented".to_owned(),
            message: format!("{feature} is not implemented in this version"),
            param: None,
        }
    }

    /// An unexpected internal failure.
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            type_: "server_error",
            code: "server_error".to_owned(),
            message: message.into(),
            param: None,
        }
    }

    /// The machine-readable error code.
    #[cfg(test)]
    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    /// The WebSocket error envelope for this failure.
    pub(crate) fn websocket_event(&self) -> WebSocketErrorEvent {
        WebSocketErrorEvent::new(
            self.status.as_u16(),
            Some(self.type_),
            self.code.clone(),
            self.message.clone(),
            self.param.clone(),
        )
    }
}

impl From<ProtocolError> for ApiError {
    fn from(error: ProtocolError) -> Self {
        Self::invalid(error.param(), error.message())
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        Self::invalid(None, format!("invalid JSON body: {error}"))
    }
}

impl From<UpstreamError> for ApiError {
    fn from(error: UpstreamError) -> Self {
        let status = StatusCode::from_u16(error.http_status()).unwrap_or(StatusCode::BAD_GATEWAY);
        let type_ = match status.as_u16() {
            400 | 422 => "invalid_request_error",
            401 => "authentication_error",
            403 => "permission_error",
            404 => "not_found_error",
            429 => "too_many_requests_error",
            _ => "server_error",
        };
        Self {
            status,
            type_,
            code: error.code().to_owned(),
            message: error.client_message(),
            param: error.param().map(str::to_owned),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let info = ApiErrorInfo {
            code: self.code.clone(),
            message: self.message.clone(),
        };
        let error: Value = json!({
            "error": {
                "type": self.type_,
                "code": self.code,
                "message": self.message,
                "param": self.param,
            }
        });
        let mut response = (self.status, Json(error)).into_response();
        response.extensions_mut().insert(info);
        response
    }
}
