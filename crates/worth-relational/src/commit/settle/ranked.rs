//! Work admits just the serial prefix. Once a new node preempts the
//! planned frontier, the remaining attempts become uncharged skips.
use super::{
    fence_reads, materialize, BTreeSet, BlobStore, DerivedReport, Error, NodeId, Pending, Stages,
    Target, Tx, Work,
};
use crate::derived::wave::{Bucket, Frontier};
use crate::rows::RowSpace;
use std::sync::RwLock;

pub(super) struct Publication<'a> {
    pub(super) tx: &'a mut Tx,
    pub(super) names: &'a mut Pending,
    pub(super) targets: &'a mut BTreeSet<Target>,
    pub(super) report: &'a mut DerivedReport,
    pub(super) blobs: Option<&'a BlobStore>,
    pub(super) clock: u64,
}

struct Writes {
    phases: Vec<Phase>,
    stop: bool,
}
struct Phase {
    before: RowSpace,
    after: RowSpace,
    changes: std::ops::Range<usize>,
}

#[derive(Clone, Copy)]
enum Cursor {
    Snapshot,
    Prefix,
    Stopped,
}

impl Publication<'_> {
    /// Workers borrow the same immutable stage. Work joins them before
    /// apply takes the exclusive borrow, so retries see all accepted roots
    /// without forking the dirty graph or the transaction for each rank.
    pub(super) fn ranked(
        &mut self,
        stages: &mut Stages<'_>,
        work: &Work,
        window: &[Bucket],
    ) -> Result<bool, Error> {
        let shared = RwLock::new(stages);
        let schema = self.tx.schema.clone();
        let mut blocked = false;
        let mut buckets = window.iter().peekable();
        work.speculate_ordered_waves(
            &Cursor::Snapshot,
            window,
            |_, _| true,
            |piece, cursor, bucket| {
                // A known dependency reserves its position without running
                // the producer. The conflict check requests it on the prefix.
                if matches!(cursor, Cursor::Stopped)
                    || bucket.deferred && matches!(cursor, Cursor::Snapshot)
                {
                    return Ok(((), None));
                }
                let current = shared
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let indexes = current
                    .indexes
                    .as_ref()
                    .ok_or(Error::Corrupt("missing staged indexes"))?;
                let attempt =
                    current
                        .state
                        .propose(bucket, (&current.materialized.1, indexes), piece)?;
                Ok(((), Some(attempt)))
            },
            |prefix: &[Writes], attempt| {
                if prefix.last().is_some_and(|write| write.stop) {
                    return true;
                }
                let Some(attempt) = attempt else { return true };
                let current = shared
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let writes = prefix.iter().flat_map(|w| &w.phases).map(|write| {
                    let changes = current.materialized.0.get(write.changes.clone())?;
                    Some((&write.before, &write.after, changes))
                });
                !current.state.reusable(attempt, &schema, writes)
            },
            |cursor, (), attempt| {
                let bucket = buckets
                    .next()
                    .ok_or(Error::Corrupt("missing planned rank"))?;
                let mut current = shared
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut phases = Vec::new();
                let mut stop = true;
                if let Some(attempt) = attempt {
                    let accepted = current.state.accept(bucket, attempt, self.report)?;
                    blocked = accepted.is_empty();
                    stop = blocked || !self.record(&mut current, accepted, &mut phases)?;
                    if !stop && let Some(next) = buckets.peek() {
                        stop = !self.ready(&mut current, next, work, &mut phases)?;
                    }
                }
                *cursor = if stop {
                    Cursor::Stopped
                } else {
                    Cursor::Prefix
                };
                Ok::<_, Error>(Writes { phases, stop })
            },
        )?;
        Ok(blocked)
    }

    /// A new grid or rank projection is its own serial phase. Drain it
    /// before testing the next rank, retaining each phase's write set.
    fn ready(
        &mut self,
        stages: &mut Stages<'_>,
        next: &Bucket,
        work: &Work,
        phases: &mut Vec<Phase>,
    ) -> Result<bool, Error> {
        loop {
            let indexes = stages
                .indexes
                .as_ref()
                .ok_or(Error::Corrupt("missing staged indexes"))?;
            let roots = (&stages.materialized.1, indexes);
            match stages
                .state
                .frontier(&self.tx.schema, roots, next, work, self.report)?
            {
                Frontier::Ready => return Ok(true),
                Frontier::Rescan => return Ok(false),
                Frontier::Settled(nodes) => {
                    if !self.record(stages, nodes, phases)? {
                        return Ok(false);
                    }
                }
            }
        }
    }

    fn record(
        &mut self,
        stages: &mut Stages<'_>,
        nodes: Vec<NodeId>,
        phases: &mut Vec<Phase>,
    ) -> Result<bool, Error> {
        let before = stages.materialized.1.clone();
        let start = stages.materialized.0.len();
        let settled = self.publish(stages, nodes, Vec::new())?;
        if start != stages.materialized.0.len() {
            phases.push(Phase {
                before,
                after: stages.materialized.1.clone(),
                changes: start..stages.materialized.0.len(),
            });
        }
        Ok(settled)
    }

    pub(super) fn publish(
        &mut self,
        stages: &mut Stages<'_>,
        mut touched: Vec<NodeId>,
        changed: Vec<NodeId>,
    ) -> Result<bool, Error> {
        let state = &mut stages.state;
        let schema = &self.tx.schema;
        if stages.indexes.is_some() {
            if state.expand(
                schema,
                &stages.materialized.0,
                &touched,
                self.clock,
                stages.observes,
            )? {
                return Ok(false);
            }
            for target in state.wake_readers_of(touched.iter().copied()) {
                state.declare_for_phase(schema, &stages.materialized.1, target, stages.observes)?;
            }
        }
        fence_reads(self.tx, state, &touched)?;
        // Reconcile even equal results against a rebased or replayed head.
        touched.extend(changed);
        touched.sort_unstable();
        touched.dedup();
        for node in touched.iter().copied() {
            if let Some(target) = state.target_of(node) {
                state.touch(target);
                self.targets.insert(target);
            }
        }
        let advanced = stages.advance(self.tx, |tx, s| {
            materialize(tx, &s.state, &touched, self.blobs, self.names)
        })?;
        Ok(advanced || stages.indexes.is_some())
    }
}
