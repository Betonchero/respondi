//! Capture and persistence of inspectable request and response bodies.
//!
//! A capture is built in the request path and written asynchronously, so
//! logging never adds a database round-trip to a response.

use serde_json::Value;
use tracing::warn;

use respondi_core::ExchangeTrace;
use respondi_store::{RequestLogRecord, TraceHeader, TraceTransform};

use crate::state::AppState;
use crate::ui::Activity;

/// The bodies and provider-native request captured for one exchange.
#[derive(Clone, Debug, Default)]
pub(crate) struct RequestLogCapture {
    /// The client-facing OpenResponses request body.
    pub request: Option<Value>,
    /// The terminal OpenResponses response body.
    pub response: Option<Value>,
    /// The provider-native body exactly as sent.
    pub upstream_request: Option<Value>,
    /// The provider-native body before request transforms ran.
    pub upstream_request_before: Option<Value>,
    /// The effective custom headers, with secrets redacted.
    pub headers: Vec<TraceHeader>,
    /// The effective request transforms, in apply order.
    pub transforms: Vec<TraceTransform>,
}

impl RequestLogCapture {
    /// Copy the provider-native fields from an exchange trace.
    pub fn from_trace(trace: &ExchangeTrace) -> Self {
        Self {
            upstream_request: trace.request_after().cloned(),
            upstream_request_before: trace.request_before().cloned(),
            headers: trace
                .headers()
                .iter()
                .map(|header| TraceHeader {
                    name: header.name.clone(),
                    value: header.value.clone(),
                    source: header.source.clone(),
                    secret: header.secret,
                    scope: header.scope.clone(),
                })
                .collect(),
            transforms: trace
                .transforms()
                .iter()
                .map(|transform| TraceTransform {
                    id: transform.id.clone(),
                    source: transform.source.clone(),
                    script: transform.script.clone(),
                })
                .collect(),
            ..Self::default()
        }
    }
}

/// Persist one exchange asynchronously.
///
/// A missing request log is a no-op. The body switches decide what is stored;
/// metadata is always stored when the log is enabled.
pub(crate) fn persist(state: &AppState, activity: Activity, capture: RequestLogCapture) {
    let Some(log) = state.request_log().cloned() else {
        return;
    };
    let mut record = record_from_activity(&activity);
    if state.logs_request_body() {
        record.request_body = capture.request;
        record.upstream_request = capture.upstream_request;
        record.upstream_request_before = capture.upstream_request_before;
        record.headers = capture.headers;
        record.transforms = capture.transforms;
    }
    if state.logs_response_body() {
        record.response_body = capture.response;
    }
    let id = record.id.clone();

    tokio::spawn(async move {
        if let Err(error) = log.put(record).await {
            warn!(error = %error, request_id = %id, "failed to persist the request log record");
        }
    });
}

fn record_from_activity(activity: &Activity) -> RequestLogRecord {
    RequestLogRecord {
        id: activity.id.clone(),
        created_at: activity.time,
        method: activity.method.clone(),
        path: activity.path.clone(),
        model: activity.model.clone(),
        upstream: activity.upstream.clone(),
        status: activity.status,
        duration_ms: activity.duration_ms,
        ttfb_ms: activity.ttfb_ms,
        stream: activity.stream,
        input_tokens: activity.input_tokens,
        output_tokens: activity.output_tokens,
        cached_tokens: activity.cached_tokens,
        cost_usd: activity.cost_usd,
        error: activity.error.clone(),
        response_id: activity.response_id.clone(),
        request_body: None,
        response_body: None,
        upstream_request: None,
        upstream_request_before: None,
        headers: Vec::new(),
        transforms: Vec::new(),
    }
}
