use super::*;

#[derive(WorthSchema)]
#[worth(relation="schedule.assigned_to",from=Inspection,to=Track)]
pub struct AssignedTo;

#[derive(WorthProducer)]
#[worth(producer="schedule.count",evaluation=fresh,output=u64,reads(Inspection,Track),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=1)]
pub struct Count;

#[derive(WorthProducer)]
#[worth(producer="schedule.allocate",evaluation=fresh,output=u64,reads(Inspection,Track),required,
 emits(AssignedTo),rank=Booking::POSITION,owner=Booking::TRACK,stage=2)]
pub struct Allocate;

worth_program! {
    pub struct Assignments;
    name:"schedule.assignments",
    entities:[Track,Booking,Inspection,Span],
    relations:[AssignedTo],
    actions:[Edit],
    producers:[Split,Count,Allocate],
    queries:[Checks],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy)]
enum Dependency {
    Direct,
    Feedback,
    SameStage,
}

fn refused_assignment(dependency: Dependency) {
    let home = Home::<Assignments>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Split, Booking>(split)
        .produce::<Count, Inspection>(move |r, id| {
            if r.field(id, Inspection::TIME)? >= 0 {
                return Ok(0);
            }
            let assigned = match dependency {
                Dependency::Direct => r.neighbors::<AssignedTo>(id)?,
                Dependency::Feedback => r.neighbors::<AssignedTo>(id).unwrap_or_default(),
                Dependency::SameStage => return Ok(0),
            };
            Ok(assigned.len() as u64)
        })
        .produce_rows::<Allocate, Inspection>(move |r, id, rows| {
            let track = r.field(id, Inspection::TRACK)?;
            let assign = match dependency {
                Dependency::Direct => true,
                // An empty range would justify its own continued absence.
                Dependency::Feedback => r.produced::<Count, _>(id)? != Some(0),
                Dependency::SameStage => {
                    if r.field(id, Inspection::TIME)? < 0 {
                        let _caught = r.neighbors_in::<AssignedTo>(track);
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
    let ((track, booking), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((track, d.insert(marker(track, 1, 0.1))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    let inspection = before.query(Checks).unwrap().rows()[0].id().unwrap();
    assert_eq!(
        before.edge::<AssignedTo>(inspection, track).unwrap(),
        matches!(dependency, Dependency::Direct)
    );
    // Enable the read on the first inspection without replacing either endpoint.
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(booking, Booking::START, -1)
    });
    assert!(
        matches!(&result, Err(Error::ProducerRefused { reason })
            if reason.contains("strict predecessor order")),
        "{result:?}, published count: {:?}",
        s.pin().unwrap().produced::<Count, _>(inspection)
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
