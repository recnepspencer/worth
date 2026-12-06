//! Onboarding and status changes through a registry declared over nominal
//! columns, each through a real Home commit.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::principal_registry::WorthQueryPrincipalRegistryRefusal as Refusal;
use worth_query_host::facade::WorthQueryHostSession;
use worth_query_host::{GlobalQueryDenial, SessionGlobalDenial};

use super::program::{identity, open, principal, StockHome, StockProgram, BOSS, CATALOG};
use super::schema::{accounts, StockSchema};

type Session<'home> = WorthQueryHostSession<'home, StockSchema, StockProgram>;
type RunDenial = SessionGlobalDenial;

fn session<'home>(
    home: &'home StockHome,
    clock: &WorthQueryAdmissionClock,
    subject: &str,
) -> Session<'home> {
    home.session(principal(home, clock, subject))
}

fn onboard(actor: &Session<'_>, subject: &str, clerk: u64) -> Result<(), RunDenial> {
    let global = actor.global();
    let action = accounts::OnboardPrincipal {
        directory: CATALOG.to_owned(),
        identity: identity(subject),
        principal: clerk,
    }
    .action(&global)?;
    global.run(action).map(drop)
}

fn set_status(actor: &Session<'_>, subject: &str, enabled: bool) -> Result<(), RunDenial> {
    let global = actor.global();
    let action = accounts::SetPrincipalStatus {
        directory: CATALOG.to_owned(),
        identity: identity(subject),
        enabled,
    }
    .action(&global)?;
    global.run(action).map(drop)
}

fn refusal(denial: RunDenial) -> Option<Refusal> {
    match denial {
        RunDenial::Operation(GlobalQueryDenial::Registry(cause)) => Some(cause),
        _ => None,
    }
}

/// A clerk onboarded through the nominal columns is enrolled in the catalog,
/// so it may onboard others, until its account is disabled.
#[test]
fn a_clerk_onboarded_through_nominal_columns_acts_until_disabled() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&clock, None, true);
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
    let home = open(&clock, None, true);
    let boss = session(&home, &clock, BOSS.0);
    onboard(&boss, "newbie", 2).expect("the boss onboards newbie");
    let before = boss.global().snapshot().unwrap().rev();

    let again = onboard(&boss, "newbie", 5).expect_err("an onboarded identity");
    assert_eq!(refusal(again), Some(Refusal::IdentityAlreadyOnboarded));
    let taken = onboard(&boss, "other", BOSS.1).expect_err("a held clerk id");
    assert_eq!(refusal(taken), Some(Refusal::PrincipalIdentityTaken));
    let unknown = set_status(&boss, "stranger", false).expect_err("an unknown identity");
    assert_eq!(refusal(unknown), Some(Refusal::IdentityNotOnboarded));
    assert_eq!(boss.global().snapshot().unwrap().rev(), before);
}
