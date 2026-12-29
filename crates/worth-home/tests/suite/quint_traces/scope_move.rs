//! A fork moves one row while its target edits the same row. Observe
//! both directory placements, the two physical counts and the field.

use worth_id::ScopeKey;
use worth_relational::{ConflictKind, Resolutions};

use super::super::fixture::unbounded_work;
use super::super::fixture::{text, NODE};
use super::{
    counter, home, increment, int, itf, string, BranchId, DurabilityPolicy, EntityId, Error,
    ForkNote, Home, MergeOptions, LABEL, MAIN,
};
use worth_value::Value;

const TRACE: &str = include_str!("../../../../../proofs/quint/relational/scope_move.itf.json");
const LOCAL: ScopeKey = ScopeKey::__from_raw_storage(u64::MAX - 64);

fn observe(home: &Home, branch: BranchId, entity: EntityId) -> [i64; 4] {
    let mut tx = home.begin(branch, None).unwrap();
    let scope = match tx.scope_of(entity).unwrap().unwrap() {
        LOCAL => 1,
        scope if scope.get() == 0 => 0,
        scope if scope.get() == 1 => 2,
        _ => panic!("unknown scope"),
    };
    [
        scope,
        tx.cluster_rows(0).unwrap() as i64,
        tx.cluster_rows(1).unwrap() as i64,
        counter(&mut tx, entity),
    ]
}

#[test]
fn the_scope_move_trace_matches_both_cluster_placements_and_merge_outcomes() {
    let mut states = Vec::new();
    for (dest, scope) in [(1, LOCAL), (2, ScopeKey::__from_raw_storage(1))] {
        let home = home();
        let row = home
            .act(MAIN, |tx| {
                let row = tx.create(NODE, 0, ScopeKey::DEFAULT)?;
                tx.put(row, LABEL, vec![text("item"), Value::Int(1)])?;
                Ok(row)
            })
            .unwrap()
            .0;
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        let mut record = |op, dest, outcome| {
            let [scope, left, right, value] = observe(&home, MAIN, row);
            let [fs, fl, fr, fv] = observe(&home, fork, row);
            states.push(vec![
                ("op", string(op)),
                ("dest", int(dest)),
                ("outcome", string(outcome)),
                ("scope", int(scope)),
                ("left", int(left)),
                ("right", int(right)),
                ("value", int(value)),
                ("forkScope", int(fs)),
                ("forkLeft", int(fl)),
                ("forkRight", int(fr)),
                ("forkValue", int(fv)),
            ]);
        };
        record("open", 0, "open");
        home.act(fork, |tx| tx.move_scope(row, scope)).unwrap();
        record("MoveScope", dest, "moved");
        home.act(MAIN, |tx| increment(tx, row)).unwrap();
        record("edit", 0, "edited");
        let preview = home
            .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
            .unwrap();
        let result = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
        let outcome = match (&preview.conflicts[..], result) {
            ([], Ok(_)) => "merged",
            ([conflict], Err(Error::MergeConflicts { conflicts: 1 }))
                if conflict.kind() == ConflictKind::PlacementConflict
                    && conflict.entity() == row =>
            {
                "PlacementConflict"
            }
            other => panic!("unexpected placement outcome {other:?}"),
        };
        record("merge", 0, outcome);
    }
    super::same_as_committed("relational/scope_move.itf.json", TRACE, &itf(&states));
}
