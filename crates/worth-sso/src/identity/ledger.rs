//! What the identity home says of a family, read the same way in an
//! action, through a session, and in a restored child. A family's end and
//! a counter's steps are program nonces, so they survive what rewinds the
//! records: the records say only what the nonces have not overtaken.
use super::{
    program::{Identity, IdentityStore, PublishWatermark, Record},
    records::{bytes, key, Counter, Family, RevocationEntry, ENDED_FAMILY},
    sessions::{after, family_id},
    watermark::WATERMARK_TRIGGER,
};
use crate::claims::MAX_ACCESS_TTL;
use worth_query_decl::lowering::{Declares, Record as Kept, WorthRecord, Writes};
use worth_query_decl::{
    lowering::BranchRead, lowering::Expiring, lowering::Permanent, EntityId, Timestamp,
};
use worth_query_host::{Draft, Error, GovernanceTx, Session, Tick};
use worth_query_open::IsolatedHome;
use worth_query_ops::{
    OpsDraftAdvancedExt, OpsDraftExt, OpsGovernanceTxExt, OpsGovernanceWriteExt, OpsSessionExt,
    Temporal,
};

/// The identity home's reads.
pub(crate) trait Ledger {
    fn read<R: WorthRecord<Access = BranchRead>>(
        &mut self,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        IdentityStore: Declares<Kept, R>;

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;
}

/// Reads inside an attempt, tracked so a commit that changes what was
/// read reruns it.
impl<A> Ledger for Draft<'_, IdentityStore, A> {
    fn read<R: WorthRecord<Access = BranchRead>>(
        &mut self,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        IdentityStore: Declares<Kept, R>,
    {
        self.record(key)
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

/// Reads inside a governance attempt, tracked as an action's are.
impl<const WRITE: bool> Ledger for GovernanceTx<'_, IdentityStore, WRITE> {
    fn read<R: WorthRecord<Access = BranchRead>>(
        &mut self,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        IdentityStore: Declares<Kept, R>,
    {
        self.record(key)
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.nonce_spent(space, digest)
    }
}

/// The identity home's writes, landing with the attempt that makes them:
/// an action's, or a governance transaction's that moves standing too.
pub(crate) trait Writer: Ledger {
    fn put<R: WorthRecord<Expiry = Permanent>>(&mut self, record: R) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>;

    fn put_expiring<R: WorthRecord<Expiry = Expiring>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>;

    fn delete<R: WorthRecord>(&mut self, key: &R::Key) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>;

    /// Spends `digest` in `space`; `false` when it was spent already.
    fn spend(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;

    /// Triggers an immediate scheduled watermark publish on commit.
    fn trigger_watermark(&mut self) -> Result<(), Error>;
}

impl Writer for Draft<'_, IdentityStore, Record> {
    fn put<R: WorthRecord<Expiry = Permanent>>(&mut self, record: R) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.put_record(record)
    }

    fn put_expiring<R: WorthRecord<Expiry = Expiring>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.write_expiring_record(record, expires_at)
    }

    fn delete<R: WorthRecord>(&mut self, key: &R::Key) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.delete_record::<R>(key)
    }

    fn spend(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.spend_nonce(space, digest)
    }

    fn trigger_watermark(&mut self) -> Result<(), Error> {
        self.schedule::<PublishWatermark>(WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))
            .map(drop)
    }
}

impl Writer for GovernanceTx<'_, IdentityStore> {
    fn put<R: WorthRecord<Expiry = Permanent>>(&mut self, record: R) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.put_record(record)
    }

    fn put_expiring<R: WorthRecord<Expiry = Expiring>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.write_expiring_record(record, expires_at)
    }

    fn delete<R: WorthRecord>(&mut self, key: &R::Key) -> Result<(), Error>
    where
        IdentityStore: Declares<Kept, R>,
        Record: Writes<R>,
    {
        self.delete_record::<R>(key)
    }

    fn spend(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.spend_nonce(space, digest)
    }

    fn trigger_watermark(&mut self) -> Result<(), Error> {
        let service = self.principal_id(super::SERVICE);
        self.schedule_as::<PublishWatermark>(
            service,
            WATERMARK_TRIGGER,
            Temporal::AtOrAfter(Tick::ZERO),
        )
        .map(drop)
    }
}

impl Ledger for Session<IdentityStore> {
    fn read<R: WorthRecord<Access = BranchRead>>(
        &mut self,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        IdentityStore: Declares<Kept, R>,
    {
        self.record::<R>(key)?.map(|row| row.decode()).transpose()
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

/// A restored identity home, read as `principal`.
pub(crate) struct Restored<'a>(pub &'a IsolatedHome<Identity>, pub EntityId);

impl Ledger for Restored<'_> {
    fn read<R: WorthRecord<Access = BranchRead>>(
        &mut self,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        IdentityStore: Declares<Kept, R>,
    {
        let row = (self.0.behind::<IdentityStore>()?).inspect_record::<R>(self.1, key)?;
        row.map(|row| row.decode()).transpose()
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.0.inspect_nonce_spent(self.1, space, digest)
    }
}

/// A count that only grows: step `n` is a spent nonce, and a record
/// remembers the last step seen so a read need not walk from zero.
pub(crate) struct Chain<'a> {
    space: &'static str,
    name: &'a [u8],
}

/// Every family ended, by reuse, logout or deactivation, adds one.
pub(crate) const EPOCH: Chain<'static> = Chain {
    space: "worth.sso.epoch",
    name: b"",
};

/// Monotonic revision for durable App Home standing reconciliation effects.
pub(crate) const STANDING_RECONCILE: Chain<'static> = Chain {
    space: "worth.sso.standing-reconcile",
    name: b"",
};

/// Each sign-out of `subject` everywhere adds one.
pub(crate) fn logouts(subject: &[u8]) -> Chain<'_> {
    Chain {
        space: "worth.sso.logout",
        name: subject,
    }
}

impl<'a> Chain<'a> {
    pub(crate) const fn new(space: &'static str, name: &'a [u8]) -> Self {
        Self { space, name }
    }

    fn step(&self, n: u64) -> Vec<u8> {
        [self.name, &n.to_be_bytes()].concat()
    }

    fn hint(&self) -> Vec<u8> {
        [self.space.as_bytes(), &[0], self.name].concat()
    }

    /// The count: the hint, walked forward past every step spent since.
    pub(crate) fn count(&self, ledger: &mut impl Ledger) -> Result<u64, Error> {
        let mut n = ledger
            .read::<Counter>(&key(&self.hint())?)?
            .map_or(0, |c| c.count);
        while ledger.spent(self.space, &self.step(n + 1))? {
            n += 1;
        }
        Ok(n)
    }

    /// Adds one in this attempt and returns the new count.
    pub(crate) fn bump(&self, w: &mut impl Writer) -> Result<u64, Error> {
        let n = self.count(w)? + 1;
        w.spend(self.space, &self.step(n))?;
        w.put(Counter {
            counter: bytes(&self.hint())?,
            count: n,
        })?;
        Ok(n)
    }
}

/// Whether `family` has ended: by its nonce, which a restore re-applies
/// past a rewound record, or by a later sign-out of its subject
/// everywhere.
pub(crate) fn ended(ledger: &mut impl Ledger, family: &Family) -> Result<bool, Error> {
    Ok(ledger.spent(ENDED_FAMILY, family.family.as_bytes())?
        || logouts(family.subject.as_bytes()).count(ledger)? > family.logout)
}

/// Ends `family` in this attempt, counts the revocation, and adds it to
/// the window other homes learn it from. `now` is read in this attempt.
pub(crate) fn end(
    w: &mut impl Writer,
    family: &Family,
    now: Timestamp,
) -> Result<(), crate::Error> {
    end_all(w, std::slice::from_ref(family), now)
}

/// Ends every family of `families` in this attempt as individual expiring
/// [`RevocationEntry`] rows, triggering an immediate watermark publish.
pub(crate) fn end_all(
    w: &mut impl Writer,
    families: &[Family],
    now: Timestamp,
) -> Result<(), crate::Error> {
    if families.is_empty() {
        return Ok(());
    }
    for family in families {
        let id = family_id(family);
        let until = after(now, family.ttl)?.min(family.refresh_expires_at);
        if now < until {
            let mut entry = Vec::with_capacity(1 + id.len());
            entry.push(b'f');
            entry.extend_from_slice(&id);
            w.put_expiring(
                RevocationEntry {
                    entry: bytes(&entry)?,
                    sign_outs: 0,
                },
                until,
            )?;
        }
        w.spend(ENDED_FAMILY, family.family.as_bytes())?;
        EPOCH.bump(w)?;
    }
    w.trigger_watermark()?;
    Ok(())
}

/// Ends every sign-in of the principal `principal_key` names in this
/// attempt, recording an expiring [`RevocationEntry`] cutoff and triggering
/// an immediate watermark publish.
pub(crate) fn sign_out(
    w: &mut impl Writer,
    principal_key: &[u8],
    now: Timestamp,
) -> Result<(), crate::Error> {
    let sign_outs = logouts(principal_key).bump(w)?;
    let until = now
        .checked_add_whole_micros(MAX_ACCESS_TTL)
        .map_err(|_| crate::Error::SessionRefused)?;
    let mut entry = Vec::with_capacity(1 + principal_key.len());
    entry.push(b'p');
    entry.extend_from_slice(principal_key);
    w.put_expiring(
        RevocationEntry {
            entry: bytes(&entry)?,
            sign_outs,
        },
        until,
    )?;
    EPOCH.bump(w)?;
    w.trigger_watermark()?;
    Ok(())
}
