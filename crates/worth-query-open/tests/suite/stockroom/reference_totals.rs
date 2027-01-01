//! A reference is an address, never a grant on the rows that use it.
use crate::suite::fixture::{config, grant, principal, EDITED_ELSEWHERE, EDITOR, VIEWER};
use crate::suite::one_job::AskOnce;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, Timestamp, WorthEntity,
    WorthReduction,
};
use worth_query_host::{Draft, Error, GrantTarget, Live, Whole};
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
    #[worth(valid_until)]
    pub until: Timestamp,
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
) -> Result<EntityRef<Line>, Error> {
    let line = Line {
        order,
        line_total_cents: cents,
        until: Timestamp::from_unix_micros(2_000_000),
    };
    if remote {
        d.in_scope(EDITED_ELSEWHERE[0]);
    }
    d.insert(line)
}

#[worth_query_host::action(name = "sales.extend", writes(Line::UNTIL))]
pub fn extend(d: &mut Draft<'_, Sales, Extend>, line: EntityRef<Line>) -> Result<(), Error> {
    d.in_scope(EDITED_ELSEWHERE[0])
        .set(line, Line::UNTIL, Timestamp::from_unix_micros(3_000_000))
}

#[worth_query_host::read(program=Sales, name="sales.balance")]
pub fn balance(
    r: &worth_query_host::Reads,
    order: EntityRef<Order>,
) -> worth_query_host::Answer<Whole<ExactSum<i64>>> {
    r.total::<Total>(order)
}

#[worth_query_decl::question(name = "sales.quoted", question = EntityRef<Order>, output = Option<i64>, reductions(Total))]
pub struct Quoted;

worth_program! {
    pub struct Sales;
    name: "sales",
    declare: [Order, Line, Seed, Bill, Extend, Total, Quoted, Balance],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn sales() -> worth_query_host::Home<Sales> {
    HomeBuilder::<Sales>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_recipe::<Quoted>(|c, &order| {
            Ok(match c.reduction::<Total>(order)? {
                Whole::Known(sum) => sum.total().and_then(|(_, value)| i64::try_from(value).ok()),
                Whole::Undisclosed => None,
            })
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn reference_deadline_changes_wake_only_readers_of_the_whole_group() -> Result<(), Error> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering::SeqCst},
        Arc,
    };
    let home = sales();
    let who = principal(&home, "sales", EDITOR);
    grant(
        &home,
        ("remote", who),
        EDITOR,
        GrantTarget::Scope(EDITED_ELSEWHERE[0]),
    );
    let writer = home.session(who)?;
    let supplier = home.session(principal(&home, "supplier", VIEWER))?;
    let order = writer.act(Seed { number: 7 })?;
    let line = writer.act(Bill {
        order,
        cents: 15,
        remote: true,
    })?;
    let follow = |reader: &worth_query_host::Session<Sales>| -> Result<_, Error> {
        let watch = reader.watch(Balance { order })?;
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        watch.on_dirty(move || {
            count.fetch_add(1, SeqCst);
        })?;
        Ok((watch, wakes))
    };
    let (mut hidden, withheld) = follow(&supplier)?;
    let (mut visible, disclosed) = follow(&writer)?;
    assert_eq!(hidden.poll()?, Live::Value(Whole::Undisclosed));
    assert_eq!(visible.poll()?, Live::Value(Whole::Known(ExactSum::of(15))));
    assert_eq!(hidden.next_wake()?, None);
    assert_eq!(
        visible.next_wake()?,
        Some(Timestamp::from_unix_micros(2_000_000))
    );
    writer.act(Extend { line })?;
    assert_eq!((withheld.load(SeqCst), disclosed.load(SeqCst)), (0, 1));
    assert_eq!(hidden.poll()?, Live::Pending(None));
    assert_eq!(
        visible.poll()?,
        Live::Pending(Some(Timestamp::from_unix_micros(3_000_000)))
    );
    Ok(())
}

#[test]
fn hidden_contributors_withhold_the_total_in_both_worlds() {
    for hidden in [18, 900] {
        let home = sales();
        let who = principal(&home, "sales", EDITOR);
        grant(
            &home,
            ("remote", who),
            EDITOR,
            GrantTarget::Scope(EDITED_ELSEWHERE[0]),
        );
        let writer = home.session(who).unwrap();
        let reader = home.session(principal(&home, "supplier", VIEWER)).unwrap();
        let order = writer.act(Seed { number: 7 }).unwrap();
        let quote = || reader.pin().unwrap().once::<Quoted>(order).unwrap();
        let add = |cents, remote| {
            writer
                .act(Bill {
                    order,
                    cents,
                    remote,
                })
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
