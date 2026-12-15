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

/// The most sessions an App Home follows at once; past it, expired ones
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
    staleness: i64,
    pinned: BTreeMap<KeyId, Arc<HybridVerifyingKey>>,
    state: RwLock<State>,
}

#[derive(Default)]
struct State {
    epoch: u64,
    verified_at: Option<Timestamp>,
    active: BTreeSet<KeyId>,
    retired: BTreeSet<KeyId>,
    revoked: BTreeSet<[u8; 16]>,
    cutoffs: BTreeMap<Box<[u8]>, u64>,
    sessions: BTreeMap<[u8; 16], Admitted>,
}

/// What a stream's later checks need of the token that opened it.
struct Admitted {
    key: KeyId,
    signed_out_by: Box<[u8]>,
    sign_outs: u64,
    until: Timestamp,
}

impl State {
    fn fresh_until(&self, staleness: i64) -> Option<Timestamp> {
        let at = self.verified_at?.unix_micros().saturating_add(staleness);
        Some(Timestamp::from_unix_micros(at))
    }

    fn fresh(&self, staleness: i64, now: Timestamp) -> bool {
        self.fresh_until(staleness).is_some_and(|until| now < until)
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
        let staleness = i64::try_from(policy.max_staleness.as_micros());
        let staleness = staleness.map_err(|_| Error::InvalidConfig)?;
        if pinned.is_empty() || policy.max_staleness <= PUBLISH_INTERVAL {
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
        let issued = delta.issued_at.unix_micros();
        let stale = now.unix_micros() >= issued.saturating_add(self.0.staleness);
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
    /// refuses it if a revocation the cache holds ends it.
    pub(crate) fn admit(
        &self,
        token: &str,
        policy: TokenPolicy,
        audience: &str,
        now: Timestamp,
    ) -> Result<TokenClaims, Error> {
        let token = UnverifiedToken::parse(token)?;
        let kid = token.key_id();
        let key = {
            let state = self.read();
            if !state.fresh(self.0.staleness, now) {
                return Err(Error::RevocationStale);
            }
            if !state.trusts(kid) {
                return Err(Error::UnknownKey(kid));
            }
            self.0
                .pinned
                .get(&kid)
                .cloned()
                .ok_or(Error::UnknownKey(kid))?
        };
        let claims = key.verify(&token, policy, audience, now)?;
        let mut state = self.write();
        let revoked = state.revoked.contains(&claims.session_id)
            || state.cut(claims.signed_out_by(), claims.sign_outs);
        if revoked || !state.trusts(kid) || !state.fresh(self.0.staleness, now) {
            return Err(Error::FamilyRevoked);
        }
        if state.sessions.len() >= REMEMBERED {
            state.sessions.retain(|_, admitted| now < admitted.until);
        }
        if state.sessions.len() >= REMEMBERED && !state.sessions.contains_key(&claims.session_id) {
            return Err(Error::TooManySessions);
        }
        let admitted = state.sessions.entry(claims.session_id).or_insert(Admitted {
            key: kid,
            signed_out_by: claims.signed_out_by().into(),
            sign_outs: claims.sign_outs,
            until: claims.expires_at,
        });
        admitted.until = admitted.until.max(claims.expires_at);
        Ok(claims)
    }

    /// Whether the session `caller` was admitted under still stands: the
    /// cache fresh, and neither its family, its sign-outs nor its key
    /// revoked since.
    pub(crate) fn stands(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        let state = self.read();
        let Some(session) = caller.session_id else {
            return false;
        };
        let Some(admitted) = state.sessions.get(&session) else {
            return false;
        };
        state.fresh(self.0.staleness, now)
            && caller.expires_at.is_some_and(|at| now < at)
            && !state.revoked.contains(&session)
            && !state.cut(&admitted.signed_out_by, admitted.sign_outs)
            && state.trusts(admitted.key)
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
