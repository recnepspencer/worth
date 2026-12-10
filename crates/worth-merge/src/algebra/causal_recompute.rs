//! Currency of an observed semantic read at a proposed merge result.

use crate::algebra::canonical_bytes::same_image;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

merge_loop_fn! {
    /// Compare exact original observations with the merged images of the same reads.
    /// The caller aligns the reads by identity and uses one canonical value codec.
    /// Complexity: O(read count + compared bytes).
    pub fn verify_causal_read_set_currency(
        observed: &[Option<Vec<u8>>],
        merged: &[Option<Vec<u8>>],
    ) -> (current: bool);
    ensures {
        current <==> observed@.len() == merged@.len() &&
            forall|i: int| 0 <= i < observed@.len() ==>
                crate::algebra::canonical_bytes::image_eq(#[trigger] observed@[i], merged@[i]),
    }
    init {
        let mut index: usize = 0;
        if observed.len() != merged.len() {
            return false;
        }
    }
    while (index < observed.len() && match (observed.get(index), merged.get(index)) {
        (Some(seen), Some(now)) => same_image(seen, now),
        _ => false,
    })
    invariant {
        observed@.len() == merged@.len(),
        index <= observed@.len(),
        forall|i: int| 0 <= i < index ==>
            crate::algebra::canonical_bytes::image_eq(#[trigger] observed@[i], merged@[i]),
    }
    decreases { observed@.len() - index }
    step { index += 1; }
    after {
        if index < observed.len() {
            verified! { assert(!crate::algebra::canonical_bytes::image_eq(observed@[index as int], merged@[index as int])); }
            false
        } else {
            true
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn ordered_dependencies(parents: Seq<Vec<usize>>) -> bool {
        forall|node: int, edge: int| 0 <= node < parents.len() && 0 <= edge < parents[node]@.len()
            ==> #[trigger] parents[node]@[edge] < node
    }

    pub open spec fn follows_dependency(
        selected: Seq<bool>, parents: Seq<usize>,
    ) -> bool {
        exists|edge: int| 0 <= edge < parents.len()
            && parents[edge] < selected.len() && selected[#[trigger] parents[edge] as int]
    }
}

merge_loop_fn! {
    fn follows_selected_parent(selected: &[bool], parents: &[usize], was_changed: bool)
        -> (affected: Option<bool>);
    ensures {
        affected.is_some() <==> forall|edge: int| 0 <= edge < parents@.len()
            ==> #[trigger] parents@[edge] < selected@.len(),
        affected.is_some() ==> affected.unwrap() == (was_changed || follows_dependency(selected@, parents@)),
    }
    init {
        let mut affected = was_changed;
        let mut edge: usize = 0;
    }
    while (edge < parents.len())
    invariant {
        edge <= parents@.len(),
        forall|i: int| 0 <= i < edge ==> #[trigger] parents@[i] < selected@.len(),
        affected == (was_changed || follows_dependency(selected@, parents@.take(edge as int))),
    }
    decreases { parents@.len() - edge }
    step {
        let Some(&parent) = parents.get(edge) else {
            return None;
        };
        let Some(&parent_selected) = selected.get(parent) else {
            verified! { assert(parents@[edge as int] >= selected@.len()); }
            return None;
        };
        verified! {
            let earlier = parents@.take(edge as int);
            let next = parents@.take(edge as int + 1);
            assert(next[edge as int] == parent);
            assert(follows_dependency(selected@, next) == (follows_dependency(selected@, earlier) || selected@[parent as int])) by {
                if follows_dependency(selected@, next) {
                    let i = choose|i: int| 0 <= i < next.len() && next[i] < selected@.len() && selected@[next[i] as int];
                    if i < edge { assert(earlier[i] == next[i]); }
                }
                if follows_dependency(selected@, earlier) {
                    let i = choose|i: int| 0 <= i < earlier.len() && earlier[i] < selected@.len() && selected@[earlier[i] as int];
                    assert(next[i] == earlier[i]);
                }
            }
        }
        affected = affected || parent_selected;
        edge += 1;
    }
    after {
        verified! { assert(parents@.take(edge as int) =~= parents@); }
        Some(affected)
    }
}

merge_loop_fn! {
    /// Identify the affected outputs of an admitted, topologically ordered dependency roster.
    /// Each direct change is indexed by its output and each parent is an earlier output.
    /// Returns `None` for an invalid roster. Complexity: O(outputs + edges).
    pub fn select_affected_outputs(changed: &[bool], parents: &[Vec<usize>])
        -> (affected: Option<Vec<bool>>);
    ensures {
        affected.is_some() <==> changed@.len() == parents@.len() && ordered_dependencies(parents@),
        affected.is_some() ==> component_selection(affected.unwrap()@, changed@, parents@),
    }
    init {
        if changed.len() != parents.len() {
            return None;
        }
        let mut outputs = Vec::<bool>::new();
        let mut node: usize = 0;
    }
    while (node < changed.len())
    invariant {
        changed@.len() == parents@.len(),
        node <= changed@.len(),
        outputs@.len() == node,
        forall|i: int, edge: int| 0 <= i < node && 0 <= edge < parents@[i]@.len()
            ==> #[trigger] parents@[i]@[edge] < i,
        forall|i: int| 0 <= i < node ==>
            #[trigger] outputs@[i] == (changed@[i] || follows_dependency(outputs@.take(i), parents@[i]@)),
    }
    decreases { changed@.len() - node }
    step {
        let (Some(row), Some(&was_changed)) = (parents.get(node), changed.get(node)) else {
            return None;
        };
        let outcome = follows_selected_parent(outputs.as_slice(), row.as_slice(), was_changed);
        let Some(affected) = outcome else {
            return None;
        };
        outputs.push(affected);
        verified! {
            let prior = outputs@.drop_last();
            assert forall|i: int| 0 <= i <= node implies #[trigger] outputs@[i] ==
                (changed@[i] || follows_dependency(outputs@.take(i), parents@[i]@)) by {
                assert(outputs@.take(i) =~= prior.take(i));
                if i == node { assert(prior.take(i) =~= prior); }
            }
        }
        node += 1;
    }
    after { Some(outputs) }
}

#[cfg(verus_keep_ghost)]
verus! {
    // A path lists the affected component and successively earlier inputs.
    // Its last component supplies a directly changed member of the original graph.
    pub open spec fn path_to_change(path: Seq<int>, changed: Seq<bool>, parents: Seq<Vec<usize>>) -> bool
        decreases path.len()
    {
        path.len() > 0 && 0 <= path.first() < changed.len() &&
            if path.len() == 1 {
                changed[path.first()]
            } else {
                let row = parents[path.first()]@;
                (exists|edge: int| 0 <= edge < row.len() && #[trigger] row[edge] as int == path[1])
                    && path_to_change(path.drop_first(), changed, parents)
            }
    }

    pub open spec fn component_selection(selected: Seq<bool>, changed: Seq<bool>,
        parents: Seq<Vec<usize>>) -> bool {
        &&& selected.len() == changed.len()
        &&& selected.len() == parents.len()
        &&& ordered_dependencies(parents)
        &&& forall|node: int| 0 <= node < selected.len() ==>
            #[trigger] selected[node] == (changed[node]
                || follows_dependency(selected.take(node), parents[node]@))
    }

    pub proof fn changed_and_transitive_consumers_selected(
        selected: Seq<bool>, changed: Seq<bool>, parents: Seq<Vec<usize>>, path: Seq<int>,
    )
        requires
            component_selection(selected, changed, parents),
            path_to_change(path, changed, parents),
        ensures selected[path.first()],
        decreases path.len(),
    {
        let node = path.first();
        reveal_with_fuel(path_to_change, 2);
        if path.len() > 1 {
            let tail = path.drop_first();
            changed_and_transitive_consumers_selected(selected, changed, parents, tail);
            let row = parents[node]@;
            let edge = choose|edge: int| 0 <= edge < row.len() && #[trigger] row[edge] as int == path[1];
            let parent = parents[node]@[edge] as int;
            assert(parent < node);
            assert(selected.take(node)[parent] == selected[tail.first()]);
            assert(follows_dependency(selected.take(node), parents[node]@));
        }
    }

    // Any region with no directly changed component and closed under dependencies
    // stays untouched. In particular this applies to an unaffected acyclic
    // sibling, even when a cyclic SCC elsewhere contains changed members.
    pub proof fn unaffected_acyclic_components_untouched(
        selected: Seq<bool>, changed: Seq<bool>, parents: Seq<Vec<usize>>,
        region: Set<int>, node: int,
    )
        requires
            component_selection(selected, changed, parents),
            0 <= node < selected.len(),
            region.contains(node),
            forall|i: int| 0 <= i < changed.len() && region.contains(i)
                ==> !(#[trigger] changed[i]),
            forall|i: int, edge: int| 0 <= i < parents.len() && region.contains(i)
                && 0 <= edge < parents[i]@.len() ==>
                    region.contains(#[trigger] parents[i]@[edge] as int),
        ensures !selected[node],
        decreases node,
    {
        if selected[node] {
            assert(!changed[node]);
            let prefix = selected.take(node);
            assert(follows_dependency(prefix, parents[node]@));
            let edge = choose|edge: int| 0 <= edge < parents[node]@.len()
                && parents[node]@[edge] < prefix.len() && prefix[parents[node]@[edge] as int];
            let parent = parents[node]@[edge] as int;
            assert(region.contains(parent));
            unaffected_acyclic_components_untouched(selected, changed, parents, region, parent);
            assert(prefix[parent] == selected[parent]);
        }
    }
}

#[cfg(not(verus_keep_ghost))]
mod components;
#[cfg(not(verus_keep_ghost))]
pub use components::selected_in_order;
