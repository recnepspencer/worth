//! One governance transaction changes principals, memberships, grants and
//! durable records together: all of it lands or none does, and the
//! postures it moves are told. It decides on standing read through its own
//! read set, so a change landing mid-attempt runs it again on the new rows
//! with no process lock; a deadline or a grant lapse it relied on is judged
//! again under the writer lock, though it acts as the home itself.

use worth_authz::Error as Refusal;
use worth_query_host::{Error, PrincipalStatus};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::{OpsGovernanceTxExt, OpsGovernanceWriteExt};

use super::fixture::{text, GovUnit};
use super::standing_races::{chain, lapsing, refusal, LENT, TTL};

fn gov_unit(per_metre: i64) -> GovUnit {
    GovUnit {
        code: text("mm"),
        per_metre,
        supplier: None,
    }
}

fn landed(session: &worth_query_host::Session<super::fixture::Cad>) -> bool {
    session
        .record::<GovUnit>(&worth_query_decl::BoundedString::new("mm").unwrap())
        .unwrap()
        .is_some()
}

fn rate(c: &super::standing_races::Chain) -> i64 {
    let read = c
        .bot
        .record::<GovUnit>(&worth_query_decl::BoundedString::new("mm").unwrap())
        .unwrap();
    read.unwrap().decode().unwrap().per_metre
}

#[test]
fn principal_membership_and_record_land_together_and_move_postures() {
    let c = chain(|g, _| g);
    let watch = worth_query_ops::OpsHome::new(&c.home)
        .governance()
        .watch_postures()
        .unwrap();
    watch.poll().unwrap();
    let carol = c
        .home
        .govern(|g| {
            g.put_record(gov_unit(5))?;
            let carol = g.set_principal(b"carol", true)?;
            g.set_member(carol, c.bob, true)?;
            Ok::<_, Error>(carol)
        })
        .map(|(answer, _)| answer)
        .unwrap();
    assert!(landed(&c.bot), "the record landed with the governance rows");
    let governance = worth_query_ops::OpsHome::new(&c.home).governance();
    assert_eq!(
        governance.principal_status(carol).unwrap(),
        PrincipalStatus::Active
    );
    let member = c.home.session(carol).unwrap();
    assert!(
        member.pin().is_ok(),
        "carol enters MAIN through bob's grant"
    );
    let (moved, missed) = watch.poll().unwrap();
    assert!(!moved.is_empty() || missed > 0, "the posture watch is told");
}

#[test]
fn a_refused_governance_transaction_lands_nothing() {
    let c = chain(|g, _| g);
    let refused = c.home.govern(|g| {
        g.put_record(gov_unit(5))?;
        let carol = g.set_principal(b"carol", true)?;
        g.set_member(carol, c.bob, true)?;
        Err::<(), _>(Error::lease_changed())
    });
    assert!(matches!(refused, Err(ref e) if e.code() == "REL_LEASE_CHANGED"));
    assert!(!landed(&c.bot));
    let (_, carol) = worth_query_ops::OpsHome::new(&c.home)
        .governance()
        .find_principal(b"carol")
        .unwrap();
    assert_eq!(carol, PrincipalStatus::Unknown);
}

#[test]
fn a_deactivation_landing_mid_attempt_reruns_and_refuses() {
    let c = chain(|g, _| g);
    let mut seen = Vec::new();
    let refused = c.home.govern(|g| {
        let bob = g.principal_id(b"bob");
        seen.push(g.principal_status(bob)?);
        g.require(worth_query_host::Precondition::PrincipalActive(bob))?;
        if seen.len() == 1 {
            worth_query_ops::OpsHome::new(&c.home)
                .governance()
                .deactivate_principal(bob)
                .unwrap();
        }
        g.put_record(gov_unit(5))
    });
    let bob = c.bob;
    assert_eq!(
        refusal(refused),
        Refusal::PrincipalInactive { principal: bob }
    );
    let standings = [PrincipalStatus::Active, PrincipalStatus::Suspended];
    assert_eq!(
        seen, standings,
        "the read standing conflicts the first attempt"
    );
    assert!(!landed(&c.bot));
}

#[test]
fn a_record_read_mid_attempt_reruns_on_the_record_that_landed() {
    let c = chain(|g, _| g);
    c.home
        .govern(|g| g.put_record(gov_unit(1)))
        .map(|(answer, _)| answer)
        .unwrap();
    let mut seen = Vec::new();
    c.home
        .govern(|g| {
            let now = g
                .record::<GovUnit>(&worth_query_decl::BoundedString::new("mm").unwrap())?
                .expect("seeded");
            if seen.is_empty() {
                c.home
                    .govern(|g| g.put_record(gov_unit(2)))
                    .map(|(answer, _)| answer)
                    .unwrap();
            }
            seen.push(now.per_metre);
            g.put_record(gov_unit(now.per_metre + 1))
        })
        .map(|(answer, _)| answer)
        .unwrap();
    assert_eq!(seen, [1, 2], "no update is lost");
    assert_eq!(rate(&c), 3);
    c.home
        .govern(|g| {
            g.delete_record::<GovUnit>(&worth_query_decl::BoundedString::new("mm").unwrap())
        })
        .map(|(answer, _)| answer)
        .unwrap();
    assert!(!landed(&c.bot));
}

#[test]
fn a_nonce_is_spent_once_in_a_governance_transaction() {
    let c = chain(|g, _| g);
    let spend = || {
        c.home
            .govern(|g| g.spend_nonce("scim.token", b"t1"))
            .map(|(answer, _)| answer)
            .unwrap()
    };
    assert!(spend());
    assert!(!spend());
    assert!(c
        .home
        .govern(|g| g.nonce_spent("scim.token", b"t1"))
        .map(|(answer, _)| answer)
        .unwrap());
}

#[test]
fn a_deadline_passing_before_the_seal_refuses_the_home_write() {
    let c = chain(|g, _| g);
    let deadline = c.home.clock().unwrap().checked_add_elapsed(TTL).unwrap();
    let mut runs = 0;
    let refused = c.home.govern(|g| {
        runs += 1;
        g.require(worth_query_host::Precondition::Before(deadline))?;
        if runs == 1 {
            c.time.advance(TTL).unwrap();
        }
        g.put_record(gov_unit(5))
    });
    assert!(
        matches!(refused, Err(ref e) if e.code() == "REL_LEASE_CHANGED"),
        "{refused:?}"
    );
    assert_eq!(runs, 1);
    assert!(!landed(&c.bot));
}

#[test]
fn a_grant_lapsing_before_the_seal_reruns_and_refuses_the_home_write() {
    let c = chain(lapsing);
    let (bot, mut runs) = (c.bot.principal(), 0);
    let refused = c.home.govern(|g| {
        runs += 1;
        g.require(worth_query_host::Precondition::GrantStands {
            subject: bot,
            target: LENT,
            grant: c.leaf.id(),
            purpose: None,
        })?;
        if runs == 1 {
            c.time.advance(TTL).unwrap();
        }
        g.put_record(gov_unit(5))
    });
    assert!(matches!(refusal(refused), Refusal::GrantWithdrawn { .. }));
    assert_eq!(runs, 2, "the lapse is judged again under the writer lock");
    assert!(!landed(&c.bot));
}
