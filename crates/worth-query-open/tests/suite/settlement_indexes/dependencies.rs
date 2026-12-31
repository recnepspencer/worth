use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="calendar.length", subject = Track, output=u64, reads(Track::SUPPORT))]
pub struct Length;

#[derive(WorthProducer)]
#[worth(name="calendar.allocate", subject = Track, output=u64, uses(Length), emits(Span), reads(Track::SUPPORT))]
pub struct Allocate;

#[derive(WorthProducer)]
#[worth(name="calendar.count", subject = Track, output=u64, reads(Track::SUPPORT, Span::LABEL), probes(Windows))]
pub struct Count;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "calendar.change_op")]
#[repr(u8)]
pub enum ChangeOp {
    Insert { calendar: u64, support: u64 } = 1,
    Delete { track: EntityRef<Track> } = 2,
}

#[worth_query_host::action(name = "calendar.change", writes(Track))]
pub fn change(
    d: &mut Draft<'_, Calendar, Change>,
    op: ChangeOp,
) -> Result<Option<EntityRef<Track>>, Error> {
    match op {
        ChangeOp::Insert { calendar, support } => Ok(Some(d.insert(Track { calendar, support })?)),
        ChangeOp::Delete { track } => {
            d.delete(track)?;
            Ok(None)
        }
    }
}

worth_program! {
    pub struct Calendar;
    name:"calendar",



    declare: [Windows, Track,Span, Length,Allocate,Count, Change],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn calendar() -> Session<Calendar> {
    let home =
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Length>(|reads, id| Ok(reads.read_field(id, Track::SUPPORT)? * 2))
            .bind_row_producer::<Allocate>(|reads, track, rows| {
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
            .bind_producer::<Count>(|reads, id| {
                let hits = reads.probe::<Windows>(id, 7)?;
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
        .act(Run::fresh(Change {
            op: ChangeOp::Insert {
                calendar: 1,
                support: 4,
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let track = track.unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<Allocate>(track).unwrap(), Some(8));
    assert_eq!(pin.output::<Count>(track).unwrap(), Some(1));
    s.act(Run::fresh(Change {
        op: ChangeOp::Delete { track },
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().probe::<Windows>(7).unwrap().is_empty());
}

#[derive(WorthIndex)]
#[worth(name = "authored.booking_starts", on = Booking, ordered(start))]
pub struct BookingStarts;

#[derive(WorthProducer)]
#[worth(name="authored.length", subject = Booking, output=u64, reads(Booking::{END, START}))]
pub struct BookingLength;

#[derive(WorthProducer)]
#[worth(name="authored.allocate", subject = Booking, output=u64, uses(BookingLength), emits(Span), reads(Booking::START))]
pub struct AllocateFromBooking;

#[derive(WorthProducer)]
#[worth(name="authored.count", subject = Track, output=u64, reads(Track::SUPPORT, Span::LABEL), probes(Windows))]
pub struct CountSpans;

#[worth_query_host::action(name = "authored.change", writes(Track, Booking))]
pub fn change_authored(
    d: &mut Draft<'_, AuthoredIndexed, ChangeAuthored>,
) -> Result<(EntityRef<Track>, EntityRef<Booking>), Error> {
    let track = d.insert(Track {
        calendar: 1,
        support: 1,
    })?;
    let row = d.insert(booking(track, 1, 10, 15, 0.1))?;
    Ok((track, row))
}

worth_program! {
    pub struct AuthoredIndexed;
    name:"authored_indexed",



    declare: [BookingStarts,Windows, Track,Booking,Span, BookingLength,AllocateFromBooking,CountSpans, ChangeAuthored],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn authored_indexed_child_scalar_feeds_an_unranked_emitter() {
    let home = worth_query_open::HomeBuilder::<AuthoredIndexed>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    )
    .bind_producer::<BookingLength>(|reads, id| {
        Ok((reads.read_field(id, Booking::END)? - reads.read_field(id, Booking::START)?) as u64)
    })
    .bind_row_producer::<AllocateFromBooking>(|reads, id, rows| {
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
    .bind_producer::<CountSpans>(|reads, id| {
        let hits = reads.probe::<Windows>(id, 12)?;
        assert_eq!(hits.len(), 1);
        Ok(hits.len() as u64)
    })
    .open()
    .unwrap()
    .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let ((track, row), _) = s
        .act(Run::fresh(ChangeAuthored {}))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<AllocateFromBooking>(row).unwrap(), Some(5));
    assert_eq!(pin.output::<CountSpans>(track).unwrap(), Some(1));
}

#[test]
fn an_early_probe_sees_later_stage_spans_only_from_lower_ranks() {
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    let home = worth_query_open::HomeBuilder::<Timetable>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_footprint(Booking::POSITION, 1, |rank| {
        worth_query_decl::lowering::Footprint::Keys(vec![rank])
    })
    .bind_producer::<Early>(|r, id| {
        let track = r.read_field(id, Booking::TRACK)?;
        let hits = r.earlier().probe::<Windows>(track, 5)?;
        let mut total = 0;
        for span in hits {
            total += r.earlier().read_field(span, Span::LABEL)?;
        }
        Ok(total)
    })
    .bind_row_producer::<Assign>(|r, id, rows| {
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
    .bind_producer::<Check>(|_, _| Ok(0))
    .bind_producer::<Resolve>(|_, _| Ok(Vec::new()))
    .bind_producer::<Total>(|_, _| Ok(0))
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 2,
            },
            booking_on_op(0, 8, 1, 9, 0.1),
            booking_on_op(1, 1, 1, 9, 0.1),
            booking_on_op(0, 4, 1, 9, 0.1),
            booking_on_op(0, 2, 1, 9, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let [first, second, last] = [out.bookings[3], out.bookings[2], out.bookings[0]];
    let totals = || {
        let pin = s.pin().unwrap();
        [first, second, last].map(|id| pin.output::<Early>(id).unwrap().unwrap())
    };
    assert_eq!(totals(), [0, 2, 6]);
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
        booking: first,
        start: 6,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(totals(), [0, 0, 4]);
}
