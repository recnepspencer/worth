#![forbid(unsafe_code)]

use super::{
    create, entrant, grant, in_directory, reader, unchanged, Ability, Acted, Doc, Drive, DriveEdit,
    GrantTarget, IsolatedHome, Run,
};
use crate::suite::fixture::{OWNER, SCOPE, VIEWER};
use worth_query_decl::{EntityId, Rights};
use worth_query_host::{BranchId, Grant, Session, MAIN};

fn parity(
    snapshot: &IsolatedHome<Drive>,
    session: &Session<Drive>,
    ability: Ability,
    target: GrantTarget,
    expected: bool,
) {
    assert_eq!(session.can(ability, target).unwrap(), expected);
    assert_eq!(
        snapshot
            .can(
                session.principal(),
                session.branch().unwrap(),
                ability,
                target
            )
            .unwrap(),
        expected,
        "{ability:?} on {target:?}"
    );
}

#[test]
fn isolated_can_follows_group_grants_denials_and_principal_standing() {
    in_directory("probe-grants", |path| {
        let (home, _) = create(path);
        let governance = worth_query_ops::OpsHome::new(&home).governance();
        let guest = entrant(&home, "guest");
        let group = home
            .govern(|tx| tx.set_principal(b"group", true))
            .unwrap()
            .0;
        home.govern(|tx| tx.set_member(guest, group, true)).unwrap();
        let scope = GrantTarget::Scope(SCOPE);
        let main = GrantTarget::Branch(MAIN);
        grant(&home, ("group-read", group), VIEWER, scope);
        let session = home.session(guest).unwrap();
        let check = |enter, read| {
            let snapshot = reader(path);
            parity(&snapshot, &session, Ability::Enter, main, enter);
            parity(&snapshot, &session, Ability::Read, scope, read);
        };
        check(true, true);
        for (target, ability) in [(scope, Ability::Read), (main, Ability::Enter)] {
            let id = worth_query_host::grant_named(format!("deny-{ability:?}").as_bytes());
            home.govern(|tx| tx.grant(&Grant::deny(id, guest, Rights::of(&[ability]), target)))
                .unwrap();
            check(target != main, false);
            home.govern(|tx| tx.revoke(target, id)).unwrap();
            check(true, true);
        }
        home.govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"group-read")))
            .unwrap();
        check(true, false);
        grant(&home, ("direct", guest), VIEWER, scope);
        check(true, true);
        governance.deactivate_principal(guest).unwrap();
        check(false, false);
        let unknown = governance.find_principal(b"unknown").unwrap().0;
        parity(
            &reader(path),
            &home.session(unknown).unwrap(),
            Ability::Enter,
            main,
            false,
        );
        assert_eq!(home.close().unwrap_err().spec().code, "REL_HOLDERS_REMAIN");
        assert_eq!(
            session.can(Ability::Enter, main).unwrap_err().spec().code,
            "REL_HOME_CLOSED"
        );
    });
}

#[test]
fn isolated_can_uses_the_selected_branch_and_conceals_unreachable_targets() {
    in_directory("probe-branch", |path| {
        let (home, owner) = create(path);
        let writer = home.session(owner).unwrap();
        let (doc, _) = writer
            .act(Run::fresh(owner, DriveEdit {}), |d, _| {
                d.insert(Doc { size: 1 })
            })
            .and_then(Acted::executed)
            .unwrap();
        let work = writer.branches().create("work").unwrap();
        let hidden = writer.branches().create("hidden").unwrap();
        let guest = home
            .govern(|tx| tx.set_principal(b"guest", true))
            .unwrap()
            .0;
        let session = home.session(guest).unwrap();
        let branch = GrantTarget::Branch(work);
        grant(&home, ("work", guest), OWNER, branch);
        let snapshot = reader(path);
        parity(&snapshot, &session, Ability::Fork, branch, true);
        parity(&snapshot, &session, Ability::Delete, branch, true);
        session.branches().switch(work).unwrap();
        let row = GrantTarget::Entity(doc.id());
        let missing = GrantTarget::Entity(EntityId::new(doc.id().table(), u64::MAX, 1));
        for target in [row, missing] {
            parity(&snapshot, &session, Ability::Read, target, false);
        }
        grant(&home, ("read", guest), VIEWER, GrantTarget::Scope(SCOPE));
        let fresh = reader(path);
        parity(&fresh, &session, Ability::Read, row, true);
        for other in [MAIN, hidden, BranchId::new(u64::MAX)] {
            parity(
                &fresh,
                &session,
                Ability::Enter,
                GrantTarget::Branch(other),
                false,
            );
            assert!(!fresh.can(guest, other, Ability::Read, row).unwrap());
        }
        let deny = Grant::deny(
            worth_query_host::grant_named(b"no-entry"),
            guest,
            Rights::of(&[Ability::Enter]),
            branch,
        );
        home.govern(|tx| tx.grant(&deny)).unwrap();
        parity(&reader(path), &session, Ability::Delete, branch, false);
    });
}

#[test]
fn isolated_can_withholds_revoked_access_without_adopting_later_grants() {
    in_directory("probe-snapshot", |path| {
        let (home, _) = create(path);
        let guest = entrant(&home, "guest");
        let session = home.session(guest).unwrap();
        let scope = GrantTarget::Scope(SCOPE);
        let before = reader(path);
        parity(&before, &session, Ability::Read, scope, false);
        grant(&home, ("read", guest), VIEWER, scope);
        let granted = reader(path);
        unchanged(path, || {
            assert!(!before.can(guest, MAIN, Ability::Read, scope).unwrap());
            parity(&granted, &session, Ability::Read, scope, true);
        });
        home.govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"read")))
            .unwrap();
        unchanged(path, || {
            parity(&granted, &session, Ability::Read, scope, false);
            parity(&reader(path), &session, Ability::Read, scope, false);
        });
    });
}
