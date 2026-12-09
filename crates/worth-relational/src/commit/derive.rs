//! Settling tier-one derived outputs through `worth-signal`.
//!
//! The graph's one row source is the branch's own paged row tree: the base
//! as committed, then the candidate (the base with this action's writes,
//! copy-on-write, so every untouched page is shared) committed through
//! [`Batch::rows`] with exactly the keys the action wrote. One fresh node per
//! output to recompute reads its inputs from that tree and runs the
//! producer; the nodes settle in parallel waves. A page that fails to load
//! refuses the whole settlement with the store's own error, so the seal
//! refuses and no derived output of a partly read snapshot is written.

use std::collections::BTreeSet;

use worth_exec::Work;
use worth_id::EntityId;
use worth_ptree::CountAndMaxStamp;
use worth_signal::{
    AspectMask, Batch, FreshNode, Graph, NodeId, Reading, Reads, RowChange as Change,
};
use worth_store::BlobStore;
use worth_value::Value;

use super::seal::store_blob;
use super::tx::Tx;
use crate::constraints::{aspect_key, locate};
use crate::pages::PagedTreeStore;
use crate::rows::{branch_stamp, RowChange, RowKey, RowVersion, Scope, RESERVED_CLUSTERS};
use crate::schema::{DerivedDecl, DerivedOutput};
use crate::Error;

type Produced = Result<DerivedOutput, String>;
type RowStore = PagedTreeStore<RowKey, RowVersion, CountAndMaxStamp>;
type DerivedGraph = Graph<RowKey, Produced, RowVersion, RowStore>;
type DerivedReads<'g> = Reads<'g, RowKey, Produced, RowVersion, RowStore>;

/// One output to recompute: which declaration, for which entity, and the
/// rows its inputs live at.
struct Target {
    decl: usize,
    entity: EntityId,
    inputs: Vec<RowKey>,
}

/// Recomputes every derived output whose inputs this action wrote; answers
/// whether any output was written.
pub(super) fn settle_derived(tx: &mut Tx, work: &Work, blobs: &BlobStore) -> Result<bool, Error> {
    let decls: Vec<DerivedDecl> = tx.schema.derived().to_vec();
    if decls.is_empty() {
        return Ok(false);
    }
    let changes = tx.rows.changes()?;
    let targets = targets(tx, &decls, &changes)?;
    if targets.is_empty() {
        return Ok(false);
    }
    let (mut graph, nodes) = derived_graph(tx, &decls, &changes, &targets)?;
    graph.settle_eager(work).map_err(signal)?;
    for (node, target) in nodes.into_iter().zip(&targets) {
        // The fence re-checks what the producer read, as if the action had.
        for reading in graph.explain(node).map_err(signal)?.readings {
            if let Reading::Row { key, .. } = reading {
                tx.rows.note_read(&key)?;
            }
        }
        let produced = graph
            .peek(node)
            .map_err(signal)?
            .cloned()
            .expect("a settled eager node holds an output");
        let fields = match produced.map_err(Error::Producer)? {
            DerivedOutput::Inline(fields) => fields,
            DerivedOutput::Blob(bytes) => vec![Value::Blob(store_blob(blobs, &bytes)?)],
        };
        tx.put(target.entity, decls[target.decl].output, fields)?;
    }
    Ok(true)
}

/// Every output whose inputs `changes` wrote, per declaration in entity order.
fn targets(
    tx: &mut Tx,
    decls: &[DerivedDecl],
    changes: &[RowChange],
) -> Result<Vec<Target>, Error> {
    let mut targets = Vec::new();
    for (index, decl) in decls.iter().enumerate() {
        let entities: BTreeSet<EntityId> = changes
            .iter()
            .map(|change| change.key)
            .filter(|key| {
                key.scope() == Scope::Branch
                    && key.cluster() < RESERVED_CLUSTERS
                    && decl.inputs.contains(&key.aspect())
            })
            .map(|key| key.entity())
            .collect();
        for entity in entities {
            let Some(placement) = locate(&mut tx.rows, entity)? else {
                continue;
            };
            targets.push(Target {
                decl: index,
                entity,
                inputs: decl
                    .inputs
                    .iter()
                    .map(|aspect| aspect_key(placement, entity, *aspect))
                    .collect(),
            });
        }
    }
    Ok(targets)
}

/// A graph over the branch's row tree with the action's writes committed
/// and one unsettled node per target.
fn derived_graph(
    tx: &Tx,
    decls: &[DerivedDecl],
    changes: &[RowChange],
    targets: &[Target],
) -> Result<(DerivedGraph, Vec<NodeId>), Error> {
    let base = tx.rows.base();
    let stamp = branch_stamp(tx.reference.clock + 1);
    let mut candidate = base.clone();
    candidate.apply(changes, stamp)?;
    let mut graph = DerivedGraph::new();
    if let Some(newest) = base.tree().summary().max_stamp() {
        graph.commit(newest, Batch::new()).map_err(signal)?;
    }
    let source = graph.add_source(base.tree().clone()).map_err(signal)?;
    let mut batch = Batch::new();
    batch.rows(
        source,
        candidate.tree().clone(),
        changes.iter().map(|change| match change.after {
            Some(_) => Change::Written {
                key: change.key,
                aspects: AspectMask::ALL,
            },
            None => Change::Removed { key: change.key },
        }),
    );
    graph.commit(stamp, batch).map_err(signal)?;
    let nodes = targets
        .iter()
        .map(|target| {
            let producer = decls[target.decl].producer.clone();
            let (entity, keys) = (target.entity, target.inputs.clone());
            graph.add(FreshNode::new(move |reads: &mut DerivedReads<'_>| {
                let mut inputs = Vec::with_capacity(keys.len());
                for key in &keys {
                    let row = reads.row(source, key, AspectMask::ALL)?;
                    inputs.push(row.map(|row| row.cell().clone()));
                }
                let views: Vec<Option<&[Value]>> =
                    inputs.iter().map(|cell| cell.as_deref()).collect();
                Ok(producer(entity, &views))
            }))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(signal)?;
    Ok((graph, nodes))
}

/// The graph's refusal as this crate's: a failed page read is the store's
/// own error, never a signal error.
fn signal(error: worth_signal::Error<Error>) -> Error {
    use worth_signal::Error as Signal;
    Error::Signal(match error {
        Signal::SourceRead(store) => return store,
        Signal::UnknownNode { node } => Signal::UnknownNode { node },
        Signal::UnknownSource { source } => Signal::UnknownSource { source },
        Signal::NotAnInput { node } => Signal::NotAnInput { node },
        Signal::StaleStamp { current, presented } => Signal::StaleStamp { current, presented },
        Signal::ClockRegressed { current, presented } => {
            Signal::ClockRegressed { current, presented }
        }
        Signal::Cycle { node } => Signal::Cycle { node },
        Signal::AspectLimit { limit } => Signal::AspectLimit { limit },
        Signal::NodeLimit { limit } => Signal::NodeLimit { limit },
        Signal::Work(work) => Signal::Work(work),
        Signal::StaleAttempt { current, presented } => Signal::StaleAttempt { current, presented },
        Signal::NotAsync { node } => Signal::NotAsync { node },
        Signal::DuplicateObligation { node } => Signal::DuplicateObligation { node },
        Signal::InvalidRecord { node } => Signal::InvalidRecord { node },
        Signal::InvalidSettled { node } => Signal::InvalidSettled { node },
        Signal::UnknownSubscriber { subscriber } => Signal::UnknownSubscriber { subscriber },
        Signal::SnapshotMismatch { source } => Signal::SnapshotMismatch { source },
    })
}
