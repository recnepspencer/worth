//! The worth-devtools black-box suite: the governed dock and its tap on a
//! live home, and the offline store commands on a real directory.
#![allow(
    clippy::expect_used,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]

mod suite {
    mod audit;
    mod causal_inspection;
    mod dock_rights;
    mod dock_rows;
    mod dock_twins;
    mod dock_viewers;
    mod docked;
    mod fixture;
    mod governed_dock;
    mod inspection;
    mod live_report;
    mod offline_store;
    mod schema_catalog;
    mod store_bitrot;
    mod transaction_tap;
}
