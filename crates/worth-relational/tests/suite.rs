//! Tier-1 behaviour suite of worth-relational.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    clippy::wildcard_enum_match_arm,
    reason = "behaviour tests fail loudly on unexpected outcomes; a panic is the assertion"
)]

mod suite {
    mod authority_lane_scaling;
    mod checkpoint_flush;
    mod components;
    mod durable_heads;
    mod frozen_emissions;
    mod holder_histories;
    mod large_page_bodies;
    mod lease_counters;
    mod page_cache;
    mod readings;
    mod reduced_disclosure;
    mod refusal_reporting;
    mod refusal_specs;
    mod relation_fold;
    mod signed_receipt;
    mod storage_fingerprints;
    mod stored_cell_depth;
    mod stored_value_conformance;

    mod co_disclosure_schemas;
    mod followed_schema;
    mod hop_predicate_policies;
    mod joined_reads;
    mod lapsing_disclosure;
    mod multikey_numbers;
    mod prepared_commit_parity;
    mod producer_fences;
    mod purpose_bound_acting;
    mod released_reads;
    mod retired_surfaces;
}
