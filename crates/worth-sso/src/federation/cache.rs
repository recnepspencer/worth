//! An App Home's copy of its identity home's revocations. It trusts only
//! deltas both halves of a pinned key sign, each with a higher epoch than
//! the last, and it admits nothing once its newest verified delta is
//! older than its policy allows.
use super::{
    delta::{RevocationDelta, SignedRevocationDelta},
    PUBLISH_INTERVAL,
};
use crate::{
    claims::TokenClaims, framing::UnverifiedToken, key_id::KeyId, policy::TokenPolicy, Error,
    HybridVerifyingKey,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
    time::Duration,
};
use worth_http::AuthenticatedCaller;
use worth_query_host::Timestamp;

/// The most tokens an App Home follows at once; past it, expired ones
/// are forgotten, and a new one is refused while it stays full.
const REMEMBERED: usize = 65_536;

/// How stale an App Home's revocations may grow before it refuses every
/// token: from the instant the newest delta it verified was issued.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RevocationPolicy {
    pub max_staleness: Duration,
}

impl Default for RevocationPolicy {
    fn default() -> Self {
        Self {
            max_staleness: Duration::from_secs(30),
        }
    }
}

/// Where a cache stands: the epoch it last verified, how long ago that
/// delta was issued, and whether it has stopped admitting.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RevocationHealth {
    pub epoch: u64,
    /// `u64::MAX` before the first delta.
    pub lag_micros: u64,
    pub staleness_breached: bool,
}

/// Revocations an App Home learned from its identity home. Clones share
/// one cache; feed it every delta its watermark stream delivers.
#[derive(Clone)]
pub struct FederatedRevocationCache(Arc<Cache>);

struct Cache {
    staleness: Duration,
    pinned: BTreeMap<KeyId, Arc<HybridVerifyingKey>>,
    state: RwLock<State>,
}

#[derive(Default)]
struct State {
    epoch: u64,
    verified_at: Option<Timestamp>,
    /// The latest instant a verified delta was issued at. A delta drops a
    /// revocation only once the identity home's clock reaches the expiry
    /// of every token it ends, so no token is admitted past this instant,
    /// however far the App Home's clock lags.
    issued_at: Option<Timestamp>,
    active: BTreeSet<KeyId>,
    retired: BTreeSet<KeyId>,
    revoked: BTreeSet<[u8; 16]>,
    cutoffs: BTreeMap<Box<[u8]>, u64>,
    /// Every token admitted, by its session and expiry: what a caller
    /// carries. Tokens of one session that expire at the same instant,
    /// such as the last ones before its refresh lifetime ends, share an
    /// entry, and stand only while every key that signed one is trusted.
    tokens: BTreeMap<([u8; 16], Timestamp), Admitted>,
}

/// What a stream's later checks need of the tokens that opened it.
struct Admitted {
    keys: BTreeSet<KeyId>,
    signed_out_by: Box<[u8]>,
    sign_outs: u64,
}

impl State {
    fn fresh_until(&self, staleness: Duration) -> Option<Timestamp> {
        Some(self.verified_at?.saturating_add_duration(staleness))
    }

    fn fresh(&self, staleness: Duration, now: Timestamp) -> bool {
        self.fresh_until(staleness).is_some_and(|until| now < until)
    }

    /// `now`, or later if a verified delta was issued later.
    fn token_now(&self, now: Timestamp) -> Timestamp {
        self.issued_at.map_or(now, |at| now.max(at))
    }

    fn trusts(&self, key: KeyId) -> bool {
        self.active.contains(&key) && !self.retired.contains(&key)
    }

    fn cut(&self, signed_out_by: &[u8], sign_outs: u64) -> bool {
        self.cutoffs
            .get(signed_out_by)
            .is_some_and(|c| *c > sign_outs)
    }
}

impl FederatedRevocationCache {
    /// Trusts deltas and tokens signed by `pinned`, the identity home's
    /// keys, while a delta names them active. `policy.max_staleness` must
    /// exceed the identity home's publish interval.
    pub fn new(
        pinned: impl IntoIterator<Item = HybridVerifyingKey>,
        policy: RevocationPolicy,
    ) -> Result<Self, Error> {
        let pinned: BTreeMap<_, _> = (pinned.into_iter())
            .map(|key| (key.key_id(), Arc::new(key)))
            .collect();
        let staleness = policy.max_staleness;
        let whole = Timestamp::whole_micros(staleness).ok();
        if whole
            .and_then(|micros| i64::try_from(micros).ok())
            .is_none()
            || pinned.is_empty()
            || staleness <= PUBLISH_INTERVAL
        {
            return Err(Error::InvalidConfig);
        }
        Ok(Self(Arc::new(Cache {
            staleness,
            pinned,
            state: RwLock::default(),
        })))
    }

    /// Verifies `delta` at `now` and, if it holds, replaces what this
    /// cache knows. Refused, and nothing changes, when either signature
    /// fails, its signer is not pinned or was retired, its epoch is not
    /// above the last one, or it was issued `max_staleness` ago or more.
    pub fn apply(
        &self,
        delta: &SignedRevocationDelta,
        now: Timestamp,
    ) -> Result<RevocationHealth, Error> {
        let signer = delta.signer()?;
        let key = self.0.pinned.get(&signer).ok_or(Error::DeltaRefused)?;
        let delta = delta.open(key)?;
        let mut state = self.write();
        let stale = (delta.issued_at)
            .saturating_add_duration(self.0.staleness)
            .is_expired_at(now);
        let signer_trusted = !state.retired.contains(&signer)
            && delta.active_kids.contains(&signer)
            && !delta.retired_kids.contains(&signer);
        if delta.epoch <= state.epoch || stale || !signer_trusted {
            return Err(Error::DeltaRefused);
        }
        let RevocationDelta {
            epoch,
            revoked_families,
            deactivated_principals,
            active_kids,
            retired_kids,
            issued_at,
        } = delta;
        state.epoch = epoch;
        state.verified_at = Some(issued_at.min(now));
        state.issued_at = Some(state.issued_at.map_or(issued_at, |at| at.max(issued_at)));
        state.retired.extend(retired_kids);
        state.active = active_kids.into_iter().collect();
        state.revoked = revoked_families.into_iter().collect();
        state.cutoffs = (deactivated_principals.into_iter())
            .map(|c| (c.principal_key, c.sign_outs))
            .collect();
        Ok(self.health_of(&state, now))
    }

    pub fn health(&self, now: Timestamp) -> RevocationHealth {
        self.health_of(&self.read(), now)
    }

    /// The instant this cache stops admitting unless a newer delta
    /// arrives; `None` before the first.
    pub fn fresh_until(&self) -> Option<Timestamp> {
        self.read().fresh_until(self.0.staleness)
    }

    fn health_of(&self, state: &State, now: Timestamp) -> RevocationHealth {
        let lag = state.verified_at.map_or(u64::MAX, |at| {
            u64::try_from(now.unix_micros().saturating_sub(at.unix_micros())).unwrap_or(0)
        });
        RevocationHealth {
            epoch: state.epoch,
            lag_micros: lag,
            staleness_breached: !state.fresh(self.0.staleness, now),
        }
    }

    /// Verifies `token` against the pinned keys a fresh delta trusts, and
    /// refuses it if a revocation the cache holds ends it. Its expiry is
    /// judged at the later of `now` and the newest delta's issue.
    pub(crate) fn admit(
        &self,
        token: &str,
        policy: TokenPolicy,
        audience: &str,
        now: Timestamp,
    ) -> Result<TokenClaims, Error> {
        let token = UnverifiedToken::parse(token)?;
        let kid = token.key_id();
        let (key, token_now) = {
            let state = self.read();
            if !state.fresh(self.0.staleness, now) {
                return Err(Error::RevocationStale);
            }
            if !state.trusts(kid) {
                return Err(Error::UnknownKey(kid));
            }
            let key = self.0.pinned.get(&kid).cloned();
            (key.ok_or(Error::UnknownKey(kid))?, state.token_now(now))
        };
        let claims = key.verify(&token, policy, audience, token_now)?;
        let mut state = self.write();
        let token_now = state.token_now(now);
        if token_now >= claims.expires_at {
            return Err(Error::Expired);
        }
        let revoked = state.revoked.contains(&claims.session_id)
            || state.cut(claims.signed_out_by(), claims.sign_outs);
        if revoked || !state.trusts(kid) || !state.fresh(self.0.staleness, now) {
            return Err(Error::FamilyRevoked);
        }
        let entry = (claims.session_id, claims.expires_at);
        if state.tokens.len() >= REMEMBERED {
            state.tokens.retain(|(_, until), _| token_now < *until);
        }
        if state.tokens.len() >= REMEMBERED && !state.tokens.contains_key(&entry) {
            return Err(Error::TooManySessions);
        }
        let admitted = state.tokens.entry(entry).or_insert_with(|| Admitted {
            keys: BTreeSet::new(),
            signed_out_by: claims.signed_out_by().into(),
            sign_outs: claims.sign_outs,
        });
        admitted.keys.insert(kid);
        Ok(claims)
    }

    /// Whether the token `caller` was admitted under still stands: the
    /// cache fresh, the token unexpired, and neither its family, its
    /// sign-outs nor the key that signed it revoked since.
    pub(crate) fn stands(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        let state = self.read();
        let (Some(session), Some(until)) = (caller.session_id, caller.expires_at) else {
            return false;
        };
        let Some(admitted) = state.tokens.get(&(session, until)) else {
            return false;
        };
        state.fresh(self.0.staleness, now)
            && state.token_now(now) < until
            && !state.revoked.contains(&session)
            && !state.cut(&admitted.signed_out_by, admitted.sign_outs)
            && admitted.keys.iter().all(|key| state.trusts(*key))
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.0.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.0.state.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for FederatedRevocationCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.read();
        f.debug_struct("FederatedRevocationCache")
            .field("epoch", &state.epoch)
            .field("verified_at", &state.verified_at)
            .finish_non_exhaustive()
    }
}
