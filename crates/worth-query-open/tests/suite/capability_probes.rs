//! `Session::can` answers what the door that exercises an ability would
//! answer: `true` exactly when the attempt goes through, for a row, a
//! scope and a branch, under grants and under branch protection. A row or
//! branch the principal may not see answers `false` for every ability,
//! exactly as one that does not exist.

use worth_query_decl::{Ability, BranchProtection, EntityId, EntityRef};
use worth_query_host::{
    Acted, BranchId, DurabilityPolicy, Error, ForkGrantCeiling, GrantTarget, Home, Run, Session,
    SnapshotRead, MAIN,
};

use super::fixture::{
    editor_home, entrant, principal, text, Cad, Part, EDITED_ELSEWHERE, SCOPE, VIEWER,
};

/// Whether `session` may rename `row`, by trying.
fn renames(session: &Session<Cad>, row: EntityRef<Part>) -> bool {
    let renamed = session.act(Run::fresh(crate::suite::fixture::EditCad {
        batch: crate::suite::fixture::CadOps {
            ops: vec![crate::suite::fixture::CadOp::SetPartName {
                part: row,
                name: text("renamed"),
            }],
        },
    }));
    renamed.and_then(Acted::executed).is_ok()
}

/// Whether `session` may insert a part into `scope`, by trying.
fn inserts(session: &Session<Cad>, scope: worth_query_decl::ScopeKey) -> bool {
    let inserted = session.act(Run::fresh(crate::suite::fixture::InsertPart {
        scope: Some((scope).get()),
        name: crate::suite::fixture::text("probe"),
        x: 0,
        y: 0,
    }));
    inserted.and_then(Acted::executed).is_ok()
}

/// Whether `session` may read `row`, by trying.
fn reads(session: &Session<Cad>, row: EntityRef<Part>) -> bool {
    session.pin().and_then(|pin| pin.view(row)).is_ok()
}

/// Whether `session` may fork its branch, by trying.
fn forks(session: &Session<Cad>, name: &str) -> bool {
    let ceiling = ForkGrantCeiling::inherit_all();
    let durability = DurabilityPolicy::PowerLossDurable;
    session.branches().fork(name, durability, ceiling).is_ok()
}

fn bolt(session: &Session<Cad>) -> EntityRef<Part> {
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

#[test]
fn a_probe_answers_what_the_attempt_it_stands_for_answers() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let row = bolt(&editor);
    let on_row = GrantTarget::Entity(row.id());
    let on_scope = GrantTarget::Scope(SCOPE);
    for session in [&editor, &viewer] {
        let can = |ability, target| session.can(ability, target).unwrap();
        assert_eq!(can(Ability::Read, on_row), reads(session, row));
        assert_eq!(can(Ability::Write, on_row), renames(session, row));
        assert_eq!(can(Ability::Write, on_scope), inserts(session, SCOPE));
        let name = format!("{}-fork", session.principal().slot());
        assert_eq!(
            can(Ability::Fork, GrantTarget::Branch(MAIN)),
            forks(session, &name)
        );
    }
    // The answers differ between the two, so the agreement is not vacuous.
    assert!(editor.can(Ability::Write, on_row).unwrap());
    assert!(!viewer.can(Ability::Write, on_row).unwrap());
    assert!(viewer.can(Ability::Read, on_row).unwrap());
    // A scope the viewer holds nothing on, and one the editor writes.
    let elsewhere = EDITED_ELSEWHERE[0];
    for session in [&editor, &viewer] {
        let probe = session
            .can(Ability::Write, GrantTarget::Scope(elsewhere))
            .unwrap();
        assert_eq!(probe, inserts(session, elsewhere));
    }
    // A protection forbidding direct writes closes every write probe as
    // it closes the write door, and leaves reads open.
    let protection = BranchProtection::open().forbid_direct_writes();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, protection)
        .unwrap();
    assert!(!editor.can(Ability::Write, on_row).unwrap());
    assert!(!renames(&editor, row));
    assert!(!editor.can(Ability::Write, on_scope).unwrap());
    assert!(editor.can(Ability::Read, on_row).unwrap());
}

/// A home where the editor placed a part in a scope the stranger holds
/// nothing on and forked a branch before the stranger was registered,
/// with their ids, when `held`; otherwise one that holds neither.
fn world(held: bool) -> (Home<Cad>, Session<Cad>, Option<(EntityId, BranchId)>) {
    let (home, editor) = editor_home();
    let placed = held.then(|| {
        let (row, _) = editor
            .act(Run::fresh(crate::suite::fixture::InsertPart {
                scope: Some((EDITED_ELSEWHERE[0]).get()),
                name: crate::suite::fixture::text("hidden"),
                x: 2,
                y: 2,
            }))
            .and_then(Acted::executed)
            .unwrap();
        (row.id(), editor.branches().create("hidden").unwrap())
    });
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    (home, stranger, placed)
}

#[test]
fn a_hidden_row_or_branch_and_an_absent_one_probe_alike() {
    let (_held, in_held, placed) = world(true);
    let (_empty, in_empty, _) = world(false);
    let (row, branch) = placed.unwrap();
    // The same ids: held but out of reach in one world, never held in
    // its twin.
    assert_eq!(in_held.principal(), in_empty.principal());
    let custom = Ability::Custom(worth_query_decl::lowering::AbilityId::named(
        "probe", "audit",
    ));
    for ability in Ability::ALL.into_iter().chain([custom]) {
        for target in [GrantTarget::Entity(row), GrantTarget::Branch(branch)] {
            let held: Result<bool, Error> = in_held.can(ability, target);
            let absent = in_empty.can(ability, target);
            assert_eq!(held.unwrap(), absent.unwrap(), "{ability:?} on {target:?}");
            assert!(
                !in_held.can(ability, target).unwrap(),
                "{ability:?} on {target:?}"
            );
        }
    }
}
