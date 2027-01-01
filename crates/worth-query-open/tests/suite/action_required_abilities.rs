//! An action declared `requires` runs only for a holder of that ability on
//! its subject: a subject it may not see refuses exactly as an absent one,
//! a revoked holder replays no keyed receipt, a revocation landing
//! mid-attempt or a grant lapsing before the commit seals refuses the
//! commit with nothing written, and no schedule
//! may fire such an action, since a firing has no subject to decide it on.

use std::sync::atomic::Ordering;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{EntityRef, Rights, Timestamp};
use worth_query_host::{Acted, Draft, Error, Grant, GrantTarget, Run, RunKey, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::fixture::shop::{
    approving, catalogued, home, home_with, member, revoke_approval, ApprovePo, Curate, CurateOp,
    PurchaseOrder, ReviewPo, ScheduledApprovePo, ScheduledCurate, Shop, ShopAbility, ShopHooks,
    APPROVE_PO, FLOOR, WRITE,
};
use super::fixture::{clock, HOME};

#[test]
fn a_revoked_approver_replays_no_keyed_receipt() {
    let home = home();
    let (approver, po) = approving(&home);
    let shown = approver.durable_shown().unwrap();
    let approve = || {
        let key = RunKey::unbounded([1; 32]).with_request([2; 32]);
        approver.act(worth_query_host::Run::reviewed(
            shown.head(),
            key,
            ReviewPo { po },
        ))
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
        let hooks = ShopHooks::default();
        let home = home_with(hooks.clone());
        let (approver, po) = approving(&home);
        let req = Run::fresh(ApprovePo {
            po,
            pause_on_first: true,
            advance_secs: 0,
        });
        let req = match run {
            Some(key) => req.with_request_key(key),
            None => req,
        };
        let refused = hooks
            .approve_pause
            .during(|| approver.act(req), || revoke_approval(&home));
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
        assert_eq!(
            hooks.approve_attempts.load(Ordering::SeqCst),
            2,
            "{run:?}: the revocation reran the attempt"
        );
    }
}

#[test]
fn an_approval_whose_grant_lapses_before_the_commit_seals_is_refused_with_nothing_written() {
    let clock = clock();
    let hooks = ShopHooks {
        clock: Some(clock.clone()),
        ..ShopHooks::default()
    };
    let home = home_with(hooks);
    let approver = member(&home, "approver", (WRITE, &[]));
    let id = worth_query_host::grant_named(b"approver until lapse");
    let lapses = Timestamp::from_unix_micros(5_000_000);
    let rights = Rights::of(&[APPROVE_PO]);
    let window = Grant::allow(id, approver.principal(), rights, GrantTarget::Scope(FLOOR));
    home.govern(|tx| tx.grant(&window.expiring_at(lapses)))
        .unwrap();
    let (res, _) = approver
        .act(Run::fresh(Curate {
            op: CurateOp::InsertPurchaseOrder { approved: false },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let po = res.po.unwrap();
    let refused = approver.act(Run::fresh(ApprovePo {
        po,
        pause_on_first: false,
        advance_secs: 10,
    }));
    // The grant lapsed under the attempt: its refusal is withheld.
    assert!(matches!(refused, Ok(Acted::Withheld)), "{refused:?}");
    assert!(!approver.pin().unwrap().view(po).unwrap().approved);
}

#[test]
fn a_subject_the_approver_may_not_see_refuses_as_an_absent_one() {
    let home = home();
    let (approver, po) = approving(&home);
    let (curator, _) = catalogued(&home);
    let hidden = curator
        .act(Run::fresh(Curate {
            op: CurateOp::InsertPurchaseOrderInCatalog { approved: false },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .po
        .unwrap();
    let absent = approver
        .act(Run::fresh(Curate {
            op: CurateOp::InsertAndDeletePurchaseOrder,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .po
        .unwrap();
    let approve = |subject: worth_query_decl::EntityRef<PurchaseOrder>| {
        let refused = approver
            .act(Run::fresh(ApprovePo {
                po: subject,
                pause_on_first: false,
                advance_secs: 0,
            }))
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

#[test]
fn no_schedule_may_fire_an_action_that_requires_an_ability() {
    let opened = |media| {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        worth_query_open::HomeBuilder::<Shop>::new(media, config).provide(ShopHooks::default())
    };
    let refused = opened(RamMedia::new(&RamDisk::new()))
        .bind_schedule::<ScheduledApprovePo>()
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
        .bind_schedule::<ScheduledCurate>()
        .open()
        .unwrap();
    let (approver, _) = approving(&home);
    let refused = approver
        .act(Run::fresh(Curate {
            op: CurateOp::ScheduleApprove,
        }))
        .and_then(Acted::executed);
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
        ),
        "{refused:?}"
    );
    approver
        .act(Run::fresh(Curate {
            op: CurateOp::ScheduleCurate,
        }))
        .and_then(Acted::executed)
        .unwrap();
}

#[worth_query_host::action(
    name = "shop.certify",
    subject = po,
    writes(PurchaseOrder),
    requires = ShopAbility::ApprovePo,
    fresh_auth(max_age_secs = 60, single_use)
)]
pub fn certify(
    w: &mut Draft<'_, Certification, Certify>,
    po: EntityRef<PurchaseOrder>,
    write: bool,
) -> Result<(), Error> {
    if write {
        w.set(po, PurchaseOrder::APPROVED, true)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "shop.create", writes(PurchaseOrder))]
pub fn create_order(
    w: &mut Draft<'_, Certification, CreateOrder>,
) -> Result<EntityRef<PurchaseOrder>, Error> {
    w.insert(PurchaseOrder { approved: false })
}

worth_query_decl::worth_program! {
    pub struct Certification;
    name: "shop.certification",



    declare: [PurchaseOrder, ShopAbility, Certify, CreateOrder],
    authorization: worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
}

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
        .act(Run::fresh(CreateOrder {}))
        .and_then(Acted::executed)
        .unwrap();
    let proof = issuer()
        .issue(
            &17,
            who,
            action_intent(who, Certify { po, write: true }).unwrap(),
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
    let result = gesture.act(Run::fresh(Certify { po, write: true }).with_proof(&proof));
    assert!(
        matches!(result.map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(e))
        if matches!(*e, worth_relational::Error::EffectPosture { branch } if branch == gesture.current_branch().unwrap()))
    );
    gesture.cancel().unwrap();
    let certify = || session.act(Run::fresh(Certify { po, write: true }).with_proof(&proof));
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
        .act(Run::fresh(CreateOrder {}))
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
    let intent = action_intent(who, Certify { po, write: false }).unwrap();
    let proof = issuer()
        .issue(&7, who, intent, [GrantTarget::Entity(po.id())])
        .unwrap();
    let certify = |proof| {
        let request = Run::fresh(Certify { po, write: false });
        let request = match proof {
            Some(proof) => request.with_proof(proof),
            None => request,
        };
        certifier.act(request)
    };
    assert!(
        matches!(certify(None), Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired)
    );
    certify(Some(&proof)).and_then(Acted::executed).unwrap();
    assert!(matches!(
        certify(Some(&proof)),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired));
}
