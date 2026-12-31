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
                let Reduced::Complete(Grams(grams)) = c.fold::<Mass>(id)? else {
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
        .act(Run::fresh(who, Edit {}), |d, _| {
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
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.set(leaf, Item::TARE, tare)
            })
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
