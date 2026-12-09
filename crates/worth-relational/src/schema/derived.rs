//! Required derived outputs: pure producers whose results are materialized as
//! rows (inline fields or a blob reference) in the same visible revision as
//! the inputs they were computed from.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

/// What a producer returns.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DerivedOutput {
    /// Stored as the output aspect's fields.
    Inline(Vec<Value>),
    /// Stored in the home's blob store; the output aspect holds one `Blob` field.
    Blob(Vec<u8>),
}

/// A pure producer: the entity and its input aspects (absent ones `None`),
/// in declared order.
pub type Producer =
    Arc<dyn Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String> + Send + Sync>;

/// One tier-one materialized output.
#[derive(Clone)]
pub struct DerivedDecl {
    pub(crate) output: SchemaAspectId,
    pub(crate) inputs: Vec<SchemaAspectId>,
    pub(crate) producer: Producer,
}

impl DerivedDecl {
    pub fn new(
        output: SchemaAspectId,
        inputs: &[SchemaAspectId],
        producer: impl Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            output,
            inputs: inputs.to_vec(),
            producer: Arc::new(producer),
        }
    }
}
