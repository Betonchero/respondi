//! The OpenAI Chat Completions client.

use async_trait::async_trait;
use futures_util::{StreamExt, future, stream};
use respondi_core::{EventStream, Upstream, UpstreamError};
use respondi_ir::{Event, Request, Response};

use crate::config::Config;

/// An OpenAI-compatible Chat Completions upstream.
#[derive(Debug, Clone)]
pub struct OpenAiChat {
    config: Config,
    client: reqwest::Client,
}

impl OpenAiChat {
    /// Build a client from configuration.
    pub fn new(config: Config) -> Result<Self, UpstreamError> {
        let client = reqwest::Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|error| UpstreamError::Network(error.to_string()))?;
        Ok(Self { config, client })
    }

    /// The configuration this client was built with.
    pub fn config(&self) -> &Config {
        &self.config
    }
}

#[async_trait]
impl Upstream for OpenAiChat {
    fn default_model(&self) -> &str {
        &self.config.default_model
    }

    async fn complete(&self, request: Request) -> Result<Response, UpstreamError> {
        let model = request
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_model.clone());
        let payload = crate::request::encode(&request, &model, self.config.max_tokens_field)?;

        let url = format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        );
        let mut builder = self.client.post(url).json(&payload);
        if let Some(api_key) = &self.config.api_key {
            builder = builder.bearer_auth(api_key);
        }

        let response = builder.send().await.map_err(map_reqwest_error)?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| UpstreamError::Network(error.to_string()))?;

        if !status.is_success() {
            return Err(crate::response::decode_error(status.as_u16(), &bytes));
        }

        crate::response::decode(&bytes, &model)
    }

    async fn stream(&self, request: Request) -> Result<EventStream, UpstreamError> {
        let model = request
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_model.clone());
        let payload = crate::request::encode(&request, &model, self.config.max_tokens_field)?;

        let url = format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        );
        let mut builder = self
            .client
            .post(url)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&payload);
        if let Some(api_key) = &self.config.api_key {
            builder = builder.bearer_auth(api_key);
        }

        let response = builder.send().await.map_err(map_reqwest_error)?;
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

pub(crate) fn map_reqwest_error(error: reqwest::Error) -> UpstreamError {
    if error.is_timeout() {
        UpstreamError::Timeout
    } else if error.is_connect() {
        UpstreamError::Network(format!("could not connect to upstream: {error}"))
    } else {
        UpstreamError::Network(error.to_string())
    }
}
