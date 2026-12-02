//! Governing-institution binding for branches and environment forks:
//! - Non-default single-institution Homes (institution 42) bind BOTH branch
//!   and fork authority to that institution across Memory and Directory reopen.
//! - Reopening an existing Directory Home with an empty bootstrap seed retains
//!   institution-42 branch & fork authority when `governing_institution(42)` is
//!   explicitly bound, refuses a mismatched `governing_institution(1)` fail-closed
//!   with `GoverningInstitutionMismatch`, and fails closed (`AbilityNotDeclared`)
//!   when omitted.
//! - Multi-institution Homes (institutions 1 and 42) fail closed for whole-ledger
//!   branch and fork operations rather than falling back to institution 1, and
//!   refuse an explicit single-institution binding both on fresh open and on
//!   Directory reopen with `GoverningInstitutionMismatch`.
use bank_domain::model::{
    AccountId, BankPrincipalId, BankSnapshotVersion, EmployeeAssignmentId, EmployeeRole,
    InstitutionId,
};
use bank_domain::proposals::BankSnapshotBuilder;
use bank_server::{
    open_bank_application_home, BankAuthenticatedPrincipal, BankEmployeeAssignmentSeed,
    BankHomeOpenRefused, BankIdentityRuntime, BankIdentityRuntimeBuildError, BankPrincipalSeed,
    BankWorldSeed, BankWorldSeedDenial, LEDGER_INSTITUTION,
};
use worth_query_bank_testkit_server::facade::support::{
    authentication_configuration, local_principal, request_scope, DynamicIdentity,
};
use worth_query_host::facade::branches::{BranchAbility, BranchDenial};
use worth_query_host::facade::forks::{
    ForkAbility, ForkDenial, ForkSpec, OutboundPosture, Sandboxed,
};
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHomeCloseOptions,
};

use super::ledger::named;
mod public_home_open;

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

fn scratch(label: &str) -> std::path::PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "bank-inst-auth-{label}-{}-{unique}",
        std::process::id()
    ))
}

#[test]
fn institution_42_sandbox_fork_and_empty_seed_directory_reopen_retain_authority() {
    let inst_42 = InstitutionId::new(42).unwrap();
    let supervisor_id = BankPrincipalId::new(1).unwrap();
    let stranger_id = BankPrincipalId::new(2).unwrap();
    let cash_id = AccountId::new(901).unwrap();
    let supervisor_identity = DynamicIdentity::from_recipe("inst42-fork-supervisor");
    let stranger_identity = DynamicIdentity::from_recipe("inst42-fork-stranger");

    let seeded = || {
        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(inst_42)
            .institution_cash_account(cash_id, inst_42)
            .principal(supervisor_id)
            .principal(stranger_id)
            .build()
            .expect("institution 42 snapshot builds");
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

    let dir = scratch("inst42-empty-reopen");
    // 1. Fresh Directory Home for institution 42: supervisor creates & uses a sandbox fork,
    //    while a stranger is denied fork creation.
    let bank = open_bank_application_home(Location::Directory(dir.clone()), seeded())
        .expect("institution 42 Directory Home opens");
    let supervisor = authenticate(&bank, &supervisor_identity);
    let stranger = authenticate(&bank, &stranger_identity);
    let stranger_session = bank.branch_session(&stranger).unwrap();
    let denied = stranger_session
        .branches()
        .fork_environment(ForkSpec::sandbox("denied-fork"))
        .err();
    assert!(
        matches!(
            denied,
            Some(ForkDenial::AbilityDenied(ForkAbility::ForkEnvironment))
        ),
        "stranger must not fork institution 42: {denied:?}"
    );
    drop(stranger_session);

    let session = bank.branch_session(&supervisor).unwrap();
    let fork = session
        .branches()
        .fork_environment(ForkSpec::sandbox("inst42-sandbox").outbound(OutboundPosture::Captured))
        .expect("institution 42 supervisor creates a sandbox fork");
    let scope = request_scope();
    let fork_session = supervisor
        .fork_session(&fork, &scope)
        .expect("institution 42 supervisor opens a session inside its sandbox fork");
    assert!(fork
        .captured_outbound(&fork_session)
        .expect("captured outbound reads cleanly")
        .effects()
        .is_empty());
    drop(fork_session);
    drop(fork);
    drop(session);
    close_home(bank);

    // 2. Reopening an Institution-42 Directory with a mismatched governing
    //    institution (1) MUST be refused fail-closed, releasing Directory lock.
    let mismatched_reopen = open_bank_application_home(
        Location::Directory(dir.clone()),
        BankWorldSeed::empty().governing_institution(LEDGER_INSTITUTION),
    )
    .err();
    assert!(
        matches!(
            mismatched_reopen,
            Some(BankHomeOpenRefused::Preparation(
                BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch
                )
            ))
        ),
        "reopening institution 42 Directory with governing_institution(1) must fail closed: {mismatched_reopen:?}"
    );

    // 3. Cold Directory reopen with an EMPTY bootstrap seed + explicit
    //    `governing_institution(42)` still succeeds cleanly and retains both
    //    branch and fork authority!
    let reopened = open_bank_application_home(
        Location::Directory(dir.clone()),
        BankWorldSeed::empty().governing_institution(inst_42),
    )
    .expect("institution 42 Directory Home reopens from an empty bootstrap seed");
    let supervisor = authenticate(&reopened, &supervisor_identity);
    let session = reopened.branch_session(&supervisor).unwrap();
    let main = session.branch();
    let head = session
        .branches()
        .observe(main)
        .expect("institution 42 supervisor observes serving branch after empty-seed reopen");
    session
        .branches()
        .create_branch(main, &named("inst42-empty-seed-branch"), head.revision())
        .expect("institution 42 supervisor cuts a branch after empty-seed reopen");
    let persisted_fork = session
        .branches()
        .open_fork::<Sandboxed>("inst42-sandbox")
        .expect("institution 42 sandbox fork reopens after empty-seed reopen");
    let second_fork = session
        .branches()
        .fork_environment(
            ForkSpec::sandbox("inst42-after-reopen").outbound(OutboundPosture::Blocked),
        )
        .expect("institution 42 supervisor creates a new sandbox fork after empty-seed reopen");
    let scope = request_scope();
    let auth = supervisor.fork_auth(&scope);
    persisted_fork
        .discard(&auth)
        .map_err(|(_, denial)| denial)
        .expect("persisted fork discards cleanly");
    second_fork
        .discard(&auth)
        .map_err(|(_, denial)| denial)
        .expect("post-reopen fork discards cleanly");
    drop(session);
    close_home(reopened);

    // 4. Reopening with an UNBOUND empty bootstrap seed fails closed rather than
    //    falling back to institution 1.
    let unbound =
        open_bank_application_home(Location::Directory(dir.clone()), BankWorldSeed::empty())
            .expect("unbound empty-seed Directory Home opens with fail-closed branch posture");
    let supervisor = authenticate(&unbound, &supervisor_identity);
    let session = unbound.branch_session(&supervisor).unwrap();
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
            .fork_environment(ForkSpec::sandbox("unbound-fork"))
            .err(),
        Some(ForkDenial::AbilityNotDeclared(ForkAbility::ForkEnvironment))
    ));
    drop(session);
    close_home(unbound);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn multi_institution_homes_fail_closed_instead_of_falling_back_to_institution_1() {
    let inst_1 = LEDGER_INSTITUTION;
    let inst_42 = InstitutionId::new(42).unwrap();
    let inst1_supervisor_id = BankPrincipalId::new(1).unwrap();
    let inst42_supervisor_id = BankPrincipalId::new(2).unwrap();
    let inst1_supervisor = DynamicIdentity::from_recipe("multi-inst1-supervisor");
    let inst42_supervisor = DynamicIdentity::from_recipe("multi-inst42-supervisor");

    let build_multi_seed = || {
        let snapshot = BankSnapshotBuilder::new(BankSnapshotVersion::new(1).unwrap())
            .institution(inst_1)
            .institution(inst_42)
            .institution_cash_account(AccountId::new(100).unwrap(), inst_1)
            .institution_cash_account(AccountId::new(200).unwrap(), inst_42)
            .principal(inst1_supervisor_id)
            .principal(inst42_supervisor_id)
            .build()
            .expect("multi-institution snapshot builds");
        BankWorldSeed::new(snapshot)
            .principal(BankPrincipalSeed::enabled(
                inst1_supervisor_id,
                inst1_supervisor.external(),
            ))
            .principal(BankPrincipalSeed::enabled(
                inst42_supervisor_id,
                inst42_supervisor.external(),
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(1).unwrap(),
                inst_1,
                inst1_supervisor_id,
                EmployeeRole::Teller,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(2).unwrap(),
                inst_1,
                inst1_supervisor_id,
                EmployeeRole::Auditor,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(3).unwrap(),
                inst_42,
                inst42_supervisor_id,
                EmployeeRole::Teller,
            ))
            .employee(BankEmployeeAssignmentSeed::new(
                EmployeeAssignmentId::new(4).unwrap(),
                inst_42,
                inst42_supervisor_id,
                EmployeeRole::Auditor,
            ))
    };

    // Trying to bind one governing institution onto a multi-institution seed is refused.
    let refused = open_bank_application_home(
        Location::MemoryOnly,
        build_multi_seed().governing_institution(inst_1),
    )
    .err();
    assert!(
        matches!(
            refused,
            Some(BankHomeOpenRefused::Preparation(
                BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch
                )
            ))
        ),
        "explicit single governing institution on multi-institution seed must be refused: {refused:?}"
    );

    // Without an override, a multi-institution Home fails closed on both branch
    // and fork abilities: institution 1's supervisor cannot read or fork across
    // institution 42's ledger!
    let dir = scratch("multi-inst-fail-closed");
    for location in [Location::MemoryOnly, Location::Directory(dir.clone())] {
        let bank = open_bank_application_home(location, build_multi_seed())
            .expect("multi-institution Home opens with fail-closed branch/fork posture");
        for identity in [&inst1_supervisor, &inst42_supervisor] {
            let actor = authenticate(&bank, identity);
            let session = bank.branch_session(&actor).unwrap();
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
                    .fork_environment(ForkSpec::sandbox("cross-inst-fork"))
                    .err(),
                Some(ForkDenial::AbilityNotDeclared(ForkAbility::ForkEnvironment))
            ));
            drop(session);
        }
        close_home(bank);
    }

    // Reopening the persisted multi-institution Directory (institutions 1 & 42)
    // with `BankWorldSeed::empty().governing_institution(1)` MUST be refused
    // fail-closed rather than granting institution 1 whole-ledger authority!
    let refused_reopen = open_bank_application_home(
        Location::Directory(dir.clone()),
        BankWorldSeed::empty().governing_institution(inst_1),
    )
    .err();
    assert!(
        matches!(
            refused_reopen,
            Some(BankHomeOpenRefused::Preparation(
                BankIdentityRuntimeBuildError::WorldSeed(
                    BankWorldSeedDenial::GoverningInstitutionMismatch
                )
            ))
        ),
        "reopening multi-institution Directory with governing_institution(1) must fail closed: {refused_reopen:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
