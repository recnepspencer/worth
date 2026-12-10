//! The mint order of a naming batch: Kahn's algorithm over the batch's
//! derivation edges, whose work is bounded by `V + E`, and the exact check
//! that an order lists every node once and puts every edge's source first.
//! Minting uses an order only after the check accepts it.
//!
//! Nodes are `0..n`; `offsets`/`targets` hold each node's outgoing edges in
//! compressed rows: node `v`'s targets are `targets[offsets[v]..offsets[v + 1]]`.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The largest batch the kernel orders.
    pub(crate) const MAX_BATCH: usize = 0x00FF_FFFF;
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn rows_ok(n: nat, offsets: Seq<usize>, targets: Seq<usize>) -> bool {
        &&& n <= MAX_BATCH
        &&& targets.len() <= MAX_BATCH
        &&& offsets.len() == n + 1
        &&& offsets[0] == 0
        &&& offsets[n as int] == targets.len()
        &&& forall|v: int, w: int| 0 <= v <= w <= n ==> #[trigger] offsets[v] <= #[trigger] offsets[w]
        &&& forall|e: int| 0 <= e < targets.len() ==> (#[trigger] targets[e]) < n
    }

    /// `position` inverts `order`, and `order` lists each of `0..n` once.
    pub(crate) open spec fn permutation(n: nat, order: Seq<usize>, position: Seq<usize>) -> bool {
        &&& order.len() == n
        &&& position.len() == n
        &&& forall|i: int| 0 <= i < n ==> (#[trigger] order[i]) < n && position[order[i] as int] == i
    }

    /// Every edge's source comes before its target.
    pub(crate) open spec fn respects(n: nat, offsets: Seq<usize>, targets: Seq<usize>, position: Seq<usize>) -> bool {
        forall|v: int, e: int| #![trigger position[v], targets[e]]
            0 <= v < n && offsets[v] <= e < offsets[v + 1] ==> position[v] < position[targets[e] as int]
    }
}

verus_loop_fn! {
    /// `n` copies of `value`.
    pub(crate) fn filled(n: usize, value: usize) -> (out: Vec<usize>);
    ensures { out@.len() == n, forall|i: int| 0 <= i < n ==> #[trigger] out@[i] == value, }
    init { let mut out: Vec<usize> = Vec::with_capacity(n); }
    while (out.len() < n)
    invariant { out@.len() <= n, forall|i: int| 0 <= i < out@.len() ==> #[trigger] out@[i] == value, }
    decreases { n - out@.len() }
    step { out.push(value); }
    after { out }
}

verus_loop_fn! {
    /// How many edges arrive at each node.
    pub(crate) fn in_degrees(n: usize, targets: &Vec<usize>) -> (degrees: Vec<usize>);
    requires { targets@.len() <= MAX_BATCH, forall|e: int| 0 <= e < targets@.len() ==> (#[trigger] targets@[e]) < n, }
    ensures { degrees@.len() == n, }
    init { let mut degrees = filled(n, 0); let mut e: usize = 0; }
    while (e < targets.len())
    invariant {
        e <= targets@.len(), degrees@.len() == n, targets@.len() <= MAX_BATCH,
        forall|v: int| 0 <= v < n ==> #[trigger] degrees@[v] <= e,
        forall|i: int| 0 <= i < targets@.len() ==> (#[trigger] targets@[i]) < n,
    }
    decreases { targets@.len() - e }
    step {
        let target = targets.get(e).copied().unwrap_or(0);
        let next = degrees.get(target).copied().unwrap_or(0) + 1;
        if let Some(slot) = degrees.get_mut(target) {
            *slot = next;
        }
        e += 1;
    }
    after { degrees }
}

verus_loop_fn! {
    /// Follows node `v`'s edges: each target loses one pending source, and a
    /// target with none left joins `queue`. Returns the edges followed.
    pub(crate) fn release(offsets: &Vec<usize>, targets: &Vec<usize>, v: usize, degrees: &mut Vec<usize>, queue: &mut Vec<usize>) -> (followed: usize);
    requires {
        rows_ok(old(degrees)@.len() as nat, offsets@, targets@),
        v < old(degrees)@.len(),
        forall|i: int| 0 <= i < old(queue)@.len() ==> (#[trigger] old(queue)@[i]) < old(degrees)@.len(),
    }
    ensures {
        final(degrees)@.len() == old(degrees)@.len(),
        followed == offsets@[v + 1] - offsets@[v as int],
        final(queue)@.len() >= old(queue)@.len(),
        forall|i: int| 0 <= i < final(queue)@.len() ==> (#[trigger] final(queue)@[i]) < old(degrees)@.len(),
    }
    init {
        let start = offsets.get(v).copied().unwrap_or(0);
        let mut e = start;
        let end = offsets.get(v + 1).copied().unwrap_or(0);
    }
    while (e < end)
    invariant {
        rows_ok(degrees@.len() as nat, offsets@, targets@),
        degrees@.len() == old(degrees)@.len(),
        v < degrees@.len(), start == offsets@[v as int], start <= e <= end, end == offsets@[v + 1],
        queue@.len() >= old(queue)@.len(),
        forall|i: int| 0 <= i < queue@.len() ==> (#[trigger] queue@[i]) < degrees@.len(),
    }
    decreases { end - e }
    step {
        let target = targets.get(e).copied().unwrap_or(0);
        let pending = degrees.get(target).copied().unwrap_or(0);
        if pending > 0 {
            let left = pending - 1;
            if let Some(slot) = degrees.get_mut(target) {
                *slot = left;
            }
            if left == 0 {
                queue.push(target);
            }
        }
        e += 1;
    }
    after { end - start }
}

verus_loop_fn! {
    /// The nodes no edge arrives at.
    pub(crate) fn sources(degrees: &Vec<usize>) -> (queue: Vec<usize>);
    ensures { queue@.len() <= degrees@.len(), forall|i: int| 0 <= i < queue@.len() ==> (#[trigger] queue@[i]) < degrees@.len(), }
    init { let mut queue: Vec<usize> = Vec::new(); let mut v: usize = 0; }
    while (v < degrees.len())
    invariant { v <= degrees@.len(), queue@.len() <= v, forall|i: int| 0 <= i < queue@.len() ==> (#[trigger] queue@[i]) < v, }
    decreases { degrees@.len() - v }
    step {
        if degrees.get(v).copied().unwrap_or(1) == 0 {
            queue.push(v);
        }
        v += 1;
    }
    after { queue }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// The out-degrees of the nodes below `k` that `popped` marks.
    pub(crate) open spec fn popped_edges(popped: Seq<bool>, offsets: Seq<usize>, k: int) -> int
        decreases k,
    {
        if k <= 0 {
            0
        } else {
            popped_edges(popped, offsets, k - 1) + if popped[k - 1] { offsets[k] - offsets[k - 1] } else { 0 }
        }
    }

    pub(crate) proof fn popped_edges_bounded(popped: Seq<bool>, offsets: Seq<usize>, targets: Seq<usize>, k: int)
        requires rows_ok(popped.len() as nat, offsets, targets), 0 <= k <= popped.len(),
        ensures 0 <= popped_edges(popped, offsets, k) <= offsets[k] - offsets[0],
        decreases k,
    {
        if k > 0 {
            popped_edges_bounded(popped, offsets, targets, k - 1);
            assert(offsets[k - 1] <= offsets[k]);
        }
    }

    pub(crate) proof fn popped_edges_none(popped: Seq<bool>, offsets: Seq<usize>, k: int)
        requires 0 <= k <= popped.len(), forall|i: int| 0 <= i < popped.len() ==> !#[trigger] popped[i],
        ensures popped_edges(popped, offsets, k) == 0,
        decreases k,
    {
        if k > 0 {
            popped_edges_none(popped, offsets, k - 1);
        }
    }

    pub(crate) proof fn popped_edges_mark(popped: Seq<bool>, offsets: Seq<usize>, k: int, v: int)
        requires 0 <= v < popped.len(), !popped[v], 0 <= k <= popped.len(),
        ensures popped_edges(popped.update(v, true), offsets, k)
            == popped_edges(popped, offsets, k) + if v < k { offsets[v + 1] - offsets[v] } else { 0 },
        decreases k,
    {
        if k > 0 {
            popped_edges_mark(popped, offsets, k - 1, v);
        }
    }
}

verus_loop_fn! {
    /// `n` unset flags.
    pub(crate) fn unset(n: usize) -> (out: Vec<bool>);
    ensures { out@.len() == n, forall|i: int| 0 <= i < n ==> !#[trigger] out@[i], }
    init { let mut out: Vec<bool> = Vec::with_capacity(n); }
    while (out.len() < n)
    invariant { out@.len() <= n, forall|i: int| 0 <= i < out@.len() ==> !#[trigger] out@[i], }
    decreases { n - out@.len() }
    step { out.push(false); }
    after { out }
}

verus_loop_fn! {
    /// Kahn's order of the batch and the work it took, or `None` when the
    /// derivation edges hold a cycle. Each node is popped at most once, so
    /// the work is at most `n + E`.
    pub(crate) fn kahn(offsets: &Vec<usize>, targets: &Vec<usize>, n: usize) -> (result: Option<(Vec<usize>, u64)>);
    requires { rows_ok(n as nat, offsets@, targets@), }
    ensures { result matches Some((order, fuel)) ==> order@.len() == n && fuel <= n + targets@.len(), }
    init {
        let mut degrees = in_degrees(n, targets);
        let mut queue = sources(&degrees);
        let mut popped = unset(n);
        let mut head: usize = 0;
        let mut fuel: u64 = 0;
        verified! { popped_edges_none(popped@, offsets@, n as int); }
    }
    while (head < queue.len() && head < n)
    invariant {
        rows_ok(n as nat, offsets@, targets@), degrees@.len() == n, popped@.len() == n,
        head <= n, head <= queue@.len(),
        forall|i: int| 0 <= i < queue@.len() ==> (#[trigger] queue@[i]) < n,
        fuel == head + popped_edges(popped@, offsets@, n as int),
        popped_edges(popped@, offsets@, n as int) <= targets@.len(),
    }
    decreases { n - head }
    step {
        let v = queue.get(head).copied().unwrap_or(0);
        if popped.get(v).copied().unwrap_or(true) {
            return None;
        }
        let followed = release(offsets, targets, v, &mut degrees, &mut queue);
        verified! {
            popped_edges_mark(popped@, offsets@, n as int, v as int);
            popped_edges_bounded(popped@.update(v as int, true), offsets@, targets@, n as int);
        }
        if let Some(flag) = popped.get_mut(v) {
            *flag = true;
        }
        fuel += 1 + u64::try_from(followed).unwrap_or(0);
        head += 1;
    }
    after {
        if head == n && queue.len() == n { Some((queue, fuel)) } else { None }
    }
}

verus_loop_fn! {
    /// The inverse of `order`, or `None` unless it lists each of `0..n` once.
    pub(crate) fn invert(n: usize, order: &Vec<usize>) -> (position: Option<Vec<usize>>);
    requires { n <= MAX_BATCH, }
    ensures { position matches Some(p) ==> permutation(n as nat, order@, p@), }
    init {
        if order.len() != n {
            return None;
        }
        let mut position = filled(n, n);
        let mut i: usize = 0;
    }
    while (i < n)
    invariant {
        order@.len() == n, position@.len() == n, i <= n, n <= MAX_BATCH,
        forall|k: int| 0 <= k < i ==> (#[trigger] order@[k]) < n && position@[order@[k] as int] == k,
    }
    decreases { n - i }
    step {
        let v = order.get(i).copied().unwrap_or(n);
        if v >= n || position.get(v).copied().unwrap_or(0) != n {
            return None;
        }
        if let Some(slot) = position.get_mut(v) {
            *slot = i;
        }
        i += 1;
    }
    after { Some(position) }
}

verus_loop_fn! {
    /// Whether every edge of node `v` points at a node placed after it.
    pub(crate) fn row_respected(offsets: &Vec<usize>, targets: &Vec<usize>, position: &Vec<usize>, v: usize) -> (ok: bool);
    requires { rows_ok(position@.len() as nat, offsets@, targets@), v < position@.len(), }
    ensures { ok <==> forall|e: int| offsets@[v as int] <= e < offsets@[v + 1] ==> position@[v as int] < position@[#[trigger] targets@[e] as int], }
    init {
        let mut e = offsets.get(v).copied().unwrap_or(0);
        let end = offsets.get(v + 1).copied().unwrap_or(0);
    }
    while (e < end)
    invariant {
        rows_ok(position@.len() as nat, offsets@, targets@), v < position@.len(),
        offsets@[v as int] <= e <= end, end == offsets@[v + 1],
        forall|k: int| offsets@[v as int] <= k < e ==> position@[v as int] < position@[#[trigger] targets@[k] as int],
    }
    decreases { end - e }
    step {
        let target = targets.get(e).copied().unwrap_or(0);
        let source_at = position.get(v).copied().unwrap_or(0);
        let target_at = position.get(target).copied().unwrap_or(0);
        if source_at >= target_at {
            return false;
        }
        e += 1;
    }
    after { true }
}

verus_loop_fn! {
    /// Whether `order` is a mint order: each node once, sources first.
    pub(crate) fn check_order(offsets: &Vec<usize>, targets: &Vec<usize>, n: usize, order: &Vec<usize>) -> (ok: bool);
    requires { rows_ok(n as nat, offsets@, targets@), }
    ensures { ok ==> exists|p: Seq<usize>| #[trigger] permutation(n as nat, order@, p) && respects(n as nat, offsets@, targets@, p), }
    init {
        let position = match invert(n, order) {
            Some(position) => position,
            None => return false,
        };
        let mut v: usize = 0;
    }
    while (v < n)
    invariant {
        rows_ok(n as nat, offsets@, targets@), v <= n,
        permutation(n as nat, order@, position@),
        forall|w: int, e: int| #![trigger position@[w], targets@[e]]
            0 <= w < v && offsets@[w] <= e < offsets@[w + 1] ==> position@[w] < position@[targets@[e] as int],
    }
    decreases { n - v }
    step {
        if !row_respected(offsets, targets, &position, v) {
            return false;
        }
        v += 1;
    }
    after { true }
}
