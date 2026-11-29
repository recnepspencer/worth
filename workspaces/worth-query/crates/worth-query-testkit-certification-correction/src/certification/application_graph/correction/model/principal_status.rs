//! Ordinary principal revocation supplies the fresh-authority correction court.
use super::{
    authentication::{operator_identity, reviewer_identity},
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*, authentication::*},
    primary_graph::*,
    *,
};

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct DisablePrincipal {
    pub identity: u64,
}
worth_query_structured_value_binding!(pub InputBinding for DisablePrincipal { identity: "numeric-correction.disable-principal.input.v1" });
worth_query_operation!(pub Disable for NumericSchema, input InputBinding;
    writes [MappingStatusField]
);

pub fn identity(input: &DisablePrincipal) -> WorthQueryExternalPrincipalIdentity {
    if input.identity == 1 {
        operator_identity()
    } else {
        reviewer_identity()
    }
}
worth_query_mutation_binding!(
    pub Binding for DisablePrincipal, schema NumericSchema,
    identity "numeric-correction.disable-principal.binding.v1", input InputBinding,
    operation Disable, result ResultBinding,
    idempotency String, identity "numeric-correction.disable-principal.key.v1",
    decision WorthQueryInvariantMutationTarget<NumericSchema, ExternalMapping>, denial DenialBinding,
    handler identity "numeric-correction.disable-principal.handler.v1", outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ExternalIdentityField,
    field select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(NumericModel, ExternalMapping, ExternalIdentity, "ExternalIdentityField"), value identity,
);
pub struct Handler;
impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &DisablePrincipal,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, ExternalMapping>,
        HandlerFailure<MissingValue>,
    > {
        let mapping = match reader.resolve_entity(
            select_field::<_, _, _, <ExternalIdentityField as RecordSelection>::Value, _, _>(
                NumericModel,
                ExternalMapping,
                ExternalIdentity,
                "ExternalIdentityField",
            ),
            identity(input),
        ) {
            Ok(mapping) => mapping,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.field(
            &mapping,
            select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                NumericModel,
                ExternalMapping,
                ExternalIdentity,
                "MappingStatusField",
            ),
        ) {
            Ok(Some(WorthQueryPrincipalMappingStatus::Enabled)) => {}
            Ok(_) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.mutation_target(&mapping) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &DisablePrincipal,
        target: WorthQueryInvariantMutationTarget<NumericSchema, ExternalMapping>,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        match writer.write_field(
            &target,
            select_field::<_, _, _, <MappingStatusField as RecordSelection>::Value, _, _>(
                NumericModel,
                ExternalMapping,
                ExternalIdentity,
                "MappingStatusField",
            ),
            WorthQueryPrincipalMappingStatus::Disabled,
        ) {
            Ok(()) => Ok(Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
