//! Walks, reachability and persistent names through the reader's
//! disclosure.

use worth_query_host::{NameSelection, ReadAccess, ResolvedName, WalkDirection};

use super::fixture::{editor_home, part, text, Attached, Holds, Mount};

#[test]
fn walks_and_reachability_follow_declared_relations() {
    let (home, editor) = editor_home();
    let (a, b, c) = editor
        .batch()
        .unwrap()
        .run(|w| {
            let a = w.insert(part("a", 1, 1))?;
            let b = w.insert(part("b", 2, 2))?;
            let c = w.insert(part("c", 3, 3))?;
            w.relate::<Attached>(a, b)?;
            w.relate::<Attached>(b, c)?;
            Ok((a, b, c))
        })
        .unwrap()
        .0;
    let walked: Vec<_> = editor
        .walk::<Attached>(a.id(), WalkDirection::Out)
        .unwrap()
        .into_iter()
        .map(|(_, e)| e)
        .collect();
    assert!(walked.contains(&b.id()) && walked.contains(&c.id()));
    assert!(editor.reaches::<Attached>(a.id(), c.id()).unwrap());
    assert!(!editor.reaches::<Attached>(c.id(), a.id()).unwrap());
    let cycle = editor.batch().unwrap().run(|w| w.relate::<Attached>(c, a));
    assert!(cycle.is_err(), "the relation is declared acyclic");
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    assert!(!stranger.reaches::<Attached>(a.id(), c.id()).unwrap());
}

#[test]
fn unnamed_rows_resolve_no_name() {
    let (_home, editor) = editor_home();
    let (a, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("a", 1, 1)))
        .unwrap();
    assert!(editor.name_of(a.id()).unwrap().is_none());
    let _ = (
        NameSelection::Exact,
        std::marker::PhantomData::<ResolvedName<u8>>,
    );
}

#[test]
fn a_mount_needs_a_holder_from_its_creation_to_its_last_edge() {
    let (_home, editor) = editor_home();
    let mount = || Mount { label: text("m") };
    let unheld = editor.batch().unwrap().run(|w| w.insert(mount()));
    assert!(
        format!("{unheld:?}").contains("MinReachability"),
        "{unheld:?}"
    );
    let ((holder, spare, held), _) = editor
        .batch()
        .unwrap()
        .run(|w| {
            let (holder, spare) = (w.insert(part("a", 1, 1))?, w.insert(part("b", 2, 2))?);
            let held = w.insert(mount())?;
            w.relate::<Holds>(holder, held)?;
            Ok((holder, spare, held))
        })
        .unwrap();
    let handed_over = editor.batch().unwrap().run(|w| {
        w.relate::<Holds>(spare, held)?;
        w.unrelate::<Holds>(holder, held)
    });
    handed_over.unwrap();
    let dropped = editor
        .batch()
        .unwrap()
        .run(|w| w.unrelate::<Holds>(spare, held));
    assert!(
        format!("{dropped:?}").contains("MinReachability"),
        "{dropped:?}"
    );
}
