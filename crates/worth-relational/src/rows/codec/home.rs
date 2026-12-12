//! Home-ledger rows a branch movement or a transaction reads back: a tag's
//! commit and a branch's count of references to a global record.

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_value::{decode_admitted, encode_column, BlobRef, DecodeBudget, InlineBytes, Value};

use super::super::cell::{cell, Cell};
use super::super::{RowKey, SystemCluster};
use crate::Error;

/// The commit a tag names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TagRow {
    pub(crate) commit: CommitId,
}

impl TagRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { commit } = self;
        cell(vec![Value::Bytes(InlineBytes::from_array(
            &commit.to_bytes(),
        ))])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Bytes(bytes)] = fields else {
            return Err(Error::Corrupt("tag row"));
        };
        let commit = bytes
            .as_bytes()
            .try_into()
            .map_err(|_| Error::Corrupt("tag row"))?;
        Ok(Self {
            commit: CommitId::from_bytes(commit),
        })
    }
}

/// How many references one branch has taken to a global record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReferenceMarkerRow {
    pub(crate) taken: u64,
}

impl ReferenceMarkerRow {
    pub(crate) fn cell(self) -> Cell {
        let Self { taken } = self;
        cell(vec![Value::UInt(taken)])
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match *fields {
            [Value::UInt(taken)] => Ok(Self { taken }),
            _ => Err(Error::Corrupt("reference marker row")),
        }
    }
}

/// Custody before and after finishing an upload.
pub(crate) struct CustodyRow {
    pub(crate) owner: EntityId,
    pub(crate) blob: Option<BlobRef>,
}

impl CustodyRow {
    pub(crate) fn cell(self) -> Cell {
        let mut fields = vec![Value::Entity(self.owner)];
        fields.extend(self.blob.map(Value::blob));
        cell(fields)
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let (owner, blob) = match fields {
            [Value::Entity(owner)] => (*owner, None),
            [Value::Entity(owner), Value::Blob(blob)] => (*owner, Some(**blob)),
            _ => return Err(Error::Corrupt("blob custody row")),
        };
        Ok(Self { owner, blob })
    }
}

/// A private merge review. Each choice names a conflict key and whether
/// it takes the source. No fields, blobs or references to retained history.
pub(crate) struct MergeReviewRow {
    pub(crate) heads: [CommitId; 2],
    pub(crate) choices: Vec<(RowKey, bool)>,
}

impl MergeReviewRow {
    // Records aspects 0 and 1 hold ordinary records and reference markers.
    // Both full-width branch ids fit in one EntityId, without hashing.
    pub(crate) fn base((target, source): (BranchId, BranchId)) -> RowKey {
        let bytes = (u128::from(source.get()) << 64) | u128::from(target.get());
        RowKey::system(
            SystemCluster::Records,
            EntityId::from_le_bytes(bytes.to_le_bytes()),
            SchemaAspectId::new(2),
        )
    }

    pub(crate) fn cell(&self) -> Result<Cell, Error> {
        let [target, source] = self
            .heads
            .map(|id| Value::Bytes(InlineBytes::from_array(&id.to_bytes())));
        let bytes = encode_column(&self.choices)?;
        Ok(cell(vec![
            target,
            source,
            Value::Bytes(InlineBytes::try_new(bytes.into_vec())?),
        ]))
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        let [Value::Bytes(target), Value::Bytes(source), Value::Bytes(bytes)] = fields else {
            return Err(Error::Corrupt("merge review record"));
        };
        let head = |id: &InlineBytes| {
            id.as_bytes()
                .try_into()
                .map(CommitId::from_bytes)
                .map_err(|_| Error::Corrupt("merge review head"))
        };
        Ok(Self {
            heads: [head(target)?, head(source)?],
            choices: decode_admitted(bytes.as_bytes(), DecodeBudget::STORED)?,
        })
    }
}
