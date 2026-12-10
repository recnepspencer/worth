//! Values, codecs, secrets, clocks and calendars through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    reason = "tests fail loudly on unexpected values and index fixtures they built"
)]
mod suite {
    mod calendar;
    mod column_law;
    mod ordered_keys;
    mod refusals;
    mod scalars;
    mod schema;
    mod secrets;
}
