//! An action declared `requires` runs only for a holder of that ability on
//! its subject: a subject it may not see refuses exactly as an absent one,
//! a revoked holder replays no keyed receipt, a revocation landing
//! mid-attempt or a grant lapsing before the commit seals refuses the
//! commit with nothing written, and no schedule
//! may fire such an action, since a firing has no subject to decide it on.

use std::time::Duration;

use worth_query_host::{
    Acted, CursorKey, Error, Grant, GrantTarget, Home, HomeConfig, MissedTicks, RamDisk, RamMedia,
    Rights, Run, RunKey, Temporal, TickSpan, Timestamp,
};

use super::fixture::shop::{
    approving, catalogued, home, member, revoke_approval, ApprovePo, Curate, PurchaseOrder, Shop,
    APPROVE_PO, CATALOG, FLOOR, WRITE,
};
use super::fixture::{clock, HOME};

#[test]
fn a_revoked_approver_replays_no_keyed_receipt() {
    let home = home();
    let (approver, po) = approving(&home);
    let basis = approver.expected_head().unwrap();
    let approve = || {
        let run = Run::Keyed {
            key: RunKey::unbounded([1; 32]),
            request: [2; 32],
        };
        approver.act::<ApprovePo, _>(run, po.id(), None, |w| {
            w.expect_head(&basis)?;
            w.set(po, PurchaseOrder::APPROVED, true)
        })
    };
    assert!(matches!(approve().unwrap(), Acted::Executed(..)));
    assert!(matches!(approve().unwrap(), Acted::Replayed { .. }));
    revoke_approval(&home);
    let replayed = approve();
    assert!(matches!(replayed, Err(Error::Authz(_))), "{replayed:?}");
}

#[test]
fn a_revocation_landing_mid_attempt_refuses_the_approval_with_nothing_written() {
    for run in [
        Run::Fresh,
        Run::Keyed {
            key: RunKey::unbounded([3; 32]),
            request: [4; 32],
        },
    ] {
        let home = home();
        let (approver, po) = approving(&home);
        let mut attempts = 0;
        let refused = approver.act::<ApprovePo, _>(run, po.id(), None, |w| {
            attempts += 1;
            if attempts == 1 {
                revoke_approval(&home);
            }
            w.set(po, PurchaseOrder::APPROVED, true)
        });
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "{run:?}: {refused:?}"
        );
        assert!(
            !approver.pin().unwrap().view(po).unwrap().approved,
            "{run:?}"
        );
        assert_eq!(attempts, 2, "{run:?}: the revocation reran the attempt");
    }
}

#[test]
fn an_approval_whose_grant_lapses_before_the_commit_seals_is_refused_with_nothing_written() {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let (home, _) = Home::<Shop>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let approver = member(&home, "approver", (WRITE, &[]));
    let governance = home.governance();
    let id = governance.grant_id(b"approver until lapse");
    let lapses = Timestamp::from_unix_micros(5_000_000);
    let rights = Rights::of(&[APPROVE_PO]);
    let window = Grant::allow(id, approver.principal(), rights, GrantTarget::Scope(FLOOR));
    governance.grant(&window.expiring_at(lapses)).unwrap();
    let (po, _) = approver
        .act::<Curate, _>(Run::Fresh, approver.principal(), None, |w| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let refused = approver.act::<ApprovePo, _>(Run::Fresh, po.id(), None, |w| {
        clock.advance(Duration::from_secs(10)).unwrap();
        w.set(po, PurchaseOrder::APPROVED, true)
    });
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    assert!(!approver.pin().unwrap().view(po).unwrap().approved);
}

#[test]
fn a_subject_the_approver_may_not_see_refuses_as_an_absent_one() {
    let home = home();
    let (approver, po) = approving(&home);
    let (curator, _) = catalogued(&home);
    let (hidden, _) = curator
        .act::<Curate, _>(Run::Fresh, curator.principal(), None, |w| {
            w.in_scope(CATALOG)
                .insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let (absent, _) = approver
        .act::<Curate, _>(Run::Fresh, approver.principal(), None, |w| {
            let absent = w.insert(PurchaseOrder { approved: false })?;
            w.delete(absent)?;
            Ok(absent)
        })
        .and_then(Acted::executed)
        .unwrap();
    let approve = |subject: worth_query_decl::EntityRef<PurchaseOrder>| {
        let refused = approver
            .act::<ApprovePo, _>(Run::Fresh, subject.id(), None, |w| {
                w.set(po, PurchaseOrder::APPROVED, true)
            })
            .and_then(Acted::executed)
            .map(drop);
        assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
        format!("{refused:?}").replace(&format!("{:?}", subject.id()), "SUBJECT")
    };
    assert_eq!(approve(hidden), approve(absent));
    assert!(!approver.pin().unwrap().view(po).unwrap().approved);
}

fn every_second() -> Temporal {
    Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CatchUpAll,
    }
}

#[test]
fn no_schedule_may_fire_an_action_that_requires_an_ability() {
    let opened = |media| {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        Home::<Shop>::builder(media, config)
    };
    let refused = opened(RamMedia::new(&RamDisk::new()))
        .on_schedule::<ApprovePo>(|_, _| Ok(()))
        .open()
        .map(drop);
    assert!(
        matches!(
            refused,
            Err(Error::Unsupported {
                item: "shop.approve_po",
                ..
            })
        ),
        "{refused:?}"
    );
    let (home, _) = opened(RamMedia::new(&RamDisk::new()))
        .on_schedule::<Curate>(|_, _| Ok(()))
        .open()
        .unwrap();
    let (approver, po) = approving(&home);
    let refused = approver
        .act::<Curate, _>(Run::Fresh, po.id(), None, |w| {
            w.schedule::<ApprovePo>(b"approve", every_second())
        })
        .and_then(Acted::executed);
    assert!(
        matches!(
            refused,
            Err(Error::Unsupported {
                item: "shop.approve_po",
                ..
            })
        ),
        "{refused:?}"
    );
    approver
        .act::<Curate, _>(Run::Fresh, po.id(), None, |w| {
            w.schedule::<Curate>(b"curate", every_second())
        })
        .and_then(Acted::executed)
        .unwrap();
}
