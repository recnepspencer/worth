//! The reach, grant, custody and structural gates a merge passes, exhaustively.
use worth_merge::{
    check_aftermath_rewind, check_aftermath_settled, check_effect_rewind,
    check_obligation_participant, check_outbound_dispatch_settled, check_program_epoch,
    check_subject_reach, compute_merge_footprint_delta, detect_grant_mutation,
    preserve_parent_child_ownership, unreached_subjects, CustodyVerdict, FootprintDelta,
    GrantStanding, ProgramEpoch, SubjectReach,
};

/// Every list of flags of at most `longest` entries.
fn every_list(longest: usize) -> Vec<Vec<bool>> {
    let mut lists = Vec::new();
    for len in 0..=longest {
        for bits in 0..1_u32 << len {
            lists.push((0..len).map(|at| bits >> at & 1 == 1).collect());
        }
    }
    lists
}

#[test]
fn a_merge_is_within_reach_only_when_every_subject_is_reached() {
    for reached in every_list(4) {
        let missing: Vec<usize> = (0..reached.len()).filter(|&at| !reached[at]).collect();
        assert_eq!(unreached_subjects(&reached), missing);
        let verdict = check_subject_reach(&reached);
        assert_eq!(verdict == SubjectReach::WithinReach, missing.is_empty());
    }
}

#[test]
fn a_grant_changed_since_planning_makes_the_merge_stale() {
    for kept in every_list(4) {
        let stale = detect_grant_mutation(&kept) == GrantStanding::Stale;
        assert_eq!(stale, kept.contains(&false));
    }
}

#[test]
fn custody_admits_one_program_revision_and_settled_effects_only() {
    let epochs: Vec<ProgramEpoch> = [false, true]
        .into_iter()
        .flat_map(|rostered| (0..3).map(move |rank| ProgramEpoch { rostered, rank }))
        .collect();
    for &target in &epochs {
        for &source in &epochs {
            let same = target.rostered == source.rostered
                && (!target.rostered || target.rank == source.rank);
            let expected = if same {
                CustodyVerdict::Admitted
            } else {
                CustodyVerdict::ProgramVersionMismatch
            };
            assert_eq!(check_program_epoch(target, source), expected);
        }
    }
    assert_eq!(
        check_outbound_dispatch_settled(false),
        CustodyVerdict::Admitted
    );
    assert_eq!(
        check_outbound_dispatch_settled(true),
        CustodyVerdict::ExternalDispatchUnsettled
    );
    for first in [false, true] {
        for second in [false, true] {
            let rewind = check_effect_rewind(first, second);
            assert_eq!(rewind == CustodyVerdict::Admitted, !(first && second));
            let obligations = check_obligation_participant(first, second);
            assert_eq!(obligations == CustodyVerdict::Admitted, !first && !second);
            let aftermath = check_aftermath_settled(first, second);
            assert_eq!(aftermath == CustodyVerdict::Admitted, !first && !second);
            let aftermath_rewind = check_aftermath_rewind(first, second);
            assert_eq!(
                aftermath_rewind == CustodyVerdict::Admitted,
                !(first && second)
            );
        }
    }
}

#[test]
fn a_child_survives_a_merge_only_with_its_parent() {
    for child in [false, true] {
        for parent in [false, true] {
            assert_eq!(
                preserve_parent_child_ownership(child, parent),
                child && parent
            );
        }
    }
}

#[test]
fn a_footprint_delta_follows_the_target_parent_cell() {
    for before in [false, true] {
        for after in [false, true] {
            for equal in [false, true] {
                let expected = match (before, after) {
                    (false, false) => FootprintDelta::Unchanged,
                    (false, true) => FootprintDelta::Inserted,
                    (true, false) => FootprintDelta::Removed,
                    (true, true) if equal => FootprintDelta::Unchanged,
                    (true, true) => FootprintDelta::Replaced,
                };
                assert_eq!(
                    compute_merge_footprint_delta(before, after, equal),
                    expected
                );
            }
        }
    }
}
