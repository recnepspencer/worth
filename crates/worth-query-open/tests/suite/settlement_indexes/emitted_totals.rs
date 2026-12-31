use super::*;
use crate::suite::fixture::entrant;
use worth_query_host::SnapshotRead;

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="timetable.totals.group",groups(Span by (Span::START)))]
pub struct Starts;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="timetable.totals", group=Starts,leaf(Span::END),summary=worth_query_decl::ExactSum<i64>)]
pub struct Totals;

#[derive(WorthProducer)]
#[worth(name="timetable.count_earlier", subject = Booking, output=u64,
    rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK), probes_earlier(Windows))]
pub struct CountEarlier;

#[derive(WorthProducer)]
#[worth(name="timetable.assign_count", subject = Booking, output=u64, emits(Span),
    rank=Booking::POSITION, owner=Booking::TRACK, uses(CountEarlier), reads(Booking::{AREA, END}))]
pub struct AssignCount;

worth_program! {
    pub struct Calendar;
    name:"timetable.calendar",




    declare: [Windows, Track,Booking,Span,Marker, CountEarlier,AssignCount, Edit, Totals],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Calendar>, Error> {
    Ok(
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(disk), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<CountEarlier>(|_, _| Ok(0))
            .bind_row_producer::<AssignCount>(|r, id, rows| {
                let end = r.read_field(id, Booking::END)?;
                rows.put(
                    Ordinal(0),
                    NewSpan {
                        start: 1,
                        end,
                        label: 1,
                        area: r.read_field(id, Booking::AREA)?,
                    },
                )?;
                Ok(1)
            })
            .open()?
            .0,
    )
}

#[test]
fn emitted_totals_follow_replacements_and_hide_other_classes() -> Result<(), Error> {
    let pair = |result: worth_query_decl::lowering::Reduced<worth_query_decl::ExactSum<i64>>| {
        let worth_query_decl::lowering::Reduced::Complete(s) = result else {
            panic!("missing span")
        };
        s.total().unwrap()
    };
    let world =
        |n: u64| -> Result<_, Error> {
            let disk = RamDisk::new();
            let home = open(&disk)?;
            let who = principal(&home, "editor", EDITOR);
            let s = home.session(who)?;
            let outsider = entrant(&home, "other");
            let mut ops = vec![
                TimetableOp::InsertTrack {
                    scope: None,
                    calendar: 1,
                    support: 1,
                },
                booking_on_op(0, 1, 1, 4, 1.0),
            ];
            for i in 2..=n {
                ops.push(booking_on_op(0, i, 1, 5, i as f64));
            }
            let (out, _) = s.act(Run::fresh(Edit::ops(ops)))?.executed()?;
            let (track, first) = (out.tracks[0], out.bookings[0]);
            let total =
                s.pin()?.reduction::<Totals>(
                    &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
                )?;
            assert_eq!(pair(total), (n, 4 + 5 * i128::from(n - 1)));
            s.act(Run::fresh(Edit::one(TimetableOp::SetBookingEnd {
                booking: first,
                end: 9,
            })))?
            .executed()?;
            let total =
                s.pin()?.reduction::<Totals>(
                    &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
                )?;
            assert_eq!(pair(total), (n, 9 + 5 * i128::from(n - 1)));
            worth_query_ops::OpsHome::new(&home).checkpoint()?;
            drop(s);
            drop(home);
            let home = open(&disk)?;
            let s = home.session(who)?;
            let recovered = s.pin()?.reduction::<Totals>(
                &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
            )?;
            assert_eq!(pair(recovered), pair(total));
            let hidden = home.session(outsider)?.pin()?.reduction::<Totals>(
                &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
            );
            s.act(Run::fresh(Edit::one(TimetableOp::DeleteBooking {
                booking: first,
            })))?
            .executed()?;
            let remaining = s.pin()?.reduction::<Totals>(
                &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
            )?;
            assert_eq!(pair(remaining), (n - 1, 5 * i128::from(n - 1)));
            drop(s);
            drop(home);
            let home = open(&disk)?;
            let after = home.session(who)?.pin()?.reduction::<Totals>(
                &worth_query_decl::lowering::GroupRef::<Starts>::new(track, (1,)),
            )?;
            assert_eq!(pair(after), pair(remaining));
            assert_eq!(hidden?, worth_query_decl::lowering::Reduced::Undisclosed);
            Ok(())
        };
    world(1)?;
    world(3)?;
    Ok(())
}

#[test]
fn count_only_earlier_probe_does_not_cycle_with_its_downstream_writer() {
    let home =
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_producer::<CountEarlier>(|r, id| {
                let track = r.read_field(id, Booking::TRACK)?;
                Ok(r.earlier().probe::<Windows>(track, 5)?.len() as u64)
            })
            .bind_row_producer::<AssignCount>(|r, id, rows| {
                let count = r.output::<CountEarlier>(id)?.unwrap();
                rows.put(
                    Ordinal(0),
                    NewSpan {
                        start: 1,
                        end: 10,
                        label: count,
                        area: area(0.1),
                    },
                )?;
                Ok(count)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "planner", EDITOR);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 2,
            },
            booking_on_op(0, 1, 1, 10, 0.1),
            booking_on_op(0, 2, 1, 10, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (first, second) = (out.bookings[0], out.bookings[1]);
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<AssignCount>(first).unwrap(), Some(0));
    assert_eq!(pin.output::<AssignCount>(second).unwrap(), Some(1));
}
