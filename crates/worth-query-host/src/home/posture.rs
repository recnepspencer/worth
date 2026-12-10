//! The disclosure posture: what decides, for one principal on one branch,
//! which rows and fields it may see (S8), and nothing else. Disclosure is
//! decided only by the home's authority rows (principals, memberships,
//! grants and branch protection) and by which grant windows have opened
//! or lapsed; branch data never decides it. The posture therefore moves
//! only with authority and with time, never with a data commit.
//!
//! Every authority write the front door makes passes through
//! [`PostureLedger::change`], which advances one durable epoch inside the
//! same transaction as the write, so the epoch and the authority it names
//! land (or vanish) together. The epoch is a hash chain over a strictly
//! increasing count, so no two authority states ever share an epoch.
//! A grant's window boundaries are recorded with it; the posture counts
//! the boundaries reached at the reading's instant, so a window opening
//! or lapsing moves it exactly when the spine's decision moves.

use std::sync::{Mutex, MutexGuard, PoisonError};

use worth_id::{BranchId, Derivation, Domain, EntityId, HomeId};
use worth_relational::{Tx, MAIN};
use worth_value::{InlineBytes, Timestamp, Value};

use super::records::{corrupt, put_in, read_stored, HostRecord};
use super::Core;
use crate::Error;

/// A digest of one principal's disclosure posture on one branch: equal
/// for two reads exactly when the same authority decides them, whatever
/// data either reads. Unrelated data commits never move it; a grant,
/// revocation, membership, principal or protection change, or a grant
/// window opening or lapsing, always does. Caches keyed by it never leak
/// across audiences or across a revocation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DisclosureFingerprint([u8; 32]);

impl DisclosureFingerprint {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Where the authority epoch stands: its digest, how many changes it
/// names, the window boundaries already reached when it was written and
/// those still ahead of it.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Epoch {
    digest: [u8; 32],
    changes: u64,
    passed: u64,
    ahead: Vec<Timestamp>,
}

impl Epoch {
    fn genesis(home: HomeId) -> Self {
        let digest = Derivation::new(Domain::Disclosure)
            .framed(b"worth.host.posture.genesis")
            .fixed(&home.to_bytes())
            .finish();
        Self {
            digest,
            changes: 0,
            passed: 0,
            ahead: Vec::new(),
        }
    }

    /// The epoch after one more authority change at `now` that installs
    /// window `boundaries`: boundaries already reached fold into `passed`.
    fn advanced(&self, now: Timestamp, boundaries: &[Timestamp]) -> Self {
        let changes = self.changes.saturating_add(1);
        let digest = Derivation::new(Domain::Disclosure)
            .framed(b"worth.host.posture.epoch")
            .fixed(&self.digest)
            .u64(changes)
            .finish();
        let (reached, ahead): (Vec<Timestamp>, Vec<Timestamp>) =
            (self.ahead.iter().chain(boundaries)).partition(|boundary| **boundary <= now);
        Self {
            digest,
            changes,
            passed: self
                .passed
                .saturating_add(worth_id::usize_to_u64(reached.len())),
            ahead,
        }
    }

    /// How many window boundaries stand reached at `now`. Over a fixed
    /// epoch it only grows with the instant.
    fn reached(&self, now: Timestamp) -> u64 {
        let ahead = self.ahead.iter().filter(|boundary| **boundary <= now);
        self.passed
            .saturating_add(worth_id::usize_to_u64(ahead.count()))
    }
}

/// The epoch as the host record that keeps it durable.
struct EpochRecord(Epoch);

const EPOCH_KEY: &[u8] = b"epoch";

impl HostRecord for EpochRecord {
    const SPACE: &'static str = "worth.host.posture";
    const INDEXED: bool = false;

    fn key(&self) -> Vec<u8> {
        EPOCH_KEY.to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        let epoch = &self.0;
        let head = [
            Value::Bytes(InlineBytes::from_array(&epoch.digest)),
            Value::UInt(epoch.changes),
            Value::UInt(epoch.passed),
        ];
        let ahead = epoch
            .ahead
            .iter()
            .map(|boundary| Value::Timestamp(*boundary));
        head.into_iter().chain(ahead).collect()
    }

    fn decode(_: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let refuse = || corrupt("host posture epoch record");
        let [Value::Bytes(digest), Value::UInt(changes), Value::UInt(passed), ahead @ ..] = fields
        else {
            return Err(refuse());
        };
        let ahead = (ahead.iter())
            .map(|field| {
                let Value::Timestamp(boundary) = field else {
                    return Err(refuse());
                };
                Ok(*boundary)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self(Epoch {
            digest: digest.as_bytes().try_into().map_err(|_| refuse())?,
            changes: *changes,
            passed: *passed,
            ahead,
        }))
    }
}

/// The home's authority epoch. Its lock serializes the front door's
/// authority writes, so the epoch in memory is always the durable one.
pub(crate) struct PostureLedger {
    home: HomeId,
    epoch: Mutex<Epoch>,
}

impl PostureLedger {
    /// The epoch `rel`'s records hold, or the genesis epoch of a home
    /// whose authority the front door never changed.
    pub(crate) fn load(home: HomeId, rel: &worth_relational::Home) -> Result<Self, Error> {
        let epoch = match read_stored::<EpochRecord>(rel, EPOCH_KEY)? {
            Some(EpochRecord(epoch)) => epoch,
            None => Epoch::genesis(home),
        };
        Ok(Self {
            home,
            epoch: Mutex::new(epoch),
        })
    }

    /// The epoch. Every critical section over it either replaces it whole
    /// after a durable commit or only reads it, so a poisoned lock still
    /// holds an epoch the home's records agree with.
    fn epoch(&self) -> MutexGuard<'_, Epoch> {
        self.epoch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `principal`'s posture on `branch` at `now`.
    pub(crate) fn posture(
        &self,
        principal: EntityId,
        branch: BranchId,
        now: Timestamp,
    ) -> DisclosureFingerprint {
        let epoch = self.epoch();
        DisclosureFingerprint(
            Derivation::new(Domain::Disclosure)
                .framed(b"worth.host.posture")
                .fixed(&self.home.to_bytes())
                .fixed(&principal.to_le_bytes())
                .u64(branch.get())
                .fixed(&epoch.digest)
                .u64(epoch.reached(now))
                .finish(),
        )
    }

    /// Runs one authority write in its own home transaction with the
    /// advanced epoch, installing window `boundaries`; the epoch moves in
    /// memory only once the transaction committed.
    pub(crate) fn change(
        &self,
        core: &Core,
        boundaries: &[Timestamp],
        change: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
    ) -> Result<(), Error> {
        let mut epoch = self.epoch();
        let next = epoch.advanced(core.now()?, boundaries);
        let mut tx = core.rel.begin(MAIN, None)?;
        change(&mut tx)?;
        put_in(&mut tx, &EpochRecord(next.clone()))?;
        core.rel.commit(tx, None).into_result()?;
        *epoch = next;
        Ok(())
    }

    /// Runs `change`, an authority write the spine publishes on its own,
    /// between two epoch advances: a reader that decided between them is
    /// moved again after it, and a crash between any two steps leaves an
    /// epoch that moved at least as often as authority did.
    pub(crate) fn around<T>(
        &self,
        core: &Core,
        change: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut epoch = self.epoch();
        let advance = |held: &Epoch| -> Result<Epoch, Error> {
            let next = held.advanced(core.now()?, &[]);
            let record = EpochRecord(next.clone());
            core.records().edit(|records| records.put(&record))?;
            Ok(next)
        };
        *epoch = advance(&epoch)?;
        let answer = change()?;
        *epoch = advance(&epoch)?;
        Ok(answer)
    }
}
