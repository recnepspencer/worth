//! Tier-1 behaviour suite of worth-home.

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
    mod classes;
    mod co_disclosure_world;
    mod fixture;
    mod gates;
    mod governance_reads;
    mod governance_twins;
    mod governed;
    mod group_publication;
    mod incremental_diff_and_history;
    mod inert_rollout;
    mod linked_projection;

    mod access_reuse;
    mod actuator_recovery;
    mod append_storage;
    mod approval_bypass;
    mod approval_evidence;
    mod audit_vectors;
    mod authority_clock;
    mod authority_instants;
    mod authority_posture;
    mod blob_live_set;
    mod blob_reachability;
    mod blob_retention;
    mod bookmark_pins;
    mod bookmark_rights;
    mod branch_admin_rights;
    mod branch_and_data_rights;
    mod branch_history;
    mod branch_lanes;
    mod branch_policies;
    mod branch_scoped_history;
    mod bulk_index_load;
    mod changed_row_rules;
    mod chunked_commits;
    mod clean_reopen;
    mod co_disclosure_class_returns;
    mod co_disclosure_fields;
    mod co_disclosure_laws;
    mod co_disclosure_name_moves;
    mod co_disclosure_placement;
    mod co_disclosure_reads;
    mod co_disclosure_rollout;
    mod cold_derived_missing_head;
    mod cold_derived_transitions;
    mod cold_history;
    mod cold_spilled_merges;
    mod commit_accounts;
    mod commit_fence;
    mod conflict_refusals;
    mod corrupt_blobs;
    mod counter_replays;
    mod criss_cross_laws;
    mod criss_cross_merges;
    mod criss_cross_names;
    mod criss_cross_vectors;
    mod delegated_governance;
    mod derived_chains;
    mod derived_moves;
    mod derived_necessity;
    mod derived_recovery;
    mod derived_rollups;
    mod disclosed_counts;
    mod disclosed_lineage;
    mod disclosed_reads;
    mod durable_leases;
    mod effect_ledger;
    mod elevation_confinement;
    mod emergency_elevation;
    mod environment_fork_copies;
    mod environment_forks;
    mod field_decisions;
    mod field_merge_vectors;
    mod field_merges;
    mod followed_invariants;
    mod followed_paths;
    mod fork_grants;
    mod formal_vectors;
    mod gate_readiness_twins;
    mod gate_transitions;
    mod gesture_adoption;
    mod gesture_vectors;
    mod governance_vectors;
    mod graph_laws;
    mod group_summary;
    mod hidden_claims;
    mod history_line_retention;
    mod index_batches;
    mod index_vectors;
    mod inherited_rights;
    mod kept_links;
    mod kept_references;
    mod keyed_outputs;
    mod later_revocations;
    mod law_parity;
    mod live_and_naming;
    mod live_footprints;
    mod live_postures;
    mod manifest_fingerprint;
    mod manual_fields;
    mod manual_resolution;
    mod memo_retirement;
    mod merge_admission;
    mod merge_approvals;
    mod merge_authority;
    mod merged_uniqueness;
    mod moved_entities;
    mod moved_uniqueness;
    mod named_edge_authority;
    mod naming_replay;
    mod observed_publication;
    mod ordered_key_parity;
    mod page_frames;
    mod page_security_headers;
    mod partition_isolation;
    mod partition_moves;
    mod pending_source_previews;
    mod preview_release_faults;
    mod producer_fences;
    mod quint_traces;
    mod readiness_twins;
    mod recovery_scaling;
    mod refusal_twins;
    mod refused_reopen;
    mod relation_target_abilities;
    mod reopen_recovery;
    mod replay_fencing;
    mod replay_vectors;
    mod replayed_laws;
    mod restamp_vectors;
    mod route_vectors;
    mod rule_rollout;
    mod schedule_firing;
    mod scope_move;
    mod speculative_discard_lanes;
    mod spilled_backups;
    mod spilled_disclosure;
    mod spilled_index_wakeups;
    mod spilled_policy_facts;
    mod spilled_withheld_twins;
    mod staged_derived_blobs;
    mod strict_throughput;
    mod unknown_grant_abilities;
    mod withheld_changes;
}
