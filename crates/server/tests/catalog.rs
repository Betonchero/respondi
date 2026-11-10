//! End-to-end tests for the optional `GET /v1/models` catalog.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use respondi_core::Transform;
use respondi_server::config::{CatalogConfig, Config, ModelsDevConfig, Upstream};
use respondi_server::{AppState, app};
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn get_models(state: AppState) -> (StatusCode, Value) {
    state.catalog().initialize().await;

    let request = Request::builder()
        .method("GET")
        .uri("/v1/models")
        .body(Body::empty())
        .expect("request");

    let response = app(state).oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

fn config(base_url: String) -> Config {
    Config {
        upstream: Upstream {
            base_url,
            api_key: Some("test-key".to_owned()),
            ..Upstream::default()
        },
        catalog: CatalogConfig {
            refresh_secs: 0,
            ..CatalogConfig::default()
        },
        ..Config::default()
    }
}

#[tokio::test]
async fn lists_models_from_the_upstream() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{
                "id": "mock-model",
                "object": "model",
                "created": 1700000000,
                "owned_by": "mock"
            }]
        })))
        .mount(&server)
        .await;

    let (status, body) =
        get_models(AppState::from_config(&config(server.uri())).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["object"], "list");
    assert_eq!(body["data"][0]["id"], "mock-model");
    assert_eq!(body["data"][0]["owned_by"], "mock");
    assert_eq!(body["data"][0]["created"], 1_700_000_000);
}

#[tokio::test]
async fn uses_google_api_key_for_gemini_catalog() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .and(header("x-goog-api-key", "test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "models": [{
                "name": "models/gemini-3.5-flash-lite",
                "displayName": "Gemini 3.5 Flash Lite",
                "inputTokenLimit": 1000000,
                "outputTokenLimit": 65536,
                "supportedGenerationMethods": ["generateContent", "countTokens"]
            }]
        })))
        .mount(&server)
        .await;

    let mut settings = config(server.uri());
    settings.upstream.kind = respondi_upstream_gemini_interactions::FORMAT.to_owned();
    settings.upstream.default_model = "gemini-3.5-flash-lite".to_owned();

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "gemini-3.5-flash-lite");
    assert_eq!(body["data"][0]["display_name"], "Gemini 3.5 Flash Lite");
    assert_eq!(body["data"][0]["context_window"], 1000000);
}

#[tokio::test]
async fn enriches_models_with_models_dev() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "mock-model", "object": "model", "created": 0, "owned_by": "mock"}]
        })))
        .mount(&server)
        .await;

    let dir = std::env::temp_dir().join(format!("respondi-models-dev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let payload = dir.join("catalog.json");
    std::fs::write(
        &payload,
        serde_json::to_vec(&json!({
            "providers": {
                "mock": {
                    "models": {
                        "mock-model": {
                            "name": "Mock Model",
                            "limit": {"context": 1000, "output": 100},
                            "tool_call": true,
                            "reasoning": true,
                            "reasoning_options": [
                                {"type": "effort", "values": ["low", "high"]}
                            ],
                            "cost": {"input": 1.0, "output": 2.0}
                        }
                    }
                }
            },
            "models": {}
        }))
        .expect("json"),
    )
    .expect("write");

    let mut settings = config(server.uri());
    settings.catalog.models_dev = ModelsDevConfig {
        enabled: true,
        source: "catalog".to_owned(),
        provider: Some("mock".to_owned()),
        path: Some(payload.display().to_string()),
        refresh_secs: 0,
        ..ModelsDevConfig::default()
    };

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;
    let model = &body["data"][0];

    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["display_name"], "Mock Model");
    assert_eq!(model["context_window"], 1000);
    assert_eq!(model["max_output_tokens"], 100);
    assert_eq!(model["capabilities"]["tools"], true);
    assert_eq!(model["reasoning"]["effort_levels"][1]["value"], "high");
    assert_eq!(model["pricing"]["input"], 1.0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn serves_static_models_without_an_upstream() {
    let mut settings = config("http://127.0.0.1:1".to_owned());
    settings.catalog.upstream_path.clear();
    settings.catalog.static_models = vec![respondi_core::StaticModel {
        id: "static-model".to_owned(),
        display_name: Some("Static Model".to_owned()),
        context_window: Some(4096),
        ..respondi_core::StaticModel::default()
    }];

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "static-model");
    assert_eq!(body["data"][0]["display_name"], "Static Model");
    assert_eq!(body["data"][0]["context_window"], 4096);
}

#[tokio::test]
async fn applies_raw_upstream_transforms() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"name": "renamed", "label": "Renamed Model", "ctx": 8192}]
        })))
        .mount(&server)
        .await;

    let mut settings = config(server.uri());
    settings.catalog.transforms = vec![Transform {
        id: "reshape".to_owned(),
        script: Some(
            ".data |= map({id: .name, display_name: .label, context_window: .ctx})".to_owned(),
        ),
        path: None,
    }];

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "renamed");
    assert_eq!(body["data"][0]["display_name"], "Renamed Model");
    assert_eq!(body["data"][0]["context_window"], 8192);
}

#[tokio::test]
async fn omits_the_route_when_disabled() {
    let mut settings = config("http://127.0.0.1:1".to_owned());
    settings.catalog.enabled = false;

    let state = AppState::from_config(&settings).expect("state");
    let request = Request::builder()
        .method("GET")
        .uri("/v1/models")
        .body(Body::empty())
        .expect("request");

    let response = app(state).oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
