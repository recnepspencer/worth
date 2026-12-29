//! Cells with a box on a floor: one producer counts the boxes of its sheet
//! that meet its own, one ranked producer the boxes of earlier cells, and
//! an unkeyed grid answers for every sheet at once.

use dst_court::Rng;
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, IndexDecl, IndexQuery, SchemaBuilder,
    Unproduced,
};
use worth_value::Value;

use super::{AREA, CELL, FLOOR, OWNER, RANK};

/// The boxes of a sheet's cells by floor, and of all cells at once.
const BY_FLOOR: SchemaAspectId = SchemaAspectId::new(90);
pub(super) const ANYWHERE: SchemaAspectId = SchemaAspectId::new(91);
/// How many boxes of the cell's sheet and floor meet its own, itself
/// included, and the sum of their slots.
pub(super) const MET: SchemaAspectId = SchemaAspectId::new(92);
/// The same of the cells ranked before it, by the ranks they settled at.
pub(super) const MET_EARLIER: SchemaAspectId = SchemaAspectId::new(93);

type Corners = ([f64; 3], [f64; 3]);

/// Quarter steps, so that faces touch often and bins hold several edges.
fn corners(area: &Value) -> Option<Corners> {
    let Value::Int(packed) = area else {
        return None;
    };
    let packed = i32::try_from(*packed).ok()?;
    let low = f64::from(packed.div_euclid(8)) / 4.0;
    let width = f64::from(packed.rem_euclid(8)) / 4.0;
    Some(([low; 3], [low + width; 3]))
}

/// A box up to two wide within -3..=5, sometimes of no width.
pub(super) fn area(rng: &mut Rng) -> Vec<Value> {
    let low = i64::try_from(rng.below(24)).expect("a small number") - 12;
    let width = i64::try_from(rng.below(8)).expect("a small number");
    vec![Value::Int(low * 8 + width)]
}

pub(super) fn floor(rng: &mut Rng) -> Vec<Value> {
    vec![Value::UInt(rng.below(2))]
}

/// The grid cover of a random box, for a probe of the whole index.
pub(super) fn cover(rng: &mut Rng) -> Aabb {
    let [area] = &area(rng)[..] else {
        unreachable!("one field");
    };
    let (low, high) = corners(area).expect("a packed box");
    Aabb::quantize(low, high).expect("finite corners")
}

/// Boxes that between them cover every cell, half of one, and nothing.
pub(super) fn standing() -> [Aabb; 3] {
    [(-9.0, 9.0), (-1.0, 0.0), (40.0, 50.0)]
        .map(|(low, high)| Aabb::quantize([low; 3], [high; 3]).expect("finite corners"))
}

fn count(reads: &mut DerivedReads<'_, '_>, cell: EntityId) -> Result<DerivedOutput, Unproduced> {
    let area = reads.get(cell, AREA)?;
    let floor = reads.get(cell, FLOOR)?;
    let (Some([area]), Some([floor])) = (area.as_deref(), floor.as_deref()) else {
        return Ok(DerivedOutput::Absent);
    };
    let (low, high) = corners(area).expect("a packed box");
    let key = floor.ordered_key().expect("a floor orders");
    let Some(sheet) = reads.follow(cell, OWNER, 0)? else {
        return Ok(DerivedOutput::Absent);
    };
    let cover = Aabb::quantize(low, high).expect("finite corners");
    let asked = IndexQuery::Overlap(cover, (low, high), key);
    let met = reads.probe_owned(sheet, BY_FLOOR, asked)?;
    let slots = met.iter().map(|id| id.slot()).sum();
    let met = u64::try_from(met.len()).expect("a small count");
    Ok(DerivedOutput::Inline(vec![
        Value::UInt(met),
        Value::UInt(slots),
    ]))
}

fn cells(area: &Value) -> Vec<Value> {
    let (low, high) = corners(area).expect("a packed box");
    let cover = Aabb::quantize(low, high).expect("finite corners");
    let corners = cover.min().into_iter().chain(cover.max());
    corners.map(Value::Int).collect()
}

pub(super) fn declare(builder: SchemaBuilder) -> SchemaBuilder {
    let open = FieldPolicy::Open;
    let decode = Some((3, (|value, _| corners(value)) as fn(&Value, u8) -> _));
    let by_floor = AspectDecl::fields(BY_FLOOR, CELL, &[open; 7])
        .projected_from(Box::new([AREA, FLOOR]), decode);
    let anywhere =
        AspectDecl::fields(ANYWHERE, CELL, &[open; 6]).projected_from(Box::new([AREA]), decode);
    builder
        .aspect(AspectDecl::field(AREA, CELL, open))
        .aspect(AspectDecl::field(FLOOR, CELL, open))
        .aspect(AspectDecl::fields(MET, CELL, &[open; 2]))
        .aspect(AspectDecl::fields(MET_EARLIER, CELL, &[open; 2]))
        .aspect(by_floor)
        .aspect(anywhere)
        .derived(DerivedDecl::new(BY_FLOOR, &[AREA, FLOOR], |_, inputs| {
            let [Some([area]), Some([floor])] = inputs else {
                return Ok(DerivedOutput::Absent);
            };
            let keyed = cells(area).into_iter().chain([floor.clone()]);
            Ok(DerivedOutput::Inline(keyed.collect()))
        }))
        .derived(DerivedDecl::new(ANYWHERE, &[AREA], |_, inputs| {
            let [Some([area])] = inputs else {
                return Ok(DerivedOutput::Absent);
            };
            Ok(DerivedOutput::Inline(cells(area)))
        }))
        .index(IndexDecl::Spatial { aspect: BY_FLOOR })
        .partition_index(BY_FLOOR, OWNER)
        .index(IndexDecl::Spatial { aspect: ANYWHERE })
        .partition_index(ANYWHERE, OWNER)
        .derived(DerivedDecl::tracked(MET, count).reads_authored_indexes())
        .derived(
            DerivedDecl::tracked(MET_EARLIER, count)
                .ranked_auto(RANK, OWNER, &[], &[])
                .reads_indexes(),
        )
}
