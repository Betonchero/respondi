//! The upstream provider trait.

use std::pin::Pin;

use async_trait::async_trait;
use futures_util::Stream;

use crate::error::UpstreamError;
use crate::exchange::ExchangeTrace;
use respondi_ir::{Event, Request, Response};

/// A stream of neutral events.
pub type EventStream = Pin<Box<dyn Stream<Item = Result<Event, UpstreamError>> + Send>>;

/// A provider that can complete and stream responses.
#[async_trait]
pub trait Upstream: Send + Sync {
    /// The model used when a request does not name one.
    fn default_model(&self) -> &str {
        ""
    }

    /// The fixed reasoning `format` this upstream stamps on encrypted
    /// reasoning.
    ///
    /// A fallback for adapters whose dialect is fixed and configured. An
    /// adapter that learns the dialect per item (one host can serve several
    /// vendors), or disables encrypted reasoning, returns `None` and reports a
    /// format with `Event::ReasoningFormat` only when it has one.
    fn reasoning_format(&self) -> Option<&str> {
        None
    }

    /// Complete a request without streaming.
    async fn complete(&self, request: Request) -> Result<Response, UpstreamError>;

    /// Complete a request, recording the provider-native exchange in `trace`.
    ///
    /// The default delegates to [`Upstream::complete`], so a provider that does
    /// not capture a native body keeps working unchanged.
    async fn complete_traced(
        &self,
        request: Request,
        trace: &mut ExchangeTrace,
    ) -> Result<Response, UpstreamError> {
        let _ = trace;
        self.complete(request).await
    }

    /// Stream a request.
    ///
    /// Providers that do not implement streaming return an unsupported error.
    async fn stream(&self, request: Request) -> Result<EventStream, UpstreamError> {
        let _ = request;
        Err(UpstreamError::unsupported(
            "streaming is not supported by this upstream yet",
        ))
    }

    /// Stream a request, recording the provider-native exchange in `trace`.
    ///
    /// The default delegates to [`Upstream::stream`].
    async fn stream_traced(
        &self,
        request: Request,
        trace: &mut ExchangeTrace,
    ) -> Result<EventStream, UpstreamError> {
        let _ = trace;
        self.stream(request).await
    }
}
