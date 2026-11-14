//! The upstream provider trait.

use std::pin::Pin;

use async_trait::async_trait;
use futures_util::Stream;

use crate::error::UpstreamError;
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

    /// The default reasoning `format` this upstream stamps on encrypted
    /// reasoning.
    ///
    /// A fallback for adapters whose dialect is fixed. An adapter that learns
    /// the dialect per item (one host can serve several vendors) returns `None`
    /// and reports it with `Event::ReasoningFormat` instead.
    fn reasoning_format(&self) -> Option<&'static str> {
        None
    }

    /// Complete a request without streaming.
    async fn complete(&self, request: Request) -> Result<Response, UpstreamError>;

    /// Stream a request.
    ///
    /// Providers that do not implement streaming return an unsupported error.
    async fn stream(&self, request: Request) -> Result<EventStream, UpstreamError> {
        let _ = request;
        Err(UpstreamError::unsupported(
            "streaming is not supported by this upstream yet",
        ))
    }
}
