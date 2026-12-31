//! How a home opens: its identity, clock, worker policy, page cache, live
//! delivery bounds, history retention, cursor key, step-up policy and how
//! branches not yet reconciled to the program's row rules are treated.
//! One configuration for every [`Media`](worth_store::Media): a RAM home
//! and a directory home differ only in the media they open on.

use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::sync::Arc;

use worth_authz::{Ability, AuthChallengePolicy, FreshAuthIssuer};
use worth_exec::{ExecutionBudget, ExecutionRequestPolicy};
use worth_home::{DeliveryPolicy, MaintenancePolicy, SchedulePolicy};
use worth_id::HomeId;
use worth_query_decl::WorthAction;
use worth_relational::RolloutPosture;
use worth_signal::TickSpan;
use worth_store::{ReplicaConfig, SharedCachePool, StorageBudgetEnvelope, StoreConfig, TailFence};
use worth_value::{Clock, KeyProvider, SystemClock};

use crate::memo::MemoBudget;
use crate::Error;

/// Authenticates pagination cursors and reviewed head tokens under separate
/// domains. Keep the same secret across opens to support lost-reply retries.
/// Replacing it invalidates previously issued tokens.
#[derive(Clone)]
pub struct CursorKey([u8; 32]);

impl CursorKey {
    pub const fn new(secret: [u8; 32]) -> Self {
        Self(secret)
    }

    /// Domain, key and payload are separately length-framed. The cursor
    /// domain stays byte-for-byte compatible with already issued cursors.
    pub(crate) fn tag(&self, domain: &[u8], payload: &[u8]) -> [u8; 32] {
        worth_id::derive(worth_id::Domain::Cursor, &[domain, &self.0, payload])
    }

    /// Compare every tag byte regardless of the first difference.
    pub(crate) fn authenticates(&self, domain: &[u8], payload: &[u8], tag: &[u8; 32]) -> bool {
        self.tag(domain, payload)
            .iter()
            .zip(tag)
            .fold(0u8, |differs, (a, b)| differs | (a ^ b))
            == 0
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
    pub(crate) execution: ExecutionProfile,
    pub(crate) routing: ReplicaRoutingPolicy,
    pub(crate) actions: Vec<(&'static str, AuthChallengePolicy)>,
    pub(crate) cursor_key: CursorKey,
    pub(crate) transitions: Option<Ability>,
}

const MIB: u64 = 1 << 20;
/// Work units and charged bytes per request. Query and live evaluations
/// have no additional operator ceiling unless one is set.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionProfile {
    pub managed_jobs: ExecutionBudget,
    pub merge_reviews: ExecutionBudget,
    pub queries: Option<ExecutionBudget>,
    pub live_evaluations: Option<ExecutionBudget>,
}
impl ExecutionProfile {
    pub(crate) fn query_budget(&self) -> ExecutionBudget {
        self.queries.unwrap_or_else(worth_exec::unbounded_budget)
    }

    pub(crate) fn live_budget(&self) -> ExecutionBudget {
        self.live_evaluations
            .unwrap_or_else(worth_exec::unbounded_budget)
    }
}

impl Default for ExecutionProfile {
    fn default() -> Self {
        let bounded = ExecutionBudget::bounded(
            NonZeroU64::MIN.saturating_add(50_000_000 - 1),
            NonZeroU64::MIN.saturating_add(256 * MIB - 1),
        );
        Self {
            managed_jobs: bounded,
            merge_reviews: bounded,
            queries: None,
            live_evaluations: None,
        }
    }
}

/// Delegated reads on one authenticated route. Grants expire on the
/// authority clock independently of the local wait for a response.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplicaRoutingPolicy {
    pub capacity: NonZeroUsize,
    pub grant: TickSpan,
    pub wait: std::time::Duration,
}
impl Default for ReplicaRoutingPolicy {
    fn default() -> Self {
        Self {
            capacity: NonZeroUsize::MIN.saturating_add(7),
            grant: TickSpan::from_secs(2).unwrap_or(TickSpan::ONE),
            wait: std::time::Duration::from_millis(500),
        }
    }
}

impl HomeConfig {
    /// Use the same private key for paired simulations of a single Home.
    /// Leave unset for production. Existing images retain their stored key.
    #[must_use]
    pub fn birth_key(mut self, key: crate::BirthKey) -> Self {
        self.engine = self.engine.birth_key(key);
        self
    }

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
            engine: worth_home::HomeConfig::from_store(storage, clock)
                .delivery(DeliveryPolicy::default()),
            execution: ExecutionProfile::default(),
            routing: ReplicaRoutingPolicy::default(),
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
            .delivery(DeliveryPolicy::server())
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

    #[must_use]
    pub fn execution(mut self, profile: ExecutionProfile) -> Self {
        self.execution = profile;
        self
    }

    /// Set the same allowance for queries and live evaluations.
    #[must_use]
    pub fn execution_budget(mut self, budget: ExecutionBudget) -> Self {
        self.execution.queries = Some(budget);
        self.execution.live_evaluations = Some(budget);
        self
    }

    /// Narrow managed jobs independently of merge reviews.
    #[must_use]
    pub fn max_job_budget(mut self, budget: ExecutionBudget) -> Self {
        self.execution.managed_jobs = budget;
        self
    }

    #[must_use]
    pub fn replica_routing(mut self, policy: ReplicaRoutingPolicy) -> Self {
        self.routing = policy;
        self
    }

    #[must_use]
    pub fn delivery(mut self, policy: DeliveryPolicy) -> Self {
        self.engine = self.engine.delivery(policy);
        self
    }

    #[must_use]
    pub fn maintenance(mut self, policy: MaintenancePolicy) -> Self {
        self.engine = self.engine.maintenance(policy);
        self
    }

    #[must_use]
    pub fn schedule(mut self, policy: SchedulePolicy) -> Self {
        self.engine = self.engine.schedule(policy);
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
    pub fn live_capacity(self, capacity: NonZeroUsize) -> Self {
        let mut policy = *self.engine.delivery_policy();
        policy.live_capacity = capacity;
        self.delivery(policy)
    }

    /// How many bytes of undelivered change deltas one change stream holds
    /// before it reports itself lagged.
    #[must_use]
    pub fn change_window_bytes(self, bytes: u64) -> Self {
        let mut policy = *self.engine.delivery_policy();
        policy.change_window_bytes = bytes;
        self.delivery(policy)
    }

    /// `RecentSteps(n)`: how many history steps behind the active head an
    /// abandoned redo future is kept before it is truncated.
    #[must_use]
    pub fn recent_steps(self, steps: usize) -> Self {
        let mut policy = *self.engine.delivery_policy();
        policy.recent_steps = steps;
        self.delivery(policy)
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
