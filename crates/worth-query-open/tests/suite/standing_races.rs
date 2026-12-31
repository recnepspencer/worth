//! An action that decides on a principal's or a delegated grant's standing
//! decides inside its own attempt: the standing joins the attempt's read
//! set, and a grant's lapse is judged again when the commit seals. A
//! deactivation, a revocation or a lapse landing after the check but
//! before the seal makes the action run again on the new standing, which
//! refuses it, and nothing it wrote lands. Each race below lands in the
//! middle of the first attempt, on one thread, with no sleep.

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsSessionExt;

use worth_authz::{DelegationFault, Error as Refusal};
use worth_query_decl::{Ability, EntityId, PurposeId, Rights, ScopeKey, Timestamp};
use worth_query_host::{Acted, Draft, Error, Grant, GrantTarget, Home, Run, Session};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{clock, config_at, open_on, principal, text, Cad, Edit, Unit, EDITOR, VIEWER};

/// The delegated chain's own partition: no grant there opens any row the
/// action writes, so only the standing precondition can stop it.
pub(super) const LENT: GrantTarget = GrantTarget::Scope(ScopeKey::__from_raw_storage(9));
pub(super) const TTL: Duration = Duration::from_secs(10);

/// `ada` lends to `bob`, who lends on to `bot`; `bot` also holds its own
/// editor grants, so its writes are admitted whatever the chain does.
pub(super) struct Chain {
    pub(super) home: Home<Cad>,
    pub(super) time: Arc<ManualClock>,
    pub(super) bot: Session<Cad>,
    pub(super) ada: EntityId,
    pub(super) bob: EntityId,
    pub(super) leaf: Grant,
}

pub(super) fn chain(shape: impl FnOnce(Grant, Timestamp) -> Grant) -> Chain {
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let bot = principal(&home, "bot", EDITOR);
    let (ada, bob) = (
        principal(&home, "ada", VIEWER),
        principal(&home, "bob", VIEWER),
    );
    let read = Rights::of(&[Ability::Read]);
    let id = |label: &[u8]| worth_query_host::grant_named(label);
    let root = Grant::allow(id(b"root"), ada, read, LENT).delegable();
    let mid = Grant::allow(id(b"mid"), bob, read, LENT).delegable();
    let mid = mid.delegated_from(root.id());
    let leaf = Grant::allow(id(b"leaf"), bot, read, LENT).delegated_from(mid.id());
    let leaf = shape(leaf, home.clock().unwrap());
    for grant in [&root, &mid, &leaf] {
        home.govern(|tx| tx.grant(grant)).unwrap();
    }
    let bot = home.session(bot).unwrap();
    Chain {
        home,
        time,
        bot,
        ada,
        bob,
        leaf,
    }
}

pub(super) fn unit(per_metre: i64) -> Unit {
    Unit {
        code: text("mm"),
        per_metre,
        supplier: None,
    }
}

pub(super) fn landed(session: &Session<Cad>) -> bool {
    let read = session
        .record::<Unit>(&worth_query_decl::BoundedString::new("mm").unwrap())
        .unwrap();
    read.is_some()
}

/// What refused, when an authorization refused.
pub(super) fn refusal<T: std::fmt::Debug>(result: Result<T, Error>) -> Refusal {
    match result.map_err(worth_query_runtime::error_into_inner) {
        Err(worth_query_runtime::ErrorInner::Authz(refused)) => *refused,
        other => panic!("not an authorization refusal: {other:?}"),
    }
}

/// `bot` writes a unit once its leaf grant stands for `purpose`; `race`
/// lands between the check and the seal of the first attempt. Answers
/// the outcome and how many attempts ran.
fn guarded(
    c: &Chain,
    purpose: Option<PurposeId>,
    race: impl FnOnce(&Chain),
) -> (Result<(), Error>, u32) {
    let (mut race, mut runs) = (Some(race), 0);
    let bot = c.bot.principal();
    let acted = c.bot.act(Run::fresh(bot, Edit {}), |w, _| {
        runs += 1;
        w.require(worth_query_host::Precondition::GrantStands {
            subject: bot,
            target: LENT,
            grant: c.leaf.id(),
            purpose,
        })?;
        if let Some(race) = race.take() {
            race(c);
        }
        w.put_record(unit(7))
    });
    (acted.and_then(Acted::executed).map(drop), runs)
}

/// A leaf grant lapsing `TTL` from now.
pub(super) fn lapsing(grant: Grant, now: Timestamp) -> Grant {
    grant.expiring_at(now.checked_add_elapsed(TTL).unwrap())
}

fn broken_by(refused: Refusal) -> Option<DelegationFault> {
    if let Refusal::DelegationBroken { fault, .. } = refused {
        return Some(fault);
    }
    None
}

#[test]
fn a_standing_grant_admits_the_write_in_one_attempt() {
    let c = chain(|g, _| g);
    let (acted, runs) = guarded(&c, None, |_| {});
    acted.unwrap();
    assert_eq!(runs, 1);
    assert!(landed(&c.bot));
}

#[test]
fn a_revocation_landing_mid_attempt_reruns_and_refuses_the_write() {
    let c = chain(|g, _| g);
    let (acted, runs) = guarded(&c, None, |c| {
        c.home.govern(|tx| tx.revoke(LENT, c.leaf.id())).unwrap();
    });
    let withdrawn = Refusal::GrantWithdrawn {
        grant: c.leaf.id(),
        target: LENT,
    };
    assert_eq!(refusal(acted), withdrawn);
    assert_eq!(runs, 2, "the revocation conflicts the first attempt");
    assert!(!landed(&c.bot), "nothing the refused attempt wrote lands");
}

#[test]
fn a_grantor_or_grandparent_deactivated_mid_attempt_withdraws_the_loan() {
    let lenders: [(&str, fn(&Chain) -> EntityId); 2] =
        [("grantor", |c| c.bob), ("grandparent", |c| c.ada)];
    for (name, lender) in lenders {
        let c = chain(|g, _| g);
        let (acted, runs) = guarded(&c, None, |c| {
            worth_query_ops::OpsHome::new(&c.home)
                .governance()
                .deactivate_principal(lender(c))
                .unwrap();
        });
        let fault = broken_by(refusal(acted));
        assert_eq!(fault, Some(DelegationFault::GrantorSuspended), "{name}");
        assert_eq!(
            runs, 2,
            "{name}: the deactivation conflicts the first attempt"
        );
        assert!(!landed(&c.bot), "{name}");
    }
}

#[test]
fn a_grant_lapsing_before_the_seal_reruns_and_refuses_the_write() {
    let c = chain(lapsing);
    let (acted, runs) = guarded(&c, None, |c| c.time.advance(TTL).unwrap());
    assert!(matches!(refusal(acted), Refusal::GrantWithdrawn { .. }));
    assert_eq!(runs, 2, "the lapse is judged again under the writer lock");
    assert!(!landed(&c.bot));
}

/// `bot` previews a unit write behind its leaf grant; `race` runs between
/// the check and the preview's seal.
fn previewed(c: &Chain, race: impl FnOnce(&Chain)) -> Result<(), Error> {
    let bot = c.bot.principal();
    let write = |w: &mut Draft<'_, Cad, Edit>| {
        w.require(worth_query_host::Precondition::GrantStands {
            subject: bot,
            target: LENT,
            grant: c.leaf.id(),
            purpose: None,
        })?;
        race(c);
        w.put_record(unit(7))
    };
    c.bot.preview(
        worth_query_host::Run::fresh(bot, Edit {}),
        |w, _| write(w),
        |(), _| Ok(()),
    )
}

#[test]
fn a_preview_decides_grant_standing_as_its_commit_would() {
    let c = chain(lapsing);
    previewed(&c, |_| {}).unwrap();
    let lapsed = previewed(&c, |c| c.time.advance(TTL).unwrap());
    assert!(lapsed.is_err(), "a lapse before the seal is never answered");
    let withdrawn = refusal(previewed(&c, |_| {}));
    assert!(matches!(withdrawn, Refusal::GrantWithdrawn { .. }));
    assert!(!landed(&c.bot), "a preview lands nothing");
}

#[test]
fn a_grant_bound_to_a_purpose_stands_for_that_purpose_alone() {
    let (billing, audit) = (PurposeId::new(1), PurposeId::new(2));
    let c = chain(|g, _| g.for_purpose(billing));
    assert!(guarded(&c, Some(billing), |_| {}).0.is_ok());
    for other in [Some(audit), None] {
        let refused = refusal(guarded(&c, other, |_| {}).0);
        assert!(
            matches!(refused, Refusal::GrantWithdrawn { .. }),
            "{other:?}"
        );
    }
    let open = chain(|g, _| g);
    for any in [Some(billing), None] {
        assert!(guarded(&open, any, |_| {}).0.is_ok(), "{any:?}");
    }
}

#[test]
fn a_principal_deactivated_mid_attempt_reruns_and_refuses_the_write() {
    let c = chain(|g, _| g);
    let (mut runs, bot) = (0, c.bot.principal());
    let acted = c.bot.act(Run::fresh(bot, Edit {}), |w, _| {
        runs += 1;
        let bob = c.bob;
        w.require(worth_query_host::Precondition::PrincipalActive(bob))?;
        assert_eq!(bob, c.bob);
        if runs == 1 {
            worth_query_ops::OpsHome::new(&c.home)
                .governance()
                .deactivate_principal(c.bob)
                .unwrap();
        }
        w.require(worth_query_host::Precondition::PrincipalActive(c.ada))?;
        w.put_record(unit(7))
    });
    let refused = refusal(acted.and_then(Acted::executed));
    assert_eq!(refused, Refusal::PrincipalInactive { principal: c.bob });
    assert_eq!(runs, 2);
    assert!(!landed(&c.bot));
}
