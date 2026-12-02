//! Fixture seed for durable external-emission tests (`SendMoney` + `DisburseEstate`).
use bank_domain::estate::{
    BankEstateWorld, BranchId, CapabilityGrantId, CapabilityGrantStatus, CapabilityValidity,
    DeathNoticeId, DeathNoticeStatus, DelegationLimit, EstateBranch, EstateCapabilityGrant,
    EstateCapabilityOperation, EstateCapabilityPurpose, EstateCapabilityScope, EstateCase,
    EstateCaseId, EstateCaseStatus, EstateDeathNotice, EstateEmployeeAssignment,
    EstateLegalAuthority, EstateMoment, EstateWorkflowStage, LegalAuthorityId, LegalAuthorityKind,
};
use bank_domain::model::{
    AccountId, AccountName, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId,
    EmployeeRole, Money,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_domain::schema::AccountStatus;
use bank_server::{
    BankEmployeeAssignmentSeed, BankPrincipalSeed, BankWorldSeed, LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::ordinary_reads::fixture::proposals::{
    create_personal, fund,
};
use worth_query_bank_testkit_server::facade::support::DynamicIdentity;

pub(super) struct EmissionFixture {
    pub(super) deceased_id: BankPrincipalId,
    pub(super) beneficiary_id: BankPrincipalId,
    pub(super) executor_id: BankPrincipalId,
    pub(super) estate_account: AccountId,
    pub(super) estate_id: EstateCaseId,
    pub(super) deceased_identity: DynamicIdentity,
    pub(super) beneficiary_identity: DynamicIdentity,
    pub(super) specialist_identity: DynamicIdentity,
    pub(super) executor_identity: DynamicIdentity,
}

impl EmissionFixture {
    pub(super) fn new() -> Self {
        Self {
            deceased_id: BankPrincipalId::new(1).unwrap(),
            beneficiary_id: BankPrincipalId::new(2).unwrap(),
            executor_id: BankPrincipalId::new(4).unwrap(),
            estate_account: AccountId::new(203).unwrap(),
            estate_id: EstateCaseId::new(30).unwrap(),
            deceased_identity: DynamicIdentity::from_recipe("durable-emit-deceased"),
            beneficiary_identity: DynamicIdentity::from_recipe("durable-emit-beneficiary"),
            specialist_identity: DynamicIdentity::from_recipe("durable-emit-specialist"),
            executor_identity: DynamicIdentity::from_recipe("durable-emit-executor"),
        }
    }

    pub(super) fn build_seed(&self) -> (BankWorldSeed, AccountId, AccountId) {
        let specialist_id = BankPrincipalId::new(3).unwrap();
        let cash_account = AccountId::new(100).unwrap();
        let branch_id = BranchId::new(20).unwrap();
        let notice_id = DeathNoticeId::new(40).unwrap();
        let authority_id = LegalAuthorityId::new(50).unwrap();
        let assignment_id = EmployeeAssignmentId::new(70).unwrap();
        let disburse_grant_id = CapabilityGrantId::new(80).unwrap();

        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(LEDGER_INSTITUTION)
            .institution_cash_account(cash_account, LEDGER_INSTITUTION)
            .principal(self.deceased_id)
            .principal(self.beneficiary_id)
            .principal(specialist_id)
            .principal(self.executor_id)
            .personal_account(
                self.estate_account,
                LEDGER_INSTITUTION,
                self.deceased_id,
                AccountName::new("Estate Source").unwrap(),
                AccountStatus::Open,
            )
            .build()
            .expect("snapshot builds");
        let snapshot = create_personal(snapshot, self.beneficiary_id, "Sender", "sender-acct");
        let snapshot = create_personal(snapshot, self.executor_id, "Recipient", "recipient-acct");
        let sender_account = snapshot.primary_account(self.beneficiary_id).unwrap();
        let recipient_account = snapshot.primary_account(self.executor_id).unwrap();
        let snapshot = fund(
            snapshot,
            LEDGER_INSTITUTION,
            sender_account,
            5_000,
            "fund-sender",
        );
        let snapshot = fund(
            snapshot,
            LEDGER_INSTITUTION,
            self.estate_account,
            4_000,
            "fund-estate",
        );

        let estate = BankEstateWorld::default()
            .with_branch(EstateBranch {
                id: branch_id,
                institution: LEDGER_INSTITUTION,
            })
            .with_death_notice(EstateDeathNotice {
                id: notice_id,
                subject: self.deceased_id,
                status: DeathNoticeStatus::Verified,
            })
            .with_case(EstateCase {
                id: self.estate_id,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                deceased: self.deceased_id,
                account: self.estate_account,
                death_notice: notice_id,
                stage: EstateWorkflowStage::Administration,
                status: EstateCaseStatus::Open,
            })
            .with_assignment(EstateEmployeeAssignment {
                id: assignment_id,
                principal: specialist_id,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                role: EmployeeRole::EstateSpecialist,
            })
            .with_estate_assignment(self.estate_id, assignment_id)
            .with_legal_authority(EstateLegalAuthority {
                id: authority_id,
                estate: self.estate_id,
                holder: self.executor_id,
                kind: LegalAuthorityKind::CourtAppointment,
                recognized: true,
            })
            .with_executor(self.estate_id, self.executor_id)
            .with_beneficiary(self.estate_id, self.beneficiary_id)
            .with_joint_owner(sender_account, self.beneficiary_id)
            .with_grant(EstateCapabilityGrant {
                id: disburse_grant_id,
                grantor: self.deceased_id,
                grantee: specialist_id,
                scope: EstateCapabilityScope {
                    account: Some(self.estate_account),
                    estate: self.estate_id,
                    institution: LEDGER_INSTITUTION,
                    branch: branch_id,
                    operation: EstateCapabilityOperation::DisburseEstate,
                    purpose: EstateCapabilityPurpose::EstateDisbursement,
                    field: None,
                    amount_ceiling: Some(Money::from_minor(4_000).unwrap()),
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
            });

        let seed = BankWorldSeed::new(snapshot)
            .estate(estate)
            .principal(BankPrincipalSeed::enabled(
                self.deceased_id,
                self.deceased_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                self.beneficiary_id,
                self.beneficiary_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                specialist_id,
                self.specialist_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                self.executor_id,
                self.executor_identity.external(),
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                assignment_id,
                LEDGER_INSTITUTION,
                specialist_id,
                EmployeeRole::EstateSpecialist,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(71).unwrap(),
                LEDGER_INSTITUTION,
                specialist_id,
                EmployeeRole::Teller,
            ));
        (seed, sender_account, recipient_account)
    }
}
