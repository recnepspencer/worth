//! Through the public Home builder and transaction boundary.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

#[derive(WorthSchema)]
#[worth(entity = "plan.source")]
pub struct Source {
    pub calendar: u64,
    pub support: u64,
}
#[derive(WorthAction)]
#[worth(action = "plan.write", writes(Source))]
pub struct Write {}
#[derive(WorthProducer)]
#[worth(producer="plan.a",evaluation=fresh,output=u64,reads(Source),required)]
pub struct A;
#[derive(WorthProducer)]
#[worth(producer="plan.b",evaluation=fresh,output=u64,reads(Source),required,uses(A))]
pub struct B;
#[derive(WorthProducer)]
#[worth(producer="plan.c",evaluation=fresh,output=u64,reads(Source),required,uses(B))]
pub struct C;
#[derive(WorthProducer)]
#[worth(producer="plan.x",evaluation=fresh,output=u64,reads(Source),required)]
pub struct X;
#[derive(WorthProducer)]
#[worth(producer="plan.y",evaluation=fresh,output=u64,reads(Source),required,uses(X))]
pub struct Y;

worth_program! {
    pub struct Cones;
    name:"plan.cones",
    entities:[Source],
    actions:[Write],
    producers:[Y,B,X,A],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cones(workers: usize, order: [usize; 4], synchronize: bool) -> (String, usize) {
    let disk = RamDisk::new();
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let mut builder = Home::<Cones>::builder(RamMedia::new(&disk), config().workers(policy));
    let gates = [Arc::new(footprint::Gate::default()), Arc::default()];
    for n in order {
        let gate = gates[n % 2].clone();
        let meet = move || {
            if synchronize {
                gate.rendezvous(2)
            }
        };
        builder = match n {
            0 => builder.produce::<A, Source>(move |r, id| {
                meet();
                r.field(id, Source::SUPPORT)
            }),
            1 => builder.produce::<B, Source>(move |r, id| {
                meet();
                Ok(r.produced::<A, _>(id)?.unwrap() + 1)
            }),
            2 => builder.produce::<X, Source>(move |r, id| {
                meet();
                r.field(id, Source::CALENDAR)
            }),
            _ => builder.produce::<Y, Source>(move |r, id| {
                meet();
                Ok(r.produced::<X, _>(id)?.unwrap() + 2)
            }),
        };
    }
    let home = builder.open().unwrap().0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (id, receipt) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.insert(Source {
                calendar: 4,
                support: 1,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.produced::<B, _>(id).unwrap(), Some(2));
    assert_eq!(pin.produced::<Y, _>(id).unwrap(), Some(6));
    let report = receipt.derived();
    assert_eq!(report.max_in_flight, workers.min(2));
    assert_eq!(report.settlement_waves, 2);
    (format!("{:?}", pin.commit()), report.settlement_waves)
}

#[test]
fn independent_cones_overlap() {
    assert_eq!(cones(2, [1, 0, 3, 2], true), cones(1, [0, 1, 2, 3], false));
}

#[test]
fn registration_order_changes_nothing() {
    let expected = cones(1, [0, 1, 2, 3], false);
    let mut seed = 7919u64;
    for i in 0..200 {
        let mut order = [0, 1, 2, 3];
        for j in (1..4).rev() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(j, (seed >> 32) as usize % (j + 1));
        }
        assert_eq!(
            cones([1, 2, 4, 8][i % 4], order, false),
            expected,
            "seed {seed}"
        );
    }
}

worth_program! {
    pub struct Bridge;
    name:"plan.bridge",
    entities:[Source],
    actions:[Write],
    producers:[C,B,A],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_clean_bridge_still_waits() {
    let calls = Calls::default();
    let log = calls.clone();
    let home = Home::<Bridge>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<C, Source>(move |r, id| {
            let x = r.field(id, Source::SUPPORT)?;
            log.lock().unwrap().push(x);
            Ok(x + r.produced::<B, _>(id)?.unwrap())
        })
        .produce::<B, Source>(|r, id| Ok(2 * r.produced::<A, _>(id)?.unwrap()))
        .produce::<A, Source>(|r, id| r.field(id, Source::SUPPORT))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (id, _) = s
        .act::<Write, _>(Run::Fresh, who, None, |d| {
            d.insert(Source {
                calendar: 1,
                support: 3,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    calls.lock().unwrap().clear();
    s.act::<Write, _>(Run::Fresh, who, None, |d| d.set(id, Source::SUPPORT, 5))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().produced::<C, _>(id).unwrap(), Some(15));
    assert_eq!(*calls.lock().unwrap(), [5]);
}

#[derive(WorthProducer)]
#[worth(producer="plan.hold",evaluation=fresh,output=u64,reads(Booking),required,emits(Span))]
pub struct Hold;
#[derive(WorthProducer)]
#[worth(producer="plan.count",evaluation=fresh,output=u64,reads(Track,Span),required)]
pub struct Count;
worth_program! {
    pub struct Ranges;
    name:"plan.ranges",
    entities:[Track,Booking,Span],
    indexes:[Windows],
    actions:[Edit],
    producers:[Count,Hold],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn ranges(calls: Arc<[AtomicUsize; 3]>) -> (Home<Ranges>, Session<Ranges>) {
    let home = Home::<Ranges>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Count, Track>(move |r, id| {
            calls[r.field(id, Track::SUPPORT)? as usize].fetch_add(1, SeqCst);
            Ok(
                r.probe_owned::<Windows>(id, &IndexProbe::Stab(Value::Int(7)))?
                    .len() as u64,
            )
        })
        .produce_rows::<Hold, Booking>(|r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            let label = r.field(id, Booking::POSITION)?;
            rows.put(
                b"hold",
                Span {
                    track,
                    label,
                    start: 0,
                    end: 12,
                    area: area(0.1),
                },
            )?;
            Ok(label)
        })
        .open()
        .unwrap()
        .0;
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, s)
}

#[test]
fn the_last_deletion_empties_the_range() {
    let lean = include_str!(
        "../../../../../proofs/lean/composition/ordered_settlement/OrderedSettlement.lean"
    );
    let expected =
        include_str!("../../../../../proofs/quint/relational/completion_frontier.itf.json");
    for reverse in [false, true] {
        let calls = Arc::<[AtomicUsize; 3]>::default();
        let (_home, s) = ranges(calls.clone());
        let who = s.principal();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 2,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
        calls[2].store(0, SeqCst);
        let ((track, a, b), _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let track = d.insert(Track {
                    calendar: 1,
                    support: 0,
                })?;
                Ok((
                    track,
                    d.insert(booking(track, 0, 0, 12, 0.1))?,
                    d.insert(booking(track, 1, 0, 12, 0.1))?,
                ))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut trace = Vec::new();
        let mut answers = Vec::new();
        for (i, remove) in [
            None,
            Some(if reverse { b } else { a }),
            Some(if reverse { a } else { b }),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(id) = remove {
                s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(id))
                    .and_then(Acted::executed)
                    .unwrap();
            }
            let seen = s
                .pin()
                .unwrap()
                .produced::<Count, _>(track)
                .unwrap()
                .unwrap();
            let runs = calls[0].swap(0, SeqCst);
            trace.push(format!(r##"    {{ "#meta": {{ "index": {} }}, "seen": {{ "#bigint": "{seen}" }}, "runs": {{ "#bigint": "{runs}" }} }}"##,i+1));
            answers.push(seen);
        }
        assert_eq!(answers, [2, 1, 0]);
        assert!(lean.contains(&format!(
            "def completionVector : List Nat := {}",
            format!("{answers:?}").replace(' ', "")
        )));
        assert_eq!(calls[2].load(SeqCst), 0);
        assert_eq!(
            trace.join(",\n"),
            expected
                .lines()
                .skip(5)
                .take(3)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

#[test]
fn an_empty_range_is_still_a_dependency() {
    let calls = Arc::<[AtomicUsize; 3]>::default();
    let (_home, s) = ranges(calls.clone());
    let who = s.principal();
    let (track, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().produced::<Count, _>(track).unwrap(),
        Some(0)
    );
    calls[0].store(0, SeqCst);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 1, 0, 12, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(calls[0].load(SeqCst), 1);
    assert_eq!(
        s.pin().unwrap().produced::<Count, _>(track).unwrap(),
        Some(1)
    );
}
