//! Structured API errors.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use respondi_core::UpstreamError;
use respondi_protocol::ProtocolError;
use serde_json::{Value, json};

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
        let error: Value = json!({
            "error": {
                "type": self.type_,
                "code": self.code,
                "message": self.message,
                "param": self.param,
            }
        });
        (self.status, Json(error)).into_response()
    }
}
