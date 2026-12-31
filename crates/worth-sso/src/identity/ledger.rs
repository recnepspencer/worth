//! What the identity home says of a family, read the same way in an
//! action, through a session, and in a restored child. A family's end and
//! a counter's steps are program nonces, so they survive what rewinds the
//! records: the records say only what the nonces have not overtaken.
use super::{
    program::{Identity, IdentityStore},
    records::{
        bytes, key, Counter, Family, GovCounter, GovRevocationEntry, RevocationEntry,
        WorkloadFamily, ENDED_FAMILY,
    },
    sessions::{after, family_id},
    watermark::{PublishWatermark, WATERMARK_TRIGGER},
};
use crate::claims::MAX_ACCESS_TTL;
use worth_query_decl::lowering::{
    ActionWritten, BranchRead, Declares, GovernanceWritten, Reads, Record as Kept, WorthRecord,
    Writes,
};
use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{Draft, Error, GovernanceTx, Session, Tick};
use worth_query_open::IsolatedHome;
use worth_query_ops::{
    OpsDraftAdvancedExt, OpsDraftExt, OpsGovernanceTxExt, OpsGovernanceWriteExt, OpsSessionExt,
    Temporal,
};

/// Nonce checks across drafts, governance transactions, sessions and restores.
pub(crate) trait NonceReader {
    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;
}

/// Typed read of one `BranchRead` record `R`, statically enforcing `A: Reads<R>`
/// on action drafts.
pub(crate) trait RecordReader<R: WorthRecord<Access = BranchRead>> {
    fn read_rec(&mut self, key: &R::Key) -> Result<Option<R>, Error>;
}

impl<A> NonceReader for Draft<'_, IdentityStore, A> {
    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

impl<A, R> RecordReader<R> for Draft<'_, IdentityStore, A>
where
    R: WorthRecord<Access = BranchRead>,
    IdentityStore: Declares<Kept, R>,
    A: Reads<R>,
{
    fn read_rec(&mut self, key: &R::Key) -> Result<Option<R>, Error> {
        self.record(key)
    }
}

impl<const WRITE: bool> NonceReader for GovernanceTx<'_, IdentityStore, WRITE> {
    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.nonce_spent(space, digest)
    }
}

impl<const WRITE: bool, R> RecordReader<R> for GovernanceTx<'_, IdentityStore, WRITE>
where
    R: WorthRecord<Access = BranchRead>,
    IdentityStore: Declares<Kept, R>,
{
    fn read_rec(&mut self, key: &R::Key) -> Result<Option<R>, Error> {
        self.record(key)
    }
}

impl NonceReader for Session<IdentityStore> {
    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

impl<R> RecordReader<R> for Session<IdentityStore>
where
    R: WorthRecord<Access = BranchRead>,
    IdentityStore: Declares<Kept, R>,
{
    fn read_rec(&mut self, key: &R::Key) -> Result<Option<R>, Error> {
        self.record::<R>(key)?.map(|row| row.decode()).transpose()
    }
}

/// A restored identity home, read as `principal`.
pub(crate) struct Restored<'a>(pub &'a IsolatedHome<Identity>, pub EntityId);

impl NonceReader for Restored<'_> {
    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.0.inspect_nonce_spent(self.1, space, digest)
    }
}

impl<R> RecordReader<R> for Restored<'_>
where
    R: WorthRecord<Access = BranchRead>,
    IdentityStore: Declares<Kept, R>,
{
    fn read_rec(&mut self, key: &R::Key) -> Result<Option<R>, Error> {
        let row = (self.0.behind::<IdentityStore>()?).inspect_record::<R>(self.1, key)?;
        row.map(|row| row.decode()).transpose()
    }
}

/// Reads either an action-written [`Family`] or a governance-written [`WorkloadFamily`].
pub(crate) fn read_family<L>(ledger: &mut L, id: &[u8]) -> Result<Option<Family>, Error>
where
    L: RecordReader<Family> + RecordReader<WorkloadFamily>,
{
    let k = key(id)?;
    if let Some(f) = ledger.read_rec(&k)? {
        return Ok(Some(f));
    }
    let wf: Option<WorkloadFamily> = ledger.read_rec(&k)?;
    Ok(wf.map(Family::from))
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

    /// The count: the higher of action and governance hints, walked forward
    /// past every step spent since.
    pub(crate) fn count<L>(&self, ledger: &mut L) -> Result<u64, Error>
    where
        L: RecordReader<Counter> + RecordReader<GovCounter> + NonceReader,
    {
        let k = key(&self.hint())?;
        let a = ledger.read_rec(&k)?.map_or(0, |c: Counter| c.count);
        let g = ledger.read_rec(&k)?.map_or(0, |c: GovCounter| c.count);
        let mut n = a.max(g);
        while ledger.spent(self.space, &self.step(n + 1))? {
            n += 1;
        }
        Ok(n)
    }

    /// Adds one in this action attempt and returns the new count.
    pub(crate) fn bump_action<A>(&self, w: &mut Draft<'_, IdentityStore, A>) -> Result<u64, Error>
    where
        A: Reads<Counter> + Reads<GovCounter> + Writes<Counter>,
        Counter: WorthRecord<Writer = ActionWritten>,
    {
        let n = self.count(w)? + 1;
        w.spend_nonce(self.space, &self.step(n))?;
        w.put_record(Counter {
            counter: bytes(&self.hint())?,
            count: n,
        })?;
        Ok(n)
    }

    /// Adds one in this governance attempt and returns the new count.
    pub(crate) fn bump_gov(&self, g: &mut GovernanceTx<'_, IdentityStore>) -> Result<u64, Error>
    where
        GovCounter: WorthRecord<Writer = GovernanceWritten>,
    {
        let n = self.count(g)? + 1;
        g.spend_nonce(self.space, &self.step(n))?;
        g.put_record(GovCounter {
            counter: bytes(&self.hint())?,
            count: n,
        })?;
        Ok(n)
    }
}

/// Whether `family` has ended: by its nonce, which a restore re-applies
/// past a rewound record, or by a later sign-out of its subject
/// everywhere.
pub(crate) fn ended<L>(ledger: &mut L, family: &Family) -> Result<bool, Error>
where
    L: RecordReader<Counter> + RecordReader<GovCounter> + NonceReader,
{
    Ok(ledger.spent(ENDED_FAMILY, family.family.as_bytes())?
        || logouts(family.subject.as_bytes()).count(ledger)? > family.logout)
}

/// Ends `family` in this action attempt, counts the revocation, and adds it
/// to the window other homes learn it from.
pub(crate) fn end_action<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    family: &Family,
    now: Timestamp,
) -> Result<(), crate::Error>
where
    A: Reads<Counter> + Reads<GovCounter> + Writes<Counter> + Writes<RevocationEntry>,
{
    end_all_action(w, std::slice::from_ref(family), now)
}

/// Ends every family of `families` in this action attempt as individual
/// expiring [`RevocationEntry`] rows, triggering an immediate watermark publish.
pub(crate) fn end_all_action<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    families: &[Family],
    now: Timestamp,
) -> Result<(), crate::Error>
where
    A: Reads<Counter> + Reads<GovCounter> + Writes<Counter> + Writes<RevocationEntry>,
{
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
            w.write_expiring_record(
                RevocationEntry {
                    entry: bytes(&entry)?,
                    sign_outs: 0,
                },
                until,
            )?;
        }
        w.spend_nonce(ENDED_FAMILY, family.family.as_bytes())?;
        EPOCH.bump_action(w)?;
    }
    w.schedule::<PublishWatermark>(WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))?;
    Ok(())
}

/// Ends every family of `families` in this governance attempt as individual
/// expiring [`GovRevocationEntry`] rows, triggering an immediate watermark publish.
pub(crate) fn end_all_gov(
    g: &mut GovernanceTx<'_, IdentityStore>,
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
            g.write_expiring_record(
                GovRevocationEntry {
                    entry: bytes(&entry)?,
                    sign_outs: 0,
                },
                until,
            )?;
        }
        g.spend_nonce(ENDED_FAMILY, family.family.as_bytes())?;
        EPOCH.bump_gov(g)?;
    }
    let service = g.principal_id(super::SERVICE);
    g.schedule_as::<PublishWatermark>(service, WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))?;
    Ok(())
}

/// Ends every sign-in of `principal_key` in this action attempt.
pub(crate) fn sign_out_action<A>(
    w: &mut Draft<'_, IdentityStore, A>,
    principal_key: &[u8],
    now: Timestamp,
) -> Result<(), crate::Error>
where
    A: Reads<Counter> + Reads<GovCounter> + Writes<Counter> + Writes<RevocationEntry>,
{
    let sign_outs = logouts(principal_key).bump_action(w)?;
    let until = now
        .checked_add_whole_micros(MAX_ACCESS_TTL)
        .map_err(|_| crate::Error::SessionRefused)?;
    let mut entry = Vec::with_capacity(1 + principal_key.len());
    entry.push(b'p');
    entry.extend_from_slice(principal_key);
    w.write_expiring_record(
        RevocationEntry {
            entry: bytes(&entry)?,
            sign_outs,
        },
        until,
    )?;
    EPOCH.bump_action(w)?;
    w.schedule::<PublishWatermark>(WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))?;
    Ok(())
}

/// Ends every sign-in of `principal_key` in this governance attempt.
pub(crate) fn sign_out_gov(
    g: &mut GovernanceTx<'_, IdentityStore>,
    principal_key: &[u8],
    now: Timestamp,
) -> Result<(), crate::Error> {
    let sign_outs = logouts(principal_key).bump_gov(g)?;
    let until = now
        .checked_add_whole_micros(MAX_ACCESS_TTL)
        .map_err(|_| crate::Error::SessionRefused)?;
    let mut entry = Vec::with_capacity(1 + principal_key.len());
    entry.push(b'p');
    entry.extend_from_slice(principal_key);
    g.write_expiring_record(
        GovRevocationEntry {
            entry: bytes(&entry)?,
            sign_outs,
        },
        until,
    )?;
    EPOCH.bump_gov(g)?;
    let service = g.principal_id(super::SERVICE);
    g.schedule_as::<PublishWatermark>(service, WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))?;
    Ok(())
}
