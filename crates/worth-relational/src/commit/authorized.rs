//! The authorization stage of sealing, as a typestate: only [`authorize`]
//! mints an [`AuthorizedDraft`], and only an authorized draft answers the
//! effective changes a commit records. No-op suppression — dropping a
//! write of a row's own value — happens after every attempted write was
//! judged, so it can never hide a refused write as a silent success that
//! would confirm a guessed value.

use std::collections::BTreeSet;

use worth_authz::{BranchAuthorization, RowRef, WriteRequest};
use worth_exec::Work;
use worth_store::BlobStore;

use super::tx::Tx;
use crate::constraints::{directory_key, Placement};
use crate::derived::{settle_derived, Settlement};
use crate::rows::{LoggedWrite, RowChange};
use crate::Error;

/// A draft whose every attempted entity write the actor was admitted for.
pub(super) struct AuthorizedDraft<'t> {
    tx: &'t mut Tx,
}

/// The branch and home writes a commit records.
pub(super) type Effective = (Vec<LoggedWrite>, Vec<LoggedWrite>);

impl AuthorizedDraft<'_> {
    /// Settles the outputs that rows written since `edited` (postures,
    /// fenced outputs) leave required, then answers the settlement and the
    /// effective changes: producer writes, not the actor's, so admitting
    /// them again is not needed.
    pub(super) fn settle_remaining(
        self,
        edited: &[RowChange],
        settled: Option<Settlement>,
        work: &Work,
        blobs: &BlobStore,
    ) -> Result<(Option<Settlement>, Effective), Error> {
        let tx = self.tx;
        let mut settled = settled;
        if tx.rows.changes()? != edited {
            settled = settle_derived(tx, work, blobs)?.or(settled);
            tx.check()?;
        }
        let effective = (logged(&tx.rows.changes()?), logged(&tx.home.changes()?));
        Ok((settled, effective))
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
            touched.insert(RowRef::new(entity, Placement::decode(&found)?.scope));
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
