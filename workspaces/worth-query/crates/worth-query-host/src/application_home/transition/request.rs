//! A predecessor recipe and author remain concrete request configuration.
use super::super::request::*;
use worth_query_declaration::facade::{application_program::*, application_schema::*};
use worth_query_execution::facade::application_contribution::WorthQueryApplicationContributionTuple;

pub struct NoHomeProgramTransition;
pub(super) struct TransitionAuthor<A> {
    pub(super) plan: A,
    pub(super) principal_registry:
        Option<worth_query_execution::facade::application_installation::PrincipalRegistryMigration>,
}

pub struct WorthQueryHomeProgramTransition<'a, Before, Program, Author>
where
    Before: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Before>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Before>,
{
    pub(super) predecessor: WorthQueryApplicationHomeRequest<'a, Before, Program>,
    pub(super) author: Author,
    pub(super) resources: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
    pub(super) workflow_dispositions:
        Option<worth_query_execution::facade::primary_graph::WorthQueryWorkflowDispositions>,
    pub(super) principal_registry:
        Option<worth_query_execution::facade::application_installation::PrincipalRegistryMigration>,
}
impl<'a, Schema, Program> WorthQueryApplicationHomeRequest<'a, Schema, Program>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    /// Supply the exact predecessor declaration and a pure complete-plan author.
    /// Fresh and already-current Homes never invoke this author or A's seed.
    pub fn with_program_transition<Before, BeforeProgram, Author>(
        self,
        predecessor: WorthQueryApplicationHomeRequest<'a, Before, BeforeProgram>,
        resources: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
        author: Author,
    ) -> WorthQueryApplicationHomeRequest<
        'a,
        Schema,
        Program,
        WorthQueryHomeProgramTransition<'a, Before, BeforeProgram, Author>,
    >
    where
        Before: ApplicationSchemaComposition,
        BeforeProgram: ApplicationProgramDefinition<Before>,
        BeforeProgram::Contributions: WorthQueryApplicationContributionTuple<Before>,
        Author: FnOnce(
            &worth_query_execution::facade::application_home_integration::WorthQueryHomeProgramTransitionReadSource<'_, '_>,
            &worth_query_execution::facade::application_home_integration::WorthQueryHomeProgramTransitionTarget<'_>,
        ) -> Result<super::plan::WorthQueryHomeProgramTransitionPlan, worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial>,
{
        WorthQueryApplicationHomeRequest {
            transition: WorthQueryHomeProgramTransition {
                predecessor,
                author,
                resources,
                workflow_dispositions: None,
                principal_registry: None,
            },
            location: self.location,
            program: self.program,
            roster: self.roster,
            declaration: self.declaration,
            configuration: self.configuration,
            build: self.build,
            limits: self.limits,
            checkpoint_limits: self.checkpoint_limits,
            commit_durability: self.commit_durability,
            storage_budget: self.storage_budget,
            wal_group_commit_policy: self.wal_group_commit_policy,
            opening_control: self.opening_control,
            authorization_time_source: self.authorization_time_source,
            branch_authorization: self.branch_authorization,
            fork_authorization: self.fork_authorization,
            external_effect_transport: self.external_effect_transport,
            kms_provider: self.kms_provider,
            initial_state: self.initial_state,
            global_initial_state: self.global_initial_state,
        }
    }
}

impl<'a, A, AP, B, BP, Author>
    WorthQueryApplicationHomeRequest<'a, B, BP, WorthQueryHomeProgramTransition<'a, A, AP, Author>>
where
    A: ApplicationSchemaComposition,
    AP: ApplicationProgramDefinition<A>,
    AP::Contributions: WorthQueryApplicationContributionTuple<A>,
    B: ApplicationSchemaComposition,
    BP: ApplicationProgramDefinition<B>,
    BP::Contributions: WorthQueryApplicationContributionTuple<B>,
{
    /// Lift the predecessor's registry during the recorded Directory Home transition.
    pub fn with_principal_registry_migration(
        mut self,
        migration: worth_query_execution::facade::application_installation::PrincipalRegistryMigration,
    ) -> Self {
        self.transition.principal_registry = Some(migration);
        self
    }

    /// Choose workflow dispositions for the private fresh transition inventory.
    /// These choices grant no principal authority and bypass no Home family gate.
    pub fn with_workflow_dispositions(
        mut self,
        choices: worth_query_execution::facade::primary_graph::WorthQueryWorkflowDispositions,
    ) -> Self {
        self.transition.workflow_dispositions = Some(choices);
        self
    }
}
