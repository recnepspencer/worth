//! The history-tree registry: every live line (a branch the tree forked to
//! keep an undone future, or to return to a bookmark) with the line it
//! forked from and the commit both share last; the named bookmarks, each
//! pinned by a branch of its own; and one boundary below which a line that
//! is gone was truncated. A truncated line leaves no record behind, so the
//! registry holds only what retention keeps. All are host home records,
//! written in the delta that forks or deletes the branch they describe.

use worth_id::{BranchId, CommitId};
use worth_value::{InlineBytes, Value};

use crate::home::{corrupt, Core, HostRecord, RecordTxn};
use crate::Error;

/// One history line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryLine {
    pub(crate) line: BranchId,
    pub(crate) parent: BranchId,
    pub(crate) forked_at: CommitId,
}

impl HistoryLine {
    /// The branch the line's commits are on.
    pub fn line(&self) -> BranchId {
        self.line
    }

    /// The line it forked from.
    pub fn parent(&self) -> BranchId {
        self.parent
    }

    /// The commit both lines share last.
    pub fn forked_at(&self) -> CommitId {
        self.forked_at
    }
}

/// One named bookmark: the commit it names, the line it was taken on, and
/// the branch that pins the commit so returning to it never walks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bookmark {
    pub(crate) name: String,
    pub(crate) commit: CommitId,
    pub(crate) origin: BranchId,
    pub(crate) pin: BranchId,
}

impl Bookmark {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn commit(&self) -> CommitId {
        self.commit
    }

    /// The line the bookmark was taken on.
    pub fn origin(&self) -> BranchId {
        self.origin
    }
}

fn commit_of(value: &Value) -> Option<CommitId> {
    let Value::Bytes(bytes) = value else {
        return None;
    };
    Some(CommitId::from_bytes(bytes.as_bytes().try_into().ok()?))
}

fn commit_bytes(commit: CommitId) -> Value {
    Value::Bytes(InlineBytes::from_array(&commit.to_bytes()))
}

fn line_key(line: BranchId) -> Vec<u8> {
    line.get().to_le_bytes().to_vec()
}

impl HostRecord for HistoryLine {
    const SPACE: &'static str = "worth.host.history-line";
    const INDEXED: bool = true;

    fn key(&self) -> Vec<u8> {
        line_key(self.line)
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::UInt(self.parent.get()), commit_bytes(self.forked_at)]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let line = key.try_into().map_err(|_| corrupt("history line key"))?;
        let [Value::UInt(parent), forked_at] = fields else {
            return Err(corrupt("history line record"));
        };
        Ok(Self {
            line: BranchId::new(u64::from_le_bytes(line)),
            parent: BranchId::new(*parent),
            forked_at: commit_of(forked_at).ok_or(corrupt("history line record"))?,
        })
    }
}

impl HostRecord for Bookmark {
    const SPACE: &'static str = "worth.host.bookmark";
    const INDEXED: bool = true;

    fn key(&self) -> Vec<u8> {
        self.name.as_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![
            commit_bytes(self.commit),
            Value::UInt(self.origin.get()),
            Value::UInt(self.pin.get()),
        ]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let name = String::from_utf8(key.to_vec()).map_err(|_| corrupt("bookmark key"))?;
        let [commit, Value::UInt(origin), Value::UInt(pin)] = fields else {
            return Err(corrupt("bookmark record"));
        };
        Ok(Self {
            name,
            commit: commit_of(commit).ok_or(corrupt("bookmark record"))?,
            origin: BranchId::new(*origin),
            pin: BranchId::new(*pin),
        })
    }
}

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
    let records = core.records();
    let mut lines = Vec::new();
    for key in records.keys::<HistoryLine>()? {
        lines.extend(records.get::<HistoryLine>(key.as_bytes())?);
    }
    Ok(lines)
}

pub(crate) fn line_of(core: &Core, line: BranchId) -> Result<Option<HistoryLine>, Error> {
    core.records().get(&line_key(line))
}

/// Forgets `line`; `truncating` raises the truncation boundary to it.
pub(crate) fn forget_in(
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
    let records = core.records();
    let mut all = Vec::new();
    for key in records.keys::<Bookmark>()? {
        all.push(
            records
                .get::<Bookmark>(key.as_bytes())?
                .ok_or(corrupt("bookmark index"))?,
        );
    }
    Ok(all)
}

pub(crate) fn bookmark(core: &Core, name: &str) -> Result<Bookmark, Error> {
    core.records()
        .get(name.as_bytes())?
        .ok_or(Error::UnknownBookmark)
}
