use std::time::Duration;

use worth_foundational::facade::HomeIncarnation;
use worth_runtime_world::facade::{BlobStageDenial, BlobStaging, ResumableStageClaim, StagedBlob};

use crate::application_home::storage::{
    BlobError, BlobEtag, BlobPutOptions, BlobStore, BlobWritePrecondition, BlobWriteSession,
};
use crate::program::InstallableProgram;

use super::{
    authorize_blob_staging, object_key, staging_namespace, BlobAccessDenial, SessionBlobs,
    StagedBlobWriter,
};

mod denial;
mod manifest;
pub use denial::ResumableUploadDenial;
pub(super) use manifest::{is_resumable, restore};

use manifest::{
    decode_hex, delete_upload, hex, read_manifest, segment_key, token_digest, write_manifest,
    Manifest, MAX_SEGMENTS,
};

/// Credentials for a durable, unfinished upload.
pub struct ResumableUpload {
    pub id: String,
    pub token: String,
}

type Refusal = ResumableUploadDenial;

struct SelectedUpload<'home> {
    store: BlobStore<'home>,
    id: [u8; 16],
    manifest: Manifest,
    etag: BlobEtag,
    // Once exclusive custody is held, the manifest is read again.
    claim: Option<ResumableStageClaim<'home>>,
}

impl<'home, P: InstallableProgram> SessionBlobs<'_, 'home, P> {
    /// Create a durable upload under the current session principal. A
    /// declared length reserves that amount and must be met at finish.
    pub fn begin_resumable_stage(
        &self,
        length: Option<u64>,
        maximum: u64,
        ttl: Duration,
    ) -> Result<ResumableUpload, ResumableUploadDenial> {
        let principal =
            authorize_blob_staging(self.session).map_err(|_| BlobAccessDenial::StageDenied)?;
        let (store, world) = self.resumable_store()?;
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let reserved = length.unwrap_or(maximum);
        if reserved == 0 || reserved > maximum {
            return Err(Refusal::TooLarge);
        }
        let expires_ns = self
            .wall_now()?
            .checked_add(u64::try_from(ttl.as_nanos()).map_err(|_| Refusal::TooLarge)?)
            .ok_or(Refusal::TooLarge)?;
        let mut id = [0; 16];
        let mut token = [0; 32];
        getrandom::fill(&mut id)
            .and_then(|()| getrandom::fill(&mut token))
            .map_err(|_| BlobError::StorageUnavailable)?;
        let manifest = Manifest {
            principal,
            token_digest: token_digest(token),
            expires_ns,
            maximum: reserved,
            offset: 0,
            segments: 0,
            exact_length: length.is_some(),
            deleting: false,
        };
        world.create_resumable(id, reserved, home.relational_blob_staging_bytes(), || {
            write_manifest(&store, &id, manifest, BlobWritePrecondition::IfAbsent)
                .map_err(Refusal::from)
        })?;
        Ok(ResumableUpload {
            id: hex(&id),
            token: hex(&token),
        })
    }

    pub fn resumable_stage_status(
        &self,
        id: &str,
        token: &str,
    ) -> Result<u64, ResumableUploadDenial> {
        Ok(self.select_upload(id, token, false)?.manifest.offset)
    }

    /// Opens a durable append only when `offset` is the current frontier.
    /// Dropping the patch before commit leaves that frontier unchanged.
    pub fn append_resumable_stage(
        &self,
        id: &str,
        token: &str,
        offset: u64,
        max_patch_bytes: u64,
    ) -> Result<ResumableStagePatch<'home>, ResumableUploadDenial> {
        let selected = self.select_upload(id, token, true)?;
        if selected.manifest.offset != offset {
            return Err(Refusal::Offset {
                current: selected.manifest.offset,
            });
        }
        if selected.manifest.segments >= MAX_SEGMENTS {
            return Err(Refusal::TooLarge);
        }
        let writer = selected.store.begin_put(
            &staging_namespace(),
            &segment_key(&selected.id, selected.manifest.segments),
            BlobPutOptions::default(),
        )?;
        let maximum = max_patch_bytes.min(selected.manifest.maximum - offset);
        Ok(ResumableStagePatch {
            writer,
            selected,
            bytes: 0,
            maximum,
            failed: false,
        })
    }

    pub fn abort_resumable_stage(
        &self,
        id: &str,
        token: &str,
    ) -> Result<(), ResumableUploadDenial> {
        self.select_upload(id, token, true)?.remove()
    }

    /// Assemble the ordered segments into one staged blob under the same
    /// principal. Only a subsequent action can attach the returned staging.
    pub fn finish_resumable_stage(
        &self,
        id: &str,
        token: &str,
    ) -> Result<StagedBlob, ResumableUploadDenial> {
        let mut selected = self.select_upload(id, token, true)?;
        let manifest = selected.manifest;
        if manifest.exact_length && manifest.offset != manifest.maximum {
            return Err(Refusal::Incomplete {
                current: manifest.offset,
            });
        }
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let incarnation = home
            .home_incarnation()
            .unwrap_or_else(HomeIncarnation::initial);
        let staging = selected
            .claim
            .as_mut()
            .expect("exclusive upload claim")
            .reserve_finalization(
                incarnation,
                manifest.principal,
                home.clock().sampler().monotonic(),
                home.relational_blob_staging_bytes(),
            )?;
        let upload = selected.store.begin_put(
            &staging_namespace(),
            &object_key(&staging.id().object_bytes()),
            BlobPutOptions {
                precondition: BlobWritePrecondition::IfAbsent,
                ..BlobPutOptions::default()
            },
        )?;
        let mut writer = StagedBlobWriter::new(upload, staging, home.clock());
        selected.copy_segments(&mut writer)?;
        let staged = writer.finish()?;
        if let Err(denial) = selected.remove() {
            let _ = self.abort_staged(staged.id());
            return Err(denial);
        }
        Ok(staged)
    }

    fn select_upload(
        &self,
        id: &str,
        token: &str,
        exclusive: bool,
    ) -> Result<SelectedUpload<'home>, ResumableUploadDenial> {
        let principal =
            authorize_blob_staging(self.session).map_err(|_| BlobAccessDenial::StageDenied)?;
        let id = decode_hex(id).ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let token = token_digest(decode_hex(token).ok_or(BlobAccessDenial::StagedBlobUnavailable)?);
        let (store, world) = self.resumable_store()?;
        let now = self.wall_now()?;
        let read = || {
            read_manifest(&store, &id)
                .map_err(Refusal::from)
                .and_then(|found| {
                    found
                        .filter(|(manifest, _)| {
                            manifest.principal == principal
                                && manifest.token_digest == token
                                && !manifest.deleting
                                && now < manifest.expires_ns
                        })
                        .ok_or(Refusal::from(BlobAccessDenial::StagedBlobUnavailable))
                })
        };
        let (mut manifest, mut etag) = read()?;
        let claim = if exclusive {
            let claim = world.claim_resumable(id)?.ok_or(Refusal::Busy)?;
            (manifest, etag) = read()?;
            Some(claim)
        } else {
            None
        };
        Ok(SelectedUpload {
            store,
            id,
            manifest,
            etag,
            claim,
        })
    }

    fn resumable_store(&self) -> Result<(BlobStore<'home>, &'home BlobStaging), BlobAccessDenial> {
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let global = self
            .session
            .home
            .global()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        let store = home.relational_blob_store()?;
        let world = global.world().blob_staging();
        restore(world, &store)?;
        Ok((store, world))
    }

    pub(super) fn wall_now(&self) -> Result<u64, BlobAccessDenial> {
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::StagedBlobUnavailable)?;
        home.clock()
            .sampler()
            .wall()
            .map(|time| time.unix_nanos())
            .map_err(|_| BlobError::StorageUnavailable.into())
    }
}

impl SelectedUpload<'_> {
    fn remove(self) -> Result<(), Refusal> {
        delete_upload(&self.store, &self.id, self.manifest, self.etag)?;
        self.claim.expect("exclusive upload claim").removed()?;
        Ok(())
    }

    fn copy_segments(&self, writer: &mut StagedBlobWriter<'_>) -> Result<(), Refusal> {
        let mut total = 0u64;
        for index in 0..self.manifest.segments {
            let mut reader = self
                .store
                .open_read(&staging_namespace(), &segment_key(&self.id, index))?
                .ok_or(BlobError::StorageUnavailable)?;
            total = total
                .checked_add(writer.copy_from_reader(&mut reader)?)
                .filter(|&total| total <= self.manifest.offset)
                .ok_or(BlobError::StorageUnavailable)?;
        }
        if total != self.manifest.offset {
            return Err(BlobError::StorageUnavailable.into());
        }
        Ok(())
    }
}

/// An exclusive append to a resumable upload. Commit selects its durable offset.
#[must_use = "commit a complete request to advance the upload offset"]
pub struct ResumableStagePatch<'home> {
    writer: BlobWriteSession<'home>,
    selected: SelectedUpload<'home>,
    bytes: u64,
    maximum: u64,
    failed: bool,
}

impl ResumableStagePatch<'_> {
    pub fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), ResumableUploadDenial> {
        if self.failed {
            return Err(BlobError::UploadFailed.into());
        }
        let result = self
            .bytes
            .checked_add(bytes.len() as u64)
            .filter(|&total| total <= self.maximum)
            .ok_or(Refusal::TooLarge)
            .and_then(|total| {
                self.writer.write_chunk(bytes)?;
                self.bytes = total;
                Ok(())
            });
        self.failed = result.is_err();
        result
    }

    pub fn commit(mut self) -> Result<u64, ResumableUploadDenial> {
        if self.failed {
            return Err(BlobError::UploadFailed.into());
        }
        if self.bytes == 0 {
            return Ok(self.selected.manifest.offset);
        }
        self.writer.commit()?;
        let manifest = &mut self.selected.manifest;
        manifest.offset += self.bytes;
        manifest.segments += 1;
        write_manifest(
            &self.selected.store,
            &self.selected.id,
            *manifest,
            BlobWritePrecondition::IfEtagMatches(self.selected.etag),
        )?;
        Ok(manifest.offset)
    }
}

pub(super) fn reclaim(
    store: &BlobStore<'_>,
    world: &BlobStaging,
    now: u64,
    budget: usize,
) -> Result<(), BlobAccessDenial> {
    restore(world, store)?;
    for id in world.resumable_candidates(budget)? {
        let Some(claim) = (match world.claim_resumable(id) {
            Ok(claim) => claim,
            Err(BlobStageDenial::Unavailable) => continue,
            Err(denial) => return Err(denial.into()),
        }) else {
            continue;
        };
        let (manifest, etag) = read_manifest(store, &id)?.ok_or(BlobError::StorageUnavailable)?;
        if manifest.deleting || now >= manifest.expires_ns {
            delete_upload(store, &id, manifest, etag)?;
            claim.removed()?;
        }
    }
    Ok(())
}
