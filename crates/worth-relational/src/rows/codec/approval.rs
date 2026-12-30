//! A recorded approval. Each approver replaces its previous digest
//! for the same merge or action subject.

use worth_value::{InlineBytes, Timestamp, Value};

use super::super::cell::{cell, StoredCell};
use crate::Error;

/// One approver's approval of one plan.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct ApprovalRow {
    /// The approved plan's digest bytes.
    pub digest: [u8; 32],
    pub at: Timestamp,
    pub fields: Vec<[u8; 32]>,
}

impl ApprovalRow {
    pub fn cell(self) -> StoredCell {
        let Self { digest, at, fields } = self;
        let mut values = vec![
            Value::Bytes(InlineBytes::from_array(&digest)),
            Value::Timestamp(at),
        ];
        values.extend(
            fields
                .into_iter()
                .map(|hash| Value::Bytes(InlineBytes::from_array(&hash))),
        );
        cell(values)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Bytes(bytes), Value::Timestamp(at), hashes @ ..] = fields else {
            return Err(Error::Corrupt("approval row"));
        };
        let digest = (bytes.as_bytes().try_into()).map_err(|_| Error::Corrupt("approval row"))?;
        let fields = hashes
            .iter()
            .map(|value| {
                let Value::Bytes(bytes) = value else {
                    return Err(Error::Corrupt("case field"));
                };
                bytes
                    .as_bytes()
                    .try_into()
                    .map_err(|_| Error::Corrupt("case field"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            digest,
            at: *at,
            fields,
        })
    }
}
