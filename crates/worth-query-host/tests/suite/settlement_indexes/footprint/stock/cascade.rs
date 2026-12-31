//! Dirty endpoints with a clean intermediate. The two cases reverse the
//! order of the authored dependency and the spatial dependency.
use super::*;
use std::sync::OnceLock;
use worth_query_host::SnapshotRead;

fn edit(workers: usize, first: u64) -> ([i64; 3], usize) {
    let parent = Arc::<OnceLock<Id>>::default();
    let declared = parent.clone();
    let read = parent.clone();
    let dependent = if first == 0 { 1 } else { 3 };
    let calls = Calls::default();
    let log = calls.clone();
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let home = Home::<Shop>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
        .footprint(Booking::POSITION, move |rank| {
            let key = Footprint::Keys(vec![rank]);
            if rank == dependent {
                key.referencing([declared.get().unwrap().id()])
            } else {
                key.into()
            }
        })
        .stage_footprint::<Machine>(1, |b| Footprint::Keys(vec![b.min()[0] as u64]).into())
        .produce::<Place>(move |r, id| {
            let rank = r.rank()?.unwrap();
            let mut x = r.field(id, Booking::END)?;
            if rank == dependent {
                x += r
                    .earlier()
                    .output::<Machine>(*read.get().unwrap())?
                    .unwrap() as i64;
            }
            log.lock().unwrap().push(rank);
            Ok(area(if rank == 0 { x as f64 + 20. } else { x as f64 }))
        })
        .produce_rows::<Machine>(|r, id, rows| {
            let rank = r.rank()?.unwrap();
            let b = r.output::<Place>(id)?.unwrap();
            if rank == 0 {
                return Ok(b.min()[0] as u64 - 20);
            }
            let track = r.field(id, Booking::TRACK)?;
            let mut label = rank;
            for hit in r
                .earlier()
                .probe::<Areas>(track, &IndexProbe::overlapping(b).unwrap())?
            {
                label += r.field(hit, Span::LABEL)?;
            }
            rows.put(
                Ordinal(0),
                NewSpan {
                    area: b,
                    start: 0,
                    end: 1,
                    label,
                },
            )?;
            Ok(label)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "designer", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, a), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((track, d.insert(booking(track, first, 0, 8, 0.))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    if first == 0 {
        parent.set(a).unwrap();
    }
    let (b, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(
                track,
                first + 1,
                0,
                if first == 0 { 0 } else { 2 },
                0.,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    if first == 1 {
        parent.set(b).unwrap();
    }
    let (c, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(track, first + 2, 0, 16, 0.))
        })
        .and_then(Acted::executed)
        .unwrap();
    calls.lock().unwrap().clear();
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(a, Booking::END, 2)?;
            d.set(c, Booking::END, if first == 0 { 2 } else { 10 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let report = receipt.derived();
    let calls = calls.lock().unwrap();
    if first == 0 {
        assert_eq!(calls.first(), Some(&0));
        assert_eq!(calls.len(), 3);
    } else {
        // Hole first sees the old cut. Its second placement must read
        // the cut's new contribution from the boss.
        assert_eq!(calls.iter().filter(|&&r| r == 3).count(), 2);
    }
    let pin = s.pin().unwrap();
    let x = |id| pin.produced::<Place>(id).unwrap().unwrap().min()[0] as i64;
    let result = |id| pin.produced::<Machine>(id).unwrap().unwrap() as i64;
    if first == 1 {
        assert_eq!(result(b), 3);
    }
    ([x(b), x(c), result(c)], report.dag_waves)
}

pub(in super::super) fn bridge(workers: usize) -> ([i64; 3], usize) {
    edit(workers, 0)
}

#[test]
fn a_clean_blocked_placement_holds_back_a_dirty_later_rank() {
    for workers in [1, 4] {
        assert_eq!(bridge(workers), ([2, 2, 3], 5));
    }
}

#[test]
fn a_new_boss_intersection_restarts_the_hole_that_depends_on_the_cut() {
    let serial = edit(1, 1);
    assert_eq!(serial.0, [2, 13, 3]);
    assert_eq!(serial, edit(4, 1));
}

// A different disclosure class opts the program into refined ordering.
// This must not cut the single-stage booking partition into prefixes.
#[derive(WorthSchema)]
#[worth(entity = "shop.sheet")]
pub struct Sheet {
    pub number: u64,
}
#[derive(WorthSchema)]
#[worth(entity="shop.line",disclosed_with=Sheet)]
pub struct Line {
    pub sheet: EntityRef<Sheet>,
    pub position: u64,
}
#[derive(WorthProducer)]
#[worth(producer="shop.offset", subject = Line, output=u64, rank=Line::POSITION, owner=Line::SHEET, reads(Line::POSITION))]
pub struct Offset;
#[derive(WorthProducer)]
#[worth(producer="shop.dimension", subject = Line, output=u64, rank=Line::POSITION, owner=Line::SHEET, footprint=Offset, reads(Line::POSITION), uses(Offset))]
pub struct Dimension;

worth_program! {
    pub struct Workshop;
    name:"shop.workshop",
    entities:[Track,Booking,Span,Sheet,Line],
    indexes:[Areas],
    actions:[Edit],
    producers:[Pocket,Offset,Dimension],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn two_independent_authored_chains_advance_together_at_each_depth() {
    for workers in [1, 4] {
        let counts = Arc::<Counts>::default();
        let projected = counts.clone();
        let log = counts.clone();
        let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
        let home =
            Home::<Workshop>::builder(RamMedia::new(&RamDisk::new()), config().workers(policy))
                .produce::<Offset>(|r, id| Ok(r.field(id, Line::POSITION)?))
                .produce::<Dimension>(|r, id| Ok(r.output::<Offset>(id)?.unwrap()))
                .footprint(Line::POSITION, |at| Footprint::Keys(vec![at]))
                .stage_footprint::<Dimension>(1, |at| Footprint::Keys(vec![at]).into())
                .footprint(Booking::START, move |key| {
                    projected.layers.fetch_add(1, SeqCst);
                    Footprint::Keys(vec![key as u64])
                })
                .produce_rows::<Pocket>(move |r, _, _| {
                    let rank = r.rank()?.unwrap();
                    log.calls.lock().unwrap().push(rank);
                    if workers > 1 {
                        log.gate.rendezvous(2);
                    }
                    Ok(rank)
                })
                .open()
                .unwrap()
                .0;
        let who = principal(&home, "designer", EDITOR);
        let s = home.session(who).unwrap();
        let (_, receipt) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let track = d.insert(Track {
                    calendar: 1,
                    support: 1,
                })?;
                for rank in 10..42 {
                    let region = if rank < 26 { 1 } else { 2 };
                    d.insert(booking(track, rank, region, 8, region as f64))?;
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let report = receipt.derived();
        assert_eq!(report.dag_waves, 16);
        assert_eq!(report.max_in_flight, workers.min(2));
        assert_eq!(report.dag_nodes_executed, 32);
        assert_eq!(counts.layers.load(SeqCst), 32);
        let calls = counts.calls.lock().unwrap();
        assert_eq!(calls.len(), 32);
        for (i, pair) in calls.as_chunks::<2>().0.iter().enumerate() {
            let rank = 10 + i as u64;
            assert!(pair.contains(&rank) && pair.contains(&(rank + 16)));
        }
    }
}
