//! A declaration-only consumer with a domain result and shadowed prelude.
use worth_query_decl::*;

type Result<T> = std::result::Result<T, ()>;
struct Option;
struct DomainVector;
use DomainVector as Vec;
struct Some;
struct None;
struct Ok;
struct Err;

#[derive(WorthSchema)]
#[worth(entity = "local.shop")]
pub struct Shop {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "local.line", disclosed_with = Shop)]
pub struct Line {
    pub shop: EntityRef<Shop>,
    pub bin: i64,
    pub units: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "local.next", from = Line, to = Line, same_partition)]
pub struct Next;

#[derive(WorthComponents)]
#[worth(components = "local.chain", of = Line, joined_by(Next))]
pub struct Chain;

#[derive(WorthGroup)]
#[worth(group = "local.bins", groups(Line by (Line::BIN)))]
pub struct Bins;

#[derive(WorthReduction)]
#[worth(reduction = "local.total", group = Bins, leaf(Line::UNITS), summary = ExactSum<i64>)]
pub struct Total;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(key = "local.position", version = 1, life = owner)]
pub struct Position(u64);

#[derive(WorthManagedIndex)]
#[worth(index = "local.by_bin", on = Line, ordered(bin))]
pub struct ByBin;

#[derive(WorthSettledRow)]
#[worth(settled = "local.pair", key(left, right), witnessed_by(left, right))]
pub struct Pair {
    pub left: EntityRef<Line>,
    pub right: EntityRef<Line>,
    pub count: i64,
}

#[derive(WorthPairProducer)]
#[worth(pairs = "local.pairs", left = ByBin, right = ByBin, row = Pair)]
pub struct Pairs;

#[derive(WorthProducer)]
#[worth(producer = "local.quote", question = EntityRef<Shop>, evaluation = fresh, reads(Shop::NUMBER), output = u64)]
pub struct Quote;

#[derive(WorthSchema)]
#[worth(entity = "local.answer", answers = Quote)]
pub struct Quoted {
    pub shop: EntityRef<Shop>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer = job)]
    pub amount: std::option::Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "local.page", part_of = Quoted, key(page))]
pub struct Page {
    pub owner: EntityRef<Quoted>,
    pub page: u32,
    #[worth(payload)]
    pub body: BlobField<u64>,
}
impl FamilyAnswer for Quoted {
    type Part = Page;
    fn layout(_: &u64) -> std::result::Result<std::vec::Vec<PartLayout<Page>>, Error> {
        std::result::Result::Ok(vec![(1, ())])
    }
}

#[test]
fn job_family_and_managed_rows_need_only_declarations() {
    let shadowed: Result<_> =
        std::result::Result::Ok((Option, Vec, Some, None, Ok, Err, Position(1)));
    assert!(shadowed.is_ok());
    let _ = (
        Number { number: 1 }.number,
        Shops {},
        History,
        Names,
        Main,
        References,
    );
    assert_eq!(Page::ENTITY.name(), "local.page");
    assert_eq!(Total::NAME, "local.total");
}

#[derive(WorthRecord)]
#[worth(record = "local.ledger", key(number), access = "owned")]
pub struct Ledger {
    pub number: u64,
}
impl PlatformRecord for Ledger {
    type Permit = ();
}
worth_program! {
    pub struct Desk;
    name: "local.desk", records: [Ledger],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn another_platform_record_cannot_supply_a_job_answer() {
    assert!(matches!(
        JobAnswered::<Desk>::from_ledger::<Ledger>(&()),
        std::result::Result::Err(Error::InvalidDeclaration { .. })
    ));
}

#[derive(WorthReads)]
#[worth(reads(Shop::NUMBER))]
pub struct Numbers;

#[derive(WorthAction)]
#[worth(action = "local.add", writes(Shop))]
pub struct Add {}

#[derive(WorthProjection)]
#[worth(of = Shop)]
pub struct Number {
    pub number: i64,
}

#[derive(WorthQuery)]
#[worth(query = "local.shops", from = Shop, ability = Read, order_by(number))]
pub struct Shops {}

#[derive(WorthReach)]
#[worth(reach = "local.history", over = Line, along(Next), rows = 32, edges = 32)]
pub struct History;

#[derive(WorthObservedChannel)]
#[worth(
    observed = "local.health",
    max_entries = 16,
    max_bytes = 64,
    stale_after_micros = 1000
)]
pub struct Health {
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "local.abilities")]
pub enum ShopAbility {
    Audit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "local.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "local.slot", role = Role)]
pub struct Slot {
    pub bin: u16,
}
#[derive(WorthNamingScheme)]
#[worth(scheme = "local.names", entity = Line, role = Role)]
pub struct Names;

#[derive(WorthBranch)]
#[worth(branch = "main", forbid_direct_writes)]
pub struct Main;

#[derive(WorthReferenceGate)]
#[worth(gate = "local.references")]
pub struct References;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "local.cost")]
pub struct Cost {
    pub cents: u64,
}

use super::settled_paths::{Inner, Members, PlacedPath, Root, Step};
#[derive(WorthMultikeyIndex)]
#[worth(index = "local.areas", on = PlacedPath, spatial(root; area))]
pub struct Areas;
#[derive(WorthPathProducer)]
#[worth(paths = "local.place", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, reads(Step::OFFSET))]
pub struct Place;

use super::fold_inputs::{Item, Line as KitLine};
#[derive(WorthFold)]
#[worth(fold = "local.mass", along = KitLine, node(Item::GRAMS), edge(KitLine::QUANTITY), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> {
        ExactSum::of(item.grams)
    }
}
