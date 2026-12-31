//! Tier-2 courts of worth-relational.

mod suite {
    mod checkpointed_derived_parts;
    mod close_under_publication;
    mod cold_derived;
    mod commit_pipeline;
    mod composite_store_scaling;
    mod concurrent_branches;
    mod court_home;
    mod decoded_cache;
    mod derived_deferred_readers;
    mod derived_deleted_upstream;
    mod derived_fork_scaling;
    mod derived_replays;
    mod derived_settlement;
    mod disclosure_postures;
    mod effect_reports;
    mod excel_cluster_scan;
    mod excel_derived;
    mod excel_moves;
    mod fork_grants;
    mod grants_and_step_up;
    mod held_commit_costs;
    mod hundred_thousand_cell_gate;
    mod index_history;
    mod index_probes;
    mod indexed_disclosure;
    mod inherited_grants;
    mod journal_scaling;
    mod keyed_runs;
    mod large_geometry_spillover;
    mod lifecycle_and_gold;
    mod lifecycle_gates;
    mod merge_dead_names;
    mod merge_deleted_entities;
    mod merge_deleted_entity_ties;
    mod merge_gate_admission;
    mod multi_branch_concurrency;
    mod naming;
    mod naming_disclosure;
    mod naming_groups;
    mod naming_merges;
    mod paged_checkpoints;
    mod part_graph;
    mod plate_publication;
    mod policy_equivalence;
    mod post_checkpoint_equivalence;
    mod process_kill_and_reopen;
    mod recorded_read_costs;
    mod recovered_sharing;
    mod reference_scaling;
    mod referential_integrity;
    mod relational_signal_vectors;
    mod row_layout_costs;
    mod security_plane;
    mod settlement_persistence;
    mod solid_page_spans;
    mod soundness_traps_on_commits;
    mod soundness_traps_on_effects_and_time;
    mod supplier_settled_pairs;
    mod table_scoped_reads;
    mod upstream_history;
    mod walks;
    mod warm_reads;

    use worth_exec::{
        issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
    };

    /// Repeated simulations of one Home share its entity IDs and page layout.
    fn paired_key() -> worth_store::BirthKey {
        worth_store::BirthKey::new([19; 32]).unwrap()
    }

    /// The work of a caller that neither bounds nor cancels its request.
    fn unbounded_work() -> Work {
        issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            uncancellable_token(),
        )
    }
}
