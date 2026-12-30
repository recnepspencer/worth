//! A reorder changes descendant ranks without changing their fields or ids.

use super::*;

#[derive(WorthSchema)]
#[worth(entity = "ordered.customer")]
pub struct Customer {
    pub number: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "ordered.order", disclosed_with = Customer)]
pub struct Order {
    pub customer: EntityRef<Customer>,
    pub position: u64,
}

#[derive(WorthSchema)]
#[worth(entity="ordered.line", disclosed_with=Customer, via=customer, local_key=Ordinal)]
pub struct Line {
    pub number: u64,
    pub code: u64,
    pub price: u64,
    pub customer: worth_query_decl::EntityRef<Customer>,
}
#[derive(WorthSchema)]
#[worth(entity="ordered.charge", disclosed_with=Customer, via=customer, local_key=Ordinal)]
pub struct Charge {
    pub total: u64,
    pub customer: worth_query_decl::EntityRef<Customer>,
}
#[derive(WorthProducer)]
#[worth(producer="ordered.bill", subject = Line, output=u64, emits(Charge), rank=Order::POSITION, owner=Order::CUSTOMER, reads(Line::PRICE))]
pub struct Bill;
#[derive(WorthProducer)]
#[worth(producer="ordered.tax", subject = Charge, rank=Order::POSITION,owner=Order::CUSTOMER,output=u64, reads(Charge::TOTAL))]
pub struct Tax;
#[derive(WorthQuery)]
#[worth(query="ordered.charges",from=Charge,public,order_by(total))]
pub struct Charges;
#[derive(WorthProducer)]
#[worth(producer = "ordered.itemize", subject = Order, output = u64, emits(Line), rank = Order::POSITION, owner = Order::CUSTOMER)]
pub struct Ranked;

worth_program! {
    pub struct Orders;
    name: "ordered.core",
    entities: [Customer, Order, Line, Charge],
    actions: [Place],
    producers: [Ranked, Bill, Tax],
    queries: [Charges],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthAction)]
#[worth(action = "ordered.place", writes(Customer, Order))]
pub struct Place {}

#[test]
fn authored_reorders_reach_multiple_levels_of_constant_rows() {
    let (home, _) = Home::<Orders>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Order::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce_rows::<Ranked>(|_, _, rows| {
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
        .produce_rows::<Bill>(|_, _, rows| {
            rows.put(Ordinal(0), NewCharge { total: 6 })?;
            Ok(6)
        })
        .produce::<Tax>(|r, _| {
            r.rank()?
                .ok_or_else(|| Unproduced::refused("missing root position"))
        })
        .open()
        .unwrap();
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (order, _) = s
        .act::<Place, _>(Run::Fresh, who, None, |d| {
            let customer = d.insert(Customer { number: 1 })?;
            d.insert(Order {
                customer,
                position: 7,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    let child = pin.query(Charges).unwrap().rows()[0].id().unwrap();
    assert_eq!(pin.produced::<Tax, _>(child).unwrap(), Some(7));
    s.act::<Place, _>(Run::Fresh, who, None, |d| d.set(order, Order::POSITION, 0))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().produced::<Tax, _>(child).unwrap(), Some(0));
}
