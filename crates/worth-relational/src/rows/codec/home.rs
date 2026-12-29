//! Home-ledger rows a branch movement or a transaction reads back: a tag's
//! commit and a branch's count of references to a global record.

use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_merge::ApprovalDigest;
use worth_value::{decode_admitted, encode_column, BlobRef, DecodeBudget, InlineBytes, Value};

use super::super::cell::{cell, StoredCell};
use super::super::{RowKey, SystemCluster};
use crate::Error;

/// The commit a tag names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct TagRow {
    pub commit: CommitId,
}

impl TagRow {
    pub fn cell(self) -> StoredCell {
        let Self { commit } = self;
        cell(vec![Value::Bytes(InlineBytes::from_array(
            &commit.to_bytes(),
        ))])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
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
pub struct ReferenceMarkerRow {
    pub(crate) taken: u64,
}

impl ReferenceMarkerRow {
    pub(crate) fn cell(self) -> StoredCell {
        let Self { taken } = self;
        cell(vec![Value::UInt(taken)])
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match *fields {
            [Value::UInt(taken)] => Ok(Self { taken }),
            _ => Err(Error::Corrupt("reference marker row")),
        }
    }
}

/// An attached ticket keeps its owner until expiry, without retaining
/// the file or authorizing another attachment.
pub enum CustodyRow {
    Uploading(EntityId),
    Finished(EntityId, BlobRef),
    Attached(EntityId),
}

impl CustodyRow {
    pub(crate) fn owner(&self) -> EntityId {
        match *self {
            Self::Uploading(owner) | Self::Finished(owner, _) | Self::Attached(owner) => owner,
        }
    }

    pub fn cell(self) -> StoredCell {
        let mut fields = vec![Value::Entity(self.owner())];
        match self {
            Self::Uploading(_) => {}
            Self::Finished(_, blob) => fields.push(Value::blob(blob)),
            Self::Attached(_) => fields.push(Value::Bool(true)),
        }
        cell(fields)
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        match fields {
            [Value::Entity(owner)] => Ok(Self::Uploading(*owner)),
            [Value::Entity(owner), Value::Blob(blob)] => Ok(Self::Finished(*owner, **blob)),
            [Value::Entity(owner), Value::Bool(true)] => Ok(Self::Attached(*owner)),
            _ => Err(Error::Corrupt("blob custody row")),
        }
    }
}

/// A private merge review. Row choices record whether to take the source.
/// Derived choices record whether to reverse the dispute's ordered endpoints.
// v2-guard: plain-data
pub struct MergeReviewRow {
    pub heads: [CommitId; 2],
    pub digest: ApprovalDigest,
    pub choices: Vec<(RowKey, bool)>,
    pub derived: Vec<(super::DerivedDispute, bool)>,
}

impl MergeReviewRow {
    /// Explicit publication writes for every reviewer of this pair on
    /// the writer's root. A racing review forces the decision to repeat.
    pub fn deletions(
        rows: &crate::rows::RowSpace,
        pair: worth_id::BranchMergePair,
    ) -> Result<Vec<crate::rows::LoggedWrite>, Error> {
        let mut deleted = Vec::new();
        rows.scan(&Self::base(pair).items_range(), |key, _| {
            deleted.push(crate::rows::LoggedWrite::authored(*key, None));
        })?;
        Ok(deleted)
    }

    // Records aspects 0 and 1 hold ordinary records and reference markers.
    // Both full-width branch ids fit in one EntityId, without hashing.
    pub fn base(worth_id::BranchMergePair { target, source }: worth_id::BranchMergePair) -> RowKey {
        let bytes = (u128::from(source.get()) << 64) | u128::from(target.get());
        RowKey::system(
            SystemCluster::Records,
            EntityId::from_le_bytes(bytes.to_le_bytes()),
            SchemaAspectId::new(2),
        )
    }

    pub fn cell(&self) -> Result<StoredCell, Error> {
        let [target, source] = self
            .heads
            .map(|id| Value::Bytes(InlineBytes::from_array(&id.to_bytes())));
        let bytes = encode_column(&self.choices)?;
        let derived = encode_column(&self.derived)?;
        Ok(cell(vec![
            target,
            source,
            Value::Bytes(InlineBytes::from_array(self.digest.as_bytes())),
            Value::Bytes(InlineBytes::try_new(bytes.into_vec())?),
            Value::Bytes(InlineBytes::try_new(derived.into_vec())?),
        ]))
    }

    pub fn decode(cell: &StoredCell) -> Result<Self, Error> {
        let fields = cell.fields()?;
        let [Value::Bytes(target), Value::Bytes(source), Value::Bytes(digest), Value::Bytes(bytes), Value::Bytes(derived)] =
            fields
        else {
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
            digest: ApprovalDigest::from_bytes(
                digest
                    .as_bytes()
                    .try_into()
                    .map_err(|_| Error::Corrupt("merge review digest"))?,
            ),
            choices: decode_admitted(bytes.as_bytes(), DecodeBudget::STORED)?,
            derived: decode_admitted(derived.as_bytes(), DecodeBudget::STORED)?,
        })
    }
}
