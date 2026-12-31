//! What a live page's frames say: the first poll resets to the page, a
//! later change arrives as the rows that left, entered (at their place in
//! the page now) and changed, so applying them rebuilds exactly the page a
//! fresh query reads; rows that both pages hold but in another order reset
//! instead, and a fold that moved with no row of the page changing
//! delivers an empty delta beside its new value. Every live handle is
//! `Send`, so a consumer may poll it from another thread.

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{Acted, Frame, Live, Pace, RowDelta, Run, Session, SnapshotRead};
use worth_query_ops::Changes;

use super::fixture::{
    editor_home, text, Cad, CadOp, CadOps, Count, DeletePart, EditCad, Held, Part, PartCount,
    PartsAtX, PartsByName, Seen, TextKey,
};
use super::one_job::AskOnce;

fn insert(session: &Session<Cad>, name: &str, x: i64, y: i64) -> EntityRef<Part> {
    session
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text(name),
            x,
            y,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub(super) fn edit<const F: u16>(
    session: &Session<Cad>,
    row: EntityRef<Part>,
    field: worth_query_decl::lowering::FieldRef<Part, i64, F>,
    value: i64,
) where
    Part: worth_query_decl::lowering::WritableField<F, crate::suite::fixture::EditCad>,
{
    let op = if field.id() == Part::X.id() {
        CadOp::SetPartX {
            part: row,
            x: value,
        }
    } else if field.id() == Part::Y.id() {
        CadOp::SetPartY {
            part: row,
            y: value,
        }
    } else if field.id() == Part::COST.id() {
        CadOp::SetPartCost {
            part: row,
            cost: value,
        }
    } else {
        panic!("unsupported part field in live_frames::edit");
    };
    session
        .act(Run::fresh(EditCad {
            batch: CadOps { ops: vec![op] },
        }))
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
        .act(Run::fresh(DeletePart { part: a }))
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
        .with_fold(Part::X);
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
    send::<Live<Cad, PartsByName>>();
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

use worth_query_host::{Accepted, DisplayChange, DisplayFrame, LiveDisplay, Offer, Shown};

pub(super) fn offered<P>(display: &mut LiveDisplay<P>) -> Offer<P> {
    let DisplayFrame::Offered(offer) = display.poll().unwrap() else {
        panic!("expected offer")
    };
    assert_eq!(
        offer.shown().head().position().head(),
        offer.shown().pin().commit()
    );
    offer
}

pub(super) fn install<P>(display: &mut LiveDisplay<P>) {
    let offer = offered(display);
    assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
}

pub(super) fn vector(name: &str) -> Vec<u64> {
    let source =
        include_str!("../../../../proofs/lean/composition/shown_snapshot/ShownSnapshot.lean");
    let (_, values) = source
        .split_once(&format!("def {name} : List Nat := ["))
        .unwrap();
    values
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|s| s.trim().parse().unwrap())
        .collect()
}

fn schedule(shown: &Shown<Cad>, row: EntityRef<Part>) -> u64 {
    shown.pin().once::<PartCount>(Count::X(row)).unwrap()
}

#[test]
fn row_schedule_follows_the_accepted_pin_across_skips_and_failed_siblings() {
    let (_home, s) = editor_home();
    let row = insert(&s, "part", 17, 0);
    let mut d = s.live_display().unwrap();
    install(&mut d);
    let old = d.shown().unwrap();
    let base = old.pin().commit();
    let before = schedule(old, row);
    edit(&s, row, Part::X, 41);
    let skipped = offered(&mut d);
    assert_eq!(
        [before, schedule(skipped.shown(), row)].as_slice(),
        vector("rowsVector")
    );
    edit(&s, row, Part::X, 2);
    assert_eq!(d.accept(skipped).unwrap(), Accepted::Superseded);
    let held = offered(&mut d);
    let DisplayChange::Step { from, rows, .. } = held.change() else {
        panic!("step")
    };
    assert_eq!(from.commit(), base);
    assert_eq!(rows.len(), 1);
    let next = held.shown();
    assert_eq!(schedule(next, row), 2);
    let missing = EntityRef::keyed(super::fixture::SCOPE, &TextKey(text("missing"))).unwrap();
    let failed = next.pin().once::<PartCount>(Count::X(missing));
    assert!(
        matches!(failed, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound),
        "{failed:?}"
    );
    assert!(!d.withdrawn().unwrap());
    assert_eq!(schedule(d.shown().unwrap(), row), 17);
    let retry = offered(&mut d);
    assert_eq!(retry.shown().head(), next.head());
    assert_eq!(retry.shown().as_of(), next.as_of());
    assert_eq!(retry.shown().pin().view(row).unwrap().x, 2);
    assert_eq!(d.accept(retry).unwrap(), Accepted::Shown);
    assert_eq!(d.accept(held).unwrap(), Accepted::Superseded);
    assert_eq!(schedule(d.shown().unwrap(), row), 2);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn edge_only_commit_changes_the_neighbor_producer() {
    use super::ordered_demands::program::{
        apply, assembly, f, workers, Assembly, AssemblyOp, Gauge, Measure,
    };
    let (home, s) = assembly(workers(0));
    let supplier = home
        .session(super::fixture::entrant(&home, "supplier"))
        .unwrap();
    let mut hidden = supplier.live_display().unwrap();
    let res = apply(
        &s,
        vec![
            AssemblyOp::InsertSolid {
                scope: None,
                x: f(1.),
                height: 1,
            },
            AssemblyOp::InsertSolid {
                scope: None,
                x: f(2.),
                height: 23,
            },
        ],
    );
    let (a, b) = (res[0], res[1]);
    let count = |v: &Shown<Assembly>| v.pin().once::<Measure>(Gauge::Touching(a)).unwrap();
    let mut d = s.live_display().unwrap();
    install(&mut d);
    let before = count(d.shown().unwrap());
    install(&mut hidden);
    apply(&s, vec![AssemblyOp::RelateContact { from: a, to: b }]);
    assert!(matches!(hidden.poll().unwrap(), DisplayFrame::Quiet));
    let offer = offered(&mut d);
    let DisplayChange::Step { rows, edges, .. } = offer.change() else {
        panic!("step")
    };
    assert!(rows.is_empty());
    assert_eq!(edges.len(), 1);
    let linked = count(offer.shown());
    assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
    apply(&s, vec![AssemblyOp::UnrelateContact { from: a, to: b }]);
    assert!(matches!(hidden.poll().unwrap(), DisplayFrame::Quiet));
    let removed = offered(&mut d);
    assert_eq!(
        [before, linked, count(removed.shown())].as_slice(),
        vector("edgesVector")
    );
    assert_eq!(d.accept(removed).unwrap(), Accepted::Shown);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn an_offer_cannot_cross_displays() {
    let (_home, s) = editor_home();
    let (mut a, mut b) = (s.live_display().unwrap(), s.live_display().unwrap());
    let own = offered(&mut b);
    assert_eq!(b.accept(offered(&mut a)).unwrap(), Accepted::Superseded);
    assert!(b.shown().is_none());
    assert_eq!(b.accept(own).unwrap(), Accepted::Shown);
}

#[test]
fn supplier_accepts_the_same_frame_across_a_hidden_commit() {
    let twin = |write| {
        let (home, editor) = editor_home();
        let supplier = home
            .session(super::fixture::entrant(&home, "supplier"))
            .unwrap();
        let mut display = supplier.live_display().unwrap();
        let offer = offered(&mut display);
        assert!(matches!(offer.change(), DisplayChange::Reset));
        let head = *offer.shown().head();
        assert!(offer
            .shown()
            .pin()
            .query_with(PartsByName, worth_query_host::QueryOptions::All)
            .unwrap()
            .rows()
            .is_empty());
        if write {
            insert(&editor, "hidden", 7, 1);
        }
        assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
        let shown = display.shown().unwrap();
        assert_eq!(shown.head(), &head);
        assert!(shown
            .pin()
            .query_with(PartsByName, worth_query_host::QueryOptions::All)
            .unwrap()
            .into_rows()
            .is_empty());
        assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    };
    twin(false);
    twin(true);
}
