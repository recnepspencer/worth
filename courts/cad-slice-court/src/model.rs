//! The spatial assembly the court drives, declared through
//! `worth-query-decl` alone: bodies placed in space, the authored features
//! that shape them, their derived solid summary and blob-backed mesh, an
//! ordered index for point reads and a 3-axis spatial index over their
//! bounds.

use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, RebacPolicy, SpatialBox, WorthBinaryValue,
    WorthManagedIndex, WorthMultikeyIndex, WorthProducer, WorthQuery, WorthSchema,
};

/// The tessellated surface of one body; its bytes live in the blob store
/// and the body row holds only the reference.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "slice.mesh_output")]
pub struct MeshOutput {
    pub triangles: u32,
}

/// The settled solid summary of one body.
#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "slice.solid_summary")]
pub struct SolidSummary {
    pub volume: i64,
}

/// One placed body. `key` is authored; the remaining fields are derived
/// from its features and settled in the commit that edits them. `volume`
/// and `mesh` are sensitive: a reader sees them only through a
/// `ReadSensitive` grant, which the slice revokes.
#[derive(WorthSchema)]
#[worth(entity = "slice.body")]
pub struct Body {
    pub key: u32,
    pub bounds: SpatialBox<3>,
    #[worth(sensitive)]
    pub volume: i64,
    #[worth(sensitive)]
    pub mesh: Option<BlobField<MeshOutput>>,
    /// The geometry producer version that settled the derived fields.
    pub settled_by: u16,
}

/// An authored feature of a body: slot 0 is the base extrusion length
/// along x, slot 1 the boss height along z.
#[derive(WorthSchema)]
#[worth(entity = "slice.feature", owned_by = Body, key = slot)]
pub struct Feature {
    pub slot: u16,
    pub length: i32,
}

/// One body by its key: the warm point read.
#[derive(WorthQuery)]
#[worth(query = "slice.body_by_key", from = Body, ability = Read, order_by(key), limit = 1)]
pub struct BodyByKey {
    pub key: u32,
}

#[derive(WorthManagedIndex)]
#[worth(index = "slice.bodies_by_key", on = Body, ordered(key))]
pub struct BodiesByKey;

#[derive(WorthMultikeyIndex)]
#[worth(index = "slice.bodies_in_bounds", on = Body, spatial(bounds))]
pub struct BodiesInBounds;

/// Tier 1: the solid summary, required in the revision of every feature
/// edit and coupled with the mesh.
#[derive(WorthProducer)]
#[worth(producer = "slice.solid", evaluation = fresh, output = SolidSummary,
        reads(Body, Feature), required, coupled(MeshProducer))]
pub struct SolidProducer;

/// Tier 1: the mesh, settled atomically with the solid summary.
#[derive(WorthProducer)]
#[worth(producer = "slice.mesh", evaluation = fresh, output = MeshOutput,
        reads(Body, Feature), required, coupled(SolidProducer))]
pub struct MeshProducer;

/// Tier 2: a body's mass, a pure reading of its settled volume memoized
/// per body over one pinned snapshot.
#[derive(WorthProducer)]
#[worth(producer = "slice.mass", evaluation = fresh, output = u64,
        reads(Body), memo(Body::VOLUME))]
pub struct MassReading;

/// The same reading at producer version 2: an upgraded recipe.
#[derive(WorthProducer)]
#[worth(producer = "slice.mass", version = 2, evaluation = fresh, output = u64,
        reads(Body), memo(Body::VOLUME))]
pub struct MassReadingV2;

worth_program! {
    pub struct Slice;
    name: "slice.assembly",
    version: 1,
    entities: [Body, Feature],
    queries: [BodyByKey],
    indexes: [BodiesByKey, BodiesInBounds],
    producers: [SolidProducer, MeshProducer, MassReading],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// The same assembly whose mass reading was upgraded to version 2.
worth_program! {
    pub struct SliceV2;
    name: "slice.assembly",
    version: 1,
    entities: [Body, Feature],
    queries: [BodyByKey],
    indexes: [BodiesByKey, BodiesInBounds],
    producers: [SolidProducer, MeshProducer, MassReadingV2],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
