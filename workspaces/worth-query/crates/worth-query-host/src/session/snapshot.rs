//! Same-basis reads: a session snapshot pins one committed basis of the
//! session's branch, so every query it runs reads that basis however many
//! commits land meanwhile. Dropping the snapshot releases the pin.
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationAbilityRef, ApplicationBindingContext, ApplicationSchema,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution::facade::eligibility::{
    WorthQueryAbilityEligibility, WorthQueryAbilityKey, WorthQueryAccessibleScopePage,
    WorthQueryEligibilityQuestion, WorthQueryScopeEligibilityBatch,
    WorthQueryScopeEligibilityQuestion,
};
use worth_query_publication::facade::{
    application_entry::{
        WorthQueryApplicationReadObservation, WorthQueryApplicationReadObservationDenial,
        WorthQueryApplicationRequestQueryDenial, WorthQueryApplicationRetainedRequest,
    },
    domain_computation::WorthQueryPublishedApplicationResult,
};
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchIdentity};

use crate::application_home::branch_catalog::admit_workspace_head_read;
use crate::program::InstallableProgram;

use super::eligibility::{WorthQueryEligibilityDenial, WorthQueryEligibilityRoster};
use super::{
    QueryMarker, UndoDenial, UndoHeadToken, WorthQueryHostSession, WorthQueryPage,
    WorthQueryPageCursor, WorthQuerySessionIndexedQuery, WorthQuerySessionQuery,
};

/// Why [`WorthQueryHostSession::snapshot`] could not pin a basis.
pub type WorthQuerySessionSnapshotDenial = WorthQueryApplicationReadObservationDenial;

/// Why a snapshot could not pin the requested serving head.
///
/// A disclosure refusal carries the underlying authorization denial. A
/// caller can inspect a current head only in the admitted `HeadMoved` case.
///
/// ```compile_fail,E0026
/// use worth_query_host::facade::{undo::UndoDenial, WorthQuerySnapshotAtHeadDenial};
/// fn disclose(denial: WorthQuerySnapshotAtHeadDenial) {
///     if let WorthQuerySnapshotAtHeadDenial::Disclosure(UndoDenial::Unauthorized { actual }) = denial {
///         println!("{actual:?}");
///     }
/// }
/// ```
#[derive(Debug)]
pub enum WorthQuerySnapshotAtHeadDenial {
    /// The session cannot inspect the workspace head.
    Disclosure(UndoDenial),
    Snapshot(WorthQuerySessionSnapshotDenial),
    /// The pinned head differs from the requested occurrence.
    HeadMoved {
        expected: UndoHeadToken,
        actual: UndoHeadToken,
    },
}

worth_query_admission::query_denial_report!(
    WorthQuerySnapshotAtHeadDenial, "query.host.snapshot.head", "The requested workspace head could not be pinned.",
    match {
        Self::Disclosure(cause) => (forward cause),
        Self::Snapshot(cause) => (forward cause),
        Self::HeadMoved { .. } => (Conflict),
    }
);

/// One committed basis pinned for several typed queries.
///
/// From [`WorthQueryHostSession::snapshot`]. Each query still admits the
/// session's principal and grants and runs under the session's policy and
/// result limit; only the basis is shared. Two snapshots with equal
/// [`Self::selected_commit`] read identical data.
#[must_use = "a snapshot pins its basis until dropped"]
pub struct WorthQuerySessionSnapshot<'session, 'home, Schema: ApplicationSchema, Program> {
    pub(crate) session: &'session WorthQueryHostSession<'home, Schema, Program>,
    pub(crate) observation: WorthQueryApplicationReadObservation,
    pub(super) pinned_serving_head: bool,
    pub(super) frontier: Option<worth_runtime_world::facade::PinnedFrontierLease>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// Pins one committed basis for all reads in `body` and releases it on return.
    pub fn snapshot<R>(
        &self,
        body: impl FnOnce(&WorthQuerySessionSnapshot<'_, 'home, Schema, Program>) -> R,
    ) -> Result<R, WorthQuerySessionSnapshotDenial> {
        self.pin_snapshot().map(|snapshot| body(&snapshot))
    }

    /// Pins the session branch's current committed basis until the handle drops.
    pub fn pin_snapshot(
        &self,
    ) -> Result<
        WorthQuerySessionSnapshot<'_, 'home, Schema, Program>,
        WorthQuerySessionSnapshotDenial,
    > {
        let blob_hold = self
            .home
            .global()
            .and_then(|global| global.blob_snapshot_hold());
        let mut observation = self.retain_read_observation()?;
        observation.bind_blob_snapshot_hold(blob_hold);
        Ok(WorthQuerySessionSnapshot {
            session: self,
            observation,
            pinned_serving_head: true,
            frontier: None,
        })
    }

    /// Lends a snapshot at the expected head for the duration of `body`.
    /// If disclosure is refused or the head differs, `body` does not run.
    pub fn snapshot_at_head<R>(
        &self,
        expected: UndoHeadToken,
        body: impl FnOnce(&WorthQuerySessionSnapshot<'_, 'home, Schema, Program>) -> R,
    ) -> Result<R, WorthQuerySnapshotAtHeadDenial>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        self.pin_snapshot_at_head(expected)
            .map(|snapshot| body(&snapshot))
    }

    /// Pins the current branch head only if it equals `expected` in every
    /// axis, including reference generation. The comparison uses the pin
    /// itself, so later commits cannot change the basis delivered on success.
    /// Requires the same branch-read disclosure as the undo cursor.
    pub fn pin_snapshot_at_head(
        &self,
        expected: UndoHeadToken,
    ) -> Result<WorthQuerySessionSnapshot<'_, 'home, Schema, Program>, WorthQuerySnapshotAtHeadDenial>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        let snapshot = self
            .pin_snapshot()
            .map_err(WorthQuerySnapshotAtHeadDenial::Snapshot)?;
        // Admit disclosure after pinning so a grant revoked by a commit
        // cannot disclose the head that commit just installed.
        admit_workspace_head_read(self).map_err(WorthQuerySnapshotAtHeadDenial::Disclosure)?;
        let actual = UndoHeadToken::of_read(&snapshot.observation);
        if actual != expected {
            return Err(WorthQuerySnapshotAtHeadDenial::HeadMoved { expected, actual });
        }
        Ok(snapshot)
    }

    pub(crate) fn retain_read_observation(
        &self,
    ) -> Result<WorthQueryApplicationReadObservation, WorthQuerySessionSnapshotDenial> {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        self.with_funded_advancement(&scope, |phase| request.retain_read(&phase))
            .map_err(WorthQueryApplicationReadObservationDenial::ExecutionRequest)?
            .map_err(WorthQueryApplicationReadObservationDenial::ProductSelection)
    }
}

#[expect(
    clippy::result_large_err,
    reason = "Shares the snapshot API's UndoDenial"
)]
pub(super) fn disclosed_snapshot_head<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    observation: &WorthQueryApplicationReadObservation,
    pinned_serving_head: bool,
) -> Result<Option<UndoHeadToken>, UndoDenial> {
    if !pinned_serving_head {
        return Ok(None);
    }
    admit_workspace_head_read(session)?;
    Ok(Some(UndoHeadToken::of_read(observation)))
}

impl<'home, Schema: ApplicationSchema, Program>
    WorthQuerySessionSnapshot<'_, 'home, Schema, Program>
{
    /// Lends a request retained at the pinned basis, under the session's
    /// current proof and a fresh request scope, for reads beyond typed
    /// queries: workflow definition discovery, instance and history pages and
    /// original-start reads all observe exactly [`Self::selected_commit`].
    /// Each read still admits the principal's current disclosure; nothing is
    /// written and the pin stays held.
    pub fn with_request<R>(
        &self,
        body: impl for<'request> FnOnce(
            &WorthQueryApplicationRetainedRequest<'home, 'request, 'request, Schema>,
        ) -> R,
    ) -> R {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        body(&request.at(&self.observation))
    }

    /// The exact head pinned by this snapshot, even after the branch moves.
    /// Historical snapshots selected by commit return `None`. This metadata
    /// requires current branch-read disclosure, as the undo cursor does.
    pub fn head_token(&self) -> Result<Option<UndoHeadToken>, UndoDenial>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        disclosed_snapshot_head(self.session, &self.observation, self.pinned_serving_head)
    }

    /// The commit every query of this snapshot reads.
    pub fn selected_commit(&self) -> &CompositeCommitIdentity {
        self.observation.selected_commit()
    }

    /// The Directory frontier acquired by the same WAL member as the mutation.
    pub fn frontier_pin_id(&self) -> Option<worth_runtime_world::facade::PinId> {
        self.frontier
            .as_ref()
            .map(worth_runtime_world::facade::PinnedFrontierLease::pin_id)
    }

    /// The product branch the pinned commit belongs to.
    pub fn branch_identity(&self) -> &ProductBranchIdentity {
        self.observation.branch_identity()
    }

    /// Runs `intent` at the pinned basis and returns its typed rows.
    pub fn query<Intent: WorthQuerySessionQuery<Schema>>(
        &self,
        intent: Intent,
    ) -> Result<Vec<Intent::Row>, WorthQueryApplicationRequestQueryDenial> {
        self.query_result(intent)
            .map(WorthQueryPublishedApplicationResult::into_rows)
    }

    /// Reads the managed index at this snapshot's pinned basis. Each call
    /// still admits the request at the current head and checks the Source's
    /// read authority at both bases. Prepare the index on the session before
    /// pinning when its root may be cold.
    pub fn query_indexed<Intent>(
        &self,
        intent: Intent,
    ) -> Result<Vec<Intent::Row>, WorthQueryApplicationRequestQueryDenial>
    where
        Intent: WorthQuerySessionQuery<Schema> + WorthQuerySessionIndexedQuery<Schema>,
    {
        self.query(intent)
    }

    /// [`WorthQueryHostSession::query_page`] at the pinned basis: reading every
    /// page through one snapshot walks one consistent collection, each row
    /// exactly once, however many commits land meanwhile.
    pub fn query_page<Intent: WorthQuerySessionQuery<Schema>>(
        &self,
        intent: Intent,
        width: std::num::NonZeroUsize,
        after: Option<&WorthQueryPageCursor<Intent>>,
    ) -> Result<WorthQueryPage<Intent::Row, Intent>, WorthQueryApplicationRequestQueryDenial> {
        super::page::read_page(self.session, Some(&self.observation), intent, width, after)
    }

    /// [`WorthQueryHostSession::eligibility`] as of [`Self::selected_commit`]:
    /// the policy decision for this principal at the pinned basis, beside rows
    /// read there. The asker is still admitted at the head, so a pin never
    /// widens who may ask. Fact-free; an action still admits at the head.
    pub fn eligibility<Context, Ability, Field>(
        &self,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<WorthQueryAbilityEligibility, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        super::eligibility::observe_asker(self.session, Some(&self.observation), question)
    }

    /// [`WorthQueryHostSession::eligible_among`] with verdicts as of
    /// [`Self::selected_commit`]. The asker's admission and `disclosure` are
    /// decided at the head: a revoked observer cannot read an older roster.
    pub fn eligible_among<Context, Ability, Disclosure, Field>(
        &self,
        question: &WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
        disclosure: ApplicationAbilityRef<Schema, Disclosure, Field::Entity>,
        candidates: &[WorthQueryExternalPrincipalIdentity],
    ) -> Result<WorthQueryEligibilityRoster, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let disclosure = WorthQueryAbilityKey::of(disclosure);
        super::eligibility::observe_roster(
            self.session,
            Some(&self.observation),
            question,
            disclosure,
            candidates,
        )
    }

    /// [`WorthQueryHostSession::eligible_scopes`] as of [`Self::selected_commit`]:
    /// batch scope verdicts for this principal at the pinned basis.
    pub fn eligible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        super::scope_eligibility::observe_scope_batch(
            self.session,
            Some(&self.observation),
            question,
            candidates,
        )
    }

    /// [`WorthQueryHostSession::accessible_scopes`] as of [`Self::selected_commit`]:
    /// branch-pruned keyset-paginated accessible scopes at one consistent commit.
    pub fn accessible_scopes<Context, Ability, Field>(
        &self,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: std::num::NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, WorthQueryEligibilityDenial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        super::scope_eligibility::observe_accessible_scopes(
            self.session,
            Some(&self.observation),
            question,
            width,
            after,
        )
    }

    /// Runs `intent` at the pinned basis and keeps the full published result.
    pub fn query_result<Intent: WorthQuerySessionQuery<Schema>>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryPublishedApplicationResult<QueryMarker<Schema, Intent>, Intent::Row>,
        WorthQueryApplicationRequestQueryDenial,
    > {
        intent.execute_in_session(self.session, Some(&self.observation), None, None)
    }

    /// Fold a natively maintained index at this snapshot's pinned commit.
    pub const fn index<
        I: worth_query_execution::facade::ordered_index::WorthQueryManagedIndexFold<Schema>,
    >(
        &self,
    ) -> super::index_fold::SessionSnapshotIndex<'_, 'home, Schema, Program, I> {
        super::index_fold::SessionSnapshotIndex {
            session: self.session,
            observation: &self.observation,
            index: std::marker::PhantomData,
        }
    }
}
