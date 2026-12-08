//! The Anthropic Messages API client.

use async_trait::async_trait;
use futures_util::{StreamExt, future, stream};
use respondi_core::{EventStream, ExchangeTrace, HeaderSet, Transforms, Upstream, UpstreamError};
use respondi_ir::{Event, Request, Response};
use serde_json::Value;

use crate::config::Config;

/// An Anthropic Messages API upstream.
#[derive(Debug, Clone)]
pub struct AnthropicMessages {
    config: Config,
    client: reqwest::Client,
    transforms: Transforms,
    headers: HeaderSet,
}

impl AnthropicMessages {
    /// Build a client from configuration.
    pub fn new(config: Config) -> Result<Self, UpstreamError> {
        let client = reqwest::Client::builder()
            .connect_timeout(config.connect_timeout)
            .timeout(config.timeout)
            .build()
            .map_err(|error| UpstreamError::Network(error.to_string()))?;
        let transforms = Transforms::compile(&config.request_transforms, &config.scripts_dir)?;
        let headers = HeaderSet::compile(&config.request_transforms)?;
        Ok(Self {
            config,
            client,
            transforms,
            headers,
        })
    }

    /// The configuration this client was built with.
    pub fn config(&self) -> &Config {
        &self.config
    }

    fn request_options(&self) -> crate::request::Options<'_> {
        crate::request::Options {
            version: self.config.version.as_str(),
            cache_control: self.config.cache_control,
            reasoning_format: self.config.reasoning_format.as_str(),
        }
    }

    fn endpoint(&self) -> String {
        format!("{}/messages", self.config.base_url.trim_end_matches('/'))
    }

    fn apply_auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let builder = builder.header("anthropic-version", self.config.version.as_str());
        match &self.config.api_key {
            // Anthropic authenticates with `x-api-key`; OpenRouter and other
            // compatible gateways accept a bearer token. Sending both keeps a
            // single config surface usable against either.
            Some(api_key) => builder.header("x-api-key", api_key).bearer_auth(api_key),
            None => builder,
        }
    }

    async fn send_with_retry<F>(&self, mut build: F) -> Result<reqwest::Response, UpstreamError>
    where
        F: FnMut() -> reqwest::RequestBuilder,
    {
        let attempts = self.config.retry_attempts.saturating_add(1);
        let mut last_error = None;

        for attempt in 0..attempts {
            if attempt > 0 {
                let backoff = self.config.retry_backoff.saturating_mul(attempt);
                if !backoff.is_zero() {
                    tokio::time::sleep(backoff).await;
                }
            }

            match build().send().await {
                Ok(response) => {
                    if attempt + 1 < attempts && is_retryable_status(response.status().as_u16()) {
                        last_error = Some(UpstreamError::Status {
                            status: response.status().as_u16(),
                            code: None,
                            message: format!("upstream returned status {}", response.status()),
                            param: None,
                        });
                        continue;
                    }
                    return Ok(response);
                }
                Err(error) => {
                    let mapped = map_reqwest_error(error);
                    if attempt + 1 < attempts && is_retryable_error(&mapped) {
                        last_error = Some(mapped);
                        continue;
                    }
                    return Err(mapped);
                }
            }
        }

        Err(last_error.unwrap_or_else(|| {
            UpstreamError::Network("upstream retry attempts were exhausted".to_owned())
        }))
    }
}

#[async_trait]
impl Upstream for AnthropicMessages {
    fn default_model(&self) -> &str {
        &self.config.default_model
    }

    fn reasoning_format(&self) -> Option<&str> {
        Some(self.config.reasoning_format.as_str())
    }

    async fn complete(&self, request: Request) -> Result<Response, UpstreamError> {
        self.complete_inner(request, None).await
    }

    async fn complete_traced(
        &self,
        request: Request,
        trace: &mut ExchangeTrace,
    ) -> Result<Response, UpstreamError> {
        self.complete_inner(request, Some(trace)).await
    }

    async fn stream(&self, request: Request) -> Result<EventStream, UpstreamError> {
        self.stream_inner(request, None).await
    }

    async fn stream_traced(
        &self,
        request: Request,
        trace: &mut ExchangeTrace,
    ) -> Result<EventStream, UpstreamError> {
        self.stream_inner(request, Some(trace)).await
    }
}

impl AnthropicMessages {
    async fn complete_inner(
        &self,
        request: Request,
        mut trace: Option<&mut ExchangeTrace>,
    ) -> Result<Response, UpstreamError> {
        let model = request
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_model.clone());
        let payload = crate::request::encode_with(&request, &model, &self.request_options())?;
        let capture = trace.as_ref().is_some_and(|trace| trace.is_enabled());
        let before = capture.then(|| payload.clone());
        let payload = self.transforms.apply(&model, payload)?;
        record_trace(&mut trace, self, &model, before, &payload);
        let headers = self.headers.for_model(&model);

        let url = self.endpoint();
        let response = self
            .send_with_retry(|| {
                self.apply_auth(self.client.post(&url).json(&payload))
                    .headers(headers.clone())
            })
            .await?;

        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| UpstreamError::Network(error.to_string()))?;

        if !status.is_success() {
            return Err(crate::response::decode_error(status.as_u16(), &bytes));
        }

        crate::response::decode_with(&bytes, &model, &self.config.reasoning_format)
    }

    async fn stream_inner(
        &self,
        request: Request,
        mut trace: Option<&mut ExchangeTrace>,
    ) -> Result<EventStream, UpstreamError> {
        let model = request
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_model.clone());
        let payload = crate::request::encode_with(&request, &model, &self.request_options())?;
        let capture = trace.as_ref().is_some_and(|trace| trace.is_enabled());
        let before = capture.then(|| payload.clone());
        let payload = self.transforms.apply(&model, payload)?;
        record_trace(&mut trace, self, &model, before, &payload);
        let headers = self.headers.for_model(&model);

        let url = self.endpoint();
        let response = self
            .send_with_retry(|| {
                let builder = self
                    .client
                    .post(&url)
                    .header(reqwest::header::ACCEPT, "text/event-stream")
                    .json(&payload);
                self.apply_auth(builder).headers(headers.clone())
            })
            .await?;

        let status = response.status();
        if !status.is_success() {
            let bytes = response
                .bytes()
                .await
                .map_err(|error| UpstreamError::Network(error.to_string()))?;
            return Err(crate::response::decode_error(status.as_u16(), &bytes));
        }

        let data = crate::stream::data_stream(response.bytes_stream());
        let events = crate::stream::event_stream(data);
        let start = stream::once(future::ready(Ok::<Event, UpstreamError>(Event::Start)));

        Ok(Box::pin(start.chain(events)))
    }
}

fn record_trace(
    trace: &mut Option<&mut ExchangeTrace>,
    client: &AnthropicMessages,
    model: &str,
    before: Option<Value>,
    after: &Value,
) {
    if let (Some(trace), Some(before)) = (trace.as_deref_mut(), before) {
        trace.record_request(
            before,
            after.clone(),
            client.headers.info_for(model),
            client.transforms.effective(model),
        );
    }
}

pub(crate) fn map_reqwest_error(error: reqwest::Error) -> UpstreamError {
    if error.is_timeout() {
        UpstreamError::Timeout
    } else if error.is_connect() {
        UpstreamError::Network(format!("could not connect to upstream: {error}"))
    } else {
        UpstreamError::Network(error.to_string())
    }
}

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

fn is_retryable_error(error: &UpstreamError) -> bool {
    matches!(error, UpstreamError::Timeout | UpstreamError::Network(_))
}
