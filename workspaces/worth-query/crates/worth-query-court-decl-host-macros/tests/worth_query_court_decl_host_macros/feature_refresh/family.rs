//! Parts as one family of features, and the reading of what each produces.
use worth_query_decl::facade::{WorthQueryFeatureDependsOn, WorthQueryReading};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
};

use super::schema::*;

/// A part is refreshed after the parts it is built from.
#[derive(WorthQueryFeatureDependsOn)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.parts.v1", feature = Part,
    key = PartRow::COL.id, depends_on = DependsOn, refresh = Edit, output = PartShape
)]
pub struct Parts;

/// What a part produces for the parts built from it.
#[derive(WorthQueryReading)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.part-shape.v1", scope = Part,
    root = PartRow::COL.id, context = Desk, stopped = String,
    reads(entities(Part)), memoize(capacity = 64)
)]
pub struct PartShape;

impl Reading<PartSchema> for PartShape {
    type Observation = u64;
    type Value = u64;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, PartSchema, PartShapeRead>,
        part: &Identity<PartSchema, Part>,
        (): &(),
    ) -> Result<u64, String> {
        let shape = reader.field(part, PartRow::COL.shape);
        shape.ok_or_else(|| "a part has a shape".to_owned())
    }

    fn compute(
        &self,
        shape: u64,
        _: &mut Checkpoint<'_>,
    ) -> Result<u64, WorthQueryManagedComputationDenial<String>> {
        Ok(shape)
    }
}
