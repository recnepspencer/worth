//! The worth-devtools black-box suite: the governed dock and its tap on a
//! live home, and the offline store commands on a real directory.
#![allow(
    clippy::expect_used,
    reason = "tests assert on fixed fixtures; a panic is the failure report"
)]

mod suite {
    mod admission_certification;
    mod audit;
    mod causal_inspection;
    mod fixture;
    mod governed_dock;
    mod inspection;
    mod live_report;
    mod offline_store;
    mod provider_conformance;
    mod schema_catalog;
    mod store_bitrot;
    mod transaction_tap;
    mod workload_certification;
}
