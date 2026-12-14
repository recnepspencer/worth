//! Partial eager settlement for a host that advances other persistent
//! inputs between waves. The ordinary verifier, cutoff, journal and cone
//! still own every node transition.

use super::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use super::dependency::{Dep, Holds};
use super::evaluate::{Interrupt, Outcome, Verdict};
use super::{Graph, NodeId, Pending, Reads, SettleReport};
use crate::Error;
use std::sync::Arc;
use worth_exec::{ChargedBytes, Work};
use worth_id::Stamp;

type Completed<K, V, T> = (NodeId, Outcome<K, V>, Option<T>);

/// Private proposals for one host snapshot. Dropping the wave discards
/// all observations, including misses on a partially hydrated graph.
pub struct EvaluatedWave<K, V, R, N, T>
where
    N: GraphStore<K, R>,
{
    owner: Arc<()>,
    snapshot: Arc<()>,
    schema: Arc<super::schema::GraphSchema<K, V, R, N>>,
    revision: Stamp,
    clock: crate::time::Tick,
    skipped: Vec<NodeId>,
    revision_read: bool,
    missing: std::collections::BTreeSet<K>,
    blocked: bool,
    outcomes: Vec<Option<Completed<K, V, T>>>,
}

impl<K, V, R, N: GraphStore<K, R>, T> EvaluatedWave<K, V, R, N, T> {
    /// Auxiliary observations of the completed computations, for checking
    /// host dependencies before the work budget admits this attempt.
    pub fn records(&self) -> impl Iterator<Item = (NodeId, &T)> {
        self.outcomes
            .iter()
            .flatten()
            .filter_map(|(index, _, record)| record.as_ref().map(|r| (*index, r)))
    }
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Invalidate fresh readers whose host-managed predicates changed.
    /// These inputs have no point or range stamp in the graph source.
    pub fn invalidate(&mut self, readers: &[NodeId]) -> Result<Vec<NodeId>, Error<N::Error>> {
        let seeds = self.fresh_nodes(readers)?;
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        self.branch.scratch.wave_snapshot.take();
        self.branch.hydrated.forget();
        for &node in &seeds {
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.recompute = true;
            }
        }
        Ok(self.mark_seeds(self.revision(), &seeds).entered().to_vec())
    }

    fn fresh_nodes(&self, nodes: &[NodeId]) -> Result<Vec<usize>, Error<N::Error>> {
        let mut found = Vec::with_capacity(nodes.len());
        for &node in nodes {
            self.check(node)?;
            if !self.schema.derived(node.index()).is_some_and(|d| {
                d.mode() == super::EvaluationMode::Fresh
                    && d.temporal.is_none()
                    && d.predicate.is_none()
            }) {
                return Err(Error::InvalidRecord { node });
            }
            found.push(node.index());
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// Evaluate selected fresh nodes against a single accepted host snapshot.
    /// The host supplies the same pure computation bound to this snapshot.
    /// Commit its auxiliary observations only for completed computations,
    /// including equal outputs. Blocked nodes remain marked for a later wave.
    pub fn settle_wave<T: Send>(
        &mut self,
        nodes: &[NodeId],
        work: &Work,
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N>) -> Result<(V, T), Pending> + Sync,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), Error<N::Error>> {
        let wave = super::wave::Wave::new();
        let outcomes = self.run_wave(nodes, work, compute, &wave, |_| {})?;
        self.apply_wave(outcomes.into_iter().flatten())
    }

    /// As in [Self::settle_wave], but leave the graph untouched. The host
    /// must validate its auxiliary observations against every intervening
    /// write, even for equal outputs. Use [Self::wave_holds] to reject a
    /// stale attempt before admitting its work, then [Self::accept_wave]
    /// to install it. A fork or rehydration cannot accept this proposal.
    pub fn evaluate_wave<T: Send>(
        &self,
        nodes: &[NodeId],
        work: &Work,
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N>) -> Result<(V, T), Pending> + Sync,
    ) -> Result<EvaluatedWave<K, V, R, N, T>, Error<N::Error>> {
        let observed = super::wave::Speculation::new();
        let mut wave = super::wave::Wave::new();
        wave.speculation = Some(&observed);
        let mut skipped = Vec::new();
        let outcomes = self.run_wave(nodes, work, compute, &wave, |id| skipped.push(id))?;
        let scratch = &self.branch.scratch;
        Ok(EvaluatedWave {
            owner: scratch.wave_owner.get_or_init(|| Arc::new(())).clone(),
            snapshot: scratch.wave_snapshot.get_or_init(|| Arc::new(())).clone(),
            schema: self.schema.clone(),
            revision: self.revision(),
            clock: self.branch.clock,
            skipped,
            revision_read: observed.revision_read.get().is_some(),
            blocked: observed.blocked.get().is_some(),
            missing: observed
                .missing
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            outcomes,
        })
    }

    fn run_wave<'g, T: Send>(
        &'g self,
        nodes: &[NodeId],
        work: &Work,
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N>) -> Result<(V, T), Pending> + Sync,
        wave: &'g super::wave::Wave<'g, K, R>,
        mut skip: impl FnMut(NodeId),
    ) -> Result<Vec<Option<Completed<K, V, T>>>, Error<N::Error>> {
        let mut ready = self.fresh_nodes(nodes)?;
        ready.retain(|&node| {
            let marked = self.branch.marks[node];
            if !marked {
                skip(self.id(node));
            }
            marked
        });
        work.map_ordered(&ready, |piece, &node| {
            piece.charge(1, ChargedBytes::ZERO)?;
            let mut observations = None;
            let result = self.evaluate_with(node, Some(wave), |_, reads| {
                let (value, record) = compute(self.id(node), reads)?;
                observations = Some(record);
                Ok(value)
            });
            match result {
                Ok(outcome) => Ok(Some((self.id(node), outcome, observations))),
                Err(Interrupt::Blocked(_)) => Ok(None),
                Err(Interrupt::Failed(e)) => Err(e),
            }
        })
    }

    pub(super) fn note_unbound(&self, wave: Option<&super::wave::Wave<'_, K, R>>, key: &K) {
        let local = wave
            .and_then(|wave| wave.speculation)
            .map(|obs| &obs.missing);
        if let Some(missing) = local.or(self.branch.scratch.unbound.as_ref()) {
            missing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.clone());
        }
    }

    /// A blocked attempt cannot justify a later bucket. Validate both the
    /// path through the previous cutoff and the new dynamic observations.
    pub fn wave_holds<T>(&self, wave: &EvaluatedWave<K, V, R, N, T>) -> bool {
        !wave.blocked && wave.outcomes.iter().all(Option::is_some) && self.admissible(wave)
    }

    fn admissible<T>(&self, wave: &EvaluatedWave<K, V, R, N, T>) -> bool {
        let scratch = &self.branch.scratch;
        if !scratch
            .wave_owner
            .get()
            .is_some_and(|owner| Arc::ptr_eq(owner, &wave.owner))
        {
            return false;
        }
        // An unread async response can expire without a wake or a new stamp.
        if wave.clock != self.branch.clock
            || wave
                .skipped
                .iter()
                .any(|&id| self.check(id).is_err() || self.branch.marks[id.index()])
        {
            return false;
        }
        let rebound = !Arc::ptr_eq(&self.schema, &wave.schema);
        if !rebound
            && self.revision() == wave.revision
            && scratch
                .wave_snapshot
                .get()
                .is_some_and(|s| Arc::ptr_eq(s, &wave.snapshot))
        {
            // Including partial progress in a bucket with blocked siblings.
            return true;
        }
        if wave.blocked
            || (rebound && !wave.missing.is_empty())
            || (wave.revision_read && wave.revision != self.revision())
        {
            return false;
        }
        wave.outcomes.iter().all(|entry| {
            entry.as_ref().is_some_and(|(node, outcome, _)| {
                self.outcome_holds(*node, outcome, wave.revision, rebound)
            })
        })
    }

    fn outcome_holds(
        &self,
        id: NodeId,
        outcome: &Outcome<K, V>,
        base: Stamp,
        rebound: bool,
    ) -> bool {
        let node = id.index();
        if self.check(id).is_err() || !self.branch.marks[node] {
            return false;
        }
        let Some(slot) = self.branch.slots.get(node) else {
            return false;
        };
        let computed = matches!(outcome.verdict, Verdict::Computed { .. });
        if slot.evaluated && !slot.recompute {
            if !self.verify(node, &slot.deps, None).is_ok_and(|check| {
                check.changed == computed && check.range_checks == outcome.range_checks
            }) {
                return false;
            }
        } else if !computed || outcome.range_checks != 0 {
            return false;
        }
        match &outcome.verdict {
            Verdict::Computed { value: None, .. } => false,
            Verdict::Computed { deps, .. } => deps.observed().enumerate().all(|(at, dep)| {
                self.binding_holds(&dep, base, rebound)
                    && matches!(self.holds(&dep, None, at), Ok(Holds::Yes))
            }),
            Verdict::Clean(_) => !rebound,
            Verdict::Held { .. } => false,
        }
    }

    fn binding_holds(&self, dep: &Dep<K>, base: Stamp, rebound: bool) -> bool {
        match dep {
            // A new binding can shadow a point without a row write.
            Dep::Row { source, key, .. } => !rebound || self.producer_of(*source, key).is_none(),
            // An already-current stamp cannot distinguish a second
            // publication at the same revision, nor a reused slot.
            // A recomputing tolerant reader still samples the exact value.
            Dep::Node {
                node,
                seen,
                tolerant,
            } => {
                !rebound && *seen != base && (!*tolerant || self.change_stamp(*node, false) < base)
            }
            // The row summary excludes virtual keys. Conservatively
            // retry prefixes containing producers, even across cutoff.
            Dep::Range { source, keys, .. } => self.source_state(*source).is_ok_and(|state| {
                let Ok(count) = state.produced.range_summary(&keys.low..=&keys.high);
                count.get() == 0
            }),
        }
    }

    /// Install a validated wave through the ordinary journal. The host
    /// may accept a partially blocked wave only on its original snapshot.
    pub fn accept_wave<T>(
        &mut self,
        wave: EvaluatedWave<K, V, R, N, T>,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), Error<N::Error>> {
        if !self.admissible(&wave) {
            return Err(Error::StaleStamp {
                current: self.revision(),
                presented: wave.revision,
            });
        }
        let result = self.apply_wave(wave.outcomes.into_iter().flatten())?;
        if let Some(missing) = &mut self.branch.scratch.unbound {
            missing
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(wave.missing);
        }
        Ok(result)
    }

    fn apply_wave<T>(
        &mut self,
        mut outcomes: impl Iterator<Item = Completed<K, V, T>>,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), Error<N::Error>> {
        let savepoint = self.savepoint();
        let mut report = SettleReport::default();
        let mut records = Vec::new();
        let result = outcomes.try_for_each(|(node, outcome, record)| {
            self.apply(node.index(), outcome, &mut report)?;
            if let Some(record) = record {
                records.push((node, record));
            }
            Ok(())
        });
        self.conclude(savepoint, result)?;
        if !self.branch.marks.any() {
            self.branch.frontier.clear();
        }
        Ok((report, records))
    }
}
