use super::super::super::super::program_occurrence_gate::resolve_occurrence_program;
use super::commit_plan::PublicationLane;
use super::*;
use crate::domain_computation::primary_graph::program_occurrence::WorthQueryPresentedProgram;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;

impl<Schema: ApplicationSchema, Operation: 'static, Input, Scope>
    CurrentCommitProgram<
        '_,
        '_,
        '_,
        Schema,
        WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
    >
{
    pub(super) fn admit_publication_lane(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        lane: &PublicationLane<'_, Schema>,
    ) -> Result<Self, WorthQueryApplicationCommitOutcome> {
        match lane {
            PublicationLane::Direct => self.admit_direct_operation()?,
            PublicationLane::Conditional
                if !self.application.has_installed_application_program() =>
            {
                self.admit_direct_operation()?;
            }
            PublicationLane::Conditional => {
                if !self
                    .application
                    .installed_conditionals
                    .contains_operation::<Operation>()
                {
                    return Err(program_required());
                }
                self.admit_output_producer(execution, None)?;
            }
            PublicationLane::OutputProducer(selection) => {
                if !self
                    .application
                    .installed_conditionals
                    .contains_operation::<Operation>()
                {
                    return Err(WorthQueryApplicationCommitOutcome::Denied(
                        WorthQueryApplicationCommitDenial::conditional_operation_not_installed::<
                            Operation,
                        >(),
                    ));
                }
                self.admit_output_producer(execution, *selection)?;
            }
            PublicationLane::ProgramAction(presented) => {
                self = self.admit_program_action(execution, presented)?;
            }
            PublicationLane::RequiredSource(presented)
            | PublicationLane::EditEnvelope { presented, .. } => {
                self.application.require_occurrence_owns_output_source(
                    execution,
                    presented,
                    &self.program,
                )?;
                let support = self
                    .application
                    .program_support
                    .as_ref()
                    .ok_or_else(program_required)?;
                self.program = self
                    .program
                    .retain_original_program(support, presented.revision())
                    .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
            }
        }
        Ok(self)
    }

    fn admit_direct_operation(&self) -> Result<(), WorthQueryApplicationCommitOutcome> {
        match self
            .application
            .direct_operation_commit_denial::<Operation>()
        {
            Some(denial) => Err(WorthQueryApplicationCommitOutcome::Denied(denial)),
            None => Ok(()),
        }
    }

    fn admit_output_producer(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        selected: Option<(
            &worth_query_declaration::facade::application_program::ApplicationProgramIdentity,
            &worth_query_declaration::facade::application_program::ApplicationProgramRevision,
        )>,
    ) -> Result<(), WorthQueryApplicationCommitOutcome> {
        self.application.require_occurrence_program_commit_binding(
            execution,
            &self.program,
            selected,
        )
    }

    fn admit_program_action(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        presented: &WorthQueryPresentedProgram<'_>,
    ) -> Result<Self, WorthQueryApplicationCommitOutcome> {
        let Self {
            application,
            program,
            phase,
        } = self;
        if application
            .installed_conditionals
            .contains_operation::<Operation>()
            || !presented.acts_through_operation(TypeId::of::<Operation>())
        {
            return Err(program_required());
        }
        let support = application
            .program_support
            .as_ref()
            .ok_or_else(program_required)?;
        let occurrence = resolve_occurrence_program(execution, support, &program)
            .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
        if occurrence.rendering() != presented.rendering() {
            return Err(WorthQueryApplicationCommitOutcome::Denied(
                WorthQueryApplicationCommitDenial::program_not_active_on_occurrence(
                    presented.identity(),
                    occurrence.entry().identity(),
                    occurrence.entry().revision(),
                ),
            ));
        }
        let program = program
            .retain_original_program(support, occurrence.entry().revision())
            .map_err(WorthQueryApplicationCommitOutcome::Denied)?;
        Ok(Self {
            application,
            program,
            phase,
        })
    }
}

fn program_required() -> WorthQueryApplicationCommitOutcome {
    WorthQueryApplicationCommitOutcome::Denied(
        WorthQueryApplicationCommitDenial::application_program_required(),
    )
}
