//! The declaration surface through the public API: three domain programs,
//! binary values, field types, assembly refusals, invariant scopes,
//! persistent names and the compile-time fences.
mod suite {
    mod assembly_refusals;
    mod binary_values;
    mod compile_fences;
    mod field_types;
    mod invariant_scopes;
    mod ledger_program;
    mod netlist_program;
    mod persistent_names;
    mod spatial_graph_program;
}
