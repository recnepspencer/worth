//! What the applicable grants over a set of targets allow, deny and
//! withhold, and how two such tallies fold.
//!
//! Folding is a union of each component, so a tally over a set of targets
//! does not depend on visit order or on a target being counted twice, and a
//! tally composed from deny-free tallies is deny-free: composing an entity's
//! tally from its parents' memoized ones never hides a deny a fresh
//! traversal would meet, and never invents one.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::rights::{joins, lemma_join_none, none};
use super::rights::{rights_union, Rights};

verus_items! {
    /// What the applicable grants over some targets allow and deny, and what
    /// the policy's conflict-of-interest rules withhold.
    #[derive(Clone, Copy, Default, Eq, PartialEq)]
    #[cfg_attr(not(verus_keep_ghost), derive(Debug))]
    pub(crate) struct Tally {
        pub(crate) allow: Rights,
        pub(crate) deny: Rights,
        pub(crate) conflict: Rights,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// No grant in the tally denies anything.
    pub(crate) open spec fn deny_free(tally: Tally) -> bool {
        none(tally.deny)
    }

    /// `folded` holds exactly what `a` or `b` allows, denies and withholds.
    pub(crate) open spec fn folds(folded: Tally, a: Tally, b: Tally) -> bool {
        &&& joins(folded.allow, a.allow, b.allow)
        &&& joins(folded.deny, a.deny, b.deny)
        &&& joins(folded.conflict, a.conflict, b.conflict)
    }
}

verus_fn! {
    /// Both tallies folded into one.
    pub(crate) fn tally_union(a: Tally, b: Tally) -> (folded: Tally);
    ensures {
        folds(folded, a, b),
        deny_free(folded) <==> deny_free(a) && deny_free(b),
    }
    body {
        let folded = Tally {
            allow: rights_union(a.allow, b.allow),
            deny: rights_union(a.deny, b.deny),
            conflict: rights_union(a.conflict, b.conflict),
        };
        verified! {
            lemma_join_none(folded.deny, a.deny, b.deny);
        }
        folded
    }
}
