//! An ordered index over a field of any kind that has an ordered key
//! answers every range exactly as a scan of the same rows does: bytes,
//! names and stamps included, each kind's extremes and nearest neighbours
//! included, and each end open, closed or excluded.

use std::ops::Bound;

use worth_authz::{Ability, FieldPolicy};
use worth_home::Home;
use worth_id::{CommitSeq, EntityId, RecoveryEpoch, SchemaAspectId, Stamp, TableId};
use worth_relational::{AspectDecl, IndexDecl, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{CivilDate, InlineBytes, PersistentNameId, Timestamp, Value};

use super::fixture::{admit, clock, open, principal, NODE, SCOPE};

/// Strictly ascending values of every kind with an ordered key.
fn kinds() -> Vec<Vec<Value>> {
    let bytes = |raw: &[u8]| Value::Bytes(InlineBytes::try_new(raw.to_vec()).unwrap());
    let name = |first: u8, last: u8| {
        let mut raw = [first; 32];
        raw[31] = last;
        Value::name(PersistentNameId::from_bytes(raw))
    };
    let stamp =
        |epoch, seq| Value::Stamp(Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq)));
    let entity = |table, slot, generation| {
        Value::Entity(EntityId::new(TableId::new(table), slot, generation))
    };
    vec![
        vec![Value::Bool(false), Value::Bool(true)],
        [i64::MIN, -1, 0, i64::MAX].map(Value::Int).to_vec(),
        [0, 1, 1 << 40, u64::MAX].map(Value::UInt).to_vec(),
        ["", "\0", "a", "a\0", "\u{10FFFF}"]
            .map(Value::text)
            .to_vec(),
        vec![
            bytes(&[]),
            bytes(&[0]),
            bytes(&[0, 0]),
            bytes(&[0, 0xFF]),
            bytes(&[1]),
        ],
        [i32::MIN, -1, 0, i32::MAX]
            .map(|days| Value::Date(CivilDate::from_days_since_unix_epoch(days)))
            .to_vec(),
        [i64::MIN, -1, 0, i64::MAX]
            .map(|micros| Value::Timestamp(Timestamp::from_unix_micros(micros)))
            .to_vec(),
        vec![
            entity(1, 0, 0),
            entity(1, 0, 1),
            entity(1, 1, 0),
            entity(2, 0, 0),
        ],
        vec![name(0, 0), name(0, 1), name(0, 0xFF), name(1, 0)],
        vec![stamp(0, 0), stamp(0, u64::MAX), stamp(1, 0)],
    ]
}

fn aspect(kind: usize) -> SchemaAspectId {
    SchemaAspectId::new(u32::try_from(kind).unwrap() + 1)
}

/// One single-field aspect per kind, each ordered by an index; every
/// kind's values written on their own nodes, last first.
fn written(kinds: &[Vec<Value>]) -> (Home, Vec<Vec<EntityId>>) {
    let mut schema = Schema::builder().table(NODE);
    for kind in 0..kinds.len() {
        let id = aspect(kind);
        schema = schema
            .aspect(AspectDecl::fields(id, NODE, &[FieldPolicy::Open]))
            .index(IndexDecl::Ordered {
                aspect: id,
                field: 0,
            });
    }
    let home = open(&RamDisk::new(), schema.build().unwrap(), &clock());
    let nodes = kinds
        .iter()
        .enumerate()
        .map(|(kind, values)| {
            let mut nodes: Vec<EntityId> = values
                .iter()
                .rev()
                .map(|value| {
                    home.act(MAIN, |tx| {
                        let node = tx.create(NODE, 0, SCOPE)?;
                        tx.put(node, aspect(kind), vec![value.clone()])?;
                        Ok(node)
                    })
                    .unwrap()
                    .0
                })
                .collect();
            nodes.reverse();
            nodes
        })
        .collect();
    (home, nodes)
}

/// Every range over one kind's sample values: each end open, or held by
/// one sample, included or excluded.
fn bounds(len: usize) -> Vec<(Bound<usize>, Bound<usize>)> {
    let ends = |at: usize| [Bound::Included(at), Bound::Excluded(at)];
    let all: Vec<Bound<usize>> = std::iter::once(Bound::Unbounded)
        .chain((0..len).flat_map(ends))
        .collect();
    all.iter()
        .flat_map(|low| all.iter().map(move |high| (*low, *high)))
        .filter(|(low, high)| *low != Bound::Unbounded || *high != Bound::Unbounded)
        .collect()
}

fn holds(range: (Bound<usize>, Bound<usize>), at: usize) -> bool {
    std::ops::RangeBounds::contains(&range, &at)
}

#[test]
fn an_ordered_index_answers_every_range_of_every_ordered_kind_as_a_scan_does() {
    let kinds = kinds();
    let (home, nodes) = written(&kinds);
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let view = home.view(MAIN, reader, None).unwrap();
    for (kind, values) in kinds.iter().enumerate() {
        for range in bounds(values.len()) {
            let scanned: Vec<EntityId> = (0..values.len())
                .filter(|at| holds(range, *at))
                .map(|at| nodes[kind][at])
                .collect();
            let value = |end: Bound<usize>| end.map(|at| values[at].clone());
            let indexed = view
                .ordered(aspect(kind), 0, (value(range.0), value(range.1)))
                .unwrap();
            assert_eq!(indexed, scanned, "{:?} over {range:?}", values[0].kind());
        }
    }
}

#[test]
fn a_range_whose_ends_are_of_two_kinds_holds_nothing() {
    let kinds = kinds();
    let (home, _) = written(&kinds);
    let reader = principal(4);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let view = home.view(MAIN, reader, None).unwrap();
    for (kind, values) in kinds.iter().enumerate() {
        for other in kinds
            .iter()
            .filter(|other| other[0].kind() != values[0].kind())
        {
            let range = values[0].clone()..=other[other.len() - 1].clone();
            assert!(view.ordered(aspect(kind), 0, range).unwrap().is_empty());
        }
    }
}
