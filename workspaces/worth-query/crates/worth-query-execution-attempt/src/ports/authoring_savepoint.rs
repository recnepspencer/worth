//! Internal writer loan over the attempt and its Native transaction.
pub use crate::domain_computation::primary_graph::application_attempt::effect_program::savepoint::{
    SavepointTransaction, WorthQueryAuthoringSavepoint, WorthQuerySavepointDenial,
};
use crate::domain_computation::primary_graph::application_attempt::effect_program::{
    WorthQueryApplicationEffectEntity, WorthQueryApplicationEffectProgramBuilder,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::ColumnIdentity;
use worth_relational::facade::identity::PartitionId;

pub trait AuthoringSavepointInternalPort<S, O, I, Scope> {
    fn borrow_savepoint(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        issue_partition: &dyn Fn() -> Option<PartitionId>,
    ) -> Result<WorthQueryAuthoringSavepoint<'_, S, O, I, Scope>, WorthQuerySavepointDenial>;

    fn observe_savepoint_field<Entity>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        target: &WorthQueryApplicationEffectEntity<S, Entity>,
        field: ColumnIdentity,
    ) -> Result<Option<AspectValue>, WorthQuerySavepointDenial>;
}

impl<S, O, I, Scope> AuthoringSavepointInternalPort<S, O, I, Scope>
    for WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope>
{
    fn borrow_savepoint(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        issue_partition: &dyn Fn() -> Option<PartitionId>,
    ) -> Result<WorthQueryAuthoringSavepoint<'_, S, O, I, Scope>, WorthQuerySavepointDenial> {
        self.begin_authoring_savepoint(execution, issue_partition)
    }

    fn observe_savepoint_field<Entity>(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        target: &WorthQueryApplicationEffectEntity<S, Entity>,
        field: ColumnIdentity,
    ) -> Result<Option<AspectValue>, WorthQuerySavepointDenial> {
        self.observe_authoring_field(execution, target, field)
    }
}
