//! How a home opens: its identity, clock, worker policy, page-cache budget,
//! live delivery bounds, history retention, cursor key and step-up policy.
//! One configuration for every [`Media`](worth_store::Media): a RAM home
//! and a directory home differ only in the media they open on.

use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_authz::{Ability, AuthChallengePolicy};
use worth_exec::ExecutionRequestPolicy;
use worth_id::{HomeId, ScopeKey};
use worth_store::{SharedCachePool, StorageBudgetEnvelope};
use worth_value::{Clock, SystemClock};

/// The configuration a [`Home`](crate::Home) opens with.
#[derive(Clone)]
pub struct HomeConfig {
    pub(crate) home: HomeId,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) workers: ExecutionRequestPolicy,
    pub(crate) budget: StorageBudgetEnvelope,
    pub(crate) live_capacity: NonZeroUsize,
    pub(crate) change_bytes: u64,
    pub(crate) recent_steps: usize,
    pub(crate) fresh_auth: Option<AuthChallengePolicy>,
    pub(crate) cursor_key: [u8; 32],
    pub(crate) history_scope: ScopeKey,
    pub(crate) transitions: Option<Ability>,
}

const MIB: u64 = 1 << 20;

impl HomeConfig {
    /// A home reading time only from `clock`: serial work, the default
    /// page-cache envelope, and a cursor key derived from the home id.
    pub fn new(home: HomeId, clock: Arc<dyn Clock>) -> Self {
        Self {
            home,
            clock,
            workers: ExecutionRequestPolicy::Serial,
            budget: StorageBudgetEnvelope::default(),
            live_capacity: NonZeroUsize::new(256).expect("non-zero"),
            change_bytes: MIB,
            recent_steps: 256,
            fresh_auth: None,
            cursor_key: *blake3::Hasher::new_derive_key("worth.host.cursor.v1")
                .update(&home.to_bytes())
                .finalize()
                .as_bytes(),
            history_scope: ScopeKey::new(0),
            transitions: None,
        }
    }

    /// One user's desktop document home: the OS clock, two workers and a
    /// 64 MiB page cache that fills lazily up to its ceiling.
    pub fn desktop_default(home: HomeId) -> Self {
        Self::new(home, Arc::new(SystemClock::new())).workers(ExecutionRequestPolicy::Automatic(
            NonZeroUsize::new(2).expect("non-zero"),
        ))
    }

    /// A multi-tenant server home: the OS clock, eight workers, a 512 MiB
    /// page cache that fills lazily up to its ceiling, and `cursor_secret`
    /// authenticating every pagination cursor the home issues.
    pub fn server_default(home: HomeId, cursor_secret: [u8; 32]) -> Self {
        let budget = StorageBudgetEnvelope::new(512 * MIB, 64 * MIB, 128 * MIB, 32 * MIB)
            .expect("the server envelope is internally consistent");
        Self::new(home, Arc::new(SystemClock::new()))
            .workers(ExecutionRequestPolicy::Automatic(
                NonZeroUsize::new(8).expect("non-zero"),
            ))
            .storage_budget(budget)
            .live_capacity(NonZeroUsize::new(1024).expect("non-zero"))
            .cursor_key(cursor_secret)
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

    /// The secret that authenticates pagination cursors.
    #[must_use]
    pub fn cursor_key(mut self, key: [u8; 32]) -> Self {
        self.cursor_key = key;
        self
    }

    /// The disclosure scope commit records are written in: who may read a
    /// commit's actor and summary.
    #[must_use]
    pub fn history_scope(mut self, scope: ScopeKey) -> Self {
        self.history_scope = scope;
        self
    }

    /// Declares the capability a program transition demands on its branch.
    #[must_use]
    pub fn program_transitions(mut self, ability: Ability) -> Self {
        self.transitions = Some(ability);
        self
    }

    /// The home's clock.
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub(crate) fn relational(&self) -> worth_relational::HomeConfig {
        worth_relational::HomeConfig::new(self.home, self.clock.clone())
            .workers(self.workers)
            .cache_pool(SharedCachePool::new(self.budget))
            .live_capacity(self.live_capacity)
    }
}
