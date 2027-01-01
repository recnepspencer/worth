//! Approver access and subject reads at the commit fence.

use std::time::Duration;
use worth_query_ops::OpsReadinessExt;

use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{
    Acted, ActionPlan, ApprovalDiscard, Grant, GrantTarget, RefusalKind, Run, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk};
use worth_query_ops::GateReadiness;

use super::super::fixture::{clock, grant, principal, HOME, SCOPE};
use super::{input_for, Edit, MidAttempt, QmsEditOp, ReleaseRestricted, Review, QA};

#[test]
fn only_durable_branches_can_spend_a_dual_approved_plan() {
    use worth_query_host::{DurabilityPolicy, ForkGrantCeiling};
    use DurabilityPolicy::{MemoryOnly, PowerLossDurable};

    for durability in [Some(MemoryOnly), None, Some(PowerLossDurable)] {
        let mut r = Review::new(&RamDisk::new());
        let branches = r.author.branches();
        let gesture = durability
            .is_none()
            .then(|| r.author.begin_gesture().unwrap());
        let branch = match &gesture {
            Some(open) => open.current_branch().unwrap(),
            None => branches
                .fork(
                    "release",
                    durability.unwrap(),
                    ForkGrantCeiling::inherit_all(),
                )
                .unwrap(),
        };
        branches.switch(branch).unwrap();
        for reviewer in &r.qa {
            reviewer.branches().switch(branch).unwrap();
        }
        r.plan = r.author.review_action(input_for(r.eco)).unwrap();
        r.approve_pair();
        assert_eq!(r.readiness().verdict, GateReadiness::Pass);
        if durability != Some(PowerLossDurable) {
            assert!(
                matches!(r.release(None).map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::Relational(e))
                if matches!(*e, worth_relational::Error::EffectPosture { branch: b } if b == branch))
            );
            assert_eq!(r.readiness().verdict, GateReadiness::Pass);
        } else {
            assert!(matches!(
                r.release(super::KEYED).unwrap(),
                Acted::Executed(..)
            ));
            assert!(matches!(
                r.release(super::KEYED).unwrap(),
                Acted::Replayed { .. }
            ));
            assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 7);
        }
        branches.switch(MAIN).unwrap();
        assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
    }
}

#[test]
fn a_branch_ability_never_substitutes_for_subject_read_access() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let scope = GrantTarget::Scope(SCOPE);
    r.home
        .govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"one")))
        .unwrap();
    assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::OutOfReach);
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
    let denied = r.qa[0]
        .branches()
        .approve(r.plan.proposal())
        .map(|vote| vote.outcome());
    assert_eq!(denied.unwrap_err().kind(), RefusalKind::NotFound);
}

#[test]
fn a_concurrent_edit_of_another_subject_field_invalidates_the_attempt() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let _ = r.hooks.home.set(r.home.clone());
    *r.hooks.mid.lock().unwrap() = MidAttempt::ReviseEco(r.eco, 8);
    let outcome = r.author.act(Run::approved(&r.plan));
    assert!(matches!(outcome, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"));
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::StalePlan);
    assert_eq!(r.hooks.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
}

#[test]
fn a_grant_expiring_during_the_write_removes_the_approval_at_seal() {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = super::configured(&RamDisk::new(), config);
    let r = Review::on(home);
    r.revoke();
    let grant = Grant::allow(
        worth_query_host::grant_named(b"window"),
        r.qa[1].principal(),
        Rights::of(&[QA]),
        GrantTarget::Branch(MAIN),
    );
    r.home
        .govern(|tx| tx.grant(&grant.expiring_at(Timestamp::from_unix_micros(5_000_000))))
        .unwrap();
    r.approve_pair();
    *r.hooks.mid.lock().unwrap() = MidAttempt::AdvanceClock(clock, Duration::from_secs(10));
    let result = r.author.act(Run::approved(&r.plan));
    *r.hooks.mid.lock().unwrap() = MidAttempt::None;
    assert_eq!(result.unwrap_err().kind(), RefusalKind::Approval);
    assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::LacksAbility);
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
    r.approve(2);
    r.release(None).unwrap();
}

fn withheld_and_absent_subjects() -> (Review, [ActionPlan<ReleaseRestricted>; 2]) {
    let r = Review::new(&RamDisk::new());
    let (out, _) = r
        .author
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![
                QmsEditOp::InsertRestricted { revision: 7 },
                QmsEditOp::InsertRestricted { revision: 7 },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let rows = [out.restricted[0], out.restricted[1]];
    let plans = rows.map(|row| {
        r.author
            .review_action(ReleaseRestricted {
                target: row,
                revision: 7,
            })
            .unwrap()
    });
    r.author
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![QmsEditOp::DeleteRestricted {
                row: rows[1],
            }])
            .unwrap(),
        }))
        .unwrap();
    (r, plans)
}

#[test]
fn withheld_and_absent_subjects_have_no_preview_or_readiness() {
    let (r, plans) = withheld_and_absent_subjects();
    let reader = &r.qa[0];
    for plan in &plans {
        let id = plan.subject();
        assert!(
            matches!(reader.review_action(ReleaseRestricted { target: id, revision: 7 }), Err(ref __e) if __e.not_found() == Some(id.id()))
        );
        let result = reader
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1;
        assert_eq!(result.verdict, GateReadiness::Unknown);
        assert_eq!(
            result.reason,
            Some(worth_query_ops::ReadinessReason::SubjectUnavailable)
        );
        assert!(result.approvers.is_empty() && result.discarded.is_empty());
    }
    // A reader without the approval ability gets the same refusal before
    // and after the subject revision changes.
    let plan = &plans[0];
    let denied = || {
        r.author
            .branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap_err()
            .kind()
    };
    assert_eq!(denied(), RefusalKind::Approval);
    let subject = plan.subject();
    r.author
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![QmsEditOp::SetRestrictedRevision {
                row: subject,
                revision: 8,
            }])
            .unwrap(),
        }))
        .unwrap();
    assert_eq!(denied(), RefusalKind::Approval);
    assert_eq!(
        reader
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1,
        reader
            .branches()
            .approval_readiness(plans[1].proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
    );
    let changed = r
        .author
        .branches()
        .approval_readiness(plan.proposal())
        .unwrap();
    assert_eq!(
        changed.details().approvals[0].1.verdict,
        GateReadiness::Unknown
    );
    assert_eq!(
        changed.details().approvals[0].1.reason,
        Some(worth_query_ops::ReadinessReason::CaseUnavailable)
    );
}

#[test]
fn approval_of_a_partially_visible_subject_matches_an_absent_subject() {
    let (r, plans) = withheld_and_absent_subjects();
    for plan in &plans {
        let outcome = r.qa[0]
            .branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome());
        assert!(
            matches!(outcome, Err(ref __e) if __e.not_found() == Some(plan.subject().id())),
            "{outcome:?}"
        );
    }
}

#[test]
fn execution_on_a_partially_visible_subject_matches_an_absent_subject() {
    let (r, plans) = withheld_and_absent_subjects();
    for plan in &plans {
        let outcome = r.qa[0].act(Run::approved(plan));
        assert!(
            matches!(outcome, Err(ref __e) if __e.not_found() == Some(plan.subject().id())),
            "{outcome:?}"
        );
    }
}

#[test]
fn disclosure_expiring_before_commit_preserves_the_approved_plan() {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = super::configured(&RamDisk::new(), config);
    let r = Review::on(home);
    let (out, _) = r
        .author
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![QmsEditOp::InsertRestricted {
                revision: 7,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let subject = out.restricted[0];
    let id = subject.id();
    let plan = r
        .author
        .review_action(ReleaseRestricted {
            target: subject,
            revision: 7,
        })
        .unwrap();
    for (name, qa) in [("first", &r.qa[0]), ("second", &r.qa[1])] {
        grant(
            &r.home,
            (name, qa.principal()),
            &[Ability::ReadSensitive],
            GrantTarget::Entity(id),
        );
        qa.branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap();
    }
    let who = principal(&r.home, "executor", &[Ability::Read, Ability::Write]);
    let window = Grant::allow(
        worth_query_host::grant_named(b"disclosure"),
        who,
        Rights::of(&[Ability::ReadSensitive]),
        GrantTarget::Entity(id),
    );
    r.home
        .govern(|tx| tx.grant(&window.expiring_at(Timestamp::from_unix_micros(5_000_000))))
        .unwrap();
    let actor = r.home.session(who).unwrap();
    *r.hooks.mid.lock().unwrap() = MidAttempt::AdvanceClock(clock, Duration::from_secs(10));
    let outcome = actor.act(Run::approved(&plan));
    *r.hooks.mid.lock().unwrap() = MidAttempt::None;
    assert!(matches!(outcome, Ok(Acted::Withheld)), "{outcome:?}");
    assert!(matches!(actor.act(Run::approved(&plan)), Err(ref __e) if __e.not_found() == Some(id)));
    r.author.act(Run::approved(&plan)).unwrap();
}
