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
use worth_store::StoragePolicy;
use worth_value::{Clock, KeyProvider};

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
    pub fn tag(&self, domain: &[u8], payload: &[u8]) -> [u8; 32] {
        worth_id::derive(worth_id::Domain::Cursor, &[domain, &self.0, payload])
    }

    /// Compare every tag byte regardless of the first difference.
    pub fn authenticates(&self, domain: &[u8], payload: &[u8], tag: &[u8; 32]) -> bool {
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

/// Internal runtime hook: inspect the engine configuration inside a `HomeConfig`.
pub fn config_engine(config: &HomeConfig) -> &worth_home::HomeConfig {
    &config.engine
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
    /// Local queries and live evaluations may use the caller's entire allowance.
    pub fn desktop() -> Self {
        Self::default()
    }

    /// Bound each query and live evaluation to the same per-request limits as jobs.
    pub fn server() -> Self {
        let profile = Self::default();
        Self {
            queries: Some(profile.managed_jobs),
            live_evaluations: Some(profile.managed_jobs),
            ..profile
        }
    }

    pub fn query_budget(&self) -> ExecutionBudget {
        self.queries.unwrap_or_else(worth_exec::unbounded_budget)
    }

    pub fn live_budget(&self) -> ExecutionBudget {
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
    pub fn birth_key(mut self, key: worth_store::BirthKey) -> Self {
        self.engine = self.engine.birth_key(key);
        self
    }

    /// A home reading time only from `clock`, authenticating every
    /// pagination cursor it issues with `cursor`. Requests use the host's
    /// available parallelism unless overridden with [`Self::workers`].
    pub fn new(home: HomeId, clock: Arc<dyn Clock>, cursor: CursorKey) -> Self {
        Self {
            query: QueryPolicy::default(),
            engine: worth_home::HomeConfig::new(home, clock).delivery(DeliveryPolicy::default()),
            execution: ExecutionProfile::default(),
            routing: ReplicaRoutingPolicy::default(),
            actions: Vec::new(),
            cursor_key: cursor,
            transitions: None,
        }
    }

    /// The secret every pagination cursor is authenticated with.
    pub(crate) fn cursor_secret(&self) -> &[u8; 32] {
        &self.cursor_key.0
    }

    /// Refuses a configuration that would leave a declared protection
    /// open or silently refusing: a step-up policy for secret reveals that
    /// trusts no issuer, or a step-up action of `program` no issuer is
    /// bound to. Checked when the home opens, never at first use.
    pub fn check(&self, program: &worth_query_decl::ProgramDecl) -> Result<(), Error> {
        let delivery = self.engine.delivery_policy();
        if delivery.live_retry_initial > delivery.live_retry_cap {
            return Err(Error::unsupported(
                "live_retry",
                "the initial live retry delay exceeds the retry cap",
            ));
        }
        if self
            .engine
            .authentication()
            .is_some_and(|policy| !policy.is_bound())
        {
            return Err(Error::unsupported("fresh_auth", "the reveal step-up policy trusts no issuer; bind it with AuthChallengePolicy::trusting"));
        }
        for action in program.parts().actions {
            let bound = self
                .action_policy(action.name())
                .is_some_and(AuthChallengePolicy::is_bound);
            if action.fresh_auth_policy().is_some() && !bound {
                return Err(Error::unsupported(action.name(), "this action demands a step-up no issuer is bound to; configure HomeConfig::action_issuer"));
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

    #[must_use]
    pub fn replica_routing(mut self, policy: ReplicaRoutingPolicy) -> Self {
        self.routing = policy;
        self
    }

    #[must_use]
    pub fn storage(mut self, policy: StoragePolicy) -> Self {
        self.engine = self.engine.storage(policy);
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
    pub fn action_policy(&self, action: &str) -> Option<&AuthChallengePolicy> {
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
    pub fn relational_limits(mut self, limits: worth_relational::RelationalLimits) -> Self {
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

    /// Set the retry policy for subsequent enqueues. Existing operations
    /// keep their durable version.
    pub fn effect_retry(mut self, policy: worth_relational::EffectRetry) -> Result<Self, Error> {
        policy.validate_at(
            self.engine
                .clock()
                .wall()
                .map_err(|_| worth_relational::Error::TimeUnavailable)?,
        )?;
        self.engine = self.engine.effect_retry(policy);
        Ok(self)
    }

    pub fn relational(&self) -> worth_home::HomeConfig {
        self.engine.clone()
    }
}
