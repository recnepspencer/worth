//! How a home opens: its identity, clock, worker policy, page cache, live
//! delivery bounds, history retention, cursor key, step-up policy and how
//! branches not yet reconciled to the program's row rules are treated.
//! One configuration for every [`Media`](worth_store::Media): a RAM home
//! and a directory home differ only in the media they open on.

use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use worth_authz::{Ability, AuthChallengePolicy, FreshAuthIssuer};
use worth_exec::{unbounded_budget, ExecutionBudget, ExecutionRequestPolicy};
use worth_id::HomeId;
use worth_query_decl::WorthAction;
use worth_relational::RolloutPosture;
use worth_store::{ReplicaConfig, SharedCachePool, StorageBudgetEnvelope, StoreConfig, TailFence};
use worth_value::{Clock, KeyProvider, SystemClock};

use crate::memo::MemoBudget;
use crate::Error;

/// The secret that authenticates every pagination cursor a home issues:
/// one the installation keeps, so cursors survive a reopen, or one drawn
/// at random, so they die with the configuration.
#[derive(Clone)]
pub struct CursorKey([u8; 32]);

impl CursorKey {
    pub const fn new(secret: [u8; 32]) -> Self {
        Self(secret)
    }

    /// A key drawn from `keys`' randomness.
    pub fn random(keys: &dyn KeyProvider) -> Result<Self, Error> {
        let mut key = [0; 32];
        keys.fill_random(&mut key)?;
        Ok(Self(key))
    }
}

impl std::fmt::Debug for CursorKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CursorKey(..)")
    }
}

/// Execution settings for declared queries. Routing and batching change
/// work only. An explicit query limit always takes precedence.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueryPolicy {
    /// Route larger membership sets by their inclusive envelope.
    pub routed_points: usize,
    /// Stop doubling ordered scans here. The first scan asks for the page
    /// and one continuation row, even when that is larger.
    pub batch_growth_limit: NonZeroUsize,
    /// Page size for queries with no declared limit.
    pub default_page_size: NonZeroU32,
}

impl Default for QueryPolicy {
    fn default() -> Self {
        Self {
            routed_points: 64,
            batch_growth_limit: NonZeroUsize::MIN.saturating_add(1023),
            default_page_size: NonZeroU32::MIN.saturating_add(99),
        }
    }
}

/// The configuration a [`Home`](crate::Home) opens with.
#[derive(Clone)]
pub struct HomeConfig {
    pub(crate) query: QueryPolicy,
    pub(crate) engine: worth_home::HomeConfig,
    pub(crate) execution_budget: ExecutionBudget,
    pub(crate) max_job_budget: ExecutionBudget,
    pub(crate) change_bytes: u64,
    pub(crate) recent_steps: usize,
    pub(crate) actions: Vec<(&'static str, AuthChallengePolicy)>,
    pub(crate) cursor_key: CursorKey,
    pub(crate) transitions: Option<Ability>,
}

const MIB: u64 = 1 << 20;
/// The operator ceiling on every managed compute job: 50 million work units
/// and 256 MiB of charged bytes.
const MAX_JOB_BUDGET: ExecutionBudget = ExecutionBudget::bounded(
    NonZeroU64::MIN.saturating_add(50_000_000 - 1),
    NonZeroU64::MIN.saturating_add(256 * MIB - 1),
);
const LIVE_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(255);
const SERVER_LIVE_CAPACITY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1023);

impl HomeConfig {
    /// A home reading time only from `clock`, authenticating every
    /// pagination cursor it issues with `cursor`. Requests use the host's
    /// available parallelism unless overridden with [`Self::workers`].
    pub fn new(home: HomeId, clock: Arc<dyn Clock>, cursor: CursorKey) -> Self {
        Self::from_store(StoreConfig::new(home), clock, cursor)
    }

    /// Open with the store's identity and complete storage policy.
    pub fn from_store(storage: StoreConfig, clock: Arc<dyn Clock>, cursor: CursorKey) -> Self {
        Self {
            query: QueryPolicy::default(),
            engine: worth_home::HomeConfig::from_store(storage, clock).live_capacity(LIVE_CAPACITY),
            execution_budget: unbounded_budget(),
            max_job_budget: MAX_JOB_BUDGET,
            change_bytes: MIB,
            recent_steps: 256,
            actions: Vec::new(),
            cursor_key: cursor,
            transitions: None,
        }
    }

    /// One user's desktop document home: the OS clock and a
    /// 64 MiB page cache that fills lazily up to its ceiling.
    pub fn desktop_default(home: HomeId, cursor: CursorKey) -> Self {
        Self::new(home, Arc::new(SystemClock::new()), cursor)
    }

    /// A multi-tenant server home: the OS clock, a 512 MiB
    /// page cache that fills lazily up to its ceiling, and `cursor`
    /// authenticating every pagination cursor the home issues.
    pub fn server_default(home: HomeId, cursor: CursorKey) -> Self {
        // The envelope is consistent (the cache holds a page per shard, and
        // pinned plus dirty fit in it), so the default is never taken.
        let budget = StorageBudgetEnvelope::new(512 * MIB, 64 * MIB, 128 * MIB, 32 * MIB)
            .unwrap_or_default();
        Self::new(home, Arc::new(SystemClock::new()), cursor)
            .storage_budget(budget)
            .live_capacity(SERVER_LIVE_CAPACITY)
    }

    /// The secret every pagination cursor is authenticated with.
    pub(crate) fn cursor_secret(&self) -> &[u8; 32] {
        &self.cursor_key.0
    }

    /// Refuses a configuration that would leave a declared protection
    /// open or silently refusing: a step-up policy for secret reveals that
    /// trusts no issuer, or a step-up action of `program` no issuer is
    /// bound to. Checked when the home opens, never at first use.
    pub(crate) fn check(&self, program: &worth_query_decl::ProgramDecl) -> Result<(), Error> {
        if self
            .engine
            .authentication()
            .is_some_and(|policy| !policy.is_bound())
        {
            return Err(Error::Unsupported {
                item: "fresh_auth",
                why: "the reveal step-up policy trusts no issuer; bind it with AuthChallengePolicy::trusting",
            });
        }
        for action in program.parts().actions {
            let bound = self
                .action_policy(action.name())
                .is_some_and(AuthChallengePolicy::is_bound);
            if action.fresh_auth_policy().is_some() && !bound {
                return Err(Error::Unsupported {
                    item: action.name(),
                    why: "this action demands a step-up no issuer is bound to; configure HomeConfig::action_issuer",
                });
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn workers(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.engine = self.engine.workers(policy);
        self
    }

    /// Work units and charged bytes per live evaluation, unlimited by
    /// default. Projection, ranking and folding share this allowance.
    #[must_use]
    pub fn execution_budget(mut self, budget: ExecutionBudget) -> Self {
        self.execution_budget = budget;
        self
    }

    /// The operator ceiling on every managed compute job, 50 million work
    /// units and 256 MiB of charged bytes by default. A job's own budget is
    /// narrowed to it, ceiling by ceiling, so no caller spends past it. Each
    /// merge preview, review and readiness spends at most this too.
    #[must_use]
    pub fn max_job_budget(mut self, budget: ExecutionBudget) -> Self {
        self.max_job_budget = budget;
        self
    }

    /// Select a private cache and WAL budget, replacing any shared pool.
    #[must_use]
    pub fn storage_budget(mut self, budget: StorageBudgetEnvelope) -> Self {
        self.engine = self.engine.storage_budget(budget);
        self
    }

    /// Caches pages in `pool`, shared with every other home given it, so
    /// many homes of one process stay within one budget.
    #[must_use]
    pub fn cache_pool(mut self, pool: SharedCachePool) -> Self {
        self.engine = self.engine.cache_pool(pool);
        self
    }

    /// How many unread commits one live subscription retains.
    #[must_use]
    pub fn live_capacity(mut self, capacity: NonZeroUsize) -> Self {
        self.engine = self.engine.live_capacity(capacity);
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
    /// Reveals require [`AuthChallengePolicy::single_use`].
    #[must_use]
    pub fn fresh_auth(mut self, policy: AuthChallengePolicy) -> Self {
        self.engine = self.engine.fresh_auth(Some(policy));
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

    /// Declares the capability a program transition demands on its branch.
    #[must_use]
    pub fn program_transitions(mut self, ability: Ability) -> Self {
        self.transitions = Some(ability);
        self
    }

    /// Configure live routing, ordered listing and the implicit page size.
    #[must_use]
    pub fn query_policy(mut self, policy: QueryPolicy) -> Self {
        self.query = policy;
        self
    }

    /// Bound history walks, approval author evidence and class moves.
    #[must_use]
    pub fn relational_limits(mut self, limits: crate::RelationalLimits) -> Self {
        self.engine = self.engine.relational_limits(limits);
        self
    }

    /// How many memoized outputs the home keeps, resident and durable.
    #[must_use]
    pub fn memo_budget(mut self, budget: MemoBudget) -> Self {
        self.engine = self.engine.memo_budget(budget);
        self
    }

    /// How a branch whose rows were last checked against another rule set
    /// is treated until it is reconciled; `Ratchet` by default.
    #[must_use]
    pub fn rollout(mut self, posture: RolloutPosture) -> Self {
        self.engine = self.engine.rollout(posture);
        self
    }

    /// The largest commit record the home's log admits. A field of 16 KiB
    /// or more is stored outside the record, which holds its reference.
    #[must_use]
    pub fn with_max_commit_bytes(mut self, bytes: u64) -> Self {
        self.engine = self.engine.with_max_commit_bytes(bytes);
        self
    }

    /// Set the retry policy for subsequent enqueues. Existing operations
    /// keep their durable version.
    pub fn effect_retry(mut self, policy: crate::EffectRetry) -> Result<Self, Error> {
        policy.validate_at(
            self.engine
                .clock()
                .wall()
                .map_err(|_| worth_relational::Error::TimeUnavailable)?,
        )?;
        self.engine = self.engine.effect_retry(policy);
        Ok(self)
    }

    /// How strict receipts fence the WAL tail (default [`TailFence::ManifestPinned`]).
    #[must_use]
    pub fn tail_fence(mut self, fence: TailFence) -> Self {
        self.engine = self.engine.tail_fence(fence);
        self
    }

    /// Configures read-replica checkpoint cadence and WAL retirement.
    #[must_use]
    pub fn replica(mut self, replica: ReplicaConfig) -> Self {
        self.engine = self.engine.replica(replica);
        self
    }

    /// The home's clock.
    pub fn clock(&self) -> &Arc<dyn Clock> {
        self.engine.clock()
    }

    pub(crate) fn relational(&self) -> worth_home::HomeConfig {
        self.engine.clone()
    }
}
