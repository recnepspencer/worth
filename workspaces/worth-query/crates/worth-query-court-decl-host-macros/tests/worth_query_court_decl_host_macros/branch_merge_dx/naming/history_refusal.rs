use worth_query_execution::facade::application_home_integration::home_branch_observation;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_host::facade::branches::{BranchDenial, MergeDenial, PreviewOutcome};
use worth_relational::facade::mvcc::{
    RelationalPublicationOutcome, RelationalTransactionIntent, WorkerIntentBatch,
};

use super::actions::Change;
use super::reconciliation::{birth, cut, edit};
use super::*;

#[test]
fn a_preview_refuses_a_names_basis_that_is_still_settling_and_can_be_retried() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let agent = home.session(authenticated(&home, &clock));
    let main = agent.branch();
    birth(&agent, main, "carrier", "carrier");
    let side = cut(&agent, main, "grouping");
    let spare = cut(&agent, main, "pending-publication");
    let application = home.runtime().runtime();
    let spare = home_branch_observation(application, spare).unwrap();
    let (_, owner) = application.settlement_assembly_runtime_for_test();
    let graph = owner.primary_provider_ref().graph_ref();
    let pending = application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            graph.with_runtime(&execution, |runtime| {
                let mut tx = runtime
                    .begin_branch_transaction(
                        spare.basis().relational_basis(),
                        RelationalTransactionIntent::ordinary(),
                    )
                    .unwrap();
                tx.push_batch(
                    WorkerIntentBatch::new("pending-naming-basis"),
                    execution.allocation_policy(),
                )
                .unwrap();
                let candidate = runtime
                    .preparation_port()
                    .prepare_branch_transaction(&execution, tx)
                    .unwrap();
                let RelationalPublicationOutcome::Performed(performed) = runtime
                    .publication_port()
                    .compare_and_publish(&execution, candidate)
                else {
                    panic!("the native branch must publish before settlement");
                };
                performed
            })
        })
        .unwrap();
    // The source basis is newer than the pending native publication. Readers
    // cannot use the name index at this basis until that publication settles.
    edit(&agent, side, "carrier", Change::Group);
    let head = home_branch_observation(application, side).unwrap();
    let named_basis = head
        .basis()
        .relational_basis()
        .observation()
        .commit_id()
        .unwrap();
    let preview = || agent.branches().preview_merge(main, side);
    assert!(matches!(
        preview(),
        Err(BranchDenial::Merge(MergeDenial::SettlementInFlight { basis })) if basis == named_basis
    ));
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            graph.with_runtime(&execution, |runtime| {
                let settled = runtime.settle_performed_publication(pending).unwrap();
                runtime
                    .snapshots()
                    .release_snapshot(&settled.snapshot)
                    .unwrap();
            });
        })
        .unwrap();
    assert!(matches!(preview().unwrap(), PreviewOutcome::Preview(_)));
}
