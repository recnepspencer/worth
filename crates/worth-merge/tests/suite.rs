//! The merge kernels through the crate's public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests fail loudly on unexpected values, index fixtures they built and cast small test counts"
)]
mod suite {
    mod additive_sets;
    mod counter_sums;
    mod field_policies;
    mod gates;
    mod history_walks;
    mod lww_registers;
    mod merge_plan;
    mod naming;
    mod prefer_richer;
    mod refusal_rulings;
}
