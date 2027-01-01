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
    /// Adversarial descriptor. The capability positions are real, but its
    /// executable declaration deliberately omits the entire set.
    pub struct Unlisted<S>(std::marker::PhantomData<S>);
    impl<S: worth_query_decl::lowering::WorthReadSet> worth_query_decl::lowering::WorthReadSet
        for Unlisted<S>
    {
        type Permissions = S::Permissions;
        const READS: &'static [worth_query_decl::lowering::Read] = &[];
    }
    impl<S: worth_query_decl::__macro::ReadAt<Op>, Op> worth_query_decl::__macro::ReadAt<Op>
        for Unlisted<S>
    {
        type At = S::At;
    }

    mod finite_floats;
    mod fixture;
    mod inert_rollout;
    mod linked_projection_seals;
    mod one_job;

    mod action_approvals;
    mod action_required_abilities;
    mod actions_and_producers;
    mod adopted_previews;
    mod answer_line;
    mod appraisal;
    mod approval_trigger_identity;
    mod approvals_declared_later;
    mod approved_case;
    mod approved_publication;
    mod atomic_branch_records;
    mod atomic_governance;
    mod atomic_refs;
    mod attempt_queries;
    mod backup;
    mod bank_world;
    mod blob_custody;
    mod block_depth;
    mod bookmark_authority;
    mod bookmark_pins;
    mod bookmark_races;
    mod bound_rules;
    mod bounded_jobs;
    mod branch_and_data_rights;
    mod branch_authority;
    mod branch_existence;
    mod branch_landing;
    mod branch_lifecycle_rights;
    mod branch_pins;
    mod branch_policies;
    mod branch_probes;
    mod branch_tags;
    mod branching_document;
    mod budgeted_decoding;
    mod cache_refinement_vectors;
    mod cad_review;
    mod candidate_memos;
    mod capability_probes;
    mod causal_inspection;
    mod changed_row_rules;
    mod cold_formula_causes;
    mod cold_formula_sibling_writes;
    mod commit_accounts;
    mod compile_fences;
    mod composed_parts;
    mod config_refusals;
    mod crash_recovery;
    mod daymark;
    mod declared_reads;
    mod delegated_grants;
    mod delegated_revocation;
    mod derived_disputes;
    mod derived_inserts;
    mod directory_open;
    mod disclosure_twins;
    mod display_history;
    mod display_question;
    mod durable_heads;
    mod durable_leases;
    mod edit_ordered;
    mod effect_dispatch;
    mod effect_standing_from_origin;
    mod effect_standing_races;
    mod effects_and_schedules;
    mod emergency_elevation;
    mod emitted_member_footprints;
    mod error_and_firewall;
    mod evolving_byte_uses;
    mod field_history;
    mod field_merge;
    mod field_write_authority;
    mod followed_path_invariants;
    mod footprint_memo;
    mod front_door_security;
    mod frozen_class;
    mod gate_expiry;
    mod gate_subjects;
    mod gesture_vectors;
    mod gestures_and_media;
    mod governance_races;
    mod governance_reads;
    mod grant_standing;
    mod graph_and_names;
    mod graph_walks;
    mod head_token_disclosure;
    mod hidden_refusals;
    mod history_tree;
    mod history_vectors;
    mod home_reads_and_nonces_in_actions;
    mod home_wide_protection;
    mod host_quint_trace;
    mod inherited_catalog;
    mod keyed_idempotency;
    mod keyed_outputs;
    mod keyed_previews;
    mod keyed_projections;
    mod keyed_rows;
    mod lapsing_reads;
    mod large_imports;
    mod lean_vectors;
    mod lent_work;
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
    mod memo_retirement;
    mod merge_preview_and_log;
    mod merge_review_drafts;
    mod merge_review_rights;
    mod merged_invariants;
    mod merged_relation_invariants;
    mod name_relays;
    mod named_abilities;
    mod naming_feedback;
    mod native_diagnostics;
    mod native_reads;
    mod native_writes;
    mod observed_channels;
    mod ordered_demands;
    mod owned_records;
    mod pinned_revocation;
    mod placed_occurrences;
    mod placed_principals;
    mod planned_queries;
    mod posture_isolation;
    mod prefix_and_open_ranges;
    mod prepared_replay;
    mod preview_index_images;
    mod preview_publish;
    mod principal_bound_replays;
    mod principal_grants;
    mod producer_dependencies;
    mod provider_standing_list;
    mod public_faces;
    mod publication_gates;
    mod publication_preconditions;
    mod purpose_bound_custom_acting;
    mod query_pages;
    mod rank_stage_holds;
    mod ranked_ties;
    mod readiness_disclosure;
    mod record_expiry;
    mod recorded_watch;
    mod records_and_home_rows;
    mod refusal_audience;
    mod refusal_kinds;
    mod refused_insertions;
    mod relation_invariants;
    mod relation_posture_twins;
    mod relation_target_abilities;
    mod release_refusals;
    mod renamed_views;
    mod reparenting;
    mod retention_races;
    mod retired_name_scopes;
    mod reviewed_basis;
    mod reviewed_cherry_pick;
    mod reviewed_revert;
    mod s8_entity_identity_and_history;
    mod s8_scaling_regressions;
    mod same_branch_rebase;
    mod same_named_row_types;
    mod schedule_definers;
    mod schedule_reads;
    mod scope_twins;
    mod sealed_home_records;
    mod sealed_release_branches;
    mod secret_reveal;
    mod settlement_attempts;
    mod settlement_indexes;
    mod shadow_row_types;
    mod shared_causal_graphs;
    mod shared_inputs;
    mod spatial_and_each_indexes;
    mod spatial_partition;
    mod speculative_branches_at_close;
    mod spilled_effect_payloads;
    mod spilled_set_members;
    mod spilled_sibling_writes;
    mod spine_projections;
    mod standing_races;
    mod steward_fences;
    mod steward_governance;
    mod stock_ledger;
    mod stock_movement;
    mod stockroom;
    mod stored_checks;
    mod supplied_answers;
    mod tier_one_producers;
    mod topological_ranks;
    mod transition_gates;
    mod transparent_spillover;
    mod typed_batches;
    mod typed_splits;
    mod unchanged_projections;
    mod unique_rollout;
    mod unrestricted_disclosure;
    mod valid_until;
    mod whole_table_readings;
    mod wide_rows;
    mod witnessed_rows;
    mod worker_vectors;
    mod write_door_matrix;
    mod write_preconditions;
    mod zero_write_previews;
}
