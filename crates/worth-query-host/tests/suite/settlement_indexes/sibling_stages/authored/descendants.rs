use super::*;

#[derive(WorthProducer)]
#[worth(producer="schedule.expand",evaluation=fresh,output=u64,reads(Marker),required,
 emits(Segment),rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Expand;
#[derive(WorthProducer)]
#[worth(producer="schedule.compare",evaluation=fresh,output=Vec<u64>,reads(Segment),required,
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Compare;

worth_program! {
    pub struct Pipeline;
    name:"schedule.pipeline",
    entities:[Track,Booking,Task,Marker,Segment],
    queries:[Segments],
    indexes:[Cover],
    actions:[Change],
    producers:[Price,Expand,Compare],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn pipeline(
    disk: &RamDisk,
    workers: usize,
    [prices, expansions, comparisons]: [Calls; 3],
) -> Home<Pipeline> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Pipeline>::builder(RamMedia::new(disk), config().workers(policy))
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce_rows::<Price, Task>(move |r, id, rows| {
            let value = r.field(id, Task::VALUE)?;
            prices.lock().unwrap().push(value);
            rows.put(
                b"slot",
                Marker {
                    track: r.field(id, Task::TRACK)?,
                    time: value as i64,
                },
            )?;
            Ok(vec![r.rank()?.unwrap()])
        })
        .produce_rows::<Expand, Marker>(move |r, id, rows| {
            let start = r.field(id, Marker::TIME)?;
            expansions.lock().unwrap().push(start as u64);
            rows.put(
                b"span",
                Segment {
                    track: r.field(id, Marker::TRACK)?,
                    start,
                    end: 101,
                },
            )?;
            Ok(r.rank()?.unwrap())
        })
        .produce::<Compare, Segment>(move |r, id| {
            let start = r.field(id, Segment::START)?;
            comparisons.lock().unwrap().push(start as u64);
            let mut result = vec![r.rank()?.unwrap()];
            if start == 50 {
                let track = r.field(id, Segment::TRACK)?;
                let probe = IndexProbe::Stab(Value::Int(100));
                let hits = r.probe_earlier::<Cover>(track, &probe)?;
                let earlier = r.earlier::<Segment>()?;
                assert_eq!(hits, earlier);
                for other in hits {
                    result.push(r.field(other, Segment::START)? as u64);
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
        .map(|row| {
            pin.produced::<Compare, _>(row.id().unwrap())
                .unwrap()
                .unwrap()
        })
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
    let ((parent, child), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let parent = d.insert(marker(track, 6, 0.1))?;
            let middle = d.insert(marker(track, 4, 0.1))?;
            d.insert(task(track, middle, 50))?;
            d.insert_class_child_keyed(track, b"other", task(track, parent, 22))?;
            Ok((
                parent,
                d.insert_class_child_keyed(track, b"edit", task(track, parent, 11))?,
            ))
        })?
        .executed()?;
    assert_eq!(answers(&s), [vec![6], vec![6], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [3; 3]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(child, Task::VALUE, 12))?
        .executed()?;
    assert_eq!(take(), [[12]; 3]);
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = pipeline(&disk, 1, calls.clone());
    let s = home.session(who)?;
    assert_eq!(answers(&s), [vec![6], vec![6], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [0; 3]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 2)
    })?
    .executed()?;
    assert_eq!(answers(&s), [vec![2], vec![2], vec![4, 12, 22]]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 7)
    })?
    .executed()?;
    assert_eq!(answers(&s), [vec![7], vec![7], vec![4]]);
    take();
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.delete(child))?
        .executed()?;
    assert_eq!(answers(&s), [vec![7], vec![4]]);
    assert_eq!(take().map(|v| v.len()), [0; 3]);
    Ok(())
}
