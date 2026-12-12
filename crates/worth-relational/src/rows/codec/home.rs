//! Home-ledger rows a branch movement or a transaction reads back: a tag's
//! commit and a branch's count of references to a global record.

use worth_id::{CommitId, EntityId};
use worth_value::{BlobRef, InlineBytes, Value};

use super::super::cell::{cell, Cell};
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

/// An attached ticket keeps its owner until expiry, without retaining
/// the file or authorizing another attachment.
pub(crate) enum CustodyRow {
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

    pub(crate) fn cell(self) -> Cell {
        let mut fields = vec![Value::Entity(self.owner())];
        match self {
            Self::Uploading(_) => {}
            Self::Finished(_, blob) => fields.push(Value::blob(blob)),
            Self::Attached(_) => fields.push(Value::Bool(true)),
        }
        cell(fields)
    }

    pub(crate) fn decode(fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::Entity(owner)] => Ok(Self::Uploading(*owner)),
            [Value::Entity(owner), Value::Blob(blob)] => Ok(Self::Finished(*owner, **blob)),
            [Value::Entity(owner), Value::Bool(true)] => Ok(Self::Attached(*owner)),
            _ => Err(Error::Corrupt("blob custody row")),
        }
    }
}
