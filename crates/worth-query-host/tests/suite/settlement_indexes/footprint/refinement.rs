//! The origin controls the spacing and orientation of fixed local offsets.
//! Only the first producer sees the origin. The second reads earlier
//! results exactly when the projected unit boxes intersect.
mod conformance;
mod history;
use super::*;
use worth_query_host::Unproduced;

#[derive(WorthProducer)]
#[worth(producer="schedule.resolve",evaluation=fresh,output=i64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct ResolveOffset;
#[derive(WorthProducer)]
#[worth(producer="schedule.occupy",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK,footprint=ResolveOffset)]
pub struct Occupy;
worth_program! {
    pub struct Layout;
    name:"schedule.layout",
    entities:[Track,Booking],
    actions:[Edit],
    producers:[Occupy,ResolveOffset],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn layout(
    disk: &RamDisk,
    workers: usize,
    n: usize,
    counts: Arc<Counts>,
    version: u64,
) -> Home<Layout> {
    let project = counts.clone();
    Home::<Layout>::builder(
        RamMedia::new(disk),
        config().workers(ExecutionRequestPolicy::Automatic(
            workers.try_into().unwrap(),
        )),
    )
    .footprint(Booking::POSITION, |rank| Footprint::Keys(vec![rank]))
    .stage_footprint::<Occupy>(version, move |x| {
        project.layers.fetch_add(1, SeqCst);
        if version == 3 {
            return Footprint::Interval {
                low: x,
                high: x + 1,
            }
            .into();
        }
        let low = if version == 2 { x * 2 } else { x };
        Footprint::SpatialBox3D {
            min: [low as f64, 0., 0.],
            max: [(low + 1) as f64, 1., 1.],
        }
        .into()
    })
    .produce::<ResolveOffset, Booking>(|r, id| {
        let Some(&origin) = r.earlier::<Booking>()?.first() else {
            return Ok(-10);
        };
        let spacing = r.field(origin, Booking::START)?;
        let rotated = r.field(origin, Booking::MARKER)?;
        let local = r.field(id, Booking::START)?;
        let x = (2 - local) * (3 - spacing) + 3 * local;
        let y = r.field(id, Booking::END)?;
        Ok(if rotated { -y } else { x })
    })
    .produce::<Occupy, Booking>(move |r, id| {
        let rank = r.rank()?.unwrap();
        counts.calls.lock().unwrap().push(rank);
        if workers == 8 && n >= 4 && rank > 0 {
            counts.gate.rendezvous(4);
        }
        let at = r.produced::<ResolveOffset, _>(id)?.unwrap();
        // A label edit can wake the endpoints without moving the
        // intervening source image.
        let mut result = rank + u64::from(r.field(id, Booking::AREA)?.min()[0] > 10.);
        if let Some(&previous) = r.earlier::<Booking>()?.last() {
            let prior = r.produced::<ResolveOffset, _>(previous)?.unwrap();
            if !r.field(id, Booking::MARKER)? && at.abs_diff(prior) <= 1 {
                result += r
                    .produced::<Occupy, _>(previous)?
                    .ok_or_else(|| Unproduced::refused("missing predecessor"))?;
            }
        }
        Ok(result)
    })
    .open()
    .unwrap()
    .0
}

type Id = EntityRef<Booking>;

fn seed(home: &Home<Layout>, n: usize) -> (Session<Layout>, Vec<Id>, DerivedReport) {
    let who = principal(home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (ids, c) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let t = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let mut ids = vec![d.insert(booking(t, 0, 3, 0, 0.))?];
            for i in 0..n as i64 {
                let mut row = booking(t, 1 + i as u64, i, -8 - i, 0.);
                // A marker reserves its extent without consuming its predecessor.
                row.marker = n == 3 && i == 1;
                ids.push(d.insert(row)?);
            }
            Ok(ids)
        })
        .and_then(Acted::executed)
        .unwrap();
    (s, ids, c.derived())
}

fn observe(s: &Session<Layout>, ids: &[Id]) -> [i64; 3] {
    let pin = s.pin().unwrap();
    [
        pin.produced::<ResolveOffset, _>(ids[1]).unwrap().unwrap(),
        pin.produced::<ResolveOffset, _>(ids[2]).unwrap().unwrap(),
        pin.produced::<Occupy, _>(ids[2]).unwrap().unwrap() as i64,
    ]
}

fn change(
    s: &Session<Layout>,
    origin: Id,
    rotate: bool,
    active: bool,
) -> Result<DerivedReport, Error> {
    let (_, c) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            if rotate {
                d.set(origin, Booking::MARKER, active)
            } else {
                d.set(origin, Booking::START, if active { 1 } else { 3 })
            }
        })?
        .executed()?;
    Ok(c.derived())
}

fn assert_plan(report: DerivedReport, counts: &Counts, waves: usize) {
    // One prerequisite wave, followed by the consumer frontiers.
    assert_eq!(report.dag_waves, 1 + waves);
    assert_eq!(report.dag_nodes_executed, 4);
    assert_eq!(report.speculated_attempted, 0);
    let mut calls = std::mem::take(&mut *counts.calls.lock().unwrap());
    calls.sort_unstable();
    assert_eq!(calls, [1, 2]);
    assert_eq!(counts.layers.swap(0, SeqCst), 2);
}

#[test]
fn resizing_only_the_origin_replans_both_unchanged_offsets() {
    for workers in [1, 8] {
        let counts = Arc::<Counts>::default();
        let home = layout(&RamDisk::new(), workers, 2, counts.clone(), 1);
        let (s, ids, _) = seed(&home, 2);
        assert_eq!(observe(&s, &ids), [0, 3, 2]);
        counts.calls.lock().unwrap().clear();
        counts.layers.store(0, SeqCst);
        assert_plan(change(&s, ids[0], false, true).unwrap(), &counts, 2);
        assert_eq!(observe(&s, &ids), [4, 5, 3]);
        // The old intersection still orders the edit that retracts it.
        assert_plan(change(&s, ids[0], false, false).unwrap(), &counts, 2);
        assert_eq!(observe(&s, &ids), [0, 3, 2]);
    }
}

#[test]
fn independent_consumers_overlap_after_resolution_and_checkpoint_identically() {
    let run = |workers| {
        let disk = RamDisk::new();
        let counts = Arc::<Counts>::default();
        let home = layout(&disk, workers, 6, counts.clone(), 1);
        let (_, _, report) = seed(&home, 6);
        assert_eq!(
            (
                report.dag_waves,
                report.dag_nodes_executed,
                report.speculated_attempted
            ),
            (2, 14, 0)
        );
        let mut calls = counts.calls.lock().unwrap().clone();
        calls.sort_unstable();
        assert_eq!(calls, [0, 1, 2, 3, 4, 5, 6]);
        home.checkpoint().unwrap();
        disk.contents("pages/slots.dat").unwrap()
    };
    assert_eq!(run(1), run(8));
}

#[test]
fn underreported_intersection_refuses_without_publishing_the_upstream_edit() {
    for workers in [1, 8] {
        let home = layout(&RamDisk::new(), workers, 2, Arc::default(), 2);
        let (s, ids, _) = seed(&home, 2);
        assert!(matches!(
            change(&s, ids[0], true, true),
            Err(Error::FootprintViolation)
        ));
        assert_eq!(observe(&s, &ids), [0, 3, 2]);
    }
}

#[test]
fn a_projection_alone_tracks_the_source_and_requires_registration() {
    let make = || {
        Home::<Layout>::builder(RamMedia::new(&RamDisk::new()), config())
            .produce::<ResolveOffset, Booking>(|r, id| r.field(id, Booking::START))
            .produce::<Occupy, Booking>(|_, _| Ok(0))
    };
    assert!(make().open().is_err());
    let home = make()
        .stage_footprint::<Occupy>(1, |x| Footprint::Interval { low: x, high: x }.into())
        .open()
        .unwrap()
        .0;
    let (s, ids, initial) = seed(&home, 2);
    // With no authored default, the three prerequisite roots are barriers.
    // The three distinct offsets share the next wave.
    assert_eq!(initial.dag_waves, 4);
    let report = change(&s, ids[0], false, true).unwrap();
    assert_eq!(report.dag_nodes_executed, 2);
    assert_eq!(report.dag_waves, 2);
    assert_eq!(report.speculated_attempted, 0);
}
