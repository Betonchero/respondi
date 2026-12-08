//! Capture of the provider-native request for opt-in request logging.

use serde::Serialize;
use serde_json::Value;

use crate::headers::HeaderInfo;
use crate::transforms::ResolvedTransform;

/// One request transform as it applied to a provider-native body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TraceTransform {
    /// The transform id.
    pub id: String,
    /// Where the script came from, such as `inline` or `file:path`.
    pub source: String,
    /// The jq program.
    pub script: String,
}

impl From<ResolvedTransform> for TraceTransform {
    fn from(transform: ResolvedTransform) -> Self {
        Self {
            id: transform.id,
            source: transform.source,
            script: transform.script,
        }
    }
}

/// The provider-native request as an adapter saw it.
///
/// A disabled trace makes every capture a no-op, so an adapter never clones a
/// body or resolves transforms unless the operator turned request logging on.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExchangeTrace {
    enabled: bool,
    request_before: Option<Value>,
    request_after: Option<Value>,
    headers: Vec<HeaderInfo>,
    transforms: Vec<TraceTransform>,
}

impl ExchangeTrace {
    /// A trace that discards every capture.
    pub fn disabled() -> Self {
        Self::default()
    }

    /// A trace that records the provider-native request.
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    /// Whether capture is enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The encoded body before request transforms ran.
    pub fn request_before(&self) -> Option<&Value> {
        self.request_before.as_ref()
    }

    /// The encoded body exactly as sent.
    pub fn request_after(&self) -> Option<&Value> {
        self.request_after.as_ref()
    }

    /// The effective custom headers, with secrets redacted.
    pub fn headers(&self) -> &[HeaderInfo] {
        &self.headers
    }

    /// The effective request transforms, in apply order.
    pub fn transforms(&self) -> &[TraceTransform] {
        &self.transforms
    }

    /// Record a provider-native request. A disabled trace ignores it.
    pub fn record_request(
        &mut self,
        before: Value,
        after: Value,
        headers: Vec<HeaderInfo>,
        transforms: Vec<ResolvedTransform>,
    ) {
        if !self.enabled {
            return;
        }
        self.request_before = Some(before);
        self.request_after = Some(after);
        self.headers = headers;
        self.transforms = transforms.into_iter().map(TraceTransform::from).collect();
    }
}
