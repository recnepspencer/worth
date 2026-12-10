//! The commit journal: who made each commit the front door landed, when,
//! of what kind and with what summary — for batches, keyed runs, program
//! transitions, merges, cherry-picks, reverts and gesture adoptions alike.
//! Each entry is a host home record written inside the commit's own
//! transaction, keyed by the branch it is made on and the branch clock it
//! takes, so it lands and syncs with the commit (never a sync of its own),
//! needs no principal's write grant, wakes no subscriber and never
//! rewinds. A commit's parents and kind come from the spine itself. An
//! entry is disclosed only to a reader of the branch (S8). A memory-only
//! branch (a gesture or a scratch line) journals nothing, so it never
//! syncs; its adoption is journaled on the parent.

use worth_authz::{Ability, DisclosedField};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DurabilityPolicy, Receipt, Tx};
use worth_value::{InlineBytes, Timestamp, Value};

use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::home::{put_record_in, Core};
use crate::Error;

const SPACE: &str = "worth.host.commit";

/// One commit the front door landed, as its reader may observe it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitRecord {
    commit: CommitId,
    kind: TransactionKind,
    parents: Vec<CommitId>,
    at: Timestamp,
    actor: DisclosedField,
    summary: DisclosedField,
}

impl CommitRecord {
    pub fn commit(&self) -> CommitId {
        self.commit
    }

    pub fn kind(&self) -> TransactionKind {
        self.kind
    }

    /// The commit's parents: the branch head it was made on first, a
    /// merged source second.
    pub fn parents(&self) -> &[CommitId] {
        &self.parents
    }

    pub fn timestamp(&self) -> Timestamp {
        self.at
    }

    /// The committing principal, withheld from a reader without
    /// `ReadSensitive` on the branch.
    pub fn actor(&self) -> &DisclosedField {
        &self.actor
    }

    pub fn summary(&self) -> &DisclosedField {
        &self.summary
    }
}

const KINDS: [TransactionKind; 9] = [
    TransactionKind::Batch,
    TransactionKind::Undo,
    TransactionKind::Redo,
    TransactionKind::Checkout,
    TransactionKind::Merge,
    TransactionKind::CherryPick,
    TransactionKind::Revert,
    TransactionKind::GestureAdopt,
    TransactionKind::ProgramTransition,
];

fn key(branch: BranchId, clock: u64) -> [u8; 16] {
    let mut key = [0; 16];
    key[..8].copy_from_slice(&branch.get().to_le_bytes());
    key[8..].copy_from_slice(&clock.to_le_bytes());
    key
}

/// Writes the journal entry of the commit `tx` makes, as `actor` with
/// `summary`, into `tx` itself. A memory-only branch journals nothing.
pub(crate) fn note(
    core: &Core,
    tx: &mut Tx,
    (kind, actor): (TransactionKind, EntityId),
    summary: Option<&str>,
) -> Result<(), Error> {
    let branch = tx.branch();
    if core.rel.branch(branch)?.durability() == DurabilityPolicy::MemoryOnly {
        return Ok(());
    }
    let fields = vec![
        Value::UInt(worth_id::usize_to_u64(
            KINDS.iter().position(|known| *known == kind).unwrap_or(0),
        )),
        Value::Entity(actor),
        Value::Timestamp(core.now()?),
        Value::Text(summary.unwrap_or_default().to_owned()),
        Value::Bytes(InlineBytes::from_array(&tx.base_head().to_bytes())),
    ];
    put_record_in(tx, SPACE, &key(branch, tx.commit_clock()), fields)
}

/// Announces a published movement of `branch` on the transaction feed.
pub(crate) fn announce(
    core: &Core,
    (kind, actor): (TransactionKind, EntityId),
    branch: BranchId,
    receipt: &Receipt,
) -> Result<(), Error> {
    let event = TransactionEvent {
        kind,
        branch,
        commit: receipt.commit(),
        actor: Some(actor),
        lsn: receipt.lsn(),
    };
    core.transactions.lock()?.publish(event);
    Ok(())
}

/// The journal entry of `commit` as `principal` may observe it on
/// `branch`: `None` when the commit is not in the branch's history, the
/// reader may not read the branch, or the front door did not land it.
pub(crate) fn read(
    core: &Core,
    branch: BranchId,
    principal: EntityId,
    commit: CommitId,
) -> Result<Option<CommitRecord>, Error> {
    let view = match core.rel.view_at(branch, principal, commit) {
        Ok(view) => view,
        Err(worth_relational::Error::UnknownCommit(_)) => return Ok(None),
        Err(other) => return Err(other.into()),
    };
    if !view.allows_on_branch(Ability::Read)? {
        return Ok(None);
    }
    let facts = view.commit_facts();
    let Some(fields) = core.record(SPACE, &key(facts.branch, facts.clock))? else {
        return Ok(None);
    };
    let [Value::UInt(kind), Value::Entity(actor), Value::Timestamp(at), Value::Text(summary), Value::Bytes(parent)] =
        fields.as_slice()
    else {
        return Err(worth_relational::Error::Corrupt("host commit journal record").into());
    };
    // An entry written for a commit that was replayed onto a moved head
    // names another parent: it is not this commit's.
    let first = facts.parents.first().map(|first| first.to_bytes());
    if first.as_ref().map(<[u8; 32]>::as_slice) != Some(parent.as_bytes()) {
        return Ok(None);
    }
    let actor = match view.allows_on_branch(Ability::ReadSensitive)? {
        true => DisclosedField::Value(Value::Entity(*actor)),
        false => DisclosedField::Withheld,
    };
    Ok(Some(CommitRecord {
        commit,
        kind: usize::try_from(*kind)
            .ok()
            .and_then(|kind| KINDS.get(kind))
            .copied()
            .unwrap_or(TransactionKind::Batch),
        parents: facts.parents,
        at: *at,
        actor,
        summary: DisclosedField::Value(Value::Text(summary.clone())),
    }))
}
