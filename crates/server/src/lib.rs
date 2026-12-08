#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! OpenResponses-compatible local gateway.

pub mod catalog;
pub mod config;
pub(crate) mod conversation;
pub mod error;
pub mod media;
pub mod metrics;
pub(crate) mod request_log;
pub mod routes;
pub(crate) mod routing;
pub mod state;
pub mod ui;
pub mod ws;

use axum::Router;

pub use state::AppState;

/// Build the application router.
pub fn app(state: AppState) -> Router {
    routes::router(state)
}
