//! Approver access and subject reads at the commit fence.

use std::time::Duration;

use worth_query_host::{
    ApprovalDiscard, CursorKey, Grant, GrantTarget, Home, HomeConfig, RamDisk, RamMedia,
    RefusalKind, Rights, Run, Timestamp, MAIN,
};

use super::super::fixture::{clock, HOME, SCOPE};
use super::{Eco, Edit, Review, INPUT, QA};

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
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 0);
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
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 0);
    r.approve(2);
    r.release(Run::Fresh).unwrap();
}
