//! A branch merge lands, for every law an aspect declares, exactly what
//! worth-merge's `reconcile_field` decides for the same three cells and
//! write stamps: stamp ties, clears beside absence, counter ranges and set
//! re-adds beside removals included, and equal cells on both sides (two
//! equal counter deltas add; a last-writer-wins rewrite of the base's value
//! at a newer stamp wins on its stamp). The sides are read into the law's part
//! here from the cells alone, independently of the merge's own reading.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_merge::{
    reconcile_field, CounterEvent, FieldOutcome, FieldPresence, FieldSides, LwwWrite, MergePolicy,
    SetEntry, SignedDelta, Versions,
};
use worth_relational::{
    AspectDecl, AspectMerge, ConflictKind, DurabilityPolicy, Resolutions, Schema, MAIN,
};
use worth_store::RamDisk;
use worth_value::{encode_column, Value};

use super::fixture::{clock, open, NODE, SCOPE};

const THREE_WAY: SchemaAspectId = SchemaAspectId::new(1);
pub(super) const COUNT: SchemaAspectId = SchemaAspectId::new(2);
pub(super) const LATEST: SchemaAspectId = SchemaAspectId::new(3);
const NOTE: SchemaAspectId = SchemaAspectId::new(4);
pub(super) const TAGS: SchemaAspectId = SchemaAspectId::new(5);
/// A three-way aspect written only to move a branch's clock on.
pub(super) const FILLER: SchemaAspectId = SchemaAspectId::new(6);
/// A counter wide enough for a balance.
const BALANCE: SchemaAspectId = SchemaAspectId::new(7);
const RANGE: (i64, i64) = (0, 10);
const WIDE: (i64, i64) = (0, 1_000);

type Cell = Vec<Value>;

/// A home declaring every law over `NODE`.
pub(super) fn home() -> Home {
    let field = |id, merge| AspectDecl::fields(id, NODE, &[FieldPolicy::Open]).merged(merge);
    let schema = Schema::builder()
        .table(NODE)
        .aspect(field(THREE_WAY, AspectMerge::ThreeWay))
        .aspect(AspectDecl::counter(COUNT, NODE, RANGE.0, RANGE.1))
        .aspect(field(LATEST, AspectMerge::LastWriterWins))
        .aspect(field(NOTE, AspectMerge::PreferRicher))
        .aspect(field(TAGS, AspectMerge::AdditiveSet))
        .aspect(field(FILLER, AspectMerge::ThreeWay))
        .aspect(AspectDecl::counter(BALANCE, NODE, WIDE.0, WIDE.1))
        .build()
        .expect("the schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

pub(super) fn ints(values: &[i64]) -> Cell {
    values.iter().map(|value| Value::Int(*value)).collect()
}

/// Writes `cell` and returns the stamp its commit gives it.
pub(super) fn put(
    home: &Home,
    branch: BranchId,
    node: EntityId,
    aspect: SchemaAspectId,
    cell: Cell,
) -> u64 {
    let (stamp, _) = home
        .act(branch, |tx| {
            let stamp = tx.commit_clock()?;
            tx.put(node, aspect, cell)?;
            Ok(stamp)
        })
        .unwrap();
    stamp
}

fn bytes(cell: &Cell) -> Vec<u8> {
    encode_column(cell).unwrap().into_vec()
}

/// One aspect at the base and on both sides, each written at its stamp.
struct Sides {
    base: Option<(Cell, u64)>,
    target: (Cell, u64),
    source: (Cell, u64),
}

impl Sides {
    fn cells(&self) -> [Option<&Cell>; 3] {
        let base = self.base.as_ref().map(|(cell, _)| cell);
        [base, Some(&self.target.0), Some(&self.source.0)]
    }

    fn versions<T>(&self, read: impl Fn(Option<&Cell>, u64) -> T) -> Versions<T> {
        let base = self.base.as_ref();
        Versions {
            base: read(
                base.map(|(cell, _)| cell),
                base.map_or(0, |(_, stamp)| *stamp),
            ),
            target: read(Some(&self.target.0), self.target.1),
            source: read(Some(&self.source.0), self.source.1),
        }
    }

    /// Every member any side holds, in canonical byte order.
    fn members(&self) -> Vec<Value> {
        let mut all: Vec<Value> = self
            .cells()
            .into_iter()
            .flatten()
            .flatten()
            .cloned()
            .collect();
        all.sort_by_key(|value| bytes(&vec![value.clone()]));
        all.dedup();
        all
    }

    /// The law's part of the field, read from the cells and stamps alone.
    fn field(&self, law: SchemaAspectId) -> (MergePolicy, FieldSides) {
        let count = |cell: Option<&Cell>| match cell.map(|cell| &cell[..]) {
            Some([Value::Int(count)]) => *count,
            other => panic!("a counter holds one integer: {other:?}"),
        };
        let delta = |cell: &Cell, event| CounterEvent {
            event,
            weight: SignedDelta::from_i64(count(Some(cell)) - count(self.cells()[0])),
        };
        let members = self.members();
        let entries = |cell: Option<&Cell>, _| {
            let held = |value: &Value| cell.is_some_and(|cell| cell.contains(value));
            (0..members.len() as u64)
                .filter(|member| held(&members[*member as usize]))
                .map(|member| SetEntry { member, tag: 0 })
                .collect()
        };
        let range = match law {
            BALANCE => WIDE,
            _ => RANGE,
        };
        match law {
            THREE_WAY => {
                let [base, target, source] = self.cells().map(|cell| cell.map(bytes));
                let images = FieldSides {
                    base,
                    target,
                    source,
                    ..FieldSides::default()
                };
                (MergePolicy::FailOnConflict, images)
            }
            COUNT | BALANCE => (
                MergePolicy::MonotonicCounter,
                FieldSides {
                    base_count: SignedDelta::from_i64(count(self.cells()[0])),
                    target_events: vec![delta(&self.target.0, 1)],
                    source_events: vec![delta(&self.source.0, 2)],
                    minimum: SignedDelta::from_i64(range.0),
                    maximum: SignedDelta::from_i64(range.1),
                    ..FieldSides::default()
                },
            ),
            LATEST => (
                MergePolicy::LastWriterWins,
                FieldSides {
                    writes: self.versions(|cell, stamp| LwwWrite {
                        stamp,
                        rank: 0,
                        value: cell.map(bytes).unwrap_or_default(),
                    }),
                    ..FieldSides::default()
                },
            ),
            NOTE => (
                MergePolicy::PreferRicher,
                FieldSides {
                    presence: self.versions(|cell, _| match cell {
                        None => FieldPresence::Absent,
                        Some(cell) if cell.is_empty() => FieldPresence::Clear,
                        Some(cell) => FieldPresence::Present(bytes(cell)),
                    }),
                    ..FieldSides::default()
                },
            ),
            _ => (
                MergePolicy::AdditiveSet,
                FieldSides {
                    entries: self.versions(entries),
                    ..FieldSides::default()
                },
            ),
        }
    }

    /// What `reconcile_field` lands on the target, or the conflict it is.
    fn decided(&self, law: SchemaAspectId) -> Result<Cell, ConflictKind> {
        let (policy, field) = self.field(law);
        match reconcile_field(policy, &field) {
            FieldOutcome::Target => Ok(self.target.0.clone()),
            FieldOutcome::Source => Ok(self.source.0.clone()),
            FieldOutcome::Count(count) => Ok(ints(&[count.to_i128().unwrap() as i64])),
            FieldOutcome::Entries(entries) => {
                let members = self.members();
                Ok(entries
                    .iter()
                    .map(|e| members[e.member as usize].clone())
                    .collect())
            }
            FieldOutcome::BothModified => Err(ConflictKind::BothModified),
            FieldOutcome::CounterOutOfRange => Err(ConflictKind::CounterOutOfRange),
            other => panic!("{law:?} decided {other:?}"),
        }
    }
}

/// Merges a fork into main after main wrote `target` and the fork wrote
/// `source` over `base`, the fork first moving its clock `lead` commits on
/// (main, when `lead` is negative); returns the sides as written and what
/// main then holds or refuses.
fn merged(
    law: SchemaAspectId,
    base: Option<&[i64]>,
    (target, source): (Cell, Cell),
    lead: i64,
) -> (Sides, Result<Cell, ConflictKind>) {
    let home = home();
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    let base = base.map(|base| (ints(base), put(&home, MAIN, node, law, ints(base))));
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    // A side writing the base's value back writes another first: writing
    // a held value again changes nothing.
    let write = |branch, cell: Cell| {
        if base.as_ref().is_some_and(|(base, _)| *base == cell) {
            put(&home, branch, node, law, ints(&[-1]));
        }
        (cell.clone(), put(&home, branch, node, law, cell))
    };
    for step in lead..0 {
        put(&home, MAIN, node, FILLER, ints(&[step]));
    }
    let target = write(MAIN, target);
    for step in 0..lead {
        put(&home, fork, node, FILLER, ints(&[step]));
    }
    let source = write(fork, source);
    let preview = home.preview_merge(MAIN, fork, &Resolutions::new()).unwrap();
    let landed = match preview.conflicts.iter().find(|c| c.aspect() == law) {
        Some(conflict) => Err(conflict.kind()),
        None => {
            home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
                .unwrap();
            let held = home.begin(MAIN, None).unwrap().get(node, law).unwrap();
            Ok(held.expect("the merged aspect is held"))
        }
    };
    (
        Sides {
            base,
            target,
            source,
        },
        landed,
    )
}

#[test]
fn every_declared_law_lands_what_its_verified_policy_decides() {
    let both = |t: &[i64], s: &[i64]| (ints(t), ints(s));
    let cases: [(SchemaAspectId, Option<&[i64]>, (Cell, Cell), i64); 23] = [
        (THREE_WAY, Some(&[1]), both(&[2], &[3]), 0),
        (THREE_WAY, None, both(&[2], &[3]), 0),
        (COUNT, Some(&[5]), both(&[7], &[4]), 0),
        (COUNT, Some(&[5]), both(&[9], &[8]), 0),
        (COUNT, Some(&[5]), both(&[2], &[1]), 0),
        // Equal cells are two equal deltas, which add: two withdrawals of
        // 20 from 100 leave 60, and two increments of 3 overflow the range.
        (BALANCE, Some(&[100]), both(&[80], &[80]), 0),
        (COUNT, Some(&[5]), both(&[8], &[8]), 0),
        // One write each after the fork: equal stamps, so the bytes decide.
        (LATEST, Some(&[1]), both(&[2], &[3]), 0),
        (LATEST, Some(&[1]), both(&[3], &[2]), 0),
        (LATEST, Some(&[1]), both(&[3], &[2]), 2),
        (LATEST, None, both(&[5], &[4]), 0),
        // A rewrite of the base's value at a newer stamp is a write: it
        // beats the other side's older one on either side.
        (LATEST, Some(&[1]), both(&[2], &[1]), 2),
        (LATEST, Some(&[1]), both(&[1], &[2]), -2),
        (LATEST, Some(&[1]), both(&[1], &[1]), 2),
        (NOTE, Some(&[1]), both(&[], &[3]), 0),
        (NOTE, Some(&[1]), both(&[2], &[]), 0),
        (NOTE, Some(&[1]), both(&[2], &[3]), 0),
        (NOTE, None, both(&[], &[4]), 0),
        (NOTE, Some(&[]), both(&[2], &[3]), 0),
        (TAGS, Some(&[1]), both(&[1, 2], &[3]), 0),
        (TAGS, Some(&[1, 2]), both(&[2], &[1, 2, 3]), 0),
        (TAGS, Some(&[1, 2]), both(&[1], &[2]), 0),
        (TAGS, None, both(&[1], &[2]), 0),
    ];
    let mut kinds = Vec::new();
    for (law, base, written, lead) in cases {
        let (sides, landed) = merged(law, base, written, lead);
        let decided = sides.decided(law);
        assert_eq!(landed, decided, "{law:?} over {base:?} with lead {lead}");
        kinds.push(decided.map(|_| ()));
    }
    assert!(kinds.contains(&Err(ConflictKind::BothModified)));
    assert!(kinds.contains(&Err(ConflictKind::CounterOutOfRange)));
}
