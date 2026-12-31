//! A local line and a deferred summary share a wave. The next wave
//! issues receipts from the line's bound reference to the authored order.
use super::*;
use worth_query_decl::{WorthAction, WorthKey};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "receipt.order")]
pub struct Order {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name="receipt.line",disclosed_with=Order,via=order,local_key=Ordinal)]
pub struct Line {
    pub order: EntityRef<Order>,
    #[worth(link=Source)]
    pub source: EntityRef<Order>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="receipt.source",from=Line,to=Order,max_out=1,on_delete=block)]
pub struct Source;
#[derive(WorthEntity)]
#[worth(name="receipt.receipt",disclosed_with=Order,via=order,local_key=Ordinal)]
pub struct Receipt {
    pub order: EntityRef<Order>,
    pub verified: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name="receipt.number",version=1,life=owner)]
pub struct Number(u64);
#[derive(WorthEntity)]
#[worth(name="receipt.summary",disclosed_with=Order,via=order,emitted_key=Number)]
pub struct Summary {
    pub order: EntityRef<Order>,
    pub number: u64,
}

#[derive(WorthProducer)]
#[worth(name="receipt.itemize", subject = Order, output=u64, emits(Line), reads(Order::NUMBER))]
pub struct Itemize;
#[derive(WorthProducer)]
#[worth(name="receipt.issue", subject = Line, output=u64, emits(Receipt), reads(Line::{ORDER, SOURCE}))]
pub struct Issue;
#[derive(WorthProducer)]
#[worth(name="receipt.total", subject = Order, output=u64, emits(Summary), reads(Order::NUMBER))]
pub struct Total;
#[derive(WorthAction)]
#[worth(name = "receipt.place", writes(Order))]
pub struct Place {}
#[derive(WorthQuery)]
#[worth(name="receipt.lines",from=Line,public)]
pub struct Lines;
#[worth_query_host::action(name = "receipt.shop.insert_order", writes(Order))]
pub fn insert_order(
    d: &mut worth_query_host::Draft<'_, Shop, InsertOrder>,
    scope: Option<u64>,
    number: u64,
) -> Result<worth_query_decl::EntityRef<Order>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Order { number }),
        None => d.insert(Order { number }),
    }
}

worth_program! {
    pub struct Shop;
    name:"receipt.shop",


    declare: [Order,Line,Receipt,Summary, Itemize,Issue,Total, Place, Lines, Source, InsertOrder],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn immediate_links_reach_the_next_emitter_while_an_unrelated_set_is_frozen() {
    assert!(issue_receipt().1);
}

pub(in crate::suite) fn issue_receipt() -> (bool, bool) {
    let (home, _) =
        worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Itemize>(|_, order, rows| {
                rows.put(
                    Ordinal(1),
                    NewLine {
                        source: order.into(),
                    },
                )?;
                Ok(1)
            })
            .bind_row_producer::<Issue>(|r, line, rows| {
                let source = r.read_field(line, Line::SOURCE)?;
                let verified = source == r.read_field(line, Line::ORDER)?;
                rows.put(Ordinal(1), NewReceipt { verified })?;
                Ok(u64::from(verified))
            })
            .bind_row_producer::<Total>(|r, order, rows| {
                let number = r.read_field(order, Order::NUMBER)?;
                rows.put(Number(number), NewSummary { number })?;
                Ok(number)
            })
            .open()
            .unwrap();
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let head = s.pin().unwrap().commit();
    let (order, _) = s
        .act(Run::fresh(InsertOrder {
            scope: None,
            number: 7,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let line = pin.query(Lines).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.output::<Issue>(line).unwrap(), Some(1));
    assert_eq!(pin.output::<Total>(order).unwrap(), Some(7));
    (
        pin.commit() != head,
        pin.edge::<Source>(line, order).unwrap(),
    )
}
