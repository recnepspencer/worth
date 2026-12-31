//! An action declared `requires` runs only for a holder of that ability on
//! its subject: a subject it may not see refuses exactly as an absent one,
//! a revoked holder replays no keyed receipt, a revocation landing
//! mid-attempt or a grant lapsing before the commit seals refuses the
//! commit with nothing written, and no schedule
//! may fire such an action, since a firing has no subject to decide it on.

use std::time::Duration;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{Rights, Timestamp};
use worth_query_host::{Acted, Grant, GrantTarget, Run, RunKey, SnapshotRead, TickSpan};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{MissedTicks, Temporal};

use super::fixture::shop::{
    approving, catalogued, home, member, revoke_approval, ApprovePo, Curate, PurchaseOrder, Shop,
    ShopAbility, APPROVE_PO, CATALOG, FLOOR, WRITE,
};
use super::fixture::{clock, HOME};

#[test]
fn a_revoked_approver_replays_no_keyed_receipt() {
    let home = home();
    let (approver, po) = approving(&home);
    let shown = approver.durable_shown().unwrap();
    let approve = || {
        let key = RunKey::unbounded([1; 32]).with_request([2; 32]);
        approver.act(
            worth_query_host::Run::reviewed(
                shown.head(),
                key,
                po.id(),
                super::fixture::shop::ReviewPo {},
            ),
            |w, _| w.set(po, PurchaseOrder::APPROVED, true),
        )
    };
    assert!(matches!(approve().unwrap(), Acted::Executed(..)));
    assert!(matches!(approve().unwrap(), Acted::Replayed { .. }));
    revoke_approval(&home);
    let replayed = approve();
    assert!(
        matches!(replayed, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{replayed:?}"
    );
}

#[test]
fn a_revocation_landing_mid_attempt_refuses_the_approval_with_nothing_written() {
    for run in [None, Some(RunKey::unbounded([3; 32]).with_request([4; 32]))] {
        let home = home();
        let (approver, po) = approving(&home);
        let mut attempts = 0;
        let refused = approver.act(
            {
                let request = Run::fresh(po, ApprovePo {});
                match run {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |w, _| {
                attempts += 1;
                if attempts == 1 {
                    // The action has been admitted and its transaction is open.
                    // Join the competing publisher before letting this attempt seal.
                    std::thread::scope(|scope| {
                        scope.spawn(|| revoke_approval(&home));
                    });
                }
                w.set(po, PurchaseOrder::APPROVED, true)
            },
        );
        // The approver's authority moved under the attempt: its refusal is
        // withheld like any answer it decided.
        assert!(
            matches!(refused, Ok(Acted::Withheld)),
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
    let (home, _) =
        worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let approver = member(&home, "approver", (WRITE, &[]));
    let id = worth_query_host::grant_named(b"approver until lapse");
    let lapses = Timestamp::from_unix_micros(5_000_000);
    let rights = Rights::of(&[APPROVE_PO]);
    let window = Grant::allow(id, approver.principal(), rights, GrantTarget::Scope(FLOOR));
    home.govern(|tx| tx.grant(&window.expiring_at(lapses)))
        .unwrap();
    let (po, _) = approver
        .act(Run::fresh(approver.principal(), Curate {}), |w, _| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let refused = approver.act(Run::fresh(po, ApprovePo {}), |w, _| {
        clock.advance(Duration::from_secs(10)).unwrap();
        w.set(po, PurchaseOrder::APPROVED, true)
    });
    // The grant lapsed under the attempt: its refusal is withheld.
    assert!(matches!(refused, Ok(Acted::Withheld)), "{refused:?}");
    assert!(!approver.pin().unwrap().view(po).unwrap().approved);
}

#[test]
fn a_subject_the_approver_may_not_see_refuses_as_an_absent_one() {
    let home = home();
    let (approver, po) = approving(&home);
    let (curator, _) = catalogued(&home);
    let (hidden, _) = curator
        .act(Run::fresh(curator.principal(), Curate {}), |w, _| {
            w.in_scope(CATALOG)
                .insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let (absent, _) = approver
        .act(Run::fresh(approver.principal(), Curate {}), |w, _| {
            let absent = w.insert(PurchaseOrder { approved: false })?;
            w.delete(absent)?;
            Ok(absent)
        })
        .and_then(Acted::executed)
        .unwrap();
    let approve = |subject: worth_query_decl::EntityRef<PurchaseOrder>| {
        let refused = approver
            .act(Run::fresh(subject, ApprovePo {}), |w, _| {
                w.set(po, PurchaseOrder::APPROVED, true)
            })
            .and_then(Acted::executed)
            .map(drop);
        assert!(
            matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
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
        worth_query_open::HomeBuilder::<Shop>::new(media, config)
    };
    let refused = opened(RamMedia::new(&RamDisk::new()))
        .bind_schedule::<ApprovePo>(|_, _| Ok(()))
        .open()
        .map(drop);
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
        ),
        "{refused:?}"
    );
    let (home, _) = opened(RamMedia::new(&RamDisk::new()))
        .bind_schedule::<Curate>(|_, _| Ok(()))
        .open()
        .unwrap();
    let (approver, po) = approving(&home);
    let refused = approver
        .act(Run::fresh(po, Curate {}), |w, _| {
            w.schedule::<ApprovePo>(b"approve", every_second())
        })
        .and_then(Acted::executed);
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
        ),
        "{refused:?}"
    );
    approver
        .act(Run::fresh(po, Curate {}), |w, _| {
            w.schedule::<Curate>(b"curate", every_second())
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "shop.certify", writes(PurchaseOrder), requires = ShopAbility::ApprovePo,
    fresh_auth(max_age_secs = 60, single_use))]
pub struct Certify {}

worth_query_decl::worth_program! {
    pub struct Certification;
    name: "shop.certification",
    entities: [PurchaseOrder],
    actions: [Certify, CreateOrder],
    abilities: [ShopAbility],
    authorization: worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "shop.create", writes(PurchaseOrder))]
pub struct CreateOrder {}

#[test]
fn speculative_refusals_leave_a_single_use_proof_for_a_durable_branch() {
    use super::fixture::{issuer, principal, EDITOR};
    use worth_query_host::{action_intent, DurabilityPolicy, ForkGrantCeiling, MAIN};
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .action_issuer::<Certify, _>(issuer());
    let (home, _) =
        worth_query_open::HomeBuilder::<Certification>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let who = principal(&home, "certifier", &[EDITOR, &[APPROVE_PO]].concat());
    let session = home.session(who).unwrap();
    let (po, _) = session
        .act(Run::fresh(who, CreateOrder {}), |w, _| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let proof = issuer()
        .issue(
            &17,
            who,
            action_intent::<Certify>(po.id()),
            [GrantTarget::Entity(po.id())],
        )
        .unwrap();
    let branches = session.branches();
    let durable = branches.create("certified").unwrap();
    let preview = branches
        .fork(
            "preview",
            DurabilityPolicy::MemoryOnly,
            ForkGrantCeiling::inherit_all(),
        )
        .unwrap();
    let gesture = session.begin_gesture().unwrap();
    let result = gesture.act(Run::fresh(po, Certify {}).with_proof(&proof), |_, _| Ok(()));
    assert!(
        matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(e))
        if matches!(*e, worth_relational::Error::EffectPosture { branch } if branch == gesture.branch()))
    );
    gesture.cancel().unwrap();
    let certify = || {
        session.act(Run::fresh(po, Certify {}).with_proof(&proof), |w, _| {
            w.set(po, PurchaseOrder::APPROVED, true)
        })
    };
    branches.switch(preview).unwrap();
    assert!(
        matches!(certify().map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(e))
        if matches!(*e, worth_relational::Error::EffectPosture { branch } if branch == preview))
    );
    branches.switch(durable).unwrap();
    certify().and_then(Acted::executed).unwrap();
    assert!(session.pin().unwrap().view(po).unwrap().approved);
    branches.switch(MAIN).unwrap();
    assert!(
        matches!(certify(), Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired)
    );
    assert!(!session.pin().unwrap().view(po).unwrap().approved);
}

#[test]
fn action_requires_step_up_checks_the_declared_ability_without_write() {
    use super::fixture::{issuer, principal, EDITOR};
    use worth_query_decl::Ability;
    use worth_query_host::action_intent;
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .action_issuer::<Certify, _>(issuer());
    let (home, _) =
        worth_query_open::HomeBuilder::<Certification>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let (po, _) = writer
        .act(Run::fresh(writer.principal(), CreateOrder {}), |w, _| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    let who = principal(&home, "certifier", &[Ability::Read, APPROVE_PO]);
    super::fixture::grant(
        &home,
        ("commit", who),
        &[Ability::Commit],
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    let certifier = home.session(who).unwrap();
    let intent = action_intent::<Certify>(po.id());
    let proof = issuer()
        .issue(&7, who, intent, [GrantTarget::Entity(po.id())])
        .unwrap();
    let certify = |proof| {
        certifier.act(
            {
                let request = Run::fresh(po, Certify {});
                match proof {
                    Some(proof) => request.with_proof(proof),
                    None => request,
                }
            },
            |_, _| Ok(()),
        )
    };
    assert!(
        matches!(certify(None), Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired)
    );
    certify(Some(&proof)).and_then(Acted::executed).unwrap();
    assert!(matches!(
        certify(Some(&proof)),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired));
}
