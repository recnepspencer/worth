//! The declaration surface through the public API: domain programs, binary
//! values, field types, field indexes, domain abilities and governance,
//! naming schemes, expression filters over disclosed rows, assembly refusals, invariant scopes, rules reading along relations and paths of them, persistent names and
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
    mod bound_rules;
    mod branch_policies;
    mod compile_fences;
    mod composed_program;
    mod domain_abilities;
    mod evolved_layout_refusals;
    mod evolved_layouts;
    mod evolving_field_comparisons;
    mod evolving_field_identity;
    mod expression_filters;
    mod field_indexes;
    mod field_types;
    mod fold_inputs;
    mod follow_paths;
    mod formula_assembly;
    mod gate_subject_identity;
    mod governance_declarations;
    mod group_index;
    mod invariant_scopes;
    mod ledger_program;
    mod listed_declarations;
    mod macro_hygiene;
    mod naming_schemes;
    mod netlist_program;
    mod observed_channels;
    mod opaque_payloads;
    mod output_in_field;
    mod persistent_names;
    mod principal_entities;
    mod producer_refusals;
    mod projected_reads;
    mod query_access;
    mod query_plan;
    mod read_capabilities;
    mod reference_posture;
    mod relation_rule_assembly;
    mod relation_rules;
    mod root_userland_surface;
    mod settled_pairs;
    mod settled_paths;
    mod spatial_graph_program;
    mod storage_laws;
    mod structural_settled;
    mod summary;
    mod table_collisions;
    mod target_and_action_abilities;
    mod worth_scalar;

    use worth_query_decl::lowering::CheckReads;

    /// What a host that neither bounds the check nor lets it look beyond its
    /// rows hands it.
    fn no_lookups() -> CheckReads<'static> {
        CheckReads {
            charge: &|_| Ok(()),
            lookups: None,
        }
    }
}
