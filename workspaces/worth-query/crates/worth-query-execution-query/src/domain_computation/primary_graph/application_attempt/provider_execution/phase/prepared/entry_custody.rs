//! Exact installed custody before funding and inside one borrowed advancement.
#![deny(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
use super::*;
pub mod carrier;
pub mod governance;

/// The exact program whose installed seal and current authority were readmitted.
/// Entry callers can neither construct nor extract its owned program.
pub struct ReadmittedCommitProgram<'a, Schema, Program> {
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    program: Program,
}

/// Commit work borrows the exact advancement that checked its current authority.
pub struct CurrentCommitProgram<'a, 'phase, 'request, Schema, Program> {
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    program: Program,
    phase: &'phase WorthQueryAdvancementPhase<'request>,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[inline]
    pub fn validate_commit_program<Program: CommitCarrier<Schema>>(
        &self,
        program: Program,
    ) -> Result<ReadmittedCommitProgram<'_, Schema, Program>, Program::Refusal> {
        let (core, tag) = program.admission().reentry_parts();
        if let Err(outcome) = crate::domain_computation::primary_graph::application_attempt::effect_program::installed_reentry::validate_commit_program(
            &self.product_runtime,
            self.authority_identity(),
            &self.installed_operations,
            None,
            core,
            tag,
            &self.installed_schema.binding_identity(),
        ) {
            return Err(program.refuse(outcome));
        }
        Ok(ReadmittedCommitProgram {
            application: self,
            program,
        })
    }

    #[inline]
    pub fn validate_commit_program_in_advancement<
        'a,
        'phase,
        'request,
        Program: CommitCarrier<Schema>,
    >(
        &'a self,
        phase: &'phase WorthQueryAdvancementPhase<'request>,
        program: Program,
    ) -> Result<CurrentCommitProgram<'a, 'phase, 'request, Schema, Program>, Program::Refusal> {
        let (core, tag) = program.admission().reentry_parts();
        if let Err(outcome) = crate::domain_computation::primary_graph::application_attempt::effect_program::installed_reentry::validate_commit_program(
            &self.product_runtime,
            self.authority_identity(),
            &self.installed_operations,
            Some(phase),
            core,
            tag,
            &self.installed_schema.binding_identity(),
        ) {
            return Err(program.refuse(outcome));
        }
        Ok(CurrentCommitProgram {
            application: self,
            program,
            phase,
        })
    }
}

impl<'a, Schema: ApplicationSchema, Program: CommitCarrier<Schema>>
    ReadmittedCommitProgram<'a, Schema, Program>
{
    pub fn request_scope(
        &self,
    ) -> &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope {
        self.program.admission().publication_request()
    }
    pub fn refuse_advancement(
        self,
        cause: worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    ) -> Program::Refusal {
        self.program.refuse(crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryCommitEntryRefusal::from_advancement(cause))
    }
    /// Immutable seal facts are carried; lapse is refreshed after advancement opens.
    pub fn in_advancement<'phase, 'request>(
        self,
        phase: &'phase WorthQueryAdvancementPhase<'request>,
    ) -> Result<CurrentCommitProgram<'a, 'phase, 'request, Schema, Program>, Program::Refusal> {
        let (core, _) = self.program.admission().reentry_parts();
        if let Err(outcome) = crate::domain_computation::primary_graph::application_attempt::effect_program::installed_reentry::validate_commit_lapse_in_advancement(&self.application.product_runtime, phase, core)
        {
            return Err(self.program.refuse(outcome));
        }
        Ok(CurrentCommitProgram {
            application: self.application,
            program: self.program,
            phase,
        })
    }
}
mod commit_plan;
pub use commit_plan::CommitPlan;
pub mod managed_start;
pub mod preparation;
mod progression;
mod publication_guards;
mod publication_lane;
pub(crate) mod specialized;
pub use preparation::prepare_application_commit;

mod court_doors_for_test {
    use super::*;

    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        #[doc(hidden)]
        pub fn validate_commit_program_for_test<
            Refusal,
            Program: CommitCarrier<Schema, Refusal = Refusal>,
        >(
            &self,
            program: Program,
        ) -> Result<ReadmittedCommitProgram<'_, Schema, Program>, Refusal> {
            Self::validate_commit_program::<Program>(self, program)
        }
    }

    impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        #[doc(hidden)]
        pub fn validate_commit_program_in_advancement_for_test<
            'a,
            'phase,
            'request,
            Refusal,
            Program: CommitCarrier<Schema, Refusal = Refusal>,
        >(
            &'a self,
            phase: &'phase WorthQueryAdvancementPhase<'request>,
            program: Program,
        ) -> Result<CurrentCommitProgram<'a, 'phase, 'request, Schema, Program>, Refusal> {
            Self::validate_commit_program_in_advancement::<Program>(self, phase, program)
        }
    }

    impl<
            'a,
            Schema: ApplicationSchema,
            Refusal,
            Program: CommitCarrier<Schema, Refusal = Refusal>,
        > ReadmittedCommitProgram<'a, Schema, Program>
    {
        #[doc(hidden)]
        pub fn in_advancement_for_test<'phase, 'request>(
            self,
            phase: &'phase WorthQueryAdvancementPhase<'request>,
        ) -> Result<CurrentCommitProgram<'a, 'phase, 'request, Schema, Program>, Refusal> {
            Self::in_advancement(self, phase)
        }
    }
}

pub use carrier::CommitCarrier;
