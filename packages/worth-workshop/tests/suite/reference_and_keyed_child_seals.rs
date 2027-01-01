//! Purchase order links remain consistent after a refused edit and replay.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProgramDecl, RebacPolicy, ScopeKey, Timestamp,
    WorthEntity, WorthKey,
};
use worth_query_host::{Draft, Error, HomeId, Run, SnapshotRead};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{Direction, OpsReadExt, Watch};
use worth_workshop::{LineOf, NextLine, PoLine, PurchaseOrder, Workshop};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "seal.po_key", version = 1, life = owner)]
pub struct PoKey(u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "seal.line_key", version = 1, life = owner)]
pub struct LnKey(u64, u64);

#[derive(WorthEntity)]
#[worth(name = "seal.po", keyed = PoKey)]
pub struct Order {
    number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "seal.line", keyed = LnKey)]
pub struct Line {
    #[worth(fk(name = "seal.line_of", handle = LineLink))]
    po: EntityRef<Order>,
    number: u64,
}

#[worth_query_host::action(name = "seal.create", writes(Order, Line))]
pub fn create(
    d: &mut Draft<'_, Orders, Create>,
) -> Result<(EntityRef<Order>, EntityRef<Line>), Error> {
    let po = d.insert_keyed(&PoKey(1), Order { number: 1 })?;
    let line = d.insert_keyed(&LnKey(1, 1), Line { po, number: 1 })?;
    Ok((po, line))
}

#[worth_query_host::action(name = "seal.move_line", subject = line, writes(Line::PO))]
pub fn move_line(
    d: &mut Draft<'_, Orders, MoveLine>,
    line: EntityRef<Line>,
    po: EntityRef<Order>,
) -> Result<(), Error> {
    d.set(line, Line::PO, po)
}

#[worth_query_decl::part(entities(Order, Line), actions(Create, MoveLine))]
impl OrderLines {}

worth_program! {
    pub struct Orders;
    name: "seal.orders",
    parts:[OrderLines],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn purchase_lines_cannot_move_one_side_of_the_link() -> Test {
    let program = ProgramDecl::of::<Workshop>()?;
    program.require_relation_coverage::<PurchaseOrder>(
        Direction::Incoming,
        [Watch::links::<LineOf>()],
    )?;
    program.require_relation_coverage::<PoLine>(
        Direction::Outgoing,
        [Watch::links::<LineOf>(), Watch::links::<NextLine>()],
    )?;
    assert!(program
        .require_relation_coverage::<PurchaseOrder>(Direction::Incoming, [])
        .is_err());

    let disk = RamDisk::new();
    let open = || -> Test<_> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
        let cfg = HomeConfig::new(
            HomeId::from_bytes([12; 16]),
            clock,
            CursorKey::new([12; 32]),
        );
        Ok(HomeBuilder::<Orders>::new(RamMedia::new(&disk), cfg).open()?)
    };
    let (home, _) = open()?;
    let grant = |home: &worth_query_host::Home<Orders>, name: &str| -> Test<_> {
        #[worth_query_decl::role(
            name = "seal.buyer",
            main(Enter, Commit, Read, Write),
            Order(Enter, Commit, Read, Write)
        )]
        struct Buyer;
        let who = home.enroll(name, Buyer)?;
        Ok(home.session(who)?)
    };
    let buyer = grant(&home, "author")?;
    let (po, line) = buyer.act(Run::fresh(Create {}))?.executed()?.0;
    let missing = EntityRef::<Order>::keyed(ScopeKey::DEFAULT, &PoKey(2))?;
    let head = buyer.pin()?.commit();
    let result = buyer.act(Run::fresh(MoveLine { line, po: missing }));
    assert!(result.is_err());
    assert_eq!(buyer.pin()?.commit(), head);
    drop((buyer, home));
    disk.crash();
    let (home, report) = open()?;
    assert!(report.replayed > 0);
    let pin = grant(&home, "auditor")?.pin()?;
    assert!(pin.edge::<LineLink>(line, po)?);
    assert_eq!(pin.row(line)?.po, po);
    Ok(())
}
