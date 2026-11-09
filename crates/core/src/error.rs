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
                429 => 429,
                404 => 404,
                400..=499 => 400,
                _ => 500,
            },
            Self::Timeout => 504,
            Self::Network(_) | Self::Protocol(_) => 502,
        }
    }

    /// The OpenResponses error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } | Self::Unsupported(_) => "invalid_request",
            Self::Status { status, .. } => match status {
                429 => "too_many_requests",
                404 => "not_found",
                400..=499 => "invalid_request",
                _ => "server_error",
            },
            Self::Timeout => "timeout",
            Self::Network(_) | Self::Protocol(_) => "server_error",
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
