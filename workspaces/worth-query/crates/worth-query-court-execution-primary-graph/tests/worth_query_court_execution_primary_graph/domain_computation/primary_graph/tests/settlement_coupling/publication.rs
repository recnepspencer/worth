//! Publish through the Query settlement entry against the actual World owner.
use super::admission::{Assembly, account, deletion, provider};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_proof::{
    AdmittedSettlementCoupling, InstalledReferenceMoveOwner, ReferenceMoveAbilities,
    ReferenceMoveDecision, ReferenceMoveKind,
};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_execution::facade::application_home_integration::{
    WorthQueryCoupledSettlementFailure, admit_reference_move, home_world_ports,
    publish_settlement_coupled, settlement_merge_publication_binding,
};
use worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupling;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::{
    AuthorizationWorld, installed_authorization_world,
};
use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake, DeliveryCoalescing,
};
use worth_runtime_world::facade::{
    ProductBranchCreationIntent, ProductBranchCreationPlans, ProductBranchObservation,
    RelationalBranchCreationPlan, RuntimeWorldBranchCreationOutcome, RuntimeWorldCancellationSource,
    SignalBranchCreationPlan,
};

pub(super) struct MoveAuthority<'a> {
    world: &'a AuthorizationWorld,
    owner: InstalledReferenceMoveOwner,
    target: ProductBranchObservation,
}

impl<'a> MoveAuthority<'a> {
    pub(super) fn install(world: &'a AuthorizationWorld) -> Self {
        let ports = home_world_ports(&world.application);
        let owner = InstalledReferenceMoveOwner::fresh();
        assert!(ports
            .branch_port()
            .install_reference_move_authority(owner.authority()));
        let target = ports
            .observation_port()
            .observe_root_product_branch()
            .unwrap();
        Self {
            world,
            owner,
            target,
        }
    }

    pub(super) fn fork(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        name: &str,
    ) -> ProductBranchObservation {
        let plans = ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: worth_relational::facade::history::BranchId(format!("{name}-native")),
            },
            SignalBranchCreationPlan::ForkExact {
                target: worth_signal::facade::branch::validate_signal_branch_name(format!(
                    "{name}-signal"
                ))
                .unwrap(),
            },
        );
        let intent = ProductBranchCreationIntent::from_source(name.to_owned(), plans).unwrap();
        let cancel = RuntimeWorldCancellationSource::new();
        let outcome = home_world_ports(&self.world.application)
            .branch_port()
            .create_product_branch(execution, self.target.clone(), intent, &cancel.token())
            .unwrap();
        match outcome {
            RuntimeWorldBranchCreationOutcome::Performed(observed) => observed,
            other => panic!("could not fork settlement side: {other:?}"),
        }
    }

    pub(super) fn admit(
        &self,
        source: &ProductBranchObservation,
    ) -> (AdmittedSettlementCoupling, ProductBranchObservation) {
        let ports = home_world_ports(&self.world.application);
        let scope = ports
            .branch_port()
            .reference_move_scope(&self.target, &self.target, ReferenceMoveKind::Merge)
            .unwrap();
        // Deliberately reuse the same decision bytes across sources to show
        // that the publisher also compares the actual source parent.
        let admitted = self.owner.admit_move(ReferenceMoveDecision {
            scope,
            draft_digest: [1; 32],
            principal: [2; 32],
            abilities: ReferenceMoveAbilities {
                merge: true,
                ..Default::default()
            },
        });
        let movement = self.target.clone().merging(source.clone()).unwrap();
        let movement = admit_reference_move(&self.world.application, movement, &admitted).unwrap();
        let coupling = provider(self.world)
            .admit_settlement_coupling(&self.owner.authority(), &admitted)
            .unwrap();
        (coupling, movement)
    }

    pub(super) fn fork_and_admit(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        name: &str,
    ) -> (AdmittedSettlementCoupling, ProductBranchObservation) {
        self.admit(&self.fork(execution, name))
    }
}

#[test]
fn a_settlement_refuses_a_different_admitted_source_before_publishing() {
    let clock = WorthQueryAdmissionClock::system();
    let world = installed_authorization_world(true, clock.clone());
    let account = account(&world);
    let moves = MoveAuthority::install(&world);
    let scope =
        WorthQueryRequestScope::new(None, WorthQueryCancellationSource::new().token(), clock);
    let application = &world.application;
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            let (coupling, admitted) = moves.fork_and_admit(&execution, "original");
            let (_, other) = moves.fork_and_admit(&execution, "different");
            let binding = settlement_merge_publication_binding(application, &phase, other).unwrap();
            let transaction = deletion(&world, &execution, account);
            let candidate =
                admitted_candidate(&world, &execution, transaction, coupling, &admitted);
            let result = publish_settlement_coupled(
                application,
                &binding,
                candidate,
                None,
                &scope,
                execution,
            );
            assert!(matches!(
                result,
                Err(WorthQueryCoupledSettlementFailure::Refused(_))
            ));
            let after = home_world_ports(application)
                .observation_port()
                .observe_root_product_branch()
                .unwrap();
            assert_eq!(after.selected_commit(), moves.target.selected_commit());
        })
        .unwrap();
}

#[test]
fn a_settlement_resumed_after_snapshot_refusal_wakes_its_subscriber() {
    let clock = WorthQueryAdmissionClock::system();
    let world = installed_authorization_world(true, clock.clone());
    let account = account(&world);
    let moves = MoveAuthority::install(&world);
    let scope =
        WorthQueryRequestScope::new(None, WorthQueryCancellationSource::new().token(), clock);
    let application = &world.application;
    let provider = provider(&world);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let _subscription = provider
        .live_delivery_for_test()
        .subscribe_filtered(
            &moves.target,
            BridgeLiveSubscriptionOptions {
                coalescing: DeliveryCoalescing::BoundedBatch(4),
                backpressure: BackpressurePosture::DropOldest,
            },
            Some(wake.clone()),
            None,
            None,
        )
        .unwrap();
    let before = wake.generation();
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            let (coupling, admitted) = moves.fork_and_admit(&execution, "side");
            let binding =
                settlement_merge_publication_binding(application, &phase, admitted.clone())
                    .unwrap();
            let transaction = deletion(&world, &execution, account);
            let candidate =
                admitted_candidate(&world, &execution, transaction, coupling, &admitted);
            world.faults.fail_next_post_commit_snapshot();
            let result = publish_settlement_coupled(
                application,
                &binding,
                candidate,
                None,
                &scope,
                execution,
            );
            assert!(matches!(
                result,
                Err(WorthQueryCoupledSettlementFailure::PendingRecovery(_))
            ));
        })
        .unwrap();
    assert_eq!(wake.generation(), before);
    application
        .with_host_advancement(|phase| {
            let execution = phase
                .checked_execution_request_for(application.product_runtime())
                .unwrap();
            provider
                .settle_before_product_retirement(
                    &execution,
                    moves.target.lifecycle_incarnation(),
                    &mut Default::default(),
                )
                .unwrap();
        })
        .unwrap();
    assert_eq!(wake.generation(), before + 1);
    let after = home_world_ports(application)
        .observation_port()
        .observe_root_product_branch()
        .unwrap();
    assert_ne!(after.selected_commit(), moves.target.selected_commit());
}

fn admitted_candidate(
    world: &AuthorizationWorld,
    execution: &ExecutionRequest<'_, '_>,
    transaction: worth_relational::facade::mvcc::BranchBoundRelationalTransaction,
    coupling: AdmittedSettlementCoupling,
    admitted: &ProductBranchObservation,
) -> worth_query_execution_query::facade::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupledCandidate{
    match provider(world)
        .admit_settlement_coupled_candidate(
            execution,
            transaction,
            coupling,
            admitted,
            &Assembly::default(),
            None,
        )
        .unwrap()
    {
        WorthQuerySettlementCoupling::Coupled(candidate) => candidate,
        WorthQuerySettlementCoupling::Uncoupled { .. } => panic!("the settlement writes a source"),
    }
}
