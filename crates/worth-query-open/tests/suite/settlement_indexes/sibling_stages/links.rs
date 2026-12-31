use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="schedule.assigned_to",from=Inspection,to=Track)]
pub struct AssignedTo;

#[derive(WorthProducer)]
#[worth(name="schedule.count", subject = Inspection, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Inspection::TIME, Track::CALENDAR), outgoing(AssignedTo))]
pub struct Count;

#[derive(WorthProducer)]
#[worth(name="schedule.allocate", subject = Inspection, output=u64, emits(AssignedTo), rank=Booking::POSITION, owner=Booking::TRACK, uses(Count), reads(Inspection::{TIME, TRACK}, Track::CALENDAR), incoming(AssignedTo))]
pub struct Allocate;

worth_program! {
    pub struct Assignments;
    name:"schedule.assignments",



    declare: [Track,Booking,Inspection,Span, Split,Count,Allocate, Edit, Checks, AssignedTo],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn earlier_inspections_supply_assignments_from_a_later_stage() {
    let home =
        worth_query_open::HomeBuilder::<Assignments>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Split>(split)
            .bind_producer::<Count>(|r, _| {
                let mut count = 0;
                for earlier in r.earlier().subjects()? {
                    count += r.outgoing::<AssignedTo>(earlier)?.len() as u64;
                }
                Ok(count)
            })
            .bind_row_producer::<Allocate>(|r, id, rows| {
                let track = r.read_field(id, Inspection::TRACK)?;
                rows.link::<AssignedTo>(id.into(), track.into())?;
                Ok(1)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    s.act(Run::fresh(Edit::ops(vec![
        TimetableOp::InsertTrack {
            scope: None,
            calendar: 1,
            support: 1,
        },
        marker_on_op(0, 1, 0.1),
        TimetableOp::InsertBookingOnTrack {
            track_idx: 0,
            scope: None,
            position: 2,
            start: 50,
            end: 10,
            area: area(0.1),
            marker: true,
        },
    ])))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let counts = pin
        .query(Checks)
        .unwrap()
        .rows()
        .iter()
        .map(|row| pin.output::<Count>(row.id().unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(counts, [Some(0), Some(0), Some(2), Some(2)]);
}

#[derive(Clone, Copy)]
enum Dependency {
    Direct,
    Feedback,
    SameStage,
}

fn refused_assignment(dependency: Dependency) {
    let home =
        worth_query_open::HomeBuilder::<Assignments>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Split>(split)
            .bind_producer::<Count>(move |r, id| {
                if r.read_field(id, Inspection::TIME)? >= 0 {
                    return Ok(0);
                }
                let assigned = match dependency {
                    Dependency::Direct => r.outgoing::<AssignedTo>(id)?,
                    Dependency::Feedback => r.outgoing::<AssignedTo>(id).unwrap_or_default(),
                    Dependency::SameStage => return Ok(0),
                };
                Ok(assigned.len() as u64)
            })
            .bind_row_producer::<Allocate>(move |r, id, rows| {
                let track = r.read_field(id, Inspection::TRACK)?;
                let assign = match dependency {
                    Dependency::Direct => true,
                    // An empty range would justify its own continued absence.
                    Dependency::Feedback => r.output::<Count>(id)? != Some(0),
                    Dependency::SameStage => {
                        if r.read_field(id, Inspection::TIME)? < 0 {
                            let _caught = r.incoming::<AssignedTo>(track);
                        }
                        false
                    }
                };
                if assign {
                    rows.link::<AssignedTo>(id.into(), track.into())?;
                }
                Ok(u64::from(assign))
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
            marker_on_op(0, 1, 0.1),
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (track, booking) = (out.tracks[0], out.bookings[0]);
    let before = s.pin().unwrap();
    let inspection = before.query(Checks).unwrap().rows()[0].id().unwrap();
    assert_eq!(
        before.edge::<AssignedTo>(inspection, track).unwrap(),
        matches!(dependency, Dependency::Direct)
    );
    // Enable the read on the first inspection without replacing either endpoint.
    let result = s.act(Run::fresh(Edit::one(TimetableOp::SetBookingStart {
        booking,
        start: -1,
    })));
    assert!(
        matches!(
            &result,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}, published count: {:?}",
        s.pin().unwrap().output::<Count>(inspection)
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
}

#[test]
fn visible_endpoints_do_not_expose_a_later_assignment() {
    refused_assignment(Dependency::Direct);
}

#[test]
fn catching_an_empty_assignment_read_cannot_feed_its_writer() {
    refused_assignment(Dependency::Feedback);
}

#[test]
fn a_writer_cannot_catch_a_read_of_its_own_empty_reverse_range() {
    refused_assignment(Dependency::SameStage);
}
