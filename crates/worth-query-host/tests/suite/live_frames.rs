//! What a live page's frames say: the first poll resets to the page, a
//! later change arrives as the rows that left, entered (at their place in
//! the page now) and changed, so applying them rebuilds exactly the page a
//! fresh query reads; rows that both pages hold but in another order reset
//! instead, and a fold that moved with no row of the page changing
//! delivers an empty delta beside its new value. Every live handle is
//! `Send`, so a consumer may poll it from another thread.

use worth_query_decl::{Disclosed, EntityRef};
use worth_query_host::{
    Acted, Changes, EntityId, Folded, Frame, Live, Pace, RowDelta, Run, Session,
};

use super::fixture::{editor_home, part, Cad, Edit, Held, Part, PartsAtX, PartsByName, Seen};

fn insert(session: &Session<Cad>, name: &str, x: i64, y: i64) -> EntityRef<Part> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(part(name, x, y))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn edit<const F: u16>(
    session: &Session<Cad>,
    row: EntityRef<Part>,
    field: worth_query_decl::FieldRef<Part, i64, F>,
    value: i64,
) where
    Part: worth_query_decl::WritableField<F>,
{
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.set(row, field, value)
        })
        .and_then(Acted::executed)
        .unwrap();
}

/// The rows of the page the frames built, beside those a fresh query reads.
fn rebuilt(page: &Held<Cad, PartsByName>, session: &Session<Cad>) -> Vec<EntityId> {
    let held: Vec<EntityId> = page.rows().iter().map(|row| row.entity()).collect();
    let read = session.pin().unwrap().query(PartsByName).unwrap();
    let fresh: Vec<EntityId> = read.rows().iter().map(|row| row.entity()).collect();
    assert_eq!(
        held, fresh,
        "the frames rebuild the page a fresh query reads"
    );
    held
}

/// What a delta says, row by row.
#[derive(Debug, Eq, PartialEq)]
enum Said {
    Enter(usize, EntityId),
    Update(EntityId),
    Leave(EntityId),
}

fn said(deltas: &[RowDelta<Part>]) -> Vec<Said> {
    (deltas.iter())
        .map(|delta| match delta {
            RowDelta::Enter { at, row } => Said::Enter(*at, row.entity()),
            RowDelta::Update { entity, .. } => Said::Update(*entity),
            RowDelta::Leave(entity) => Said::Leave(*entity),
        })
        .collect()
}

#[test]
fn a_live_page_delivers_rows_entering_changing_and_leaving_as_deltas() {
    let (_home, editor) = editor_home();
    let b = insert(&editor, "b", 1, 1);
    let d = insert(&editor, "d", 1, 1);
    let mut live = editor.live(PartsByName, Pace::immediate()).unwrap();
    let Frame::Reset(first) = live.poll().unwrap() else {
        panic!("the first poll resets to the page")
    };
    let rows: Vec<EntityId> = first.rows().iter().map(|row| row.entity()).collect();
    assert_eq!(rows, [b.id(), d.id()]);

    let a = insert(&editor, "a", 1, 1);
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("an insert is a delta")
    };
    assert_eq!(
        said(&deltas),
        [Said::Leave(d.id()), Said::Enter(0, a.id())],
        "the two-row page drops d for a, which sorts first"
    );

    edit(&editor, b, Part::X, 7);
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("an edit is a delta")
    };
    assert_eq!(said(&deltas), [Said::Update(b.id())]);
    let RowDelta::Update { fields, .. } = &deltas[0] else {
        unreachable!()
    };
    assert_eq!(
        fields.len(),
        1,
        "an update carries only the field that changed"
    );
    assert_eq!(fields.get(Part::X).unwrap(), Some(Disclosed::Present(7)));

    edit(&editor, d, Part::X, 9);
    assert!(
        matches!(live.poll().unwrap(), Frame::Quiet),
        "a change to a row off the page is no frame"
    );
}

#[test]
fn applying_every_frame_rebuilds_the_page_a_fresh_query_reads() {
    let (_home, editor) = editor_home();
    let mut page = Held::new(editor.live(PartsByName, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(0));
    let c = insert(&editor, "c", 1, 1);
    let a = insert(&editor, "a", 1, 1);
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(rebuilt(&page, &editor), [a.id(), c.id()]);
    let b = insert(&editor, "b", 1, 1);
    edit(&editor, c, Part::X, 3);
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(rebuilt(&page, &editor), [a.id(), b.id()]);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(a))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(page.poll(), Seen::Rows(2));
    assert_eq!(rebuilt(&page, &editor), [b.id(), c.id()]);
}

#[test]
fn rows_both_pages_hold_in_another_order_reset_the_page() {
    let (_home, editor) = editor_home();
    let p = insert(&editor, "p", 1, 1);
    let q = insert(&editor, "q", 1, 2);
    let mut live = editor.live(PartsAtX { x: 1 }, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    edit(&editor, p, Part::Y, 3);
    let Frame::Reset(page) = live.poll().unwrap() else {
        panic!("a reorder cannot be told as a delta")
    };
    let rows: Vec<EntityId> = page.rows().iter().map(|row| row.entity()).collect();
    assert_eq!(rows, [q.id(), p.id()]);
}

#[test]
fn a_fold_that_moves_with_no_row_of_the_page_changing_delivers_an_empty_delta() {
    let (_home, editor) = editor_home();
    insert(&editor, "a", 1, 1);
    insert(&editor, "b", 2, 1);
    let c = insert(&editor, "c", 4, 1);
    let mut live = editor
        .live(PartsByName, Pace::immediate())
        .unwrap()
        .fold(Part::X);
    assert!(live.folded().is_none(), "nothing is folded before a poll");
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    assert_eq!(
        live.folded().unwrap().sum,
        7,
        "the fold spans every row, not the page"
    );
    edit(&editor, c, Part::X, 40);
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("the fold moved")
    };
    assert!(deltas.is_empty(), "no row of the page changed");
    assert_eq!(live.folded().unwrap().sum, 43);
    assert!(matches!(live.poll().unwrap(), Frame::Quiet));
}

#[test]
fn every_live_handle_may_be_polled_from_another_thread() {
    fn send<T: Send>() {}
    send::<Live<Cad, PartsByName>>();
    send::<Live<Cad, PartsByName, Folded>>();
    send::<Changes>();
    let (_home, editor) = editor_home();
    insert(&editor, "a", 1, 1);
    let mut live = editor.live(PartsByName, Pace::immediate()).unwrap();
    let rows = std::thread::spawn(move || match live.poll().unwrap() {
        Frame::Reset(page) => page.rows().len(),
        Frame::Delta(_) | Frame::Pending { .. } | Frame::Quiet => 0,
    });
    assert_eq!(rows.join().unwrap(), 1);
}
