//! The host records naming a branch: its name, the history line it is
//! and the bookmark it pins. Sessions and the history tree write them in
//! the delta that forks or deletes the branch; a close forgets every one
//! naming a speculative branch it discards, in that branch's own delta.

use worth_id::{BranchId, CommitId};
use worth_relational::{BranchBinding, RecordEdit};
use worth_value::{InlineBytes, Value};

use super::{corrupt, HostRecord, RecordTxn};
use crate::Error;

/// The branch a name names.
pub(crate) struct BranchName {
    name: String,
    pub(crate) binding: BranchBinding,
}

impl HostRecord for BranchName {
    const SPACE: &'static str = "worth.host.branch-name";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        self.name.as_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        self.binding.fields()
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let name = String::from_utf8(key.to_vec()).map_err(|_| corrupt("branch name key"))?;
        Ok(Self {
            name,
            binding: BranchBinding::decode(fields)?,
        })
    }
}

/// The reverse index is one entry per branch. No fork rewrites a directory.
pub(super) struct BranchLabel {
    pub(super) name: String,
    pub(super) branch: BranchId,
}

impl HostRecord for BranchLabel {
    const SPACE: &'static str = "worth.host.branch-label";
    const INDEXED: bool = false;
    fn key(&self) -> Vec<u8> {
        line_key(self.branch)
    }
    fn fields(&self) -> Vec<Value> {
        vec![Value::Text(self.name.clone().into())]
    }
    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let [Value::Text(name)] = fields else {
            return Err(corrupt("branch label"));
        };
        let branch = BranchId::new(u64::from_le_bytes(
            key.try_into().map_err(|_| corrupt("branch label"))?,
        ));
        Ok(Self {
            name: name.to_string(),
            branch,
        })
    }
}

impl BranchName {
    pub(crate) fn install(
        edit: &mut RecordEdit<'_>,
        name: &str,
        binding: BranchBinding,
    ) -> Result<(), Error> {
        let mut records = RecordTxn::new(edit);
        if records.get::<Self>(name.as_bytes())?.is_some() {
            return Err(Error::BranchName { exists: true });
        }
        let named = Self {
            name: name.to_owned(),
            binding,
        };
        records.put(&named)?;
        records.put(&BranchLabel {
            name: named.name,
            branch: binding.branch(),
        })
    }

    pub(crate) fn forget(
        records: &mut RecordTxn<'_, '_>,
        name: &str,
        branch: BranchId,
    ) -> Result<(), Error> {
        records.remove::<Self>(name.as_bytes())?;
        records.remove::<BranchLabel>(&line_key(branch))
    }
}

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

pub(crate) fn line_key(line: BranchId) -> Vec<u8> {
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

/// Forgets every record naming `branch`, which a close discards: its
/// name, its history line (a discarded line is not truncated, so the
/// boundary stays) and the bookmark it pins, freeing that name too.
pub(super) fn forget_discarded(edit: &mut RecordEdit<'_>, branch: BranchId) -> Result<(), Error> {
    let mut records = RecordTxn::new(edit);
    if let Some(label) = records.get::<BranchLabel>(&line_key(branch))? {
        BranchName::forget(&mut records, &label.name, branch)?;
    }
    if records.get::<HistoryLine>(&line_key(branch))?.is_some() {
        records.remove::<HistoryLine>(&line_key(branch))?;
    }
    for key in records.keys::<Bookmark>()? {
        if records
            .get::<Bookmark>(key.as_bytes())?
            .is_some_and(|mark| mark.pin == branch)
        {
            records.remove::<Bookmark>(key.as_bytes())?;
        }
    }
    Ok(())
}
