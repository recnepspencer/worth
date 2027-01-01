//! A worker belongs to one question. Only its unchanged observations can
//! transfer that attempt to a different offer. Serving always requires the
//! exact offer to which the attempt is currently attached.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub fn same_question(same_subject: bool, same_core: bool, same_scope: bool) -> (ok: bool);
    ensures {
        ok <==> same_subject && same_core && same_scope,
    }
    body {
        same_subject && same_core && same_scope
    }
}

verus_fn! {
    pub fn can_carry(unchanged: bool, timely: bool) -> (ok: bool);
    ensures {
        ok <==> unchanged && timely,
    }
    body {
        unchanged && timely
    }
}

verus_fn! {
    pub fn can_serve(same_offer: bool, same_posture: bool, released: bool) -> (ok: bool);
    ensures {
        ok <==> same_offer && same_posture && released,
    }
    body {
        same_offer && same_posture && released
    }
}

verus_items! {
    pub enum OfferDisposition {
        Offered,
        Shown,
        Refused,
    }
}

verus_fn! {
    /// A delivered refusal pays the same cursor debt as an answer. An
    /// interrupted preparation must leave the exact offer available.
    pub fn refusal_does_not_wedge(failed: bool, declined: bool) -> (next: OfferDisposition);
    ensures {
        next == OfferDisposition::Offered <==> failed && !declined,
        next == OfferDisposition::Refused <==> failed && declined,
        next == OfferDisposition::Shown <==> !failed,
    }
    body {
        if !failed {
            OfferDisposition::Shown
        } else if declined {
            OfferDisposition::Refused
        } else {
            OfferDisposition::Offered
        }
    }
}

verus_fn! {
    /// One disclosed supersession may be retried in this turn. A raw head
    /// revalidation preserves the budget even when that retry is spent.
    pub fn watch_retry(spent: bool, disclosed: bool) -> (next: Option<bool>);
    ensures {
        !disclosed ==> next == Some(spent),
        disclosed && !spent ==> next == Some(true),
        next.is_none() <==> disclosed && spent,
    }
    body {
        if !disclosed { Some(spent) } else if spent { None } else { Some(true) }
    }
}
