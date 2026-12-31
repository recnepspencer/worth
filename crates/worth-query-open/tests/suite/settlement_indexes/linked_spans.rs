//! Only the booking has producers. Its linked span has no index of its own.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="timetable.has_span",from=Booking,to=Span)]
pub struct HasSpan;

#[derive(WorthProducer)]
#[worth(name="timetable.split", subject = Booking, output=u64, emits(Span,HasSpan), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, END, START}))]
pub struct Split;

#[derive(WorthProducer)]
#[worth(name="timetable.check", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Span::LABEL), outgoing(HasSpan))]
pub struct Check;

worth_program! {
    pub struct Linked;
    name:"timetable.linked",




    declare: [Track,Booking,Span, Split,Check, Edit, HasSpan],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn unindexed_spans_follow_downward_reorders_and_value_edits() {
    let home =
        worth_query_open::HomeBuilder::<Linked>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Split>(|r, id, rows| {
                let start = r.read_field(id, Booking::START)?;
                let label = start as u64;
                let span = rows.put(
                    Ordinal(0),
                    NewSpan {
                        start,
                        end: r.read_field(id, Booking::END)?,
                        label,
                        area: r.read_field(id, Booking::AREA)?,
                    },
                )?;
                rows.link::<HasSpan>(id.into(), span.into())?;
                Ok(label)
            })
            .bind_producer::<Check>(|r, id| {
                let mut total = 0;
                for span in r.outgoing::<HasSpan>(id)? {
                    total += r.read_field(span, Span::LABEL)?;
                }
                Ok(total)
            })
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
            booking_on_op(0, 5, 7, 12, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let id = out.bookings[0];
    let checked = || s.pin().unwrap().output::<Check>(id).unwrap();
    assert_eq!(checked(), Some(7));
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingPosition {
        booking: id,
        position: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(checked(), Some(7));
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
        booking: id,
        start: 9,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(checked(), Some(9));
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="timetable.assigned_to",from=Span,to=Track)]
pub struct AssignedTo;

#[derive(WorthProducer)]
#[worth(name="timetable.count", subject = Booking, output=u64, uses_earlier(LatestSpan), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::MARKER, Track::CALENDAR), reads_earlier(Span::LABEL), outgoing(HasSpan, AssignedTo))]
pub struct Count;

#[derive(WorthProducer)]
#[worth(name="timetable.allocate", subject = Booking, output=u64, emits(Span,HasSpan,AssignedTo), rank=Booking::POSITION, owner=Booking::TRACK, uses(Count), reads(Booking::{AREA, END, POSITION, START, TRACK}, Track::CALENDAR))]
pub struct Allocate;

#[derive(WorthProducer)]
#[worth(name="timetable.latest_span", subject = Booking, output=Option<EntityRef<Span>>, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{AREA, END, MARKER, POSITION, START, TRACK}, Span::LABEL), outgoing(HasSpan))]
pub struct LatestSpan;

worth_program! {
    pub struct Allocations;
    name:"timetable.allocations",




    declare: [Track,Booking,Span, Count,Allocate,LatestSpan, Edit, HasSpan,AssignedTo],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn only_earlier_bookings_supply_assignments_through_unindexed_spans() {
    let home =
        worth_query_open::HomeBuilder::<Allocations>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<Count>(|r, id| {
                if r.read_field(id, Booking::MARKER)? {
                    return Ok(r.outgoing::<HasSpan>(id)?.len() as u64);
                }
                let mut count = 0;
                for earlier in r.earlier().subjects()? {
                    if let Some(span) = r.earlier().output::<LatestSpan>(earlier)?.flatten() {
                        count += r.outgoing::<AssignedTo>(span)?.len() as u64;
                    }
                }
                Ok(count)
            })
            .bind_row_producer::<Allocate>(|r, id, rows| {
                let track = r.read_field(id, Booking::TRACK)?;
                let label = r.read_field(id, Booking::POSITION)?;
                let span = rows.put(
                    Ordinal(0),
                    NewSpan {
                        start: r.read_field(id, Booking::START)?,
                        end: r.read_field(id, Booking::END)?,
                        label,
                        area: r.read_field(id, Booking::AREA)?,
                    },
                )?;
                rows.link::<HasSpan>(id.into(), span.clone().into())?;
                rows.link::<AssignedTo>(span.into(), track.into())?;
                Ok(label)
            })
            .bind_producer::<LatestSpan>(|r, id| Ok(r.outgoing::<HasSpan>(id)?.pop()))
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
            booking_on_op(0, 1, 7, 12, 0.1),
            booking_on_op(0, 2, 12, 15, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (first, second) = (out.bookings[0], out.bookings[1]);
    let before = s.pin().unwrap();
    assert_eq!(before.output::<Count>(first).unwrap(), Some(0));
    assert_eq!(before.output::<Count>(second).unwrap(), Some(1));

    // The booking side of HasSpan is not the writer's local span anchor.
    let result = s.act(Run::fresh(Edit::one(TimetableOp::SetBookingMarker {
        booking: second,
        marker: true,
    })));
    assert!(
        matches!(
            &result,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
}
