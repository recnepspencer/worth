//! The signing keys the identity home keeps: every key sealed under its
//! custody, the ring's membership in a record, and each retirement as a
//! program nonce. Every change to the ring is decided in the attempt that
//! records it, and every answer the ring gives reads those records, so no
//! handle on the home ever trusts a key the home retired.
use super::{
    ledger::{NonceReader, RecordReader},
    program::IdentityStore,
    records::{bytes, key, KeyRing, SigningKey, RETIRED_KEY},
    watermark::{heartbeat_temporal, PublishWatermark, WATERMARK_HEARTBEAT, WATERMARK_TRIGGER},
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
use worth_query_decl::lowering::{SecretEnvelope, TableId};
use worth_query_decl::{EntityId, InlineBytes};
use worth_query_host::{Draft, Home, HomeId, KeyProvider, KmsScope, Run, Tick};
use worth_query_ops::{OpsDraftAdvancedExt, OpsDraftExt, OpsSessionExt, Temporal};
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
            interop: BTreeMap::new(),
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
const RING: u64 = 0;

/// The id a record stores. Only this module writes one, always 32 bytes.
fn id_of(stored: &InlineBytes<32>) -> KeyId {
    KeyId::new(stored.as_bytes().try_into().unwrap_or_default())
}

/// The classical keys a key's record allows to sign for it, keyed by each
/// algorithm's explicit wire bit.
type Interop = BTreeMap<u8, InlineBytes<65>>;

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
    pub(super) fn keys<L>(&self, ledger: &mut L) -> Result<Keys, Error>
    where
        L: RecordReader<KeyRing> + RecordReader<SigningKey> + NonceReader,
    {
        let ring: Option<KeyRing> = ledger.read_rec(&RING)?;
        let ring = ring.ok_or(Error::UnknownKey(KeyId::new([0; 32])))?;
        let (mut active, mut verifying, mut retired) = (None, BTreeMap::new(), BTreeSet::new());
        for id in &ring.keys {
            // A restore can rewind the active slot past a later retirement.
            if ledger.spent(RETIRED_KEY, id.as_bytes())? {
                retired.insert(id_of(id));
                continue;
            }
            let row: Option<SigningKey> = ledger.read_rec(&key(id.as_bytes())?)?;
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
        let interop = row.interop.clone();
        let known = self.read().get(&id).cloned();
        if let Some(opened) = known.as_ref().filter(|o| o.interop == interop) {
            return Ok(opened.clone());
        }
        let signing = match known {
            Some(opened) => opened.signing,
            None => Arc::new(self.custody.open(row)?),
        };
        let mut verifying = signing.verifying_key().clone();
        for (&bit, public) in &interop {
            let alg = InteropAlg::from_wire_bit(bit).ok_or(Error::AlgorithmRefused)?;
            verifying = verifying.with_interop(alg, public.as_bytes())?;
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
            interop: BTreeMap::new(),
        };
        let mut known = self.opened.write().unwrap_or_else(PoisonError::into_inner);
        known.insert(opened.signing.key_id(), opened);
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<KeyId, Opened>> {
        self.opened.read().unwrap_or_else(PoisonError::into_inner)
    }
}

#[worth_query_host::action(name = "worth.sso.init_key_ring", writes(SigningKey, KeyRing))]
pub(crate) fn init_key_ring(
    w: &mut Draft<'_, IdentityStore, InitKeyRing>,
    key_id: InlineBytes<32>,
    seeds: SecretEnvelope,
) -> Result<(), Error> {
    if w.record::<KeyRing>(&RING)?.is_none() {
        w.put_record(SigningKey {
            key: key_id.clone(),
            seeds,
            interop: BTreeMap::new(),
        })?;
        w.put_record(KeyRing {
            slot: 0,
            active: key_id.clone(),
            keys: BTreeSet::from([key_id]),
        })?;
        w.schedule::<PublishWatermark>(WATERMARK_HEARTBEAT, heartbeat_temporal())?;
    }
    Ok(())
}

#[worth_query_host::action(name = "worth.sso.rotate_signing_key", writes(SigningKey, KeyRing))]
pub(crate) fn rotate_signing_key_action(
    w: &mut Draft<'_, IdentityStore, RotateSigningKeyAction>,
    key_id: InlineBytes<32>,
    seeds: SecretEnvelope,
) -> Result<KeyId, Error> {
    let next_id = id_of(&key_id);
    let stored = w.record::<KeyRing>(&RING)?;
    let mut ring = stored.ok_or(Error::UnknownKey(next_id))?;
    if !ring.keys.insert(key_id.clone()) {
        return Err(Error::KeyAlreadyKnown(next_id));
    }
    let replaced = std::mem::replace(&mut ring.active, key_id.clone());
    w.put_record(SigningKey {
        key: key_id,
        seeds,
        interop: BTreeMap::new(),
    })?;
    w.put_record(ring)?;
    Ok(id_of(&replaced))
}

#[worth_query_host::action(name = "worth.sso.retire_signing_key", writes(KeyRing))]
pub(crate) fn retire_signing_key_action(
    w: &mut Draft<'_, IdentityStore, RetireSigningKeyAction>,
    key_id: InlineBytes<32>,
) -> Result<(), Error> {
    let id = id_of(&key_id);
    let ring = w.record::<KeyRing>(&RING)?.ok_or(Error::UnknownKey(id))?;
    if ring.active == key_id {
        return Err(Error::ActiveKeyCannotRetire);
    }
    if !ring.keys.contains(&key_id) {
        return Err(Error::UnknownKey(id));
    }
    if w.spend_nonce(RETIRED_KEY, key_id.as_bytes())? {
        w.schedule::<PublishWatermark>(WATERMARK_TRIGGER, Temporal::AtOrAfter(Tick::ZERO))?;
    }
    Ok(())
}

#[worth_query_host::action(
    name = "worth.sso.allow_interop",
    reads(KeyRing),
    writes(SigningKey),
    with = KeyCustody
)]
pub(crate) fn allow_interop_action(
    w: &mut Draft<'_, IdentityStore, AllowInteropAction>,
    custody: &KeyCustody,
    key_id: InlineBytes<32>,
    wire_bit: u8,
    public_key: InlineBytes<65>,
) -> Result<(), Error> {
    let alg = InteropAlg::from_wire_bit(wire_bit).ok_or(Error::AlgorithmRefused)?;
    let desc = alg.descriptor();
    let id = id_of(&key_id);
    let keys = Unsealed::new(custody.clone()).keys(w)?;
    let trusted = keys.verifying(id)?;
    let aliased = |k: &Arc<HybridVerifyingKey>| k.ed25519() == public_key.as_bytes();
    if desc.aliases_hybrid_ed25519 && keys.verifying.values().any(aliased) {
        return Err(Error::InteropKeyReused);
    }
    HybridVerifyingKey::clone(&trusted).with_interop(alg, public_key.as_bytes())?;
    let stored = w.record::<SigningKey>(&key(key_id.as_bytes())?)?;
    let mut row = stored.ok_or(Error::UnknownKey(id))?;
    row.interop.insert(desc.wire_bit, public_key);
    Ok(w.put_record(row)?)
}

/// The ring `home` keeps, created with one new key when it keeps none,
/// and the keys it unsealed. Every key it trusts is unsealed here, so a
/// custody that cannot open one refuses the open.
pub(super) fn open_ring(
    home: &Home<IdentityStore>,
    service: EntityId,
    custody: &KeyCustody,
) -> Result<(HybridKeyRing, Arc<Unsealed>), Error> {
    let session = home.session(service)?;
    if session.record::<KeyRing>(&RING)?.is_none() {
        let (_, row) = custody.create()?;
        session
            .act(Run::fresh(InitKeyRing {
                key_id: row.key,
                seeds: row.seeds,
            }))?
            .executed()?;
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
        let replaced = self
            .session()?
            .act(Run::fresh(RotateSigningKeyAction {
                key_id: row.key,
                seeds: row.seeds,
            }))?
            .executed()?
            .0;
        self.0.unsealed.remember(next);
        Ok(replaced)
    }

    /// Ends a retiring key's trust for good, here and in every ring this
    /// home reopens. Retiring it again changes nothing.
    pub fn retire_signing_key(&self, id: KeyId) -> Result<(), Error> {
        let key_id = bytes::<32>(&id.to_bytes())?;
        self.session()?
            .act(Run::fresh(RetireSigningKeyAction { key_id }))?
            .executed()?;
        Ok(())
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
        self.session()?
            .act(Run::fresh(AllowInteropAction {
                key_id: bytes(&id.to_bytes())?,
                wire_bit: alg.descriptor().wire_bit,
                public_key: bytes(public_key)?,
            }))?
            .executed()?;
        Ok(())
    }
}
