//! Pricing a kit from a disclosed fold, then asking through two cost levels.
use super::kits::{Edit, Grams, Item, Line, Mass};
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::one_job::{answered, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, Reduced, WorthProducer,
};
use worth_query_host::{Acted, Home, RamDisk, RamMedia, Run};

#[derive(WorthProducer)]
#[worth(producer="cost.freight", evaluation=fresh, question=EntityRef<Item>, output=u64, folds(Mass))]
pub struct FreightBand;
#[derive(WorthProducer)]
#[worth(producer="cost.landed", evaluation=fresh, question=EntityRef<Item>, output=u64, uses(FreightBand))]
pub struct LandedCost;
#[derive(WorthProducer)]
#[worth(producer="cost.quote", evaluation=fresh, question=EntityRef<Item>, output=u64, uses(LandedCost))]
pub struct KitQuote;

worth_program! {
    pub struct Costing;
    name:"kits.costing",entities:[Item],relations:[Line],actions:[Edit],folds:[Mass],
    producers:[KitQuote, LandedCost, FreightBand],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_folded_question_matches_the_cold_diamond() {
    let disk = RamDisk::new();
    let totals = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let open = || {
        let record = totals.clone();
        Home::<Costing>::builder(RamMedia::new(&disk), config())
            .recipe::<KitQuote>(|c, id| Ok(answered(c.ask::<LandedCost>(id)?) * 2))
            .recipe::<LandedCost>(|c, id| Ok(answered(c.ask::<FreightBand>(id)?) + 10))
            .recipe::<FreightBand>(move |c, &id| {
                let Reduced::Complete(Grams(grams)) = c.folded::<Mass>(id)? else {
                    return Err(worth_query_host::Error::NotFound(id.id()).into());
                };
                record.lock().unwrap().push(grams);
                Ok(grams / 50)
            })
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let who = principal(&home, "packer", OWNER);
    let s = home.session(who).unwrap();
    let ((root, leaf), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let item = |tare| Item {
                tare,
                note: 0,
                tags: 0,
            };
            let root = d.insert(item(0))?;
            let a = d.insert(item(0))?;
            let b = d.insert(item(0))?;
            let leaf = d.insert(item(1))?;
            for (from, to, quantity) in [(root, a, 2), (root, b, 3), (a, leaf, 5), (b, leaf, 7)] {
                d.relate_identified(from, to, Line { quantity })?;
            }
            Ok((root, leaf))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(home.save::<KitQuote>(&s.pin().unwrap(), root).unwrap(), 20);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    let sample = || {
        let pin = s.pin().unwrap();
        [
            home.diagnostics()
                .question_stats::<FreightBand>(&pin, None)
                .unwrap()
                .settlement
                .executions,
            home.diagnostics()
                .question_stats::<LandedCost>(&pin, None)
                .unwrap()
                .settlement
                .executions,
            home.diagnostics()
                .question_stats::<KitQuote>(&pin, None)
                .unwrap()
                .settlement
                .executions,
        ]
    };
    let mut prices = totals.lock().unwrap().clone();
    for (tare, expected, runs) in [
        (1, 20, [0, 0, 0]),
        (2, 22, [1, 1, 1]),
        (0, 20, [1, 1, 1]),
        (1, 20, [1, 0, 0]),
    ] {
        if prices.len() > 1 {
            s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(leaf, Item::TARE, tare))
                .and_then(Acted::executed)
                .unwrap();
        }
        let before = sample();
        assert_eq!(
            home.save::<KitQuote>(&s.pin().unwrap(), root).unwrap(),
            expected
        );
        let after = sample();
        assert_eq!(
            std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]),
            runs
        );
        prices.push(*totals.lock().unwrap().last().unwrap());
    }
    let model =
        include_str!("../../../../../proofs/lean/composition/asked_answers/AskedAnswers.lean");
    assert_eq!(
        crate::suite::lean_vectors::numbers(crate::suite::lean_vectors::definition(
            model, "prices"
        )),
        prices[..4]
    );
}

use super::on_hand::{ByBin, Movement, OnHand, StockRights, Warehouse};
use worth_query_host::Error;

#[derive(worth_query_decl::WorthAction)]
#[worth(action = "cost.post", writes(Warehouse, Movement))]
pub struct Post {}

#[derive(WorthProducer)]
#[worth(producer="cost.stock",evaluation=fresh,question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),reductions(OnHand),output=i64)]
pub struct Stock;
#[derive(WorthProducer)]
#[worth(producer="cost.limited",evaluation=fresh,question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),output=i64)]
pub struct Limited;
#[derive(Clone, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "cost.parcel")]
pub struct Parcel {
    item: EntityRef<Item>,
    owner: EntityRef<Warehouse>,
}
impl worth_query_decl::WorthQuestion for Parcel {}
#[derive(WorthProducer)]
#[worth(producer="cost.shipment",evaluation=fresh,question=Parcel,uses(FreightBand,Stock),output=u64)]
pub struct Shipment;

worth_program! {
    pub struct Shipping;
    name:"kits.shipments", entities:[Item,Warehouse,Movement], relations:[Line],
    actions:[Edit,Post], abilities:[StockRights], folds:[Mass], reductions:[OnHand],
    producers:[Shipment,FreightBand,Stock,Limited],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_preview_job_combines_a_nested_fold_with_the_drafted_reduction() -> Result<(), Error> {
    let home = Home::<Shipping>::builder(RamMedia::new(&RamDisk::new()), config())
        .recipe::<FreightBand>(|c, &id| {
            let Reduced::Complete(Grams(grams)) = c.folded::<Mass>(id)? else {
                return Err(Error::NotFound(id.id()).into());
            };
            Ok(grams / 50)
        })
        .recipe::<Stock>(|c, &id| {
            let Reduced::Complete(total) = c.reduced::<OnHand>(&ByBin::of(id, (7,)))? else {
                return Err(Error::NotFound(id.id()).into());
            };
            Ok(total.total().unwrap().1.try_into().unwrap())
        })
        .recipe::<Limited>(|c, &id| {
            c.reduced::<OnHand>(&ByBin::of(id, (7,)))?;
            Ok(0)
        })
        .recipe::<Shipment>(|c, Parcel { item, owner }| {
            let rate = answered(c.ask::<FreightBand>(item)?);
            let count = answered(c.ask::<Stock>(owner)?);
            Ok(rate * u64::try_from(count).unwrap())
        })
        .open()?
        .0;
    let who = principal(&home, "packer", OWNER);
    let s = home.session(who)?;
    let (item, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Item {
                tare: 100,
                note: 0,
                tags: 0,
            })
        })?
        .executed()?;
    let (owner, _) = s
        .act::<Post, _>(Run::Fresh, who, None, |d| {
            d.insert(Warehouse { reorder: 0 })
        })?
        .executed()?;
    let query = Parcel { item, owner };
    assert_eq!(answered(s.pin()?.ask::<Shipment>(&query)?), 0);
    let quoted = s.preview_act::<Post, _, _>(
        owner.id(),
        None,
        |d| {
            d.insert(Movement {
                warehouse: owner,
                bin: 7,
                posted: 1,
                delta: 3,
                until: None,
                unit_cost_cents: 10,
                adjustment: 0,
            })
        },
        |_, seen| seen.with_job(|job| Ok(answered(job.ask::<Shipment>(&query)?))),
    )?;
    assert_eq!(quoted, 6);
    assert_eq!(answered(s.pin()?.ask::<Shipment>(&query)?), 0);
    let err = s.pin()?.ask::<Limited>(&owner).unwrap_err();
    assert!(
        matches!(
            err,
            Error::OutsideFootprint {
                reading: "cost.limited",
                row: "stock.warehouse",
                reduction: Some("stock.on_hand")
            }
        ),
        "{err:?}"
    );
    assert!(err.to_string().contains("field-only memo"));
    Ok(())
}
