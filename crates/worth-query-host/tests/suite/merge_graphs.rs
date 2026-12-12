//! Orders with authored lines and a variable graph of named totals.
use super::fixture::{config, principal, OWNER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, ChangedKey, EntityRef, RebacPolicy, Scope,
    ScopeRows, Violation, WorthAction, WorthBinaryValue, WorthInvariant, WorthNameRole,
    WorthNamingScheme, WorthQuery, WorthSchema, Writes,
};
use worth_query_host::{
    Acted, BranchId, Draft, EntityName, Error, Home, HomeBuilder, PinnedSnapshot, RamDisk,
    RamMedia, Resolutions, Run, Session, Side, StagedBlobId, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "sale.order")]
pub struct Order {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "sale.line")]
pub struct Line {
    pub order: EntityRef<Order>,
    pub amount: i64,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "sale.invoice")]
pub struct Invoice {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "sale.total")]
pub struct Total {
    pub order: EntityRef<Order>,
    pub amount: i64,
    pub surcharge: bool,
    pub invoice: Option<BlobField<Invoice>>,
}

#[derive(WorthSchema)]
#[worth(relation = "sale.has", from = Order, to = Total)]
pub struct Has;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "sale.role")]
#[repr(u16)]
pub enum Role {
    Amount = 1,
}

#[derive(
    Clone, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthNameDiscriminator,
)]
#[worth(namespace = "sale.part", role = Role)]
pub struct Part {
    index: u128,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "sale.names", entity = Total, role = Role, split(Amount = Part))]
pub struct Names;

#[derive(WorthQuery)]
#[worth(query = "sale.lines", from = Line, ability = Read)]
pub struct Lines {
    pub order: EntityRef<Order>,
}

#[derive(WorthQuery)]
#[worth(query = "sale.totals", from = Total, ability = Read)]
pub struct Totals {
    pub order: EntityRef<Order>,
}

#[derive(WorthAction)]
#[worth(action = "sale.edit", writes(Order, Line, Total, Has))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(
    action = "sale.rebuild",
    recompute(Order, Line::ORDER),
    writes(Total, Has)
)]
pub struct Rebuild {}

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(index = "sale.by_order", on = Total, ordered(order))]
pub struct ByOrder;

pub struct Limit;

impl WorthInvariant for Limit {
    const NAME: &'static str = "sale.limit";
    type Entity = Total;

    fn prepare_scope(_: ChangedKey<'_, Total>) -> Scope<Total> {
        Scope::table()
    }

    fn check(_: &Scope<Total>, totals: ScopeRows<'_, Total>) -> Result<(), Violation> {
        for total in totals.iter() {
            if total.get(Total::AMOUNT)? >= 20 {
                return Err(Violation::new("order exceeds limit"));
            }
        }
        Ok(())
    }
}

worth_program! {
    pub struct Sales;
    name: "sale.shop", entities: [Order, Line, Total], relations: [Has],
    indexes: [ByOrder], rules: [Limit],
    queries: [Lines, Totals], actions: [Edit, Rebuild], naming: [Names],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

mod conformance;
mod decisions;
mod lineage;
mod publication;
mod rebuild;

type Subject = EntityRef<Order>;
type Item = EntityRef<Line>;

#[derive(Default)]
struct Control {
    calls: Vec<Subject>,
    offset: i64,
    refuse: bool,
    invoice: Option<StagedBlobId>,
}

type State = Arc<Mutex<Control>>;

fn graph<A: Writes<Total> + Writes<Has>>(
    w: &mut Draft<'_, Sales, A>,
    order: Subject,
    sum: i64,
) -> Result<EntityRef<Total>, Error> {
    let mut base = None;
    let mut extra = None;
    for row in w.query(Totals { order })?.rows() {
        let id = row.id()?;
        if w.row(id)?.surcharge {
            extra = Some(id);
        } else {
            base = Some(id);
        }
    }
    let mut set = |prior: Option<EntityRef<Total>>, surcharge, amount| {
        let row = Total {
            order,
            amount,
            surcharge,
            invoice: None,
        };
        if let Some(id) = prior {
            w.put(id, row)?;
            return Ok::<_, Error>(id);
        }
        let id = w.insert(row)?;
        w.relate::<Has>(order, id)?;
        let mut birth = order.id().to_le_bytes().to_vec();
        birth.push(u8::from(surcharge));
        w.name_entity(id, "sale.names", &birth)?;
        Ok(id)
    };
    let id = set(base, false, sum)?;
    if sum >= 10 {
        set(extra, true, sum / 2)?;
    } else if let Some(extra) = extra {
        w.unrelate::<Has>(order, extra)?;
        w.delete(extra)?;
    }
    Ok(id)
}

fn build(builder: HomeBuilder<Sales>, control: &State) -> Home<Sales> {
    let state = control.clone();
    builder
        .recompute::<Rebuild, Order>(move |w, order| {
            let mut state = state.lock().unwrap();
            state.calls.push(order);
            let mut sum = state.offset;
            let mut page = w.query(Lines { order })?;
            loop {
                for line in page.rows() {
                    sum += w.row(line.id()?)?.amount;
                }
                let Some(cursor) = page.next() else {
                    break;
                };
                page = w.query_after(Lines { order }, cursor)?;
            }
            let id = graph(w, order, sum)?;
            if let Some(ticket) = state.invoice {
                w.attach_blob(id, Total::INVOICE, ticket)?;
            }
            if state.refuse {
                return Err(Error::NotFound(order.id()));
            }
            Ok(())
        })
        .open()
        .unwrap()
        .0
}

fn edit<T>(
    s: &Session<Sales>,
    f: impl FnMut(&mut Draft<'_, Sales, Edit>) -> Result<T, Error>,
) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn seed(s: &Session<Sales>, number: i64) -> (Subject, [Item; 2]) {
    edit(s, |w| {
        let order = w.insert(Order { number })?;
        let items = [
            w.insert(Line { order, amount: 1 })?,
            w.insert(Line { order, amount: 2 })?,
        ];
        graph(w, order, 3)?;
        Ok((order, items))
    })
}

fn revise(s: &Session<Sales>, order: Subject, item: Item, value: Option<i64>, sum: i64) {
    edit(s, |w| {
        if let Some(value) = value {
            w.set(item, Line::AMOUNT, value)?;
        } else {
            w.delete(item)?;
        }
        graph(w, order, sum)?;
        Ok(())
    });
}

fn diverge(s: &Session<Sales>, conflict: bool) -> (Subject, BranchId, [Item; 2]) {
    let (order, [a, b]) = seed(s, 1);
    seed(s, 2);
    let source = s.branches().create("other").unwrap();
    revise(s, order, a, Some(5), 7);
    s.branches().switch(source).unwrap();
    if conflict {
        revise(s, order, a, Some(9), 11);
    } else {
        revise(s, order, b, Some(6), 7);
    }
    s.branches().switch(MAIN).unwrap();
    (order, source, [a, b])
}

fn setup() -> (Home<Sales>, Session<Sales>, State) {
    let state = State::default();
    let home = build(
        Home::builder(RamMedia::new(&RamDisk::new()), config()),
        &state,
    );
    let s = home.session(principal(&home, "clerk", OWNER)).unwrap();
    (home, s, state)
}

/// Independent oracle over the authored lines, the indexed query, both
/// edge directions and every persistent name, including extra/dead rows.
fn check(pin: &PinnedSnapshot<Sales>, order: Subject, sum: i64) -> Vec<EntityName> {
    let fresh: i64 = pin
        .query(Lines { order })
        .unwrap()
        .rows()
        .iter()
        .map(|row| pin.row(row.id().unwrap()).unwrap().amount)
        .sum();
    assert_eq!(fresh, sum);
    let mut expected = vec![(false, sum)];
    if sum >= 10 {
        expected.push((true, sum / 2));
    }
    let mut found = Vec::new();
    let mut names = Vec::new();
    let rows = pin.query(Totals { order }).unwrap();
    assert!(matches!(
        rows.plan(),
        worth_query_host::QueryPlan::Ordered {
            index: "sale.by_order"
        }
    ));
    for total in rows.rows() {
        let id = total.id().unwrap();
        let row = pin.row(id).unwrap();
        found.push((row.surcharge, row.amount));
        assert!(pin.edge::<Has>(order, id).unwrap());
        assert_eq!(pin.neighbors_in::<Has>(id, 10).unwrap().rows().count(), 1);
        names.push(pin.name_of(id.id()).unwrap().unwrap());
    }
    found.sort();
    assert_eq!(found, expected);
    assert_eq!(
        pin.neighbors::<Has>(order, 10).unwrap().rows().count(),
        expected.len()
    );
    names.sort();
    names
}

#[test]
fn merged_authored_lines_build_one_named_graph_and_history_moves_whole() {
    let (_home, s, state) = setup();
    let (order, source, _) = diverge(&s, false);
    let choices = Resolutions::new();
    let review = s.branches().preview_merge(source, &choices).unwrap();
    assert!(review.conflicts().is_empty());
    let pin = review.candidate(&s).unwrap().unwrap();
    let names = check(&pin, order, 11);
    assert_eq!(state.lock().unwrap().calls, [order]);
    let old = s.pin().unwrap();
    check(&old, order, 7);
    let receipt = s
        .branches()
        .merge_branch(source, &choices, Some(review.digest()), None)
        .unwrap();
    assert_eq!(state.lock().unwrap().calls, [order, order]);
    assert_eq!(names, check(&s.pin().unwrap(), order, 11));
    assert!(pin.get(order).is_err());
    let commit = receipt.commit().unwrap();
    s.history().undo().unwrap();
    check(&s.pin().unwrap(), order, 7);
    assert_eq!(
        s.branches()
            .reapply_undone_merge(commit)
            .unwrap_err()
            .spec()
            .code,
        "REL_GRAPH_REPLAY_UNSUPPORTED"
    );
    s.history().redo().unwrap();
    check(&s.pin().unwrap(), order, 11);
    for replay in [
        s.branches().revert_commit(commit),
        s.branches().cherry_pick(commit),
    ] {
        assert_eq!(
            replay.unwrap_err().spec().code,
            "REL_GRAPH_REPLAY_UNSUPPORTED"
        );
    }
    assert_eq!(s.pin().unwrap().commit(), commit);
}

#[test]
fn either_choice_rebuilds_instead_of_merging_conflicting_totals() {
    for (side, sum) in [(Side::Source, 11), (Side::Target, 7)] {
        let (_home, s, _) = setup();
        let (order, source, _) = diverge(&s, true);
        let mut choices = Resolutions::new();
        let review = s.branches().preview_merge(source, &choices).unwrap();
        assert_eq!(review.conflicts().len(), 1);
        assert!(review.candidate(&s).unwrap().is_none());
        choices.choose(&review.conflicts()[0], side);
        let ready = s.branches().preview_merge(source, &choices).unwrap();
        let pin = ready.candidate(&s).unwrap().unwrap();
        let names = check(&pin, order, sum);
        s.branches()
            .merge_branch(source, &choices, Some(ready.digest()), None)
            .unwrap();
        assert_eq!(names, check(&s.pin().unwrap(), order, sum));
    }
}
