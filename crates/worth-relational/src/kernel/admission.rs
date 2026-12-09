//! Commit admission under the writer fence: a prepared delta lands without
//! re-running its action exactly when the branch was not rewound and every
//! row and range it read still holds what it held.
//!
//! Stamps are packed so `0` means "absent" and every real stamp is positive.
//! Every new write carries a stamp newer than any present, so a range whose
//! count and newest stamp are unchanged holds exactly the rows it held.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One dependency: what was seen when prepared, what is there now.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Dependency {
        pub(crate) seen_count: u64,
        pub(crate) seen_newest: u128,
        pub(crate) now_count: u64,
        pub(crate) now_newest: u128,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Verdict {
        Admit,
        Rewound,
        Changed { dependency: usize },
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn holds(d: Dependency) -> bool {
        d.seen_count == d.now_count && d.seen_newest == d.now_newest
    }
}

verus_loop_fn! {
    /// Admits a prepared delta: refused if its branch was rewound since it
    /// was prepared, otherwise refused at the first dependency that changed.
    pub(crate) fn admit_commit(dependencies: &Vec<Dependency>, rewound: bool) -> (verdict: Verdict);
    ensures {
        verdict == Verdict::Admit <==> (!rewound && forall|i: int| 0 <= i < dependencies@.len() ==> #[trigger] holds(dependencies@[i])),
        rewound ==> verdict == Verdict::Rewound,
        verdict matches Verdict::Changed { dependency } ==> dependency < dependencies@.len() && !holds(dependencies@[dependency as int]),
    }
    init {
        if rewound {
            return Verdict::Rewound;
        }
        let mut at: usize = 0;
    }
    while (at < dependencies.len())
    invariant {
        !rewound,
        at <= dependencies@.len(),
        forall|i: int| 0 <= i < at ==> #[trigger] holds(dependencies@[i]),
    }
    decreases { dependencies@.len() - at }
    step {
        let d = match dependencies.get(at) {
            Some(d) => *d,
            None => return Verdict::Changed { dependency: at },
        };
        if d.seen_count != d.now_count || d.seen_newest != d.now_newest {
            verified! { assert(!holds(dependencies@[at as int])); }
            return Verdict::Changed { dependency: at };
        }
        at += 1;
    }
    after { Verdict::Admit }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn ascending(s: Seq<u64>) -> bool {
        forall|i: int, j: int| 0 <= i < j < s.len() ==> s[i] < s[j]
    }
}

verus_loop_fn! {
    /// Whether two strictly ascending key-rank lists share no key: the
    /// deltas they describe can be applied in either order.
    pub(crate) fn disjoint_deltas(left: &Vec<u64>, right: &Vec<u64>) -> (disjoint: bool);
    requires { ascending(left@), ascending(right@), }
    ensures { disjoint <==> forall|i: int, j: int| 0 <= i < left@.len() && 0 <= j < right@.len() ==> left@[i] != right@[j], }
    init { let mut l: usize = 0; let mut r: usize = 0; }
    while (l < left.len() && r < right.len())
    invariant {
        ascending(left@), ascending(right@),
        l <= left@.len(), r <= right@.len(),
        forall|i: int, j: int| 0 <= i < left@.len() && 0 <= j < right@.len() && (i < l || j < r) ==> left@[i] != right@[j],
    }
    decreases { left@.len() + right@.len() - l - r }
    step {
        let left_key = left.get(l).copied().unwrap_or(0);
        let right_key = right.get(r).copied().unwrap_or(0);
        if left_key == right_key {
            return false;
        } else if left_key < right_key {
            l += 1;
        } else {
            r += 1;
        }
    }
    after { true }
}
