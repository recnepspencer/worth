mod admission;
mod consumer_acceptance;
mod discard;
mod failed_close;
mod historical_cursors;
mod host_oracle;
mod interrupted_close;
mod native_components;
mod no_pending_owners;
mod publication_close;
mod query_correction_transport;
mod query_readmission;
mod world_branch_retirement;
mod world_durable_release;
mod world_home;
mod world_native_commit_join;
mod world_occurrence_readmission;
mod world_original_observation;
mod world_original_state;

mod query_original_membership;

/// The Directory close outcome every Home these courts open reports.
pub(crate) fn directory_close_outcome(
    report: &worth_query_host::facade::WorthQueryApplicationHomeCloseReport,
) -> &worth_query_host::facade::WorthQueryApplicationHomeCloseOutcome {
    match report {
        worth_query_host::facade::WorthQueryApplicationHomeCloseReport::Directory(outcome) => {
            outcome
        }
        worth_query_host::facade::WorthQueryApplicationHomeCloseReport::Memory(_) => {
            panic!("these courts close Directory Homes")
        }
    }
}
