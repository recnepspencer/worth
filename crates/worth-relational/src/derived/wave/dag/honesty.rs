//! Check complete root waves, including reads by a later layer after a
//! sibling's output has already become current. A pending producer wait
//! or an invalidation during the wave is refused earlier by the frontier.
use super::{rank_of, BTreeMap, DerivedState, EntityId, Error, Item, RowSpace, Schema};
use crate::derived::wave::Visible;
use crate::rows::{source_record, DirectoryRow, Edge, EmissionSource, RowKey};

use crate::derived::{signal, subscriptions::Subscriptions, Target};
use crate::indexes::IndexSet;
use crate::rows::{directory_key, RowChange};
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

fn publisher(schema: &Schema, rows: &RowSpace, id: EntityId) -> Result<Option<Item>, Error> {
    if schema.emitted(id.table()) {
        let Some(cell) = rows.get(&source_record(id))? else {
            return Ok(None);
        };
        Ok(EmissionSource::decode(cell.cell())?
            .rank
            .map(|r| (r.rank, r.root)))
    } else if schema.rank_field(id.table()).is_some() && rows.get(&directory_key(id))?.is_some() {
        Ok(Some((rank_of(schema, rows, id)?, id)))
    } else {
        Ok(None)
    }
}

fn inherited(
    schema: &Schema,
    rows: &RowSpace,
    id: EntityId,
) -> Result<Option<(RowKey, Item)>, Error> {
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
        let mut add = |key: RowKey, writer: Item| -> Result<(), Error> {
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
            let earlier = |&(r, id): &Item| id != root && r < rank;
            let Some(limit) = rank.checked_sub(1) else {
                continue;
            };
            let Some(node) = self.node_of(target) else {
                continue;
            };
            let refined = schema
                .ranked_stage(schema.numbered(target.0)?.output())
                .filter(|_| schema.refined());
            let check = |id| -> Result<(), Error> {
                if let Some(stage) = refined
                    && let Some(item) = publisher(schema, after, id)?
                    && earlier(&item)
                    && sees(item.1)?
                {
                    self.footprints.require_edge(stage, item.1, root)?;
                }
                Ok(())
            };
            let same_stage = |aspect| refined.is_some() && schema.ranked_stage(aspect) == refined;
            let mut probes = self.watches(node);
            for probe in &mut probes {
                probe.limit = probe.limit.min(limit);
                if refined.is_some() {
                    let index = schema.aspect(probe.aspect)?;
                    if schema.emitter(index.table()).is_some_and(same_stage)
                        || same_stage(probe.aspect)
                        || index.index_sources().iter().copied().any(same_stage)
                    {
                        for (_, id, _) in probe.observe(schema, indexes, after)?.entries() {
                            check(*id)?;
                        }
                    }
                }
            }
            watches.replace(target, probes);
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                let conflict = match read {
                    SettledRead::Node { node: writer, .. } => {
                        let Some(t) = self.target_of(writer) else {
                            continue;
                        };
                        if refined.is_some() && same_stage(schema.numbered(t.0)?.output()) {
                            check(t.1)?;
                        }
                        members.get(&t).is_some_and(earlier)
                    }
                    SettledRead::Row { key, .. } => {
                        if refined.is_some()
                            && key.bundled()
                            && (same_stage(key.aspect())
                                || schema.emitter(key.entity().table()).is_some_and(same_stage))
                        {
                            check(key.entity())?;
                        }
                        points.get(&key).is_some_and(earlier)
                    }
                    SettledRead::Range {
                        low, high, part, ..
                    } => ranges.range(low..=high).any(|(_, keys)| {
                        keys.iter().any(|&(aspect, r)| {
                            earlier(&r) && part.is_none_or(|p| p.aspect() == aspect)
                        })
                    }),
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
