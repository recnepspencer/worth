//! A rule that hides its own refused charge decides nothing: the request
//! ends with the stop, whether the rule then passes or names a violation. A
//! charge that fits, and one that only asks, leave the rule's answer alone.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::Violation;
use worth_query_host::{BranchId, Conflict, Error, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::{
    config, foreign, heavy, item, lot, put, Item, Kinds, Load, Lots, FOREIGN, KIND_A, OWNER,
};
use crate::suite::fixture::{budget, principal};

/// Far more than a preview of these few rows spends, and far less than
/// [`EXCESS`].
const CEILING: u64 = 1 << 20;
const EXCESS: u64 = 1 << 40;

/// What the rules under test charge, and what they answer afterwards.
#[derive(Clone, Default)]
struct Script {
    units: Arc<AtomicU64>,
    violates: Arc<AtomicBool>,
}

impl Script {
    fn set(&self, units: u64, violates: bool) {
        self.units.store(units, Ordering::SeqCst);
        self.violates.store(violates, Ordering::SeqCst);
    }

    /// Drops whatever `charge` refused, and answers as told.
    fn decide(
        &self,
        violation: Violation,
        charge: impl FnOnce(u64) -> Result<(), Violation>,
    ) -> Result<(), Violation> {
        drop(charge(self.units.load(Ordering::SeqCst)));
        match self.violates.load(Ordering::SeqCst) {
            true => Err(violation),
            false => Ok(()),
        }
    }
}

/// A home whose previews spend at most [`CEILING`], with a feature branch
/// that diverged from the session's.
struct World {
    _home: Home<Lots>,
    session: Session<Lots>,
    feature: BranchId,
    /// The changed-row rule, which reads net edits.
    kinds: Script,
    /// The invariant over one lot's items, which declares no lookups.
    load: Script,
}

fn world() -> World {
    let (kinds, load) = (Script::default(), Script::default());
    let (by_kind, by_load) = (kinds.clone(), load.clone());
    let config = config().execution(worth_query_open::ExecutionProfile {
        merge_reviews: budget(CEILING, 1 << 30),
        managed_jobs: budget(1, 1),
        ..Default::default()
    });
    let (home, _) =
        worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&RamDisk::new()), config)
            .bind_changes::<Kinds>(move |changes| {
                by_kind.decide(Violation::new(FOREIGN), |units| changes.charge(units))
            })
            .bind_invariant::<Load>(move |_, rows| {
                let over = Violation::new("lot over its load").witness(Item::WEIGHT);
                by_load.decide(over, |units| rows.charge(units))
            })
            .open()
            .unwrap();
    let session = home.session(principal(&home, "stocker", OWNER)).unwrap();
    let lot = lot(&session);
    let feature = session.branches().create("feature").unwrap();
    session.branches().switch(feature).unwrap();
    put(&session, lot, item(1, KIND_A, 1)).unwrap();
    session.branches().switch(MAIN).unwrap();
    put(&session, lot, item(2, KIND_A, 1)).unwrap();
    World {
        _home: home,
        session,
        feature,
        kinds,
        load,
    }
}

impl World {
    fn preview(&self) -> Result<Vec<Conflict>, Error> {
        let review = self
            .session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(self.feature))?;
        Ok(review.conflicts().to_vec())
    }

    fn merge(&self) -> Result<(), Error> {
        let branches = self.session.branches();
        branches.merge_branch(self.feature, None, None).map(drop)
    }
}

#[test]
fn a_rule_that_hides_its_overcharge_ends_the_preview_with_the_stop() {
    let world = world();
    let head = world.session.pin().unwrap().commit();
    for script in [&world.kinds, &world.load] {
        for violates in [false, true] {
            script.set(EXCESS, violates);
            let refused = world.preview().unwrap_err();
            assert!(
                refused.to_string().contains(&CEILING.to_string()),
                "violates: {violates}, {refused:?}"
            );
            assert_eq!(
                refused.interruption(),
                Some(worth_query_host::Interruption::BudgetExceeded)
            );
        }
        script.set(0, false);
    }
    assert_eq!(world.session.pin().unwrap().commit(), head);
    // Nothing of a stopped decision stands in the way of the next one.
    assert_eq!(world.preview().unwrap(), []);
    world.merge().unwrap();
}

#[test]
fn a_charge_within_the_budget_leaves_the_rules_answer_standing() {
    let world = world();
    for units in [0, 16] {
        world.kinds.set(units, true);
        foreign(world.preview());
        foreign(world.merge());
        world.kinds.set(units, false);
        world.load.set(units, true);
        heavy(world.preview());
        heavy(world.merge());
        world.load.set(units, false);
        assert_eq!(world.preview().unwrap(), []);
    }
    world.merge().unwrap();
}
