#![allow(unexpected_cfgs)]

//! Every basis and subject one decision in a fork is judged at.
//!
//! Plain `cargo` compiles this exact body without `vstd`, and
//! `tools/verus/run_verus.py check` proves it: the roster names each origin of
//! the fork and its ancestors for the acting principal, then live production
//! for the acting principal, then live production for each forker, each once
//! and in that order. A decision holds only where all of them hold it.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One judgment of an authority under a fork's ceiling.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum CeilingCheck {
        /// The acting principal at the origin frontier of this fork or an ancestor.
        Origin(usize),
        /// The acting principal in live production.
        Production,
        /// A forker this fork descends from, as it is in live production.
        Forker(usize),
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The judgment at `at` in a ceiling of `origins` origins.
    pub open spec fn check_at(origins: nat, at: nat) -> CeilingCheck {
        if at < origins { CeilingCheck::Origin(at as usize) }
        else if at == origins { CeilingCheck::Production }
        else { CeilingCheck::Forker((at - origins - 1) as usize) }
    }
}

kernel_loop_fn! {
    /// The judgments a fork of `origins` bound origins and `forkers` forkers
    /// imposes. A fork whose ancestry is not yet bound has no origins, and no
    /// decision in it holds.
    pub fn ceiling_roster(origins: usize, forkers: usize) -> (roster: Option<Vec<CeilingCheck>>);
    ensures {
        roster.is_some() <==> origins > 0 && origins + forkers < usize::MAX,
        roster matches Some(checks) ==> checks@.len() == origins + 1 + forkers
            && forall|at: int| 0 <= at < checks@.len() ==>
                #[trigger] checks@[at] == check_at(origins as nat, at as nat),
    }
    init {
        if origins == 0 || forkers >= usize::MAX - origins {
            return None;
        }
        let total = origins + 1 + forkers;
        let mut checks: Vec<CeilingCheck> = Vec::new();
        let mut at: usize = 0;
    }
    while (at < total)
    invariant {
        0 < origins,
        total == origins + 1 + forkers,
        at <= total,
        checks@.len() == at,
        forall|i: int| 0 <= i < at ==> #[trigger] checks@[i] == check_at(origins as nat, i as nat),
    }
    decreases { total - at }
    step {
        let check = if at < origins {
            CeilingCheck::Origin(at)
        } else if at == origins {
            CeilingCheck::Production
        } else {
            CeilingCheck::Forker(at - origins - 1)
        };
        verified! { assert(check == check_at(origins as nat, at as nat)); }
        checks.push(check);
        at += 1;
    }
    after { Some(checks) }
}
