//! Rows of two owners under a point grid and an ordered index, and watches
//! whose one output answers the model's readers of one owner.

use std::sync::{Arc, Mutex};

use cad_graph_court::Class;
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_ptree::Aabb;
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Schema};
use worth_value::Value;

use super::super::{vector, Field};
use super::MODEL;

pub(super) const OWNER: TableId = TableId::new(40);
pub(super) const ROW: TableId = TableId::new(41);
pub(super) const WATCH: TableId = TableId::new(42);
pub(super) const ROWS_IN: Class = Class {
    child: ROW,
    owner: OWNER,
    via: 40,
};
pub(super) const WATCHES_IN: Class = Class {
    child: WATCH,
    owner: OWNER,
    via: 41,
};
pub(super) const ROW_OWNER: SchemaAspectId = SchemaAspectId::new(40);
pub(super) const KEY: SchemaAspectId = SchemaAspectId::new(41);
pub(super) const POINT: SchemaAspectId = SchemaAspectId::new(42);
/// The number of the reader a watch stands for, and what it answers.
pub(super) const READS: SchemaAspectId = SchemaAspectId::new(43);
pub(super) const FOUND: SchemaAspectId = SchemaAspectId::new(44);

/// The rows with a key in `low..=high`, or only the first by key and ID.
#[derive(Clone)]
pub(super) struct Query {
    pub lane: u64,
    pub low: u64,
    pub high: u64,
    pub first: bool,
}

pub(super) fn queries() -> Vec<Query> {
    let read = |fields: Vec<Field>| Query {
        lane: fields[0].number(),
        low: fields[1].number(),
        high: fields[2].number(),
        first: fields[3].flag(),
    };
    let queries: Vec<_> = vector(MODEL, "readers").into_iter().map(read).collect();
    assert_eq!(queries.len(), 5, "the model's readers were not all parsed");
    queries
}

pub(super) fn owner(id: u64) -> EntityId {
    EntityId::new(OWNER, id, 0)
}

pub(super) fn row(id: u64) -> EntityId {
    EntityId::new(ROW, id, 0)
}

pub(super) fn mask(found: &[EntityId]) -> u64 {
    found.iter().map(|id| 1 << id.slot()).sum()
}

impl Query {
    /// Only the nearest key, or every point box in the range.
    pub fn probe(&self) -> (SchemaAspectId, IndexQuery) {
        let key = |at: u64| Value::Int(at as i64).ordered_key().unwrap();
        if self.first {
            let nearest = IndexQuery::Neighbor {
                key: key(self.low),
                end: Some(key(self.high + 1)),
                inclusive: true,
                predecessor: false,
            };
            return (KEY, nearest);
        }
        let area = ([self.low as f64; 3], [self.high as f64; 3]);
        let cover = Aabb::quantize(area.0, area.1).unwrap();
        (POINT, IndexQuery::Overlap(cover, area, Vec::new()))
    }
}

pub(super) type Runs = Arc<Mutex<Vec<u64>>>;

pub(super) fn schema(runs: &Runs) -> Schema {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(POINT, ROW, &[open; 6]).projected_from(
        Box::new([KEY]),
        Some((3, |value, _| {
            let Value::Int(at) = value else { return None };
            let at = f64::from(i32::try_from(*at).ok()?);
            Some(([at; 3], [at; 3]))
        })),
    );
    let project = DerivedDecl::new(POINT, &[KEY], |_, inputs| {
        let [Some([Value::Int(at)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let point = [*at as f64; 3];
        let cover = Aabb::quantize(point, point).unwrap();
        let cells = cover.min().into_iter().chain(cover.max());
        Ok(DerivedOutput::Inline(cells.map(Value::Int).collect()))
    });
    let (runs, queries) = (runs.clone(), queries());
    let found = DerivedDecl::tracked(FOUND, move |reads, watch| {
        let number = reads.get(watch, READS)?;
        let Some([Value::UInt(at)]) = number.as_deref() else {
            return Ok(DerivedOutput::Absent);
        };
        let query = &queries[*at as usize];
        runs.lock().unwrap().push(*at);
        let (aspect, probe) = query.probe();
        let hits = if query.first {
            let hit = reads.probe_owned_first(owner(query.lane), aspect, probe)?;
            hit.into_iter().collect()
        } else {
            reads.probe_owned(owner(query.lane), aspect, probe)?
        };
        Ok(DerivedOutput::Inline(vec![Value::UInt(mask(&hits))]))
    });
    let builder = Schema::builder().table(OWNER).table(ROW).table(WATCH);
    let builder = builder.policy(WATCHES_IN.inherited(ROWS_IN.inherited(RebacPolicy::new())));
    WATCHES_IN
        .declare(ROWS_IN.declare(builder))
        .aspect(AspectDecl::field(ROW_OWNER, ROW, open))
        .aspect(AspectDecl::field(KEY, ROW, open))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: POINT })
        .partition_index(POINT, ROW_OWNER)
        .index(IndexDecl::Ordered {
            aspect: KEY,
            field: 0,
        })
        .partition_index(KEY, ROW_OWNER)
        .aspect(AspectDecl::field(READS, WATCH, open))
        .aspect(AspectDecl::field(FOUND, WATCH, open))
        .derived(found.reads_authored_indexes())
        .build()
        .expect("the region schema is valid")
}
