//! A producer settles, reads, probes and emits only the exact entity
//! declarations its program lists. A same-named twin shares the table and
//! the fields but declares the entity otherwise, so it never stands in for
//! the declared type, and a same-named index declared otherwise never
//! stands in for the program's. Registering a producer twice refuses the
//! open.

use super::super::fixture::{config, principal, EDITOR};
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Emits, Entity, EntityRef, GroupIndex, Index,
    IndexDecl, IndexKind, RebacPolicy, WorthAction, WorthEntity, WorthIndex, WorthManagedIndex,
    WorthProducer, WorthRow, WorthSchema,
};
use worth_query_host::{
    Acted, Emit, Error, Home, IndexProbe, ProducerReads, RamDisk, RamMedia, Run, Unproduced, Value,
};

#[derive(WorthSchema)]
#[worth(entity = "desk.drawer")]
pub struct Drawer {
    pub label: i64,
}

/// `desk.drawer` with its label declared unique.
#[derive(WorthSchema)]
#[worth(entity = "desk.drawer", unique(label))]
pub struct TwinDrawer {
    pub label: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "desk.card", disclosed_with = Drawer)]
pub struct Card {
    pub drawer: EntityRef<Drawer>,
    pub position: u64,
    pub bucket: i64,
    pub weight: i64,
}

/// `desk.card` with its position declared unique.
#[derive(WorthSchema)]
#[worth(entity = "desk.card", disclosed_with = Drawer, unique(position))]
pub struct TwinCard {
    pub drawer: EntityRef<Drawer>,
    pub position: u64,
    pub bucket: i64,
    pub weight: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "desk.tag")]
pub struct Tag {
    pub weight: i64,
}

/// `desk.tag` with its weight declared unique.
#[derive(WorthSchema)]
#[worth(entity = "desk.tag", unique(weight))]
pub struct TwinTag {
    pub weight: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "desk.by_weight", on = Card, ordered(weight))]
pub struct ByWeight;

/// `desk.by_weight` declared over the twin card.
pub struct TwinByWeight;

impl WorthIndex for TwinByWeight {
    type On = TwinCard;
    const INDEX: IndexDecl = ByWeight::INDEX;
}

/// `desk.by_weight` over the declared card, ordered by its bucket instead.
pub struct ProxyByWeight;

impl WorthIndex for ProxyByWeight {
    type On = Card;
    const INDEX: IndexDecl = IndexDecl::new(
        "desk.by_weight",
        "desk.card",
        IndexKind::Ordered { fields: &[2] },
    );
}

#[derive(WorthManagedIndex)]
#[worth(index = "desk.weight_sum", on = Card, group_sum(drawer, bucket, weight), unit = "desk.gram")]
pub struct WeightSum;

/// `desk.weight_sum` grouped by the twin drawer.
pub struct TwinWeightSum;

impl WorthIndex for TwinWeightSum {
    type On = Card;
    const INDEX: IndexDecl = WeightSum::INDEX;
}

impl GroupIndex for TwinWeightSum {
    type Owner = TwinDrawer;
}

#[derive(WorthProducer)]
#[worth(producer = "desk.heaviest", evaluation = fresh, output = i64, reads(Drawer, Card), required)]
pub struct Heaviest;

#[derive(WorthProducer)]
#[worth(producer = "desk.tags", evaluation = fresh, output = u64, reads(Drawer), required, emits(Tag))]
pub struct Tags;

impl Emits<TwinTag> for Tags {}

#[derive(WorthAction)]
#[worth(action = "desk.edit", writes(Drawer, Card))]
pub struct Edit {}

worth_program! {
    pub struct Desk;
    name: "desk.program",
    entities: [Drawer, Card, Tag],
    indexes: [ByWeight],
    actions: [Edit],
    producers: [Heaviest, Tags],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// A hand-written impl is the only way a twin passes the builder's bounds.
impl Declares<Entity, TwinDrawer> for Desk {}
impl Declares<Index, ProxyByWeight> for Desk {}

worth_program! {
    pub struct Floors;
    name: "desk.floors",
    entities: [Drawer, Card],
    indexes: [WeightSum],
    rules: [nonnegative(WeightSum, "desk.floor")],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct TwinFloors;
    name: "desk.floors",
    entities: [Drawer, Card],
    indexes: [WeightSum],
    rules: [nonnegative(TwinWeightSum, "desk.floor")],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Declares<Index, TwinWeightSum> for TwinFloors {}

/// Which twin a producer uses in place of a declared type.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Twin {
    None,
    Read,
    Probe,
    Proxy,
    Emit,
}

type Reads<'a, 'b, 'c, 'd> = &'a mut ProducerReads<'b, 'c, 'd>;

/// The drawer's heaviest card, read through the declared types or a twin.
fn heaviest(
    twin: Twin,
) -> impl Fn(Reads, EntityRef<Drawer>) -> Result<i64, Unproduced> + Send + Sync {
    move |r, drawer| {
        let probe = IndexProbe::pred([Value::Int(i64::MAX)]);
        let hit = if twin == Twin::Probe {
            r.probe_owned_first::<TwinByWeight>(drawer, &probe)?
                .map(EntityRef::id)
        } else if twin == Twin::Proxy {
            r.probe_owned_first::<ProxyByWeight>(drawer, &probe)?
                .map(EntityRef::id)
        } else {
            r.probe_owned_first::<ByWeight>(drawer, &probe)?
                .map(EntityRef::id)
        };
        let Some(card) = hit else { return Ok(0) };
        let refused = |e: worth_query_decl::Error| Unproduced::refused(e.to_string());
        if twin == Twin::Read {
            let card = EntityRef::<TwinCard>::new(card).map_err(refused)?;
            r.field(card, TwinCard::WEIGHT)
        } else {
            r.field(EntityRef::<Card>::new(card).map_err(refused)?, Card::WEIGHT)
        }
    }
}

fn open(twin: Twin) -> Home<Desk> {
    Home::<Desk>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Heaviest, Drawer>(heaviest(twin))
        .produce_rows::<Tags, Drawer>(move |r, drawer, rows| {
            let weight = r.field(drawer, Drawer::LABEL)?;
            if twin == Twin::Emit {
                rows.put(b"tag", TwinTag { weight })?;
            } else {
                rows.put(b"tag", Tag { weight })?;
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    session.pin()?.produced::<Heaviest, _>(drawer)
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
        (Twin::Read, "different row declaration"),
        (Twin::Probe, "declared index on a declared input"),
        (Twin::Proxy, "declared index on a declared input"),
        (Twin::Emit, "wrong emitted row layout"),
    ]
    .map(|(twin, refusal)| match file(&open(twin)) {
        Err(Error::ProducerRefused { reason }) if reason.contains(refusal) => Ok(twin),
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
fn a_producer_over_a_same_named_twin_refuses_the_open() {
    let opened = Home::<Desk>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Heaviest, TwinDrawer>(|_, _| Ok(0))
        .produce_rows::<Tags, Drawer>(|_, _, _| Ok(0))
        .open();
    assert!(matches!(
        opened,
        Err(Error::Unsupported { item: "desk.heaviest", why })
            if why.contains("declared otherwise")
    ));
}

#[test]
fn a_producer_registered_twice_refuses_the_open() {
    let opened = Home::<Desk>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Heaviest, Drawer>(heaviest(Twin::None))
        .produce::<Heaviest, Drawer>(|_, _| Ok(0))
        .produce_rows::<Tags, Drawer>(|_, _, _| Ok(0))
        .open();
    assert!(matches!(
        opened,
        Err(Error::Unsupported {
            item: "desk.heaviest",
            why: "is registered twice on one home"
        })
    ));
}

#[test]
fn a_floor_grouped_by_a_twin_owner_refuses_the_open() {
    assert_eq!(TwinWeightSum::INDEX, WeightSum::INDEX);
    Home::<Floors>::open(RamMedia::new(&RamDisk::new()), config()).unwrap();
    // Program assembly refuses the twin owner before the host lowers it.
    let refused = Home::<TwinFloors>::open(RamMedia::new(&RamDisk::new()), config())
        .err()
        .map(|refused| refused.to_string())
        .unwrap_or_default();
    assert!(refused.contains("desk.floor"), "{refused}");
    assert!(refused.contains("foreign group class"), "{refused}");
}
