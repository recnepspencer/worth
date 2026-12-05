//! Every protection verdict a reference gives where it is moved or ended,
//! written for the Lean conformance executable (`proofs/lean/semantic_git`,
//! `ReferenceCell`) to `<WORTH_SEMANTIC_GIT_TRACE_DIR>/protection.ndjson`.
use std::fmt::Write as _;

use worth_execution::ExecutionRequest;
use worth_proof::{ReferenceMoveAbilities, ReferenceMoveKind};
use worth_runtime_world::facade::*;

use super::governed::*;

const KINDS: [(ReferenceMoveKind, &str); 6] = [
    (ReferenceMoveKind::Write, "write"),
    (ReferenceMoveKind::Merge, "merge"),
    (ReferenceMoveKind::FastForward, "fast_forward"),
    (ReferenceMoveKind::Retire, "retire"),
    (ReferenceMoveKind::Administer, "administer"),
    (ReferenceMoveKind::Navigate, "navigate"),
];

const ALL: ReferenceMoveAbilities = ReferenceMoveAbilities {
    merge: true,
    bound_review: true,
    administer: true,
    distinct_approver: true,
};

fn abilities(bits: u8) -> ReferenceMoveAbilities {
    ReferenceMoveAbilities {
        merge: bits & 1 != 0,
        bound_review: bits & 2 != 0,
        administer: bits & 4 != 0,
        distinct_approver: bits & 8 != 0,
    }
}

fn verdict<T>(result: &Result<T, BranchProtectionDenial>) -> &'static str {
    use BranchProtectionDenial as Denial;
    match result {
        Ok(_) => "admitted",
        Err(Denial::ImmutableTag) => "immutable_tag",
        Err(Denial::DirectWriteForbidden) => "direct_write_forbidden",
        Err(Denial::DeleteForbidden) => "delete_forbidden",
        Err(Denial::MergeAbilityRequired) => "merge_ability_required",
        Err(Denial::BoundReviewRequired) => "bound_review_required",
        Err(Denial::DistinctApproverRequired) => "distinct_approver_required",
        Err(Denial::AdministerAbilityRequired) => "administer_ability_required",
        Err(Denial::NavigationForbidden) => "navigation_forbidden",
        Err(Denial::PermitMismatch) => "permit_mismatch",
        Err(Denial::StaleProtectionEpoch) => "stale_protection_epoch",
        Err(Denial::StaleAuthority) => "stale_authority",
        Err(Denial::UnrecognizedAuthority) => "unrecognized_authority",
    }
}

#[test]
fn every_protection_verdict_is_judged_at_the_moving_reference() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let mut trace = String::new();
    for bits in (0..64u16).chain([1 << 6, 1 << 7, 1 << 8]) {
        let rules = BranchProtection::from_bits(bits).unwrap();
        let mut line = |kind: &str, abilities: u8, scope: &str, result: &str| {
            writeln!(
                trace,
                r#"{{"rules":{bits},"kind":"{kind}","abilities":{abilities},"scope":"{scope}","result":"{result}"}}"#
            )
            .unwrap();
        };
        let source = world.court.observe(&world.root);
        let created = world.fork(&request, &source, &format!("rules-{bits}"));
        world.protect(&request, &created, rules);
        let branch = world.court.observe(&created);
        let root = world.court.observe(&world.root);
        for (kind, name) in KINDS {
            for held in 0..16u8 {
                let decided = world.decide(&branch, &root, kind, abilities(held));
                line(
                    name,
                    held,
                    "current",
                    verdict(&world.admit(&branch, &decided)),
                );
            }
        }
        // A decision names one reference.
        let decided = world.decide(&branch, &root, ReferenceMoveKind::Merge, ALL);
        line(
            "merge",
            15,
            "other_reference",
            verdict(&world.admit(&root, &decided)),
        );
        // A commit on the authority branch revokes what was decided on it.
        world.publish(&root).unwrap();
        line(
            "merge",
            15,
            "stale_authority",
            verdict(&world.admit(&branch, &decided)),
        );
        // Changing the rules, even to the same ones, voids earlier decisions.
        let root = world.court.observe(&world.root);
        let decided = world.decide(&branch, &root, ReferenceMoveKind::Merge, ALL);
        world.protect(&request, &branch, rules);
        let branch = world.court.observe(&branch);
        line(
            "merge",
            15,
            "stale_epoch",
            verdict(&world.admit(&branch, &decided)),
        );
        // Moves and ends without a decision carry no ability.
        line("write", 0, "none", verdict(&world.publish(&branch)));
        let branch = world.court.observe(&branch);
        let retired = world.retire(&request, &branch);
        line("retire", 0, "none", verdict(&retired));
        if retired.is_err() {
            world.protect(&request, &branch, BranchProtection::protected());
            world
                .retire(&request, &world.court.observe(&branch))
                .unwrap();
        }
    }
    finish(world);
    for word in [
        "admitted",
        "direct_write_forbidden",
        "delete_forbidden",
        "merge_ability_required",
        "bound_review_required",
        "distinct_approver_required",
        "administer_ability_required",
        "navigation_forbidden",
        "permit_mismatch",
        "stale_protection_epoch",
        "stale_authority",
    ] {
        assert!(trace.contains(word), "no verdict was {word}");
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(std::path::Path::new(&dir).join("protection.ndjson"), trace).unwrap();
    }
}
