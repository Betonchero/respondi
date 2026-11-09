//! In-process request metrics.
//!
//! Counters are kept in atomics and are surfaced through structured logs; v0
//! deliberately does not expose a metrics endpoint, so the public surface stays
//! `/v1/responses` plus `/healthz`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Counters accumulated since process start.
#[derive(Debug, Default)]
pub struct Metrics {
    requests_total: AtomicU64,
    requests_failed: AtomicU64,
    streams_total: AtomicU64,
    upstream_errors: AtomicU64,
    latency_micros_total: AtomicU64,
}

/// A point-in-time copy of the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricsSnapshot {
    /// Every handled HTTP request.
    pub requests_total: u64,
    /// Requests that returned a 4xx or 5xx status.
    pub requests_failed: u64,
    /// Requests that asked for a streamed response.
    pub streams_total: u64,
    /// Upstream failures observed while starting a request.
    pub upstream_errors: u64,
    /// Mean request latency in milliseconds.
    pub average_latency_ms: u64,
}

impl Metrics {
    /// Record a completed request.
    pub fn record_request(&self, status: u16, elapsed: Duration) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
        if status >= 400 {
            self.requests_failed.fetch_add(1, Ordering::Relaxed);
        }
        self.latency_micros_total
            .fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);
    }

    /// Record that a request asked for a stream.
    pub fn record_stream(&self) {
        self.streams_total.fetch_add(1, Ordering::Relaxed);
    }

    /// Record an upstream failure.
    pub fn record_upstream_error(&self) {
        self.upstream_errors.fetch_add(1, Ordering::Relaxed);
    }

    /// Copy the current counters.
    pub fn snapshot(&self) -> MetricsSnapshot {
        let requests_total = self.requests_total.load(Ordering::Relaxed);
        let latency_micros_total = self.latency_micros_total.load(Ordering::Relaxed);
        let average_latency_ms = latency_micros_total
            .checked_div(requests_total)
            .map(|micros| micros / 1000)
            .unwrap_or(0);

        MetricsSnapshot {
            requests_total,
            requests_failed: self.requests_failed.load(Ordering::Relaxed),
            streams_total: self.streams_total.load(Ordering::Relaxed),
            upstream_errors: self.upstream_errors.load(Ordering::Relaxed),
            average_latency_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_track_requests_and_failures() {
        let metrics = Metrics::default();
        metrics.record_request(200, Duration::from_millis(10));
        metrics.record_request(500, Duration::from_millis(30));
        metrics.record_stream();
        metrics.record_upstream_error();

        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.requests_total, 2);
        assert_eq!(snapshot.requests_failed, 1);
        assert_eq!(snapshot.streams_total, 1);
        assert_eq!(snapshot.upstream_errors, 1);
        assert_eq!(snapshot.average_latency_ms, 20);
    }
}
