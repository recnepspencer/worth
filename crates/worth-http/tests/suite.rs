//! worth-http over live HTTP/2 on loopback TLS 1.3: one binary, one
//! module per property.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "tests fail loudly on an unexpected refusal and slice the fixtures they built"
)]

mod suite {
    mod fixture;
    mod signing;
    mod wire;

    mod admission_trace;
    mod authentication;
    mod blob_transfers;
    mod branch_selection;
    mod drain_and_shutdown;
    mod hybrid_tls;
    mod idempotent_actions;
    mod live_streams;
    mod webhook_authentication;
    mod webhook_receipts;
}
