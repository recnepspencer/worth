//! Reconcile one conditional's declared arms and its complete projected rows.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

merge_fn! {
    /// The newly selected arm and the former arm, if it ceased to be active.
    pub fn reconcile_active_arm(previous: Option<u64>, selected: Option<u64>)
        -> (arms: (Option<u64>, Option<u64>));
    ensures {
        arms.0 == selected,
        arms.1 == if previous == selected { None } else { previous },
    }
    body {
        let retired = if previous == selected { None } else { previous };
        (selected, retired)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn active_projection(rows: Seq<(u64, u64)>, selected: Option<u64>)
        -> Seq<(u64, u64)>
        decreases rows.len(),
    {
        if rows.len() == 0 {
            Seq::empty()
        } else {
            let prior = active_projection(rows.drop_last(), selected);
            if Some(rows.last().0) == selected { prior.push(rows.last()) } else { prior }
        }
    }
}

merge_loop_fn! {
    /// Keep exactly the rows of the selected arm, in their original order.
    /// Each row pairs an arm identity with a projection identity. The caller
    /// supplies the complete projection of one conditional.
    /// Complexity: O(rows).
    pub fn retire_inactive_arm_projection(rows: &[(u64, u64)], selected: Option<u64>)
        -> (kept: Vec<(u64, u64)>);
    ensures { kept@ == active_projection(rows@, selected), }
    init {
        let mut kept: Vec<(u64, u64)> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(rows@.take(0) =~= Seq::<(u64, u64)>::empty());
            assert(kept@ =~= Seq::<(u64, u64)>::empty());
        }
    }
    while (index < rows.len())
    invariant {
        index <= rows@.len(),
        kept@ == active_projection(rows@.take(index as int), selected),
    }
    decreases { rows@.len() - index }
    step {
        if let Some(&row) = rows.get(index) {
            verified! {
                let next = rows@.take(index as int + 1);
                assert(next.drop_last() =~= rows@.take(index as int));
                assert(next.last() == row);
                reveal_with_fuel(active_projection, 2);
            }
            if Some(row.0) == selected {
                kept.push(row);
            }
        }
        index += 1;
    }
    after {
        verified! { assert(rows@.take(index as int) =~= rows@); }
        kept
    }
}
