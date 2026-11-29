//! Root publication keeps its Native output while its successor input changes.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use worth_query_decl::facade::application_operation::*;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{
    worth_query_operation, worth_query_operation_reads, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::HandlerExecutionDenial;

#[derive(Clone, serde::Serialize)]
pub(super) struct Input {
    pub(super) scope_key: String,
    pub(super) entries: String,
}
worth_query_structured_value_binding!(pub(super) InputBinding for Input { identity: "courtroom-equal-dependent-input" });
worth_query_operation!(pub(super) PublishDependent for Schema: TopologySchemaBinding, input InputBinding;
    writes [Length]
);
worth_query_operation_reads!(PublishDependent =>[Body]);

pub(super) struct Binding;
impl ApplicationMutationBinding<Schema> for Binding {
    type Input = Input;
    type InputBinding = InputBinding;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarMutationResultBinding;
    type IdempotencyKey = u64;
    type Operation = PublishDependent;
    type Decision = PositiveLength;
    type Denial = PlanarMutationDenial;
    type DenialBinding = PlanarMutationDenialBinding;
    type Output = PlanarOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<counted_source::CountedQuery>;
    const IDENTITY: &'static str = "courtroom-equal-dependent-publication";
    const HANDLER_IDENTITY: &'static str = "courtroom-equal-dependent-handler";
    const IDEMPOTENCY_IDENTITY: &'static str = "courtroom-equal-dependent-command";

    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}
impl ApplicationMutationIntent<Schema> for Input {
    type Binding = Binding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> PlanarMutationScope {
        PlanarMutationScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.scope_key.clone(),
        )
    }
}

static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(super) fn take_calls() -> usize {
    CALLS.swap(0, std::sync::atomic::Ordering::SeqCst)
}
// Handler entry includes a native requested-output stop. Keep completed indexed
// selections separately so that such a stop cannot masquerade as a decision.
static INDEXED_SELECTIONS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
pub(super) fn take_indexed_selections() -> Vec<usize> {
    std::mem::take(
        &mut *INDEXED_SELECTIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}
pub(super) struct Handler {
    pub(super) witnesses: usize,
    pub(super) indexed_selection: bool,
}
impl OperationHandler<Schema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<PositiveLength, HandlerFailure<PlanarMutationDenial>> {
        CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let value = (|| {
            let own = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;

            let _ = reader.field(
                &own,
                select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                    TopologyRecords,
                    Body,
                    Geometry,
                    "Length",
                ),
            )?;
            let entity = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                OUTPUT.to_owned(),
            )?;
            let output = match reader.current_output::<Family, Body>(&entity)? {
                worth_query_host::facade::primary_graph::WorthQueryCurrentOutputSelection::Unique(output) => output,
                _ => return Ok(None),
            };
            if self.indexed_selection {
                let matches = reader.select_entities(
                    select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "PositionY",
                    ),
                    length(10),
                    8,
                )?;
                INDEXED_SELECTIONS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(matches.len());
                return Ok(Some(length(matches.len() as u64)));
            }
            if self.witnesses == 0 {
                return reader.field(
                    &output,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                );
            }
            if self.witnesses == 2 {
                let second = reader.resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    "anchor-c".to_owned(),
                )?;
                match reader.current_output::<Family, Body>(&second)? {
                    worth_query_host::facade::primary_graph::WorthQueryCurrentOutputSelection::Unique(_) => {},
                    _ => return Ok(None),
                }
            }
            Ok(Some(length(1)))
        })();
        match value {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(HandlerFailure::Domain(
                PlanarMutationDenial::MissingCoordinate,
            )),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &Input,
        value: PositiveLength,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            let entity = writer
                .resolve_entity(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    input.scope_key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .preserve_output::<PlanarAnchorOutput<Schema>>(&entity)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &entity,
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        TopologyRecords,
                        Body,
                        Geometry,
                        "Length",
                    ),
                    value,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
}
pub(super) fn declare(
    builder: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = PublishDependent::reference();
    crate::operation_authorization::require_body_editor(builder, operation)
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 4096)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )
        .application_mutation_binding::<Binding>()
}
