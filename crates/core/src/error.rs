//! Upstream and conversion errors.

use respondi_protocol::ProtocolError;

/// A failure while talking to an upstream provider.
#[derive(Debug, Clone, thiserror::Error)]
pub enum UpstreamError {
    /// The request cannot be represented for this provider.
    #[error("invalid request: {message}")]
    InvalidRequest {
        /// A human-readable explanation.
        message: String,
        /// The offending parameter, when known.
        param: Option<String>,
    },
    /// The provider returned a non-success HTTP status.
    #[error("upstream returned status {status}: {message}")]
    Status {
        /// The HTTP status the provider returned.
        status: u16,
        /// The provider's error code, when available.
        code: Option<String>,
        /// A human-readable explanation.
        message: String,
        /// The offending parameter, when available.
        param: Option<String>,
    },
    /// The provider did not answer in time.
    #[error("upstream request timed out")]
    Timeout,
    /// The provider could not be reached.
    #[error("upstream network error: {0}")]
    Network(String),
    /// The request uses a feature this provider does not support yet.
    #[error("unsupported request: {0}")]
    Unsupported(String),
    /// The provider returned a payload that could not be decoded.
    #[error("upstream protocol error: {0}")]
    Protocol(String),
    /// A configured transform failed.
    #[error("transform {name:?} failed: {message}")]
    Transform {
        /// The transform id.
        name: String,
        /// A human-readable explanation.
        message: String,
    },
    /// A configured request header is invalid.
    #[error("header {name:?} failed: {message}")]
    Headers {
        /// The header name.
        name: String,
        /// A human-readable explanation.
        message: String,
    },
}

impl UpstreamError {
    /// Build an invalid-request error.
    pub fn invalid(param: Option<&str>, message: impl Into<String>) -> Self {
        Self::InvalidRequest {
            message: message.into(),
            param: param.map(str::to_owned),
        }
    }

    /// Build an unsupported-feature error.
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported(message.into())
    }

    /// The HTTP status the gateway should return.
    pub fn http_status(&self) -> u16 {
        match self {
            Self::InvalidRequest { .. } | Self::Unsupported(_) => 400,
            Self::Status { status, .. } => match status {
                401 | 403 | 404 | 429 => *status,
                400..=499 => 400,
                _ => 500,
            },
            Self::Timeout => 504,
            Self::Network(_) | Self::Protocol(_) => 502,
            Self::Transform { .. } | Self::Headers { .. } => 500,
        }
    }

    /// The OpenResponses error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } | Self::Unsupported(_) => "invalid_request",
            Self::Status { status, code, .. } => match status {
                401 => "authentication_error",
                403 => "permission_denied",
                404 => "not_found",
                429 => "too_many_requests",
                400..=499 => "invalid_request",
                _ => match code.as_deref() {
                    Some("model_error") => "model_error",
                    _ => "server_error",
                },
            },
            Self::Timeout => "timeout",
            Self::Network(_)
            | Self::Protocol(_)
            | Self::Transform { .. }
            | Self::Headers { .. } => "server_error",
        }
    }

    /// The offending parameter, when known.
    pub fn param(&self) -> Option<&str> {
        match self {
            Self::InvalidRequest { param, .. } | Self::Status { param, .. } => param.as_deref(),
            _ => None,
        }
    }

    /// A human-readable message safe to return to clients.
    pub fn client_message(&self) -> String {
        match self {
            Self::InvalidRequest { message, .. }
            | Self::Status { message, .. }
            | Self::Network(message)
            | Self::Protocol(message) => message.clone(),
            Self::Timeout => "the upstream request timed out".to_owned(),
            Self::Unsupported(message) => message.clone(),
            Self::Transform { name, message } => {
                format!("transform {name:?} failed: {message}")
            }
            Self::Headers { name, message } => {
                format!("header {name:?} failed: {message}")
            }
        }
    }

    /// The provider's own error code, when available.
    pub fn upstream_code(&self) -> Option<&str> {
        match self {
            Self::Status { code, .. } => code.as_deref(),
            _ => None,
        }
    }
}

/// A failure while converting between the wire protocol and the IR.
#[derive(Debug, thiserror::Error)]
pub enum ConvertError {
    /// The request or response violated the protocol.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(status: u16) -> UpstreamError {
        UpstreamError::Status {
            status,
            code: None,
            message: String::new(),
            param: None,
        }
    }

    #[test]
    fn maps_upstream_statuses_to_documented_errors() {
        let cases = [
            (400, 400, "invalid_request"),
            (401, 401, "authentication_error"),
            (403, 403, "permission_denied"),
            (404, 404, "not_found"),
            (422, 400, "invalid_request"),
            (429, 429, "too_many_requests"),
            (500, 500, "server_error"),
            (503, 500, "server_error"),
        ];

        for (upstream, http, code) in cases {
            let error = status(upstream);
            assert_eq!(error.http_status(), http, "status {upstream}");
            assert_eq!(error.code(), code, "status {upstream}");
        }
    }

    #[test]
    fn maps_transport_failures_to_server_errors() {
        assert_eq!(UpstreamError::Timeout.http_status(), 504);
        assert_eq!(UpstreamError::Timeout.code(), "timeout");
        assert_eq!(UpstreamError::Network("boom".to_owned()).http_status(), 502);
        assert_eq!(
            UpstreamError::Network("boom".to_owned()).code(),
            "server_error"
        );
        assert_eq!(UpstreamError::Protocol("bad".to_owned()).http_status(), 502);
        assert_eq!(
            UpstreamError::Protocol("bad".to_owned()).code(),
            "server_error"
        );
    }

    #[test]
    fn maps_transform_failures_to_server_errors() {
        let error = UpstreamError::Transform {
            name: "effort".to_owned(),
            message: "produced no output".to_owned(),
        };
        assert_eq!(error.http_status(), 500);
        assert_eq!(error.code(), "server_error");
        assert!(error.client_message().contains("effort"));
    }

    #[test]
    fn preserves_model_errors_from_5xx_responses() {
        let error = UpstreamError::Status {
            status: 500,
            code: Some("model_error".to_owned()),
            message: "model failed".to_owned(),
            param: None,
        };
        assert_eq!(error.http_status(), 500);
        assert_eq!(error.code(), "model_error");
    }
}
