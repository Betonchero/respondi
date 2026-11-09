//! The OpenAI Chat Completions client.

use async_trait::async_trait;
use respondi_core::{Upstream, UpstreamError};
use respondi_ir::{Request, Response};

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
}

fn map_reqwest_error(error: reqwest::Error) -> UpstreamError {
    if error.is_timeout() {
        UpstreamError::Timeout
    } else if error.is_connect() {
        UpstreamError::Network(format!("could not connect to upstream: {error}"))
    } else {
        UpstreamError::Network(error.to_string())
    }
}
