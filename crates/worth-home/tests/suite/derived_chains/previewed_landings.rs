//! Whoever lands a merge is told what settling it took. Another reader's
//! preview of the same merge must not show in that, and saves nothing.
use super::super::fixture::unbounded_work;
use super::*;
use std::sync::Mutex;
use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, MergeOptions, RefTransaction};
use worth_id::BranchId;
use worth_relational::{DerivedReport, DurabilityPolicy, Reader, Resolutions};

const LANDER: EntityId = super::super::fixture::principal(1);
const OTHER: EntityId = super::super::fixture::principal(2);

/// Who previews the merge, in order, before `LANDER` lands it.
type Previewers<'a> = &'a [EntityId];

/// What the lander can tell: the receipt's report, the totals on main, and
/// the links worked out while landing.
type Told = (DerivedReport, Vec<i64>, Vec<EntityId>);

pub(super) fn review(asked: RefTransaction<'_>, work: BranchId, by: Reader) {
    let (landing, _) = asked
        .review_merge(
            work,
            &Resolutions::new(),
            by.principal(),
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    assert!(landing.preview.conflicts.is_empty());
}

/// A chain of `links` on main, and a branch that has changed its first link
/// while main moved on elsewhere.
pub(super) fn changed_chain(home: &Home, links: usize) -> (Vec<EntityId>, BranchId) {
    let edited = chain(home, links);
    let work = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(work, |tx| tx.put(edited[0], VALUE, int(5)))
        .unwrap();
    chain(home, 1);
    (edited, work)
}

/// Lets `who` read the chains and merge between `branches`.
pub(super) fn may_merge(home: &Home, who: EntityId, branches: &[BranchId]) {
    let rights = [Ability::Read, Ability::Write];
    super::super::fixture::admit(home, who, SCOPE, &rights);
    home.act(MAIN, |tx| {
        for &branch in branches {
            let slot = 1000 + 8 * who.slot() + branch.get();
            let id = EntityId::new(TableId::new(94), slot, 0);
            let target = GrantTarget::Branch(branch);
            tx.grant(&Grant::allow(id, who, Rights::BRANCH_LIFECYCLE, target))?;
        }
        Ok(())
    })
    .unwrap();
}

/// Lands a merge that changes a chain of `links`, composed with other edits
/// or not.
fn landed(links: usize, previewers: Previewers<'_>, composed: bool) -> Told {
    let ran = Arc::new(Mutex::new(Vec::new()));
    let note = ran.clone();
    let home = chain_home_on(&RamDisk::new(), move |link| note.lock().unwrap().push(link));
    let (edited, work) = changed_chain(&home, links);
    for who in [LANDER, OTHER] {
        may_merge(&home, who, &[MAIN, work]);
    }
    for &who in previewers {
        review(home.ref_transaction(MAIN, who.into()), work, who.into());
    }
    ran.lock().unwrap().clear();
    let options = MergeOptions {
        actor: Some(LANDER),
        ..MergeOptions::default()
    };
    let receipt = if composed {
        let asked = home.ref_transaction(MAIN, LANDER.into());
        asked.merge(work, &options, None)
    } else {
        home.merge_branch(MAIN, work, &options, None)
    };
    let report = receipt.unwrap().derived();
    let ran = std::mem::take(&mut *ran.lock().unwrap());
    let totals = edited.iter().map(|&link| total(&home, link)).collect();
    (report, totals, ran)
}

#[test]
fn a_landing_is_told_the_same_whoever_else_previewed_the_merge() {
    for links in [2, 9] {
        for composed in [false, true] {
            let alone = landed(links, &[], composed);
            assert_eq!(alone.2.len(), links);
            assert_eq!(alone.1.last(), Some(&(links as i64 + 4)));
            assert_eq!(landed(links, &[OTHER], composed), alone);

            // Its own preview saves the work, before another's or after.
            let own = landed(links, &[LANDER], composed);
            assert_eq!((&own.1, &own.2), (&alone.1, &vec![]));
            for previewers in [[LANDER, OTHER], [OTHER, LANDER]] {
                assert_eq!(landed(links, &previewers, composed), own);
            }
        }
    }
}
