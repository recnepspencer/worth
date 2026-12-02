//! A protected serving ledger takes no direct posting and advances only by a
//! merge an auditor lands. Only an auditor changes the rules.
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchProtection, MergeOutcome, PreviewOutcome,
};

use super::ledger::*;

fn protect(ledger: &Ledger) {
    let supervisor = ledger.principal(SUPERVISOR);
    let session = ledger.bank.branch_session(&supervisor).unwrap();
    let rules = BranchProtection::protected()
        .forbid_direct_writes()
        .require_merge_ability();
    let set = session
        .branches()
        .set_protection(session.branch(), rules)
        .expect("an auditor protects the serving ledger");
    assert_eq!(set.rules, rules);
}

/// `who` previews the draft into the serving ledger and merges what it saw.
fn merge(ledger: &Ledger, who: usize, draft: &str) -> Result<MergeOutcome, BranchDenial> {
    let principal = ledger.principal(who);
    let session = ledger.bank.branch_session(&principal).unwrap();
    let branches = session.branches();
    let main = session.branch();
    let draft = branches
        .resolve_ref(&worth_query_host::facade::branches::RefSpec::Branch(named(
            draft,
        )))?
        .branch();
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, draft)? else {
        panic!("the preview decides");
    };
    branches.merge(main, draft, &preview.review().expect("a whole preview"))
}

#[test]
fn a_protected_ledger_refuses_direct_postings_and_advances_by_an_auditor_merge() {
    on_each_medium("protected-main", |ledger| {
        let draft = ledger.cut("draft");
        protect(&ledger);
        let owner = ledger.owner_account;
        let direct = ledger.withdraw(owner, 700, "direct", None);
        assert!(
            matches!(&direct, Posted::Refused(cause) if cause.contains("Protection")),
            "{direct:?}"
        );
        assert_eq!(
            ledger.withdraw(owner, 700, "on-draft", Some(draft)),
            Posted::Committed
        );

        let ledger = ledger.reopened();
        let again = ledger.withdraw(owner, 700, "direct-again", None);
        assert!(
            matches!(&again, Posted::Refused(cause) if cause.contains("Protection")),
            "the rules outlive a reopen: {again:?}"
        );
        let teller = merge(&ledger, TELLER, "draft");
        assert!(
            matches!(teller, Err(BranchDenial::RebacReachInsufficient)),
            "{teller:?}"
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING);

        let merged = merge(&ledger, SUPERVISOR, "draft").expect("an auditor merges");
        assert!(matches!(merged, MergeOutcome::Merged { .. }), "{merged:?}");
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 700);
    });
}

#[test]
fn only_an_auditor_changes_the_serving_ledgers_protection() {
    on_each_medium("protection-rules", |ledger| {
        for who in [TELLER, OWNER, STRANGER] {
            let principal = ledger.principal(who);
            let session = ledger.bank.branch_session(&principal).unwrap();
            let refused = session.branches().set_protection(
                session.branch(),
                BranchProtection::protected().forbid_direct_writes(),
            );
            assert!(
                matches!(
                    refused,
                    Err(BranchDenial::AbilityDenied(
                        BranchAbility::AdministerBranchProtection
                    ))
                ),
                "{refused:?}"
            );
        }
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 100, "still-open", None),
            Posted::Committed
        );
    });
}

#[test]
fn a_home_installed_for_a_non_default_institution_is_governed_by_that_institution_across_reopen() {
    use bank_domain::model::{
        AccountId, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId, EmployeeRole,
        InstitutionId,
    };
    use bank_domain::proposals::BankSnapshotBuilder;
    use bank_server::{
        open_bank_application_home, serving_ledger_protection, BankEmployeeAssignmentSeed,
        BankPrincipalSeed, BankWorldSeed,
    };
    use worth_query_bank_testkit_server::facade::support::{
        authentication_configuration, local_principal, request_scope, DynamicIdentity,
    };
    use worth_query_host::facade::{
        WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
    };

    let custom_institution = InstitutionId::new(42).unwrap();
    let supervisor_id = BankPrincipalId::new(1).unwrap();
    let stranger_id = BankPrincipalId::new(2).unwrap();
    let cash_id = AccountId::new(900).unwrap();
    let supervisor_identity = DynamicIdentity::from_recipe("custom-inst-supervisor");
    let stranger_identity = DynamicIdentity::from_recipe("custom-inst-stranger");

    let build_seed = || {
        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(custom_institution)
            .institution_cash_account(cash_id, custom_institution)
            .principal(supervisor_id)
            .principal(stranger_id)
            .build()
            .expect("custom institution snapshot builds");
        BankWorldSeed::new(snapshot)
            .principal(BankPrincipalSeed::enabled(
                supervisor_id,
                supervisor_identity.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                stranger_id,
                stranger_identity.external(),
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(1).unwrap(),
                custom_institution,
                supervisor_id,
                EmployeeRole::Teller,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(2).unwrap(),
                custom_institution,
                supervisor_id,
                EmployeeRole::Auditor,
            ))
    };

    let authenticate = |bank: &bank_server::BankIdentityRuntime, identity: &DynamicIdentity| {
        let boundary = bank
            .admit_authentication_adapter(authentication_configuration(), local_principal(identity))
            .expect("adapter admits");
        bank.authenticate_local(&boundary, &request_scope())
            .expect("principal authenticates")
    };

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("bank-custom-inst-{}-{unique}", std::process::id()));

    for location in [Location::MemoryOnly, Location::Directory(dir.clone())] {
        let durable = matches!(location, Location::Directory(_));
        let bank = open_bank_application_home(location, build_seed())
            .expect("non-default institution Home opens with installed branch authority");
        let supervisor = authenticate(&bank, &supervisor_identity);
        let stranger = authenticate(&bank, &stranger_identity);
        let session = bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        let head = session.branches().observe(main).unwrap();
        session
            .branches()
            .create_branch(main, &named("inst42-draft"), head.revision())
            .expect("institution 42 supervisor cuts a branch");
        session
            .branches()
            .set_protection(main, serving_ledger_protection())
            .expect("institution 42 auditor protects the ledger");
        drop(session);
        let stranger_session = bank.branch_session(&stranger).unwrap();
        assert!(matches!(
            stranger_session.branches().observe(main),
            Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches))
        ));
        drop(stranger_session);

        if durable {
            let home = bank.into_home().ok().expect("Home custody");
            let policy = home
                .runtime()
                .runtime()
                .installed_execution_policy()
                .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
            let scope = request_scope();
            home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
                .expect("closes cleanly")
                .reclaim();
            let reopened =
                open_bank_application_home(Location::Directory(dir.clone()), build_seed())
                    .expect("reopens with installed branch authority");
            let supervisor = authenticate(&reopened, &supervisor_identity);
            let session = reopened.branch_session(&supervisor).unwrap();
            let main = session.branch();
            let head = session.branches().observe(main).unwrap();
            session
                .branches()
                .create_branch(main, &named("inst42-after-reopen"), head.revision())
                .expect("installed branch authority persists across reopen");
            drop(session);
            let home = reopened.into_home().ok().expect("Home custody");
            let scope = request_scope();
            home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
                .expect("closes cleanly")
                .reclaim();
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
