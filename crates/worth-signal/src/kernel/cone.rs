//! The dirty cone: every node a set of seeds may have changed, found by one
//! breadth-first walk over dependents, and what finding them cost.
//!
//! The walk charges four kinds of work, each against its own bound: one index
//! unit per seed the reverse index handed in, one node unit per node newly
//! entering the cone, one edge unit per dependent edge leaving such a node,
//! and one callback unit per subscribed node among them. A node already in
//! the cone stops the walk, so the node and edge charges equal the size and
//! out-degree sum of the newly entered nodes, each counted once.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use super::flags::NodeFlags;
#[cfg(verus_keep_ghost)]
use super::paged::paged;
use super::paged::{paged_at, paged_get, paged_len, Paged};

verus_items! {
    /// The most nodes a graph holds, and the most dependents one node has.
    pub(crate) const MAX_NODES: usize = 0xFFFF_FFFF;

    /// What extending the cone cost, each kind of work counted on its own.
    pub(crate) struct ConeFuel {
        pub(crate) index: u64,
        pub(crate) nodes: u64,
        pub(crate) edges: u64,
        pub(crate) callbacks: u64,
    }

    /// The nodes that newly entered the cone, in walk order, and the cost.
    pub(crate) struct Cone {
        pub(crate) entered: Vec<usize>,
        pub(crate) fuel: ConeFuel,
        /// Inspection only: exclusive ends of completed layers.
        pub(crate) ends: Vec<usize>,
        pub(crate) truncated: bool,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Every node's dependents are paged, every dependent named is a node,
    /// and neither the node count nor any node's dependent count passes
    /// [`MAX_NODES`].
    pub(crate) open spec fn well_formed(dependents: Seq<Paged<usize>>) -> bool {
        &&& dependents.len() <= MAX_NODES
        &&& forall|v: int| 0 <= v < dependents.len() ==> paged(#[trigger] dependents[v])
        &&& forall|v: int| 0 <= v < dependents.len() ==> #[trigger] dependents[v]@.len() <= MAX_NODES
        &&& forall|v: int, e: int| 0 <= v < dependents.len() && 0 <= e < dependents[v]@.len()
            ==> (#[trigger] dependents[v]@[e]) < dependents.len()
    }

    /// A marked node's dependents are all marked.
    pub(crate) open spec fn closed(marks: Seq<bool>, dependents: Seq<Paged<usize>>) -> bool {
        forall|v: int, e: int| 0 <= v < marks.len() && marks[v] && 0 <= e < dependents[v]@.len()
            ==> marks[(#[trigger] dependents[v]@[e]) as int]
    }

    pub(crate) open spec fn count_true(s: Seq<bool>) -> nat
        decreases s.len(),
    {
        if s.len() == 0 { 0 } else { count_true(s.drop_last()) + if s.last() { 1nat } else { 0nat } }
    }

    /// The out-degrees of `nodes`, summed: the edges a walk follows out of them.
    pub(crate) open spec fn degree_sum(dependents: Seq<Paged<usize>>, nodes: Seq<usize>) -> nat
        decreases nodes.len(),
    {
        if nodes.len() == 0 {
            0
        } else {
            degree_sum(dependents, nodes.drop_last()) + dependents[nodes.last() as int]@.len()
        }
    }

    /// How many of `nodes` are subscribed: the wakes the walk owes.
    pub(crate) open spec fn subscribed_count(subscribed: Seq<bool>, nodes: Seq<usize>) -> nat
        decreases nodes.len(),
    {
        if nodes.len() == 0 {
            0
        } else {
            subscribed_count(subscribed, nodes.drop_last())
                + if subscribed[nodes.last() as int] { 1nat } else { 0nat }
        }
    }

    /// `entered` names exactly the nodes `after` marks and `before` did not,
    /// each once.
    pub(crate) open spec fn entered_exactly(entered: Seq<usize>, before: Seq<bool>, after: Seq<bool>) -> bool {
        &&& after.len() == before.len()
        &&& forall|v: int| 0 <= v < before.len() && before[v] ==> after[v]
        &&& forall|i: int| 0 <= i < entered.len() ==> {
            &&& (#[trigger] entered[i]) < after.len()
            &&& after[entered[i] as int]
            &&& !before[entered[i] as int]
        }
        &&& forall|i: int, j: int| 0 <= i < j < entered.len() ==> entered[i] != entered[j]
        &&& forall|v: int| 0 <= v < after.len() && after[v] && !before[v]
            ==> exists|i: int| 0 <= i < entered.len() && entered[i] == v
        &&& entered.len() + count_true(before) == count_true(after)
    }

    proof fn lemma_count_true_set(s: Seq<bool>, i: int)
        requires 0 <= i < s.len(), !s[i],
        ensures count_true(s.update(i, true)) == count_true(s) + 1,
        decreases s.len(),
    {
        let t = s.update(i, true);
        if i == s.len() - 1 {
            assert(t.drop_last() =~= s.drop_last());
        } else {
            assert(t.drop_last() =~= s.drop_last().update(i, true));
            lemma_count_true_set(s.drop_last(), i);
        }
    }

    proof fn lemma_count_true_bound(s: Seq<bool>)
        ensures count_true(s) <= s.len(),
        decreases s.len(),
    {
        if s.len() > 0 {
            lemma_count_true_bound(s.drop_last());
        }
    }

    proof fn lemma_subscribed_bound(subscribed: Seq<bool>, nodes: Seq<usize>)
        ensures subscribed_count(subscribed, nodes) <= nodes.len(),
        decreases nodes.len(),
    {
        if nodes.len() > 0 {
            lemma_subscribed_bound(subscribed, nodes.drop_last());
        }
    }

    proof fn lemma_degree_bound(dependents: Seq<Paged<usize>>, nodes: Seq<usize>)
        requires
            well_formed(dependents),
            forall|i: int| 0 <= i < nodes.len() ==> (#[trigger] nodes[i]) < dependents.len(),
        ensures degree_sum(dependents, nodes) <= nodes.len() * MAX_NODES,
        decreases nodes.len(),
    {
        if nodes.len() > 0 {
            let rest = nodes.drop_last();
            assert forall|i: int| 0 <= i < rest.len() implies (#[trigger] rest[i]) < dependents.len() by {
                assert(rest[i] == nodes[i]);
            }
            lemma_degree_bound(dependents, rest);
            assert(dependents[nodes.last() as int]@.len() <= MAX_NODES);
            assert(nodes.len() * MAX_NODES == rest.len() * MAX_NODES + MAX_NODES) by (nonlinear_arith)
                requires nodes.len() == rest.len() + 1;
        }
    }
}

verus_loop_fn! {
    /// Extends the cone `marks` describes by `seeds` and everything
    /// downstream of them, seeds first, then breadth-first. `marks` must
    /// already be closed: a marked node's dependents are marked, so the walk
    /// stops at the old cone's edge. Inspection takes a bounded prefix,
    /// direct readers at depth one. Only seeing a further new node
    /// certifies truncation. Invalidation always takes the full closure.
    pub(crate) fn extend_cone<S: NodeFlags, M: NodeFlags>(
        dependents: &Paged<Paged<usize>>,
        subscribed: &S,
        seeds: &[usize],
        marks: &mut M,
        inspection: Option<(usize, usize)>,
    ) -> (cone: Cone);
    requires {
        paged(*dependents),
        well_formed(dependents@),
        old(marks)@.len() == dependents@.len(),
        subscribed@.len() == dependents@.len(),
        closed(old(marks)@, dependents@),
        forall|i: int| 0 <= i < seeds@.len() ==> (#[trigger] seeds@[i]) < dependents@.len(),
    }
    ensures {
        cone.truncated ==> inspection.is_some(),
        inspection.is_some() ==> cone.entered@.len() <= inspection.unwrap().1,
        !cone.truncated ==> closed(final(marks)@, dependents@),
        !cone.truncated ==> forall|i: int| 0 <= i < seeds@.len() ==> final(marks)@[(#[trigger] seeds@[i]) as int],
        entered_exactly(cone.entered@, old(marks)@, final(marks)@),
        !cone.truncated ==> cone.fuel.index as int == seeds@.len(),
        cone.fuel.nodes as int == cone.entered@.len(),
        cone.fuel.nodes <= dependents@.len(),
        !cone.truncated ==> cone.fuel.edges as int == degree_sum(dependents@, cone.entered@),
        cone.fuel.callbacks as int == subscribed_count(subscribed@, cone.entered@),
        cone.fuel.callbacks <= cone.fuel.nodes,
    }
    init {
        let mut ends: Vec<usize> = Vec::new();
        let mut entered: Vec<usize> = Vec::new();
        let mut next: usize = 0;
        let mut head: usize = 0;
        let mut edge: usize = 0;
        let mut edges: u64 = 0;
        let mut callbacks: u64 = 0;
        verified! {
            assert(entered@.take(0) =~= Seq::<usize>::empty());
        }
    }
    while (next < seeds.len() || head < entered.len())
    invariant {
        paged(*dependents),
        well_formed(dependents@),
        marks@.len() == dependents@.len(),
        subscribed@.len() == dependents@.len(),
        closed(old(marks)@, dependents@),
        forall|i: int| 0 <= i < seeds@.len() ==> (#[trigger] seeds@[i]) < dependents@.len(),
        entered_exactly(entered@, old(marks)@, marks@),
        inspection.is_some() ==> entered@.len() <= inspection.unwrap().1,
        next <= seeds@.len(),
        forall|i: int| 0 <= i < next ==> marks@[(#[trigger] seeds@[i]) as int],
        next < seeds@.len() ==> head == 0 && edge == 0 && edges == 0,
        head <= entered@.len(),
        head < entered@.len() ==> edge <= dependents@[entered@[head as int] as int]@.len(),
        head == entered@.len() ==> edge == 0,
        forall|i: int, e: int| 0 <= i < head && 0 <= e < dependents@[entered@[i] as int]@.len()
            ==> marks@[(#[trigger] dependents@[entered@[i] as int]@[e]) as int],
        head < entered@.len() ==> forall|e: int| 0 <= e < edge
            ==> marks@[(#[trigger] dependents@[entered@[head as int] as int]@[e]) as int],
        edges as int == degree_sum(dependents@, entered@.take(head as int)) + edge,
        callbacks as int == subscribed_count(subscribed@, entered@),
    }
    decreases {
        seeds@.len() - next,
        dependents@.len() - head,
        dependents@[entered@[head as int] as int]@.len() - edge,
    }
    step {
        verified! {
            lemma_subscribed_bound(subscribed@, entered@);
            lemma_count_true_bound(marks@);
            lemma_count_true_bound(old(marks)@);
            assert(entered@.len() <= dependents@.len());
        }
        if next < seeds.len() {
            // The loop runs this branch only below `seeds.len()`.
            let seed = seeds.get(next).copied().unwrap_or(0);
            if !marks.flag(seed) {
                let limited = match inspection {
                    Some((depth, nodes)) => depth == 0 || entered.len() >= nodes,
                    None => false,
                };
                if limited {
                    let nodes = u64::try_from(entered.len()).ok().unwrap_or(u64::MAX);
                    let index = u64::try_from(next).ok().unwrap_or(u64::MAX);
                    return Cone {
                        entered, ends, truncated: true,
                        fuel: ConeFuel { index, nodes, edges, callbacks },
                    };
                }
                verified! {
                    lemma_enter_exact(entered@, old(marks)@, marks@, seed);
                    lemma_count_true_set(marks@, seed as int);
                    lemma_count_true_bound(marks@.update(seed as int, true));
                }
                enter(subscribed, seed, marks, &mut entered, &mut callbacks);
                verified! {
                    assert(entered@.take(0) =~= Seq::<usize>::empty());
                }
            }
            next += 1;
        } else {
            // Record the previous breadth-first wave before expanding it.
            if inspection.is_some() && head == ends.last().copied().unwrap_or(0) {
                ends.push(entered.len());
            }
            // The loop runs this branch only below `entered.len()`.
            let node = entered.get(head).copied().unwrap_or(0);
            verified! {
                let done = entered@.take(head as int);
                assert forall|i: int| 0 <= i < done.len() implies (#[trigger] done[i]) < dependents@.len() by {
                    assert(done[i] == entered@[i]);
                }
                lemma_degree_bound(dependents@, done);
                let sum = degree_sum(dependents@, done);
                assert(sum + edge < 0xFFFF_FFFF_FFFF_FFFFint) by (nonlinear_arith)
                    requires sum <= done.len() * MAX_NODES, done.len() == head, head < MAX_NODES,
                        edge <= MAX_NODES;
            }
            let out = paged_get(dependents, node);
            if edge < paged_len(out) {
                let target = paged_at(out, edge);
                if !marks.flag(target) {
                    let limited = match inspection {
                        Some((depth, nodes)) => ends.len() >= depth || entered.len() >= nodes,
                        None => false,
                    };
                    if limited {
                        let nodes = u64::try_from(entered.len()).ok().unwrap_or(u64::MAX);
                        let index = u64::try_from(next).ok().unwrap_or(u64::MAX);
                        return Cone {
                            entered, ends, truncated: true,
                            fuel: ConeFuel { index, nodes, edges, callbacks },
                        };
                    }
                    verified! {
                        lemma_enter_exact(entered@, old(marks)@, marks@, target);
                    lemma_count_true_set(marks@, target as int);
                    lemma_count_true_bound(marks@.update(target as int, true));
                        assert(entered@.push(target).take(head as int) =~= entered@.take(head as int));
                    }
                    enter(subscribed, target, marks, &mut entered, &mut callbacks);
                }
                edges += 1;
                edge += 1;
            } else {
                verified! {
                    let prefix = entered@.take(head as int + 1);
                    assert(prefix.drop_last() =~= entered@.take(head as int));
                    assert(prefix.last() == node);
                }
                head += 1;
                edge = 0;
            }
        }
    }
    after {
        verified! {
            assert(entered@.take(head as int) =~= entered@);
            assert forall|v: int, e: int| 0 <= v < marks@.len() && marks@[v] && 0 <= e < dependents@[v]@.len()
                implies marks@[(#[trigger] dependents@[v]@[e]) as int] by {
                if !old(marks)@[v] {
                    let i = choose|i: int| 0 <= i < entered@.len() && entered@[i] == v;
                    assert(dependents@[entered@[i] as int]@[e] == dependents@[v]@[e]);
                }
            }
            lemma_subscribed_bound(subscribed@, entered@);
            lemma_count_true_bound(marks@);
        }
        // Both lengths are at most `MAX_NODES`, so neither saturates.
        let nodes = u64::try_from(entered.len()).ok().unwrap_or(u64::MAX);
        let index = u64::try_from(seeds.len()).ok().unwrap_or(u64::MAX);
        Cone {
            entered, ends, truncated: false,
            fuel: ConeFuel { index, nodes, edges, callbacks },
        }
    }
}

verus_fn! {
    /// Marks the unmarked `node` and appends it to the cone.
    fn enter<S: NodeFlags, M: NodeFlags>(subscribed: &S, node: usize, marks: &mut M, entered: &mut Vec<usize>, callbacks: &mut u64) -> (done: ());
    requires {
        node < old(marks)@.len(),
        !old(marks)@[node as int],
        subscribed@.len() == old(marks)@.len(),
        old(marks)@.len() <= MAX_NODES,
        *old(callbacks) as int == subscribed_count(subscribed@, old(entered)@),
        old(entered)@.len() < old(marks)@.len(),
    }
    ensures {
        final(marks)@ == old(marks)@.update(node as int, true),
        final(entered)@ == old(entered)@.push(node),
        *final(callbacks) as int == subscribed_count(subscribed@, final(entered)@),
    }
    body {
        verified! {
            lemma_subscribed_bound(subscribed@, old(entered)@);
            assert(old(entered)@.push(node).drop_last() =~= old(entered)@);
        }
        marks.raise(node);
        entered.push(node);
        if subscribed.flag(node) {
            *callbacks += 1;
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// Entering an unmarked node keeps `entered` exact.
    proof fn lemma_enter_exact(entered: Seq<usize>, before: Seq<bool>, marks: Seq<bool>, node: usize)
        requires
            entered_exactly(entered, before, marks),
            node < marks.len(),
            !marks[node as int],
        ensures entered_exactly(entered.push(node), before, marks.update(node as int, true)),
    {
        let after = marks.update(node as int, true);
        let listed = entered.push(node);
        lemma_count_true_set(marks, node as int);
        assert(!before[node as int]);
        assert forall|v: int| 0 <= v < after.len() && after[v] && !before[v]
            implies exists|i: int| 0 <= i < listed.len() && listed[i] == v by {
            if v == node as int {
                assert(listed[listed.len() - 1] == v);
            } else {
                let i = choose|i: int| 0 <= i < entered.len() && entered[i] == v;
                assert(listed[i] == v);
            }
        }
    }
}
