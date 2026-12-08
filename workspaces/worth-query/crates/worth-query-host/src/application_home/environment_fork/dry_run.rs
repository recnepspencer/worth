//! Trying a migration on a fork that nothing will ever promote.

use std::marker::PhantomData;

use sha2::{Digest, Sha256};
use worth_execution::{report::Reportable, ExecutionAllocationPolicy, ExecutionRequest};
use worth_query_declaration::facade::application_program::{
    ApplicationProgramDefinition, ApplicationProgramOutputsShape, ApplicationProgramRevision,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_installation::{WorthQueryProgramApplicationRuntime, WorthQueryProgramOwner as _},
    primary_graph::{
        BranchAdoption, Recovery, RecoveryOutcome,
        WorthQueryBranchAdoptionPublicationOutcome as Published,
        WorthQueryPreparedProgramMigration,
    },
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationProgramsRequest, WorthQueryApplicationRequest,
    WorthQueryApplicationRequestExt as _, WorthQueryWorkflowDispositions,
};

use super::typestate::{DryRunOnly, Promotable, Sandboxed};
use super::{AuthContext, Fork, ForkDenial};
use crate::program::InstallableProgram;

type SealMigration<Schema> = Box<
    dyn FnOnce(
        &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
        &WorthQueryAdvancementPhase<'_>,
        &ApplicationProgramRevision,
    ) -> Result<WorthQueryPreparedProgramMigration, Box<dyn Reportable + Send>>,
>;

/// The transition from one rostered program to its successor.
pub struct MigrationPlan<From: InstallableProgram, To: InstallableProgram> {
    maximum_selection_work: usize,
    migration: Option<SealMigration<From::Schema>>,
    workflow: Option<WorthQueryWorkflowDispositions>,
    programs: PhantomData<fn() -> To>,
}

impl<From: InstallableProgram, To: InstallableProgram> MigrationPlan<From, To> {
    /// Selecting the records to revalidate may cost at most this much work.
    pub const fn new(maximum_selection_work: usize) -> Self {
        Self {
            maximum_selection_work,
            migration: None,
            workflow: None,
            programs: PhantomData,
        }
    }

    /// Repair records as part of the transition. `seal` prepares the repair for
    /// the target program at the request's branch.
    pub fn migrating(
        mut self,
        seal: impl FnOnce(
                &WorthQueryApplicationRequest<'_, '_, '_, From::Schema>,
                &WorthQueryAdvancementPhase<'_>,
                &ApplicationProgramRevision,
            )
                -> Result<WorthQueryPreparedProgramMigration, Box<dyn Reportable + Send>>
            + 'static,
    ) -> Self {
        self.migration = Some(Box::new(seal));
        self
    }

    /// Decide every live workflow the transition touches.
    pub fn workflow(mut self, dispositions: WorthQueryWorkflowDispositions) -> Self {
        self.workflow = Some(dispositions);
        self
    }
}

/// A program of the same schema, which a Home of `P` may roster beside it.
pub trait RosteredSuccessor<P: InstallableProgram>:
    InstallableProgram<Schema = P::Schema>
    + ApplicationProgramDefinition<P::Schema, Outputs: ApplicationProgramOutputsShape<P::Schema>>
    + 'static
{
}

impl<P, Next> RosteredSuccessor<P> for Next
where
    P: InstallableProgram,
    Next: InstallableProgram<Schema = P::Schema>
        + ApplicationProgramDefinition<P::Schema, Outputs: ApplicationProgramOutputsShape<P::Schema>>
        + 'static,
{
}

/// A deterministic fingerprint of the source and successor program revisions.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MigrationPlanDigest([u8; 32]);

impl MigrationPlanDigest {
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn of(source: &ApplicationProgramRevision, target: &ApplicationProgramRevision) -> Self {
        let mut digest = Sha256::new();
        digest.update(b"worth.query.migration-plan\0");
        digest.update(source.as_bytes());
        digest.update(target.as_bytes());
        Self(digest.finalize().into())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationDryRunReport {
    pub plan_digest: MigrationPlanDigest,
    /// The program the fork ran before.
    pub predecessor: ApplicationProgramRevision,
    /// The program the fork runs now.
    pub program: ApplicationProgramRevision,
    /// Records the target program's rules were evaluated over.
    pub records_checked: u64,
    /// Records the migration repaired.
    pub records_repaired: u64,
    pub selection_work: u64,
}

/// A dry run's successor fork, or a refusal. The predecessor handle is
/// returned only when its program remains known.
pub type DryRunOutcome<P, Next> = Result<
    (Fork<Next, Sandboxed, DryRunOnly>, MigrationDryRunReport),
    (Option<Fork<P, Sandboxed, Promotable>>, ForkDenial),
>;

impl<P> Fork<P, Sandboxed, Promotable>
where
    P: InstallableProgram<Schema: Send + Sync> + Send + Sync + 'static,
{
    /// Try a migration on this fork. It happens in one publication on the
    /// fork's branch or not at all: after a crash, the program that branch runs
    /// says which.
    pub fn into_dry_run<Next>(
        self,
        auth: &AuthContext<P::Schema>,
        plan: MigrationPlan<P, Next>,
    ) -> DryRunOutcome<P, Next>
    where
        Next: RosteredSuccessor<P>,
    {
        let environments = std::sync::Arc::clone(&self.custody.environments);
        let _turn = environments.lifecycle();
        let admitted = self
            .custody
            .require_forker(auth.principal())
            .and_then(|()| self.custody.active_pin(self.graph()).map(drop));
        if let Err(denial) = admitted {
            return Err((None, denial));
        }
        if !self
            .programs(auth)
            .inspect()
            .is_ok_and(|program| program.revision() == self.runtime.owned_revision())
        {
            return Err((None, ForkDenial::MigrationUnsettled));
        }
        match self.dry_run(auth, plan) {
            Ok((view, report)) => {
                let fork = Fork::from_parts(
                    view,
                    self.global,
                    self.custody,
                    self.branch_authorization,
                    self.fork_authorization,
                );
                Ok((fork, report))
            }
            Err(ForkDenial::MigrationUnsettled) => Err((None, ForkDenial::MigrationUnsettled)),
            Err(denial) => Err((Some(self), denial)),
        }
    }

    fn dry_run<Next>(
        &self,
        auth: &AuthContext<P::Schema>,
        plan: MigrationPlan<P, Next>,
    ) -> Result<
        (
            WorthQueryProgramApplicationRuntime<P::Schema, Next>,
            MigrationDryRunReport,
        ),
        ForkDenial,
    >
    where
        Next: RosteredSuccessor<P>,
    {
        let view = self
            .runtime
            .rostered_view::<Next>()
            .ok_or(ForkDenial::ProgramNotRostered)?;
        let target = *view.installed_program().revision();
        if self.runtime.owned_revision() == &target {
            return Err(ForkDenial::AlreadyRunsProgram);
        }
        self.record(auth, |catalog, execution| {
            Ok(catalog.prepare_dry_run(execution, self.custody.id(), *target.as_bytes())?)
        })?;
        match self.publish_dry_run(auth, plan, target) {
            Ok(report) => Ok((view, report)),
            // Only the branch can say whether the run happened.
            Err(ForkDenial::MigrationUnsettled) => Err(ForkDenial::MigrationUnsettled),
            Err(refused) => {
                self.record(auth, |catalog, execution| {
                    Ok(catalog.void_dry_run(execution, self.custody.id())?)
                })?;
                Err(refused)
            }
        }
    }

    fn publish_dry_run<Next: InstallableProgram<Schema = P::Schema>>(
        &self,
        auth: &AuthContext<P::Schema>,
        plan: MigrationPlan<P, Next>,
        target: ApplicationProgramRevision,
    ) -> Result<MigrationDryRunReport, ForkDenial> {
        let migration = match plan.migration {
            None => None,
            Some(seal) => Some(self.seal(auth, seal, &target)?),
        };
        let repaired = migration
            .as_ref()
            .map(|sealed| sealed.description().clone());
        let requirements = self
            .programs(auth)
            .compare(&target)
            .map_err(ForkDenial::MigrationRefused)?;
        let mut adoption = self
            .programs(auth)
            .adopt(&requirements)
            .map_err(ForkDenial::MigrationRefused)?;
        if let Some(migration) = migration {
            adoption = adoption.migration(migration);
        }
        if let Some(workflow) = plan.workflow {
            adoption = adoption.workflow(workflow);
        }
        let prepared = adoption
            .prepare(plan.maximum_selection_work)
            .map_err(ForkDenial::MigrationRefused)?;
        let report = MigrationDryRunReport {
            plan_digest: MigrationPlanDigest::of(prepared.source(), prepared.target()),
            predecessor: *prepared.source(),
            program: *prepared.target(),
            records_checked: prepared.selected_entity_count() as u64,
            records_repaired: repaired.map_or(0, |migration| migration.effect_count() as u64),
            selection_work: prepared.selection_work_units() as u64,
        };
        self.settle_publication(auth, self.programs(auth).publish(prepared))?;
        Ok(report)
    }

    fn settle_publication(
        &self,
        auth: &AuthContext<P::Schema>,
        mut published: Published,
    ) -> Result<(), ForkDenial> {
        loop {
            published = match published {
                Published::Performed(_) => return Ok(()),
                Published::ObligationDischargePending { outcome, .. } => *outcome,
                Published::NoEffect(_)
                | Published::AuthorizationDenied { .. }
                | Published::AdmissionDenied { .. } => {
                    return Err(ForkDenial::MigrationUnpublished)
                }
                Published::ExecutionDenied(_) => return Err(ForkDenial::MigrationUnsettled),
                Published::ProductUnpublished(unpublished) => {
                    return self.recover(auth, unpublished.into_recovery())
                }
            };
        }
    }

    /// Continue the run's own publication. What stays unknown is left to the
    /// fork's branch.
    fn recover(
        &self,
        auth: &AuthContext<P::Schema>,
        recovery: Recovery<BranchAdoption>,
    ) -> Result<(), ForkDenial> {
        let mut recovered = self
            .programs(auth)
            .recover(recovery)
            .map_err(|_| ForkDenial::MigrationUnsettled)?;
        loop {
            recovered = match recovered {
                RecoveryOutcome::Performed { .. } => return Ok(()),
                RecoveryOutcome::ObligationDischargePending { outcome, .. } => *outcome,
                RecoveryOutcome::NoEffect { .. } | RecoveryOutcome::ProductUnpublished { .. } => {
                    return Err(ForkDenial::MigrationUnsettled)
                }
            };
        }
    }

    fn seal(
        &self,
        auth: &AuthContext<P::Schema>,
        seal: SealMigration<P::Schema>,
        target: &ApplicationProgramRevision,
    ) -> Result<WorthQueryPreparedProgramMigration, ForkDenial> {
        let request = self
            .graph()
            .request(auth.principal(), auth.scope())
            .on_branch(self.custody.branch);
        self.graph()
            .with_application_advancement(auth.scope(), |phase| seal(&request, &phase, target))?
            .map_err(ForkDenial::MigrationPreparation)
    }

    fn programs<'call>(
        &'call self,
        auth: &'call AuthContext<P::Schema>,
    ) -> WorthQueryApplicationProgramsRequest<'call, 'call, 'call, P::Schema> {
        self.graph()
            .request(auth.principal(), auth.scope())
            .on_branch(self.custody.branch)
            .programs()
    }
}

impl<P: InstallableProgram, Posture, Promotion> Fork<P, Posture, Promotion> {
    /// Record one step of this fork in its Home's catalog.
    pub(super) fn record<T>(
        &self,
        auth: &AuthContext<P::Schema>,
        step: impl FnOnce(
            &crate::application_home::HomeForkCatalog,
            &ExecutionRequest<'_, '_>,
        ) -> Result<T, ForkDenial>,
    ) -> Result<T, ForkDenial> {
        let graph = self.graph();
        graph.with_funded_application_completion(
            auth.scope(),
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let execution = phase.checked_execution_request_for(graph.product_runtime())?;
                step(self.custody.environments.catalog(), &execution)
            },
        )?
    }
}
