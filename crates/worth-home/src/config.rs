//! How a home is opened: its identity, its injected clock, its worker
//! policy and the cache pool it shares with other homes of the process.

mod policies;
pub use policies::{DeliveryPolicy, MaintenancePolicy, SchedulePolicy};
use std::sync::Arc;

use worth_exec::{ExecutionRequestPolicy, SharedWorkers};
use worth_id::HomeId;
use worth_store::{ReplicaConfig, SharedCachePool, StoreConfig, TailFence};
use worth_value::Clock;

use worth_relational::RolloutPosture;

#[derive(Clone)]
pub struct HomeConfig {
    pub(crate) limits: worth_relational::RelationalLimits,
    pub(crate) memo: crate::MemoBudget,
    pub(crate) fresh_auth: Option<worth_authz::AuthChallengePolicy>,
    pub(crate) home: HomeId,
    archive_program: Option<(&'static str, u16)>,
    pub(crate) clock: Arc<dyn Clock>,
    workers: SharedWorkers,
    pub(crate) cache: Option<SharedCachePool>,
    pub(crate) delivery: DeliveryPolicy,
    pub(crate) maintenance: MaintenancePolicy,
    pub(crate) schedule: SchedulePolicy,
    pub(crate) effect_retry: Option<worth_relational::EffectRetry>,
    pub(crate) rollout: RolloutPosture,
    max_commit_bytes: u64,
    tail_fence: TailFence,
    replica: ReplicaConfig,
}

impl HomeConfig {
    pub fn id(&self) -> HomeId {
        self.home
    }
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }
    #[must_use]
    pub fn relational_limits(mut self, limits: worth_relational::RelationalLimits) -> Self {
        self.limits = limits;
        self
    }
    #[must_use]
    pub fn memo_budget(mut self, budget: crate::MemoBudget) -> Self {
        self.memo = budget;
        self
    }
    pub fn memo_policy(&self) -> &crate::MemoBudget {
        &self.memo
    }
    pub fn worker_pool(&self) -> &SharedWorkers {
        &self.workers
    }
    pub fn delivery_policy(&self) -> &DeliveryPolicy {
        &self.delivery
    }
    #[must_use]
    pub fn delivery(mut self, policy: DeliveryPolicy) -> Self {
        self.delivery = policy;
        self
    }
    pub fn maintenance_policy(&self) -> &MaintenancePolicy {
        &self.maintenance
    }
    #[must_use]
    pub fn maintenance(mut self, policy: MaintenancePolicy) -> Self {
        self.maintenance = policy;
        self
    }
    pub fn schedule_policy(&self) -> &SchedulePolicy {
        &self.schedule
    }
    #[must_use]
    pub fn schedule(mut self, policy: SchedulePolicy) -> Self {
        self.schedule = policy;
        self
    }
    pub fn authentication(&self) -> Option<&worth_authz::AuthChallengePolicy> {
        self.fresh_auth.as_ref()
    }
    /// Allocate a private cache only when no shared pool was supplied.
    pub fn default_cache(mut self, budget: worth_store::StorageBudgetEnvelope) -> Self {
        self.cache
            .get_or_insert_with(|| SharedCachePool::new(budget));
        self
    }

    #[must_use]
    pub fn fresh_auth(mut self, policy: Option<worth_authz::AuthChallengePolicy>) -> Self {
        self.fresh_auth = policy;
        self
    }

    /// A home that reads time only from `clock` and uses the host's available parallelism.
    pub fn new(home: HomeId, clock: Arc<dyn Clock>) -> Self {
        Self {
            home,
            fresh_auth: None,
            memo: crate::MemoBudget::default(),
            limits: Default::default(),
            archive_program: None,
            clock,
            workers: SharedWorkers::new(ExecutionRequestPolicy::host_default()),
            cache: None,
            delivery: DeliveryPolicy::compact(),
            maintenance: MaintenancePolicy::default(),
            schedule: SchedulePolicy::default(),
            effect_retry: None,
            rollout: RolloutPosture::Ratchet,
            max_commit_bytes: worth_store::DEFAULT_MAX_COMMIT_BYTES,
            tail_fence: TailFence::ManifestPinned,
            replica: ReplicaConfig::default(),
        }
    }

    /// The worker policy derived outputs and parallel prepares run under.
    #[must_use]
    pub fn workers(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.workers = SharedWorkers::new(policy);
        self
    }

    /// Shares `pool`'s page cache with the other homes that use it.
    #[must_use]
    pub fn cache_pool(mut self, pool: SharedCachePool) -> Self {
        self.cache = Some(pool);
        self
    }

    /// Install on the next enqueue. Previous generations keep their version.
    #[must_use]
    pub fn effect_retry(mut self, policy: worth_relational::EffectRetry) -> Self {
        self.effect_retry = Some(policy);
        self
    }

    /// How writes to a branch not yet reconciled to the program's rule set
    /// are treated (see [`RolloutPosture`]); `Ratchet` by default.
    #[must_use]
    pub fn rollout(mut self, posture: RolloutPosture) -> Self {
        self.rollout = posture;
        self
    }

    /// The longest logical commit the home admits (default 256 MiB; from
    /// 16 MiB up to 1 GiB): see [`StoreConfig::with_max_commit_bytes`].
    /// Admission only: a lower ceiling never refuses a record already in the
    /// log, whatever node wrote it.
    #[must_use]
    pub fn with_max_commit_bytes(mut self, bytes: u64) -> Self {
        self.max_commit_bytes = bytes;
        self
    }

    /// Bind a versioned host program before recovery runs extractors.
    #[must_use]
    pub fn archive_program(mut self, name: &'static str, version: u16) -> Self {
        self.archive_program = Some((name, version));
        self
    }

    pub(super) fn check_release(
        &self,
        deployment: [u8; 32],
        expected: [u8; 32],
    ) -> Result<(), crate::Error> {
        if let Some((name, version)) = self.archive_program
            && super::recovery_release(name, version, deployment) != expected
        {
            return Err(crate::Error::Schema("incompatible live archive release"));
        }
        Ok(())
    }

    /// How strict receipts fence the WAL tail (default [`TailFence::ManifestPinned`]).
    #[must_use]
    pub fn tail_fence(mut self, fence: TailFence) -> Self {
        self.tail_fence = fence;
        self
    }

    /// Configures read-replica checkpoint cadence and WAL retirement.
    #[must_use]
    pub fn replica(mut self, replica: ReplicaConfig) -> Self {
        self.replica = replica;
        self
    }

    pub(crate) fn store(&self) -> StoreConfig {
        let config = StoreConfig::new(self.home)
            .with_max_commit_bytes(self.max_commit_bytes)
            .with_tail_fence(self.tail_fence)
            .with_replica(self.replica);
        match &self.cache {
            Some(pool) => config.with_cache_pool(pool.clone()),
            None => config,
        }
    }
}
