//! The last stages of sealing, as a typestate: only [`authorize`] mints an
//! [`AuthorizedDraft`], only an authorized draft settles into a
//! [`CheckedDraft`] once its last write passed the referential-integrity
//! gate, and only a checked draft answers the effective changes a commit
//! records — an action's, a merge's and a replay's alike. No-op
//! suppression — dropping a write of a row's own value — happens after
//! every attempted write was judged, so it can never hide a refused write
//! as a silent success that would confirm a guessed value.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Ability, Audience, BranchAuthorization, RowRef, ScopeWriteProbe, WriteRequest};
use worth_exec::Work;
use worth_id::{EntityId, ScopeKey};
use worth_store::BlobStore;

use super::settle::{settle_derived, Settlement};
use super::tx::Tx;
use crate::constraints::{check_referential_integrity, Facts};
use crate::naming::{NameHolder, Record};
use crate::rows::{
    directory_key, Cell, Committed, DirectoryRow, Draft, Edge, LoggedWrite, RowChange, RowKey,
    SystemCluster,
};
use crate::Error;

/// Decide on tracked, committed facts even when an operation already
/// borrows the branch draft (a naming batch may discover a duplicate).
pub(crate) fn committed_facts<R>(
    home_draft: &mut Draft,
    rows: &mut Draft,
    decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
) -> Result<R, Error> {
    let (home_rows, branch_rows) = (
        Committed(RefCell::new(home_draft)),
        Committed(RefCell::new(rows)),
    );
    let facts = Facts::new(&home_rows, &branch_rows);
    let decided = decide(&facts);
    let loaded = facts.settle();
    loaded.map(|()| decided)
}

/// A row a write decision may judge by its identity: an entity placed on
/// the head the transaction began on, its placement read through the
/// tracked draft, or a row the sealing commit itself writes. A write
/// before seal to a row with no committed identity — the action's own
/// birth, or an id its writer chose — is judged by its scope alone
/// ([`admit_scope_write`]), so no decision reads facts of an identity the
/// writer guessed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct CommittedRowRef(RowRef);

impl CommittedRowRef {
    /// `entity` where the opening head places it; `None` when it is unborn
    /// there.
    pub(super) fn committed(rows: &mut Draft, entity: EntityId) -> Result<Option<Self>, Error> {
        let Some(cell) = rows.get_committed(&directory_key(entity))? else {
            return Ok(None);
        };
        let at = DirectoryRow::decode(&cell)?;
        Ok(Some(Self(RowRef::new(entity, at.scope))))
    }

    /// The same committed entity placed in `scope`, as a move leaves or
    /// enters it.
    pub(super) fn in_scope(self, scope: ScopeKey) -> Self {
        Self(RowRef::new(self.0.entity(), scope))
    }
}

/// A row only the target of a landing held, and the cell it must still hold
/// for the landing to have changed nothing but its clock.
pub(super) type Restamp = (RowKey, Option<Cell>);

/// A draft whose every attempted entity write the actor was admitted for.
pub(super) struct AuthorizedDraft<'t> {
    tx: &'t mut Tx,
}

/// The branch and home writes a commit records, minted only after the
/// draft's final write passed the referential-integrity gate.
pub(super) struct CheckedDraft {
    writes: Vec<LoggedWrite>,
    home: Vec<LoggedWrite>,
}

impl CheckedDraft {
    /// Checks `tx`'s final branch changes for referential integrity and
    /// answers them with its home changes. The gate reads through the
    /// tracked draft, so the fence re-proves what it relied on.
    fn check(tx: &mut Tx, restamped: &[Restamp]) -> Result<Self, Error> {
        tx.consume_blobs()?;
        let changes = tx.rows.changes()?;
        let governed = tx.schema.program_name().map(|_| &tx.base.home_rows);
        check_referential_integrity(&mut tx.rows, &changes, governed)?;
        Ok(Self {
            writes: logged(&changes, restamped),
            home: logged(&tx.home.changes()?, &[]),
        })
    }

    /// The branch writes and the home writes the commit records.
    pub(super) fn into_writes(self) -> (Vec<LoggedWrite>, Vec<LoggedWrite>) {
        let Self { writes, home } = self;
        (writes, home)
    }
}

impl AuthorizedDraft<'_> {
    /// Settles the outputs that rows written since `edited` (postures,
    /// fenced outputs) leave required, then answers the settlement and the
    /// checked effective changes: producer writes, not the actor's, so
    /// admitting them again is not needed. A change that leaves a
    /// `restamped` row its value is recorded as no write of anyone's.
    pub(super) fn settle_remaining(
        self,
        (edited, restamped): (&[RowChange], &[Restamp]),
        settled: Option<Settlement>,
        work: &Work,
        blobs: &BlobStore,
    ) -> Result<(Option<Settlement>, CheckedDraft), Error> {
        let tx = self.tx;
        let mut settled = settled;
        if tx.rows.changes()? != edited {
            settled = settle_derived(tx, work, Some(blobs))?.or(settled);
            tx.check()?;
        }
        Ok((settled, CheckedDraft::check(tx, restamped)?))
    }
}

/// Admits every ability the draft [required](Tx::require) of its audience,
/// the actor's direct write to every entity row it changed, and every link
/// it made or removed to a row of a relation naming a target ability. The
/// facts are read through the tracked drafts, so a concurrent
/// revocation of what admitted the write refuses it at the fence.
pub(super) fn authorize<'t>(
    tx: &'t mut Tx,
    refreshed: &BTreeSet<RowKey>,
) -> Result<AuthorizedDraft<'t>, Error> {
    tx.decide_required()?;
    if let Some(quorum) = tx.governed.action.take() {
        tx.require_action_subject(quorum.row)?;
        tx.decide_action_quorum(&quorum)?;
    }
    let Some(actor) = tx.authority.write_actor() else {
        return Ok(AuthorizedDraft { tx });
    };
    // Governance changes are judged again as the commit seals; one that
    // writes nothing else writes no branch, so it needs no commit there.
    if tx.governs_only()? {
        return Ok(AuthorizedDraft { tx });
    }
    // Every attempted write is judged, not only the effective changes: a
    // write of a row's own value must refuse exactly as any other write
    // would, or its silent success would confirm a guessed value.
    // Seal judges the complete write set, the commit's own births among
    // it: each row is one this commit writes.
    let (mut written, mut linked) = (BTreeSet::new(), BTreeSet::new());
    for key in tx.schema.admission_keys(&tx.rows)? {
        // Maintenance only changes a holder's recorded scope or advances
        // a target-only row's clock. Seal rechecks the cell after settlement.
        if refreshed.contains(&key) || tx.cleanup_only(&key)? {
            continue;
        }
        if crate::naming::is_lineage_row(&key) {
            authorize_holders(tx, &key, &mut written, &mut linked)?;
            continue;
        }
        let needed = row_needs(tx, &key);
        let entity = key.entity();
        let key = directory_key(entity);
        // An entity moved across partitions needs the write right in the
        // one it leaves and the one it enters.
        let committed = tx.rows.base().placement(entity)?;
        if let Some(at) = committed {
            let row = CommittedRowRef(RowRef::new(entity, at.scope));
            needed.record(row, &mut written, &mut linked);
            // A replay or adoption has no host Draft::relate call. Recheck
            // visibility on the committed target under the same fence.
            if matches!(needed, Need::Link(_)) {
                linked.insert((row, Ability::Read));
            }
        }
        if let Some(found) = tx.rows.peek(&key)? {
            let row = CommittedRowRef(RowRef::new(entity, DirectoryRow::decode(&found)?.scope));
            needed.record(row, &mut written, &mut linked);
        }
    }
    let rows: Vec<CommittedRowRef> = written.into_iter().collect();
    let linked: Vec<(CommittedRowRef, Ability)> = linked.into_iter().collect();
    admit_writes(tx, actor, &rows, &linked)?;
    Ok(AuthorizedDraft { tx })
}

/// A placement change must pass this check before probing destination
/// claims, and the seal checks the complete write set again.
pub(super) fn admit_writes(
    tx: &mut Tx,
    actor: Audience,
    rows: &[CommittedRowRef],
    linked: &[(CommittedRowRef, Ability)],
) -> Result<(), Error> {
    let (schema, branch, sharing) = (tx.schema.clone(), tx.branch, tx.reference.sharing);
    let rows: Vec<RowRef> = rows.iter().map(|row| row.0).collect();
    let linked: Vec<(RowRef, Ability)> = linked.iter().map(|&(row, need)| (row.0, need)).collect();
    Ok(tx.with_facts(|facts| {
        let protection = schema.enforced(facts.protection(branch, sharing.protection()));
        let request = WriteRequest::new(actor, protection, &rows).linking(&linked);
        BranchAuthorization::all_from(schema.policy().clone())
            .authorize_write(facts, &request)
            .map(|_| ())
    })??)
}

/// A row with no committed identity — about to be inserted under a name
/// its writer chose, or the action's own birth — must pass this check
/// before anything is probed: it judges the scope alone, never a row the
/// name may already hold. The seal judges the written row.
pub(super) fn admit_scope_write(
    tx: &mut Tx,
    actor: Audience,
    scope: ScopeKey,
) -> Result<(), Error> {
    let (schema, branch, sharing) = (tx.schema.clone(), tx.branch, tx.reference.sharing);
    Ok(tx.with_facts(|facts| {
        let protection = schema.enforced(facts.protection(branch, sharing.protection()));
        let probe = ScopeWriteProbe::new(actor, protection, scope);
        BranchAuthorization::all_from(schema.policy().clone()).authorize_scope_write(facts, &probe)
    })??)
}

#[derive(Clone, Copy)]
enum Need {
    Write,
    Link(Ability),
}

impl Need {
    fn record(
        self,
        row: CommittedRowRef,
        written: &mut BTreeSet<CommittedRowRef>,
        linked: &mut BTreeSet<(CommittedRowRef, Ability)>,
    ) {
        match self {
            Self::Write | Self::Link(Ability::Write) => {
                written.insert(row);
            }
            Self::Link(ability) => {
                linked.insert((row, ability));
            }
        }
    }
}

fn row_needs(tx: &Tx, key: &RowKey) -> Need {
    if key.cluster() == SystemCluster::RelationIn.id()
        && let Some(edge) = Edge::from_row(key)
    {
        return target_need(tx, edge.kind);
    }
    Need::Write
}

fn target_need(tx: &Tx, kind: u32) -> Need {
    tx.schema
        .relation(kind)
        .ok()
        .and_then(|decl| decl.required_target_ability())
        .map_or(Need::Write, Need::Link)
}

/// A name is keyed by its digest. Check both holders, including the
/// prior holder of a removal. A new placement has no committed audience.
fn authorize_holders(
    tx: &mut Tx,
    key: &RowKey,
    written: &mut BTreeSet<CommittedRowRef>,
    linked: &mut BTreeSet<(CommittedRowRef, Ability)>,
) -> Result<(), Error> {
    for cell in [tx.rows.get_committed(key)?, tx.rows.peek(key)?]
        .into_iter()
        .flatten()
    {
        let record = Record::decode(&cell)?;
        for (position, held) in record.holder_rows().enumerate() {
            let row = CommittedRowRef(held);
            let needed = match record.state.holder() {
                NameHolder::Relation(holder) if position == 1 => target_need(tx, holder.relation()),
                NameHolder::Relation(_) | NameHolder::Entity(_) | NameHolder::Group => Need::Write,
            };
            needed.record(row, written, linked);
            if tx
                .rows
                .get_committed(&directory_key(held.entity()))?
                .is_some()
            {
                linked.insert((row, Ability::Read));
            }
        }
    }
    Ok(())
}

fn logged(changes: &[RowChange], restamped: &[Restamp]) -> Vec<LoggedWrite> {
    let kept: BTreeMap<_, _> = restamped.iter().map(|(key, cell)| (key, cell)).collect();
    changes
        .iter()
        .map(|change| LoggedWrite {
            key: change.key,
            after: change.after.clone(),
            phase: change.phase,
            restamped: kept.get(&change.key) == Some(&&change.after),
        })
        .collect()
}
