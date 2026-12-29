//! A decision names the exact producer output and both authored alternatives.
//! The key distinguishes branch order from canonical endpoint order.
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DerivedDispute {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
    pub(crate) relation: u32,
    pub(crate) rows: [EntityId; 2],
    pub(crate) by_endpoint: bool,
}

impl WorthBinaryValue for DerivedDispute {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.merge.derived_dispute", 2);
    const MIN_WIRE_BYTES: usize = 3 * EntityId::MIN_WIRE_BYTES + 8 + bool::MIN_WIRE_BYTES;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.subject)?;
        out.write(&self.output.get())?;
        out.write(&self.relation)?;
        let [first, second] = self.rows;
        out.write(&first)?;
        out.write(&second)?;
        out.write(&self.by_endpoint)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let dispute = Self {
            subject: input.read()?,
            output: SchemaAspectId::new(input.read()?),
            relation: input.read()?,
            rows: [input.read()?, input.read()?],
            by_endpoint: input.read()?,
        };
        let [first, second] = dispute.rows;
        if first == second || (dispute.by_endpoint && first > second) {
            return Err(Error::NonCanonical {
                reason: "precedence endpoints",
            });
        }
        Ok(dispute)
    }
}
