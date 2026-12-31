//! Each marker owns just the covered gap up to the next marker.
use super::sibling_stages::{NewSegment, Segment, Segments, Times};
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthManagedIndex)]
#[worth(name="calendar.times",on=Marker,ordered(time))]
pub struct Moments;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="calendar.gap",from=Marker,to=Segment)]
pub struct Gap;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="calendar.source",from=Marker,to=Span)]
pub struct Source;

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Marker::{TIME,TRACK},Segment::END),incoming(Gap),outgoing(Gap),uses(Partition,Coverage),probes(Times))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="calendar.label", subject = Marker, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Marker::{TIME, TRACK}), probes(Moments))]
pub struct Label;

#[derive(WorthProducer)]
#[worth(name="calendar.boundaries", subject = Booking, output=u64, emits(Span,Marker,Source), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{END, POSITION, START}))]
pub struct Boundaries;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="calendar.partition", subject = Marker, output=u64, uses(Label), emits(Segment,Gap), reads(Marker::{TIME, TRACK}, Span::END, Segment::{END, START}), outgoing(Source), probes(Moments, Windows))]
pub struct Partition;

#[derive(WorthProducer)]
#[worth(name="calendar.coverage", subject = Marker, output=Vec<i64>, reads(Segment::{END, START}), outgoing(Gap))]
pub struct Coverage;

worth_program! {
    pub struct Calendar;
    name:"calendar",
    entities:[Track,Booking,Span,Marker,Segment],
    relations:[Gap,Source],
    indexes:[Windows,Moments,Times],
    actions:[Edit],
    producers:[Boundaries,Label,Partition,Coverage],
    queries:[Markers,Segments],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn builder(disk: &RamDisk, workers: usize) -> worth_query_open::HomeBuilder<Calendar> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .bind_row_producer::<Boundaries>(|r, id, rows| {
            let start = r.read_field(id, Booking::START)?;
            let end = r.read_field(id, Booking::END)?;
            let label = r.read_field(id, Booking::POSITION)?;
            let span = rows.put(
                Ordinal(0),
                NewSpan {
                    start,
                    end,
                    label,
                    area: area(0.1),
                },
            )?;
            let first = rows.put(Ordinal(0), NewMarker { time: start })?;
            let last = rows.put(Ordinal(1), NewMarker { time: end })?;
            rows.link::<Source>(first.into(), span.clone().into())?;
            rows.link::<Source>(last.into(), span.into())?;
            Ok(label)
        })
        .bind_producer::<Coverage>(|r, id| {
            let mut result = Vec::new();
            for segment in r.outgoing::<Gap>(id)? {
                result.push(r.read_field(segment, Segment::START)?);
                result.push(r.read_field(segment, Segment::END)?);
            }
            Ok(result)
        })
}

fn calendar(disk: &RamDisk, workers: usize, calls: Calls) -> Home<Calendar> {
    builder(disk, workers)
        .bind_producer::<Label>(|r, _| Ok(r.rank()?.unwrap()))
        .bind_row_producer::<Partition>(move |r, id, rows| {
            let track = r.read_field(id, Marker::TRACK)?;
            let start = r.read_field(id, Marker::TIME)?;
            calls.lock().unwrap().push(start as u64);
            let next = r.probe::<Moments>(track, &IndexProbe::succ([Value::Int(start)]))?;
            let Some(&next) = next.first() else {
                return Ok(0);
            };
            let end = r.read_field(next, Marker::TIME)?;
            let interior = start + (end - start) / 2;
            let hits = r.probe::<Windows>(track, &IndexProbe::Stab(Value::Int(interior)))?;
            if !hits.is_empty() {
                let slot = rows.put(Ordinal(0), NewSegment { start, end })?;
                rows.link::<Gap>(id.into(), slot.into())?;
            }
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0
}

fn check(s: &Session<Calendar>, expected: &[[i64; 2]]) {
    let pin = s.pin().unwrap();
    let rows = pin.query(Markers).unwrap();
    let actual: Vec<_> = rows
        .rows()
        .iter()
        .filter_map(|row| {
            let gap = pin.output::<Coverage>(row.id().unwrap()).unwrap().unwrap();
            (!gap.is_empty()).then_some(gap)
        })
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(pin.query(Segments).unwrap().rows().len(), expected.len());
}

fn partition(workers: usize) -> Vec<u8> {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let home = calendar(&disk, workers, calls.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, later), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 1, 10, 20, 0.1))?;
            let later = d.insert(booking(track, 2, 12, 22, 0.1))?;
            Ok((track, later))
        })
        .and_then(Acted::executed)
        .unwrap();
    check(&s, &[[10, 12], [12, 20], [20, 22]]);
    assert_eq!(take(&calls), [10, 12, 20, 22]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = calendar(&disk, workers, calls.clone());
    let s = home.session(who).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(booking(track, 3, 100, 110, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    let all = [[10, 12], [12, 20], [20, 22], [100, 110]];
    check(&s, &all);
    assert_eq!(take(&calls), [22, 100, 110]);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(later, Booking::START, 14)
    })
    .and_then(Acted::executed)
    .unwrap();
    let moved = [[10, 14], [14, 20], [20, 22], [100, 110]];
    check(&s, &moved);
    assert_eq!(take(&calls), [10, 14]);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(later, Booking::START, 12)
    })
    .and_then(Acted::executed)
    .unwrap();
    check(&s, &all);
    assert_eq!(take(&calls), [10, 12]);
    s.act(Run::fresh(who, Edit {}), |d, _| d.delete(later))
        .and_then(Acted::executed)
        .unwrap();
    let remaining = [[10, 20], [100, 110]];
    check(&s, &remaining);
    assert_eq!(take(&calls), [10, 20]);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    check(&s, &all);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    check(&s, &remaining);
    pages
}

fn take(calls: &Calls) -> Vec<u64> {
    let mut values = std::mem::take(&mut *calls.lock().unwrap());
    values.sort_unstable();
    values
}

#[test]
fn all_ranks_partition_local_gaps_across_reopen_and_rewind() {
    assert!(partition(1) == partition(8));
}

#[test]
fn later_insert_splits_only_the_covered_gap_and_isolated_owners_never_wake_it() {
    let calls = Calls::default();
    let home = calendar(&RamDisk::new(), 8, calls.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (track, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 1, 10, 20, 0.1))?;
            Ok(track)
        })
        .and_then(Acted::executed)
        .unwrap();
    check(&s, &[[10, 20]]);
    assert_eq!(take(&calls), [10, 20]);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        let other = d.insert(Track {
            calendar: 2,
            support: 1,
        })?;
        d.insert(booking(other, 2, 14, 18, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(&calls), [14, 18]);
    check(&s, &[[10, 20], [14, 18]]);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(booking(track, 2, 12, 22, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(&calls), [10, 12, 20, 22]);
    check(&s, &[[10, 12], [12, 20], [14, 18], [20, 22]]);
    // Neither endpoint enters an existing interior gap. The three
    // interior markers can wake only through their interval stabs.
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(booking(track, 3, 6, 24, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(&calls), [6, 10, 12, 20, 22, 24]);
    check(
        &s,
        &[[6, 10], [10, 12], [12, 20], [14, 18], [20, 22], [22, 24]],
    );
}

#[test]
fn terminal_writers_can_follow_later_ranked_links_and_outputs() {
    let home = builder(&RamDisk::new(), 8)
        .bind_producer::<Label>(|r, _| Ok(r.rank()?.unwrap()))
        .bind_row_producer::<Partition>(|r, id, rows| {
            let track = r.read_field(id, Marker::TRACK)?;
            let start = r.read_field(id, Marker::TIME)?;
            let next = r.probe::<Moments>(track, &IndexProbe::succ([Value::Int(start)]))?;
            if let Some(&next) = next.first() {
                let label = r.output::<Label>(next)?.unwrap();
                let span = r.outgoing::<Source>(next)?.pop().unwrap();
                if label > r.output::<Label>(id)?.unwrap() {
                    let end = r.read_field(span, Span::END)?;
                    let slot = rows.put(Ordinal(1), NewSegment { start, end })?;
                    rows.link::<Gap>(id.into(), slot.into())?;
                }
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        let track = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        d.insert(booking(track, 1, 10, 20, 0.1))?;
        d.insert(booking(track, u64::MAX, 12, 22, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    check(&s, &[[10, 22], [20, 22]]);
}

mod first_neighbor;
mod stratification;
