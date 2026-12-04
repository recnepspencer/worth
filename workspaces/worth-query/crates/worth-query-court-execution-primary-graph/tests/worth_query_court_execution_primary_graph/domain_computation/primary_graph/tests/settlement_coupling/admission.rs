//! The provider admits a settlement's coupling only for a settlement body: an
//! edit's assembly is refused before Native assembles anything, and a body
//! that writes no source couples nothing and comes back unconsumed.
use std::cell::Cell;
use std::ops::ControlFlow;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::CanonicalTimestamp;
use worth_proof::{AdmittedSettlementCoupling, BranchSettlementTarget};
use worth_query_execution_lineage::facade::{
    ports::PrimaryGraphIntegrationHandleInternalPort as _,
    primary_graph::WorthQueryPrimaryGraphIntegrationHandle,
};
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupling;
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::{
    ClosedCoupledInvariantReceipts, CoupledApplicationMember, CoupledProducerAssembly,
    WorthQueryPrimaryGraphProvider, WorthQuerySettlementCoupledRoot,
};
use worth_query_execution_query::facade::domain_computation::{
    WorthQueryInvariantExecutionDenialKind, WorthQueryInvariantExecutionFailure,
};
use worth_query_installation::facade::WorthQueryInstalledInvariantExecutionRequirement;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::{
    installed_authorization_world, AuthorizationWorld,
};
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalAuthoredCoupledCandidate,
    RelationalAuthoredCoupledProducerAssembly, RelationalCoupledAssemblyFailure,
    ValidatedRelationalProposal,
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

/// An assembly that records whether Native ever ran it.
#[derive(Default)]
pub(super) struct Assembly {
    settlement_root: WorthQuerySettlementCoupledRoot,
    authored_edit: bool,
    stages: Vec<EntityId>,
    assembled: Cell<bool>,
}

impl RelationalAuthoredCoupledProducerAssembly for Assembly {
    fn assemble(
        &self,
        _: &ExecutionRequest<'_, '_>,
        _: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        self.assembled.set(true);
        Ok(ControlFlow::Continue(()))
    }
}

impl CoupledProducerAssembly for Assembly {
    fn is_authored_edit(&self) -> bool {
        self.authored_edit
    }
    fn settlement_root(&self) -> Option<&WorthQuerySettlementCoupledRoot> {
        Some(&self.settlement_root)
    }
    fn authored_stage_sources(&self) -> Vec<EntityId> {
        self.stages.clone()
    }
    fn prepared_members(&self) -> Vec<CoupledApplicationMember> {
        Vec::new()
    }
    fn invariant_requirements(
        &self,
        _: &ExecutionRequest<'_, '_>,
        _: &WorthQueryPrimaryGraphProvider,
        _: &ValidatedRelationalProposal,
    ) -> Result<
        Vec<WorthQueryInstalledInvariantExecutionRequirement>,
        WorthQueryInvariantExecutionFailure,
    > {
        Ok(Vec::new())
    }
    fn admit_validated(
        &self,
        _: &ExecutionRequest<'_, '_>,
        _: &WorthQueryPrimaryGraphProvider,
        _: &ClosedCoupledInvariantReceipts<'_>,
    ) -> Result<(), WorthQueryInvariantExecutionFailure> {
        Ok(())
    }
}

pub(super) fn provider(world: &AuthorizationWorld) -> &WorthQueryPrimaryGraphProvider {
    (*world.application.runtime_for_test()).primary_provider_for_test()
}

fn admitted_merge(
    world: &AuthorizationWorld,
    execution: &ExecutionRequest<'_, '_>,
) -> (
    AdmittedSettlementCoupling,
    worth_runtime_world::facade::ProductBranchObservation,
) {
    let moves = super::publication::MoveAuthority::install(world);
    moves.fork_and_admit(execution, "side")
}

pub(super) fn with_native<T>(
    world: &AuthorizationWorld,
    execution: &ExecutionRequest<'_, '_>,
    run: impl FnOnce(&worth_relational::facade::runtime::RelationalRuntime) -> T,
) -> T {
    native_graph(world).with_runtime(execution, run)
}

fn native_graph(world: &AuthorizationWorld) -> WorthQueryPrimaryGraphIntegrationHandle {
    (*world.application.runtime_for_test())
        .primary_graph_for_test()
        .expect("the world installs its primary graph")
        .integration_handle_for_test()
}

/// A settlement body on main that writes nothing yet.
pub(super) fn body(
    world: &AuthorizationWorld,
    execution: &ExecutionRequest<'_, '_>,
) -> BranchBoundRelationalTransaction {
    let graph = native_graph(world);
    let publisher = graph.application_publication_ref().unwrap();
    graph.with_runtime(execution, |runtime| {
        let (_, basis) = runtime
            .observe_branch(&runtime.main_branch_identity())
            .unwrap();
        let proof = publisher
            .owner
            .admit_branch_settlement(BranchSettlementTarget {
                runtime_instance: basis.identity().runtime_instance_id(),
                root: basis.descriptor().root_identity(),
                truth_version: basis.truth_version().as_u64(),
            });
        let admitted_at = CanonicalTimestamp {
            micros_since_unix_epoch: 0,
        };
        runtime
            .begin_branch_settlement_transaction(&basis, &publisher.native, proof, admitted_at)
            .unwrap()
    })
}

#[test]
fn an_edit_assembly_cannot_settle() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let moves = super::publication::MoveAuthority::install(&world);
    let source = moves.fork(execution, "side");
    let staged = EntityId::new(PartitionId::main(), 1, 1);
    for assembly in [
        Assembly {
            authored_edit: true,
            ..Assembly::default()
        },
        Assembly {
            stages: vec![staged],
            ..Assembly::default()
        },
    ] {
        let (coupling, movement) = moves.admit(&source);
        let refused = provider(&world)
            .admit_settlement_coupled_candidate(
                execution,
                body(&world, execution),
                coupling,
                &movement,
                &assembly,
                None,
                &[],
            )
            .err()
            .expect("an edit's assembly never roots a settlement");
        assert_eq!(
            refused.kind(),
            WorthQueryInvariantExecutionDenialKind::StateLoadClosureMismatch
        );
        assert!(!assembly.assembled.get(), "refused before Native assembles");
    }
}

#[test]
fn a_settlement_that_writes_no_source_comes_back_uncoupled() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let (coupling, movement) = admitted_merge(&world, execution);
    let body = body(&world, execution);
    let before = body.basis().descriptor().clone();
    let assembly = Assembly::default();
    let admitted = provider(&world)
        .admit_settlement_coupled_candidate(
            execution,
            body,
            coupling,
            &movement,
            &assembly,
            None,
            &[],
        )
        .unwrap_or_else(|failure| panic!("no empty roster is bound: {failure:?}"));
    let WorthQuerySettlementCoupling::Uncoupled {
        transaction,
        coupling,
    } = admitted
    else {
        panic!("a body that writes no source couples nothing");
    };
    assert!(!assembly.assembled.get(), "no producer ran");
    assert_eq!(
        transaction.basis().descriptor(),
        &before,
        "the body is returned intact"
    );
    // Nothing was consumed: the same body and coupling admit again.
    let again = provider(&world)
        .admit_settlement_coupled_candidate(
            execution,
            transaction,
            coupling,
            &movement,
            &assembly,
            None,
            &[],
        )
        .unwrap_or_else(|failure| panic!("the returned coupling still binds: {failure:?}"));
    assert!(matches!(
        again,
        WorthQuerySettlementCoupling::Uncoupled { .. }
    ));
}

#[test]
fn retain_authored_prefix_after_own_refuses_a_settlement_root_with_foreign_phase() {
    use worth_query_declaration::facade::application_operation::ApplicationEditEnvelopeKey;
    use worth_query_execution_query::facade::domain_computation::primary_graph::provider::WorthQueryCoupledRoot;
    use worth_query_execution_query::facade::domain_computation::primary_graph::WorthQueryApplicationAttemptDenialKind;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::routine_review::RecordReview;
    use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::IdentityExecutionSchema;

    struct RetainPrefixProbe<'a> {
        provider: &'a WorthQueryPrimaryGraphProvider,
        root: WorthQueryCoupledRoot,
        stage: worth_query_declaration::facade::application_operation::ApplicationEditStageIdentity,
        refusal: Cell<Option<WorthQueryApplicationAttemptDenialKind>>,
    }

    impl RelationalAuthoredCoupledProducerAssembly for RetainPrefixProbe<'_> {
        fn assemble(
            &self,
            execution: &ExecutionRequest<'_, '_>,
            candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
        ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
            let pin = candidate.pin_source(execution).unwrap();
            let err = self
                .provider
                .retain_authored_prefix_after_own(
                    execution,
                    &self.root,
                    self.stage,
                    "authored-prefix",
                    candidate,
                    pin,
                    |_, _| {},
                )
                .expect_err("a settlement root cannot retain an authored prefix");
            self.refusal.set(Some(err.kind()));
            Ok(ControlFlow::Continue(()))
        }
    }

    impl CoupledProducerAssembly for RetainPrefixProbe<'_> {
        fn is_authored_edit(&self) -> bool {
            false
        }
        fn settlement_root(&self) -> Option<&WorthQuerySettlementCoupledRoot> {
            self.root.settlement_root()
        }
        fn authored_stage_sources(&self) -> Vec<EntityId> {
            Vec::new()
        }
        fn prepared_members(&self) -> Vec<CoupledApplicationMember> {
            Vec::new()
        }
        fn invariant_requirements(
            &self,
            _: &ExecutionRequest<'_, '_>,
            _: &WorthQueryPrimaryGraphProvider,
            _: &ValidatedRelationalProposal,
        ) -> Result<
            Vec<WorthQueryInstalledInvariantExecutionRequirement>,
            WorthQueryInvariantExecutionFailure,
        > {
            Ok(Vec::new())
        }
        fn admit_validated(
            &self,
            _: &ExecutionRequest<'_, '_>,
            _: &WorthQueryPrimaryGraphProvider,
            _: &ClosedCoupledInvariantReceipts<'_>,
        ) -> Result<(), WorthQueryInvariantExecutionFailure> {
            Ok(())
        }
    }

    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let envelope = ApplicationEditEnvelopeKey::encode("settlement-court", 1u64).unwrap();
    let stage = *envelope
        .stage::<IdentityExecutionSchema, RecordReview>(&(), 0)
        .unwrap()
        .edit_stage_identity()
        .expect("envelope stage identity");
    let account = account(&world);
    let tx = deletion(&world, execution, account);
    let probe = RetainPrefixProbe {
        provider: provider(&world),
        root: WorthQueryCoupledRoot::settlement(),
        stage,
        refusal: Cell::new(None),
    };
    let (coupling, movement) = admitted_merge(&world, execution);
    let admitted = provider(&world)
        .admit_settlement_coupled_candidate(execution, tx, coupling, &movement, &probe, None, &[])
        .unwrap_or_else(|failure| panic!("settlement coupling should reach assembly: {failure:?}"));
    assert!(matches!(admitted, WorthQuerySettlementCoupling::Coupled(_)));
    assert_eq!(
        probe.refusal.get(),
        Some(WorthQueryApplicationAttemptDenialKind::ForeignPhase),
        "retain_authored_prefix_after_own must refuse a Settlement root with ForeignPhase"
    );
}

pub(super) fn account(world: &AuthorizationWorld) -> EntityId {
    world
        .application
        .with_host_advancement(|phase| {
            let host_custody = phase.test_host_request_for_test();
            let selected = world.selected_product(&host_custody);
            selected
                .resolve_entity(
                    &host_custody.phase_for_application_for_test(&world.application),
                    worth_query_declaration::facade::application_schema::fragment::select_field::<
                        _,
                        _,
                        _,
                        String,
                        _,
                        _,
                    >(
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords,
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account,
                        worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy,
                        "AccountIdentity",
                    ),
                    "account-1".to_owned(),
                    &worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope(),
                    worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap()
                .entity_id_for_test()
        })
        .expect("resolve seeded account")
}

pub(super) fn deletion(
    world: &AuthorizationWorld,
    execution: &ExecutionRequest<'_, '_>,
    account: EntityId,
) -> BranchBoundRelationalTransaction {
    use worth_relational::facade::transactions as native;
    let mut transaction = body(world, execution);
    let batch =
        native::WorkerIntentBatch::new("retire-account").push(native::MutationIntent::Entity(
            native::EntityMutationIntent::Delete(native::DeleteEntityIntent { entity_id: account }),
        ));
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    transaction
}
