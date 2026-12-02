//! Fixture seed for durable external-emission tests (`SendMoney`, `DisburseEstate`,
//! and rail-dispatched `NotifyEstateDeath` across Directory open and cold reopen).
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
    pub(super) wire_open_deceased_id: BankPrincipalId,
    pub(super) wire_reopen_deceased_id: BankPrincipalId,
    pub(super) estate_account: AccountId,
    pub(super) estate_id: EstateCaseId,
    pub(super) wire_open_estate_id: EstateCaseId,
    pub(super) wire_open_notice_id: DeathNoticeId,
    pub(super) wire_reopen_estate_id: EstateCaseId,
    pub(super) wire_reopen_notice_id: DeathNoticeId,
    pub(super) deceased_identity: DynamicIdentity,
    pub(super) beneficiary_identity: DynamicIdentity,
    pub(super) specialist_identity: DynamicIdentity,
    pub(super) executor_identity: DynamicIdentity,
    wire_open_deceased_identity: DynamicIdentity,
    wire_reopen_deceased_identity: DynamicIdentity,
}

impl EmissionFixture {
    pub(super) fn new() -> Self {
        Self {
            deceased_id: BankPrincipalId::new(1).unwrap(),
            beneficiary_id: BankPrincipalId::new(2).unwrap(),
            executor_id: BankPrincipalId::new(4).unwrap(),
            wire_open_deceased_id: BankPrincipalId::new(5).unwrap(),
            wire_reopen_deceased_id: BankPrincipalId::new(6).unwrap(),
            estate_account: AccountId::new(203).unwrap(),
            estate_id: EstateCaseId::new(30).unwrap(),
            wire_open_estate_id: EstateCaseId::new(31).unwrap(),
            wire_open_notice_id: DeathNoticeId::new(41).unwrap(),
            wire_reopen_estate_id: EstateCaseId::new(32).unwrap(),
            wire_reopen_notice_id: DeathNoticeId::new(42).unwrap(),
            deceased_identity: DynamicIdentity::from_recipe("durable-emit-deceased"),
            beneficiary_identity: DynamicIdentity::from_recipe("durable-emit-beneficiary"),
            specialist_identity: DynamicIdentity::from_recipe("durable-emit-specialist"),
            executor_identity: DynamicIdentity::from_recipe("durable-emit-executor"),
            wire_open_deceased_identity: DynamicIdentity::from_recipe("durable-emit-wire-open"),
            wire_reopen_deceased_identity: DynamicIdentity::from_recipe("durable-emit-wire-reopen"),
        }
    }

    pub(super) fn build_seed(&self) -> (BankWorldSeed, AccountId, AccountId) {
        let specialist_id = BankPrincipalId::new(3).unwrap();
        let cash_account = AccountId::new(100).unwrap();
        let wire_open_account = AccountId::new(204).unwrap();
        let wire_reopen_account = AccountId::new(205).unwrap();
        let branch_id = BranchId::new(20).unwrap();
        let notice_id = DeathNoticeId::new(40).unwrap();
        let authority_id = LegalAuthorityId::new(50).unwrap();
        let assignment_id = EmployeeAssignmentId::new(70).unwrap();

        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(LEDGER_INSTITUTION)
            .institution_cash_account(cash_account, LEDGER_INSTITUTION)
            .principal(self.deceased_id)
            .principal(self.beneficiary_id)
            .principal(specialist_id)
            .principal(self.executor_id)
            .principal(self.wire_open_deceased_id)
            .principal(self.wire_reopen_deceased_id)
            .personal_account(
                self.estate_account,
                LEDGER_INSTITUTION,
                self.deceased_id,
                AccountName::new("Estate Source").unwrap(),
                AccountStatus::Open,
            )
            .personal_account(
                wire_open_account,
                LEDGER_INSTITUTION,
                self.wire_open_deceased_id,
                AccountName::new("Wire Open Estate").unwrap(),
                AccountStatus::Open,
            )
            .personal_account(
                wire_reopen_account,
                LEDGER_INSTITUTION,
                self.wire_reopen_deceased_id,
                AccountName::new("Wire Reopen Estate").unwrap(),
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

        let validity = CapabilityValidity::new(
            EstateMoment::from_epoch_seconds(0),
            EstateMoment::from_epoch_seconds(u64::MAX),
        )
        .unwrap();
        let notify_grant = |id, estate, grantor| EstateCapabilityGrant {
            id: CapabilityGrantId::new(id).unwrap(),
            grantor,
            grantee: specialist_id,
            scope: EstateCapabilityScope {
                account: None,
                estate,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                operation: EstateCapabilityOperation::NotifyDeath,
                purpose: EstateCapabilityPurpose::EstateAdministration,
                field: None,
                amount_ceiling: None,
                validity,
                delegation: DelegationLimit::none(),
                workflow_stage: EstateWorkflowStage::Administration,
            },
            parent: None,
            status: CapabilityGrantStatus::Active,
        };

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
            .with_death_notice(EstateDeathNotice {
                id: self.wire_open_notice_id,
                subject: self.wire_open_deceased_id,
                status: DeathNoticeStatus::Reported,
            })
            .with_death_notice(EstateDeathNotice {
                id: self.wire_reopen_notice_id,
                subject: self.wire_reopen_deceased_id,
                status: DeathNoticeStatus::Reported,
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
            .with_case(EstateCase {
                id: self.wire_open_estate_id,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                deceased: self.wire_open_deceased_id,
                account: wire_open_account,
                death_notice: self.wire_open_notice_id,
                stage: EstateWorkflowStage::Administration,
                status: EstateCaseStatus::Open,
            })
            .with_case(EstateCase {
                id: self.wire_reopen_estate_id,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                deceased: self.wire_reopen_deceased_id,
                account: wire_reopen_account,
                death_notice: self.wire_reopen_notice_id,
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
            .with_estate_assignment(self.wire_open_estate_id, assignment_id)
            .with_estate_assignment(self.wire_reopen_estate_id, assignment_id)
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
                id: CapabilityGrantId::new(80).unwrap(),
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
                    validity,
                    delegation: DelegationLimit::none(),
                    workflow_stage: EstateWorkflowStage::Administration,
                },
                parent: None,
                status: CapabilityGrantStatus::Active,
            })
            .with_grant(notify_grant(
                81,
                self.wire_open_estate_id,
                self.wire_open_deceased_id,
            ))
            .with_grant(notify_grant(
                82,
                self.wire_reopen_estate_id,
                self.wire_reopen_deceased_id,
            ));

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
            .principal(BankPrincipalSeed::enabled(
                self.wire_open_deceased_id,
                self.wire_open_deceased_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                self.wire_reopen_deceased_id,
                self.wire_reopen_deceased_identity.external(),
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
