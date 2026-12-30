//! Values, codecs, secrets and clocks through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests fail loudly on unexpected values and index fixtures they built"
)]
mod suite {
    mod cipher_suites;
    mod clock;
    mod column_law;
    mod decode_budget;
    mod exact_sum;
    mod fingerprint_folds;
    mod footprint;
    mod footprint_coalescing;
    mod footprint_resolution;
    mod hybrid_key_wrap;
    mod opaque_writes;
    mod ordered_keys;
    mod refusals;
    mod scalars;
    mod schema;
    mod schema_laws;
    mod secrets;
    mod shared_values;
    mod timestamp_spans;
}
