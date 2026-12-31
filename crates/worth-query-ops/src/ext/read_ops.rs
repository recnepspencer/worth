//! Operator extensions on `PinnedSnapshot`, `Session`, and `Error`,
//! plus detached compute execution.

use worth_authz::DisclosedOptional;
use worth_home::{PrefixReport, ReleaseFence};
use worth_id::{BranchId, EntityId, HomeId};
use worth_query_decl::{
    lowering::FieldId, lowering::ObservedChannelDecl, Declares, Entity, EntityRef, FieldRef,
    FieldType, Observed, Producer, WorthAction, WorthAnswer, WorthEntity, WorthObservedChannel,
    WorthProgram, WorthRecipe, Writes,
};
use worth_query_host::{Acted, Draft, Error, Home, PinnedSnapshot, Session, SnapshotRead};
use worth_query_runtime::{
    error_backup_indeterminate, error_closed_effect, error_foreign_home,
    error_is_store_outside_coverage, error_revoked_later, error_schedule_failures,
    error_speculative_cut, FieldRevision, PlatformRecordGrant, ProducerStats, ReplicaRow,
    RuntimeHome, RuntimeSession, RuntimeSessionSupply, RuntimeSnapshot,
};
use worth_relational::{CausalBudget, DerivedCauseTree, FieldMerge, ImpactReport};
use worth_value::{Timestamp, Value};

/// Operator causal-provenance, impact, and measurement extensions on [`PinnedSnapshot`].
// v2-guard: law-trait
pub trait PinnedSnapshotOpsExt<P> {
    fn why_changed<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error>
    where
        P: Declares<Entity, E>;

    fn why_merged<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>;

    fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>;

    fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>;

    fn impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error>;

    fn question_stats<W: WorthRecipe>(
        &self,
        home: &Home<P>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: Declares<Producer, W>;

    fn aspects_read(&self) -> Result<u64, Error>;
    fn rows_projected(&self) -> u64;
}

impl<P> PinnedSnapshotOpsExt<P> for PinnedSnapshot<P> {
    fn why_changed<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_pinned()?
            .revisions(entity.id(), field.id(), limit)
    }

    fn why_merged<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_pinned()?.field_merge(entity.id(), field.id())
    }

    fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_why_derived(entity, field, budget)
    }

    fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_impact(entity, field, budget)
    }

    fn impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error> {
        self.runtime_impact_many(seeds, budget)
    }

    fn question_stats<W: WorthRecipe>(
        &self,
        home: &Home<P>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: Declares<Producer, W>,
    {
        let core = <Home<P> as RuntimeHome<P>>::runtime_core(home);
        self.runtime_question_stats::<W>(core, question)
    }

    fn aspects_read(&self) -> Result<u64, Error> {
        self.runtime_aspects_read()
    }

    fn rows_projected(&self) -> u64 {
        self.runtime_rows_projected()
    }
}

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

/// Operator replica, reporter-enrollment, and job-supply extensions on [`Session`].
// v2-guard: law-trait
pub trait OpsSessionExt<P> {
    fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>;

    fn enroll_reporter<C: WorthObservedChannel>(
        &self,
        until: Timestamp,
    ) -> Result<worth_query_runtime::ReportConnection, Error>
    where
        P: Declares<Observed, C>;

    fn branch_effect_posture(&self) -> Result<worth_relational::EffectPosture, Error>;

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
        E: From<Error>;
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
}

/// Operator error inspection on [`worth_query_host::Error`].
// v2-guard: law-trait
pub trait OpsErrorExt {
    fn closed_effect(&self) -> Option<u64>;
    fn foreign_home(&self) -> Option<HomeId>;
    fn revoked_later(&self) -> Option<&PrefixReport>;
    fn is_outside_coverage(&self) -> bool;
    fn schedule_failures(&self) -> Option<&[(EntityId, Error)]>;
    fn backup_indeterminate(&self) -> Option<worth_store::BackupId>;
    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)>;
}

impl OpsErrorExt for Error {
    fn closed_effect(&self) -> Option<u64> {
        error_closed_effect(self)
    }

    fn foreign_home(&self) -> Option<HomeId> {
        error_foreign_home(self)
    }

    fn revoked_later(&self) -> Option<&PrefixReport> {
        error_revoked_later(self)
    }

    fn is_outside_coverage(&self) -> bool {
        error_is_store_outside_coverage(self)
    }

    fn schedule_failures(&self) -> Option<&[(EntityId, Error)]> {
        error_schedule_failures(self)
    }

    fn backup_indeterminate(&self) -> Option<worth_store::BackupId> {
        error_backup_indeterminate(self)
    }

    fn speculative_cut(&self) -> Option<(&worth_store::RecoveryPoint, Option<BranchId>)> {
        error_speculative_cut(self)
    }
}

/// Bounded ordered work without a home, reader or snapshot.
pub fn detached_compute<R>(
    policy: worth_exec::ExecutionRequestPolicy,
    budget: worth_exec::ExecutionBudget,
    stop: worth_exec::CancellationToken,
    run: impl FnOnce(&worth_exec::Work) -> Result<R, Error>,
) -> Result<(R, worth_exec::WorkLedger), Error> {
    let work = worth_exec::issue_root_work(policy, budget, stop);
    let answer = run(&work);
    work.require_running()?;
    Ok((answer?, work.ledger()))
}
