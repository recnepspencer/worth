//! A worker belongs to one question. Only its unchanged observations can
//! transfer that attempt to a different offer. Serving always requires the
//! exact offer to which the attempt is currently attached.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn same_question(same_subject: bool, same_core: bool, same_scope: bool) -> (ok: bool);
    ensures {
        ok <==> same_subject && same_core && same_scope,
    }
    body {
        same_subject && same_core && same_scope
    }
}

verus_fn! {
    pub(crate) fn can_carry(unchanged: bool, timely: bool) -> (ok: bool);
    ensures {
        ok <==> unchanged && timely,
    }
    body {
        unchanged && timely
    }
}

verus_fn! {
    pub(crate) fn can_serve(same_offer: bool, same_posture: bool, released: bool) -> (ok: bool);
    ensures {
        ok <==> same_offer && same_posture && released,
    }
    body {
        same_offer && same_posture && released
    }
}
