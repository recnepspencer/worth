//! Owned handles (sessions and live subscriptions) that keep a Home's runtime
//! alive, and their release when the Home closes, so retirement never waits
//! on caller-side drop ordering.
//!
//! An owned session is thread-safe and is released from any thread. A live
//! subscription is pinned to the thread that opened it (its native lease is
//! thread-affine), so it registers in that thread's table and the Home
//! releases it when it closes on that thread, which is where a value holding
//! both the Home and the subscription necessarily closes it.
use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak as LocalWeak};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::ThreadId;

/// A handle holding a clone of its Home's runtime until released.
pub(crate) trait OwnedRuntimeHold {
    /// Drops the runtime hold. Later use of the handle refuses as closed.
    fn release(&self);

    /// Park a permanent runtime alias while keeping the original handle registered.
    fn park_query_alias(&self) -> bool {
        false
    }
    fn restore_query_alias(&self, _query: &dyn Any) {}
}

enum HoldEntry {
    Shared(Weak<dyn OwnedRuntimeHold + Send + Sync>),
    Local {
        thread: ThreadId,
        key: u64,
        alive: Weak<()>,
    },
}

impl HoldEntry {
    fn is_alive(&self) -> bool {
        match self {
            Self::Shared(hold) => hold.strong_count() > 0,
            Self::Local { alive, .. } => alive.strong_count() > 0,
        }
    }
}

thread_local! {
    static LOCAL_HOLDS: RefCell<BTreeMap<u64, LocalWeak<dyn OwnedRuntimeHold>>> =
        const { RefCell::new(BTreeMap::new()) };
}
static NEXT_LOCAL_KEY: AtomicU64 = AtomicU64::new(0);

/// A thread-affine hold's registration; dropping it unregisters the hold.
pub(crate) struct LocalHoldRegistration {
    key: u64,
    _alive: Arc<()>,
}

impl Drop for LocalHoldRegistration {
    fn drop(&mut self) {
        // The registration never leaves its thread: it lives in a `!Send` hold.
        let _ = LOCAL_HOLDS.try_with(|holds| holds.borrow_mut().remove(&self.key));
    }
}

/// The role of a live fork's runtime share during Home close. Dropping a fork
/// releases the share while leaving the recorded fork and frontier pin intact.
pub(super) struct EnvironmentForkCloseLease(Arc<OwnedRuntimeHolds>);

impl EnvironmentForkCloseLease {
    pub(super) const fn owner(&self) -> &Arc<OwnedRuntimeHolds> {
        &self.0
    }
}

impl Drop for EnvironmentForkCloseLease {
    fn drop(&mut self) {
        self.0.environment_forks.fetch_sub(1, Ordering::Relaxed);
    }
}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Every owned handle a Home has issued and not seen dropped.
pub(crate) struct OwnedRuntimeHolds {
    holds: Mutex<Vec<HoldEntry>>,
    environment_forks: AtomicUsize,
    /// Seals the opaque handles this Home incarnation's inspections issue.
    inspect_secret: OnceLock<[u8; 32]>,
    /// Names this Home incarnation; no other open, nor a reopen, reuses it.
    instance_id: u64,
}

impl Default for OwnedRuntimeHolds {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnedRuntimeHolds {
    pub(crate) fn new() -> Self {
        Self {
            holds: Mutex::default(),
            environment_forks: AtomicUsize::new(0),
            inspect_secret: OnceLock::new(),
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The process-unique number of this Home incarnation.
    pub(crate) const fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// The secret this Home incarnation seals keyless inspection handles
    /// with, drawn on first use: no other Home, nor this one reopened, has it.
    pub(crate) fn inspect_secret(&self) -> &[u8; 32] {
        self.inspect_secret
            .get_or_init(super::branch_catalog::inspect::draw_secret)
    }

    /// Records a thread-safe `hold` so closing the Home releases it.
    pub(crate) fn register_shared(&self, hold: Weak<dyn OwnedRuntimeHold + Send + Sync>) {
        self.push(HoldEntry::Shared(hold));
    }

    /// Records the runtime share a fork keeps until its handle is released.
    pub(super) fn register_environment_fork(self: &Arc<Self>) -> EnvironmentForkCloseLease {
        self.environment_forks.fetch_add(1, Ordering::Relaxed);
        EnvironmentForkCloseLease(self.clone())
    }

    pub(super) fn has_environment_fork(&self) -> bool {
        self.environment_forks.load(Ordering::Relaxed) != 0
    }

    /// Records a hold pinned to the current thread. Keep the returned
    /// registration inside the hold; dropping it unregisters the hold.
    pub(crate) fn register_local(
        &self,
        hold: LocalWeak<dyn OwnedRuntimeHold>,
    ) -> LocalHoldRegistration {
        let key = NEXT_LOCAL_KEY.fetch_add(1, Ordering::Relaxed);
        LOCAL_HOLDS.with(|holds| holds.borrow_mut().insert(key, hold));
        let alive = Arc::new(());
        self.push(HoldEntry::Local {
            thread: std::thread::current().id(),
            key,
            alive: Arc::downgrade(&alive),
        });
        LocalHoldRegistration { key, _alive: alive }
    }

    /// Dropped handles are pruned before the list grows (amortized O(1)).
    fn push(&self, entry: HoldEntry) {
        let mut holds = self
            .holds
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if holds.len() == holds.capacity() {
            holds.retain(HoldEntry::is_alive);
        }
        holds.push(entry);
    }

    pub(super) fn park_query_aliases(&self) -> ParkedQueryAliases {
        let current = std::thread::current().id();
        let mut parked = ParkedQueryAliases::default();
        let (shared, local) = {
            let holds = self
                .holds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut shared = Vec::new();
            let mut local = Vec::new();
            for entry in holds.iter() {
                match entry {
                    HoldEntry::Shared(owner) => shared.extend(owner.upgrade()),
                    HoldEntry::Local { thread, key, .. } if current == *thread => {
                        local
                            .extend(LOCAL_HOLDS.with(|holds| {
                                holds.borrow().get(key).and_then(LocalWeak::upgrade)
                            }));
                    }
                    HoldEntry::Local { .. } => {}
                }
            }
            (shared, local)
        };
        parked
            .shared
            .extend(shared.into_iter().filter(|owner| owner.park_query_alias()));
        parked
            .local
            .extend(local.into_iter().filter(|owner| owner.park_query_alias()));
        parked
    }

    /// Releases every live thread-safe hold and every live hold of the
    /// current thread, outside the registry lock. A hold pinned to another
    /// thread stays registered and keeps the runtime until it is dropped.
    pub(crate) fn release_all(&self) {
        let holds = std::mem::take(
            &mut *self
                .holds
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
        let current = std::thread::current().id();
        let mut elsewhere = Vec::new();
        for entry in holds {
            match entry {
                HoldEntry::Shared(hold) => {
                    if let Some(hold) = hold.upgrade() {
                        hold.release();
                    }
                }
                HoldEntry::Local { thread, key, .. } if thread == current => {
                    let hold = LOCAL_HOLDS.with(|holds| holds.borrow().get(&key).cloned());
                    if let Some(hold) = hold.and_then(|hold| hold.upgrade()) {
                        hold.release();
                    }
                }
                other @ HoldEntry::Local { .. } if other.is_alive() => elsewhere.push(other),
                HoldEntry::Local { .. } => {}
            }
        }
        if !elsewhere.is_empty() {
            self.holds
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(elsewhere);
        }
    }
}

#[derive(Default)]
pub(super) struct ParkedQueryAliases {
    shared: Vec<Arc<dyn OwnedRuntimeHold + Send + Sync>>,
    local: Vec<Rc<dyn OwnedRuntimeHold>>,
}

impl ParkedQueryAliases {
    /// Owned sessions resume on the shared Home; thread-local subscriptions
    /// resume on its Query runtime.
    pub(super) fn restore<Schema: 'static, Program: 'static>(
        self,
        home: &Arc<super::runtime::HomeInner<Schema, Program>>,
    ) {
        for owner in self.shared {
            owner.restore_query_alias(home);
        }
        for owner in self.local {
            owner.restore_query_alias(&home.query);
        }
    }
}
