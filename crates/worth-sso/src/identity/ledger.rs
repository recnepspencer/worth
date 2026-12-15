//! What the identity home says of a family, read the same way in an
//! action, through a session, and in a restored child. A family's end and
//! a counter's steps are program nonces, so they survive what rewinds the
//! records: the records say only what the nonces have not overtaken.
use super::{
    records::{bytes, key, Counter, Family, Identity, Record, ENDED_FAMILY},
    window::Window,
};
use worth_query_decl::{Declares, Record as Kept, WorthRecord};
use worth_query_host::{Draft, Error, IsolatedHome, PrincipalId, Session, Timestamp, Value};

/// The identity home's reads.
pub(crate) trait Ledger {
    fn read<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        Identity: Declares<Kept, R>;

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;
}

/// Reads inside an attempt, tracked so a commit that changes what was
/// read reruns it.
impl Ledger for Draft<'_, Identity, Record> {
    fn read<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        Identity: Declares<Kept, R>,
    {
        self.record(key)
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

impl Ledger for Session<Identity> {
    fn read<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        Identity: Declares<Kept, R>,
    {
        self.record::<R>(key)?.map(|row| row.decode()).transpose()
    }

    fn spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent(space, digest)
    }
}

/// A restored identity home, read as `principal`.
pub(crate) struct Restored<'a>(pub &'a IsolatedHome<Identity>, pub PrincipalId);

impl Ledger for Restored<'_> {
    fn read<R: WorthRecord>(&mut self, key: &[Value]) -> Result<Option<R>, Error>
    where
        Identity: Declares<Kept, R>,
    {
        let row = self.0.inspect_record::<R>(self.1, key)?;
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
    pub(crate) fn bump(&self, w: &mut Draft<'_, Identity, Record>) -> Result<u64, Error> {
        let n = self.count(w)? + 1;
        w.spend_nonce(self.space, &self.step(n))?;
        w.put_record(Counter {
            counter: bytes(&self.hint())?,
            count: n,
        })?;
        Ok(n)
    }
}

/// Whether `family` has ended: revoked by its record, by its nonce (which
/// a restore re-applies past a rewound record), or by a later sign-out of
/// its subject everywhere.
pub(crate) fn ended(ledger: &mut impl Ledger, family: &Family) -> Result<bool, Error> {
    Ok(family.revoked
        || ledger.spent(ENDED_FAMILY, family.family.as_bytes())?
        || logouts(family.subject.as_bytes()).count(ledger)? > family.logout)
}

/// Ends `family` in this attempt, counts the revocation, and adds it to
/// the window other homes learn it from. `now` is read in this attempt.
pub(crate) fn end(
    w: &mut Draft<'_, Identity, Record>,
    family: Family,
    now: Timestamp,
) -> Result<(), crate::Error> {
    end_all(w, vec![family], now)
}

/// Ends every family of `families` in this attempt, as [`end`] does one.
/// The window is settled once, so none of them is stamped by the attempt
/// that ends it.
pub(crate) fn end_all(
    w: &mut Draft<'_, Identity, Record>,
    families: Vec<Family>,
    now: Timestamp,
) -> Result<(), crate::Error> {
    let mut window = Window::settled(w, now)?;
    for family in &families {
        window.ended(family);
    }
    window.write(w)?;
    for mut family in families {
        w.spend_nonce(ENDED_FAMILY, family.family.as_bytes())?;
        family.revoked = true;
        w.put_record(family)?;
        EPOCH.bump(w)?;
    }
    Ok(())
}
