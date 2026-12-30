//! Bind waits and tracked reads to the publishing root in the reader's
//! partition. Edges live for one settlement. Only the final tracked reads
//! and index regions determine invalidation in later commits.
use super::publishers::placement as cluster;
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
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Writer {
    rank: u64,
    root: EntityId,
    partition: u64,
}

fn publisher(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<Option<Writer>, Error> {
    let (rank, root) = if schema.inherits_rank(id.table()) {
        let (rank, Some(root)) = crate::indexes::position(schema, rows, id)? else {
            return Ok(None);
        };
        (rank, root)
    } else if schema.rank_field(id.table()).is_some() && rows.get(&directory_key(id))?.is_some() {
        (rank_of(schema, rows, id)?, id)
    } else {
        return Ok(None);
    };
    Ok(cluster(rows, root)?.map(|partition| Writer {
        rank,
        root,
        partition,
    }))
}

#[derive(Default)]
pub(crate) struct Discoveries {
    pub(crate) edges: BTreeSet<(Item, Item)>,
    /// The edges found since the prefix last looked.
    pub(crate) fresh: Vec<(Item, Item)>,
    retry: Vec<Target>,
    /// The first reader found to rest on a rank that is not strictly earlier.
    pub(crate) out_of_order: Option<Target>,
}

impl Discoveries {
    /// `target`, settled at `reader`, rests on `writer`. It runs again once,
    /// or has broken its order if `writer` is not strictly earlier.
    pub(crate) fn record(
        &mut self,
        writer: Item,
        reader: Item,
        target: Target,
        work: &Work,
    ) -> Result<(), Error> {
        if writer.0 >= reader.0 {
            self.out_of_order.get_or_insert(target);
        } else if self.follow(writer, reader, work)? {
            self.retry.push(target);
        }
        Ok(())
    }

    /// Orders `reader` after the strictly earlier `writer`. Whether that is new.
    pub(crate) fn follow(
        &mut self,
        writer: Item,
        reader: Item,
        work: &Work,
    ) -> Result<bool, Error> {
        let new = self.edges.insert((writer, reader));
        if new {
            let bytes = std::mem::size_of::<(Item, Item)>();
            work.charge(1, ChargedBytes::new(worth_id::usize_to_u64(bytes)))?;
            self.fresh.push((writer, reader));
        }
        Ok(new)
    }

    pub(crate) fn retry(&mut self, state: &mut DerivedState) -> Result<bool, Error> {
        if self.retry.is_empty() {
            return Ok(false);
        }
        let targets = self.retry.drain(..);
        let nodes: Vec<_> = targets.filter_map(|t| state.node_of(t)).collect();
        state.graph.reschedule(&nodes).map_err(signal)?;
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
            if sees(writer.root)? {
                points.insert(key, writer);
                let range = ranges.entry(key.physical()).or_default();
                range.push((key.aspect(), writer));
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
            // Reconstruct volatile rank postings on both sides of a move.
            if schema.emitted(id.table()) && (key == source_record(id) || key == directory_key(id))
            {
                let Some(field) = schema.rank_field(id.table()) else {
                    continue;
                };
                let inherited = |rows| -> Result<_, Error> {
                    let Some(c) = cluster(rows, id)? else {
                        return Ok(None);
                    };
                    Ok(publisher(schema, rows, id)?.map(|writer| {
                        let key = RowKey::rank_key(c, id.table(), field, writer.rank);
                        (key.with_item(id), writer)
                    }))
                };
                let delta = PostingDelta::between(inherited(before)?, inherited(after)?);
                for (posting, writer) in delta.moved() {
                    add(posting, writer)?
                }
            }
        }
        let refined = schema.refined();
        for (&target, &(rank, root)) in members {
            if !sees(root)? {
                continue;
            }
            let home = cluster(after, root)?.ok_or(Error::Corrupt("unplaced rank root"))?;
            let Some(node) = self.node_of(target) else {
                continue;
            };
            let reader = (rank, root);
            let reader_output = schema.numbered(target.0)?.output();
            let relative = |id| {
                // A fixed index projection publishes on behalf of its inputs.
                // It has no footprint layer of its own.
                schema.ranked_stage(id).filter(|_| {
                    schema.producer(id).is_some_and(|(_, d)| d.fixed.is_none())
                        && !schema.completed_before(id, reader_output)
                })
            };
            let stage_of = |n| Ok::<_, Error>(relative(schema.numbered(n)?.output()));
            let stage = stage_of(target.0)?.ok_or(Error::Corrupt("missing reader stage"))?;
            let mut check = |rows: &RowSpace, id, writer: Option<u16>| -> Result<(), Error> {
                let Some(at) = writer else {
                    return Ok(());
                };
                let Some(Writer {
                    rank: r,
                    root: id,
                    partition: c,
                }) = publisher(schema, rows, id)?
                else {
                    return Ok(());
                };
                if id == root || c != home || !sees(id)? {
                    return Ok(());
                }
                // Lower stages already ran. Point conflicts still count.
                let layers = if refined { (stage, at) } else { (0, 0) };
                if r >= rank
                    || (at >= stage && !self.footprints.covers(schema, layers, id, root)?)
                {
                    discovered.record((r, id), reader, target, work)?;
                }
                Ok(())
            };
            let mut conflicts = BTreeSet::new();
            let emitter = |table| schema.emitter(table).and_then(relative);
            // Probe both images for arrivals and retractions.
            for region in self.regions(node)? {
                let index = schema.aspect(region.lane.aspect())?;
                let writer = index
                    .index_sources()
                    .iter()
                    .chain([&region.lane.aspect()])
                    .filter_map(|&a| relative(a))
                    .max()
                    .max(emitter(index.table()));
                if writer.is_some() {
                    for (rows, view) in [(before, old), (after, indexes)] {
                        for (_, id, _) in region.observe(schema, view, rows)?.entries() {
                            check(rows, *id, writer)?;
                        }
                    }
                }
            }
            // Tracked::visible reads a live holder's directory then source.
            // Only peers share the name boundary that wakes this reader.
            // Across stages the reader must wait before its rows can depart.
            let mut admitting = None;
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                match read {
                    // Its rows were checked above, on both images.
                    SettledRead::Region { .. } => {}
                    SettledRead::Node { node: writer, .. } => {
                        let Some(t) = self.target_of(writer) else {
                            continue;
                        };
                        check(after, t.1, stage_of(t.0)?)?;
                        if let Some(&(r, id)) = members.get(&t)
                            && let Some(c) = cluster(after, id)?
                        {
                            conflicts.insert(Writer {
                                rank: r,
                                root: id,
                                partition: c,
                            });
                        }
                    }
                    SettledRead::Row { key, .. } => {
                        let id = key.entity();
                        let owner = emitter(id.table());
                        if key.bundled() {
                            check(after, id, relative(key.aspect()).max(owner))?;
                        } else if is_lineage_row(&key) {
                            admitting = before
                                .get(&key)?
                                .map(|row| Record::decode(row.cell()).map(|record| record.state))
                                .transpose()?;
                        } else if key == directory_key(id) || key == source_record(id) {
                            let holder = NameHolder::Entity(id);
                            if owner != Some(stage) || admitting != Some(NameState::Live { holder })
                            {
                                check(after, id, owner)?;
                            }
                            if key == source_record(id) {
                                admitting = None;
                            }
                        }
                        conflicts.extend(points.get(&key).copied());
                    }
                    SettledRead::Range { keys, .. } => {
                        let (low, high, part) = (keys.low, keys.high, keys.part);
                        // Even an empty adjacency observes its anchor.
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
            for Writer {
                rank: r,
                root: id,
                partition: c,
            } in conflicts
            {
                if id != root && c == home {
                    discovered.record((r, id), reader, target, work)?;
                }
            }
        }
        Ok(())
    }
}
