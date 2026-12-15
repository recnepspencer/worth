//! The operator audit of a resumed probe, framed as every operator audit
//! is by [`AuditEffect`](crate::AuditEffect).

use worth_value::{decode_admitted, encode_column, DecodeBudget, Timestamp};

use crate::Error;

/// An operator opening a new question budget for an effect whose probes
/// ran out: the effect, the send generation and record revision it was
/// resumed at, and when.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbeResumption {
    pub effect: u64,
    pub generation: u64,
    pub revision: u64,
    pub resumed: Timestamp,
}

/// `(effect, (generation, (revision, resumed)))`.
type ResumptionWire = (u64, (u64, (u64, Timestamp)));

impl ProbeResumption {
    pub(crate) fn encode(self) -> Result<Vec<u8>, Error> {
        let wire: ResumptionWire = (
            self.effect,
            (self.generation, (self.revision, self.resumed)),
        );
        Ok(encode_column(&wire)?.into_vec())
    }

    /// The resumption `bytes` record. A malformed one is corruption.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (effect, (generation, (revision, resumed))): ResumptionWire =
            decode_admitted(bytes, DecodeBudget::STORED)
                .map_err(|_| Error::Corrupt("probe resumption audit"))?;
        Ok(Self {
            effect,
            generation,
            revision,
            resumed,
        })
    }
}
