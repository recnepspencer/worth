//! Speculate by rank, then publish one canonical bucket at a time. The
//! cache survives projection passes and any newly discovered child stage.
use super::{
    fence_reads, materialize, BTreeSet, DerivedReport, Error, NodeId, Pending, Stages, Target, Tx,
    Work,
};
use crate::derived::wave::{Bucket, OrderKey, Proposal};
use crate::indexes::IndexSet;
use crate::rows::{RowChange, RowSpace};
use crate::schema::ProducerFailure;
use std::collections::BTreeMap;
use std::sync::Mutex;
use worth_exec::{budget_of, issue_root_work, uncancellable_token, ExecutionRequestPolicy};

pub(super) fn staged(indexes: &Option<IndexSet>) -> Result<&IndexSet, Error> {
    indexes
        .as_ref()
        .ok_or(Error::Corrupt("missing staged indexes"))
}

pub(super) struct Publication<'a> {
    pub(super) tx: &'a mut Tx,
    pub(super) names: &'a mut Pending,
    pub(super) targets: &'a mut BTreeSet<Target>,
    pub(super) report: &'a mut DerivedReport,
    pub(super) clock: u64,
}

#[derive(Default)]
pub(super) struct Cache {
    pending: BTreeMap<OrderKey, Attempt>,
    phases: Vec<Phase>,
    previous: Option<u64>,
}

struct Attempt {
    proposal: Proposal,
    private: Vec<RowChange>,
    retained: bool,
}

struct Phase {
    before: RowSpace,
    after: RowSpace,
    changes: std::ops::Range<usize>,
}

impl Cache {
    pub(super) fn before(&self, stages: &Stages<'_>) -> Option<(RowSpace, usize)> {
        (!self.pending.is_empty())
            .then(|| (stages.materialized.1.clone(), stages.materialized.0.len()))
    }

    pub(super) fn record(&mut self, before: Option<(RowSpace, usize)>, stages: &Stages<'_>) {
        if let Some((rows, start)) = before
            && start < stages.materialized.0.len()
        {
            self.phases.push(Phase {
                before: rows,
                after: stages.materialized.1.clone(),
                changes: start..stages.materialized.0.len(),
            });
        }
    }

    fn take(
        &mut self,
        bucket: &Bucket,
        publication: &Publication<'_>,
        changes: &[RowChange],
    ) -> Option<Attempt> {
        let rank = bucket.order.1;
        if self.previous.replace(rank) == Some(rank) {
            // A newly ready child preempted the next planned rank.
            for (key, attempt) in &mut self.pending {
                if key.1 > rank {
                    attempt.retained = true;
                }
            }
        }
        let mut attempt = self.pending.remove(&bucket.order)?;
        // The private prefix must be the exact suffix of real publications,
        // modulo their serial phase numbers. Don't test the worker's own
        // writes as external predicate conflicts.
        let start = changes.len().checked_sub(attempt.private.len())?;
        let actual = changes.get(start..)?;
        if !attempt
            .proposal
            .translate(&attempt.private, actual, publication.clock)
        {
            return None;
        }
        let external = self
            .phases
            .iter()
            .take_while(|p| p.changes.start < start)
            .map(|p| Some((&p.before, &p.after, changes.get(p.changes.clone())?)));
        attempt
            .proposal
            .reusable(&publication.tx.schema, external)
            .then_some(attempt)
    }
}

impl Publication<'_> {
    pub(super) fn ranked(
        &mut self,
        stages: &mut Stages<'_>,
        work: &Work,
        window: &[Bucket],
        cache: &mut Cache,
    ) -> Result<bool, Error> {
        let bucket = window
            .first()
            .ok_or(Error::Corrupt("missing ranked frontier"))?;
        cache.pending.retain(|key, _| *key >= bucket.order);
        if cache.pending.is_empty() {
            *cache = Cache::default();
            self.speculate(stages, window, work, cache)?;
        }
        let before = cache.before(stages);
        let roots = (&stages.materialized.1, staged(&stages.indexes)?);
        let (nodes, reused) =
            if let Some(attempt) = cache.take(bucket, self, &stages.materialized.0) {
                let (nodes, reused) = stages.state.accept(
                    bucket,
                    roots,
                    attempt.proposal,
                    work,
                    self.report,
                    stages.canonical,
                )?;
                if reused {
                    self.report.speculated_accepted += 1;
                    self.report.retained_across_rescan += usize::from(attempt.retained);
                } else {
                    self.report.settlement_waves += 1;
                }
                (nodes, reused)
            } else {
                (
                    stages
                        .state
                        .settle_bucket(
                            bucket.nodes.clone(),
                            roots,
                            work,
                            self.report,
                            stages.canonical,
                        )?
                        .0,
                    false,
                )
            };
        if !reused {
            cache.pending.retain(|key, _| key.1 != bucket.order.1);
        }
        if nodes.is_empty() {
            return Ok(true);
        }
        if !self.publish(stages, nodes, Vec::new(), None)? {
            *cache = Cache::default();
        }
        cache.record(before, stages);
        Ok(false)
    }

    fn speculate(
        &mut self,
        stages: &Stages<'_>,
        window: &[Bucket],
        work: &Work,
        cache: &mut Cache,
    ) -> Result<(), Error> {
        let ready: Vec<_> = window.iter().filter(|b| !b.deferred).collect();
        if ready.len() < 2 {
            return Ok(());
        }
        self.report.settlement_waves += 1;
        self.report.max_in_flight = self.report.max_in_flight.max(ready.len());
        let tx = Mutex::new(&mut *self.tx);
        let names = &*self.names;
        let clock = self.clock;
        let chains = work.map_ordered(&ready, |piece, bucket| {
            let mut chain = Chain::default();
            let fork = tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .settlement_overlay(&stages.materialized.1);
            if let Ok(mut overlay) = fork {
                let mut publication = Publication {
                    tx: &mut overlay,
                    names: &mut names.clone(),
                    targets: &mut BTreeSet::new(),
                    report: &mut DerivedReport::default(),
                    clock,
                };
                // A speculative error only cuts this chain short. The real
                // frontier decides whether that error is reachable at all.
                if chain.run(&mut publication, stages, bucket, piece).is_err() {
                    piece.check_stop()?;
                }
            }
            Ok::<_, Error>(chain)
        })?;
        for chain in chains {
            self.report.speculated_attempted += chain.tried;
            cache.pending.extend(chain.pending);
        }
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        stages: &mut Stages<'_>,
        mut touched: Vec<NodeId>,
        changed: Vec<NodeId>,
        refusals: Option<&mut Vec<Target>>,
    ) -> Result<bool, Error> {
        let state = &mut stages.state;
        let schema = &self.tx.schema;
        if stages.indexes.is_some() {
            if state.expand(
                schema,
                (!stages.private).then_some(stages.materialized.0.as_slice()),
                stages.entered.is_some().then_some(&stages.materialized.1),
                &touched,
                self.clock,
                stages.observes,
            )? {
                return Ok(false);
            }
            // Hydrate the entire attempt first. A refused read can be
            // missing a cold binding or a posting from a successful peer.
            if let Some(deferred) = refusals {
                touched.retain(|&node| {
                    if let Ok(Some(Err(ProducerFailure::Refused(_)))) = state.graph.peek(node)
                        && let Some(target) = state.target_of(node)
                    {
                        deferred.push(target);
                        return false;
                    }
                    true
                });
            }
            for target in state.wake_readers_of(touched.iter().copied()) {
                if let Some(node) = state.declare_for_phase(
                    schema,
                    &stages.materialized.1,
                    target,
                    stages.observes,
                )? && let Some(delta) = &mut stages.entered
                {
                    delta.push(node);
                }
            }
        }
        fence_reads(self.tx, state, &touched)?;
        // Reconcile even equal results against a rebased or replayed head.
        touched.extend(changed);
        if stages.entered.is_none() {
            touched.sort_unstable();
            touched.dedup();
        }
        for node in touched.iter().copied() {
            if let Some(target) = state.target_of(node) {
                state.touch(target);
                self.targets.insert(target);
            }
        }
        let advanced = stages.advance(self.tx, |tx, s| {
            materialize(tx, &s.state, &touched, self.names)
        })?;
        // A reader this wave woke, or declared, waits for the names it planned.
        (stages.state).hold_unnamed(&self.tx.schema, self.names.unnamed())?;
        Ok(advanced || stages.indexes.is_some())
    }
}

#[derive(Default)]
struct Chain {
    tried: usize,
    pending: BTreeMap<OrderKey, Attempt>,
}

impl Chain {
    fn run(
        &mut self,
        publication: &mut Publication<'_>,
        snapshot: &Stages<'_>,
        first: &Bucket,
        piece: &Work,
    ) -> Result<(), Error> {
        // The parent lease owns parallelism. Only the canonical graph charges
        // the request, once per reached node, including failures and cutoffs.
        let local = issue_root_work(
            ExecutionRequestPolicy::Serial,
            budget_of(piece),
            uncancellable_token(),
        );
        let base = &snapshot.state;
        let mut stages = Stages {
            entered: None,
            projected: Default::default(),
            private: true,
            canonical: false,
            state: base.clone(),
            causes: snapshot.causes.clone(),
            indexes: snapshot.indexes.clone(),
            materialized: (Vec::new(), snapshot.materialized.1.clone()),
            phase: snapshot.phase,
            observes: snapshot.observes,
        };
        let mut bucket = first;
        let mut next;
        let rank = first.order.1;
        let schema = publication.tx.schema.clone();
        loop {
            piece.checkpoint()?;
            let roots = (&stages.materialized.1, staged(&stages.indexes)?);
            let nodes = if bucket.order.0 == 0 {
                stages
                    .state
                    .settle_bucket(
                        bucket.nodes.clone(),
                        roots,
                        &local,
                        publication.report,
                        stages.canonical,
                    )?
                    .0
            } else {
                if self
                    .pending
                    .last_key_value()
                    .is_some_and(|(key, _)| *key >= bucket.order)
                {
                    break;
                }
                self.tried += 1;
                let Some(proposal) = stages.state.propose(bucket, roots, base, &local)? else {
                    break;
                };
                self.pending.insert(
                    bucket.order,
                    Attempt {
                        proposal,
                        private: stages.materialized.0.clone(),
                        retained: false,
                    },
                );
                if !schema.derived().iter().any(|decl| {
                    matches!(decl.order(), crate::schema::Order::Ranked { stage, .. } if stage > bucket.order.2)
                }) {
                    break;
                }
                bucket.nodes.clone()
            };
            if nodes.is_empty() || !publication.publish(&mut stages, nodes, Vec::new(), None)? {
                break;
            }
            let Some(causes) = &stages.causes else { break };
            next =
                stages
                    .state
                    .next_private(&schema, &stages.materialized.1, rank, causes, base)?;
            let Some(ref following) = next else { break };
            bucket = following;
        }
        Ok(())
    }
}
