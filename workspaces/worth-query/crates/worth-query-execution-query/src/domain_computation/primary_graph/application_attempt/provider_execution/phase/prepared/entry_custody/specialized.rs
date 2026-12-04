//! Settlement for sealed governance and installed workflow programs.

use super::*;
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_query_execution_kernel::facade::PreparedSpecialization;
use worth_query_execution_kernel::facade::{LifecyclePublication, SpecializedProgram};

/// The two existing admission sequences of installed specialized programs.
#[derive(Clone, Copy)]
pub(in crate::domain_computation::primary_graph::application_attempt) enum InstalledAdmission {
    ReadmitFirst,
    PresentFirst,
    PresentFirstWithinRequestBudget,
}

type Program<S, O, I, E> = WorthQueryApplicationEffectProgram<S, O, I, E>;
type Outcome = WorthQueryApplicationCommitOutcome;
type Denial = WorthQueryApplicationCommitDenial;

enum Entry<'a, 'phase, 'request, 'plan, S, O, I, E> {
    Readmitted {
        entry: CurrentCommitProgram<'a, 'phase, 'request, S, Program<S, O, I, E>>,
        plan: CommitPlan<'plan, S>,
        denial: Option<Denial>,
    },
    Installed {
        application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
        phase: &'phase WorthQueryAdvancementPhase<'request>,
        program: PreparedSpecialization<Program<S, O, I, E>>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        revision: &'plan ApplicationProgramRevision,
        admission: InstalledAdmission,
    },
}

struct Publication<'a, 'phase, 'request, 'plan, S, O, I, E, Project> {
    entry: Entry<'a, 'phase, 'request, 'plan, S, O, I, E>,
    project: Project,
}

impl<S, O, I, E, Project, Projected>
    SpecializedProgram<Publication<'_, '_, '_, '_, S, O, I, E, Project>> for LifecyclePublication
where
    S: ApplicationSchema,
    O: 'static,
    I: Clone + Send + Sync + 'static,
    Project: FnOnce(Outcome) -> Projected,
{
    type Outcome = Projected;

    fn settle(
        execution: &ExecutionRequest<'_, '_>,
        publication: Publication<'_, '_, '_, '_, S, O, I, E, Project>,
    ) -> Projected {
        let result = match publication.entry {
            Entry::Readmitted {
                entry,
                plan,
                denial,
            } => match denial {
                Some(denial) => Outcome::Denied(denial),
                None => {
                    entry.execute_plan(execution, plan, ExecutionAllocationPolicy::SystemAllocation)
                }
            },
            Entry::Installed {
                application,
                phase,
                program,
                idempotency,
                revision,
                admission,
            } => publish_installed(
                application,
                execution,
                phase,
                program,
                idempotency,
                revision,
                admission,
            )
            .unwrap_or_else(|outcome| outcome),
        };
        (publication.project)(result)
    }
}

fn publish_installed<S, O, I, E>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,
    program: PreparedSpecialization<Program<S, O, I, E>>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    revision: &ApplicationProgramRevision,
    admission: InstalledAdmission,
) -> Result<Outcome, Outcome>
where
    S: ApplicationSchema,
    O: 'static,
    I: Clone + Send + Sync + 'static,
{
    let program = program.unseal_specialized();
    let present = || {
        application
            .installed_program_support()
            .ok_or_else(Denial::application_program_required)
            .and_then(|support| support.present_for_commit(revision))
            .map_err(Outcome::Denied)
    };
    let (entry, presented) = match admission {
        InstalledAdmission::ReadmitFirst => {
            let entry = application.validate_commit_program_in_advancement(phase, program)?;
            (entry, present()?)
        }
        InstalledAdmission::PresentFirst | InstalledAdmission::PresentFirstWithinRequestBudget => {
            let presented = present()?;
            application.require_program_incarnation(&program)?;
            let entry = application.validate_commit_program_in_advancement(phase, program)?;
            (entry, presented)
        }
    };
    Ok(entry.execute_plan(
        execution,
        CommitPlan::ordinary(idempotency).for_program_action(&presented),
        match admission {
            InstalledAdmission::PresentFirstWithinRequestBudget => execution.allocation_policy(),
            _ => ExecutionAllocationPolicy::SystemAllocation,
        },
    ))
}

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub(in crate::domain_computation::primary_graph::application_attempt) fn settle_installed_lifecycle<
        O,
        I,
        E,
        Projected,
    >(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        program: PreparedSpecialization<Program<S, O, I, E>>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
        revision: &ApplicationProgramRevision,
        admission: InstalledAdmission,
        project: impl FnOnce(Outcome) -> Projected,
    ) -> Projected
    where
        O: 'static,
        I: Clone + Send + Sync + 'static,
    {
        LifecyclePublication::settle(
            execution,
            Publication {
                entry: Entry::Installed {
                    application: self,
                    phase,
                    program,
                    idempotency,
                    revision,
                    admission,
                },
                project,
            },
        )
    }
}

impl<S, O, I, E> CurrentCommitProgram<'_, '_, '_, S, Program<S, O, I, E>>
where
    S: ApplicationSchema,
    O: 'static,
    I: Clone + Send + Sync + 'static,
{
    pub(super) fn settle_exact_lifecycle<Projected>(
        self,
        execution: &ExecutionRequest<'_, '_>,
        plan: CommitPlan<'_, S>,
        denial: Option<Denial>,
        project: impl FnOnce(Outcome) -> Projected,
    ) -> Projected {
        LifecyclePublication::settle(
            execution,
            Publication {
                entry: Entry::Readmitted {
                    entry: self,
                    plan,
                    denial,
                },
                project,
            },
        )
    }
}
