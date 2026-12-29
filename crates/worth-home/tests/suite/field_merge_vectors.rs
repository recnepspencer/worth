//! The field-merge and merge-clock Lean models' conformance vectors,
//! replayed against production: each two-field row merges exactly as
//! `FieldMerge.lean` records, and every commit, fork and merge leaves its
//! branch at the clock `FieldMergeClock.lean` records.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{AspectDecl, DurabilityPolicy, Resolutions, Schema, Side, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, open, NODE, SCOPE};

const MERGE: &str = include_str!("../../../../proofs/lean/relational/FieldMerge.lean");
const CLOCK: &str = include_str!("../../../../proofs/lean/relational/FieldMergeClock.lean");

const FIRST: SchemaAspectId = SchemaAspectId::new(1);
const SECOND: SchemaAspectId = SchemaAspectId::new(2);

/// The numbers of the array the Lean file defines as `name`.
pub(super) fn lean_vector(lean: &str, name: &str) -> Vec<u64> {
    let start = lean
        .find(&format!("def {name} "))
        .expect("the Lean file defines the vector");
    let open = start + lean[start..].find('[').expect("a list") + 1;
    let close = open + lean[open..].find(']').expect("a closed list");
    lean[open..close]
        .split(',')
        .map(|n| n.trim().parse().expect("a decimal number"))
        .collect()
}

fn home() -> Home {
    let field = |id| AspectDecl::fields(id, NODE, &[FieldPolicy::Open]);
    let schema = Schema::builder()
        .table(NODE)
        .aspect(field(FIRST))
        .aspect(field(SECOND))
        .build()
        .expect("the schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

/// The model's encoding of one field: `0` absent, `1` the clear
/// tombstone, any other number a value.
pub(super) fn cell(code: u64) -> Option<Vec<Value>> {
    match code {
        0 => None,
        1 => Some(Vec::new()),
        value => Some(vec![Value::Int(
            i64::try_from(value).expect("a small value"),
        )]),
    }
}

pub(super) fn code(cell: Option<Vec<Value>>) -> u64 {
    match cell.as_deref() {
        None => 0,
        Some([]) => 1,
        Some([Value::Int(value)]) => u64::try_from(*value).expect("a small value"),
        Some(other) => panic!("not a model cell: {other:?}"),
    }
}

/// Writes each field whose code differs from what `branch` holds.
fn write(home: &Home, branch: BranchId, node: EntityId, codes: [(u64, u64); 2]) {
    home.act(branch, |tx| {
        for ((before, after), aspect) in codes.into_iter().zip([FIRST, SECOND]) {
            if let (true, Some(cell)) = (before != after, cell(after)) {
                tx.put(node, aspect, cell)?;
            }
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn every_field_merges_as_the_lean_model_records() {
    let vector = lean_vector(MERGE, "mergeVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(10));
    for row in vector.chunks(10) {
        let &[b1, b2, t1, t2, s1, s2, m1, m2, c1, c2] = row else {
            unreachable!("rows are ten wide");
        };
        let home = home();
        let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
        write(&home, MAIN, node, [(0, b1), (0, b2)]);
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        write(&home, MAIN, node, [(b1, t1), (b2, t2)]);
        write(&home, fork, node, [(b1, s1), (b2, s2)]);
        let mut resolutions = Resolutions::new();
        resolutions.choose_aspect(node, FIRST, Side::Source);
        let preview = home
            .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
            .unwrap();
        let conflicted = |aspect| u64::from(preview.conflicts.iter().any(|c| c.aspect() == aspect));
        assert_eq!(
            (conflicted(FIRST), conflicted(SECOND)),
            (c1, c2),
            "row {row:?}"
        );
        let options = MergeOptions {
            resolutions,
            ..MergeOptions::default()
        };
        let merged = home.merge_branch(MAIN, fork, &options, None);
        if c2 == 1 {
            assert!(merged.is_err(), "row {row:?} must be refused");
            continue;
        }
        merged.unwrap();
        let mut view = home.begin(MAIN, None).unwrap();
        let mut read = |aspect| code(view.get(node, aspect).unwrap());
        assert_eq!((read(FIRST), read(SECOND)), (m1, m2), "row {row:?}");
    }
}

/// The clock `branch` holds: one below the clock its next commit takes.
fn branch_clock(home: &Home, branch: BranchId) -> u64 {
    home.begin(branch, None).unwrap().commit_clock().unwrap() - 1
}

#[test]
fn every_commit_fork_and_merge_takes_the_lean_models_clock() {
    let vector = lean_vector(CLOCK, "clockVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(4));
    let home = home();
    let origin = branch_clock(&home, MAIN);
    let mut branches = BTreeMap::from([(0, MAIN)]);
    for row in vector.chunks(4) {
        let &[op, a, b, expected] = row else {
            unreachable!("rows are four wide");
        };
        match op {
            0 => {
                let branch = branches[&a];
                home.act(branch, |tx| {
                    let node = tx.create(NODE, 0, SCOPE)?;
                    tx.put(node, FIRST, vec![Value::Int(1)])
                })
                .unwrap();
            }
            1 => {
                let fork = home
                    .fork(
                        branches[&b],
                        DurabilityPolicy::PowerLossDurable,
                        ForkNote::None,
                    )
                    .unwrap();
                branches.insert(a, fork);
            }
            _ => {
                let options = MergeOptions::default();
                home.merge_branch(branches[&a], branches[&b], &options, None)
                    .unwrap();
            }
        }
        let clock = branch_clock(&home, branches[&a]) - origin;
        assert_eq!(clock, expected, "row {row:?}");
    }
}
