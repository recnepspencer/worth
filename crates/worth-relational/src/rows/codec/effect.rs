//! The effect ledger row: one outbound effect and where it stands.

use worth_value::Value;

use super::super::cell::{cell, Cell};
use crate::effects::EffectPayload;
use crate::Error;

/// A ledger row: id, destination, operation, payload, origin branch and
/// clock, claims, dispatchability, the four state fields and the origin
/// branch's incarnation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EffectRow {
    pub(crate) id: u64,
    pub(crate) destination: u64,
    pub(crate) operation: u64,
    pub(crate) payload: EffectPayload,
    pub(crate) origin: u64,
    pub(crate) origin_clock: u64,
    pub(crate) claims: u64,
    pub(crate) dispatchable: bool,
    pub(crate) state: [u64; 4],
    pub(crate) origin_incarnation: u64,
}

impl EffectRow {
    pub(crate) fn cell(self) -> Cell {
        let Self {
            id,
            destination,
            operation,
            payload,
            origin,
            origin_clock,
            claims,
            dispatchable,
            state: [state, incarnation, claim, lease_until],
            origin_incarnation,
        } = self;
        cell(vec![
            Value::UInt(id),
            Value::UInt(destination),
            Value::UInt(operation),
            match payload {
                EffectPayload::Inline(bytes) => Value::Bytes(bytes),
                EffectPayload::Blob(blob) => Value::Blob(blob),
            },
            Value::UInt(origin),
            Value::UInt(origin_clock),
            Value::UInt(claims),
            Value::Bool(dispatchable),
            Value::UInt(state),
            Value::UInt(incarnation),
            Value::UInt(claim),
            Value::UInt(lease_until),
            Value::UInt(origin_incarnation),
        ])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::UInt(id), Value::UInt(destination), Value::UInt(operation), payload, Value::UInt(origin), Value::UInt(origin_clock), Value::UInt(claims), Value::Bool(dispatchable), Value::UInt(state), Value::UInt(incarnation), Value::UInt(claim), Value::UInt(lease_until), Value::UInt(origin_incarnation)] =
            fields
        else {
            return Err(Error::Corrupt("effect ledger row"));
        };
        let payload = match payload {
            Value::Bytes(bytes) => EffectPayload::Inline(bytes.clone()),
            Value::Blob(blob) => EffectPayload::Blob(*blob),
            _ => return Err(Error::Corrupt("effect ledger row")),
        };
        Ok(Self {
            id: *id,
            destination: *destination,
            operation: *operation,
            payload,
            origin: *origin,
            origin_clock: *origin_clock,
            claims: *claims,
            dispatchable: *dispatchable,
            state: [*state, *incarnation, *claim, *lease_until],
            origin_incarnation: *origin_incarnation,
        })
    }
}
