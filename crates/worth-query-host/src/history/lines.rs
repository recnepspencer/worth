//! The history-tree registry: every live line (a branch the tree forked to
//! keep an undone future, or to return to a bookmark) with the line it
//! forked from and the commit both share last; the named bookmarks, each
//! pinned by a branch of its own; and one boundary below which a line that
//! is gone was truncated. A truncated line leaves no record behind, so the
//! registry holds only what retention keeps. All are host home records,
//! written in the delta that forks or deletes the branch they describe;
//! the line and bookmark records live with every other record naming a
//! branch, which a close forgets for each branch it discards.

use worth_id::BranchId;
use worth_value::Value;

pub(super) use crate::home::line_key;
use crate::home::{corrupt, Core, HostRecord, RecordTxn};
pub use crate::home::{Bookmark, HistoryLine};
use crate::{Error, Unknown};

/// The line below which every line that is gone was truncated.
struct Boundary(u64);

impl HostRecord for Boundary {
    const SPACE: &'static str = "worth.host.history-boundary";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        Vec::new()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::UInt(self.0)]
    }

    fn decode(_: &[u8], fields: &[Value]) -> Result<Self, Error> {
        match fields {
            [Value::UInt(boundary)] => Ok(Self(*boundary)),
            _ => Err(corrupt("history boundary record")),
        }
    }
}

/// Every live line, oldest first.
pub(crate) fn lines(core: &Core) -> Result<Vec<HistoryLine>, Error> {
    core.records().list()
}

fn line_of(core: &Core, line: BranchId) -> Result<Option<HistoryLine>, Error> {
    core.records().get(&line_key(line))
}

/// Forgets `line`; `truncating` raises the truncation boundary to it.
pub(super) fn forget_in(
    records: &mut RecordTxn<'_, '_>,
    line: BranchId,
    truncating: bool,
) -> Result<(), Error> {
    records.remove::<HistoryLine>(&line_key(line))?;
    if truncating {
        let boundary = records.get::<Boundary>(&[])?.map_or(0, |found| found.0);
        records.put(&Boundary(boundary.max(line.get())))?;
    }
    Ok(())
}

/// Whether `line`, which no longer exists, lies below the truncation
/// boundary.
pub(crate) fn truncated(core: &Core, line: BranchId) -> Result<bool, Error> {
    let boundary = core
        .records()
        .get::<Boundary>(&[])?
        .map_or(0, |found| found.0);
    Ok(line_of(core, line)?.is_none() && line.get() <= boundary)
}

/// Every bookmark, oldest first.
pub(crate) fn bookmarks(core: &Core) -> Result<Vec<Bookmark>, Error> {
    core.records().list()
}

pub(crate) fn bookmark(core: &Core, name: &str) -> Result<Bookmark, Error> {
    core.records()
        .get(name.as_bytes())?
        .ok_or(Error::UnknownBookmark)
}

/// Removes `mark` and the branch pinning it, in one delta. The record is
/// removed only while it still names `mark`'s pin, so a bookmark removed
/// and recreated under the same name meanwhile keeps its record and its
/// own pin; `UnknownBookmark` when a racing removal took `mark` first.
pub(crate) fn remove_bookmark(core: &Core, mark: &Bookmark) -> Result<(), Error> {
    let key = mark.name.as_bytes();
    let removed = |records: &mut RecordTxn<'_, '_>| {
        let held = records.get::<Bookmark>(key)?;
        let ours = held.is_some_and(|held| held.pin == mark.pin);
        if ours {
            records.remove::<Bookmark>(key)?;
        }
        Ok::<_, Error>(ours)
    };
    let deleted = (core.rel).delete_branch(mark.pin, None, |edit| {
        removed(&mut RecordTxn::new(edit)).map(drop)
    });
    match deleted {
        Ok(_) => Ok(()),
        // The pin is gone: a racing removal took it, and this one may only
        // clear a record still naming it.
        Err(refused) if Unknown::Branch.says(&refused) => match core.records().edit(removed)? {
            true => Ok(()),
            false => Err(Error::UnknownBookmark),
        },
        Err(other) => Err(other),
    }
}
