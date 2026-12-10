//! What an output derived from fields discloses: an index, a key or a
//! produced output read from fields of several policies is disclosed under
//! the strictest of them, through the verified fold.

use crate::kernel::{feed, strictest, Feed, FieldPolicy, PolicyFold};

impl FieldPolicy {
    /// What an output read from fields of `policies` discloses: the
    /// strictest of them, or open when there are none; `None` when two gate
    /// it differently (a sensitive field beside a capability field, or two
    /// capabilities), since no one policy would disclose both.
    pub fn strictest(policies: impl IntoIterator<Item = FieldPolicy>) -> Option<FieldPolicy> {
        match fold(policies) {
            PolicyFold::Strictest(policy) => Some(policy),
            PolicyFold::Conflicted => None,
        }
    }

    /// What a derived output fed by fields of `policies` discloses, or
    /// `None` when a secret feeds it or its sources are gated differently.
    pub fn fed(policies: impl IntoIterator<Item = FieldPolicy>) -> Option<FieldPolicy> {
        match feed(fold(policies)) {
            Feed::Admit(policy) => Some(policy),
            Feed::Refuse => None,
        }
    }
}

fn fold(policies: impl IntoIterator<Item = FieldPolicy>) -> PolicyFold {
    strictest(&policies.into_iter().collect())
}
