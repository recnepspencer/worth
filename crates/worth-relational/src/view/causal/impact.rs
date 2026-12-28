//! Share one set of reverse edges and one selection across all seeds. The
//! distance, disclosure and truncation of each answer remain independent.
use super::{
    signal, CausalBudget, CausalField, DerivedState, Error, ImpactReport, Memos, ReadView, Reads,
    RowKey, SchemaAspectId, StoredCell, TableId,
};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;

type Cone = BTreeMap<RowKey, usize>;
type Projection<'a, F> = dyn Fn(TableId, SchemaAspectId) -> Option<F> + 'a;

impl<F> ImpactReport<F> {
    fn empty() -> Self {
        Self {
            derived: Vec::new(),
            invariants: Vec::new(),
            truncated: false,
        }
    }
}

impl ReadView {
    /// What this field can affect at this commit, as the reader sees it.
    pub fn impact<'a, F: Copy + Ord + 'a>(
        &self,
        entity: EntityId,
        field: impl Into<CausalField<'a, F>>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<F>, Error> {
        let CausalField {
            aspect,
            project,
            memos,
        } = field.into();
        let mut reports = self.impact_many(&[(entity, aspect)], budget, project, |_| {
            Ok::<_, Error>(memos)
        })?;
        reports.pop().ok_or(Error::Corrupt("missing impact"))
    }

    /// Discover ordinary and emitted sources first. Load durable readers
    /// only for the union of those sources and the visible seeds.
    pub fn impact_many<F: Copy + Ord, E: From<Error>>(
        &self,
        seeds: &[StoredCell],
        budget: CausalBudget,
        project: &Projection<'_, F>,
        load: impl FnOnce(BTreeSet<StoredCell>) -> Result<Memos, E>,
    ) -> Result<Vec<ImpactReport<F>>, E> {
        let keys = self.disclose(|d| {
            seeds
                .iter()
                .map(|&seed| self.disclosed_key(seed, d))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let unique: BTreeSet<_> = keys.iter().flatten().copied().collect();
        if unique.is_empty() {
            return Ok(vec![ImpactReport::empty(); seeds.len()]);
        }
        let state = self.causal_state()?;
        let cones = self.cones(&state, &unique, budget, &Reads::new())?;
        let sources = unique
            .iter()
            .chain(cones.values().flat_map(|cone| cone.keys()))
            .map(|key| (key.entity(), key.aspect()))
            .collect();
        let memos = load(sources)?;
        self.reports(&state, (keys, unique), (cones, memos), budget, project)
            .map_err(E::from)
    }

    fn reports<F: Copy + Ord>(
        &self,
        state: &DerivedState,
        (keys, unique): (Vec<Option<RowKey>>, BTreeSet<RowKey>),
        (mut cones, memos): (BTreeMap<RowKey, Cone>, Memos),
        budget: CausalBudget,
        project: &Projection<'_, F>,
    ) -> Result<Vec<ImpactReport<F>>, Error> {
        self.disclose(|d| {
            let reads = self.memo_reads(&memos, d)?;
            if !reads.is_empty() {
                cones = self.cones(state, &unique, budget, &reads)?;
            }
            let mut reports = BTreeMap::new();
            for (key, outputs) in cones {
                let mut touched = BTreeSet::new();
                if let Some(id) = project(key.entity().table(), key.aspect()) {
                    touched.insert((key.entity().table(), id));
                }
                let (visible, truncated) = self.downstream(state, &outputs, budget, d, project)?;
                let mut derived = Vec::new();
                for (_, cell) in visible {
                    touched.insert((cell.0.table(), cell.1));
                    derived.push(cell);
                }
                reports.insert(
                    key,
                    ImpactReport {
                        derived,
                        truncated,
                        invariants: self.invariant_names(&touched, project),
                    },
                );
            }
            Ok(keys
                .into_iter()
                .map(|k| {
                    k.and_then(|k| reports.get(&k))
                        .cloned()
                        .unwrap_or_else(ImpactReport::empty)
                })
                .collect())
        })
    }

    fn cones(
        &self,
        state: &DerivedState,
        keys: &BTreeSet<RowKey>,
        budget: CausalBudget,
        reads: &Reads,
    ) -> Result<BTreeMap<RowKey, Cone>, Error> {
        // One extra layer witnesses a depth cutoff. Hidden fanout must
        // never consume the reader's node budget.
        let fuel = CausalBudget {
            max_depth: budget.max_depth.saturating_add(1),
            max_nodes: worth_id::u32_to_usize(u32::MAX),
        };
        let impact = state
            .graph
            .impact_rows(state.source, reads, |node| state.output_of(node))
            .map_err(signal)?;
        self.disclose(|d| {
            keys.iter()
                .map(|&key| Ok((key, self.affected(state, key, &impact, d, fuel)?)))
                .collect()
        })
    }
}
