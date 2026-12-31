//! The indexed-read handoff to authorization: an ordered or spatial probe
//! answers exactly what a full disclosed scan filtered on the disclosed
//! values answers, for open and sensitive fields, in partitions the
//! audience reads whole or row by row. It projects only the index's
//! candidates for an open field, and every row of the aspect for a
//! sensitive one, wherever its rows lie; a withheld value never changes an
//! answer or how many rows are projected.

use std::ops::RangeInclusive;

use worth_authz::{Ability, DisclosedOptional, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::{Home, HomeConfig};
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_ptree::Aabb;
use worth_relational::{AspectDecl, IndexDecl, ReadView, Schema, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const ITEM: TableId = TableId::new(30);
const OPEN_RANK: SchemaAspectId = SchemaAspectId::new(30);
const SENSITIVE_RANK: SchemaAspectId = SchemaAspectId::new(31);
const OPEN_BOX: SchemaAspectId = SchemaAspectId::new(32);
const SENSITIVE_BOX: SchemaAspectId = SchemaAspectId::new(33);
/// The audience reads every row of this partition, sensitive fields too.
const WHOLE: ScopeKey = ScopeKey::__from_raw_storage(1);
/// The audience reads this partition's rows, but sensitive fields only of
/// the rows granted to it one by one.
const PER_ROW: ScopeKey = ScopeKey::__from_raw_storage(2);
const AUDIENCE: EntityId = EntityId::new(TableId::new(99), 7, 0);
const ROWS: i64 = 50;
/// Where `PER_ROW`'s ranks and boxes start, apart from `WHOLE`'s.
const PER_ROW_BASE: i64 = 1_000;
const MODEL: &str = include_str!(
    "../../../../proofs/lean/composition/indexed_disclosure/IndexedDisclosureEquivalence.lean"
);

fn schema() -> Schema {
    use FieldPolicy::{Open, Sensitive};
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(OPEN_RANK, ITEM, &[Open]))
        .aspect(AspectDecl::fields(SENSITIVE_RANK, ITEM, &[Sensitive]))
        .aspect(AspectDecl::fields(OPEN_BOX, ITEM, &[Open; 6]))
        .aspect(AspectDecl::fields(SENSITIVE_BOX, ITEM, &[Sensitive; 6]))
        .index(IndexDecl::Ordered {
            aspect: OPEN_RANK,
            field: 0,
        })
        .index(IndexDecl::Ordered {
            aspect: SENSITIVE_RANK,
            field: 0,
        })
        .index(IndexDecl::Spatial { aspect: OPEN_BOX })
        .index(IndexDecl::Spatial {
            aspect: SENSITIVE_BOX,
        })
        .build()
        .unwrap()
}

fn grant(
    tx: &mut Tx,
    slot: u64,
    abilities: &[Ability],
    target: GrantTarget,
) -> Result<(), worth_relational::Error> {
    tx.grant(&Grant::allow(
        EntityId::new(TableId::new(98), slot, 0),
        AUDIENCE,
        Rights::of(abilities),
        target,
    ))
}

fn corners(at: i64) -> Vec<Value> {
    [at * 10, 0, 0, at * 10 + 8, 8, 8]
        .into_iter()
        .map(Value::Int)
        .collect()
}

/// A home with `ROWS` items in each partition; see [`home_of`].
fn home(withheld: i64) -> Home {
    home_of(ROWS, PER_ROW_BASE, withheld)
}

/// A home with `rows` items in each partition. Item `i` of a partition at
/// `base` (0 for `WHOLE`, `per_row_base` for `PER_ROW`) ranks `base + i`
/// and boxes at `x = (base + i) * 10`; in `PER_ROW` only even items grant
/// the audience their sensitive fields. `withheld` is the sensitive rank
/// and box position of `PER_ROW`'s item 1, which the audience never sees.
fn home_of(rows: i64, per_row_base: i64, withheld: i64) -> Home {
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(),
        HomeConfig::new(HomeId::from_bytes([9; 16]), cad_graph_court::clock())
            .birth_key(super::paired_key()),
    )
    .unwrap()
    .0;
    home.act(MAIN, |tx| {
        tx.set_principal(AUDIENCE, true)?;
        let read = [Ability::Read, Ability::ReadSensitive];
        grant(tx, 1, &read, GrantTarget::Scope(WHOLE))?;
        grant(tx, 2, &[Ability::Read], GrantTarget::Scope(PER_ROW))?;
        for (scope, base) in [(WHOLE, 0), (PER_ROW, per_row_base)] {
            for i in 0..rows {
                let item = tx.create(ITEM, 1, scope)?;
                let at = if scope == PER_ROW && i == 1 {
                    withheld
                } else {
                    base + i
                };
                tx.put(item, OPEN_RANK, vec![Value::Int(base + i)])?;
                tx.put(item, SENSITIVE_RANK, vec![Value::Int(at)])?;
                tx.put(item, OPEN_BOX, corners(base + i))?;
                tx.put(item, SENSITIVE_BOX, corners(at))?;
                if scope == PER_ROW && i % 2 == 0 {
                    let slot = 100 + i as u64;
                    grant(
                        tx,
                        slot,
                        &[Ability::ReadSensitive],
                        GrantTarget::Entity(item),
                    )?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    home
}

/// The full-scan answer: every disclosed row of `aspect`, kept when its
/// disclosed fields satisfy `keep`, in `key` order.
fn scanned(
    view: &ReadView,
    aspect: SchemaAspectId,
    keep: impl Fn(&[i64]) -> Option<i64>,
) -> Vec<EntityId> {
    let rows = view.scan_fields(ITEM, None, &[aspect], None).unwrap();
    let mut kept: Vec<(i64, EntityId)> = rows
        .iter()
        .filter_map(|(row, cells)| {
            let [DisclosedOptional::Present(cell)] = &cells[..] else {
                return None;
            };
            let values: Option<Vec<i64>> = cell
                .iter()
                .map(|value| match value {
                    Value::Int(value) => Some(*value),
                    _ => None,
                })
                .collect();
            keep(&values?).map(|key| (key, row.entity()))
        })
        .collect();
    kept.sort_unstable();
    kept.into_iter().map(|(_, entity)| entity).collect()
}

struct Probe {
    answer: Vec<EntityId>,
    projected: u64,
}

fn ordered(view: &ReadView, aspect: SchemaAspectId, range: RangeInclusive<i64>) -> Probe {
    let before = view.rows_projected();
    let answer = view
        .ordered(
            aspect,
            0,
            Value::Int(*range.start())..=Value::Int(*range.end()),
        )
        .unwrap();
    let probe = Probe {
        answer,
        projected: view.rows_projected() - before,
    };
    assert_eq!(
        probe.answer,
        scanned(view, aspect, |v| range.contains(&v[0]).then_some(v[0])),
        "the ordered probe of {aspect:?} over {range:?} answers the full disclosed scan"
    );
    probe
}

fn spatial(view: &ReadView, aspect: SchemaAspectId, positions: RangeInclusive<i64>) -> Probe {
    let query = Aabb::new(
        [positions.start() * 10, 0, 0],
        [positions.end() * 10 + 8, 8, 8],
    )
    .unwrap();
    let before = view.rows_projected();
    let answer = view.spatial(aspect, &query).unwrap();
    let probe = Probe {
        answer,
        projected: view.rows_projected() - before,
    };
    let meets = |v: &[i64]| {
        Aabb::new([v[0], v[1], v[2]], [v[3], v[4], v[5]])
            .unwrap()
            .intersects(&query)
            .then_some(0)
    };
    assert_eq!(
        probe.answer,
        scanned(view, aspect, meets),
        "the spatial probe of {aspect:?} over {positions:?} answers the full disclosed scan"
    );
    probe
}

const ALL_ROWS: u64 = 2 * ROWS as u64;

#[test]
fn open_fields_narrow_to_their_candidates_in_either_partition() {
    let home = home(PER_ROW_BASE + 1);
    let view = home.view(MAIN, AUDIENCE, None).unwrap();
    for range in [10..=19, PER_ROW_BASE + 10..=PER_ROW_BASE + 19] {
        let probe = ordered(&view, OPEN_RANK, range.clone());
        assert_eq!(probe.answer.len(), 10);
        assert_eq!(probe.projected, 10, "only the candidates are projected");
        let probe = spatial(&view, OPEN_BOX, range);
        assert_eq!(probe.answer.len(), 10);
        assert_eq!(probe.projected, 10, "only the candidates are projected");
    }
}

#[test]
fn sensitive_fields_never_narrow_even_in_a_partition_read_whole() {
    let home = home(PER_ROW_BASE + 1);
    let view = home.view(MAIN, AUDIENCE, None).unwrap();
    for (range, disclosed) in [(10..=19, 10), (PER_ROW_BASE + 10..=PER_ROW_BASE + 19, 5)] {
        for probe in [
            ordered(&view, SENSITIVE_RANK, range.clone()),
            spatial(&view, SENSITIVE_BOX, range.clone()),
        ] {
            assert_eq!(
                probe.answer.len(),
                disclosed,
                "only the rows granting the field disclose it"
            );
            assert_eq!(
                probe.projected, ALL_ROWS,
                "a sensitive probe over {range:?} projects every row of the aspect"
            );
        }
    }
}

#[test]
fn a_withheld_value_never_changes_an_answer() {
    let inside = home(5);
    let outside = home(PER_ROW_BASE + 1);
    let (inside, outside) = (
        inside.view(MAIN, AUDIENCE, None).unwrap(),
        outside.view(MAIN, AUDIENCE, None).unwrap(),
    );
    for range in [0..=9, 0..=2 * PER_ROW_BASE] {
        assert_eq!(
            ordered(&inside, SENSITIVE_RANK, range.clone()).answer,
            ordered(&outside, SENSITIVE_RANK, range.clone()).answer,
            "a withheld rank inside {range:?} is not observed"
        );
        assert_eq!(
            spatial(&inside, SENSITIVE_BOX, range.clone()).answer,
            spatial(&outside, SENSITIVE_BOX, range.clone()).answer,
            "a withheld box inside {range:?} is not observed"
        );
    }
}

#[test]
fn a_withheld_value_never_changes_how_many_rows_are_projected() {
    // Inside, the withheld rank and box of `PER_ROW`'s item 1 fall among
    // `WHOLE`'s; outside, they lie with the rest of `PER_ROW`. Choosing a
    // path from the candidates would project 10 rows in one and all in the
    // other.
    let inside = home(5);
    let outside = home(PER_ROW_BASE + 1);
    let (inside, outside) = (
        inside.view(MAIN, AUDIENCE, None).unwrap(),
        outside.view(MAIN, AUDIENCE, None).unwrap(),
    );
    for range in [0..=9, 0..=2 * PER_ROW_BASE] {
        assert_eq!(
            ordered(&inside, SENSITIVE_RANK, range.clone()).projected,
            ordered(&outside, SENSITIVE_RANK, range.clone()).projected,
            "a withheld rank inside {range:?} does not change the rows projected"
        );
        assert_eq!(
            spatial(&inside, SENSITIVE_BOX, range.clone()).projected,
            spatial(&outside, SENSITIVE_BOX, range.clone()).projected,
            "a withheld box inside {range:?} does not change the rows projected"
        );
    }
}

/// The numbers of the array the Lean file defines as `name`.
fn lean_vector(lean: &str, name: &str) -> Vec<i64> {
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

#[test]
fn the_models_queries_answer_and_project_as_it_proves() {
    // The model's `sample`: four rows per partition, `PER_ROW` from 10.
    let home = home_of(4, 10, 11);
    let view = home.view(MAIN, AUDIENCE, None).unwrap();
    let measured: Vec<i64> = lean_vector(MODEL, "queryVector")
        .chunks(3)
        .flat_map(|query| {
            let aspect = if query[0] == 0 {
                OPEN_RANK
            } else {
                SENSITIVE_RANK
            };
            let probe = ordered(&view, aspect, query[1]..=query[2]);
            [probe.answer.len() as i64, probe.projected as i64]
        })
        .collect();
    assert_eq!(measured, lean_vector(MODEL, "answerVector"));
}
