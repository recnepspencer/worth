//! Graph families are part of the ordinary three-way transaction. The
//! classifier only sees authored keys. A step edits the target graph in
//! place, before ordinary settlement, authorization and publication.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{
    merge_inputs::{MergeInputs, Planning},
    Home,
};
use crate::commit::{follow_identified_edges, Tx};
use crate::constraints::{Observation, Observes};
use crate::git::{MergeConflict, Resolutions, SharedCounters};
use crate::naming::{is_lineage_row, NameHolder, Record};
use crate::rows::{aspect_key, named, Edge, RowKey, RowSpace, SystemCluster};
use crate::view::ReadView;
use crate::Error;
use worth_id::{EntityId, SchemaAspectId, TableId};

type Step = dyn Fn(&mut Tx, &ReadView, EntityId) -> Result<(), Error> + Send + Sync;

/// One family of derived entities, their persistent names and relation kinds.
/// Each input aspect is an authored reference to a subject.
pub struct MergeGraph {
    subject: TableId,
    owners: Vec<(TableId, SchemaAspectId)>,
    outputs: Outputs,
    run: Arc<Step>,
}

#[derive(Default)]
struct Outputs {
    rows: BTreeSet<TableId>,
    relations: BTreeSet<u32>,
}

impl Outputs {
    fn owns(&self, key: &RowKey, sides: [&RowSpace; 2]) -> Result<bool, Error> {
        if key.bundled()
            || key.cluster() == SystemCluster::Directory.id()
            || key.cluster() == SystemCluster::NameHolders.id()
        {
            return Ok(self.rows.contains(&key.entity().table()));
        }
        if let Some(edge) = Edge::from_row_or_name(key) {
            return Ok(self.relations.contains(&edge.kind));
        }
        if is_lineage_row(key) {
            let mut owned = None;
            for side in sides {
                if let Some(row) = side.get(key)? {
                    let derived = match Record::decode(row.cell())?.state.holder() {
                        NameHolder::Entity(entity) => self.rows.contains(&entity.table()),
                        NameHolder::Relation(edge) => self.relations.contains(&edge.relation()),
                        NameHolder::Group => false,
                    };
                    if owned.replace(derived).is_some_and(|prior| prior != derived) {
                        return Err(Error::RecomputeRefused);
                    }
                }
            }
            return Ok(owned.unwrap_or(false));
        }
        Ok(false)
    }
}
impl MergeGraph {
    pub fn new(
        subject: TableId,
        owners: Vec<(TableId, SchemaAspectId)>,
        rows: BTreeSet<TableId>,
        relations: BTreeSet<u32>,
        run: impl Fn(&mut Tx, &ReadView, EntityId) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self {
        Self {
            subject,
            owners,
            outputs: Outputs { rows, relations },
            run: Arc::new(run),
        }
    }
}

#[derive(Default)]
pub(super) struct Graphs {
    outputs: Outputs,
    inputs: BTreeMap<TableId, Vec<(usize, Option<SchemaAspectId>)>>,
    families: Vec<MergeGraph>,
}

impl Home {
    /// Bind the declarations once, before the first session is issued.
    pub fn install_merge_graphs(&self, families: Vec<MergeGraph>) -> Result<(), Error> {
        if families.is_empty() {
            return Ok(());
        }
        let mut graphs = Graphs {
            families,
            ..Graphs::default()
        };
        for (i, graph) in graphs.families.iter().enumerate() {
            if graph.outputs.rows.is_empty() && graph.outputs.relations.is_empty()
                || !graphs.outputs.rows.is_disjoint(&graph.outputs.rows)
                || !graphs
                    .outputs
                    .relations
                    .is_disjoint(&graph.outputs.relations)
            {
                return Err(Error::Schema("each merge output needs one owner"));
            }
            graphs.outputs.rows.extend(&graph.outputs.rows);
            graphs.outputs.relations.extend(&graph.outputs.relations);
            graphs
                .inputs
                .entry(graph.subject)
                .or_default()
                .push((i, None));
            for &(table, aspect) in &graph.owners {
                graphs
                    .inputs
                    .entry(table)
                    .or_default()
                    .push((i, Some(aspect)));
            }
        }
        if graphs
            .inputs
            .keys()
            .any(|input| graphs.outputs.rows.contains(input))
        {
            return Err(Error::Schema("merge graph inputs must be authored"));
        }
        self.shared
            .graphs
            .set(graphs)
            .map_err(|_| Error::Schema("merge graphs already installed"))
    }
}

impl Graphs {
    pub(super) fn owns_edge(&self, edge: Edge) -> bool {
        self.outputs.relations.contains(&edge.kind)
    }

    pub(super) fn authored(
        &self,
        tx: &Tx,
        inputs: &MergeInputs,
    ) -> Result<BTreeSet<RowKey>, Error> {
        let mut keys = BTreeSet::new();
        for key in &inputs.keys {
            if !self.outputs.owns(key, [tx.rows.base(), &inputs.source])? {
                keys.insert(*key);
            }
        }
        Ok(keys)
    }

    /// Follow both old and new owners, including each maximal common base.
    /// A move invalidates both subjects and a deletion still has its old owner.
    fn affected(
        &self,
        tx: &Tx,
        inputs: &MergeInputs,
        view: &ReadView,
        observes: &Observes,
    ) -> Result<BTreeSet<(usize, EntityId)>, Error> {
        let mut work = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for key in &inputs.keys {
            if !key.bundled() && key.cluster() != SystemCluster::Directory.id() {
                continue;
            }
            let id = key.entity();
            let Some(routes) = self.inputs.get(&id.table()) else {
                continue;
            };
            if !visited.insert(id) {
                continue;
            }
            let visible = |entity| observes(entity, Observation::Class(view.rows()));
            if !visible(id)? {
                continue;
            }
            for &(family, via) in routes {
                let Some(aspect) = via else {
                    work.insert((family, id));
                    continue;
                };
                for side in inputs
                    .bases
                    .iter()
                    .chain([tx.rows.base(), &inputs.source, view.rows()])
                {
                    let Some(at) = side.placement(id)? else {
                        continue;
                    };
                    if !observes(id, Observation::Class(side))? {
                        continue;
                    }
                    let row = side
                        .get(&aspect_key(at, id, aspect))?
                        .ok_or(Error::RecomputeRefused)?;
                    let subject = named(row.cell()).ok_or(Error::RecomputeRefused)?;
                    if visible(subject)? && observes(subject, Observation::Class(side))? {
                        work.insert((family, subject));
                    }
                }
            }
        }
        Ok(work)
    }

    fn run(&self, tx: &mut Tx, inputs: &MergeInputs, observes: &Observes) -> Result<(), Error> {
        follow_identified_edges(tx)?;
        let plan = tx.governed.graph.as_ref().ok_or(Error::RecomputeRefused)?;
        let mut view = tx.view()?.over_candidate(
            tx.candidate(None)?,
            inputs.heads.1,
            plan.structural.as_bytes(),
        );
        view.candidate_source = Some(tx.branch);
        let work = self.affected(tx, inputs, &view, observes)?;
        let mut before = view.rows().clone();
        let work: Vec<_> = work.into_iter().collect();
        for group in work.chunk_by(|a, b| a.0 == b.0) {
            let &(index, _) = group.first().ok_or(Error::RecomputeRefused)?;
            let graph = self.families.get(index).ok_or(Error::RecomputeRefused)?;
            for &(_, subject) in group {
                tx.governed
                    .graph
                    .as_mut()
                    .ok_or(Error::RecomputeRefused)?
                    .begin_subject(subject);
                (graph.run)(tx, &view, subject).map_err(|_| Error::RecomputeRefused)?;
            }
            // Cascades and naming batches can touch rows beyond the action's
            // explicit log. Check the physical delta once per active family.
            let after = tx.candidate_rows(&tx.rows.changes()?)?;
            for change in before.diff(&after)?.0 {
                if change.key.cluster() != SystemCluster::Unique.id()
                    && !graph.outputs.owns(&change.key, [&before, &after])?
                {
                    return Err(Error::RecomputeRefused);
                }
            }
            before = after;
        }
        // A graph has no independent Home, effect or history movement.
        if !tx.home.changes()?.is_empty()
            || !tx.effects.is_empty()
            || tx.undo_group != tx.reference.undo_group
        {
            return Err(Error::RecomputeRefused);
        }
        Ok(())
    }
}

impl Home {
    /// Preview, merge and gesture adoption reconcile the same histories.
    pub(super) fn merge_on(
        &self,
        tx: Tx,
        inputs: &MergeInputs,
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
        observer: Option<Observes>,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let graphs = tx.governed.graph.as_ref().and(self.shared.graphs.get());
        let authored;
        let keys = if let Some(graphs) = graphs {
            authored = graphs.authored(&tx, inputs)?;
            &authored
        } else {
            &inputs.keys
        };
        let shared = if matches!(planning, Planning::Reuse(_)) {
            SharedCounters::default()
        } else {
            SharedCounters::between(
                &tx.base.graph,
                inputs.heads,
                &inputs.base_ids,
                &tx.schema,
                keys,
                tx.advancing.merge_source.is_some(),
            )?
        };
        let rows = (&inputs.bases[..], &inputs.source);
        let (mut tx, conflicts) = self.three_way_on(tx, rows, keys, decided, shared, planning)?;
        if conflicts.is_empty()
            && let Some(graphs) = graphs
        {
            let observes = observer
                .as_ref()
                .or(tx.previewer.as_ref())
                .ok_or(Error::RecomputeRefused)?;
            let work_view = observes.clone();
            graphs.run(&mut tx, inputs, &work_view)?;
        }
        Ok((tx, conflicts))
    }
}

impl Home {
    pub(super) fn graph_review(
        &self,
        root: &Arc<crate::commit::DbRoot>,
        pair: (worth_id::BranchId, worth_id::BranchId),
        resolutions: &Resolutions,
        reader: crate::Reader,
    ) -> Result<super::merge_preview::Reviewed, Error> {
        let pass =
            crate::lifecycle::admit::<crate::lifecycle::PreviewMergeOp>(&self.shared.admission)?;
        self.reviewed(&pass, root, pair, resolutions, Some(reader))
    }
}
