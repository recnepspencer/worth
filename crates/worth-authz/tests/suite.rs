//! Authorization, closure maintenance, disclosure and governance through the
//! public API, as `worth-relational` will call them.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::as_conversions,
    clippy::panic,
    reason = "tests fail loudly on an unexpected refusal, index fixtures they built, and size them with literal casts"
)]
mod suite {
    mod ancestor_memo;
    mod approval_quorums;
    mod branch_data_separation;
    mod branch_isolation;
    mod capability_fields;
    mod closure_maintenance;
    mod closure_stress;
    mod conflict_of_interest;
    mod counting_facts;
    mod custom_abilities;
    mod delegation_chains;
    mod disclosed_operations;
    pub mod disclosure_projection;
    mod early_exit;
    mod fresh_reauth;
    mod governance_gates;
    mod grant_standing;
    mod grant_windows;
    mod lean_conformance;
    mod membership_closure;
    mod noninterference_twins;
    mod optional_disclosure;
    mod page_store;
    mod paged_corpus;
    mod parallel_decisions;
    mod partition_tallies;
    mod path_rules;
    mod purpose_binding;
    mod quint_traces;
    mod ranking_visibility;
    mod reachability_oracle;
    mod rebac_decisions;
    mod separation_of_duty;
    mod twin_worlds;
    mod wide_ability_tables;
    mod witness_release_vectors;
    mod witnessed_rows;
    mod world;
}
