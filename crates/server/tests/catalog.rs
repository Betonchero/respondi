//! End-to-end tests for the optional `GET /v1/models` catalog.

use std::collections::BTreeMap;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use respondi_core::{Pricing, StaticModel, Transform};
use respondi_server::config::{
    CatalogConfig, CatalogProviderConfig, Config, ModelsDevConfig, Upstream,
};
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
        upstreams: BTreeMap::from([(
            "openai".to_owned(),
            Upstream {
                base_url,
                api_key: Some("test-key".to_owned()),
                ..Upstream::default()
            },
        )]),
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
    assert_eq!(body["data"][0]["id"], "openai/mock-model");
    assert_eq!(body["data"][0]["owned_by"], "mock");
    assert_eq!(body["data"][0]["created"], 1_700_000_000);
}

#[tokio::test]
async fn sends_provider_headers_to_catalog_discovery() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .and(header("x-provider", "yes"))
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

    let mut settings = config(server.uri());
    settings
        .upstreams
        .get_mut("openai")
        .expect("upstream")
        .request_transforms
        .headers
        .insert("X-Provider".to_owned(), "yes".to_owned());

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "openai/mock-model");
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
                "outputTokenLimit": 65536
            }]
        })))
        .mount(&server)
        .await;

    let mut settings = config(server.uri());
    settings.upstreams.get_mut("openai").expect("upstream").kind =
        respondi_upstream_gemini_interactions::FORMAT.to_owned();

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "openai/gemini-3.5-flash-lite");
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
                            "modalities": {"input": ["text", "image"], "output": ["text"]},
                            "attachment": true,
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
    assert_eq!(model["input_modalities"][1], "image");
    assert_eq!(model["output_modalities"][0], "text");
    assert_eq!(model["attachment"], true);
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
    assert_eq!(body["data"][0]["id"], "openai/static-model");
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
    assert_eq!(body["data"][0]["id"], "openai/renamed");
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

fn multi_upstream_config(upstreams: &[(&str, String)]) -> Config {
    let mut config = Config {
        catalog: CatalogConfig {
            refresh_secs: 0,
            ..CatalogConfig::default()
        },
        ..Config::default()
    };
    for (name, base_url) in upstreams {
        config.upstreams.insert(
            (*name).to_owned(),
            Upstream {
                base_url: base_url.clone(),
                api_key: Some(format!("{name}-key")),
                ..Upstream::default()
            },
        );
    }
    config
}

#[tokio::test]
async fn aggregates_models_from_every_upstream_with_prefixed_ids() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "alpha-model", "object": "model"},
                {"id": "shared-model", "object": "model"}
            ]
        })))
        .mount(&alpha)
        .await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "beta-model", "object": "model"},
                {"id": "shared-model", "object": "model"}
            ]
        })))
        .mount(&beta)
        .await;

    let settings = multi_upstream_config(&[("alpha", alpha.uri()), ("beta", beta.uri())]);
    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    let ids = body["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|model| model["id"].as_str().expect("id"))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "alpha/alpha-model",
            "alpha/shared-model",
            "beta/beta-model",
            "beta/shared-model"
        ]
    );
}

#[tokio::test]
async fn provider_filters_replace_the_global_filters() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "keep-one"},
                {"id": "keep-two-drop"},
                {"id": "other"}
            ]
        })))
        .mount(&alpha)
        .await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "beta-one"},
                {"id": "beta-two-embedding"}
            ]
        })))
        .mount(&beta)
        .await;

    let mut settings = multi_upstream_config(&[("alpha", alpha.uri()), ("beta", beta.uri())]);
    settings.catalog.exclude = vec!["*-embedding".to_owned()];
    settings.catalog.providers.insert(
        "alpha".to_owned(),
        CatalogProviderConfig {
            include: Some(vec!["keep-*".to_owned()]),
            exclude: Some(vec!["*-drop".to_owned()]),
            ..CatalogProviderConfig::default()
        },
    );

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    let ids = body["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|model| model["id"].as_str().expect("id"))
        .collect::<Vec<_>>();
    assert_eq!(ids, ["alpha/keep-one", "beta/beta-one"]);
}

#[tokio::test]
async fn a_disabled_provider_is_neither_fetched_nor_listed() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "alpha-model"}]
        })))
        .mount(&alpha)
        .await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "beta-model"}]
        })))
        .mount(&beta)
        .await;

    let mut settings = multi_upstream_config(&[("alpha", alpha.uri()), ("beta", beta.uri())]);
    settings.catalog.providers.insert(
        "beta".to_owned(),
        CatalogProviderConfig {
            enabled: Some(false),
            ..CatalogProviderConfig::default()
        },
    );

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"][0]["id"], "alpha/alpha-model");
    assert_eq!(body["data"].as_array().expect("data").len(), 1);
    assert!(
        beta.received_requests()
            .await
            .expect("beta requests")
            .is_empty()
    );
}

#[tokio::test]
async fn provider_models_dev_can_be_disabled_independently() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    for server in [&alpha, &beta] {
        Mock::given(method("GET"))
            .and(path("/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{"id": "shared-model"}]
            })))
            .mount(server)
            .await;
    }

    let dir = std::env::temp_dir().join(format!("respondi-provider-dev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let payload = dir.join("catalog.json");
    std::fs::write(
        &payload,
        serde_json::to_vec(&json!({
            "providers": {
                "mock": {
                    "models": {
                        "shared-model": {
                            "name": "Enriched Model",
                            "limit": {"context": 1234}
                        }
                    }
                }
            },
            "models": {}
        }))
        .expect("json"),
    )
    .expect("write");

    let mut settings = multi_upstream_config(&[("alpha", alpha.uri()), ("beta", beta.uri())]);
    settings.catalog.models_dev = ModelsDevConfig {
        enabled: true,
        source: "catalog".to_owned(),
        provider: Some("mock".to_owned()),
        path: Some(payload.display().to_string()),
        refresh_secs: 0,
        ..ModelsDevConfig::default()
    };
    settings.catalog.providers.insert(
        "beta".to_owned(),
        CatalogProviderConfig {
            models_dev: respondi_server::config::CatalogProviderModelsDev {
                enabled: Some(false),
                ..Default::default()
            },
            ..CatalogProviderConfig::default()
        },
    );

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;

    assert_eq!(status, StatusCode::OK);
    let models = body["data"].as_array().expect("data");
    let alpha_model = models
        .iter()
        .find(|model| model["id"] == "alpha/shared-model")
        .expect("alpha model");
    let beta_model = models
        .iter()
        .find(|model| model["id"] == "beta/shared-model")
        .expect("beta model");
    assert_eq!(alpha_model["display_name"], "Enriched Model");
    assert_eq!(alpha_model["context_window"], 1234);
    assert!(beta_model.get("display_name").is_none());
    assert!(beta_model.get("context_window").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pricing_and_reasoning_are_scoped_per_upstream() {
    let alpha = MockServer::start().await;
    let beta = MockServer::start().await;
    let mut settings = multi_upstream_config(&[("alpha", alpha.uri()), ("beta", beta.uri())]);
    settings.catalog.upstream_path.clear();
    settings.catalog.providers.insert(
        "alpha".to_owned(),
        CatalogProviderConfig {
            static_models: Some(vec![StaticModel {
                id: "shared".to_owned(),
                reasoning_effort_levels: vec!["low".to_owned(), "high".to_owned()],
                pricing: Some(Pricing {
                    input: Some(1.0),
                    output: Some(2.0),
                    ..Pricing::default()
                }),
                ..StaticModel::default()
            }]),
            ..CatalogProviderConfig::default()
        },
    );
    settings.catalog.providers.insert(
        "beta".to_owned(),
        CatalogProviderConfig {
            static_models: Some(vec![StaticModel {
                id: "shared".to_owned(),
                reasoning_effort_levels: vec!["minimal".to_owned(), "max".to_owned()],
                pricing: Some(Pricing {
                    input: Some(10.0),
                    output: Some(20.0),
                    ..Pricing::default()
                }),
                ..StaticModel::default()
            }]),
            ..CatalogProviderConfig::default()
        },
    );

    let state = AppState::from_config(&settings).expect("state");
    let (status, body) = get_models(state.clone()).await;

    assert_eq!(status, StatusCode::OK);
    let models = body["data"].as_array().expect("data");
    let alpha_model = models
        .iter()
        .find(|model| model["id"] == "alpha/shared")
        .expect("alpha model");
    let beta_model = models
        .iter()
        .find(|model| model["id"] == "beta/shared")
        .expect("beta model");
    assert_eq!(alpha_model["pricing"]["input"], 1.0);
    assert_eq!(beta_model["pricing"]["input"], 10.0);
    assert_eq!(alpha_model["reasoning"]["effort_levels"][0]["value"], "low");
    assert_eq!(
        beta_model["reasoning"]["effort_levels"][0]["value"],
        "minimal"
    );

    assert_eq!(
        state
            .catalog()
            .pricing_for("alpha", "shared")
            .and_then(|pricing| pricing.input),
        Some(1.0)
    );
    assert_eq!(
        state
            .catalog()
            .pricing_for("beta", "shared")
            .and_then(|pricing| pricing.input),
        Some(10.0)
    );
}

#[tokio::test]
async fn infers_models_dev_provider_from_the_upstream_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "deepseek-flash", "object": "model", "owned_by": "deepseek"}]
        })))
        .mount(&server)
        .await;

    let dir = std::env::temp_dir().join(format!(
        "respondi-models-dev-provider-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("dir");
    let payload = dir.join("catalog.json");
    std::fs::write(
        &payload,
        serde_json::to_vec(&json!({
            "models": {},
            "providers": {
                "deepseek": {
                    "name": "DeepSeek",
                    "models": {
                        "deepseek-flash": {
                            "name": "DeepSeek Flash",
                            "limit": {"context": 1048576, "output": 393216},
                            "cost": {"input": 0.15, "output": 0.6, "cache_read": 0.003}
                        }
                    }
                }
            }
        }))
        .expect("json"),
    )
    .expect("write");

    let mut settings = config(server.uri());
    settings.upstreams.insert(
        "deepseek".to_owned(),
        Upstream {
            base_url: server.uri(),
            api_key: Some("test-key".to_owned()),
            ..Upstream::default()
        },
    );
    settings.upstreams.remove("openai");
    settings.catalog.models_dev = ModelsDevConfig {
        enabled: true,
        source: "catalog".to_owned(),
        path: Some(payload.display().to_string()),
        refresh_secs: 0,
        ..ModelsDevConfig::default()
    };

    let (status, body) = get_models(AppState::from_config(&settings).expect("state")).await;
    let model = &body["data"][0];

    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["id"], "deepseek/deepseek-flash");
    assert_eq!(model["display_name"], "DeepSeek Flash");
    assert_eq!(model["pricing"]["input"], 0.15);
    assert_eq!(model["pricing"]["output"], 0.6);
    assert_eq!(model["pricing"]["cache_hit"], 0.003);

    let _ = std::fs::remove_dir_all(&dir);
}
