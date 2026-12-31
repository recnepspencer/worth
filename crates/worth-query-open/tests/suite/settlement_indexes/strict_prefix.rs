//! One stage allots every booking. Each allotment resolves the spans that
//! the same stage already published for strictly lower positions.
use super::*;
use worth_query_decl::lowering::NoRefusal;
use worth_query_host::SnapshotRead;
use worth_query_open::{ProducerReads, ProducerStop, RowSet, Unproduced};

#[derive(WorthProducer)]
#[worth(name="allotment.allot", subject = Booking, output=Vec<u64>, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint = global("nearest neighbors may span the whole partition"), reads(Booking::{AREA, END, POSITION, START, TRACK}, Span::START), probes(Windows, Starts, Areas))]
pub struct Allot;

worth_program! {
    pub struct Allotment;
    name:"allotment",



    declare: [Windows,Starts,Areas, Track,Booking,Span, Allot, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Covering count, overlapping count, nearest start before, nearest after.
fn neighbors(
    r: &mut ProducerReads<'_, Allot>,
    track: EntityRef<Track>,
    (start, area): (i64, SpatialBox<2>),
) -> Result<Vec<u64>, ProducerStop> {
    let covering = r.probe::<Windows>(track, start)?;
    let overlap = area;
    let mut result = vec![
        covering.len() as u64,
        r.probe::<Areas>(track, overlap)?.len() as u64,
    ];
    for probe in [
        worth_query_host::OrderedProbe::pred((start, 0)),
        worth_query_host::OrderedProbe::succ((start, u64::MAX)),
    ] {
        let first = r.probe_first::<Starts>(track, probe.clone())?;
        let all = r.probe::<Starts>(track, probe)?;
        assert_eq!(first.map(|id| id.id()), all.first().map(|id| id.id()));
        result.push(match first {
            Some(span) => r.read_field(span, Span::START)? as u64,
            None => 0,
        });
    }
    Ok(result)
}

fn allot(
    r: &mut ProducerReads<'_, Allot>,
    id: EntityRef<Booking>,
    rows: &mut RowSet<Allot>,
) -> Result<Vec<u64>, ProducerStop> {
    let track = r.read_field(id, Booking::TRACK)?;
    let start = r.read_field(id, Booking::START)?;
    let area = r.read_field(id, Booking::AREA)?;
    let result = neighbors(r, track, (start, area))?;
    rows.put(
        Ordinal(0),
        NewSpan {
            start,
            end: r.read_field(id, Booking::END)?,
            label: r.read_field(id, Booking::POSITION)?,
            area,
        },
    )?;
    Ok(result)
}

fn open_with(
    disk: &RamDisk,
    workers: usize,
    allot: impl Fn(
            &mut ProducerReads<'_, Allot>,
            EntityRef<Booking>,
            &mut RowSet<Allot>,
        ) -> Result<Vec<u64>, Unproduced<NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> Home<Allotment> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Allotment>::new(RamMedia::new(disk), config().workers(policy))
        .bind_row_producer::<Allot>(allot)
        .open()
        .unwrap()
        .0
}

struct World {
    home: Home<Allotment>,
    s: Session<Allotment>,
    track: EntityRef<Track>,
    calls: Calls,
}

fn world(disk: &RamDisk, workers: usize) -> World {
    let calls = Calls::default();
    let home = reopen(disk, workers, &calls);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let track = add_track(&s, 1);
    World {
        home,
        s,
        track,
        calls,
    }
}

fn reopen(disk: &RamDisk, workers: usize, calls: &Calls) -> Home<Allotment> {
    let calls = calls.clone();
    open_with(disk, workers, move |r, id, rows| {
        calls.lock().unwrap().push(r.rank()?.unwrap());
        Ok(allot(r, id, rows)?)
    })
}

fn add_track(s: &Session<Allotment>, support: u64) -> EntityRef<Track> {
    s.act(Run::fresh(Edit::one(TimetableOp::InsertTrack {
        scope: None,
        calendar: 1,
        support,
    })))
    .and_then(Acted::executed)
    .unwrap()
    .0
    .tracks[0]
}

fn edit_ops(s: &Session<Allotment>, ops: Vec<TimetableOp>) -> TimetableOut {
    s.act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn answer(s: &Session<Allotment>, id: EntityRef<Booking>) -> Vec<u64> {
    s.pin().unwrap().output::<Allot>(id).unwrap().unwrap()
}

/// Every position that ran since the last call, in order.
fn woken(calls: &Calls) -> Vec<u64> {
    let mut values = std::mem::take(&mut *calls.lock().unwrap());
    values.sort_unstable();
    values
}

fn four_ranks(workers: usize) -> Vec<u8> {
    let disk = RamDisk::new();
    let w = world(&disk, workers);
    let ids = edit_ops(
        &w.s,
        // Registered last to first, so entity order cannot supply the prefix.
        [(3, 13), (2, 12), (1, 11), (0, 10)]
            .into_iter()
            .map(|(rank, start)| booking_op(w.track, rank, start, 40, 0.1))
            .collect(),
    )
    .bookings;
    let answers = || {
        ids.iter()
            .rev()
            .map(|&id| answer(&w.s, id))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        answers(),
        [[0, 0, 0, 0], [1, 1, 10, 0], [2, 2, 11, 0], [3, 3, 12, 0]]
    );
    // The last rank becomes the first. It now sees nothing, the others it.
    edit_ops(
        &w.s,
        vec![
            TimetableOp::SetBookingPosition {
                booking: ids[3],
                position: 9,
            },
            TimetableOp::SetBookingPosition {
                booking: ids[0],
                position: 0,
            },
        ],
    );
    assert_eq!(
        answers(),
        [
            vec![0, 3, 0, 11],
            vec![0, 1, 0, 13],
            vec![1, 2, 11, 13],
            vec![0, 0, 0, 0],
        ]
    );
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(answers()[3], [3, 3, 12, 0]);
    w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(answers()[3], [0, 0, 0, 0]);
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    disk.contents("pages/slots.dat").unwrap()
}

#[test]
fn each_rank_sees_only_strictly_lower_ranks_of_its_own_stage() {
    assert!(four_ranks(1) == four_ranks(8));
}

#[test]
fn only_a_lower_rank_inside_the_extent_wakes_a_same_stage_reader() {
    let w = world(&RamDisk::new(), 8);
    let out = edit_ops(
        &w.s,
        vec![
            booking_op(w.track, 10, 100, 110, 0.1),
            booking_op(w.track, 20, 500, 510, 0.7),
        ],
    );
    let (near, far) = (out.bookings[0], out.bookings[1]);
    assert_eq!(answer(&w.s, near), [0, 0, 0, 0]);
    assert_eq!(answer(&w.s, far), [0, 0, 100, 0]);
    woken(&w.calls);
    // A later rank inside both extents wakes neither reader.
    let last = edit_ops(&w.s, vec![booking_op(w.track, 30, 90, 600, 0.1)]).bookings[0];
    assert_eq!(woken(&w.calls), [30]);
    assert_eq!(answer(&w.s, last), [0, 1, 0, 100]);
    edit_ops(&w.s, vec![TimetableOp::DeleteBooking { booking: last }]);
    assert!(woken(&w.calls).is_empty());
    // Rank five covers the near start only. Its start sits beyond the
    // nearest key that the far reader selected.
    let early = edit_ops(&w.s, vec![booking_op(w.track, 5, 95, 105, 0.4)]).bookings[0];
    assert_eq!(woken(&w.calls), [5, 10]);
    assert_eq!(answer(&w.s, near), [1, 0, 95, 0]);
    // Its end moves without entering or leaving any extent.
    edit_ops(
        &w.s,
        vec![TimetableOp::SetBookingEnd {
            booking: early,
            end: 106,
        }],
    );
    assert_eq!(woken(&w.calls), [5]);
    // Raised above the near reader but below the far one.
    edit_ops(
        &w.s,
        vec![TimetableOp::SetBookingPosition {
            booking: early,
            position: 15,
        }],
    );
    assert_eq!(woken(&w.calls), [10, 15]);
    assert_eq!(answer(&w.s, near), [0, 0, 0, 0]);
    assert_eq!(answer(&w.s, early), [0, 0, 0, 100]);
    edit_ops(
        &w.s,
        vec![TimetableOp::SetBookingPosition {
            booking: early,
            position: 4,
        }],
    );
    assert_eq!(woken(&w.calls), [4, 10]);
    edit_ops(&w.s, vec![TimetableOp::DeleteBooking { booking: early }]);
    assert_eq!(woken(&w.calls), [10]);
    assert_eq!(answer(&w.s, near), [0, 0, 0, 0]);
    assert_eq!(answer(&w.s, far), [0, 0, 100, 0]);
}

#[test]
fn same_stage_gaps_survive_a_checkpoint_and_a_crash() {
    for crash in [false, true] {
        let disk = RamDisk::new();
        let w = world(&disk, 1);
        let late = edit_ops(
            &w.s,
            vec![
                booking_op(w.track, 1, 900, 910, 0.8),
                booking_op(w.track, 7, 50, 60, 0.1),
            ],
        )
        .bookings[1];
        worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        // This commit is only in the log.
        edit_ops(&w.s, vec![booking_op(w.track, 2, 40, 45, 0.6)]);
        assert_eq!(answer(&w.s, late), [0, 0, 40, 900]);
        let who = w.s.principal();
        let World { home, s, calls, .. } = w;
        drop(s);
        if crash {
            disk.crash();
        }
        drop(home);
        woken(&calls);
        let home = reopen(&disk, 1, &calls);
        let s = home.session(who).unwrap();
        assert_eq!(answer(&s, late), [0, 0, 40, 900]);
        assert!(woken(&calls).is_empty());
        edit_ops(&s, vec![booking_op(w.track, 8, 45, 55, 0.1)]);
        assert_eq!(woken(&calls), [8]);
        edit_ops(&s, vec![booking_op(w.track, 3, 45, 55, 0.1)]);
        assert_eq!(woken(&calls), [3, 7, 8]);
        assert_eq!(answer(&s, late), [1, 1, 45, 900]);
    }
}

/// What a same-stage reader learns from probing another owner.
fn foreign_view(populated: bool, existing: bool) -> (Vec<u64>, Vec<u64>) {
    let foreign = Arc::new(std::sync::OnceLock::<EntityRef<Track>>::new());
    let retained = foreign.clone();
    let calls = Calls::default();
    let runs = calls.clone();
    let home = open_with(&RamDisk::new(), 1, move |r, id, rows| {
        let position = r.rank()?.unwrap();
        let mut seen = allot(r, id, rows)?;
        if position == 50 {
            runs.lock().unwrap().push(position);
            seen = neighbors(r, *retained.get().unwrap(), (10, area(0.1)))?;
        }
        Ok(seen)
    });
    let s = home
        .session(principal(&home, "editor", super::super::fixture::OWNER))
        .unwrap();
    let (track, hidden) = (add_track(&s, 1), add_track(&s, 2));
    assert!(foreign.set(hidden).is_ok());
    let other =
        populated.then(|| edit_ops(&s, vec![booking_op(hidden, 1, 5, 20, 0.1)]).bookings[0]);
    if !existing {
        edit_ops(&s, vec![TimetableOp::DeleteTrack { track: hidden }]);
    }
    let reader = edit_ops(&s, vec![booking_op(track, 50, 10, 20, 0.1)]).bookings[0];
    woken(&calls);
    if existing {
        edit_ops(&s, vec![booking_op(hidden, 2, 10, 20, 0.1)]);
        if let Some(other) = other {
            edit_ops(
                &s,
                vec![TimetableOp::SetBookingStart {
                    booking: other,
                    start: 8,
                }],
            );
        }
    }
    (answer(&s, reader), woken(&calls))
}

#[test]
fn another_owners_lower_ranks_look_the_same_as_an_absent_owner() {
    let absent = foreign_view(false, false);
    assert_eq!(absent, (vec![0, 0, 0, 0], Vec::new()));
    assert_eq!(foreign_view(false, true), absent);
    assert_eq!(foreign_view(true, true), absent);
    assert_eq!(foreign_view(true, false), absent);
}

#[derive(WorthProducer)]
#[worth(name="allotment.allot", subject = Booking, version=2, output=Vec<u64>, emits(Span), rank=Booking::POSITION, owner=Booking::TRACK, footprint = global("nearest neighbors may span the whole partition"), reads(Booking::{AREA, END, POSITION, START, TRACK}, Span::START), probes(Windows, Starts, Areas))]
pub struct RevisedAllot;

worth_program! {
    pub struct RevisedAllotment;
    name:"allotment",



    declare: [Windows,Starts,Areas, Track,Booking,Span, RevisedAllot, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn settled_spans_and_spatial_postings_reopen_only_for_the_installed_producer_version() {
    let disk = RamDisk::new();
    let w = world(&disk, 1);
    let late = edit_ops(
        &w.s,
        vec![
            booking_op(w.track, 1, 10, 30, 0.1),
            booking_op(w.track, 2, 20, 40, 0.1),
        ],
    )
    .bookings[1];
    let settled = |s: &Session<Allotment>| {
        assert_eq!(answer(s, late), [1, 1, 10, 0]);
        let pin = s.pin().unwrap();
        let hits = pin.probe::<Areas>(area(0.1)).unwrap();
        assert_eq!(hits.len(), 2);
        hits.iter().map(|hit| hit.id().unwrap()).collect::<Vec<_>>()
    };
    let spans = settled(&w.s);
    let who = w.s.principal();
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    assert_eq!(woken(&w.calls), [1, 2]);
    let calls = w.calls.clone();
    drop(w);

    // The revised implementation emits no spans. Its version is the only
    // declaration change, so the old postings cannot be accepted as settled.
    let revised =
        worth_query_open::HomeBuilder::<RevisedAllotment>::new(RamMedia::new(&disk), config())
            .bind_row_producer::<RevisedAllot>(|_, _, _| Ok(Vec::new()))
            .open();
    assert!(
        matches!(revised, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations"))
    );

    let home = reopen(&disk, 1, &calls);
    assert_eq!(settled(&home.session(who).unwrap()), spans);
    assert!(woken(&calls).is_empty());
}
