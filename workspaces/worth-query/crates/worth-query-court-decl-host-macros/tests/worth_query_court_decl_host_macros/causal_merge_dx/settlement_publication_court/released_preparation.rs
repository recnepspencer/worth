//! Acknowledged opens keep Query recovery rows until World terminally releases them.
use super::*;
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::query_obligations::{
    QueryObligationDenial, QueryObligationFrame, QueryObligationRecord,
};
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
    let history = inner.installed_program_support().unwrap().lifecycle();
    history
        .record_prepared_settlement_outputs(execution, rows)
        .unwrap();
    for row in history.prepared_settlement_outputs().into_iter().flatten() {
        history
            .open_accepted_output(execution, row)
            .expect("prepared blob is still retained");
    }
    let position = history.state().journal.as_ref().unwrap().ledger.position();
    let frame = history
        .medium
        .get()
        .unwrap()
        .read_frame(execution, position)
        .unwrap()
        .unwrap();
    let path = std::env::var_os(CHILD_HOME).unwrap();
    std::fs::write(Path::new(&path).with_extension("prepared-frame"), frame).unwrap();
    // Keep the acknowledged original open in World without publishing an occurrence.
    drop(opened.retain());
    count
}

const CHILD_HOME: &str = "WORTH_RELEASED_SETTLEMENT_CHILD_HOME";

fn open_with_large_output(path: &Path) -> Workshop {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_material_probes(Some(path), &clock, 160);
    Workshop { home, clock }
}

#[test]
fn a_terminally_released_preparation_discharges_on_directory_reopen() {
    if let Some(path) = std::env::var_os(CHILD_HOME) {
        settle(
            &open_with_large_output(Path::new(&path)),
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

    let frame_path = path.with_extension("prepared-frame");
    let frame = QueryObligationFrame::readmit(&std::fs::read(&frame_path).unwrap()).unwrap();
    let QueryObligationRecord::PreparedSettlementOutputs(retired) = frame.record() else {
        panic!("the child recorded the exact prepared output frame");
    };
    assert!(frame.bytes().len() <= 4096);
    assert!(retired
        .iter()
        .any(|row| row.payload.bytes > 8 * 1024 * 1024));

    let workshop = open_with_large_output(&path);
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
            let (inner, _) = application.settlement_assembly_runtime_for_test();
            let history = inner.installed_program_support().unwrap().lifecycle();
            for row in retired {
                assert_eq!(
                    history.open_accepted_output(&execution, row.clone()),
                    Err(QueryObligationDenial::UnknownObligation),
                    "Store no longer selects a discharged blob",
                );
            }
        })
        .unwrap();
    assert_eq!(
        prepared_group_count(&workshop),
        0,
        "the same reopen discharges the released group"
    );
    workshop.close();
    for _ in 0..2 {
        let reopened = open_with_large_output(&path);
        assert_eq!(
            prepared_group_count(&reopened),
            0,
            "reopening durably discharges the released group"
        );
        reopened.close();
    }
    std::fs::remove_file(frame_path).unwrap();
    std::fs::remove_dir_all(path).unwrap();
}
