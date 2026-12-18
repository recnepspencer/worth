//! A branch movement that makes no commit, and its wire form.

use worth_id::{BranchId, CommitId};
use worth_value::{ColumnReader, ColumnWriter, Error};

use crate::git::Sharing;
use crate::rows::BranchSharingRow;
use crate::schema::InvariantSetDigest;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Move {
    Undo {
        to: CommitId,
    },
    Redo {
        to: CommitId,
    },
    /// To `to`, keeping the rule set `reconciled` the merge checked.
    FastForward {
        source: BranchId,
        to: CommitId,
        reconciled: InvariantSetDigest,
    },
}

impl Move {
    pub(super) fn write(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Undo { to } => {
                out.write(&0u8)?;
                put_commit(out, *to)
            }
            Self::Redo { to } => {
                out.write(&1u8)?;
                put_commit(out, *to)
            }
            Self::FastForward {
                source,
                to,
                reconciled,
            } => {
                out.write(&2u8)?;
                put_branch(out, *source)?;
                put_commit(out, *to)?;
                out.write(&reconciled.to_bytes())
            }
        }
    }

    pub(super) fn read(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(match input.read::<u8>()? {
            0 => Self::Undo {
                to: get_commit(input)?,
            },
            1 => Self::Redo {
                to: get_commit(input)?,
            },
            2 => Self::FastForward {
                source: get_branch(input)?,
                to: get_commit(input)?,
                reconciled: InvariantSetDigest::from_bytes(input.read()?),
            },
            _ => return Err(bad("branch movement")),
        })
    }
}

fn put_commit(out: &mut ColumnWriter, id: CommitId) -> Result<(), Error> {
    out.write(&id.to_bytes())
}

fn get_commit(input: &mut ColumnReader<'_>) -> Result<CommitId, Error> {
    Ok(CommitId::from_bytes(input.read()?))
}

pub(super) fn put_branch(out: &mut ColumnWriter, branch: BranchId) -> Result<(), Error> {
    out.write(&branch.get())
}

pub(super) fn get_branch(input: &mut ColumnReader<'_>) -> Result<BranchId, Error> {
    Ok(BranchId::new(input.read()?))
}

pub(super) fn bad(what: &'static str) -> Error {
    Error::OutOfRange { what }
}

/// A sharing as its tag and every flag of its protection, one bit each.
pub fn sharing_fields(sharing: Sharing) -> (u8, u64) {
    match sharing {
        Sharing::Private => (0, 0),
        Sharing::Shared(protection) => (1, BranchSharingRow::of(protection).bits()),
    }
}

pub fn sharing_of(tag: u8, bits: u64) -> Result<Sharing, Error> {
    let row = BranchSharingRow::from_bits(bits).ok_or_else(|| bad("branch protection flags"))?;
    Ok(match (tag, bits) {
        (0, 0) => Sharing::Private,
        (1, _) => Sharing::Shared(row.protection()),
        _ => return Err(bad("branch sharing")),
    })
}
