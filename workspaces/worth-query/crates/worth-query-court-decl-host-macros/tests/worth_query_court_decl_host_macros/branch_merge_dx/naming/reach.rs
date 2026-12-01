//! Naming reach includes the full component a lineage choice can displace.

use worth_query_host::facade::branches::{BranchDenial, ConflictKind, PreviewOutcome};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::actions::Change;
use super::reconciliation::{at, birth, cut, edit, on_both, part, Session};
use super::*;

fn refuses_displacement(agent: &Session<'_>, target: Branch, source: Branch) {
    let PreviewOutcome::Preview(preview) = agent.branches().preview_merge(target, source).unwrap()
    else {
        panic!("a branch reader receives the whole review");
    };
    let before = at(agent, target);
    let result = agent
        .branches()
        .merge(target, source, preview.review().unwrap());
    assert!(
        matches!(result, Err(BranchDenial::RebacReachInsufficient)),
        "{result:?}; preview {preview:?}"
    );
    assert!(
        preview
            .conflicts()
            .iter()
            .any(|conflict| conflict.kind() == ConflictKind::NamingConflict),
        "{preview:?}"
    );
    assert_eq!(at(agent, target), before);
}

#[test]
fn reach_requires_the_sibling_of_a_displaced_split_successor() {
    on_both("reach-split-sibling", |home, clock| {
        let owner = home.session(authenticated(home, clock));
        let main = owner.branch();
        birth(&owner, main, "parent", "parent");
        edit(&owner, main, "parent", Change::Split(0));
        let first = part(&owner, main, "parent-0").unwrap()[0].name;
        let side = cut(&owner, main, "retiring-successor");
        edit(&owner, side, "parent-0", Change::Delete);
        for number in ["parent-0", "parent-1"] {
            edit(&owner, main, number, Change::Delete);
        }
        birth(&owner, main, "parent", "parent");
        edit(&owner, main, "parent", Change::Split(0));
        assert_eq!(part(&owner, main, "parent-0").unwrap()[0].name, first);

        let reviewer = home.session(authenticated_as(home, clock, "reviewer"));
        refuses_displacement(&reviewer, main, side);
        assert!(part(&owner, main, "parent-1").is_ok());
    });
}

#[test]
fn reach_requires_the_grandchildren_of_a_displaced_split() {
    on_both("reach-chained-splits", |home, clock| {
        let owner = home.session(authenticated(home, clock));
        let main = owner.branch();
        birth(&owner, main, "chain", "chain");
        let side = cut(&owner, main, "amending-root");
        edit(&owner, main, "chain", Change::Split(0));
        edit(&owner, main, "chain-0", Change::Split(2));
        edit(&owner, side, "chain", Change::Amend(42));

        let reviewer = home.session(authenticated_as(home, clock, "reviewer"));
        refuses_displacement(&reviewer, main, side);
        assert!(part(&owner, main, "chain-0-3").is_ok());
    });
}
