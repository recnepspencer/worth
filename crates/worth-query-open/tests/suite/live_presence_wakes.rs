//! A row's birth and removal reach every live handle of a reader who sees
//! the row, though it observe none of its fields: an entity declaring no
//! field at all, every optional field absent, or every stored field
//! withheld from it. Its presence is a row of
//! no fields the release fence tells wherever the row is visible; the
//! birth or removal of a row the reader may not see wakes nothing.
//! A record watch keeps a move its refused call drained for the next one.

use crate::suite::one_job::AskOnce;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::{OpsLiveExt, OpsSessionExt};

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthEntity, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Frame, GrantTarget, Pace, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    config, config_at, grant, open_on, principal, text, Held, RefusedReads, Seen, Unit, EDITOR,
    SCOPE, VIEWER,
};

/// A marker whose one field is optional and open.
#[derive(WorthEntity)]
#[worth(name = "beacon.marker")]
pub struct Marker {
    pub note: Option<BoundedString<16>>,
}

/// A pin: an entity declaring no field, only its presence.
#[derive(WorthEntity)]
#[worth(name = "beacon.pin")]
pub struct Pin {}

/// A seal whose one field a reader without `ReadSensitive` never sees.
#[derive(WorthEntity)]
#[worth(name = "beacon.seal")]
pub struct Seal {
    #[worth(sensitive)]
    pub level: i64,
}

#[derive(WorthQuery)]
#[worth(name = "beacon.markers", from = Marker, public)]
pub struct Markers;

#[derive(WorthQuery)]
#[worth(name = "beacon.pins", from = Pin, public)]
pub struct Pins;

#[derive(WorthQuery)]
#[worth(name = "beacon.seals", from = Seal, public)]
pub struct Seals;

#[worth_query_host::action(name = "beacon.place", writes(Marker, Pin, Seal))]
pub fn place_all(w: &mut Draft<'_, Beacons, PlaceAll>, scope: ScopeKey) -> Result<Placed, Error> {
    let marker = w.in_scope(scope).insert(Marker { note: None })?;
    let pin = w.in_scope(scope).insert(Pin {})?;
    let seal = w.in_scope(scope).insert(Seal { level: 3 })?;
    Ok((marker, pin, seal))
}

#[worth_query_host::action(name = "beacon.remove", writes(Marker, Pin, Seal))]
pub fn remove_all(
    w: &mut Draft<'_, Beacons, RemoveAll>,
    marker: EntityRef<Marker>,
    pin: EntityRef<Pin>,
    seal: EntityRef<Seal>,
) -> Result<(), Error> {
    w.delete(marker)?;
    w.delete(pin)?;
    w.delete(seal)
}

worth_program! {
    pub struct Beacons;
    name: "beacon.core",



    declare: [Marker, Pin, Seal, PlaceAll, RemoveAll, Markers, Pins, Seals],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A partition the reader holds nothing on.
const ELSEWHERE: ScopeKey = ScopeKey::__from_raw_storage(9);

/// A home whose editor writes everywhere and whose reader reads only the
/// shared partition, without `ReadSensitive`.
fn beacons() -> (Session<Beacons>, Session<Beacons>) {
    let home =
        worth_query_open::HomeBuilder::<Beacons>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = principal(&home, "editor", EDITOR);
    grant(
        &home,
        ("editor elsewhere", editor),
        EDITOR,
        GrantTarget::Scope(ELSEWHERE),
    );
    let reader = principal(&home, "reader", VIEWER);
    (home.session(editor).unwrap(), home.session(reader).unwrap())
}

/// A marker, a pin and a seal, placed together.
type Placed = (EntityRef<Marker>, EntityRef<Pin>, EntityRef<Seal>);

/// Places a marker with no field set, a pin and a seal in `scope`.
fn place(editor: &Session<Beacons>, scope: ScopeKey) -> Placed {
    editor
        .act(Run::fresh(PlaceAll { scope }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn remove(editor: &Session<Beacons>, (marker, pin, seal): Placed) {
    editor
        .act(Run::fresh(RemoveAll { marker, pin, seal }))
        .and_then(Acted::executed)
        .unwrap();
}

fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + Sync + 'static) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    (count, move || {
        seen.fetch_add(1, Ordering::SeqCst);
    })
}

#[test]
fn a_visible_row_observing_no_field_wakes_live_pages_and_the_stream_on_birth_and_removal() {
    let (editor, reader) = beacons();
    let mut markers = Held::new(reader.live(Markers, Pace::immediate()).unwrap());
    let mut pins = Held::new(reader.live(Pins, Pace::immediate()).unwrap());
    let mut seals = Held::new(reader.live(Seals, Pace::immediate()).unwrap());
    let polled = |pages: (&mut Held<_, _>, &mut Held<_, _>, &mut Held<_, _>)| {
        (pages.0.poll(), pages.1.poll(), pages.2.poll())
    };
    let none = (Seen::Rows(0), Seen::Rows(0), Seen::Rows(0));
    assert_eq!(polled((&mut markers, &mut pins, &mut seals)), none);
    let (pin_wakes, pin_wake) = counter();
    pins.on_dirty(pin_wake).unwrap();
    let mut stream = reader.changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    let placed = place(&editor, SCOPE);
    // A marker with no field set, a pin of no field and a seal whose one
    // field is withheld: each is told.
    let one = (Seen::Rows(1), Seen::Rows(1), Seen::Rows(1));
    assert_eq!(polled((&mut markers, &mut pins, &mut seals)), one);
    assert_eq!(pin_wakes.load(Ordering::SeqCst), 1, "the pin's birth woke");
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the births woke the stream"
    );
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows) if rows.len() == 3));
    remove(&editor, placed);
    assert_eq!(
        pin_wakes.load(Ordering::SeqCst),
        2,
        "the pin's removal woke"
    );
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        2,
        "the removals woke the stream"
    );
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows) if rows.len() == 3));
    assert_eq!(polled((&mut markers, &mut pins, &mut seals)), none);
}

#[test]
fn the_birth_and_removal_of_rows_the_reader_may_not_see_wake_nothing() {
    let (editor, reader) = beacons();
    let mut markers = Held::new(reader.live(Markers, Pace::immediate()).unwrap());
    let mut pins = Held::new(reader.live(Pins, Pace::immediate()).unwrap());
    let mut seals = Held::new(reader.live(Seals, Pace::immediate()).unwrap());
    assert_eq!(
        (markers.poll(), pins.poll(), seals.poll()),
        (Seen::Rows(0), Seen::Rows(0), Seen::Rows(0))
    );
    let (page_wakes, page_wake) = counter();
    markers.on_dirty(page_wake).unwrap();
    let (pin_wakes, pin_wake) = counter();
    pins.on_dirty(pin_wake).unwrap();
    let mut stream = reader.changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    let placed = place(&editor, ELSEWHERE);
    remove(&editor, placed);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "hidden births wake no stream"
    );
    assert_eq!(page_wakes.load(Ordering::SeqCst), 0, "nor any live page");
    assert_eq!(pin_wakes.load(Ordering::SeqCst), 0, "nor a pin's");
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
    assert_eq!(
        (markers.poll(), pins.poll(), seals.poll()),
        (Seen::Quiet, Seen::Quiet, Seen::Quiet)
    );
    assert_eq!(
        markers.stats().evaluations,
        1,
        "only the first page was evaluated"
    );
}

/// How a watch refused its `nth` wall reading answers a record write, and,
/// when `switches`, its watcher's switch of branch: whether that call failed
/// (`None` when it read less often), its answer or the next one's, and the
/// one after.
fn watched_past(switches: bool, nth: u64) -> (Option<bool>, [bool; 2]) {
    let clock = RefusedReads::new();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let watcher = home.session(editor.principal()).unwrap();
    let side = editor.branches().create("side").unwrap();
    let key = text("mm");
    let mut watch = worth_query_ops::OpsHome::new(&home)
        .watch_record::<Unit>(&watcher, &key, || {})
        .unwrap();
    assert!(!watch.changed().unwrap());
    if switches {
        watcher.branches().switch(side).unwrap();
    } else {
        editor
            .act(Run::fresh(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![crate::suite::fixture::CadOp::PutUnit {
                        code: text("mm"),
                        per_metre: 1000,
                        supplier: None,
                    }],
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
    }
    let (first, reached) = clock.refusing(nth, || watch.changed());
    let failed = reached.then_some(first.is_err());
    let told = first.unwrap_or_else(|_| watch.changed().unwrap());
    (failed, [told, watch.changed().unwrap()])
}

#[test]
fn a_record_watch_refused_at_any_step_answers_the_move_once() {
    for switches in [false, true] {
        let runs: Vec<_> = (1..=16).map(|nth| watched_past(switches, nth)).collect();
        for (at, (_, told)) in runs.iter().enumerate() {
            assert_eq!(*told, [true, false], "switches {switches}, step {at}");
        }
        let failed: Vec<bool> = runs.iter().map_while(|(failed, _)| *failed).collect();
        assert!(failed.len() < runs.len() && failed.contains(&true));
        // The step entering the branch followed lies between two drains.
        assert_eq!(
            failed.windows(3).any(|w| w == [false, true, false]),
            switches
        );
    }
}

#[test]
fn empty_query_and_coverage_producer_gain_the_first_match() {
    use super::fixture::{editor_home, Cad, Count, PartCount, PartsByName};
    use super::live_frames::{install, offered, vector};
    use worth_query_host::Shown;
    let (_home, s) = editor_home();
    let mut d = s.live_display().unwrap();
    let count = |v: &Shown<Cad>| {
        let n = v.pin().once::<PartCount>(Count::First).unwrap();
        assert_eq!(
            n,
            v.pin()
                .query_with(PartsByName, worth_query_host::QueryOptions::All)
                .unwrap()
                .rows()
                .first()
                .map_or(0, |row| row.view().unwrap().x as u64)
        );
        n
    };
    install(&mut d);
    let before = count(d.shown().unwrap());
    super::live_queries::insert(&s, "first", 37);
    assert_eq!(
        [before, count(offered(&mut d).shown())].as_slice(),
        vector("coverageVector")
    );
}
