//! One memory World whose references a single owner decides for.
use crate::court::ordinary_context::branches::plans;
use crate::court::ordinary_context::CompositeSupplyChainCourt as Court;
use worth_execution::ExecutionRequest;
use worth_proof::*;
use worth_runtime_world::facade::*;

/// A World whose references move only on the decisions of one owner.
pub(super) struct Governed {
    pub(super) court: Court,
    decides: InstalledReferenceMoveOwner,
    pub(super) root: ProductBranchObservation,
}

pub(super) const MERGE: ReferenceMoveAbilities = ReferenceMoveAbilities {
    merge: true,
    bound_review: false,
    administer: false,
    distinct_approver: false,
};
pub(super) const ADMINISTER: ReferenceMoveAbilities = ReferenceMoveAbilities {
    merge: false,
    bound_review: false,
    administer: true,
    distinct_approver: false,
};
pub(super) const REVIEWED: ReferenceMoveAbilities = ReferenceMoveAbilities {
    bound_review: true,
    ..MERGE
};

impl Governed {
    pub(super) fn new() -> Self {
        Self::from_court(Court::compile())
    }

    pub(super) fn from_court(court: Court) -> Self {
        let root = court.bootstrap();
        let decides = InstalledReferenceMoveOwner::fresh();
        let branches = court.world.branch_port();
        assert!(branches.install_reference_move_authority(decides.authority()));
        assert!(
            !branches.install_reference_move_authority(decides.authority()),
            "a World has one move authority"
        );
        Self {
            court,
            decides,
            root,
        }
    }

    pub(super) fn fork(
        &self,
        request: &ExecutionRequest<'_, '_>,
        source: &ProductBranchObservation,
        name: &str,
    ) -> ProductBranchObservation {
        match self
            .court
            .world
            .branch_port()
            .create_product_branch(
                request,
                source.clone(),
                ProductBranchCreationIntent::from_source(name, plans(true, true, name)).unwrap(),
                &RuntimeWorldCancellationSource::new().token(),
            )
            .unwrap()
        {
            RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
            other => panic!("fork {name}: {other:?}"),
        }
    }

    /// Decide a move on `authority`'s data, as it is now.
    pub(super) fn decide(
        &self,
        target: &ProductBranchObservation,
        authority: &ProductBranchObservation,
        kind: ReferenceMoveKind,
        abilities: ReferenceMoveAbilities,
    ) -> AdmittedReferenceMove {
        let scope = self
            .court
            .world
            .branch_port()
            .reference_move_scope(target, authority, kind)
            .unwrap();
        self.decides.admit_move(ReferenceMoveDecision {
            scope,
            draft_digest: [4; 32],
            principal: [6; 32],
            abilities,
        })
    }

    pub(super) fn admit(
        &self,
        target: &ProductBranchObservation,
        decided: &AdmittedReferenceMove,
    ) -> Result<ProductBranchObservation, BranchProtectionDenial> {
        self.court
            .world
            .branch_port()
            .admit_reference_move(target.clone(), decided)
            .map_err(protection)
    }

    pub(super) fn protect(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        rules: BranchProtection,
    ) -> u64 {
        let decided = self.decide(
            target,
            &self.court.observe(&self.root),
            ReferenceMoveKind::Administer,
            ADMINISTER,
        );
        let target = self.admit(target, &decided).unwrap();
        let state = self
            .court
            .world
            .branch_port()
            .set_branch_protection(request, &target, rules)
            .unwrap();
        assert_eq!(state.rules, rules);
        state.epoch
    }

    /// Publish from `expected`, and say whether its protection refused.
    pub(super) fn publish(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<(), BranchProtectionDenial> {
        let funding = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&funding);
        let candidate = self.court.records.candidate(
            &request,
            expected.basis().relational_basis(),
            "grain",
            "8",
        );
        let token = RuntimeWorldCancellationSource::new().token();
        let port = self.court.world.publication_port();
        let prepared = port
            .prepare_without_signal(
                expected.clone(),
                CompositePublicationIntent::without_signal(
                    worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
                )
                .with_prepared_relational_candidate(candidate),
                &token,
                None,
            )
            .map_err(|refused| match refused.cause() {
                NoEffectCause::BranchProtection(denial) => denial,
                other => panic!("protection refuses: {other:?}"),
            })?;
        match port.execute_without_signal(request, prepared, &token) {
            RuntimeWorldPublicationOutcome::Performed(done) => {
                drop(done.consume());
                Ok(())
            }
            other => panic!("an admitted publication: {other:?}"),
        }
    }

    pub(super) fn retire(
        &self,
        request: &ExecutionRequest<'_, '_>,
        observed: &ProductBranchObservation,
    ) -> Result<(), BranchProtectionDenial> {
        match self
            .court
            .world
            .branch_port()
            .retire_product_branch_with_request(observed, request)
        {
            Ok(_) => Ok(()),
            Err(RuntimeWorldServiceDenial::Denied(
                RuntimeWorldBranchRetirementDenial::Protection(denial),
            )) => Err(denial),
            Err(other) => panic!("protection refuses: {other:?}"),
        }
    }
}

fn protection(denial: RuntimeWorldReferenceDenial) -> BranchProtectionDenial {
    match denial {
        RuntimeWorldReferenceDenial::Protection(denial) => denial,
        other => panic!("protection refuses: {other:?}"),
    }
}

pub(super) fn finish(world: Governed) {
    let Governed { court, root, .. } = world;
    drop(root);
    court.finish();
}
