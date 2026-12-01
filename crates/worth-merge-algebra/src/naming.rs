//! Decisions over an occurrence's admitted lineage and record changes.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum NamingVerdict {
        Keep,
        Carry,
        ReconcileFields,
        Conflict,
    }
}

merge_fn! {
    /// An occurrence is compared by lineage provenance before record policy.
    pub fn decide_naming(
        target_lineage: bool,
        source_lineage: bool,
        same_lineage: bool,
        target_amend: bool,
        source_amend: bool,
    ) -> (verdict: NamingVerdict);
    ensures {
        same_lineage ==> verdict == NamingVerdict::ReconcileFields,
        !target_lineage && !source_lineage ==> verdict == NamingVerdict::ReconcileFields,
        !same_lineage && ((target_lineage && (source_lineage || source_amend))
            || (source_lineage && target_amend)) ==> verdict == NamingVerdict::Conflict,
        !same_lineage && source_lineage && !target_lineage && !target_amend
            ==> verdict == NamingVerdict::Carry,
        !same_lineage && target_lineage && !source_lineage && !source_amend
            ==> verdict == NamingVerdict::Keep,
    }
    body {
        if same_lineage {
            NamingVerdict::ReconcileFields
        } else if (target_lineage && (source_lineage || source_amend))
            || (source_lineage && target_amend)
        {
            NamingVerdict::Conflict
        } else if source_lineage {
            NamingVerdict::Carry
        } else if target_lineage {
            NamingVerdict::Keep
        } else {
            NamingVerdict::ReconcileFields
        }
    }
}
