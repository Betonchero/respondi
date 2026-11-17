//! Model-id routing and response provenance.

use std::sync::Arc;

use respondi_core::Upstream as UpstreamTrait;
use respondi_protocol::{ResponseResource, StreamingEvent};
use serde_json::{Value, json};

/// A model id split at a configured upstream prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Qualified<'a> {
    /// The upstream name.
    pub(crate) name: String,
    /// The provider-native model id.
    pub(crate) model: &'a str,
}

/// Split `model` at the longest configured upstream prefix.
///
/// A prefix only matches at a `/` boundary, so an upstream named `openrouter`
/// matches `openrouter/anthropic/claude-sonnet` but not a model named
/// `openrouter-something`.
pub(crate) fn split_model<'a, I>(model: &'a str, names: I) -> Option<Qualified<'a>>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut best: Option<(usize, Qualified<'a>)> = None;
    for name in names {
        if name.is_empty() {
            continue;
        }
        let Some(rest) = model
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if best.as_ref().is_none_or(|(length, _)| name.len() > *length) {
            best = Some((
                name.len(),
                Qualified {
                    name: name.to_owned(),
                    model: rest,
                },
            ));
        }
    }
    best.map(|(_, qualified)| qualified)
}

/// One request's resolved upstream and provider-native model.
#[derive(Clone)]
pub(crate) struct Resolved {
    /// The configured upstream name.
    pub(crate) name: String,
    /// The provider-native model id sent to the adapter.
    pub(crate) model: String,
    /// The client-facing model id, with the upstream prefix.
    pub(crate) qualified_model: String,
    /// The selected upstream.
    pub(crate) upstream: Arc<dyn UpstreamTrait>,
    /// How many upstreams are configured.
    pub(crate) upstream_count: usize,
}

impl Resolved {
    /// The client-facing model for a response served by this upstream.
    pub(crate) fn display_model(&self, served: &str) -> String {
        if self.upstream_count > 1 {
            format!("{}/{}", self.name, served)
        } else {
            served.to_owned()
        }
    }
}

/// The gateway extension values recorded under `metadata.respondi`.
pub(crate) struct Provenance<'a> {
    /// The model the client asked for, as it was written.
    pub(crate) requested_model: &'a str,
    /// The provider-native model that served the response.
    pub(crate) served_model: &'a str,
    /// The upstream name.
    pub(crate) upstream: &'a str,
}

impl Provenance<'_> {
    fn value(&self) -> String {
        json!({
            "requested_model": self.requested_model,
            "served_model": self.served_model,
            "upstream": self.upstream,
        })
        .to_string()
    }

    /// Add the provenance object unless the client already set the key.
    pub(crate) fn apply(&self, response: &mut ResponseResource) {
        let Value::Object(metadata) = &mut response.metadata else {
            return;
        };
        metadata
            .entry("respondi".to_owned())
            .or_insert_with(|| Value::String(self.value()));
    }
}

/// The response snapshot carried by an event, when it has one.
pub(crate) fn response_mut(event: &mut StreamingEvent) -> Option<&mut ResponseResource> {
    match event {
        StreamingEvent::ResponseCreated { response, .. }
        | StreamingEvent::ResponseQueued { response, .. }
        | StreamingEvent::ResponseInProgress { response, .. }
        | StreamingEvent::ResponseCompleted { response, .. }
        | StreamingEvent::ResponseFailed { response, .. }
        | StreamingEvent::ResponseIncomplete { response, .. } => Some(response.as_mut()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_at_a_slash_boundary() {
        let split = split_model("openrouter/anthropic/claude-sonnet", ["openrouter", "open"]);

        assert_eq!(
            split,
            Some(Qualified {
                name: "openrouter".to_owned(),
                model: "anthropic/claude-sonnet",
            })
        );
        assert!(split_model("openrouter-something/model", ["openrouter"]).is_none());
        assert!(split_model("openrouter/", ["openrouter"]).is_none());
    }

    #[test]
    fn prefers_the_longest_prefix() {
        let split = split_model("openrouter-v2/model", ["openrouter", "openrouter-v2"]);

        assert_eq!(
            split,
            Some(Qualified {
                name: "openrouter-v2".to_owned(),
                model: "model",
            })
        );
    }

    #[test]
    fn provenance_keeps_client_metadata() {
        let mut response: ResponseResource = serde_json::from_value(serde_json::json!({
            "id": "resp_1",
            "object": "response",
            "created_at": 0,
            "status": "completed",
            "model": "openai/gpt-test",
            "output": [],
            "tools": [],
            "tool_choice": "auto",
            "truncation": "disabled",
            "parallel_tool_calls": true,
            "text": {"format": {"type": "text"}},
            "top_p": 1.0,
            "presence_penalty": 0.0,
            "frequency_penalty": 0.0,
            "top_logprobs": 0,
            "temperature": 1.0,
            "store": false,
            "background": false,
            "service_tier": "default",
            "metadata": {"client": "value"}
        }))
        .expect("response");

        Provenance {
            requested_model: "openai/gpt-test",
            served_model: "gpt-test",
            upstream: "openai",
        }
        .apply(&mut response);

        assert_eq!(response.metadata["client"], "value");
        let provenance: Value =
            serde_json::from_str(response.metadata["respondi"].as_str().expect("string"))
                .expect("json");
        assert_eq!(provenance["requested_model"], "openai/gpt-test");
        assert_eq!(provenance["served_model"], "gpt-test");
        assert_eq!(provenance["upstream"], "openai");
    }

    #[test]
    fn provenance_does_not_replace_a_client_value() {
        let mut response: ResponseResource = serde_json::from_value(serde_json::json!({
            "id": "resp_1",
            "object": "response",
            "created_at": 0,
            "status": "completed",
            "model": "gpt-test",
            "output": [],
            "tools": [],
            "tool_choice": "auto",
            "truncation": "disabled",
            "parallel_tool_calls": true,
            "text": {"format": {"type": "text"}},
            "top_p": 1.0,
            "presence_penalty": 0.0,
            "frequency_penalty": 0.0,
            "top_logprobs": 0,
            "temperature": 1.0,
            "store": false,
            "background": false,
            "service_tier": "default",
            "metadata": {"respondi": "client"}
        }))
        .expect("response");

        Provenance {
            requested_model: "gpt-test",
            served_model: "gpt-test",
            upstream: "default",
        }
        .apply(&mut response);

        assert_eq!(response.metadata["respondi"], "client");
    }
}
