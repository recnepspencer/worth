//! Every grant a principal holds and every group it belongs to, read from
//! the home's governance plane: direct grants on entities, scopes and each
//! branch, a fork's inherited ones included; groups through any number of
//! memberships, cycles included; and the grants those groups hold. Each
//! read follows the latest grant, revocation and membership at once.

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Acted, Error, Grant, GrantTarget, Home, Run, MAIN};
use worth_query_ops::OpsGovernanceTxExt;

use super::fixture::{
    grant, principal, ram_home, Cad, Part, EDITED_ELSEWHERE, EDITOR, SCOPE, VIEWER,
};

/// The grants `list_grants` shows `who` holding on `targets`, in the order
/// `grants_held_by` promises.
fn listed(home: &Home<Cad>, who: EntityId, targets: &[GrantTarget]) -> Vec<Grant> {
    let mut held = home
        .govern_read(|tx| {
            let mut held = Vec::new();
            for &target in targets {
                held.extend(
                    tx.list_grants(target)?
                        .into_iter()
                        .filter(|grant| grant.subject() == who),
                );
            }
            Ok::<_, Error>(held)
        })
        .unwrap();
    held.sort_by_key(|grant| (grant.target(), grant.id()));
    held
}

/// A home where ada placed one part with her editor grants, then forked
/// main; bo holds grants of his own on the same targets.
fn placed() -> (Home<Cad>, EntityId, EntityRef<Part>, GrantTarget) {
    let home = ram_home();
    let ada = principal(&home, "ada", EDITOR);
    let bo = principal(&home, "bo", VIEWER);
    let session = home.session(ada).unwrap();
    let (row, _) = session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    grant(
        &home,
        ("ada@bolt", ada),
        VIEWER,
        GrantTarget::Entity(row.id()),
    );
    grant(
        &home,
        ("bo@bolt", bo),
        VIEWER,
        GrantTarget::Entity(row.id()),
    );
    let fork = GrantTarget::Branch(session.branches().create("ada/fork").unwrap());
    (home, ada, row, fork)
}

#[test]
fn a_principal_holds_its_grants_on_entities_scopes_and_every_branch() {
    let (home, ada, row, fork) = placed();
    let targets = [
        GrantTarget::Entity(row.id()),
        GrantTarget::Scope(SCOPE),
        GrantTarget::Branch(MAIN),
        fork,
    ];
    let held = home.govern_read(|tx| tx.grants_held_by(ada)).unwrap();
    assert_eq!(held, listed(&home, ada, &targets));
    for target in targets {
        assert!(held.iter().any(|grant| grant.target() == target));
    }
    // The fork carries main's grant under the same id.
    let on_main = worth_query_host::grant_named(b"ada@main");
    assert!(held
        .iter()
        .any(|grant| (grant.target(), grant.id()) == (fork, on_main)));
    assert!(held.iter().all(|grant| grant.subject() == ada));
}

#[test]
fn a_revoked_grant_leaves_the_principal_at_once() {
    let (home, ada, row, fork) = placed();
    let entity = GrantTarget::Entity(row.id());
    let main = GrantTarget::Branch(MAIN);
    home.govern(|tx| tx.revoke(entity, worth_query_host::grant_named(b"ada@bolt")))
        .unwrap();
    home.govern(|tx| tx.revoke(main, worth_query_host::grant_named(b"ada@main")))
        .unwrap();
    let held = home.govern_read(|tx| tx.grants_held_by(ada)).unwrap();
    let targets = [entity, GrantTarget::Scope(SCOPE), main, fork];
    assert_eq!(held, listed(&home, ada, &targets));
    let revoked = |grant: &Grant| grant.target() == entity || grant.target() == main;
    assert!(!held.iter().any(revoked));
    assert!(held.iter().any(|grant| grant.target() == fork));
}

#[test]
fn groups_reach_through_every_membership_and_leave_with_it() {
    let home = ram_home();
    let [alice, team, org] = [b"alice".as_slice(), b"team-a", b"org-eng"]
        .map(|key| home.govern(|tx| tx.set_principal(key, true)).unwrap().0);
    home.govern(|tx| tx.set_member(alice, team, true)).unwrap();
    home.govern(|tx| tx.set_member(team, org, true)).unwrap();
    // A cycle: the org is a member of the team it contains.
    home.govern(|tx| tx.set_member(org, team, true)).unwrap();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(&home, ("alice", alice), EDITOR, elsewhere);
    grant(&home, ("team", team), VIEWER, GrantTarget::Scope(SCOPE));
    grant(&home, ("org", org), VIEWER, GrantTarget::Branch(MAIN));
    let sorted = |mut ids: Vec<_>| {
        ids.sort();
        ids
    };
    assert_eq!(
        home.govern_read(|tx| tx.principal_groups(alice)).unwrap(),
        sorted(vec![team, org])
    );
    // A group on a cycle is never its own group.
    assert_eq!(
        home.govern_read(|tx| tx.principal_groups(team)).unwrap(),
        [org]
    );
    let reaching = |members: &[_]| {
        home.govern_read(|tx| {
            let mut grants = Vec::new();
            for &who in members {
                grants.extend(tx.grants_held_by(who)?);
            }
            grants.sort_by_key(|grant| (grant.target(), grant.id()));
            Ok::<_, Error>(grants)
        })
        .unwrap()
    };
    let all = home.govern_read(|tx| tx.grants_reaching(alice)).unwrap();
    assert_eq!(all, reaching(&[alice, team, org]));
    assert_eq!(all.len(), 3);
    assert_eq!(
        home.govern_read(|tx| tx.grants_held_by(alice))
            .unwrap()
            .len(),
        1
    );

    home.govern(|tx| tx.set_member(team, org, false)).unwrap();
    assert_eq!(
        home.govern_read(|tx| tx.principal_groups(alice)).unwrap(),
        [team]
    );
    assert_eq!(
        home.govern_read(|tx| tx.grants_reaching(alice)).unwrap(),
        reaching(&[alice, team])
    );
    home.govern(|tx| tx.set_member(alice, team, false)).unwrap();
    assert!(home
        .govern_read(|tx| tx.principal_groups(alice))
        .unwrap()
        .is_empty());
    assert_eq!(
        home.govern_read(|tx| tx.grants_reaching(alice)).unwrap(),
        home.govern_read(|tx| tx.grants_held_by(alice)).unwrap()
    );
}

#[test]
fn an_unknown_or_ungranted_principal_holds_nothing() {
    let home = ram_home();
    principal(&home, "ada", EDITOR);
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let (ghost, _) = governance.find_principal(b"ghost").unwrap();
    let idle = home.govern(|tx| tx.set_principal(b"idle", true)).unwrap().0;
    home.govern_read(|tx| {
        for who in [ghost, idle] {
            assert!(tx.principal_groups(who)?.is_empty());
            assert!(tx.grants_held_by(who)?.is_empty());
            assert!(tx.grants_reaching(who)?.is_empty());
        }
        Ok::<_, Error>(())
    })
    .unwrap();
}
