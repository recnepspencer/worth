//! The declaration surface through the public API: domain programs, binary
//! values, field types, field indexes, domain abilities and governance,
//! naming schemes, expression filters over disclosed rows, assembly refusals, invariant scopes, persistent names and
//! the compile-time fences.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "tests fail loudly on an unexpected outcome, index rows and fixtures they built, and name the refusal they did not expect"
)]
mod suite {
    mod assembly_refusals;
    mod binary_values;
    mod branch_policies;
    mod compile_fences;
    mod domain_abilities;
    mod expression_filters;
    mod field_indexes;
    mod field_types;
    mod governance_declarations;
    mod invariant_scopes;
    mod ledger_program;
    mod naming_schemes;
    mod netlist_program;
    mod persistent_names;
    mod spatial_graph_program;
    mod storage_laws;
}
