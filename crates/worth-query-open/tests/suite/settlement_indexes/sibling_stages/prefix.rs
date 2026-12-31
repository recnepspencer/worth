use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="schedule.prefix", subject = Inspection, output=u64, rank=Booking::POSITION, owner=Booking::TRACK)]
pub struct Prefix;
#[derive(WorthProducer)]
#[worth(name="schedule.read_prefix", subject = Inspection, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, uses(Prefix))]
pub struct ReadPrefix;

worth_program! {
    pub struct Ordered;
    name:"ordered.schedule",


    declare: [Track,Booking,Inspection,Span, Split,Prefix,ReadPrefix, Edit, Checks],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn emitted_siblings_share_positions_but_equal_authored_root_ranks_are_rejected() {
    let home =
        worth_query_open::HomeBuilder::<Ordered>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Split>(split)
            .bind_producer::<Prefix>(|r, _| Ok(r.earlier().subjects()?.len() as u64))
            .bind_producer::<ReadPrefix>(|r, id| {
                let value = r.output::<Prefix>(id)?.unwrap();
                Ok(value + 10 * r.rank()?.unwrap())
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
            TimetableOp::InsertBookingOnTrack {
                track_idx: 0,
                scope: None,
                position: 2,
                start: 50,
                end: 10,
                area: area(0.1),
                marker: true,
            },
            marker_on_op(0, 1, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (track, first) = (out.tracks[0], out.bookings[1]);
    let counts = || {
        let pin = s.pin().unwrap();
        pin.query(Checks)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                pin.output::<ReadPrefix>(row.id().unwrap())
                    .unwrap()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(), [10, 10, 22, 22]);
    let before = s.pin().unwrap().commit();
    let tied = s.act(Run::fresh(Edit::one(booking_row_op(marker(track, 1, 0.1)))));
    assert!(matches!(
        tied,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
    ));
    assert_eq!(s.pin().unwrap().commit(), before);
    s.act(Run::fresh(Edit::one(TimetableOp::SetBookingPosition {
        booking: first,
        position: 3,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(counts(), [32, 32, 20, 20]);
}
