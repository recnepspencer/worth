//! World and estate seeding for the Semantic Git estate court fixture.
use bank_domain::estate::{
    BankEstateWorld, BranchId, CapabilityGrantId, CapabilityGrantStatus, CapabilityValidity,
    DeathNoticeStatus, DelegationLimit, EstateBranch, EstateCapabilityGrant,
    EstateCapabilityOperation, EstateCapabilityPurpose, EstateCapabilityScope, EstateCase,
    EstateCaseId, EstateCaseStatus, EstateDeathNotice, EstateEmployeeAssignment,
    EstateLegalAuthority, EstateMoment, EstateWorkflowStage, LegalAuthorityKind,
    MandatoryEstateReview, MandatoryReviewKind, MandatoryReviewStatus,
};
use bank_domain::model::{
    AccountId, AccountName, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId,
    EmployeeRole,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_domain::schema::AccountStatus;
use bank_server::{
    BankEmployeeAssignmentSeed, BankPrincipalSeed, BankWorldSeed, LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::support::DynamicIdentity;

use super::{
    AUTHORITY, CONFLICT_ESTATE, CONFLICT_NOTICE, DECEASED, EXECUTOR, REVIEW, REVIEWER,
    SECOND_SUPERVISOR, SUPERVISOR, TELLER, WIRE_DECEASED, WIRE_ESTATE, WIRE_NOTICE,
};

const BRANCH_ID: BranchId = BranchId::new(20).unwrap();
const CONFLICT_ACCOUNT: AccountId = AccountId::new(50).unwrap();
const WIRE_ACCOUNT: AccountId = AccountId::new(51).unwrap();
const ESTATE_ASSIGNMENT: EmployeeAssignmentId = EmployeeAssignmentId::new(90).unwrap();
const OPEN_GRANT: CapabilityGrantId = CapabilityGrantId::new(100).unwrap();
const RELEASE_GRANT: CapabilityGrantId = CapabilityGrantId::new(101).unwrap();
const NOTIFY_GRANT: CapabilityGrantId = CapabilityGrantId::new(102).unwrap();

pub(super) fn principal_id(ordinal: usize) -> BankPrincipalId {
    BankPrincipalId::new(u64::try_from(ordinal).unwrap() + 1).unwrap()
}

pub(super) fn seed(identities: &[DynamicIdentity]) -> BankWorldSeed {
    let mut builder = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
        .institution(LEDGER_INSTITUTION);
    for ordinal in 0..identities.len() {
        builder = builder.principal(principal_id(ordinal));
    }
    let snapshot = builder
        .personal_account(
            CONFLICT_ACCOUNT,
            LEDGER_INSTITUTION,
            principal_id(DECEASED),
            AccountName::new("Conflict Estate").unwrap(),
            AccountStatus::Open,
        )
        .personal_account(
            WIRE_ACCOUNT,
            LEDGER_INSTITUTION,
            principal_id(WIRE_DECEASED),
            AccountName::new("Wire Estate").unwrap(),
            AccountStatus::Open,
        )
        .build()
        .expect("estate snapshot builds");

    let employees = [
        (1, TELLER, EmployeeRole::Teller),
        (2, SUPERVISOR, EmployeeRole::Teller),
        (3, SUPERVISOR, EmployeeRole::Auditor),
        (
            ESTATE_ASSIGNMENT.get(),
            SUPERVISOR,
            EmployeeRole::EstateSpecialist,
        ),
        (4, SECOND_SUPERVISOR, EmployeeRole::Teller),
        (5, SECOND_SUPERVISOR, EmployeeRole::Auditor),
    ];
    let mut seed = BankWorldSeed::new(snapshot).estate(estate_world());
    for (assignment, who, role) in employees {
        seed = seed.employee(BankEmployeeAssignmentSeed::new(
            EmployeeAssignmentId::new(assignment).unwrap(),
            LEDGER_INSTITUTION,
            principal_id(who),
            role,
        ));
    }
    for (ordinal, identity) in identities.iter().enumerate() {
        seed = seed.principal(BankPrincipalSeed::enabled(
            principal_id(ordinal),
            identity.external(),
        ));
    }
    seed
}

fn estate_world() -> BankEstateWorld {
    BankEstateWorld::default()
        .with_branch(EstateBranch {
            id: BRANCH_ID,
            institution: LEDGER_INSTITUTION,
        })
        .with_death_notice(EstateDeathNotice {
            id: CONFLICT_NOTICE,
            subject: principal_id(DECEASED),
            status: DeathNoticeStatus::Verified,
        })
        .with_death_notice(EstateDeathNotice {
            id: WIRE_NOTICE,
            subject: principal_id(WIRE_DECEASED),
            status: DeathNoticeStatus::Reported,
        })
        .with_case(EstateCase {
            id: CONFLICT_ESTATE,
            institution: LEDGER_INSTITUTION,
            branch: BRANCH_ID,
            deceased: principal_id(DECEASED),
            account: CONFLICT_ACCOUNT,
            death_notice: CONFLICT_NOTICE,
            stage: EstateWorkflowStage::Administration,
            status: EstateCaseStatus::PendingOpening,
        })
        .with_case(EstateCase {
            id: WIRE_ESTATE,
            institution: LEDGER_INSTITUTION,
            branch: BRANCH_ID,
            deceased: principal_id(WIRE_DECEASED),
            account: WIRE_ACCOUNT,
            death_notice: WIRE_NOTICE,
            stage: EstateWorkflowStage::Administration,
            status: EstateCaseStatus::Open,
        })
        .with_assignment(EstateEmployeeAssignment {
            id: ESTATE_ASSIGNMENT,
            principal: principal_id(SUPERVISOR),
            institution: LEDGER_INSTITUTION,
            branch: BRANCH_ID,
            role: EmployeeRole::EstateSpecialist,
        })
        .with_estate_assignment(CONFLICT_ESTATE, ESTATE_ASSIGNMENT)
        .with_estate_assignment(WIRE_ESTATE, ESTATE_ASSIGNMENT)
        .with_legal_authority(EstateLegalAuthority {
            id: AUTHORITY,
            estate: CONFLICT_ESTATE,
            holder: principal_id(EXECUTOR),
            kind: LegalAuthorityKind::CourtAppointment,
            recognized: true,
        })
        .with_executor(CONFLICT_ESTATE, principal_id(EXECUTOR))
        .with_review(MandatoryEstateReview {
            id: REVIEW,
            estate: CONFLICT_ESTATE,
            kind: MandatoryReviewKind::EstateRelease,
            reviewer: Some(principal_id(REVIEWER)),
            status: MandatoryReviewStatus::Completed,
        })
        .with_grant(grant(
            OPEN_GRANT,
            CONFLICT_ESTATE,
            principal_id(DECEASED),
            EstateCapabilityOperation::OpenEstateCase,
        ))
        .with_grant(grant(
            RELEASE_GRANT,
            CONFLICT_ESTATE,
            principal_id(DECEASED),
            EstateCapabilityOperation::ReleaseEstate,
        ))
        .with_grant(grant(
            NOTIFY_GRANT,
            WIRE_ESTATE,
            principal_id(WIRE_DECEASED),
            EstateCapabilityOperation::NotifyDeath,
        ))
}

fn grant(
    id: CapabilityGrantId,
    estate: EstateCaseId,
    grantor: BankPrincipalId,
    operation: EstateCapabilityOperation,
) -> EstateCapabilityGrant {
    EstateCapabilityGrant {
        id,
        grantor,
        grantee: principal_id(SUPERVISOR),
        scope: EstateCapabilityScope {
            account: None,
            estate,
            institution: LEDGER_INSTITUTION,
            branch: BRANCH_ID,
            operation,
            purpose: EstateCapabilityPurpose::EstateAdministration,
            field: None,
            amount_ceiling: None,
            validity: CapabilityValidity::new(
                EstateMoment::from_epoch_seconds(0),
                EstateMoment::from_epoch_seconds(u64::MAX),
            )
            .unwrap(),
            delegation: DelegationLimit::none(),
            workflow_stage: EstateWorkflowStage::Administration,
        },
        parent: None,
        status: CapabilityGrantStatus::Active,
    }
}
