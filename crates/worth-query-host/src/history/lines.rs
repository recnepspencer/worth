//! The history-tree registry: every live line (a branch the tree forked to
//! keep an undone future, or to return to a bookmark) with the line it
//! forked from and the commit both share last; the named bookmarks, each
//! pinned by a branch of its own; and one boundary below which a line that
//! is gone was truncated. A truncated line leaves no record behind, so the
//! registry holds only what retention keeps. All are host home records,
//! written in the delta that forks or deletes the branch they describe.

use worth_id::{BranchId, CommitId};
use worth_relational::RecordWrites;
use worth_value::Value;

use crate::home::{bytes, note_index, note_record, Core};
use crate::Error;

const LINES: &str = "worth.host.history-line";
const BOOKMARKS: &str = "worth.host.bookmark";
const BOUNDARY: &str = "worth.host.history-boundary";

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
    match value {
        Value::Bytes(bytes) => Some(CommitId::from_bytes(bytes.as_bytes().try_into().ok()?)),
        _ => None,
    }
}

fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

fn line_key(line: BranchId) -> Vec<u8> {
    line.get().to_le_bytes().to_vec()
}

/// Every live line, oldest first.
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
    let Some(fields) = core.record(LINES, &line_key(line))? else {
        return Ok(None);
    };
    let [Value::UInt(parent), forked_at] = fields.as_slice() else {
        return Err(corrupt("history line record"));
    };
    Ok(Some(HistoryLine {
        line,
        parent: BranchId::new(*parent),
        forked_at: commit_of(forked_at).ok_or(corrupt("history line record"))?,
    }))
}

/// The writes that register `line` beside the live lines `keys`.
pub(crate) fn note_line(note: &mut RecordWrites, line: &HistoryLine, keys: &[Vec<u8>]) {
    let fields = vec![
        Value::UInt(line.parent.get()),
        bytes(&line.forked_at.to_bytes()),
    ];
    note_record(note, LINES, &line_key(line.line), Some(fields));
    let mut keys = keys.to_vec();
    if !keys.contains(&line_key(line.line)) {
        keys.push(line_key(line.line));
    }
    note_index(note, LINES, &keys);
}

/// The keys of every live line.
pub(crate) fn line_keys(core: &Core) -> Result<Vec<Vec<u8>>, Error> {
    core.record_keys(LINES)
}

/// The writes that forget `line`, leaving the rest of `keys` live.
pub(crate) fn note_forget(note: &mut RecordWrites, line: BranchId, keys: &[Vec<u8>]) {
    note_record(note, LINES, &line_key(line), None);
    let live: Vec<Vec<u8>> = (keys.iter())
        .filter(|key| **key != line_key(line))
        .cloned()
        .collect();
    note_index(note, LINES, &live);
}

/// The writes that forget truncated `line`, leaving the rest of `keys`
/// live, and raise the truncation boundary to it.
pub(crate) fn note_truncation(
    core: &Core,
    note: &mut RecordWrites,
    line: BranchId,
    keys: &[Vec<u8>],
) -> Result<(), Error> {
    note_forget(note, line, keys);
    let boundary = boundary(core)?.max(line.get());
    note_record(note, BOUNDARY, b"", Some(vec![Value::UInt(boundary)]));
    Ok(())
}

fn boundary(core: &Core) -> Result<u64, Error> {
    Ok(match core.record(BOUNDARY, b"")?.as_deref() {
        Some([Value::UInt(boundary)]) => *boundary,
        _ => 0,
    })
}

/// Whether `line`, which no longer exists, lies below the truncation
/// boundary.
pub(crate) fn truncated(core: &Core, line: BranchId) -> Result<bool, Error> {
    Ok(line_of(core, line)?.is_none() && line.get() <= boundary(core)?)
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

/// The writes that set bookmark `name` (or with `None` remove it) beside
/// the bookmarks `keys`.
pub(crate) fn note_bookmark(
    note: &mut RecordWrites,
    name: &str,
    mark: Option<&Bookmark>,
    keys: &[Vec<u8>],
) {
    let fields = mark.map(|mark| {
        vec![
            bytes(&mark.commit.to_bytes()),
            Value::UInt(mark.origin.get()),
            Value::UInt(mark.pin.get()),
        ]
    });
    let mut keys = keys.to_vec();
    keys.retain(|key| key != name.as_bytes());
    if mark.is_some() {
        keys.push(name.as_bytes().to_vec());
    }
    note_record(note, BOOKMARKS, name.as_bytes(), fields);
    note_index(note, BOOKMARKS, &keys);
}

/// The keys of every bookmark.
pub(crate) fn bookmark_keys(core: &Core) -> Result<Vec<Vec<u8>>, Error> {
    core.record_keys(BOOKMARKS)
}
