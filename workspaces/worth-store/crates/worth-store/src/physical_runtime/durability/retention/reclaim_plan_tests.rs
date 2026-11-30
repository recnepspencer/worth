//! The planner's per-artifact windows and denial mapping (`M5`, `M8`).
use super::*;
use worth_store_physical_format::{ExtentArenaId, ExtentArenaRange};

fn segment(source_root: u64) -> DisplacedArtifact {
    DisplacedArtifact {
        source_root,
        artifact: RetiredArtifact::Segment {
            segment: 4,
            generation: 2,
        },
        bytes: 64,
    }
}

fn extent(source_root: u64) -> DisplacedArtifact {
    DisplacedArtifact {
        source_root,
        artifact: RetiredArtifact::Extent {
            extent: 1,
            generation: 3,
            range: ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, 4096).unwrap(),
        },
        bytes: 4096,
    }
}

fn arena(source_root: u64) -> DisplacedArtifact {
    DisplacedArtifact {
        source_root,
        artifact: RetiredArtifact::Arena {
            arena: 1,
            generation: 3,
        },
        bytes: 8192,
    }
}

fn plan(
    displaced: &DisplacedArtifact,
    reach: &ProtectedReachSet,
) -> Option<PhysicalRetirementDenial> {
    plan_reclaim(&ReclaimCandidate::of(displaced, BORN), reach, true, false)
}

/// The birth root every artifact in these tests was created at.
const BORN: u64 = 5;

#[test]
fn a_segment_is_reached_by_the_roots_that_named_it_or_its_inline_tail() {
    let candidate = ReclaimCandidate::of(&segment(7), BORN);
    assert_eq!(
        candidate.window(),
        ReachWindow::Roots {
            first: BORN,
            last: 7,
            inline_tail: Some((4, 2))
        }
    );
    for protected in [BORN - 1, 8] {
        let mut reach = ProtectedReachSet::default();
        reach.protect_root(protected);
        reach.protect_inline_tail(4, 3);
        reach.protect_inline_tail(5, 2);
        assert_eq!(
            plan(&segment(7), &reach),
            None,
            "a root outside the naming run: {protected}"
        );
    }
    for protected in [BORN, 6, 7] {
        let mut reach = ProtectedReachSet::default();
        reach.protect_root(protected);
        assert_eq!(
            plan(&segment(7), &reach),
            Some(PhysicalRetirementDenial::Protected),
            "a root of the naming run: {protected}"
        );
    }
    let mut reach = ProtectedReachSet::default();
    reach.protect_inline_tail(4, 2);
    assert_eq!(
        plan(&segment(7), &reach),
        Some(PhysicalRetirementDenial::Protected)
    );
}

#[test]
fn extents_and_arenas_are_reached_by_the_roots_from_their_birth_to_their_last_reader() {
    assert_eq!(
        ReclaimCandidate::of(&extent(9), BORN).window(),
        ReachWindow::Roots {
            first: BORN,
            last: 9,
            inline_tail: None
        }
    );
    assert_eq!(
        ReclaimCandidate::of(&arena(9), BORN).window(),
        ReachWindow::Roots {
            first: BORN,
            last: 8,
            inline_tail: None
        }
    );
    let held = |generation| {
        let mut reach = ProtectedReachSet::default();
        reach.protect_root(generation);
        reach
    };
    assert_eq!(
        plan(&extent(9), &held(9)),
        Some(PhysicalRetirementDenial::Protected)
    );
    assert_eq!(
        plan(&extent(9), &held(BORN)),
        Some(PhysicalRetirementDenial::Protected)
    );
    assert_eq!(plan(&extent(9), &held(BORN - 1)), None, "older than its birth");
    assert_eq!(plan(&extent(9), &held(10)), None);
    assert_eq!(plan(&arena(9), &held(9)), None);
    assert_eq!(
        plan(&arena(9), &held(8)),
        Some(PhysicalRetirementDenial::Protected)
    );
    let mut unrestored = ProtectedReachSet::default();
    unrestored.protect_all_roots();
    for displaced in [segment(3), extent(3), arena(3)] {
        assert_eq!(
            plan(&displaced, &unrestored),
            Some(PhysicalRetirementDenial::Protected)
        );
    }
}

#[test]
fn an_unknown_birth_protects_every_root_at_or_below_the_last_reader() {
    assert_eq!(
        ReclaimCandidate::of(&extent(9), 0).window(),
        ReachWindow::RootsAtOrBelow(9)
    );
    assert_eq!(
        ReclaimCandidate::of(&arena(9), 0).window(),
        ReachWindow::RootsAtOrBelow(8)
    );
    let mut reach = ProtectedReachSet::default();
    reach.protect_root(1);
    let candidate = ReclaimCandidate::of(&segment(7), 0);
    assert_eq!(
        plan_reclaim(&candidate, &reach, true, false),
        Some(PhysicalRetirementDenial::Protected)
    );
}

#[test]
fn coverage_and_obligations_refuse_in_the_existing_denial_order() {
    let candidate = ReclaimCandidate::of(&extent(4), BORN);
    let empty = ProtectedReachSet::default();
    assert_eq!(
        plan_reclaim(&candidate, &empty, false, true),
        Some(PhysicalRetirementDenial::Retained)
    );
    assert_eq!(
        plan_reclaim(&candidate, &empty, true, true),
        Some(PhysicalRetirementDenial::Unresolved)
    );
    let mut reach = ProtectedReachSet::default();
    reach.protect_root(4);
    assert_eq!(
        plan_reclaim(&candidate, &reach, false, true),
        Some(PhysicalRetirementDenial::Protected)
    );
}

#[test]
fn prune_waits_for_a_checkpoint_past_the_source_root() {
    assert!(!checkpoint_covers(&segment(5), 5));
    assert!(checkpoint_covers(&segment(5), 6));
    assert!(!checkpoint_covers(&extent(5), 5));
    assert!(checkpoint_covers(&arena(5), 5));
    assert!(!checkpoint_covers(&arena(5), 4));
}
