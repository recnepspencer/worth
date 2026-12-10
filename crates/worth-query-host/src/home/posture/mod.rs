//! The disclosure posture: what decides, for one principal on one branch,
//! which rows and fields it may see (S8), and nothing else. Disclosure is
//! decided by the home's authority rows (principals, memberships, grants
//! and branch protection), by which grant windows have opened or lapsed,
//! and, for a policy that inherits or withholds through relations, by
//! those relation edges; branch data decides it only there, so a cache
//! that reads across commits folds the commit in through
//! [`Core::cache_posture`](super::Core::cache_posture).
//!
//! Every authority write the front door makes passes through
//! [`PostureLedger::change`], which advances the epoch of exactly the
//! lanes it touches (the principal or group it names, or the branch it
//! protects) inside the same transaction as the write. A principal's
//! posture folds only its own lanes, its groups' (transitively), the
//! lanes of the holders its grants are delegated from, its branch's, and
//! the global lane, so authority changes about anyone else never move
//! it. Each lane's epoch is a hash chain over a strictly increasing
//! count, and records the window boundaries of its grants, so a window
//! opening or lapsing moves exactly the postures it decides.

mod authority;
mod record;

use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_id::{BranchId, EntityId, HomeId};
use worth_relational::{Tx, MAIN};
use worth_value::Timestamp;

use authority::Authority;
pub(crate) use authority::AuthorityChange;
use record::{AuthorityRecord, AUTHORITY_KEY};

use super::records::{put_in, read_stored};
use super::Core;
use crate::Error;

/// A digest of one principal's disclosure posture on one branch: equal
/// for two reads exactly when the same authority decides them, whatever
/// data either reads. Data commits never move it, nor does authority
/// about other principals; a grant, revocation, membership, status or
/// protection change that reaches this principal on this branch, or one
/// of its grant windows opening or lapsing, always does. Caches keyed by
/// it never leak across audiences or across a revocation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DisclosureFingerprint([u8; 32]);

impl DisclosureFingerprint {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }

    /// This posture bound to the data of `commit` as well.
    pub(crate) fn at_commit(self, commit: worth_id::CommitId) -> Self {
        Self(
            worth_id::Derivation::new(worth_id::Domain::Disclosure)
                .framed(b"worth.host.posture.at-commit")
                .fixed(&self.0)
                .fixed(&commit.to_bytes())
                .finish(),
        )
    }
}

/// The home's authority lanes. Its lock serializes the front door's
/// authority writes, so the lanes in memory are always the durable ones.
pub(crate) struct PostureLedger {
    home: HomeId,
    authority: Mutex<Authority>,
}

impl PostureLedger {
    /// The authority `rel`'s records hold, or none for a home whose
    /// authority the front door never changed.
    pub(crate) fn load(home: HomeId, rel: &worth_relational::Home) -> Result<Self, Error> {
        let authority = read_stored::<AuthorityRecord>(rel, AUTHORITY_KEY)?
            .map(|AuthorityRecord(authority)| authority)
            .unwrap_or_default();
        Ok(Self {
            home,
            authority: Mutex::new(authority),
        })
    }

    /// The authority. Every critical section over it either replaces it
    /// whole after a durable commit or only reads it, so a poisoned lock
    /// still holds authority the home's records agree with.
    fn authority(&self) -> MutexGuard<'_, Authority> {
        self.authority
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `principal`'s posture on `branch` at `now`.
    pub(crate) fn posture(
        &self,
        principal: EntityId,
        branch: BranchId,
        now: Timestamp,
    ) -> DisclosureFingerprint {
        let digest = self.authority().posture(self.home, principal, branch, now);
        DisclosureFingerprint(digest)
    }

    /// Runs one authority write in its own home transaction with the lanes
    /// `change` touches advanced; they move in memory only once the
    /// transaction committed.
    pub(crate) fn change(
        &self,
        core: &Core,
        change: &AuthorityChange<'_>,
        write: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        let mut authority = self.authority();
        let record = AuthorityRecord(authority.applied(change, core.now()?));
        let mut tx = core.rel.begin(MAIN, None)?;
        write(&mut tx)?;
        put_in(&mut tx, &record)?;
        core.rel.commit(tx, None).into_result()?;
        *authority = record.0;
        Ok(())
    }

    /// Runs `write`, an authority write the spine publishes on its own,
    /// between two advances of the lanes `change` touches: a reader that
    /// decided between them is moved again after it, and a crash between
    /// any two steps leaves lanes that moved at least as often as
    /// authority did.
    pub(crate) fn around<T>(
        &self,
        core: &Core,
        change: &AuthorityChange<'_>,
        write: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut authority = self.authority();
        let advance = |held: &Authority| -> Result<Authority, Error> {
            let record = AuthorityRecord(held.applied(change, core.now()?));
            core.records().edit(|records| records.put(&record))?;
            Ok(record.0)
        };
        *authority = advance(&authority)?;
        let answer = write()?;
        *authority = advance(&authority)?;
        Ok(answer)
    }
}
