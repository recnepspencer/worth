//! Walk pending revalidation edges. A cutoff returns no next edges.
//!
//! The scheduler takes one pop per scheduled edge and one push per edge
//! discovered below a settled node. Node projection and index edit work is
//! charged separately by the caller.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! resolve_cone {
    ($state:ident, $edges:ident, $fuel:ident, $step:ident,
     $remaining:ident, $next:ident, $children:ident,
     $edge_invariants:ident, $child_invariants:ident, $charge:ident, $record:ident) => {{
        let mut $remaining = $fuel;
        $edge_invariants! {
            ($remaining), while !$edges.is_empty(),
            {
                if $remaining == 0 {
                    return Ok(None);
                }
                $remaining -= 1;
                let (consumer, producer) = match $edges.pop() {
                    Some(edge) => edge,
                    None => return Ok(None),
                };
                $charge!();
                let (state, children) = match $step($state, consumer, producer, $edges.len()) {
                    Ok(transition) => transition,
                    Err(cause) => return Err(cause),
                };
                $state = state;
                if let Some($children) = children {
                    let mut $next = 0;
                    $child_invariants! {
                        ($next, $children, consumer), while $next < $children.len(),
                        {
                            if $edges.len() == usize::MAX {
                                return Ok(None);
                            }
                            $edges.push(($children[$next], consumer));
                            $next += 1;
                        }
                    }
                    $record!($children);
                }
            }
        }
        Ok(Some($state))
    }};
}

#[cfg(not(verus_keep_ghost))]
macro_rules! runtime_loop {
    (($($local:ident),*), while $condition:expr, $body:block) => {
        while $condition $body
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! no_record {
    ($($token:tt)*) => {};
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn resolve<N: Copy, S, E>(
    mut state: S,
    mut edges: Vec<(N, N)>,
    fuel: usize,
    step: impl Fn(S, N, N, usize) -> Result<(S, Option<Vec<N>>), E>,
) -> Result<Option<S>, E> {
    resolve_cone!(
        state,
        edges,
        fuel,
        step,
        remaining,
        next,
        children,
        runtime_loop,
        runtime_loop,
        no_record,
        no_record
    )
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn resolve<N: Copy, S, E, F: Fn(S, N, N, usize) -> Result<(S, Option<Vec<N>>), E>>(
        mut state: S,
        mut edges: Vec<(N, N)>,
        fuel: usize,
        step: F,
    ) -> (outcome: Result<Option<S>, E>)
        requires forall |s: S, consumer: N, producer: N, pending: usize|
            step.requires((s, consumer, producer, pending)),
    {
        let ghost initial_edges = edges@.len();
        let ghost mut scheduled = initial_edges;
        let ghost mut resolved = 0nat;
        let ghost mut expanded = 0nat;
        let ghost mut steps = 1nat;
        broadcast use vstd::std_specs::vec::group_vec_axioms;

        macro_rules! edge_invariants {
            (($remaining:ident), while $condition:expr, $body:block) => { verus_exec_expr! {{
                while $condition
                    invariant
                        forall |s: S, consumer: N, producer: N, pending: usize|
                            step.requires((s, consumer, producer, pending)),
                        resolved + edges@.len() == scheduled,
                        expanded <= resolved,
                        resolved + $remaining == fuel,
                        steps == 1 + resolved + expanded + scheduled - initial_edges,
                    decreases $remaining,
                $body
                assert(resolved == scheduled);
                let ghost cone_fuel = 1 + expanded + 2 * scheduled;
                assert(steps <= cone_fuel);
            }}};
        }

        macro_rules! child_invariants {
            (($next:ident, $children:ident, $producer:ident), while $condition:expr, $body:block) => { verus_exec_expr! {{
                let ghost before = edges@;
                let ghost added = Seq::new($children@.len(), |index: int| ($children@[index], $producer));
                while $condition
                    invariant
                        $next <= $children@.len(),
                        resolved + edges@.len() == scheduled + $next,
                        edges@ =~= before + added.take($next as int),
                        added.len() == $children@.len(),
                        forall |i: int| 0 <= i < added.len()
                            ==> #[trigger] added[i] == ($children@[i], $producer),
                    decreases $children@.len() - $next,
                {
                    let ghost prior = $next as int;
                    let ghost prefix = edges@;
                    $body;
                    proof {
                        assert(added[prior] == ($children@[prior], $producer));
                        assert(added.take(prior + 1) =~= added.take(prior).push(added[prior]));
                        assert(edges@ =~= prefix.push(added[prior]));
                        assert(edges@ =~= before + added.take($next as int));
                    }
                }
                assert(edges@ =~= before + added);
            }}};
        }

        macro_rules! charge_edge {
            () => { verus_exec_expr! {
                proof {
                    resolved = resolved + 1;
                    steps = steps + 1;
                }
            }};
        }

        macro_rules! record_children {
            ($children:ident) => { verus_exec_expr! {
                proof {
                    expanded = expanded + 1;
                    scheduled = scheduled + $children@.len();
                    steps = steps + 1 + $children@.len();
                }
            }};
        }

        resolve_cone!(state, edges, fuel, step, remaining, next, children,
            edge_invariants, child_invariants, charge_edge, record_children)
    }
}
