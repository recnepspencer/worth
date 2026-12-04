#![cfg_attr(
    not(test),
    deny(clippy::iter_over_hash_type, clippy::disallowed_methods)
)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Shared internal Query execution contracts, denial vocabularies, runtime
//! time, observation guards, and leaf primary-graph value/identity types.

#![forbid(unsafe_code)]

mod aggregate_identity;
mod attempt_denial_kind;
mod authorization_denial_kind;
mod computation_denial;
mod conditional_owner;
mod dispatch_journal_denial;
mod entity_key;
mod entity_resolution_denial;
mod execution_denial;
mod execution_observation;
mod generated_output_invariant_denial;
mod home_retirement_owner;
mod keyed_entity_refusal;
mod managed_index_denial;
mod operation_admission_identity;
mod operation_home_retirement;
mod output_projection_denial;
mod owned_relation_refusal;
mod partitioned_tree_observation;
mod preimage_denial;
mod product_activation_denial;
mod product_branch_denial;
mod product_stale;
mod projection_denial;
mod provider_session_denial_kind;
mod publication_access;
mod read_observation;
mod relational_commit_denial;
mod relational_execution_denial;
mod runtime_time;
mod source_facts_allocation;
mod structural_walk_memory;
mod verification_capacity_stop;

mod external_dispatch_attempt_ordinal;

mod aftermath_read_denial;

mod elevation_closure;

mod aftermath_causal_role;

mod invariant_projection_traversal_denial;

mod correction_retention_denial;

mod consumed_output_verification;

mod observed_output_posture;

mod query_omission_posture;

mod provider_idempotency_denial;

mod durable_dispatch_record_denial;

mod commit_denial_stage;

mod committed_dispatch_outbox_read_denial;

mod external_dispatch_attempt_denial;

mod conditional_definition_admission_denial;

mod workflow_compilation_reuse_counters;

mod workflow_instance_progress_counters;

mod workflow_approval_decision;

mod workflow_instance_binding_denial;

mod workflow_proposal_binding_denial;

mod workflow_transition_binding_denial;

mod application_live_control_denial;

mod correction_source_member;

mod execution_lease_denial;

mod granular_transport_merge_denial;

mod inbound_source_posture;

mod inbound_verifier_installation_denial;

mod managed_index_lifecycle;

mod source_expectation_kind;

mod terminal_effect_refusal;

mod projection_content_comparison_fault;

mod dispatch_recorded_observation;

mod inbound_pending_reason;

mod external_effect_correlation_identity;

mod output_readiness_contract_denial;

mod native_field_contract_denial;

mod principal_resolution_denial;

mod external_dispatch_admission_denial;

mod decision_context_dependencies;

mod principal_currentness_capture_stop;

mod computation_call_sequence_denial;

mod pending_name_read;

mod reduction_input_denial;

mod primary_index_currency_denial;

mod inbound_completion_read_denial;

mod inbound_terminal_index_denial;

mod recorded_completion_denial;

mod runtime_source_identity;

mod correction_source_coordinates;

mod inbound_index_repair_denial;

mod inbound_completion_preparation_denial;

mod managed_history_relevance_denial;

mod program_support_retirement_failure;

mod selected_program_owner_denial;

mod indexed_selection_reobserve_denial;

mod full_verification_reason;

mod operation_scope_entity_binding;

mod settlement_registration_stop;

mod publication_recovery_stop;

mod authored_correction_candidate_denial;

pub mod facade;

#[cfg(test)]
mod denial_report_tests;

pub(crate) mod live_admission_denial;

pub(crate) mod conditional_signal_decision;

pub(crate) mod root_path_orientation;

pub(crate) mod query_basis_posture;

pub(crate) mod history_capture_limits;

pub(crate) mod history_page_limits;

pub(crate) mod advancement_denial;

pub(crate) mod consumed_output_verification_stop;

pub(crate) mod managed_index_text_read_denial;

pub(crate) mod dispatch_unresolved_cause;

pub(crate) mod inbound_receipt_posture;

pub(crate) mod selected_program_inspection_denial;

pub(crate) mod source_fact_read_denial;

mod authorization_denial;
mod application_attempt_denial;
mod retained_decision_fact_denial;
mod storage_retention_denial;
mod foreign_advancement_phase;
mod managed_graph_session_denial;
mod decision_read_set_denial;
