//! Disclosure and per-line scheduling decisions for a relation fold.
//! The discovery set controls work only. Each retained line contributes
//! independently, including a second path to an already scheduled node.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) const fn admit_fold(withheld: bool, release: bool, bytes: usize) -> (ok: bool);
    ensures {
        ok <==> !release || (!withheld && bytes <= 8),
    }
    body {
        !release || (!withheld && bytes <= 8)
    }
}

verus_items! {
    pub(crate) struct FoldTarget {
        pub(crate) retain: bool,
        pub(crate) enqueue: bool,
        pub(crate) blocked: bool,
    }
}

verus_fn! {
    pub(crate) fn fold_target(withheld: bool, release: bool, visible: bool, seen: bool, blocked: bool) -> (out: FoldTarget);
    requires { !(withheld && release), }
    ensures {
        out.retain <==> visible || release,
        out.enqueue <==> out.retain && !seen,
        out.blocked <==> blocked || (withheld && !visible),
        !visible && !release && !withheld ==> !out.retain && out.blocked == blocked,
        !visible && withheld ==> out.blocked && !out.enqueue && !out.retain,
        seen && (visible || release) ==> out.retain && !out.enqueue,
    }
    body {
        let retain = visible || release;
        FoldTarget {
            retain,
            enqueue: retain && !seen,
            blocked: blocked || (withheld && !visible),
        }
    }
}

verus_fn! {
    pub(crate) fn fold_field(release: bool, readable: bool) -> (allowed: bool);
    ensures { allowed <==> release || readable, }
    body { release || readable }
}

verus_fn! {
    pub(crate) fn fold_apply(complete: bool, line: bool, child: bool) -> (apply: bool);
    ensures {
        apply <==> complete && line && child,
        !complete || !line || !child ==> !apply,
    }
    body { complete && line && child }
}

verus_fn! {
    pub(crate) fn fold_binding(acyclic: bool, homogeneous: bool, subject: bool) -> (ok: bool);
    ensures { ok <==> acyclic && homogeneous && subject, }
    body { acyclic && homogeneous && subject }
}

verus_fn! {
    pub(crate) fn fold_present(standing: bool, endpoint: bool) -> (ok: bool);
    ensures { ok <==> standing && endpoint, }
    body { standing && endpoint }
}

verus_fn! {
    pub(crate) fn fold_payload(release: bool, wire: usize, bound: usize) -> (ok: bool);
    ensures {
        ok <==> 8 <= wire && wire <= bound + 8 && (!release || wire <= 16),
    }
    body { wire >= 8 && wire - 8 <= bound && (!release || wire <= 16) }
}

verus_fn! {
    pub(crate) fn fold_public_error(release: bool) -> (mask: bool);
    ensures { mask == release, }
    body { release }
}
