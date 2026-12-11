//! A row's birth and removal reach every live handle of a reader who sees
//! the row, though it observe none of its fields: every optional field
//! absent, or every stored field withheld from it. Its presence is a row of
//! no fields the release fence tells wherever the row is visible; the
//! birth or removal of a row the reader may not see wakes nothing.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Frame, GrantTarget, Home, Pace, RamDisk, RamMedia, Run, ScopeKey, Session,
};

use super::fixture::{config, grant, principal, Held, Seen, EDITOR, VIEWER};

/// A marker whose one field is optional and open.
#[derive(WorthSchema)]
#[worth(entity = "beacon.marker")]
pub struct Marker {
    pub note: Option<BoundedString<16>>,
}

/// A seal whose one field a reader without `ReadSensitive` never sees.
#[derive(WorthSchema)]
#[worth(entity = "beacon.seal")]
pub struct Seal {
    #[worth(sensitive)]
    pub level: i64,
}

#[derive(WorthQuery)]
#[worth(query = "beacon.markers", from = Marker, public)]
pub struct Markers;

#[derive(WorthQuery)]
#[worth(query = "beacon.seals", from = Seal, public)]
pub struct Seals;

#[derive(WorthAction)]
#[worth(action = "beacon.place", writes(Marker, Seal))]
pub struct Place {}

worth_program! {
    pub struct Beacons;
    name: "beacon.core",
    entities: [Marker, Seal],
    queries: [Markers, Seals],
    actions: [Place],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A partition the reader holds nothing on.
const ELSEWHERE: ScopeKey = ScopeKey::new(9);

/// A home whose editor writes everywhere and whose reader reads only the
/// shared partition, without `ReadSensitive`.
fn beacons() -> (Session<Beacons>, Session<Beacons>) {
    let home = Home::<Beacons>::open(RamMedia::new(&RamDisk::new()), config())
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

/// Places a fieldless marker and a seal in `scope`, then deletes both.
fn place_and_remove(editor: &Session<Beacons>, scope: ScopeKey) {
    let placed = editor
        .act::<Place, _>(Run::Fresh, editor.principal(), None, |w| {
            let marker = w.in_scope(scope).insert(Marker { note: None })?;
            let seal = w.in_scope(scope).insert(Seal { level: 3 })?;
            Ok((marker, seal))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    remove(editor, placed);
}

fn remove(editor: &Session<Beacons>, (marker, seal): (EntityRef<Marker>, EntityRef<Seal>)) {
    editor
        .act::<Place, _>(Run::Fresh, editor.principal(), None, |w| {
            w.delete(marker)?;
            w.delete(seal)
        })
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
    let mut seals = Held::new(reader.live(Seals, Pace::immediate()).unwrap());
    assert_eq!(
        (markers.poll(), seals.poll()),
        (Seen::Rows(0), Seen::Rows(0))
    );
    let mut stream = reader.changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    let placed = editor
        .act::<Place, _>(Run::Fresh, editor.principal(), None, |w| {
            Ok((
                w.insert(Marker { note: None })?,
                w.insert(Seal { level: 3 })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    assert_eq!(markers.poll(), Seen::Rows(1), "a marker with no field set");
    assert_eq!(
        seals.poll(),
        Seen::Rows(1),
        "a seal whose one field is withheld"
    );
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the births woke the stream"
    );
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows) if rows.len() == 2));
    remove(&editor, placed);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        2,
        "the removals woke the stream"
    );
    assert!(matches!(stream.poll().unwrap(), Frame::Delta(rows) if rows.len() == 2));
    assert_eq!(
        (markers.poll(), seals.poll()),
        (Seen::Rows(0), Seen::Rows(0))
    );
}

#[test]
fn the_birth_and_removal_of_rows_the_reader_may_not_see_wake_nothing() {
    let (editor, reader) = beacons();
    let mut markers = Held::new(reader.live(Markers, Pace::immediate()).unwrap());
    let mut seals = Held::new(reader.live(Seals, Pace::immediate()).unwrap());
    assert_eq!(
        (markers.poll(), seals.poll()),
        (Seen::Rows(0), Seen::Rows(0))
    );
    let (page_wakes, page_wake) = counter();
    markers.on_dirty(page_wake).unwrap();
    let mut stream = reader.changes().unwrap();
    let (wakes, wake) = counter();
    stream.on_dirty(wake).unwrap();
    place_and_remove(&editor, ELSEWHERE);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "hidden births wake no stream"
    );
    assert_eq!(page_wakes.load(Ordering::SeqCst), 0, "nor any live page");
    assert_eq!(stream.poll().unwrap(), Frame::Quiet);
    assert_eq!((markers.poll(), seals.poll()), (Seen::Quiet, Seen::Quiet));
    assert_eq!(
        markers.stats().evaluations,
        1,
        "only the first page was evaluated"
    );
}
