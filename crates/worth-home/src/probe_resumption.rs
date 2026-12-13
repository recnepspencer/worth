//! The operator audit of a resumed probe. Its operation is the number of
//! the effect resumed, so its payload, not that number, says what it is.

use worth_relational::{EffectIntent, EffectPayload, AUDIT_DESTINATION};
use worth_value::{InlineBytes, Timestamp};

use crate::Error;

/// What opens a resumed probe's payload; four little-endian words follow.
const RESUME_PROBE: &[u8; 12] = b"resume_probe";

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

impl ProbeResumption {
    pub(crate) fn intent(self) -> Result<EffectIntent, Error> {
        let resumed = u64::try_from(self.resumed.unix_micros())
            .map_err(|_| Error::Corrupt("probe resumption time"))?;
        let mut payload = RESUME_PROBE.to_vec();
        for field in [self.effect, self.generation, self.revision, resumed] {
            payload.extend(field.to_le_bytes());
        }
        Ok(EffectIntent {
            destination: AUDIT_DESTINATION,
            operation: self.effect,
            payload: EffectPayload::Inline(InlineBytes::try_new(payload)?),
        })
    }

    /// The resumption `intent` audits, or `None` for any other effect.
    /// A malformed resumption is corruption, never an absent audit.
    pub(crate) fn read(intent: &EffectIntent) -> Result<Option<Self>, Error> {
        let EffectPayload::Inline(payload) = &intent.payload else {
            return Ok(None);
        };
        let (AUDIT_DESTINATION, Some(fields)) = (
            intent.destination,
            payload.as_bytes().strip_prefix(RESUME_PROBE),
        ) else {
            return Ok(None);
        };
        let malformed = || Error::Corrupt("probe resumption audit");
        let (words, []) = fields.as_chunks::<8>() else {
            return Err(malformed());
        };
        let &[effect, generation, revision, resumed] = words else {
            return Err(malformed());
        };
        let resumed = i64::try_from(u64::from_le_bytes(resumed)).map_err(|_| malformed())?;
        let effect = u64::from_le_bytes(effect);
        if effect != intent.operation {
            return Err(malformed());
        }
        Ok(Some(Self {
            effect,
            generation: u64::from_le_bytes(generation),
            revision: u64::from_le_bytes(revision),
            resumed: Timestamp::from_unix_micros(resumed),
        }))
    }
}
