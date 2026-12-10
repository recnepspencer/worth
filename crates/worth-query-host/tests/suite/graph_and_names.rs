//! Walks, reachability and persistent names through the reader's
//! disclosure.

use worth_query_host::{Acted, NameSelection, ResolvedName, Run, WalkDirection};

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
    let walked: Vec<_> = editor
        .pin()
        .unwrap()
        .walk::<Attached>(a.id(), WalkDirection::Out)
        .unwrap()
        .into_iter()
        .map(|(_, e)| e)
        .collect();
    assert!(walked.contains(&b.id()) && walked.contains(&c.id()));
    assert!(editor
        .pin()
        .unwrap()
        .reaches::<Attached>(a.id(), c.id())
        .unwrap());
    assert!(!editor
        .pin()
        .unwrap()
        .reaches::<Attached>(c.id(), a.id())
        .unwrap());
    let cycle = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.relate::<Attached>(c, a)
        })
        .and_then(Acted::executed);
    assert!(cycle.is_err(), "the relation is declared acyclic");
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    assert!(!stranger
        .pin()
        .unwrap()
        .reaches::<Attached>(a.id(), c.id())
        .unwrap());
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
