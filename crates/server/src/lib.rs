#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! OpenResponses-compatible local gateway.

pub mod config;
pub mod routes;

use axum::Router;

/// Build the application router.
pub fn app() -> Router {
    routes::router()
}
