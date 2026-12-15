//! Check complete root waves, including reads by a later layer after a
//! sibling's output has already become current. A pending producer wait
//! or an invalidation during the wave is refused earlier by the frontier.
use super::{rank_of, BTreeMap, DerivedState, EntityId, Error, Item, RowSpace, Schema};
use crate::derived::wave::Visible;
use crate::rows::{source_record, DirectoryRow, Edge, EmissionSource, RowKey};

use crate::derived::{signal, subscriptions::Subscriptions, Target};
use crate::indexes::IndexSet;
use crate::rows::{directory_key, RowChange, Scope, SystemCluster};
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
    Ok(
        if schema.emitted(edge.to.table()) && !schema.emitted(edge.from.table()) {
            edge.to
        } else {
            edge.from
        },
    )
}

/// A ranked writer: its rank and root, and the root's partition. Ranks
/// order only one partition, and a reader never sees another's rows.
type Writer = (u64, EntityId, u64);

fn cluster(rows: &RowSpace, id: EntityId) -> Result<Option<u64>, Error> {
    rows.get(&directory_key(id))?
        .map(|place| Ok(DirectoryRow::decode(place.cell())?.cluster))
        .transpose()
}

fn publisher(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<Option<Writer>, Error> {
    let (rank, root) = if schema.emitted(id.table()) {
        let Some(cell) = rows.get(&source_record(id))? else {
            return Ok(None);
        };
        let Some(r) = EmissionSource::decode(cell.cell())?.rank else {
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
    let Some(place) = rows.get(&directory_key(id))? else {
        return Ok(None);
    };
    let Some(item) = publisher(schema, rows, id)? else {
        return Ok(None);
    };
    let cluster = DirectoryRow::decode(place.cell())?.cluster;
    Ok(Some((
        RowKey::rank_key(cluster, id.table(), field, item.0).with_item(id),
        item,
    )))
}

impl DerivedState {
    pub(crate) fn verify_footprints(
        &self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        indexes: &IndexSet,
        writes: &[RowChange],
        members: &BTreeMap<Target, Item>,
        sees: &Visible<'_>,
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
                if old != new {
                    for (posting, writer) in old.into_iter().chain(new) {
                        add(posting, writer)?
                    }
                }
            }
        }
        let mut watches = Subscriptions::default();
        for (&target, &(rank, root)) in members {
            if !sees(root)? {
                continue;
            }
            let home = cluster(after, root)?.ok_or(Error::Corrupt("unplaced rank root"))?;
            // Another partition's writes are invisible here, and its ranks
            // are incomparable, so neither may refuse nor order this read.
            let earlier = |&(r, id, c): &Writer| id != root && r < rank && c == home;
            let Some(node) = self.node_of(target) else {
                continue;
            };
            let refined = schema
                .ranked_stage(schema.numbered(target.0)?.output())
                .filter(|_| schema.refined());
            let check = |id, writer: Option<u16>| -> Result<(), Error> {
                if let (Some(stage), Some(at)) = (refined, writer)
                    && let Some(item) = publisher(schema, after, id)?
                    && item.1 != root
                    && item.2 == home
                    && sees(item.1)?
                {
                    if item.0 >= rank {
                        return Err(Error::Producer(
                            "read outside the strict rank prefix".into(),
                        ));
                    }
                    if at >= stage {
                        self.footprints
                            .require_edge(schema, stage, at, item.1, root)?;
                    }
                }
                Ok(())
            };
            let emitter = |table| schema.emitter(table).and_then(|a| schema.ranked_stage(a));
            let mut probes = self.watches(node);
            for probe in &mut probes {
                if refined.is_some() {
                    let index = schema.aspect(probe.aspect)?;
                    let writer = index
                        .index_sources()
                        .iter()
                        .chain([&probe.aspect])
                        .filter_map(|&a| schema.ranked_stage(a))
                        .max()
                        .max(emitter(index.table()));
                    if writer.is_some() {
                        for (_, id, _) in probe.observe(schema, indexes, after)?.entries() {
                            check(*id, writer)?;
                        }
                    }
                }
                probe.limit = probe.limit.min(rank.saturating_sub(1));
            }
            if rank == 0 {
                continue;
            }
            watches.replace(target, probes);
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                let conflict = match read {
                    SettledRead::Node { node: writer, .. } => {
                        let Some(t) = self.target_of(writer) else {
                            continue;
                        };
                        if refined.is_some() {
                            check(t.1, schema.ranked_stage(schema.numbered(t.0)?.output()))?;
                        }
                        match members.get(&t) {
                            Some(&(r, id)) => {
                                cluster(after, id)?.is_some_and(|c| earlier(&(r, id, c)))
                            }
                            None => false,
                        }
                    }
                    SettledRead::Row { key, .. } => {
                        if refined.is_some() {
                            let id = key.entity();
                            let owner = emitter(id.table());
                            if key.bundled() {
                                check(id, schema.ranked_stage(key.aspect()).max(owner))?;
                            } else if key == directory_key(id) || key == source_record(id) {
                                // exists() reads placement and provenance without
                                // necessarily requesting any field in the bundle.
                                check(id, owner)?;
                            }
                        }
                        points.get(&key).is_some_and(earlier)
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } => {
                        // in_range/out_range differ only in their item bounds.
                        // Even an empty adjacency observes this exact anchor.
                        if refined.is_some()
                            && low.scope() == Scope::Branch
                            && (low.cluster() == SystemCluster::RelationOut.id()
                                || low.cluster() == SystemCluster::RelationIn.id())
                            && let Some(writer) = schema.link_emitter(low.aspect().get())
                        {
                            check(low.entity(), schema.ranked_stage(writer))?;
                        }
                        ranges.range(low..=high).any(|(_, keys)| {
                            keys.iter().any(|&(aspect, r)| {
                                earlier(&r) && part.is_none_or(|p| p.aspect() == aspect)
                            })
                        })
                    }
                };
                if conflict {
                    return Err(Error::FootprintViolation);
                }
            }
        }
        let edits = writes.iter().collect::<Vec<_>>();
        if !watches
            .affected(schema, (before, after), &edits, None)?
            .is_empty()
        {
            return Err(Error::FootprintViolation);
        }
        Ok(())
    }
}
