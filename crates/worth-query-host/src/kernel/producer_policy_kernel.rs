//! What a derived output discloses: the strictest policy of the fields it
//! may read. Folding never relaxes: a sensitive source keeps the output at
//! least sensitive, and a secret source refuses it outright, since no
//! index, key or produced output may carry a secret.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A field's disclosure, ordered from least to most strict.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Disclosure {
        Open,
        Sensitive,
        Secret,
    }

    /// Whether a derived output may be fed by sources of a disclosure.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Feed {
        /// It may, disclosing as the policy given.
        Admit(Disclosure),
        /// A secret source never feeds a derived output.
        Refuse,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The strictness of a disclosure.
    pub(crate) open spec fn rank(policy: Disclosure) -> int {
        match policy {
            Disclosure::Open => 0,
            Disclosure::Sensitive => 1,
            Disclosure::Secret => 2,
        }
    }
}

verus_fn! {
    /// The stricter of two disclosures.
    pub(crate) fn stricter(left: Disclosure, right: Disclosure) -> (policy: Disclosure);
    ensures {
        policy == left || policy == right,
        rank(left) <= rank(policy) && rank(right) <= rank(policy),
    }
    body {
        match (left, right) {
            (Disclosure::Secret, _) | (_, Disclosure::Secret) => Disclosure::Secret,
            (Disclosure::Sensitive, _) | (_, Disclosure::Sensitive) => Disclosure::Sensitive,
            (Disclosure::Open, Disclosure::Open) => Disclosure::Open,
        }
    }
}

verus_loop_fn! {
    /// The disclosure of an output read from sources of `policies`: the
    /// strictest of them, or open when there are none.
    pub(crate) fn strictest(policies: &Vec<Disclosure>) -> (policy: Disclosure);
    ensures {
        forall|i: int| 0 <= i < policies@.len() ==> rank(#[trigger] policies@[i]) <= rank(policy),
        policy == Disclosure::Open || exists|i: int| 0 <= i < policies@.len() && #[trigger] policies@[i] == policy,
    }
    init {
        let mut policy = Disclosure::Open;
        let mut at: usize = 0;
    }
    while (at < policies.len())
    invariant {
        at <= policies@.len(),
        forall|i: int| 0 <= i < at ==> rank(#[trigger] policies@[i]) <= rank(policy),
        policy == Disclosure::Open || exists|i: int| 0 <= i < at && #[trigger] policies@[i] == policy,
    }
    decreases { policies@.len() - at }
    step {
        let next = match policies.get(at) {
            Some(next) => *next,
            None => return policy,
        };
        policy = stricter(policy, next);
        at += 1;
    }
    after { policy }
}

verus_fn! {
    /// Whether sources of `policy` may feed a derived output: a secret
    /// never does, and an admitted output discloses exactly as strictly.
    pub(crate) fn feed(policy: Disclosure) -> (fed: Feed);
    ensures {
        fed == Feed::Refuse <==> policy == Disclosure::Secret,
        fed matches Feed::Admit(admitted) ==> admitted == policy,
    }
    body {
        match policy {
            Disclosure::Secret => Feed::Refuse,
            admitted @ (Disclosure::Open | Disclosure::Sensitive) => Feed::Admit(admitted),
        }
    }
}
