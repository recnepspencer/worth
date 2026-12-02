#![allow(unexpected_cfgs)]

//! Where each commit an archive carries binds in the importing Home.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. Identities are ranked by the
//! caller, equal ranks for equal origins. The retained frontier binds first,
//! then each carried commit in order: no origin binds twice, and every parent
//! resolves to a binding made before the commit that names it.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// A carried commit: its origin rank, its first parent's, and its merged parent's.
pub type CarriedCommit = (u64, u64, Option<u64>);

/// The bindings a carried commit's parents resolve to.
pub type ParentSlots = (usize, Option<usize>);

#[cfg(verus_keep_ghost)]
verus! {
    /// Every origin bound so far, in binding order.
    pub open spec fn bindings(frontier: Seq<u64>, carried: Seq<CarriedCommit>) -> Seq<u64> {
        frontier + carried.map_values(|commit: CarriedCommit| commit.0)
    }

    /// `table` resolves each rank to the one binding of it.
    pub open spec fn resolves(table: Seq<Option<usize>>, bound: Seq<u64>) -> bool {
        (forall|r: int| 0 <= r < table.len() ==> (#[trigger] table[r] matches Some(s)
            ==> s < bound.len() && bound[s as int] == r))
        && (forall|s: int| 0 <= s < bound.len() ==>
            (#[trigger] bound[s]) < table.len() && table[bound[s] as int] == Some(s as usize))
    }

    pub open spec fn injective(bound: Seq<u64>) -> bool {
        forall|a: int, b: int| 0 <= a < bound.len() && 0 <= b < bound.len() && a != b
            ==> bound[a] != bound[b]
    }

    pub proof fn lemma_resolves_injective(table: Seq<Option<usize>>, bound: Seq<u64>)
        requires resolves(table, bound), bound.len() <= usize::MAX,
        ensures injective(bound),
    {
        assert forall|a: int, b: int| 0 <= a < bound.len() && 0 <= b < bound.len() && a != b
            implies bound[a] != bound[b] by {
            assert(table[bound[a] as int] == Some(a as usize));
            assert(table[bound[b] as int] == Some(b as usize));
        }
    }
}

kernel_loop_fn! {
    fn unbound(ranks: usize) -> (table: Vec<Option<usize>>);
    ensures { table@.len() == ranks, forall|r: int| 0 <= r < ranks ==> #[trigger] table@[r] == None::<usize>, }
    init { let mut table: Vec<Option<usize>> = Vec::new(); }
    while (table.len() < ranks)
    invariant {
        table@.len() <= ranks,
        forall|r: int| 0 <= r < table@.len() ==> #[trigger] table@[r] == None::<usize>,
    }
    decreases { ranks - table@.len() }
    step { table.push(None); }
    after { table }
}

kernel_loop_fn! {
    /// Bind the retained frontier, refusing an origin named twice.
    fn bind_frontier(ranks: usize, frontier: &[u64]) -> (table: Option<Vec<Option<usize>>>);
    ensures {
        table matches Some(t) ==> t@.len() == ranks && resolves(t@, frontier@),
    }
    init {
        let mut table = unbound(ranks);
        let mut at: usize = 0;
    }
    while (at < frontier.len())
    invariant {
        at <= frontier@.len(),
        table@.len() == ranks,
        resolves(table@, frontier@.take(at as int)),
    }
    decreases { frontier@.len() - at }
    step {
        let rank = frontier[at];
        if rank >= ranks as u64 || table[rank as usize].is_some() {
            return None;
        }
        verified! {
            let before = frontier@.take(at as int);
            let after = frontier@.take(at as int + 1);
            assert(after =~= before.push(rank));
        }
        table[rank as usize] = Some(at);
        at += 1;
    }
    after {
        verified! { assert(frontier@.take(at as int) =~= frontier@); }
        Some(table)
    }
}

kernel_loop_fn! {
    /// Bind every carried commit after the frontier. `None` refuses an origin
    /// bound twice, a parent bound by no earlier binding, or a rank outside
    /// `ranks`. Each answer names the bindings of one commit's parents.
    ///
    /// Complexity: O(ranks + frontier + carried).
    pub fn remap_identities(ranks: usize, frontier: &[u64], carried: &[CarriedCommit])
        -> (plan: Option<Vec<ParentSlots>>);
    requires { frontier@.len() + carried@.len() < usize::MAX, }
    ensures {
        plan matches Some(slots) ==> slots@.len() == carried@.len()
            && injective(bindings(frontier@, carried@))
            && forall|i: int| 0 <= i < carried@.len() ==> {
                let (mainline, merged) = #[trigger] slots@[i];
                let bound = bindings(frontier@, carried@);
                mainline < frontier@.len() + i && bound[mainline as int] == carried@[i].1
                    && (merged matches Some(m) ==> m < frontier@.len() + i
                        && carried@[i].2 == Some(bound[m as int]))
                    && (merged is None <==> carried@[i].2 is None)
            },
    }
    init {
        let Some(mut table) = bind_frontier(ranks, frontier) else {
            return None;
        };
        let mut plan: Vec<ParentSlots> = Vec::new();
        let mut at: usize = 0;
        verified! { assert(bindings(frontier@, carried@.take(0)) =~= frontier@); }
    }
    while (at < carried.len())
    invariant {
        frontier@.len() + carried@.len() < usize::MAX,
        at <= carried@.len(),
        table@.len() == ranks,
        plan@.len() == at,
        resolves(table@, bindings(frontier@, carried@.take(at as int))),
        forall|i: int| 0 <= i < at ==> {
            let (mainline, merged) = #[trigger] plan@[i];
            let bound = bindings(frontier@, carried@.take(at as int));
            mainline < frontier@.len() + i && bound[mainline as int] == carried@[i].1
                && (merged matches Some(m) ==> m < frontier@.len() + i
                    && carried@[i].2 == Some(bound[m as int]))
                && (merged is None <==> carried@[i].2 is None)
        },
    }
    decreases { carried@.len() - at }
    step {
        let (origin, mainline, merged) = carried[at];
        if mainline >= ranks as u64 || origin >= ranks as u64 {
            return None;
        }
        let Some(first) = table[mainline as usize] else {
            return None;
        };
        let second = match merged {
            None => None,
            Some(parent) => {
                if parent >= ranks as u64 {
                    return None;
                }
                match table[parent as usize] {
                    None => return None,
                    Some(slot) => Some(slot),
                }
            }
        };
        if table[origin as usize].is_some() {
            return None;
        }
        verified! {
            let before = bindings(frontier@, carried@.take(at as int));
            let after = bindings(frontier@, carried@.take(at as int + 1));
            assert(carried@.take(at as int + 1) =~= carried@.take(at as int).push(carried@[at as int]));
            assert(after =~= before.push(origin));
            assert forall|i: int| 0 <= i < before.len() implies after[i] == before[i] by {}
        }
        table[origin as usize] = Some(frontier.len() + at);
        plan.push((first, second));
        at += 1;
    }
    after {
        verified! {
            assert(carried@.take(at as int) =~= carried@);
            lemma_resolves_injective(table@, bindings(frontier@, carried@));
        }
        Some(plan)
    }
}
