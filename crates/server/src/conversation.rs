//! Shared conversation state helpers for HTTP and WebSocket transports.

use std::collections::HashSet;
use std::sync::Arc;

use respondi_core::convert;
use respondi_ir::Item;
use respondi_protocol::{ResponseResource, StreamingEvent};
use respondi_store::{Store, StoredTurn};
use tracing::warn;

/// The resolved items a continuation request should see.
pub(crate) fn history(turn: StoredTurn) -> Vec<Item> {
    let mut items = turn.input;
    items.extend(turn.output);
    items
}

/// Snapshot one completed turn for storage.
pub(crate) fn turn(
    response: &ResponseResource,
    input: Vec<Item>,
    parent_id: Option<String>,
    upstream: String,
    model: String,
) -> StoredTurn {
    StoredTurn {
        id: response.id.clone(),
        created_at: response.created_at,
        parent_id,
        upstream: Some(upstream),
        model: Some(model),
        input,
        output: convert::items_from_protocol(&response.output),
    }
}

/// The upstream and native model a stored turn was served by.
pub(crate) fn route_hint(turn: &StoredTurn) -> Option<(String, String)> {
    Some((turn.upstream.clone()?, turn.model.clone()?))
}

/// Persist a turn when a store is configured. A failure is logged and reported
/// as `false` so a valid model response is never discarded.
pub(crate) async fn persist(store: Option<&Arc<dyn Store>>, turn: StoredTurn) -> bool {
    let Some(store) = store else {
        return false;
    };
    match store.put(turn).await {
        Ok(()) => true,
        Err(error) => {
            warn!(error = %error, "failed to persist response turn");
            false
        }
    }
}

/// The terminal response in an assembled event, when this is the last event.
pub(crate) fn terminal_response_mut(event: &mut StreamingEvent) -> Option<&mut ResponseResource> {
    match event {
        StreamingEvent::ResponseCompleted { response, .. }
        | StreamingEvent::ResponseIncomplete { response, .. } => Some(response.as_mut()),
        _ => None,
    }
}

/// Whether every tool result refers to a call present in the conversation.
///
/// A provider may accept an orphan result, but the turn is still invalid: the
/// model asked for nothing this result could answer. Failing here makes the
/// spec's eviction behaviour deterministic across providers.
pub(crate) fn tool_outputs_resolve(items: &[Item]) -> bool {
    let calls: HashSet<&str> = items
        .iter()
        .filter_map(|item| match item {
            Item::ToolCall(call) => Some(call.call_id.as_str()),
            _ => None,
        })
        .collect();

    items.iter().all(|item| match item {
        Item::ToolOutput(output) => calls.contains(output.call_id.as_str()),
        _ => true,
    })
}
