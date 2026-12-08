//! Named factory reach follows its semantic owner and exact caller class.
pub(super) const FACTORIES: &[&str] = &[
    "WorthQueryInterimCheckpointRestore",
    "install_home_checkpoint_maintenance",
    "begin_fresh_home_initialization",
    "prepare_fresh_home_schema_installation",
    "from_home_original_bytes",
    "copy_home_input_for_request",
    "from_absent_home_read",
    "from_original_home_read",
    "home_fresh_schema_initialization",
    "registered_authoritative_source",
    "with_authoritative_source",
    "from_owner_publication",
    "from_owner_partition_publication",
    "certification_query",
    "readmit_world_home",
    "admit_fresh_world_home",
    "admit_fresh_home_source",
    "admit_fresh_home_from_source",
    "validate_fresh_source_runtime",
    "validate_fresh_initial_schema_installation",
    "world_fresh_source_admission",
    "home_fresh_query_finalization_parts",
    "home_recovered_query_finalization_parts",
    "fresh_query_finalization_parts",
    "recovered_query_finalization_parts",
    "readmit_prepared_home",
    "begin_after_world_seal",
    "retire_home_maintenance",
    "with_query_retirement_owners",
    "prepare_initial_empty_home_stop",
    "world_composition_runtime",
    "world_recovery_authority",
    "discover_recovered_associated_effects",
    "capture_complete_checkpoint",
    "complete_checkpoint_service",
    "from_native_checkpoint_source",
    "from_home_checkpoint_selection",
    "from_protected_home_source",
    "from_protected_world_journal",
    "query_runtime_handle",
    "prepare_home_program",
    "seal_installed_home_binding",
    "install_application_journal_checkpoints",
    "query_journal_retention",
    "output_blob_store",
    "claim_query_journal_owners",
    "query_journal",
    "into_historical_window_parts",
    "carry_executed_historical_window",
    "prepare_home_program_transition_target",
    "initialize_home_native_schema",
    "prepare_home_native_receiver_schema",
    "finish_fresh_home_native_readmission",
    "finish_existing_home_native_readmission",
    "attach_existing_home_registered_source",
    "attach_existing_home_world",
    "attach_home_registered_source",
    "attach_home_world",
    "prepare_native_schema_for_home",
    "query_finalization_parts",
    "initialize_new_home",
    "query_composition_parts",
    "attach_fresh_home",
    "attach_prepared_home",
    "home_schema_installation_runtime",
    "home_query_finalization_parts",
    "query_publication_home_binding",
    "prepare_query_publication_without_signal",
    "bind_query_native_proposal",
    "complete_query_native_preparation",
    "readmit_no_pending_owners",
    "into_no_pending_home",
    "open_expired_fork_settlement",
    "withdraw_no_effect_original_operation_in_advancement",
    "query_obligations_medium",
    "admit_query_obligations",
    "admit_query_obligation_prefix",
    "acknowledge_query_obligation_commit",
    "acknowledge_query_obligation_no_effect",
    "query_dispatch_journal_operation",
    "admit_query_dispatch",
    "admit_query_dispatch_prefix",
    "acknowledge_query_dispatch_commit",
    "acknowledge_query_dispatch_no_effect",
];

pub(super) fn ownership(name: &str) -> (&'static str, &'static str) {
    if name == "seal_installed_home_binding" {
        (
            "installed-home-binding",
            "crates/worth-proof/src/home_binding.rs",
        )
    } else if matches!(
        name,
        "install_application_journal_checkpoints"
            | "query_journal_retention"
            | "output_blob_store"
            | "claim_query_journal_owners"
            | "query_journal"
    ) {
        (
            "application-journal-composition",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if matches!(
        name,
        "into_historical_window_parts" | "carry_executed_historical_window"
    ) {
        (
            "historical-window-transport",
            "workspaces/worth-store/crates/worth-store-application/src/historical_cursor/query_window.rs",
        )
    } else if name == "open_expired_fork_settlement" {
        (
            "query-fork-original-settlement",
            "workspaces/worth-query/crates/worth-query-publication/",
        )
    } else if name == "withdraw_no_effect_original_operation_in_advancement" {
        (
            "query-original-withdrawal",
            "workspaces/worth-query/crates/worth-query-execution/",
        )
    } else if matches!(
        name,
        "acknowledge_query_obligation_commit" | "acknowledge_query_obligation_no_effect"
    ) {
        ("query-obligation-publication", "crates/worth-proof/")
    } else if name == "admit_query_obligation_prefix" {
        ("query-obligation-prefix", "crates/worth-proof/")
    } else if matches!(name, "query_obligations_medium" | "admit_query_obligations") {
        (
            "query-home-obligations",
            "workspaces/worth-query/crates/worth-query-host/",
        )
    } else if matches!(
        name,
        "acknowledge_query_dispatch_commit" | "acknowledge_query_dispatch_no_effect"
    ) {
        ("query-dispatch-publication", "crates/worth-proof/")
    } else if name == "admit_query_dispatch_prefix" {
        ("query-dispatch-prefix", "crates/worth-proof/")
    } else if matches!(
        name,
        "query_dispatch_journal_operation" | "admit_query_dispatch"
    ) {
        (
            "query-home-dispatch",
            "workspaces/worth-query/crates/worth-query-host/",
        )
    } else if name == "WorthQueryInterimCheckpointRestore" {
        (
            "query-interim-checkpoint",
            "workspaces/worth-query/crates/worth-query-execution/",
        )
    } else if name == "install_home_checkpoint_maintenance" {
        (
            "application-home-checkpoint-maintenance",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if name == "begin_fresh_home_initialization" {
        ("native-fresh-initialization", "crates/worth-relational/")
    } else if name == "prepare_fresh_home_schema_installation" {
        (
            "native-durable-initial-installation",
            "crates/worth-relational/",
        )
    } else if name == "from_home_original_bytes" {
        ("native-home-original-source", "crates/worth-relational-durability/src/durability/published_medium/recovery_source/home_preflight.rs")
    } else if name == "copy_home_input_for_request" {
        (
            "native-home-original-source-copy",
            "crates/worth-relational-durability/src/durability/published_medium/recovery_source/home_preflight.rs",
        )
    } else if name == "from_absent_home_read" {
        (
            "native-source-origin-preparation",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "from_original_home_read" {
        (
            "native-source-origin-preparation",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "home_fresh_schema_initialization" {
        (
            "native-home-schema-installation",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "admit_fresh_home_source" {
        ("native-fresh-home-source", "crates/worth-relational/")
    } else if name == "admit_fresh_home_from_source" {
        (
            "native-fresh-home-readmission",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "world_fresh_source_admission" {
        (
            "native-world-fresh-source",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if matches!(
        name,
        "home_fresh_query_finalization_parts" | "home_recovered_query_finalization_parts"
    ) {
        (
            "native-home-source-finalization",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "fresh_query_finalization_parts" {
        (
            "application-home-fresh-finalization",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if name == "recovered_query_finalization_parts" {
        (
            "application-home-recovered-finalization",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if name == "validate_fresh_source_runtime" {
        ("native-fresh-source-affinity", "crates/worth-relational/")
    } else if name == "validate_fresh_initial_schema_installation" {
        (
            "native-fresh-initial-installation",
            "crates/worth-relational/",
        )
    } else if name == "admit_fresh_world_home" {
        ("world-fresh-home", "crates/worth-runtime-world/")
    } else if name == "world_recovery_authority" {
        (
            "native-world-readmission",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "prepare_initial_empty_home_stop" {
        (
            "application-home-bridge-stop",
            "crates/worth-runtime-bridge/",
        )
    } else if name == "with_query_retirement_owners" {
        (
            "query-home-retirement",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if matches!(name, "begin_after_world_seal" | "retire_home_maintenance") {
        (
            "query-home-retirement",
            "workspaces/worth-query/crates/worth-query-execution/",
        )
    } else if name == "readmit_prepared_home" {
        (
            "native-selected-home-readmission",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if matches!(name, "readmit_no_pending_owners" | "into_no_pending_home") {
        (
            "application-home-owner-admission",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if name == "discover_recovered_associated_effects" {
        ("native-recovered-inventory", "crates/worth-relational/")
    } else if name == "from_home_checkpoint_selection" {
        (
            "world-home-checkpoint-selection",
            "crates/worth-runtime-world/",
        )
    } else if ["from_protected_home_source", "from_protected_world_journal"].contains(&name) {
        (
            "world-home-checkpoint-source",
            "crates/worth-runtime-world/",
        )
    } else if name == "from_native_checkpoint_source" {
        (
            "native-checkpoint-read-protection",
            "crates/worth-relational/",
        )
    } else if ["capture_complete_checkpoint", "complete_checkpoint_service"].contains(&name) {
        (
            "native-home-complete-checkpoint",
            "crates/worth-relational/",
        )
    } else if name == "world_composition_runtime" {
        (
            "native-home-composition",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "query_runtime_handle" {
        ("query-registered-native", "crates/worth-runtime-bridge/")
    } else if matches!(
        name,
        "prepare_home_program"
            | "prepare_home_program_transition_target"
            | "initialize_home_native_schema"
            | "prepare_home_native_receiver_schema"
            | "finish_fresh_home_native_readmission"
            | "finish_existing_home_native_readmission"
            | "attach_existing_home_registered_source"
            | "attach_existing_home_world"
            | "attach_home_registered_source"
            | "attach_home_world"
    ) {
        (
            "query-home-preparation",
            "workspaces/worth-query/crates/worth-query-execution/",
        )
    } else if matches!(
        name,
        "prepare_native_schema_for_home"
            | "query_finalization_parts"
            | "initialize_new_home"
            | "query_composition_parts"
    ) {
        (
            "native-home-query-preparation",
            "workspaces/worth-store/crates/worth-store-application/",
        )
    } else if matches!(name, "attach_fresh_home" | "attach_prepared_home") {
        (
            "native-home-attachment",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "home_schema_installation_runtime" {
        (
            "native-home-schema-installation",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if name == "home_query_finalization_parts" {
        (
            "native-home-query-finalization",
            "workspaces/worth-store/crates/worth-store-relational/",
        )
    } else if matches!(
        name,
        "query_publication_home_binding"
            | "prepare_query_publication_without_signal"
            | "bind_query_native_proposal"
            | "complete_query_native_preparation"
    ) {
        (
            "query-world-commit-preparation",
            "crates/worth-runtime-world/",
        )
    } else if name == "readmit_world_home" {
        ("world-home", "crates/worth-runtime-world/")
    } else if name == "certification_query" {
        (
            "installation",
            "workspaces/worth-query/crates/worth-query-installation/",
        )
    } else {
        ("bridge", "crates/worth-runtime-bridge/")
    }
}
