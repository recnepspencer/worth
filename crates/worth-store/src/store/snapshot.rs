//! Standalone inspection of a published directory. Capture the manifest
//! through one descriptor, then share the page index it names for as long as
//! the snapshot's handles live. The writer deletes an index, reuses its
//! slots or unlinks its blob segments only once it finds nobody sharing it,
//! and looks only after publishing a newer generation (for blobs, while it
//! keeps new readers out). So if the manifest still names this generation
//! after the capture, the writer sees the share and all it names stays. The
//! WAL prefix and the blob index are read during the capture, so one starts
//! again if a publication overtook it or blob frames moved between segments.
use super::{OpenEpoch, Opening, Store};
use crate::blob::segment_ids;
use crate::manifest::{decode_tail, Manifest, OpenManifest, TailWriter, MANIFEST_NAME, TAIL_NAME};
use crate::media::FusedMedia;
use crate::pages::index_name;
use crate::recovery::{load_pages, scan::scan_to, validate_manifest};
use crate::wal::{Segment, WalTip};
use crate::{DirectoryMode, Error, FsMedia, PageRef, RecoveredRecord, RecoveryReader, StoreConfig};
use std::path::Path;
use std::sync::{Arc, Mutex};
use worth_id::RecoveryEpoch;

/// A pinned existing directory with no raw media or writer access.
#[derive(Clone)]
pub struct SnapshotDirectory(Arc<FsMedia>);

impl SnapshotDirectory {
    /// Inspect an existing directory without creating a directory or lock.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Ok(Self(Arc::new(FsMedia::open_path(
            path,
            Some(DirectoryMode::ExistingOnly),
        )?)))
    }

    fn manifest(&self) -> Result<Manifest, Error> {
        let mut manifest = Manifest::decode(&self.0.published(MANIFEST_NAME)?)?;
        match self.0.published(TAIL_NAME) {
            Ok(bytes) => {
                if let Some(tail) = decode_tail(&bytes, manifest.home, manifest.epoch) {
                    manifest.durable_through = manifest.durable_through.max(tail.durable_through);
                }
            }
            Err(Error::NotFound { .. })
            | Err(Error::Media {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) => {}
            Err(error) => return Err(error),
        }
        Ok(manifest)
    }
}

impl Store {
    pub fn is_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }

    /// A later publication may change the authority fencing a held view.
    /// Keep the original directory capability even across a path rename.
    pub fn newer_snapshot(&self) -> Result<Option<SnapshotDirectory>, Error> {
        let Some(dir) = &self.snapshot else {
            return Ok(None);
        };
        let latest = dir.manifest()?;
        Ok((latest != *self.manifest.lock()?).then(|| dir.clone()))
    }

    /// Rebuild only from roots and records covered by the published manifest.
    /// No reservation, tail repair, upload recovery or scratch sweep. The
    /// rebuild runs once, on a revision no later publication can take away.
    pub fn open_snapshot<T, E: From<Error>>(
        dir: SnapshotDirectory,
        config: StoreConfig,
        rebuild: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        let (store, manifest, records) = Self::snapshot(&dir, config)?;
        let reader = RecoveryReader::new(&manifest, &store.pages, &store.blobs);
        let value = rebuild(reader, &manifest.roots, &records)?;
        Ok((store, value))
    }

    /// The first capture nothing overtook.
    fn snapshot(
        dir: &SnapshotDirectory,
        mut config: StoreConfig,
    ) -> Result<(Self, Manifest, Vec<RecoveredRecord>), Error> {
        config.validate()?;
        // Pool keys contain the HomeId, not the open. Never evict the
        // concurrent writer's dirty frames or admit them into this view.
        config.pool = None;
        const MAX_ATTEMPTS: u64 = 8;
        for _ in 0..MAX_ATTEMPTS {
            let manifest = validate_manifest(dir.manifest()?, config.home)?;
            let segments = segment_ids(dir.0.as_ref())?;
            let captured = Self::capture(dir, &config, &manifest);
            let after = dir.manifest()?;
            if segment_ids(dir.0.as_ref())? == segments
                && after.checkpoint_generation == manifest.checkpoint_generation
                && after.epoch == manifest.epoch
            {
                let (store, records) = captured?;
                return Ok((store, manifest, records));
            }
        }
        Err(Error::BudgetExceeded {
            resource: crate::BudgetResource::SnapshotAttempts,
            requested: MAX_ATTEMPTS + 1,
            limit: MAX_ATTEMPTS,
        })
    }

    fn capture(
        dir: &SnapshotDirectory,
        config: &StoreConfig,
        manifest: &Manifest,
    ) -> Result<(Self, Vec<RecoveredRecord>), Error> {
        // An image an earlier release left without a checkpoint may lack its
        // empty index until a writer opens it; it then has no page to keep.
        let shared = dir.0.share(&index_name(manifest.page_index))?;
        let fused = FusedMedia::snapshot(dir.0.clone(), shared);
        let Opening {
            media,
            pending: mut scan,
            pages,
            blobs,
            open_wal,
            ..
        } = Self::assemble(fused, config, None, |media, _| {
            let scan = scan_to(media, manifest, Some(manifest.durable_through))?;
            if manifest.roots.is_empty() && scan.records.is_empty() {
                return Err(Error::NotFound {
                    name: "committed home".into(),
                });
            }
            Ok((
                scan,
                load_pages(media, manifest)?,
                OpenEpoch::Standalone(manifest.epoch),
            ))
        })?;
        let active = scan.chain.pop().unwrap_or(Segment {
            index: manifest.wal_first_segment,
            first_lsn: scan.last_lsn + 1,
        });
        let wal = open_wal(WalTip {
            ends: scan.ends,
            sealed: scan.chain,
            active,
            active_len: scan.active_len,
            last_lsn: scan.last_lsn,
        });
        let store = Self {
            snapshot: Some(dir.clone()),
            home: config.home,
            epoch: RecoveryEpoch::new(manifest.epoch),
            manifest: Arc::new(OpenManifest::new(
                manifest.clone(),
                media.health(),
                None,
                TailWriter::default(),
            )),
            media,
            wal,
            pages,
            blobs,
            checkpoints: Mutex::new(()),
            max_commit_bytes: config.max_commit_bytes,
            tail_fence: config.tail_fence,
        };
        Ok((store, scan.records))
    }
}
