//! The worth-query-host suite: one binary, one module per property.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::as_conversions,
    clippy::let_underscore_must_use,
    reason = "behaviour tests fail loudly on unexpected outcomes; a panic is the assertion"
)]

mod suite {
    mod fixture;
    mod inert_rollout;

    mod action_approvals;
    mod action_required_abilities;
    mod actions_and_producers;
    mod approval_trigger_identity;
    mod approvals_declared_later;
    mod atomic_branch_records;
    mod atomic_governance;
    mod attempt_queries;
    mod backup;
    mod bank_world;
    mod blob_custody;
    mod block_depth;
    mod bookmark_authority;
    mod bookmark_pins;
    mod bookmark_races;
    mod bound_rules;
    mod branch_and_data_rights;
    mod branch_authority;
    mod branch_existence;
    mod branch_landing;
    mod branch_lifecycle_rights;
    mod branch_pins;
    mod branch_policies;
    mod branch_probes;
    mod branch_tags;
    mod budgeted_decoding;
    mod cache_refinement_vectors;
    mod capability_probes;
    mod causal_inspection;
    mod changed_row_rules;
    mod commit_accounts;
    mod config_refusals;
    mod crash_recovery;
    mod daymark;
    mod delegated_grants;
    mod delegated_revocation;
    mod derived_inserts;
    mod directory_open;
    mod disclosure_twins;
    mod display_history;
    mod durable_heads;
    mod durable_leases;
    mod edit_ordered;
    mod effect_dispatch;
    mod effect_standing_from_origin;
    mod effect_standing_races;
    mod effects_and_schedules;
    mod emergency_elevation;
    mod error_and_firewall;
    mod field_history;
    mod field_merge;
    mod followed_path_invariants;
    mod footprint_memo;
    mod front_door_security;
    mod gesture_vectors;
    mod gestures_and_media;
    mod governance_reads;
    mod grant_standing;
    mod graph_and_names;
    mod graph_walks;
    mod history_tree;
    mod history_vectors;
    mod home_reads_and_nonces_in_actions;
    mod home_wide_protection;
    mod host_quint_trace;
    mod inherited_catalog;
    mod keyed_expected_head;
    mod keyed_idempotency;
    mod keyed_outputs;
    mod keyed_rows;
    mod lapsing_reads;
    mod lean_vectors;
    mod lifecycle;
    mod live_changes;
    mod live_footprints;
    mod live_frames;
    mod live_groups;
    mod live_history_moves;
    mod live_postures;
    mod live_presence_wakes;
    mod live_queries;
    mod live_revocation;
    mod live_scope_moves;
    mod live_switch_disclosure;
    mod lowering_refusals;
    mod merge_preview_and_log;
    mod merge_review_drafts;
    mod merge_review_rights;
    mod merged_invariants;
    mod merged_relation_invariants;
    mod observed_channels;
    mod pinned_revocation;
    mod placed_principals;
    mod posture_isolation;
    mod prefix_and_open_ranges;
    mod principal_bound_replays;
    mod principal_grants;
    mod producer_dependencies;
    mod query_pages;
    mod ranked_ties;
    mod readiness_disclosure;
    mod records_and_home_rows;
    mod refusal_kinds;
    mod refusal_rulings;
    mod refused_insertions;
    mod relation_invariants;
    mod relation_posture_twins;
    mod relation_target_abilities;
    mod release_refusals;
    mod renamed_views;
    mod reparenting;
    mod retention_races;
    mod retired_name_scopes;
    mod same_branch_rebase;
    mod schedule_definers;
    mod schedule_reads;
    mod scope_twins;
    mod sealed_home_records;
    mod secret_reveal;
    mod settlement_indexes;
    mod spatial_and_each_indexes;
    mod speculative_branches_at_close;
    mod spilled_effect_payloads;
    mod spilled_sibling_writes;
    mod spine_projections;
    mod standing_races;
    mod tier_one_producers;
    mod transition_gates;
    mod transparent_spillover;
    mod typed_batches;
    mod typed_splits;
    mod undeclared_rows;
    mod unique_rollout;
    mod unrestricted_disclosure;
    mod wal_frames;
    mod whole_reads;
    mod wide_rows;
    mod worker_vectors;
    mod write_preconditions;
    mod zero_write_previews;
}
