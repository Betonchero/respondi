//! Structured protocol errors.

/// A failure while parsing or validating an OpenResponses payload.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// The payload is syntactically valid JSON but violates the contract.
    #[error("invalid request: {message}")]
    Invalid {
        /// The offending parameter, when it can be identified.
        param: Option<String>,
        /// A human-readable explanation.
        message: String,
    },
    /// The payload was not valid JSON for the target type.
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

impl ProtocolError {
    /// Build a structured `invalid_request` error.
    pub fn invalid(param: Option<&str>, message: impl Into<String>) -> Self {
        Self::Invalid {
            param: param.map(str::to_owned),
            message: message.into(),
        }
    }

    /// The machine-readable error code.
    pub fn code(&self) -> &'static str {
        "invalid_request"
    }

    /// The offending parameter, when known.
    pub fn param(&self) -> Option<&str> {
        match self {
            Self::Invalid { param, .. } => param.as_deref(),
            Self::Json(_) => None,
        }
    }

    /// A human-readable explanation.
    pub fn message(&self) -> String {
        match self {
            Self::Invalid { message, .. } => message.clone(),
            Self::Json(error) => error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_errors_carry_a_param() {
        let error = ProtocolError::invalid(Some("temperature"), "out of range");
        assert_eq!(error.code(), "invalid_request");
        assert_eq!(error.param(), Some("temperature"));
        assert_eq!(error.message(), "out of range");
    }
}
