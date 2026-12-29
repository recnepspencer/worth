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

#[derive(WorthProducer)]
#[worth(producer = "ordered.itemize", evaluation = fresh, output = u64, reads(Order), required,
        emits(Line), rank = Order::POSITION, owner = Order::CUSTOMER)]
pub struct Ranked;

worth_program! {
    pub struct Orders;
    name: "ordered.core",
    entities: [Customer, Order, Line, Charge],
    actions: [Place],
    producers: [Ranked, Bill, Tax],
    queries: [Lines, Charges],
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
        .produce_rows::<Ranked, Order>(|_, _, rows| {
            rows.put(
                b"x",
                Line {
                    number: 1,
                    code: 1,
                    price: 3,
                },
            )?;
            Ok(1)
        })
        .produce_rows::<Bill, Line>(|_, _, rows| {
            rows.put(b"x", Charge { total: 6 })?;
            Ok(6)
        })
        .produce::<Tax, Charge>(|r, _| {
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
