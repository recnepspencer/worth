//! A decision through the branch index must agree with the projected
//! grants, including when an older grant is shadowed locally.
use super::*;

#[test]
fn a_group_deny_dominates_and_removing_the_last_post_cut_allow_closes_the_branch() {
    let disk = RamDisk::new();
    let time = clock();
    let home = open(&disk, schema(), &time);
    let (actor, group) = (principal(7), principal(8));
    let rights = Rights::of(&[Ability::Fork]);
    let target = GrantTarget::Branch;
    let allow = |id, branch| Grant::allow(principal(id), actor, rights, target(branch));
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.add_member(actor, group)?;
        tx.grant(&allow(11, MAIN))?;
        tx.grant(&allow(12, MAIN))?;
        tx.grant(&Grant::deny(principal(13), group, rights, target(MAIN)))
    })
    .unwrap();
    let plan = ForkPlan::from(DurabilityPolicy::PowerLossDurable);
    let narrowed = home
        .fork(
            MAIN,
            ForkPlan {
                ceiling: ForkGrantCeiling::nothing(),
                ..plan
            },
            no_note,
        )
        .unwrap();
    let allowed = |branch| {
        home.view(branch, actor, None)
            .unwrap()
            .allows_on_branch(Ability::Fork)
            .unwrap()
    };
    assert!(!allowed(MAIN));
    home.act(MAIN, |tx| tx.revoke(target(MAIN), principal(13)))
        .unwrap();
    assert!(allowed(MAIN));
    home.act(MAIN, |tx| tx.grant(&allow(11, narrowed))).unwrap();
    assert!(!allowed(narrowed));
    home.act(MAIN, |tx| tx.revoke(target(narrowed), principal(13)))
        .unwrap();
    assert!(allowed(narrowed));
    let child = home.fork(narrowed, plan, no_note).unwrap();
    home.act(MAIN, |tx| tx.revoke(target(narrowed), principal(11)))
        .unwrap();
    assert!(!allowed(narrowed));
    assert!(allowed(child));
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            principal(11),
            principal(40),
            rights,
            target(child),
        ))
    })
    .unwrap();
    assert!(!allowed(child));
    home.checkpoint().unwrap();
    drop(home);
    let reopened = open(&disk, schema(), &time);
    for (branch, expected) in [(MAIN, true), (narrowed, false), (child, false)] {
        assert_eq!(
            reopened
                .view(branch, actor, None)
                .unwrap()
                .allows_on_branch(Ability::Fork)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn admission_follows_the_local_delegation_parent_including_after_replacement() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let (actor, issuer) = (principal(1), principal(2));
    let rights = Rights::of(&[Ability::Fork]);
    let parent = |branch| {
        Grant::allow(principal(3), issuer, rights, GrantTarget::Branch(branch)).delegable()
    };
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        tx.set_principal(issuer, true)?;
        tx.grant(&parent(MAIN))?;
        tx.grant(
            &Grant::allow(principal(4), actor, rights, GrantTarget::Branch(MAIN))
                .delegated_from(principal(3)),
        )
    })
    .unwrap();
    let plan = ForkPlan {
        by: Some(actor),
        ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
    };
    let child = home.fork(MAIN, plan, no_note).unwrap();
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Branch(child), principal(3))
    })
    .unwrap();
    assert!(matches!(
        home.fork(child, plan, no_note),
        Err(Error::Authz(_))
    ));
    home.act(MAIN, |tx| tx.grant(&parent(child))).unwrap();
    home.fork(child, plan, no_note).unwrap();
}
