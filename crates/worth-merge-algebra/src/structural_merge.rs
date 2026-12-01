//! Decisions over the effective merge image. The callers own endpoint
//! resolution, installed graph laws, and equality of canonical field values.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

merge_fn! {
    /// A retained edge requires both endpoints to retain their identities.
    /// A restored endpoint uses a new identity, so its edges must be restaged.
    pub fn preserve_parent_child_ownership(child_kept: bool, parent_kept: bool) -> (keep: bool);
    ensures {
        keep <==> child_kept && parent_kept,
    }
    body {
        child_kept && parent_kept
    }
}

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum FootprintDelta {
        Unchanged,
        Inserted,
        Removed,
        Replaced,
    }
}

merge_fn! {
    /// The changed cell and its direction relative to the target parent.
    /// The other parent's touches supply no invalidation by themselves.
    pub fn compute_merge_footprint_delta(
        before: bool, after: bool, equal_value: bool
    ) -> (delta: FootprintDelta);
    ensures {
        (delta == FootprintDelta::Unchanged) <==> (before == after && (!before || equal_value)),
        (delta == FootprintDelta::Inserted) <==> (!before && after),
        (delta == FootprintDelta::Removed) <==> (before && !after),
        (delta == FootprintDelta::Replaced) <==> (before && after && !equal_value),
    }
    body {
        if before {
            if !after {
                FootprintDelta::Removed
            } else if !equal_value {
                FootprintDelta::Replaced
            } else {
                FootprintDelta::Unchanged
            }
        } else if after {
            FootprintDelta::Inserted
        } else {
            FootprintDelta::Unchanged
        }
    }
}
