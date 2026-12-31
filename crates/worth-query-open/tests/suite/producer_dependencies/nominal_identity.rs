//! A producer reads, probes and emits only the exact entity
//! declarations its program lists. A same-named twin shares the table and
//! the fields but declares the entity otherwise, so it never stands in for
//! the declared type, and a same-named index declared otherwise never
//! stands in for the program's. Registering a producer twice refuses the
//! open. (Settling over a twin does not compile: the program declares one
//! type.)

use super::super::fixture::{config, principal, EDITOR};
use crate::suite::fixture::Ordinal;
use worth_query_decl::lowering::{NoRefusal, WorthEntity, WorthIndex, WorthRow};
use worth_query_decl::{
    lowering::Emits, lowering::IndexDecl, lowering::IndexKind, worth_program, BranchAuthorization,
    EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthIndex, WorthProducer,
};
use worth_query_host::{Acted, Error, Home, Run, SnapshotRead};
use worth_query_open::{ProducerReads, RamDisk, RamMedia, Unproduced};
use worth_relational::ProducerDefect;

#[derive(WorthEntity)]
#[worth(name = "desk.drawer")]
pub struct Drawer {
    pub label: i64,
}

/// `desk.drawer` with its label declared unique.
#[derive(WorthEntity)]
#[worth(name = "desk.drawer", unique(label))]
pub struct TwinDrawer {
    pub label: i64,
}

#[derive(WorthEntity)]
#[worth(name = "desk.card", disclosed_with = Drawer)]
pub struct Card {
    pub drawer: EntityRef<Drawer>,
    pub position: u64,
    pub bucket: i64,
    pub weight: i64,
}

/// `desk.card` with its position declared unique.
#[derive(WorthEntity)]
#[worth(name = "desk.card", disclosed_with = Drawer, unique(position))]
pub struct TwinCard {
    pub drawer: EntityRef<Drawer>,
    pub position: u64,
    pub bucket: i64,
    pub weight: i64,
}

#[derive(WorthEntity)]
#[worth(name = "desk.tag", disclosed_with=Drawer, via=drawer, local_key=Ordinal)]
pub struct Tag {
    pub weight: i64,

    pub drawer: worth_query_decl::EntityRef<Drawer>,
}

/// `desk.tag` with its weight declared unique.
#[derive(WorthEntity)]
#[worth(name = "desk.tag", unique(weight), disclosed_with=Drawer, via=drawer, local_key=Ordinal)]
pub struct TwinTag {
    pub weight: i64,

    pub drawer: worth_query_decl::EntityRef<Drawer>,
}

#[derive(WorthIndex)]
#[worth(name = "desk.by_weight", on = Card, ordered(weight))]
pub struct ByWeight;

/// `desk.by_weight` declared over the twin card.
pub struct TwinByWeight;

impl WorthIndex for TwinByWeight {
    type On = TwinCard;
    type Probe = worth_query_ops::OrderedProbe<i64>;
    const INDEX: IndexDecl = ByWeight::INDEX;
    fn lower_probe(
        probe: Self::Probe,
    ) -> Result<worth_query_decl::lowering::RawIndexProbe, worth_query_decl::Error> {
        worth_query_decl::lowering::lower_ordered_probe(probe)
    }
}

/// `desk.by_weight` over the declared card, ordered by its bucket instead.
pub struct ProxyByWeight;

impl WorthIndex for ProxyByWeight {
    type On = Card;
    type Probe = worth_query_ops::OrderedProbe<i64>;
    const INDEX: IndexDecl = IndexDecl::new(
        "desk.by_weight",
        "desk.card",
        IndexKind::Ordered { fields: &[2] },
    );
    fn lower_probe(
        probe: Self::Probe,
    ) -> Result<worth_query_decl::lowering::RawIndexProbe, worth_query_decl::Error> {
        worth_query_decl::lowering::lower_ordered_probe(probe)
    }
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="desk.weight_sum.group",groups(Card by (Card::BUCKET)))]
pub struct Buckets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="desk.weight_sum", group=Buckets,leaf(Card::WEIGHT),summary=worth_query_decl::ExactSum<i64>)]
pub struct WeightSum;

#[derive(WorthEntity)]
#[worth(name="desk.card",disclosed_with=TwinDrawer)]
pub struct ForeignCard {
    pub drawer: EntityRef<TwinDrawer>,
    pub position: u64,
    pub bucket: i64,
    pub weight: i64,
}
#[derive(worth_query_decl::WorthGroup)]
#[worth(name="desk.foreign",groups(ForeignCard by (ForeignCard::BUCKET)))]
pub struct ForeignBuckets;
#[derive(worth_query_decl::WorthReduction)]
#[worth(name="desk.weight_sum",group=ForeignBuckets,leaf(ForeignCard::WEIGHT),summary=worth_query_decl::ExactSum<i64>)]
pub struct TwinWeightSum;

#[derive(worth_query_decl::WorthReads)]
#[worth(probes(TwinByWeight, ProxyByWeight), reads(TwinCard::WEIGHT))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name = "desk.heaviest", subject = Drawer, output = i64, reads(Drawer::LABEL, Card::WEIGHT), probes(ByWeight))]
pub struct Heaviest;

#[derive(WorthProducer)]
#[worth(name = "desk.tags", subject = Drawer, output = u64, emits(Tag), reads(Drawer::LABEL))]
pub struct Tags;

impl Emits<TwinTag> for Tags {}

#[derive(WorthAction)]
#[worth(name = "desk.edit", writes(Drawer, Card))]
pub struct Edit {}

worth_program! {
    pub struct Desk;
    name: "desk.program",



    declare: [ByWeight, Drawer, Card, Tag, Heaviest, Tags, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Floors;
    name: "desk.floors",



    declare: [nonnegative(WeightSum, "desk.floor"), Drawer, Card, WeightSum],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct TwinFloors;
    name: "desk.floors",



    declare: [nonnegative(TwinWeightSum, "desk.floor"), Drawer, Card, TwinWeightSum],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Which twin a producer uses in place of a declared type.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Twin {
    None,
    Read,
    Probe,
    Proxy,
    Emit,
}

type Reads<'a, 'b> = &'a mut ProducerReads<'b, Heaviest>;

/// The drawer's heaviest card, read through the declared types or a twin.
fn heaviest(
    twin: Twin,
) -> impl Fn(Reads, EntityRef<Drawer>) -> Result<i64, Unproduced<NoRefusal>> + Send + Sync {
    move |r, drawer| {
        let probe = worth_query_ops::OrderedProbe::pred(i64::MAX);
        let hit = if twin == Twin::Probe {
            r.scoped::<Attempt>()
                .probe_first::<TwinByWeight>(drawer, probe.clone())?
                .map(EntityRef::id)
        } else if twin == Twin::Proxy {
            r.scoped::<Attempt>()
                .probe_first::<ProxyByWeight>(drawer, probe.clone())?
                .map(EntityRef::id)
        } else {
            r.probe_first::<ByWeight>(drawer, probe)?.map(EntityRef::id)
        };
        let Some(card) = hit else { return Ok(0) };
        if twin == Twin::Read {
            let card = EntityRef::<TwinCard>::new(card).unwrap();
            // Catching the refusal must not publish a default.
            Ok(r.scoped::<Attempt>()
                .read_field(card, TwinCard::WEIGHT)
                .unwrap_or_default())
        } else {
            Ok(r.read_field(EntityRef::<Card>::new(card).unwrap(), Card::WEIGHT)?)
        }
    }
}

fn open(twin: Twin) -> Home<Desk> {
    worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Heaviest>(heaviest(twin))
        .bind_row_producer::<Tags>(move |r, drawer, rows| {
            let weight = r.read_field(drawer, Drawer::LABEL)?;
            if twin == Twin::Emit {
                rows.put(Ordinal(0), NewTwinTag { weight })?;
            } else {
                rows.put(Ordinal(0), NewTag { weight })?;
            }
            Ok(1)
        })
        .open()
        .unwrap()
        .0
}

/// Files one card of weight 7 in a new drawer; the drawer's heaviest.
fn file(home: &Home<Desk>) -> Result<Option<i64>, Error> {
    let who = principal(home, "clerk", EDITOR);
    let session = home.session(who)?;
    let (drawer, _) = session
        .act(Run::fresh(who, Edit {}), |d, _| {
            let drawer = d.insert(Drawer { label: 3 })?;
            let card = Card {
                drawer,
                position: 1,
                bucket: 0,
                weight: 7,
            };
            d.insert(card)?;
            Ok(drawer)
        })
        .and_then(Acted::executed)?;
    session.pin()?.output::<Heaviest>(drawer)
}

#[test]
fn each_twin_shares_its_declared_table_and_fields_but_not_its_declaration() {
    for (twin, declared) in [
        (TwinDrawer::ENTITY, Drawer::ENTITY),
        (TwinCard::ENTITY, Card::ENTITY),
        (TwinTag::ENTITY, Tag::ENTITY),
    ] {
        assert_eq!(twin.table(), declared.table());
        assert_eq!(twin.field_decls(), declared.field_decls());
        assert_ne!(twin, declared);
    }
    assert_eq!(TwinCard::FIELDS, Card::FIELDS);
}

#[test]
fn a_producer_reads_probes_and_emits_its_declared_types() {
    assert_eq!(file(&open(Twin::None)).unwrap(), Some(7));
}

#[test]
fn a_twin_read_probe_or_emission_refuses_the_commit() {
    assert_eq!(ProxyByWeight::INDEX.name(), ByWeight::INDEX.name());
    assert_ne!(ProxyByWeight::INDEX, ByWeight::INDEX);
    let outcomes = [
        (Twin::Read, ProducerDefect::Undeclared),
        (Twin::Probe, ProducerDefect::Undeclared),
        (Twin::Proxy, ProducerDefect::Undeclared),
        (Twin::Emit, ProducerDefect::InvalidEmission),
    ]
    .map(|(twin, expected)| match file(&open(twin)) {
        Err(ref err) if matches!(worth_query_runtime::error_inner(err), worth_query_runtime::ErrorInner::ProducerDefect { defect, .. } if *defect == expected) => Ok(twin),
        other => Err((twin, other)),
    });
    assert_eq!(
        format!("{outcomes:?}"),
        format!(
            "{:?}",
            [Twin::Read, Twin::Probe, Twin::Proxy, Twin::Emit].map(Ok::<_, ()>)
        )
    );
}

#[test]
fn a_producer_registered_twice_refuses_the_open() {
    let opened =
        worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Heaviest>(heaviest(Twin::None))
            .bind_producer::<Heaviest>(|_, _| Ok(0))
            .bind_row_producer::<Tags>(|_, _, _| Ok(0))
            .open();
    assert!(matches!(
        opened.map_err(worth_query_runtime::error_into_inner),
        Err(worth_query_runtime::ErrorInner::Unsupported {
            item: "desk.heaviest",
            why: "is registered twice on one home"
        })
    ));
}

#[test]
fn a_floor_grouped_by_a_twin_owner_refuses_the_open() {
    assert_ne!(Drawer::ENTITY, TwinDrawer::ENTITY);
    worth_query_open::HomeBuilder::<Floors>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap();
    // Program assembly refuses the twin owner before the host lowers it.
    let refused =
        worth_query_open::HomeBuilder::<TwinFloors>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .err()
            .map(|refused| refused.to_string())
            .unwrap_or_default();
    assert!(refused.contains("desk.weight_sum"), "{refused}");
    assert!(refused.contains("declared child"), "{refused}");
}
