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

use super::fixture::PartCount;
use worth_query_host::{Accepted, DisplayChange, DisplayFrame, LiveDisplay, Offer, Reading, Shown};

pub(super) fn offered<P>(display: &mut LiveDisplay<P>) -> Offer<P> {
    let DisplayFrame::Offered(offer) = display.poll().unwrap() else {
        panic!("expected offer")
    };
    assert_eq!(offer.shown().head().head(), offer.shown().pin().commit());
    offer
}

pub(super) fn install<P>(display: &mut LiveDisplay<P>) {
    let offer = offered(display);
    assert_eq!(display.accept(offer, None).unwrap(), Accepted::Shown);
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
    shown
        .pin()
        .produce::<PartCount>(Reading::for_rows(b"schedule", &[row.id()]), |r| {
            Ok(r.view(row)?.x as u64)
        })
        .unwrap()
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
    assert_eq!(d.accept(skipped, None).unwrap(), Accepted::Superseded);
    let held = offered(&mut d);
    let DisplayChange::Step(step) = held.change() else {
        panic!("step")
    };
    assert_eq!(step.from().commit(), base);
    assert_eq!(step.rows().len(), 1);
    let next = held.shown();
    assert_eq!(schedule(next, row), 2);
    assert!(next
        .pin()
        .produce::<PartCount>(Reading::for_rows(b"last", &[]), |r| Ok(
            r.view(row)?.x as u64
        ))
        .is_err());
    assert!(!d.withdrawn().unwrap());
    assert_eq!(schedule(d.shown().unwrap(), row), 17);
    let retry = offered(&mut d);
    assert_eq!(retry.shown().view(), next.view());
    assert_eq!(retry.shown().as_of(), next.as_of());
    assert_eq!(retry.shown().pin().view(row).unwrap().x, 2);
    assert_eq!(d.accept(retry, None).unwrap(), Accepted::Shown);
    assert_eq!(d.accept(held, None).unwrap(), Accepted::Superseded);
    assert_eq!(schedule(d.shown().unwrap(), row), 2);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn edge_only_commit_changes_the_neighbor_producer() {
    use super::ordered_demands::program::{
        assembly, edit, solid, workers, Assembly, Contact, Measure,
    };
    let (home, s) = assembly(workers(0));
    let supplier = home
        .session(super::fixture::entrant(&home, "supplier"))
        .unwrap();
    let mut hidden = supplier.live_display().unwrap();
    let (a, b) = edit(&s, |w| {
        Ok((w.insert(solid(1., 1))?, w.insert(solid(2., 23))?))
    });
    let count = |v: &Shown<Assembly>| {
        v.pin()
            .produce::<Measure>(Reading::whole_tables(b"neighbors"), |r| {
                let neighbors = r.neighbors::<Contact>(a, 8)?;
                match neighbors.as_slice() {
                    [] => Ok(0),
                    [target] if *target == b => Ok(r.view(*target)?.height as u64),
                    _ => panic!("unexpected edge target"),
                }
            })
            .unwrap()
    };
    let mut d = s.live_display().unwrap();
    install(&mut d);
    let before = count(d.shown().unwrap());
    install(&mut hidden);
    edit(&s, |w| w.relate::<Contact>(a, b));
    assert!(matches!(hidden.poll().unwrap(), DisplayFrame::Quiet));
    let offer = offered(&mut d);
    let DisplayChange::Step(step) = offer.change() else {
        panic!("step")
    };
    assert!(step.rows().is_empty());
    assert_eq!(step.edges().len(), 1);
    let linked = count(offer.shown());
    assert_eq!(d.accept(offer, None).unwrap(), Accepted::Shown);
    edit(&s, |w| w.unrelate::<Contact>(a, b));
    assert!(matches!(hidden.poll().unwrap(), DisplayFrame::Quiet));
    let removed = offered(&mut d);
    assert_eq!(
        [before, linked, count(removed.shown())].as_slice(),
        vector("edgesVector")
    );
    assert_eq!(d.accept(removed, None).unwrap(), Accepted::Shown);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn an_offer_cannot_cross_displays() {
    let (_home, s) = editor_home();
    let (mut a, mut b) = (s.live_display().unwrap(), s.live_display().unwrap());
    let own = offered(&mut b);
    assert_eq!(
        b.accept(offered(&mut a), None).unwrap(),
        Accepted::Superseded
    );
    assert!(b.shown().is_none());
    assert_eq!(b.accept(own, None).unwrap(), Accepted::Shown);
}

#[test]
fn current_job_replays_the_display_trace() {
    use super::fixture::budget;
    use worth_query_host::{JobEnd, JobStanding, LatestJob, SignalError, Tick};
    let (_home, s) = editor_home();
    let mut d = s.live_display().unwrap();
    let mut jobs = LatestJob::new();
    let mut replies = Vec::new();
    let now = Tick::new(0);
    for x in [1, 7] {
        let row = insert(&s, &format!("job{x}"), x, 0);
        install(&mut d);
        let shown = d.shown().unwrap();
        jobs.want(now, (shown.view().clone(), 4), |ticket, stop| {
            let job = shown
                .pin()
                .compute_job(budget(1000, 1 << 20), stop)
                .unwrap();
            let answer = job
                .run(|ctx| Ok(ctx.snapshot().view(row)?.x as u64))
                .unwrap()
                .0;
            replies.push((ticket, answer));
            Ok::<_, SignalError>(())
        })
        .unwrap();
    }
    let mut observed = Vec::new();
    for (ticket, value) in replies {
        jobs.finish(now, ticket, JobEnd::Answered(value)).unwrap();
        let ((view, question), standing) = jobs.standing().unwrap().unwrap();
        assert_eq!((view, *question), (d.shown().unwrap().view(), 4));
        observed.push(match standing {
            JobStanding::Running => 0,
            JobStanding::Answered(n) => *n,
            JobStanding::Failed | JobStanding::Stopped(_) => panic!("job refused"),
        });
    }
    assert_eq!(observed, vector("jobVector"));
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
        let key = offer.shown().view().clone();
        let head = *offer.shown().head();
        assert!(offer
            .shown()
            .pin()
            .query_all(PartsByName)
            .unwrap()
            .is_empty());
        if write {
            insert(&editor, "hidden", 7, 1);
        }
        assert_eq!(display.accept(offer, None).unwrap(), Accepted::Shown);
        let shown = display.shown().unwrap();
        assert_eq!(shown.view(), &key);
        assert_eq!(shown.head(), &head);
        assert!(shown.pin().query_all(PartsByName).unwrap().is_empty());
        assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    };
    twin(false);
    twin(true);
}
