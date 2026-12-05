//! The bounded cohort queue: leader election, FIFO membership, pre-admission
//! refusal and the leader tenure that settles every member it takes.
//!
//! A submitter that finds no leader leads at once; nobody waits for company
//! unless the policy names a linger. A submitter that finds a leader joins
//! the FIFO queue and sleeps on the queue's condition variable. While it is
//! still queued its own deadline and cancellation stay live: leaving then has
//! no effect. Once a leader takes it into a cohort it waits for that
//! cohort's settlement, which the leader's [`LeaderTenure`] delivers even
//! when the leader unwinds. Releasing the tenure promotes the queue's head
//! to lead the next cohort, so no follower is stranded without a leader.
use super::WalGroupCommitPolicy;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One queued submission: its ticket, its payload bytes for the cohort byte
/// cap, the instant its deadline elapses and the caller's item.
pub(in crate::physical_runtime::ordered_journal) struct CohortMember<T> {
    pub(super) ticket: u64,
    pub(super) bytes: u64,
    pub(super) expiry: Instant,
    pub(super) item: T,
}

/// How a submission left `submit`.
pub(in crate::physical_runtime::ordered_journal) enum CohortAdmission<'queue, T, O> {
    /// The caller leads a cohort; its own member heads the queue.
    Lead(LeaderTenure<'queue, T, O>),
    /// The caller's member left the queue with an answer.
    Left(MemberExit<O>),
}

/// How a member left the queue.
pub(in crate::physical_runtime::ordered_journal) enum MemberExit<O> {
    /// A leader settled the member.
    Settled(O),
    /// The member left before any leader took it. No effect.
    Refused(QueueRefusal),
    /// A leader took the member and unwound before settling it.
    LeaderLost { effect_possible: bool },
}

/// Why a member left the queue before admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime::ordered_journal) enum QueueRefusal {
    /// The deadline elapsed while the member waited for room or a leader.
    DeadlineElapsed,
    /// The caller's original request stopped while it waited.
    Stopped(worth_execution::MapKernelStop),
}

/// What a leader delivered for one taken ticket.
enum Settlement<O> {
    Outcome(O),
    Lost { effect_possible: bool },
}

struct QueueState<T, O> {
    policy: WalGroupCommitPolicy,
    leading: bool,
    next_ticket: u64,
    waiting: VecDeque<CohortMember<T>>,
    settled: BTreeMap<u64, Settlement<O>>,
    promoted: Option<u64>,
}

/// The queue one Store runtime's bundle publications share.
pub(in crate::physical_runtime::ordered_journal) struct CohortQueue<T, O> {
    state: Mutex<QueueState<T, O>>,
    changed: Condvar,
}

impl<T, O> Default for CohortQueue<T, O> {
    fn default() -> Self {
        Self {
            state: Mutex::new(QueueState {
                policy: WalGroupCommitPolicy::default(),
                leading: false,
                next_ticket: 0,
                waiting: VecDeque::new(),
                settled: BTreeMap::new(),
                promoted: None,
            }),
            changed: Condvar::new(),
        }
    }
}

/// The caller's clock, its live-request check and how often a waiter that
/// carries a cancellation view re-checks it.
pub(in crate::physical_runtime::ordered_journal) struct WaitControls<'a> {
    pub(super) now: &'a dyn Fn() -> Instant,
    pub(super) stopped: &'a dyn Fn() -> Option<worth_execution::MapKernelStop>,
    pub(super) poll: Option<Duration>,
}

impl<T, O> CohortQueue<T, O> {
    fn lock(&self) -> MutexGuard<'_, QueueState<T, O>> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Sleeps until notified or `until`, bounded by the poll interval.
    fn wait_until<'g>(
        &self,
        state: MutexGuard<'g, QueueState<T, O>>,
        controls: &WaitControls<'_>,
        until: Option<Instant>,
    ) -> MutexGuard<'g, QueueState<T, O>> {
        let remaining = until.map(|until| until.saturating_duration_since((controls.now)()));
        let slice = match (remaining, controls.poll) {
            (Some(remaining), Some(poll)) => Some(remaining.min(poll)),
            (Some(remaining), None) => Some(remaining),
            (None, poll) => poll,
        };
        match slice {
            Some(slice) => {
                self.changed
                    .wait_timeout(state, slice)
                    .unwrap_or_else(|p| p.into_inner())
                    .0
            }
            None => self.changed.wait(state).unwrap_or_else(|p| p.into_inner()),
        }
    }

    pub(in crate::physical_runtime::ordered_journal) fn policy(&self) -> WalGroupCommitPolicy {
        self.lock().policy
    }

    pub(in crate::physical_runtime::ordered_journal) fn set_policy(
        &self,
        policy: WalGroupCommitPolicy,
    ) {
        self.lock().policy = policy;
        self.changed.notify_all();
    }

    /// Members queued and not yet taken by a leader.
    pub(in crate::physical_runtime::ordered_journal) fn queued(&self) -> usize {
        self.lock().waiting.len()
    }

    /// Submits `item`. A caller that finds no leader leads immediately.
    pub(in crate::physical_runtime::ordered_journal) fn submit(
        &self,
        item: T,
        bytes: u64,
        expiry: Instant,
        controls: &WaitControls<'_>,
    ) -> CohortAdmission<'_, T, O> {
        let mut state = self.lock();
        // The queue holds at most one full cohort: a further submitter waits
        // for room within its own deadline, then refuses before any effect.
        while state.waiting.len() >= state.policy.max_batch_bundles.get() {
            if let Some(refusal) = pre_admission_refusal(controls, expiry) {
                return CohortAdmission::Left(MemberExit::Refused(refusal));
            }
            state = self.wait_until(state, controls, Some(expiry));
        }
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        state.waiting.push_back(CohortMember {
            ticket,
            bytes,
            expiry,
            item,
        });
        if !state.leading {
            state.leading = true;
            return CohortAdmission::Lead(LeaderTenure::new(self, ticket));
        }
        if state.waiting.len() >= state.policy.max_batch_bundles.get() {
            self.changed.notify_all();
        }
        loop {
            if let Some(settlement) = state.settled.remove(&ticket) {
                return CohortAdmission::Left(settlement.into_exit());
            }
            if state.promoted == Some(ticket) {
                state.promoted = None;
                return CohortAdmission::Lead(LeaderTenure::new(self, ticket));
            }
            match state
                .waiting
                .iter()
                .position(|member| member.ticket == ticket)
            {
                Some(index) => {
                    if let Some(refusal) = pre_admission_refusal(controls, expiry) {
                        state.waiting.remove(index);
                        drop(state);
                        self.changed.notify_all();
                        return CohortAdmission::Left(MemberExit::Refused(refusal));
                    }
                    state = self.wait_until(state, controls, Some(expiry));
                }
                // Taken into an in-flight cohort: only its settlement ends
                // the wait, and the leader's tenure always delivers one.
                None => state = self.wait_until(state, controls, None),
            }
        }
    }

    /// Removes the settlement a leader recorded for its own `ticket`. A
    /// leader whose own member left before it was taken has none: it never
    /// reached any effect.
    pub(in crate::physical_runtime::ordered_journal) fn collect(
        &self,
        ticket: u64,
    ) -> MemberExit<O> {
        match self.lock().settled.remove(&ticket) {
            Some(settlement) => settlement.into_exit(),
            None => MemberExit::Refused(QueueRefusal::DeadlineElapsed),
        }
    }
}

fn pre_admission_refusal(controls: &WaitControls<'_>, expiry: Instant) -> Option<QueueRefusal> {
    if let Some(stop) = (controls.stopped)() {
        return Some(QueueRefusal::Stopped(stop));
    }
    ((controls.now)() >= expiry).then_some(QueueRefusal::DeadlineElapsed)
}

impl<O> Settlement<O> {
    fn into_exit(self) -> MemberExit<O> {
        match self {
            Self::Outcome(outcome) => MemberExit::Settled(outcome),
            Self::Lost { effect_possible } => MemberExit::LeaderLost { effect_possible },
        }
    }
}

/// The leader's custody of the members it took. Dropping it, on return or
/// while unwinding, settles every taken member it did not settle and hands
/// leadership to the queue's head.
pub(in crate::physical_runtime::ordered_journal) struct LeaderTenure<'queue, T, O> {
    queue: &'queue CohortQueue<T, O>,
    ticket: u64,
    taken: Vec<u64>,
    shared_write: bool,
}

impl<'queue, T, O> LeaderTenure<'queue, T, O> {
    fn new(queue: &'queue CohortQueue<T, O>, ticket: u64) -> Self {
        Self {
            queue,
            ticket,
            taken: Vec::new(),
            shared_write: false,
        }
    }

    pub(in crate::physical_runtime::ordered_journal) const fn ticket(&self) -> u64 {
        self.ticket
    }

    pub(in crate::physical_runtime::ordered_journal) fn queue(&self) -> &'queue CohortQueue<T, O> {
        self.queue
    }

    /// Waits up to the policy's linger for the queue to fill one cohort.
    /// Respects cancellation and caps linger below the leader's own expiry.
    pub(in crate::physical_runtime::ordered_journal) fn linger(
        &self,
        expiry: Instant,
        controls: &WaitControls<'_>,
    ) {
        let mut state = self.queue.lock();
        let linger = Duration::from_micros(u64::from(state.policy.max_leader_linger_us));
        if linger.is_zero() || (controls.stopped)().is_some() {
            return;
        }
        let now = (controls.now)();
        let cap = expiry.saturating_duration_since(now) / 2;
        let effective = linger.min(cap);
        if effective.is_zero() {
            return;
        }
        let until = now + effective;
        while state.waiting.len() < state.policy.max_batch_bundles.get()
            && (controls.stopped)().is_none()
            && (controls.now)() < until
        {
            state = self.queue.wait_until(state, controls, Some(until));
        }
    }

    /// Takes the queue's head members, in FIFO order, up to the policy's
    /// bundle and byte caps. The first member is always taken.
    pub(in crate::physical_runtime::ordered_journal) fn take_cohort(
        &mut self,
    ) -> Vec<CohortMember<T>> {
        let mut state = self.queue.lock();
        let (max_bundles, max_bytes) = (
            state.policy.max_batch_bundles.get(),
            state.policy.max_batch_bytes.get(),
        );
        let mut cohort: Vec<CohortMember<T>> = Vec::new();
        let mut bytes = 0_u64;
        while let Some(next) = state.waiting.front() {
            let grown = bytes.saturating_add(next.bytes);
            if !cohort.is_empty() && (cohort.len() == max_bundles || grown > max_bytes) {
                break;
            }
            bytes = grown;
            cohort.push(state.waiting.pop_front().expect("peeked member"));
        }
        self.taken.extend(cohort.iter().map(|member| member.ticket));
        drop(state);
        // Room opened for submitters waiting on a full queue.
        self.queue.changed.notify_all();
        cohort
    }

    /// Removes the leader's own member before it is taken: it leaves with
    /// no effect, and the tenure's release promotes the next member.
    pub(in crate::physical_runtime::ordered_journal) fn withdraw_own(&mut self) {
        let ticket = self.ticket;
        self.queue
            .lock()
            .waiting
            .retain(|member| member.ticket != ticket);
    }

    /// From here until every taken member settles, a lost member may share
    /// the cohort's WAL effect.
    pub(in crate::physical_runtime::ordered_journal) fn begin_shared_write(&mut self) {
        self.shared_write = true;
    }

    /// Delivers `outcome` to the member holding `ticket`.
    pub(in crate::physical_runtime::ordered_journal) fn settle(&mut self, ticket: u64, outcome: O) {
        self.taken.retain(|taken| *taken != ticket);
        self.queue
            .lock()
            .settled
            .insert(ticket, Settlement::Outcome(outcome));
        self.queue.changed.notify_all();
    }

    /// Returns untouched members to the queue's head in their FIFO order;
    /// they lead or join the next cohort and may again leave before it.
    pub(in crate::physical_runtime::ordered_journal) fn defer_to_next_cohort(
        &mut self,
        members: Vec<CohortMember<T>>,
    ) {
        if members.is_empty() {
            return;
        }
        let mut state = self.queue.lock();
        for member in members.into_iter().rev() {
            self.taken.retain(|taken| *taken != member.ticket);
            state.waiting.push_front(member);
        }
        drop(state);
        self.queue.changed.notify_all();
    }
}

impl<T, O> Drop for LeaderTenure<'_, T, O> {
    fn drop(&mut self) {
        let mut state = self.queue.lock();
        let own = self.ticket;
        // A leader unwinding before it took its own member must not promote
        // that member: nobody would wait to lead it.
        state.waiting.retain(|member| member.ticket != own);
        // A normally returning leader still collects its own answer.
        if std::thread::panicking() {
            state.settled.remove(&own);
        }
        // Every follower whose outcome is still pending receives one.
        for ticket in self.taken.drain(..).filter(|ticket| *ticket != own) {
            state.settled.insert(
                ticket,
                Settlement::Lost {
                    effect_possible: self.shared_write,
                },
            );
        }
        match state.waiting.front() {
            Some(head) => state.promoted = Some(head.ticket),
            None => state.leading = false,
        }
        drop(state);
        self.queue.changed.notify_all();
    }
}
