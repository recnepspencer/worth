//! Semantic source count and one-field output; source editing is separate.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_operation::*, worth_query_mutation_binding, worth_query_operation,
    worth_query_operation_reads, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};

pub(super) static OPERATIONS: AtomicUsize = AtomicUsize::new(0);
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Input {
    pub scope_key: String,
    pub count: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Edit {
    pub scope_key: String,
    pub count: u64,
}
worth_query_structured_value_binding!(pub InputValue for Input {identity:"quote-count.operation-input"});
worth_query_structured_value_binding!(pub EditValue for Edit {identity:"quote-count.edit-input"});
worth_query_operation!(pub Produce for Schema: TopologySchemaBinding, input InputValue;
    writes [CountedTotal]
);
worth_query_operation_reads!(Produce =>[Body]);

worth_query_operation!(pub EditCount for Schema: TopologySchemaBinding, input EditValue;
    writes [RequestedRows]
);
worth_query_operation_reads!(EditCount =>[Body]);

worth_query_mutation_binding! {
    pub ProduceBinding for Input, schema generic S:TopologySchemaBinding,
    identity "quote-count.produce-binding", input InputValue,operation Produce,
    result PlanarMutationResultBinding,idempotency u64,identity "quote-count.produce-command",
    decision WorthQueryInvariantMutationTarget<S,Body>,denial PlanarMutationDenialBinding,
    handler identity "quote-count.handler",outputs PlanarOutputs,
    source ApplicationQueryMutationSource<Query>,
    principal binding ConsumerPrincipalBinding::reference(),binding_type ConsumerPrincipalBinding,
        mapping ExternalPrincipalMapping,principal_entity Principal,principal_identity u64,
        identity_binding U64ApplicationValueBinding,
    scope BodyKey,
    field select_field::<_, _, _, String, _, _>(QuoteRecords, Body, crate::checkpoint_recovery::resource_quote::records::PlanarPosition, "BodyKey"),value_field scope_key,
}
worth_query_mutation_binding! {
    pub EditBinding for Edit,schema generic S:TopologySchemaBinding,
    identity "quote-count.edit-binding",input EditValue,operation EditCount,
    result PlanarMutationResultBinding,idempotency u64,identity "quote-count.edit-command",
    decision WorthQueryInvariantMutationTarget<S,Body>,denial PlanarMutationDenialBinding,
    handler identity "quote-count.edit-handler",outputs NoApplicationMutationOutputs,
    source NoApplicationMutationSource,
    principal binding ConsumerPrincipalBinding::reference(),binding_type ConsumerPrincipalBinding,
        mapping ExternalPrincipalMapping,principal_entity Principal,principal_identity u64,
        identity_binding U64ApplicationValueBinding,
    scope BodyKey,
    field select_field::<_, _, _, String, _, _>(QuoteRecords, Body, crate::checkpoint_recovery::resource_quote::records::PlanarPosition, "BodyKey"),value_field scope_key,
}
pub(super) fn declare<S: TopologySchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<S>,
) -> ApplicationSchemaDeclarationBuilder<S> {
    let p = Produce::reference::<S>();
    let e = EditCount::reference::<S>();
    use crate::checkpoint_recovery::support::scope_authorization::{
        declare_scope_editor, scope_editor,
    };
    let scope = Body::reference::<S>();
    let ability = scope_editor(scope);
    declare_scope_editor(schema, scope, Body::owner::<S>())
        .operation_requires_ability(p, ability)
        .operation_requires_ability(e, ability)
        .operation(p.definition().no_external_effect().no_aftermath().finish())
        .operation_read_entity(p, Body::reference())
        .operation_read_field(
            p,
            select_field::<_, _, _, String, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::PlanarPosition,
                "BodyKey",
            ),
        )
        .operation_read_field(
            p,
            select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                "RequestedRows",
            ),
        )
        .operation_read_field(
            p,
            select_field::<_, _, _, <CountedTotal as RecordSelection>::Value, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::QuoteOutputFacts,
                "CountedTotal",
            ),
        )
        .operation_write(
            p,
            select_field::<_, _, _, <CountedTotal as RecordSelection>::Value, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::QuoteOutputFacts,
                "CountedTotal",
            ),
        )
        .application_mutation_binding::<ProduceBinding<S>>()
        .operation(e.definition().no_external_effect().no_aftermath().finish())
        .operation_read_entity(e, Body::reference())
        .operation_read_field(
            e,
            select_field::<_, _, _, String, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::PlanarPosition,
                "BodyKey",
            ),
        )
        .operation_read_field(
            e,
            select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                "RequestedRows",
            ),
        )
        .operation_write(
            e,
            select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                QuoteRecords,
                Body,
                crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                "RequestedRows",
            ),
        )
        .application_mutation_binding::<EditBinding<S>>()
}
pub struct Handler;
impl<S: TopologySchemaBinding> OperationHandler<S, ProduceBinding<S>> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, S, ProduceBinding<S>>,
    ) -> Result<WorthQueryInvariantMutationTarget<S, Body>, HandlerFailure<PlanarMutationDenial>>
    {
        OPERATIONS.fetch_add(1, Ordering::SeqCst);
        let result = (|| {
            let entity = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    QuoteRecords,
                    Body,
                    crate::checkpoint_recovery::resource_quote::records::PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            reader.field(
                &entity,
                select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                    QuoteRecords,
                    Body,
                    crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                    "RequestedRows",
                ),
            )?;
            reader.field(
                &entity,
                select_field::<_, _, _, <CountedTotal as RecordSelection>::Value, _, _>(
                    QuoteRecords,
                    Body,
                    crate::checkpoint_recovery::resource_quote::records::QuoteOutputFacts,
                    "CountedTotal",
                ),
            )?;
            reader.mutation_target(&entity)
        })();
        match result {
            Ok(target) => Ok(target),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }

    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<S, Body>,
        writer: &mut CandidateWriter<'_, S, ProduceBinding<S>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            let entity = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            let total = input.count;
            writer
                .write_field(
                    &entity,
                    select_field::<_, _, _, <CountedTotal as RecordSelection>::Value, _, _>(
                        QuoteRecords,
                        Body,
                        crate::checkpoint_recovery::resource_quote::records::QuoteOutputFacts,
                        "CountedTotal",
                    ),
                    total.into(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<PlanarAnchorOutput<S>>(&entity)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            })
        })();
        match result {
            Ok(v) => Ok(v),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }
}
impl<S: TopologySchemaBinding> OperationHandler<S, EditBinding<S>> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, S, EditBinding<S>>,
    ) -> Result<WorthQueryInvariantMutationTarget<S, Body>, HandlerFailure<PlanarMutationDenial>>
    {
        let result = (|| {
            let entity = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    QuoteRecords,
                    Body,
                    crate::checkpoint_recovery::resource_quote::records::PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            reader.field(
                &entity,
                select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                    QuoteRecords,
                    Body,
                    crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                    "RequestedRows",
                ),
            )?;
            reader.mutation_target(&entity)
        })();
        match result {
            Ok(v) => Ok(v),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }

    fn build_candidate(
        &self,
        input: &Edit,
        target: WorthQueryInvariantMutationTarget<S, Body>,
        writer: &mut CandidateWriter<'_, S, EditBinding<S>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            let entity = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &entity,
                    select_field::<_, _, _, <RequestedRows as RecordSelection>::Value, _, _>(
                        QuoteRecords,
                        Body,
                        crate::checkpoint_recovery::resource_quote::records::QuoteSourceFacts,
                        "RequestedRows",
                    ),
                    input.count.into(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            })
        })();
        match result {
            Ok(v) => Ok(v),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }
}
