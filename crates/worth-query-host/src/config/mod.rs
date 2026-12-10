//! How a home opens: its identity, clock, worker policy, page cache, live
//! delivery bounds, history retention, cursor key, step-up policy and how
//! branches not yet reconciled to the program's row rules are treated.
//! One configuration for every [`Media`](worth_store::Media): a RAM home
//! and a directory home differ only in the media they open on.

use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_authz::{Ability, AuthChallengePolicy, FreshAuthIssuer};
use worth_exec::ExecutionRequestPolicy;
use worth_id::HomeId;
use worth_query_decl::WorthAction;
use worth_relational::RolloutPosture;
use worth_store::{SharedCachePool, StorageBudgetEnvelope};
use worth_value::{Clock, KeyProvider, SystemClock};

use crate::memo::MemoBudget;
use crate::Error;

/// The configuration a [`Home`](crate::Home) opens with.
#[derive(Clone)]
pub struct HomeConfig {
    pub(crate) home: HomeId,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) workers: ExecutionRequestPolicy,
    pub(crate) budget: StorageBudgetEnvelope,
    pub(crate) cache_pool: Option<SharedCachePool>,
    pub(crate) live_capacity: NonZeroUsize,
    pub(crate) change_bytes: u64,
    pub(crate) recent_steps: usize,
    pub(crate) fresh_auth: Option<AuthChallengePolicy>,
    pub(crate) actions: Vec<(&'static str, AuthChallengePolicy)>,
    pub(crate) cursor_key: Option<[u8; 32]>,
    pub(crate) transitions: Option<Ability>,
    pub(crate) memo_budget: MemoBudget,
    pub(crate) rollout: RolloutPosture,
}

const MIB: u64 = 1 << 20;
const LIVE_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(255);
const DESKTOP_WORKERS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1);
const SERVER_WORKERS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(7);
const SERVER_LIVE_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1023);

impl HomeConfig {
    /// A home reading time only from `clock`: serial work and the default
    /// page-cache envelope. It issues no pagination cursor until it is
    /// given a secret key: [`HomeConfig::cursor_key`], or one drawn from a
    /// key provider with [`HomeConfig::random_cursor_key`].
    pub fn new(home: HomeId, clock: Arc<dyn Clock>) -> Self {
        Self {
            home,
            clock,
            workers: ExecutionRequestPolicy::Serial,
            budget: StorageBudgetEnvelope::default(),
            cache_pool: None,
            live_capacity: LIVE_CAPACITY,
            change_bytes: MIB,
            recent_steps: 256,
            fresh_auth: None,
            actions: Vec::new(),
            cursor_key: None,
            transitions: None,
            memo_budget: MemoBudget::default(),
            rollout: RolloutPosture::default(),
        }
    }

    /// One user's desktop document home: the OS clock, two workers and a
    /// 64 MiB page cache that fills lazily up to its ceiling.
    pub fn desktop_default(home: HomeId) -> Self {
        Self::new(home, Arc::new(SystemClock::new()))
            .workers(ExecutionRequestPolicy::Automatic(DESKTOP_WORKERS))
    }

    /// A multi-tenant server home: the OS clock, eight workers, a 512 MiB
    /// page cache that fills lazily up to its ceiling, and `cursor_secret`
    /// authenticating every pagination cursor the home issues.
    pub fn server_default(home: HomeId, cursor_secret: [u8; 32]) -> Self {
        // The envelope is consistent (the cache holds a page per shard, and
        // pinned plus dirty fit in it), so the default is never taken.
        let budget = StorageBudgetEnvelope::new(512 * MIB, 64 * MIB, 128 * MIB, 32 * MIB)
            .unwrap_or_default();
        Self::new(home, Arc::new(SystemClock::new()))
            .workers(ExecutionRequestPolicy::Automatic(SERVER_WORKERS))
            .storage_budget(budget)
            .live_capacity(SERVER_LIVE_CAPACITY)
            .cursor_key(cursor_secret)
    }

    /// The cursor secret, refused when the home was given none.
    pub(crate) fn cursor_secret(&self) -> Result<&[u8; 32], Error> {
        self.cursor_key.as_ref().ok_or(Error::Unsupported {
            item: "cursor",
            why: "the home has no cursor key; configure HomeConfig::cursor_key",
        })
    }

    #[must_use]
    pub fn workers(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.workers = policy;
        self
    }

    /// The page-cache ceiling; pages are cached lazily up to it.
    #[must_use]
    pub fn storage_budget(mut self, budget: StorageBudgetEnvelope) -> Self {
        self.budget = budget;
        self
    }

    /// Caches pages in `pool`, shared with every other home given it, so
    /// many homes of one process stay within one budget.
    #[must_use]
    pub fn cache_pool(mut self, pool: SharedCachePool) -> Self {
        self.cache_pool = Some(pool);
        self
    }

    /// How many unread commits one live subscription retains.
    #[must_use]
    pub fn live_capacity(mut self, capacity: NonZeroUsize) -> Self {
        self.live_capacity = capacity;
        self
    }

    /// How many bytes of undelivered change deltas one change stream holds
    /// before it reports itself lagged.
    #[must_use]
    pub fn change_window_bytes(mut self, bytes: u64) -> Self {
        self.change_bytes = bytes;
        self
    }

    /// `RecentSteps(n)`: how many history steps behind the active head an
    /// abandoned redo future is kept before it is truncated.
    #[must_use]
    pub fn recent_steps(mut self, steps: usize) -> Self {
        self.recent_steps = steps;
        self
    }

    /// The step-up policy secret reveals and protected actions demand; it
    /// should trust exactly the home's [`FreshAuthIssuer`](crate::FreshAuthIssuer).
    #[must_use]
    pub fn fresh_auth(mut self, policy: AuthChallengePolicy) -> Self {
        self.fresh_auth = Some(policy);
        self
    }

    /// Binds the step-up action `W` declares to `issuer`: the declaration
    /// bounds a proof's age and reuse, the installation names whose proofs
    /// count. A protected action left unbound refuses every proof.
    #[must_use]
    pub fn action_issuer<W: WorthAction, A>(mut self, issuer: &FreshAuthIssuer<A>) -> Self {
        if let Some(declared) = W::ACTION.fresh_auth_policy() {
            let name = W::ACTION.name();
            self.actions.retain(|(bound, _)| *bound != name);
            self.actions.push((name, declared.trusting(issuer)));
        }
        self
    }

    /// The step-up policy `action` demands, bound to the home's issuer.
    pub(crate) fn action_policy(&self, action: &str) -> Option<&AuthChallengePolicy> {
        (self.actions.iter()).find_map(|(name, policy)| (*name == action).then_some(policy))
    }

    /// The secret that authenticates pagination cursors; keep it to have
    /// cursors survive a reopen.
    #[must_use]
    pub fn cursor_key(mut self, key: [u8; 32]) -> Self {
        self.cursor_key = Some(key);
        self
    }

    /// A cursor secret drawn from `keys`' randomness: cursors die with this
    /// configuration.
    pub fn random_cursor_key(mut self, keys: &dyn KeyProvider) -> Result<Self, Error> {
        let mut key = [0; 32];
        keys.fill_random(&mut key)?;
        self.cursor_key = Some(key);
        Ok(self)
    }

    /// Declares the capability a program transition demands on its branch.
    #[must_use]
    pub fn program_transitions(mut self, ability: Ability) -> Self {
        self.transitions = Some(ability);
        self
    }

    /// How many memoized outputs the home keeps resident.
    #[must_use]
    pub fn memo_budget(mut self, budget: MemoBudget) -> Self {
        self.memo_budget = budget;
        self
    }

    /// How a branch whose rows were last checked against another rule set
    /// is treated until it is reconciled; `Ratchet` by default.
    #[must_use]
    pub fn rollout(mut self, posture: RolloutPosture) -> Self {
        self.rollout = posture;
        self
    }

    /// The home's clock.
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub(crate) fn relational(&self) -> worth_relational::HomeConfig {
        worth_relational::HomeConfig::new(self.home, self.clock.clone())
            .workers(self.workers)
            .cache_pool(
                self.cache_pool
                    .clone()
                    .unwrap_or_else(|| SharedCachePool::new(self.budget)),
            )
            .live_capacity(self.live_capacity)
            .rollout(self.rollout)
    }
}
