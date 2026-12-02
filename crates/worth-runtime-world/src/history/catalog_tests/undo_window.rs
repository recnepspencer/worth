//! A contract's undo window keeps the commits just below a tip, for personal
//! undo and redo, retires what falls behind it as the tip advances, and
//! retires the history behind it as before.
use super::super::CompositeHistoryCatalog;
use super::fixtures::{history_contract, linear_history};

#[test]
fn the_undo_window_keeps_the_commits_just_below_a_tip_and_slides_with_it() {
    let (fixture, commits) = linear_history(7);
    let catalog = CompositeHistoryCatalog::new(
        commits[0].identity().owner_identity(),
        history_contract(7, u64::MAX).with_undo_window(2),
    );
    let kept = |catalog: &CompositeHistoryCatalog| -> Vec<bool> {
        commits
            .iter()
            .map(|commit| catalog.lookup(commit.identity()).is_some())
            .collect()
    };
    for commit in &commits[..6] {
        catalog
            .append(commit.clone(), fixture.history_pins(commit))
            .unwrap();
    }
    let tip = catalog.protect_explicit_commit(&commits[5]).unwrap();
    drop(catalog.retire_changed_history(true));
    assert_eq!(
        kept(&catalog),
        [false, false, false, true, true, true, false],
        "two steps back from the tip stay; what is behind them retires"
    );

    catalog
        .append(commits[6].clone(), fixture.history_pins(&commits[6]))
        .unwrap();
    let _advanced = catalog.protect_explicit_commit(&commits[6]).unwrap();
    drop(tip);
    drop(catalog.retire_changed_history(true));
    assert_eq!(
        kept(&catalog),
        [false, false, false, false, true, true, true],
        "the commit that left the window retires as the tip advances"
    );
}
