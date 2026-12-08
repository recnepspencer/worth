use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationScopeBinding, WorthQueryApplicationOutputAction,
    WorthQueryApplicationOutputRole, WorthQueryApplicationOutputRoleFamily, WorthQueryCreateOutput,
    WorthQueryPreserveOutput, WorthQueryRetireOutput,
};
use worth_query_execution_attempt::facade::ports::EffectProgramBuilderAuthoringInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::{ApplicationRelationRef, OperationReads, OperationUnlinks};

use super::super::application_attempt::OutputRoleUse;
use super::super::{
    WorthQueryApplicationEffectEntity, WorthQueryApplicationEffectProgramBuilder,
    WorthQueryInvariantMutationTarget,
};
use super::invariant::HandlerInterruption;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

mod aspect_removal;
mod blobs;
mod content;
mod naming_scope;
mod operation_body;
mod persistent_names;
mod relation_initialization;
mod savepoint;
mod secrets;
pub use savepoint::WorthQuerySavepointDenial;
mod verbs;

pub use naming_scope::NamingScope;

/// Borrow of the effect builder for one exact binding.
pub struct CandidateWriter<'borrow, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    pub(crate) candidate: &'borrow mut WorthQueryApplicationEffectProgramBuilder<
        Schema,
        Binding::Operation,
        Binding::Input,
        <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
    >,
    pub(crate) execution: worth_execution::ExecutionRequest<'borrow, 'borrow>,
    issue_savepoint_partition: Option<&'borrow dyn Fn() -> Option<worth_relational::facade::identity::PartitionId>>,
    pub(crate) value_bindings: &'borrow worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    secret_custody: Option<(worth_foundational::facade::HomeIdentity, &'borrow std::sync::Arc<dyn worth_foundational::facade::KeyManagementProvider>)>,
}

impl<'borrow, Schema, Binding> CandidateWriter<'borrow, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    pub(crate) fn new(
        candidate: &'borrow mut WorthQueryApplicationEffectProgramBuilder<
            Schema,
            Binding::Operation,
            Binding::Input,
            <Binding::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
        >,
        execution: worth_execution::ExecutionRequest<'borrow, 'borrow>,
        issue_savepoint_partition: Option<
            &'borrow dyn Fn() -> Option<worth_relational::facade::identity::PartitionId>,
        >,
        value_bindings: &'borrow worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        secret_custody: Option<(
            worth_foundational::facade::HomeIdentity,
            &'borrow std::sync::Arc<dyn worth_foundational::facade::KeyManagementProvider>,
        )>,
    ) -> Self {
        Self {
            candidate,
            execution,
            issue_savepoint_partition,
            value_bindings,
            secret_custody,
        }
    }

    pub fn checkpoint(&self) -> Result<(), HandlerInterruption> {
        self.candidate
            .handler_checkpoint()
            .map_err(HandlerInterruption::from)
    }

    /// Resolves an existing effect target only from the completed decision read set.
    pub fn resolve_entity<Entity, Aspect, Field, Value>(
        &self,
        field: Field,
        value: Value,
    ) -> Result<WorthQueryApplicationEffectEntity<Schema, Entity>, WorthQueryApplicationAttemptDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
    {
        self.candidate.resolve_observed_entity(field, value)
    }

    /// Recover an effect target admitted from this attempt's completed typed
    /// decision read set without requiring a duplicate scalar identity field.
    pub fn projected_entity<Entity>(
        &self,
        target: &WorthQueryInvariantMutationTarget<Schema, Entity>,
    ) -> Result<WorthQueryApplicationEffectEntity<Schema, Entity>, WorthQueryApplicationAttemptDenial>
    {
        self.candidate.projected_entity(target)
    }

    /// Removes the observed edge set between two targets using this attempt's
    /// completed decision facts. No runtime read occurs during authoring.
    pub fn unlink<Relation, From, To>(
        &mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        from: &WorthQueryApplicationEffectEntity<Schema, From>,
        to: &WorthQueryApplicationEffectEntity<Schema, To>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Relation: OperationReads<Binding::Operation> + OperationUnlinks<Binding::Operation>,
    {
        self.candidate.unlink_observed(relation, from, to)
    }

    /// Bind `target` under the fixed role `Role` of this binding's output
    /// contract, keeping it. A role the contract does not declare with this
    /// entity, posture and cardinality fails to compile.
    pub fn preserve_output<Role>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Role::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Role: WorthQueryApplicationOutputRole<
            Schema = Schema,
            Contract = Binding::Output,
            Action = WorthQueryPreserveOutput,
        >,
    {
        self.candidate
            .bind_output(OutputRoleUse::fixed::<Role>(), target)
    }

    /// Bind the created `target` under the fixed role `Role`.
    pub fn create_output<Role>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Role::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Role: WorthQueryApplicationOutputRole<
            Schema = Schema,
            Contract = Binding::Output,
            Action = WorthQueryCreateOutput,
        >,
    {
        self.candidate
            .bind_output(OutputRoleUse::fixed::<Role>(), target)
    }

    /// Bind the retired `target` under the fixed role `Role`.
    pub fn retire_output<Role>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Role::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Role: WorthQueryApplicationOutputRole<
            Schema = Schema,
            Contract = Binding::Output,
            Action = WorthQueryRetireOutput,
        >,
    {
        self.candidate
            .bind_output(OutputRoleUse::fixed::<Role>(), target)
    }

    /// Bind the kept `target` as the member of `Family` named by `suffix`. A
    /// family the contract does not declare, or one whose postures exclude
    /// preserve, fails to compile.
    pub fn preserve_member<Family>(
        &mut self,
        suffix: &str,
        target: &WorthQueryApplicationEffectEntity<Schema, Family::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Family: WorthQueryApplicationOutputRoleFamily<Schema = Schema, Contract = Binding::Output>,
    {
        self.bind_member::<Family, WorthQueryPreserveOutput>(suffix, target)
    }

    /// Bind the created `target` as the member of `Family` named by `suffix`.
    pub fn create_member<Family>(
        &mut self,
        suffix: &str,
        target: &WorthQueryApplicationEffectEntity<Schema, Family::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Family: WorthQueryApplicationOutputRoleFamily<Schema = Schema, Contract = Binding::Output>,
    {
        self.bind_member::<Family, WorthQueryCreateOutput>(suffix, target)
    }

    /// Bind the retired `target` as the member of `Family` named by `suffix`.
    pub fn retire_member<Family>(
        &mut self,
        suffix: &str,
        target: &WorthQueryApplicationEffectEntity<Schema, Family::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Family: WorthQueryApplicationOutputRoleFamily<Schema = Schema, Contract = Binding::Output>,
    {
        self.bind_member::<Family, WorthQueryRetireOutput>(suffix, target)
    }

    #[inline(always)]
    fn bind_member<Family, Action>(
        &mut self,
        suffix: &str,
        target: &WorthQueryApplicationEffectEntity<Schema, Family::Entity>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>
    where
        Family: WorthQueryApplicationOutputRoleFamily<Schema = Schema, Contract = Binding::Output>,
        Action: WorthQueryApplicationOutputAction,
    {
        let role = OutputRoleUse::member::<Family, Action>(suffix)
            .map_err(|_| invalid_member(Family::PREFIX, suffix))?;
        self.candidate.bind_output(role, target)
    }
}

fn invalid_member(prefix: &str, suffix: &str) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::InvalidOutputRole,
        format!("{prefix}{suffix}"),
    )
}
