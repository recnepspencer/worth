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
    mod causal_components;
    mod causal_recompute;
    mod counter_sums;
    mod directed_patches;
    pub(crate) mod field_policies;
    mod gates;
    mod history_walks;
    mod key_correspondence;
    mod lifecycle_restoration;
    mod merge_plan;
    mod naming;
    mod parent_edges;
}
