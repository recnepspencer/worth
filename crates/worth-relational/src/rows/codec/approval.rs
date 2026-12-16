//! A recorded approval. Each approver replaces its previous digest
//! for the same merge or action subject.

use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// One approver's approval of one plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct ApprovalRow {
    /// The approved plan's digest bytes.
    pub digest: [u8; 32],
    pub at: Timestamp,
}

impl ApprovalRow {
    pub fn cell(self) -> StoredCell {
        let Self { digest, at } = self;
        cell(vec![
            Value::Bytes(InlineBytes::from_array(&digest)),
            Value::Timestamp(at),
        ])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Bytes(bytes), Value::Timestamp(at)] = fields else {
            return Err(Error::Corrupt("approval row"));
        };
        let digest = (bytes.as_bytes().try_into()).map_err(|_| Error::Corrupt("approval row"))?;
        Ok(Self { digest, at: *at })
    }
}
