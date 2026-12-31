//! The governance plane reads without writing: looking a principal up
//! never registers or reactivates it, and the grants on a target are
//! listed exactly as installed and revoked. The plane is the home owner's
//! alone: a session has no door onto it, and a principal's every
//! observation is the same whatever principals and grants it may not see.

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{
    Acted, Grant, GrantTarget, Home, PrincipalStatus, Run, Session, SnapshotRead, MAIN,
};
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{
    entrant, grant, principal, ram_home, rights_on, Cad, Part, PartsByName, EDITED_ELSEWHERE,
    EDITOR, SCOPE, VIEWER,
};

#[test]
fn finding_a_principal_neither_registers_nor_reactivates_it() {
    let home = ram_home();
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let (ada, status) = governance.find_principal(b"ada").unwrap();
    assert_eq!(status, PrincipalStatus::Unknown);
    assert_eq!(
        governance.find_principal(b"ada").unwrap().1,
        PrincipalStatus::Unknown
    );
    assert_eq!(
        home.govern(|tx| tx.set_principal(b"ada", true)).unwrap().0,
        ada
    );
    assert_eq!(
        governance.find_principal(b"ada").unwrap(),
        (ada, PrincipalStatus::Active)
    );
    grant(&home, ("ada", ada), VIEWER, GrantTarget::Scope(SCOPE));
    governance.deactivate_principal(ada).unwrap();
    // Looked up any number of times, a deactivated principal stays so,
    // and holds no right.
    for _ in 0..2 {
        let found = governance.find_principal(b"ada").unwrap();
        assert_eq!(found, (ada, PrincipalStatus::Suspended));
    }
    let session = home.session(ada).unwrap();
    assert!(!session
        .can(Ability::Read, GrantTarget::Scope(SCOPE))
        .unwrap());
}

#[test]
fn the_grants_on_a_target_list_as_installed_and_revoked() {
    let home = ram_home();
    let editor = principal(&home, "editor", EDITOR);
    let viewer = principal(&home, "viewer", VIEWER);
    let installed = |label: &str, who, abilities, target| {
        Grant::allow(
            worth_query_host::grant_named(label.as_bytes()),
            who,
            rights_on(target, abilities),
            target,
        )
    };
    let scope = GrantTarget::Scope(SCOPE);
    let mut expected = vec![
        installed("editor", editor, EDITOR, scope),
        installed("viewer", viewer, VIEWER, scope),
    ];
    expected.sort_by_key(Grant::id);
    home.govern_read(|tx| {
        assert_eq!(tx.list_grants(scope)?, expected);
        let main = GrantTarget::Branch(MAIN);
        let on_main = tx.list_grants(main)?;
        assert_eq!(on_main.len(), 2);
        assert!(on_main.contains(&installed("viewer@main", viewer, VIEWER, main)));
        let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
        assert!(tx.list_grants(elsewhere)?.is_empty());
        Ok::<_, worth_query_host::Error>(())
    })
    .unwrap();
    home.govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"viewer")))
        .unwrap();
    let left = home.govern_read(|tx| tx.list_grants(scope)).unwrap();
    assert_eq!(left, [installed("editor", editor, EDITOR, scope)]);
}

/// A home where an editor placed one part; when `crowded`, it also holds a
/// principal and grants the stranger may not see: on the stranger's own
/// scope, on the part, and on the main branch.
fn world(crowded: bool) -> (Home<Cad>, Session<Cad>, EntityRef<Part>) {
    let home = ram_home();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (row, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let stranger = entrant(&home, "stranger");
    grant(
        &home,
        ("stranger", stranger),
        VIEWER,
        GrantTarget::Scope(SCOPE),
    );
    if crowded {
        let carol = principal(&home, "carol", EDITOR);
        grant(
            &home,
            ("carol@bolt", carol),
            EDITOR,
            GrantTarget::Entity(row.id()),
        );
        grant(
            &home,
            ("carol@main", carol),
            &[Ability::Merge],
            GrantTarget::Branch(MAIN),
        );
    }
    let session = home.session(stranger).unwrap();
    (home, session, row)
}

/// Everything the stranger observes of the home.
fn observed(session: &Session<Cad>, row: EntityRef<Part>) -> Vec<String> {
    let pin = session.pin().unwrap();
    let rows = pin.query(PartsByName).unwrap().into_rows();
    let mut seen = vec![
        format!("{:?}", pin.disclosure_fingerprint().unwrap()),
        format!(
            "{:?}",
            rows.iter().map(|row| row.entity()).collect::<Vec<_>>()
        ),
        format!("{:?}", pin.view(row).map(|row| (row.x, row.cost))),
    ];
    for ability in Ability::ALL {
        for target in [
            GrantTarget::Scope(SCOPE),
            GrantTarget::Entity(row.id()),
            GrantTarget::Branch(MAIN),
        ] {
            seen.push(format!(
                "{ability:?} {target:?} {:?}",
                session.can(ability, target)
            ));
        }
    }
    seen
}

#[test]
fn principals_and_grants_out_of_reach_leave_every_observation_alike() {
    let (_quiet, in_quiet, row) = world(false);
    let (_crowded, in_crowded, same) = world(true);
    assert_eq!((row, in_quiet.principal()), (same, in_crowded.principal()));
    assert_eq!(observed(&in_quiet, row), observed(&in_crowded, row));
}
