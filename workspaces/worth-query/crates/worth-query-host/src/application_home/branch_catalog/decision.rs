//! One branch operation under its principal, and the decisions it makes.

use crate::application_home::HomeCustodyPrincipal;
use std::cell::RefCell;
use std::collections::BTreeSet;
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest, WorkLedgerSnapshot};
use worth_foundational::Sha256Digest;
use worth_proof::{
    AdmittedReferenceMove, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{
        decide_reference_move, home_branch_observation, home_product_branch, home_world_ports,
        reference_move_scope, resume_pending_settlement, WorthQueryBranchCatalogDenial,
        WorthQuerySettlementCoupledFamily,
    },
    branch_merge::WorthQueryDisclosureScope,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::WorthQueryProductBranch,
};
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::{ProductBranchObservation, RuntimeWorldBranchPort};

use super::reach::MergeAuthority;
use super::{BranchAbility, BranchAuthorization, BranchDenial};
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;

/// A branch operation in progress: its session, request and phase.
pub(super) struct BranchOperation<'a, 'home, P: InstallableProgram> {
    pub(super) session: &'a WorthQueryHostSession<'home, P::Schema, P>,
    pub(super) graph: &'a WorthQueryPrimaryGraphApplicationRuntime<P::Schema>,
    pub(super) phase: &'a WorthQueryAdvancementPhase<'a>,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    scope: &'a worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    authorization: std::sync::Arc<BranchAuthorization<P::Schema>>,
    publication_wakes: &'a RefCell<BridgeLivePublicationWakes>,
    /// The ledger count reported so far, while a transaction tap is open.
    pub(super) work_mark: Option<&'a RefCell<WorkLedgerSnapshot>>,
}

/// Run `body` as the session's principal, refusing before it an expired
/// authentication, a principal confined to a fork, and a fork's own session.
pub(super) fn operate<P: InstallableProgram, T>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    body: impl FnOnce(&BranchOperation<'_, '_, P>) -> Result<T, BranchDenial>,
) -> Result<T, BranchDenial> {
    let authorization = admit(session)?;
    // While a tap is open the operation counts its work, to report it.
    let counted = (session.home.transaction_taps().is_active())
        .then(|| session.counting())
        .map(|(session, mark)| (session, RefCell::new(mark)));
    let (session, work_mark) = match &counted {
        Some((session, mark)) => (session, Some(mark)),
        None => (session, None),
    };
    let scope = session.fresh_scope();
    let lease = session.open_lease(&scope)?;
    let graph = session.home.graph_runtime();
    if session.home.environments().governs(graph, session.branch()) {
        return Err(BranchDenial::ForkConfined);
    }
    let publication_wakes = RefCell::default();
    let result = graph.with_funded_application_completion(
        &scope,
        ExecutionAllocationPolicy::Execution(&lease),
        |phase| {
            let execution = phase.checked_execution_request_for(graph.product_runtime())?;
            body(&BranchOperation {
                session,
                graph,
                phase: &phase,
                execution: &execution,
                scope: &scope,
                authorization,
                publication_wakes: &publication_wakes,
                work_mark,
            })
        },
    );
    publication_wakes.into_inner().wake();
    result?
}

/// The principal may operate on branches, and the program declares how.
fn admit<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<std::sync::Arc<BranchAuthorization<P::Schema>>, BranchDenial> {
    let principal = session.call_principal();
    if principal.confinement().is_some() {
        return Err(BranchDenial::ForkConfined);
    }
    if principal.is_expired() {
        return Err(BranchDenial::AuthenticationExpired);
    }
    drop(principal);
    (session.home.branch_authorization()).ok_or(BranchDenial::AbilityNotDeclared(
        BranchAbility::ReadBranches,
    ))
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    pub(super) fn settled_branch_write(
        &self,
        operation: &str,
        branch: WorthQueryProductBranch,
        revision: super::ProductRevision,
    ) {
        use worth_query_execution::facade::application_home_integration::observe_branch_revision;

        if let Ok(moved) =
            observe_branch_revision(self.graph, self.execution, branch, revision.get())
        {
            let _ = self.custody().release_superseded_redo_tip(
                self.execution,
                moved.lifecycle_incarnation().ordinal(),
                moved.selected_commit().ordinal(),
            );
            self.settled_reference(operation, &moved);
        }
    }

    pub(super) fn settled_reference(&self, operation: &str, moved: &ProductBranchObservation) {
        use crate::application_home::{
            diagnostics::{SettledHead, TransactionKind},
            WorthQueryApplicationHome,
        };

        if let Some(mark) = self.work_mark {
            WorthQueryApplicationHome::<P::Schema, P>::record_head_transition(
                self.session.home.transaction_taps(),
                self.graph,
                TransactionKind::BranchOperation,
                operation,
                SettledHead::Reference(moved),
                self.session.take_work_since(&mut mark.borrow_mut()),
            );
        }
    }

    pub(super) fn after_settlement<T>(
        &self,
        (outcome, wakes): (T, BridgeLivePublicationWakes),
    ) -> T {
        self.publication_wakes.borrow_mut().extend(wakes);
        outcome
    }

    pub(super) fn coupled_families(&self) -> Vec<WorthQuerySettlementCoupledFamily> {
        P::merge_recomputation().coupled_families()
    }

    pub(super) fn resume_pending_settlement(
        &self,
        target: &ProductBranchObservation,
    ) -> Result<(), BranchDenial> {
        let wakes = resume_pending_settlement(self.graph, self.execution, target)
            .map_err(BranchDenial::Merge)?;
        self.publication_wakes.borrow_mut().extend(wakes);
        Ok(())
    }

    /// Abilities are asked of the serving branch. A principal who may write to
    /// some other branch could grant itself anything there.
    pub(super) fn require(&self, ability: BranchAbility) -> Result<(), BranchDenial> {
        self.require_on(self.graph.current_world(), ability)
    }

    fn require_on(
        &self,
        authority: WorthQueryProductBranch,
        ability: BranchAbility,
    ) -> Result<(), BranchDenial> {
        let principal = self.session.call_principal();
        let request = self
            .session
            .request_as(&principal, self.scope)
            .on_branch(authority);
        self.authorization.require(ability, &request, self.phase)
    }

    pub(super) fn authorization(&self) -> &BranchAuthorization<P::Schema> {
        &self.authorization
    }

    pub(super) const fn scope(
        &self,
    ) -> &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope {
        self.scope
    }

    pub(super) fn branch_port(&self) -> RuntimeWorldBranchPort {
        home_world_ports(self.graph).branch_port()
    }

    pub(super) fn observe(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<ProductBranchObservation, BranchDenial> {
        home_branch_observation(self.graph, branch).map_err(|cause| {
            BranchDenial::Catalog(WorthQueryBranchCatalogDenial::Observation(cause))
        })
    }

    /// Decide a move of `target` by the abilities the principal holds on the
    /// serving branch, as that branch is now. World refuses the decision once
    /// either reference, or the target's protection, has changed.
    pub(super) fn decide(
        &self,
        target: &ProductBranchObservation,
        kind: ReferenceMoveKind,
        draft: &[u8],
    ) -> Result<AdmittedReferenceMove, BranchDenial> {
        // No review packet is bound to this draft.
        self.decide_bound(target, kind, draft, (None, &MergeAuthority::Ability))
    }

    /// Branch read admission permits settling a candidate only on its Home-owned
    /// review reference. It grants no move of either reviewed reference.
    pub(super) fn decide_review_materialization(
        &self,
        candidate: &ProductBranchObservation,
        draft: &[u8],
    ) -> Result<AdmittedReferenceMove, BranchDenial> {
        if !candidate
            .branch_identity()
            .name()
            .as_str()
            .starts_with(super::REVIEW_BRANCH_PREFIX)
        {
            return Err(BranchDenial::ReservedName);
        }
        let authority = self.observe(self.graph.current_world())?;
        let scope =
            reference_move_scope(self.graph, candidate, &authority, ReferenceMoveKind::Merge)?;
        self.require_on(
            home_product_branch(authority.lifecycle_incarnation()),
            BranchAbility::ReadBranches,
        )?;
        Ok(decide_reference_move(
            self.graph,
            ReferenceMoveDecision {
                scope,
                draft_digest: digest([draft]),
                principal: self.principal_digest(),
                abilities: ReferenceMoveAbilities {
                    merge: true,
                    ..Default::default()
                },
            },
        ))
    }

    /// Decide the merge of a draft its merger is authorized to land by `merged`.
    pub(super) fn decide_merge(
        &self,
        target: &ProductBranchObservation,
        draft: &[u8],
        merged: &MergeAuthority,
    ) -> Result<AdmittedReferenceMove, BranchDenial> {
        self.decide_bound(target, ReferenceMoveKind::Merge, draft, (None, merged))
    }

    /// Decide the merge of a draft whose review digest an approver presented,
    /// and that the operation checked is the draft's own. `authors` are who
    /// proposed the review, resolved its conflicts, sealed or submitted it: the
    /// approver is distinct only where it is none of them.
    pub(super) fn decide_reviewed(
        &self,
        target: &ProductBranchObservation,
        (draft, authors): (&[u8], &BTreeSet<HomeCustodyPrincipal>),
        merged: &MergeAuthority,
    ) -> Result<AdmittedReferenceMove, BranchDenial> {
        let distinct_approver = !authors.contains(&self.custody_principal());
        let review = Some(distinct_approver);
        self.decide_bound(target, ReferenceMoveKind::Merge, draft, (review, merged))
    }

    /// `review` is absent where no review is bound to the draft, and otherwise
    /// says whether its approver authored none of it.
    fn decide_bound(
        &self,
        target: &ProductBranchObservation,
        kind: ReferenceMoveKind,
        draft: &[u8],
        (review, merged): (Option<bool>, &MergeAuthority),
    ) -> Result<AdmittedReferenceMove, BranchDenial> {
        let authority = self.observe(self.graph.current_world())?;
        let scope = reference_move_scope(self.graph, target, &authority, kind)?;
        let authority = home_product_branch(authority.lifecycle_incarnation());
        // Asked again of the observation the decision is bound to, so a grant
        // revoked since the operation began authorizes nothing.
        match (kind, merged) {
            (ReferenceMoveKind::Merge, MergeAuthority::Reach(touched)) => {
                self.require_reach(touched, authority)?;
            }
            (ReferenceMoveKind::FastForward | ReferenceMoveKind::Merge, _) => {
                self.require_on(authority, BranchAbility::Merge)?;
            }
            (ReferenceMoveKind::Retire, _) => {
                self.require_on(authority, BranchAbility::DeleteBranch)?;
            }
            (ReferenceMoveKind::Administer, _) => {
                self.require_on(authority, BranchAbility::AdministerBranchProtection)?;
            }
            (ReferenceMoveKind::Navigate, _) => {
                self.require_on(authority, BranchAbility::ReadBranches)?;
                self.require_on(authority, BranchAbility::Merge)?;
            }
            (ReferenceMoveKind::Write, _) => {}
        }
        let reaches = matches!(merged, MergeAuthority::Reach(_));
        let abilities = ReferenceMoveAbilities {
            merge: reaches || self.holds(authority, BranchAbility::Merge)?,
            bound_review: review.is_some(),
            administer: self.holds(authority, BranchAbility::AdministerBranchProtection)?,
            distinct_approver: review == Some(true),
        };
        Ok(decide_reference_move(
            self.graph,
            ReferenceMoveDecision {
                scope,
                draft_digest: digest([draft]),
                principal: self.principal_digest(),
                abilities,
            },
        ))
    }

    pub(super) fn granted(&self, ability: BranchAbility) -> Result<bool, BranchDenial> {
        self.holds(self.graph.current_world(), ability)
    }

    /// The scopes the program grants the principal on the serving branch.
    pub(super) fn granted_scopes(
        &self,
    ) -> Result<Vec<&WorthQueryDisclosureScope<P::Schema>>, BranchDenial> {
        let principal = self.session.call_principal();
        let request = self
            .session
            .request_as(&principal, self.scope)
            .on_branch(self.graph.current_world());
        self.authorization.scopes(&request, self.phase)
    }

    fn holds(
        &self,
        authority: WorthQueryProductBranch,
        ability: BranchAbility,
    ) -> Result<bool, BranchDenial> {
        match self.require_on(authority, ability) {
            Ok(()) => Ok(true),
            Err(BranchDenial::AbilityNotDeclared(_) | BranchDenial::AbilityDenied(_)) => Ok(false),
            Err(cause) => Err(cause),
        }
    }

    fn principal_digest(&self) -> [u8; 32] {
        blob_principal(self.session)
    }
}

pub(crate) fn blob_principal<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
) -> [u8; 32] {
    let principal = session.call_principal();
    let identity = principal.identity();
    digest([identity.issuer().as_bytes(), identity.subject().as_bytes()])
}

/// Each part's length precedes it, so no two lists of parts share a digest.
pub(crate) fn digest<const N: usize>(parts: [&[u8]; N]) -> [u8; 32] {
    let mut digest = Sha256Digest::default();
    for part in parts {
        digest.update(&(part.len() as u64).to_le_bytes());
        digest.update(part);
    }
    digest.finish()
}

pub(crate) fn authorize_blob_staging<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
) -> Result<[u8; 32], BranchDenial> {
    operate(session, |operation| {
        operation.require(BranchAbility::StageBlob)?;
        Ok(operation.principal_digest())
    })
}
