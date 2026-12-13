//! The clock envelope shared by every log record.
use super::record::RootDelta;
use worth_value::{ColumnReader, ColumnWriter, Error, TypeFingerprint, WorthBinaryValue};

/// One root delta with its authority clock reading in Unix micros.
pub(crate) struct LoggedDelta {
    pub(crate) clock: i64,
    pub(crate) delta: RootDelta,
}

/// Size admission includes both the column tag and the reserved i64.
pub(crate) struct PreparedLog(Vec<u8>);

impl LoggedDelta {
    pub(crate) fn prepare(delta: RootDelta) -> Result<PreparedLog, Error> {
        let bytes = worth_value::encode_column(&Self { clock: 0, delta })?;
        Ok(PreparedLog(bytes.into_vec()))
    }
}

impl PreparedLog {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn finish(mut self, clock: i64) -> Result<Vec<u8>, Error> {
        let tag = LoggedDelta::FINGERPRINT.wire_tag().to_le_bytes();
        let field = self
            .0
            .get_mut(tag.len()..tag.len() + size_of::<i64>())
            .ok_or(Error::OutOfRange {
                what: "logged clock",
            })?;
        field.copy_from_slice(&clock.to_le_bytes());
        Ok(self.0)
    }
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
