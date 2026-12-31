//! Closed edits of the branch and compute registries. Keyed host records
//! live in the ordered `KeyedRecords` cluster and enumerate directly by
//! prefix scan — no quadratic `\0index` row is kept.
use super::{home_records::HomeRecord, HomeRecords};
use crate::Error;
use std::collections::BTreeMap;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    cell, keyed_fields, keyed_record_key, keyed_record_prefix_range, keyed_row, keyed_row_parts,
    DbRoot, LoggedWrite, RowSpace, Tx,
};
use worth_value::{RawBytes, Value};

/// One history line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryLine {
    line: BranchId,
    parent: BranchId,
    forked_at: CommitId,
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

impl HomeRecord for HistoryLine {
    const SPACE: &'static str = "worth.host.history-line";

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let id: [u8; 8] = key.try_into().map_err(|_| Error::Corrupt("line key"))?;
        line(BranchId::new(u64::from_le_bytes(id)), fields)
    }
}

/// One named bookmark: the commit it names, the line it was taken on, and
/// the branch that pins the commit so returning to it never walks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bookmark {
    name: String,
    commit: CommitId,
    origin: BranchId,
    pin: BranchId,
}
impl Bookmark {
    pub fn pin(&self) -> BranchId {
        self.pin
    }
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

impl HomeRecord for Bookmark {
    const SPACE: &'static str = "worth.host.bookmark";

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let name = std::str::from_utf8(key).map_err(|_| Error::Corrupt("bookmark key"))?;
        bookmark(name, fields)
    }
}

pub(super) const NAME: &str = "worth.host.branch-name";
pub(super) const LABEL: &str = "worth.host.branch-label";
pub(super) const LINE: &str = "worth.host.history-line";
const BOUNDARY: &str = "worth.host.history-boundary";
pub(super) const BOOKMARK: &str = "worth.host.bookmark";
impl HomeRecords {
    /// `branch`'s name as `tx` leaves it, the read joining its read set.
    pub fn name_in(tx: &mut Tx, branch: BranchId) -> Result<Option<String>, Error> {
        let key = branch.get().to_le_bytes();
        let row = tx.keyed_record(LABEL, &key, None)?;
        Ok(row.as_deref().map(label).transpose()?.map(str::to_owned))
    }

    /// Canonical address of a host record id (used by callers verifying
    /// reserved host record isolation).
    pub fn record_id(space: &str, key: &[u8]) -> EntityId {
        worth_relational::record_id(space, key)
    }

    fn fields(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let address = keyed_record_key(space, key);
        let row = self
            .root
            .home_rows
            .get(&address)?
            .map(|row| row.cell().fields().map(<[Value]>::to_vec))
            .transpose()?;
        keyed_fields(row, key)
    }

    pub fn named_branch(&self, name: &str) -> Result<Option<BranchId>, Error> {
        self.fields(NAME, name.as_bytes())?
            .map(|v| branch(&v))
            .transpose()
    }

    /// The named branches `viewer` may enter and the earliest instant its
    /// own or their access can change, all read from the viewer's root. A
    /// concurrent publication can neither tear nor refuse the answer.
    pub fn inspection_catalog(
        viewer: &worth_relational::ReadView,
    ) -> Result<(Vec<(String, BranchId)>, Option<worth_value::Timestamp>), Error> {
        let mut until = viewer.access_boundary()?;
        let mut catalog = Vec::new();
        for (name, branch) in
            branch_names(viewer.branches(), |key| viewer.keyed_record(LABEL, key))?
        {
            let named = viewer.answer_on(branch)?;
            if named.allows_on_branch(worth_authz::Ability::Enter)? {
                until = until.into_iter().chain(named.access_boundary()?).min();
                catalog.push((name, branch));
            }
        }
        catalog.sort();
        Ok((catalog, until))
    }

    pub fn branch_names(&self) -> Result<Vec<(String, BranchId)>, Error> {
        branch_names(self.branches(), |key| self.fields(LABEL, key))
    }

    pub fn history_lines(&self) -> Result<Vec<HistoryLine>, Error> {
        let mut lines: Vec<_> = self
            .scan_prefix::<HistoryLine>(b"", None, usize::MAX)?
            .items
            .into_iter()
            .map(|(_, line)| line)
            .collect();
        lines.sort_by_key(HistoryLine::line);
        Ok(lines)
    }
    pub fn truncated(&self, id: BranchId) -> Result<bool, Error> {
        Ok(id.get() <= boundary(self.fields(BOUNDARY, &[])?)?
            && self.fields(LINE, &id.get().to_le_bytes())?.is_none())
    }
    pub fn bookmark(&self, name: &str) -> Result<Option<Bookmark>, Error> {
        self.fields(BOOKMARK, name.as_bytes())?
            .map(|row| bookmark(name, &row))
            .transpose()
    }
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>, Error> {
        let mut marks: Vec<_> = self
            .scan_prefix::<Bookmark>(b"", None, usize::MAX)?
            .items
            .into_iter()
            .map(|(_, mark)| mark)
            .collect();
        marks.sort_by(|a, b| a.name().cmp(b.name()));
        Ok(marks)
    }
    /// The branch whose rights cover `mark`: the line it was taken on, or
    /// its pin once that line is gone.
    pub fn governs(&self, mark: &Bookmark) -> BranchId {
        governing(&self.root, mark.pin, Some(mark.origin))
    }
}

/// The branch whose rights cover `branch`, part of the history of the line it `continues`: that
/// line, or `branch` once the line is gone, since it keeps the grants it inherited from it.
pub(super) fn governing(root: &DbRoot, branch: BranchId, continues: Option<BranchId>) -> BranchId {
    continues
        .filter(|line| root.branches.contains_key(line))
        .unwrap_or(branch)
}

pub(super) fn branch(row: &[Value]) -> Result<BranchId, Error> {
    let [Value::UInt(id)] = row else {
        return Err(Error::Corrupt("branch name"));
    };
    Ok(BranchId::new(*id))
}

/// Joins `ids` to their labels, both read from one root.
fn branch_names(
    ids: impl Iterator<Item = BranchId>,
    get: impl Fn(&[u8]) -> Result<Option<Vec<Value>>, Error>,
) -> Result<Vec<(String, BranchId)>, Error> {
    let mut names = Vec::new();
    for id in ids {
        let key = id.get().to_le_bytes();
        if let Some(row) = get(&key)? {
            names.push((label(&row)?.to_owned(), id));
        }
    }
    Ok(names)
}

pub(super) fn label(row: &[Value]) -> Result<&str, Error> {
    let [Value::Text(name)] = row else {
        return Err(Error::Corrupt("branch label"));
    };
    Ok(name)
}

fn boundary(row: Option<Vec<Value>>) -> Result<u64, Error> {
    match row.as_deref() {
        None => Ok(0),
        Some([Value::UInt(limit)]) => Ok(*limit),
        Some(_) => Err(Error::Corrupt("history boundary")),
    }
}

fn commit(value: &Value) -> Result<CommitId, Error> {
    if let Value::Bytes(bytes) = value
        && let Ok(id) = bytes.as_bytes().try_into()
    {
        return Ok(CommitId::from_bytes(id));
    }
    Err(Error::Corrupt("history commit"))
}

pub(super) fn at(id: CommitId) -> Value {
    Value::Bytes(RawBytes::from_array(&id.to_bytes()))
}

fn line(line: BranchId, row: &[Value]) -> Result<HistoryLine, Error> {
    let [Value::UInt(parent), id] = row else {
        return Err(Error::Corrupt("history line"));
    };
    Ok(HistoryLine {
        line,
        parent: BranchId::new(*parent),
        forked_at: commit(id)?,
    })
}

fn bookmark(name: &str, row: &[Value]) -> Result<Bookmark, Error> {
    let [id, Value::UInt(origin), Value::UInt(pin)] = row else {
        return Err(Error::Corrupt("bookmark"));
    };
    Ok(Bookmark {
        name: name.to_owned(),
        commit: commit(id)?,
        origin: BranchId::new(*origin),
        pin: BranchId::new(*pin),
    })
}

pub(super) struct Records<'a> {
    pub(super) root: &'a DbRoot,
    rows: &'a RowSpace,
    writes: Vec<LoggedWrite>,
}

impl<'a> Records<'a> {
    pub(super) fn new(root: &'a DbRoot) -> Self {
        Self {
            root,
            rows: &root.home_rows,
            writes: Vec::new(),
        }
    }

    /// Labels are immutable from fork through deletion. A gesture has
    /// no label of its own. Resolve its parent on the opening root.
    pub(super) fn birth_branch(&self, branch: BranchId) -> Result<[u8; 32], Error> {
        let mut parent = branch;
        while let Some(outer) = self.root.reference(parent)?.gesture_of {
            // A gesture always opens after its parent. Reject a corrupt
            // cycle before following it back through the registry.
            if outer >= parent {
                return Err(Error::Corrupt("gesture ancestry"));
            }
            parent = outer;
        }
        if parent == worth_relational::MAIN {
            return Ok([0; 32]);
        }
        let row = self.get(LABEL, &parent.get().to_le_bytes())?;
        let Some(row) = row else {
            // Internal unnamed forks have no stable individual name.
            return Ok(worth_id::derive(worth_id::Domain::Name, &[b"unnamed"]));
        };
        Ok(worth_id::derive(
            worth_id::Domain::Name,
            &[LABEL.as_bytes(), label(&row)?.as_bytes()],
        ))
    }

    pub(super) fn get(&self, space: &str, key: &[u8]) -> Result<Option<Vec<Value>>, Error> {
        let address = keyed_record_key(space, key);
        let row = match self.writes.iter().rev().find(|write| write.key == address) {
            Some(write) => write.after.clone(),
            None => self.rows.get(&address)?.map(|row| row.cell().clone()),
        };
        keyed_fields(
            row.map(|cell| cell.fields().map(<[Value]>::to_vec))
                .transpose()?,
            key,
        )
    }

    /// Enumerates all live entries in `space`, merging uncommitted writes.
    pub(super) fn scan_space(&self, space: &str) -> Result<Vec<(Vec<u8>, Vec<Value>)>, Error> {
        let range = keyed_record_prefix_range(space, b"");
        let mut live = BTreeMap::new();
        let mut failed = None;
        self.rows.scan(&range, |key, atom| {
            if failed.is_none() {
                match atom.cell().fields() {
                    Ok(fields) => drop(live.insert(*key, fields.to_vec())),
                    Err(err) => failed = Some(err),
                }
            }
        })?;
        if let Some(err) = failed {
            return Err(err);
        }
        for write in self.writes.iter().filter(|w| range.contains(&w.key)) {
            match &write.after {
                Some(after) => drop(live.insert(write.key, after.fields()?.to_vec())),
                None => drop(live.remove(&write.key)),
            }
        }
        live.into_values()
            .filter_map(|raw| match keyed_row_parts(Some(raw)) {
                Ok(Some((k, _, f))) => Some(Ok((k.as_bytes().to_vec(), f))),
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    pub(super) fn lines(&self) -> Result<Vec<HistoryLine>, Error> {
        let mut out: Vec<_> = self
            .scan_space(LINE)?
            .into_iter()
            .map(|(k, f)| HistoryLine::decode(&k, &f))
            .collect::<Result<_, _>>()?;
        out.sort_by_key(HistoryLine::line);
        Ok(out)
    }
    pub(super) fn write(
        &mut self,
        space: &str,
        key: &[u8],
        value: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        let after = value
            .map(|row| keyed_row(key, None, row).map(cell))
            .transpose()?;
        self.writes
            .push(LoggedWrite::authored(keyed_record_key(space, key), after));
        Ok(())
    }
    pub(super) fn settled(self, beside: Vec<LoggedWrite>) -> Result<Vec<LoggedWrite>, Error> {
        let mut last = BTreeMap::new();
        for write in beside.into_iter().chain(self.writes) {
            last.insert(write.key, write);
        }
        let mut kept = Vec::with_capacity(last.len());
        for (key, write) in last {
            if write.after.is_some() || self.rows.get(&key)?.is_some() {
                kept.push(write);
            }
        }
        Ok(kept)
    }
    pub(super) fn forget_line(&mut self, id: BranchId, truncating: bool) -> Result<(), Error> {
        let key = id.get().to_le_bytes();
        if self.get(LINE, &key)?.is_none() {
            return Ok(());
        }
        self.write(LINE, &key, None)?;
        if truncating {
            let limit = boundary(self.get(BOUNDARY, &[])?)?.max(id.get());
            self.write(BOUNDARY, &[], Some(vec![Value::UInt(limit)]))?;
        }
        Ok(())
    }
    pub(super) fn bookmark(&self, name: &str) -> Result<Option<Bookmark>, Error> {
        self.get(BOOKMARK, name.as_bytes())?
            .map(|row| bookmark(name, &row))
            .transpose()
    }
    pub(super) fn unpin(&mut self, name: &str, pin: BranchId) -> Result<bool, Error> {
        let matched = self.bookmark(name)?.is_some_and(|held| held.pin == pin);
        if matched {
            self.write(BOOKMARK, name.as_bytes(), None)?;
        }
        Ok(matched)
    }
}
