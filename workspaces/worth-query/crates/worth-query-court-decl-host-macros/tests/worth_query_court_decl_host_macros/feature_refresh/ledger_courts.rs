//! What each call cost, counted by its own ledger.
use worth_query_host::facade::OperationWorkLedger;

use super::family::{PartShape, Parts};
use super::invariant::{Buildable, LARGEST};
use super::schema::{PartSchema, Verb};
use super::{edit, Shop};

/// Invariant runs, computed readings and readings a memo answered.
fn counts(ledger: &OperationWorkLedger<PartSchema>) -> [u64; 3] {
    [
        ledger.invariant_evals::<Buildable>(),
        ledger.reading_computes::<PartShape>(),
        ledger.reading_cache_hits::<PartShape>(),
    ]
}

impl Shop {
    /// One edit of part 1 adopted with its refresh, and what that cost.
    fn counted_refresh(&self, base: u64) -> OperationWorkLedger<PartSchema> {
        let counted = self.session().with_work_ledger();
        let ((), ledger) = counted.record(|session| {
            let gesture = session.workspace().begin_gesture("edit").unwrap();
            let refreshed = gesture
                .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(base)))
                .expect("the edit and its refresh are admitted");
            let preview = refreshed.into_permit().complete();
            self.home.branches().adopt_preview(preview).unwrap();
        });
        ledger
    }
}

#[test]
fn one_commit_evaluates_its_invariant_once() {
    let shop = Shop::open(3, &[], &[]);
    let counted = shop.session().with_work_ledger();
    let (_, ledger) = counted.run(edit(1, Verb::SetBase(2))).unwrap();
    assert_eq!(counts(&ledger), [1, 0, 0]);

    // A ledger counts its own call, not the calls before it.
    let (_, ledger) = counted.run(edit(2, Verb::SetBase(2))).unwrap();
    assert_eq!(counts(&ledger), [1, 0, 0]);

    let (refused, ledger) =
        counted.record(|session| session.run(edit(3, Verb::SetBase(LARGEST + 1))));
    assert!(refused.is_err());
    assert_eq!(counts(&ledger), [1, 0, 0], "a refused call is counted too");
}

#[test]
fn a_warm_reading_is_answered_without_computing() {
    let shop = Shop::open(1, &[], &[]);
    let counted = shop.session().with_work_ledger();
    let (cold, ledger) = counted.read::<PartShape>(&1, &()).unwrap();
    assert_eq!((*cold, counts(&ledger)), (1, [0, 1, 0]));

    let (warm, ledger) = counted.read::<PartShape>(&1, &()).unwrap();
    assert_eq!((*warm, counts(&ledger)), (1, [0, 0, 1]));
}

#[test]
fn unrelated_parts_add_nothing_to_an_edit_its_refresh_or_a_reading() {
    let costs = [10, 20, 40].map(|parts| {
        // 1 <- 2 <- 3, and every other part stands alone.
        let shop = Shop::open(parts, &[(2, 1), (3, 2)], &[]);
        shop.shapes(parts);
        let counted = shop.session().with_work_ledger();
        let (_, edited) = counted.run(edit(4, Verb::SetBase(7))).unwrap();
        let (_, stale) = counted.read::<PartShape>(&4, &()).unwrap();
        let (_, fresh) = counted.read::<PartShape>(&parts, &()).unwrap();
        let refreshed = shop.counted_refresh(5);
        assert_eq!(shop.rebuilt(), [2, 3]);
        [edited, stale, fresh, refreshed].map(|ledger| counts(&ledger))
    });
    let [edited, stale, fresh, refreshed] = costs[0];
    assert_eq!([edited, stale, fresh], [[1, 0, 0], [0, 1, 0], [0, 0, 1]]);
    // Check the authored prefix before discovery, then the complete group once.
    assert_eq!(refreshed[0], 2);
    assert_eq!(costs, [costs[0]; 3]);
}

#[test]
fn a_ledger_changes_nothing_a_commit_reports_or_is_charged() {
    let links = [(2, 1), (3, 2)];
    let (plain, counted) = (Shop::open(3, &links, &[]), Shop::open(3, &links, &[]));
    for (part, verb) in [
        (1, Verb::SetBase(4)),
        (3, Verb::BuildFrom(1)),
        (2, Verb::Rebuild),
        (3, Verb::StopBuildingFrom(2)),
    ] {
        let off = plain.session().run(edit(part, verb)).unwrap();
        let on = counted.session().with_work_ledger();
        let (on, ledger) = on.run(edit(part, verb)).unwrap();
        assert_eq!(counts(&ledger)[0], 1, "the ledger was attached");
        let (off, on) = (off.receipt(), on.receipt());
        assert_eq!(off.canonical_work(), on.canonical_work());
        assert_eq!(off.mutation_work(), on.mutation_work());
        assert_eq!(off.commit_reference(), on.commit_reference());
        let [off, on] = [off, on].map(|receipt| receipt.committed_changes());
        assert!(off.entity_changes().eq(on.entity_changes()));
        assert_eq!(off.lineage_events(), on.lineage_events());
    }
    assert_eq!(plain.shapes(3), counted.shapes(3));

    let refuse = || edit(2, Verb::SetBase(LARGEST + 1));
    let off = plain.session().run(refuse()).unwrap_err();
    let on = counted.session().with_work_ledger();
    let on = on.run(refuse()).err().expect("the rule refuses");
    assert!(off.domain_refusal().is_some(), "the rule refuses");
    assert_eq!(off.domain_refusal(), on.domain_refusal());
}
