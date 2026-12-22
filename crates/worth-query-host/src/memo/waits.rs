//! Who waits for whom among concurrent producers. A thread that would close
//! a cycle is refused before it parks, because nothing could wake it.

use std::collections::BTreeSet;

use crate::Error;

type Thread = std::thread::ThreadId;

/// The threads parked on computations keyed by `K`, and the workers running
/// demands for a thread that waits for them.
pub(super) struct Waits<K> {
    parked: Vec<(Thread, K)>,
    /// Each worker with its parent and when the parent began to wait.
    forks: Vec<(Thread, (Thread, u64))>,
}

impl<K: Copy + Ord> Waits<K> {
    pub(super) const fn new() -> Self {
        Self {
            parked: Vec::new(),
            forks: Vec::new(),
        }
    }

    /// Records that `caller` waits for `key`, or refuses if `key` cannot
    /// settle until `caller` goes on, a wait for itself included. `leader`
    /// answers who computes a key and since when.
    pub(super) fn park(
        &mut self,
        caller: Thread,
        key: K,
        leader: impl Fn(&K) -> Option<(Thread, u64)>,
    ) -> Result<(), Error> {
        let (mut reached, mut next) = (BTreeSet::new(), vec![key]);
        while let Some(key) = next.pop() {
            let Some(lead) = leader(&key).filter(|_| reached.insert(key)) else {
                continue;
            };
            if self.holds(caller, lead) {
                return Err(Error::CyclicProducerDependency);
            }
            let blocking = self.parked.iter().filter(|(t, _)| self.holds(*t, lead));
            next.extend(blocking.map(|(_, key)| *key));
        }
        self.parked.push((caller, key));
        Ok(())
    }

    /// Whether what `leader` computes since `began` settles only after
    /// `thread` goes on: the thread is the leader, or runs a demand the
    /// leader forked meanwhile. What the leader began after the fork is a
    /// sibling demand's.
    fn holds(&self, thread: Thread, (leader, began): (Thread, u64)) -> bool {
        let (mut thread, mut until) = (thread, u64::MAX);
        loop {
            if leader == thread && began < until {
                return true;
            }
            let Some((_, fork)) = self.forks.iter().find(|(worker, _)| *worker == thread) else {
                return false;
            };
            (thread, until) = *fork;
        }
    }

    pub(super) fn join(&mut self, worker: Thread, parent: (Thread, u64)) {
        self.forks.push((worker, parent));
    }

    pub(super) fn leave(&mut self, worker: Thread) {
        self.forks.retain(|(joined, _)| *joined != worker);
    }

    pub(super) fn settled(&mut self, key: K) {
        self.parked.retain(|(_, waited)| *waited != key);
    }
}
