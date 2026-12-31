//! A reorder changes descendant ranks without changing their fields or ids.

use super::*;
use worth_query_decl::WorthAction;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name = "ordered.customer")]
pub struct Customer {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "ordered.order", disclosed_with = Customer)]
pub struct Order {
    pub customer: EntityRef<Customer>,
    pub position: u64,
}

#[derive(WorthEntity)]
#[worth(name="ordered.line", disclosed_with=Customer, via=customer, local_key=Ordinal)]
pub struct Line {
    pub number: u64,
    pub code: u64,
    pub price: u64,
    pub customer: worth_query_decl::EntityRef<Customer>,
}
#[derive(WorthEntity)]
#[worth(name="ordered.charge", disclosed_with=Customer, via=customer, local_key=Ordinal)]
pub struct Charge {
    pub total: u64,
    pub customer: worth_query_decl::EntityRef<Customer>,
}
#[derive(WorthProducer)]
#[worth(name="ordered.bill", subject = Line, output=u64, emits(Charge), rank=Order::POSITION, owner=Order::CUSTOMER, reads(Line::PRICE))]
pub struct Bill;
#[derive(WorthProducer)]
#[worth(name="ordered.tax", subject = Charge, rank=Order::POSITION,owner=Order::CUSTOMER,output=u64, reads(Charge::TOTAL))]
pub struct Tax;
#[derive(WorthQuery)]
#[worth(name="ordered.charges",from=Charge,public,order_by(total))]
pub struct Charges;
#[derive(WorthProducer)]
#[worth(name = "ordered.itemize", subject = Order, output = u64, emits(Line), rank = Order::POSITION, owner = Order::CUSTOMER)]
pub struct Ranked;

#[worth_query_host::action(name = "ordered.core.set_order_position", writes(Order::POSITION))]
pub fn set_order_position(
    d: &mut worth_query_host::Draft<'_, Orders, SetOrderPosition>,
    row: worth_query_decl::EntityRef<Order>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Order::POSITION, value)
}

#[worth_query_host::action(
    name = "ordered.core.act_authored_reorders_reach_multiple_levels_of_constant_rows",
    writes(Customer, Order)
)]
pub fn act_authored_reorders_reach_multiple_levels_of_constant_rows(
    d: &mut worth_query_host::Draft<
        '_,
        Orders,
        ActAuthoredReordersReachMultipleLevelsOfConstantRows,
    >,
) -> Result<worth_query_decl::EntityRef<Order>, worth_query_host::Error> {
    let customer = d.insert(Customer { number: 1 })?;
    d.insert(Order {
        customer,
        position: 7,
    })
}

worth_program! {
    pub struct Orders;
    name: "ordered.core",


    declare: [Customer, Order, Line, Charge, Ranked, Bill, Tax, Place, Charges, SetOrderPosition, ActAuthoredReordersReachMultipleLevelsOfConstantRows],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthAction)]
#[worth(name = "ordered.place", writes(Customer, Order))]
pub struct Place {}

#[test]
fn authored_reorders_reach_multiple_levels_of_constant_rows() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Orders>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Order::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Ranked>(|_, _, rows| {
                rows.put(
                    Ordinal(0),
                    NewLine {
                        number: 1,
                        code: 1,
                        price: 3,
                    },
                )?;
                Ok(1)
            })
            .bind_row_producer::<Bill>(|_, _, rows| {
                rows.put(Ordinal(0), NewCharge { total: 6 })?;
                Ok(6)
            })
            .bind_producer::<Tax>(|r, _| Ok(r.rank()?.expect("a ranked root")))
            .open()
            .unwrap();
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (order, _) = s
        .act(Run::fresh(
            ActAuthoredReordersReachMultipleLevelsOfConstantRows {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let child = pin.query(Charges).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.output::<Tax>(child).unwrap(), Some(7));
    s.act(Run::fresh(SetOrderPosition {
        row: order,
        value: 0,
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().output::<Tax>(child).unwrap(), Some(0));
}
