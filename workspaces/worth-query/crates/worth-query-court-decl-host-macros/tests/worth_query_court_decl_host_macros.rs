//! A small task board declared through the Query derives and run end to end.
#![forbid(unsafe_code)]
#![recursion_limit = "256"]
#[path = "worth_query_court_decl_host_macros/binary_columns.rs"]
mod binary_columns;
#[path = "worth_query_court_decl_host_macros/binary_columns_compile.rs"]
mod binary_columns_compile;
#[path = "worth_query_court_decl_host_macros/fresh_relation_dx/mod.rs"]
mod fresh_relation_dx;
#[path = "worth_query_court_decl_host_macros/gate_zero_cad_feature.rs"]
mod gate_zero_cad_feature;
#[path = "worth_query_court_decl_host_macros/gate_zero_edge_payload.rs"]
mod gate_zero_edge_payload;
#[path = "worth_query_court_decl_host_macros/gate_zero_reading.rs"]
mod gate_zero_reading;
#[macro_use]
#[path = "worth_query_court_decl_host_macros/fixture_owner_authorization.rs"]
mod fixture_owner_authorization;
#[path = "worth_query_court_decl_host_macros/access_fragment_dx/mod.rs"]
mod access_fragment_dx;
#[path = "worth_query_court_decl_host_macros/admission_time_dx/mod.rs"]
mod admission_time_dx;
#[path = "worth_query_court_decl_host_macros/auth_trace.rs"]
mod auth_trace;
#[path = "worth_query_court_decl_host_macros/authorization_contract_open.rs"]
mod authorization_contract_open;
#[path = "worth_query_court_decl_host_macros/body_admission_time_dx/mod.rs"]
mod body_admission_time_dx;
#[path = "worth_query_court_decl_host_macros/branch_merge_dx/mod.rs"]
mod branch_merge_dx;
#[path = "worth_query_court_decl_host_macros/causal_merge_dx/mod.rs"]
mod causal_merge_dx;
#[path = "worth_query_court_decl_host_macros/content_case_dx/mod.rs"]
mod content_case_dx;
#[path = "worth_query_court_decl_host_macros/cost/mod.rs"]
mod cost;
#[path = "worth_query_court_decl_host_macros/coupled_feature_dx/mod.rs"]
mod coupled_feature_dx;
#[path = "worth_query_court_decl_host_macros/determinism/custody.rs"]
mod determinism;
#[path = "worth_query_court_decl_host_macros/diamond_readiness/mod.rs"]
mod diamond_readiness;
#[path = "worth_query_court_decl_host_macros/domain_refusal_dx/mod.rs"]
mod domain_refusal_dx;
#[path = "worth_query_court_decl_host_macros/embedded_home/mod.rs"]
mod embedded_home;
#[path = "worth_query_court_decl_host_macros/exclusive_case_dx/mod.rs"]
mod exclusive_case_dx;
#[path = "worth_query_court_decl_host_macros/execution_authority.rs"]
mod execution_authority;
#[path = "worth_query_court_decl_host_macros/feature_refresh/mod.rs"]
mod feature_refresh;
#[path = "worth_query_court_decl_host_macros/governed_inspect_dx/mod.rs"]
mod governed_inspect_dx;
#[path = "worth_query_court_decl_host_macros/local_calendar_dx.rs"]
mod local_calendar_dx;
#[path = "worth_query_court_decl_host_macros/macros/mod.rs"]
mod macros;
#[path = "worth_query_court_decl_host_macros/multi_operation_dx/mod.rs"]
mod multi_operation_dx;
#[path = "worth_query_court_decl_host_macros/observed/mod.rs"]
mod observed;
#[path = "worth_query_court_decl_host_macros/owned_children_dx/mod.rs"]
mod owned_children_dx;
#[path = "worth_query_court_decl_host_macros/owned_view_dx/mod.rs"]
mod owned_view_dx;
#[path = "worth_query_court_decl_host_macros/principal_registry_nominal_dx/mod.rs"]
mod principal_registry_nominal_dx;
#[path = "worth_query_court_decl_host_macros/producer_fragment_dx/mod.rs"]
mod producer_fragment_dx;
#[path = "worth_query_court_decl_host_macros/program_home_dispatch_dx/mod.rs"]
mod program_home_dispatch_dx;
#[path = "worth_query_court_decl_host_macros/rebac_dx/mod.rs"]
mod rebac_dx;
#[path = "worth_query_court_decl_host_macros/rebac_eligibility_dx/mod.rs"]
mod rebac_eligibility_dx;
#[path = "worth_query_court_decl_host_macros/rebac_rooted_capability_dx/mod.rs"]
mod rebac_rooted_capability_dx;
#[path = "worth_query_court_decl_host_macros/rebac_transitive_dx/mod.rs"]
mod rebac_transitive_dx;
#[path = "worth_query_court_decl_host_macros/recurring_rule_dx.rs"]
mod recurring_rule_dx;
#[path = "worth_query_court_decl_host_macros/rooted_subject_transfer_dx/mod.rs"]
mod rooted_subject_transfer_dx;
#[path = "worth_query_court_decl_host_macros/scope_access_dx/mod.rs"]
mod scope_access_dx;
#[path = "worth_query_court_decl_host_macros/secret_custody/mod.rs"]
mod secret_custody;
#[path = "worth_query_court_decl_host_macros/semantic_git_trace.rs"]
mod semantic_git_trace;
#[path = "worth_query_court_decl_host_macros/session_reading/mod.rs"]
mod session_reading;
#[path = "worth_query_court_decl_host_macros/session_schedule.rs"]
mod session_schedule;
#[path = "worth_query_court_decl_host_macros/sparse_index_dx/mod.rs"]
mod sparse_index_dx;
#[path = "worth_query_court_decl_host_macros/spatial_index_dx/mod.rs"]
mod spatial_index_dx;
#[path = "worth_query_court_decl_host_macros/standing_grant_dx/mod.rs"]
mod standing_grant_dx;
#[path = "worth_query_court_decl_host_macros/test_directory.rs"]
mod test_directory;
#[path = "worth_query_court_decl_host_macros/time.rs"]
mod time;
#[path = "worth_query_court_decl_host_macros/unified_hard_dx/mod.rs"]
mod unified_hard_dx;
#[path = "worth_query_court_decl_host_macros/workflow_birth_time_dx/mod.rs"]
mod workflow_birth_time_dx;
#[path = "worth_query_court_decl_host_macros/workspace_undo_dx/mod.rs"]
mod workspace_undo_dx;
