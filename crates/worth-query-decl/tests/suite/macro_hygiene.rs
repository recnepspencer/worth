//! A declaration-only consumer with a domain result and shadowed prelude.
use worth_query_decl::advanced_naming::{WorthNameDiscriminator, WorthNameRole, WorthNamingScheme};
use worth_query_decl::lowering::*;
use worth_query_decl::*;

type Result<T> = std::result::Result<T, ()>;
struct Option;
struct DomainVector;
use DomainVector as Vec;
struct Some;
struct None;
struct Ok;
struct Err;

#[derive(WorthEntity)]
#[worth(name = "local.shop")]
pub struct Shop {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "local.line", disclosed_with = Shop)]
pub struct Line {
    pub shop: EntityRef<Shop>,
    pub bin: i64,
    pub units: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "local.next", from = Line, to = Line, same_partition)]
pub struct Next;

#[derive(WorthComponents)]
#[worth(name = "local.chain", of = Line, joined_by(Next))]
pub struct Chain;

#[derive(WorthGroup)]
#[worth(name = "local.bins", groups(Line by (Line::BIN)))]
pub struct Bins;

#[derive(WorthReduction)]
#[worth(name = "local.total", group = Bins, leaf(Line::UNITS), summary = ExactSum<i64>)]
pub struct Total;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name = "local.position", version = 1, life = owner)]
pub struct Position(u64);

#[derive(WorthIndex)]
#[worth(name = "local.by_bin", on = Line, ordered(bin))]
pub struct ByBin;

#[derive(WorthSettledRow)]
#[worth(name = "local.pair", key(left, right), witnessed_by(left, right))]
pub struct Pair {
    pub left: EntityRef<Line>,
    pub right: EntityRef<Line>,
    pub count: i64,
}

#[derive(WorthPairProducer)]
#[worth(name = "local.pairs", left = ByBin, right = ByBin, row = Pair)]
pub struct Pairs;

#[worth_query_decl::question(name = "local.quote", question = EntityRef<Shop>, output = u64)]
pub struct Quote;

#[derive(WorthEntity)]
#[worth(name = "local.answer", answers = Quote)]
pub struct Quoted {
    pub shop: EntityRef<Shop>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer = job)]
    pub amount: std::option::Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "local.page", part_of = Quoted, key(page))]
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

#[worth_query_decl::settle_inputs(reads(Shop::NUMBER))]
pub struct Numbers;

#[derive(WorthAction)]
#[worth(name = "local.add", writes(Shop))]
pub struct Add {}

#[worth_query_decl::view(of = Shop)]
pub struct Number {
    pub number: i64,
}

#[worth_query_decl::listing(name = "local.shops", from = Shop, ability = Read, order_by(number))]
pub struct Shops {}

#[derive(WorthReach)]
#[worth(name = "local.history", over = Line, along(Next), rows = 32, edges = 32)]
pub struct History;

#[derive(WorthObservedChannel)]
#[worth(
    name = "local.health",
    max_entries = 16,
    max_bytes = 64,
    stale_after_micros = 1000
)]
pub struct Health {
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "local.abilities")]
pub enum ShopAbility {
    Audit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "local.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "local.slot", role = Role)]
pub struct Slot {
    pub bin: u16,
}
#[derive(WorthNamingScheme)]
#[worth(name = "local.names", entity = Line, role = Role)]
pub struct Names;

#[derive(WorthBranch)]
#[worth(name = "main", forbid_direct_writes)]
pub struct Main;

#[derive(WorthReferenceGate)]
#[worth(name = "local.references")]
pub struct References;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "local.cost")]
pub struct Cost {
    pub cents: u64,
}

use super::settled_paths::{Inner, Members, PlacedPath, Root, Step};
#[derive(WorthIndex)]
#[worth(name = "local.areas", on = PlacedPath, spatial(root; area))]
pub struct Areas;
#[derive(WorthPathProducer)]
#[worth(name = "local.place", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, reads(Step::OFFSET))]
pub struct Place;

use super::fold_inputs::{Item, Line as KitLine};
#[derive(WorthFold)]
#[worth(name = "local.mass", along = KitLine, node(Item::GRAMS), edge(KitLine::QUANTITY), summary = ExactSum<u8>)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(item: MassNode) -> ExactSum<u8> {
        ExactSum::of(item.grams)
    }
}
