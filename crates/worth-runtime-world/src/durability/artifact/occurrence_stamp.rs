//! Which Home incarnation published an occurrence, and when its World saw it.

use worth_foundational::facade::HomeIncarnation;
use worth_foundational::time::{AttestedTime, ClockSourceIdentity, TimeSourceEpoch};

use crate::durability::codec::fields::{number, Emit, Read};
use crate::durability::WorldDurableFrameDenial as Denial;

/// Recorded with the occurrence itself, so the publication index is exactly as
/// durable as the publications it indexes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WorldOccurrenceStamp {
    pub(crate) incarnation: HomeIncarnation,
    /// `None` when the World's clock had no wall reading to attest.
    pub(crate) observed: Option<AttestedTime>,
}

impl WorldOccurrenceStamp {
    /// Present and absent readings encode alike, so the envelope is prepaid
    /// before the reading is taken.
    pub(in crate::durability) const ENCODED_BYTES: usize = 8 + 1 + 8 + 8;

    pub(in crate::durability) fn write(self, out: &mut Emit<'_>) -> Result<(), Denial> {
        number(out, self.incarnation.get())?;
        out(&[u8::from(self.observed.is_some())])?;
        let (nanos, source) = self.observed.map_or((0, 0), |at| {
            (at.unix_nanos(), at.source().identity().value())
        });
        number(out, nanos)?;
        number(out, source)
    }

    pub(in crate::durability) fn read(input: &mut Read<'_>) -> Result<Self, Denial> {
        let incarnation =
            HomeIncarnation::from_recorded(input.number()?).ok_or(Denial::Malformed)?;
        let present = input.fixed::<1>()?;
        let (nanos, source) = (input.number()?, input.number()?);
        let observed = match present {
            [0] if nanos == 0 && source == 0 => None,
            [1] => Some(AttestedTime::new(
                nanos,
                TimeSourceEpoch::new(ClockSourceIdentity::new(source)),
            )),
            _ => return Err(Denial::Malformed),
        };
        Ok(Self {
            incarnation,
            observed,
        })
    }
}
