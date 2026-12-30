//! What an output derived from fields discloses: the strictest policy of
//! the fields it may read. Folding never relaxes: a sensitive source keeps
//! the output at least sensitive, a capability-gated source keeps it gated
//! by that same capability, and a secret source refuses it outright, since
//! no index, key or produced output may carry a secret. Sources gated
//! differently (a sensitive field beside a capability field, or two
//! capabilities) have no one policy both would allow, so their fold is
//! conflicted and refused.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::field::FieldPolicy;

verus_items! {
    /// What the policies of an output's sources fold to.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum PolicyFold {
        /// The one policy every source is disclosed under.
        Strictest(FieldPolicy),
        /// Sources no single policy covers: never fed or keyed.
        Conflicted,
    }

    /// Whether a derived output may be fed by sources of a fold.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Feed {
        /// It may, disclosing as the policy given.
        Admit(FieldPolicy),
        /// A secret or conflicted source never feeds a derived output.
        Refuse,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The strictness of a field policy: the two gates share one rank.
    pub(crate) open spec fn policy_rank(policy: FieldPolicy) -> int {
        match policy {
            FieldPolicy::Open => 0,
            FieldPolicy::Sensitive => 1,
            FieldPolicy::Capability(_) => 1,
            FieldPolicy::Secret => 2,
        }
    }

    /// The strictness of a fold: a conflict outranks every policy.
    pub(crate) open spec fn rank(fold: PolicyFold) -> int {
        match fold {
            PolicyFold::Strictest(policy) => policy_rank(policy),
            PolicyFold::Conflicted => 3,
        }
    }

    /// A fold gated one way meeting a source gated another: no single gate
    /// covers both.
    pub(crate) open spec fn clash(left: PolicyFold, right: FieldPolicy) -> bool {
        rank(left) == 1 && policy_rank(right) == 1 && left != PolicyFold::Strictest(right)
    }
}

verus_fn! {
    /// The fold `left` with one more source of `right`: the stricter of the
    /// two, or conflicted when they clash.
    pub(crate) fn stricter(left: PolicyFold, right: FieldPolicy) -> (fold: PolicyFold);
    ensures {
        fold == left || fold == PolicyFold::Strictest(right) || fold == PolicyFold::Conflicted,
        rank(left) <= rank(fold) && policy_rank(right) <= rank(fold),
        fold == PolicyFold::Conflicted <==> (
            left == PolicyFold::Conflicted || clash(left, right)
        ),
    }
    body {
        match (left, right) {
            (PolicyFold::Conflicted, _) => PolicyFold::Conflicted,
            (PolicyFold::Strictest(FieldPolicy::Secret), _) | (_, FieldPolicy::Secret) => {
                PolicyFold::Strictest(FieldPolicy::Secret)
            }
            (PolicyFold::Strictest(FieldPolicy::Capability(held)), FieldPolicy::Capability(next)) => {
                if held.0 == next.0 {
                    left
                } else {
                    PolicyFold::Conflicted
                }
            }
            (PolicyFold::Strictest(FieldPolicy::Sensitive), FieldPolicy::Capability(_))
            | (PolicyFold::Strictest(FieldPolicy::Capability(_)), FieldPolicy::Sensitive) => {
                PolicyFold::Conflicted
            }
            (PolicyFold::Strictest(FieldPolicy::Sensitive), _) | (_, FieldPolicy::Sensitive) => {
                PolicyFold::Strictest(FieldPolicy::Sensitive)
            }
            (PolicyFold::Strictest(FieldPolicy::Capability(_)), FieldPolicy::Open) => left,
            (PolicyFold::Strictest(FieldPolicy::Open), gated @ FieldPolicy::Capability(_)) => {
                PolicyFold::Strictest(gated)
            }
            (PolicyFold::Strictest(FieldPolicy::Open), FieldPolicy::Open) => left,
        }
    }
}

verus_loop_fn! {
    /// What an output read from sources of `policies` discloses: the
    /// strictest of them, open when there are none, and conflicted when two
    /// gate it differently. A gated result is the gate of every gated
    /// source, so no source is disclosed under another source's gate.
    pub(crate) fn strictest(policies: &Vec<FieldPolicy>) -> (fold: PolicyFold);
    ensures {
        forall|i: int| 0 <= i < policies@.len() ==> policy_rank(#[trigger] policies@[i]) <= rank(fold),
        fold == PolicyFold::Strictest(FieldPolicy::Open) || fold == PolicyFold::Conflicted
            || exists|i: int| 0 <= i < policies@.len()
                && PolicyFold::Strictest(#[trigger] policies@[i]) == fold,
        rank(fold) == 1 ==> forall|i: int| 0 <= i < policies@.len() ==>
            #[trigger] policies@[i] == FieldPolicy::Open
                || PolicyFold::Strictest(policies@[i]) == fold,
    }
    init {
        let mut fold = PolicyFold::Strictest(FieldPolicy::Open);
        let mut at: usize = 0;
    }
    while (at < policies.len())
    invariant {
        at <= policies@.len(),
        forall|i: int| 0 <= i < at ==> policy_rank(#[trigger] policies@[i]) <= rank(fold),
        fold == PolicyFold::Strictest(FieldPolicy::Open) || fold == PolicyFold::Conflicted
            || exists|i: int| 0 <= i < at && PolicyFold::Strictest(#[trigger] policies@[i]) == fold,
        rank(fold) == 1 ==> forall|i: int| 0 <= i < at ==>
            #[trigger] policies@[i] == FieldPolicy::Open
                || PolicyFold::Strictest(policies@[i]) == fold,
    }
    decreases { policies@.len() - at }
    step {
        let next = match policies.get(at) {
            Some(next) => *next,
            None => return fold,
        };
        fold = stricter(fold, next);
        at += 1;
    }
    after { fold }
}

verus_fn! {
    /// Whether sources folding to `fold` may feed a derived output: a
    /// secret or conflicted fold never does, and an admitted output
    /// discloses exactly as strictly.
    pub(crate) fn feed(fold: PolicyFold) -> (fed: Feed);
    ensures {
        fed == Feed::Refuse <==> (
            fold == PolicyFold::Strictest(FieldPolicy::Secret) || fold == PolicyFold::Conflicted
        ),
        fed matches Feed::Admit(admitted) ==> fold == PolicyFold::Strictest(admitted),
    }
    body {
        match fold {
            PolicyFold::Strictest(FieldPolicy::Secret) | PolicyFold::Conflicted => Feed::Refuse,
            PolicyFold::Strictest(
                admitted @ (FieldPolicy::Open | FieldPolicy::Sensitive | FieldPolicy::Capability(_)),
            ) => Feed::Admit(admitted),
        }
    }
}

verus_fn! {
    /// A produced scalar inherits the join. Row existence has no field
    /// gate of its own and therefore requires the open join.
    pub(crate) fn producer_feed(fold: PolicyFold, emits: bool) -> (result: Feed);
    ensures {
        result == Feed::Refuse <==> (
            fold == PolicyFold::Conflicted || fold == PolicyFold::Strictest(FieldPolicy::Secret)
            || (emits && fold != PolicyFold::Strictest(FieldPolicy::Open))
        ),
        result matches Feed::Admit(policy) ==> fold == PolicyFold::Strictest(policy),
    }
    body {
        if emits && !matches!(fold, PolicyFold::Strictest(FieldPolicy::Open)) {
            Feed::Refuse
        } else {
            feed(fold)
        }
    }
}

verus_fn! {
    /// Unselected siblings contribute the identity, even if secret.
    /// A read set is as binding as a direct declaration.
    pub(crate) fn declared_source(policy: FieldPolicy, direct: bool, included: bool) -> (source: FieldPolicy);
    ensures {
        direct || included ==> source == policy,
        !direct && !included ==> source == FieldPolicy::Open,
    }
    body {
        if direct || included { policy } else { FieldPolicy::Open }
    }
}

verus_fn! {
    /// Observing an edge reveals its endpoint even when the edge carries
    /// no payload. An unbound edge supplies Open for the endpoint policy.
    pub(crate) fn relation_policy(payload: &Vec<FieldPolicy>, link: FieldPolicy) -> (fold: PolicyFold);
    ensures {
        policy_rank(link) <= rank(fold),
        forall|i: int| 0 <= i < payload@.len() ==> policy_rank(#[trigger] payload@[i]) <= rank(fold),
        rank(fold) == 1 ==> link == FieldPolicy::Open || fold == PolicyFold::Strictest(link),
        rank(fold) == 1 ==> forall|i: int| 0 <= i < payload@.len() ==>
            #[trigger] payload@[i] == FieldPolicy::Open || fold == PolicyFold::Strictest(payload@[i]),
    }
    body {
        stricter(strictest(payload), link)
    }
}
