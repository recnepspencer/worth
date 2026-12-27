//! What one phase's moved rows do to recorded regions: the graph marks its
//! own readers from the same crossings, a target still deferred is asked
//! here, and a tracing operator learns which readers stayed clean.
use super::persist::{Read, Settled};
use super::state::{DerivedState, Target};
use super::wave::WakeCauses;
use crate::regions::{in_reach, Extent, ImageAt, RowCrossing, RowImage, RowRegion};
use crate::rows::{RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;
use std::collections::BTreeSet;

/// Both images of every row `changes` moved, or none for a schema no
/// producer of which can probe.
pub(super) fn crossings(
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    changes: &[&RowChange],
    inherited: &[Target],
) -> Result<Vec<RowCrossing>, Error> {
    if !schema.staged_indexes() {
        return Ok(Vec::new());
    }
    crate::indexes::crossings(schema, rows, changes, inherited)
}

/// The regions `settled` read that `moved` crosses.
fn crossed<'a>(
    settled: &'a Settled,
    moved: &'a [RowCrossing],
) -> impl Iterator<Item = &'a RowRegion> {
    settled.reads.iter().filter_map(|read| match read {
        Read::Region { region } => moved
            .iter()
            .any(|change| change.crosses(region))
            .then_some(&**region),
        Read::Row { .. } | Read::Range { .. } | Read::Output { .. } => None,
    })
}

impl WakeCauses {
    /// Notes the writers of the index `region` reads.
    pub(super) fn crossed(
        &mut self,
        schema: &Schema,
        reader: Target,
        region: &RowRegion,
    ) -> Result<(), Error> {
        let index = schema.aspect(region.lane.aspect())?;
        let writers = schema.emitter(index.table()).into_iter();
        let writers = writers.chain([index.id()]);
        self.note(
            reader,
            region.limit,
            writers.chain(index.index_sources().iter().copied()),
        );
        Ok(())
    }
}

impl DerivedState {
    /// Every deferred target a region of which `moved` crosses. It has no
    /// node the graph could mark.
    pub(super) fn deferred_crossed(
        &self,
        schema: &Schema,
        moved: &[RowCrossing],
        mut causes: Option<&mut WakeCauses>,
    ) -> Result<BTreeSet<Target>, Error> {
        let mut found = BTreeSet::new();
        for (target, held) in self.deferred.iter() {
            for region in crossed(&held.settled, moved) {
                found.insert(*target);
                if let Some(causes) = &mut causes {
                    causes.crossed(schema, *target, region)?;
                }
            }
        }
        Ok(found)
    }

    /// Counts each settled reader of a box beside which `moved` moved a row
    /// without reaching it. Only an operator's trace asks, and an unread
    /// page makes the count unavailable, never the settlement.
    pub(super) fn record_skips(
        &self,
        schema: &Schema,
        moved: &[RowCrossing],
        reached: &BTreeSet<Target>,
    ) {
        if !schema.tracing_settlement() {
            return;
        }
        // Already reached targets are not skips. The live graph owns every
        // admitted region, the checkpoint only those outside the subset.
        let clean = |t: &Target| !reached.contains(t) && !self.changed_targets.contains(t);
        for change in moved {
            let images = || {
                (change.before.iter())
                    .chain(&change.after)
                    .filter(|image| matches!(image.at, ImageAt::Box(_)))
            };
            if images().next().is_none() {
                continue;
            }
            let skipped = |region: &RowRegion| {
                images().any(|image| beside(image, region)) && !change.touches(region)
            };
            let live = self.graph.visit_regions(
                self.source,
                |cover| cover.area.is_some() && images().any(|image| cover.reaches(image)),
                |node, region| {
                    if let Some(target) = self.target_of(node).filter(clean)
                        && skipped(region)
                    {
                        schema.count(target, |s| s.footprint_skips += 1);
                    }
                },
            );
            let cold = self.subset.as_ref().map_or(Ok(0), |cold| {
                cold.index.regions.tree().visit(
                    ..,
                    |cover| {
                        cover.get().is_some_and(|cover| {
                            cover.area.is_some() && images().any(|image| cover.reaches(image))
                        })
                    },
                    |(_, (target, _)), region| {
                        if clean(target) && !cold.loaded.contains_key(target) && skipped(region) {
                            schema.count(*target, |s| s.footprint_skips += 1);
                        }
                    },
                )
            });
            if live.is_err() || cold.is_err() {
                schema.stats_unavailable();
            }
        }
    }
}

/// Whether `region` is a box in the partition `image` moved in.
fn beside(image: &RowImage, region: &RowRegion) -> bool {
    in_reach(image, region)
        && matches!(&region.extent, Extent::Box(_, key) if *key == image.spatial_key)
}

/// A child posting tracks just its reference and its parent's position.
/// Follow those same point reads on live and checkpointed graphs. A
/// payload edit never enumerates the other children of the parent.
pub(super) fn inherited_moves(
    schema: &Schema,
    changes: &[&RowChange],
    mut readers: impl FnMut(crate::rows::RowKey, &mut Vec<Target>) -> Result<(), Error>,
) -> Result<Vec<Target>, Error> {
    let mut moved = Vec::new();
    for change in changes {
        let key = change.key;
        if change.before.is_some() && key.bundled() && schema.moves_inherited_rank(key.aspect()) {
            readers(key, &mut moved)?;
        }
    }
    moved.retain(|&(n, id)| {
        schema.rank_parent(id.table()).is_some()
            && schema.numbered(n).is_ok_and(|d| d.rank_input().is_some())
    });
    moved.sort_unstable();
    moved.dedup();
    Ok(moved)
}

impl DerivedState {
    pub(super) fn inherited_moves(&self, changes: &[&RowChange]) -> Result<Vec<Target>, Error> {
        use worth_signal::{CausalBudget, ImpactSeed};
        inherited_moves(&self.schema, changes, |key, into| {
            let seed = ImpactSeed::Row(self.source, key);
            let direct = self
                .graph
                .impact(
                    &[seed],
                    CausalBudget {
                        max_depth: 1,
                        max_nodes: usize::MAX,
                    },
                )
                .map_err(super::signal)?;
            into.extend(
                direct
                    .readers
                    .into_iter()
                    .filter_map(|(_, node)| self.target_of(node)),
            );
            Ok(())
        })
    }
}
