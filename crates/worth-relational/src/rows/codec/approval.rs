//! A recorded merge approval: the plan digest it approves and when it was
//! given. Its key names the target, the source and the approver, so one
//! approver holds one approval per merge, and a fresh approval of a new
//! plan replaces an old one.

use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, Cell};
use crate::Error;

/// One approver's approval of one merge plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ApprovalRow {
    /// The approved plan's digest bytes.
    pub(crate) digest: [u8; 32],
    pub(crate) at: Timestamp,
}

impl ApprovalRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { digest, at } = self;
        cell(vec![
            Value::Bytes(InlineBytes::from_array(&digest)),
            Value::Timestamp(at),
        ])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Bytes(bytes), Value::Timestamp(at)] = fields else {
            return Err(Error::Corrupt("approval row"));
        };
        let digest = (bytes.as_bytes().try_into()).map_err(|_| Error::Corrupt("approval row"))?;
        Ok(Self { digest, at: *at })
    }
}
