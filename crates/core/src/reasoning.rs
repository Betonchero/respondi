//! Reasoning replay policy shared by adapters.

/// How an upstream labels and replays encrypted reasoning.
///
/// The default is [`ReasoningFormat::Disabled`]: raw reasoning text is
/// replayed, encrypted content is not. Aggregators that report a dialect per
/// item opt into [`ReasoningFormat::Infer`], and a direct provider can declare
/// the exact dialect it mints with [`ReasoningFormat::Fixed`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ReasoningFormat {
    /// Drop encrypted reasoning and replay only raw traces.
    #[default]
    Disabled,
    /// Keep the upstream-provided dialect, inferring one from a bare blob.
    Infer,
    /// Stamp and accept this exact dialect.
    Fixed(String),
}

impl ReasoningFormat {
    /// Build the policy from the configured value.
    ///
    /// `None` disables encrypted replay, `"infer"` keeps per-item detection,
    /// and any other value is a fixed dialect.
    pub fn from_config(value: Option<&str>) -> Self {
        match value {
            None => Self::Disabled,
            Some("infer") => Self::Infer,
            Some(value) => Self::Fixed(value.to_owned()),
        }
    }

    /// The literal dialect this policy stamps, if it names one.
    pub fn fixed(&self) -> Option<&str> {
        match self {
            Self::Fixed(value) => Some(value),
            Self::Disabled | Self::Infer => None,
        }
    }

    /// Whether this policy preserves and infers the provider's own dialect.
    pub fn is_infer(&self) -> bool {
        matches!(self, Self::Infer)
    }

    /// Whether an item's dialect authorizes replaying its encrypted content.
    pub fn accepts(&self, format: Option<&str>) -> bool {
        match self {
            Self::Disabled => false,
            Self::Infer => format.is_some_and(|value| !value.is_empty() && value != "unknown"),
            Self::Fixed(value) => format == Some(value.as_str()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_configured_values() {
        assert_eq!(
            ReasoningFormat::from_config(None),
            ReasoningFormat::Disabled
        );
        assert_eq!(
            ReasoningFormat::from_config(Some("infer")),
            ReasoningFormat::Infer
        );
        assert_eq!(
            ReasoningFormat::from_config(Some("openai-responses-v1")),
            ReasoningFormat::Fixed("openai-responses-v1".to_owned())
        );
    }

    #[test]
    fn only_a_matching_fixed_dialect_is_accepted() {
        let fixed = ReasoningFormat::Fixed("openai-responses-v1".to_owned());
        assert!(fixed.accepts(Some("openai-responses-v1")));
        assert!(!fixed.accepts(Some("anthropic-claude-v1")));
        assert!(!fixed.accepts(None));

        assert!(!ReasoningFormat::Disabled.accepts(Some("openai-responses-v1")));

        let infer = ReasoningFormat::Infer;
        assert!(infer.accepts(Some("bedrock-openai-responses-v1")));
        assert!(!infer.accepts(Some("unknown")));
        assert!(!infer.accepts(Some("")));
        assert!(!infer.accepts(None));
    }
}
