//! Deleting an owner deletes its whole owned closure, or nothing.
use std::num::NonZeroUsize;

use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_host::facade::application_contribution::WorthQueryManagedComputationResourceDenial as Resource;
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationCommitDenialKind as CommitKind,
    WorthQueryApplicationUncommitted as Uncommitted,
    WorthQueryOwnedRelationRefusal as Refusal,
};
use worth_query_host::facade::WorthQuerySessionRunDenial as Run;

use super::handler::{observed, Observed};
use super::program::{owner, RunDenial};
use super::schema::{EditSketch, Verb};
use super::Desk;

const KEYS: [&str; 3] = ["p1", "p2", "p3"];
const GENEROUS: u64 = 4_000_000;
const PROBES: u64 = 32;

fn keys() -> Vec<String> {
    KEYS.map(str::to_owned).to_vec()
}

/// One sketch of three elements, each owning one mark that pins it.
fn marked_sketch() -> Desk {
    let desk = Desk::new();
    let add = Verb::Add {
        keys: keys(),
        marked: true,
    };
    desk.edit(1, add).unwrap();
    desk
}

/// Live elements and marks, owned or orphaned, seen from the other sketch.
fn census(desk: &Desk) -> (usize, usize) {
    desk.edit(2, Verb::Census { keys: keys() }).unwrap();
    let Observed {
        elements, marks, ..
    } = observed();
    (elements, marks)
}

fn assert_intact(desk: &Desk) {
    assert_eq!(census(desk), (3, 3));
    assert_eq!(desk.lists(1), KEYS);
}

#[test]
fn deleting_an_unreferenced_owner_leaves_no_orphan() {
    let desk = marked_sketch();
    desk.add(2, &["kept"]).unwrap();
    assert_eq!(census(&desk), (3, 3));

    desk.edit(1, Verb::DeleteSketch).unwrap();

    assert_eq!(census(&desk), (0, 0));
    assert_eq!(desk.lists(2), ["kept"]);
    // The owner is gone with its children.
    desk.edit(1, Verb::List).unwrap_err();
}

#[test]
fn a_restricting_relation_from_outside_refuses_the_whole_cascade() {
    let desk = marked_sketch();
    let key = "p2".to_owned();
    desk.edit(1, Verb::Use { key }).unwrap();

    let denial = desk.edit(1, Verb::DeleteSketch).unwrap_err();
    assert!(
        matches!(
            denial.owned_relation(),
            Some(Refusal::DeletionRestricted { .. })
        ),
        "{denial:?}"
    );
    assert_intact(&desk);
}

fn delete_under(desk: &Desk, ceiling: u64) -> Result<(), RunDenial> {
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(ceiling)),
    );
    desk.home
        .session(owner(&desk.home, &desk.clock))
        .with_policy(policy)
        .run(EditSketch {
            sketch: 1,
            verb: Verb::DeleteSketch,
        })
        .map(drop)
}

#[test]
fn a_ceiling_anywhere_below_the_cascade_refuses_without_a_partial_delete() {
    let desk = marked_sketch();
    let (mut refused, mut admitted) = (0, GENEROUS);
    // Find the cost on throwaway sketches; a refusal leaves its own intact.
    while admitted - refused > 64 {
        let ceiling = refused + (admitted - refused) / 2;
        let scratch = marked_sketch();
        if delete_under(&scratch, ceiling).is_ok() {
            assert_eq!(census(&scratch), (0, 0), "ceiling {ceiling}");
            admitted = ceiling;
        } else {
            refused = ceiling;
        }
    }
    // Stop the same deletion at every stage it reaches, request to commit.
    let mut exhausted = 0;
    for step in 1..=PROBES {
        let denial = delete_under(&desk, refused * step / (PROBES + 1)).unwrap_err();
        assert!(denial.owned_relation().is_none(), "{denial:?}");
        if let Run::Uncommitted(uncommitted) = &denial
            && let Uncommitted::Denied(denial) = uncommitted.as_ref()
            && let CommitKind::ExecutionResource {
                denial: Resource::WorkExhausted,
                ..
            } = denial.kind()
        {
            exhausted += 1;
        }
        assert_intact(&desk);
    }
    assert!(exhausted > 0, "some ceiling stops the commit itself");
    delete_under(&desk, GENEROUS).unwrap();
    assert_eq!(census(&desk), (0, 0));
}
