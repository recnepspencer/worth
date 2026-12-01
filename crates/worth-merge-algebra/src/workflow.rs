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

    /// One fact some evidence rests on, as revisions. Zero is an absent one.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct EvidenceSides {
        /// The revision the evidence was collected at.
        pub stamp: u64,
        /// The revision on the side that holds the evidence.
        pub holder: u64,
        /// The revision on the other side.
        pub other: u64,
        pub base: u64,
        /// The merge brings the evidence to the target.
        pub carried: bool,
        /// An approval rests on the evidence, and its operation has yet to run.
        pub approved: bool,
    }
}

merge_fn! {
    /// Whether evidence does not stand after the merge.
    ///
    /// Evidence that stands where it was collected falls with any edit the other
    /// side made of what it rests on. Evidence that fell where it was collected
    /// must neither bring an approval nor stand up again on the target.
    pub fn evidence_stale(sides: EvidenceSides) -> (stale: bool);
    ensures {
        sides.holder == sides.stamp ==> (stale <==> sides.other != sides.base),
        sides.holder != sides.stamp ==> (stale <==>
            sides.carried && (sides.approved || sides.other == sides.stamp)),
    }
    body {
        if sides.holder == sides.stamp {
            sides.other != sides.base
        } else {
            sides.carried && (sides.approved || sides.other == sides.stamp)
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
