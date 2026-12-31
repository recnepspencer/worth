//! Pricing a kit from a disclosed fold, then asking through two cost levels.
use super::kits::{Edit, Grams, Item, KitOp, Line, Mass};
use crate::suite::fixture::{config, principal, OWNER};
use crate::suite::one_job::{answered, SaveOnce};
use worth_query_decl::lowering::Reduced;
use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::SnapshotRead;
use worth_query_host::{Acted, Run};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="cost.freight", question=EntityRef<Item>, output=u64, folds(Mass))]
pub struct FreightBand;
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="cost.landed", question=EntityRef<Item>, output=u64, uses(FreightBand))]
pub struct LandedCost;
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="cost.quote", question=EntityRef<Item>, output=u64, uses(LandedCost))]
pub struct KitQuote;

worth_program! {
    pub struct Costing;
    name:"kits.costing",


    declare: [Item, Edit, Mass, KitQuote, LandedCost, FreightBand, Line],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_folded_question_matches_the_cold_diamond() {
    let disk = RamDisk::new();
    let totals = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let open = || {
        let record = totals.clone();
        worth_query_open::HomeBuilder::<Costing>::new(RamMedia::new(&disk), config())
            .bind_recipe::<KitQuote>(|c, id| Ok(answered(c.ask::<LandedCost>(id)?) * 2))
            .bind_recipe::<LandedCost>(|c, id| Ok(answered(c.ask::<FreightBand>(id)?) + 10))
            .bind_recipe::<FreightBand>(move |c, &id| {
                let Reduced::Complete(Grams(grams)) = c.fold::<Mass>(id)? else {
                    return Err(worth_query_host::Error::not_found_entity(id.id()).into());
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
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops([
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 1, tags: 0 },
            KitOp::RelateByIdx {
                from_idx: 0,
                to_idx: 1,
                quantity: 2,
            },
            KitOp::RelateByIdx {
                from_idx: 0,
                to_idx: 2,
                quantity: 3,
            },
            KitOp::RelateByIdx {
                from_idx: 1,
                to_idx: 3,
                quantity: 5,
            },
            KitOp::RelateByIdx {
                from_idx: 2,
                to_idx: 3,
                quantity: 7,
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
    let (root, leaf) = (seeded.items[0], seeded.items[3]);
    assert_eq!(home.save::<KitQuote>(&s.pin().unwrap(), root).unwrap(), 20);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    let sample = || {
        let pin = s.pin().unwrap();
        [
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<FreightBand>(&pin, None)
                .unwrap()
                .settlement
                .executions,
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<LandedCost>(&pin, None)
                .unwrap()
                .settlement
                .executions,
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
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
            s.act(Run::fresh(Edit::ops([KitOp::SetItemTare {
                item: leaf,
                tare,
            }])))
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
use worth_query_decl::WorthRecipe;
use worth_query_host::Error;

#[worth_query_host::action(name = "cost.post", writes(Warehouse, Movement))]
pub fn post(
    d: &mut worth_query_host::Draft<'_, Shipping, Post>,
    movement_warehouse: Option<EntityRef<Warehouse>>,
) -> Result<Option<EntityRef<Warehouse>>, Error> {
    if let Some(warehouse) = movement_warehouse {
        d.insert(Movement {
            warehouse,
            bin: 7,
            posted: 1,
            delta: 3,
            until: None,
            unit_cost_cents: 10,
            adjustment: 0,
        })?;
        Ok(None)
    } else {
        Ok(Some(d.insert(Warehouse { reorder: 0 })?))
    }
}

#[derive(WorthRecipe)]
#[worth(name ="cost.stock", question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),reductions(OnHand),output=i64)]
pub struct Stock;
#[derive(WorthRecipe)]
#[worth(name ="cost.limited", question=EntityRef<Warehouse>,reads(Warehouse::REORDER),memo(Warehouse::REORDER),output=i64)]
pub struct Limited;
#[derive(Clone, worth_query_decl::WorthBinaryValue)]
#[worth(name = "cost.parcel")]
pub struct Parcel {
    item: EntityRef<Item>,
    owner: EntityRef<Warehouse>,
}
impl worth_query_decl::lowering::WorthQuestion for Parcel {}
#[derive(WorthRecipe)]
#[worth(name ="cost.shipment", question=Parcel,uses(FreightBand,Stock),output=u64)]
pub struct Shipment;

worth_program! {
    pub struct Shipping;
    name:"kits.shipments",


    declare: [Item,Warehouse,Movement, StockRights, Edit,Post, OnHand, Mass, Shipment,FreightBand,Stock,Limited, Line],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_preview_job_combines_a_nested_fold_with_the_drafted_reduction() -> Result<(), Error> {
    let home =
        worth_query_open::HomeBuilder::<Shipping>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_recipe::<FreightBand>(|c, &id| {
                let Reduced::Complete(Grams(grams)) = c.fold::<Mass>(id)? else {
                    return Err(worth_query_host::Error::not_found_entity(id.id()).into());
                };
                Ok(grams / 50)
            })
            .bind_recipe::<Stock>(|c, &id| {
                let Reduced::Complete(total) = c.reduction::<OnHand>(
                    &worth_query_decl::lowering::GroupRef::<ByBin>::new(id, (7,)),
                )?
                else {
                    return Err(worth_query_host::Error::not_found_entity(id.id()).into());
                };
                Ok(total.total().unwrap().1.try_into().unwrap())
            })
            .bind_recipe::<Limited>(|c, &id| {
                c.reduction::<OnHand>(&worth_query_decl::lowering::GroupRef::<ByBin>::new(
                    id,
                    (7,),
                ))?;
                Ok(0)
            })
            .bind_recipe::<Shipment>(|c, Parcel { item, owner }| {
                let rate = answered(c.ask::<FreightBand>(item)?);
                let count = answered(c.ask::<Stock>(owner)?);
                Ok(rate * u64::try_from(count).unwrap())
            })
            .open()?
            .0;
    let who = principal(&home, "packer", OWNER);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Edit::ops([KitOp::InsertItem {
            tare: 100,
            tags: 0,
        }])))?
        .executed()?;
    let item = seeded.items[0];
    let (owner, _) = s
        .act(Run::fresh(Post {
            movement_warehouse: None,
        }))?
        .executed()?;
    let owner = owner.unwrap();
    let query = Parcel { item, owner };
    assert_eq!(
        answered(s.pin()?.with_job(|job| job.ask::<Shipment>(&query))?),
        0
    );
    let quoted = s.preview(
        worth_query_host::Run::fresh(Post {
            movement_warehouse: Some(owner),
        }),
        |_, seen| {
            worth_query_ops::ManagedComputeJob::on_preview(seen, |job| {
                Ok(answered(job.ask::<Shipment>(&query)?))
            })
        },
    )?;
    assert_eq!(quoted, 6);
    assert_eq!(
        answered(s.pin()?.with_job(|job| job.ask::<Shipment>(&query))?),
        0
    );
    let err = s
        .pin()?
        .with_job(|job| job.ask::<Limited>(&owner))
        .unwrap_err();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&err),
            worth_query_runtime::ErrorInner::OutsideFootprint {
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
