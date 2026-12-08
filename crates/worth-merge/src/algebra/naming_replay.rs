//! The canonical fold of two sides' naming lineage at a merge.
//!
//! Each question a merge asks of an occurrence's names is answered by
//! [`decide_naming`]: a lineage transition against the other side's, a binding
//! against every base, and a birth both sides hold. Replaying the same lineage
//! therefore reaches the same verdicts whatever index answered the reads.

use crate::algebra::naming::{decide_naming, NamingVerdict};

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

merge_fn! {
    /// One side's lineage transition of a parent name, against the other side's.
    ///
    /// `opposed` is whether the other side transitioned the same parent, and
    /// `same` whether it did so identically. `amended` is whether the other side
    /// changed the parent's record. Competing lineage, or lineage against an
    /// amendment, conflicts: a split never silently wins over an amend.
    pub fn decide_transition(is_target: bool, opposed: bool, same: bool, amended: bool)
        -> (verdict: NamingVerdict);
    ensures {
        same ==> verdict == NamingVerdict::ReconcileFields,
        !same && (opposed || amended) ==> verdict == NamingVerdict::Conflict,
        !same && !opposed && !amended ==>
            verdict == if is_target { NamingVerdict::Keep } else { NamingVerdict::Carry },
    }
    body {
        decide_naming(
            is_target || opposed,
            !is_target || opposed,
            same,
            !is_target && amended,
            is_target && amended,
        )
    }
}

merge_fn! {
    /// A name's binding, by whether each side holds it otherwise than some base
    /// did and whether the two sides agree.
    pub fn decide_binding(target_changed: bool, source_changed: bool, agree: bool)
        -> (verdict: NamingVerdict);
    ensures {
        verdict == NamingVerdict::Conflict <==> target_changed && source_changed && !agree,
        agree ==> verdict == NamingVerdict::ReconcileFields,
    }
    body { decide_naming(target_changed, source_changed, agree, false, false) }
}

merge_fn! {
    /// A record both sides hold by one birth of one name was born once: picked
    /// on one side and merged from the other, it is not a second birth.
    pub fn shared_birth(target_born: bool, source_born: bool, same_name: bool) -> (shared: bool);
    ensures { shared <==> target_born && source_born && same_name, }
    body { target_born && source_born && same_name }
}
