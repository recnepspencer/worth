//! A reference is an address, never a grant on the rows that use it.
use crate::suite::fixture::{config, grant, principal, EDITED_ELSEWHERE, EDITOR, VIEWER};
use crate::suite::one_job::AskOnce;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, WorthEntity,
    WorthReduction,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Run, SnapshotRead, Whole};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "sales.order")]
pub struct Order {
    pub number: i64,
}

#[derive(WorthEntity)]
#[worth(name = "sales.line")]
pub struct Line {
    #[worth(weak_ref = "a billed line survives deletion of its order")]
    pub order: EntityRef<Order>,
    pub line_total_cents: i64,
}

#[derive(WorthReduction)]
#[worth(name = "sales.total", on = Line, by = order, leaf(line_total_cents), summary = ExactSum<i64>)]
pub struct Total;

#[worth_query_host::action(name = "sales.seed", writes(Order))]
pub fn seed(d: &mut Draft<'_, Sales, Seed>, number: i64) -> Result<EntityRef<Order>, Error> {
    d.insert(Order { number })
}

#[worth_query_host::action(name = "sales.bill", writes(Line))]
pub fn bill(
    d: &mut Draft<'_, Sales, Bill>,
    order: EntityRef<Order>,
    cents: i64,
    remote: bool,
) -> Result<(), Error> {
    let line = Line {
        order,
        line_total_cents: cents,
    };
    if remote {
        d.in_scope(EDITED_ELSEWHERE[0]).insert(line)?;
    } else {
        d.insert(line)?;
    }
    Ok(())
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "sales.quoted", question = EntityRef<Order>, output = Option<i64>, reads(Order::NUMBER), reductions(Total))]
pub struct Quoted;

worth_program! {
    pub struct Sales;
    name: "sales",
    declare: [Order, Line, Seed, Bill, Total, Quoted],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn hidden_contributors_withhold_the_total_in_both_worlds() {
    for hidden in [18, 900] {
        let home = HomeBuilder::<Sales>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_recipe::<Quoted>(|c, &order| {
                Ok(match c.reduction::<Total>(order)? {
                    Whole::Known(sum) => {
                        sum.total().and_then(|(_, value)| i64::try_from(value).ok())
                    }
                    Whole::Undisclosed => None,
                })
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "sales", EDITOR);
        grant(
            &home,
            ("remote", who),
            EDITOR,
            GrantTarget::Scope(EDITED_ELSEWHERE[0]),
        );
        let writer = home.session(who).unwrap();
        let reader = home.session(principal(&home, "supplier", VIEWER)).unwrap();
        let order = writer
            .act(Run::fresh(Seed { number: 7 }))
            .and_then(Acted::executed)
            .unwrap()
            .0;
        let quote = || reader.pin().unwrap().once::<Quoted>(order).unwrap();
        let add = |cents, remote| {
            writer
                .act(Run::fresh(Bill {
                    order,
                    cents,
                    remote,
                }))
                .and_then(Acted::executed)
                .unwrap();
        };
        assert_eq!(quote(), Some(0));
        add(15, false);
        assert_eq!(quote(), Some(15));
        add(hidden, true);
        assert_eq!(quote(), None);
        let Whole::Known(sum) = writer.pin().unwrap().reduction::<Total>(order).unwrap() else {
            panic!("fully authorized total missing")
        };
        assert_eq!(sum.total(), Some((2, i128::from(15 + hidden))));
        assert_eq!(
            reader.pin().unwrap().reduction::<Total>(order).unwrap(),
            Whole::Undisclosed
        );
    }
}
