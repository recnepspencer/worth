//! The clock envelope shared by every log record.
use super::record::RootDelta;
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

/// One root delta with its authority clock reading in Unix micros.
pub(crate) struct LoggedDelta {
    pub(crate) clock: i64,
    pub(crate) delta: RootDelta,
}

impl WorthBinaryValue for LoggedDelta {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.logged_delta", 1)
        .field("clock", i64::FINGERPRINT)
        .field("delta", RootDelta::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 8 + RootDelta::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.clock)?;
        out.write(&self.delta)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            clock: input.read()?,
            delta: input.read()?,
        })
    }
}
