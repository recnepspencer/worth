//! Reuse the ordinary checkpoint and log replay without opening an
//! incarnation, activating archive work, or settling a writer's gestures.
use super::{check_release, rebuild, Declarations, Error, Home, HomeConfig, Schema, Store};
use std::path::Path;
use worth_store::SnapshotDirectory;

impl Home {
    pub fn open_read_only(path: &Path, schema: Schema, config: HomeConfig) -> Result<Self, Error> {
        Self::snapshot(SnapshotDirectory::open(path)?, schema, config)
    }

    fn snapshot(dir: SnapshotDirectory, schema: Schema, config: HomeConfig) -> Result<Self, Error> {
        let declarations = Declarations::installed(&schema)?;
        let (store, recovered) =
            Store::open_snapshot(dir, config.storage.clone(), |reader, roots, records| {
                check_release(&reader, &config)?;
                rebuild(reader, roots, records, &schema, &declarations, config.id())
            })?;
        let incarnation = recovered.root.incarnation.get();
        Self::assemble(
            store,
            schema,
            config,
            declarations,
            (recovered.root, incarnation),
            recovered.clock,
        )
    }

    pub(crate) fn admit_snapshot_view(&self, view: &crate::ReadView) -> Result<(), Error> {
        if self.store().is_snapshot() && !self.release(&[view], &[], None, false)? {
            return Err(Error::ReleaseUnavailable);
        }
        Ok(())
    }

    // Retain at most one later authority root. The snapshot data never
    // advances, and unchanged publications require no further replay.
    pub(crate) fn snapshot_authority(&self) -> Result<Option<Self>, Error> {
        let Some(cache) = &self.shared.snapshot_authority else {
            return Ok(None);
        };
        let mut latest = cache.lock().map_err(|_| Error::Poisoned)?;
        if let Some(dir) = latest.as_ref().unwrap_or(self).store().newer_snapshot()? {
            *latest = Some(Self::snapshot(
                dir,
                self.schema().clone(),
                self.shared.config.clone(),
            )?);
        }
        Ok(latest.clone())
    }
}
