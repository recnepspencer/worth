//! Walks, reachability and persistent names through the reader's
//! disclosure.

mod resolution_failures;

use worth_query_host::{Acted, EdgeDirection, NameSelection, ResolvedName, Run, WalkLimit};

use super::fixture::{editor_home, entrant, part, text, Attached, Edit, Holds, Mount};

#[test]
fn walks_and_reachability_follow_declared_relations() {
    let (home, editor) = editor_home();
    let (a, b, c) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            let a = w.insert(part("a", 1, 1))?;
            let b = w.insert(part("b", 2, 2))?;
            let c = w.insert(part("c", 3, 3))?;
            w.relate::<Attached>(a, b)?;
            w.relate::<Attached>(b, c)?;
            Ok((a, b, c))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let pin = editor.pin().unwrap();
    let walked = pin
        .walk::<Attached>(a, EdgeDirection::Out, WalkLimit::UNBOUNDED)
        .unwrap();
    let reached: Vec<_> = walked
        .steps()
        .iter()
        .map(|(at, row)| (*at, row.entity()))
        .collect();
    assert_eq!(reached, [(0, a.id()), (1, b.id()), (2, c.id())]);
    let reverse = pin
        .walk::<Attached>(c, EdgeDirection::Out, WalkLimit::new(3, 3))
        .unwrap();
    assert!(!reverse.truncated() && reverse.rows().all(|r| r.entity() != a.id()));
    let cycle = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.relate::<Attached>(c, a)
        })
        .and_then(Acted::executed);
    assert!(cycle.is_err(), "the relation is declared acyclic");
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    assert!(stranger
        .pin()
        .unwrap()
        .walk::<Attached>(a, EdgeDirection::Out, WalkLimit::new(3, 3))
        .unwrap()
        .steps()
        .is_empty());
}

#[test]
fn unnamed_rows_resolve_no_name() {
    let (_home, editor) = editor_home();
    let (a, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("a", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(editor.pin().unwrap().name_of(a.id()).unwrap().is_none());
    let _ = (
        NameSelection::Exact,
        std::marker::PhantomData::<ResolvedName<u8>>,
    );
}

#[test]
fn a_mount_needs_a_holder_from_its_creation_to_its_last_edge() {
    let (_home, editor) = editor_home();
    let mount = || Mount { label: text("m") };
    let unheld = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.insert(mount()))
        .and_then(Acted::executed);
    assert!(
        format!("{unheld:?}").contains("MinReachability"),
        "{unheld:?}"
    );
    let ((holder, spare, held), _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            let (holder, spare) = (w.insert(part("a", 1, 1))?, w.insert(part("b", 2, 2))?);
            let held = w.insert(mount())?;
            w.relate::<Holds>(holder, held)?;
            Ok((holder, spare, held))
        })
        .and_then(Acted::executed)
        .unwrap();
    let handed_over = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.relate::<Holds>(spare, held)?;
            w.unrelate::<Holds>(holder, held)
        })
        .and_then(Acted::executed);
    handed_over.unwrap();
    let dropped = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.unrelate::<Holds>(spare, held)
        })
        .and_then(Acted::executed);
    assert!(
        format!("{dropped:?}").contains("MinReachability"),
        "{dropped:?}"
    );
}

#[test]
fn target_changes_refresh_an_unchanged_datum() {
    use super::fixture::datums::*;
    use worth_query_decl::NameStanding::{Choose, Live};
    let home = open(&worth_query_host::RamDisk::new());
    let (s, drawing) = drawing(&home);
    let before = s.pin().unwrap();
    assert_eq!(drawing.state(&s), Live);
    drawing.split(&s);
    assert_eq!(drawing.state(&s), Choose);
    drawing.unrelated(&s);
    assert_eq!(drawing.state(&s), Choose);
    assert_eq!(before.view(drawing.datum).unwrap().state, Live);
}

#[test]
fn recreating_the_same_shape_does_not_reanimate_a_retired_name() {
    use super::fixture::datums::*;
    let home = open(&worth_query_host::RamDisk::new());
    let (s, drawing) = drawing(&home);
    edit(&s, |d| {
        d.delete(drawing.root)?;
        let replacement = d.insert(Face {
            model: drawing.model,
            area: 10,
        })?;
        d.name_entity(replacement, "pick.faces", b"replacement")
    })
    .unwrap();
    // The deleted child lost its disclosure edge. Its former class
    // cannot distinguish the old name from one never born here.
    assert_eq!(
        drawing.state(&s),
        worth_query_decl::NameStanding::Unresolved
    );
}

#[test]
fn a_verified_name_of_another_scheme_cannot_satisfy_a_typed_pick() {
    use super::fixture::datums::*;
    use worth_query_decl::{NameStanding, NamedRef};
    let home = open(&worth_query_host::RamDisk::new());
    let (s, drawing) = drawing(&home);
    let name = edit(&s, |d| {
        let name = d.name_entity(drawing.left, "pick.edges", b"root")?.0;
        d.set(drawing.datum, Datum::TARGET, NamedRef::new(name.id()))?;
        Ok(name)
    })
    .unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(name, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(drawing.left.id())
    );
    assert_eq!(drawing.state(&s), NameStanding::Unresolved);
}
