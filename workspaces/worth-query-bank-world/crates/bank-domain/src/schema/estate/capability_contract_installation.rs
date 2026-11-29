use crate::schema::{
    CapabilityGrant, CapabilityGrantRecord, EstateCase, EstateCaseRecord, EstateRecords,
};
use std::num::NonZeroU64;
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
use worth_query_decl::facade::{
    application_capability::{
        ApplicationCapabilityCardinalityDimension, ApplicationCapabilityConstraintDefinition,
        ApplicationCapabilityContractBuilder, ApplicationCapabilityCurrentnessDefinition,
        ApplicationCapabilityDelegationActivationDefinition,
        ApplicationCapabilityDelegationDefinition, ApplicationCapabilityFieldBinding,
        ApplicationCapabilityFieldDimension, ApplicationCapabilityMagnitudeDimension,
        ApplicationCapabilityRelationBinding, ApplicationCapabilityRelationDimension,
        ApplicationCapabilityRevocationDefinition, ApplicationCapabilityTargetDefinition,
        ApplicationCapabilityValidityDefinition, ApplicationCapabilityValidityTimeline,
        ApplicationCapabilityValueBinding, ApplicationCapabilityWorkflowDefinition,
    },
    application_schema::{
        ApplicationInboundOccurrenceBinding, ApplicationInboundOccurrenceLimits,
        ApplicationInboundOccurrenceProtocol, ApplicationOperationDefinition,
        ApplicationOperationRef, ApplicationSchemaDeclarationBuilder, OperationEmits,
        WorthQueryExternalEffectCorrelationFamily,
    },
};

use super::*;
use crate::{
    estate::{
        declared_aftermath_for, CapabilityGrantStatus, EstateAction, EstateCapabilityOperation,
        EstateCapabilityPurpose, ESTATE_DEATH_NOTICE_RAIL,
    },
    schema::BankSchema,
};

macro_rules! relation_dimension {
    (account_relation) => {
        ApplicationCapabilityRelationDimension::bound(CapabilityAccount::reference())
    };
    (no_relation) => {
        ApplicationCapabilityRelationDimension::not_applicable()
    };
}

macro_rules! field_dimension {
    (field) => {
        ApplicationCapabilityFieldDimension::bound(select_field::<
            _,
            _,
            _,
            <CapabilityDisclosureField as RecordSelection>::Value,
            _,
            _,
        >(
            EstateRecords,
            CapabilityGrant,
            CapabilityGrantRecord,
            "CapabilityDisclosureField",
        ))
        .unwrap()
    };
    (no_field) => {
        ApplicationCapabilityFieldDimension::not_applicable()
    };
}

macro_rules! magnitude_dimension {
    (magnitude) => {
        ApplicationCapabilityMagnitudeDimension::bound(select_field::<
            _,
            _,
            _,
            <CapabilityAmountCeilingField as RecordSelection>::Value,
            _,
            _,
        >(
            EstateRecords,
            CapabilityGrant,
            CapabilityGrantRecord,
            "CapabilityAmountCeilingField",
        ))
        .expect("owned record selection is valid")
    };
    (no_magnitude) => {
        ApplicationCapabilityMagnitudeDimension::not_applicable()
    };
}

macro_rules! install_contract {
    (
        $schema:expr,
        $capability:ident,
        $operation:ident,
        $action:expr,
        $purpose:expr,
        $relation:ident,
        $field:ident,
        $magnitude:ident
    ) => {{
        let contract = ApplicationCapabilityContractBuilder::new(
            $capability::reference(),
            $operation::reference(),
            CapabilityGrant::reference(),
        )
        .target(target(
            $action,
            $purpose,
            relation_dimension!($relation),
            field_dimension!($field),
        ))
        .constraints(constraints(magnitude_dimension!($magnitude)))
        .delegation(delegation())
        .composition(super::capability_composition::composition(
            $action, $purpose,
        ))
        .elevation(super::capability_elevation::rule($action, $purpose))
        .build();
        $schema.capability(contract)
    }};
}

macro_rules! install_view_contract {
    ($schema:expr, $capability:ident, $purpose:expr) => {
        install_contract!(
            $schema,
            $capability,
            ViewRestrictedEstateOperation,
            EstateCapabilityOperation::ViewRestrictedEstate,
            $purpose,
            no_relation,
            field,
            no_magnitude
        )
    };
}

#[path = "capability_contract_installation/delegation_contracts.rs"]
mod delegation_contracts;
#[path = "capability_contract_installation/emergency_access_contracts.rs"]
mod emergency_access_contracts;
#[path = "capability_contract_installation/estate_lifecycle_contracts.rs"]
mod estate_lifecycle_contracts;
#[path = "capability_contract_installation/restricted_view_contracts.rs"]
mod restricted_view_contracts;
#[path = "capability_contract_installation/settlement_contracts.rs"]
mod settlement_contracts;

pub(super) fn install(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    let schema = install_capability_dimensions(install_operations(schema));
    let schema = estate_lifecycle_contracts::install(schema);
    let schema = delegation_contracts::install(schema);
    let schema = emergency_access_contracts::install(schema);
    let schema = settlement_contracts::install(schema);
    restricted_view_contracts::install(schema)
}

fn install_capability_dimensions(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .capability_context(EstateActionContext::reference())
        .capability_context_entity_slot(EstateLegalAuthoritySlot::reference())
        .capability_context_entity_slot(EstateEmergencyAccessSlot::reference())
        .capability_context_entity_slot(EstateMandatoryReviewSlot::reference())
        .capability_provenance(EstateGrantChainProvenance::reference())
}

fn install_operations(
    schema: ApplicationSchemaDeclarationBuilder<BankSchema>,
) -> ApplicationSchemaDeclarationBuilder<BankSchema> {
    schema
        .operation(escaping_operation(
            NotifyDeathEstateOperation::reference(),
            EstateCapabilityOperation::NotifyDeath,
        ))
        .operation(escaping_operation(
            RetransmitDeathNoticeEstateOperation::reference(),
            EstateCapabilityOperation::RetransmitDeathNotice,
        ))
        .operation(contained_operation(
            OpenEstateCaseOperation::reference(),
            EstateCapabilityOperation::OpenEstateCase,
        ))
        .operation(contained_operation(
            RecognizeEstateExecutorOperation::reference(),
            EstateCapabilityOperation::RecognizeExecutor,
        ))
        .operation(contained_operation(
            DelegateEstateCapabilityOperation::reference(),
            EstateCapabilityOperation::DelegateCapability,
        ))
        .operation(contained_operation(
            RevokeEstateCapabilityOperation::reference(),
            EstateCapabilityOperation::RevokeCapability,
        ))
        .operation(contained_operation(
            RequestEstateEmergencyAccessOperation::reference(),
            EstateCapabilityOperation::RequestEmergencyAccess,
        ))
        .operation(contained_operation(
            ApproveEstateEmergencyAccessOperation::reference(),
            EstateCapabilityOperation::ApproveEmergencyAccess,
        ))
        .operation(contained_operation(
            RevokeEstateEmergencyAccessOperation::reference(),
            EstateCapabilityOperation::RevokeEmergencyAccess,
        ))
        .operation(contained_operation(
            CompleteEstateMandatoryReviewOperation::reference(),
            EstateCapabilityOperation::CompleteMandatoryReview,
        ))
        .operation(contained_operation(
            ReleaseEstateOperation::reference(),
            EstateCapabilityOperation::ReleaseEstate,
        ))
        .operation(contained_operation(
            DisburseEstateOperation::reference(),
            EstateCapabilityOperation::DisburseEstate,
        ))
        .operation(contained_operation(
            ViewRestrictedEstateOperation::reference(),
            EstateCapabilityOperation::ViewRestrictedEstate,
        ))
}

fn contained_operation<Operation>(
    operation: ApplicationOperationRef<BankSchema, Operation, EstateAction>,
    capability: EstateCapabilityOperation,
) -> ApplicationOperationDefinition<BankSchema, Operation, EstateAction> {
    match declared_aftermath_for(capability) {
        Some(contract) => operation
            .definition()
            .no_external_effect()
            .aftermath(contract)
            .finish(),
        None => operation
            .definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    }
}

fn escaping_operation<Operation>(
    operation: ApplicationOperationRef<BankSchema, Operation, EstateAction>,
    capability: EstateCapabilityOperation,
) -> ApplicationOperationDefinition<BankSchema, Operation, EstateAction>
where
    EstateDeathNotificationEffect: OperationEmits<Operation>,
{
    let correlation_family =
        WorthQueryExternalEffectCorrelationFamily::new(ESTATE_DEATH_NOTICE_RAIL)
            .expect("the estate death-notice rail is an atomic identity");
    let inbound = ApplicationInboundOccurrenceBinding::<EstateDeathNotificationEffect>::new(
        ApplicationInboundOccurrenceProtocol::new(
            BoundaryProtocolIdentity::new("bank.estate.death-notification"),
            BoundaryProtocolVersion::new(1),
        ),
        "rail-primary",
        ApplicationInboundOccurrenceLimits {
            maximum_envelope_bytes: NonZeroU64::new(4_096).unwrap(),
            maximum_verifier_work: NonZeroU64::new(20_480).unwrap(),
            maximum_payload_bytes: NonZeroU64::new(256).unwrap(),
            maximum_outstanding_dispatch_provenance: NonZeroU64::new(1_024).unwrap(),
            maximum_accepted_occurrences: NonZeroU64::new(1_024).unwrap(),
            maximum_accepted_bytes: NonZeroU64::new(5 * 1_024 * 1_024).unwrap(),
            maximum_concurrent_publications: NonZeroU64::new(32).unwrap(),
            maximum_discovery_work: NonZeroU64::new(1_024).unwrap(),
            replay_window_milliseconds: NonZeroU64::new(60_000).unwrap(),
            maximum_cleanup_work: NonZeroU64::new(1_024).unwrap(),
        },
    )
    .expect("estate rail inbound bounds are usable");
    let completion = operation.definition().external_effect_with_inbound(
        EstateDeathNotificationEffect::reference(),
        correlation_family,
        inbound,
    );
    let completion = if capability == EstateCapabilityOperation::NotifyDeath {
        completion
            .on_complete_operation::<VerifyDeathNoticeOp>()
            .expect("the estate rail has one completion operation")
    } else {
        completion
    };
    match declared_aftermath_for(capability) {
        Some(contract) => completion.aftermath(contract).finish(),
        None => completion.no_aftermath().finish(),
    }
}

fn target(
    action: EstateCapabilityOperation,
    purpose: EstateCapabilityPurpose,
    relation: ApplicationCapabilityRelationDimension,
    field: ApplicationCapabilityFieldDimension,
) -> ApplicationCapabilityTargetDefinition {
    ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityOperationField as RecordSelection>::Value, _, _>(
                EstateRecords,
                CapabilityGrant,
                CapabilityGrantRecord,
                "CapabilityOperationField",
            ),
            crate::schema::encoded_bank_value(action),
        )
        .unwrap(),
        ApplicationCapabilityRelationBinding::from_reference(CapabilityEstate::reference()),
        relation,
        field,
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityPurposeField as RecordSelection>::Value, _, _>(
                EstateRecords,
                CapabilityGrant,
                CapabilityGrantRecord,
                "CapabilityPurposeField",
            ),
            crate::schema::encoded_bank_value(purpose),
        )
        .unwrap(),
    )
}

fn constraints(
    magnitude: ApplicationCapabilityMagnitudeDimension,
) -> ApplicationCapabilityConstraintDefinition {
    ApplicationCapabilityConstraintDefinition::new(
        magnitude,
        ApplicationCapabilityCardinalityDimension::One,
        ApplicationCapabilityCurrentnessDefinition::new(
            ApplicationCapabilityValueBinding::new(
                select_field::<_, _, _, <CapabilityGrantStatusField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantStatusField"),
                crate::schema::encoded_bank_value(CapabilityGrantStatus::Active),
            )
            .unwrap(),
            ApplicationCapabilityWorkflowDefinition::new(
                ApplicationCapabilityFieldBinding::from_reference(
                    select_field::<_, _, _, <CapabilityWorkflowStageField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityWorkflowStageField"),
                )
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, <EstateWorkflowStageField as RecordSelection>::Value, _, _>(EstateRecords, EstateCase, EstateCaseRecord, "EstateWorkflowStageField"))
                .unwrap(),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, <CapabilityValidFromField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidFromField"))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<_, _, _, <CapabilityValidThroughField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidThroughField"))
                .unwrap(),
            ),
        ),
        EstateActionContext::reference(),
    )
}

fn delegation() -> ApplicationCapabilityDelegationDefinition {
    ApplicationCapabilityDelegationDefinition::new(
        ApplicationCapabilityRelationBinding::from_reference(CapabilityParent::reference()),
        ApplicationCapabilityRelationBinding::from_reference(CapabilityGrantor::reference()),
        ApplicationCapabilityRelationBinding::from_reference(CapabilityGrantee::reference()),
        ApplicationCapabilityFieldBinding::from_reference(
            select_field::<_, _, _, <CapabilityDelegationLimitField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityDelegationLimitField"),
        ).unwrap(),
        EstateGrantChainProvenance::reference(),
    )
    .with_activation(ApplicationCapabilityDelegationActivationDefinition::new(
        DelegateEstateCapabilityOperation::reference(),
        ApplicationCapabilityFieldBinding::from_reference(
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantIdentityField"),
        ).unwrap(),
    )
    .with_context_relations([
        ApplicationCapabilityRelationBinding::from_reference(
            CapabilityInstitution::reference(),
        ),
        ApplicationCapabilityRelationBinding::from_reference(CapabilityBranch::reference()),
    ]))
    .with_revocation(ApplicationCapabilityRevocationDefinition::new(
        RevokeEstateCapabilityOperation::reference(),
        ApplicationCapabilityFieldBinding::from_reference(
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantIdentityField"),
        ).unwrap(),
        ApplicationCapabilityValueBinding::new(
            select_field::<_, _, _, <CapabilityGrantStatusField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantStatusField"),
            crate::schema::encoded_bank_value(CapabilityGrantStatus::Revoked),
        ).unwrap(),
    ))
}
