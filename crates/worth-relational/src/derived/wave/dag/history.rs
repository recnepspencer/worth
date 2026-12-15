//! Reconstruct only missing or incompatible scheduling caches. Ordinary
//! recovery and history moves apply the same projection to changed roots.
use super::{
    field, rank_of, Arc, EntityId, Error, Footprint, FootprintIndex, Projections, RowSpace, Schema,
    Visible,
};
use crate::rows::{directory_key, DirectoryRow, LoggedWrite, RowKey, Scope, SystemCluster};
use std::collections::BTreeSet;

impl FootprintIndex {
    pub(crate) fn ensure(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        sees: &Visible<'_>,
    ) -> Result<(), Error> {
        if !self.rebuild {
            return Ok(());
        }
        let directory = RowKey::cluster_range(Scope::Branch, SystemCluster::Directory.id());
        let mut ids = Vec::new();
        rows.scan(&directory, |key, _| {
            let table = key.entity().table();
            if schema.rank_field(table).is_some() && !schema.emitted(table) {
                ids.push(key.entity());
            }
        })?;
        for id in ids {
            if sees(id)? {
                for (stage, _) in schema.footprint_stages(id.table()) {
                    self.replace(schema, rows, id, stage, None)?;
                }
            }
        }
        self.rebuild = false;
        Ok(())
    }

    pub(crate) fn refresh(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        writes: &[LoggedWrite],
    ) -> Result<(), Error> {
        if self.rebuild {
            return self.ensure(schema, rows, &|_| Ok(true));
        }
        self.update(schema, rows, writes.iter().map(|w| w.key), None, &|_| {
            Ok(true)
        })?;
        Ok(())
    }

    // An authored scheduling input need not be a producer read. Complete
    // those writes even if no producer ran, without reprojecting DAG work.
    pub(crate) fn update(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        keys: impl Iterator<Item = RowKey>,
        projected: Option<&Projections>,
        sees: &Visible<'_>,
    ) -> Result<usize, Error> {
        let mut ids = BTreeSet::new();
        for key in keys {
            let id = key.entity();
            let Some(rank) = schema.rank_field(id.table()) else {
                continue;
            };
            for (stage, binding) in schema.footprint_stages(id.table()) {
                if key == directory_key(id)
                    || key.bundled()
                        && (rank == key.aspect() || binding.is_some_and(|b| b.0 == key.aspect()))
                {
                    ids.insert((stage, id));
                }
            }
        }
        let mut count = 0;
        for (stage, id) in ids {
            if sees(id)? && self.replace(schema, rows, id, stage, projected)? {
                count += 1;
            }
        }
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
        let posting = if let Some(binding) = schema.footprint(id.table(), stage) {
            let input = field(rows, id, binding.0)?;
            (binding.1)(input.as_deref().unwrap_or_default())?
        } else {
            Footprint::All.into()
        };
        self.layer(stage).put(
            id,
            (
                DirectoryRow::decode(place.cell())?.cluster,
                rank,
                Arc::new(posting),
            ),
        )?;
        Ok(true)
    }
}
