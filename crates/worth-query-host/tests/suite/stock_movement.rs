//! The field owns one merge choice, including both halves of the selected edge.
use super::fixture::{config, grant, principal, EDITOR, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthSchema,
};
use worth_query_host::{Acted, GrantTarget, Home, RamDisk, RamMedia, Run, Session, Side, MAIN};

#[derive(WorthSchema)]
#[worth(entity = "stock.bin")]
pub struct Bin {
    pub aisle: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "stock.movement")]
pub struct Movement {
    #[worth(link=Destination)]
    pub bin: Option<EntityRef<Bin>>,
}

#[derive(WorthSchema)]
#[worth(relation="stock.destination",from=Movement,to=Bin,max_out=1,on_delete=block)]
pub struct Destination;

#[derive(WorthAction)]
#[worth(action = "stock.move", writes(Movement, Bin))]
pub struct Move {}

worth_program! {
    pub struct Stockroom;
    name:"stock.room",
    entities:[Movement,Bin],
    relations:[Destination],
    actions:[Move],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Test = Result<(), Box<dyn std::error::Error>>;

fn check(
    session: &Session<Stockroom>,
    item: EntityRef<Movement>,
    bins: [EntityRef<Bin>; 3],
    expected: Option<EntityRef<Bin>>,
) -> Test {
    let pin = session.pin()?;
    assert_eq!(pin.row(item)?.bin, expected);
    assert_eq!(
        pin.neighbors::<Destination>(item, 2)?.steps().len(),
        usize::from(expected.is_some())
    );
    for bin in bins {
        assert_eq!(pin.edge::<Destination>(item, bin)?, Some(bin) == expected);
        let reverse = pin.neighbors_in::<Destination>(bin, 2)?;
        assert_eq!(reverse.steps().len(), usize::from(Some(bin) == expected));
        if Some(bin) == expected {
            assert_eq!(reverse.steps()[0].1.id()?, item);
        }
    }
    Ok(())
}

#[test]
fn destination_changes_once() -> Test {
    let (home, _) = Home::<Stockroom>::open(RamMedia::new(&RamDisk::new()), config())?;
    let who = principal(&home, "manager", OWNER);
    let s = home.session(who)?;
    let ((item, bins), _) = s
        .act::<Move, _>(Run::Fresh, who, None, |d| {
            let bins = [
                d.insert(Bin { aisle: 1 })?,
                d.insert(Bin { aisle: 2 })?,
                d.insert(Bin { aisle: 3 })?,
            ];
            Ok((d.insert(Movement { bin: Some(bins[0]) })?, bins))
        })?
        .executed()?;
    let change = |target| {
        s.act::<Move, _>(Run::Fresh, who, None, |d| {
            d.set(item, Movement::BIN, target)
        })
        .and_then(Acted::executed)
    };
    check(&s, item, bins, Some(bins[0]))?;
    let branches = s.branches();
    let fork = branches.create("restock")?;
    branches.switch(fork)?;
    change(Some(bins[1]))?;
    branches.switch(MAIN)?;
    change(Some(bins[2]))?;
    check(&s, item, bins, Some(bins[2]))?;
    let review = branches.preview_merge(fork, None)?;
    assert_eq!(review.edge_conflicts().count(), 0);
    let [conflict] = review.field_conflicts() else {
        return Err("expected a single field conflict".into());
    };
    assert_eq!(conflict.is(Movement::BIN), Some(item));
    let mut choices = review.resolutions();
    review.choose(&mut choices, conflict, Side::Source)?;
    branches.merge_branch(fork, Some(&choices), None, None)?;
    check(&s, item, bins, Some(bins[1]))?;

    let clerk = home.governance().register_principal(b"clerk")?;
    grant(&home, ("counter", clerk), EDITOR, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ("movement", clerk),
        EDITOR,
        GrantTarget::Entity(item.id()),
    );
    let limited = home.session(clerk)?;
    assert!(limited.pin()?.get(item)?.is_some());
    assert!(limited.pin()?.get(bins[1])?.is_none());
    let before = s.pin()?.commit();
    assert!(limited
        .act::<Move, _>(Run::Fresh, clerk, None, |d| d.set(
            item,
            Movement::BIN,
            None
        ))
        .and_then(Acted::executed)
        .is_err());
    assert_eq!(s.pin()?.commit(), before);
    check(&s, item, bins, Some(bins[1]))?;
    change(None)?;
    check(&s, item, bins, None)
}
