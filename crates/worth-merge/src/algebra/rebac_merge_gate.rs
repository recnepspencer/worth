//! What a principal's relationship-based reach admits of a merge: which touched
//! records it may be shown and whether it may land them, and whether an
//! approval's grant still stands.
//!
//! Every answer is a function of facts the caller read for the records a merge
//! touched. Nothing here reads, so a record the caller cannot reach changes an
//! answer only through the one fact it contributes.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Whether every record a merge touches lies within a principal's reach.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SubjectReach {
        WithinReach,
        /// Some touched record lies outside it, or is of a kind no reach covers.
        Insufficient,
    }

    /// Whether the grant an approval was authorized by stands on the other side.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum GrantStanding {
        Standing,
        /// The other side revoked or changed it since some base.
        Stale,
    }
}

merge_loop_fn! {
    /// Admit a merge to a principal by its reach: every touched record is reached.
    /// A record of a kind no reach covers is passed as unreached.
    ///
    /// Complexity: O(touched records).
    pub fn check_subject_reach(reached: &Vec<bool>) -> (verdict: SubjectReach);
    ensures {
        verdict == SubjectReach::WithinReach <==>
            forall|i: int| 0 <= i < reached@.len() ==> #[trigger] reached@[i],
    }
    init { let mut index: usize = 0; }
    while (index < reached.len() && reached.get(index) == Some(&true))
    invariant {
        index <= reached@.len(),
        forall|i: int| 0 <= i < index ==> #[trigger] reached@[i],
    }
    decreases { reached@.len() - index }
    step { index += 1; }
    after {
        if index < reached.len() {
            verified! { assert(!reached@[index as int]); }
            SubjectReach::Insufficient
        } else {
            SubjectReach::WithinReach
        }
    }
}

merge_loop_fn! {
    /// The positions of every unreached record, in order. A diff or preview shown
    /// within reach reads none of them.
    ///
    /// Complexity: O(touched records).
    pub fn unreached_subjects(reached: &Vec<bool>) -> (unreached: Vec<usize>);
    ensures {
        forall|j: int| #![trigger unreached@[j]] 0 <= j < unreached@.len() ==>
            unreached@[j] < reached@.len() && !reached@[unreached@[j] as int],
        forall|i: int| 0 <= i < reached@.len() && !(#[trigger] reached@[i]) ==>
            unreached@.contains(i as usize),
        forall|j: int, k: int| 0 <= j < k < unreached@.len() ==>
            unreached@[j] < unreached@[k],
    }
    init { let mut index: usize = 0; let mut unreached: Vec<usize> = Vec::new(); }
    while (index < reached.len())
    invariant {
        index <= reached@.len(),
        forall|j: int| #![trigger unreached@[j]] 0 <= j < unreached@.len() ==>
            unreached@[j] < index && !reached@[unreached@[j] as int],
        forall|i: int| 0 <= i < index && !(#[trigger] reached@[i]) ==>
            unreached@.contains(i as usize),
        forall|j: int, k: int| 0 <= j < k < unreached@.len() ==>
            unreached@[j] < unreached@[k],
    }
    decreases { reached@.len() - index }
    step {
        if reached.get(index) == Some(&false) {
            verified! {
                assert forall|i: int| 0 <= i < index && !(#[trigger] reached@[i]) implies
                    unreached@.push(index).contains(i as usize) by {
                    let j = choose|j: int| 0 <= j < unreached@.len() && unreached@[j] == i as usize;
                    assert(unreached@.push(index)[j] == i as usize);
                }
                assert(unreached@.push(index)[unreached@.len() as int] == index);
            }
            unreached.push(index);
        }
        index += 1;
    }
    after { unreached }
}

merge_loop_fn! {
    /// Whether an approval's grant fell: the other side holds it otherwise than
    /// some base did, revoked or changed.
    ///
    /// Complexity: O(bases).
    pub fn detect_grant_mutation(unchanged_since: &Vec<bool>) -> (standing: GrantStanding);
    ensures {
        standing == GrantStanding::Stale <==>
            exists|i: int| 0 <= i < unchanged_since@.len() && !(#[trigger] unchanged_since@[i]),
    }
    init { let mut index: usize = 0; }
    while (index < unchanged_since.len() && unchanged_since.get(index) == Some(&true))
    invariant {
        index <= unchanged_since@.len(),
        forall|i: int| 0 <= i < index ==> #[trigger] unchanged_since@[i],
    }
    decreases { unchanged_since@.len() - index }
    step { index += 1; }
    after {
        if index < unchanged_since.len() {
            verified! { assert(!unchanged_since@[index as int]); }
            GrantStanding::Stale
        } else {
            GrantStanding::Standing
        }
    }
}

merge_fn! {
    /// Refuse a commit transfer carrying a change to an emergency elevation.
    pub fn reject_emergency_elevation(carries_elevation: bool) -> (refused: bool);
    ensures { refused <==> carries_elevation, }
    body { carries_elevation }
}

merge_fn! {
    /// A shared review kind carries elevation only for its installed review type.
    pub fn carries_emergency_elevation(
        elevation_kind: bool,
        review_kind: bool,
        matches_review_type: bool,
    ) -> (carries: bool);
    ensures { carries <==> elevation_kind || (review_kind && matches_review_type), }
    body { elevation_kind || (review_kind && matches_review_type) }
}
