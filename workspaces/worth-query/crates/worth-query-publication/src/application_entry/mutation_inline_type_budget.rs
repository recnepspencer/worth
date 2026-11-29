//! Unit-only layout evidence for mutation outcomes and retained custody.
use super::*;
use crate::application_entry::WorthQueryApplicationReadObservation;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    super::performed::inline_type_budget::collect(census);
    {
        let mut owner = census.owner::<WorthQueryApplicationMutationOutcome<(), ()>>("workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/outcome.rs", "WorthQueryApplicationMutationOutcome", 128 * 1024);
        owner.field::<WorthQueryApplicationCommitReceipt>("Committed.receipt");
        owner.field::<()>("Committed.result");
    }
    {
        let _owner = census.owner::<WorthQueryApplicationRecoveryRequestDenial>("workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/recovery.rs", "WorthQueryApplicationRecoveryRequestDenial", 128 * 1024);
    }
    {
        let mut owner = census.owner::<WorthQueryApplicationRetainedMutationOutcome<(), ()>>("workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/retained.rs", "WorthQueryApplicationRetainedMutationOutcome", 128 * 1024);
        owner.field::<WorthQueryApplicationCommitReceipt>("Committed.receipt");
        owner.field::<()>("Committed.result");
        owner.field::<WorthQueryApplicationReadObservation>("Committed.retained");
    }
    {
        let _owner = census.owner::<WorthQueryApplicationProgramOutputProgress<()>>("workspaces/worth-query/crates/worth-query-publication/src/application_entry/mutation/program_output_settlement.rs", "WorthQueryApplicationProgramOutputProgress", 128 * 1024);
    }
}
