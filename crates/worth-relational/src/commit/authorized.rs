//! The last stages of sealing, as a typestate: only [`authorize`] mints an
//! [`AuthorizedDraft`], only an authorized draft settles into a
//! [`CheckedDraft`] once its last write passed the referential-integrity
//! gate, and only a checked draft answers the effective changes a commit
//! records — an action's, a merge's and a replay's alike. No-op
//! suppression — dropping a write of a row's own value — happens after
//! every attempted write was judged, so it can never hide a refused write
//! as a silent success that would confirm a guessed value.

use std::collections::BTreeSet;

use worth_authz::{BranchAuthorization, RowRef, WriteRequest};
use worth_exec::Work;
use worth_store::BlobStore;

use super::tx::Tx;
use crate::constraints::{check_referential_integrity, directory_key, Origin};
use crate::derived::{settle_derived, Settlement};
use crate::rows::{DirectoryRow, LoggedWrite, RowChange};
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
        let changes = tx.rows.changes()?;
        check_referential_integrity(&mut tx.rows, &changes, Origin::of(tx.kind))?;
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
            settled = settle_derived(tx, work, blobs)?.or(settled);
            tx.check()?;
        }
        Ok((settled, CheckedDraft::check(tx)?))
    }
}

/// Admits the actor's direct write to every entity row it changed. The
/// facts are read through the tracked drafts, so a concurrent revocation
/// of what admitted the write refuses it at the fence.
pub(super) fn authorize(tx: &mut Tx) -> Result<AuthorizedDraft<'_>, Error> {
    let Some(actor) = tx.actor else {
        return Ok(AuthorizedDraft { tx });
    };
    // Every attempted write is judged, not only the effective changes: a
    // write of a row's own value must refuse exactly as any other write
    // would, or its silent success would confirm a guessed value.
    let mut touched = BTreeSet::new();
    for key in tx.rows.written() {
        let entity = key.entity();
        let key = directory_key(entity);
        // An entity moved across partitions needs the write right in the
        // one it leaves and the one it enters.
        let committed = tx.rows.base().get(&key)?.map(|row| row.cell().clone());
        for found in [committed, tx.rows.peek(&key)?].into_iter().flatten() {
            touched.insert(RowRef::new(entity, DirectoryRow::decode(&found)?.scope));
        }
    }
    let rows: Vec<RowRef> = touched.into_iter().collect();
    let (policy, branch, sharing) = (tx.schema.policy().clone(), tx.branch, tx.reference.sharing);
    tx.with_facts(|facts| {
        let protection = facts.protection(branch, sharing);
        BranchAuthorization::all_from(policy)
            .authorize_write(facts, &WriteRequest::new(actor, protection, &rows))
            .map(|_| ())
    })??;
    Ok(AuthorizedDraft { tx })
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
