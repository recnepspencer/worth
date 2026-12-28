//! A decision names the exact producer output and both authored alternatives.
//! The order here is the order of the two heads, never an entity tie-break.
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DerivedDispute {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
    pub(crate) relation: u32,
    pub(crate) target: EntityId,
    pub(crate) source: EntityId,
}

impl WorthBinaryValue for DerivedDispute {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.merge.derived_dispute", 1);
    const MIN_WIRE_BYTES: usize = 3 * EntityId::MIN_WIRE_BYTES + 8;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.subject)?;
        out.write(&self.output.get())?;
        out.write(&self.relation)?;
        out.write(&self.target)?;
        out.write(&self.source)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            subject: input.read()?,
            output: SchemaAspectId::new(input.read()?),
            relation: input.read()?,
            target: input.read()?,
            source: input.read()?,
        })
    }
}
