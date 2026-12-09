//! The history-tree registry: every line (a branch the tree forked to keep
//! an undone future, or to return to a bookmark) with the line it forked
//! from, the commit both share last, its creation ordinal and whether it
//! was truncated; and the named bookmarks, each pinned by a branch of its
//! own. All are host home records: authoritative, never rewound with the
//! branches they describe and never evicted.

use worth_id::{BranchId, CommitId};
use worth_value::Value;

use crate::home::{bytes, Core};
use crate::Error;

const LINES: &str = "worth.host.history-line";
const BOOKMARKS: &str = "worth.host.bookmark";

/// One history line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryLine {
    pub(crate) line: BranchId,
    pub(crate) parent: BranchId,
    pub(crate) forked_at: CommitId,
    pub(crate) ordinal: u64,
    pub(crate) truncated: bool,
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

    /// Whether the line was dropped past the home's retention.
    pub fn truncated(&self) -> bool {
        self.truncated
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
    match value {
        Value::Bytes(bytes) => Some(CommitId::from_bytes(bytes.as_bytes().try_into().ok()?)),
        _ => None,
    }
}

fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// Every registered line, oldest first.
pub(crate) fn lines(core: &Core) -> Result<Vec<HistoryLine>, Error> {
    let mut lines = Vec::new();
    for key in core.record_keys(LINES)? {
        let id = u64::from_le_bytes(key.try_into().map_err(|_| corrupt("history line key"))?);
        if let Some(found) = line_of(core, BranchId::new(id))? {
            lines.push(found);
        }
    }
    Ok(lines)
}

pub(crate) fn line_of(core: &Core, line: BranchId) -> Result<Option<HistoryLine>, Error> {
    let Some(fields) = core.record(LINES, &line.get().to_le_bytes())? else {
        return Ok(None);
    };
    let [Value::UInt(parent), forked_at, Value::UInt(ordinal), Value::Bool(truncated)] =
        fields.as_slice()
    else {
        return Err(corrupt("history line record"));
    };
    Ok(Some(HistoryLine {
        line,
        parent: BranchId::new(*parent),
        forked_at: commit_of(forked_at).ok_or(corrupt("history line record"))?,
        ordinal: *ordinal,
        truncated: *truncated,
    }))
}

pub(crate) fn put_line(core: &Core, line: &HistoryLine) -> Result<(), Error> {
    let fields = vec![
        Value::UInt(line.parent.get()),
        bytes(&line.forked_at.to_bytes()),
        Value::UInt(line.ordinal),
        Value::Bool(line.truncated),
    ];
    let key = line.line.get().to_le_bytes();
    core.put_records(LINES, &[(&key, Some(fields))], true)
}

/// Every bookmark, oldest first.
pub(crate) fn bookmarks(core: &Core) -> Result<Vec<Bookmark>, Error> {
    let mut all = Vec::new();
    for key in core.record_keys(BOOKMARKS)? {
        let name = String::from_utf8(key).map_err(|_| corrupt("bookmark key"))?;
        all.push(bookmark(core, &name)?);
    }
    Ok(all)
}

pub(crate) fn bookmark(core: &Core, name: &str) -> Result<Bookmark, Error> {
    let Some(fields) = core.record(BOOKMARKS, name.as_bytes())? else {
        return Err(Error::UnknownBookmark);
    };
    match fields.as_slice() {
        [commit, Value::UInt(origin), Value::UInt(pin)] => Ok(Bookmark {
            name: name.to_owned(),
            commit: commit_of(commit).ok_or(corrupt("bookmark record"))?,
            origin: BranchId::new(*origin),
            pin: BranchId::new(*pin),
        }),
        _ => Err(corrupt("bookmark record")),
    }
}

pub(crate) fn put_bookmark(core: &Core, name: &str, mark: Option<&Bookmark>) -> Result<(), Error> {
    let fields = mark.map(|mark| {
        vec![
            bytes(&mark.commit.to_bytes()),
            Value::UInt(mark.origin.get()),
            Value::UInt(mark.pin.get()),
        ]
    });
    core.put_records(BOOKMARKS, &[(name.as_bytes(), fields)], true)
}
