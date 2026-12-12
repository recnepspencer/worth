//! Approver access and subject reads at the commit fence.

use std::time::Duration;

use worth_query_host::{
    Ability, Acted, ActionPlanDigest, ApprovalDiscard, CursorKey, EntityId, Error, GateReadiness,
    Grant, GrantTarget, Home, HomeConfig, RamDisk, RamMedia, RefusalKind, Rights, Run, Timestamp,
    MAIN,
};

use super::super::fixture::{clock, grant, principal, HOME, SCOPE};
use super::{Eco, Edit, Restricted, Review, INPUT, QA};

#[test]
fn a_branch_ability_never_substitutes_for_subject_read_access() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let governance = r.home.governance();
    let scope = GrantTarget::Scope(SCOPE);
    governance
        .revoke(scope, governance.grant_id(b"one"))
        .unwrap();
    assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::OutOfReach);
    assert_eq!(
        r.release(Run::Fresh).unwrap_err().kind(),
        RefusalKind::Approval
    );
    let denied = r.qa[0].approve_action(r.eco.id(), INPUT, r.plan);
    assert_eq!(denied.unwrap_err().kind(), RefusalKind::NotFound);
}

#[test]
fn a_concurrent_edit_of_another_subject_field_invalidates_the_attempt() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let id = r.eco.id();
    let mut calls = 0;
    let outcome = r
        .author
        .act_approved(Run::Fresh, id, INPUT, r.plan, None, |w, input| {
            calls += 1;
            if calls == 1 {
                r.author.act::<Edit, _>(Run::Fresh, id, None, |edit| {
                    edit.set(r.eco, Eco::REVISION, 8)
                })?;
            }
            w.set(r.eco, Eco::RELEASED, input.revision)
        });
    assert_eq!(outcome.unwrap_err().kind(), RefusalKind::StalePlan);
    assert_eq!(calls, 1);
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
}

#[test]
fn a_grant_expiring_during_the_write_removes_the_approval_at_seal() {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let r = Review::on(home);
    r.revoke();
    let governance = r.home.governance();
    let grant = Grant::allow(
        governance.grant_id(b"window"),
        r.qa[1].principal(),
        Rights::of(&[QA]),
        GrantTarget::Branch(MAIN),
    );
    governance
        .grant(&grant.expiring_at(Timestamp::from_unix_micros(5_000_000)))
        .unwrap();
    r.approve_pair();
    let result = r
        .author
        .act_approved(Run::Fresh, r.eco.id(), INPUT, r.plan, None, |w, input| {
            clock.advance(Duration::from_secs(10)).unwrap();
            w.set(r.eco, Eco::RELEASED, input.revision)
        });
    assert_eq!(result.unwrap_err().kind(), RefusalKind::Approval);
    assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::LacksAbility);
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
    r.approve(2);
    r.release(Run::Fresh).unwrap();
}

fn withheld_and_absent_subjects() -> (Review, [EntityId; 2], ActionPlanDigest) {
    let r = Review::new(&RamDisk::new());
    let (ids, _) = r
        .author
        .act::<Edit, _>(Run::Fresh, r.author.principal(), None, |w| {
            let hidden = w.insert(Restricted { revision: 7 })?;
            let absent = w.insert(Restricted { revision: 7 })?;
            w.delete(absent)?;
            Ok([hidden.id(), absent.id()])
        })
        .and_then(Acted::executed)
        .unwrap();
    let plan = r.author.preview_action(ids[0], INPUT).unwrap();
    (r, ids, plan)
}

#[test]
fn withheld_and_absent_subjects_have_no_preview_or_readiness() {
    let (r, ids, current) = withheld_and_absent_subjects();
    let reader = &r.qa[0];
    for id in ids {
        assert!(matches!(reader.preview_action(id, INPUT), Err(Error::NotFound(row)) if row == id));
        for digest in [current, r.plan] {
            let result = reader.action_readiness_for(id, INPUT, digest).unwrap();
            assert_eq!(result.verdict, GateReadiness::Unknown);
            assert!(result.approvers.is_empty() && result.discarded.is_empty());
        }
    }
    // The author sees the subject but lacks the approval ability.
    for digest in [current, r.plan] {
        let refused = r.author.approve_action(ids[0], INPUT, digest).unwrap_err();
        assert_eq!(refused.kind(), RefusalKind::Approval);
    }
    assert_eq!(
        r.author
            .action_readiness_for(ids[0], INPUT, r.plan)
            .unwrap_err()
            .kind(),
        RefusalKind::StalePlan
    );
}

#[test]
fn approval_of_a_partially_visible_subject_matches_an_absent_subject() {
    let (r, ids, current) = withheld_and_absent_subjects();
    for id in ids {
        for digest in [r.plan, current] {
            let outcome = r.qa[0].approve_action(id, INPUT, digest);
            assert!(
                matches!(outcome, Err(Error::NotFound(row)) if row == id),
                "{outcome:?}"
            );
        }
    }
}

#[test]
fn execution_on_a_partially_visible_subject_matches_an_absent_subject() {
    let (r, ids, current) = withheld_and_absent_subjects();
    for id in ids {
        for digest in [r.plan, current] {
            let outcome = r.qa[0].act_approved(Run::Fresh, id, INPUT, digest, None, |_, _| Ok(()));
            assert!(
                matches!(outcome, Err(Error::NotFound(row)) if row == id),
                "{outcome:?}"
            );
        }
    }
}

#[test]
fn disclosure_expiring_before_commit_preserves_the_approved_plan() {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let r = Review::on(home);
    let (subject, _) = r
        .author
        .act::<Edit, _>(Run::Fresh, r.eco.id(), None, |w| {
            w.insert(Restricted { revision: 7 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let id = subject.id();
    let plan = r.author.preview_action(id, INPUT).unwrap();
    for (name, qa) in [("first", &r.qa[0]), ("second", &r.qa[1])] {
        grant(
            &r.home,
            (name, qa.principal()),
            &[Ability::ReadSensitive],
            GrantTarget::Entity(id),
        );
        qa.approve_action(id, INPUT, plan).unwrap();
    }
    let who = principal(&r.home, "executor", &[Ability::Read, Ability::Write]);
    let governance = r.home.governance();
    let window = Grant::allow(
        governance.grant_id(b"disclosure"),
        who,
        Rights::of(&[Ability::ReadSensitive]),
        GrantTarget::Entity(id),
    );
    governance
        .grant(&window.expiring_at(Timestamp::from_unix_micros(5_000_000)))
        .unwrap();
    let actor = r.home.session(who).unwrap();
    let outcome = actor.act_approved(Run::Fresh, id, INPUT, plan, None, |_, _| {
        clock.advance(Duration::from_secs(10)).unwrap();
        Ok(())
    });
    assert!(
        matches!(outcome, Err(Error::NotFound(row)) if row == id),
        "{outcome:?}"
    );
    r.author
        .act_approved(Run::Fresh, id, INPUT, plan, None, |_, _| Ok(()))
        .unwrap();
}
