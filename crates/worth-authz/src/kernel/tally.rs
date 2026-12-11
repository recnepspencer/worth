//! What the applicable grants over a set of targets allow, deny and
//! withhold, how two such tallies fold, and what a branch's own grants
//! contribute to a decision on one of its rows.
//!
//! Folding is a union of each component, so a tally over a set of targets
//! does not depend on visit order or on a target being counted twice, and a
//! tally composed from deny-free tallies is deny-free: composing an entity's
//! tally from its parents' memoized ones never hides a deny a fresh
//! traversal would meet, and never invents one.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::rights::{joins, lemma_join_none, lemma_zero_none, none};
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

verus_fn! {
    /// What the grants on a branch contribute to a decision on one of its
    /// rows: every deny and every withheld right, never an allow. A branch
    /// grant opens operations on the branch itself (entering, committing,
    /// merging); a row's data rights come only from its scope, its entity,
    /// what the entity inherits from and the policy's path rules, so an
    /// allow on the branch discloses no row, while a deny on it still
    /// withholds its rights from every row of the branch.
    pub(crate) fn branch_row_share(branch: Tally) -> (share: Tally);
    ensures {
        none(share.allow),
        share.deny == branch.deny,
        share.conflict == branch.conflict,
        deny_free(share) <==> deny_free(branch),
    }
    body {
        let share = Tally {
            allow: Rights { builtin: 0, custom: 0 },
            deny: branch.deny,
            conflict: branch.conflict,
        };
        verified! {
            lemma_zero_none(share.allow);
        }
        share
    }
}

verus_fn! {
    /// One approval subject's clause decision after current access checks.
    /// An unknown author set cannot satisfy a separating clause.
    pub(crate) fn approval_holds(allowed: bool, separate: bool, excluded: Option<bool>) -> (verdict: Option<bool>);
    ensures {
        verdict == Some(true) <==> allowed && (!separate || excluded == Some(true)),
        verdict == None <==> allowed && separate && excluded == None,
    }
    body {
        if !allowed {
            Some(false)
        } else if separate {
            excluded
        } else {
            Some(true)
        }
    }
}

verus_fn! {
    /// Count only distinct eligible principals. Missing author evidence
    /// cannot change a satisfied threshold or supply a missing approval.
    pub(crate) fn quorum_tally(holding: usize, needed: usize, unknown: bool) -> (met: Option<bool>);
    ensures {
        met == Some(true) <==> holding >= needed,
        met == None <==> holding < needed && unknown,
    }
    body {
        if holding >= needed {
            Some(true)
        } else if unknown {
            None
        } else {
            Some(false)
        }
    }
}
