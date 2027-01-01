//! A function read decides whether to tolerate a withheld projection.
use super::fixture::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{entity, view, worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{
    action, read, Answer, Disclosed, Draft, Error, ReadStop, Reads, RecordedRead,
};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[entity(name = "shop.order")]
pub struct Order {
    pub number: u64,
}

#[entity(name = "shop.line")]
pub struct Line {
    #[worth(fk(inverse = lines))]
    pub order: EntityRef<Order>,
    #[worth(sensitive)]
    pub cost: i64,
}

#[view(of = Line)]
#[derive(Debug, PartialEq, Eq)]
#[worth(name = "shop.line_cost")]
struct LineCost {
    cost: i64,
}

#[action(name = "shop.place", writes(Order, Line))]
fn place(draft: &mut Draft<'_, Shop, Place>) -> Result<(EntityRef<Order>, EntityRef<Line>), Error> {
    let order = draft.insert(Order { number: 1 })?;
    let line = draft.insert(Line { order, cost: 42 })?;
    Ok((order, line))
}

worth_program! {
    struct Shop;
    name: "shop",
    declare: [Order, Line, Place, LineCosts, Renumber, NumberBand, OrderPage, FirstCost],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[read(program = Shop, name = "shop.line_costs")]
fn line_costs(
    r: &Reads,
    order: EntityRef<Order>,
    tolerate_withheld: bool,
) -> Answer<Disclosed<Vec<LineCost>>> {
    let po = r.at(order);
    Ok(if tolerate_withheld {
        po.lines().select::<LineCost>().disclosed()?
    } else {
        Disclosed::Present(po.lines().select::<LineCost>()?)
    })
}

#[test]
fn withheld_child_batch_respects_disclosure_and_explains_the_refusal() -> Result<(), Error> {
    let disk = RamDisk::new();
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&disk), config()).open()?;
    let editor = home.session(principal(&home, "editor", EDITOR))?;
    let viewer = home.session(principal(&home, "viewer", VIEWER))?;
    let (order, line) = editor.act(Place {})?;
    let costs = |tolerate_withheld| LineCosts {
        order,
        tolerate_withheld,
    };
    assert_eq!(
        editor.read(costs(false))?,
        Disclosed::Present(vec![LineCost { cost: 42 }])
    );

    let tolerant = viewer.read_with_explain(costs(true))?;
    assert_eq!(tolerant.value, Disclosed::Withheld);

    let refused = viewer
        .read_with_explain(costs(false))
        .err()
        .expect("cost is sensitive");
    assert!(matches!(refused.stop, ReadStop::Withheld("cost")));
    let reads = refused.explain();
    assert!(reads
        .iter()
        .any(|read| matches!(read, RecordedRead::Row { row, .. } if *row == line.id())));
    assert!(reads.iter().any(|read| {
        matches!(
            read,
            RecordedRead::NeighbourBatch { sources, incoming: true, .. }
                if sources == &[order.id()]
        )
    }));
    assert_eq!(tolerant.explain(), reads);
    Ok(())
}

#[action(name = "shop.renumber", writes(Order::NUMBER))]
fn renumber(
    d: &mut Draft<'_, Shop, Renumber>,
    order: EntityRef<Order>,
    number: u64,
) -> Result<(), Error> {
    d.set(order, Order::NUMBER, number)
}

#[read(program=Shop,name="shop.band")]
fn number_band(r: &Reads, order: EntityRef<Order>) -> Answer<u64> {
    Ok(r.at(order).number()? / 10)
}

#[read(program=Shop,name="shop.page")]
fn order_page(r: &Reads, order: EntityRef<Order>) -> Answer<u64> {
    Ok(r.read(NumberBand { order })? + 1)
}

#[read(program=Shop,name="shop.first")]
fn first_cost(
    r: &Reads,
    order: EntityRef<Order>,
    after: Option<EntityRef<Line>>,
) -> Answer<Vec<LineCost>> {
    r.at(order)
        .lines()
        .order_by(Line::COST)
        .page(after, 1)
        .select::<LineCost>()
}

#[test]
fn one_demand_shares_cutoffs_and_follows_only_published_worlds() -> Result<(), Error> {
    use worth_query_host::{batch, Live};
    let disk = RamDisk::new();
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&disk), config()).open()?;
    let s = home.session(principal(&home, "editor", EDITOR))?;
    let (order, line) = s.act(Place {})?;
    let demand = OrderPage { order };
    let stats = || worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!(s.read(demand.clone())?, 1);
    let initial = stats();
    assert_eq!(s.read(demand.clone())?, 1);
    assert!(stats().hits > initial.hits);
    assert!(matches!(
        s.explain(demand.clone())?.reads(),
        [RecordedRead::Asked { .. }]
    ));
    let published = s.at(s.pin()?.commit())?;
    assert_eq!(published.read(demand.clone())?, 1);
    assert_eq!(
        s.read(FirstCost { order, after: None })?,
        [LineCost { cost: 42 }]
    );
    assert!(s
        .read(FirstCost {
            order,
            after: Some(line)
        })?
        .is_empty());
    let mut watch = s.watch(demand.clone())?;
    assert_eq!(watch.frames()?.accept()?, Live::Value(1));
    let before = stats();
    s.act(Renumber { order, number: 9 })?;
    assert_eq!(s.read(demand.clone())?, 1);
    assert_eq!(stats().misses - before.misses, 1);
    assert_eq!(watch.poll()?, Live::Pending(None));
    let staged = s.with(batch![
        Renumber { order, number: 11 },
        Renumber { order, number: 22 }
    ])?;
    assert_eq!(staged.read(demand.clone())?, 3);
    assert_eq!(s.read(demand.clone())?, 1);
    staged.publish()?;
    assert_eq!(watch.frames()?.accept()?, Live::Value(3));
    assert_eq!(watch.revision(), 2);
    assert_eq!(published.read(demand)?, 1);
    watch.close();
    Ok(())
}
