//! The history-tree registry: every line (a branch an edit after undo
//! forked) with the line it forked from, the commit it forked at, its
//! creation ordinal and whether it was truncated; and the named
//! bookmarks. All are home records, so they survive reopen and never
//! rewind with the branches they describe.

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};
use worth_value::{InlineBytes, Value};

use crate::home::Core;
use crate::schema::name_id;
use crate::Error;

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

fn key(space: &str, slot: u64) -> (EntityId, SchemaAspectId) {
    let table = TableId::new(name_id("table", space));
    (
        EntityId::new(table, slot & (u64::MAX >> 1), 0),
        SchemaAspectId::new(name_id("aspect", space)),
    )
}

const LINES: &str = "worth.host.history-line";
const BOOKMARKS: &str = "worth.host.bookmark";

fn commit_bytes(commit: CommitId) -> Value {
    Value::Bytes(InlineBytes::from_array(&commit.to_bytes()))
}

fn commit_of(value: &Value) -> Option<CommitId> {
    match value {
        Value::Bytes(bytes) => Some(CommitId::from_bytes(bytes.as_bytes().try_into().ok()?)),
        _ => None,
    }
}

/// Every registered line, oldest first.
pub(crate) fn lines(core: &Core) -> Result<Vec<HistoryLine>, Error> {
    let (index, aspect) = key(LINES, 0);
    let mut lines = Vec::new();
    for value in core.rel.memo(index, aspect)?.unwrap_or_default() {
        let Value::UInt(line) = value else { continue };
        if let Some(found) = line_of(core, BranchId::new(line))? {
            lines.push(found);
        }
    }
    Ok(lines)
}

pub(crate) fn line_of(core: &Core, line: BranchId) -> Result<Option<HistoryLine>, Error> {
    let (row, aspect) = key(LINES, line.get() + 1);
    let Some(fields) = core.rel.memo(row, aspect)? else {
        return Ok(None);
    };
    let (
        Some(Value::UInt(parent)),
        Some(forked_at),
        Some(Value::UInt(ordinal)),
        Some(Value::Bool(truncated)),
    ) = (
        fields.first(),
        fields.get(1).and_then(commit_of),
        fields.get(2),
        fields.get(3),
    )
    else {
        return Err(Error::Relational(Box::new(
            worth_relational::Error::Corrupt("history line record"),
        )));
    };
    Ok(Some(HistoryLine {
        line,
        parent: BranchId::new(*parent),
        forked_at,
        ordinal: *ordinal,
        truncated: *truncated,
    }))
}

pub(super) fn put_line(core: &Core, line: &HistoryLine, register: bool) -> Result<(), Error> {
    let (row, aspect) = key(LINES, line.line.get() + 1);
    let fields = vec![
        Value::UInt(line.parent.get()),
        commit_bytes(line.forked_at),
        Value::UInt(line.ordinal),
        Value::Bool(line.truncated),
    ];
    core.rel.memo_put(row, aspect, Some(fields))?;
    if register {
        let (index, aspect) = key(LINES, 0);
        let mut all = core.rel.memo(index, aspect)?.unwrap_or_default();
        all.push(Value::UInt(line.line.get()));
        core.rel.memo_put(index, aspect, Some(all))?;
    }
    Ok(())
}

fn bookmark_slot(name: &str) -> u64 {
    let digest = blake3::Hasher::new_derive_key("worth.host.bookmark.v1")
        .update(name.as_bytes())
        .finalize();
    u64::from_le_bytes(digest.as_bytes()[..8].try_into().expect("eight bytes"))
}

pub(crate) fn put_bookmark(
    core: &Core,
    name: &str,
    at: Option<(BranchId, CommitId)>,
) -> Result<(), Error> {
    let (row, aspect) = key(BOOKMARKS, bookmark_slot(name));
    let fields = at.map(|(line, commit)| {
        vec![
            Value::Text(name.to_owned()),
            Value::UInt(line.get()),
            commit_bytes(commit),
        ]
    });
    core.rel.memo_put(row, aspect, fields)?;
    Ok(())
}

pub(crate) fn bookmark(core: &Core, name: &str) -> Result<(BranchId, CommitId), Error> {
    let (row, aspect) = key(BOOKMARKS, bookmark_slot(name));
    match core.rel.memo(row, aspect)?.as_deref() {
        Some([Value::Text(held), Value::UInt(line), commit]) if held == name => Ok((
            BranchId::new(*line),
            commit_of(commit).ok_or(Error::UnknownBookmark)?,
        )),
        _ => Err(Error::UnknownBookmark),
    }
}
