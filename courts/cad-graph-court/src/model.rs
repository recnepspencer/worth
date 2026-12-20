//! A synthetic geometric graph: vertices on rings, edges joining
//! consecutive vertices, faces owning pairs of edges, each body in its own
//! cluster. It exercises every relational subsystem the way a modeller
//! would, without any geometry kernel.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::HomeConfig;
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, IndexDecl, RelationDecl, Schema, Tx,
};
use worth_value::{DeleteRule, GraphLaw};
use worth_value::{ManualClock, Timestamp, Value};

pub const VERTEX: TableId = TableId::new(10);
pub const EDGE: TableId = TableId::new(11);
pub const FACE: TableId = TableId::new(12);
/// A vertex's `[x, y, z]`.
pub const POINT: SchemaAspectId = SchemaAspectId::new(10);
/// A face's box `[min x, y, z, max x, y, z]`, spatially indexed.
pub const BOUNDS: SchemaAspectId = SchemaAspectId::new(11);
/// A vertex's two `Int` readings, packed in the dense arena.
pub const READING: SchemaAspectId = SchemaAspectId::new(12);
/// A face's signed tag, ordered-indexed.
pub const TAG: SchemaAspectId = SchemaAspectId::new(13);
/// Derived from `BOUNDS`: the face's projected area.
pub const AREA: SchemaAspectId = SchemaAspectId::new(14);
/// Face -> edge, owned.
pub const LOOPS: u32 = 10;
/// Edge -> vertex, at most two per edge.
pub const ENDS: u32 = 11;
/// Face <-> face.
pub const ADJACENT: u32 = 12;
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
pub const HOME: HomeId = HomeId::from_bytes([3; 16]);

/// The model schema; `calls` counts every derived-output computation.
pub fn schema(calls: Arc<AtomicUsize>) -> Schema {
    schema_observed(move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
    })
}

/// The model schema; `observe` sees every area the producer computes.
pub fn schema_observed(observe: impl Fn(i64) + Send + Sync + 'static) -> Schema {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(VERTEX)
        .table(EDGE)
        .table(FACE)
        .aspect(AspectDecl::fields(POINT, VERTEX, &[open; 3]))
        .aspect(AspectDecl::fields(READING, VERTEX, &[open; 2]))
        .aspect(AspectDecl::fields(BOUNDS, FACE, &[open; 6]))
        .aspect(AspectDecl::fields(TAG, FACE, &[open]))
        .aspect(AspectDecl::fields(AREA, FACE, &[open]))
        .relation(RelationDecl::new(LOOPS, FACE, EDGE).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::Owned,
            GraphLaw::Cardinality {
                max_out: None,
                max_in: Some(1),
            },
        ]))
        .relation(RelationDecl::new(ENDS, EDGE, VERTEX).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::OnDelete(DeleteRule::Detach),
            GraphLaw::Cardinality {
                max_out: Some(2),
                max_in: None,
            },
        ]))
        .relation(RelationDecl::new(ADJACENT, FACE, FACE).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::OnDelete(DeleteRule::Detach),
            GraphLaw::Symmetric,
        ]))
        .derived(DerivedDecl::new(AREA, &[BOUNDS], move |_, inputs| {
            let corner = |at: usize| match inputs[0].and_then(|fields| fields.get(at)) {
                Some(Value::Int(value)) => *value,
                _ => 0,
            };
            let area = (corner(3) - corner(0)) * (corner(4) - corner(1));
            observe(area);
            Ok(DerivedOutput::Inline(vec![Value::Int(area)]))
        }))
        .index(IndexDecl::Spatial { aspect: BOUNDS })
        .index(IndexDecl::Ordered {
            aspect: TAG,
            field: 0,
        })
        .index(IndexDecl::Arena { aspect: READING })
        .build()
        .expect("the model schema is valid")
}

/// The principal [`reader`] admits.
pub const READER: EntityId = EntityId::new(TableId::new(99), 1, 0);

/// The grant that admits [`READER`].
pub const READER_GRANT: EntityId = EntityId::new(TableId::new(98), 1, 0);

/// Admits [`READER`] to read everything in `SCOPE`.
pub fn reader(tx: &mut Tx) -> Result<EntityId, Error> {
    tx.set_principal(READER, true)?;
    tx.grant(&Grant::allow(
        READER_GRANT,
        READER,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    ))?;
    Ok(READER)
}

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(5_000_000)))
}

pub fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HOME, clock.clone())
}

/// One body's entities.
// v2-guard: plain-data
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub vertices: Vec<EntityId>,
    pub edges: Vec<EntityId>,
    pub faces: Vec<EntityId>,
}

impl Body {
    pub fn cells(&self) -> usize {
        self.vertices.len() + self.edges.len() + self.faces.len()
    }
}

/// The box of face `index` of the body in `cluster`.
pub fn face_box(cluster: u64, index: usize) -> Vec<Value> {
    let (x, y) = (index as i64 * 10, cluster as i64 * 10);
    [x, y, 0, x + 8, y + 8, 4]
        .into_iter()
        .map(Value::Int)
        .collect()
}

/// Builds a ring body of `ring` vertices (and as many edges, and half as
/// many faces) in `cluster`.
pub fn body(tx: &mut Tx, cluster: u64, ring: usize) -> Result<Body, Error> {
    let mut built = Body::default();
    for at in 0..ring {
        let vertex = tx.create(VERTEX, cluster, SCOPE)?;
        let (x, y) = (at as i64, cluster as i64);
        tx.put(
            vertex,
            POINT,
            vec![Value::Int(x), Value::Int(y), Value::Int(0)],
        )?;
        tx.put(vertex, READING, vec![Value::Int(x), Value::Int(y)])?;
        built.vertices.push(vertex);
    }
    for at in 0..ring {
        let edge = tx.create(EDGE, cluster, SCOPE)?;
        tx.relate(ENDS, edge, built.vertices[at])?;
        tx.relate(ENDS, edge, built.vertices[(at + 1) % ring])?;
        built.edges.push(edge);
    }
    for at in 0..ring / 2 {
        let face = tx.create(FACE, cluster, SCOPE)?;
        tx.put(face, BOUNDS, face_box(cluster, at))?;
        tx.put(face, TAG, vec![Value::Int(at as i64 - (ring / 4) as i64)])?;
        tx.relate(LOOPS, face, built.edges[2 * at])?;
        tx.relate(LOOPS, face, built.edges[2 * at + 1])?;
        if let Some(previous) = built.faces.last() {
            tx.relate(ADJACENT, *previous, face)?;
        }
        built.faces.push(face);
    }
    Ok(built)
}
