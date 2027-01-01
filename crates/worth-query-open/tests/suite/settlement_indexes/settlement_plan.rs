//! Through the public Home builder and transaction boundary.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name = "plan.source")]
pub struct Source {
    pub calendar: u64,
    pub support: u64,
}
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "plan.write_op")]
#[repr(u8)]
pub enum WriteOp {
    Insert {
        calendar: u64,
        support: u64,
    } = 1,
    SetSupport {
        row: EntityRef<Source>,
        support: u64,
    } = 2,
}

#[derive(WorthAction)]
#[worth(name = "plan.write", writes(Source))]
pub struct Write {
    pub op: WriteOp,
}

impl<P> InstalledAction<P> for Write
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Source>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, Write>,
{
    type Made = Option<EntityRef<Source>>;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        match input.op {
            WriteOp::Insert { calendar, support } => {
                Ok(Some(d.insert(Source { calendar, support })?))
            }
            WriteOp::SetSupport { row, support } => {
                d.set(row, Source::SUPPORT, support)?;
                Ok(None)
            }
        }
    }
}
#[derive(WorthProducer)]
#[worth(name="plan.a", subject = Source, output=u64, reads(Source::SUPPORT))]
pub struct A;
#[derive(WorthProducer)]
#[worth(name="plan.b", subject = Source, output=u64, uses(A), reads(Source::{CALENDAR, SUPPORT}))]
pub struct B;
#[derive(WorthProducer)]
#[worth(name="plan.c", subject = Source, output=u64, uses(B), reads(Source::SUPPORT))]
pub struct C;
#[derive(WorthProducer)]
#[worth(name="plan.x", subject = Source, output=u64, reads(Source::CALENDAR))]
pub struct X;
#[derive(WorthProducer)]
#[worth(name="plan.y", subject = Source, output=u64, uses(X), reads(Source::{CALENDAR, SUPPORT}))]
pub struct Y;

worth_program! {
    pub struct Cones;
    name:"plan.cones",



    declare: [Source, Y,B,X,A, Write],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cones(workers: usize, order: [usize; 4], synchronize: bool) -> (String, usize) {
    let disk = RamDisk::new();
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let mut builder =
        worth_query_open::HomeBuilder::<Cones>::new(RamMedia::new(&disk), config().workers(policy));
    let gates = [Arc::new(footprint::Gate::default()), Arc::default()];
    for n in order {
        let gate = gates[n % 2].clone();
        let meet = move || {
            if synchronize {
                gate.rendezvous(2)
            }
        };
        builder = match n {
            0 => builder.bind_producer::<A>(move |r, id| {
                meet();
                Ok(r.read_field(id, Source::SUPPORT)?)
            }),
            1 => builder.bind_producer::<B>(move |r, id| {
                meet();
                Ok(r.output::<A>(id)?.unwrap() + 1)
            }),
            2 => builder.bind_producer::<X>(move |r, id| {
                meet();
                Ok(r.read_field(id, Source::CALENDAR)?)
            }),
            _ => builder.bind_producer::<Y>(move |r, id| {
                meet();
                Ok(r.output::<X>(id)?.unwrap() + 2)
            }),
        };
    }
    let home = builder.open().unwrap().0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (id, receipt) = s
        .observe_publication(|session| {
            session.act(Write {
                op: WriteOp::Insert {
                    calendar: 4,
                    support: 1,
                },
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let id = id.unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<B>(id).unwrap(), Some(2));
    assert_eq!(pin.output::<Y>(id).unwrap(), Some(6));
    let report = receipt.derived();
    assert_eq!(report.max_in_flight, workers.min(2));
    assert_eq!(report.settlement_waves, 2);
    (format!("{:?}", pin.commit()), report.settlement_waves)
}

#[test]
fn independent_cones_overlap() {
    assert_eq!(cones(2, [1, 0, 3, 2], true), cones(1, [0, 1, 2, 3], false));
    assert_eq!(emitting_cone(1), emitting_cone(2));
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



    declare: [Source, C,B,A, Write],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_clean_bridge_still_waits() {
    let calls = Calls::default();
    let log = calls.clone();
    let home =
        worth_query_open::HomeBuilder::<Bridge>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<C>(move |r, id| {
                let x = r.read_field(id, Source::SUPPORT)?;
                log.lock().unwrap().push(x);
                Ok(x + r.output::<B>(id)?.unwrap())
            })
            .bind_producer::<B>(|r, id| Ok(2 * r.output::<A>(id)?.unwrap()))
            .bind_producer::<A>(|r, id| Ok(r.read_field(id, Source::SUPPORT)?))
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let id = s
        .act(Write {
            op: WriteOp::Insert {
                calendar: 1,
                support: 3,
            },
        })
        .unwrap();
    let id = id.unwrap();
    calls.lock().unwrap().clear();
    s.act(Write {
        op: WriteOp::SetSupport {
            row: id,
            support: 5,
        },
    })
    .unwrap();
    assert_eq!(s.pin().unwrap().output::<C>(id).unwrap(), Some(15));
    assert_eq!(*calls.lock().unwrap(), [5]);
}

#[derive(WorthProducer)]
#[worth(name="plan.hold", subject = Booking, output=u64, emits(Span), reads(Booking::POSITION))]
pub struct Hold;
#[derive(WorthProducer)]
#[worth(name="plan.count", subject = Track, output=u64, reads(Track::SUPPORT, Span::LABEL), probes(Windows))]
pub struct Count;
worth_program! {
    pub struct Ranges;
    name:"plan.ranges",



    declare: [Windows, Track,Booking,Span, Count,Hold, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn ranges(calls: Arc<[AtomicUsize; 3]>) -> (Home<Ranges>, Session<Ranges>) {
    let home =
        worth_query_open::HomeBuilder::<Ranges>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Count>(move |r, id| {
                calls[r.read_field(id, Track::SUPPORT)? as usize].fetch_add(1, SeqCst);
                Ok(r.probe::<Windows>(id, 7)?.len() as u64)
            })
            .bind_row_producer::<Hold>(|r, id, rows| {
                let label = r.read_field(id, Booking::POSITION)?;
                rows.put(
                    Ordinal(0),
                    NewSpan {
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

#[derive(WorthProducer)]
#[worth(name="plan.label", subject = Span, output=u64, reads(Span::LABEL))]
pub struct Label;
#[worth_query_host::action(name = "plan.both", writes(Track, Booking, Source))]
pub fn both(d: &mut Draft<'_, Parallel, Both>) -> Result<EntityRef<Source>, Error> {
    let track = d.insert(Track {
        calendar: 1,
        support: 0,
    })?;
    d.insert(booking(track, 0, 0, 12, 0.1))?;
    d.insert(Source {
        calendar: 2,
        support: 3,
    })
}
worth_program! {
    pub struct Parallel;
    name:"plan.parallel",



    declare: [Track,Booking,Span,Source, Label,Hold,C,B,A, Both],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

// The reader of the completed row set must run beside B, before C.
fn emitting_cone(workers: usize) -> String {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    let gate = Arc::new(footprint::Gate::default());
    let peer = gate.clone();
    let seen = Arc::new(Mutex::new(None));
    let emitted = seen.clone();
    let home = worth_query_open::HomeBuilder::<Parallel>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(policy),
    )
    .bind_producer::<A>(|r, id| Ok(r.read_field(id, Source::SUPPORT)?))
    .bind_producer::<B>(move |r, id| {
        if workers == 2 {
            gate.rendezvous(2);
        }
        Ok(r.output::<A>(id)?.unwrap() + 1)
    })
    .bind_producer::<C>(|r, id| Ok(r.output::<B>(id)?.unwrap() + 1))
    .bind_row_producer::<Hold>(|_, _, rows| {
        rows.put(
            Ordinal(0),
            NewSpan {
                label: 1,
                start: 0,
                end: 12,
                area: area(0.1),
            },
        )?;
        Ok(1)
    })
    .bind_producer::<Label>(move |r, id| {
        if workers == 2 {
            peer.rendezvous(2);
        }
        assert!(emitted.lock().unwrap().replace(id).is_none());
        Ok(r.read_field(id, Span::LABEL)?)
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (source, receipt) = s
        .observe_publication(|session| session.act(Both {}))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert_eq!(receipt.derived().settlement_waves, 3);
    let pin = s.pin().unwrap();
    assert_eq!(receipt.derived().max_in_flight, workers.min(2));
    assert_eq!(
        pin.output::<Label>(seen.lock().unwrap().unwrap()).unwrap(),
        Some(1)
    );
    assert_eq!(pin.output::<C>(source).unwrap(), Some(5));
    format!("{:?}", pin.commit())
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="plan.assignment",from=Booking,to=Track)]
pub struct Assignment;
#[derive(WorthProducer)]
#[worth(name="plan.place", subject = Booking, output=u64, emits(Assignment), reads(Booking::TRACK, Track::SUPPORT))]
pub struct Place;
#[derive(WorthProducer)]
#[worth(name="plan.assigned", subject = Booking, output=u64, reads(Booking::{POSITION, TRACK}, Track::SUPPORT), outgoing(Assignment))]
pub struct Assigned;
#[derive(worth_query_decl::WorthReads)]
#[worth(outgoing(Assignment))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="plan.undeclared", subject = Booking, output=u64, reads(Booking::POSITION, Track::SUPPORT))]
pub struct Undeclared;
worth_program! {
    pub struct Links;
    name:"plan.links",




    declare: [Track,Booking, Assigned,Undeclared,Place, Edit, Assignment],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

mod emitted_links;
