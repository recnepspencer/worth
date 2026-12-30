//! A lazy team shared by concurrent requests. Each active outer batch
//! accounts for its caller before borrowing helpers. Idle roots hold no slots.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use crate::helping::{Handoff, HelperThreads};
use crate::kernel;
use crate::pool::Workers;
use crate::{CancellationToken, ExecutionRequestPolicy, Notification};

/// One admission limit for all roots issued with this team or its clones.
/// The policy includes the calling threads. Helpers grow on demand.
#[derive(Clone, Debug)]
pub struct SharedWorkers {
    policy: ExecutionRequestPolicy,
    team: Arc<Team>,
}

impl SharedWorkers {
    pub fn new(policy: ExecutionRequestPolicy) -> Self {
        Self {
            policy,
            team: Arc::new(Team::new(policy.max_workers().get())),
        }
    }

    pub fn policy(&self) -> ExecutionRequestPolicy {
        self.policy
    }

    pub(crate) fn lease(&self) -> WorkerLease {
        WorkerLease {
            team: Some(self.team.clone()),
            reported: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct WorkerLease {
    team: Option<Arc<Team>>,
    reported: Option<HelperThreads>,
}

#[derive(Debug)]
struct Admission {
    // Re-entering through another root from a callback already has a slot.
    active: Vec<ThreadId>,
    available: Option<Arc<Notification>>,
}

struct Team {
    spare: AtomicUsize,
    admission: Mutex<Admission>,
    capacity: usize,
    workers: OnceLock<Workers>,
    growth: Mutex<usize>,
}

impl std::fmt::Debug for Team {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Team")
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl Team {
    fn new(capacity: usize) -> Self {
        Self {
            spare: AtomicUsize::new(capacity),
            admission: Mutex::new(Admission {
                active: Vec::new(),
                available: None,
            }),
            capacity,
            workers: OnceLock::new(),
            growth: Mutex::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Admission> {
        self.admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn reserve(&self, wanted: usize) -> Option<(usize, usize)> {
        let mut spare = self.spare.load(Ordering::Acquire);
        loop {
            let (remaining, held) = kernel::reserve(spare, wanted);
            if held == 0 {
                return None;
            }
            match self.spare.compare_exchange_weak(
                spare,
                remaining,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some((remaining, held)),
                Err(now) => spare = now,
            }
        }
    }

    fn release(&self, count: usize) {
        self.spare.fetch_add(count, Ordering::AcqRel);
        let available = self.lock().available.take();
        if let Some(wake) = available {
            wake.notify();
        }
    }

    fn workers(&self, needed: usize) -> &Workers {
        let workers = self
            .workers
            .get_or_init(|| Workers(scoped_thread_pool::Pool::empty()));
        let mut size = self
            .growth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *size < needed {
            workers.0.expand();
            *size += 1;
        }
        workers
    }
}

impl WorkerLease {
    pub(crate) fn new(workers: usize) -> Self {
        Self {
            team: (workers > 1).then(|| Arc::new(Team::new(workers))),
            reported: None,
        }
    }

    /// Wait only for the calling thread. Re-entrant calls, including from
    /// helpers, keep their existing slot. Cancellation wakes a parked root.
    pub(crate) fn enter(&self, cancel: &CancellationToken) -> Option<Caller<'_>> {
        let team = self.team.as_deref()?;
        let id = thread::current().id();
        loop {
            let mut state = team.lock();
            if cancel.is_cancelled() || state.active.contains(&id) {
                return None;
            }
            if team.reserve(1).is_some() {
                state.active.push(id);
                return Some(Caller {
                    team,
                    owns_slot: true,
                });
            }
            let wake = state.available.get_or_insert_with(Arc::default).clone();
            drop(state);
            if !wake.wait_unless_cancelled(cancel, Duration::MAX) {
                return None;
            }
        }
    }

    pub(crate) fn report_to(&mut self, threads: &HelperThreads) {
        self.reported = Some(threads.clone());
    }

    pub(crate) fn continuation(&self) -> Continuation<'_> {
        Continuation {
            team: self.team.as_deref(),
            handoff: Handoff::new(self.reported.clone()),
        }
    }

    /// Reserve only idle slots. A worker must never wait for a grant
    /// while holding a slot its siblings might need.
    pub(crate) fn take(&self, wanted: usize) -> Option<Helpers<'_>> {
        let team = self.team.as_deref()?;
        let (remaining, held) = team.reserve(wanted)?;
        Some(Helpers {
            team,
            handoff: Handoff::new(self.reported.clone()),
            held,
            needed: team.capacity - remaining - 1,
        })
    }
}

/// The caller's place in the team, for a thread that carries on its work
/// while it waits.
pub(crate) struct Continuation<'l> {
    team: Option<&'l Team>,
    handoff: Handoff,
}

impl Continuation<'_> {
    pub(crate) fn carry<R>(&self, run: impl FnOnce() -> R) -> R {
        let _active = self.team.map(Caller::borrowed);
        self.handoff.help(run)
    }
}

pub(crate) struct Caller<'a> {
    team: &'a Team,
    // Admitted roots and dispatched helpers own a permit. A fresh-stack
    // continuation borrows its waiting caller's permit.
    owns_slot: bool,
}

impl<'a> Caller<'a> {
    /// This thread runs in a slot another guard holds.
    fn borrowed(team: &'a Team) -> Self {
        team.lock().active.push(thread::current().id());
        Self {
            team,
            owns_slot: false,
        }
    }
}

impl Drop for Caller<'_> {
    fn drop(&mut self) {
        let id = thread::current().id();
        self.team.lock().active.retain(|t| *t != id);
        if self.owns_slot {
            self.team.release(1);
        }
    }
}

/// Helpers taken from a [`WorkerLease`], returned to it on drop, unwinding
/// included.
pub(crate) struct Helpers<'l> {
    team: &'l Team,
    handoff: Handoff,
    held: usize,
    needed: usize,
}

impl Helpers<'_> {
    /// Each submitted helper takes one permit from the grant and returns
    /// it as soon as it stops claiming items. A slow sibling can then use
    /// the same worker for a nested batch before this scope joins.
    pub(crate) fn run<T: Send>(
        mut self,
        run: impl Fn() -> Vec<T> + Sync,
    ) -> impl Iterator<Item = T> {
        let team = self.team;
        // Cover every outstanding permit, including parents waiting for
        // nested work. No growth or admission lock spans a callback.
        let pool = &team.workers(self.needed).0;
        let mut others: Vec<_> = (0..self.held).map(|_| Vec::new()).collect();
        let caller = pool.scoped(|scope| {
            for slot in &mut others {
                self.held -= 1;
                scope.execute(|| {
                    team.lock().active.push(thread::current().id());
                    let _active = Caller {
                        team,
                        owns_slot: true,
                    };
                    *slot = self.handoff.help(&run);
                });
            }
            run()
        });
        caller.into_iter().chain(others.into_iter().flatten())
    }
}

impl Drop for Helpers<'_> {
    fn drop(&mut self) {
        if self.held != 0 {
            self.team.release(self.held);
        }
    }
}
