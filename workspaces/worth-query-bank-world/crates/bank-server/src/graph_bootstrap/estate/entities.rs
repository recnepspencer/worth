use bank_domain::schema::{
    Branch, BranchIdentity, CapabilityGrant, CapabilityGrantRecord, DeathNotice, DeathNoticeRecord,
    EmergencyAccess, EmergencyAccessRecord, EstateCase, EstateCaseRecord, EstateRecords,
    LegalAuthority, LegalAuthorityRecord, MandatoryReview, MandatoryReviewRecord,
};
use bank_domain::{estate::BankEstateWorld, schema::*};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntitySeed, WorthQueryPrimaryGraphBootstrap,
    WorthQueryPrimaryGraphInstallationDenial,
};

use super::{
    super::entity_key,
    keys::{authority, branch, emergency, estate, grant, notice, review},
};

pub(super) fn bind(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    world: &BankEstateWorld,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    bind_core(graph, world)?;
    bind_capabilities(graph, world)?;
    bind_emergency_access(graph, world)?;
    bind_reviews(graph, world)
}

fn bind_core(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    world: &BankEstateWorld,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for value in world.branches() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Branch::reference(),
                entity_key(branch(value.id.get())),
            )
            .field(
                select_field::<_, _, _, <BranchIdentityField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    Branch,
                    BranchIdentity,
                    "BranchIdentityField",
                ),
                value.id,
            ),
        )?;
    }
    for value in world.death_notices() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                DeathNotice::reference(),
                entity_key(notice(value.id.get())),
            )
            .field(
                select_field::<_, _, _, <DeathNoticeIdentityField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    DeathNotice,
                    DeathNoticeRecord,
                    "DeathNoticeIdentityField",
                ),
                value.id,
            )
            .field(
                select_field::<_, _, _, <DeathNoticeStatusField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    DeathNotice,
                    DeathNoticeRecord,
                    "DeathNoticeStatusField",
                ),
                value.status,
            ),
        )?;
    }
    for value in world.cases() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                EstateCase::reference(),
                entity_key(estate(value.id.get())),
            )
            .field(
                select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    EstateCase,
                    EstateCaseRecord,
                    "EstateCaseIdentityField",
                ),
                value.id,
            )
            .field(
                select_field::<_, _, _, <EstateWorkflowStageField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    EstateCase,
                    EstateCaseRecord,
                    "EstateWorkflowStageField",
                ),
                value.stage,
            )
            .field(
                select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    EstateCase,
                    EstateCaseRecord,
                    "EstateCaseStatusField",
                ),
                value.status,
            ),
        )?;
    }
    for value in world.legal_authorities() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                LegalAuthority::reference(),
                entity_key(authority(value.id.get())),
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <LegalAuthorityIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    LegalAuthority,
                    LegalAuthorityRecord,
                    "LegalAuthorityIdentityField",
                ),
                value.id,
            )
            .field(
                select_field::<_, _, _, <LegalAuthorityKindField as RecordSelection>::Value, _, _>(
                    EstateRecords,
                    LegalAuthority,
                    LegalAuthorityRecord,
                    "LegalAuthorityKindField",
                ),
                value.kind,
            )
            .field(
                select_field::<
                    _,
                    _,
                    _,
                    <LegalAuthorityRecognizedField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    EstateRecords,
                    LegalAuthority,
                    LegalAuthorityRecord,
                    "LegalAuthorityRecognizedField",
                ),
                value.recognized,
            ),
        )?;
    }
    Ok(())
}

fn bind_capabilities(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    world: &BankEstateWorld,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for value in world.grants() {
        let mut seed = WorthQueryApplicationEntitySeed::new(
            CapabilityGrant::reference(),
            entity_key(grant(value.id.get())),
        )
        .field(
            select_field::<_, _, _, <CapabilityGrantIdentityField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantIdentityField"),
            value.id,
        )
        .field(
            select_field::<_, _, _, <CapabilityOperationField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityOperationField"),
            value.scope.operation,
        )
        .field(
            select_field::<_, _, _, <CapabilityPurposeField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityPurposeField"),
            value.scope.purpose,
        )
        .field(
            select_field::<_, _, _, <CapabilityValidFromField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidFromField"),
            value.scope.validity.not_before(),
        )
        .field(
            select_field::<_, _, _, <CapabilityValidThroughField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityValidThroughField"),
            value.scope.validity.not_after(),
        )
        .field(
            select_field::<_, _, _, <CapabilityDelegationLimitField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityDelegationLimitField"),
            value.scope.delegation,
        )
        .field(
            select_field::<_, _, _, <CapabilityWorkflowStageField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityWorkflowStageField"),
            value.scope.workflow_stage,
        )
        .field(
            select_field::<_, _, _, <CapabilityGrantStatusField as RecordSelection>::Value, _, _>(EstateRecords, CapabilityGrant, CapabilityGrantRecord, "CapabilityGrantStatusField"),
            value.status,
        );
        if let Some(field) = value.scope.field {
            seed =
                seed.field(
                    select_field::<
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
                    ),
                    field,
                );
        }
        if let Some(amount) = value.scope.amount_ceiling {
            seed = seed.field(
                select_field::<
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
                ),
                amount,
            );
        }
        graph.bind_entity(seed)?;
    }
    Ok(())
}

fn bind_emergency_access(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    world: &BankEstateWorld,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for value in world.emergency_accesses() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                EmergencyAccess::reference(),
                entity_key(emergency(value.id.get())),
            )
            .field(
                select_field::<_, _, _, <EmergencyAccessIdentityField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIdentityField"),
                value.id,
            )
            .field(
                select_field::<_, _, _, <EmergencyAccessReasonField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessReasonField"),
                value.reason,
            )
            .field(
                select_field::<_, _, _, <EmergencyAccessStatusField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessStatusField"),
                value.status,
            )
            .field(
                select_field::<_, _, _, <EmergencyAccessIssuedAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessIssuedAtField"),
                value.issued_at,
            )
            .field(
                select_field::<_, _, _, <EmergencyAccessExpiresAtField as RecordSelection>::Value, _, _>(EstateRecords, EmergencyAccess, EmergencyAccessRecord, "EmergencyAccessExpiresAtField"),
                value.expires_at,
            ),
        )?;
    }
    Ok(())
}

fn bind_reviews(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BankSchema>,
    world: &BankEstateWorld,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for value in world.reviews() {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                MandatoryReview::reference(),
                entity_key(review(value.id.get())),
            )
            .field(
                select_field::<_, _, _, <MandatoryReviewIdentityField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewIdentityField"),
                value.id,
            )
            .field(
                select_field::<_, _, _, <MandatoryReviewKindField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewKindField"),
                value.kind,
            )
            .field(
                select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(EstateRecords, MandatoryReview, MandatoryReviewRecord, "MandatoryReviewStatusField"),
                value.status,
            ),
        )?;
    }
    Ok(())
}
