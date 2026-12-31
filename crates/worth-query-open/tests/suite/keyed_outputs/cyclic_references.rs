//! The scalar is a separate consumer, with no explicit stage or lookup pass.
use crate::suite::fixture::{config, principal, Held, Seen, OWNER};
use crate::suite::stockroom::on_hand::Latest;
use std::sync::{Arc, Condvar, Mutex};
use worth_query_decl::lowering::WorthProducer;
use worth_query_decl::ReductionLeaf;
use worth_query_decl::{
    lowering::ReductionDecl, worth_program, BranchAuthorization, EntityId, EntityRef,
    ProducerRefusal, ProgramDecl, RebacPolicy, WorthAction, WorthEntity, WorthGroup, WorthKey,
    WorthProducer, WorthProgram, WorthQuery, WorthReduction,
};
use worth_query_host::{Acted, Pace, Run, SnapshotRead};
use worth_query_open::{ExecutionRequestPolicy, RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "rim.definition")]
pub struct Definition {
    pub reverse: bool,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name="rim.slot",version=1,life=owner)]
pub struct Number(u64);

#[derive(WorthEntity)]
#[worth(name="rim.edge",disclosed_with=Definition,via=definition,emitted_key=Number)]
pub struct CellEdge {
    pub definition: EntityRef<Definition>,
    #[worth(link=First)]
    pub first: EntityRef<BoundaryUse>,
}
#[derive(WorthEntity)]
#[worth(name="rim.boundary",disclosed_with=Definition,via=definition,emitted_key=Number)]
pub struct BoundaryUse {
    pub definition: EntityRef<Definition>,
    pub number: u64,
    #[worth(link=UseEdge)]
    pub edge: EntityRef<CellEdge>,
    #[worth(link=Radial)]
    pub radial: EntityRef<BoundaryUse>,
    #[worth(link=Next)]
    pub next: EntityRef<BoundaryUse>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="rim.first",from=CellEdge,to=BoundaryUse,max_out=1,on_delete=block)]
pub struct First;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="rim.edge_of",from=BoundaryUse,to=CellEdge,max_out=1,on_delete=block)]
pub struct UseEdge;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="rim.radial",from=BoundaryUse,to=BoundaryUse,max_out=1,on_delete=block)]
pub struct Radial;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="rim.next",from=BoundaryUse,to=BoundaryUse,max_out=1,on_delete=block)]
pub struct Next;

#[derive(worth_query_decl::WorthReads)]
#[worth(uses(Uses))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name="rim.edges", subject = Definition, output=u64, emits(CellEdge), targets(BoundaryUse), reads(Definition::REVERSE))]
pub struct Edges;
#[derive(WorthProducer)]
#[worth(name="rim.uses", subject = Definition, output=u64, emits(BoundaryUse), targets(CellEdge), reads(Definition::REVERSE))]
pub struct Uses;
#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "rim.uninspected")]
pub enum Uninspected {
    #[worth(say = "half-bound rim")]
    HalfBound,
}

#[derive(WorthProducer)]
#[worth(name="rim.inspect", refusal = Uninspected, subject = BoundaryUse, output=u64, reads(BoundaryUse::{EDGE, NEXT, NUMBER}, CellEdge::FIRST), outgoing(UseEdge, First, Next))]
pub struct Inspect;
#[derive(WorthAction)]
#[worth(name = "rim.make", writes(Definition))]
pub struct Make {}
#[derive(WorthQuery)]
#[worth(name="rim.all",from=BoundaryUse,public,order_by(number),limit=100)]
pub struct All;
#[worth_query_host::action(name = "rim.world.insert_definition", writes(Definition))]
pub fn insert_definition(
    d: &mut worth_query_host::Draft<'_, Rim, InsertDefinition>,
    scope: Option<u64>,
    reverse: bool,
) -> Result<worth_query_decl::EntityRef<Definition>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Definition { reverse }),
        None => d.insert(Definition { reverse }),
    }
}

#[worth_query_host::action(name = "rim.world.set_definition_reverse", writes(Definition::REVERSE))]
pub fn set_definition_reverse(
    d: &mut worth_query_host::Draft<'_, Rim, SetDefinitionReverse>,
    row: worth_query_decl::EntityRef<Definition>,
    value: bool,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Definition::REVERSE, value)
}

worth_program! {
    pub struct Rim;
    name:"rim.world",


    declare: [Definition,CellEdge,BoundaryUse, Edges,Uses,Inspect, Make, All, First,UseEdge,Radial,Next, InsertDefinition, SetDefinitionReverse],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Default)]
struct Overlap(Mutex<u8>, Condvar);
impl Overlap {
    fn enter(&self, bit: u8) {
        let mut arrived = self.0.lock().unwrap();
        *arrived |= bit;
        self.1.notify_all();
        let (both, _) = self
            .1
            .wait_timeout_while(arrived, std::time::Duration::from_secs(10), |n| *n != 3)
            .unwrap();
        assert_eq!(*both, 3, "the two writers never overlapped");
    }
}
fn run(workers: usize, seed: u64, catch: bool) -> Vec<EntityId> {
    let disk = RamDisk::new();
    let policy = std::num::NonZeroUsize::new(workers).map_or(
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic,
    );
    let builder =
        worth_query_open::HomeBuilder::<Rim>::new(RamMedia::new(&disk), config().workers(policy));
    let pair = (workers == 4 && seed == 3).then(|| Arc::new(Overlap::default()));
    let meet = pair.clone();
    let edges = move |reads: &mut worth_query_open::ProducerReads<'_, Edges>,
                      d,
                      rows: &mut worth_query_open::RowSet<Edges>| {
        if let Some(m) = &meet {
            m.enter(1);
        }
        if catch {
            let _ = reads.scoped::<Attempt>().output::<Uses>(d);
            return Ok(0);
        }
        let first = rows.target::<BoundaryUse>(Number(0))?.into();
        rows.put(Number(0), NewCellEdge { first })?;
        Ok(1)
    };
    let uses = move |reads: &mut worth_query_open::ProducerReads<'_, Uses>,
                     d,
                     rows: &mut worth_query_open::RowSet<Uses>| {
        if let Some(m) = &pair {
            m.enter(2);
        }
        if catch {
            return Ok(0);
        }
        let reverse = reads.read_field(d, Definition::REVERSE)?;
        let mut order = [0u64, 1, 2, 3];
        order.sort_by_key(|n| (seed ^ n).wrapping_mul(0x9e3779b97f4a7c15));
        for number in order {
            let edge = rows.target::<CellEdge>(Number(0))?.into();
            let radial = rows.target::<BoundaryUse>(Number(number ^ 2))?.into();
            let next = rows
                .target::<BoundaryUse>(Number(if reverse { number } else { number ^ 1 }))?
                .into();
            rows.put(
                Number(number),
                NewBoundaryUse {
                    number,
                    edge,
                    radial,
                    next,
                },
            )?;
        }
        Ok(4)
    };
    let builder = if seed.is_multiple_of(2) {
        builder
            .bind_row_producer::<Edges>(edges)
            .bind_row_producer::<Uses>(uses)
    } else {
        builder
            .bind_row_producer::<Uses>(uses)
            .bind_row_producer::<Edges>(edges)
    };
    let home = builder
        .bind_producer::<Inspect>(|r, id| {
            let edge = r.read_field(id, BoundaryUse::EDGE)?;
            let first = r.read_field(edge, CellEdge::FIRST)?;
            if r.outgoing::<UseEdge>(id)? != [edge]
                || r.outgoing::<First>(edge)? != [first]
                || r.outgoing::<Next>(id)? != [r.read_field(id, BoundaryUse::NEXT)?]
            {
                return Err(Uninspected::HalfBound.into());
            }
            Ok(r.read_field(first, BoundaryUse::NUMBER)?)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "inspector", OWNER);
    let session = home.session(who).unwrap();
    let mut live = Held::new(session.live(All, Pace::immediate()).unwrap());
    assert_eq!(live.poll(), Seen::Rows(0));
    let head = session.pin().unwrap().commit();
    let created = session
        .act(Run::fresh(InsertDefinition {
            scope: None,
            reverse: false,
        }))
        .and_then(Acted::executed);
    if catch {
        assert!(matches!(
            created,
            Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
        assert_eq!(session.pin().unwrap().commit(), head);
        assert_eq!(live.poll(), Seen::Quiet);
        return vec![];
    }
    let (definition, _) = created.unwrap();
    assert_eq!(live.poll(), Seen::Rows(4));
    let mut observed = vec![];
    for reverse in [false, true] {
        if reverse {
            session
                .act(Run::fresh(SetDefinitionReverse {
                    row: definition,
                    value: true,
                }))
                .unwrap();
            assert_eq!(live.poll(), Seen::Rows(4));
        }
        let pin = session.pin().unwrap();
        let ids: Vec<_> = live.rows().iter().map(|row| row.id().unwrap()).collect();
        for (i, &id) in ids.iter().enumerate() {
            let row = pin.get_row(id).unwrap().unwrap();
            assert_eq!(row.radial, ids[i ^ 2]);
            assert_eq!(row.next, ids[if reverse { i } else { i ^ 1 }]);
            assert_eq!(pin.get_row(row.edge).unwrap().unwrap().first, ids[0]);
            assert!(pin.edge::<Radial>(id, row.radial).unwrap());
            assert!(pin.edge::<Next>(id, row.next).unwrap());
            assert_eq!(pin.output::<Inspect>(id).unwrap(), Some(0));
            observed.extend([id.id(), row.edge.id(), row.radial.id(), row.next.id()]);
        }
    }
    observed
}
mod cyclic_incidence {
    #[test]
    fn rim_closes_before_inspection() {
        let baseline = super::run(0, 0, false);
        for seed in 0..64 {
            let workers = [0, 1, 2, 4, 8][seed % 5];
            assert_eq!(super::run(workers, seed as u64, false), baseline);
        }
    }
}
#[test]
fn a_caught_peer_read_remains_fatal() {
    run(0, 0, true);
}
#[test]
fn identity_cycle_accepts_only_identity_edges() {
    let mut parts = Rim::PARTS;
    use crate::suite::lean_vectors::{definition, items};
    let accepted = ProgramDecl::assemble("rim.world", 1, &parts).is_ok();
    const INVALID: &[worth_query_decl::lowering::ProducerDecl] = &[
        Edges::PRODUCER.reads(&[worth_query_decl::lowering::Read::Field(
            BoundaryUse::NUMBER.id(),
        )]),
        Uses::PRODUCER,
        Inspect::PRODUCER,
    ];
    parts.producers = INVALID;
    let cycle = ProgramDecl::assemble("rim.world", 1, &parts);
    const ONE_WAY: &[worth_query_decl::lowering::ProducerDecl] = &[
        Edges::PRODUCER.reads(&[worth_query_decl::lowering::Read::Field(
            BoundaryUse::NUMBER.id(),
        )]),
        Uses::PRODUCER.targets(&[]),
        Inspect::PRODUCER,
    ];
    parts.producers = ONE_WAY;
    let scheduled = ProgramDecl::assemble("rim.world", 1, &parts).is_ok();
    let model = include_str!("../../../../../proofs/lean/relational/ReferenceCohort.lean");
    assert_eq!(
        [accepted, cycle.is_ok(), scheduled].as_slice(),
        items(definition(model, "scheduleVector"))
            .into_iter()
            .map(|v| v.parse::<bool>().unwrap())
            .collect::<Vec<_>>()
    );
    let error = cycle.unwrap_err().to_string();
    for word in [
        "value read rim.boundary",
        "rim.uses",
        "rim.edges",
        "rim.edge",
    ] {
        assert!(error.contains(word), "{error}");
    }
}

#[test]
fn a_cohort_cannot_contain_a_scalar_dependency() {
    const ORDERED: &[worth_query_decl::lowering::ProducerDecl] = &[
        Edges::PRODUCER.reads(&[worth_query_decl::lowering::Read::Uses(
            worth_query_decl::lowering::ProducerRef::of::<Uses>(),
            "rim.definition",
        )]),
        Uses::PRODUCER,
        Inspect::PRODUCER,
    ];
    let mut parts = Rim::PARTS;
    parts.producers = ORDERED;
    let error = ProgramDecl::assemble("rim.world", 1, &parts)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("value read uses")
            && error.contains("rim.edges")
            && error.contains("rim.uses"),
        "{error}"
    );
}

#[derive(WorthGroup)]
#[worth(name = "rim.by_number", groups(BoundaryUse by (BoundaryUse::NUMBER)))]
struct ByNumber;
#[derive(WorthReduction)]
#[worth(name = "rim.largest", group = ByNumber, leaf(BoundaryUse::NUMBER), summary = Latest)]
struct Largest;
impl ReductionLeaf<u64> for Latest {
    fn leaf(number: u64) -> Self {
        Self::leaf(i64::try_from(number).unwrap())
    }
}

/// A fold is a value read of every row it covers.
#[test]
fn a_cohort_cannot_fold_the_rows_of_a_peer() {
    const LARGEST: ReductionDecl = ReductionDecl::of::<Largest>();
    const FOLDED: &[ReductionDecl] = &[LARGEST];
    const FOLDING: &[worth_query_decl::lowering::ProducerDecl] = &[
        Edges::PRODUCER.reads(&[worth_query_decl::lowering::Read::Reduces(&LARGEST)]),
        Uses::PRODUCER,
        Inspect::PRODUCER,
    ];
    let mut parts = Rim::PARTS;
    parts.reductions = FOLDED;
    assert!(ProgramDecl::assemble("rim.world", 1, &parts).is_ok());
    parts.producers = FOLDING;
    let error = ProgramDecl::assemble("rim.world", 1, &parts)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("cohort cycle") && error.contains("value read rim.boundary"),
        "{error}"
    );
}
