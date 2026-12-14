//! Check complete root waves, including reads by a later layer after a
//! sibling's output has already become current. A pending producer wait
//! or an invalidation during the wave is refused earlier by the frontier.
use super::{rank_of, BTreeMap, DerivedState, Error, RowSpace, Schema};
use crate::derived::{signal, subscriptions::Subscriptions, Target};
use crate::rows::{directory_key, RowChange};
use worth_signal::SettledRead;

impl DerivedState {
    pub(crate) fn verify_footprints(
        &self,
        schema: &Schema,
        (before, after): (&RowSpace, &RowSpace),
        writes: &[RowChange],
        members: &BTreeMap<Target, u64>,
    ) -> Result<(), Error> {
        let mut points = BTreeMap::new();
        let mut ranges = BTreeMap::<_, Vec<_>>::new();
        for edit in writes {
            let key = edit.key;
            let id = key.entity();
            if schema.rank_field(id.table()).is_none() && !schema.emitted(id.table()) {
                continue;
            }
            let rows = if after.get(&directory_key(id))?.is_some() {
                after
            } else {
                before
            };
            let rank = rank_of(schema, rows, id)?;
            points.insert(key, rank);
            ranges
                .entry(key.physical())
                .or_default()
                .push((key.aspect(), rank));
        }
        let mut watches = Subscriptions::default();
        for (&target, &rank) in members {
            let Some(limit) = rank.checked_sub(1) else {
                continue;
            };
            let Some(node) = self.node_of(target) else {
                continue;
            };
            let mut probes = self.watches(node);
            for probe in &mut probes {
                probe.limit = probe.limit.min(limit);
            }
            watches.replace(target, probes);
            for read in self.graph.recorded_reads(node).map_err(signal)? {
                let conflict = match read {
                    SettledRead::Node { node: writer, .. } => self
                        .target_of(writer)
                        .and_then(|t| members.get(&t))
                        .is_some_and(|&r| r < rank),
                    SettledRead::Row { key, .. } => points.get(&key).is_some_and(|&r| r < rank),
                    SettledRead::Range {
                        low, high, part, ..
                    } => ranges.range(low..=high).any(|(_, keys)| {
                        keys.iter().any(|&(aspect, r)| {
                            r < rank && part.is_none_or(|p| p.aspect() == aspect)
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
