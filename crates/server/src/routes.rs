//! HTTP routes.

use std::time::Instant;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, HeaderValue, Request, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use respondi_core::{Catalog, ExchangeTrace, assemble, convert, ids};
use respondi_protocol::{CreateResponseBody, ResponseResource, StreamingEvent, encode_event};
use serde_json::{Value, json};
use tracing::Instrument;

use crate::conversation;
use crate::error::{ApiError, ApiErrorInfo};
use crate::request_log::RequestLogCapture;
use crate::routing::{Provenance, response_mut};
use crate::state::AppState;
use crate::ui::{ActivityUpdate, RequestId};

/// Build the route table.
pub fn router(state: AppState) -> Router {
    let mut responses = Router::new()
        .route(
            "/v1/responses",
            post(create_response).get(crate::ws::upgrade_handler),
        )
        .route("/v1/responses/compact", post(compact_response));
    if state.catalog().enabled() {
        responses = responses.route("/v1/models", get(list_models));
    }
    let responses =
        responses.route_layer(middleware::from_fn_with_state(state.clone(), require_auth));

    Router::new()
        .route("/healthz", get(healthz))
        .merge(responses)
        .merge(crate::ui::router(state.clone()))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            with_request_context,
        ))
        .with_state(state)
}

async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn list_models(State(state): State<AppState>) -> Json<Catalog> {
    Json(state.catalog().snapshot().as_ref().clone())
}

async fn compact_response() -> ApiError {
    ApiError::not_implemented("response compaction")
}

async fn create_response(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    if !is_json_content_type(&headers) {
        return Err(ApiError::unsupported_media_type());
    }

    let limit = state.max_body_bytes();
    let bytes = axum::body::to_bytes(body, limit)
        .await
        .map_err(|_| ApiError::payload_too_large(limit))?;

    let request: CreateResponseBody = serde_json::from_slice(&bytes)?;
    request.validate()?;

    let raw_request = state
        .logs_request_body()
        .then(|| serde_json::from_slice::<Value>(&bytes).ok())
        .flatten();

    let should_store = request.store == Some(true);
    if should_store && state.store().is_none() {
        return Err(ApiError::invalid(
            Some("store"),
            "the gateway is not configured to store responses",
        ));
    }

    let parent_id = request.previous_response_id.clone();
    let (history, parent_route) = match parent_id.as_deref() {
        Some(id) => {
            let Some(store) = state.store() else {
                return Err(ApiError::previous_response_not_found(Some(id)));
            };
            match store.get(id).await {
                Ok(Some(turn)) => {
                    let route = conversation::route_hint(&turn);
                    (conversation::history(turn), route)
                }
                Ok(None) => return Err(ApiError::previous_response_not_found(Some(id))),
                Err(error) => {
                    tracing::warn!(error = %error, previous_response_id = %id, "failed to load response turn");
                    return Err(ApiError::internal(error.to_string()));
                }
            }
        }
        None => (Vec::new(), None),
    };

    let requested_model = request.model.clone();
    let route = state.resolve(
        requested_model.as_deref(),
        parent_route
            .as_ref()
            .map(|(upstream, model)| (upstream.as_str(), model.as_str())),
    )?;
    let requested_display = requested_model
        .clone()
        .unwrap_or_else(|| route.qualified_model.clone());
    let activity_id = request_id.0.clone();
    state.ui().annotate(
        &activity_id,
        ActivityUpdate {
            model: Some(requested_display.clone()),
            upstream: Some(route.name.clone()),
            stream: request.stream,
            ..ActivityUpdate::default()
        },
    );

    let mut upstream_request = request.clone();
    upstream_request.model = Some(route.model.clone());
    let ir_request = convert::continuation_request(&upstream_request, history);
    if parent_id.is_some() && !conversation::tool_outputs_resolve(&ir_request.input) {
        return Err(ApiError::invalid(
            Some("input"),
            "function_call_output does not match a function_call in the conversation history",
        ));
    }
    let resolved_input = ir_request.input.clone();
    crate::media::validate(&resolved_input, state.media_limits(), should_store)?;
    let permit = state
        .try_acquire()
        .ok_or_else(ApiError::too_many_requests)?;

    let mut trace = if state.logs_request_body() {
        ExchangeTrace::enabled()
    } else {
        ExchangeTrace::disabled()
    };

    if ir_request.stream {
        state.metrics().record_stream();
        let events = match route.upstream.stream_traced(ir_request, &mut trace).await {
            Ok(events) => events,
            Err(error) => {
                state.metrics().record_upstream_error();
                return Err(error.into());
            }
        };
        let id = ids::response_id();
        let created_at = respondi_protocol::now_unix();
        let pricing = state.catalog().pricing_for(&route.name, &route.model);
        let store = state.store().cloned();
        let parent_id = parent_id.clone();
        let ui = state.ui().clone();
        let activity_id = activity_id.clone();
        let log_state = state.clone();
        let trace = std::sync::Arc::new(trace);
        let raw_request = std::sync::Arc::new(raw_request);
        let frames = assemble::assemble(
            events,
            id,
            route.model.clone(),
            created_at,
            request,
            pricing,
            route.upstream.reasoning_format().map(str::to_owned),
        )
        .then(move |mut event| {
            let store = store.clone();
            let input = resolved_input.clone();
            let parent_id = parent_id.clone();
            let route = route.clone();
            let requested_display = requested_display.clone();
            let ui = ui.clone();
            let activity_id = activity_id.clone();
            let log_state = log_state.clone();
            let raw_request = raw_request.clone();
            let trace = trace.clone();
            async move {
                let mut terminal_body = None;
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
                if let Some(response) = conversation::terminal_response_mut(&mut event) {
                    response.store = if should_store {
                        let turn = conversation::turn(
                            response,
                            input,
                            parent_id,
                            route.name.clone(),
                            route.model.clone(),
                        );
                        conversation::persist(store.as_ref(), turn).await
                    } else {
                        false
                    };
                    if log_state.logs_response_body() {
                        terminal_body = serde_json::to_value(&*response).ok();
                    }
                } else if let StreamingEvent::ResponseFailed { response, .. } = &mut event {
                    response.store = false;
                }
                crate::ui::record_terminal(&ui, &activity_id, &event);
                if log_state.request_log().is_some()
                    && let Some(activity) = ui.activity(&activity_id)
                {
                    let mut capture = RequestLogCapture::from_trace(&trace);
                    capture.request = raw_request.as_ref().clone();
                    capture.response = terminal_body;
                    crate::request_log::persist(&log_state, activity, capture);
                }
                event
            }
        })
        .map(move |event| {
            let _permit = &permit;
            encode_event(&event).map_err(std::io::Error::other)
        });

        return Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .header(header::CONNECTION, "keep-alive")
            .body(Body::from_stream(frames))
            .map_err(|error| ApiError::internal(error.to_string()));
    }

    let _permit = permit;
    let response = match route.upstream.complete_traced(ir_request, &mut trace).await {
        Ok(response) => response,
        Err(error) => {
            state.metrics().record_upstream_error();
            return Err(error.into());
        }
    };

    let id = ids::response_id();
    let created_at = respondi_protocol::now_unix();
    let served = if response.model.is_empty() {
        route.model.clone()
    } else {
        response.model.clone()
    };
    let pricing = state
        .catalog()
        .pricing_for(&route.name, &served)
        .or_else(|| state.catalog().pricing_for(&route.name, &route.model));
    let mut resource =
        convert::response_to_protocol(&response, &request, id, created_at, pricing.as_ref());
    resource.model = route.display_model(&served);
    Provenance {
        requested_model: &requested_display,
        served_model: &served,
        upstream: &route.name,
    }
    .apply(&mut resource);

    if should_store {
        let turn = conversation::turn(
            &resource,
            resolved_input,
            parent_id,
            route.name.clone(),
            route.model.clone(),
        );
        resource.store = conversation::persist(state.store(), turn).await;
    }
    crate::ui::record_response(state.ui(), &activity_id, &resource);

    let response_body = state
        .logs_response_body()
        .then(|| serde_json::to_value(&resource).ok())
        .flatten();
    let mut response = Json::<ResponseResource>(resource).into_response();
    if state.request_log().is_some() {
        let mut capture = RequestLogCapture::from_trace(&trace);
        capture.request = raw_request;
        capture.response = response_body;
        response.extensions_mut().insert(capture);
    }
    Ok(response)
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::CONTENT_TYPE) else {
        return false;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let media_type = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    media_type == "application/json" || media_type.ends_with("+json")
}

async fn require_auth(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Result<Response, ApiError> {
    if let Some(expected) = state.client_api_key() {
        let provided = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        let expected = format!("Bearer {expected}");
        if provided != Some(expected.as_str()) {
            return Err(ApiError::unauthorized());
        }
    }

    Ok(next.run(request).await)
}

async fn with_request_context(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let started = Instant::now();
    let id = request
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(ids::request_id);

    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let is_upgrade = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let is_activity = path.starts_with("/v1/responses") && !is_upgrade;
    if is_activity {
        state.ui().begin(&id, method.as_str(), &path);
    }
    request.extensions_mut().insert(RequestId(id.clone()));

    let span = tracing::info_span!(
        "http_request",
        request_id = %id,
        method = %method,
        path = %path,
    );

    let mut response = next.run(request).instrument(span.clone()).await;
    let elapsed = started.elapsed();
    let status = response.status();
    state.metrics().record_request(status.as_u16(), elapsed);

    if is_activity {
        if let Some(info) = response.extensions().get::<ApiErrorInfo>() {
            state.ui().annotate(
                &id,
                ActivityUpdate {
                    error: crate::ui::error_message(Some(info)),
                    ..ActivityUpdate::default()
                },
            );
        }
        state.ui().finish(&id, status.as_u16(), elapsed);
        if let Some(capture) = response
            .extensions_mut()
            .remove::<crate::request_log::RequestLogCapture>()
            && let Some(activity) = state.ui().activity(&id)
        {
            crate::request_log::persist(&state, activity, capture);
        }
    }

    tracing::info!(
        parent: &span,
        status = status.as_u16(),
        duration_ms = elapsed.as_millis() as u64,
        "request completed"
    );

    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use respondi_core::{Upstream, UpstreamError};
    use respondi_ir::{
        Finish, Item, Message, Part, Request as IrRequest, Response as IrResponse, Role,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    struct MockUpstream {
        result: Result<IrResponse, UpstreamError>,
    }

    #[async_trait]
    impl Upstream for MockUpstream {
        async fn complete(&self, _request: IrRequest) -> Result<IrResponse, UpstreamError> {
            self.result.clone()
        }
    }

    fn completed() -> IrResponse {
        IrResponse {
            id: Some("chatcmpl_test".to_owned()),
            model: "gpt-test".to_owned(),
            items: vec![Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("hello there".to_owned())],
                phase: None,
            })],
            finish: Finish::Stop,
            usage: None,
        }
    }

    fn app(result: Result<IrResponse, UpstreamError>) -> Router {
        let state = AppState::new(Arc::new(MockUpstream { result }), None);
        router(state)
    }

    async fn send(app: Router, request: Request<Body>) -> (StatusCode, Value, Option<String>) {
        let response = app.oneshot(request).await.expect("response");
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: Value = serde_json::from_slice(&body).expect("json");
        (status, value, request_id)
    }

    #[tokio::test]
    async fn healthz_reports_ok() {
        let response = app(Ok(completed()))
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        assert_eq!(&body[..], br#"{"status":"ok"}"#);
    }

    #[tokio::test]
    async fn creates_a_response() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "model": "gpt-test",
                    "input": "hello",
                })
                .to_string(),
            ))
            .expect("request");

        let (status, body, request_id) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::OK);
        assert!(request_id.is_some());
        assert_eq!(body["object"], "response");
        assert_eq!(body["status"], "completed");
        assert_eq!(body["model"], "gpt-test");
        assert!(body["id"].as_str().unwrap().starts_with("resp_"));
        assert_eq!(body["output"][0]["type"], "message");
        assert_eq!(body["output"][0]["role"], "assistant");
        assert_eq!(body["output"][0]["content"][0]["type"], "output_text");
        assert_eq!(body["output"][0]["content"][0]["text"], "hello there");
        assert!(body["created_at"].is_i64());
        assert!(body["completed_at"].is_i64());
    }

    #[tokio::test]
    async fn rejects_non_json_content_types() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "text/plain")
            .body(Body::from(json!({ "input": "hello" }).to_string()))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    #[tokio::test]
    async fn rejects_missing_content_types() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .body(Body::from(json!({ "input": "hello" }).to_string()))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    #[tokio::test]
    async fn rejects_invalid_json() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from("{not json"))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    #[tokio::test]
    async fn rejects_invalid_fields() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "temperature": 9.0 }).to_string()))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_request");
        assert_eq!(body["error"]["param"], "temperature");
    }

    #[tokio::test]
    async fn rejects_previous_response_id_explicitly() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "input": "hello",
                    "previous_response_id": "resp_missing",
                })
                .to_string(),
            ))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "previous_response_not_found");
        assert_eq!(body["error"]["param"], "previous_response_id");
    }

    #[tokio::test]
    async fn reports_compaction_as_not_implemented() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses/compact")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .expect("request");

        let (status, body, _) = send(app(Ok(completed())), request).await;

        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body["error"]["code"], "not_implemented");
    }

    #[tokio::test]
    async fn rejects_requests_when_saturated() {
        let state = AppState::new(
            Arc::new(MockUpstream {
                result: Ok(completed()),
            }),
            None,
        )
        .with_max_concurrent_requests(1);
        let permit = state.try_acquire().expect("permit");
        let app = router(state);

        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "model": "gpt-test", "input": "hello" }).to_string(),
            ))
            .expect("request");

        let (status, body, _) = send(app, request).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body["error"]["code"], "too_many_requests");
        drop(permit);
    }

    #[tokio::test]
    async fn maps_upstream_errors() {
        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "model": "gpt-test", "input": "hello" }).to_string(),
            ))
            .expect("request");

        let (status, body, _) = send(
            app(Err(UpstreamError::unsupported(
                "input_file is not supported",
            ))),
            request,
        )
        .await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    #[tokio::test]
    async fn requires_a_bearer_token_when_configured() {
        let state = AppState::new(
            Arc::new(MockUpstream {
                result: Ok(completed()),
            }),
            Some("client-key".to_owned()),
        );
        let app = router(state);

        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "input": "hello" }).to_string()))
            .expect("request");

        let (status, body, _) = send(app.clone(), request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"]["code"], "invalid_request");

        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .header("authorization", "Bearer client-key")
            .body(Body::from(
                json!({ "model": "gpt-test", "input": "hello" }).to_string(),
            ))
            .expect("request");

        let (status, _, _) = send(app, request).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn records_metrics() {
        let state = AppState::new(
            Arc::new(MockUpstream {
                result: Ok(completed()),
            }),
            None,
        );
        let metrics = state.metrics().clone();
        let app = router(state);

        let request = Request::builder()
            .method("POST")
            .uri("/v1/responses")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "model": "gpt-test", "input": "hello" }).to_string(),
            ))
            .expect("request");

        let (status, _, _) = send(app, request).await;
        assert_eq!(status, StatusCode::OK);

        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.requests_total, 1);
        assert_eq!(snapshot.requests_failed, 0);
    }
}
