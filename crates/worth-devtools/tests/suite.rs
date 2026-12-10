//! The worth-devtools black-box suite: the governed dock and its tap on a
//! live home, and the offline store commands on a real directory.
#![allow(
    clippy::expect_used,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]

mod suite {
    mod fixture;
    mod governed_dock;
    mod offline_store;
    mod schema_catalog;
    mod store_bitrot;
    mod transaction_tap;
}
