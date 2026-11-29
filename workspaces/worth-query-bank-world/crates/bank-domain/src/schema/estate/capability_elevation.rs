use crate::schema::{
    EmergencyAccess, EmergencyAccessRecord, EstateRecords, MandatoryReview, MandatoryReviewRecord,
};
use worth_query_decl::facade::application_capability::{
    ApplicationCapabilityContextEntitySlotBinding, ApplicationCapabilityElevationDefinition,
    ApplicationCapabilityElevationLifecycleDefinition, ApplicationCapabilityElevationRule,
    ApplicationCapabilityElevationStates, ApplicationCapabilityFieldBinding,
    ApplicationCapabilityMandatoryReviewDefinition, ApplicationCapabilityRelationBinding,
    ApplicationCapabilityTransitionBinding, ApplicationCapabilityValidityDefinition,
    ApplicationCapabilityValidityTimeline, ApplicationCapabilityValueBinding,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};

use super::*;
use crate::estate::{
    EmergencyAccessStatus, EstateCapabilityOperation, EstateCapabilityPurpose, MandatoryReviewKind,
    MandatoryReviewStatus,
};

pub(super) fn rule(
    action: EstateCapabilityOperation,
    purpose: EstateCapabilityPurpose,
) -> ApplicationCapabilityElevationRule {
    if action != EstateCapabilityOperation::ViewRestrictedEstate
        || purpose != EstateCapabilityPurpose::EmergencyProtection
    {
        return ApplicationCapabilityElevationRule::not_applicable();
    }
    ApplicationCapabilityElevationRule::governed(
        ApplicationCapabilityElevationDefinition::new(
            ApplicationCapabilityFieldBinding::from_reference(select_field::<
                _,
                _,
                _,
                <EmergencyAccessIdentityField as RecordSelection>::Value,
                _,
                _,
            >(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessIdentityField",
            ))
            .unwrap(),
            ApplicationCapabilityFieldBinding::from_reference(select_field::<
                _,
                _,
                _,
                <EmergencyAccessReasonField as RecordSelection>::Value,
                _,
                _,
            >(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessReasonField",
            ))
            .unwrap(),
            ApplicationCapabilityFieldBinding::from_reference(select_field::<
                _,
                _,
                _,
                <EmergencyAccessStatusField as RecordSelection>::Value,
                _,
                _,
            >(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessStatusField",
            ))
            .unwrap(),
            ApplicationCapabilityFieldBinding::from_reference(select_field::<
                _,
                _,
                _,
                <EmergencyAccessClosedAtField as RecordSelection>::Value,
                _,
                _,
            >(
                EstateRecords,
                EmergencyAccess,
                EmergencyAccessRecord,
                "EmergencyAccessClosedAtField",
            ))
            .unwrap(),
            ApplicationCapabilityElevationStates::new(
                elevation_status(EmergencyAccessStatus::Requested),
                elevation_status(EmergencyAccessStatus::Approved),
                elevation_status(EmergencyAccessStatus::Expired),
                elevation_status(EmergencyAccessStatus::Revoked),
            ),
            ApplicationCapabilityValidityDefinition::new(
                ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    <EmergencyAccessIssuedAtField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    EmergencyAccess,
                    EmergencyAccessRecord,
                    "EmergencyAccessIssuedAtField",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    <EmergencyAccessExpiresAtField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    EmergencyAccess,
                    EmergencyAccessRecord,
                    "EmergencyAccessExpiresAtField",
                ))
                .unwrap(),
            ),
            std::time::Duration::from_secs(20 * 60),
            ApplicationCapabilityRelationBinding::from_reference(EmergencyRequester::reference()),
            ApplicationCapabilityRelationBinding::from_reference(EmergencyApprover::reference()),
            ApplicationCapabilityRelationBinding::from_reference(EmergencyGrant::reference()),
            ApplicationCapabilityElevationLifecycleDefinition::new(
                ApplicationCapabilityContextEntitySlotBinding::from_reference(
                    EstateEmergencyAccessSlot::reference(),
                ),
                ApplicationCapabilityContextEntitySlotBinding::from_reference(
                    EstateMandatoryReviewSlot::reference(),
                ),
                ApplicationCapabilityTransitionBinding::from_references_with_lifecycle_effect(
                    RequestEstateEmergencyAccessCapability::reference(),
                    RequestEstateEmergencyAccessOperation::reference(),
                ),
                ApplicationCapabilityTransitionBinding::from_references_with_lifecycle_effect(
                    ApproveEstateEmergencyAccessCapability::reference(),
                    ApproveEstateEmergencyAccessOperation::reference(),
                ),
                ApplicationCapabilityTransitionBinding::from_references_with_lifecycle_effect(
                    RevokeEstateEmergencyAccessCapability::reference(),
                    RevokeEstateEmergencyAccessOperation::reference(),
                ),
                ApplicationCapabilityTransitionBinding::from_references_with_lifecycle_effect(
                    CompleteEstateMandatoryReviewCapability::reference(),
                    CompleteEstateMandatoryReviewOperation::reference(),
                ),
            ),
            ApplicationCapabilityMandatoryReviewDefinition::new(
                ApplicationCapabilityRelationBinding::from_reference(EmergencyReview::reference()),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    <MandatoryReviewIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    MandatoryReview,
                    MandatoryReviewRecord,
                    "MandatoryReviewIdentityField",
                ))
                .unwrap(),
                ApplicationCapabilityValueBinding::new(
                    select_field::<
                        _,
                        _,
                        _,
                        <MandatoryReviewKindField as RecordSelection>::Value,
                        _,
                        _,
                    >(
                        EstateRecords,
                        MandatoryReview,
                        MandatoryReviewRecord,
                        "MandatoryReviewKindField",
                    ),
                    crate::schema::encoded_bank_value(MandatoryReviewKind::EmergencyAccess),
                )
                .unwrap(),
                ApplicationCapabilityRelationBinding::from_reference(ReviewEstate::reference()),
                ApplicationCapabilityRelationBinding::from_reference(ReviewPrincipal::reference()),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    <MandatoryReviewStatusField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    MandatoryReview,
                    MandatoryReviewRecord,
                    "MandatoryReviewStatusField",
                ))
                .unwrap(),
                ApplicationCapabilityFieldBinding::from_reference(select_field::<
                    _,
                    _,
                    _,
                    <MandatoryReviewReviewedAtField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    MandatoryReview,
                    MandatoryReviewRecord,
                    "MandatoryReviewReviewedAtField",
                ))
                .unwrap(),
                review_status(MandatoryReviewStatus::Required),
                review_status(MandatoryReviewStatus::Completed),
            ),
        )
        .with_resource_relation(ApplicationCapabilityRelationBinding::from_reference(
            EmergencyEstate::reference(),
        )),
    )
}

fn elevation_status(status: EmergencyAccessStatus) -> ApplicationCapabilityValueBinding {
    ApplicationCapabilityValueBinding::new(
        select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(
            EstateRecords,
            EmergencyAccess,
            EmergencyAccessRecord,
            "EmergencyAccessStatusField",
        ),
        crate::schema::encoded_bank_value(status),
    )
    .unwrap()
}

fn review_status(status: MandatoryReviewStatus) -> ApplicationCapabilityValueBinding {
    ApplicationCapabilityValueBinding::new(
        select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(
            EstateRecords,
            MandatoryReview,
            MandatoryReviewRecord,
            "MandatoryReviewStatusField",
        ),
        crate::schema::encoded_bank_value(status),
    )
    .unwrap()
}
