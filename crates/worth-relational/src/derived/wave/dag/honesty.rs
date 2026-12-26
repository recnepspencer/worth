//! Bind waits and tracked reads to the publishing root in the reader's
//! partition. Edges live for one settlement. Only the final tracked reads
//! and predicate subscriptions determine invalidation in later commits.
use super::publishers::{emitted_rank, placement as cluster};
use super::{
    rank_of, BTreeMap, BTreeSet, DerivedState, EntityId, Error, Item, PostingDelta, RowSpace,
    Schema, Work,
};
use crate::derived::{signal, wave::Visible, Target};
use crate::indexes::IndexSet;
use crate::naming::{is_lineage_row, NameHolder, NameState, Record};
use crate::rows::{directory_key, source_record, Edge, RowChange, RowKey, Scope, SystemCluster};
use worth_exec::ChargedBytes;
use worth_signal::SettledRead;

fn anchor(schema: &Schema, key: &RowKey) -> Result<EntityId, Error> {
    let Some(edge) = Edge::from_row_or_name(key) else {
        return Ok(key.entity());
    };
    if let Some(writer) = schema.link_emitter(edge.kind) {
        let (_, out) = schema.link_anchor(schema.relation(edge.kind)?, writer)?;
        return Ok(if out { edge.from } else { edge.to });
    }
    // Automatic disclosure links are anchored on the emitted child.
    let to_child = schema.emitted(edge.to.table()) && !schema.emitted(edge.from.table());
    Ok(if to_child { edge.to } else { edge.from })
}

/// A ranked writer: its rank and root, and the root's partition. Ranks
/// order only one partition, and a reader never sees another's rows.
type Writer = (u64, EntityId, u64);
const STRICT_PREFIX: &str = "read outside the strict rank prefix";

fn publisher(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<Option<Writer>, Error> {
    let (rank, root) = if schema.emitted(id.table()) {
        let Some(r) = emitted_rank(rows, id)? else {
            return Ok(None);
        };
        (r.rank, r.root)
    } else if schema.rank_field(id.table()).is_some() && rows.get(&directory_key(id))?.is_some() {
        (rank_of(schema, rows, id)?, id)
    } else {
        return Ok(None);
    };
    Ok(cluster(rows, root)?.map(|c| (rank, root, c)))
}

fn inherited(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
) -> Result<Option<(RowKey, Writer)>, Error> {
    let Some(field) = schema.rank_field(id.table()) else {
        return Ok(None);
    };
    let Some(cluster) = cluster(rows, id)? else {
        return Ok(None);
    };
    let Some(item) = publisher(schema, rows, id)? else {
        return Ok(None);
    };
    Ok(Some((
        RowKey::rank_key(cluster, id.table(), field, item.0).with_item(id),
        item,
    )))
}

#[derive(Default)]
pub(crate) struct Discoveries {
    pub(crate) edges: BTreeSet<(Item, Item)>,
    retry: Vec<Target>,
}

impl Discoveries {
    pub(crate) fn record(
        &mut self,
        writer: Item,
        reader: Item,
        retry: Option<Target>,
        work: &Work,
    ) -> Result<(), Error> {
        if writer.0 >= reader.0 {
            return Err(Error::Producer(STRICT_PREFIX.into()));
        }
        if self.edges.insert((writer, reader)) {
            work.charge(
                1,
                ChargedBytes::new(worth_id::usize_to_u64(std::mem::size_of::<(Item, Item)>())),
            )?;
            self.retry.extend(retry);
        }
        Ok(())
    }

    pub(crate) fn retry(&mut self, state: &mut DerivedState) -> Result<bool, Error> {
        if self.retry.is_empty() {
            return Ok(false);
        }
        let nodes: Vec<_> = self
            .retry
            .drain(..)
            .filter_map(|t| state.node_of(t))
            .collect();
        state.graph.invalidate(&nodes).map_err(signal)?;
        Ok(true)
    }
}

impl DerivedState {
    pub(crate) fn discover_footprints(
        &self,
        schema: &Schema,
        (before, old): (&RowSpace, &IndexSet),
        (after, indexes): (&RowSpace, &IndexSet),
        writes: &[RowChange],
        members: &BTreeMap<Target, Item>,
        sees: &Visible<'_>,
        (discovered, work): (&mut Discoveries, &Work),
    ) -> Result<(), Error> {
        let mut points = BTreeMap::new();
        let mut ranges = BTreeMap::<_, Vec<_>>::new();
        let mut add = |key: RowKey, writer: Writer| -> Result<(), Error> {
            if sees(writer.1)? {
                points.insert(key, writer);
                ranges
                    .entry(key.physical())
                    .or_default()
                    .push((key.aspect(), writer));
            }
            Ok(())
        };
        for edit in writes {
            let key = edit.key;
            let id = anchor(schema, &key)?;
            let image = if edit.after.is_some() { after } else { before };
            if let Some(writer) = publisher(schema, image, id)? {
                add(key, writer)?
            }
            // Volatile rank keys exist only in the produced-key graph.
            // Reconstruct both sides, including a deleted predecessor.
            if schema.emitted(id.table()) && (key == source_record(id) || key == directory_key(id))
            {
                let old = inherited(schema, before, id)?;
                let new = inherited(schema, after, id)?;
                for (posting, writer) in PostingDelta::between(old, new).moved() {
                    add(posting, writer)?
                }
            }
        }
        for (&target, &(rank, root)) in members {
            if !sees(root)? {
                continue;
            }
            let home = cluster(after, root)?.ok_or(Error::Corrupt("unplaced rank root"))?;
            let Some(node) = self.node_of(target) else {
                continue;
            };
            let reader = (rank, root);
            let stage_of = |n| Ok::<_, Error>(schema.ranked_stage(schema.numbered(n)?.output()));
            let stage = stage_of(target.0)?.ok_or(Error::Corrupt("missing reader stage"))?;
            let mut check = |rows: &RowSpace, id, writer: Option<u16>| -> Result<(), Error> {
                let Some(at) = writer else {
                    return Ok(());
                };
                let Some((r, id, c)) = publisher(schema, rows, id)? else {
                    return Ok(());
                };
                if id == root || c != home || !sees(id)? {
                    return Ok(());
                }
                // A completed lower stage already orders this read. Same-wave
                // writes still participate in the conflict check below.
                let layers = if schema.refined() {
                    (stage, at)
                } else {
                    (0, 0)
                };
                if r >= rank
                    || (at >= stage && !self.footprints.covers(schema, layers, id, root)?)
                {
                    discovered.record((r, id), reader, Some(target), work)?;
                }
                Ok(())
            };
            let mut conflicts = BTreeSet::new();
            let emitter = |table| schema.emitter(table).and_then(|a| schema.ranked_stage(a));
            // Probe both immutable images. A miss can become a hit, and
            // the publishing root of a retracted span exists only before.
            for probe in self.watches(node) {
                let index = schema.aspect(probe.aspect)?;
                let writer = index
                    .index_sources()
                    .iter()
                    .chain([&probe.aspect])
                    .filter_map(|&a| schema.ranked_stage(a))
                    .max()
                    .max(emitter(index.table()));
                if writer.is_some() {
                    for (rows, view) in [(before, old), (after, indexes)] {
                        for (_, id, _) in probe.observe(schema, view, rows)?.entries() {
                            check(rows, *id, writer)?;
                        }
                    }
                }
            }
            // Tracked::visible admits a live holder by reading its directory
            // and source in order. Only the name boundary publishes lineage.
            // Keep point conflicts and any later explicit read of the holder.
            let mut admitting = None;
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    SettledRead::Node { node: writer, .. } => {
                        let Some(t) = self.target_of(writer) else {
                            continue;
                        };
                        check(after, t.1, stage_of(t.0)?)?;
                        if let Some(&(r, id)) = members.get(&t)
                            && let Some(c) = cluster(after, id)?
                        {
                            conflicts.insert((r, id, c));
                        }
                    }
                    SettledRead::Row { key, .. } => {
                        let id = key.entity();
                        let owner = emitter(id.table());
                        if key.bundled() {
                            check(after, id, schema.ranked_stage(key.aspect()).max(owner))?;
                        } else if is_lineage_row(&key) {
                            admitting = before
                                .get(&key)?
                                .map(|row| Record::decode(row.cell()).map(|record| record.state))
                                .transpose()?;
                        } else if key == directory_key(id) || key == source_record(id) {
                            let holder = NameHolder::Entity(id);
                            if admitting != Some(NameState::Live { holder }) {
                                check(after, id, owner)?;
                            }
                            if key == source_record(id) {
                                admitting = None;
                            }
                        }
                        conflicts.extend(points.get(&key).copied());
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } => {
                        // in_range/out_range differ only in their item bounds.
                        // Even an empty adjacency observes this exact anchor.
                        if low.scope() == Scope::Branch
                            && (low.cluster() == SystemCluster::RelationOut.id()
                                || low.cluster() == SystemCluster::RelationIn.id())
                            && let Some(writer) = schema.link_emitter(low.aspect().get())
                        {
                            check(after, low.entity(), schema.ranked_stage(writer))?;
                        }
                        for (_, keys) in ranges.range(low..=high) {
                            for &(aspect, writer) in keys {
                                if part.is_none_or(|p| p.aspect() == aspect) {
                                    conflicts.insert(writer);
                                }
                            }
                        }
                    }
                }
            }
            for (r, id, c) in conflicts {
                if id != root && c == home {
                    discovered.record((r, id), reader, Some(target), work)?;
                }
            }
        }
        Ok(())
    }
}
