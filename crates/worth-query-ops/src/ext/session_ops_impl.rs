//! Implementation of [`OpsSessionExt`] for [`Session`].

use worth_authz::{DisclosedOptional, FreshAuthProof, Grant, GrantTarget};
use worth_home::{BranchIntent, ReleaseFence};
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::lowering::{
    Action, Declares, Entity, FieldRef, FieldType, Fold, FoldSubject, Index, Latest, Observed,
    ObservedChannelDecl, ReaderFold, Record, Reduced, ReleasedFold, WorthAction, WorthAnswer,
    WorthEntity, WorthFold, WorthIndex, WorthObservedChannel, WorthRecord, WorthRow,
    WorthSettledRow, Writes,
};
use worth_query_decl::{EntityRef, WorthProgram};
use worth_query_host::{
    Acted, ActionPlan, ApprovalDigest, ApprovalReadiness, DisclosedEntity, Draft, Error, Pace,
    PreviewSnapshot, ReviewedHead, Session, Shown, SnapshotRead,
};
use worth_query_runtime::{
    session_history_page, CommitLogPage, CommitRecord, LiveId, PlatformRecordGrant, ReplicaRow,
    RuntimeSession, RuntimeSessionOps, RuntimeSessionSupply, SignedMergeStatus,
};
use worth_relational::{BranchHead, ExpectedSharingToken};
use worth_value::{Timestamp, Value};

use super::OpsSessionExt;
use crate::{
    Changes, LiveFold, LiveSettled, SignedMergePlan, SignedMergePreparation, StagedSignedMerge,
};

fn decode_replica_row(
    row: ReplicaRow,
    width: usize,
) -> Option<Option<Vec<Option<worth_authz::DisclosedField>>>> {
    let Some(row) = row else { return Some(None) };
    if row.len() != width {
        return None;
    }
    let mut slots = Vec::with_capacity(width);
    for field in row {
        let verdict = match field {
            None => DisclosedOptional::Absent,
            Some(None) => DisclosedOptional::Withheld,
            Some(Some(Value::Secret(_))) => return None,
            Some(Some(v)) => DisclosedOptional::Present(v),
        };
        slots.push(verdict.into_field());
    }
    Some(Some(slots))
}

fn validate_report<C: WorthObservedChannel>(bytes: &[u8]) -> Result<(), Error> {
    let _ = C::decode_report(bytes)?;
    Ok(())
}

impl<P> OpsSessionExt<P> for Session<P> {
    fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        if E::FIELDS
            .iter()
            .any(|f| matches!(f.shape().policy(), worth_authz::FieldPolicy::Secret))
        {
            return self.pin()?.view(id);
        }
        let core = self.runtime_core();
        core.require_open()?;
        let branch = self.runtime_branch()?;
        let actor = self.runtime_reader();
        let admitted = core.open_view(branch, actor, None)?;
        let route = core.replica.lock()?.connection.upgrade();
        if let Some(route) = route
            && let Some((row, expiry, point)) = route.request(core, &admitted, id.id())
            && let Some(slots) = decode_replica_row(
                row,
                core.lowered.layout(id.id().table())?.field_slots().len(),
            )
        {
            let fence = ReleaseFence::Views(&[&admitted.view]);
            let expiry = Some(Timestamp::from_unix_micros(expiry));
            let stands = || -> Result<bool, Error> {
                core.require_open()?;
                let status = core.rel.principal_status(actor.principal())?;
                Ok(self.runtime_branch()? == branch
                    && matches!(status, worth_authz::PrincipalStatus::Active)
                    && core.open_view(branch, actor, None)?.mark() == admitted.mark()
                    && route.eligible(core, &admitted, point))
            };
            let released = core.release_after(fence, expiry, || Ok::<_, Error>(()));
            if released.is_ok() && stands().unwrap_or(false) {
                core.released_rows
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(E::view(
                    &slots.ok_or_else(|| Error::not_found_entity(id.id()))?,
                )?);
            }
        }
        self.pin()?.view(id)
    }

    fn enroll_reporter<C: WorthObservedChannel>(
        &self,
        until: Timestamp,
    ) -> Result<worth_query_runtime::ReportConnection, Error>
    where
        P: Declares<Observed, C>,
    {
        let core = self.runtime_core();
        core.require_open()?;
        core.open_reporter(
            self.runtime_branch()?,
            self.runtime_reader(),
            ObservedChannelDecl::of::<C>(),
            until,
            validate_report::<C>,
        )
    }

    fn branch_effect_posture(&self) -> Result<worth_relational::EffectPosture, Error> {
        let core = self.runtime_core();
        core.require_open()?;
        let branch = self.runtime_branch()?;
        let actor = self.runtime_reader();
        core.require(branch, actor, worth_authz::Ability::Enter)?;
        if !core.rel.branch(branch)?.dispatches() {
            return Ok(worth_relational::EffectPosture::Inert);
        }
        Ok(core.rel.effect_posture()?)
    }

    fn try_supply<A, S, R, E>(
        &self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<A>,
        write: impl FnMut(&mut Draft<'_, P, S>) -> Result<R, E>,
    ) -> Result<Acted<R>, E>
    where
        P: WorthProgram,
        A: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>,
        S: WorthAction + Writes<A>,
        E: From<Error>,
    {
        self.runtime_try_supply(grant, row, write)
    }

    fn grant(&self, grant: &Grant) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_grant(grant)
    }

    fn revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_revoke(target, grant)
    }

    fn add_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_add_member(member, group)
    }

    fn remove_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_remove_member(member, group)
    }

    fn record<R: WorthRecord>(&self, key: &R::Key) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.runtime_record(key)
    }

    fn is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.runtime_is_nonce_spent(space, digest)
    }

    fn home_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_home_row(id)
    }

    fn report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: C,
    ) -> Result<worth_query_runtime::ReportStatus, Error>
    where
        P: WorthProgram + Declares<Observed, C>,
    {
        let core = self.runtime_core();
        core.require_open()?;
        if sequence == 0 {
            return Err(Error::invalid_report());
        }
        let bytes = value.encode_report()?;
        core.report(
            self.runtime_branch()?,
            self.runtime_reader(),
            ObservedChannelDecl::of::<C>(),
            sequence,
            bytes,
            None,
        )
    }

    fn observed<C: WorthObservedChannel>(
        &self,
        subject: EntityId,
    ) -> Result<worth_query_runtime::ObservedValue<C>, Error>
    where
        P: WorthProgram + Declares<Observed, C>,
    {
        let core = self.runtime_core();
        core.require_open()?;
        core.observation(self.runtime_branch()?, self.runtime_reader(), subject, None)
    }

    fn is_speculative(&self) -> Result<bool, Error> {
        self.runtime_is_speculative()
    }

    fn durable_branch_head(&self) -> Result<BranchHead, Error> {
        self.runtime_durable_branch_head()
    }

    fn decode_reviewed_head(&self, bytes: &[u8]) -> Result<ReviewedHead, Error> {
        self.runtime_decode_reviewed_head(bytes)
    }

    fn durable_shown(&self) -> Result<Shown<P>, Error> {
        self.runtime_durable_shown()
    }

    fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.runtime_expected_sharing()
    }

    fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.runtime_has_unrestricted_read_disclosure()
    }

    fn plan_branch_action<A: WorthAction<Basis = Latest> + WorthRow>(
        &self,
        source: BranchId,
        subject: impl Into<A::Subject>,
        input: A,
        intent: &BranchIntent,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        self.runtime_plan_branch_action(source, subject.into(), input, intent)
    }

    fn changes(&self) -> Result<Changes, Error> {
        Ok(Changes::from_driver(self.runtime_changes()?))
    }

    fn live_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Reduced<F::Summary>>, Error>
    where
        P: Declares<Fold, F>,
    {
        Ok(LiveFold::from_driver(self.runtime_live_fold::<F>(root)?))
    }

    fn live_released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Option<F::Summary>>, Error>
    where
        P: Declares<Fold, F>,
    {
        Ok(LiveFold::from_driver(
            self.runtime_live_released::<F>(root)?,
        ))
    }

    fn live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: impl Into<I::Probe>,
        pace: Pace,
    ) -> Result<LiveSettled<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        let raw = I::lower_probe(probe.into())?;
        Ok(LiveSettled::from_driver(
            self.runtime_live_settled::<I>(raw, pace)?,
        ))
    }

    fn inspect_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        inspect: impl FnOnce(&A, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(ApprovalReadiness, R), Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        self.runtime_inspect_signed_merge(&plan.state, inspect)
    }

    fn prepare_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<SignedMergePreparation<P, R>, Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        match self.runtime_prepare_signed_merge::<A, R>(&plan.state, proof, inspect)? {
            Ok((staged, value)) => Ok(SignedMergePreparation::Staged(
                StagedSignedMerge::from_state(staged),
                value,
            )),
            Err(status) => Ok(SignedMergePreparation::Answered(status)),
        }
    }

    fn publish_signed_merge(&self, staged: StagedSignedMerge<P>) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram,
    {
        self.runtime_publish_signed_merge(staged.state)
    }

    fn signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram,
    {
        self.runtime_signed_merge_status(ticket, expected)
    }

    fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.runtime_branch_moves()
    }

    fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.runtime_follows_moves(moves)
    }

    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error> {
        session_history_page(
            self.runtime_core(),
            self.runtime_branch()?,
            self.runtime_reader(),
            after,
            limit,
        )
    }

    fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error> {
        let core = self.runtime_core();
        core.require_open()?;
        let branch = self.runtime_branch()?;
        let Some(view) = core.try_open_view(branch, self.runtime_reader(), Some(commit))? else {
            return Ok(None);
        };
        core.release_through(&view.view, || {
            Ok(view.view.commit_meta()?.map(CommitRecord::of))
        })
    }

    fn live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_live_impact(field)
    }
}
