//! One operation and canonical input, selected by two exact native lifecycle bindings.
use super::*;
use members::{
    DemandKey, MemberKind, MemberNumber, PopulationMember, Quantity, QuantityKey, QuantitySnapshot,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub(super) struct Input {
    pub scope_key: String,
}
worth_query_structured_value_binding!(pub(super) InputBinding for Input {identity:"availability-publication-input.v1"});
worth_query_operation!(pub(super) PublishQuantity for Schema: TopologySchemaBinding, input InputBinding;
    writes [QuantitySnapshot]
);
worth_query_operation_reads!(PublishQuantity =>[Body,PopulationMember,Quantity]);

worth_query_operation_creates!(PublishQuantity => [Quantity]);
macro_rules! binding {
    ($binding:ident,$outputs:ident,$role:ident,$action:ty,$id:literal) => {
        pub(super) struct $binding;
        pub(super) struct $outputs;
        pub(super) struct $role;
        impl WorthQueryApplicationOutputRole for $role {
            type Schema = Schema;
            type Contract = $outputs;
            type Entity = Quantity;
            type Action = $action;
            type Cardinality = WorthQueryExactlyOneOutput;
            const NAME: &'static str = "quantity";
        }
        impl ApplicationMutationOutputContract<Schema> for $outputs {
            const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
                &[<$role as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
        }
        impl ApplicationMutationBinding<Schema> for $binding {
            type Input = Input;
            type InputBinding = InputBinding;
            type Operation = PublishQuantity;
            type Decision = Snapshot;
            type Output = $outputs;
            type Result = PlanarAdjustmentResult;
            type ResultBinding = PlanarMutationResultBinding;
            type IdempotencyKey = u64;
            type Denial = PlanarMutationDenial;
            type DenialBinding = PlanarMutationDenialBinding;
            type ScopeBinding = PlanarMutationScope;
            type PrincipalBinding = ConsumerPrincipalBinding;
            type Mapping = ExternalPrincipalMapping;
            type Principal = Principal;
            type PrincipalIdentity = u64;
            type PrincipalIdentityBinding = U64ApplicationValueBinding;
            type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;
            const IDENTITY: &'static str = concat!("availability-", $id);
            const HANDLER_IDENTITY: &'static str = concat!("availability-handler-", $id);
            const IDEMPOTENCY_IDENTITY: &'static str = concat!("availability-command-", $id);

            fn scope_field() -> BodyKey {
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                )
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
            fn expected_source_parameters(
                input: &Input,
            ) -> Result<
                Option<ApplicationQueryParameterSet<PlanarQuery>>,
                ApplicationValueEncodeDenial,
            > {
                Ok(Some(
                    <PlanarRead as ApplicationQueryIntent<Schema>>::parameters(&PlanarRead {
                        body_key: input.scope_key.clone(),
                    }),
                ))
            }
        }
        impl ApplicationMutationInputScope<Schema, $binding> for Input {
            fn scope_for_binding(&self) -> PlanarMutationScope {
                PlanarMutationScope::new(
                    select_field::<_, _, _, String, _, _>(
                        TopologyRecords,
                        Body,
                        PlanarPosition,
                        "BodyKey",
                    ),
                    self.scope_key.clone(),
                )
            }
        }
    };
}
binding!(
    Initial,
    InitialOutputs,
    Created,
    WorthQueryCreateOutput,
    "initial-v1"
);
binding!(
    Preserve,
    PreserveOutputs,
    Preserved,
    WorthQueryPreserveOutput,
    "preserve-v1"
);
pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let op = PublishQuantity::reference::<Schema>();
    crate::operation_authorization::require_body_editor(schema, op)
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        // The reader funds the complete governed source Query preparation,
        // not just native field visits (native7 required 81,768 work already).
        .operation_projection_work_budget(op, 1_000_000)
        .operation_read_entity(op, Body::reference())
        .operation_read_entity(op, Quantity::reference())
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                Geometry,
                "Length",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, u64, _, _>(
                TopologyRecords,
                Body,
                crate::checkpoint_recovery::output_availability::members::PopulationFacts,
                "MemberNumber",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                TopologyRecords,
                Body,
                crate::checkpoint_recovery::output_availability::members::PopulationFacts,
                "DemandKey",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, <MemberKind as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                crate::checkpoint_recovery::output_availability::members::PopulationFacts,
                "MemberKind",
            ),
        )
        .operation_read_relation(op, PopulationMember::reference())
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantityKey",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, <QuantitySnapshot as RecordSelection>::Value, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantitySnapshot",
            ),
        )
        .operation_create(op, Quantity::reference())
        .operation_write(
            op,
            select_field::<_, _, _, String, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantityKey",
            ),
        )
        .operation_write(
            op,
            select_field::<_, _, _, <QuantitySnapshot as RecordSelection>::Value, _, _>(
                crate::checkpoint_recovery::output_availability::members::AvailabilityRecords,
                crate::checkpoint_recovery::output_availability::members::Quantity,
                crate::checkpoint_recovery::output_availability::members::QuantityFacts,
                "QuantitySnapshot",
            ),
        )
        .application_mutation_binding::<Initial>()
        .application_mutation_binding::<Preserve>()
}
