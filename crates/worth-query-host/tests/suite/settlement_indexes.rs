//! A timetable partitions proposals by calendar and track. Each marker
//! resolves just the adjacent starts and the intervals covering its time.
use super::fixture::{config, principal, EDITOR};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, SpatialBox, WorthAction,
    WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, Emit, Error, ExecutionRequestPolicy, Home, IndexProbe, RamDisk, RamMedia, Run, Session,
    Value, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "timetable.track", unique(calendar, support))]
pub struct Track {
    pub calendar: u64,
    pub support: u64,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.booking",disclosed_with=Track)]
pub struct Booking {
    pub track: EntityRef<Track>,
    pub position: u64,
    pub start: i64,
    pub end: i64,
    pub area: SpatialBox<2>,
    pub marker: bool,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.span",disclosed_with=Track)]
pub struct Span {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
    pub label: u64,
    pub area: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(entity="timetable.marker",disclosed_with=Track)]
pub struct Marker {
    pub track: EntityRef<Track>,
    pub time: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index="timetable.windows",on=Span,interval(start,end))]
pub struct Windows;
#[derive(WorthManagedIndex)]
#[worth(index="timetable.starts",on=Span,ordered(start,label))]
pub struct Starts;
#[derive(WorthMultikeyIndex)]
#[worth(index="timetable.areas",on=Span,spatial(area))]
pub struct Areas;
#[derive(WorthProducer)]
#[worth(producer="timetable.assign",evaluation=fresh,output=u64,reads(Booking,Span),required,
 emits(Span,Marker),rank=Booking::POSITION,owner=Booking::TRACK,stage=1)]
pub struct Assign;
#[derive(WorthProducer)]
#[worth(producer="timetable.early",evaluation=fresh,output=u64,reads(Booking,Span),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct Early;
#[derive(WorthProducer)]
#[worth(producer="timetable.check",evaluation=fresh,output=u64,reads(Booking,Span),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=2)]
pub struct Check;
#[derive(WorthProducer)]
#[worth(producer="timetable.resolve",evaluation=fresh,output=Vec<u64>,reads(Marker,Span),required)]
pub struct Resolve;
#[derive(WorthProducer)]
#[worth(producer="timetable.total",evaluation=fresh,output=u64,reads(Marker),required)]
pub struct Total;
#[derive(WorthAction)]
#[worth(action = "timetable.edit", writes(Booking, Track))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(query="timetable.markers",from=Marker,public,order_by(time))]
pub struct Markers;
worth_program! {
    pub struct Timetable;
    name:"timetable",
    entities:[Track,Booking,Span,Marker],
    indexes:[Windows,Starts,Areas],
    actions:[Edit],
    producers:[Early,Assign,Check,Resolve,Total],
    queries:[Markers],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

mod dependencies;
mod first_neighbor;
mod linked_spans;
mod ownership;
mod sibling_stages;
mod subscriptions;
mod terminal_rows;
type Calls = Arc<Mutex<Vec<u64>>>;
fn open(disk: &RamDisk, workers: usize, calls: Calls) -> Home<Timetable> {
    open_with_events(disk, workers, calls, Calls::default())
}

fn open_with_events(
    disk: &RamDisk,
    workers: usize,
    calls: Calls,
    events: Calls,
) -> Home<Timetable> {
    timetable(disk, workers, calls, events, false)
}

fn timetable(
    disk: &RamDisk,
    workers: usize,
    calls: Calls,
    events: Calls,
    first: bool,
) -> Home<Timetable> {
    let illegal_probe = move |reads: &mut worth_query_host::ProducerReads<'_, '_, '_>,
                              track,
                              start| {
        if first {
            let _caught = reads.probe_owned_first::<Starts>(
                track,
                &IndexProbe::pred([Value::Int(start), Value::UInt(0)]),
            );
        } else {
            let _caught = reads.probe_owned::<Windows>(track, &IndexProbe::Stab(Value::Int(start)));
        }
    };
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Timetable>::builder(RamMedia::new(disk), config().workers(policy))
        .produce::<Early, Booking>(move |reads, id| {
            if reads.rank()? == Some(u64::MAX) {
                let track = reads.field(id, Booking::TRACK)?;
                illegal_probe(reads, track, 0);
            }
            Ok(0)
        })
        .produce_rows::<Assign, Booking>(move |reads, id, rows| {
            let track = reads.field(id, Booking::TRACK)?;
            let position = reads.field(id, Booking::POSITION)?;
            let start = reads.field(id, Booking::START)?;
            if position == 0 {
                illegal_probe(reads, track, start);
            }
            if reads.field(id, Booking::MARKER)? {
                rows.put(&start.to_le_bytes(), Marker { track, time: start })?;
            } else {
                rows.put(
                    b"span",
                    Span {
                        track,
                        start,
                        end: reads.field(id, Booking::END)?,
                        label: position,
                        area: reads.field(id, Booking::AREA)?,
                    },
                )?;
            }
            Ok(position)
        })
        .produce::<Check, Booking>(move |reads, id| {
            if !reads.field(id, Booking::MARKER)? {
                return Ok(0);
            }
            let track = reads.field(id, Booking::TRACK)?;
            let query = IndexProbe::overlapping(reads.field(id, Booking::AREA)?).unwrap();
            calls.lock().unwrap().push(reads.rank()?.unwrap());
            assert!(reads.probe_owned_first::<Areas>(track, &query).is_err());
            let hits = reads.probe_owned::<Areas>(track, &query)?;
            Ok(hits.len() as u64)
        })
        .produce::<Total, Marker>(|reads, id| {
            let hits = reads.produced::<Resolve, _>(id)?.unwrap_or_default();
            Ok(hits.into_iter().skip(2).sum())
        })
        .produce::<Resolve, Marker>(move |reads, id| {
            let track = reads.field(id, Marker::TRACK)?;
            let time = reads.field(id, Marker::TIME)?;
            events.lock().unwrap().push(time as u64);
            let mut result = Vec::new();
            for probe in [
                IndexProbe::pred([Value::Int(time), Value::UInt(0)]),
                IndexProbe::succ([Value::Int(time), Value::UInt(u64::MAX)]),
            ] {
                let adjacent = reads.probe_owned::<Starts>(track, &probe)?;
                result.push(match adjacent.first() {
                    Some(row) => reads.field(*row, Span::LABEL)?,
                    None => 0,
                });
            }
            for row in reads.probe_owned::<Windows>(track, &IndexProbe::Stab(Value::Int(time)))? {
                result.push(reads.field(row, Span::LABEL)?);
            }
            Ok(result)
        })
        .open()
        .unwrap()
        .0
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x, 0.1], [x + 0.1, 0.2]).unwrap()
}
fn booking(track: EntityRef<Track>, position: u64, start: i64, end: i64, x: f64) -> Booking {
    Booking {
        track,
        position,
        start,
        end,
        area: area(x),
        marker: false,
    }
}
fn marker(track: EntityRef<Track>, position: u64, x: f64) -> Booking {
    Booking {
        marker: true,
        ..booking(track, position, 10, 10, x)
    }
}
fn answer(s: &Session<Timetable>) -> Vec<u64> {
    let pin = s.pin().unwrap();
    let id = pin.query(Markers).unwrap().rows()[0].id().unwrap();
    let value = pin.produced::<Resolve, _>(id).unwrap().unwrap();
    assert_eq!(
        pin.produced::<Total, _>(id).unwrap(),
        Some(value.iter().skip(2).sum())
    );
    value
}

fn journey(workers: usize) -> (Vec<Vec<u64>>, Vec<u8>) {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = open(&disk, workers, calls.clone());
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, reader, left, right), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let other = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            d.insert(booking(other, 2, 9, 20, 0.1))?;
            let reader = d.insert(marker(track, 20, 0.1))?;
            let right = d.insert(booking(track, 30, 12, 20, 0.1))?;
            let left = d.insert(booking(track, 7, 8, 15, 0.1))?;
            d.insert(booking(track, 3, 4, 10, 0.1))?;
            for rank in 40..56 {
                d.insert(booking(track, rank, rank as i64, 100, 0.1))?;
            }
            Ok((track, reader, left, right))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().produced::<Check, _>(reader).unwrap(),
        Some(2)
    );
    assert_eq!(*calls.lock().unwrap(), [20]);
    let mut results = vec![answer(&s)];
    assert_eq!(results[0], [7, 30, 3, 7]);
    home.checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = open(&disk, workers, calls.clone());
    let s = home.session(who).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(left))
        .and_then(Acted::executed)
        .unwrap();
    results.push(answer(&s));
    assert_eq!(results[1], [3, 30, 3]);
    s.history().undo().unwrap();
    assert_eq!(answer(&s), results[0]);
    s.history().redo().unwrap();
    assert_eq!(answer(&s), results[1]);
    let fork = s.branches().create("alternate").unwrap();
    s.branches().switch(fork).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.delete(right)?;
        d.insert(booking(track, 1, 9, 10, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    results.push(answer(&s));
    assert_eq!(results[2], [1, 40, 1, 3]);
    s.branches().switch(MAIN).unwrap();
    assert_eq!(answer(&s), results[1]);
    (results, pages)
}

#[test]
fn private_roots_feed_ranked_and_terminal_readers_across_history() {
    let serial = journey(1);
    let parallel = journey(8);
    assert_eq!(serial.0, parallel.0);
    // Includes each settled node's read stamps and probe subscriptions.
    assert!(serial.1 == parallel.1);
}

#[test]
fn same_stage_and_forward_reads_cannot_be_caught_even_on_an_empty_index() {
    for (rank, first) in [(0, false), (u64::MAX, false), (0, true), (u64::MAX, true)] {
        let home = timetable(
            &RamDisk::new(),
            1,
            Calls::default(),
            Calls::default(),
            first,
        );
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who).unwrap();
        let before = s.pin().unwrap().commit();
        let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, rank, 0, 10, 0.0))
        });
        assert!(
            matches!(&result, Err(Error::ProducerRefused { reason }) if reason.contains("strict predecessor order")),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}
