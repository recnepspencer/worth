//! Directory-Home admission for handlers that emit `AccountActivityEffect`:
//! both `SendMoney` and `DisburseEstate` declare `Capability::ExternalEmission`
//! alongside `Capability::RelationalMutation`, so they commit cleanly on a
//! durable Directory Home and survive cold close and reopen.
use std::num::NonZeroUsize;
use std::path::PathBuf;

use bank_domain::estate::{
    BankEstateWorld, BranchId, CapabilityGrantId, CapabilityGrantStatus, CapabilityValidity,
    DeathNoticeId, DeathNoticeStatus, DelegationLimit, EstateAction, EstateBranch,
    EstateCapabilityGrant, EstateCapabilityOperation, EstateCapabilityPurpose,
    EstateCapabilityScope, EstateCase, EstateCaseId, EstateCaseStatus, EstateDeathNotice,
    EstateDisbursement, EstateEmployeeAssignment, EstateLegalAuthority, EstateMoment,
    EstatePosting, EstateWorkflowStage, LegalAuthorityId, LegalAuthorityKind,
};
use bank_domain::model::{
    AccountId, AccountName, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId,
    EmployeeRole, Money, SignedMoney,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_domain::queries;
use bank_domain::schema::{AccountStatus, DisburseEstate, SendMoney};
use bank_server::{
    mutations, open_bank_application_home, BankAuthenticatedPrincipal, BankEmployeeAssignmentSeed,
    BankIdentityRuntime, BankMutationControls, BankPrincipalSeed, BankReadControls, BankWorldSeed,
    LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::ordinary_reads::fixture::proposals::{
    create_personal, fund, key,
};
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance as Advance;
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
};

fn authenticate(
    bank: &BankIdentityRuntime,
    identity: &DynamicIdentity,
) -> BankAuthenticatedPrincipal {
    let boundary = bank
        .admit_authentication_adapter(authentication_configuration(), local_principal(identity))
        .expect("adapter admits");
    bank.authenticate_local(&boundary, &request_scope())
        .expect("principal authenticates")
}

fn balance(
    bank: &BankIdentityRuntime,
    actor: &BankAuthenticatedPrincipal,
    account: AccountId,
) -> i64 {
    let controls = BankReadControls::current(request_scope(), 1).unwrap();
    let published = bank
        .query(queries::account_summary(account))
        .as_principal(actor)
        .controls(controls)
        .execute()
        .expect("account summary reads");
    published.into_rows()[0].current_balance().minor_units()
}

fn close_home(bank: BankIdentityRuntime) {
    let home = bank.into_home().ok().expect("Home custody");
    let policy = home
        .runtime()
        .runtime()
        .installed_execution_policy()
        .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    let scope = request_scope();
    home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
        .expect("Home closes cleanly")
        .reclaim();
}

fn scratch(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "bank-durable-emit-{label}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn send_money_and_disburse_estate_commit_cleanly_on_a_directory_home() {
    let deceased_id = BankPrincipalId::new(1).unwrap();
    let beneficiary_id = BankPrincipalId::new(2).unwrap();
    let specialist_id = BankPrincipalId::new(3).unwrap();
    let executor_id = BankPrincipalId::new(4).unwrap();

    let cash_account = AccountId::new(100).unwrap();
    let estate_account = AccountId::new(203).unwrap();

    let branch_id = BranchId::new(20).unwrap();
    let estate_id = EstateCaseId::new(30).unwrap();
    let notice_id = DeathNoticeId::new(40).unwrap();
    let authority_id = LegalAuthorityId::new(50).unwrap();
    let assignment_id = EmployeeAssignmentId::new(70).unwrap();
    let disburse_grant_id = CapabilityGrantId::new(80).unwrap();

    let deceased_identity = DynamicIdentity::from_recipe("durable-emit-deceased");
    let beneficiary_identity = DynamicIdentity::from_recipe("durable-emit-beneficiary");
    let specialist_identity = DynamicIdentity::from_recipe("durable-emit-specialist");
    let executor_identity = DynamicIdentity::from_recipe("durable-emit-executor");

    let build_seed = || {
        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(LEDGER_INSTITUTION)
            .institution_cash_account(cash_account, LEDGER_INSTITUTION)
            .principal(deceased_id)
            .principal(beneficiary_id)
            .principal(specialist_id)
            .principal(executor_id)
            .personal_account(
                estate_account,
                LEDGER_INSTITUTION,
                deceased_id,
                AccountName::new("Estate Source").unwrap(),
                AccountStatus::Open,
            )
            .build()
            .expect("snapshot builds");
        let snapshot = create_personal(snapshot, beneficiary_id, "Sender", "sender-acct");
        let snapshot = create_personal(snapshot, executor_id, "Recipient", "recipient-acct");
        let sender_account = snapshot.primary_account(beneficiary_id).unwrap();
        let recipient_account = snapshot.primary_account(executor_id).unwrap();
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
            estate_account,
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
                subject: deceased_id,
                status: DeathNoticeStatus::Verified,
            })
            .with_case(EstateCase {
                id: estate_id,
                institution: LEDGER_INSTITUTION,
                branch: branch_id,
                deceased: deceased_id,
                account: estate_account,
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
            .with_estate_assignment(estate_id, assignment_id)
            .with_legal_authority(EstateLegalAuthority {
                id: authority_id,
                estate: estate_id,
                holder: executor_id,
                kind: LegalAuthorityKind::CourtAppointment,
                recognized: true,
            })
            .with_executor(estate_id, executor_id)
            .with_beneficiary(estate_id, beneficiary_id)
            .with_joint_owner(sender_account, beneficiary_id)
            .with_grant(EstateCapabilityGrant {
                id: disburse_grant_id,
                grantor: deceased_id,
                grantee: specialist_id,
                scope: EstateCapabilityScope {
                    account: Some(estate_account),
                    estate: estate_id,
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
                deceased_id,
                deceased_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                beneficiary_id,
                beneficiary_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                specialist_id,
                specialist_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                executor_id,
                executor_identity.external(),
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
    };

    let dir = scratch("send-and-disburse");
    let (seed, sender_account, recipient_account) = build_seed();
    let bank = open_bank_application_home(Location::Directory(dir.clone()), seed)
        .expect("Directory Home opens");

    // 1. SendMoney commits cleanly on Directory Home (with ExternalEmission declared).
    let sender = authenticate(&bank, &beneficiary_identity);
    let scope = request_scope();
    let send_op = bank
        .mutate(mutations::send_money(SendMoney {
            from: sender_account,
            recipient: executor_id,
            amount: Money::from_minor(1_250).unwrap(),
        }))
        .as_principal(&sender)
        .controls(BankMutationControls::new(scope.clone(), key("dir-send")))
        .retain_operation()
        .expect("send_money constructs on Directory Home");
    let send_req = bank.request(&sender, &scope);
    let Advance::Completed(done) = send_op.advance(&send_req, NonZeroUsize::new(20_000)) else {
        panic!("send_money commits cleanly on Directory Home");
    };
    done.close(&send_req)
        .unwrap_or_else(|(_, cause)| panic!("send_money closes cleanly: {cause:?}"));

    // 2. DisburseEstate declares ExternalEmission alongside RelationalMutation:
    //    it commits cleanly on an in-memory Home, and on a Directory Home it is
    //    never refused for `UndeclaredSupplierCapabilities` (only reaching the
    //    declared `Compensatable` aftermath gate `UnsupportedCorrectionCompensation`).
    let specialist = authenticate(&bank, &specialist_identity);
    let scope = request_scope();
    let disburse_intent =
        DisburseEstate::try_from(EstateAction::DisburseEstate(EstateDisbursement {
            estate: estate_id,
            source_account: estate_account,
            destination_account: sender_account,
            beneficiary: beneficiary_id,
            amount: Money::from_minor(750).unwrap(),
            postings: [
                EstatePosting {
                    account: estate_account,
                    amount: SignedMoney::from_minor(-750),
                },
                EstatePosting {
                    account: sender_account,
                    amount: SignedMoney::from_minor(750),
                },
            ],
        }))
        .expect("disburse_estate intent");
    let disburse_op = bank
        .mutate(mutations::disburse_estate(disburse_intent.clone()))
        .as_principal(&specialist)
        .controls(BankMutationControls::new(
            scope.clone(),
            key("dir-disburse"),
        ))
        .retain_operation()
        .expect("disburse_estate constructs on Directory Home");
    let disburse_req = bank.request(&specialist, &scope);
    match disburse_op.advance(&disburse_req) {
        Advance::Refused { operation, denial } => {
            operation
                .close(&disburse_req)
                .unwrap_or_else(|(_, cause)| panic!("refused disburse closes: {cause:?}"));
            let rendered = format!("{denial:?}");
            assert!(
                rendered.contains("UnsupportedCorrectionCompensation")
                    && !rendered.contains("UndeclaredSupplierCapabilities"),
                "disburse_estate must not fail supplier capability admission: {rendered}"
            );
        }
        Advance::Completed(done) => {
            done.close_with_evidence(&disburse_req)
                .unwrap_or_else(|(_, cause)| panic!("disburse_estate closes cleanly: {cause:?}"));
        }
        Advance::Terminal(stopped) => panic!(
            "unexpected terminal disburse_estate outcome: admission={:?}, outcome={:?}",
            stopped.native_admission_denial(),
            stopped.native_outcome()
        ),
        Advance::Progress(_) => panic!("disburse_estate settles in one advance"),
    }
    close_home(bank);

    // 3. Reopen the Directory Home and verify SendMoney persisted durably.
    let (seed, _, _) = build_seed();
    let reopened = open_bank_application_home(Location::Directory(dir.clone()), seed)
        .expect("Directory Home reopens");
    let sender = authenticate(&reopened, &beneficiary_identity);
    let executor = authenticate(&reopened, &executor_identity);
    assert_eq!(balance(&reopened, &sender, sender_account), 5_000 - 1_250);
    assert_eq!(balance(&reopened, &executor, recipient_account), 1_250);
    close_home(reopened);
    let _ = std::fs::remove_dir_all(dir);

    // 4. Verify DisburseEstate commits cleanly on a Memory Home with its declared
    //    ExternalEmission capability.
    let (mem_seed, mem_sender, _) = build_seed();
    let memory =
        open_bank_application_home(Location::MemoryOnly, mem_seed).expect("Memory Home opens");
    let mem_specialist = authenticate(&memory, &specialist_identity);
    let scope = request_scope();
    let mem_op = memory
        .mutate(mutations::disburse_estate(disburse_intent))
        .as_principal(&mem_specialist)
        .controls(BankMutationControls::new(
            scope.clone(),
            key("mem-disburse"),
        ))
        .retain_operation()
        .expect("disburse_estate constructs on Memory Home");
    let mem_req = memory.request(&mem_specialist, &scope);
    let Advance::Completed(done) = mem_op.advance(&mem_req) else {
        panic!("disburse_estate commits cleanly on Memory Home");
    };
    done.close_with_evidence(&mem_req)
        .unwrap_or_else(|(_, cause)| panic!("memory disburse_estate closes: {cause:?}"));
    let mem_beneficiary = authenticate(&memory, &beneficiary_identity);
    let mem_deceased = authenticate(&memory, &deceased_identity);
    assert_eq!(balance(&memory, &mem_beneficiary, mem_sender), 5_000 + 750);
    assert_eq!(balance(&memory, &mem_deceased, estate_account), 4_000 - 750);
    close_home(memory);
}
