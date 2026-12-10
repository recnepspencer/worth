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
use crate::home::{corrupt, put_in, Core, HostRecord};
use crate::Error;

/// The journal entry of one commit, keyed by its branch and branch clock.
struct Entry {
    at: (BranchId, u64),
    kind: TransactionKind,
    actor: EntityId,
    time: Timestamp,
    summary: String,
    parent: CommitId,
}

impl HostRecord for Entry {
    const SPACE: &'static str = "worth.host.commit";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        key(self.at.0, self.at.1).to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        let kind = KINDS
            .iter()
            .position(|known| *known == self.kind)
            .unwrap_or(0);
        vec![
            Value::UInt(worth_id::usize_to_u64(kind)),
            Value::Entity(self.actor),
            Value::Timestamp(self.time),
            Value::Text(self.summary.clone()),
            Value::Bytes(InlineBytes::from_array(&self.parent.to_bytes())),
        ]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let refuse = || corrupt("host commit journal record");
        let (
            Some((branch, clock)),
            [Value::UInt(kind), Value::Entity(actor), Value::Timestamp(time), Value::Text(summary), Value::Bytes(parent)],
        ) = (key.split_first_chunk::<8>(), fields)
        else {
            return Err(refuse());
        };
        Ok(Self {
            at: (
                BranchId::new(u64::from_le_bytes(*branch)),
                u64::from_le_bytes(clock.try_into().map_err(|_| refuse())?),
            ),
            kind: usize::try_from(*kind)
                .ok()
                .and_then(|kind| KINDS.get(kind))
                .copied()
                .unwrap_or(TransactionKind::Batch),
            actor: *actor,
            time: *time,
            summary: summary.clone(),
            parent: CommitId::from_bytes(parent.as_bytes().try_into().map_err(|_| refuse())?),
        })
    }
}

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
    let entry = Entry {
        at: (branch, tx.commit_clock()),
        kind,
        actor,
        time: core.now()?,
        summary: summary.unwrap_or_default().to_owned(),
        parent: tx.base_head(),
    };
    put_in(tx, &entry)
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
    let view = match core.fenced_read(branch, principal, Some(commit)) {
        Ok(fenced) => fenced.view,
        Err(Error::Relational(refused))
            if matches!(*refused, worth_relational::Error::UnknownCommit(_)) =>
        {
            return Ok(None)
        }
        Err(other) => return Err(other),
    };
    // A record describes the whole commit, hidden rows' included: reading
    // it is a branch-wide read granted on the branch, beyond entering it.
    if !(view.allows_on_branch(Ability::Enter)? && view.allows_on_branch(Ability::Read)?) {
        return Ok(None);
    }
    let facts = view.commit_facts();
    let Some(entry) = core
        .records()
        .get::<Entry>(&key(facts.branch, facts.clock))?
    else {
        return Ok(None);
    };
    // An entry written for a commit that was replayed onto a moved head
    // names another parent: it is not this commit's.
    if facts.parents.first() != Some(&entry.parent) {
        return Ok(None);
    }
    let actor = match view.allows_on_branch(Ability::ReadSensitive)? {
        true => DisclosedField::Value(Value::Entity(entry.actor)),
        false => DisclosedField::Withheld,
    };
    Ok(Some(CommitRecord {
        commit,
        kind: entry.kind,
        parents: facts.parents,
        at: entry.time,
        actor,
        summary: DisclosedField::Value(Value::Text(entry.summary)),
    }))
}
