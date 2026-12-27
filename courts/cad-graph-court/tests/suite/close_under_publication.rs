//! A close racing a publication that is still syncing: the publication
//! has installed its root under the writer lock but not yet made it
//! durable or visible to readers. The close takes its census from that
//! installed root, so a claim in its sync window holds the home open.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use cad_graph_court::{clock, config, reader, schema, SCOPE};
use worth_home::Home;
use worth_relational::{EffectIntent, EffectPayload, EffectState, Error, MAIN};
use worth_store::{
    AchievedDurability, Error as StoreError, Media, MediaCounterObserver, RamDisk, RamMedia,
    SyncStrength,
};
use worth_value::InlineBytes;

use super::court_home::face_in;

/// Stalls the first sync after it is armed until the test releases it.
#[derive(Default)]
struct Gate {
    armed: AtomicBool,
    /// (a sync is waiting, the test released it)
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Gate {
    fn stall(&self) {
        if !self.armed.swap(false, Ordering::SeqCst) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }

    fn await_stalled(&self) {
        let state = self.state.lock().unwrap();
        let (state, timeout) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(10), |state| !state.0)
            .unwrap();
        assert!(!timeout.timed_out(), "the claim never reached its sync");
        drop(state);
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

/// RAM media whose syncs pass through a [`Gate`].
struct Stalling {
    inner: RamMedia,
    gate: Arc<Gate>,
}

impl Media for Stalling {
    fn lock(&self) -> Result<worth_store::WriterLease, StoreError> {
        self.inner.lock()
    }
    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, StoreError> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, StoreError> {
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, StoreError> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, StoreError> {
        self.gate.stall();
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), StoreError> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), StoreError> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), StoreError> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, StoreError> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

#[test]
fn a_close_during_a_claims_sync_counts_the_claim_and_waits_for_it() {
    let gate = Arc::new(Gate::default());
    let media = Stalling {
        inner: RamMedia::new(&RamDisk::new()),
        gate: gate.clone(),
    };
    let home = Home::open(
        media,
        schema(Arc::new(AtomicUsize::new(0))),
        config(&clock()),
    )
    .unwrap()
    .0;
    home.act(MAIN, reader).unwrap();
    let effect = home
        .act(MAIN, |tx| {
            face_in(tx, SCOPE, 1)?;
            tx.enqueue_effect(EffectIntent {
                destination: 9,
                operation: 1,
                payload: EffectPayload::Inline(InlineBytes::from_array(&[1])),
                max_sends: None,
            });
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0];
    gate.armed.store(true, Ordering::SeqCst);
    let (closed, claim) = thread::scope(|scope| {
        let claiming = scope.spawn(|| home.drive_effects(&super::effect_reports::Sure, 1));
        gate.await_stalled();
        // The sync resumes on its own: a close that missed the claim and
        // went on to checkpoint would otherwise wait on it forever.
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(200));
            gate.release();
        });
        let closed = home.close();
        (closed, claiming.join().unwrap())
    });
    match closed {
        Err(Error::HoldersRemain(census)) => assert_eq!(census.in_flight_effects, 1),
        other => panic!("a claim in its sync window holds the home open, got {other:?}"),
    }
    assert!(matches!(claim, Err(Error::HomeClosed)));
    assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
    home.close().unwrap();
}
