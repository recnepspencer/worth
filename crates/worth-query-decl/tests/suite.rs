//! The declaration surface through the public API: domain programs, binary
//! values, field types, field indexes, domain abilities and governance,
//! naming schemes, expression filters over disclosed rows, assembly refusals, invariant scopes, persistent names and
//! the compile-time fences.
mod suite {
    mod assembly_refusals;
    mod binary_values;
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
}
