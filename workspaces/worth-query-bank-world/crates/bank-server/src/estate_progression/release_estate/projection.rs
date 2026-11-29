use bank_domain::schema::{
    AccountRecords, EstateCaseRecord, EstateRecords, LegalAuthorityRecord, MandatoryReview,
    MandatoryReviewRecord, PrincipalIdentity,
};
use bank_domain::{
    estate::{EstateCaseId, EstateCaseStatus, MandatoryReviewKind, MandatoryReviewStatus},
    model::BankPrincipalId,
    schema::{
        BankSchema, EstateCase, EstateCaseIdentityField, EstateCaseStatusField, EstateExecutor,
        LegalAuthority, LegalAuthorityEstate, LegalAuthorityHolder, LegalAuthorityIdentityField,
        LegalAuthorityRecognizedField, MandatoryReviewIdentityField, MandatoryReviewKindField,
        MandatoryReviewStatusField, Principal, PrincipalIdentityField, ReleaseEstateOperation,
        ReviewEstate, ReviewPrincipal,
    },
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryEntityResolutionDenial,
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantEntityIdentity,
    WorthQueryInvariantProjectionTraversalDenial,
};

#[derive(Debug)]
pub enum BankEstateReleaseProjectionDenial {
    MissingEstateIdentity,
    EstateMismatch,
    MissingEstateStatus,
    EstateNotOpen,
    ExecutorMissing,
    ExecutorIdentityMissing,
    ExecutorIdentityMismatch,
    ExecutorRelationCardinality { observed: usize },
    RecognizedExecutorAuthorityMissing,
    LegalAuthorityIdentityMissing,
    LegalAuthorityIdentityMismatch,
    LegalAuthorityRecognitionMissing,
    LegalAuthorityHolderCardinality { observed: usize },
    LegalAuthorityHolderMismatch,
    LegalAuthorityEstateCardinality { observed: usize },
    LegalAuthorityEstateMismatch,
    ReleaseReviewMissing,
    ReleaseReviewWrongKind,
    ReleaseReviewIncomplete,
    ReviewIdentityMissing,
    ReviewPrincipalIdentityMissing,
    ReviewEstateCardinality { observed: usize },
    ReviewEstateMismatch,
    ReviewPrincipalCardinality { observed: usize },
    EntityResolution(Box<WorthQueryEntityResolutionDenial>),
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
}

pub(crate) fn project_release_readiness(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    command: super::ReleaseCommand,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    project_estate(reader, estate, command.estate)?;
    project_executor(reader, estate, command)?;
    project_release_review(reader, estate, command.review)
}

fn project_estate(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    expected_estate: EstateCaseId,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let observed = reader
        .decision_field(
            estate,
            select_field::<_, _, _, <EstateCaseIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseIdentityField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::MissingEstateIdentity)?;
    if observed != expected_estate {
        return Err(BankEstateReleaseProjectionDenial::EstateMismatch);
    }
    let status = reader
        .decision_field(
            estate,
            select_field::<_, _, _, <EstateCaseStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                EstateCase,
                EstateCaseRecord,
                "EstateCaseStatusField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::MissingEstateStatus)?;
    if status != EstateCaseStatus::Open {
        return Err(BankEstateReleaseProjectionDenial::EstateNotOpen);
    }
    Ok(())
}

fn project_executor(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    command: super::ReleaseCommand,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let executor = reader.resolve_entity(
        select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
            AccountRecords,
            Principal,
            PrincipalIdentity,
            "PrincipalIdentityField",
        ),
        command.executor,
    )?;
    require_selected_executor_identity(reader, &executor, command.executor)?;
    let authority = reader.resolve_entity(
        select_field::<_, _, _, <LegalAuthorityIdentityField as RecordSelection>::Value, _, _>(
            EstateRecords,
            LegalAuthority,
            LegalAuthorityRecord,
            "LegalAuthorityIdentityField",
        ),
        command.authority,
    )?;
    require_selected_authority_identity(reader, &authority, command.authority)?;
    let recognized =
        reader
            .decision_field(
                &authority,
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
            )?
            .ok_or(BankEstateReleaseProjectionDenial::LegalAuthorityRecognitionMissing)?;
    if !recognized {
        return Err(BankEstateReleaseProjectionDenial::RecognizedExecutorAuthorityMissing);
    }
    require_exact_authority_holder(reader, &authority, &executor)?;
    require_exact_authority_estate(reader, &authority, estate)?;
    reader.require_decision_relation(EstateExecutor::reference(), &executor, estate)?;
    Ok(())
}

fn require_selected_executor_identity(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    executor: &WorthQueryInvariantEntityIdentity<BankSchema, Principal>,
    expected: BankPrincipalId,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let observed = reader
        .decision_field(
            executor,
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::ExecutorIdentityMissing)?;
    if observed != expected {
        return Err(BankEstateReleaseProjectionDenial::ExecutorIdentityMismatch);
    }
    Ok(())
}

fn require_selected_authority_identity(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    authority: &WorthQueryInvariantEntityIdentity<BankSchema, LegalAuthority>,
    expected: bank_domain::estate::LegalAuthorityId,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let observed = reader
        .decision_field(
            authority,
            select_field::<_, _, _, <LegalAuthorityIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                LegalAuthority,
                LegalAuthorityRecord,
                "LegalAuthorityIdentityField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::LegalAuthorityIdentityMissing)?;
    if observed != expected {
        return Err(BankEstateReleaseProjectionDenial::LegalAuthorityIdentityMismatch);
    }
    Ok(())
}

fn require_exact_authority_holder(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    authority: &WorthQueryInvariantEntityIdentity<BankSchema, LegalAuthority>,
    executor: &WorthQueryInvariantEntityIdentity<BankSchema, Principal>,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let holders = reader.decision_relations_from(LegalAuthorityHolder::reference(), authority)?;
    let [holder] = holders.as_slice() else {
        return Err(
            BankEstateReleaseProjectionDenial::LegalAuthorityHolderCardinality {
                observed: holders.len(),
            },
        );
    };
    if holder.to() != executor {
        return Err(BankEstateReleaseProjectionDenial::LegalAuthorityHolderMismatch);
    }
    Ok(())
}

fn require_exact_authority_estate(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    authority: &WorthQueryInvariantEntityIdentity<BankSchema, LegalAuthority>,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let estates = reader.decision_relations_from(LegalAuthorityEstate::reference(), authority)?;
    let [related] = estates.as_slice() else {
        return Err(
            BankEstateReleaseProjectionDenial::LegalAuthorityEstateCardinality {
                observed: estates.len(),
            },
        );
    };
    if related.to() != estate {
        return Err(BankEstateReleaseProjectionDenial::LegalAuthorityEstateMismatch);
    }
    Ok(())
}

fn project_release_review(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        BankSchema,
        ReleaseEstateOperation,
    >,
    estate: &WorthQueryInvariantEntityIdentity<BankSchema, EstateCase>,
    expected_review: bank_domain::estate::MandatoryReviewId,
) -> Result<(), BankEstateReleaseProjectionDenial> {
    let review = reader.resolve_entity(
        select_field::<_, _, _, <MandatoryReviewIdentityField as RecordSelection>::Value, _, _>(
            EstateRecords,
            MandatoryReview,
            MandatoryReviewRecord,
            "MandatoryReviewIdentityField",
        ),
        expected_review,
    )?;
    reader
        .decision_field(
            &review,
            select_field::<_, _, _, <MandatoryReviewIdentityField as RecordSelection>::Value, _, _>(
                EstateRecords,
                MandatoryReview,
                MandatoryReviewRecord,
                "MandatoryReviewIdentityField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::ReviewIdentityMissing)?;
    let kind = reader
        .decision_field(
            &review,
            select_field::<_, _, _, <MandatoryReviewKindField as RecordSelection>::Value, _, _>(
                EstateRecords,
                MandatoryReview,
                MandatoryReviewRecord,
                "MandatoryReviewKindField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::ReleaseReviewMissing)?;
    if kind != MandatoryReviewKind::EstateRelease {
        return Err(BankEstateReleaseProjectionDenial::ReleaseReviewWrongKind);
    }
    let status = reader
        .decision_field(
            &review,
            select_field::<_, _, _, <MandatoryReviewStatusField as RecordSelection>::Value, _, _>(
                EstateRecords,
                MandatoryReview,
                MandatoryReviewRecord,
                "MandatoryReviewStatusField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::ReleaseReviewMissing)?;
    if status != MandatoryReviewStatus::Completed {
        return Err(BankEstateReleaseProjectionDenial::ReleaseReviewIncomplete);
    }
    let estates = reader.decision_relations_from(ReviewEstate::reference(), &review)?;
    let [related_estate] = estates.as_slice() else {
        return Err(BankEstateReleaseProjectionDenial::ReviewEstateCardinality {
            observed: estates.len(),
        });
    };
    if related_estate.to() != estate {
        return Err(BankEstateReleaseProjectionDenial::ReviewEstateMismatch);
    }
    let reviewers = reader.decision_relations_to(ReviewPrincipal::reference(), &review)?;
    let [reviewer] = reviewers.as_slice() else {
        return Err(
            BankEstateReleaseProjectionDenial::ReviewPrincipalCardinality {
                observed: reviewers.len(),
            },
        );
    };
    reader
        .decision_field(
            reviewer.from(),
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
        )?
        .ok_or(BankEstateReleaseProjectionDenial::ReviewPrincipalIdentityMissing)?;
    Ok(())
}

impl From<WorthQueryEntityResolutionDenial> for BankEstateReleaseProjectionDenial {
    fn from(denial: WorthQueryEntityResolutionDenial) -> Self {
        Self::EntityResolution(Box::new(denial))
    }
}

crate::bank_projection::projection_sources!(
    BankEstateReleaseProjectionDenial,
    InvalidInput,
    worth_query_host::facade::Disposition::CorrectInput; EntityResolution
);

impl std::fmt::Display for BankEstateReleaseProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("The estate release projection was refused.")
    }
}
