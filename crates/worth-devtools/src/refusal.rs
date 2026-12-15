//! Stable refusal codes: one machine name per kind of front-door refusal,
//! so a panel or test can group refusals without parsing their message.

use worth_query_host::Error as HostError;

/// The stable code of `error`'s kind.
pub fn refusal_code(error: &HostError) -> &'static str {
    match error {
        HostError::AggregateOverflow { .. } => "worth.aggregate_overflow",
        HostError::Declaration(_) => "worth.declaration",
        HostError::Relational(_) => relational_code(error),
        HostError::Store(_) => "worth.store",
        HostError::ArchiveBehind => "worth.archive_behind",
        HostError::ArchivePressure => "worth.archive_pressure",
        HostError::ArchiveDiverged => "worth.archive_diverged",
        HostError::ReplicaRole => "worth.replica_role",
        HostError::ArchiveState => "worth.archive_state",
        HostError::ArchiveLimit { .. } => "worth.archive_limit",
        HostError::OutsideCoverage => "worth.outside_coverage",
        HostError::BackupIndeterminate { .. } => "worth.backup_indeterminate",
        HostError::SpeculativeCut { .. } => "worth.speculative_cut",
        HostError::RevokedLater(_) => "worth.revoked_later",
        HostError::SpeculativeBranches => "worth.speculative_branches",
        HostError::Authz(_) => "worth.authorization",
        HostError::Exec(_) => "worth.execution_stopped",
        HostError::Unsupported { .. } => "worth.unsupported",
        HostError::Undeclared { .. } => "worth.undeclared",
        HostError::NotFound(_) => "worth.not_found",
        HostError::Cursor(_) => "worth.cursor",
        HostError::Invariant { .. } => "worth.invariant",
        HostError::LeaseChanged => "worth.lease_changed",
        HostError::HeadMoved { .. } => "worth.head_moved",
        HostError::ForeignView => "worth.foreign_view",
        HostError::Contended { .. } => "worth.contended",
        HostError::ReleaseUnavailable => "worth.release_unavailable",
        HostError::NotExecuted { .. } => "worth.not_executed",
        HostError::UnknownBookmark => "worth.unknown_bookmark",
        HostError::BranchName { .. } => "worth.branch_name",
        HostError::StepUpRequired(_) => "worth.step_up_required",
        HostError::Withheld { .. } => "worth.withheld",
        HostError::GestureOpen(_) => "worth.gesture_open",
        HostError::SpeculativeBranch { .. } => "worth.speculative_branch",
        HostError::SpeculativeEffect { .. } => "worth.speculative_effect",
        HostError::UndeclaredWrite { .. } => "worth.undeclared_write",
        HostError::SnapshotStale { .. } => "worth.snapshot_stale",
        HostError::ProducerUnregistered { .. } => "worth.producer_unregistered",
        HostError::FootprintViolation => "worth.footprint_violation",
        HostError::ProducerStageCycle => "worth.producer_stage_cycle",
        HostError::ProducerRefused { .. } => "worth.producer_refused",
        HostError::IdempotencyUnknown { .. } => "worth.idempotency_unknown",
        HostError::Formula { .. } => "worth.formula_refused",
        HostError::OutsideFootprint { .. } => "worth.outside_footprint",
        HostError::UndeclaredEffect => "worth.undeclared_effect",
        HostError::LiveClosed => "worth.live_closed",
        HostError::ObservationUnavailable => "worth.observation_unavailable",
        HostError::InvalidReport => "worth.invalid_report",
        HostError::ScheduleFailures(_) => "worth.schedule_failures",
        HostError::ObservationCapacity => "worth.observation_capacity",
    }
}

/// The stable code of a refusal from the relational spine: the lifecycle
/// and commit refusals it owns keep their own codes, by the spine's error
/// spec.
fn relational_code(error: &HostError) -> &'static str {
    match error.spec().code {
        "REL_HOME_CLOSED" => "worth.home_closed",
        "REL_HOLDERS_REMAIN" => "worth.holders_remain",
        "REL_UNKNOWN_COMMIT" => "worth.unknown_commit",
        "REL_POISONED" => "worth.poisoned",
        _ => "worth.relational",
    }
}
