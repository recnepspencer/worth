//! The schema: one producer for each way an output may depend on a row.

use worth_authz::{FieldPolicy, RebacPolicy, RelationKind};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, EdgeDirection, IndexDecl, IndexQuery,
    Observed, Reach, RelationDecl, Schema, SchemaBuilder, Unproduced,
};
use worth_value::{DeleteRule, GraphLaw, InlineBytes, Value};

use super::{CELL, ITEM, NEAR, OWNER, POINTS, RANK, SCORE, SHEET, TALLY, TITLE};

/// The number of the row `POINTS` names; -1 when it is gone, -2 when none
/// is named.
pub(super) const PEEK: SchemaAspectId = SchemaAspectId::new(70);
/// The `PEEK` of the cell `POINTS` names.
pub(super) const CHAIN: SchemaAspectId = SchemaAspectId::new(71);
/// How many cells a walk over `NEAR` enters, and their numbers' sum.
pub(super) const WALKED: SchemaAspectId = SchemaAspectId::new(72);
/// The cell's number above its sheet's title.
pub(super) const PLACED: SchemaAspectId = SchemaAspectId::new(73);
/// The nearest `PLACED` at or above zero among strictly earlier ranks.
pub(super) const NEAREST: SchemaAspectId = SchemaAspectId::new(74);
/// How many `ITEM` rows the cell emits.
pub(super) const MADE: SchemaAspectId = SchemaAspectId::new(75);
/// The cluster's numbers and peeks, summed.
pub(super) const TOTAL: SchemaAspectId = SchemaAspectId::new(76);
/// Where the sheet's nearest `ITEM` is.
pub(super) const TALLIED: SchemaAspectId = SchemaAspectId::new(77);

pub(super) const ITEM_OWNER: SchemaAspectId = SchemaAspectId::new(80);
/// The cell that emitted the item.
pub(super) const ITEM_FROM: SchemaAspectId = SchemaAspectId::new(84);
pub(super) const ITEM_AT: SchemaAspectId = SchemaAspectId::new(81);
pub(super) const TALLY_OWNER: SchemaAspectId = SchemaAspectId::new(82);
pub(super) const TALLY_AT: SchemaAspectId = SchemaAspectId::new(83);

/// Each child table's edge to its sheet.
pub(super) const CELL_OF: u32 = 60;
const ITEM_OF: u32 = 61;
const TALLY_OF: u32 = 62;

/// Sheet `n` and its children sit in cluster `SHEETS + n`.
const SHEETS: u64 = 1 << 20;

pub(super) fn cluster(sheet: EntityId) -> u64 {
    SHEETS + sheet.slot()
}

pub(super) fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn number(fields: Option<&[Value]>) -> Option<i64> {
    match fields {
        Some([Value::Int(value)]) => Some(*value),
        _ => None,
    }
}

type Produced = Result<DerivedOutput, Unproduced>;

fn output(value: i64) -> Produced {
    Ok(DerivedOutput::Inline(int(value)))
}

fn from_zero() -> IndexQuery {
    IndexQuery::Neighbor {
        key: Value::Int(0).ordered_key().expect("a number orders"),
        end: None,
        inclusive: true,
        predecessor: false,
    }
}

fn peek(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let Some(target) = reads.follow(cell, POINTS, 0)? else {
        return output(-2);
    };
    if !reads.exists(target)? {
        return output(-1);
    }
    let aspect = if target.table() == SHEET {
        TITLE
    } else {
        SCORE
    };
    output(number(reads.get(target, aspect)?.as_deref()).unwrap_or(0))
}

fn chain(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let Some(target) = reads.follow(cell, POINTS, 0)? else {
        return Ok(DerivedOutput::Absent);
    };
    let peeked = if target.table() == CELL {
        number(reads.get(target, PEEK)?.as_deref())
    } else {
        None
    };
    output(peeked.unwrap_or(-9))
}

fn walked(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let mut sum = 0;
    let steps = reads.walk(NEAR, EdgeDirection::Out, cell)?;
    for (_, entity) in &steps {
        sum += number(reads.get(*entity, SCORE)?.as_deref()).unwrap_or(0);
    }
    output(sum * 100 + i64::try_from(steps.len()).expect("a small walk"))
}

fn placed(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let Some(score) = number(reads.get(cell, SCORE)?.as_deref()) else {
        return Ok(DerivedOutput::Absent);
    };
    let title = match reads.follow(cell, OWNER, 0)? {
        Some(sheet) => number(reads.get(sheet, TITLE)?.as_deref()),
        None => None,
    };
    output(score - title.unwrap_or(0))
}

/// The nearest row of `aspect` from zero up, by its slot and number.
fn nearest(
    reads: &mut DerivedReads<'_, '_>,
    (sheet, aspect): (EntityId, SchemaAspectId),
) -> Result<Option<(EntityId, i64)>, Unproduced> {
    let Some(hit) = reads.probe_owned_first(sheet, aspect, from_zero())? else {
        return Ok(None);
    };
    let at = number(reads.get(hit, aspect)?.as_deref());
    Ok(at.map(|at| (hit, at)))
}

fn nearest_cell(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let Some(sheet) = reads.follow(cell, OWNER, 0)? else {
        return Ok(DerivedOutput::Absent);
    };
    let found = nearest(reads, (sheet, PLACED))?;
    Ok(found.map_or(DerivedOutput::Absent, |(id, at)| {
        DerivedOutput::Inline(int(at * 1_000 + i64::try_from(id.slot()).unwrap_or(0)))
    }))
}

/// An even number makes one item, a multiple of four two.
fn items(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Produced {
    let Some(sheet) = reads.follow(cell, OWNER, 0)? else {
        return output(0);
    };
    let Some(placed) = number(reads.get(cell, PLACED)?.as_deref()) else {
        return output(0);
    };
    let count = match placed.rem_euclid(4) {
        0 => 2,
        2 => 1,
        _ => 0,
    };
    for key in 0..count {
        let fields = vec![
            (ITEM_OWNER, vec![Value::Entity(sheet)]),
            (ITEM_FROM, vec![Value::Entity(cell)]),
            (ITEM_AT, int(placed + key)),
        ];
        let key = InlineBytes::from_array(&key.to_le_bytes());
        reads.emit(ITEM, key, fields)?;
    }
    output(count)
}

fn total(reads: &mut DerivedReads<'_, '_>, sheet: EntityId) -> Produced {
    let mut sum = 0;
    for (aspect, weight) in [(SCORE, 1_000), (PEEK, 1)] {
        reads.scan_cluster(cluster(sheet), aspect, |_, fields| {
            sum += weight * number(Some(fields)).unwrap_or(0);
        })?;
    }
    output(sum)
}

fn tally(reads: &mut DerivedReads<'_, '_>, sheet: EntityId) -> Produced {
    let at = nearest(reads, (sheet, ITEM_AT))?.map_or(-1, |(_, at)| at);
    let fields = vec![
        (TALLY_OWNER, vec![Value::Entity(sheet)]),
        (TALLY_AT, int(at)),
    ];
    reads.emit(TALLY, InlineBytes::default(), fields)?;
    output(at)
}

/// Places `table` with its sheet through `via`.
fn owned(builder: SchemaBuilder, (table, via): (TableId, u32)) -> SchemaBuilder {
    let laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
        GraphLaw::OnDelete(DeleteRule::Cascade),
    ];
    builder
        .relation(RelationDecl::new(via, table, SHEET).laws(&laws))
        .disclosed_with(table, SHEET, via)
}

pub(super) fn schema() -> Schema {
    let children = [(CELL, CELL_OF), (ITEM, ITEM_OF), (TALLY, TALLY_OF)];
    let policy = children
        .iter()
        .fold(RebacPolicy::new(), |policy, (_, via)| {
            policy.inherit_through(RelationKind::new(*via))
        });
    let tables = [SHEET, CELL, ITEM, TALLY];
    let mut builder = (tables.into_iter())
        .fold(Schema::builder().policy(policy), |builder, table| {
            builder.table(table)
        });
    for (aspect, table) in [
        (TITLE, SHEET),
        (TOTAL, SHEET),
        (TALLIED, SHEET),
        (OWNER, CELL),
        (RANK, CELL),
        (SCORE, CELL),
        (POINTS, CELL),
        (PEEK, CELL),
        (CHAIN, CELL),
        (WALKED, CELL),
        (PLACED, CELL),
        (NEAREST, CELL),
        (MADE, CELL),
        (ITEM_OWNER, ITEM),
        (ITEM_FROM, ITEM),
        (ITEM_AT, ITEM),
        (TALLY_OWNER, TALLY),
        (TALLY_AT, TALLY),
    ] {
        builder = builder.aspect(AspectDecl::field(aspect, table, FieldPolicy::Open));
    }
    let (projection, ranks) = DerivedDecl::rank_index(CELL, RANK, FieldPolicy::Open);
    let ordered = |aspect| IndexDecl::Ordered { aspect, field: 0 };
    let builder = children.into_iter().fold(builder, owned);
    super::boxes::declare(builder)
        .relation(
            RelationDecl::new(NEAR, CELL, CELL).laws(&[GraphLaw::OnDelete(DeleteRule::Cascade)]),
        )
        .aspect(projection)
        .index(ordered(PLACED))
        .partition_index(PLACED, OWNER)
        .index(ordered(ITEM_AT))
        .partition_index(ITEM_AT, ITEM_OWNER)
        .derived(ranks.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .derived(DerivedDecl::tracked(PEEK, peek))
        .derived(
            DerivedDecl::tracked(CHAIN, chain).observes(Observed::Aspect(PEEK), Reach::Settled),
        )
        .derived(DerivedDecl::tracked(WALKED, walked))
        .derived(
            DerivedDecl::tracked(TOTAL, total).observes(Observed::Aspect(PEEK), Reach::Settled),
        )
        .derived(DerivedDecl::tracked(PLACED, placed).ranked(RANK, OWNER))
        .derived(
            DerivedDecl::tracked(NEAREST, nearest_cell)
                .ranked(RANK, OWNER)
                .observes(Observed::Index(PLACED), Reach::EarlierRanks)
                .observes(Observed::Aspect(PLACED), Reach::EarlierRanks),
        )
        .derived(
            DerivedDecl::tracked(MADE, items)
                .observes(Observed::Aspect(PLACED), Reach::Settled)
                .emits(ITEM)
                .disclosed_emission(ITEM, ITEM_OWNER),
        )
        .derived(
            DerivedDecl::tracked(TALLIED, tally)
                .emits(TALLY)
                .disclosed_emission(TALLY, TALLY_OWNER)
                .observes(Observed::Index(ITEM_AT), Reach::Settled)
                .observes(Observed::Aspect(ITEM_AT), Reach::Settled),
        )
        .build()
        .expect("the simulator schema is valid")
}
