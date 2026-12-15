//! The signing keys the identity home keeps: every key sealed under its
//! custody, the ring's membership in a record, and each retirement as a
//! program nonce, so a reopened ring never trusts a retired key again.
use super::{
    act,
    ledger::Ledger,
    records::{bytes, key, Identity, KeyRing, Record, SigningKey, RETIRED_KEY},
    IdentityHome,
};
use crate::{
    key_id::KeyId, keys::HybridSigningKey, policy::InteropAlg, ring::HybridKeyRing, Error, KeyState,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, PoisonError},
};
use worth_query_decl::InlineBytes;
use worth_query_host::{Draft, EntityId, HomeId, KeyProvider, KmsScope, Session, TableId, Value};
use worth_value::SecretBinding;

/// Where the identity home's signing seeds are sealed: a provider's
/// scope, bound to the home that keeps them.
// v2-guard: plain-data
#[derive(Clone)]
pub struct KeyCustody {
    pub provider: Arc<dyn KeyProvider>,
    pub scope: KmsScope,
    /// The id the identity home was configured with.
    pub home: HomeId,
}

/// The entity every sealed seed pair binds to: seeds are drawn and sealed
/// before their key, and so its id, exists.
const SEALED_SEEDS: EntityId = EntityId::new(TableId::new(0), 0, 0);

impl KeyCustody {
    fn binding(&self) -> SecretBinding<'_> {
        SecretBinding {
            home: self.home,
            entity: SEALED_SEEDS,
            aspect: "worth.sso.signing_key",
            field: "seeds",
            scope: &self.scope,
        }
    }

    fn create(&self) -> Result<(HybridSigningKey, SigningKey), Error> {
        let (key, seeds) = HybridSigningKey::create(&*self.provider, self.binding())?;
        let row = SigningKey {
            key: bytes(&key.key_id().to_bytes())?,
            seeds,
            eddsa_interop: None,
            es256_interop: None,
        };
        Ok((key, row))
    }

    /// Opens a stored key, refusing one whose seeds are not the key its
    /// record names.
    fn open(&self, row: &SigningKey) -> Result<HybridSigningKey, Error> {
        let key = HybridSigningKey::open(&*self.provider, self.binding(), &row.seeds)?;
        if key.key_id().to_bytes() != row.key.as_bytes() {
            return Err(Error::UnknownKey(key.key_id()));
        }
        Ok(key)
    }
}

/// The one ring record's key.
const RING: [Value; 1] = [Value::UInt(0)];

/// The id a record stores. Only this module writes one, always 32 bytes.
fn id_of(stored: &InlineBytes<32>) -> KeyId {
    KeyId::new(stored.as_bytes().try_into().unwrap_or_default())
}

/// Trusts the classical keys `row` allows to sign for its key.
fn allow_stored_interop(ring: &HybridKeyRing, row: &SigningKey) -> Result<(), Error> {
    let id = id_of(&row.key);
    let stored = [
        (
            InteropAlg::EdDsa,
            row.eddsa_interop.as_ref().map(|k| k.as_bytes()),
        ),
        (
            InteropAlg::Es256,
            row.es256_interop.as_ref().map(|k| k.as_bytes()),
        ),
    ];
    for (alg, public) in stored {
        if let Some(public) = public {
            ring.allow_interop(ring.with_interop(id, alg, public)?)?;
        }
    }
    Ok(())
}

fn stored_key(session: &mut Session<Identity>, id: &InlineBytes<32>) -> Result<SigningKey, Error> {
    let row = session.read::<SigningKey>(&key(id.as_bytes())?)?;
    row.ok_or_else(|| Error::UnknownKey(id_of(id)))
}

/// Stores the first key and the ring of it, unless a ring exists.
fn create(w: &mut Draft<'_, Identity, Record>, row: &SigningKey) -> Result<Option<KeyRing>, Error> {
    if let Some(ring) = w.record::<KeyRing>(&RING)? {
        return Ok(Some(ring));
    }
    w.put_record(row.clone())?;
    w.put_record(KeyRing {
        slot: 0,
        active: row.key.clone(),
        keys: BTreeSet::from([row.key.clone()]),
    })?;
    Ok(None)
}

impl HybridKeyRing {
    /// The ring `session`'s home keeps, created with one new key when it
    /// keeps none.
    pub(super) fn open_or_create(
        mut session: Session<Identity>,
        custody: &KeyCustody,
    ) -> Result<Self, Error> {
        let stored = match session.read::<KeyRing>(&RING)? {
            Some(stored) => stored,
            None => {
                let (key, row) = custody.create()?;
                match act(&session, |w| create(w, &row))? {
                    None => return Ok(Self::new(key)),
                    // Another opener created the ring first.
                    Some(stored) => stored,
                }
            }
        };
        let active = stored_key(&mut session, &stored.active)?;
        let ring = Self::new(custody.open(&active)?);
        allow_stored_interop(&ring, &active)?;
        for id in stored.keys.iter().filter(|id| **id != stored.active) {
            if session.spent(RETIRED_KEY, id.as_bytes())? {
                ring.tombstone(id_of(id));
                continue;
            }
            let row = stored_key(&mut session, id)?;
            ring.admit_retiring(custody.open(&row)?.verifying_key().clone())?;
            allow_stored_interop(&ring, &row)?;
        }
        Ok(ring)
    }
}

impl IdentityHome {
    /// Signs with a new key from now on, sealed under this home's custody.
    /// The key it replaces keeps verifying until it is retired.
    pub fn rotate_signing_key(&self) -> Result<KeyId, Error> {
        let _changing = self
            .0
            .key_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (key, row) = self.0.custody.create()?;
        self.act(|w| {
            let stored = w.record::<KeyRing>(&RING)?;
            let mut ring = stored.ok_or_else(|| Error::UnknownKey(self.0.ring.active_key()))?;
            ring.active = row.key.clone();
            ring.keys.insert(row.key.clone());
            w.put_record(row.clone())?;
            Ok(w.put_record(ring)?)
        })?;
        self.0.ring.rotate(key)
    }

    /// Ends a retiring key's trust for good, here and in every ring this
    /// home reopens. Retiring it again changes nothing.
    pub fn retire_signing_key(&self, id: KeyId) -> Result<(), Error> {
        let _changing = self
            .0
            .key_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match self.0.ring.state(id) {
            None => return Err(Error::UnknownKey(id)),
            Some(KeyState::Active) => return Err(Error::ActiveKeyCannotRetire),
            Some(KeyState::Retired) => return Ok(()),
            Some(KeyState::Retiring) => {}
        }
        self.act(|w| Ok(w.spend_nonce(RETIRED_KEY, &id.to_bytes()).map(drop)?))?;
        self.0.ring.retire(id)
    }

    /// Lets a separate classical key sign for key `id`: a raw Ed25519 key,
    /// or an uncompressed P-256 point. An Ed25519 key must not be the
    /// Ed25519 half of any key the ring trusts. Only a verifier whose
    /// policy is [`TokenPolicy::InteropAllowed`](crate::TokenPolicy) for
    /// `alg` consults it.
    pub fn allow_interop(
        &self,
        id: KeyId,
        alg: InteropAlg,
        public_key: &[u8],
    ) -> Result<(), Error> {
        let _changing = self
            .0
            .key_changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let allowed = self.0.ring.with_interop(id, alg, public_key)?;
        self.act(|w| {
            let stored = w.record::<SigningKey>(&key(&id.to_bytes())?)?;
            let mut row = stored.ok_or(Error::UnknownKey(id))?;
            match alg {
                InteropAlg::EdDsa => row.eddsa_interop = Some(bytes(public_key)?),
                InteropAlg::Es256 => row.es256_interop = Some(bytes(public_key)?),
            }
            Ok(w.put_record(row)?)
        })?;
        self.0.ring.allow_interop(allowed)
    }
}
