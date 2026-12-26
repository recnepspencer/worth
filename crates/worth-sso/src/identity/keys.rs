//! The signing keys the identity home keeps: every key sealed under its
//! custody, the ring's membership in a record, and each retirement as a
//! program nonce. Every change to the ring is decided in the attempt that
//! records it, and every answer the ring gives reads those records, so no
//! handle on the home ever trusts a key the home retired.
use super::{
    act,
    ledger::{Ledger, Writer},
    program::{IdentityStore, PublishWatermark, Record},
    records::{bytes, key, KeyRing, SigningKey, RETIRED_KEY},
    watermark::{heartbeat_temporal, WATERMARK_HEARTBEAT},
    IdentityHome,
};
use crate::{
    key_id::KeyId,
    keys::{HybridSigningKey, HybridVerifyingKey},
    policy::InteropAlg,
    ring::{HybridKeyRing, Keys},
    Error,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, PoisonError, RwLock},
};
use worth_query_decl::InlineBytes;
use worth_query_host::{
    Draft, EntityId, Home, HomeId, KeyProvider, KmsScope, PrincipalId, TableId, Value,
};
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

/// The classical keys a key's record allows to sign for it.
type Interop = (Option<InlineBytes<32>>, Option<InlineBytes<65>>);

/// One unsealed key, and its verifying key with the interop keys its
/// record allowed when it was read.
#[derive(Clone)]
struct Opened {
    signing: Arc<HybridSigningKey>,
    verifying: Arc<HybridVerifyingKey>,
    interop: Interop,
}

/// Every key this home unsealed, by id. A key's seeds never change, so a
/// key unsealed once serves every later read without its custody; which
/// keys the ring holds, and how far each has moved, is read from the
/// records every time.
pub(super) struct Unsealed {
    custody: KeyCustody,
    opened: RwLock<BTreeMap<KeyId, Opened>>,
}

impl Unsealed {
    pub(super) fn new(custody: KeyCustody) -> Self {
        Self {
            custody,
            opened: RwLock::default(),
        }
    }

    /// The ring as `ledger` reads it.
    pub(super) fn keys(&self, ledger: &mut impl Ledger) -> Result<Keys, Error> {
        let ring = ledger.read::<KeyRing>(&RING)?;
        let ring = ring.ok_or(Error::UnknownKey(KeyId::new([0; 32])))?;
        let (mut active, mut verifying, mut retired) = (None, BTreeMap::new(), BTreeSet::new());
        for id in &ring.keys {
            // A restore can rewind the active slot past a later retirement.
            if ledger.spent(RETIRED_KEY, id.as_bytes())? {
                retired.insert(id_of(id));
                continue;
            }
            let row = ledger.read::<SigningKey>(&key(id.as_bytes())?)?;
            let opened = self.open(&row.ok_or_else(|| Error::UnknownKey(id_of(id)))?)?;
            if *id == ring.active {
                active = Some(opened.signing);
            }
            verifying.insert(id_of(id), opened.verifying);
        }
        Ok(Keys {
            active: active.ok_or_else(|| Error::UnknownKey(id_of(&ring.active)))?,
            verifying,
            retired,
        })
    }

    /// The key `row` stores, unsealed at most once.
    fn open(&self, row: &SigningKey) -> Result<Opened, Error> {
        let id = id_of(&row.key);
        let interop = (row.eddsa_interop.clone(), row.es256_interop.clone());
        let known = self.read().get(&id).cloned();
        if let Some(opened) = known.as_ref().filter(|o| o.interop == interop) {
            return Ok(opened.clone());
        }
        let signing = match known {
            Some(opened) => opened.signing,
            None => Arc::new(self.custody.open(row)?),
        };
        let mut verifying = signing.verifying_key().clone();
        let stored = [
            (InteropAlg::EdDsa, interop.0.as_ref().map(|k| k.as_bytes())),
            (InteropAlg::Es256, interop.1.as_ref().map(|k| k.as_bytes())),
        ];
        for (alg, public) in stored {
            if let Some(public) = public {
                verifying = verifying.with_interop(alg, public)?;
            }
        }
        let opened = Opened {
            signing,
            verifying: Arc::new(verifying),
            interop,
        };
        let mut known = self.opened.write().unwrap_or_else(PoisonError::into_inner);
        known.insert(id, opened.clone());
        Ok(opened)
    }

    /// Keeps `key`, just sealed into a record with no interop keys.
    fn remember(&self, key: HybridSigningKey) {
        let verifying = Arc::new(key.verifying_key().clone());
        let opened = Opened {
            signing: Arc::new(key),
            verifying,
            interop: (None, None),
        };
        let mut known = self.opened.write().unwrap_or_else(PoisonError::into_inner);
        known.insert(opened.signing.key_id(), opened);
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<KeyId, Opened>> {
        self.opened.read().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Stores the first key, the ring of it, and the periodic watermark heartbeat.
fn create(w: &mut Draft<'_, IdentityStore, Record>, row: &SigningKey) -> Result<(), Error> {
    if w.record::<KeyRing>(&RING)?.is_none() {
        w.put_record(row.clone())?;
        w.put_record(KeyRing {
            slot: 0,
            active: row.key.clone(),
            keys: BTreeSet::from([row.key.clone()]),
        })?;
        w.schedule::<PublishWatermark>(WATERMARK_HEARTBEAT, heartbeat_temporal())?;
    }
    Ok(())
}

/// The ring `home` keeps, created with one new key when it keeps none,
/// and the keys it unsealed. Every key it trusts is unsealed here, so a
/// custody that cannot open one refuses the open.
pub(super) fn open_ring(
    home: &Home<IdentityStore>,
    service: PrincipalId,
    custody: &KeyCustody,
) -> Result<(HybridKeyRing, Arc<Unsealed>), Error> {
    let session = home.session(service)?;
    if session.record::<KeyRing>(&RING)?.is_none() {
        let (_, row) = custody.create()?;
        act(&session, |w| create(w, &row))?;
    }
    let unsealed = Arc::new(Unsealed::new(custody.clone()));
    let (home, reader) = (home.clone(), unsealed.clone());
    let ring = HybridKeyRing::new(move || reader.keys(&mut home.session(service)?));
    ring.keys()?;
    Ok((ring, unsealed))
}

impl IdentityHome {
    /// Signs with a new key from now on, sealed under this home's custody,
    /// and returns the key it replaces, which keeps verifying until it is
    /// retired.
    pub fn rotate_signing_key(&self) -> Result<KeyId, Error> {
        let (next, row) = self.0.custody.create()?;
        let replaced = self.act(|w| {
            let stored = w.record::<KeyRing>(&RING)?;
            let mut ring = stored.ok_or_else(|| Error::UnknownKey(next.key_id()))?;
            if !ring.keys.insert(row.key.clone()) {
                return Err(Error::KeyAlreadyKnown(next.key_id()));
            }
            let replaced = std::mem::replace(&mut ring.active, row.key.clone());
            w.put_record(row.clone())?;
            w.put_record(ring)?;
            Ok(id_of(&replaced))
        })?;
        self.0.unsealed.remember(next);
        Ok(replaced)
    }

    /// Ends a retiring key's trust for good, here and in every ring this
    /// home reopens. Retiring it again changes nothing.
    pub fn retire_signing_key(&self, id: KeyId) -> Result<(), Error> {
        let stored = bytes::<32>(&id.to_bytes())?;
        self.act(|w| {
            let ring = w.record::<KeyRing>(&RING)?.ok_or(Error::UnknownKey(id))?;
            if ring.active == stored {
                return Err(Error::ActiveKeyCannotRetire);
            }
            if !ring.keys.contains(&stored) {
                return Err(Error::UnknownKey(id));
            }
            if w.spend_nonce(RETIRED_KEY, &id.to_bytes())? {
                w.trigger_watermark()?;
            }
            Ok(())
        })
    }

    /// Lets a separate classical key sign for key `id`: a raw Ed25519 key,
    /// or an uncompressed P-256 point. An Ed25519 key must not be the
    /// Ed25519 half of any key the ring trusts, or a classical signature
    /// would pass as half of a hybrid one. Only a verifier whose policy is
    /// [`TokenPolicy::InteropAllowed`](crate::TokenPolicy) for `alg`
    /// consults it.
    pub fn allow_interop(
        &self,
        id: KeyId,
        alg: InteropAlg,
        public_key: &[u8],
    ) -> Result<(), Error> {
        self.act(|w| {
            let keys = self.0.unsealed.keys(w)?;
            let trusted = keys.verifying(id)?;
            let aliased = |key: &Arc<HybridVerifyingKey>| key.ed25519() == public_key;
            if alg == InteropAlg::EdDsa && keys.verifying.values().any(aliased) {
                return Err(Error::InteropKeyReused);
            }
            HybridVerifyingKey::clone(&trusted).with_interop(alg, public_key)?;
            let stored = w.record::<SigningKey>(&key(&id.to_bytes())?)?;
            let mut row = stored.ok_or(Error::UnknownKey(id))?;
            match alg {
                InteropAlg::EdDsa => row.eddsa_interop = Some(bytes(public_key)?),
                InteropAlg::Es256 => row.es256_interop = Some(bytes(public_key)?),
            }
            Ok(w.put_record(row)?)
        })
    }
}
