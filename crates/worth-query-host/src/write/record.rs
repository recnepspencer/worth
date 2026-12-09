//! The host's commit record. Every batch the front door commits writes its
//! branch's record row in the same transaction: who committed, when, with
//! what summary, onto which head, and the branch's record sequence. The
//! record is an ordinary branch row, so it is versioned, undone, merged
//! and disclosed (S8) exactly like the rows it describes; its actor field
//! is sensitive.

use worth_authz::DisclosedField;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{ReadView, Select, Tx};
use worth_value::{InlineBytes, Timestamp, Value};

use crate::home::Core;
use crate::schema::HistoryLayout as H;
use crate::Error;

/// The record row of `branch`.
fn history_entity(core: &Core, branch: BranchId) -> EntityId {
    EntityId::new(
        core.lowered.history.table,
        branch.get() & (u64::MAX >> 1),
        0,
    )
}

/// Writes `branch`'s record for the commit `tx` will make on `parent`.
pub(crate) fn write_record(
    core: &Core,
    tx: &mut Tx,
    actor: EntityId,
    parent: CommitId,
    summary: Option<&str>,
) -> Result<(), Error> {
    let history = core.lowered.history;
    let entity = history_entity(core, tx.branch());
    let seq = match tx.exists(entity)? {
        true => match tx
            .get(entity, history.aspect)?
            .as_deref()
            .and_then(|row| row.get(H::SEQ).cloned())
        {
            Some(Value::UInt(seq)) => seq + 1,
            _ => 1,
        },
        false => {
            tx.insert(entity, 0, core.config.history_scope)?;
            1
        }
    };
    let fields = vec![
        Value::Entity(actor),
        Value::Timestamp(core.now()?),
        Value::Text(summary.unwrap_or_default().to_owned()),
        Value::Bytes(InlineBytes::from_array(&parent.to_bytes())),
        Value::UInt(seq),
    ];
    tx.put(entity, history.aspect, fields)?;
    Ok(())
}

/// One commit as its reader may observe its record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord {
    pub(crate) commit: CommitId,
    pub(crate) parent: CommitId,
    pub(crate) at: Timestamp,
    pub(crate) actor: DisclosedField,
    pub(crate) summary: DisclosedField,
}

impl CommitRecord {
    pub fn commit(&self) -> CommitId {
        self.commit
    }

    /// The branch head the commit was made on.
    pub fn parent(&self) -> CommitId {
        self.parent
    }

    pub fn timestamp(&self) -> Timestamp {
        self.at
    }

    /// The committing principal, withheld from readers without the
    /// right to see sensitive fields of the record scope.
    pub fn actor(&self) -> &DisclosedField {
        &self.actor
    }

    pub fn summary(&self) -> &DisclosedField {
        &self.summary
    }
}

/// The record of `commit` in `view` (pinned at `commit`): the record row
/// whose newest change is `commit`. `None` when no front-door batch made
/// it (a merge, undo or adoption) or the reader may not see its record.
pub(crate) fn read_record(
    core: &Core,
    view: &ReadView,
    commit: CommitId,
) -> Result<Option<CommitRecord>, Error> {
    let aspect = core.lowered.history.aspect;
    let page = view.select(&Select::new(aspect).page(usize::MAX - 1, None))?;
    for row in page.rows() {
        let entity = row.row().entity();
        if view.why_changed(entity, aspect, 1)? != [commit] {
            continue;
        }
        let field = |index| {
            row.field(index)
                .cloned()
                .unwrap_or(DisclosedField::Withheld)
        };
        let (
            Some(DisclosedField::Value(Value::Timestamp(at))),
            Some(DisclosedField::Value(Value::Bytes(parent))),
        ) = (row.field(H::AT), row.field(H::PARENT))
        else {
            return Ok(None);
        };
        let parent: [u8; 32] = parent
            .as_bytes()
            .try_into()
            .map_err(|_| Error::UnknownCommit(commit))?;
        return Ok(Some(CommitRecord {
            commit,
            parent: CommitId::from_bytes(parent),
            at: *at,
            actor: field(H::ACTOR),
            summary: field(H::SUMMARY),
        }));
    }
    Ok(None)
}
