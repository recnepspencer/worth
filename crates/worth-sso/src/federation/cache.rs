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
    HybridVerifyingKey, PrincipalCutoff,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
    time::Duration,
};
use worth_http::{AuthenticatedCaller, CredentialStanding};
use worth_query_host::Timestamp;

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

struct PendingEpoch {
    epoch: u64,
    page_count: u32,
    issued_at: Timestamp,
    active: BTreeSet<KeyId>,
    retired: BTreeSet<KeyId>,
    pages: BTreeMap<u32, (Vec<[u8; 16]>, Vec<PrincipalCutoff>)>,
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
    pending: Option<PendingEpoch>,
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

    /// Whether login `session`, signed as `standing` tells, still stands:
    /// neither it, its sign-outs nor its signing key revoked. What the
    /// identity home reads from its own records an App Home reads here.
    fn stands(&self, session: &[u8; 16], standing: &CredentialStanding) -> bool {
        let cut = self.cutoffs.get(&standing.signed_out_by);
        !self.revoked.contains(session)
            && cut.is_none_or(|c| *c <= standing.sign_outs)
            && self.trusts(KeyId::new(standing.key_id))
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

    /// Verifies single-page `delta` at `now` and, if it holds, replaces what
    /// this cache knows. Use [`Self::apply_page`] for multi-page epochs.
    pub fn apply(
        &self,
        delta: &SignedRevocationDelta,
        now: Timestamp,
    ) -> Result<RevocationHealth, Error> {
        self.apply_page(delta, now)?.ok_or(Error::DeltaRefused)
    }

    /// Verifies one signed delta page at `now`. Single-page epochs commit
    /// immediately (`Ok(Some(health))`); multi-page epochs stage verified
    /// pages and commit atomically once every page `0..page_count` arrives.
    pub fn apply_page(
        &self,
        delta: &SignedRevocationDelta,
        now: Timestamp,
    ) -> Result<Option<RevocationHealth>, Error> {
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
        if delta.epoch <= state.epoch
            || delta.page_count == 0
            || delta.page >= delta.page_count
            || stale
            || !signer_trusted
        {
            return Err(Error::DeltaRefused);
        }
        let RevocationDelta {
            epoch,
            page,
            page_count,
            revoked_families,
            deactivated_principals,
            active_kids,
            retired_kids,
            issued_at,
        } = delta;
        let active: BTreeSet<_> = active_kids.into_iter().collect();
        let retired: BTreeSet<_> = retired_kids.into_iter().collect();
        if page_count == 1 {
            if state.pending.as_ref().is_some_and(|p| p.epoch <= epoch) {
                state.pending = None;
            }
            Self::install(
                &mut state,
                (epoch, issued_at, now),
                (active, retired),
                (revoked_families, deactivated_principals),
            );
            return Ok(Some(self.health_of(&state, now)));
        }
        let reset = state.pending.as_ref().is_none_or(|p| p.epoch < epoch);
        if reset {
            state.pending = Some(PendingEpoch {
                epoch,
                page_count,
                issued_at,
                active: active.clone(),
                retired: retired.clone(),
                pages: BTreeMap::new(),
            });
        }
        let Some(pending) = state.pending.as_mut() else {
            return Err(Error::DeltaRefused);
        };
        if pending.epoch != epoch
            || pending.page_count != page_count
            || pending.issued_at != issued_at
            || pending.active != active
            || pending.retired != retired
        {
            return Err(Error::DeltaRefused);
        }
        pending
            .pages
            .insert(page, (revoked_families, deactivated_principals));
        if pending.pages.len() != usize::try_from(page_count).unwrap_or(usize::MAX) {
            return Ok(None);
        }
        let Some(done) = state.pending.take() else {
            return Err(Error::DeltaRefused);
        };
        let mut all_families = Vec::new();
        let mut all_cutoffs = Vec::new();
        for (_, (families, cutoffs)) in done.pages {
            all_families.extend(families);
            all_cutoffs.extend(cutoffs);
        }
        Self::install(
            &mut state,
            (done.epoch, done.issued_at, now),
            (done.active, done.retired),
            (all_families, all_cutoffs),
        );
        Ok(Some(self.health_of(&state, now)))
    }

    /// Page indices still needed to complete an in-progress multi-page epoch.
    pub fn missing_pages(&self) -> Vec<u32> {
        let state = self.read();
        let Some(pending) = &state.pending else {
            return Vec::new();
        };
        (0..pending.page_count)
            .filter(|page| !pending.pages.contains_key(page))
            .collect()
    }

    fn install(
        state: &mut State,
        timing: (u64, Timestamp, Timestamp),
        keys: (BTreeSet<KeyId>, BTreeSet<KeyId>),
        entries: (Vec<[u8; 16]>, Vec<crate::PrincipalCutoff>),
    ) {
        let (epoch, issued_at, now) = timing;
        let (active, retired) = keys;
        let (revoked_families, deactivated_principals) = entries;
        state.epoch = epoch;
        state.verified_at = Some(issued_at.min(now));
        state.issued_at = Some(state.issued_at.map_or(issued_at, |at| at.max(issued_at)));
        state.retired.extend(retired);
        state.active = active;
        state.revoked = revoked_families.into_iter().collect();
        state.cutoffs = deactivated_principals
            .into_iter()
            .map(|c| (c.principal_key, c.sign_outs))
            .collect();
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
    /// judged at the later of `now` and the newest delta's issue. Answers
    /// the claims and what [`Self::stands`] judges later, and changes nothing.
    pub(crate) fn admit(
        &self,
        token: &str,
        policy: TokenPolicy,
        audience: &str,
        now: Timestamp,
    ) -> Result<(TokenClaims, CredentialStanding), Error> {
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
        let state = self.read();
        if state.token_now(now) >= claims.expires_at {
            return Err(Error::Expired);
        }
        let standing = CredentialStanding {
            key_id: kid.to_bytes(),
            signed_out_by: claims.signed_out_by().into(),
            sign_outs: claims.sign_outs,
        };
        if !state.stands(&claims.session_id, &standing) || !state.fresh(self.0.staleness, now) {
            return Err(Error::FamilyRevoked);
        }
        Ok((claims, standing))
    }

    /// Whether the token `caller` was admitted under still stands: the
    /// cache fresh, the token unexpired, and neither its family, its
    /// sign-outs nor the key that signed it revoked since. The caller
    /// carries what its admission verified, so the cache keeps no token.
    pub(crate) fn stands(&self, caller: &AuthenticatedCaller, now: Timestamp) -> bool {
        let state = self.read();
        let (Some(session), Some(standing)) = (&caller.session_id, &caller.standing) else {
            return false;
        };
        state.fresh(self.0.staleness, now)
            && caller.is_unexpired(state.token_now(now))
            && state.stands(session, standing)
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
