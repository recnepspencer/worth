//! The effect ledger row: one outbound effect and where it stands.

use worth_value::{BlobRef, InlineBytes, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// The payload column of a ledger row: inline bytes or a committed blob.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PayloadCell {
    Inline(InlineBytes),
    Blob(BlobRef),
}

impl PayloadCell {
    fn value(self) -> Value {
        match self {
            Self::Inline(bytes) => Value::Bytes(bytes),
            Self::Blob(blob) => Value::blob(blob),
        }
    }

    /// The column as its ledger row stores it: bytes long enough to spill
    /// are kept in the blob store, as any field's are.
    pub(crate) fn stored(self) -> StoredCell {
        cell(vec![self.value()])
    }
}

/// Scheduling status, independent of the provider's terminal facts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EffectDisposition {
    #[default]
    Runnable,
    Waiting,
    ProbeExhausted,
    SendsExhausted,
    Contradictory,
}

impl EffectDisposition {
    pub fn parked(self) -> bool {
        matches!(
            self,
            Self::ProbeExhausted | Self::SendsExhausted | Self::Contradictory
        )
    }

    fn tag(self) -> u64 {
        match self {
            Self::Runnable => 0,
            Self::Waiting => 1,
            Self::ProbeExhausted => 2,
            Self::SendsExhausted => 3,
            Self::Contradictory => 4,
        }
    }
    fn decode(tag: u64) -> Result<Self, Error> {
        match tag {
            0 => Ok(Self::Runnable),
            1 => Ok(Self::Waiting),
            2 => Ok(Self::ProbeExhausted),
            3 => Ok(Self::SendsExhausted),
            4 => Ok(Self::Contradictory),
            _ => Err(Error::Corrupt("effect disposition")),
        }
    }
}

/// Durable attempt accounting. Zero reservation means no probe owns this row.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct EffectProgress {
    pub(crate) sends: u32,
    pub(crate) probes: u32,
    pub(crate) revision: u64,
    pub(crate) start: u64,
    pub(crate) due: u64,
    pub(crate) reserved: u64,
    pub(crate) policy: u64,
    pub(crate) disposition: EffectDisposition,
    /// Stable queue prefix while another row holds this provider key.
    pub(crate) waiting_on: Option<u64>,
}

/// A ledger row: id, destination, operation, payload, origin branch and
/// clock, claims, dispatchability, the four state fields and the origin
/// branch's incarnation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectRow {
    pub(crate) id: u64,
    pub(crate) destination: u64,
    pub(crate) operation: u64,
    pub(crate) payload: PayloadCell,
    pub(crate) max_sends: Option<u32>,
    pub(crate) origin: u64,
    pub(crate) origin_clock: u64,
    pub(crate) claims: u64,
    pub(crate) progress: EffectProgress,
    pub(crate) dispatchable: bool,
    pub(crate) state: [u64; 4],
    pub(crate) origin_incarnation: u64,
}

impl EffectRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self {
            id,
            destination,
            operation,
            payload,
            max_sends,
            origin,
            origin_clock,
            claims,
            progress: p,
            dispatchable,
            state: [state, incarnation, claim, lease_until],
            origin_incarnation,
        } = self;
        let mut fields = vec![
            Value::UInt(id),
            Value::UInt(destination),
            Value::UInt(operation),
            payload.value(),
            Value::UInt(origin),
            Value::UInt(origin_clock),
            Value::UInt(claims),
            Value::Bool(dispatchable),
            Value::UInt(state),
            Value::UInt(incarnation),
            Value::UInt(claim),
            Value::UInt(lease_until),
            Value::UInt(origin_incarnation),
            Value::UInt(u64::from(p.sends)),
            Value::UInt(u64::from(p.probes)),
            Value::UInt(p.revision),
            Value::UInt(p.start),
            Value::UInt(p.due),
            Value::UInt(p.reserved),
            Value::UInt(p.policy),
            Value::UInt(p.disposition.tag()),
        ];
        if let Some(anchor) = p.waiting_on {
            fields.push(Value::UInt(anchor));
        }
        if let Some(limit) = max_sends {
            fields.push(Value::Int(i64::from(limit)));
        }
        cell(fields)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::UInt(id), Value::UInt(destination), Value::UInt(operation), payload, Value::UInt(origin), Value::UInt(origin_clock), Value::UInt(claims), Value::Bool(dispatchable), Value::UInt(state), Value::UInt(incarnation), Value::UInt(claim), Value::UInt(lease_until), Value::UInt(origin_incarnation), Value::UInt(sends), Value::UInt(probes), Value::UInt(revision), Value::UInt(start), Value::UInt(due), Value::UInt(reserved), Value::UInt(policy), Value::UInt(disposition), tail @ ..] =
            fields
        else {
            return Err(Error::Corrupt("effect ledger row"));
        };
        let payload = match payload {
            Value::Bytes(bytes) => PayloadCell::Inline(bytes.clone()),
            Value::Blob(blob) => PayloadCell::Blob(**blob),
            Value::Bool(_)
            | Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(Error::Corrupt("effect ledger row")),
        };
        let corrupt = Error::Corrupt("effect progress");
        // Generations span ownership transfers. Send budgets are per row.
        if i64::try_from(*start).is_err()
            || i64::try_from(*due).is_err()
            || i64::try_from(*reserved).is_err()
            || *claims < *sends
            || (*sends == 0 && *claims != 0)
        {
            return Err(corrupt);
        }
        let disposition = EffectDisposition::decode(*disposition)?;
        let (waiting_on, max_sends) = match tail {
            [] => (None, None),
            [Value::UInt(anchor)] if *state == 0 && disposition == EffectDisposition::Waiting => {
                (Some(*anchor), None)
            }
            [Value::Int(n)] if *n > 0 => (
                None,
                Some(u32::try_from(*n).map_err(|_| Error::Corrupt("effect max sends"))?),
            ),
            [Value::UInt(anchor), Value::Int(n)]
                if *state == 0 && disposition == EffectDisposition::Waiting && *n > 0 =>
            {
                (
                    Some(*anchor),
                    Some(u32::try_from(*n).map_err(|_| Error::Corrupt("effect max sends"))?),
                )
            }
            _ => return Err(corrupt),
        };
        Ok(Self {
            progress: EffectProgress {
                waiting_on,
                sends: u32::try_from(*sends).map_err(|_| Error::Corrupt("effect attempts"))?,
                probes: u32::try_from(*probes).map_err(|_| Error::Corrupt("effect probes"))?,
                revision: *revision,
                start: *start,
                due: *due,
                reserved: *reserved,
                policy: *policy,
                disposition,
            },
            id: *id,
            destination: *destination,
            operation: *operation,
            payload,
            max_sends,
            origin: *origin,
            origin_clock: *origin_clock,
            claims: *claims,
            dispatchable: *dispatchable,
            state: [*state, *incarnation, *claim, *lease_until],
            origin_incarnation: *origin_incarnation,
        })
    }
}
