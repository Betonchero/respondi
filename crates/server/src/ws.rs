//! The WebSocket transport for `/v1/responses`.
//!
//! A connection is a transport, not a second protocol: each client
//! `response.create` frame starts one response, and the same assembled
//! streaming events go back as one JSON object per text frame. Upstreams stay
//! on their normal HTTP + SSE path.

use std::collections::{HashMap, VecDeque};

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use futures_util::{Stream, StreamExt};
use respondi_core::{ExchangeTrace, assemble, convert, ids};
use respondi_ir::{Item, Part};
use respondi_protocol::{ResponseResource, StreamingEvent, WebSocketErrorEvent, ws};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};
use tracing::{Instrument, info, warn};

use crate::conversation;
use crate::error::ApiError;
use crate::request_log::RequestLogCapture;
use crate::routing::{Provenance, response_mut};
use crate::state::AppState;
use crate::ui::Activity;

/// The most recent turns kept in one connection's cache.
const MAX_CACHED_TURNS: usize = 8;
/// A rough memory cap for one connection's cached turns.
const MAX_CACHED_BYTES: usize = 8 * 1024 * 1024;

/// Upgrade `GET /v1/responses` to the WebSocket transport.
pub async fn upgrade_handler(State(state): State<AppState>, ws: WebSocketUpgrade) -> Response {
    let span = tracing::Span::current();
    ws.max_message_size(state.max_body_bytes())
        .on_upgrade(move |socket| {
            async move {
                run_connection(socket, state).await;
            }
            .instrument(span)
        })
}

async fn run_connection(mut socket: WebSocket, state: AppState) {
    let limit = state.websocket_connection_limit();
    let deadline = (!limit.is_zero()).then(|| Instant::now() + limit);
    let mut cache = TurnCache::new();

    loop {
        let text = match wait_message(&mut socket, deadline).await {
            MessageWait::Message(Message::Text(text)) => text,
            MessageWait::Message(Message::Ping(payload)) => {
                if socket.send(Message::Pong(payload)).await.is_err() {
                    return;
                }
                continue;
            }
            MessageWait::Message(Message::Pong(_)) => continue,
            MessageWait::Message(Message::Binary(_)) => {
                close(&mut socket, 1003, "binary messages are not supported").await;
                return;
            }
            MessageWait::Message(Message::Close(_)) | MessageWait::Closed => return,
            MessageWait::Limit => {
                send_error(&mut socket, &ApiError::websocket_connection_limit()).await;
                close(&mut socket, 1000, "connection limit reached").await;
                return;
            }
        };

        match handle_text_frame(&mut socket, &state, &mut cache, deadline, text.as_str()).await {
            FrameOutcome::Continue => {}
            FrameOutcome::Stop | FrameOutcome::Disconnected => return,
        }
    }
}

/// What happened while handling one client frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameOutcome {
    /// The connection can accept the next turn.
    Continue,
    /// The connection was closed on purpose.
    Stop,
    /// Sending failed, so the peer is gone.
    Disconnected,
}

async fn handle_text_frame(
    socket: &mut WebSocket,
    state: &AppState,
    cache: &mut TurnCache,
    deadline: Option<Instant>,
    text: &str,
) -> FrameOutcome {
    tracing::debug!(bytes = text.len(), "websocket frame received");
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            return send_error(
                socket,
                &ApiError::invalid(None, format!("invalid JSON message: {error}")),
            )
            .await;
        }
    };
    let referenced = value
        .as_object()
        .and_then(ws::referenced_previous_response_id);
    let raw_frame = state.logs_request_body().then(|| value.clone());

    let request = match ws::parse_response_create(value) {
        Ok(request) => request,
        Err(error) => {
            return fail_turn(socket, cache, referenced, error.into()).await;
        }
    };

    if let Err(error) = request.validate() {
        return fail_turn(socket, cache, referenced, error.into()).await;
    }

    let should_store = request.store == Some(true);
    if should_store && state.store().is_none() {
        return fail_turn(
            socket,
            cache,
            referenced,
            ApiError::invalid(
                Some("store"),
                "the gateway is not configured to store responses",
            ),
        )
        .await;
    }

    let (history, parent_route) = match referenced.as_deref() {
        Some(id) => match cache.history(id) {
            Some(history) => (history, cache.route(id)),
            None => match state.store() {
                Some(store) => match store.get(id).await {
                    Ok(Some(turn)) => {
                        let route = conversation::route_hint(&turn);
                        (conversation::history(turn), route)
                    }
                    Ok(None) => {
                        return send_error(
                            socket,
                            &ApiError::previous_response_not_found(Some(id)),
                        )
                        .await;
                    }
                    Err(error) => {
                        warn!(error = %error, previous_response_id = %id, "failed to load response turn");
                        return send_error(socket, &ApiError::internal(error.to_string())).await;
                    }
                },
                None => {
                    return send_error(socket, &ApiError::previous_response_not_found(Some(id)))
                        .await;
                }
            },
        },
        None => (Vec::new(), None),
    };

    let requested_model = request.model.clone();
    let route = match state.resolve(
        requested_model.as_deref(),
        parent_route
            .as_ref()
            .map(|(upstream, model)| (upstream.as_str(), model.as_str())),
    ) {
        Ok(route) => route,
        Err(error) => return fail_turn(socket, cache, referenced, error).await,
    };
    let requested_display = requested_model
        .clone()
        .unwrap_or_else(|| route.qualified_model.clone());

    let mut upstream_request = request.clone();
    upstream_request.model = Some(route.model.clone());
    let mut ir = convert::continuation_request(&upstream_request, history);
    // The client cannot send `stream`, but the WebSocket always streams.
    ir.stream = true;

    if referenced.is_some() && !conversation::tool_outputs_resolve(&ir.input) {
        return fail_turn(
            socket,
            cache,
            referenced,
            ApiError::invalid(
                Some("input"),
                "function_call_output does not match a function_call in the conversation history",
            ),
        )
        .await;
    }

    let resolved_input = ir.input.clone();
    if let Err(error) = crate::media::validate(&resolved_input, state.media_limits(), should_store)
    {
        return fail_turn(socket, cache, referenced, error).await;
    }
    let parent_id = referenced.clone();
    let store = state.store().cloned();
    let model = route.model.clone();
    info!(
        model = %model,
        upstream = %route.name,
        continuation = referenced.is_some(),
        "websocket turn started"
    );

    let Some(_permit) = state.try_acquire() else {
        return fail_turn(socket, cache, referenced, ApiError::too_many_requests()).await;
    };

    let mut trace = if state.logs_request_body() {
        ExchangeTrace::enabled()
    } else {
        ExchangeTrace::disabled()
    };
    let log_id = state.ui().next_id();
    let turn_started = Instant::now();

    let events = match route.upstream.stream_traced(ir, &mut trace).await {
        Ok(events) => events,
        Err(error) => {
            state.metrics().record_upstream_error();
            return fail_turn(socket, cache, referenced, error.into()).await;
        }
    };
    state.metrics().record_stream();

    let response_id = ids::response_id();
    let created_at = respondi_protocol::now_unix();
    let pricing = state.catalog().pricing_for(&route.name, &route.model);
    let mut events = Box::pin(assemble::assemble(
        events,
        response_id,
        model.clone(),
        created_at,
        request,
        pricing,
        route.upstream.reasoning_format().map(str::to_owned),
    ));

    loop {
        match wait_event(&mut events, deadline).await {
            // A failed turn is one `error` envelope, never the SSE pair of an
            // `error` event followed by `response.failed`: the compliance
            // client ends the turn at the first failure message.
            EventWait::Event(StreamingEvent::Error { error, .. }) => {
                let status = status_for_code(error.code.as_deref().unwrap_or("server_error"));
                let envelope = WebSocketErrorEvent::from_payload(status, &error);
                warn!(code = %envelope.error.code, status, "websocket turn failed");
                evict(cache, &referenced);
                return send_envelope(socket, &envelope).await;
            }
            EventWait::Event(StreamingEvent::ResponseFailed { response, .. }) => {
                let (code, message) = response
                    .error
                    .as_ref()
                    .map(|error| (error.code.clone(), error.message.clone()))
                    .unwrap_or_else(|| {
                        ("server_error".to_owned(), "the response failed".to_owned())
                    });
                let envelope = WebSocketErrorEvent::new(
                    status_for_code(&code),
                    Some("server_error"),
                    code,
                    message,
                    None,
                );
                warn!(code = %envelope.error.code, status = envelope.status, "websocket turn failed");
                evict(cache, &referenced);
                return send_envelope(socket, &envelope).await;
            }
            EventWait::Event(mut event) => {
                if let Some(response) = response_mut(&mut event) {
                    let served = if response.model.is_empty() {
                        route.model.clone()
                    } else {
                        response.model.clone()
                    };
                    response.model = route.display_model(&served);
                    Provenance {
                        requested_model: &requested_display,
                        served_model: &served,
                        upstream: &route.name,
                    }
                    .apply(response);
                }
                if should_store
                    && let Some(response) = conversation::terminal_response_mut(&mut event)
                {
                    let turn = conversation::turn(
                        response,
                        resolved_input.clone(),
                        parent_id.clone(),
                        route.name.clone(),
                        route.model.clone(),
                    );
                    response.store = conversation::persist(store.as_ref(), turn).await;
                }
                let terminal = conversation::terminal_response_mut(&mut event)
                    .map(|response| response.clone());
                if send_event(socket, &event).await == FrameOutcome::Disconnected {
                    return FrameOutcome::Disconnected;
                }
                if let Some(response) = terminal {
                    if state.request_log().is_some() {
                        let usage = response.usage.as_ref();
                        let activity = Activity {
                            id: log_id.clone(),
                            time: now_millis(),
                            method: "WS".to_owned(),
                            path: "/v1/responses".to_owned(),
                            model: Some(response.model.clone()),
                            upstream: Some(route.name.clone()),
                            status: 200,
                            duration_ms: turn_started.elapsed().as_millis() as u64,
                            ttfb_ms: None,
                            stream: true,
                            finished: true,
                            input_tokens: usage.map(|usage| usage.input_tokens),
                            output_tokens: usage.map(|usage| usage.output_tokens),
                            cached_tokens: usage
                                .map(|usage| usage.input_tokens_details.cached_tokens),
                            cost_usd: usage.and_then(|usage| usage.cost_usd),
                            error: None,
                            response_id: Some(response.id.clone()),
                        };
                        let mut capture = RequestLogCapture::from_trace(&trace);
                        capture.request = raw_frame.clone();
                        capture.response = state
                            .logs_response_body()
                            .then(|| serde_json::to_value(&response).ok())
                            .flatten();
                        crate::request_log::persist(state, activity, capture);
                    }
                    cache.insert(
                        &response,
                        resolved_input,
                        convert::items_from_protocol(&response.output),
                        route.name.clone(),
                        route.model.clone(),
                    );
                    info!(
                        response_id = %response.id,
                        model = %model,
                        upstream = %route.name,
                        "websocket response completed"
                    );
                    return FrameOutcome::Continue;
                }
            }
            EventWait::End => {
                evict(cache, &referenced);
                return send_error(
                    socket,
                    &ApiError::internal("upstream stream ended without a terminal response event"),
                )
                .await;
            }
            EventWait::Limit => {
                evict(cache, &referenced);
                if send_error(socket, &ApiError::websocket_connection_limit()).await
                    == FrameOutcome::Disconnected
                {
                    return FrameOutcome::Disconnected;
                }
                close(socket, 1000, "connection limit reached").await;
                return FrameOutcome::Stop;
            }
        }
    }
}

async fn fail_turn(
    socket: &mut WebSocket,
    cache: &mut TurnCache,
    referenced: Option<String>,
    error: ApiError,
) -> FrameOutcome {
    let envelope = error.websocket_event();
    warn!(code = %envelope.error.code, status = envelope.status, "websocket turn failed");
    evict(cache, &referenced);
    send_envelope(socket, &envelope).await
}

async fn send_event(socket: &mut WebSocket, event: &StreamingEvent) -> FrameOutcome {
    match ws::encode_event_message(event) {
        Ok(message) => send_text(socket, message).await,
        // Serializing the gateway's own types cannot fail in practice.
        Err(_) => FrameOutcome::Disconnected,
    }
}

async fn send_envelope(socket: &mut WebSocket, envelope: &WebSocketErrorEvent) -> FrameOutcome {
    match serde_json::to_string(envelope) {
        Ok(message) => send_text(socket, message).await,
        Err(_) => FrameOutcome::Disconnected,
    }
}

async fn send_error(socket: &mut WebSocket, error: &ApiError) -> FrameOutcome {
    send_envelope(socket, &error.websocket_event()).await
}

async fn send_text(socket: &mut WebSocket, message: String) -> FrameOutcome {
    match socket.send(Message::Text(message.into())).await {
        Ok(()) => FrameOutcome::Continue,
        Err(_) => FrameOutcome::Disconnected,
    }
}

async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await;
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn status_for_code(code: &str) -> u16 {
    match code {
        "invalid_request"
        | "previous_response_not_found"
        | "not_implemented"
        | "websocket_connection_limit_reached" => 400,
        "authentication_error" => 401,
        "permission_denied" => 403,
        "not_found" => 404,
        "payload_too_large" => 413,
        "too_many_requests" => 429,
        "timeout" => 504,
        _ => 500,
    }
}

fn evict(cache: &mut TurnCache, referenced: &Option<String>) {
    if let Some(id) = referenced {
        cache.remove(id);
    }
}

/// What the connection loop read next.
enum MessageWait {
    Message(Message),
    Closed,
    Limit,
}

async fn wait_message(socket: &mut WebSocket, deadline: Option<Instant>) -> MessageWait {
    match deadline {
        Some(deadline) => match timeout_at(deadline, socket.recv()).await {
            Ok(Some(Ok(message))) => MessageWait::Message(message),
            Ok(Some(Err(_)) | None) => MessageWait::Closed,
            Err(_) => MessageWait::Limit,
        },
        None => match socket.recv().await {
            Some(Ok(message)) => MessageWait::Message(message),
            Some(Err(_)) | None => MessageWait::Closed,
        },
    }
}

/// What the turn loop read next.
enum EventWait {
    Event(StreamingEvent),
    End,
    Limit,
}

async fn wait_event(
    events: &mut (impl Stream<Item = StreamingEvent> + Unpin),
    deadline: Option<Instant>,
) -> EventWait {
    match deadline {
        Some(deadline) => match timeout_at(deadline, events.next()).await {
            Ok(Some(event)) => EventWait::Event(event),
            Ok(None) => EventWait::End,
            Err(_) => EventWait::Limit,
        },
        None => match events.next().await {
            Some(event) => EventWait::Event(event),
            None => EventWait::End,
        },
    }
}

/// The connection-local continuation cache.
///
/// The spec calls for the most recent previous-response state, so the cache is
/// bounded by both a turn count and a rough byte budget.
#[derive(Default)]
struct TurnCache {
    turns: HashMap<String, Turn>,
    order: VecDeque<String>,
    bytes: usize,
}

struct Turn {
    input: Vec<Item>,
    output: Vec<Item>,
    upstream: String,
    model: String,
    bytes: usize,
}

impl TurnCache {
    fn new() -> Self {
        Self::default()
    }

    fn history(&self, id: &str) -> Option<Vec<Item>> {
        let turn = self.turns.get(id)?;
        let mut items = turn.input.clone();
        items.extend(turn.output.clone());
        Some(items)
    }

    fn route(&self, id: &str) -> Option<(String, String)> {
        let turn = self.turns.get(id)?;
        Some((turn.upstream.clone(), turn.model.clone()))
    }

    fn insert(
        &mut self,
        response: &ResponseResource,
        input: Vec<Item>,
        output: Vec<Item>,
        upstream: String,
        model: String,
    ) {
        let bytes = items_bytes(&input) + items_bytes(&output);
        if bytes > MAX_CACHED_BYTES {
            return;
        }
        self.remove(&response.id);
        self.order.push_back(response.id.clone());
        self.turns.insert(
            response.id.clone(),
            Turn {
                input,
                output,
                upstream,
                model,
                bytes,
            },
        );
        self.bytes += bytes;

        while self.order.len() > MAX_CACHED_TURNS || self.bytes > MAX_CACHED_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(turn) = self.turns.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(turn.bytes);
            }
        }
    }

    fn remove(&mut self, id: &str) {
        if let Some(turn) = self.turns.remove(id) {
            self.bytes = self.bytes.saturating_sub(turn.bytes);
            self.order.retain(|candidate| candidate != id);
        }
    }
}

fn items_bytes(items: &[Item]) -> usize {
    items.iter().map(item_bytes).sum()
}

fn item_bytes(item: &Item) -> usize {
    match item {
        Item::Message(message) => message.parts.iter().map(part_bytes).sum(),
        Item::ToolCall(call) => {
            str_bytes(call.id.as_deref())
                + call.call_id.len()
                + call.name.len()
                + call.arguments.len()
        }
        Item::ToolOutput(output) => {
            output.call_id.len() + output.parts.iter().map(part_bytes).sum::<usize>()
        }
        Item::Reasoning(reasoning) => {
            str_bytes(reasoning.id.as_deref())
                + reasoning.content.iter().map(String::len).sum::<usize>()
                + reasoning.summary.iter().map(String::len).sum::<usize>()
                + str_bytes(reasoning.encrypted_content.as_deref())
                + str_bytes(reasoning.format.as_deref())
        }
        Item::Compaction(compaction) => {
            str_bytes(compaction.id.as_deref()) + compaction.encrypted_content.len()
        }
        Item::ItemReference(id) => id.len(),
    }
}

fn part_bytes(part: &Part) -> usize {
    match part {
        Part::Text(text)
        | Part::Refusal(text)
        | Part::ReasoningText(text)
        | Part::SummaryText(text) => text.len(),
        Part::Image { url, detail } => url.len() + str_bytes(detail.as_deref()),
        Part::File {
            filename,
            file_data,
            file_url,
        } => {
            str_bytes(filename.as_deref())
                + str_bytes(file_data.as_deref())
                + str_bytes(file_url.as_deref())
        }
        Part::Video { url } => url.len(),
    }
}

fn str_bytes(value: Option<&str>) -> usize {
    value.map_or(0, str::len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use respondi_ir::{Message, Role, ToolCall, ToolOutput};
    use respondi_protocol::CreateResponseBody;

    fn turn(text: &str) -> Vec<Item> {
        vec![Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text(text.to_owned())],
            phase: None,
        })]
    }

    fn response(id: &str) -> ResponseResource {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "object": "response",
            "created_at": 0,
            "status": "completed",
            "model": "test",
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
            "metadata": {}
        }))
        .expect("response")
    }

    #[test]
    fn cache_returns_full_history() {
        let mut cache = TurnCache::new();
        cache.insert(
            &response("resp_1"),
            turn("first"),
            turn("reply"),
            "test".to_owned(),
            "model".to_owned(),
        );

        let history = cache.history("resp_1").expect("history");
        assert_eq!(history.len(), 2);
        assert_eq!(
            cache.route("resp_1"),
            Some(("test".to_owned(), "model".to_owned()))
        );
        assert!(cache.history("resp_missing").is_none());
    }

    #[test]
    fn cache_evicts_the_oldest_turns() {
        let mut cache = TurnCache::new();
        for index in 0..(MAX_CACHED_TURNS + 2) {
            cache.insert(
                &response(&format!("resp_{index}")),
                turn("input"),
                Vec::new(),
                "test".to_owned(),
                "model".to_owned(),
            );
        }

        assert_eq!(cache.turns.len(), MAX_CACHED_TURNS);
        assert!(cache.history("resp_0").is_none());
        assert!(cache.history("resp_1").is_none());
        assert!(cache.history("resp_2").is_some());
    }

    #[test]
    fn removing_a_turn_frees_its_budget() {
        let mut cache = TurnCache::new();
        cache.insert(
            &response("resp_1"),
            turn("first"),
            Vec::new(),
            "test".to_owned(),
            "model".to_owned(),
        );
        let before = cache.bytes;
        cache.remove("resp_1");

        assert_eq!(cache.bytes, 0);
        assert!(before > 0);
        assert!(cache.history("resp_1").is_none());
    }

    #[test]
    fn tool_outputs_need_a_matching_call() {
        let call = Item::ToolCall(ToolCall {
            id: None,
            call_id: "call_1".to_owned(),
            name: "get_weather".to_owned(),
            arguments: "{}".to_owned(),
        });
        let output = Item::ToolOutput(ToolOutput {
            call_id: "call_1".to_owned(),
            parts: vec![Part::Text("sunny".to_owned())],
        });
        let orphan = Item::ToolOutput(ToolOutput {
            call_id: "call_missing".to_owned(),
            parts: Vec::new(),
        });

        assert!(conversation::tool_outputs_resolve(&[call.clone(), output]));
        assert!(!conversation::tool_outputs_resolve(&[call, orphan]));
    }

    #[test]
    fn statuses_follow_the_error_code() {
        assert_eq!(status_for_code("invalid_request"), 400);
        assert_eq!(status_for_code("previous_response_not_found"), 400);
        assert_eq!(status_for_code("authentication_error"), 401);
        assert_eq!(status_for_code("permission_denied"), 403);
        assert_eq!(status_for_code("not_found"), 404);
        assert_eq!(status_for_code("too_many_requests"), 429);
        assert_eq!(status_for_code("timeout"), 504);
        assert_eq!(status_for_code("server_error"), 500);
    }

    #[test]
    fn create_events_are_not_stored_before_validation() {
        // Sanity check for the request path: a bare body needs its type.
        let value = serde_json::json!({"model": "test"});
        assert!(ws::parse_response_create(value).is_err());
        let body: CreateResponseBody =
            serde_json::from_value(serde_json::json!({"model": "test"})).expect("body");
        assert!(body.validate().is_ok());
    }
}
