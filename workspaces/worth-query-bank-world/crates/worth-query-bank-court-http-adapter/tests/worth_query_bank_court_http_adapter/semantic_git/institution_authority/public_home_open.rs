//! Proves the public `bank_application_home` open path itself enforces
//! stored governing-institution verification on Directory reopens, so callers
//! cannot bypass the check that previously ran only in the attachment wrapper.
use bank_domain::model::{
    AccountId, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId, EmployeeRole,
    InstitutionId,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_server::{
    bank_application_home, BankEmployeeAssignmentSeed, BankHomeOpenRefused, BankHomeRuntime,
    BankIdentityRuntimeBuildError, BankPrincipalSeed, BankWorldSeed, BankWorldSeedDenial,
    LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::branches::{BranchAbility, BranchDenial};
use worth_query_host::facade::forks::{ForkAbility, ForkDenial, ForkSpec, OutboundPosture};
use worth_query_host::facade::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation as Location,
    WorthQueryHomeCloseOptions,
};

use super::scratch;

fn close_raw_home(
    home: WorthQueryApplicationHome<bank_domain::schema::BankSchema, bank_server::BankApplication>,
) {
    let policy = home
        .runtime()
        .runtime()
        .installed_execution_policy()
        .unwrap_or(worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY);
    let scope = request_scope();
    home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &scope))
        .expect("raw Bank Home closes cleanly")
        .reclaim();
}

#[test]
fn public_bank_application_home_enforces_stored_institution_on_directory_reopen() {
    let inst_42 = InstitutionId::new(42).unwrap();
    let supervisor_id = BankPrincipalId::new(1).unwrap();
    let supervisor_identity = DynamicIdentity::from_recipe("public-home-inst42-supervisor");
    let seeded_42 = || {
        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(inst_42)
            .institution_cash_account(AccountId::new(901).unwrap(), inst_42)
            .principal(supervisor_id)
            .build()
            .expect("institution 42 snapshot builds");
        BankWorldSeed::new(snapshot)
            .principal(BankPrincipalSeed::enabled(
                supervisor_id,
                supervisor_identity.external(),
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(1).unwrap(),
                inst_42,
                supervisor_id,
                EmployeeRole::Teller,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(2).unwrap(),
                inst_42,
                supervisor_id,
                EmployeeRole::Auditor,
            ))
    };

    let dir = scratch("public-home-inst42");
    let fresh = bank_application_home(Location::Directory(dir.clone()), seeded_42())
        .expect("public recipe builds")
        .open()
        .expect("fresh institution 42 Home opens directly");
    close_raw_home(fresh);

    // 1. Mismatched governing_institution(1) on an institution-42 Directory MUST
    //    be refused by `bank_application_home(...).open()` itself and release lock.
    let mismatched = bank_application_home(
        Location::Directory(dir.clone()),
        BankWorldSeed::empty().governing_institution(LEDGER_INSTITUTION),
    )
    .expect("empty seed with institution 1 builds request")
    .open()
    .err();
    assert!(
        matches!(
            mismatched,
            Some(BankHomeOpenRefused::Preparation(
                BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch
                )
            ))
        ),
        "public bank_application_home must refuse mismatched institution 1 reopen: {mismatched:?}"
    );

    // 2. Unbound empty seed opens fail-closed with no branch or fork abilities.
    let unbound = bank_application_home(Location::Directory(dir.clone()), BankWorldSeed::empty())
        .expect("unbound empty seed builds request")
        .open()
        .expect("unbound empty seed opens with fail-closed branch posture");
    {
        let session = unbound
            .local_session(
                local_principal(&supervisor_identity),
                unbound
                    .runtime()
                    .runtime()
                    .runtime_clock()
                    .admission_clock(),
            )
            .expect("local session opens");
        let main = session.branch();
        assert!(matches!(
            session.branches().observe(main),
            Err(BranchDenial::AbilityNotDeclared(
                BranchAbility::ReadBranches
            ))
        ));
        assert!(matches!(
            session
                .branches()
                .fork_environment(ForkSpec::sandbox("public-unbound-fork"))
                .err(),
            Some(ForkDenial::AbilityNotDeclared(ForkAbility::ForkEnvironment))
        ));
    }
    close_raw_home(unbound);

    // 3. Matching `governing_institution(42)` succeeds and retains authority.
    let matched = bank_application_home(
        Location::Directory(dir.clone()),
        BankWorldSeed::empty().governing_institution(inst_42),
    )
    .expect("matched empty seed builds request")
    .open()
    .expect("matched institution 42 Home reopens directly");
    {
        let bank = BankHomeRuntime::attach(matched.runtime()).expect("home runtime attaches");
        let adapter = bank
            .admit_authentication_adapter(
                authentication_configuration(),
                local_principal(&supervisor_identity),
            )
            .expect("adapter admits");
        let principal = bank
            .authenticate_local(&adapter, &request_scope())
            .expect("supervisor authenticates");
        let session = matched
            .local_session(
                local_principal(&supervisor_identity),
                matched
                    .runtime()
                    .runtime()
                    .runtime_clock()
                    .admission_clock(),
            )
            .expect("local session opens");
        let main = session.branch();
        session
            .branches()
            .observe(main)
            .expect("matched institution 42 supervisor observes serving branch");
        let fork = session
            .branches()
            .fork_environment(
                ForkSpec::sandbox("public-matched-fork").outbound(OutboundPosture::Blocked),
            )
            .expect("matched institution 42 supervisor creates sandbox fork");
        let scope = request_scope();
        let auth = principal.fork_auth(&scope);
        fork.discard(&auth)
            .map_err(|(_, denial)| denial)
            .expect("fork discards cleanly");
    }
    close_raw_home(matched);
    let _ = std::fs::remove_dir_all(dir);

    // 4. Multi-institution Directory (1 & 42) reopened directly with
    //    `governing_institution(1)` MUST be refused by `bank_application_home`.
    let multi_dir = scratch("public-home-multi-inst");
    let multi_snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
        .institution(LEDGER_INSTITUTION)
        .institution(inst_42)
        .institution_cash_account(AccountId::new(100).unwrap(), LEDGER_INSTITUTION)
        .institution_cash_account(AccountId::new(200).unwrap(), inst_42)
        .principal(supervisor_id)
        .build()
        .expect("multi-institution snapshot builds");
    let multi_seed = BankWorldSeed::new(multi_snapshot).principal(BankPrincipalSeed::enabled(
        supervisor_id,
        supervisor_identity.external(),
    ));
    let multi_home = bank_application_home(Location::Directory(multi_dir.clone()), multi_seed)
        .expect("multi-institution recipe builds")
        .open()
        .expect("multi-institution Home opens");
    close_raw_home(multi_home);

    let multi_refused = bank_application_home(
        Location::Directory(multi_dir.clone()),
        BankWorldSeed::empty().governing_institution(LEDGER_INSTITUTION),
    )
    .expect("empty seed with institution 1 builds request")
    .open()
    .err();
    assert!(
        matches!(
            multi_refused,
            Some(BankHomeOpenRefused::Preparation(
                BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch
                )
            ))
        ),
        "public bank_application_home must refuse single-institution reopen of multi-institution Directory: {multi_refused:?}"
    );
    let _ = std::fs::remove_dir_all(multi_dir);
}
