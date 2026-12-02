//! Onboarding and status changes through a registry declared over nominal
//! columns, each through a real Home commit.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;
use worth_query_host::facade::principal_registry::WorthQueryPrincipalRegistryRefusal as Refusal;
use worth_query_host::facade::{WorthQueryHostSession, WorthQuerySessionRunDenial};

use super::program::{identity, open, principal, StockHome, StockProgram, BOSS, CATALOG};
use super::schema::{accounts, StockSchema};

type Session<'home> = WorthQueryHostSession<'home, StockSchema, StockProgram>;
type RunDenial = WorthQuerySessionRunDenial<WorthQueryOperationBodyDenial>;

fn session<'home>(
    home: &'home StockHome,
    clock: &WorthQueryAdmissionClock,
    subject: &str,
) -> Session<'home> {
    home.session(principal(home, clock, subject))
}

fn onboard(actor: &Session<'_>, subject: &str, clerk: u64) -> Result<(), RunDenial> {
    actor
        .run(accounts::OnboardPrincipal {
            directory: CATALOG.to_owned(),
            identity: identity(subject),
            principal: clerk,
        })
        .map(drop)
}

fn set_status(actor: &Session<'_>, subject: &str, enabled: bool) -> Result<(), RunDenial> {
    actor
        .run(accounts::SetPrincipalStatus {
            directory: CATALOG.to_owned(),
            identity: identity(subject),
            enabled,
        })
        .map(drop)
}

fn refusal(denial: RunDenial) -> Option<Refusal> {
    Refusal::of(&denial.domain_refusal()?)
}

/// A clerk onboarded through the nominal columns is enrolled in the catalog,
/// so it may onboard others, until its account is disabled.
#[test]
fn a_clerk_onboarded_through_nominal_columns_acts_until_disabled() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&clock);
    let boss = session(&home, &clock, BOSS.0);
    let newbie = session(&home, &clock, "newbie");
    onboard(&newbie, "third", 3).expect_err("an unmapped identity may not onboard");

    onboard(&boss, "newbie", 2).expect("the boss onboards newbie");
    onboard(&newbie, "third", 3).expect("newbie joined the catalog and onboards");

    set_status(&boss, "newbie", false).expect("the boss disables newbie");
    onboard(&newbie, "fourth", 4).expect_err("a disabled clerk no longer acts");
    set_status(&boss, "newbie", true).expect("the boss enables newbie again");
    onboard(&newbie, "fourth", 4).expect("an enabled clerk acts again");
}

/// The account's identity and the principal's nominal identity column are
/// each refused when already held.
#[test]
fn a_held_identity_or_clerk_id_refuses_onboarding_before_any_effect() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&clock);
    let boss = session(&home, &clock, BOSS.0);
    onboard(&boss, "newbie", 2).expect("the boss onboards newbie");
    let before = home.committed_basis_version();

    let again = onboard(&boss, "newbie", 5).expect_err("an onboarded identity");
    assert_eq!(refusal(again), Some(Refusal::IdentityAlreadyOnboarded));
    let taken = onboard(&boss, "other", BOSS.1).expect_err("a held clerk id");
    assert_eq!(refusal(taken), Some(Refusal::PrincipalIdentityTaken));
    let unknown = set_status(&boss, "stranger", false).expect_err("an unknown identity");
    assert_eq!(refusal(unknown), Some(Refusal::IdentityNotOnboarded));
    assert!(!home.committed_basis_version().changed_since(before));
}
