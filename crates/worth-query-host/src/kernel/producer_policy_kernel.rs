//! What a derived output discloses: the strictest policy of the fields it
//! may read. Folding never relaxes: a sensitive source keeps the output at
//! least sensitive, a capability-gated source keeps it gated by that same
//! capability, and a secret source refuses it outright, since no index,
//! key or produced output may carry a secret. Sources gated differently (a
//! sensitive field beside a capability field, or two capabilities) have no
//! one policy both would allow, so their fold is conflicted and refused.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A field's disclosure, ordered from least to most strict; a
    /// capability names its domain ability slot.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Disclosure {
        Open,
        Sensitive,
        Capability(u32),
        Secret,
        /// Sources no single policy covers: never fed or keyed.
        Conflicted,
    }

    /// Whether a derived output may be fed by sources of a disclosure.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Feed {
        /// It may, disclosing as the policy given.
        Admit(Disclosure),
        /// A secret or conflicted source never feeds a derived output.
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
            Disclosure::Capability(_) => 1,
            Disclosure::Secret => 2,
            Disclosure::Conflicted => 3,
        }
    }

    /// Two gated disclosures no single gate covers.
    pub(crate) open spec fn clash(left: Disclosure, right: Disclosure) -> bool {
        rank(left) == 1 && rank(right) == 1 && left != right
    }
}

verus_fn! {
    /// The stricter of two disclosures, or conflicted when they clash.
    pub(crate) fn stricter(left: Disclosure, right: Disclosure) -> (policy: Disclosure);
    ensures {
        policy == left || policy == right || policy == Disclosure::Conflicted,
        rank(left) <= rank(policy) && rank(right) <= rank(policy),
        policy == Disclosure::Conflicted <==> (
            left == Disclosure::Conflicted || right == Disclosure::Conflicted || clash(left, right)
        ),
    }
    body {
        match (left, right) {
            (Disclosure::Conflicted, _) | (_, Disclosure::Conflicted) => Disclosure::Conflicted,
            (Disclosure::Secret, _) | (_, Disclosure::Secret) => Disclosure::Secret,
            (Disclosure::Capability(a), Disclosure::Capability(b)) => {
                if a == b {
                    Disclosure::Capability(a)
                } else {
                    Disclosure::Conflicted
                }
            }
            (Disclosure::Sensitive, Disclosure::Capability(_))
            | (Disclosure::Capability(_), Disclosure::Sensitive) => Disclosure::Conflicted,
            (Disclosure::Sensitive, _) | (_, Disclosure::Sensitive) => Disclosure::Sensitive,
            (gated @ Disclosure::Capability(_), Disclosure::Open)
            | (Disclosure::Open, gated @ Disclosure::Capability(_)) => gated,
            (Disclosure::Open, Disclosure::Open) => Disclosure::Open,
        }
    }
}

verus_loop_fn! {
    /// The disclosure of an output read from sources of `policies`: the
    /// strictest of them, open when there are none, and conflicted when two
    /// gate it differently. A gated result is the gate of every gated
    /// source, so no source is disclosed under another source's gate.
    pub(crate) fn strictest(policies: &Vec<Disclosure>) -> (policy: Disclosure);
    ensures {
        forall|i: int| 0 <= i < policies@.len() ==> rank(#[trigger] policies@[i]) <= rank(policy),
        policy == Disclosure::Open || policy == Disclosure::Conflicted
            || exists|i: int| 0 <= i < policies@.len() && #[trigger] policies@[i] == policy,
        rank(policy) == 1 ==> forall|i: int| 0 <= i < policies@.len() ==>
            #[trigger] policies@[i] == Disclosure::Open || policies@[i] == policy,
    }
    init {
        let mut policy = Disclosure::Open;
        let mut at: usize = 0;
    }
    while (at < policies.len())
    invariant {
        at <= policies@.len(),
        forall|i: int| 0 <= i < at ==> rank(#[trigger] policies@[i]) <= rank(policy),
        policy == Disclosure::Open || policy == Disclosure::Conflicted
            || exists|i: int| 0 <= i < at && #[trigger] policies@[i] == policy,
        rank(policy) == 1 ==> forall|i: int| 0 <= i < at ==>
            #[trigger] policies@[i] == Disclosure::Open || policies@[i] == policy,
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
    /// Whether sources of `policy` may feed a derived output: a secret or
    /// conflicted fold never does, and an admitted output discloses exactly
    /// as strictly.
    pub(crate) fn feed(policy: Disclosure) -> (fed: Feed);
    ensures {
        fed == Feed::Refuse <==> (policy == Disclosure::Secret || policy == Disclosure::Conflicted),
        fed matches Feed::Admit(admitted) ==> admitted == policy,
    }
    body {
        match policy {
            Disclosure::Secret | Disclosure::Conflicted => Feed::Refuse,
            admitted @ (Disclosure::Open | Disclosure::Sensitive | Disclosure::Capability(_)) => {
                Feed::Admit(admitted)
            }
        }
    }
}
