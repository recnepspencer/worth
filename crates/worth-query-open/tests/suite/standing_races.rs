//! An action that decides on a principal's or a delegated grant's standing
//! decides inside its own attempt: the standing joins the attempt's read
//! set, and a grant's lapse is judged again when the commit seals. A
//! deactivation, a revocation or a lapse landing after the check but
//! before the seal makes the action run again on the new standing, which
//! refuses it, and nothing it wrote lands. Each race below lands in the
//! middle of the first attempt, on one thread, with no sleep.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsSessionExt;

use worth_authz::{DelegationFault, Error as Refusal};
use worth_query_decl::{Ability, EntityId, PurposeId, Rights, ScopeKey, Timestamp};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Home, Run, Session};
use worth_query_open::{ManualClock, RamDisk, RamMedia};

use super::fixture::{
    clock, config_at, open_on_with_hooks, principal, text, Cad, CadHooks, StandingCheck,
    StandingOp, Unit, EDITOR, VIEWER,
};

/// The delegated chain's own partition: no grant there opens any row the
/// action writes, so only the standing precondition can stop it.
pub(super) const LENT_RAW: u64 = 9;
pub(super) const LENT: GrantTarget = GrantTarget::Scope(ScopeKey::__from_raw_storage(LENT_RAW));
pub(super) const TTL: Duration = Duration::from_secs(10);

/// `ada` lends to `bob`, who lends on to `bot`; `bot` also holds its own
/// editor grants, so its writes are admitted whatever the chain does.
pub(super) struct Chain {
    pub(super) hooks: CadHooks,
    pub(super) home: Home<Cad>,
    pub(super) time: Arc<ManualClock>,
    pub(super) bot: Session<Cad>,
    pub(super) ada: EntityId,
    pub(super) bob: EntityId,
    pub(super) leaf: Grant,
}

pub(super) fn chain(shape: impl FnOnce(Grant, Timestamp) -> Grant) -> Chain {
    let time = clock();
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
        hooks.clone(),
    );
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
        hooks,
        home,
        time,
        bot,
        ada,
        bob,
        leaf,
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
    race: impl Fn() + Send + Sync + 'static,
) -> (Result<(), Error>, u32) {
    let bot = c.bot.principal();
    c.hooks.arm_step(move |attempt| {
        if attempt == 1 {
            race();
        }
    });
    let acted = c.bot.act(Run::fresh(StandingCheck {
        op: StandingOp::GrantStandsAndPutUnit {
            subject: bot,
            target_scope: LENT_RAW,
            grant_label: text("leaf"),
            purpose: purpose.map(|p| p.get()),
        },
    }));
    let runs = c.hooks.step_attempts.load(Ordering::SeqCst) as u32;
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
    let (acted, runs) = guarded(&c, None, || {});
    acted.unwrap();
    assert_eq!(runs, 1);
    assert!(landed(&c.bot));
}

#[test]
fn a_revocation_landing_mid_attempt_reruns_and_refuses_the_write() {
    let c = chain(|g, _| g);
    let home = c.home.clone();
    let leaf_id = c.leaf.id();
    let (acted, runs) = guarded(&c, None, move || {
        home.govern(|tx| tx.revoke(LENT, leaf_id)).unwrap();
    });
    let withdrawn = Refusal::GrantWithdrawn {
        grant: c.leaf.id(),
        target: LENT,
    };
    assert_eq!(refusal(acted), withdrawn);
    assert_eq!(runs, 1, "second attempt fails before firing hook");
    assert!(!landed(&c.bot), "nothing the refused attempt wrote lands");
}

#[test]
fn a_grantor_or_grandparent_deactivated_mid_attempt_withdraws_the_loan() {
    let lenders: [(&str, fn(&Chain) -> EntityId); 2] =
        [("grantor", |c| c.bob), ("grandparent", |c| c.ada)];
    for (name, lender) in lenders {
        let c = chain(|g, _| g);
        let home = c.home.clone();
        let target = lender(&c);
        let (acted, runs) = guarded(&c, None, move || {
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .deactivate_principal(target)
                .unwrap();
        });
        let fault = broken_by(refusal(acted));
        assert_eq!(fault, Some(DelegationFault::GrantorSuspended), "{name}");
        assert_eq!(runs, 1, "{name}: second attempt fails at require()");
        assert!(!landed(&c.bot), "{name}");
    }
}

#[test]
fn a_grant_lapsing_before_the_seal_reruns_and_refuses_the_write() {
    let c = chain(lapsing);
    let time = c.time.clone();
    let (acted, runs) = guarded(&c, None, move || time.advance(TTL).unwrap());
    assert!(matches!(refusal(acted), Refusal::GrantWithdrawn { .. }));
    assert_eq!(runs, 1, "second attempt fails at require()");
    assert!(!landed(&c.bot));
}

/// `bot` previews a unit write behind its leaf grant; `race` runs between
/// the check and the preview's seal.
fn previewed(c: &Chain, race: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
    let bot = c.bot.principal();
    c.hooks.arm_step(move |attempt| {
        if attempt == 1 {
            race();
        }
    });
    c.bot.preview(
        worth_query_host::Run::fresh(StandingCheck {
            op: StandingOp::GrantStandsAndPutUnit {
                subject: bot,
                target_scope: LENT_RAW,
                grant_label: text("leaf"),
                purpose: None,
            },
        }),
        |(), _| Ok(()),
    )
}

#[test]
fn a_preview_decides_grant_standing_as_its_commit_would() {
    let c = chain(lapsing);
    previewed(&c, || {}).unwrap();
    let time = c.time.clone();
    let lapsed = previewed(&c, move || time.advance(TTL).unwrap());
    assert!(lapsed.is_err(), "a lapse before the seal is never answered");
    let withdrawn = refusal(previewed(&c, || {}));
    assert!(matches!(withdrawn, Refusal::GrantWithdrawn { .. }));
    assert!(!landed(&c.bot), "a preview lands nothing");
}

#[test]
fn a_grant_bound_to_a_purpose_stands_for_that_purpose_alone() {
    let (billing, audit) = (PurposeId::new(1), PurposeId::new(2));
    let c = chain(|g, _| g.for_purpose(billing));
    assert!(guarded(&c, Some(billing), || {}).0.is_ok());
    for other in [Some(audit), None] {
        let refused = refusal(guarded(&c, other, || {}).0);
        assert!(
            matches!(refused, Refusal::GrantWithdrawn { .. }),
            "{other:?}"
        );
    }
    let open = chain(|g, _| g);
    for any in [Some(billing), None] {
        assert!(guarded(&open, any, || {}).0.is_ok(), "{any:?}");
    }
}

#[test]
fn a_principal_deactivated_mid_attempt_reruns_and_refuses_the_write() {
    let c = chain(|g, _| g);
    let home = c.home.clone();
    let bob = c.bob;
    c.hooks.arm_step(move |attempt| {
        if attempt == 1 {
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .deactivate_principal(bob)
                .unwrap();
        }
    });
    let acted = c.bot.act(Run::fresh(StandingCheck {
        op: StandingOp::TwoPrincipalsAndPutUnit {
            first: c.bob,
            second: c.ada,
        },
    }));
    let refused = refusal(acted.and_then(Acted::executed));
    assert_eq!(refused, Refusal::PrincipalInactive { principal: c.bob });
    assert_eq!(c.hooks.step_attempts.load(Ordering::SeqCst), 1);
    assert!(!landed(&c.bot));
}
