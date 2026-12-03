use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Control {
    pub key: String,
    pub width: u64,
}
worth_query_structured_value_binding!(pub Input for Control { identity: "succession.control.input" });
worth_query_operation!(pub ControlSource for Schema, input Input; access { read_entities: [Node]; read_fields: [super::schema::storage_model::select_key(), super::schema::storage_model::select_width()]; writes: [super::schema::storage_model::select_width()]; });
impl ApplicationOperationAuthorization<Schema> for ControlSource {
    type Mode = PrincipalOnly;
}
pub fn scope(input: &Control) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(pub Binding for Control, schema Schema,
 identity "succession.control", input Input, operation ControlSource, result ResultBinding,
 idempotency u64, identity "succession.control.command", decision Target, denial DenialBinding,
 handler identity "succession.control.handler", outputs Outputs,
 principal PrincipalBinding, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
 scope Key, field super::schema::storage_model::select_key(), value scope,
);
pub struct Outputs;
impl ApplicationMutationOutputContract<Schema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[];
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Control,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Target, HandlerFailure<Denial>> {
        let result = (|| {
            let node = reader.resolve_entity(
                super::schema::storage_model::select_key(),
                input.key.clone(),
            )?;
            reader.field(&node, super::schema::storage_model::select_width())?;
            reader.mutation_target(&node)
        })();
        match result {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &Control,
        target: Target,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        let result = (|| {
            let node = writer.projected_entity(&target)?;
            writer.write_field(
                &node,
                super::schema::storage_model::select_width(),
                input.width,
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
}

impl worth_query_declaration::facade::application_schema::OperationWrites<ControlSource> for Width {}
