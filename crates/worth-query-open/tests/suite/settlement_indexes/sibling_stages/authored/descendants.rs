use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="schedule.expand", subject = Marker, output=u64, emits(Segment), rank=Booking::POSITION, owner=Booking::TRACK, reads(Marker::TIME))]
pub struct Expand;
#[derive(WorthProducer)]
#[worth(name="schedule.compare", subject = Segment, output=Vec<u64>, rank=Booking::POSITION, owner=Booking::TRACK, reads(Segment::{START, TRACK}), probes_earlier(Cover))]
pub struct Compare;

worth_program! {
    pub struct Pipeline;
    name:"schedule.pipeline",




    declare: [Cover,Values, Track,Booking,Task,Marker,Segment, Expand, Compare, Price, Change, Segments],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn pipeline(
    disk: &RamDisk,
    workers: usize,
    [prices, expansions, comparisons]: [Calls; 3],
) -> Home<Pipeline> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    worth_query_open::HomeBuilder::<Pipeline>::new(RamMedia::new(disk), config().workers(policy))
        .bind_footprint(Booking::POSITION, 1, |rank| {
            worth_query_decl::lowering::Footprint::Keys(vec![rank])
        })
        .bind_row_producer::<Price>(move |r, id, rows| {
            let value = r.read_field(id, Task::VALUE)?;
            prices.lock().unwrap().push(value);
            rows.put(Ordinal(0), NewMarker { time: value as i64 })?;
            Ok(vec![r.rank()?.unwrap()])
        })
        .bind_row_producer::<Expand>(move |r, id, rows| {
            let start = r.read_field(id, Marker::TIME)?;
            expansions.lock().unwrap().push(start as u64);
            rows.put(Ordinal(0), NewSegment { start, end: 101 })?;
            Ok(r.rank()?.unwrap())
        })
        .bind_producer::<Compare>(move |r, id| {
            let start = r.read_field(id, Segment::START)?;
            comparisons.lock().unwrap().push(start as u64);
            let mut result = vec![r.rank()?.unwrap()];
            if start == 50 {
                let track = r.read_field(id, Segment::TRACK)?;
                let probe = 100;
                let hits = r.earlier().probe::<Cover>(track, probe)?;
                let earlier = r.earlier().subjects()?;
                assert_eq!(hits, earlier);
                for other in hits {
                    result.push(r.read_field(other, Segment::START)? as u64);
                }
                result[1..].sort();
            }
            Ok(result)
        })
        .open()
        .unwrap()
        .0
}

fn answers(s: &Session<Pipeline>) -> Vec<Vec<u64>> {
    let pin = s.pin().unwrap();
    pin.query(Segments)
        .unwrap()
        .rows()
        .iter()
        .map(|row| pin.output::<Compare>(row.id().unwrap()).unwrap().unwrap())
        .collect()
}

#[test]
fn explicit_stages_follow_the_rank_of_an_authored_child_through_two_emissions() -> Result<(), Error>
{
    let disk = RamDisk::new();
    let calls = <[Calls; 3]>::default();
    let take = || {
        calls
            .each_ref()
            .map(|c| std::mem::take(&mut *c.lock().unwrap()))
    };
    let home = pipeline(&disk, 1, calls.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 4 },
            TaskOp::InsertTaskOnLast { value: 50 },
            TaskOp::InsertMarkerOnLastTrack { position: 6 },
            TaskOp::InsertChildTaskOnLast {
                key: worth_query_decl::BoundedString::new("other").unwrap(),
                value: 22,
            },
            TaskOp::InsertChildTaskOnLast {
                key: worth_query_decl::BoundedString::new("edit").unwrap(),
                value: 11,
            },
        ])))?
        .executed()?;
    let (parent, child) = (seeded.bookings[1], seeded.tasks[2]);
    assert_eq!(answers(&s), [vec![6], vec![6], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [3; 3]);
    s.act(Run::fresh(Change::ops([TaskOp::SetTaskValue {
        task: child,
        value: 12,
    }])))?
    .executed()?;
    assert_eq!(take(), [[12]; 3]);
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    let home = pipeline(&disk, 1, calls.clone());
    let s = home.session(who)?;
    assert_eq!(answers(&s), [vec![6], vec![6], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [0; 3]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 2,
    }])))?
    .executed()?;
    assert_eq!(answers(&s), [vec![2], vec![2], vec![4, 12, 22]]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 7,
    }])))?
    .executed()?;
    assert_eq!(answers(&s), [vec![7], vec![7], vec![4]]);
    take();
    s.act(Run::fresh(Change::ops([TaskOp::DeleteTask {
        task: child,
    }])))?
    .executed()?;
    assert_eq!(answers(&s), [vec![7], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [0; 3]);
    Ok(())
}
