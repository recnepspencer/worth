//! A function read decides whether to tolerate a withheld projection.
use super::fixture::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{entity, view, worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{
    action, read, Answer, Disclosed, Draft, Error, ReadStop, Reads, RecordedRead, Run,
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
struct LineCost {
    cost: i64,
}

#[action(name = "shop.place", writes(Order, Line))]
pub fn place(
    draft: &mut Draft<'_, Shop, Place>,
) -> Result<(EntityRef<Order>, EntityRef<Line>), Error> {
    let order = draft.insert(Order { number: 1 })?;
    let line = draft.insert(Line { order, cost: 42 })?;
    Ok((order, line))
}

worth_program! {
    pub struct Shop;
    name: "shop",
    declare: [Order, Line, Place],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[read(name = "shop.line_costs")]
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
    let ((order, line), _) = editor.act(Run::fresh(Place {}))?.executed()?;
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
