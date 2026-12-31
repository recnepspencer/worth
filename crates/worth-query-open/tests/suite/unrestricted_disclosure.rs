//! Release eligibility is a property of governance alone.
use std::time::Duration;
use worth_query_ops::OpsSessionExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{
    Ability::{Enter, Read, ReadSensitive, Write},
    EntityRef, PurposeId, Rights, ScopeKey, Timestamp,
};
use worth_query_host::Disclosed;
use worth_query_host::{
    Grant,
    GrantTarget::{Branch, Entity, Scope},
    SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    clock, config, config_at, edit, grant, open_on, plan_home, planner, principal, text, Part,
    Plan, PlanEdit, PlanOp, PlanOps, PlanRace, TextKey, EDITOR, OWNER, SCOPE, VIEWER,
};
use super::release_refusals::at_release;

const OTHER: ScopeKey = ScopeKey::__from_raw_storage(73);

#[test]
fn coverage_needs_branch_and_scope_rights_and_follows_transitive_memberships() {
    let home = plan_home();
    let owner = planner(&home, "owner", OWNER);
    assert!(owner.has_unrestricted_read_disclosure().unwrap());
    let pin = owner.pin().unwrap();
    let g = worth_query_ops::OpsHome::new(&home).governance();
    let who = home
        .govern(|tx| tx.set_principal(b"signer", true))
        .unwrap()
        .0;
    let signer = home.session(who).unwrap();
    let group = home
        .govern(|tx| tx.set_principal(b"group", true))
        .unwrap()
        .0;
    home.govern(|tx| tx.set_member(who, group, true)).unwrap();
    home.govern(|tx| tx.set_member(group, owner.principal(), true))
        .unwrap();
    assert!(signer.has_unrestricted_read_disclosure().unwrap());

    grant(&home, ("other", group), EDITOR, Scope(OTHER));
    assert!(!pin.has_unrestricted_read_disclosure().unwrap());
    assert!(signer.has_unrestricted_read_disclosure().unwrap());
    grant(
        &home,
        ("owner-other", owner.principal()),
        VIEWER,
        Scope(OTHER),
    );
    assert!(!pin.has_unrestricted_read_disclosure().unwrap());
    grant(&home, ("more", group), &[ReadSensitive], Scope(OTHER));
    assert!(signer.has_unrestricted_read_disclosure().unwrap());

    home.govern(|tx| tx.set_member(group, owner.principal(), false))
        .unwrap();
    assert!(!signer.has_unrestricted_read_disclosure().unwrap());
    grant(&home, ("enter", who), &[Enter], Branch(MAIN));
    grant(&home, ("here", who), EDITOR, Scope(SCOPE));
    assert!(!signer.has_unrestricted_read_disclosure().unwrap());
    grant(&home, ("branch", group), &[ReadSensitive], Branch(MAIN));
    assert!(signer.has_unrestricted_read_disclosure().unwrap());
    g.deactivate_principal(who).unwrap();
    assert!(!signer.has_unrestricted_read_disclosure().unwrap());
}

#[test]
fn an_entity_deny_withholds_certification_in_both_worlds_even_from_the_owner() {
    let id = EntityRef::<Part>::keyed(SCOPE, &TextKey(text("identical target"))).unwrap();
    for exists in [true, false] {
        let home = open_on(RamMedia::new(&RamDisk::new()), config());
        let owner = principal(&home, "owner", OWNER);
        let s = home.session(owner).unwrap();
        if exists {
            let (placed, _) = s
                .act(worth_query_host::Run::fresh(
                    crate::suite::fixture::InsertPartKeyed {
                        scope: None,
                        key: crate::suite::fixture::text("identical target"),
                        name: crate::suite::fixture::text("hidden"),
                        x: 1,
                        y: 2,
                        pause: false,
                    },
                ))
                .unwrap()
                .executed()
                .unwrap();
            assert_eq!(placed, id);
        }
        let pin = s.pin().unwrap();
        assert!(pin.has_unrestricted_read_disclosure().unwrap());
        assert_eq!(pin.rows_projected(), 0);
        assert_eq!(pin.exists(id).unwrap(), exists);
        let deny = Grant::deny(
            worth_query_host::grant_named(b"deny"),
            owner,
            Rights::of(&[Read]),
            Entity(id.id()),
        );
        home.govern(|tx| tx.grant(&deny)).unwrap();
        let before = pin.rows_projected();
        assert!(!pin.has_unrestricted_read_disclosure().unwrap());
        assert_eq!(pin.rows_projected(), before);
        assert!(!pin.exists(id).unwrap());
        home.govern(|tx| tx.revoke(deny.target(), deny.id()))
            .unwrap();
        assert!(pin.has_unrestricted_read_disclosure().unwrap());
        assert_eq!(pin.exists(id).unwrap(), exists);
    }
}

#[test]
fn denies_follow_groups_and_the_effective_branch_overlay() {
    let home = plan_home();
    let s = planner(&home, "owner", OWNER);
    let fork = s.branches().create("fork").unwrap();
    let other = s.pin_at(worth_query_host::PinTarget::Branch(fork)).unwrap();
    let group = home
        .govern(|tx| tx.set_principal(b"group", true))
        .unwrap()
        .0;
    let inner = home
        .govern(|tx| tx.set_principal(b"inner", true))
        .unwrap()
        .0;
    home.govern(|tx| tx.set_member(inner, group, true)).unwrap();
    let target = Entity(s.principal());
    let deny = Grant::deny(
        worth_query_host::grant_named(b"deny"),
        group,
        Rights::of(&[ReadSensitive]),
        target,
    )
    .for_purpose(PurposeId::new(5));
    home.govern(|tx| tx.grant(&deny)).unwrap();
    assert!(other.has_unrestricted_read_disclosure().unwrap());
    home.govern(|tx| tx.set_member(s.principal(), inner, true))
        .unwrap();
    assert!(!other.has_unrestricted_read_disclosure().unwrap());
    home.govern(|tx| tx.revoke(target, deny.id())).unwrap();
    assert!(other.has_unrestricted_read_disclosure().unwrap());
    for (target, right, main, branch) in [
        (Branch(fork), Read, true, false),
        (Branch(MAIN), ReadSensitive, false, true),
        (Scope(SCOPE), Read, false, false),
        (Entity(s.principal()), Write, true, true),
    ] {
        home.govern(|tx| tx.grant(&Grant::deny(deny.id(), group, Rights::of(&[right]), target)))
            .unwrap();
        assert_eq!(s.has_unrestricted_read_disclosure().unwrap(), main);
        assert_eq!(other.has_unrestricted_read_disclosure().unwrap(), branch);
        home.govern(|tx| tx.revoke(target, deny.id())).unwrap();
    }
}

#[test]
fn a_delegated_sensitive_field_and_coverage_have_the_same_window_purpose_and_ceiling() {
    let clock = clock();
    let home = worth_query_open::HomeBuilder::<Plan>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(clock.clone()),
    )
    .provide(PlanRace::default())
    .open()
    .unwrap()
    .0;
    let owner = planner(&home, "owner", OWNER);
    let order = edit(
        &owner,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::InsertChangeOrder {
                    open: true,
                    risk: 17,
                }],
            },
        },
    )
    .unwrap()
    .orders[0];
    let who = principal(&home, "reader", VIEWER);
    grant(&home, ("sensitive", who), &[ReadSensitive], Branch(MAIN));
    let purpose = PurposeId::new(7);
    let target = Scope(SCOPE);
    let rights = Rights::of(&[ReadSensitive]);
    let parent = Grant::allow(
        worth_query_host::grant_named(b"parent"),
        owner.principal(),
        rights,
        target,
    )
    .delegable()
    .with_ceiling(10);
    home.govern(|tx| tx.grant(&parent)).unwrap();
    let child = Grant::allow(worth_query_host::grant_named(b"loan"), who, rights, target)
        .delegated_from(parent.id())
        .for_purpose(purpose)
        .starting_at(Timestamp::from_unix_micros(2_000_000))
        .expiring_at(Timestamp::from_unix_micros(3_000_000));
    home.govern(|tx| tx.grant(&child.with_ceiling(9))).unwrap();
    let pin = home
        .session(who)
        .unwrap()
        .with_purpose(Some(purpose))
        .pin()
        .unwrap();
    let check = |allowed| {
        assert_eq!(pin.has_unrestricted_read_disclosure().unwrap(), allowed);
        assert_eq!(
            matches!(pin.view(order).unwrap().risk, Disclosed::Present(17)),
            allowed
        );
    };
    check(false);
    clock.advance(Duration::from_secs(1)).unwrap();
    check(true);
    let no_purpose = home.session(who).unwrap().pin().unwrap();
    assert!(!no_purpose.has_unrestricted_read_disclosure().unwrap());
    assert!(!matches!(
        no_purpose.view(order).unwrap().risk,
        Disclosed::Present(_)
    ));
    home.govern(|tx| tx.grant(&child.with_ceiling(11))).unwrap();
    check(false);
    home.govern(|tx| tx.grant(&child.with_ceiling(10))).unwrap();
    check(true);
    home.govern(|tx| tx.revoke(target, parent.id())).unwrap();
    check(false);
    home.govern(|tx| tx.grant(&parent)).unwrap();
    check(true);
    clock.advance(Duration::from_secs(1)).unwrap();
    check(false);
}

#[test]
fn historical_reads_keep_the_scope_after_its_last_grant_is_revoked_and_reopened() {
    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<Plan>::new(RamMedia::new(&disk), config())
            .provide(PlanRace::default())
            .open()
            .unwrap()
            .0
    };
    let (who, commit, row) = {
        let home = open();
        let s = planner(&home, "signer", OWNER);
        let who = s.principal();
        grant(&home, ("elsewhere", who), EDITOR, Scope(OTHER));
        let row = edit(
            &s,
            PlanEdit {
                batch: PlanOps {
                    ops: vec![PlanOp::InsertTaskInScope {
                        scope: OTHER.get(),
                        title: text("past"),
                        done: false,
                    }],
                },
            },
        )
        .unwrap()
        .tasks[0];
        let commit = s.pin().unwrap().commit();
        edit(
            &s,
            PlanEdit {
                batch: PlanOps {
                    ops: vec![PlanOp::DeleteTask { task: row }],
                },
            },
        )
        .unwrap();
        let historical = s
            .pin_at(worth_query_host::PinTarget::Commit(commit))
            .unwrap();
        assert!(historical.has_unrestricted_read_disclosure().unwrap());
        home.govern(|tx| tx.revoke(Scope(OTHER), worth_query_host::grant_named(b"elsewhere")))
            .unwrap();
        assert!(!historical.has_unrestricted_read_disclosure().unwrap());
        assert!(!historical.exists(row).unwrap());
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop((historical, s));
        home.close().unwrap();
        (who, commit, row)
    };
    let home = open();
    let pin = home
        .session(who)
        .unwrap()
        .pin_at(worth_query_host::PinTarget::Commit(commit))
        .unwrap();
    assert!(!pin.has_unrestricted_read_disclosure().unwrap());
    grant(&home, ("restored", who), EDITOR, Scope(OTHER));
    assert!(pin.has_unrestricted_read_disclosure().unwrap());
    assert!(pin.exists(row).unwrap());
}

#[test]
fn an_entity_write_cannot_place_a_row_beyond_the_governed_scopes() {
    let home = plan_home();
    let s = planner(&home, "owner", OWNER);
    let row = edit(
        &s,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::InsertTask {
                    title: text("task"),
                    done: false,
                }],
            },
        },
    )
    .unwrap()
    .tasks[0];
    grant(&home, ("entity", s.principal()), &[Write], Entity(row.id()));
    assert!(edit(
        &s,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::MoveTaskScope {
                    task: row,
                    scope: OTHER.get(),
                }],
            },
        },
    )
    .is_err());
    assert!(s.has_unrestricted_read_disclosure().unwrap());
    grant(&home, ("declare", s.principal()), VIEWER, Scope(OTHER));
    edit(
        &s,
        PlanEdit {
            batch: PlanOps {
                ops: vec![PlanOp::MoveTaskScope {
                    task: row,
                    scope: OTHER.get(),
                }],
            },
        },
    )
    .unwrap();
    assert!(!s.has_unrestricted_read_disclosure().unwrap());
}

#[test]
fn a_new_scope_declared_by_another_subject_at_release_prevents_certification() {
    let answer = at_release(
        |clock| {
            let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
            let signer = principal(&home, "signer", OWNER);
            let other = principal(&home, "other", OWNER);
            let pin = home.session(signer).unwrap().pin().unwrap();
            assert!(pin.has_unrestricted_read_disclosure().unwrap());
            (home, pin, other)
        },
        |(home, _, other)| {
            let (home, other) = (home.clone(), *other);
            Box::new(move || grant(&home, ("scope", other), EDITOR, Scope(OTHER)))
        },
        |(_, pin, _)| pin.has_unrestricted_read_disclosure(),
    );
    assert!(!answer.unwrap());
}
