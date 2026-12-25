//! Talks to running servers over real connections.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod access;
mod client;
mod files;
mod jobs;
mod limits;
mod results;
mod routes;
