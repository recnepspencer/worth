//! The traversal budget an inherited tally composed from its parents'
//! memoized closures is charged against.
//!
//! Composing charges the entity itself, then each direct parent's closure
//! cost, and composes only while the exact integer total stays within the
//! budget: `1 + Σ cost(p) <= budget`. The charge never wraps or saturates,
//! it does not depend on the order the parents are charged in, and when it
//! fits, the entities a fresh traversal from the entity would expand (the
//! entity and the union of its parents' closures) are at most the charge,
//! so the fresh traversal stays within budget and the composed tally is the
//! fresh one.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::set_lib::lemma_len_union;

#[cfg(verus_keep_ghost)]
verus! {
    /// The exact integer sum of `costs`.
    pub(crate) open spec fn total(costs: Seq<usize>) -> int
        decreases costs.len(),
    {
        if costs.len() == 0 { 0 } else { total(costs.drop_last()) + costs.last() }
    }

    /// One charge: `charged + cost` while it stays within `budget`.
    pub(crate) open spec fn step(budget: usize, charged: usize, cost: usize) -> Option<usize> {
        if charged + cost <= budget { Some((charged + cost) as usize) } else { None }
    }

    /// The charge after the entity and then each of `costs` in order, or
    /// `None` once the budget is passed.
    pub(crate) open spec fn charged(budget: usize, costs: Seq<usize>) -> Option<usize>
        decreases costs.len(),
    {
        if costs.len() == 0 {
            step(budget, 0, 1)
        } else {
            match charged(budget, costs.drop_last()) {
                Some(at) => step(budget, at, costs.last()),
                None => None,
            }
        }
    }

    /// Charging one cost after another is charging their exact total.
    pub(crate) proof fn lemma_charged_is_total(budget: usize, costs: Seq<usize>)
        ensures
            0 <= total(costs),
            charged(budget, costs) == if 1 + total(costs) <= budget {
                Some((1 + total(costs)) as usize)
            } else {
                None
            },
        decreases costs.len(),
    {
        if costs.len() > 0 {
            lemma_charged_is_total(budget, costs.drop_last());
        }
    }

    /// The total does not depend on the order of the costs.
    pub(crate) proof fn lemma_total_order_free(a: Seq<usize>, b: Seq<usize>)
        requires a.to_multiset() =~= b.to_multiset(),
        ensures total(a) == total(b),
        decreases a.len(),
    {
        a.to_multiset_ensures();
        b.to_multiset_ensures();
        if a.len() > 0 {
            let x = a.last();
            assert(a =~= a.drop_last().push(x));
            a.drop_last().to_multiset_ensures();
            assert(a[a.len() - 1] == x && a.contains(x));
            assert(a.to_multiset().count(x) > 0);
            assert(b.contains(x));
            let i = b.index_of(x);
            assert(b.remove(i).to_multiset() =~= b.to_multiset().remove(x));
            assert(a.drop_last().to_multiset() =~= a.to_multiset().remove(x));
            lemma_total_order_free(a.drop_last(), b.remove(i));
            lemma_total_remove(b, i);
        }
    }

    /// Removing one cost lowers the total by that cost.
    pub(crate) proof fn lemma_total_remove(costs: Seq<usize>, i: int)
        requires 0 <= i < costs.len(),
        ensures total(costs) == total(costs.remove(i)) + costs[i],
        decreases costs.len(),
    {
        if i < costs.len() - 1 {
            let rest = costs.drop_last();
            assert(costs.remove(i).drop_last() =~= rest.remove(i));
            assert(costs.remove(i).last() == costs.last());
            lemma_total_remove(rest, i);
        } else {
            assert(costs.remove(i) =~= costs.drop_last());
        }
    }

    /// Whether composing fits the budget does not depend on the order the
    /// parents are charged in, nor does the charge.
    pub(crate) proof fn lemma_charged_order_free(budget: usize, a: Seq<usize>, b: Seq<usize>)
        requires a.to_multiset() =~= b.to_multiset(),
        ensures charged(budget, a) == charged(budget, b),
    {
        lemma_total_order_free(a, b);
        lemma_charged_is_total(budget, a);
        lemma_charged_is_total(budget, b);
    }

    /// Every closure holds at least its own parent, so a composition that
    /// fits charges at least one per parent: charging the parent count
    /// first refuses no composition that would fit.
    pub(crate) proof fn lemma_parents_charge_first(budget: usize, costs: Seq<usize>)
        requires
            forall|i: int| 0 <= i < costs.len() ==> 1 <= #[trigger] costs[i],
            charged(budget, costs) is Some,
        ensures 1 + costs.len() <= budget,
    {
        lemma_charged_is_total(budget, costs);
        lemma_total_counts_each(costs);
    }

    /// Costs of at least one each total at least their count.
    proof fn lemma_total_counts_each(costs: Seq<usize>)
        requires forall|i: int| 0 <= i < costs.len() ==> 1 <= #[trigger] costs[i],
        ensures costs.len() <= total(costs),
        decreases costs.len(),
    {
        if costs.len() > 0 {
            let rest = costs.drop_last();
            assert(forall|i: int| 0 <= i < rest.len() ==> rest[i] == costs[i]);
            lemma_total_counts_each(rest);
        }
    }

    /// Every entity reached from one of `closures`.
    pub(crate) open spec fn reached<E>(closures: Seq<Set<E>>) -> Set<E>
        decreases closures.len(),
    {
        if closures.len() == 0 {
            Set::empty()
        } else {
            reached(closures.drop_last()).union(closures.last())
        }
    }

    /// The entities reached from closures, each at most its cost, are at
    /// most the total cost.
    pub(crate) proof fn lemma_reached_within<E>(closures: Seq<Set<E>>, costs: Seq<usize>)
        requires
            closures.len() == costs.len(),
            forall|i: int| 0 <= i < closures.len()
                ==> #[trigger] closures[i].len() <= costs[i],
        ensures reached(closures).len() <= total(costs),
        decreases closures.len(),
    {
        if closures.len() > 0 {
            let (rest, last) = (closures.drop_last(), closures.last());
            assert(last.len() <= costs.last());
            lemma_reached_within(rest, costs.drop_last());
            lemma_len_union(reached(rest), last);
        }
    }

    /// When composing fits, a fresh traversal from `entity`, which expands
    /// the entity and everything its parents' closures reach, expands at
    /// most the charge and so stays within the budget.
    pub(crate) proof fn lemma_composed_bounds_fresh<E>(
        budget: usize, entity: E, closures: Seq<Set<E>>, costs: Seq<usize>,
    )
        requires
            closures.len() == costs.len(),
            forall|i: int| 0 <= i < closures.len()
                ==> #[trigger] closures[i].len() <= costs[i],
            charged(budget, costs) is Some,
        ensures
            reached(closures).insert(entity).len() <= charged(budget, costs)->0,
            charged(budget, costs)->0 <= budget,
    {
        lemma_reached_within(closures, costs);
        lemma_charged_is_total(budget, costs);
    }
}

verus_fn! {
    /// The charge for the entity itself, before any parent: `None` when the
    /// budget admits not even that.
    pub(crate) fn charge_root(budget: usize) -> (root: Option<usize>);
    ensures { root == charged(budget, Seq::<usize>::empty()), }
    body {
        if budget >= 1 { Some(1) } else { None }
    }
}

verus_fn! {
    /// `charged` plus `cost`, or `None` when the exact integer sum passes
    /// `budget`.
    pub(crate) fn charge(budget: usize, charged: usize, cost: usize) -> (next: Option<usize>);
    requires { charged <= budget, }
    ensures {
        next == step(budget, charged, cost),
        next is Some ==> next->0 <= budget,
    }
    body {
        if cost <= budget - charged { Some(charged + cost) } else { None }
    }
}
