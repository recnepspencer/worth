//! The last stages of sealing, as a typestate: only [`authorize`] mints an
//! [`AuthorizedDraft`], only an authorized draft settles into a
//! [`CheckedDraft`] once its last write passed the referential-integrity
//! gate, and only a checked draft answers the effective changes a commit
//! records — an action's, a merge's and a replay's alike. No-op
//! suppression — dropping a write of a row's own value — happens after
//! every attempted write was judged, so it can never hide a refused write
//! as a silent success that would confirm a guessed value.

use std::collections::BTreeSet;

use worth_authz::{Ability, Audience, BranchAuthorization, RowRef, WriteRequest};
use worth_exec::Work;
use worth_id::EntityId;
use worth_store::BlobStore;
use worth_value::DeleteRule;

use super::settle::{settle_derived, Settlement};
use super::tx::Tx;
use super::tx_graph::EdgeOrigin;
use crate::constraints::check_referential_integrity;
use crate::rows::{directory_key, DirectoryRow, Edge, LoggedWrite, RowChange, RowKey};
use crate::Error;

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
    fn check(tx: &mut Tx) -> Result<Self, Error> {
        tx.consume_blobs()?;
        let changes = tx.rows.changes()?;
        check_referential_integrity(&mut tx.rows, &changes)?;
        Ok(Self {
            writes: logged(&changes),
            home: logged(&tx.home.changes()?),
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
    /// admitting them again is not needed.
    pub(super) fn settle_remaining(
        self,
        edited: &[RowChange],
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
        Ok((settled, CheckedDraft::check(tx)?))
    }
}

/// Admits every ability the draft [required](Tx::require) of its audience,
/// the actor's direct write to every entity row it changed, and every link
/// it made or removed to a row of a relation naming a target ability. The
/// facts are read through the tracked drafts, so a concurrent
/// revocation of what admitted the write refuses it at the fence.
pub(super) fn authorize(tx: &mut Tx) -> Result<AuthorizedDraft<'_>, Error> {
    tx.decide_required()?;
    if let Some(quorum) = tx.governed.action.take() {
        tx.require_action_subject(quorum.row)?;
        tx.decide_action_quorum(&quorum)?;
    }
    let Some(actor) = tx.actor else {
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
    let (mut written, mut linked) = (BTreeSet::new(), BTreeSet::new());
    for key in tx.rows.written() {
        let needed = match Edge::from_row(&key) {
            Some(edge) => edge_needs(tx, &key, edge)?,
            None => Some(Ability::Write),
        };
        let Some(needed) = needed else {
            continue;
        };
        let entity = key.entity();
        let key = directory_key(entity);
        // An entity moved across partitions needs the write right in the
        // one it leaves and the one it enters.
        let committed = tx.rows.base().get(&key)?.map(|row| row.cell().clone());
        for found in [committed, tx.rows.peek(&key)?].into_iter().flatten() {
            let row = RowRef::new(entity, DirectoryRow::decode(&found)?.scope);
            if needed == Ability::Write {
                written.insert(row);
            } else {
                linked.insert((row, needed));
            }
        }
    }
    let rows: Vec<RowRef> = written.into_iter().collect();
    let linked: Vec<(RowRef, Ability)> = linked.into_iter().collect();
    admit_writes(tx, actor, &rows, &linked)?;
    Ok(AuthorizedDraft { tx })
}

/// A placement change must pass this check before probing destination
/// claims, and the seal checks the complete write set again.
pub(super) fn admit_writes(
    tx: &mut Tx,
    actor: Audience,
    rows: &[RowRef],
    linked: &[(RowRef, Ability)],
) -> Result<(), Error> {
    let (policy, branch, sharing) = (tx.schema.policy().clone(), tx.branch, tx.reference.sharing);
    Ok(tx.with_facts(|facts| {
        let protection = facts.protection(branch, sharing.protection());
        let request = WriteRequest::new(actor, protection, rows).linking(linked);
        BranchAuthorization::all_from(policy)
            .authorize_write(facts, &request)
            .map(|_| ())
    })??)
}

/// What a written half of `edge` needs on the row it is keyed by: write,
/// unless its relation names a target ability. Then the source half needs
/// write and the target half that ability. A half only the erase of a
/// deleted endpoint removed, never one the action related or unrelated
/// itself, needs nothing of its own: the endpoint's own rows are admitted
/// as its delete, so detaching a deleted target never reaches sources the
/// deleter cannot see. Only a detaching target's delete, or a source's
/// that its relation does not own, removes such a half.
fn edge_needs(tx: &mut Tx, key: &RowKey, edge: Edge) -> Result<Option<Ability>, Error> {
    let Some(decl) = tx.schema.relation(edge.kind).ok() else {
        return Ok(Some(Ability::Write));
    };
    let (target_ability, detaches, owned) = (
        decl.target_ability,
        decl.on_delete == DeleteRule::Detach,
        decl.owned,
    );
    let Some(ability) = target_ability else {
        return Ok(Some(Ability::Write));
    };
    if tx.edges.get(key) == Some(&EdgeOrigin::Cleanup)
        && tx.rows.peek(key)?.is_none()
        && ((detaches && deleted(tx, edge.to)?) || (!owned && deleted(tx, edge.from)?))
    {
        return Ok(None);
    }
    Ok(Some(match Edge::from_out_row(key) {
        Some(_) => Ability::Write,
        None => ability,
    }))
}

/// Whether the draft deletes committed entity `entity`.
fn deleted(tx: &mut Tx, entity: EntityId) -> Result<bool, Error> {
    let key = directory_key(entity);
    Ok(tx.rows.base().get(&key)?.is_some() && tx.rows.peek(&key)?.is_none())
}

fn logged(changes: &[crate::rows::RowChange]) -> Vec<LoggedWrite> {
    changes
        .iter()
        .map(|change| LoggedWrite {
            key: change.key,
            after: change.after.clone(),
            phase: change.phase,
        })
        .collect()
}
