//! Acknowledged opens keep Query recovery rows until World terminally releases them.
use super::*;
use worth_execution::ExecutionRequest;
use worth_query_execution_attempt::facade::primary_graph::provider::{
    invariant_execution::WorthQuerySettlementCoupledCandidate, WorthQueryPreparedSettlementCommit,
    WorthQueryPrimaryGraphProvider,
};
use worth_query_execution_query::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_runtime::facade::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use worth_runtime_world::facade::{WorldOpenAttemptOutcome, WorldPendingOpenAttempt};

pub(super) fn journal_group(
    execution: &ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    binding: &WorthQueryProductPublicationBinding,
    candidate: WorthQuerySettlementCoupledCandidate,
    pending: WorldPendingOpenAttempt,
    inner: &WorthQueryPrimaryGraphApplicationRuntime<PartSchema>,
) -> usize {
    let allocation = execution.allocation_policy();
    let (proposal, prepared) = WorthQueryPreparedSettlementCommit::prepare(
        execution, provider, binding, candidate, None, allocation,
    )
    .unwrap();
    let mut pending = pending.require_acknowledged_open();
    let proposal = pending.bind_unsubmitted_query_proposal(proposal).unwrap();
    let native = provider
        .graph_ref()
        .with_runtime(execution, |runtime| {
            runtime.prepare_validated_proposal(execution, proposal)
        })
        .unwrap();
    let (_native, qualified) = prepared
        .prepare_candidate(execution, provider, binding, native, allocation)
        .unwrap();
    let reserved = qualified
        .prepare_lineage(provider, &pending.planned_successor(), binding)
        .unwrap();
    let rows = reserved
        .prepare_durable_group(execution, &pending.reserved_commit_identity())
        .unwrap();
    let count = rows.len();
    let opened = loop {
        match pending.advance(execution) {
            WorldOpenAttemptOutcome::Opened(opened) => break opened,
            WorldOpenAttemptOutcome::Pending(next) => {
                execution.consult().unwrap();
                pending = next;
                std::thread::yield_now();
            }
            other => panic!("Directory open was not acknowledged: {other:?}"),
        }
    };
    inner
        .installed_program_support()
        .unwrap()
        .lifecycle()
        .record_prepared_settlement_outputs(execution, rows)
        .unwrap();
    // Keep the acknowledged original open in World without publishing an occurrence.
    drop(opened.retain());
    count
}

#[test]
fn a_terminally_released_preparation_discharges_on_directory_reopen() {
    const CHILD_HOME: &str = "WORTH_RELEASED_SETTLEMENT_CHILD_HOME";
    if let Some(path) = std::env::var_os(CHILD_HOME) {
        settle(
            &Workshop::open(Some(Path::new(&path))),
            Cutover::StopAfterPreparation,
        );
        unreachable!();
    }
    let path = temp_home("atomic-coupled-released");
    let test = concat!(
        module_path!(),
        "::a_terminally_released_preparation_discharges_on_directory_reopen"
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test.split_once("::").unwrap().1, "--nocapture"])
        .env(CHILD_HOME, &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(74), "{status:?}");

    let workshop = Workshop::open(Some(&path));
    let application = workshop.home.runtime().runtime();
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            let originals = home_world_ports(application)
                .inspection_port()
                .observe_program_activation_history(&execution)
                .unwrap();
            assert_eq!(
                originals
                    .original_states()
                    .filter(|original| original.fate()
                        == worth_foundational::facade::WorldOriginalFate::Released)
                    .count(),
                1,
                "World terminally releases the acknowledged empty original"
            );
        })
        .unwrap();
    assert_eq!(
        prepared_group_count(&workshop),
        0,
        "the same reopen discharges the released group"
    );
    workshop.close();
    for _ in 0..2 {
        let reopened = Workshop::open(Some(&path));
        assert_eq!(
            prepared_group_count(&reopened),
            0,
            "reopening durably discharges the released group"
        );
        reopened.close();
    }
    std::fs::remove_dir_all(path).unwrap();
}
