//! What a gate or a required producer reads of a row another owner holds is
//! what that owner declared `public_projection`. Assembly refuses a program
//! naming any other field, one written or one emitted alike, and a path
//! through a link neither end released.

use super::no_lookups;
use worth_id::BranchId;
use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, Follow, Prior, Row, TableId, Value, WorthEntity, WorthGate,
    WorthProducer, WorthRelation,
};
use worth_query_decl::FollowPath;
use worth_query_decl::{
    lowering::ProducerDecl, lowering::ProgramParts, lowering::StoredRow, EntityId, Landing,
    ProgramDecl, RefMove, Scope, ScopeKey, ScopeRows, Violation, WorthEntity, WorthProducer,
};

#[derive(WorthEntity)]
#[worth(name = "stock.part")]
pub struct Part {
    #[worth(public_projection)]
    pub weight: u64,
    pub margin: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.quote", disclosed_with=Part, via=part, local_key=Ordinal)]
pub struct Quote {
    #[worth(public_projection)]
    pub price: u64,
    pub cost: u64,

    pub part: worth_query_decl::EntityRef<Part>,
}

#[derive(WorthEntity)]
#[worth(name = "stock.rate", disclosed_with = Part)]
pub struct Rate {
    pub part: worth_query_decl::EntityRef<Part>,
    #[worth(public_projection)]
    pub price: u64,
    pub cost: u64,
}

/// Releases nothing.
#[derive(WorthEntity)]
#[worth(name = "stock.ledger")]
pub struct Ledger {
    pub total: u64,
}

#[derive(WorthEntity)]
#[worth(name = "stock.line")]
pub struct Line {
    pub count: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.uses", from = Line, to = Part, max_out = 1, cross_context)]
pub struct Uses;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.quote_of", from = Quote, to = Part, max_out = 1, max_in = 1)]
pub struct QuoteOf;

/// A part may have many: no one of them is its quote.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.bid_for", from = Quote, to = Part, max_out = 1)]
pub struct BidFor;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.booked_in", from = Part, to = Ledger, max_out = 1)]
pub struct BookedIn;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.priced_by", from = Part, to = Quote, max_out = 1)]
pub struct PricedBy;

#[derive(WorthProducer)]
#[worth(name = "stock.price", subject = Part, output = u64, emits(Quote, QuoteOf))]
pub struct Price;

macro_rules! reader {
    ($name:ident, $($linked:tt)*) => {
        #[derive(WorthProducer)]
        #[worth(name = "stock.total", subject = Line, output = u64, linked($($linked)*))]
        pub struct $name;
    };
}
reader!(ByWeight, Uses, Part::WEIGHT);
reader!(ByMargin, Uses, Part::MARGIN);
reader!(ByPrice, Uses, QuoteOf, Quote::PRICE);
reader!(ByCost, Uses, QuoteOf, Quote::COST);
reader!(ByBid, Uses, BidFor, Quote::PRICE);

#[derive(WorthProducer)]
#[worth(name = "stock.total", subject = Line, output = u64, linked_keyed(Uses, Rate::PRICE))]
pub struct ByRate;

#[derive(WorthProducer)]
#[worth(name = "stock.total", subject = Line, output = u64, linked_keyed(Uses, Rate::COST))]
pub struct ByPrivateRate;

const PARTS: ProgramParts = ProgramParts::new()
    .entities(&[
        Part::ENTITY,
        Quote::ENTITY,
        Ledger::ENTITY,
        Line::ENTITY,
        Rate::ENTITY,
    ])
    .relations(&[
        Uses::RELATION,
        QuoteOf::RELATION,
        BidFor::RELATION,
        BookedIn::RELATION,
        PricedBy::RELATION,
    ]);

fn assembled(parts: &ProgramParts) -> Result<ProgramDecl, String> {
    ProgramDecl::assemble("stock.program", 1, parts).map_err(|error| error.to_string())
}

fn reading(total: ProducerDecl) -> Result<ProgramDecl, String> {
    let producers: &'static [ProducerDecl] = Box::leak(Box::new([Price::PRODUCER, total]));
    assembled(&PARTS.producers(producers))
}

#[test]
fn a_producer_reads_no_linked_field_its_owner_kept_whether_stored_or_emitted() {
    reading(ByWeight::PRODUCER).unwrap();
    reading(ByPrice::PRODUCER).unwrap();
    reading(ByRate::PRODUCER).unwrap();
    for (total, field) in [
        (ByMargin::PRODUCER, "`stock.part.margin`"),
        (ByCost::PRODUCER, "`stock.quote.cost`"),
        (ByPrivateRate::PRODUCER, "`stock.rate.cost`"),
    ] {
        let refused = reading(total).unwrap_err();
        assert!(refused.contains("stock.total"), "{refused}");
        assert!(refused.contains(field), "{refused}");
        assert!(
            refused.contains("not declared `public_projection`"),
            "{refused}"
        );
    }
}

#[test]
fn a_producer_turns_back_only_to_the_sole_row_naming_its_target() {
    let refused = reading(ByBid::PRODUCER).unwrap_err();
    assert!(refused.contains("registered single links"), "{refused}");
}

/// A gate over lines following `FOLLOWS`.
struct Along<const N: usize>;

macro_rules! along {
    ($n:literal, $name:literal, $follow:expr, $check:expr) => {
        impl WorthGate for Along<$n> {
            const NAME: &'static str = $name;
            type Entity = Line;
            const FOLLOWS: &'static [Follow<Line>] = &[$follow];

            fn prepare_scope(_: &Landing) -> Scope<Line> {
                Scope::changed()
            }

            fn check(
                _: &Landing,
                _: &Scope<Line>,
                lines: ScopeRows<'_, Line>,
            ) -> Result<(), Violation> {
                let check: fn(Row<'_, Line>) -> Result<(), Violation> = $check;
                lines.iter().try_for_each(check)
            }
        }
    };
}

const PRICE: FollowPath<Line, Quote> = FollowPath::targets::<Uses>().then_sources::<QuoteOf>();

fn priced(line: Row<'_, Line>) -> Result<(), Violation> {
    for quote in line.projected(PRICE)?.iter() {
        if quote.get(Quote::PRICE)? > 0 {
            return Ok(());
        }
    }
    Err(Violation::new("a line's part has a price"))
}

fn whole(line: Row<'_, Line>) -> Result<(), Violation> {
    line.reached(PRICE).map(drop).map_err(Violation::from)
}

/// Holds only while a line's prior image, which shows its own values,
/// refuses the quotes the line reaches now.
fn prior_unpriced(line: Row<'_, Line>) -> Result<(), Violation> {
    let before = line.before()?.ok_or_else(|| Violation::new("it stood"))?;
    before.get(Line::COUNT)?;
    match before.projected(PRICE) {
        Err(_) => priced(line),
        Ok(_) => Err(Violation::new("a prior image shows a current quote")),
    }
}

along!(1, "stock.priced", PRICE.follow(), priced);
along!(2, "stock.whole", PRICE.follow(), whole);
along!(
    3,
    "stock.booked",
    FollowPath::targets::<Uses>()
        .then_targets::<BookedIn>()
        .follow(),
    |_| Ok(())
);
along!(
    4,
    "stock.priced_between",
    FollowPath::targets::<Uses>()
        .then_targets::<PricedBy>()
        .follow(),
    |_| Ok(())
);
along!(5, "stock.prior_unpriced", PRICE.follow(), prior_unpriced);

fn gated(gate: BranchGateDecl) -> Result<ProgramDecl, String> {
    let gates: &'static [BranchGateDecl] = Box::leak(Box::new([gate]));
    let policies: &'static [BranchPolicyDecl] = Box::leak(Box::new([BranchPolicyDecl::new(
        "stock.release",
        gates,
        &[],
    )]));
    assembled(&PARTS.policies(policies))
}

#[test]
fn a_gate_follows_only_into_projections_along_links_an_end_holds() {
    gated(BranchGateDecl::of::<Along<1>>()).unwrap();
    let refused = gated(BranchGateDecl::of::<Along<3>>()).unwrap_err();
    assert!(
        refused.contains("`stock.ledger` declares none"),
        "{refused}"
    );
    let refused = gated(BranchGateDecl::of::<Along<4>>()).unwrap_err();
    assert!(
        refused.contains("`stock.priced_by` belongs to a row between them"),
        "{refused}"
    );
}

fn stored(table: TableId, values: Vec<Option<Value>>) -> StoredRow {
    let scope = ScopeKey::__from_raw_storage(1);
    StoredRow::new(EntityId::new(table, 1, 0), scope, values)
}

fn counting(count: u64) -> StoredRow {
    stored(Line::ENTITY.table(), vec![Some(Value::UInt(count))])
}

/// What `gate` decides over one line reaching a quote priced 4 now, which
/// stood as `prior` before the movement; a refusal says whether a read failed.
fn decide(gate: BranchGateDecl, prior: Prior) -> Result<(), bool> {
    // The platform hands a gate no value its owner kept.
    let quote = stored(
        Quote::ENTITY.table(),
        vec![Some(Value::UInt(4)), None, None],
    );
    let line = counting(1)
        .with_neighbors(vec![vec![quote]])
        .with_prior(prior);
    let landing = Landing {
        target: BranchId::new(0),
        movement: RefMove::Commit,
        now: worth_query_decl::Timestamp::UNIX_EPOCH,
        actor: None,
        source_head: None,
        bases: Vec::new(),
        edits: Default::default(),
    };
    let gate = gate.lower(&Line::ENTITY).unwrap();
    let select = gate.prepare(&landing).unwrap();
    gate.check(&landing, select, std::slice::from_ref(&line), no_lookups())
        .map_err(|violation| violation.read_failed())
}

#[test]
fn a_gate_never_reads_a_followed_row_whole() {
    let whole = BranchGateDecl::of::<Along<2>>();
    let priced = BranchGateDecl::of::<Along<1>>();
    assert_eq!(decide(priced, Prior::Unread), Ok(()));
    assert_eq!(decide(whole, Prior::Unread), Err(true));
}

#[test]
fn a_prior_image_refuses_followed_rows_whether_or_not_its_own_row_changed() {
    let gate = || BranchGateDecl::of::<Along<5>>();
    // Only the quote moved: the line stands as it did, its quote does not.
    assert_eq!(decide(gate(), Prior::Unchanged), Ok(()));
    let stood = Prior::Stood(Box::new(counting(2)));
    assert_eq!(decide(gate(), stood), Ok(()));
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="fixture.ordinal",version=1,life=owner)]
pub struct Ordinal(pub i64);

#[derive(WorthProducer)]
#[worth(name = "stock.unreleased", subject = Line, output = u64, outgoing(Uses))]
pub struct Unreleased;

#[test]
fn ordinary_adjacency_cannot_bypass_a_projection() {
    let refused = reading(Unreleased::PRODUCER).unwrap_err();
    assert!(
        refused.contains("stock.part") && refused.contains("outside disclosure class"),
        "{refused}"
    );
    reading(ByWeight::PRODUCER).unwrap();
}
