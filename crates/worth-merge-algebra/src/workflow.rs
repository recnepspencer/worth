//! What a merge does with one workflow instance, which is decided whole: its
//! history is never put together from both sides.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// How one instance stands on both sides of a merge, against every base.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WorkflowSides {
        /// The target's history differs from some base's.
        pub target_changed: bool,
        /// The source's history differs from some base's.
        pub source_changed: bool,
        /// Both sides hold one history.
        pub converged: bool,
        /// The merged records could not hold the instance: its subject is gone, or
        /// another live instance has its place.
        pub displaced: bool,
        /// Some evidence the instance rests on does not stand after the merge.
        pub stale: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WorkflowVerdict {
        /// The target's instance stays as it is.
        Keep,
        /// The source's instance becomes the target's.
        Carry,
        Diverged,
        EvidenceStale,
    }

    /// One fact some evidence read, against one base. Evidence stands where the fact
    /// is at the revision it was read at. A fact changed where what it holds did:
    /// a merge writes what its source holds at a revision of its own.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EvidenceSides {
        /// The evidence stands on the side that holds it.
        pub holder_stands: bool,
        /// The other side holds the fact at the very revision the evidence read.
        pub other_stands: bool,
        /// The other side holds something else than the base.
        pub other_changed: bool,
        /// The side changed what the merge writes the fact with: the fact itself, or
        /// of a presence the whole aspect.
        pub holder_rewrites: bool,
        pub other_rewrites: bool,
        /// The merge may put the fact together from both sides, as it does a presence.
        pub joined: bool,
        /// The merge brings the evidence to the target.
        pub carried: bool,
        /// An approval rests on the evidence, and its operation has yet to run.
        pub approved: bool,
    }
}

merge_fn! {
    /// Whether evidence does not stand after the merge.
    ///
    /// Evidence that stands where it was collected falls with any change the other
    /// side made of what it read. Evidence that fell there must neither bring an
    /// approval nor stand up again: on the target it could where the target keeps the
    /// fact at the revision that was read, or where both sides put it together.
    pub fn evidence_stale(sides: EvidenceSides) -> (stale: bool);
    ensures {
        sides.holder_stands ==> (stale <==> sides.other_changed),
        !sides.holder_stands && sides.carried && sides.approved ==> stale,
        !sides.holder_stands && sides.other_stands && sides.other_rewrites ==> stale,
        !sides.holder_stands && sides.other_stands && sides.carried
            && !sides.holder_rewrites ==> stale,
        !sides.holder_stands && sides.joined && sides.other_rewrites ==> stale,
        !sides.holder_stands && !sides.other_stands && !sides.joined ==>
            (stale <==> sides.carried && sides.approved),
        !sides.holder_stands && !sides.other_rewrites && !sides.carried ==> !stale,
    }
    body {
        if sides.holder_stands {
            sides.other_changed
        } else {
            (sides.carried && sides.approved)
                || (sides.joined && sides.other_rewrites)
                || (sides.other_stands
                    && (sides.other_rewrites || (sides.carried && !sides.holder_rewrites)))
        }
    }
}

merge_fn! {
    /// Decide one instance. It is carried whole, or not at all.
    pub fn decide_workflow(sides: WorkflowSides) -> (verdict: WorkflowVerdict);
    ensures {
        verdict == WorkflowVerdict::Carry <==> sides.source_changed && !sides.target_changed
            && !sides.converged && !sides.displaced && !sides.stale,
        sides.source_changed && sides.target_changed && !sides.converged
            ==> verdict == WorkflowVerdict::Diverged,
        sides.displaced && !sides.converged && (sides.source_changed || sides.target_changed)
            ==> verdict == WorkflowVerdict::Diverged,
        sides.stale && !sides.converged && (sides.source_changed || sides.target_changed)
            ==> verdict != WorkflowVerdict::Keep && verdict != WorkflowVerdict::Carry,
        !sides.source_changed && !sides.target_changed ==> verdict == WorkflowVerdict::Keep,
    }
    body {
        if sides.converged || (!sides.source_changed && !sides.target_changed) {
            WorkflowVerdict::Keep
        } else if (sides.source_changed && sides.target_changed) || sides.displaced {
            WorkflowVerdict::Diverged
        } else if sides.stale {
            WorkflowVerdict::EvidenceStale
        } else if sides.source_changed {
            WorkflowVerdict::Carry
        } else {
            WorkflowVerdict::Keep
        }
    }
}
