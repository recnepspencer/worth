//! The worth-review-pkg suite.

#![allow(
    clippy::unwrap_used,
    reason = "behaviour tests fail loudly on unexpected outcomes; a panic is the assertion"
)]

mod suite {
    mod cad_review;
    mod derived;
}
