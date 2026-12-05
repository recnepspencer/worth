//! Operator transaction taps of one Home.
//!
//! While no tap is open, a host call pays one relaxed atomic load. An open
//! tap keeps a bounded ring of events; a settled call appends to every ring
//! and wakes the Home's tap notifier, which calls each tap's wake callback
//! on its own thread with no Host or Query lock held. The notifier starts
//! with the first tap and stops when the last guard drops or the Home closes.
use std::collections::{BTreeMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::events::{DiagnosticsDenial, TransactionEvent, TransactionEventBatch};
use super::{RefusedTransaction, TransactionTapConfig};
use crate::application_home::owned_holds::{OwnedRuntimeHold, OwnedRuntimeHolds};
use crate::background::thread_site::spawn_named;

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// How long the notifier sleeps between checks when nothing wakes it. A guard
/// drop and Home close wake it at once; this bounds a missed wake only.
const NOTIFIER_RECHECK: Duration = Duration::from_secs(1);

/// Every open tap of one Home and the state of its notifier thread.
#[derive(Default)]
pub(crate) struct TransactionTapRegistry {
    active_taps: AtomicUsize,
    refusal_taps: AtomicUsize,
    state: Mutex<TapState>,
    wake: Condvar,
}

#[derive(Default)]
struct TapState {
    next_key: u64,
    taps: BTreeMap<u64, Arc<TapSink>>,
    notifier_running: bool,
    pending: bool,
    enrolled: bool,
    closed: bool,
}

struct TapSink {
    ring: Mutex<Ring>,
    on_event: WakeCallback,
    refusals: bool,
}

struct Ring {
    events: VecDeque<TransactionEvent>,
    capacity: usize,
    last_seq: u64,
    dropped_total: u64,
    refusals: VecDeque<RefusedTransaction>,
    last_refusal_seq: u64,
    refusals_dropped_total: u64,
}

impl Ring {
    fn push(&mut self, mut event: TransactionEvent) {
        self.last_seq += 1;
        event.seq = self.last_seq;
        if self.events.len() == self.capacity {
            self.events.pop_front();
            self.dropped_total += 1;
        }
        self.events.push_back(event);
    }

    fn push_refusal(&mut self, mut refusal: RefusedTransaction) {
        self.last_refusal_seq += 1;
        refusal.seq = self.last_refusal_seq;
        refusal.after_seq = self.last_seq;
        if self.refusals.len() == self.capacity {
            self.refusals.pop_front();
            self.refusals_dropped_total += 1;
        }
        self.refusals.push_back(refusal);
    }
}

/// Keeps one tap open; dropping it closes the tap.
///
/// Dropping never blocks. A wake already picked up by the notifier may still
/// run once as the guard drops. Dropping it inside its own callback is allowed.
#[must_use = "the tap closes as soon as the guard drops"]
pub struct TransactionTapGuard {
    registry: Arc<TransactionTapRegistry>,
    key: u64,
    sink: Arc<TapSink>,
}

impl std::fmt::Debug for TransactionTapGuard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TransactionTapGuard(..)")
    }
}

impl TransactionTapGuard {
    /// Takes every held event numbered after `seq`; those at or before it are
    /// discarded as already seen. `drain_since(0)` takes everything held.
    /// Every held refusal is taken too.
    pub fn drain_since(&self, seq: u64) -> TransactionEventBatch {
        let mut ring = lock(&self.sink.ring);
        let events = ring
            .events
            .drain(..)
            .filter(|event| event.seq > seq)
            .collect();
        TransactionEventBatch {
            events,
            refusals: ring.refusals.drain(..).collect(),
            dropped_total: ring.dropped_total,
            refusals_dropped_total: ring.refusals_dropped_total,
            latest_seq: ring.last_seq,
        }
    }
}

impl Drop for TransactionTapGuard {
    fn drop(&mut self) {
        let mut state = self.registry.lock();
        if state.taps.remove(&self.key).is_some() {
            self.registry.active_taps.fetch_sub(1, Ordering::Relaxed);
            if self.sink.refusals {
                self.registry.refusal_taps.fetch_sub(1, Ordering::Relaxed);
            }
        }
        drop(state);
        self.registry.wake.notify_all();
    }
}

impl TransactionTapRegistry {
    /// Whether any tap is open: the one load a detached call pays.
    pub(crate) fn is_active(&self) -> bool {
        self.active_taps.load(Ordering::Relaxed) != 0
    }

    /// Whether an open tap keeps refusals: checked once a tap is active.
    pub(crate) fn reports_refusals(&self) -> bool {
        self.refusal_taps.load(Ordering::Relaxed) != 0
    }

    pub(crate) fn active_taps(&self) -> usize {
        self.active_taps.load(Ordering::Relaxed)
    }

    /// Opens a tap. The first tap also enrols the registry in `holds`, so
    /// closing the Home stops the notifier.
    pub(crate) fn subscribe(
        self: &Arc<Self>,
        holds: &OwnedRuntimeHolds,
        config: TransactionTapConfig,
        on_event: WakeCallback,
    ) -> Result<TransactionTapGuard, DiagnosticsDenial> {
        let mut state = self.lock();
        if state.closed {
            return Err(DiagnosticsDenial::HomeClosed);
        }
        if !state.notifier_running {
            let registry = Arc::clone(self);
            if spawn_named("worth-transaction-tap-notifier", move || registry.notify()).is_err() {
                return Err(DiagnosticsDenial::NotifierUnavailable);
            }
            state.notifier_running = true;
        }
        if !state.enrolled {
            let hold: Arc<dyn OwnedRuntimeHold + Send + Sync> = self.clone();
            holds.register_shared(Arc::downgrade(&hold));
            state.enrolled = true;
        }
        let key = state.next_key;
        state.next_key = state.next_key.saturating_add(1);
        let sink = Arc::new(TapSink {
            ring: Mutex::new(Ring {
                events: VecDeque::with_capacity(config.capacity()),
                capacity: config.capacity(),
                last_seq: 0,
                dropped_total: 0,
                refusals: VecDeque::new(),
                last_refusal_seq: 0,
                refusals_dropped_total: 0,
            }),
            on_event,
            refusals: config.reports_refusals(),
        });
        state.taps.insert(key, Arc::clone(&sink));
        self.active_taps.fetch_add(1, Ordering::Relaxed);
        if sink.refusals {
            self.refusal_taps.fetch_add(1, Ordering::Relaxed);
        }
        drop(state);
        Ok(TransactionTapGuard {
            registry: Arc::clone(self),
            key,
            sink,
        })
    }

    /// Appends `event` to every open tap and wakes the notifier. Never runs a
    /// callback.
    pub(super) fn publish(&self, event: TransactionEvent) {
        let mut state = self.lock();
        if state.closed || state.taps.is_empty() {
            return;
        }
        for sink in state.taps.values() {
            lock(&sink.ring).push(event.clone());
        }
        state.pending = true;
        drop(state);
        self.wake.notify_all();
    }

    /// Appends `refusal` to every open tap that keeps refusals and wakes the
    /// notifier. Never runs a callback.
    pub(super) fn publish_refusal(&self, refusal: RefusedTransaction) {
        let mut state = self.lock();
        if state.closed {
            return;
        }
        let mut delivered = false;
        for sink in state.taps.values().filter(|sink| sink.refusals) {
            lock(&sink.ring).push_refusal(refusal.clone());
            delivered = true;
        }
        if !delivered {
            return;
        }
        state.pending = true;
        drop(state);
        self.wake.notify_all();
    }

    /// The notifier loop: wait for a published event, then call a snapshot
    /// of the wake callbacks outside every lock, each isolated from panics.
    fn notify(&self) {
        loop {
            let callbacks = {
                let mut state = self.lock();
                loop {
                    if state.closed || state.taps.is_empty() {
                        state.notifier_running = false;
                        return;
                    }
                    if state.pending {
                        break;
                    }
                    state = match self.wake.wait_timeout(state, NOTIFIER_RECHECK) {
                        Ok((state, _)) => state,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                }
                state.pending = false;
                let taps = state.taps.values();
                taps.map(|sink| Arc::clone(&sink.on_event))
                    .collect::<Vec<_>>()
            };
            for callback in callbacks {
                drop(catch_unwind(AssertUnwindSafe(|| callback())));
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, TapState> {
        lock(&self.state)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Closing the Home stops its tap notifier without waiting for it. Open
/// guards stay drainable; nothing more is published.
impl OwnedRuntimeHold for TransactionTapRegistry {
    fn release(&self) {
        self.lock().closed = true;
        self.wake.notify_all();
    }
}
