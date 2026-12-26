//! Behavioural suite for the expression language, through the public API.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm,
    reason = "test assertions fail loudly by design: a panic is the failure report"
)]

mod suite {
    mod arithmetic;
    mod collections;
    mod dates;
    mod fixtures;
    mod functions;
    mod identity;
    mod metering;
    mod operand_bounds;
    mod operand_fields;
    mod parsing;
    mod rounding;
    mod text;
}
