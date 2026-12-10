//! The effect ledger row: one outbound effect and where it stands.

use worth_value::{BlobRef, InlineBytes, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// The payload column of a ledger row: inline bytes or a committed blob.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PayloadCell {
    Inline(InlineBytes),
    Blob(BlobRef),
}

/// A ledger row: id, destination, operation, payload, origin branch and
/// clock, claims, dispatchability, the four state fields and the origin
/// branch's incarnation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EffectRow {
    pub(crate) id: u64,
    pub(crate) destination: u64,
    pub(crate) operation: u64,
    pub(crate) payload: PayloadCell,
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
                PayloadCell::Inline(bytes) => Value::Bytes(bytes),
                PayloadCell::Blob(blob) => Value::blob(blob),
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
