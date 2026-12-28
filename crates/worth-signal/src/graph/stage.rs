//! Partial eager settlement for a host that advances other persistent
//! inputs between waves. The ordinary verifier, cutoff, journal and cone
//! still own every node transition.

use super::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use super::evaluate::{Interrupt, Outcome};
use super::{Graph, NodeId, Pending, Reads, SettleReport};
use crate::{Error, StoreFault};
use std::sync::Arc;
use worth_exec::{ChargedBytes, Work};
use worth_id::Stamp;
use worth_ptree::RegionLaw;

type Attempt<K, V, T, G> = Result<(NodeId, Outcome<K, V, G>, Option<T>), (NodeId, NodeId)>;

/// One settled state of one graph. The three `Arc`s compare by pointer: two
/// forks can stand at one revision with different rows, but each has its own
/// tokens, and a savepoint, a reschedule or a hydration retires them.
pub(super) struct SnapshotId<K, V, R, N, G: RegionLaw>
where
    N: GraphStore<K, R>,
{
    owner: Arc<()>,
    snapshot: Arc<()>,
    schema: Arc<super::schema::GraphSchema<K, V, R, N, G>>,
    revision: Stamp,
    clock: crate::time::Tick,
}

/// Private proposals for one host snapshot. Dropping the wave discards
/// all observations, including misses on a partially hydrated graph.
pub struct EvaluatedWave<K, V, R, N, G: RegionLaw, T>
where
    N: GraphStore<K, R>,
{
    at: SnapshotId<K, V, R, N, G>,
    skipped: Vec<NodeId>,
    missing: std::collections::BTreeSet<(K, NodeId)>,
    blocked: bool,
    outcomes: Vec<Attempt<K, V, T, G>>,
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Runs settled fresh readers again though nothing they read changed: a
    /// host schedules a retry once an output they need is ready. A changed
    /// input never arrives this way. Its commit marks every reader.
    pub fn reschedule(&mut self, readers: &[NodeId]) -> Result<Vec<NodeId>, Error> {
        self.revisit(readers, true)
    }

    /// Marks settled fresh readers without asking them to run: each settles
    /// again from its recorded reads, and runs only if one of them changed.
    /// A host puts back the rest of a wave it could not accept whole.
    pub fn recheck(&mut self, readers: &[NodeId]) -> Result<Vec<NodeId>, Error> {
        self.revisit(readers, false)
    }

    fn revisit(&mut self, readers: &[NodeId], recompute: bool) -> Result<Vec<NodeId>, Error> {
        let seeds = self.fresh_nodes(readers)?;
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        self.branch.scratch.wave_snapshot.take();
        self.branch.hydrated.forget();
        for &node in &seeds {
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.recompute |= recompute;
            }
        }
        Ok(self.mark_seeds(self.revision(), &seeds).entered().to_vec())
    }

    fn fresh_nodes(&self, nodes: &[NodeId]) -> Result<Vec<usize>, Error> {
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
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N, G>) -> Result<(V, T), Pending> + Sync,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), StoreFault<N::Error>> {
        let wave = super::wave::Wave::new();
        let outcomes = self.run_wave(nodes, work, compute, &wave, |_| {})?;
        self.apply_wave(outcomes.into_iter())
    }

    /// As in [Self::settle_wave], but leave the graph untouched. Only the
    /// original snapshot can install the wave. A host transferring a pure
    /// result must separately check its own observations and use
    /// [Reads::replay_exact] during ordinary settlement on the destination.
    pub fn evaluate_wave<T: Send>(
        &self,
        nodes: &[NodeId],
        work: &Work,
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N, G>) -> Result<(V, T), Pending> + Sync,
    ) -> Result<EvaluatedWave<K, V, R, N, G, T>, StoreFault<N::Error>> {
        let observed = super::wave::Speculation::new();
        let mut wave = super::wave::Wave::new();
        wave.speculation = Some(&observed);
        let mut skipped = Vec::new();
        let outcomes = self.run_wave(nodes, work, compute, &wave, |id| skipped.push(id))?;
        Ok(EvaluatedWave {
            at: self.snapshot_id(),
            skipped,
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
        compute: impl Fn(NodeId, &mut Reads<'_, K, V, R, N, G>) -> Result<(V, T), Pending> + Sync,
        wave: &'g super::wave::Wave<'g, K, R>,
        mut skip: impl FnMut(NodeId),
    ) -> Result<Vec<Attempt<K, V, T, G>>, StoreFault<N::Error>> {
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
                Ok(outcome) => Ok(Ok((self.id(node), outcome, observations))),
                Err(Interrupt::Blocked(writer)) => Ok(Err((self.id(node), self.id(writer)))),
                Err(Interrupt::Failed(e)) => Err(e),
            }
        })
    }

    pub(super) fn note_unbound(
        &self,
        wave: Option<&super::wave::Wave<'_, K, R>>,
        (key, reader): (&K, NodeId),
    ) {
        let local = wave
            .and_then(|wave| wave.speculation)
            .map(|obs| &obs.missing);
        if let Some(missing) = local.or(self.branch.scratch.unbound.as_ref()) {
            missing
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert((key.clone(), reader));
        }
    }

    /// All members completed or were already clean on this snapshot.
    /// A blocked attempt cannot justify evaluating a later bucket.
    pub fn wave_holds<T>(&self, wave: &EvaluatedWave<K, V, R, N, G, T>) -> bool {
        !wave.blocked && wave.outcomes.iter().all(Result::is_ok) && self.admissible(wave)
    }

    fn admissible<T>(&self, wave: &EvaluatedWave<K, V, R, N, G, T>) -> bool {
        // Partial progress is safe only on the same immutable snapshot.
        // An unread async response can expire without a wake or a new stamp.
        self.stands(&wave.at)
            && wave
                .skipped
                .iter()
                .all(|&id| self.check(id).is_ok() && !self.branch.marks[id.index()])
    }

    /// This graph as it stands, until it next changes.
    pub(super) fn snapshot_id(&self) -> SnapshotId<K, V, R, N, G> {
        let scratch = &self.branch.scratch;
        SnapshotId {
            owner: scratch.wave_owner.get_or_init(Default::default).clone(),
            snapshot: scratch.wave_snapshot.get_or_init(Default::default).clone(),
            schema: self.schema.clone(),
            revision: self.revision(),
            clock: self.branch.clock,
        }
    }

    /// Whether this is the graph `at` names, still in that state. A new
    /// producer can shadow a point without changing its row, so the schema
    /// is part of the state.
    pub(super) fn stands(&self, at: &SnapshotId<K, V, R, N, G>) -> bool {
        let scratch = &self.branch.scratch;
        let same = |token: &std::sync::OnceLock<Arc<()>>, seen: &Arc<()>| {
            token.get().is_some_and(|now| Arc::ptr_eq(now, seen))
        };
        same(&scratch.wave_owner, &at.owner)
            && same(&scratch.wave_snapshot, &at.snapshot)
            && Arc::ptr_eq(&self.schema, &at.schema)
            && self.revision() == at.revision
            && self.branch.clock == at.clock
    }

    /// Install a validated wave through the ordinary journal. The host
    /// may accept a partially blocked wave only on its original snapshot.
    pub fn accept_wave<T>(
        &mut self,
        wave: EvaluatedWave<K, V, R, N, G, T>,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), StoreFault<N::Error>> {
        if !self.admissible(&wave) {
            return Err(Error::StaleStamp {
                current: self.revision(),
                presented: wave.at.revision,
            }
            .into());
        }
        let result = self.apply_wave(wave.outcomes.into_iter())?;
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
        mut outcomes: impl Iterator<Item = Attempt<K, V, T, G>>,
    ) -> Result<(SettleReport<V>, Vec<(NodeId, T)>), StoreFault<N::Error>> {
        let savepoint = self.savepoint();
        let mut report = SettleReport::default();
        let mut records = Vec::new();
        let result = outcomes.try_for_each(|attempt| {
            let (node, outcome, record) = match attempt {
                Ok(completed) => completed,
                Err(wait) => {
                    report.waits.push(wait);
                    return Ok(());
                }
            };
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
