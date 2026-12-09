//! The keyed-run rows: a run's receipt and the retention watermark below
//! which receipts may have been retired.

use worth_id::EntityId;
use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// A keyed run's receipt: who ran it, the digest it is bound to and when
/// the caller first issued it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KeyedReceiptRow {
    pub(crate) principal: EntityId,
    pub(crate) bound: [u8; 32],
    pub(crate) issued: Timestamp,
}

impl KeyedReceiptRow {
    pub(crate) fn cell(self) -> Cell {
        let Self {
            principal,
            bound,
            issued,
        } = self;
        cell(vec![
            Value::Entity(principal),
            Value::Bytes(InlineBytes::from_array(&bound)),
            Value::Timestamp(issued),
        ])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::Entity(principal), Value::Bytes(bound), Value::Timestamp(issued)] => Ok(Self {
                principal: *principal,
                bound: bound
                    .as_bytes()
                    .try_into()
                    .map_err(|_| Error::Corrupt("keyed run receipt"))?,
                issued: *issued,
            }),
            _ => Err(Error::Corrupt("keyed run receipt")),
        }
    }
}

/// The retention watermark of keyed receipts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RetentionRow {
    pub(crate) watermark: Timestamp,
}

impl RetentionRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { watermark } = self;
        cell(vec![Value::Timestamp(watermark)])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::Timestamp(watermark)] => Ok(Self { watermark }),
            _ => Err(Error::Corrupt("keyed run watermark")),
        }
    }
}
