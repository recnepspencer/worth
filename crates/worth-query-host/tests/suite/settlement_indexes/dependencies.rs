use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(producer="calendar.length", subject = Track, output=u64, reads(Track::SUPPORT))]
pub struct Length;

#[derive(WorthProducer)]
#[worth(producer="calendar.allocate", subject = Track, output=u64, uses(Length), emits(Span), reads(Track::SUPPORT))]
pub struct Allocate;

#[derive(WorthProducer)]
#[worth(producer="calendar.count", subject = Track, output=u64, reads(Track::SUPPORT, Span::LABEL), probes(Windows))]
pub struct Count;

#[derive(WorthAction)]
#[worth(action = "calendar.change", writes(Track))]
pub struct Change {}

worth_program! {
    pub struct Calendar;
    name:"calendar",
    entities:[Track,Span],
    indexes:[Windows],
    actions:[Change],
    producers:[Length,Allocate,Count],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn calendar() -> Session<Calendar> {
    let home = Home::<Calendar>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Length>(|reads, id| Ok(reads.read_field(id, Track::SUPPORT)? * 2))
        .produce_rows::<Allocate>(|reads, track, rows| {
            let length = reads.output::<Length>(track)?.unwrap_or_default();
            rows.put(
                Ordinal(0),
                NewSpan {
                    start: 0,
                    end: length as i64,
                    label: 1,
                    area: area(0.1),
                },
            )?;
            Ok(length)
        })
        .produce::<Count>(|reads, id| {
            let hits = reads.probe::<Windows>(id, &IndexProbe::Stab(Value::Int(7)))?;
            // A later wake must not mask an early read of the empty partition.
            assert_eq!(hits.len(), 1);
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0;
    home.session(principal(&home, "editor", EDITOR)).unwrap()
}

#[test]
fn scalar_feeds_an_unranked_writer_before_the_index_is_read() {
    let s = calendar();
    let (track, _) = s
        .act(Run::fresh(s.principal(), Change {}), |d, _| {
            d.insert(Track {
                calendar: 1,
                support: 4,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<Allocate>(track).unwrap(), Some(8));
    assert_eq!(pin.output::<Count>(track).unwrap(), Some(1));
    s.act(Run::fresh(s.principal(), Change {}), |d, _| d.delete(track))
        .and_then(Acted::executed)
        .unwrap();
    assert!(s
        .pin()
        .unwrap()
        .probe::<Windows>(&IndexProbe::Stab(Value::Int(7)))
        .unwrap()
        .is_empty());
}

#[derive(WorthManagedIndex)]
#[worth(index = "authored.booking_starts", on = Booking, ordered(start))]
pub struct BookingStarts;

#[derive(WorthProducer)]
#[worth(producer="authored.length", subject = Booking, output=u64, reads(Booking::{END, START}))]
pub struct BookingLength;

#[derive(WorthProducer)]
#[worth(producer="authored.allocate", subject = Booking, output=u64, uses(BookingLength), emits(Span), reads(Booking::START))]
pub struct AllocateFromBooking;

#[derive(WorthProducer)]
#[worth(producer="authored.count", subject = Track, output=u64, reads(Track::SUPPORT, Span::LABEL), probes(Windows))]
pub struct CountSpans;

#[derive(WorthAction)]
#[worth(action = "authored.change", writes(Track, Booking))]
pub struct ChangeAuthored {}

worth_program! {
    pub struct AuthoredIndexed;
    name:"authored_indexed",
    entities:[Track,Booking,Span],
    indexes:[BookingStarts,Windows],
    actions:[ChangeAuthored],
    producers:[BookingLength,AllocateFromBooking,CountSpans],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn authored_indexed_child_scalar_feeds_an_unranked_emitter() {
    let home = Home::<AuthoredIndexed>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<BookingLength>(|reads, id| {
            Ok(
                (reads.read_field(id, Booking::END)? - reads.read_field(id, Booking::START)?)
                    as u64,
            )
        })
        .produce_rows::<AllocateFromBooking>(|reads, id, rows| {
            let length = reads.output::<BookingLength>(id)?.unwrap_or_default();

            let start = reads.read_field(id, Booking::START)?;
            rows.put(
                Ordinal(0),
                NewSpan {
                    start,
                    end: start + length as i64,
                    label: 1,
                    area: area(0.1),
                },
            )?;
            Ok(length)
        })
        .produce::<CountSpans>(|reads, id| {
            let hits = reads.probe::<Windows>(id, &IndexProbe::Stab(Value::Int(12)))?;
            assert_eq!(hits.len(), 1);
            Ok(hits.len() as u64)
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ((track, row), _) = s
        .act(Run::fresh(s.principal(), ChangeAuthored {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let row = d.insert(booking(track, 1, 10, 15, 0.1))?;
            Ok((track, row))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<AllocateFromBooking>(row).unwrap(), Some(5));
    assert_eq!(pin.output::<CountSpans>(track).unwrap(), Some(1));
}

#[test]
fn an_early_probe_sees_later_stage_spans_only_from_lower_ranks() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = Home::<Timetable>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<Early>(|r, id| {
            let track = r.read_field(id, Booking::TRACK)?;
            let hits = r
                .earlier()
                .probe::<Windows>(track, &IndexProbe::Stab(Value::Int(5)))?;
            let mut total = 0;
            for span in hits {
                total += r.earlier().read_field(span, Span::LABEL)?;
            }
            Ok(total)
        })
        .produce_rows::<Assign>(|r, id, rows| {
            let label = r.read_field(id, Booking::POSITION)?;
            rows.put(
                Ordinal(0),
                NewSpan {
                    start: r.read_field(id, Booking::START)?,
                    end: r.read_field(id, Booking::END)?,
                    area: area(0.1),
                    label,
                },
            )?;
            Ok(label)
        })
        .produce::<Check>(|_, _| Ok(0))
        .produce::<Resolve>(|_, _| Ok(Vec::new()))
        .produce::<Total>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ([first, second, last], _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let other = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            let last = d.insert(booking(track, 8, 1, 9, 0.1))?;
            d.insert(booking(other, 1, 1, 9, 0.1))?;
            let second = d.insert(booking(track, 4, 1, 9, 0.1))?;
            let first = d.insert(booking(track, 2, 1, 9, 0.1))?;
            Ok([first, second, last])
        })
        .and_then(Acted::executed)
        .unwrap();
    let totals = || {
        let pin = s.pin().unwrap();
        [first, second, last].map(|id| pin.output::<Early>(id).unwrap().unwrap())
    };
    assert_eq!(totals(), [0, 2, 6]);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.set(first, Booking::START, 6)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(totals(), [0, 0, 4]);
}
