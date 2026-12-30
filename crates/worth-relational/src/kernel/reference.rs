//! Fold a canonically ordered stream of requests. A definite breach is
//! final. A provisional miss waits only until its writer closes.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum ReferenceAdmission { Bind, Wait, Refuse(usize) }
}

verus_fn! {
    pub(crate) fn admit_references(prior: ReferenceAdmission, index: usize, holders: usize, running: bool) -> (next: ReferenceAdmission);
    ensures {
        next == ReferenceAdmission::Bind <==> prior == ReferenceAdmission::Bind && holders == 1,
        next == ReferenceAdmission::Wait <==> (prior == ReferenceAdmission::Bind || prior == ReferenceAdmission::Wait) &&
            (holders == 0 && running || holders == 1 && prior == ReferenceAdmission::Wait),
        forall |i: usize| next == ReferenceAdmission::Refuse(i) <==>
            prior == ReferenceAdmission::Refuse(i) || ((prior == ReferenceAdmission::Bind || prior == ReferenceAdmission::Wait)
            && i == index && (holders > 1 || (holders == 0 && !running))),
    }
    body {
        if let ReferenceAdmission::Refuse(_) = prior {
            prior
        } else if holders == 1 {
            prior
        } else if holders == 0 && running {
            ReferenceAdmission::Wait
        } else {
            ReferenceAdmission::Refuse(index)
        }
    }
}
