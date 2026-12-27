//! The one way committed changes reach the scheduling index, live, cold,
//! replayed or moved through history. A missing or incompatible image is
//! rebuilt first; otherwise only roots whose placement, rank or bound
//! input changed reproject, and readers of an emitted member whose
//! publisher or placement changed, in that member's old or new partition.
use super::{
    project_root, rank_of, EntityId, Error, FootprintIndex, Projections, RowSpace, Schema, Visible,
};
use crate::rows::{directory_key, source_record, DirectoryRow, RowKey, Scope, SystemCluster};
use std::collections::BTreeSet;

impl FootprintIndex {
    /// Bring the images `keys` move to `rows`. An authored scheduling
    /// input need not be a producer read, so its writes complete here even
    /// if no producer ran. Roots a DAG plan already projected keep that
    /// image. Answers how many images were projected.
    pub(crate) fn sync_keys(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        keys: impl IntoIterator<Item = RowKey>,
        projected: Option<&Projections>,
        sees: &Visible<'_>,
    ) -> Result<usize, Error> {
        if !schema.has_footprints() {
            return Ok(0);
        }
        if self.rebuild {
            return self.reconstruct(schema, rows, sees);
        }
        let mut ids = BTreeSet::new();
        let mut moved = BTreeSet::new();
        for key in keys {
            ids.extend(schema.footprint_moves(&key).map(|s| (s, key.entity())));
            let member = key.entity();
            if (schema.emitted(member.table())
                && (key == directory_key(member) || key == source_record(member)))
                || schema.rank_parent(member.table()).is_some_and(|via| {
                    key == directory_key(member) || key.bundled() && key.aspect() == via
                })
            {
                moved.insert(member);
            }
        }
        // A member's publisher or placement moved under an unchanged
        // reader. A plan may have projected that reader before the move.
        let mut readers = BTreeSet::new();
        for member in moved {
            let home = (rows.get(&directory_key(member))?)
                .map(|place| Ok::<_, Error>(DirectoryRow::decode(place.cell())?.cluster))
                .transpose()?;
            readers.extend(self.readers_of(member, home)?);
        }
        let mut count = 0;
        for (stage, id) in ids.union(&readers) {
            let image = projected.filter(|_| !readers.contains(&(*stage, *id)));
            if sees(*id)? && self.replace(schema, rows, *id, *stage, image)? {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Retire the postings of roots whose directory rows `deleted` removed,
    /// before any plan can reach them. Projection waits for settlement: a
    /// phase's rows may still lack a lower stage's bound output. An index
    /// waiting for its rebuild holds no posting to retire.
    pub(crate) fn retire(
        &mut self,
        deleted: impl IntoIterator<Item = RowKey>,
    ) -> Result<(), Error> {
        if self.rebuild {
            return Ok(());
        }
        for key in deleted {
            self.remove(key.entity())?;
        }
        Ok(())
    }

    fn reconstruct(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        sees: &Visible<'_>,
    ) -> Result<usize, Error> {
        self.directory_scans += 1;
        let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
        let mut ids = Vec::new();
        rows.scan(&directory, |key, _| {
            let table = key.entity().table();
            if schema.rank_field(table).is_some() && !schema.inherits_rank(table) {
                ids.push(key.entity());
            }
        })?;
        let mut count = 0;
        for id in ids {
            if sees(id)? {
                for (stage, _) in schema.footprint_stages(id.table()) {
                    count += usize::from(self.replace(schema, rows, id, stage, None)?);
                }
            }
        }
        self.rebuild = false;
        Ok(count)
    }

    fn replace(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        id: EntityId,
        stage: u16,
        projected: Option<&Projections>,
    ) -> Result<bool, Error> {
        let Some(place) = rows.get(&directory_key(id))? else {
            self.remove(id)?;
            return Ok(false);
        };
        let rank = rank_of(schema, rows, id)?;
        if projected
            .and_then(|p| p.get(&stage))
            .and_then(|seen| seen.get(&(rank, id)))
            .is_some_and(|image| image.current)
        {
            return Ok(false);
        }
        let cluster = DirectoryRow::decode(place.cell())?.cluster;
        let posting = project_root(schema, rows, id, stage)?;
        self.layer(stage).put(id, (cluster, rank, posting))?;
        Ok(true)
    }
}
