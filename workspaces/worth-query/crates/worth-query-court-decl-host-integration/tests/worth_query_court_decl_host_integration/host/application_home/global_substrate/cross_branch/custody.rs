//! A promotion adds its target's references before its candidate releases any,
//! and a global record stays while a live branch references its key.
use super::super::schema::{branched, global};
use super::super::world::*;
use super::{cut, opened, referenced};
use std::num::NonZeroUsize;
use worth_query_decl::facade::application_operation::ApplicationMutationFieldScope;
use worth_query_host::facade::application_invariants::WorthQueryCrossBranchInstallDenial;
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::forks::{AuthContext, ForkSpec};
use worth_query_host::facade::WorthQueryCrossBranchHomeDenial;
use worth_query_host::SessionGlobalDenial;

const RIGHT: &str = KEYS[1];

fn set_right(session: &Session<'_>, enabled: bool) {
    session
        .run(branched::EnableGrant {
            key: RIGHT.to_owned(),
            enabled,
        })
        .expect("the owner sets its grant on the right");
}

fn reclaims(world: &World) -> Vec<String> {
    std::mem::take(&mut *world.reclaimed.lock().unwrap())
}

fn delete_global(session: &Session<'_>, key: &str) -> Result<(), SessionGlobalDenial> {
    use global::{DeleteGlobal, DeleteGlobalBinding, Setting, SettingRow};
    let action = session
        .global()
        .action::<DeleteGlobalBinding, _>(
            Setting::reference(),
            DeleteGlobal {
                key: key.to_owned(),
            },
            ApplicationMutationFieldScope::new(SettingRow::COL.key, key.to_owned()),
        )
        .unwrap()
        .delete()
        .build()
        .unwrap();
    session.global().run(action).map(drop)
}

fn still_referenced(count: usize) -> impl Fn(&Result<(), SessionGlobalDenial>) -> bool {
    move |deleted| {
        matches!(deleted, Err(SessionGlobalDenial::StillReferencedByBranches(n))
            if Some(*n) == NonZeroUsize::new(count))
    }
}

#[test]
fn promoting_a_fork_then_discarding_it_never_reclaims_the_promoted_key() {
    for path in [None, Some(super::super::directory())] {
        let world = opened(path.as_deref(), true);
        let owner = world.session(OWNER);
        set_right(&owner, false);
        assert_eq!(
            reclaims(&world),
            [RIGHT],
            "main released the only reference"
        );

        let fork = owner
            .branches()
            .fork_environment(ForkSpec::sandbox("exp"))
            .expect("the owner forks an environment");
        let in_fork = fork
            .session(&world.principal(OWNER), &world.scope())
            .unwrap();
        set_right(&in_fork, true);
        assert_eq!(referenced(&world, RIGHT), 1, "only the fork references it");

        let branches = owner.branches();
        let main = owner.branch();
        let expected = branches.observe(main).unwrap().revision();
        let key = branches
            .allocate_promotion_key(&fork, main, expected)
            .unwrap();
        branches
            .promote_from_fork(&fork, main, expected, key)
            .expect("the fork's grant promotes into main");
        assert_eq!(
            referenced(&world, RIGHT),
            2,
            "the promotion added main's reference while the fork kept its own"
        );
        drop(in_fork);
        fork.discard(&AuthContext::new(owner.current_principal(), &world.scope()))
            .map_err(|(_, denial)| denial)
            .expect("the promoted fork is discarded");
        assert_eq!(referenced(&world, RIGHT), 1);
        assert!(
            reclaims(&world).is_empty(),
            "the promoted key's count never reached zero"
        );
    }
}

#[test]
fn a_key_main_releases_is_reclaimed_only_when_the_last_holding_branch_retires() {
    for path in [None, Some(super::super::directory())] {
        let world = opened(path.as_deref(), true);
        cut(&world, BRANCH).expect("the fork inherits main's grant");
        assert_eq!(referenced(&world, RIGHT), 2);

        set_right(&world.session(OWNER), false);
        assert_eq!(referenced(&world, RIGHT), 1);
        assert!(
            reclaims(&world).is_empty(),
            "the branch still holds the key"
        );

        world
            .session(OWNER)
            .branches()
            .delete_branch(&BranchName::new(BRANCH).unwrap())
            .expect("the owner deletes the branch");
        assert_eq!(reclaims(&world), [RIGHT]);
        assert_eq!(referenced(&world, RIGHT), 0);
    }
}

#[test]
fn deleting_a_global_record_refuses_while_live_branches_reference_its_key() {
    for path in [None, Some(super::super::directory())] {
        let world = opened(path.as_deref(), true);
        let owner = world.session(OWNER);
        cut(&world, BRANCH).expect("the fork inherits main's grant");
        let deleted = delete_global(&owner, RIGHT);
        assert!(still_referenced(2)(&deleted), "{deleted:?}");

        owner
            .branches()
            .delete_branch(&BranchName::new(BRANCH).unwrap())
            .unwrap();
        let deleted = delete_global(&owner, RIGHT);
        assert!(
            still_referenced(1)(&deleted),
            "main still references it: {deleted:?}"
        );
        assert_eq!(
            setting(&owner.global().snapshot().unwrap(), RIGHT).value,
            Some(INITIAL[1]),
            "the refused deletion left the record"
        );

        set_right(&owner, false);
        delete_global(&owner, RIGHT).expect("an unreferenced record is deleted");
        let refused = super::enable_key(&owner, RIGHT, true).unwrap_err();
        assert!(
            refused.contains("capacity_exceeded"),
            "a deleted setting allows no grant: {refused}"
        );
    }
}

#[test]
fn a_refused_second_install_takes_no_custody_of_global_records() {
    let world = opened(None, true);
    let (second, _) = super::projection::declare();
    let refused = world.home.install_cross_branch_projection(&second);
    assert!(
        matches!(
            refused,
            Err(WorthQueryCrossBranchHomeDenial::Install(
                WorthQueryCrossBranchInstallDenial::WorldAlreadyAdmitting
            ))
        ),
        "{refused:?}"
    );
    let owner = world.session(OWNER);
    let read = owner.global().cross_branch(&second, &RIGHT.to_owned());
    assert!(
        matches!(read, Err(SessionGlobalDenial::CrossBranchDisclosureDenied)),
        "a refused projection answers no principal: {read:?}"
    );
    set_right(&owner, false);
    delete_global(&owner, RIGHT)
        .expect("only the admitting projection's live counts guard the record");
}
